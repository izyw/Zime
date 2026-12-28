#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C9（英文 / 中英混输）查询用例并追加到 query.tsv 的 C9 块。

口径见 docs/engine/api-v0.md §7 与 engine-core/src/english.rs、pipeline.rs：
- 英文主表（`en.dict.yaml` + `en_ext.dict.yaml` 合并）：`raw` 整串精确匹配；
  同 key 多文本按权重降序、文本字节序；前缀补全仅在无拼音切分时启用（最多 16 条，
  短 key 优先）；候选源 `EnglishLexicon`、类 `English`，不学习、不写用户层；
  分数 `ENGLISH_EXACT_BASE = -6*SCALE`（低于常见中文整词，高于低频拼音词/冷僻单字）；
- 中英混输表（`cn_en*.txt`）：按方案编码层分节（全拼/自然码/微软/小鹤），整串精确匹配，
  `MIXED_BASE_SCORE = 0`（压过低频拼音/单字，常见整词仍优先，故个别键落第 2~3 位）；
- 有拼音切分时中文优先：`women→我们`、`he→和`、`beijing→北京` 等；
- 本文件 100 条为人工定值表（期望来自数据表真实条目，不是从引擎输出抄写）；跑
  engine-cli batch 全部通过后才写回 query.tsv（已存在 `q-c9-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c9_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
"""
import argparse
import json
import os
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[4]  # zime/
ENGINE = ROOT / "engine"
CASES = ROOT / "docs" / "engine" / "cases"
QUERY = CASES / "query.tsv"
DEFAULT_CLI = ENGINE / "target" / "release" / "engine-cli.exe"  # 或 CARGO_TARGET_DIR
HEADER = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"
FULL = "pinyin.full"
ZIRAN = "pinyin.double.ziran"
MS = "pinyin.double.ms"
XIAOHE = "pinyin.double.xiaohe"

# (schema, input, expect, require, note)
ROWS = [
    # ---- A. 全拼 · 无拼音切分的英文精确（top1） ----
    (FULL, "ok", "OK", "top1", "英文精确：OK/ok 同键同权，文本字节序 OK 在前"),
    (FULL, "hello", "hello", "top1", "英文精确：无同前缀更长键，唯一候选"),
    (FULL, "github", "GitHub", "top1", "英文精确（en_ext）：GitHub"),
    (FULL, "iphone", "iPhone", "top1", "英文精确多文本：iPhone 权重 999 居首"),
    (FULL, "wifi", "WiFi", "top1", "英文精确：WiFi"),
    (FULL, "qq", "QQ", "top1", "英文精确：QQ"),
    (FULL, "python", "python", "top1", "英文精确：python（前缀 pythonic 随后）"),
    (FULL, "macos", "macOS", "top1", "英文精确多文本：macOS 权重 999 居首"),
    (FULL, "ios", "iOS", "top1", "英文精确：iOS"),
    (FULL, "windows", "Windows", "top1", "英文精确多文本：Windows 权重 999 居首"),
    (FULL, "wechat", "WeChat", "top1", "英文精确（en_ext）：WeChat"),
    (FULL, "excel", "excel", "top1", "英文精确：excel"),
    (FULL, "pdf", "PDF", "top1", "英文精确：PDF"),
    (FULL, "html", "HTML", "top1", "英文精确：HTML"),
    (FULL, "ipad", "iPad", "top1", "英文精确多文本：iPad 居首"),
    (FULL, "imac", "iMac", "top1", "英文精确：iMac"),
    (FULL, "npm", "Node Package Manager", "top1", "英文精确多文本：npm 同权文本序 Node Package Manager 居首"),
    (FULL, "vue", "Vue", "top1", "英文精确：Vue"),
    (FULL, "swift", "swift", "top1", "英文精确：swift"),
    (FULL, "go", "Go", "top1", "英文精确：en_ext 的 Go 与 en.dict 的 go 同权，Go 文本序在前"),
    # ---- B. 全拼 · 多文本权重序与前缀补全（top7） ----
    (FULL, "iphone", "iPhone 18 Pro", "top7", "英文精确多文本第 2：权重 3"),
    (FULL, "iphone", "iPhone Duo", "top7", "英文精确多文本第 4：权重 1"),
    (FULL, "ok", "OKX", "top7", "前缀补全：短键 OKX(3) 先于 okay(4)"),
    (FULL, "ok", "okay", "top7", "前缀补全：ok 无拼音切分故启用"),
    (FULL, "github", "GitHub Copilot", "top7", "前缀补全：GitHub 后接同前缀短语"),
    (FULL, "python", "pythonic", "top7", "前缀补全"),
    (FULL, "macos", "macOS Sequoia", "top7", "前缀/多文本：macOS 系统名系列"),
    (FULL, "app", "apple", "top7", "前缀补全：app 无拼音切分，apple 列前"),
    # ---- C. 全拼 · 有拼音切分：中文优先，英文精确沉底但仍在流内 ----
    (FULL, "women", "我们", "top1", "有拼音切分：中文词优先于英文 women"),
    (FULL, "women", "women", "top7", "英文精确沉底仍在第 3 位"),
    (FULL, "he", "和", "top1", "有拼音切分：he 为单音节，中文单字优先"),
    (FULL, "beijing", "北京", "top1", "有拼音切分：北京优先于英文 Beijing"),
    (FULL, "shanghai", "上海", "top1", "有拼音切分：上海优先于英文 shanghai"),
    (FULL, "ai", "爱", "top1", "有拼音切分：爱优先于英文 AI"),
    (FULL, "an", "按", "top1", "有拼音切分：an 单音节，中文优先"),
    (FULL, "fan", "翻", "top1", "有拼音切分：fan 中文词/单字优先"),
    (FULL, "can", "参", "top1", "有拼音切分：参 优先"),
    (FULL, "can", "can", "top7", "英文 can 与拼音词竞争后仍进前 7"),
    (FULL, "min", "民", "top1", "有拼音切分：min 首为 民"),
    (FULL, "min", "min", "top7", "英文 min 第 3 位进前 7"),
    (FULL, "run", "润", "top1", "有拼音切分：run 中文优先"),
    (FULL, "run", "run", "top7", "英文 run 第 2 位"),
    (FULL, "api", "API", "top7", "有拼音切分（a+pi）：API 进前 7"),
    (FULL, "safari", "safari", "top1", "有拼音切分但低频拼音词低于英文精确：safari 居首"),
    (FULL, "ppt", "PPT", "top7", "英文多文本权重：Microsoft PowerPoint 首、PPT 第 2"),
    # ---- D. 全拼 · 中英混输短语（整串精确） ----
    (FULL, "xguang", "X光", "top1", "混输 cn_en：X光"),
    (FULL, "txu", "T恤", "top1", "混输 cn_en：T恤"),
    (FULL, "dacall", "打call", "top1", "混输 cn_en：打call"),
    (FULL, "okma", "OK吗", "top1", "混输同码多文本：OK吗 居首"),
    (FULL, "okma", "OK嘛", "top7", "混输同码多文本第 2：OK嘛"),
    (FULL, "okle", "OK了", "top1", "混输 cn_en：OK了"),
    (FULL, "okbu", "OK不", "top1", "混输 cn_en：OK不"),
    (FULL, "upan", "U盘", "top1", "混输 cn_en：U盘"),
    (FULL, "xdao", "X刀", "top1", "混输 cn_en：X刀"),
    (FULL, "qbi", "Q币", "top1", "混输 cn_en：Q币"),
    (FULL, "dav", "大V", "top1", "混输 cn_en：大V"),
    (FULL, "weia", "维A", "top1", "混输 cn_en：维A"),
    (FULL, "aiaa", "艾AA", "top1", "混输 cn_en：艾AA"),
    (FULL, "udun", "U盾", "top1", "混输 cn_en：U盾"),
    (FULL, "xiebug", "写bug", "top1", "混输 cn_en：写bug"),
    (FULL, "gaibug", "改bug", "top1", "混输 cn_en：改bug"),
    (FULL, "holdzhu", "hold住", "top1", "混输 cn_en：hold住"),
    (FULL, "kalaok", "卡拉OK", "top1", "混输 cn_en：卡拉OK"),
    (FULL, "simka", "SIM卡", "top1", "混输 cn_en：SIM卡"),
    (FULL, "ipdizhi", "IP地址", "top1", "混输 cn_en：IP地址"),
    (FULL, "aazhi", "AA制", "top1", "混输 cn_en：AA制"),
    (FULL, "duolaameng", "哆啦A梦", "top1", "混输 cn_en：哆啦A梦"),
    (FULL, "qqkongjian", "QQ空间", "top1", "混输 cn_en：QQ空间"),
    (FULL, "qqyouxiang", "QQ邮箱", "top1", "混输 cn_en：QQ邮箱"),
    (FULL, "citybucity", "city不city", "top1", "混输 cn_en：city不city"),
    (FULL, "suishenwifi", "随身Wi-Fi", "top1", "混输 cn_en：随身Wi-Fi"),
    (FULL, "wugwangluo", "5G网络", "top1", "混输 cn_en：5G网络"),
    (FULL, "erddianying", "2D电影", "top1", "混输 cn_en：2D电影"),
    (FULL, "kaiparty", "开party", "top1", "混输 cn_en：开party"),
    # ---- E. 双拼三方案 · 混输按编码层分节 ----
    (ZIRAN, "xgd", "X光", "top1", "自然码混输：X光"),
    (ZIRAN, "txu", "T恤", "top1", "自然码混输：T恤"),
    (ZIRAN, "dacall", "打call", "top1", "自然码混输：打call（与拼音切分共存仍居首）"),
    (ZIRAN, "xxbug", "写bug", "top1", "自然码混输：写bug"),
    (ZIRAN, "holdvu", "hold住", "top1", "自然码混输：hold住"),
    (ZIRAN, "kalaok", "卡拉OK", "top1", "自然码混输：卡拉OK"),
    (ZIRAN, "upj", "U盘", "top1", "自然码混输：U盘"),
    (ZIRAN, "ipdivi", "IP地址", "top1", "自然码混输：IP地址"),
    (MS, "xgd", "X光", "top1", "微软混输：X光"),
    (MS, "txu", "T恤", "top1", "微软混输：T恤"),
    (MS, "dacall", "打call", "top1", "微软混输：打call"),
    (MS, "xxbug", "写bug", "top1", "微软混输：写bug"),
    (MS, "holdvu", "hold住", "top1", "微软混输：hold住"),
    (MS, "kalaok", "卡拉OK", "top1", "微软混输：卡拉OK"),
    (MS, "aavi", "AA制", "top1", "微软混输：AA制"),
    (MS, "qqhk", "QQ号", "top7", "微软混输与拼音词竞争：求好/秋毫 后列第 3，仍进前 7"),
    (MS, "okma", "OK吗", "top7", "微软混输 okma 与熬吗 同码：OK吗 第 2，仍在流内"),
    (XIAOHE, "xgl", "X光", "top1", "小鹤混输：X光"),
    (XIAOHE, "txu", "T恤", "top1", "小鹤混输：T恤"),
    (XIAOHE, "dacall", "打call", "top1", "小鹤混输：打call"),
    (XIAOHE, "okma", "OK吗", "top1", "小鹤混输：OK吗"),
    (XIAOHE, "xpbug", "写bug", "top1", "小鹤混输：写bug"),
    (XIAOHE, "holdvu", "hold住", "top1", "小鹤混输：hold住"),
    (XIAOHE, "ipdivi", "IP地址", "top1", "小鹤混输：IP地址"),
    (XIAOHE, "qqhc", "QQ号", "top7", "小鹤混输与拼音词竞争：第 3，仍进前 7"),
    (XIAOHE, "aavi", "AA制", "top1", "小鹤混输：AA制"),
]


def check(texts, expect, require):
    if require == "top1":
        return len(texts) > 0 and texts[0] == expect
    if require == "top7":
        return expect in texts[:7]
    raise SystemExit("unknown require: " + require)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--append", action="store_true", help="校验通过后追加到 query.tsv")
    ap.add_argument("--cli", default=None, help="engine-cli 路径（默认在 target/release 或 CARGO_TARGET_DIR）")
    ap.add_argument("--data", default=None, help="编译产物目录（默认 engine/data 或 ZIME_ENGINE_DATA）")
    ap.add_argument("--allow-duplicate", action="store_true", help="忽略 query.tsv 中已有 q-c9- 的情况（仅自检用）")
    args = ap.parse_args()

    cli = args.cli
    if cli is None:
        cand = [DEFAULT_CLI, ENGINE / "target" / "release" / "engine-cli.exe"]
        if os.environ.get("CARGO_TARGET_DIR"):
            cand.insert(0, pathlib.Path(os.environ["CARGO_TARGET_DIR"]) / "release" / "engine-cli.exe")
        cli = next((str(p) for p in cand if p.exists()), str(DEFAULT_CLI))
    data = args.data or (str(ENGINE / "data") if (ENGINE / "data").exists() else None)
    if data is None:
        data = os.environ.get("ZIME_ENGINE_DATA")
    if not data:
        raise SystemExit("需要 --data <编译产物目录>（或设置 ZIME_ENGINE_DATA）")
    if not pathlib.Path(cli).is_file():
        raise SystemExit(f"找不到 engine-cli：{cli}（用 --cli 指定，或先 cargo build --release）")

    cases = [
        {"schema": schema, "options": "default", "input": inp, "expect": exp, "require": req, "note": note}
        for (schema, inp, exp, req, note) in ROWS
    ]

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c9-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for i, c in enumerate(cases, 1):
        lines.append(
            "\t".join([f"t{i:04d}", "C9", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        )
    cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    r = subprocess.run(
        [cli, "batch", "--data", str(data), "--cases", str(cases_path), "--out", str(out_path), "--max-page", "2"],
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    print(r.stdout.strip())
    if r.returncode != 0:
        print(r.stderr.strip())
        sys.exit(1)

    out = {}
    for line in out_path.read_text(encoding="utf-8").splitlines():
        rec = json.loads(line)
        out[rec["id"]] = rec
    passed, failed = [], []
    for i, c in enumerate(cases, 1):
        rec = out.get(f"t{i:04d}")
        texts = [x["text"] for x in (rec or {}).get("candidates", [])]
        if rec is not None and check(texts, c["expect"], c["require"]):
            passed.append(c)
        else:
            failed.append((c, texts[:7]))
    print("cases", len(cases), "passed", len(passed), "failed", len(failed))
    for c, t in failed[:40]:
        print("FAIL", c["schema"], c["input"], c["expect"], c["require"], t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8")
    if "q-c9-" in existing and not args.allow_duplicate:
        print("query.tsv already contains q-c9- cases; abort append")
        sys.exit(1)
    if existing.endswith("\r\n"):
        existing = existing[:-2]
    elif existing.endswith("\n"):
        existing = existing[:-1]
    rows = [
        "\t".join([f"q-c9-{i:04d}", "C9", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(existing + "\r\n" + "\r\n".join(rows) + "\r\n", encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
