#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C5 模糊音用例（8 组 × 开/关）并追加/更新 query.tsv 的 C5 块。

规则（与 engine-core/src/pinyin/fuzzy.rs、现版宿主 FuzzyFold 的归一化折叠一致）：
- 声母：zh-z、ch-c、sh-s、n-l、f-h
- 韵母：an-ang、en-eng、in-ing
候选来源：query.tsv 现有 C1 用例（默认选项、单一期望、全拼输入且可唯一切分为最小音节数、
字数 == 音节数）。对每个词逐音节按组规则替换为“伙伴音节”，生成：
- 正例：options=fuzzy=<组>，期望原词，require=top1；
- 负例：options=default，expect=!<原词>（关闭模糊不得命中该词）。

`--check <engine-cli> --data <dir>`：用当前引擎跑候选池，只保留正例 top1 命中 / 负例不踩禁词的条目
（剔除切分歧义或被更高频精确词压过的样本）；不带该参数时直接输出全部候选（可能含歧义样本）。

用法：
  python docs/engine/cases/gen/gen_fuzzy_cases.py [--check <engine-cli> --data <data-dir>] [--per-group 8] [--neg-per-group 4]
"""
import argparse
import json
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[4]  # zime/
CASES = ROOT / "docs" / "engine" / "cases"
QUERY = CASES / "query.tsv"
SYL_RS = ROOT / "engine" / "crates" / "engine-core" / "src" / "pinyin" / "syllables.rs"

GROUPS = ["zh-z", "ch-c", "sh-s", "n-l", "f-h", "an-ang", "en-eng", "in-ing"]
HEADER = "id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"


def load_syllables():
    text = SYL_RS.read_text(encoding="utf-8")
    m = re.search(r"pub const SYLLABLES: &\[&str\] = &\[(.*?)\];", text, re.S)
    if not m:
        raise SystemExit("解析 syllables.rs 失败")
    syls = re.findall(r'"([a-z]+)"', m.group(1))
    if len(syls) < 300 or syls != sorted(syls):
        raise SystemExit("syllables.rs 音节表异常")
    return set(syls)


def partner(s, group, syls):
    """返回 s 在 group 下的伙伴音节（不存在或等于自身返回 None）。"""
    if group == "zh-z":
        if s.startswith("zh"):
            t = "z" + s[2:]
        elif s.startswith("z"):
            t = "zh" + s[1:]
        else:
            return None
    elif group == "ch-c":
        if s.startswith("ch"):
            t = "c" + s[2:]
        elif s.startswith("c"):
            t = "ch" + s[1:]
        else:
            return None
    elif group == "sh-s":
        if s.startswith("sh"):
            t = "s" + s[2:]
        elif s.startswith("s"):
            t = "sh" + s[1:]
        else:
            return None
    elif group == "n-l":
        if s.startswith("n"):
            t = "l" + s[1:]
        elif s.startswith("l"):
            t = "n" + s[1:]
        else:
            return None
    elif group == "f-h":
        if s.startswith("f"):
            t = "h" + s[1:]
        elif s.startswith("h"):
            t = "f" + s[1:]
        else:
            return None
    elif group == "an-ang":
        if s.endswith("ang"):
            t = s[:-1]
        elif s.endswith("an"):
            t = s + "g"
        else:
            return None
    elif group == "en-eng":
        if s.endswith("eng"):
            t = s[:-1]
        elif s.endswith("en"):
            t = s + "g"
        else:
            return None
    elif group == "in-ing":
        if s.endswith("ing"):
            t = s[:-1]
        elif s.endswith("in"):
            t = s + "g"
        else:
            return None
    else:
        return None
    if t == s or t not in syls:
        return None
    return t


def segment_unique(s, syls):
    """唯一最小音节数切分；不唯一或无解返回 None。"""
    n = len(s)
    INF = 10**9
    best = [INF] * (n + 1)
    ways = [0] * (n + 1)
    prev = [-1] * (n + 1)
    best[0] = 0
    ways[0] = 1
    for j in range(1, n + 1):
        for l in range(1, min(6, j) + 1):
            i = j - l
            if best[i] == INF or s[i:j] not in syls:
                continue
            v = best[i] + 1
            if v < best[j]:
                best[j] = v
                ways[j] = ways[i]
                prev[j] = i
            elif v == best[j]:
                ways[j] += ways[i]
    if best[n] == INF or ways[n] != 1:
        return None
    out = []
    j = n
    while j > 0:
        i = prev[j]
        out.append(s[i:j])
        j = i
    out.reverse()
    return out


def load_query_rows():
    rows = []
    for line in QUERY.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#") or line.startswith("id\t"):
            continue
        cols = line.split("\t")
        if len(cols) < 7:
            continue
        rows.append(cols)
    return rows


def build_candidates(syls):
    """返回 {group: [(input, expect, src_id, syl_before, syl_after, pos)]}（确定性顺序）。"""
    rows = load_query_rows()
    out = {g: [] for g in GROUPS}
    seen = {g: {} for g in GROUPS}
    conflict = {g: set() for g in GROUPS}
    for cols in rows:
        qid, cat, schema, opts, inp, expect, _req = cols[:7]
        if cat != "C1" or schema != "pinyin.full" or opts != "default":
            continue
        if not expect or "|" in expect or not inp.isalpha() or not inp.islower():
            continue
        syl_list = segment_unique(inp, syls)
        if not syl_list or len(syl_list) != len(expect):
            continue
        for g in GROUPS:
            for pos, s in enumerate(syl_list):
                p = partner(s, g, syls)
                if p is None:
                    continue
                new_input = "".join(syl_list[:pos] + [p] + syl_list[pos + 1:])
                key = (g, new_input)
                if key in conflict[g]:
                    continue
                old = seen[g].get(key)
                if old is not None and old[1] != expect:
                    # 同一输入在同组下对应多个期望：视为歧义，整键剔除
                    conflict[g].add(key)
                    seen[g].pop(key, None)
                    continue
                if old is None:
                    seen[g][key] = (new_input, expect, qid, s, p, pos)
                    out[g].append(seen[g][key])
    return out, conflict


def check_candidates(candidates, engine_cli, data_dir):
    """用引擎跑一遍候选，返回通过的 (input, expect) 集合（正例）与负例集合。"""
    pos_rows = []
    for g in GROUPS:
        for c in candidates[g]:
            pos_rows.append((g, c[0], c[1]))
    lines = [HEADER]
    for i, (g, inp, want) in enumerate(pos_rows, 1):
        lines.append(f"chk-{i:04d}\tC5\tpinyin.full\tfuzzy={g}\t{inp}\t{want}\ttop1\t")
    for i, (g, inp, want) in enumerate(pos_rows, 1):
        lines.append(f"chk-n-{i:04d}\tC5\tpinyin.full\tdefault\t{inp}\t!{want}\ttop1\t")
    with tempfile.TemporaryDirectory(prefix="zime-fuzzy-chk-") as td:
        tdp = pathlib.Path(td)
        cases = tdp / "cases.tsv"
        out = tdp / "out.jsonl"
        cases.write_text("\n".join(lines) + "\n", encoding="utf-8")
        subprocess.run(
            [engine_cli, "batch", "--data", data_dir, "--cases", str(cases), "--out", str(out), "--max-page", "1"],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        passed_pos = {}
        passed_neg = {}
        for line in out.read_text(encoding="utf-8").splitlines():
            d = json.loads(line)
            cid = d["id"]
            texts = d.get("texts") or []
            top1 = texts[0] if texts else ""
            if cid.startswith("chk-n-"):
                i = int(cid.split("-")[2])
                g, inp, want = pos_rows[i - 1]
                passed_neg[(g, inp)] = top1 != want and d.get("error") is None
            else:
                i = int(cid.split("-")[1])
                g, inp, want = pos_rows[i - 1]
                passed_pos[(g, inp)] = top1 == want and d.get("error") is None
    return passed_pos, passed_neg


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", default=None, help="engine-cli 路径；提供时按引擎结果筛选候选")
    ap.add_argument("--data", default="E:/test/engine/data", help="引擎数据目录（配合 --check）")
    ap.add_argument("--per-group", type=int, default=8)
    ap.add_argument("--neg-per-group", type=int, default=4)
    args = ap.parse_args()

    syls = load_syllables()
    cands, conflict = build_candidates(syls)
    passed_pos = passed_neg = None
    if args.check:
        passed_pos, passed_neg = check_candidates(cands, args.check, args.data)

    chosen = []
    skipped = []
    for g in GROUPS:
        # 优先选覆盖声母/韵母两侧的样本：按 (源 id, 音节位置) 生成顺序本身已确定；
        # 这里按词长（音节数）升序、再按源 id 排序，保证短词优先（较少歧义）
        pool = sorted(cands[g], key=lambda c: (len(c[1]), c[2], c[5]))
        picks = []
        for c in pool:
            if passed_pos is not None and not passed_pos.get((g, c[0]), False):
                skipped.append((g, c[0], c[1], "pos"))
                continue
            if any(x[1] == c[1] for x in picks):
                continue
            picks.append(c)
            if len(picks) >= args.per_group:
                break
        negs = []
        for c in picks:
            if passed_neg is not None and not passed_neg.get((g, c[0]), False):
                skipped.append((g, c[0], c[1], "neg"))
                continue
            negs.append(c)
            if len(negs) >= args.neg_per_group:
                break
        for c in picks:
            chosen.append((g, c, "pos"))
        for c in negs:
            chosen.append((g, c, "neg"))

    # 重写 query.tsv：保留非 C5 行（含注释与表头），C5 块整体替换
    lines = QUERY.read_text(encoding="utf-8").splitlines()
    kept = []
    for line in lines:
        if line.startswith("q-c5-"):
            continue
        cols = line.split("\t")
        if len(cols) >= 2 and cols[1] == "C5":
            continue
        kept.append(line)
    # 去掉尾部空行后追加 C5 块
    while kept and not kept[-1].strip():
        kept.pop()
    kept.append("# C5 模糊音（gen_fuzzy_cases.py 生成，8 组 × 开/关；正例期望原词、负例 !原词）")
    n_pos = n_neg = 0
    seq = 0
    for g, c, kind in chosen:
        seq += 1
        inp, want, qid, s, p, pos = c
        if kind == "pos":
            n_pos += 1
            kept.append(
                f"q-c5-{seq:04d}\tC5\tpinyin.full\tfuzzy={g}\t{inp}\t{want}\ttop1\t{g} 开：{s}→{p}（{qid}）"
            )
        else:
            n_neg += 1
            kept.append(
                f"q-c5-{seq:04d}\tC5\tpinyin.full\tdefault\t{inp}\t!{want}\ttop1\t{g} 关：不得命中（{qid}）"
            )
    QUERY.write_text("\n".join(kept) + "\n", encoding="utf-8")
    print(f"C5 写入 {n_pos} 正例 + {n_neg} 负例（跳过 {len(skipped)} 条候选）")
    for g in GROUPS:
        cnt = sum(1 for gg, _, _ in chosen if gg == g)
        print(f"  {g}: {cnt}")
    if skipped and not args.check:
        print("提示：未提供 --check，未筛选歧义候选", file=sys.stderr)


if __name__ == "__main__":
    main()
