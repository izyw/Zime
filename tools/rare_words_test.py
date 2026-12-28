#!/usr/bin/env python3
# -*- coding: utf-8 -*-
r"""随机生僻词逐字输入测试（tools/rare_words_test.py）

做什么
------
1. 制造生僻词：读 `8105.dict.yaml`（《通用规范汉字表》带拼音与字频），按字频从低到高取最冷门的
   一批字（默认 2000 字，含扩展 A/B/… 区块的非基本区汉字，如 㞎 / 𤭢 / 𰻝），随机组成 2~6 个字的词。
   长度分布固定：2/3 字为主、4 字为辅、5~6 字少量。
   随机组合基本都不在词库里（没有整词候选），正好检验「没有词也能逐字打出来」。
2. 别名探针（固定 4 例）：输入 `lue` / `nue` / `lueguo` / `nuedai`（`lüe`/`nüe` 的常见写法）应能
   打出 略 / 虐 / 略过 / 虐待（P3 真机修复：此前 `lue`/`nue` 打不出字）。
3. 逐字实测：对每个词的每个字，单独输入它的拼音（单音节）→ CAND → 必要时 FLIP 翻页找该字 →
   COMMIT 上屏，断言引擎返回文本恰好是该字。词里每个字都成功上屏才算这个词通过。
4. 不弄脏用户数据：单字上屏只会往 `%LOCALAPPDATA%\Zime\userfreq.tsv` 追加单字计数（单字不写
   自造词库、不写引擎用户词库）。脚本开始前把原文件备份到内存和 E 盘备份文件，结束
   （含异常/中断）时原样写回，再重启 zime-server 清掉进程内存里的临时计数。

用法
----
    python tools/rare_words_test.py                        # 默认生成 120 个词并逐字实测
    python tools/rare_words_test.py --count 300            # 造 300 个词测
    python tools/rare_words_test.py --seed 12345           # 固定种子（同种子生成同一批词）
    python tools/rare_words_test.py --gen-only --count 50  # 只制造词表，不测
    python tools/rare_words_test.py --words-file E:\test\workbuddy\rare_words_12345.txt
    python tools/rare_words_test.py --verbose              # 逐词打印明细
    python tools/rare_words_test.py --no-restart           # 只恢复 userfreq 文件，不重启服务

退出码：0 全部通过；1 有字找不到/提交结果不符；2 环境错误（连不上服务等）。
"""
import argparse
import io
import os
import random
import subprocess
import sys
import time
from collections import Counter

# Windows 控制台默认可能是 GBK：尽量切 UTF-8 输出，避免生僻字打印报错
for _s in (sys.stdout, sys.stderr):
    try:
        if (_s.encoding or "").lower().replace("-", "") != "utf8":
            _s.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass

PIPE = r"\\.\pipe\zime-server"
DEFAULT_DICT = r"C:\Program Files\Zime\engine\host\8105.dict.yaml"
if not os.path.exists(DEFAULT_DICT):
    DEFAULT_DICT = r"E:\test\engine\host\8105.dict.yaml"
DEFAULT_EXE = r"C:\Program Files\Zime\zime-server.exe"
DEFAULT_DUMP_DIR = r"E:\test\workbuddy"

# 词长比例：2、3 字为主，4 字为辅，5、6 字少量
LEN_RATIO = [(2, 0.38), (3, 0.30), (4, 0.17), (5, 0.08), (6, 0.07)]
# 单字拼音默认最多翻多少页（实测最高频音节总页数约 37 页，生僻字一般在 2~15 页内出现）
DEFAULT_MAX_PAGES = 60


# ---------------------------------------------------------------- 词表工具

def is_han(ch):
    """CJK 统一表意文字全部区块（含扩展 A–I、兼容表意文字；与宿主 correct::is_han_char 一致）。"""
    o = ord(ch)
    return (0x3400 <= o <= 0x4DBF or 0x4E00 <= o <= 0x9FFF or 0xF900 <= o <= 0xFAFF
            or 0x20000 <= o <= 0x2EBEF or 0x2EBF0 <= o <= 0x2EE5F
            or 0x2F800 <= o <= 0x2FA1F or 0x30000 <= o <= 0x323AF)


def is_ext_han(ch):
    """非基本区（扩展 A/B/…/G）汉字：8105 字表里有 287 个，旧宿主/测试曾把它们过滤掉。"""
    return is_han(ch) and not ("\u4e00" <= ch <= "\u9fff")


def load_dict(path):
    """解析 8105.dict.yaml：字 -> {"freq": 最大字频, "pys": [按字频降序的读音], "primary": 主音}"""
    words = {}
    with io.open(path, "r", encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\r\n")
            if not line or line[0] in "#-" or line.startswith("..."):
                continue
            parts = line.split("\t")
            if len(parts) < 3:
                continue
            w, py, wt = parts[0].strip(), parts[1].strip(), parts[2].strip()
            if len(w) != 1 or not is_han(w):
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
    """按 LEN_RATIO 分配各字数的词数；count>=5 时 2~6 字每种至少 1 个。"""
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
    """从生僻字池随机组词（同一个词内不重复用字）。返回 [(word, [(ch, info), ...]), ...]"""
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


def load_words_file(path, dict_map):
    """读已有词表：每行取第一列（词），跳过空行与 # 注释。"""
    words, seen = [], set()
    with io.open(path, "r", encoding="utf-8") as f:
        for ln, line in enumerate(f, 1):
            s = line.strip()
            if not s or s.startswith("#"):
                continue
            w = s.split("\t")[0].strip()
            if not w or w in seen:
                continue
            missing = [c for c in w if c not in dict_map]
            if missing:
                print("  跳过第 %d 行「%s」：字表里没有 %s" % (ln, w, "".join(missing)))
                continue
            seen.add(w)
            words.append((w, [(c, dict_map[c]) for c in w]))
    return words


def write_dump(path, words, seed, pool_n, dict_path):
    d = os.path.dirname(path)
    if d:
        os.makedirs(d, exist_ok=True)
    with io.open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("# Zime 随机生僻词词表 seed=%s count=%d pool=%d dict=%s\n" % (
            seed, len(words), pool_n, dict_path))
        f.write("# 格式: 词<TAB>拼式<TAB>逐字拼音（空格分隔）\n")
        for w, items in words:
            pys = [info["primary"] for _, info in items]
            f.write("%s\t%s\t%s\n" % (w, "".join(pys), " ".join(pys)))


def default_dump_path(seed):
    ok = os.path.isdir(r"E:\test")
    base = DEFAULT_DUMP_DIR if ok else os.path.join(os.environ.get("TEMP", "."), "zime_rare_words")
    try:
        os.makedirs(base, exist_ok=True)
    except OSError:
        base = os.environ.get("TEMP", ".")
    return os.path.join(base, "rare_words_%d.txt" % seed)


# ---------------------------------------------------------------- 管道客户端

def hx(s):
    return s.encode("utf-8").hex()


def unhex(t):
    if not t or t == "-":
        return ""
    return bytes.fromhex(t).decode("utf-8", "replace")


class Client:
    def __init__(self):
        self.f = None

    @staticmethod
    def probe(timeout=0.0):
        """新开一条短连接发 HELLO 5，返回响应（如 OK 5 zime-server-1.4.4）或 None。"""
        t0 = time.time()
        while True:
            try:
                f = io.open(PIPE, "r+b", buffering=0)
            except OSError:
                if time.time() - t0 >= timeout:
                    return None
                time.sleep(0.05)
                continue
            try:
                f.write(b"HELLO 5\n")
                r = f.readline().decode("utf-8", "replace").strip()
                return r or None
            except OSError:
                return None
            finally:
                try:
                    f.close()
                except OSError:
                    pass

    def connect(self, timeout=3.0):
        t0 = time.time()
        while True:
            try:
                self.f = io.open(PIPE, "r+b", buffering=0)
                return True
            except OSError:
                if time.time() - t0 >= timeout:
                    return False
                time.sleep(0.05)

    def rq(self, line):
        self.f.write((line + "\n").encode("utf-8"))
        buf = b""
        while not buf.endswith(b"\n"):
            ch = self.f.read(1)
            if not ch:
                break
            buf += ch
        return buf.decode("utf-8", "replace").strip()

    def close(self):
        if self.f is not None:
            try:
                self.f.close()
            except OSError:
                pass
            self.f = None


def start_server(exe, timeout=20.0):
    """以正常环境分离启动 zime-server 并等管道就绪。返回 (ok, pid, 说明)。"""
    try:
        p = subprocess.Popen(
            [exe, "--autostart"],
            cwd=os.path.dirname(exe),
            # DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP：脱离本脚本/终端，脚本退出后服务仍常驻
            creationflags=0x00000008 | 0x00000200,
            close_fds=True,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except OSError as e:
        return False, None, "启动失败: %s" % e
    t0 = time.time()
    while time.time() - t0 < timeout:
        r = Client.probe()
        if r and r.startswith("OK "):
            return True, p.pid, "%.2fs 就绪 %s" % (time.time() - t0, r)
        time.sleep(0.05)
    return False, p.pid, "等待管道超时（%.0fs）" % timeout


def stop_server():
    """发 SHUTDOWN 停服务并等管道消失。返回 True 表示已停（或本来就没在跑）。"""
    if Client.probe() is None:
        return True
    try:
        f = io.open(PIPE, "r+b", buffering=0)
        try:
            f.write(b"SHUTDOWN\n")
            try:
                f.read(64)
            except OSError:
                pass
        finally:
            f.close()
    except OSError:
        pass
    t0 = time.time()
    while time.time() - t0 < 6.0:
        if Client.probe() is None:
            return True
        time.sleep(0.05)
    return False


def parse_list(resp):
    if not resp.startswith("LIST "):
        return None
    return [unhex(t) for t in resp.split()[2:]]


def parse_commit(resp):
    parts = resp.split()
    if len(parts) < 2 or parts[0] != "TEXT":
        return None, None
    text = unhex(parts[1])
    rem = unhex(parts[3]) if len(parts) >= 4 and parts[2] == "REM" else None
    return text, rem


def whole_word_on_home(c, word, pys):
    """整词拼音串输入一次，看首页候选里有没有整个词（用来报告：整词是否已被词库收录）。"""
    r = c.rq("CAND %s 300 300 0" % hx("".join(pys)))
    toks = parse_list(r)
    hit = bool(toks and word in toks)
    c.rq("HIDE")
    return hit


# lue/nue 输入别名固定探针：(输入, 必须出现/首位候选, 是否必须为首页首项或 None=只须在首页)
ALIAS_PROBES = [
    ("lue", "略", 0),
    ("nue", "虐", 0),
    ("lueguo", "略过", None),
    ("nuedai", "虐待", 0),
]


def probe_aliases(c):
    """固定探针：lue/nue 输入别名（lüe/nüe 的常见写法）与 lve/nve 等价。返回失败说明列表。"""
    bad = []
    for py, want, idx in ALIAS_PROBES:
        r = c.rq("CAND %s 300 300 0" % hx(py))
        toks = parse_list(r)
        c.rq("HIDE")
        if toks is None or want not in toks:
            bad.append("%s 首页没有「%s」（首页: %s）" % (py, want, " ".join(toks or []) or "空"))
        elif idx is not None and (idx >= len(toks) or toks[idx] != want):
            bad.append("%s 首项应为「%s」，实际「%s」" % (py, want, toks[0] if toks else ""))
    return bad


def commit_char(c, ch, pys, max_pages):
    """用单字拼音找 ch 并提交上屏。
    依次尝试该字的读音（主音在前）：CAND → 首页起逐页比对 → 找到即 COMMIT 并核对返回文本。
    返回 dict(ok, py, page, idx, primary, reason)。失败时已发 HIDE 清掉组合。"""
    primary = pys[0]
    for py in pys:
        r = c.rq("CAND %s 300 300 0" % hx(py))
        toks = parse_list(r)
        if toks is None:
            c.rq("HIDE")
            continue
        page = 1
        while page <= max_pages:
            if ch in toks:
                idx = toks.index(ch)
                resp = c.rq("COMMIT %s %d" % (hx(py), idx))
                text, rem = parse_commit(resp)
                if text == ch:
                    return {"ok": True, "py": py, "page": page, "idx": idx,
                            "primary": py == primary, "reason": ""}
                return {"ok": False, "py": py, "page": page, "idx": idx, "primary": py == primary,
                        "reason": "COMMIT 返回「%s」而不是「%s」(%s)" % (
                            text if text is not None else "空", ch, resp[:80])}
            r2 = c.rq("FLIP 1")
            toks2 = parse_list(r2)
            if toks2 is None:      # OK：翻到引擎末页
                break
            if toks2 == toks:      # 末页原地不动
                break
            toks = toks2
            page += 1
        c.rq("HIDE")               # 这个读音没找到：清组合，试下一个读音
    return {"ok": False, "py": primary, "page": max_pages, "idx": -1, "primary": True,
            "reason": "读音 %s 翻满 %d 页未找到该字" % ("/".join(pys), max_pages)}


# ---------------------------------------------------------------- 用户词频备份/恢复

def freq_path():
    return os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "userfreq.tsv")


def backup_freq():
    """返回 (path, existed, data, bak_path)：data 为原文件字节；同时落一份带时间戳的备份到 E 盘。"""
    p = freq_path()
    if not os.path.exists(p):
        return p, False, None, None
    with io.open(p, "rb") as f:
        data = f.read()
    bak = None
    try:
        base = DEFAULT_DUMP_DIR if os.path.isdir(r"E:\test") else os.environ.get("TEMP", ".")
        os.makedirs(base, exist_ok=True)
        bak = os.path.join(base, "userfreq_before_rare_%s.tsv" % time.strftime("%Y%m%d_%H%M%S"))
        with io.open(bak, "wb") as f:
            f.write(data)
    except OSError:
        bak = None
    return p, True, data, bak


def restore_freq(p, existed, data):
    """恢复测试前的 userfreq.tsv 原样。返回 (ok, 说明)。"""
    try:
        if existed and data is not None:
            with io.open(p, "wb") as f:
                f.write(data)
            return True, "userfreq.tsv 已恢复测试前原样（%d 字节）" % len(data)
        if not existed and os.path.exists(p):
            os.remove(p)
            return True, "测试前没有 userfreq.tsv，已删除测试期间新建的文件"
        return True, "userfreq.tsv 无变化"
    except OSError as e:
        return False, "恢复 userfreq.tsv 失败: %s" % e


# ---------------------------------------------------------------- 主流程

def main():
    ap = argparse.ArgumentParser(
        description="随机生僻词逐字输入测试：制造 2~6 字冷门词，检验每个字能否用单字拼音逐字打出上屏")
    ap.add_argument("--count", type=int, default=120, help="生成的词数（默认 120；2~3 字为主、4 字为辅、5~6 字少量）")
    ap.add_argument("--seed", type=int, default=None, help="随机种子（默认随机；同种子生成同一批词）")
    ap.add_argument("--pool", type=int, default=2000, help="生僻字池大小：取字频最低的 N 个字（默认 2000）")
    ap.add_argument("--dict", default=DEFAULT_DICT, help="8105 字典路径")
    ap.add_argument("--exe", default=DEFAULT_EXE, help="zime-server.exe 路径（仅重启服务时用）")
    ap.add_argument("--max-pages", type=int, default=DEFAULT_MAX_PAGES, help="单字拼音最多翻多少页（默认 60）")
    ap.add_argument("--words-file", default=None, help="用已有词表（每行第一列为词），不重新生成")
    ap.add_argument("--dump", default=None, help="词表输出路径；默认 E:\\test\\workbuddy\\rare_words_<seed>.txt；'-' 不写文件")
    ap.add_argument("--gen-only", action="store_true", help="只生成词表，不测试")
    ap.add_argument("--verbose", action="store_true", help="逐词打印明细（每字页数）")
    ap.add_argument("--list-words", action="store_true", help="打印生成的全部词")
    ap.add_argument("--quiet", action="store_true", help="只打印失败与汇总")
    ap.add_argument("--no-restart", action="store_true", help="测试后不重启服务（仅恢复 userfreq.tsv 文件）")
    ap.add_argument("--keep-freq", action="store_true", help="不恢复 userfreq.tsv（调试用，会把测试词频留下）")
    args = ap.parse_args()

    # ---------- 1. 制造词表 ----------
    if not os.path.isfile(args.dict):
        print("找不到字表: %s" % args.dict)
        return 2
    dict_map = load_dict(args.dict)
    if not dict_map:
        print("字表解析为空: %s" % args.dict)
        return 2

    seed_used = args.seed
    if args.words_file:
        words = load_words_file(args.words_file, dict_map)
        pool_n = 0
        src = "词表文件 %s" % args.words_file
    else:
        keyed = sorted(dict_map.items(), key=lambda kv: (kv[1]["freq"], kv[0]))
        pool_n = max(5, min(args.pool, len(keyed)))
        pool = dict(keyed[:pool_n])
        if seed_used is None:
            seed_used = random.SystemRandom().randrange(100000, 1000000)
        alloc = plan_lengths(max(1, args.count))
        words = make_words(pool, alloc, seed_used)
        src = "随机生成"
    if not words:
        print("没有可测试的词")
        return 2

    lens = Counter(len(w) for w, _ in words)
    print("=== 随机生僻词逐字输入测试 ===")
    print("词表来源: %s" % src)
    if not args.words_file:
        print("字典: %s（%d 字；生僻字池 = 字频最低 %d 字）" % (args.dict, len(dict_map), pool_n))
        print("种子: %d（--seed %d 可复现）" % (seed_used, seed_used))
    print("词表: %d 个词 —— %s" % (
        len(words), " / ".join("%d字 %d" % (L, lens.get(L, 0)) for L in (1, 2, 3, 4, 5, 6) if lens.get(L))))

    dump_path = None
    if args.dump == "-":
        dump_path = None
    elif args.dump:
        dump_path = args.dump
    elif not args.words_file:
        dump_path = default_dump_path(seed_used)
    if dump_path:
        try:
            write_dump(dump_path, words, seed_used, pool_n, args.dict)
            print("词表已写入: %s" % dump_path)
        except OSError as e:
            print("词表写入失败: %s" % e)
            dump_path = None

    if not args.quiet:
        show = words if args.list_words else words[:16]
        line = " ".join(w for w, _ in show)
        print("词例: %s%s" % (line, "" if args.list_words or len(show) == len(words) else "  …（--list-words 看全部）"))

    if args.gen_only:
        if dump_path is None:
            for w, items in words:
                pys = [i["primary"] for _, i in items]
                print("%s\t%s\t%s" % (w, "".join(pys), " ".join(pys)))
        return 0

    # ---------- 2. 连接服务 ----------
    c = Client()
    started_here = False
    if not c.connect(timeout=3.0):
        ok, pid, msg = start_server(args.exe)
        print("服务未运行，已启动 zime-server: %s（pid=%s）" % (msg, pid))
        started_here = ok
        if not ok or not c.connect(timeout=5.0):
            print("连不上管道 %s，无法测试" % PIPE)
            return 2
    hello = c.rq("HELLO 5")
    if not hello.startswith("OK "):
        print("HELLO 失败: %r" % hello)
        c.close()
        return 2
    conf = c.rq("CONF")
    page_sz = ""
    for tok in conf.split():
        if tok.startswith("page="):
            page_sz = tok.split("=", 1)[1]
    print("服务: %s%s" % (hello, ("（每页候选 %s）" % page_sz) if page_sz else ""))

    # ---------- 3. 备份 userfreq.tsv ----------
    fp, existed, orig, bak = (None, False, None, None)
    if not args.keep_freq:
        fp, existed, orig, bak = backup_freq()
        if bak:
            print("词频备份: %s" % bak)

    failures = []          # 每个失败的字一条
    fallback = []          # 主音没找到、改用同字其它读音成功的
    pages = []             # (page, ch, word)
    by_len = {}            # 字数 -> [总数, 词级通过数]
    whole_home = 0         # 首页就有整词候选的词数
    chars_ok = 0
    chars_total = 0
    alias_bad = probe_aliases(c)
    if alias_bad:
        for b in alias_bad:
            print("  [FAIL] 别名探针: %s" % b)
    else:
        print("别名探针: lue→略 / nue→虐 / lueguo→略过 / nuedai→虐待 全部通过")
    t0 = time.time()
    rc = 0
    try:
        for wi, (word, items) in enumerate(words, 1):
            whole = whole_word_on_home(c, word, [info["primary"] for _, info in items])
            if whole:
                whole_home += 1
            word_ok = True
            detail = []
            for pos, (ch, info) in enumerate(items, 1):
                chars_total += 1
                r = commit_char(c, ch, info["pys"], args.max_pages)
                if r["ok"]:
                    chars_ok += 1
                    pages.append((r["page"], ch, word))
                    detail.append("%s:%s第%d页" % (ch, r["py"], r["page"]))
                    if not r["primary"]:
                        fallback.append((ch, r["py"], info["primary"], word))
                else:
                    word_ok = False
                    detail.append("%s:X(%s)" % (ch, r["reason"]))
                    failures.append({"word": word, "pos": pos, "ch": ch,
                                     "pys": "/".join(info["pys"]), "reason": r["reason"]})
            c.rq("HIDE")
            bl = by_len.setdefault(len(word), [0, 0])
            bl[0] += 1
            if word_ok:
                bl[1] += 1
            if args.verbose:
                print("  [%s] %s（%s）%s" % ("PASS" if word_ok else "FAIL", word, " ".join(detail),
                                           " 整词候选" if whole else ""))
            elif not word_ok:
                print("  [FAIL] %s → %s" % (word, " ".join(detail)))
            if args.quiet is False and wi % 20 == 0 and wi < len(words):
                print("  … 已测 %d/%d 词（%.1fs）" % (wi, len(words), time.time() - t0))
        rc = 0 if (not failures and not alias_bad) else 1
    except KeyboardInterrupt:
        print("\n中断：已完成的统计如下，正在恢复用户数据…")
        rc = 1
    finally:
        try:
            c.rq("HIDE")
        except Exception:
            pass
        try:
            c.close()
        except Exception:
            pass
        elapsed = time.time() - t0

        # ---------- 4. 恢复 userfreq + 重启服务 ----------
        print()
        if not args.keep_freq:
            ok_r, msg_r = restore_freq(fp, existed, orig)
            print("词频恢复: %s%s" % ("OK " if ok_r else "失败 ", msg_r))
        else:
            print("词频恢复: 已跳过（--keep-freq）")
        if not args.no_restart:
            stopped = stop_server()
            ok_s, pid_s, msg_s = (False, None, "停止旧服务失败") if not stopped else start_server(args.exe)
            if ok_s:
                print("服务重启: OK pid=%s（%s），测试期间的内存词频已清空" % (pid_s, msg_s))
            else:
                print("服务重启: 失败 %s —— 请重新启动 zime-server（或随便打一个字让输入法自动拉起）" % msg_s)
        else:
            print("服务重启: 已跳过（--no-restart）；当前服务进程内存里仍留有本次测试的单字计数，"
                  "下次启动服务会按已恢复的文件重新加载")
        _ = started_here

    # ---------- 5. 汇总 ----------
    total_words = len(words)
    ok_words = sum(v[1] for v in by_len.values())
    print()
    print("逐字测试结果（用时 %.1fs）：" % elapsed)
    print("  词级: %d/%d 通过（%.1f%%）" % (ok_words, total_words, ok_words * 100.0 / max(1, total_words)))
    if by_len:
        print("        按词长: %s" % " · ".join(
            "%d字 %d/%d" % (L, by_len[L][1], by_len[L][0]) for L in sorted(by_len)))
    print("  字级: %d/%d 字成功上屏（%.1f%%）" % (chars_ok, chars_total, chars_ok * 100.0 / max(1, chars_total)))
    distinct = {ch for _w, items in words for ch, _i in items}
    pool_note = ("，占生僻字池 %d 字的 %.1f%%" % (pool_n, len(distinct) * 100.0 / pool_n)) if pool_n else ""
    print("  覆盖: %d 个不同单字%s" % (len(distinct), pool_note))
    ext_distinct = sorted(ch for ch in distinct if is_ext_han(ch))
    if ext_distinct:
        print("  扩展区: 其中非基本区单字 %d 个（%s%s）" % (
            len(ext_distinct), "".join(ext_distinct[:10]), "…" if len(ext_distinct) > 10 else ""))
    if pages:
        avg = sum(p for p, _, _ in pages) * 1.0 / len(pages)
        deep = max(pages, key=lambda x: x[0])
        print("  翻页: 平均 %.1f 页/字，最深第 %d 页（「%s」在词「%s」中）" % (avg, deep[0], deep[1], deep[2]))
    print("  整词候选: 首页直接出现整词 %d/%d 个词；其余 %d 个词没有整词候选，全靠逐字打出" % (
        whole_home, total_words, total_words - whole_home))
    if fallback:
        print("  主音未中改其它读音: %d 例" % len(fallback))
        for ch, used, prim, w in fallback[:10]:
            print("    「%s」（词「%s」）: 主音 %s 未找到，用 %s 找到" % (ch, w, prim, used))
    if failures or alias_bad:
        if failures:
            print("  失败明细（共 %d 字，最多列 60 条）:" % len(failures))
            for f in failures[:60]:
                print("    ✗ 词「%s」第 %d 字「%s」(读音 %s): %s" % (
                    f["word"], f["pos"], f["ch"], f["pys"], f["reason"]))
            bad_words = sorted({f["word"] for f in failures})
            print("  失败词（%d 个）: %s" % (len(bad_words), " ".join(bad_words)))
        if alias_bad:
            print("  别名探针失败（%d 项）: %s" % (len(alias_bad), "；".join(alias_bad)))
        print("结论:  FAIL —— 有字没能逐字打出，见上")
    else:
        print("结论:  PASS —— 全部 %d 个词、%d 个字都能逐字打出并正确上屏，别名探针通过" % (
            total_words, chars_total))
    return rc


if __name__ == "__main__":
    sys.exit(main())
