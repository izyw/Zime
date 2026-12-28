#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""由 rime 双拼方案（自然码 / 微软 / 小鹤）的 speller/algebra 推导键位表，
并生成 engine-core 内置表 pinyin/dp_tables.rs（P2）。

用法：
  python engine/scripts/gen_double_pinyin.py [--shared <rime/shared>] [--out <dp_tables.rs>]

规则按 algebra 顺序逐条重写：xform/derive 为 regex 替换（$1..$9 组引用），xlit 为字符替换，
erase 为删除（本表里只用于 `^xx$`，不影响 414 合法音节）。derive 与 xform 在本推导中都取
“替换后的串”（rime 的拼写集合同时保留原串，原串等价于全拼写法，不影响标准双拼键位）。
"""
import argparse
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SYLLABLES_RS = os.path.join(HERE, "..", "crates", "engine-core", "src", "pinyin", "syllables.rs")
DEFAULT_OUT = os.path.join(HERE, "..", "crates", "engine-core", "src", "pinyin", "dp_tables.rs")
DEFAULT_SHARED = r"C:/Program Files/Zime/rime/shared"

SCHEMES = [
    ("ZIRAN", "double_pinyin.schema.yaml"),
    ("MS", "double_pinyin_mspy.schema.yaml"),
    ("XIAOHE", "double_pinyin_flypy.schema.yaml"),
]
# 三套方案里唯一允许的同码冲突（rime 同样如此：打 lo 同时出 lo 与 luo 的音节）
ALLOWED_CONFLICTS = {frozenset({"lo", "luo"})}


def load_syllables():
    txt = open(SYLLABLES_RS, encoding="utf-8").read()
    m = re.search(r"pub const SYLLABLES: &\[&str\] = &\[(.*?)\];", txt, re.S)
    if not m:
        raise SystemExit("无法在 syllables.rs 找到 SYLLABLES")
    return re.findall(r'"([a-z]+)"', m.group(1))


def load_rules(path):
    lines = open(path, encoding="utf-8").read().splitlines()
    start = None
    for i, l in enumerate(lines):
        if l == "  algebra:":
            start = i + 1
            break
    if start is None:
        raise SystemExit("找不到 algebra: " + path)
    rules = []
    for l in lines[start:]:
        st = l.strip()
        if st == "" or st.startswith("#"):
            continue
        m = re.match(r"^    - (.+)$", l)
        if not m:
            break
        parts = m.group(1).strip().split("/")
        op = parts[0]
        pat = parts[1] if len(parts) > 1 else ""
        rep = parts[2] if len(parts) > 2 else ""
        rules.append((op, pat, rep))
    return rules


def repl_func(rep, m):
    def f(g):
        idx = int(g.group(1))
        if idx > m.re.groups:
            return ""
        return m.group(idx) or ""
    return re.sub(r"\$(\d)", f, rep)


def apply_rules(rules, s):
    for op, pat, rep in rules:
        if op == "erase":
            if re.fullmatch(pat, s):
                return None
            continue
        if op == "derive" and any(ord(c) >= 0x2460 for c in pat):
            # rime derive 保留原串并追加变换串；pat 含键位占位符（圈号）时是“兼容额外码”
            # （微软 `derive/Ⓣ$/Ⓥ/`：ue 标准在 t 键，v 只是额外可打的码），标准码取原串。
            continue
        if op in ("xform", "derive"):
            s2, n = re.subn(pat, lambda m: repl_func(rep, m), s)
            if n:
                s = s2
            continue
        if op == "xlit":
            mp = dict(zip(list(pat), list(rep)))
            s = "".join(mp.get(c, c) for c in s)
            continue
        raise SystemExit("未知 algebra 操作: " + op)
    return s


def compute(syls, shared):
    tables = {}
    for name, fn in SCHEMES:
        rules = load_rules(os.path.join(shared, fn))
        codes = []
        for s in syls:
            code = apply_rules(rules, s)
            if code is None or not re.fullmatch(r"[a-z;]{2}", code):
                raise SystemExit("%s: 音节 %s 得到非法码 %r" % (name, s, code))
            codes.append(code)
        rev = {}
        for s, c in zip(syls, codes):
            rev.setdefault(c, []).append(s)
        for c, ss in rev.items():
            if len(ss) > 1 and frozenset(ss) not in ALLOWED_CONFLICTS:
                raise SystemExit("%s: 码 %s 冲突: %s" % (name, c, ss))
        tables[name] = codes
    return tables


def render(syls, tables):
    out = []
    out.append("//! 双拼键位表（P2 生成，勿手改）。")
    out.append("//!")
    out.append("//! 生成：`python engine/scripts/gen_double_pinyin.py`；")
    out.append("//! 数据来源：rime-ice `shared/double_pinyin{,_mspy,_flypy}.schema.yaml` 的 `speller/algebra`。")
    out.append("//! 每个数组下标与 `SYLLABLES` 一一对应，元素为两键码（mspy 的 ing 为 `;`）。")
    out.append("//! 三套方案均存在唯一同码：`lo` 与 `luo`（`lo` 码同时对应两音节，解码层按多路径处理）。")
    out.append("")
    out.append("pub const SYLLABLE_TOTAL: usize = %d;" % len(syls))
    out.append("")
    for name, _ in SCHEMES:
        out.append("pub const %s: [&str; SYLLABLE_TOTAL] = [" % name)
        codes = tables[name]
        for i in range(0, len(codes), 16):
            row = ", ".join('"%s"' % c for c in codes[i:i + 16])
            out.append("    " + row + ",")
        out.append("];")
        out.append("")
    return "\n".join(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--shared", default=DEFAULT_SHARED)
    ap.add_argument("--out", default=DEFAULT_OUT)
    args = ap.parse_args()
    syls = load_syllables()
    if len(syls) != 414:
        raise SystemExit("音节数不是 414: %d" % len(syls))
    tables = compute(syls, args.shared)
    text = render(syls, tables)
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    for name, _ in SCHEMES:
        print("%s: %d 条，示例: a=%s, zhuang=%s, ying=%s" % (
            name, len(tables[name]),
            tables[name][syls.index("a")], tables[name][syls.index("zhuang")], tables[name][syls.index("ying")]))
    print("written:", os.path.abspath(args.out))


if __name__ == "__main__":
    main()
