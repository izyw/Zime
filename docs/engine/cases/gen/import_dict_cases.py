#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""P0 语料盘点：把 zime-bench 的 DICT_CASES 种子导入 docs/engine/cases/query.tsv 的 C1 类。

来源：crates/zime-bench/src/main.rs 中 `const DICT_CASES: &[(&str, &str)] = &[ ... ];`
输出：docs/engine/cases/query.tsv（覆盖写；C1 部分由本脚本负责，后续其他类别追加时改按 id 合并）。

用法：python docs/engine/cases/gen/import_dict_cases.py
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[4]  # zime/
SRC = ROOT / "crates" / "zime-bench" / "src" / "main.rs"
OUT = ROOT / "docs" / "engine" / "cases" / "query.tsv"

HEADER = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"


def main() -> int:
    text = SRC.read_text(encoding="utf-8")
    m = re.search(r"const DICT_CASES: &\[\(&str, &str\)\] = &\[(.*?)\n\];", text, re.S)
    if not m:
        print("找不到 DICT_CASES", file=sys.stderr)
        return 1
    body = m.group(1)
    cut = body.find("// 整句")
    if cut < 0:
        cut = len(body)
    pairs_c1 = re.findall(r'\("([^"]*)",\s*"([^"]*)"\)', body[:cut])
    pairs_c2 = re.findall(r'\("([^"]*)",\s*"([^"]*)"\)', body[cut:])
    if not pairs_c1:
        print("DICT_CASES 解析为空", file=sys.stderr)
        return 1

    # 保留已有的非 C1 行（其他类别主键不冲突时才追加；P0 首版文件只有 C1）
    old_rows = []
    if OUT.is_file():
        for line in OUT.read_text(encoding="utf-8").splitlines():
            if not line or line.startswith("#") or line.startswith("id\t"):
                continue
            cols = line.split("\t")
            if len(cols) >= 2 and cols[1] not in ("C1", "C2"):
                old_rows.append(line)

    rows = []

    def add(pairs, cat, require, prefix):
        for i, (py, want) in enumerate(pairs, 1):
            if "\t" in py or "\t" in want or "\n" in py or "\n" in want:
                print(f"跳过含控制字符的条目：{py!r} {want!r}", file=sys.stderr)
                continue
            rows.append(
                f"{prefix}{i:04d}\t{cat}\tpinyin.full\tdefault\t{py}\t{want}\t{require}\tzime-bench DICT_CASES 种子"
            )

    add(pairs_c1, "C1", "top7", "q-c1-")
    add(pairs_c2, "C2", "top1", "q-c2-")

    OUT.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "# 查询类用例（格式见 docs/engine/bench-cases.md §1.1）",
        "# P0 首版：C1 = zime-bench DICT_CASES 种子导入；其余类别待盘点补充",
        HEADER,
        *rows,
        *old_rows,
    ]
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"写入 {OUT}：C1 {len(pairs_c1)} + C2 {len(pairs_c2)} 条，保留其他类别 {len(old_rows)} 条")
    return 0


if __name__ == "__main__":
    sys.exit(main())
