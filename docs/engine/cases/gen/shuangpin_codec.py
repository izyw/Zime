#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""独立 Python 双拼编码器（自然码 / 微软 / 小鹤）——C7 语料与人工键位抽查用。

设计口径（bench-cases.md §2 C7、§4 第 4 条）：
- 与主实现（`engine/scripts/gen_double_pinyin.py` → `dp_tables.rs`）**不共享代码、不读取
  引擎产物**；本文件直接解析 rime 方案 YAML 的 `speller/algebra`（xform / derive / xlit /
  erase），按顺序把全拼音节重写成两键码；
- 音节集合独立从 rime 词库（`cn_dicts/*.dict.yaml` 的读音列）收集，用于自检：
  每个合法音节都得到两键码，且方案内反向映射除 `lo`/`luo` 外无冲突；
- 内置三方案人工抽查表（`KEY_CHECK`，按公开键位图手写：声母 zh→v/ch→i/sh→u、
  各韵母键位与零声母规则），编码结果与人工表不一致即报错——防止“自证正确”；
- `encode_pinyin(scheme, "zhong guo")` 按空格分隔的音节串编码并拼接；`encode_word(scheme, ["zhong","guo"])`
  接受音节列表。

用法（自检）：
  python docs/engine/cases/gen/shuangpin_codec.py [--shared <rime/shared>]
"""
import argparse
import glob
import os
import re
import sys

DEFAULT_SHARED = "C:/Program Files/Zime/rime/shared"

# 方案名 → rime 方案文件名（与引擎三套内置方案对应）
SCHEME_FILES = {
    "ziran": "double_pinyin.schema.yaml",
    "ms": "double_pinyin_mspy.schema.yaml",
    "xiaohe": "double_pinyin_flypy.schema.yaml",
}

# 三方案唯一允许的同码冲突（rime 同样如此：lo 一码同时对应 lo 与 luo）
ALLOWED_CONFLICT = frozenset({"lo", "luo"})

# 人工键位抽查表：每方案 ≥20 条（按公开键位图手写，覆盖声母/韵母/零声母/ü/整词）。
# 音节 → 预期两键码。
KEY_CHECK = {
    "ziran": {
        "zhong": "vs", "guo": "go", "shuang": "ud", "chuan": "ir", "zhuang": "vd",
        "xian": "xm", "jiang": "jd", "qiong": "qs", "ni hao": "nihk", "bei jing": "bzjy",
        "xue xi": "xtxi", "wo men": "womf", "peng you": "pgyb", "ren min": "rfmn",
        "shi jie": "uijx", "jin tian": "jntm", "wang luo": "whlo", "dian nao": "dmnk",
        "kuai le": "kyle", "ping guo": "pygo", "shang hai": "uhhl", "zhong wen": "vswf",
        "dian hua": "dmhw", "xi huan": "xihr", "ming tian": "mytm", "da jia": "dajw",
        "sun": "sp", "zhuan": "vr", "lv": "lv", "lve": "lt", "juan": "jr", "yue": "yt",
        "yuan": "yr", "jun": "jp", "xun": "xp", "yun": "yp", "a": "aa", "ang": "ah",
        "ai": "al", "an": "aj", "ao": "ak", "en": "ef", "eng": "eg", "er": "er",
    },
    "ms": {
        "zhong": "vs", "guo": "go", "shuang": "ud", "xian": "xm", "jiang": "jd",
        "ping": "p;", "ming": "m;", "jing": "j;", "qing": "q;", "ni hao": "nihk",
        "bei jing": "bzj;", "xue xi": "xtxi", "wo men": "womf", "peng you": "pgyb",
        "ren min": "rfmn", "shi jie": "uijx", "jin tian": "jntm", "wang luo": "whlo",
        "dian nao": "dmnk", "kuai le": "kyle", "ping guo": "p;go", "shang hai": "uhhl",
        "zhong wen": "vswf", "dian hua": "dmhw", "xi huan": "xihr", "lv": "ly", "nv": "ny",
        "lve": "lt", "ju": "jy", "qu": "qy", "xu": "xy", "yu": "yy", "yue": "yt",
        "yuan": "yr", "jun": "jp", "xun": "xp", "yun": "yp", "er": "or", "ai": "ol",
        "ang": "oh", "an": "oj",
    },
    "xiaohe": {
        "zhong": "vs", "guo": "go", "shuang": "ul", "xian": "xm", "jiang": "jl",
        "qiang": "ql", "liang": "ll", "xiang": "xl", "bei jing": "bwjk", "ni hao": "nihc",
        "xue xi": "xtxi", "wo men": "womf", "peng you": "pgyz", "ren min": "rfmb",
        "shi jie": "uijp", "jin tian": "jbtm", "wang luo": "whlo", "dian nao": "dmnc",
        "kuai le": "kkle", "ping guo": "pkgo", "shang hai": "uhhd", "zhong wen": "vswf",
        "dian hua": "dmhx", "xi huan": "xihr", "sun": "sy", "zhuan": "vr", "lv": "lv",
        "lve": "lt", "juan": "jr", "yue": "yt", "yuan": "yr", "jun": "jy", "xun": "xy",
        "yun": "yy", "ai": "ad", "ang": "ah", "a": "aa",
    },
}

_RULES_CACHE = {}
_SYL_RULES_CACHE = {}


def _parse_algebra(path):
    """解析方案 YAML 的 speller/algebra 规则列表 → [(op, pat, rep)]。"""
    lines = open(path, encoding="utf-8").read().splitlines()
    rules = []
    in_speller = False
    in_algebra = False
    for line in lines:
        if not in_algebra:
            if line.startswith("speller:"):
                in_speller = True
                continue
            if in_speller and line.startswith("  algebra:"):
                in_algebra = True
            continue
        m = re.match(r"^    - (.+?)\s*$", line)
        if not m:
            if line.strip() == "" or line.lstrip().startswith("#"):
                continue
            break
        body = m.group(1)
        if body.startswith("#"):
            continue
        parts = body.split("/", 2)
        if len(parts) < 2:
            raise ValueError("无法解析 algebra 行: " + line)
        op = parts[0].strip()
        pat = parts[1]
        rep = parts[2] if len(parts) > 2 else ""
        if rep.endswith("/"):
            rep = rep[:-1]  # 去掉规则末尾的定界斜杠（pat/rep 本身不含 `/`）
        if op not in ("xform", "derive", "xlit", "erase"):
            raise ValueError("未知 algebra 操作: " + op)
        rules.append((op, pat, rep))
    if not rules:
        raise ValueError("未在 %s 找到 speller/algebra" % path)
    return rules


def _expand(rep, m):
    """展开替换串里的 $1..$9。"""
    def sub(g):
        idx = int(g.group(1))
        if idx > m.re.groups:
            return ""
        return m.group(idx) or ""
    return re.sub(r"\$(\d)", sub, rep)


def _rewrite(syllable, rules):
    """按规则顺序重写一个音节；erase 命中返回 None。"""
    s = syllable
    for op, pat, rep in rules:
        if op == "erase":
            if re.fullmatch(pat, s):
                return None
        elif op == "derive" and any(ord(c) >= 0x2460 for c in pat):
            # rime derive 保留原串并追加变换串；pat 含键位占位符（圈号）时是“兼容额外码”
            # （如微软 `derive/Ⓣ$/Ⓥ/`：ue 标准在 t 键，v 只是额外可打），标准码取原串，跳过。
            continue
        elif op in ("xform", "derive"):
            s = re.sub(pat, lambda m: _expand(rep, m), s)
        else:  # xlit：逐字符映射
            table = {a: b for a, b in zip(pat, rep)}
            s = "".join(table.get(c, c) for c in s)
    return s


def _rules(scheme):
    if scheme not in SCHEME_FILES:
        raise ValueError("未知方案: " + scheme)
    return _RULES_CACHE[scheme]


def _shared_dir(shared=None):
    return shared or DEFAULT_SHARED


def encode_syllable(scheme, syllable, shared=None):
    """把一个全拼音节编码成方案的两键码（如 ziran: shuang → ud）。"""
    if scheme not in _SYL_RULES_CACHE or _SYL_RULES_CACHE[scheme][0] != _shared_dir(shared):
        sh = _shared_dir(shared)
        rules = _parse_algebra(os.path.join(sh, SCHEME_FILES[scheme]))
        _SYL_RULES_CACHE[scheme] = (sh, rules)
    rules = _SYL_RULES_CACHE[scheme][1]
    syl = syllable.strip().lower()
    code = _rewrite(syl, rules)
    if code is None:
        raise ValueError("%s: 音节 %r 被 erase 规则删除" % (scheme, syllable))
    if not re.fullmatch(r"[a-z;]{2}", code):
        raise ValueError("%s: 音节 %r 编码结果非法: %r" % (scheme, syllable, code))
    return code


def encode_word(scheme, syllables, shared=None):
    """音节列表 → 拼接后的双拼键串。"""
    if isinstance(syllables, str):
        syllables = syllables.replace("'", " ").split()
    return "".join(encode_syllable(scheme, s, shared) for s in syllables if s.strip())


# 兼容别名
encode_pinyin = encode_word


def collect_rime_syllables(shared=None):
    """从 rime 词库 cn_dicts/*.dict.yaml 的读音列收集单音节集合（独立于引擎音节表）。"""
    sh = _shared_dir(shared)
    out = set()
    for path in sorted(glob.glob(os.path.join(sh, "cn_dicts", "*.dict.yaml"))):
        started = False
        for line in open(path, encoding="utf-8"):
            if not started:
                if line.strip() == "...":
                    started = True
                continue
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            cols = line.split("\t")
            if len(cols) < 2:
                continue
            py = cols[1].strip().lower()
            # 只要单音节读音（多音节词条忽略）
            if py and " " not in py and re.fullmatch(r"[a-z]+", py):
                out.add(py)
    return out


def selftest(shared=None, verbose=True):
    """编码器自检：音节全编码、无非法冲突、人工键位抽查表全通过。返回报告 dict。"""
    sh = _shared_dir(shared)
    syllables = sorted(collect_rime_syllables(sh))
    report = {"syllables": len(syllables), "schemes": {}}
    errors = []
    for scheme in SCHEME_FILES:
        rules = _parse_algebra(os.path.join(sh, SCHEME_FILES[scheme]))
        _RULES_CACHE[scheme] = rules
        _SYL_RULES_CACHE[scheme] = (sh, rules)
        rev = {}
        bad = []
        for s in syllables:
            try:
                code = encode_syllable(scheme, s)
            except ValueError as e:
                bad.append(str(e))
                continue
            rev.setdefault(code, []).append(s)
        conflicts = {
            c: ss for c, ss in rev.items()
            if len(ss) > 1 and frozenset(ss) != ALLOWED_CONFLICT
        }
        if bad:
            errors.append("%s: %d 个音节无法编码: %s" % (scheme, len(bad), bad[:5]))
        if conflicts:
            errors.append("%s: 非法同码冲突: %s" % (scheme, conflicts))
        # 人工键位抽查
        mismatch = []
        for syl, want in sorted(KEY_CHECK[scheme].items()):
            got = encode_word(scheme, syl)
            if got != want:
                mismatch.append("%s: 期望 %s，编码器得 %s" % (syl, want, got))
        if mismatch:
            errors.append("%s: 人工键位抽查不一致: %s" % (scheme, mismatch))
        report["schemes"][scheme] = {
            "codes": len(rev),
            "unencodable": len(bad),
            "check": len(KEY_CHECK[scheme]),
            "check_ok": len(KEY_CHECK[scheme]) - len(mismatch),
        }
    report["errors"] = errors
    if verbose:
        print("rime 单音节集合: %d（cn_dicts）" % report["syllables"])
        for scheme, st in report["schemes"].items():
            print("  %-6s 码数 %d，无法编码 %d，人工抽查 %d/%d" % (
                scheme, st["codes"], st["unencodable"], st["check_ok"], st["check"]))
        for e in errors:
            print("ERROR:", e)
    if errors:
        raise SystemExit(1)
    return report


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--shared", default=None)
    args = ap.parse_args()
    selftest(args.shared)


if __name__ == "__main__":
    main()
