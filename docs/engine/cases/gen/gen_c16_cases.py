#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C16（标点）查询用例并追加到 query.tsv 的 C16 块。

口径见 docs/engine/bench-cases.md §2 C16 与 api-v0 §6：
- 输入为单字符键；`options` 只允许 `ascii_punct=0|1` 与 `full_shape=0|1`（均默认 false）；
- `expect` 为 `punct()` 返回的精确文本（None 时空页、expect 留空）；
- `caret` 由生成器核对：`engine-cli batch` 把 caret 写在 `candidates[0].comment`
  （`caret=<n>` / `caret=null`），replay 不读 caret；
- 覆盖半角表（默认）、全角表（`full_shape=1`）、全角回落（字母/数字/汉字不变）、
  ASCII 标点直通（`ascii_punct=1`）、两项同时开启时 ascii 优先、成对补全与光标、
  多字符/未知键返回 None；
- `full_shape=1` 下空格键返回 U+3000、`ascii_punct=1` 下空格直通为空格：空白串会被
  replay 的 `trim()` 视为“无期望”，因此 TSV 里 expect 留空（仅诊断），但生成器内部
  仍按精确字符断言（`--append` 前必须全过）；
- 宿主侧默认 `punct_map=91=「」;123=〔〕` 属宿主自定义映射（先于本函数查），不在
  引擎 `punct()` 用例内；C16 只锁引擎方案标点表行为。
- 跑 engine-cli batch 全部通过后才写回 query.tsv（已存在 `q-c16-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c16_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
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
NONE = None  # punct() 返回 None

# (options, key, expect, caret, note)
ROWS = [
    # ── 默认：half_shape 表 ─────────────────────────────────────────────
    ("default", ",", "，", None, "半角逗号 → 全角"),
    ("default", ".", "。", None, "半角句点 → 全角"),
    ("default", "?", "？", None, "半角问号 → 全角"),
    ("default", ";", "；", None, "半角分号 → 全角"),
    ("default", ":", "：", None, "半角冒号 → 全角"),
    ("default", "!", "！", None, "半角叹号 → 全角"),
    ("default", "\\", "、", None, "反斜杠 → 顿号"),
    ("default", "$", "¥", None, "默认表 $ → U+00A5 半角日元"),
    ("default", "^", "……", None, "^ → 省略号"),
    ("default", "_", "——", None, "_ → 破折号"),
    ("default", "-", "-", None, "连字符原样"),
    ("default", "~", "~", None, "波浪号原样"),
    ("default", "@", "@", None, "@ 原样"),
    ("default", "#", "#", None, "# 原样"),
    ("default", "%", "%", None, "% 原样"),
    ("default", "/", "/", None, "斜杠原样"),
    ("default", "*", "*", None, "* 默认原样"),
    ("default", "&", "&", None, "& 原样"),
    ("default", "+", "+", None, "+ 原样"),
    ("default", "=", "=", None, "= 原样"),
    ("default", "<", "《》", 1, "< → 《》成对补全，caret=1"),
    ("default", ">", "》", None, "> → 右书名号单字符"),
    ("default", "(", "（）", 1, "( → （）成对补全"),
    ("default", ")", "）", None, ") → 右圆括号单字符"),
    ("default", "[", "【】", 1, "[ → 【】成对补全（默认表非宿主 punct_map）"),
    ("default", "]", "】", None, "] → 右方头括号单字符"),
    ("default", "{", "「」", 1, "{ → 「」成对补全"),
    ("default", "}", "」", None, "} → 右直角引号单字符"),
    ("default", "'", "‘’", 1, "' 单引号成对（pair），caret=1"),
    ("default", '"', "“”", 1, '" 双引号成对（pair），caret=1'),
    ("default", "`", "·", None, "反引号 → 中点"),
    ("default", "|", "|", None, "竖线默认原样"),
    ("default", " ", NONE, None, "空格不在半角表：返回 None"),
    ("default", "a", NONE, None, "半角字母不在表：返回 None"),
    ("default", "Z", NONE, None, "大写字母不在表：返回 None"),
    ("default", "1", NONE, None, "半角数字不在表：返回 None"),
    ("default", "你", NONE, None, "非 ASCII 单字符不在表：返回 None"),
    ("default", "ab", NONE, None, "多字符键：直接返回 None"),
    # ── full_shape=1：full_shape 表 + 全角回落 ─────────────────────────
    ("full_shape=1", ",", "，", None, "全角表逗号"),
    ("full_shape=1", "<", "《》", 1, "全角表 < 首候选《 → 成对补全"),
    ("full_shape=1", ">", "》", None, "全角表 > 首候选《》右半单字符"),
    ("full_shape=1", "(", "（）", 1, "全角表 ( 成对补全"),
    ("full_shape=1", ")", "）", None, "全角表 ) 右半单字符"),
    ("full_shape=1", "[", "「」", 1, "全角表 [ 首候选「 → 成对补全"),
    ("full_shape=1", "]", "」", None, "全角表 ] 右半单字符"),
    ("full_shape=1", "{", "『』", 1, "全角表 { 首候选『 → 成对补全"),
    ("full_shape=1", "}", "』", None, "全角表 } 右半单字符"),
    ("full_shape=1", "'", "‘’", 1, "全角表单引号成对"),
    ("full_shape=1", '"', "“”", 1, "全角表双引号成对"),
    ("full_shape=1", "$", "￥", None, "全角表 $ → U+FFE5 全角日元"),
    ("full_shape=1", "@", "＠", None, "全角表 @ → 全角"),
    ("full_shape=1", "#", "＃", None, "全角表 # → 全角"),
    ("full_shape=1", "%", "％", None, "全角表 % → 全角"),
    ("full_shape=1", "*", "＊", None, "全角表 * → 全角"),
    ("full_shape=1", "&", "＆", None, "全角表 & → 全角"),
    ("full_shape=1", "-", "－", None, "全角表 - → 全角"),
    ("full_shape=1", "+", "＋", None, "全角表 + → 全角"),
    ("full_shape=1", "=", "＝", None, "全角表 = → 全角"),
    ("full_shape=1", "~", "～", None, "全角表 ~ → 全角"),
    ("full_shape=1", "`", "｀", None, "全角表 ` → 全角"),
    ("full_shape=1", "|", "·", None, "全角表 | → 中点"),
    ("full_shape=1", "/", "／", None, "全角表 / → 全角"),
    ("full_shape=1", "\\", "、", None, "全角表反斜杠 → 顿号"),
    ("full_shape=1", "^", "……", None, "全角表 ^ → 省略号"),
    ("full_shape=1", "_", "——", None, "全角表 _ → 破折号"),
    ("full_shape=1", "a", "ａ", None, "全角回落：字母 a + 0xFEE0"),
    ("full_shape=1", "Z", "Ｚ", None, "全角回落：大写字母 Z"),
    ("full_shape=1", "1", "１", None, "全角回落：数字 1"),
    ("full_shape=1", "你", "你", None, "全角回落：非 ASCII 原样"),
    ("full_shape=1", " ", "\u3000", None, "全角回落：空格 → U+3000（空白期望不计门槛，生成器精确断言）"),
    ("full_shape=1", "ab", NONE, None, "多字符键：全角下仍返回 None"),
    # ── ascii_punct=1：原样直通，不查表 ─────────────────────────────────
    ("ascii_punct=1", ",", ",", None, "ASCII 标点：逗号直通"),
    ("ascii_punct=1", ".", ".", None, "ASCII 标点：句点直通"),
    ("ascii_punct=1", "?", "?", None, "ASCII 标点：问号直通"),
    ("ascii_punct=1", ";", ";", None, "ASCII 标点：分号直通"),
    ("ascii_punct=1", ":", ":", None, "ASCII 标点：冒号直通"),
    ("ascii_punct=1", "<", "<", None, "ASCII 标点：< 不补全"),
    ("ascii_punct=1", "[", "[", None, "ASCII 标点：[ 不补全"),
    ("ascii_punct=1", "{", "{", None, "ASCII 标点：{ 不补全"),
    ("ascii_punct=1", "(", "(", None, "ASCII 标点：( 不补全"),
    ("ascii_punct=1", "'", "'", None, "ASCII 标点：单引号直通"),
    ("ascii_punct=1", '"', '"', None, "ASCII 标点：双引号直通"),
    ("ascii_punct=1", "\\", "\\", None, "ASCII 标点：反斜杠直通"),
    ("ascii_punct=1", "$", "$", None, "ASCII 标点：$ 直通（非 ¥）"),
    ("ascii_punct=1", "^", "^", None, "ASCII 标点：^ 直通"),
    ("ascii_punct=1", "_", "_", None, "ASCII 标点：_ 直通"),
    ("ascii_punct=1", "@", "@", None, "@ 直通"),
    ("ascii_punct=1", "#", "#", None, "# 直通"),
    ("ascii_punct=1", "|", "|", None, "| 直通"),
    ("ascii_punct=1", "~", "~", None, "~ 直通"),
    ("ascii_punct=1", "a", "a", None, "字母 a 直通"),
    ("ascii_punct=1", "1", "1", None, "数字 1 直通"),
    ("ascii_punct=1", "你", "你", None, "单字符非 ASCII 也按原样返回"),
    ("ascii_punct=1", " ", " ", None, "空格直通为半角空格（空白期望不计门槛，生成器精确断言）"),
    ("ascii_punct=1", "ab", NONE, None, "多字符键在 ascii 判定前已拒绝"),
    # ── 两项同时开启：ascii_punct 优先 ─────────────────────────────────
    ("full_shape=1;ascii_punct=1", ",", ",", None, "ascii 优先于 full_shape：逗号直通"),
    ("full_shape=1;ascii_punct=1", "a", "a", None, "ascii 优先：字母不全角化"),
    ("full_shape=1;ascii_punct=1", "<", "<", None, "ascii 优先：< 不补全"),
    ("full_shape=1;ascii_punct=1", "'", "'", None, "ascii 优先：单引号不成对"),
    ("full_shape=1;ascii_punct=1", " ", " ", None, "ascii 优先：空格直通半角（空白期望不计门槛）"),
]


def to_tsv_fields(options, key, expect, caret, note):
    """转为 query.tsv 的 (expect, require, note)。

    空白串会被 replay 的 trim() 判为“无期望”，且 `|` 是 replay 的多期望分隔符，
    这两种情况在 TSV 里 expect 留空、require 留空（仅诊断，精确文本由本生成器实跑断言）；
    其余期望写精确文本，require 统一 top1（单候选仅一项）。
    """
    if expect is None or expect.strip() == "" or "|" in expect:
        return "", "", note
    return expect, "top1", note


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

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c16-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for k, (options, key, expect, caret, note) in enumerate(ROWS, 1):
        et, rq, nt = to_tsv_fields(options, key, expect, caret, note)
        lines.append("\t".join([f"t{k:04d}", "C16", FULL, options, key, et, rq, nt]))
    cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")

    r = subprocess.run(
        [cli, "batch", "--data", str(data), "--cases", str(cases_path), "--out", str(out_path), "--max-page", "1"],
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
    for k, row in enumerate(ROWS, 1):
        options, key, expect, caret, note = row
        rec = out.get(f"t{k:04d}")
        want_caret = "caret=null" if caret is None else f"caret={caret}"
        ok = rec is not None and rec.get("error") is None and rec.get("select0") is None
        got = None
        if ok:
            texts = rec.get("texts", [])
            cands = rec.get("candidates", [])
            if expect is None:
                # 多字符键（如 ab）在内核正常会话里可能命中不完整拼音前缀（啊/阿爸…），
                # 但 punct() 仍必须返回 null：只要求候选流不含 punct 来源项。
                if len(expect_key := key) > 1:
                    ok = all(c.get("source") != "punct" for c in cands)
                else:
                    ok = texts == [] and cands == []
                got = None
            else:
                c0 = cands[0] if cands else {}
                ok = (
                    texts == [expect]
                    and len(cands) == 1
                    and c0.get("text") == expect
                    and c0.get("source") == "punct"
                    and c0.get("kind") == "symbol"
                    and c0.get("comment") == want_caret
                )
                got = (texts[:1], c0.get("comment"))
        if ok:
            passed.append(row)
        else:
            failed.append((row, got, None if rec is None else rec.get("error")))
    print("cases", len(ROWS), "passed", len(passed), "failed", len(failed))
    for row, got, er in failed:
        print("FAIL", row[0], repr(row[1]), "expect", repr(row[2]), "caret", row[3], "→", got, "err=", er)
    if failed:
        sys.exit(1)

    n_pair = sum(1 for r in ROWS if r[3] is not None)
    n_none = sum(1 for r in ROWS if r[2] is None)
    print(f"覆盖：{len(ROWS)} 条（成对补全 {n_pair}，None 返回 {n_none}，"
          f"default {sum(1 for r in ROWS if r[0]=='default')}，"
          f"full_shape {sum(1 for r in ROWS if r[0]=='full_shape=1')}，"
          f"ascii {sum(1 for r in ROWS if 'ascii_punct=1' in r[0] and ';' not in r[0])}，"
          f"双开 {sum(1 for r in ROWS if ';' in r[0])}）")

    if not args.append:
        print("dry run; pass --append to append to query.tsv")
        return
    existing = QUERY.read_text(encoding="utf-8", newline="")
    if "q-c16-" in existing:
        print("query.tsv already contains q-c16- cases; abort append")
        sys.exit(1)
    nl = "\r\n" if "\r\n" in existing else "\n"
    base = existing.rstrip("\r\n")
    rows = []
    for i, row in enumerate(passed, 1):
        options, key, expect, caret, note = row
        et, rq, nt = to_tsv_fields(options, key, expect, caret, note)
        rows.append("\t".join([f"q-c16-{i:04d}", "C16", FULL, options, key, et, rq, nt]))
    QUERY.write_text(base + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
