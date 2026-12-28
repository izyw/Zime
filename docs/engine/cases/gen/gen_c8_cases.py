#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 C8（生僻字 / 同音单字 / 逐字选）查询用例与逐字选会话脚本（P2 C8）。

词表复现 tools/rare_words_test.py --seed 500734 --pool 2000 --count 120：
120 个 2~6 字生僻词（378 字、342 个不同字），全部取自 8105 字表字频最低的 2000 字，
随机组合几乎不会被词库收录，用来验证“没有词也能逐字打出来”。

产物：
1) query.tsv 的 C8 块（共 136 条）：
   - q-c8-0001..0120：120 词整串拼音查询，expect = 该输入流首候选（整词或整句兜底），require=top1；
   - q-c8-0121..0136：16 个同音单字（单音节）查询，expect = 流首候选，require=top1。
2) session/c8_001_*.zscript .. c8_120_*.zscript（共 120 条，逐字选）：
   对每个词，先 `T <整词拼音>`，然后逐音节：翻页 `P +n` 到目标字所在页、`S <页内下标>`
   选中该音节单字 → `EXPECT_COMMIT <该字>`，并断言剩余预编辑；最后一个字 `ASSERT_IDLE`。
   每步的下标由 `engine-cli batch` 实跑该步剩余输入的真实候选流得到（不是手写）。

消歧与符号码两处口径（由脚本自动判定/验证）：
- 拼接输入若产生合法合并音节（如 `lv`+`e` → `lve`、`su`+`an` → `suan`），最小音节切分
  不产生该边界；生成器把目标字查不到的词在该音节后插入 `'` 显式分隔（`danlv'exieyihuan`、
  `suiyinbeisu'an`），再重新实跑整词所有剩余态确认可达；剩余预编辑按真实剩余 raw 断言
  （选中音节后前导 `'` 仍在 raw 中）。
- 8105 单字若恰好也是精确符号码（如 `si` → `亖`，符号候选在前且同文本去重），选中提交
  文本仍正确；脚本一律 `learn=0`（避免前序选中学习出的用户词条插入后续剩余流、改变下标；
  词典单字持久化学习由契约 `rare_chars_and_homophones_reachable` 与 C13 覆盖），
  因此每步效果统一断言 `commit`。

用法（cwd 任意；默认读取仓库内 dist/stage 的 8105 字表与 E:\\test 的引擎数据）：
  python docs/engine/cases/gen/gen_c8_cases.py --dry-run
  python docs/engine/cases/gen/gen_c8_cases.py --append      # 首次追加 query.tsv + 写 120 脚本
  python docs/engine/cases/gen/gen_c8_cases.py --rewrite     # 重写 C8 块与 C8 脚本

依赖的 engine-cli 参数：batch --data <dir> --cases <tsv> --out <jsonl> --max-page 40
（page=7 时 40 页=280 项 ≥ MAX_STREAM 256，可取到完整候选流）。
"""
import argparse
import json
import os
import pathlib
import random
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[4]  # zime/
ENGINE = ROOT / "engine"
CASES = ROOT / "docs" / "engine" / "cases"
QUERY = CASES / "query.tsv"
SESSION = CASES / "session"
DEFAULT_CLI = pathlib.Path("E:/test/cargo-target/engine/release/engine-cli.exe")
DEFAULT_DATA = pathlib.Path("E:/test/engine/data")
DEFAULT_DICT = ROOT / "dist" / "stage" / "rime" / "shared" / "cn_dicts" / "8105.dict.yaml"
FALLBACK_DICT = pathlib.Path(r"C:\Program Files\Zime\rime\shared\cn_dicts\8105.dict.yaml")

SEED = 500734
POOL = 2000
COUNT = 120
PAGE_SIZE = 7

# 与 tools/rare_words_test.py 相同的长度比例：2、3 字为主，4 字为辅，5、6 字少量
LEN_RATIO = [(2, 0.38), (3, 0.30), (4, 0.17), (5, 0.08), (6, 0.07)]

# 同音单字查询：8105 字表中同音字较多的音节（前 10 个均超过旧版 64 字上限）+ 6 个常用音节
HOMOPHONE_SYLS = [
    "yu", "ji", "xi", "zhi", "fu", "li", "yan", "wei", "bi", "ju",
    "ni", "hao", "zhong", "guo", "ren", "min",
]


# ---------------------------------------------------------------- 词表（与 rare_words_test.py 一致）

def load_dict(path):
    """解析 8105.dict.yaml：字 -> 字频 / 读音（按字频降序）/ 主音。"""
    words = {}
    with open(path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\r\n")
            if not line or line[0] in "#-" or line.startswith("..."):
                continue
            parts = line.split("\t")
            if len(parts) < 3:
                continue
            w, py, wt = parts[0].strip(), parts[1].strip(), parts[2].strip()
            if len(w) != 1 or not ("\u4e00" <= w <= "\u9fff"):
                continue
            if not py or not all("a" <= c <= "z" for c in py):
                continue
            try:
                fv = int(wt)
            except ValueError:
                continue
            cur = words.get(w)
            if cur is None:
                words[w] = {"freq": fv, "pys": [(py, fv)], "primary": py}
            else:
                if fv > cur["freq"]:
                    cur["freq"] = fv
                pys = cur["pys"]
                old = [p for p, _ in pys]
                if py in old:
                    i = old.index(py)
                    if fv > pys[i][1]:
                        pys[i] = (py, fv)
                else:
                    pys.append((py, fv))
    out = {}
    for w, info in words.items():
        pys = sorted(info["pys"], key=lambda x: (-x[1], x[0]))
        out[w] = {"freq": info["freq"], "pys": [p for p, _ in pys], "primary": pys[0][0]}
    return out


def plan_lengths(count):
    lens = [L for L, _ in LEN_RATIO]
    if count < len(lens):
        return {L: (1 if i < count else 0) for i, L in enumerate(lens)}
    raw = {L: count * r for L, r in LEN_RATIO}
    alloc = {L: max(1, int(raw[L])) for L in lens}
    while sum(alloc.values()) > count:
        big = max(lens, key=lambda L: alloc[L])
        alloc[big] -= 1
    rem = count - sum(alloc.values())
    order = sorted(lens, key=lambda L: -(raw[L] - int(raw[L])))
    for i in range(rem):
        alloc[order[i % len(order)]] += 1
    return alloc


def make_words(pool, alloc, seed):
    rng = random.Random(seed)
    chars = sorted(pool.keys())
    words, seen = [], set()
    for L in sorted(alloc):
        for _ in range(alloc[L]):
            pick = None
            for _try in range(200):
                p = rng.sample(chars, L)
                w = "".join(p)
                if w not in seen:
                    pick = p
                    break
            if pick is None:
                pick = rng.sample(chars, L)
            w = "".join(pick)
            seen.add(w)
            words.append((w, [(c, pool[c]) for c in pick]))
    rng.shuffle(words)
    return words


# ---------------------------------------------------------------- 分隔符与步进状态

def build_raw(pys, seps):
    """按音节拼接输入，`seps` 中的边界 i 表示在第 i 个音节后插入 `'`。"""
    parts = []
    for i, p in enumerate(pys):
        parts.append(p)
        if i in seps:
            parts.append("'")
    return "".join(parts)


def consumed_end(pys, seps, k):
    """选中第 k 个音节后已消耗的字节数：含前 k 个音节与它们之前的分隔符，不含第 k 个音节之后的分隔符。"""
    n = sum(len(pys[m]) for m in range(k + 1))
    n += sum(1 for m in seps if m < k)
    return n


def step_states(pys, seps):
    """返回 (完整输入 raw, 每步开始时的剩余 raw 列表)。states[i] 为第 i 个音节选择前的 raw。"""
    raw = build_raw(pys, seps)
    states = [raw]
    for k in range(len(pys) - 1):
        states.append(raw[consumed_end(pys, seps, k):])
    return raw, states


def find_hit(cands, ch):
    """在候选流中找目标单字：优先词典单字（kind=single, span=[0,1]），
    否则接受同文本精确符号码（如 si→亖，source=symbol、span 从 0 起，提交但不学习）。"""
    fallback = None
    for j, c in enumerate(cands):
        if c["text"] != ch or c["span"][0] != 0:
            continue
        if c["kind"] == "single" and c["span"][1] == 1:
            return j, c
        if fallback is None and c["source"] == "symbol":
            fallback = (j, c)
    if fallback is None:
        return None, None
    return fallback


# ---------------------------------------------------------------- 批量查询

def run_batch(cli, data, entries):
    """entries: [(key, input)] -> {key: [candidate dict, ...]}（完整流与 select0 等）。"""
    with tempfile.TemporaryDirectory(prefix="gen-c8-") as tmp:
        tmp = pathlib.Path(tmp)
        cases_path = tmp / "cases.tsv"
        out_path = tmp / "out.jsonl"
        lines = ["id\tcat\tschema\toptions\tinput\texpect\trequire\tnote"]
        for key, raw in entries:
            lines.append(f"{key}\tC8\tpinyin.full\tdefault\t{raw}\t\t\t")
        cases_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        r = subprocess.run(
            [str(cli), "batch", "--data", str(data), "--cases", str(cases_path),
             "--out", str(out_path), "--max-page", "40"],
            capture_output=True, text=True, encoding="utf-8",
        )
        print(r.stdout.strip())
        if r.returncode != 0:
            print(r.stderr.strip())
            raise SystemExit(1)
        out = {}
        for line in out_path.read_text(encoding="utf-8").splitlines():
            rec = json.loads(line)
            out[rec["id"]] = rec["candidates"]
        return out


# ---------------------------------------------------------------- 主流程

def main():
    ap = argparse.ArgumentParser(description="生成 C8 生僻字查询与逐字选脚本")
    ap.add_argument("--cli", default=str(DEFAULT_CLI if DEFAULT_CLI.exists() else ENGINE / "target" / "release" / "engine-cli.exe"))
    ap.add_argument("--data", default=str(DEFAULT_DATA))
    ap.add_argument("--dict", default=str(DEFAULT_DICT if DEFAULT_DICT.exists() else FALLBACK_DICT))
    ap.add_argument("--append", action="store_true", help="追加 C8 查询到 query.tsv 并写入 120 条脚本")
    ap.add_argument("--rewrite", action="store_true", help="替换已有 C8 查询块与 C8 脚本（可重复生成）")
    ap.add_argument("--dry-run", action="store_true", help="只实跑校验并打印统计，不写文件（默认行为）")
    args = ap.parse_args()

    dict_path = args.dict
    dict_map = load_dict(dict_path)
    if not dict_map:
        raise SystemExit(f"字表解析为空：{dict_path}")
    keyed = sorted(dict_map.items(), key=lambda kv: (kv[1]["freq"], kv[0]))
    pool = dict(keyed[:POOL])
    alloc = plan_lengths(COUNT)
    words = make_words(pool, alloc, SEED)
    chars = set()
    for w, items in words:
        chars.update(c for c, _ in items)
    total_chars = sum(len(w) for w, _ in words)
    print(f"词表：{len(words)} 词 / {total_chars} 字 / {len(chars)} 不同字（seed={SEED}, pool={POOL}）")

    words_info = []
    for wi, (w, items) in enumerate(words, 1):
        pys = [info["primary"] for _, info in items]
        words_info.append((wi, w, items, pys))

    # 每词的分隔符边界集合（i 表示在第 i 个音节后插 `'`），由实跑结果迭代确定
    seps_map = {wi: set() for wi, _w, _items, _pys in words_info}
    raw_keys = {}
    entries = []
    state_keys = {}
    plain_keys = {}

    def add_raw(raw):
        key = raw_keys.get(raw)
        if key is None:
            key = f"r{len(raw_keys)}"
            raw_keys[raw] = key
            entries.append((key, raw))
        return key

    errors = []
    for round_no in range(1, 7):
        entries = []
        raw_keys.clear()
        state_keys = {}
        plain_keys = {}
        for wi, _w, _items, pys in words_info:
            seps = seps_map[wi]
            raw, states = step_states(pys, seps)
            state_keys[wi] = (raw, states, [add_raw(s) for s in states])
            plain_keys[wi] = add_raw("".join(pys))
        for syl in HOMOPHONE_SYLS:
            add_raw(syl)
        streams = run_batch(args.cli, args.data, entries)

        changed = False
        errors = []
        for wi, w, items, pys in words_info:
            raw, states, keys = state_keys[wi]
            for i, (ch, _info) in enumerate(items):
                idx, _c = find_hit(streams[keys[i]], ch)
                if idx is not None:
                    continue
                seps = seps_map[wi]
                if i < len(pys) - 1 and i not in seps:
                    # 该音节与后续拼接成了另一个合法音节（如 lv+e→lve、su+an→suan）：
                    # 在此处插入 `'` 强制边界后整词重跑
                    seps.add(i)
                    changed = True
                else:
                    errors.append(
                        f"第 {wi} 词「{w}」第 {i + 1} 字「{ch}」（{pys[i]}）在流中不可达"
                        f"（剩余输入 raw={states[i]!r}）"
                    )
        if changed:
            continue
        break
    else:
        errors.append("分隔符迭代超过 6 轮仍未稳定")

    if errors:
        print("校验失败：")
        for e in errors[:30]:
            print(" -", e)
        raise SystemExit(1)

    # 同音字数统计（用于 note）
    syl_count = {}
    for _w, info in dict_map.items():
        for py in info["pys"]:
            syl_count[py] = syl_count.get(py, 0) + 1

    # ---------- 1) 逐字选脚本 ----------
    scripts = {}
    query_rows = []  # (input, expect, require, note)
    for wi, w, items, pys in words_info:
        raw, states, keys = state_keys[wi]
        seps = seps_map[wi]
        plain = "".join(pys)
        lines = [
            f"# id: c8-{wi:03d}-{plain}",
            "# schema: pinyin.full",
            f"# options: page={PAGE_SIZE};learn=0",
            "# user: clean",
            f"T {raw}",
        ]
        for i, (ch, _info) in enumerate(items):
            cands = streams[keys[i]]
            idx, _cand = find_hit(cands, ch)
            if idx is None:  # 上一轮已收集错误，防御性兜底
                errors.append(f"第 {wi} 词「{w}」第 {i + 1} 字「{ch}」（{pys[i]}）在流中不可达")
                continue
            page, off = divmod(idx, PAGE_SIZE)
            if page > 0:
                lines.append(f"P +{page}")
            lines.append(f"S {off}")
            lines.append(f"EXPECT_COMMIT {ch}")
            lines.append("ASSERT_EFFECTS commit")
            rest = states[i + 1] if i + 1 < len(states) else ""
            if rest:
                lines.append("ASSERT_COMPOSING")
                lines.append(f"ASSERT_PREEDIT {rest}")
            else:
                lines.append("ASSERT_IDLE")
        fname = f"c8_{wi:03d}_{plain}.zscript"
        scripts[fname] = "\n".join(lines) + "\n"
        # 整词查询：首候选 = 整词或整句兜底（用不带分隔符的整串输入）
        first_cands = streams[plain_keys[wi]]
        first = first_cands[0]["text"] if first_cands else ""
        if not first:
            errors.append(f"第 {wi} 词「{w}」整串查询首候选为空")
        note = f"生僻词逐字选（seed={SEED}）：{' '.join(pys)} → {w}；首候选=整词或整句兜底"
        if seps:
            note += f"；脚本用 ' 消歧：{raw}"
        query_rows.append((plain, first, "top1", note))

    # ---------- 2) 同音单字查询 ----------
    homophone_rows = []
    for syl in HOMOPHONE_SYLS:
        cands = streams[raw_keys[syl]]
        if not cands:
            errors.append(f"同音单字 {syl} 候选为空")
            continue
        first = cands[0]
        if first["source"] == "symbol":
            errors.append(f"同音单字 {syl} 首候选是精确符号码「{first['text']}」，请换音节")
        homophone_rows.append((
            syl, first["text"], "top1",
            f"同音单字（8105 该音 {syl_count.get(syl, 0)} 字）：首候选稳定",
        ))

    if errors:
        print("校验失败：")
        for e in errors[:30]:
            print(" -", e)
        raise SystemExit(1)
    sep_words = [f"{wi}({'/'.join(str(x) for x in sorted(s))})" for wi, s in sorted(seps_map.items()) if s]
    print(f"逐字选脚本：{len(scripts)} 条 / {total_chars} 字全部可达；查询：{len(query_rows) + len(homophone_rows)} 条")
    print(f"消歧分隔符：{len(sep_words)} 词 {', '.join(sep_words) if sep_words else '无'}；候选查询 {len(entries)} 条/轮（{round_no} 轮）")

    if not (args.append or args.rewrite):
        print("dry run：通过；加 --append（首次）或 --rewrite（重写）写入")
        print("同音单字首候选：")
        for row in homophone_rows:
            print(f"  {row[0]:<6} -> {row[1]}")
        print("示例脚本 c8_001：")
        k0 = sorted(scripts)[0]
        print(f"--- {k0}")
        print(scripts[k0])
        return

    # ---------- 3) 写 query.tsv ----------
    existing = QUERY.read_text(encoding="utf-8")
    if "q-c8-" in existing and not args.rewrite:
        print("query.tsv 已含 q-c8- 用例；用 --rewrite 重写")
        raise SystemExit(1)
    kept = [ln for ln in existing.splitlines() if not ln.startswith("q-c8-")]
    # 去掉文件尾多余空行
    while kept and not kept[-1].strip():
        kept.pop()
    all_rows = query_rows + homophone_rows
    for i, (inp, expect, require, note) in enumerate(all_rows, 1):
        kept.append("\t".join([f"q-c8-{i:04d}", "C8", "pinyin.full", "default", inp, expect, require, note]))
    QUERY.write_text("\n".join(kept) + "\n", encoding="utf-8", newline="\n")
    print(f"query.tsv：写入 {len(all_rows)} 条 C8 用例（现共 {len([x for x in kept if x.startswith('q-')])} 条）")

    # ---------- 4) 写脚本 ----------
    SESSION.mkdir(parents=True, exist_ok=True)
    if args.rewrite:
        for old in SESSION.glob("c8_*.zscript"):
            old.unlink()
    for fname, content in sorted(scripts.items()):
        (SESSION / fname).write_text(content, encoding="utf-8", newline="\n")
    print(f"写入 {len(scripts)} 条脚本到 {SESSION}")


if __name__ == "__main__":
    main()
