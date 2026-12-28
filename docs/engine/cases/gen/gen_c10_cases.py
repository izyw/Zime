#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C10（符号 / Emoji / v 面板）查询用例并追加到 query.tsv 的 C10 块。

数据源（全部经 engine-compiler 编进产物，见 engine-core/src/symbols.rs）：
- engine/assets/symbols/symbols.tsv：精确符号码 49 组（顺序即候选顺序）；
- 宿主 symbols.rs 的 is_emoji_text 判定（0x1F000..=0x1FAFF、0x2600..=0x27BF 等）
  决定默认（emoji=false）时哪些候选被过滤；
- rime shared/opencc/emoji.txt：词 →「词 + 空格 + emoji」映射（4857 条）。

生成的用例（全部经引擎实测通过后才写入 query.tsv）：
- 每个精确符号组 2 条：`default` 期望表内首个非表情项 top1（纯表情组写 `!<首项>` top7 负向）
  + `emoji=1` 期望表内首项 top1；
- 常用词 2 条：`emoji=1` 期望「词 emoji」top7 + `default` 期望原词 top7。

期望由数据表推导（不读引擎输出倒推），再跑 `engine-cli batch` 校验通过；`--append` 才写
query.tsv（已存在 `q-c10-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c10_cases.py [--append] [--cli <engine-cli>] [--data <dir>] [--shared <rime-shared>]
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
SYMBOLS_TSV = ENGINE / "assets" / "symbols" / "symbols.tsv"
DEFAULT_SHARED = pathlib.Path(r"C:/Program Files/Zime/rime/shared")
DEFAULT_CLI = ENGINE / "target" / "release" / "engine-cli.exe"  # 或 CARGO_TARGET_DIR
HEADER = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"

# 覆盖 emoji / 非 emoji / 多表情附带 / 较长词，均按全拼拼音（与 emoji.txt 中文键对应）。
WORDS = [
    ("微笑", "weixiao"),
    ("开心", "kaixin"),
    ("哈哈", "haha"),
    ("你好", "nihao"),
    ("再见", "zaijian"),
    ("谢谢", "xiexie"),
    ("加油", "jiayou"),
    ("爱心", "aixin"),
    ("玫瑰", "meigui"),
    ("太阳", "taiyang"),
    ("月亮", "yueliang"),
    ("星星", "xingxing"),
    ("礼物", "liwu"),
    ("蛋糕", "dangao"),
    ("咖啡", "kafei"),
    ("苹果", "pingguo"),
    ("飞机", "feiji"),
    ("跑步", "paobu"),
    ("睡觉", "shuijiao"),
]


def is_emoji_text(s: str) -> bool:
    for ch in s:
        u = ord(ch)
        if 0x1F000 <= u <= 0x1FAFF or 0x2600 <= u <= 0x27BF:
            return True
        if u in (0x2B50, 0x2B55, 0x2B06, 0x2B07, 0xFE0F, 0x20E3, 0x200D):
            return True
    return False


def read_groups():
    groups = []
    for line in SYMBOLS_TSV.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        cols = line.split("\t")
        code = cols[0].strip()
        items = [c.strip() for c in cols[1:] if c.strip()]
        if cols and items:
            groups.append((code, items))
    return groups


def read_emoji(shared: pathlib.Path):
    path = shared / "opencc" / "emoji.txt"
    m = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) == 2:
            m[parts[0].strip()] = parts[1].strip()
    return m


def check(cand_texts, expect, require):
    negs = [e[1:] for e in expect if e.startswith("!")]
    pos = [e for e in expect if not e.startswith("!")]
    top1 = cand_texts[:1]
    top7 = cand_texts[:7]
    clean1 = not (top1 and top1[0] in negs)
    clean7 = not any(t in negs for t in top7)
    top1_hit = bool(expect) and clean1 and (not pos or (bool(top1) and top1[0] in pos))
    top7_hit = bool(expect) and clean7 and (not pos or any(t in pos for t in top7))
    return top1_hit if require == "top1" else top7_hit


def build_cases(groups, emoji_map):
    cases = []

    def add(options, inp, expect, require, note):
        cases.append(
            {
                "schema": "pinyin.full",
                "options": options,
                "input": inp,
                "expect": expect,
                "require": require,
                "note": note,
            }
        )

    for code, items in groups:
        visible = [t for t in items if not is_emoji_text(t)]
        if visible:
            add("default", code, visible[0], "top1", "symbols-default")
        else:
            add("default", code, "!" + items[0], "top7", "symbols-default-filter-emoji")
        add("emoji=1", code, items[0], "top1", "symbols-emoji-on")

    for w, py in WORDS:
        if w not in emoji_map:
            print("skip word not in emoji.txt:", w)
            continue
        add("emoji=1", py, emoji_map[w], "top7", "emoji-attach")
        add("default", py, w, "top7", "emoji-off-word")
    return cases


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--append", action="store_true", help="校验通过后追加到 query.tsv")
    ap.add_argument("--cli", default=None, help="engine-cli 路径（默认在 target/release 或 CARGO_TARGET_DIR）")
    ap.add_argument("--data", default=None, help="编译产物目录（默认 engine/data 或 ZIME_ENGINE_DATA）")
    ap.add_argument("--shared", default=str(DEFAULT_SHARED), help="rime shared 目录（提供 opencc/emoji.txt）")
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

    groups = read_groups()
    emoji_map = read_emoji(pathlib.Path(args.shared))
    cases = build_cases(groups, emoji_map)
    print("generated", len(cases), "candidate cases from", len(groups), "symbol groups")

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c10-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for i, c in enumerate(cases, 1):
        lines.append(
            "\t".join([f"t{i:04d}", "C10", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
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
        if rec is not None and check(texts, [c["expect"]], c["require"]):
            passed.append(c)
        else:
            failed.append((c, texts[:7]))
    print("cases", len(cases), "passed", len(passed), "failed", len(failed))
    by_note = {}
    for c in passed:
        by_note[c["note"]] = by_note.get(c["note"], 0) + 1
    print("passed by note:", by_note)
    for c, t in failed[:40]:
        print("FAIL", c["options"], c["input"], c["expect"], c["require"], t)
    if failed:
        sys.exit(1)

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8")
    if "q-c10-" in existing:
        print("query.tsv already contains q-c10- cases; abort append")
        sys.exit(1)
    if existing.endswith("\r\n"):
        existing = existing[:-2]
    elif existing.endswith("\n"):
        existing = existing[:-1]
    rows = [
        "\t".join([f"q-c10-{i:04d}", "C10", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(existing + "\r\n" + "\r\n".join(rows) + "\r\n", encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
