#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C6（自动纠错）查询用例并追加到 query.tsv 的 C6 块。

口径见 docs/engine/api-v0.md §7.4 与 engine-core/src/correction.rs（移植宿主 correct.rs）：
- 只对「原拼写本身不是合法拼音」的明确手误纠正，且仅在全拼方案、无拼音切分、
  日期/符号/英文/简拼候选皆未命中时兜底（不压过正常输入）；
- 纯规则去冗：相邻重复字母消掉后成合法拼音直接采用（baiidu → baidu、zhonggguo → 中国）；
- 换位/删多余字母：枚举相邻字母对调与（长度 ≥5 时）删一个字母得到的合法拼音，
  探测各自首候选分，取最高且 ≥ 4×SCALE 的一个（shejih → 设计、beijign → 北京）；
- 原串合法（jiucuo、caijian、badiu、faan 等）一律不改写；
- 选项 correction=0 关闭纠错（非前缀形状手误输入为空页）；不完整拼音前缀（如 shejih→设计）
  属词典前缀分支，不依赖纠错开关；双拼三方案不启用纠错与不完整前缀；
- 纠错候选同样可叠加简繁转换，学习按纠正后的规范读音记码。

期望值为按真实数据探查后固定的定值；跑 engine-cli batch 全部通过后才写回 query.tsv
（已存在 `q-c6-` 时拒绝重复追加）。

用法：
  python docs/engine/cases/gen/gen_c6_cases.py [--append] [--cli <engine-cli>] [--data <dir>]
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
    # ---- A. 去冗：相邻重复字母消掉后成为合法拼音（纯规则，不探测） ----
    (FULL, "default", "baiidu", "百度", "top1", "去冗：baiidu → baidu"),
    (FULL, "default", "baiidu", "拜读", "top7", "去冗后候选流与 baidu 一致"),
    (FULL, "default", "baiduu", "百度", "top1", "去冗：尾部重复字母"),
    (FULL, "default", "zhonggguo", "中国", "top1", "去冗：g 重复"),
    (FULL, "default", "beijjing", "北京", "top1", "去冗：j 重复"),
    (FULL, "default", "shoujjii", "手机", "top1", "去冗：两处重复"),
    (FULL, "default", "shejjii", "设计", "top1", "去冗：两处重复"),
    (FULL, "default", "renmmin", "人民", "top1", "去冗：m 重复"),
    (FULL, "default", "kaixinn", "开心", "top1", "去冗：n 重复"),
    (FULL, "default", "dajjia", "大家", "top1", "去冗：j 重复"),
    (FULL, "default", "woshii", "我是", "top1", "去冗：i 重复"),
    (FULL, "default", "gongzuuo", "工作", "top1", "去冗：u 重复"),
    (FULL, "default", "laoshii", "老师", "top1", "去冗：i 重复"),
    (FULL, "default", "shoouji", "手机", "top1", "去冗：o 重复"),
    (FULL, "default", "shennme", "什么", "top1", "去冗：n 重复"),
    (FULL, "default", "pengyouu", "朋友", "top1", "去冗：u 重复"),
    (FULL, "default", "xuexii", "学习", "top1", "去冗：i 重复"),
    (FULL, "default", "zaijiann", "再见", "top1", "去冗：n 重复"),
    (FULL, "default", "zhuangtaii", "状态", "top1", "去冗：i 重复"),
    (FULL, "default", "tamenn", "他们", "top1", "去冗：n 重复"),
    # ---- B. 换位 / 删多余字母：探测各合法候选，取首候选分最高且够常见者 ----
    (FULL, "default", "shejih", "设计", "top1", "删多余 h：shejih → sheji"),
    (FULL, "default", "shejih", "涉及", "top7", "纠正后候选流与 sheji 一致"),
    (FULL, "default", "zhuangtail", "状态", "top1", "删多余 l：zhuangtail → zhuangtai"),
    (FULL, "default", "beijign", "北京", "top1", "相邻换位：beijign → beijing"),
    (FULL, "default", "beijigng", "北京", "top1", "删多余 g：beijigng → beijing"),
    (FULL, "default", "nihkao", "你好", "top1", "删多余 k：nihkao → nihao"),
    (FULL, "default", "xuexig", "学习", "top1", "删多余 g：xuexig → xuexi"),
    (FULL, "default", "laoshih", "老师", "top1", "删多余 h：laoshih → laoshi"),
    (FULL, "default", "zhonguguo", "中国", "top1", "相邻换位：zhonguguo → zhongguo"),
    (FULL, "default", "shenem", "什么", "top1", "相邻换位：shenem → shenme"),
    (FULL, "default", "zaijjian", "再见", "top1", "删多余 j：zaijjian → zaijian"),
    (FULL, "default", "zhonggguorenmin", "中国人民", "top1", "长串去冗：gg 重复"),
    (FULL, "default", "zhongguorrenmin", "中国人民", "top1", "长串去冗：r 重复"),
    # ---- C. 负例：合法拼音绝不被改写（负向 !词 确认没被「纠」成别的词） ----
    (FULL, "default", "jiucuo", "纠错", "top1", "合法输入 jiucuo 不动"),
    (FULL, "default", "jiucuo", "!举措", "top7", "负向：jiucuo 不得被纠成举措"),
    (FULL, "default", "caijian", "裁剪", "top1", "合法输入 caijian 不动"),
    (FULL, "default", "duicheng", "堆成", "top1", "合法输入 duicheng 不动"),
    (FULL, "default", "shejigao", "设计稿", "top1", "合法输入 shejigao 不动"),
    (FULL, "default", "faan", "法案", "top1", "跨音节重复 fa+an 不当作手误"),
    (FULL, "default", "benneng", "本能", "top1", "跨音节重复 ben+neng 不当作手误"),
    (FULL, "default", "baidu", "百度", "top1", "正确拼写 baidu 正常候选"),
    (FULL, "default", "sheji", "设计", "top1", "正确拼写 sheji 正常候选"),
    (FULL, "default", "zhuangtai", "状态", "top1", "正确拼写 zhuangtai 正常候选"),
    (FULL, "default", "badiu", "把", "top1", "badiu 合法（ba+diu），不纠成百度"),
    (FULL, "default", "badiu", "!百度", "top1", "负向：badiu 前 1 不得是百度"),
    (FULL, "default", "yinhao", "“”", "top1", "符号码优先，不参与纠错"),
    (FULL, "default", "kuohao", "（）", "top1", "符号码优先，不参与纠错"),
    # ---- D. 优先级：纠错是兜底，不压过简拼 / 英文 / 日期 / 符号 ----
    (FULL, "default", "zhg", "这个", "top1", "简拼优先，不参与纠错"),
    (FULL, "default", "zhg", "!设计", "top1", "负向：zhg 前 1 不得被纠成设计"),
    (FULL, "default", "shh", "时候", "top1", "简拼优先，不参与纠错"),
    (FULL, "default", "zhrmghg", "中华人民共和国", "top1", "长串简拼优先"),
    (FULL, "default", "hello", "hello", "top1", "英文精确优先"),
    (FULL, "default", "github", "GitHub", "top1", "英文精确优先"),
    (FULL, "default", "ok", "OK", "top1", "英文精确优先"),
    (FULL, "default", "dacall", "打call", "top1", "中英混输优先"),
    (FULL, "default", "xguang", "X光", "top1", "中英混输优先"),
    (FULL, "default", "si", "④", "top1", "精确符号码优先"),
    (FULL, "default", "rq", "日期", "top1", "无时间上下文简拼兜底普通词（非纠错）"),
    # ---- E. 开关：correction=0 关闭纠错 ----
    (FULL, "correction=0", "baiidu", "!百度", "top1", "关闭纠错：去冗不生效（空页）"),
    (FULL, "correction=0", "shejih", "设计", "top1", "关闭纠错仍出不完整前缀 she+ji（非纠错）"),
    (FULL, "correction=0", "zhuangtail", "状态", "top1", "关闭纠错仍出不完整前缀 zhuang+tai"),
    (FULL, "correction=0", "beijign", "!北京", "top1", "关闭纠错：空页"),
    (FULL, "correction=0", "kaixinn", "开心", "top1", "关闭纠错仍出不完整前缀 kai+xi+n*"),
    (FULL, "correction=0", "baidu", "百度", "top1", "关闭纠错不影响正常拼写"),
    (FULL, "correction=0", "zhg", "这个", "top1", "关闭纠错不影响简拼"),
    # ---- F. 双拼三方案：纠错仅全拼启用，双拼键位下不纠错 ----
    ("pinyin.double.ziran", "default", "baiidu", "!百度", "top1", "自然码不纠错"),
    ("pinyin.double.ziran", "default", "shejih", "!设计", "top1", "自然码 shejih 为空页"),
    ("pinyin.double.ziran", "default", "beijign", "!北京", "top1", "自然码不纠错"),
    ("pinyin.double.ziran", "default", "zhuangtail", "!状态", "top1", "自然码不纠错"),
    ("pinyin.double.ziran", "default", "vsgo", "中国", "top1", "自然码正常输入不受影响"),
    ("pinyin.double.ms", "default", "baiidu", "!百度", "top1", "微软不纠错"),
    ("pinyin.double.ms", "default", "shejih", "!设计", "top1", "微软 shejih 为空页"),
    ("pinyin.double.xiaohe", "default", "baiidu", "!百度", "top1", "小鹤不纠错"),
    ("pinyin.double.xiaohe", "default", "beijign", "!北京", "top1", "小鹤不纠错"),
    # ---- G. 叠加：纠错 + 简繁转换 ----
    (FULL, "traditional=1", "shejih", "設計", "top1", "纠错+简繁：设计 → 設計"),
    (FULL, "correction=1", "shejih", "设计", "top1", "显式开启纠错（与默认一致）"),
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
    ap.add_argument("--allow-duplicate", action="store_true", help="忽略 query.tsv 中已有 q-c6- 的情况（仅自检用）")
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

    tmpdir = pathlib.Path(tempfile.mkdtemp(prefix="gen-c6-"))
    cases_path = tmpdir / "cases.tsv"
    out_path = tmpdir / "out.jsonl"
    lines = [HEADER]
    for i, c in enumerate(cases, 1):
        lines.append(
            "\t".join([f"t{i:04d}", "C6", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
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
    if "q-c6-" in existing and not args.allow_duplicate:
        print("query.tsv already contains q-c6- cases; abort append")
        sys.exit(1)
    nl = "\r\n" if "\r\n" in existing else "\n"
    existing = existing.rstrip("\r\n")
    rows = [
        "\t".join([f"q-c6-{i:04d}", "C6", c["schema"], c["options"], c["input"], c["expect"], c["require"], c["note"]])
        for i, c in enumerate(passed, 1)
    ]
    QUERY.write_text(existing + nl + nl.join(rows) + nl, encoding="utf-8", newline="")
    print("appended", len(rows), "cases to", QUERY)


if __name__ == "__main__":
    main()
