#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C11（简繁转换）查询用例并追加到 query.tsv 的 C11 块。

口径见 docs/engine/api-v0.md §7 与 engine-core/src/traditional.rs、pipeline.rs：
- 简繁表源 `engine/assets/opencc/STCharacters.txt`（4,013 单字）与 `STPhrases.txt`（49,313 短语），
  每键取首选值；转换语义同 OpenCC `s2t` 最长匹配：当前位置优先最长短语，未命中查单字表，
  都不命中原样输出；ASCII（英文/数字/符号）与 Emoji 等表外字符不动；
- 候选流：`SessionOptions.traditional` 打开时在候选文本上转换（Emoji 附加之后），
  英文/符号/混输/日期候选同样只转其中的中文部分；学习与用户层仍记简体原词；
- 本文件为人工定值表（期望取自 OpenCC 转换表口径，不是从引擎输出抄写）；跑
  engine-cli batch 全部通过后才写回 query.tsv（已存在 `q-c11-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c11_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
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
T = "traditional=1"
TE = "emoji=1;traditional=1"

# (schema, options, input, expect, require, note)
ROWS = [
    # ---- A. 整词/短语最长匹配（歧义字由短语定字） ----
    (FULL, T, "zhongguo", "中國", "top1", "短语「中国」→中國"),
    (FULL, T, "toufa", "頭髮", "top1", "短语「头发」→頭髮（单字发→發不参与）"),
    (FULL, T, "ganbei", "乾杯", "top1", "短语「干杯」→乾杯"),
    (FULL, T, "qianlong", "乾隆", "top1", "短语「乾隆」保持乾隆，不被单字表改写"),
    (FULL, T, "houmian", "後面", "top1", "短语「后面」→後面"),
    (FULL, T, "diannao", "電腦", "top1", "短语「电脑」→電腦"),
    (FULL, T, "shouji", "手機", "top1", "短语「手机」→手機"),
    (FULL, T, "ruanjian", "軟件", "top1", "短语「软件」→軟件"),
    (FULL, T, "hanyu", "漢語", "top1", "短语「汉语」→漢語"),
    (FULL, T, "shurufa", "輸入法", "top1", "短语「输入法」→輸入法"),
    (FULL, T, "meiyou", "沒有", "top1", "短语「没有」→沒有"),
    (FULL, T, "ganzao", "乾燥", "top1", "短语「干燥」→乾燥"),
    (FULL, T, "fajian", "發件", "top1", "短语「发件」→發件"),
    (FULL, T, "lifa", "理髮", "top7", "同音竞争：立法居首，「理发」→理髮 仍在 top7"),
    (FULL, T, "nihao", "你好", "top1", "「你好」不变化（短语同形）"),
    # ---- B. 整句/常用词 ----
    (FULL, T, "womenyiqiqugongyuanwan", "我們一起去公園玩", "top1", "整句逐词/逐字转换"),
    (FULL, T, "zhonghuarenmingongheguo", "中華人民共和國", "top1", "长短语「中华人民共和国」→中華人民共和國"),
    (FULL, T, "women", "我們", "top1", "「我们」→我們"),
    (FULL, T, "nimen", "你們", "top1", "「你们」→你們"),
    (FULL, T, "tamen", "他們", "top1", "「他们」→他們"),
    (FULL, T, "xuexi", "學習", "top1", "「学习」→學習"),
    (FULL, T, "kaixin", "開心", "top1", "「开心」→開心"),
    (FULL, T, "gongzuo", "工作", "top1", "「工作」不变化"),
    # ---- C. 非中文不动 & 混输（只转中文部分） ----
    (FULL, T, "ok", "OK", "top1", "英文不转换"),
    (FULL, T, "hello", "hello", "top1", "英文不转换"),
    (FULL, T, "github", "GitHub", "top1", "英文不转换"),
    (FULL, T, "si", "④", "top1", "符号不转换"),
    (FULL, T, "xguang", "X光", "top1", "混输「X光」不变化"),
    (FULL, T, "xiebug", "寫bug", "top1", "混输「写bug」只转中文→寫bug"),
    (FULL, T, "dacall", "打call", "top1", "混输「打call」不变化"),
    (FULL, T, "upan", "U盤", "top1", "混输「U盘」→U盤"),
    (FULL, T, "qqyouxiang", "QQ郵箱", "top1", "混输「QQ邮箱」→QQ郵箱"),
    # ---- D. Emoji + 简繁（中文转繁体后附 emoji） ----
    (FULL, TE, "yifu", "衣服 👔", "top1", "短语附 emoji 后转换（衣服不变化）"),
    (FULL, TE, "kaixin", "開心 😄", "top7", "「开心 😄」→「開心 😄」"),
    (FULL, TE, "weixiao", "微笑 😊", "top7", "「微笑 😊」不变化"),
    (FULL, TE, "xinnian", "新年", "top1", "「新年」不变化、首候选为普通词条"),
    # ---- E. 双拼三方案（编码层不变，候选同样转换） ----
    (ZIRAN, T, "vsgo", "中國", "top1", "自然码 vsgo → 中國"),
    (MS, T, "vsgo", "中國", "top1", "微软 vsgo → 中國"),
    (XIAOHE, T, "vsgo", "中國", "top1", "小鹤 vsgo → 中國"),
    (ZIRAN, T, "xgd", "X光", "top1", "自然码混输 X光 不变化"),
    (XIAOHE, T, "xgl", "X光", "top1", "小鹤混输 X光 不变化"),
    (ZIRAN, T, "xxbug", "寫bug", "top1", "自然码混输 写bug → 寫bug"),
    (MS, T, "xxbug", "寫bug", "top1", "微软混输 写bug → 寫bug"),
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
    ap.add_argument("--allow-duplicate", action="store_true", help="忽略 query.tsv 中已有 q-c11- 的情况（仅自检用）")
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
        {"schema": schema, "options": opts, "input": inp, "expect": exp, "require": req, "note": note}
        for (schema, opts, inp, exp, req, note) in ROWS
    ]

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c11-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for i, c in enumerate(cases, 1):
        lines.append(
            "\t".join([f"t{i:04d}", "C11", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        )
    cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    r = subprocess.run(
        [cli, "batch", "--data", str(data), "--cases", str(cases_path), "--out", str(out_path), "--max-page", "7"],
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
        print("FAIL", c["schema"], c["options"], c["input"], c["expect"], c["require"], t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8")
    if "q-c11-" in existing and not args.allow_duplicate:
        print("query.tsv already contains q-c11- cases; abort append")
        sys.exit(1)
    if existing.endswith("\r\n"):
        existing = existing[:-2]
    elif existing.endswith("\n"):
        existing = existing[:-1]
    rows = [
        "\t".join([f"q-c11-{i:04d}", "C11", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(existing + "\r\n" + "\r\n".join(rows) + "\r\n", encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
