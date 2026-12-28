#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C15（鲁棒性）查询用例并追加到 query.tsv 的 C15 块。

口径见 docs/engine/bench-cases.md §2 C15：
- 空、单字母、64+ 键、数字、`'` 分隔符、重复分隔符、非法字符、大小写混合、尾随数字/符号；
- 要求：不崩溃、无错状态（batch `error:null`）、合理空页或正常候选；
- 有明确人工期望的（如 `a`→啊、`xi'an`→西安、`ni''hao`→你好）写 expect；
  纯鲁棒性条目（空输入、纯数字、超长无解串、直接中文等）expect 留空（仅诊断，不计门槛），
  生成器内部仍断言页面为空且无错；
- 页越界/选越界在 C14 会话脚本覆盖；
- 跑 engine-cli batch 全部通过后才写回 query.tsv（已存在 `q-c15-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c15_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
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
DEFAULT_CLI = ENGINE / "target" / "release" / "engine-cli.exe"
HEADER = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"
FULL = "pinyin.full"

# (input, expect, require, note, expect_empty_page)
# expect_empty_page=True 时生成器额外断言候选为空（expect 留空，仅诊断）。
ROWS = [
    ("", "", "", "空输入：空页无错", True),
    ("a", "啊", "top1", "单字母 a → 啊", False),
    ("b", "", "", "单字母 b：英文候选/无错", False),
    ("z", "", "", "单字母 z：英文候选/无错", False),
    ("12345", "", "", "纯数字：无候选无错", True),
    ("2026", "", "", "数字串：无候选无错", True),
    ("ni!", "你", "top7", "尾随标点：按 ni 解析", False),
    ("ni@hao", "你好", "top7", "内嵌 @：仍解析为 ni+hao", False),
    ("你好", "", "", "直接中文输入：空页无错", True),
    ("ni hao", "你好", "top7", "空格分隔：仍解析", False),
    ("a" * 70, "啊" * 70, "top1", "70 键同字母长串", False),
    ("nihao" * 13, "你好" * 13, "top1", "65 键重复 nihao（截断/拼接稳定）", False),
    ("xian" * 16, "显现" * 8, "top1", "64 键重复 xian", False),
    ("z" * 65, "", "", "65 键无解串：空页无错", True),
    ("xi'an", "西安", "top1", "' 分隔 xi+an", False),
    ("ni'hao", "你好", "top1", "' 分隔 ni+hao", False),
    ("ni''hao", "你好", "top1", "重复分隔符 ni''hao", False),
    ("'nihao", "你好", "top1", "前导分隔符", False),
    ("nihao'", "你好", "top1", "尾随分隔符", False),
    ("''", "", "", "仅两个分隔符：空页", True),
    ("'", "", "", "仅一个分隔符：空页", True),
    ("ni'hao'", "你好", "top7", "首尾多余分隔符", False),
    ("xi'an'", "西安", "top1", "分隔符后尾随 '", False),
    ("'xian", "西安", "top1", "前导 ' 后 xian", False),
    ("NiHao", "你好", "top1", "大小写混合 NiHao", False),
    ("NIHAO", "你好", "top1", "全大写 NIHAO", False),
    ("nihAo", "你好", "top1", "大小写混合 nihAo", False),
    ("ni#hao", "你好", "top7", "内嵌 #", False),
    ("nihao1", "你好", "top7", "尾随数字", False),
    ("nihao?", "你好", "top7", "尾随问号", False),
    ("xian!", "西安", "top7", "尾随感叹号", False),
    ("../../", "", "", "路径样非法串：空页无错", True),
    ("ni'hao'ma", "你好吗", "top7", "' 分隔三音节", False),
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
    ap.add_argument("--cli", default=None)
    ap.add_argument("--data", default=None)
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
        raise SystemExit(f"找不到 engine-cli：{cli}")

    cases = [
        {"input": i, "expect": e, "require": r, "note": n, "empty": em}
        for (i, e, r, n, em) in ROWS
    ]
    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c15-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for k, c in enumerate(cases, 1):
        lines.append("\t".join([f"t{k:04d}", "C15", FULL, "default", c["input"], c["expect"], c["require"], c["note"]]))
    cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    r = subprocess.run(
        [cli, "batch", "--data", str(data), "--cases", str(cases_path), "--out", str(out_path), "--max-page", "2"],
        capture_output=True, text=True, encoding="utf-8",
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
    for k, c in enumerate(cases, 1):
        rec = out.get(f"t{k:04d}")
        texts = [x["text"] for x in (rec or {}).get("candidates", [])]
        ok = rec is not None and rec.get("error") is None
        if ok and c["empty"]:
            ok = texts == [] and rec.get("select0") is None
        if ok and c["expect"]:
            ok = check(texts, c["expect"], c["require"])
        if ok:
            passed.append(c)
        else:
            failed.append((c, texts[:3], None if rec is None else rec.get("error")))
    print("cases", len(cases), "passed", len(passed), "failed", len(failed))
    for c, t, er in failed:
        print("FAIL", repr(c["input"]), repr(c["expect"]), "→", t, "err=", er)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8", newline="")
    if "q-c15-" in existing:
        print("query.tsv already contains q-c15- cases; abort append")
        sys.exit(1)
    nl = "\r\n" if "\r\n" in existing else "\n"
    base = existing.rstrip("\r\n")
    rows = [
        "\t".join([f"q-c15-{i:04d}", "C15", FULL, "default", c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(base + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
