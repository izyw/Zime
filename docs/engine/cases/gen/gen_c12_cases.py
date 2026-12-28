#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C12（日期规则）查询用例并追加到 query.tsv 的 C12 块。

触发器与输出格式见 docs/engine/api-v0.md §6 与 engine-core/src/date.rs：
- 触发词 rq / sj / xq / dt / ts / rqzh / rqen，均为整串精确匹配；
- 选项 now=YYYY-MM-DDTHH:MM[:SS] 固定外部时间（不传则用系统时钟），tz=Z 或 ±HH:MM
  仅影响 dt 后缀与 ts 秒值（默认 +08:00）；
- 本文件 18 条为定值表（不是从数据表推导），期望值由规则手算；跑 engine-cli batch
  全部通过后才写回 query.tsv（已存在 `q-c12-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c12_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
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
SCHEMA = "pinyin.full"

# (input, options, expect, require, note)
ROWS = [
    ("rq", "now=2026-12-28T13:45", "2026-12-28", "top1", "固定时间 2026-12-28T13:45：%Y-%m-%d"),
    ("sj", "now=2026-12-28T13:45", "13:45", "top1", "固定时间：%H:%M"),
    ("xq", "now=2026-12-28T13:45", "星期一", "top1", "周一：星期X"),
    ("dt", "now=2026-12-28T13:45", "2026-12-28T13:45:00+08:00", "top1", "默认 +08:00 时区"),
    ("ts", "now=2026-12-28T13:45", "1798436700", "top1", "Unix 秒（+08:00 本地 13:45 = UTC 05:45）"),
    ("rqzh", "now=2026-12-28T13:45", "二〇二六年十二月二十八日", "top1", "〇型年份 + 中文月日"),
    ("rqen", "now=2026-12-28T13:45", "28 December 2026", "top1", "en_UK：日 月 年"),
    ("rq", "now=2026-03-05T09:07", "2026-03-05", "top1", "另一日期（3 月 5 日）"),
    ("sj", "now=2026-03-05T09:07:04", "09:07", "top1", "秒可选：09:07:04 时 %H:%M 仍为 09:07"),
    ("xq", "now=2026-12-27T23:59", "星期日", "top1", "周日（2026-12-27）"),
    ("sj", "now=2026-12-27T23:59", "23:59", "top1", "深夜 23:59"),
    ("dt", "now=2026-12-28T13:45;tz=Z", "2026-12-28T13:45:00Z", "top1", "零时区（tz=Z）后缀为 Z"),
    ("ts", "now=2026-12-28T13:45;tz=Z", "1798465500", "top1", "零时区 Unix 秒"),
    ("rqzh", "now=2026-03-05T09:07", "2026年3月5日", "top7", "rqzh 第 3 项：数字年月日去前导零"),
    ("sj", "now=2026-12-28T13:45", "下午 01:45", "top7", "时段 + 12 小时制（下午）"),
    ("rqen", "now=2026-12-27T23:59", "December 27, 2026", "top7", "en_US：月 日, 年"),
    ("xq", "now=2026-12-28T13:45", "周一", "top7", "xq 第 3 项：周X"),
    ("dt", "now=2026-12-28T13:45", "20261228134500", "top7", "dt 第 3 项：紧凑数字格式"),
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
    ap.add_argument("--allow-duplicate", action="store_true", help="忽略 query.tsv 中已有 q-c12- 的情况（仅自检用）")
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
        {"schema": SCHEMA, "options": opts, "input": inp, "expect": exp, "require": req, "note": note}
        for (inp, opts, exp, req, note) in ROWS
    ]

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c12-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for i, c in enumerate(cases, 1):
        lines.append(
            "\t".join([f"t{i:04d}", "C12", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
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
        print("FAIL", c["options"], c["input"], c["expect"], c["require"], t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8")
    if "q-c12-" in existing and not args.allow_duplicate:
        print("query.tsv already contains q-c12- cases; abort append")
        sys.exit(1)
    if existing.endswith("\r\n"):
        existing = existing[:-2]
    elif existing.endswith("\n"):
        existing = existing[:-1]
    rows = [
        "\t".join([f"q-c12-{i:04d}", "C12", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(existing + "\r\n" + "\r\n".join(rows) + "\r\n", encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
