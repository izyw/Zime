#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C4（简拼）查询用例并追加到 query.tsv 的 C4 块。

口径见 docs/engine/api-v0.md §7.3 与 engine-core/src/abbrev.rs：
- 每个音节取全拼首字母组成缩写码（zhong guo → zg）；zh/ch/sh 既可按声母首字母合并
  （zh→z、ch→c、sh→s），也可按两个音节首字母保留，查询端枚举两种解释分别查表；
- 简拼只作「无拼音切分且日期/符号/英文候选皆空」时的兜底：有切分走全拼/双拼，
  英文/符号/日期命中时简拼不介入（如 gz → Gzip）；声母/半截音节前缀（zh/ch/sh、
  go 等）直接给出常用汉字单字，简拼同样不介入（sh → 是）；
- 选项 abbrev=0 关闭简拼（无切分输入回退为空页）；
- 简拼候选同样可叠加 Emoji 附加与简繁转换（traditional=1 / emoji=1）；
- 双拼三方案里可被双拼解码的串仍走双拼（自然码 zg → 增），不可解码的串落简拼（zhg → 这个）。

期望值为按真实数据探查后固定的定值；跑 engine-cli batch 全部通过后才写回 query.tsv
（已存在 `q-c4-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c4_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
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

# (schema, options, input, expect, require, note)
ROWS = [
    # ---- A. 全拼简拼命中：每音节首字母缩写 ----
    (FULL, "default", "zg", "这个", "top1", "z(zhong)+g(guo)：zg 同组首项"),
    (FULL, "default", "zg", "中国", "top7", "zg 码同组含中国"),
    (FULL, "default", "zhg", "这个", "top1", "zh 合并为 z：zhg 与 zg 同组"),
    (FULL, "default", "zhg", "中国", "top7", "zh 合并命中中国"),
    (FULL, "default", "bj", "北京", "top1", "b+j 北京 top1"),
    (FULL, "default", "shh", "时候", "top1", "sh 合并为 s：shh → s+h"),
    (FULL, "default", "shh", "上海", "top7", "shh 含上海"),
    (FULL, "default", "sx", "实现", "top1", "s+x 实现 top1"),
    (FULL, "default", "kx", "科学", "top1", "k+x 科学 top1"),
    (FULL, "default", "kx", "开心", "top7", "kx 含开心"),
    (FULL, "default", "xgd", "下个单", "top1", "三字母三音节"),
    (FULL, "default", "zhrmghg", "中华人民共和国", "top1", "7 字母长串唯一命中"),
    (FULL, "default", "rmghg", "人民共和国", "top1", "5 字母长串"),
    (FULL, "default", "wx", "微信", "top1", "wx 微信 top1"),
    (FULL, "default", "hz", "或者", "top1", "hz 或者 top1"),
    (FULL, "default", "hz", "杭州", "top7", "hz 含杭州"),
    (FULL, "default", "tj", "推荐", "top1", "tj 推荐 top1"),
    (FULL, "default", "tj", "天津", "top7", "tj 含天津"),
    (FULL, "default", "qd", "确定", "top1", "qd 确定 top1"),
    (FULL, "default", "jn", "今年", "top1", "jn 今年 top1"),
    (FULL, "default", "zfb", "支付宝", "top1", "三字母品牌词"),
    (FULL, "default", "wsm", "为什么", "top1", "三字母口语词"),
    (FULL, "default", "zm", "怎么", "top1", "zm 怎么 top1"),
    (FULL, "default", "zgrm", "中国人民", "top1", "四字母"),
    (FULL, "default", "njdx", "南京电信", "top1", "四字母"),
    (FULL, "default", "bzd", "不知道", "top1", "三字母"),
    (FULL, "default", "wmy", "万美元", "top1", "三字母"),
    (FULL, "default", "awsl", "安慰失恋", "top1", "四字母唯一命中"),
    (FULL, "default", "rq", "日期", "top1", "无时间上下文：rq 简拼兜底普通词（非日期规则）"),
    # ---- B. 优先级：无切分兜底，英文/符号/全拼优先 ----
    (FULL, "default", "gz", "Gzip", "top1", "英文前缀优先于简拼"),
    (FULL, "default", "gz", "!广州", "top1", "负向：英文拦截时广州不进 top1"),
    (FULL, "default", "sh", "是", "top1", "声母前缀出常用汉字（sh 不落简拼，也不落英文前缀）"),
    (FULL, "default", "ok", "OK", "top1", "英文精确不变"),
    (FULL, "default", "si", "④", "top1", "符号精确不变"),
    (FULL, "default", "zhongguo", "中国", "top1", "全拼切分不变"),
    (FULL, "default", "nihao", "你好", "top1", "全拼切分不变"),
    (FULL, "default", "z1", "!这个", "top7", "含非字母不由简拼解释"),
    # ---- C. 开关：abbrev=0 关闭简拼 ----
    (FULL, "abbrev=0", "zg", "!这个", "top1", "关闭简拼：不得命中（空页）"),
    (FULL, "abbrev=0", "zhg", "!这个", "top7", "关闭简拼：zhg 不得命中"),
    (FULL, "abbrev=0", "bj", "!北京", "top1", "关闭简拼：bj 不得命中"),
    (FULL, "abbrev=0", "zhrmghg", "!中华人民共和国", "top7", "关闭简拼：长串不得命中"),
    (FULL, "abbrev=0", "shh", "!上海", "top7", "关闭简拼：shh 不得命中"),
    (FULL, "abbrev=0", "sx", "!实现", "top7", "关闭简拼：sx 不得命中"),
    (FULL, "abbrev=0", "zhongguo", "中国", "top1", "关闭简拼不影响全拼"),
    # ---- D. 叠加：简繁 / Emoji ----
    (FULL, "traditional=1", "zg", "這個", "top1", "简拼+简繁：候选转繁体"),
    (FULL, "traditional=1", "zg", "中國", "top7", "简拼+简繁：同组转换"),
    (FULL, "traditional=1", "zhrmghg", "中華人民共和國", "top1", "简拼+简繁长串"),
    (FULL, "emoji=1", "kx", "开心 😄", "top7", "简拼+Emoji：中文后附 emoji"),
    (FULL, "emoji=1", "kx", "科学", "top1", "简拼+Emoji：排序不变"),
    # ---- E. 双拼三方案：可解码走双拼，不可解码落简拼兜底 ----
    ("pinyin.double.ziran", "default", "zhg", "这个", "top1", "自然码无切分 zhg 落简拼"),
    ("pinyin.double.ziran", "default", "zhrmghg", "中华人民共和国", "top1", "自然码长串落简拼"),
    ("pinyin.double.ziran", "default", "zg", "增", "top1", "自然码可解码：仍走双拼（非简拼）"),
    ("pinyin.double.ziran", "default", "zg", "!这个", "top7", "自然码 zg 不触发简拼"),
    ("pinyin.double.ziran", "default", "xgd", "X光", "top1", "混输优先于简拼"),
    ("pinyin.double.ms", "default", "zg", "增", "top1", "微软可解码：仍走双拼"),
    ("pinyin.double.xiaohe", "default", "zhrmghg", "中华人民共和国", "top1", "小鹤长串落简拼"),
    ("pinyin.double.xiaohe", "default", "zg", "增", "top1", "小鹤可解码：仍走双拼"),
]


def check(texts, expect, require):
    items = expect.split("|")
    negs = [x[1:] for x in items if x.startswith("!")]
    poss = [x for x in items if not x.startswith("!")]
    scope = texts[:1] if require == "top1" else texts[:7]
    if any(n in scope for n in negs):
        return False
    if not poss:
        return True
    return any(p in scope for p in poss)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--append", action="store_true", help="校验通过后追加到 query.tsv")
    ap.add_argument("--cli", default=None, help="engine-cli 路径（默认在 target/release 或 CARGO_TARGET_DIR）")
    ap.add_argument("--data", default=None, help="编译产物目录（默认 engine/data 或 ZIME_ENGINE_DATA）")
    ap.add_argument("--allow-duplicate", action="store_true", help="忽略 query.tsv 中已有 q-c4- 的情况（仅自检用）")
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
        {"schema": s, "options": opts, "input": inp, "expect": exp, "require": req, "note": note}
        for (s, opts, inp, exp, req, note) in ROWS
    ]

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c4-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for i, c in enumerate(cases, 1):
        lines.append(
            "\t".join([f"t{i:04d}", "C4", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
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
        print("FAIL", c["schema"], c["options"], c["input"], c["expect"], c["require"], t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8", newline="")
    if "q-c4-" in existing and not args.allow_duplicate:
        print("query.tsv already contains q-c4- cases; abort append")
        sys.exit(1)
    nl = "\r\n" if "\r\n" in existing else "\n"
    existing = existing.rstrip("\r\n")
    rows = [
        "\t".join([f"q-c4-{i:04d}", "C4", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(existing + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
