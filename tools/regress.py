# -*- coding: utf-8 -*-
"""Zime 回归套件（#18）：协议 / 配置 SET / 细粒度模糊音 / 热键 / 设置自检 / 词库 / UI 截图基线。

用法：
  python tools/regress.py                 # 全部段（需要服务在跑：python tools/start_srv.py）
  python tools/regress.py --no-ui         # 跳过 UI 截图段（无桌面会话时用）
  python tools/regress.py --update-baseline  # 用当前画面重建 tools/baseline/*.bmp
  python tools/regress.py --only proto,barhide,fuzzy # 只跑指定段（proto,barhide,set,fuzzy,hotkey,check,voice,dict,ui）

退出码：0 全过；1 有 FAIL；2 环境问题（连不上服务等）。

基线环境：16 张基线（2026-12-18 重录）录于本机默认运行态——服务用 `python tools/start_srv.py`
（默认语音模型根 %LOCALAPPDATA%/Zime/voice/models，本机已装 2 个模型、X-ASR 使用中）启动；
不要设 ZIME_VOICE_MODELS_DIR 指到空目录，否则设置页「语音」标签会变成「下载模型」界面，
settings_{dark,light}_voice 两张必然对比失败（其余不受影响）。设置页标题含当前版本号。

词库标签页（settings_{dark,light}_dict）会显示当前用户词条数与词条列表、最近学习时间；
候选窗截图（cand_{light,dark}）的候选排序也随用户词库学习漂移
（例如「不好」学过后排名上升会换掉 4/7 号候选）。用户学了新词/换方案，
或界面文案与布局改过，重跑 `python tools/regress.py --update-baseline` 重录全部 20 张，
录完再跑一次全量确认 396/396。
"""
import argparse
import ctypes
import io
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import winreg
from ctypes import wintypes as wt

import numpy as np

PIPE = r"\\.\pipe\zime-server"
SETTINGS_EXE = r"C:\Program Files\Zime\zime-settings.exe"
BASE_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "baseline")
CFG_INI = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "config.ini")


def set_welcome(val):
    """改写 config.ini 的 welcome 行（1=已看过首启欢迎，0=显示欢迎卡片），返回旧值。
    全新安装的配置是 welcome=0，设置界面第一次打开会多一张欢迎卡片、把标签栏顶下去，
    截图基线按「已看过欢迎」的状态比，所以 UI 段开始前先置 1、结束后还原。"""
    try:
        with open(CFG_INI, encoding="utf-8") as f:
            lines = f.readlines()
    except OSError:
        return None
    old = None
    out = []
    for ln in lines:
        if ln.startswith("welcome=") and old is None:
            old = ln.strip().split("=", 1)[1]
            out.append("welcome=%s\n" % val)
        else:
            out.append(ln)
    if old is not None and old != val:
        with open(CFG_INI, "w", encoding="utf-8", newline="") as f:
            f.writelines(out)
    return old

IDS = ["shot", "trad", "ascii", "full", "punct", "bar", "settings", "voice"]
KEY_DEFAULT = {
    "shot": "alt+a",
    "trad": "ctrl+shift+f",
    "ascii": "ctrl+alt+e",
    "full": "ctrl+alt+f",
    "punct": "ctrl+alt+h",
    "bar": "ctrl+alt+b",
    "settings": "ctrl+alt+s",
    "voice": "ctrl+alt+v",
}
KEY_ON_DEFAULT = {"shot": 1, "trad": 1, "ascii": 0, "full": 0, "punct": 0, "bar": 0, "settings": 0, "voice": 0}
CHECK_FIELDS = (
    ["schema=", "emoji=", "layout=", "page=", "fuzzy=", "theme=", "fontsize=", "fontweight=",
     "cand_bg=", "cand_text=", "cand_hl=", "cand_style=", "single_py=", "sel_fill=", "sym_mid=",
     "bar_auto_hide=", "bar_hide_secs=", "bar_hide_fullscreen=",
     "ascii=", "full=", "punct=", "trad=", "welcome=",
     "autostart=", "voice_provider=", "voice_base_url=", "voice_model=", "voice_key_set=",
     "cloud_agree=", "voice_mode=", "learn=", "syncdir=", "update_url="]
    + ["hot_%s_key=" % i for i in IDS]
)

# ---------------------------------------------------------------------------
# 管道客户端
# ---------------------------------------------------------------------------


class Srv:
    def __init__(self):
        self.f = io.open(PIPE, "r+b", buffering=0)
        self.f.write(b"HELLO 5\n")
        r = self._read()
        if not r.startswith("OK 5 "):
            raise RuntimeError("HELLO 失败：%r" % r)

    def _read(self):
        buf = b""
        while not buf.endswith(b"\n"):
            c = self.f.read(1)
            if not c:
                break
            buf += c
        return buf.decode("utf-8", "replace").strip()

    def rq(self, line):
        self.f.write((line + "\n").encode("utf-8"))
        return self._read()

    def close(self):
        try:
            self.f.close()
        except OSError:
            pass


def hx(s):
    return s.encode("utf-8").hex()


def unhx(h):
    return bytes.fromhex(h).decode("utf-8")


def parse_kv(resp, head):
    assert resp.startswith(head + " ") or resp == head, resp
    kv = {}
    for tok in resp.split()[1:]:
        if "=" in tok:
            k, v = tok.split("=", 1)
            kv[k] = v
    return kv


def conf(srv):
    return parse_kv(srv.rq("CONF"), "CONF")


def stat(srv):
    return parse_kv(srv.rq("STAT"), "STAT")


def cands(srv, sp, x=0, y=0):
    r = srv.rq("CAND %s %d %d 0" % (hx(sp), x, y))
    assert r.startswith("LIST "), "CAND %r -> %r" % (sp, r)
    parts = r.split()
    n = int(parts[1])
    out = [unhx(p) for p in parts[2:]]
    assert len(out) == n, "LIST 数量不符 %r" % r
    return out


def commit(srv, sp, idx=0):
    r = srv.rq("COMMIT %s %d" % (hx(sp), idx))
    assert r.startswith("TEXT "), "COMMIT %r -> %r" % (sp, r)
    return unhx(r.split()[1])


# ---------------------------------------------------------------------------
# 结果收集
# ---------------------------------------------------------------------------


class Runner:
    def __init__(self):
        self.items = []

    def check(self, name, cond, detail=""):
        st = "PASS" if cond else "FAIL"
        self.items.append((st, name, str(detail)))
        if cond:
            print("  [PASS] %s" % name)
        else:
            print("  [FAIL] %s%s" % (name, ("  <- " + str(detail)) if detail else ""))
        return bool(cond)

    def eq(self, name, got, exp):
        return self.check(name, got == exp, "got=%r exp=%r" % (got, exp))

    def summary(self):
        p = sum(1 for s, _, _ in self.items if s == "PASS")
        f = len(self.items) - p
        print("\n===== 回归结果：%d 项，PASS %d，FAIL %d =====" % (len(self.items), p, f))
        if f:
            print("失败项：")
            for s, n, d in self.items:
                if s == "FAIL":
                    print("  - %s%s" % (n, ("  <- " + d) if d else ""))
        return f


# ---------------------------------------------------------------------------
# 1. 协议基础
# ---------------------------------------------------------------------------


def sec_proto(r, srv):
    print("\n[proto] 协议基础")
    r.eq("HELLO 5", srv.rq("HELLO 5"), "OK 5 zime-server-%s" % os.environ.get("ZIME_VER", "1.6.7"))
    r.eq("HELLO 4 拒绝", srv.rq("HELLO 4"), "ERR version expect 5")
    r.eq("PING", srv.rq("PING"), "PONG")

    kv = conf(srv)
    need = ["schema", "emoji", "layout", "page", "fuzzy", "theme", "fontsize", "fontweight",
            "cand_bg", "cand_text", "cand_hl", "cand_style", "single_py", "sel_fill", "sym_mid",
            "bar_auto_hide", "bar_hide_secs", "bar_hide_fullscreen", "autostart",
            "voice_provider", "voice_base_url", "voice_model", "voice_key_set", "cloud_agree",
            "voice_mode", "learn", "syncdir", "update_url"] + \
        ["hot_%s" % i for i in IDS] + ["hot_%s_key" % i for i in IDS]
    miss = [k for k in need if k not in kv]
    r.check("CONF 字段齐全（含 8 组热键开关/键位 + 5 个语音云端字段 + voice_mode + learn/syncdir + update_url + 状态栏自动隐藏）", not miss, "缺 %s" % miss)
    r.check("UPDATEURL 已配置默认更新源", srv.rq("UPDATEURL").startswith("OK updateurl "))
    r.eq("SET update_url 非 http(s) 拒绝", srv.rq("SET update_url " + hx("ftp://x")), "ERR update_url")

    # 下面按「每页 9 项」断言；全新安装默认是 7，先统一到 9（结束后由 restore 还原）
    srv.rq("SET page 9")

    # 候选 / 翻页 / 上屏
    p0 = cands(srv, "nihao")
    r.check("CAND nihao → 首候选「你好」", p0 and p0[0] == "你好", p0[:3])
    r.check("CAND nihao 每页 9 项", len(p0) == 9, len(p0))
    ci = srv.rq("CURITEMS")
    r.eq("CURITEMS 当前页与 CAND nihao 一致",
         [unhx(x) for x in ci.split()[2:]] if ci.startswith("LIST ") else None, p0)
    f1 = srv.rq("FLIP 1")
    r.check("FLIP 1 → LIST 翻页成功", f1.startswith("LIST "), f1)
    p1 = [unhx(x) for x in f1.split()[2:]]
    r.check("FLIP 1 后候选与首页不同", p1 != p0 and len(p1) > 0, p1[:3])
    fb = srv.rq("FLIP -1")
    pb = [unhx(x) for x in fb.split()[2:]]
    r.check("FLIP -1 回首页", pb == p0, pb[:3])
    r.eq("COMMIT nihao #0 → 你好", commit(srv, "nihao", 0), "你好")
    # 动态词频会按历史使用重排，第 2 个词随用户词库状态变化：断言「提交结果 = 当前显示候选」
    p_after = cands(srv, "nihao")
    r.eq("COMMIT nihao #1 与显示候选一致", commit(srv, "nihao", 1), p_after[1])
    r.eq("HIDE", srv.rq("HIDE"), "OK")
    st = stat(srv)
    r.check("STAT 四字段齐全", all(k in st for k in ("ascii", "full", "punct", "trad")), st)

    # 大小写 / 词库抽样
    r.eq("大写 NIHAO 容错", cands(srv, "NIHAO")[0], "你好")
    r.eq("词库 中国", cands(srv, "zhongguo")[0], "中国")
    r.eq("词库 计算机", cands(srv, "jisuanji")[0], "计算机")
    r.eq("词库 输入法", cands(srv, "shurufa")[0], "输入法")
    srv.rq("HIDE")

    # 符号/数字/表情候选：字词优先占满首页，符号只补首页剩余空位（不再固定挤在第 5 位）
    def _word(s):
        return bool(s) and all(0x3400 <= ord(ch) <= 0x9FFF or 0xF900 <= ord(ch) <= 0xFAFF for ch in s)
    def _sym_from(cs):
        """返回首个非汉字候选的下标（之前全部为汉字）；没有非汉字返回 -1。"""
        for i, x in enumerate(cs):
            if not _word(x):
                return i
        return -1
    shi = cands(srv, "shi")
    si = _sym_from(shi)
    r.check("候选排位：shi 前四位都是汉字", len(shi) >= 5 and all(_word(x) for x in shi[:4]), shi)
    r.check("符号候选：shi 汉字之后补 🔟/⑩/❿", si >= 4 and shi[si] in ("🔟", "⑩", "❿")
            and all(not _word(x) for x in shi[si:]), shi)
    if si >= 0:
        r.eq("符号上屏：shi 符号候选与显示一致", commit(srv, "shi", si), shi[si])
    wx = cands(srv, "weixiao")
    wi = _sym_from(wx)
    r.check("候选排位：weixiao 前四位都是汉字", len(wx) >= 5 and all(_word(x) for x in wx[:4]), wx)
    r.check("符号候选：weixiao 汉字之后补表情", wi >= 4 and all(not _word(x) for x in wx[wi:]), wx)
    if wi >= 0:
        r.eq("符号上屏：weixiao 符号候选与显示一致", commit(srv, "weixiao", wi), wx[wi])
    for sp in ("hao", "yi", "a"):
        cs = cands(srv, sp)
        ci = _sym_from(cs)
        r.check("候选排位：%s 前四位汉字、其后空位补符号" % sp,
                len(cs) >= 5 and all(_word(x) for x in cs[:4]) and ci >= 4
                and all(not _word(x) for x in cs[ci:]), cs)
    srv.rq("HIDE")

    # 部分提交：多音节词先选其中一段，剩余拼音保留继续输入（telangpu → 特 + langpu）
    tc = cands(srv, "telangpu")
    if "特" in tc:
        ri = tc.index("特")
        resp = srv.rq("COMMIT %s %d" % (hx("telangpu"), ri))
        parts = resp.split()
        r.check("部分提交：telangpu 选「特」→ TEXT 特 + REM langpu",
                len(parts) == 4 and parts[0] == "TEXT" and unhx(parts[1]) == "特"
                and parts[2] == "REM" and unhx(parts[3]) == "langpu", resp)
        rc = cands(srv, "langpu")
        r.check("部分提交后剩余 langpu 候选非空", len(rc) > 0, rc[:4])
        r.eq("部分提交后选剩余 #0 不重复前缀", commit(srv, "langpu", 0), rc[0])
    else:
        r.check("部分提交：telangpu 候选含「特」", False, tc)
    srv.rq("HIDE")

    # 错误路径
    r.eq("非法 hex CAND", srv.rq("CAND zz 0 0 0"), "ERR badarg")
    r.eq("非法 hex COMMIT", srv.rq("COMMIT zz 0"), "ERR badarg")
    r.eq("未知命令", srv.rq("WAT"), "ERR unknown")
    r.eq("未知 SET 键", srv.rq("SET nope 1"), "ERR badarg")

    # V1.4.8 词频/自造词管理：只做无副作用的读/错误路径断言（会改词库的 DOWN/DEL/CLEAR/CMENU 4,5
    # 由隔离数据目录的专项脚本覆盖，不污染真实词库）
    zl = srv.rq("ZFREQ LIST")
    zp = zl.split()
    z_ok = len(zp) >= 3 and zp[:2] == ["OK", "zfreq"] and zp[2].isdigit() and len(zp) - 3 == int(zp[2])
    r.check("ZFREQ LIST → OK zfreq <n> 且行数与 n 一致", z_ok, zl[:60])
    z_bad = []
    if z_ok:
        for tok in zp[3:]:
            try:
                f = unhx(tok).split("\t")
                if len(f) != 5 or f[3] not in ("userfreq", "learned", "pinned", "custom", "suppressed"):
                    z_bad.append(tok)
                    continue
                int(f[2])
                int(f[4])
            except Exception:  # noqa: BLE001
                z_bad.append(tok)
    r.check("ZFREQ LIST 每条为 sp\\tword\\tcount\\tsource\\tts（source 合法）", z_ok and not z_bad, z_bad[:2])
    r.eq("ZFREQ LIST 过滤不存在词 → 0 行", srv.rq("ZFREQ LIST " + hx("绝不存在词xyz")), "OK zfreq 0")
    r.eq("ZFREQ 未知子命令 → ERR badarg", srv.rq("ZFREQ NOPE"), "ERR badarg")
    r.eq("ZFREQ DEL 缺词 → ERR badarg", srv.rq("ZFREQ DEL"), "ERR badarg")
    r.eq("ZFREQ DEL 坏 hex → ERR badarg", srv.rq("ZFREQ DEL zz"), "ERR badarg")
    r.eq("ZFREQ CLEAR 未知来源 → ERR badarg", srv.rq("ZFREQ CLEAR nope"), "ERR badarg")
    r.eq("CMENU 越界下标 → OK cmenu 0", srv.rq("CMENU 999999 4"), "OK cmenu 0")
    r.eq("CMENU 未知操作 → OK cmenu 0", srv.rq("CMENU 0 99"), "OK cmenu 0")
    # V1.4.8 输入法管理器：已移除列表 + 恢复错误路径（不改注册表）
    imr = srv.rq("IMREMOVED")
    ip = imr.split()
    i_ok = len(ip) >= 3 and ip[:2] == ["OK", "imremoved"] and ip[2].isdigit() and len(ip) - 3 == int(ip[2])
    i_bad = []
    if i_ok:
        for tok in ip[3:]:
            try:
                f = tok.split(":")
                if len(f) != 4 or unhx(f[0]) == "" or not f[2].isdigit():
                    i_bad.append(tok)
            except Exception:  # noqa: BLE001
                i_bad.append(tok)
    r.check("IMREMOVED → OK imremoved <n> 且每条 spec:name:order:utc 可解码", i_ok and not i_bad, i_bad[:2])
    r.eq("IMRESTORE 缺参 → ERR imrestore badarg", srv.rq("IMRESTORE"), "ERR imrestore badarg")
    r.eq("IMRESTORE 坏 hex → ERR imrestore badarg", srv.rq("IMRESTORE zz"), "ERR imrestore badarg")
    r.check("IMRESTORE 非法标识 → ERR imrestore <原因>",
            srv.rq("IMRESTORE " + hx("不是合法标识")).startswith("ERR imrestore "), "")
    r.check("IMRESTORE 未安装/无记录 → ERR imrestore <原因>",
            srv.rq("IMRESTORE " + hx("0804:DEADBEEF")).startswith("ERR imrestore "), "")

    # 对称符号：sym_mid 开启时左括号自动补全成对并带 MID 1；关闭时只输出单个符号
    r.eq("SET sym_mid 1", srv.rq("SET sym_mid 1"), "OK sym_mid 1")
    r.eq("PUNCT 40 sym_mid=1 → （） MID 1", srv.rq("PUNCT 40"), "TEXT %s MID 1" % hx("（）"))
    r.eq("PUNCT 41 右括号不补全 → ）", srv.rq("PUNCT 41"), "TEXT %s" % hx("）"))
    r.eq("SET sym_mid 0", srv.rq("SET sym_mid 0"), "OK sym_mid 0")
    r.eq("PUNCT 40 sym_mid=0 → 单个（", srv.rq("PUNCT 40"), "TEXT %s" % hx("（"))
    r.eq("SET sym_mid 1", srv.rq("SET sym_mid 1"), "OK sym_mid 1")

    # 精确符号码：si→④、yinhao→“” 追加在首页末尾，不替换字词
    si_list = cands(srv, "si")
    r.check("CAND si 含④且不挤字词",
            "④" in si_list and sum(1 for x in si_list if "\u4e00" <= x[0] <= "\u9fff") >= 6, si_list)
    yh_list = cands(srv, "yinhao")
    r.check("CAND yinhao 含“”且不挤字词",
            "“”" in yh_list and sum(1 for x in yh_list if "\u4e00" <= x[0] <= "\u9fff") >= 7, yh_list)
    srv.rq("HIDE")

    # 自定义标点键映射：覆盖 Rime 默认标点，支持单左半符号补全与居中
    punct_orig = conf(srv).get("punct_map", "-")
    r.eq("SET punct_map 34=「」", srv.rq("SET punct_map " + hx("34=「」")), "OK punct_map " + hx("34=「」"))
    r.eq("PUNCT 34 自定义「」 MID 1", srv.rq("PUNCT 34"), "TEXT %s MID 1" % hx("「」"))
    r.eq("CONF punct_map 同步", conf(srv).get("punct_map"), hx("34=「」"))
    r.eq("SET punct_map 单左半「自动补全", srv.rq("SET punct_map " + hx("34=「")), "OK punct_map " + hx("34=「"))
    r.eq("PUNCT 34 补全「」 MID 1", srv.rq("PUNCT 34"), "TEXT %s MID 1" % hx("「」"))
    r.eq("SET punct_map 非法 hex 拒绝", srv.rq("SET punct_map zz"), "ERR punct_map")
    r.eq("SET punct_map 清空", srv.rq("SET punct_map -"), "OK punct_map -")
    r.eq("PUNCT 34 恢复默认", srv.rq("PUNCT 34"), "TEXT %s MID 1" % hx("“”"))
    # 还原测试前的自定义标点规则（新安装默认含 91=「」;123=〔〕，不能让回归把它清掉）
    srv.rq("SET punct_map " + punct_orig)
    r.eq("CONF punct_map 恢复测试前值", conf(srv).get("punct_map"), punct_orig)

    # 全角开关：英文模式（ascii=1）上屏原始 ASCII，再经 to_fullwidth 转全角
    srv.rq("SET ascii 1")
    r.check("SET full 1", srv.rq("SET full 1").startswith("STAT "), "")
    r.eq("全角开启后 COMMIT abc → ａｂｃ", commit(srv, "abc", 0), "ａｂｃ")
    r.check("SET full 0", srv.rq("SET full 0").startswith("STAT "), "")
    r.eq("全角关闭后 COMMIT abc → abc", commit(srv, "abc", 0), "abc")
    srv.rq("SET ascii 0")
    srv.rq("HIDE")


# ---------------------------------------------------------------------------
# 1b. 状态栏显隐：输入时显示、停止输入满等待时长自动隐藏
# ---------------------------------------------------------------------------


def bar_visible():
    return bool(find_window(cls="ZimeStatusBar"))


def wait_bar(vis, timeout):
    """轮询直到状态栏可见性等于 vis；返回是否在超时内达到。"""
    t0 = time.time()
    while time.time() - t0 < timeout:
        if bar_visible() == vis:
            return True
        time.sleep(0.05)
    return False


def zime_classes():
    """按桌面 z-order 自上而下返回可见的 Zime 顶层窗口类名（EnumWindows 顺序即从上到下）。"""
    out = []
    proc_t = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)

    def cb(h, l):
        b = ctypes.create_unicode_buffer(128)
        u.GetClassNameW(h, b, 128)
        if b.value.startswith("Zime") and u.IsWindowVisible(h):
            out.append(b.value)
        return True

    u.EnumWindows(proc_t(cb), 0)
    return out


def sec_barhide(r, srv):
    print("\n[barhide] 状态栏输入显示 / 停止输入自动隐藏")
    snap = conf(srv)
    old_auto = snap.get("bar_auto_hide", "1")
    old_secs = snap.get("bar_hide_secs", "60")
    # 鼠标停在状态栏上时不会收起：先把光标挪到屏幕顶部中央，结束后还原
    old_cur = wt.POINT()
    u.GetCursorPos(ctypes.byref(old_cur))
    sw = u.GetSystemMetrics(0)
    u.SetCursorPos(max(10, sw // 2), 12)
    try:
        # 1) 关闭自动隐藏：输入后显示，停止输入也不收起；HIDE 只收候选窗、不隐藏状态栏
        srv.rq("SET bar_auto_hide 0")
        srv.rq("SET bar_hide_secs 1")
        srv.rq("CAND %s 0 0 0" % hx("ni"))
        time.sleep(0.25)
        r.check("输入后状态栏显示", bar_visible(), "")
        srv.rq("HIDE")
        time.sleep(1.5)
        r.check("关闭自动隐藏：停手 1.5s 仍显示（HIDE 不再收起状态栏）", bar_visible(), "")

        # 2) 开启自动隐藏（等待 1 秒）：输入后显示，停手满 1 秒自动隐藏
        srv.rq("SET bar_auto_hide 1")
        srv.rq("CAND %s 0 0 0" % hx("ni"))
        time.sleep(0.3)
        r.check("开启自动隐藏：输入后立即显示", bar_visible(), "")
        time.sleep(1.5)
        r.check("停止输入满等待时长后自动隐藏", not bar_visible(), "")

        # 3) 光标在输入处（无按键）即显示；失活不秒收起、按等待时长到点才藏；切走输入法约 0.2 秒收起
        srv.rq("IMEACTIVE 1 424242 424242 act")
        time.sleep(0.35)
        if bar_visible():
            # 前台本身是活跃的 Zime 宿主（如桌面 / 任务栏 explorer，自动化测试时前台常是它）时，
            # 状态栏出现属正常；这里确认与前台无关的 424242 不会被当常驻宿主钉住状态栏——
            # 它不刷新计时，状态栏仍按等待时长（当前 1 秒）回到隐藏
            r.check("与前台无关的 IMEACTIVE 1 不会让状态栏常驻（按等待时长回到隐藏）", wait_bar(False, 3.0), "")
        else:
            r.check("与前台无关的 IMEACTIVE 1 不会让隐藏的状态栏闪现", True, "")
        fg = u.GetForegroundWindow()
        fpid, ftid = 0, 0
        if fg:
            _p = wt.DWORD()
            ftid = u.GetWindowThreadProcessId(fg, ctypes.byref(_p))
            fpid = _p.value
        if fpid:
            # 点击输入框（文档焦点变化 doc，没有任何按键）→ 状态栏出现
            srv.rq("SET bar_hide_secs 2")
            srv.rq("IMEACTIVE 1 %d %d doc" % (fpid, ftid))
            time.sleep(0.3)
            r.check("点击输入处（IMEACTIVE 1 doc，无按键）状态栏出现", bar_visible(), "")
            # 失活但未切走输入法（文档焦点变化 doc，不是 off）：不立即收起，仍按等待时长（2 秒）到点才藏
            srv.rq("IMEACTIVE 0 %d %d doc" % (fpid, ftid))
            time.sleep(0.5)
            r.check("失活但不切走输入法（IMEACTIVE 0 doc）不立即收起", bar_visible(), "")
            time.sleep(1.6)
            r.check("失活后仍按等待时长（2 秒）到点才收起", not bar_visible(), "")
            # 切回 Zime（Activate act）→ 再次出现；等待时长设 5 秒，避免到点隐藏干扰下面的撤销用例
            srv.rq("SET bar_hide_secs 5")
            srv.rq("IMEACTIVE 1 %d %d act" % (fpid, ftid))
            time.sleep(0.3)
            r.check("切回 Zime（IMEACTIVE 1 act）状态栏再次出现", bar_visible(), "")
            # 切到别的输入法（Deactivate off）→ 约 0.2 秒后收起（不是硬切）
            srv.rq("IMEACTIVE 0 %d %d off" % (fpid, ftid))
            time.sleep(0.55)
            r.check("切到别的输入法（IMEACTIVE 0 off）约 0.2 秒后收起", not bar_visible(), "")
            # 切走又立刻切回（0.2 秒撤销窗口内）：短延迟收起被撤销，状态栏不闪退
            srv.rq("IMEACTIVE 1 %d %d act" % (fpid, ftid))
            time.sleep(0.3)
            r.check("切回 Zime 后状态栏再次出现（撤销用例前置）", bar_visible(), "")
            srv.rq("IMEACTIVE 0 %d %d off" % (fpid, ftid))
            srv.rq("IMEACTIVE 1 %d %d act" % (fpid, ftid))
            time.sleep(0.6)
            r.check("切走又立刻切回：状态栏不闪退（撤销 0.2 秒短延迟收起）", bar_visible(), "")
            srv.rq("IMEACTIVE 0 %d %d off" % (fpid, ftid))
            time.sleep(0.55)
            r.check("再次切走后状态栏收起", not bar_visible(), "")
            srv.rq("SET bar_hide_secs 1")
            srv.rq("CAND %s 0 0 0" % hx("hao"))
            time.sleep(0.3)
            r.check("隐藏后再次输入重新显示", bar_visible(), "")
            srv.rq("IMEACTIVE 0 %d %d off" % (fpid, ftid))
            time.sleep(0.55)
        else:
            srv.rq("CAND %s 0 0 0" % hx("hao"))
            time.sleep(0.3)
            r.check("隐藏后再次输入立即重新显示", bar_visible(), "")
        srv.rq("HIDE")
        time.sleep(0.2)

        # 4) 持续输入会续期：每 0.6 秒输入一次，总时长远超 1 秒仍保持显示
        for _ in range(4):
            srv.rq("CAND %s 0 0 0" % hx("ni"))
            time.sleep(0.6)
        r.check("持续输入不断续期（超过等待时长仍显示）", bar_visible(), "")
        time.sleep(1.5)
        r.check("停手满等待时长后再次隐藏", not bar_visible(), "")

        # 5) 等待时长生效：2 秒 → 1.2 秒仍显示、2.5 秒已隐藏
        srv.rq("SET bar_hide_secs 2")
        srv.rq("CAND %s 0 0 0" % hx("ni"))
        time.sleep(1.2)
        r.check("等待 2 秒：1.2 秒时仍显示", bar_visible(), "")
        time.sleep(1.3)
        r.check("等待 2 秒：2.5 秒时已隐藏", not bar_visible(), "")

        # 6) 关闭→开启自动隐藏：已显示的状态栏按当前等待时长续计时并到点收起
        srv.rq("SET bar_auto_hide 0")
        srv.rq("SET bar_hide_secs 1")
        srv.rq("CAND %s 0 0 0" % hx("ni"))
        time.sleep(0.25)
        srv.rq("SET bar_auto_hide 1")
        time.sleep(1.5)
        r.check("关闭转开启自动隐藏后，到点自动收起", not bar_visible(), "")

        # 7) 层级：候选窗必须压在状态栏之上（两者同为置顶窗；状态栏显示/拖动会置顶自己，
        #    服务端随后把候选窗重新压回最上）
        srv.rq("SET bar_auto_hide 1")
        srv.rq("SET bar_hide_secs 5")
        srv.rq("CAND %s 300 300 0" % hx("nihao"))
        time.sleep(0.5)
        zs = zime_classes()
        r.check("候选窗与状态栏同时可见", "ZimeCandidateWindow" in zs and "ZimeStatusBar" in zs, str(zs))
        if "ZimeCandidateWindow" in zs and "ZimeStatusBar" in zs:
            r.check("候选窗在状态栏之上（z-order）", zs.index("ZimeCandidateWindow") < zs.index("ZimeStatusBar"), str(zs))
        # 再次输入（状态栏重新置顶）后候选窗仍在最上
        srv.rq("CAND %s 320 300 0" % hx("nihao"))
        time.sleep(0.35)
        zs = zime_classes()
        r.check("再次输入后候选窗与状态栏同时可见", "ZimeCandidateWindow" in zs and "ZimeStatusBar" in zs, str(zs))
        if "ZimeCandidateWindow" in zs and "ZimeStatusBar" in zs:
            r.check("再次输入后候选窗仍在状态栏之上", zs.index("ZimeCandidateWindow") < zs.index("ZimeStatusBar"), str(zs))
        srv.rq("HIDE")
        time.sleep(0.2)

        # 8) 全屏避让：前台为覆盖整个显示器的全屏窗口时，输入也不显示状态栏；退出全屏后恢复
        fs_hwnd = None
        try:
            srv.rq("SET bar_hide_fullscreen 1")
            srv.rq("SET bar_hide_secs 5")
            fs_hwnd = make_fullscreen_window()
            if fs_hwnd and u.GetForegroundWindow() == fs_hwnd:
                time.sleep(0.35)
                srv.rq("CAND %s 0 0 0" % hx("ni"))
                time.sleep(0.45)
                r.check("前台全屏窗口时输入也不显示状态栏（全屏避让）", not bar_visible(), "")
                destroy_fullscreen_window(fs_hwnd)
                fs_hwnd = None
                time.sleep(0.35)
                srv.rq("CAND %s 0 0 0" % hx("ni"))
                time.sleep(0.45)
                r.check("退出全屏后再次输入状态栏恢复显示", bar_visible(), "")
            else:
                r.check("全屏避让验证（当前环境无法把测试窗置前台，跳过）", True, "skip")
        finally:
            if fs_hwnd:
                destroy_fullscreen_window(fs_hwnd)
            srv.rq("SET bar_hide_fullscreen %s" % snap.get("bar_hide_fullscreen", "1"))
            srv.rq("HIDE")
    finally:
        srv.rq("HIDE")
        srv.rq("SET bar_auto_hide %s" % old_auto)
        srv.rq("SET bar_hide_secs %s" % old_secs)
        u.SetCursorPos(old_cur.x, old_cur.y)


# ---------------------------------------------------------------------------
# 2. SET 配置项
# ---------------------------------------------------------------------------


def sec_set(r, srv):
    print("\n[set] SET 配置项往返")
    # 每页候选数
    r.eq("SET page 5", srv.rq("SET page 5"), "OK page 5")
    r.eq("CONF page=5", conf(srv).get("page"), "5")
    r.check("每页 5 项生效", len(cands(srv, "nihao")) <= 5 and len(cands(srv, "nihao")) > 0,
            len(cands(srv, "nihao")))
    r.eq("SET page 9", srv.rq("SET page 9"), "OK page 9")
    r.eq("CONF page=9", conf(srv).get("page"), "9")
    r.eq("每页 9 项生效", len(cands(srv, "nihao")), 9)
    srv.rq("HIDE")

    # 排列方向
    r.eq("SET layout vertical", srv.rq("SET layout vertical"), "OK layout vertical")
    r.eq("CONF layout=vertical", conf(srv).get("layout"), "vertical")
    r.eq("SET layout horizontal", srv.rq("SET layout horizontal"), "OK layout horizontal")
    r.eq("CONF layout=horizontal", conf(srv).get("layout"), "horizontal")

    # 主题
    for mode in ("dark", "light", "auto"):
        r.eq("SET theme %s" % mode, srv.rq("SET theme %s" % mode), "OK theme %s" % mode)
        r.eq("CONF theme=%s" % mode, conf(srv).get("theme"), mode)
    r.eq("SET theme blue 拒绝", srv.rq("SET theme blue"), "ERR theme blue")
    r.eq("非法主题不改配置", conf(srv).get("theme"), "auto")

    # 外观自定义：候选窗字号 / 字重 / 背景色 / 文字色
    r.eq("SET fontsize 25", srv.rq("SET fontsize 25"), "OK fontsize 25")
    r.eq("CONF fontsize=25", conf(srv).get("fontsize"), "25")
    r.eq("SET fontsize 99 拒绝", srv.rq("SET fontsize 99"), "ERR fontsize range")
    r.eq("非法字号不改配置", conf(srv).get("fontsize"), "25")
    r.eq("SET fontsize 21", srv.rq("SET fontsize 21"), "OK fontsize 21")
    r.eq("SET fontweight 600", srv.rq("SET fontweight 600"), "OK fontweight 600")
    r.eq("CONF fontweight=600", conf(srv).get("fontweight"), "600")
    r.eq("SET fontweight 550 拒绝", srv.rq("SET fontweight 550"), "ERR fontweight range")
    r.eq("非法字重不改配置", conf(srv).get("fontweight"), "600")
    r.eq("SET fontweight 400", srv.rq("SET fontweight 400"), "OK fontweight 400")
    r.eq("SET cand_bg #f7f5ef → 规范成大写", srv.rq("SET cand_bg #f7f5ef"), "OK cand_bg #F7F5EF")
    r.eq("CONF cand_bg 规范值", conf(srv).get("cand_bg"), "#F7F5EF")
    r.eq("SET cand_bg zzz 拒绝", srv.rq("SET cand_bg zzz"), "ERR cand_bg color")
    r.eq("非法颜色不改配置", conf(srv).get("cand_bg"), "#F7F5EF")
    r.eq("SET cand_bg auto", srv.rq("SET cand_bg auto"), "OK cand_bg auto")
    r.eq("CONF cand_bg=auto", conf(srv).get("cand_bg"), "auto")
    r.eq("SET cand_text #ffffff → 规范成大写", srv.rq("SET cand_text #ffffff"), "OK cand_text #FFFFFF")
    r.eq("CONF cand_text 规范值", conf(srv).get("cand_text"), "#FFFFFF")
    r.eq("SET cand_text auto", srv.rq("SET cand_text auto"), "OK cand_text auto")
    r.eq("SET cand_hl #f59e0b → 规范成大写", srv.rq("SET cand_hl #f59e0b"), "OK cand_hl #F59E0B")
    r.eq("CONF cand_hl 规范值", conf(srv).get("cand_hl"), "#F59E0B")
    r.eq("SET cand_hl zzz 拒绝", srv.rq("SET cand_hl zzz"), "ERR cand_hl color")
    r.eq("非法首选色不改配置", conf(srv).get("cand_hl"), "#F59E0B")
    r.eq("SET cand_hl auto", srv.rq("SET cand_hl auto"), "OK cand_hl auto")
    r.eq("CONF cand_hl=auto", conf(srv).get("cand_hl"), "auto")

    # 候选窗形态（双行 / 单行紧凑 / 单行折行 / 展开面板）与单行拼音开关
    r.eq("SET cand_style single", srv.rq("SET cand_style single"), "OK cand_style single")
    r.eq("CONF cand_style=single", conf(srv).get("cand_style"), "single")
    r.eq("SET cand_style single_wrap", srv.rq("SET cand_style single_wrap"), "OK cand_style single_wrap")
    r.eq("CONF cand_style=single_wrap", conf(srv).get("cand_style"), "single_wrap")
    r.eq("SET cand_style panel", srv.rq("SET cand_style panel"), "OK cand_style panel")
    r.eq("CONF cand_style=panel", conf(srv).get("cand_style"), "panel")
    r.eq("SET cand_style bogus 拒绝", srv.rq("SET cand_style bogus"), "ERR cand_style")
    r.eq("非法形态不改配置", conf(srv).get("cand_style"), "panel")
    r.eq("SET cand_style double", srv.rq("SET cand_style double"), "OK cand_style double")
    r.eq("CONF cand_style=double", conf(srv).get("cand_style"), "double")
    r.eq("SET single_py 0", srv.rq("SET single_py 0"), "OK single_py 0")
    r.eq("CONF single_py=0", conf(srv).get("single_py"), "0")
    r.eq("SET single_py 1", srv.rq("SET single_py 1"), "OK single_py 1")
    r.eq("CONF single_py=1", conf(srv).get("single_py"), "1")
    r.eq("SET sel_fill 0", srv.rq("SET sel_fill 0"), "OK sel_fill 0")
    r.eq("CONF sel_fill=0", conf(srv).get("sel_fill"), "0")
    r.eq("SET sel_fill 1", srv.rq("SET sel_fill 1"), "OK sel_fill 1")
    r.eq("CONF sel_fill=1", conf(srv).get("sel_fill"), "1")

    # 状态栏自动隐藏：开关（只收 0 / 1）与等待时长（1–3600 秒）
    r.eq("SET bar_auto_hide 0", srv.rq("SET bar_auto_hide 0"), "OK bar_auto_hide 0")
    r.eq("CONF bar_auto_hide=0", conf(srv).get("bar_auto_hide"), "0")
    r.eq("SET bar_auto_hide 1", srv.rq("SET bar_auto_hide 1"), "OK bar_auto_hide 1")
    r.eq("CONF bar_auto_hide=1", conf(srv).get("bar_auto_hide"), "1")
    r.eq("SET bar_auto_hide true 拒绝", srv.rq("SET bar_auto_hide true"), "ERR bar_auto_hide")
    r.eq("非法自动隐藏开关不改配置", conf(srv).get("bar_auto_hide"), "1")
    r.eq("SET bar_hide_secs 5", srv.rq("SET bar_hide_secs 5"), "OK bar_hide_secs 5")
    r.eq("CONF bar_hide_secs=5", conf(srv).get("bar_hide_secs"), "5")
    for bad in ("0", "3601", "abc", "-1"):
        r.eq("SET bar_hide_secs %s 拒绝" % bad, srv.rq("SET bar_hide_secs %s" % bad), "ERR bar_hide_secs")
    r.eq("非法等待时长不改配置", conf(srv).get("bar_hide_secs"), "5")
    r.eq("SET bar_hide_secs 1 下限", srv.rq("SET bar_hide_secs 1"), "OK bar_hide_secs 1")
    r.eq("CONF bar_hide_secs=1", conf(srv).get("bar_hide_secs"), "1")
    r.eq("SET bar_hide_secs 3600 上限", srv.rq("SET bar_hide_secs 3600"), "OK bar_hide_secs 3600")
    r.eq("CONF bar_hide_secs=3600", conf(srv).get("bar_hide_secs"), "3600")
    r.eq("SET bar_hide_secs 60", srv.rq("SET bar_hide_secs 60"), "OK bar_hide_secs 60")
    r.eq("CONF bar_hide_secs=60", conf(srv).get("bar_hide_secs"), "60")
    # 全屏应用时状态栏避让（只收 0 / 1）
    r.eq("SET bar_hide_fullscreen 0", srv.rq("SET bar_hide_fullscreen 0"), "OK bar_hide_fullscreen 0")
    r.eq("CONF bar_hide_fullscreen=0", conf(srv).get("bar_hide_fullscreen"), "0")
    r.eq("SET bar_hide_fullscreen 1", srv.rq("SET bar_hide_fullscreen 1"), "OK bar_hide_fullscreen 1")
    r.eq("CONF bar_hide_fullscreen=1", conf(srv).get("bar_hide_fullscreen"), "1")
    r.eq("SET bar_hide_fullscreen true 拒绝", srv.rq("SET bar_hide_fullscreen true"), "ERR bar_hide_fullscreen")
    r.eq("非法全屏避让开关不改配置", conf(srv).get("bar_hide_fullscreen"), "1")

    # 输入方案
    r.eq("SET schema 不存在拒绝", srv.rq("SET schema nope_schema"), "ERR schema nope_schema")
    r.eq("SET schema double_pinyin", srv.rq("SET schema double_pinyin"), "OK schema double_pinyin")
    r.eq("CONF schema=double_pinyin", conf(srv).get("schema"), "double_pinyin")
    d = cands(srv, "nihk")  # 自然码：nihao → nihk
    r.check("双拼自然码 nihk → 首候选「你好」", d and d[0] == "你好", d[:3])
    srv.rq("HIDE")
    r.eq("SET schema rime_ice", srv.rq("SET schema rime_ice"), "OK schema rime_ice")
    r.eq("CONF schema=rime_ice", conf(srv).get("schema"), "rime_ice")
    r.eq("回全拼 nihao → 你好", cands(srv, "nihao")[0], "你好")
    srv.rq("HIDE")

    # 输入状态四开关（SET 返回最新 STAT）
    for k, resp_key in (("ascii", "ascii"), ("full", "full"), ("punct", "punct"), ("trad", "trad")):
        s1 = parse_kv(srv.rq("SET %s 1" % k), "STAT")
        s2 = parse_kv(srv.rq("SET %s 0" % k), "STAT")
        r.check("SET %s 1 → STAT %s=1" % (k, k), s1.get(resp_key) == "1", s1)
        r.check("SET %s 0 → STAT %s=0" % (k, k), s2.get(resp_key) == "0", s2)

    # Emoji 开关：emoji=1 时 rime-ice 会给 xiao 补充 emoji 词条（😄/😊 等）
    emoji0 = conf(srv).get("emoji", "1")
    srv.rq("SET emoji 0")
    c0 = cands(srv, "xiao")
    r.eq("SET emoji 1", srv.rq("SET emoji 1"), "OK emoji 1")
    r.eq("CONF emoji=1", conf(srv).get("emoji"), "1")
    c1 = cands(srv, "xiao")
    r.check("emoji=1 时 xiao 候选增加 emoji 词条",
            c1 != c0 and any(c in c1 for c in ("😄", "😊")), c1)
    r.eq("SET emoji 0", srv.rq("SET emoji 0"), "OK emoji 0")
    r.eq("CONF emoji=0", conf(srv).get("emoji"), "0")
    c2 = cands(srv, "xiao")
    r.check("emoji=0 复原候选", c2 == c0, c2)
    srv.rq("SET emoji %s" % emoji0)
    srv.rq("HIDE")

    # 开机自启（注册表实测）
    r.eq("SET autostart 0", srv.rq("SET autostart 0"), "OK autostart 0")
    r.eq("CONF autostart=0", conf(srv).get("autostart"), "0")
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run") as k:
            winreg.QueryValueEx(k, "Zime")
        gone = False
    except FileNotFoundError:
        gone = True
    r.check("autostart=0 → HKCU Run 无 Zime 项", gone, "注册表仍有 Zime")
    r.eq("SET autostart 1", srv.rq("SET autostart 1"), "OK autostart 1")
    r.eq("CONF autostart=1", conf(srv).get("autostart"), "1")
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run") as k:
            val, _ = winreg.QueryValueEx(k, "Zime")
    except FileNotFoundError:
        val = ""
    r.check("autostart=1 → HKCU Run 指向 zime-server.exe", "zime-server.exe" in str(val), val)

    # 语音触发方式（voice_mode：hold 按住说话松手结束 / toggle 按一下开始再按一下结束）
    r.eq("CONF voice_mode 默认 hold", conf(srv).get("voice_mode"), "hold")
    r.eq("SET voice_mode toggle", srv.rq("SET voice_mode toggle"), "OK voice_mode toggle")
    r.eq("CONF voice_mode=toggle", conf(srv).get("voice_mode"), "toggle")
    r.eq("SET voice_mode 大小写不敏感", srv.rq("SET voice_mode HOLD"), "OK voice_mode hold")
    r.eq("CONF voice_mode=hold", conf(srv).get("voice_mode"), "hold")
    r.eq("SET voice_mode 非法值拒绝", srv.rq("SET voice_mode press"), "ERR voice_mode")
    r.eq("CONF voice_mode 仍为 hold", conf(srv).get("voice_mode"), "hold")

    # 主题预设已移除，仅保留逐项自定义 / 候选窗不透明度 / 投影 / 状态栏按钮显示
    r.eq("SET theme_preset 已移除", srv.rq("SET theme_preset paper"), "ERR badarg")
    r.eq("CONF 不含 theme_preset", conf(srv).get("theme_preset"), None)
    r.eq("SET cand_opacity 90", srv.rq("SET cand_opacity 90"), "OK cand_opacity 90")
    r.eq("CONF cand_opacity=90", conf(srv).get("cand_opacity"), "90")
    for bad in ("84", "101", "abc", "-5"):
        r.eq("SET cand_opacity %s 拒绝" % bad, srv.rq("SET cand_opacity %s" % bad), "ERR cand_opacity")
    r.eq("非法不透明度不改配置", conf(srv).get("cand_opacity"), "90")
    r.eq("SET cand_opacity 85 下限", srv.rq("SET cand_opacity 85"), "OK cand_opacity 85")
    r.eq("SET cand_opacity 100 上限", srv.rq("SET cand_opacity 100"), "OK cand_opacity 100")
    r.eq("SET cand_shadow 0", srv.rq("SET cand_shadow 0"), "OK cand_shadow 0")
    r.eq("CONF cand_shadow=0", conf(srv).get("cand_shadow"), "0")
    r.eq("SET cand_shadow 1", srv.rq("SET cand_shadow 1"), "OK cand_shadow 1")
    r.eq("CONF cand_shadow=1", conf(srv).get("cand_shadow"), "1")
    r.eq("SET bar_show 子集规范化", srv.rq("SET bar_show settings,ascii,shot"),
         "OK bar_show ascii,shot,settings")
    r.eq("CONF bar_show 规范值", conf(srv).get("bar_show"), "ascii,shot,settings")
    r.eq("SET bar_show 空/all 恢复全部", srv.rq("SET bar_show all"),
         "OK bar_show ascii,full,punct,trad,shot,voice,settings")
    r.eq("CONF bar_show=全部", conf(srv).get("bar_show"), "ascii,full,punct,trad,shot,voice,settings")


# ---------------------------------------------------------------------------
# 2b. 自定义短语（V1.4.9 T6）
# ---------------------------------------------------------------------------


def sec_phrase(r, srv):
    print("\n[phrase] 自定义短语：添加 / 注入 / 去重 / 校验 / 删除")
    code = "zzphrt6"
    phrase = "测试短语T6"
    srv.rq("ZPHRASE DEL %s %s" % (hx(phrase), hx(code)))
    r.eq("ZPHRASE ADD 非法代码拒绝", srv.rq("ZPHRASE ADD %s %s" % (hx("bad-code"), hx(phrase))), "ERR zphrase")
    r.eq("ZPHRASE ADD 空短语拒绝", srv.rq("ZPHRASE ADD %s %s" % (hx(code), hx("   "))), "ERR zphrase")
    r.eq("ZPHRASE ADD 新短语", srv.rq("ZPHRASE ADD %s %s" % (hx(code), hx(phrase))), "OK zphraseadd 1")
    r.eq("ZPHRASE ADD 重复不新增", srv.rq("ZPHRASE ADD %s %s" % (hx(code), hx(phrase))), "OK zphraseadd 0")
    lst = srv.rq("ZPHRASE LIST %s" % hx(code))
    parts = lst.split()
    ok_lst = len(parts) == 4 and parts[:3] == ["OK", "zphrase", "1"]
    if ok_lst:
        ok_lst = unhx(parts[3]).split("\t") == [code, phrase]
    r.check("ZPHRASE LIST 含新短语（代码与正文）", ok_lst, lst)
    # 注入：代码完整输入时短语排候选最前
    c = cands(srv, code)
    r.check("输入短语代码 → 短语排首页最前", bool(c) and c[0] == phrase, c[:3])
    srv.rq("HIDE")
    # 大小写不敏感
    c2 = cands(srv, code.upper())
    r.check("短语代码大小写不敏感", bool(c2) and c2[0] == phrase, c2[:3])
    srv.rq("HIDE")
    # ZFREQ LIST 同步列出短语来源
    zl = srv.rq("ZFREQ LIST %s" % hx(phrase))
    zp = zl.split()
    zrows = [unhx(x) for x in zp[3:]] if zp[:2] == ["OK", "zfreq"] else []
    ok_zl = any(row.split("\t")[:4] == [code, phrase, "0", "phrase"] for row in zrows)
    r.check("ZFREQ LIST 含自定义短语来源（phrase）", ok_zl, zl[:160])
    # 删除
    r.eq("ZPHRASE DEL 删除短语", srv.rq("ZPHRASE DEL %s %s" % (hx(phrase), hx(code))), "OK zphrasedel 1")
    r.eq("ZPHRASE DEL 再删为 0", srv.rq("ZPHRASE DEL %s %s" % (hx(phrase), hx(code))), "OK zphrasedel 0")
    c3 = cands(srv, code)
    r.check("删除后不再注入短语", phrase not in c3, c3[:3])
    srv.rq("HIDE")


# ---------------------------------------------------------------------------
# 2c. 配置导出 / 导入（V1.4.9 T9）
# ---------------------------------------------------------------------------


def sec_cfg(r, srv):
    import os
    import tempfile
    print("\n[cfg] 配置导出 / 导入")
    tmp = tempfile.gettempdir()
    good = os.path.join(tmp, "zime_regress_cfg_%d.ini" % os.getpid())
    good2 = os.path.join(tmp, "zime_regress_cfg2_%d.ini" % os.getpid())
    missing = os.path.join(tmp, "zime_regress_missing_%d.ini" % os.getpid())
    for f in (good, good2, missing):
        try:
            os.remove(f)
        except OSError:
            pass
    orig_page = conf(srv).get("page", "9")
    bak = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "config.ini.bak")
    bak_existed = os.path.isfile(bak)
    r.eq("CFGEXPORT 相对路径拒绝", srv.rq("CFGEXPORT " + hx("relative.ini")), "ERR cfgexport")
    r.eq("CFGIMPORT 不存在的文件拒绝", srv.rq("CFGIMPORT " + hx(missing)), "ERR cfgimport")
    r.eq("CFGIMPORT 相对路径拒绝", srv.rq("CFGIMPORT " + hx("relative.ini")), "ERR cfgimport")
    srv.rq("SET page 5")
    resp = srv.rq("CFGEXPORT " + hx(good))
    r.check("CFGEXPORT 导出成功", resp.startswith("OK cfgexport ") and os.path.isfile(good), resp)
    exported = ""
    try:
        exported = open(good, "r", encoding="utf-8").read()
    except OSError:
        pass
    r.check("导出文件包含 config.ini 规范键", "schema=" in exported and "page=5" in exported, exported[:80])
    sop = srv.rq("CFGIMPORT " + hx(good))
    r.check("CFGIMPORT 导入成功并返回配置项数", sop.startswith("OK cfgimport ") and int(sop.split()[-1]) >= 20, sop)
    r.eq("导入后外观/状态类配置即时回写", conf(srv).get("page"), "5")
    r.check("导入自动备份 config.ini.bak", os.path.isfile(bak), "")
    # 修改导出文件中的每页候选数为 7，再导入验证生效；最后恢复原值
    try:
        with open(good2, "w", encoding="utf-8") as f:
            f.write(exported.replace("page=5", "page=7"))
    except OSError:
        pass
    srv.rq("SET page 5")
    resp2 = srv.rq("CFGIMPORT " + hx(good2))
    r.check("CFGIMPORT 修改后的导出文件成功", resp2.startswith("OK cfgimport "), resp2)
    r.eq("导入文件中的 page=7 已生效", conf(srv).get("page"), "7")
    srv.rq("SET page %s" % orig_page)
    for f in (good, good2):
        try:
            os.remove(f)
        except OSError:
            pass
    if not bak_existed:
        try:
            os.remove(bak)
        except OSError:
            pass


# ---------------------------------------------------------------------------
# 3. 细粒度模糊音
# ---------------------------------------------------------------------------


def sec_fuzzy(r, srv):
    print("\n[fuzzy] 细粒度模糊音（逐项）")
    # 基线必须在不启用任何模糊音时取（上一轮/用户配置里的模糊音不能带进来）
    srv.rq("SET fuzzy")
    base_si = cands(srv, "si")
    base_xing = cands(srv, "xing")
    base_zhi = cands(srv, "zhi")
    r.check("基线 si 首页无「是」", "是" not in base_si, base_si[:4])
    r.check("基线 xing 首页无「新/心/信」",
            not any(c in base_xing for c in ("新", "心", "信")), base_xing[:6])

    r.eq("SET fuzzy sh-s", srv.rq("SET fuzzy sh-s"), "OK fuzzy sh-s")
    r.eq("CONF fuzzy=sh-s", conf(srv).get("fuzzy"), "sh-s")
    si_sh = cands(srv, "si")
    r.check("sh-s：si 出现「是」", "是" in si_sh, si_sh)
    r.check("sh-s：si 候选与基线不同", si_sh != base_si, si_sh[:4])
    r.check("sh-s 只影响所选方向：xing 不变", cands(srv, "xing") == base_xing, "")

    r.eq("SET fuzzy sh-s,in=ing", srv.rq("SET fuzzy sh-s,in=ing"), "OK fuzzy sh-s,in=ing")
    r.eq("CONF fuzzy=sh-s,in=ing", conf(srv).get("fuzzy"), "sh-s,in=ing")
    xing2 = cands(srv, "xing")
    r.check("in=ing：xing 混入前鼻音候选（新/心/信/欣）",
            any(c in xing2 for c in ("新", "心", "信", "欣")), xing2)
    # 对称档：反向也生效（打 xin 能出后鼻音「行/性/星」）
    xin2 = cands(srv, "xin")
    r.check("in=ing 反向：xin 混入后鼻音候选（行/性/星）",
            any(c in xin2 for c in ("行", "性", "星")), xin2)
    r.check("逗号列表两项同时生效：si 仍含「是」", "是" in cands(srv, "si"), "")
    r.check("in=ing 只影响所选方向：zhi 不变", cands(srv, "zhi") == base_zhi, "")

    r.eq("SET fuzzy zcs（老档位兼容）", srv.rq("SET fuzzy zcs"), "OK fuzzy zcs")
    si_zcs = cands(srv, "si")
    zhi_zcs = cands(srv, "zhi")
    r.check("zcs：si 含翘舌字「是/失」", ("是" in si_zcs or "失" in si_zcs), si_zcs)
    r.check("zcs：zhi 含平舌字「自/字/子」",
            any(c in zhi_zcs for c in ("自", "字", "子")), zhi_zcs)

    r.eq("SET fuzzy 清空", srv.rq("SET fuzzy"), "OK fuzzy")
    r.eq("CONF fuzzy 为空", conf(srv).get("fuzzy"), "")
    si_back = cands(srv, "si")
    r.eq("清空后 si 恢复基线", si_back, base_si)
    r.eq("清空后 xing 恢复基线", cands(srv, "xing"), base_xing)
    srv.rq("HIDE")


# ---------------------------------------------------------------------------
# 4. 热键
# ---------------------------------------------------------------------------


def press_keys(*keys):
    u = ctypes.windll.user32
    VK = {"ctrl": 0x11, "alt": 0x12, "shift": 0x10, "win": 0x5B}
    codes = [VK[k] if k in VK else ord(k.upper()) for k in keys]
    for c in codes:
        u.keybd_event(c, 0, 0, 0)
        time.sleep(0.03)
    for c in reversed(codes):
        u.keybd_event(c, 0, 2, 0)
        time.sleep(0.03)


def tail_log(nbytes=8192):
    p = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "logs", "server.log")
    try:
        with open(p, "rb") as f:
            f.seek(0, os.SEEK_END)
            size = f.tell()
            f.seek(max(0, size - nbytes))
            return f.read().decode("utf-8", "replace")
    except OSError:
        return ""


def sec_hotkey(r, srv):
    print("\n[hotkey] 全局热键（7 动作）")
    kv = conf(srv)
    snap_on = {i: kv.get("hot_%s" % i, "") for i in IDS}
    snap_key = {i: kv.get("hot_%s_key" % i, "") for i in IDS}

    # 逐个关闭
    ok_off = True
    for i in IDS:
        if srv.rq("SET hot_%s 0" % i) != "OK hot_%s 0" % i:
            ok_off = False
    r.check("8 个热键逐个 SET hot_<id> 0 成功", ok_off, "")
    kv = conf(srv)
    r.check("全部关闭后 CONF hot_<id>=0", all(kv.get("hot_%s" % i) == "0" for i in IDS),
            {i: kv.get("hot_%s" % i) for i in IDS})

    # 逐个打开（默认键位应在本机空闲）
    bad_on = []
    for i in IDS:
        resp = srv.rq("SET hot_%s 1" % i)
        if resp != "OK hot_%s 1" % i:
            bad_on.append((i, resp))
    r.check("8 个热键逐个 SET hot_<id> 1 成功（默认键位未被占用）", not bad_on, bad_on)
    kv = conf(srv)
    r.check("全部打开后 CONF hot_<id>=1", all(kv.get("hot_%s" % i) == "1" for i in IDS),
            {i: kv.get("hot_%s" % i) for i in IDS})

    # 改键 + 规范顺序
    r.eq("改键 shift+ctrl+9 → 规范为 ctrl+shift+9", srv.rq("SET hot_shot_key shift+ctrl+9"),
         "OK hot_shot_key ctrl+shift+9")
    r.eq("CONF hot_shot_key 规范化", conf(srv).get("hot_shot_key"), "ctrl+shift+9")
    # 环境容错：用 HOTCHECK 探测默认截图键是否已被第三方程序占用；
    # 占用时断言服务端正确拒绝并回滚旧键位，避免把环境冲突误报成代码回归。
    shot_default_busy = srv.rq("HOTCHECK " + hx("alt+a")) == "OK hotcheck 1"
    if shot_default_busy:
        r.eq("恢复 hot_shot_key 默认（外部占用→拒绝并回滚）",
             srv.rq("SET hot_shot_key alt+a"), "ERR hotkey busy")
        r.eq("CONF hot_shot_key 占用回滚后保持原值", conf(srv).get("hot_shot_key"), "ctrl+shift+9")
    else:
        r.eq("恢复 hot_shot_key 默认", srv.rq("SET hot_shot_key alt+a"),
             "OK hot_shot_key alt+a")
        r.eq("CONF hot_shot_key 默认", conf(srv).get("hot_shot_key"), "alt+a")

    # 非法键位 / 未知动作
    r.eq("badspec: 无修饰键", srv.rq("SET hot_shot_key a"), "ERR hotkey badspec")
    r.eq("badspec: 两个主键", srv.rq("SET hot_shot_key ctrl+a+b"), "ERR hotkey badspec")
    r.eq("badspec 不改已有键位", conf(srv).get("hot_shot_key"),
         "ctrl+shift+9" if shot_default_busy else "alt+a")
    r.eq("未知动作 hot_nope", srv.rq("SET hot_nope 1"), "ERR badarg")
    r.eq("未知动作 hot_nope_key", srv.rq("SET hot_nope_key ctrl+alt+z"), "ERR badarg")

    # 还原开关到快照
    for i in IDS:
        want = snap_on.get(i, KEY_ON_DEFAULT[i])
        cur = conf(srv).get("hot_%s" % i)
        if cur != want:
            srv.rq("SET hot_%s %s" % (i, want))

    # 真实按键：trad（默认开，ctrl+shift+f）
    if snap_on.get("trad", "1") != "1":
        srv.rq("SET hot_trad 1")
    srv.rq("SET trad 0")
    press_keys("ctrl", "shift", "f")
    time.sleep(0.45)
    r.eq("真实按 Ctrl+Shift+F → STAT trad=1", stat(srv).get("trad"), "1")
    press_keys("ctrl", "shift", "f")
    time.sleep(0.45)
    r.eq("再按 Ctrl+Shift+F → STAT trad=0", stat(srv).get("trad"), "0")
    r.check("日志出现 HOTKEY trad", "HOTKEY trad " in tail_log(), "")

    # 真实按键：ascii（先临时打开 ctrl+alt+e）
    snap_ascii = snap_on.get("ascii", "0")
    r.eq("临时打开 hot_ascii", srv.rq("SET hot_ascii 1"), "OK hot_ascii 1")
    srv.rq("SET ascii 0")
    press_keys("ctrl", "alt", "e")
    time.sleep(0.45)
    r.eq("真实按 Ctrl+Alt+E → STAT ascii=1", stat(srv).get("ascii"), "1")
    press_keys("ctrl", "alt", "e")
    time.sleep(0.45)
    r.eq("再按 Ctrl+Alt+E → STAT ascii=0", stat(srv).get("ascii"), "0")
    r.check("日志出现 HOTKEY ascii", "HOTKEY ascii " in tail_log(), "")
    # 还原
    if snap_ascii != "1":
        srv.rq("SET hot_ascii 0")
    if snap_key.get("trad") and snap_key["trad"] != KEY_DEFAULT["trad"]:
        srv.rq("SET hot_trad_key %s" % snap_key["trad"])


# ---------------------------------------------------------------------------
# 5. 设置界面 --check
# ---------------------------------------------------------------------------


def sec_check(r, srv):
    print("\n[check] zime-settings --check")
    p = subprocess.run([SETTINGS_EXE, "--check"], capture_output=True, timeout=20)
    out = p.stdout.decode("utf-8", "replace").strip() + p.stderr.decode("utf-8", "replace").strip()
    print("  " + out)
    miss = [f for f in CHECK_FIELDS if f not in out]
    r.check("--check 输出含全部字段（含 8 个 hot_*_key）", not miss, "缺 %s" % miss)
    r.check("--check 退出码 0", p.returncode == 0, p.returncode)
    # 键值一致性：与 CONF 的 schema/emoji/page/fuzzy/theme 对齐
    kv = conf(srv)
    for f in ("schema=", "emoji=", "page=", "fuzzy=", "theme=", "autostart=",
              "fontsize=", "fontweight=", "cand_bg=", "cand_text=", "cand_hl=",
              "cand_style=", "single_py=", "sel_fill=", "sym_mid=",
              "bar_auto_hide=", "bar_hide_secs=", "bar_hide_fullscreen=",
              "voice_provider=", "voice_key_set=", "cloud_agree=", "voice_mode=", "learn="):
        token = f + kv.get(f[:-1], "")
        r.check("--check %s 与 CONF 一致" % f[:-1], token in out, "期望包含 %r" % token)


# ---------------------------------------------------------------------------
# 5b. 语音第 4 步：离线语音包列表 / 云端设置槽位 / 同意门禁
# ---------------------------------------------------------------------------


def sec_voice(r, srv):
    print("\n[voice] 语音包列表 / 云端配置槽位 / 同意门禁")
    kv = conf(srv)
    snap = {k: kv.get(k, "") for k in ("voice_provider", "voice_base_url", "voice_model",
                                       "voice_key_set", "cloud_agree")}
    try:
        # 语音包列表协议：VPACKLIST → OK vpack <n> + 每包 10 字段；VPACKDIR → hex 路径
        vl = srv.rq("VPACKLIST")
        parts = vl.split()
        ok_head = len(parts) >= 3 and parts[0] == "OK" and parts[1] == "vpack" and parts[2].isdigit()
        n = int(parts[2]) if ok_head else -1
        recs = []
        if ok_head:
            idx = 3
            for _ in range(n):
                recs.append(parts[idx:idx + 10])
                idx += 10
        r.check("VPACKLIST 头部 OK vpack <n>", ok_head, vl[:80])
        r.check("VPACKLIST 每包 10 字段且字段数吻合", ok_head and len(parts) == 3 + 10 * n and all(len(x) == 10 for x in recs),
                "n=%d fields=%d" % (n, len(parts)))
        r.check("VPACKLIST kind∈{streaming,refine} 且 active∈{0,1,2} 且 ok∈{0,1}",
                all(x[1] in ("streaming", "refine") and x[5] in ("0", "1", "2") and x[3] in ("0", "1")
                    and x[4] in ("0", "1") for x in recs), recs[:2])
        vd = srv.rq("VPACKDIR")
        vdir = unhx(vd.split(" ", 2)[2]) if vd.startswith("OK vpackdir ") else ""
        r.check("VPACKDIR 返回 hex 路径", bool(vdir) and (":\\" in vdir or ":/" in vdir), vdir)

        # 云端设置槽位：非法值拒绝且不改配置
        r.eq("SET voice_provider bogus 拒绝", srv.rq("SET voice_provider bogus"), "ERR voice_provider")
        r.eq("SET voice_base_url ftp:// 拒绝", srv.rq("SET voice_base_url " + hx("ftp://x")), "ERR voice_url")
        r.eq("非法值不改 voice_provider", conf(srv).get("voice_provider"), snap["voice_provider"])
        r.eq("SET voice_provider openai", srv.rq("SET voice_provider openai"), "OK voice_provider openai")
        r.eq("CONF voice_provider=openai", conf(srv).get("voice_provider"), "openai")
        r.eq("SET voice_base_url 往返", srv.rq("SET voice_base_url " + hx("https://api.example.com/v1")),
             "OK voice_base_url " + hx("https://api.example.com/v1"))
        r.eq("SET voice_model 往返", srv.rq("SET voice_model " + hx("whisper-1")), "OK voice_model " + hx("whisper-1"))
        c2 = conf(srv)
        r.eq("CONF voice_base_url 解 hex 一致", unhx(c2.get("voice_base_url", "-")), "https://api.example.com/v1")
        r.eq("CONF voice_model 解 hex 一致", unhx(c2.get("voice_model", "-")), "whisper-1")

        # API Key：SET 后只回状态、CONF/ini 都不含明文；可清除
        secret = "sk-regress-not-real-0001"
        r.eq("SET voice_key 设置", srv.rq("SET voice_key " + hx(secret)), "OK voice_key set")
        r.eq("CONF voice_key_set=1", conf(srv).get("voice_key_set"), "1")
        c3 = srv.rq("CONF")
        r.check("CONF 不含明文 Key", secret not in c3, "")
        ini = ""
        try:
            with open(CFG_INI, encoding="utf-8", errors="replace") as f:
                ini = f.read()
        except OSError:
            pass
        r.check("config.ini 不含明文 Key（DPAPI 密文存储）", secret not in ini, "")
        r.eq("SET voice_key - 清除", srv.rq("SET voice_key -"), "OK voice_key cleared")
        r.eq("清除后 CONF voice_key_set=0", conf(srv).get("voice_key_set"), "0")

        # 同意门禁：cloud_agree=0 时 VTESTCLOUD 直接拒绝（不发任何网络请求）
        srv.rq("SET cloud_agree 0")
        vc = srv.rq("VTESTCLOUD")
        reason = unhx(vc.split(" ", 2)[2]) if vc.startswith("ERR cloud ") else vc
        r.check("cloud_agree=0 → VTESTCLOUD 返回 ERR cloud 并说明未同意", vc.startswith("ERR cloud ") and "同意" in reason, vc[:80])
    finally:
        # 还原快照（Key 无法还原密文，仅在快照为未设置时清空）
        cur = conf(srv)
        for k in ("voice_provider", "cloud_agree"):
            if cur.get(k) != snap[k]:
                srv.rq("SET %s %s" % (k, snap[k] or ("none" if k == "voice_provider" else "0")))
        for k in ("voice_base_url", "voice_model"):
            if cur.get(k) != snap[k]:
                srv.rq("SET %s %s" % (k, snap[k] or "-"))
        if cur.get("voice_key_set") != snap["voice_key_set"] and snap["voice_key_set"] == "0":
            srv.rq("SET voice_key -")


# ---------------------------------------------------------------------------
# 5c. 词库：概况 / 列表 / 导出导入往返 / 学习开关 / 同步目录
# ---------------------------------------------------------------------------


def dict_info(srv):
    return parse_kv(srv.rq("DICTINFO"), "OK dictinfo")


def translator_section(yaml_text):
    """取编译后方案 yaml 顶层 translator: 段的内容（只看这一段，其它 translator 不算）。"""
    out = []
    in_t = False
    for ln in yaml_text.splitlines():
        if not ln.startswith((" ", "\t")) and ln.rstrip().endswith(":"):
            in_t = ln.strip() == "translator:"
            continue
        if in_t:
            out.append(ln)
    return "\n".join(out)


def sec_dict(r, srv):
    print("\n[dict] 词库：概况 / 列表 / 导出导入往返 / 学习开关 / 同步目录")
    tmp = tempfile.mkdtemp(prefix="zime_reg_dict_")
    kv0 = conf(srv)
    try:
        d = dict_info(srv)
        need = ["main", "user", "learn", "lastlearn", "lastsync", "has_snap", "path", "sync", "snap", "dict"]
        miss = [k for k in need if k not in d]
        r.check("DICTINFO 字段齐全（main/user/learn/时间/路径/dict）", not miss, "缺 %s" % miss)
        main_n = int(d.get("main", "0") or 0)
        user_n = int(d.get("user", "0") or 0)
        r.check("主词库规模 > 100 万（实测 %d）" % main_n, main_n > 1_000_000, main_n)
        r.check("DICTINFO.learn ∈ {0,1}", d.get("learn") in ("0", "1"), d.get("learn"))
        r.eq("DICTINFO.learn 与 CONF.learn 一致", d.get("learn"), kv0.get("learn"))
        idd = d.get("dict", "")
        r.eq("词典库名 rime_ice（全拼）", idd, "rime_ice")
        user_dir = unhx(d.get("path", "-"))
        sync_dir = unhx(d.get("sync", "-"))
        snap = unhx(d.get("snap", "-"))
        r.check("用户目录位于 LOCALAPPDATA\\Zime\\rime\\user", user_dir.lower().endswith("\\zime\\rime\\user"), user_dir)
        r.check("同步目录为绝对路径", len(sync_dir) > 3 and sync_dir[1:3] == ":\\", sync_dir)
        r.check("快照路径以 <dict>.userdb.txt 结尾", snap.lower().endswith("\\rime_ice.userdb.txt"), snap)

        # 用户词条列表
        wl = srv.rq("DICTWORDS 50")
        parts = wl.split()
        ok_head = (len(parts) >= 4 and parts[0] == "OK" and parts[1] == "dictwords"
                   and parts[2].isdigit() and parts[3].isdigit())
        total = int(parts[2]) if ok_head else -1
        shown = int(parts[3]) if ok_head else -1
        recs = parts[4:] if ok_head else []
        r.check("DICTWORDS 头部 OK dictwords <total> <shown>", ok_head, wl[:60])
        r.eq("DICTWORDS 记录数 == shown", len(recs), shown)
        r.eq("DICTWORDS total == DICTINFO.user", total, user_n)
        bad = []
        for tok in recs:
            f = tok.split(":")
            if len(f) != 4 or not f[2].lstrip("-").isdigit() or not f[3].isdigit():
                bad.append(tok)
                continue
            try:
                if not unhx(f[0]) or int(f[2]) <= 0:
                    bad.append(tok)
            except Exception:  # noqa: BLE001
                bad.append(tok)
        r.check("DICTWORDS 每条为 hex词:hex编码:正次数:tick", not bad, bad[:2])
        wl2 = srv.rq("DICTWORDS 1").split()
        r.check("DICTWORDS 1 最多返回 1 条",
                len(wl2) >= 4 and int(wl2[3]) <= 1 and len(wl2) - 4 == int(wl2[3]), wl2[:5])

        # 立即同步：幂等，不改条数
        sy = srv.rq("DICTSYNC")
        r.eq("DICTSYNC 返回当前用户词条数", sy, "OK dictsync %d" % user_n)
        d2 = dict_info(srv)
        r.eq("同步后 DICTINFO.user 不变", d2.get("user"), d.get("user"))
        r.eq("同步后 has_snap=1", d2.get("has_snap"), "1")

        # 导出 → TSV
        exp = os.path.join(tmp, "user.tsv")
        re_ = srv.rq("DICTEXPORT " + hx(exp))
        pe = re_.split()
        ok_exp = len(pe) == 4 and pe[:2] == ["OK", "dictexport"]
        r.check("DICTEXPORT → OK dictexport <条数> <字节数>", ok_exp, re_[:60])
        if ok_exp:
            r.eq("DICTEXPORT 条数 == 用户词条数", int(pe[2]), user_n)
            size = os.path.getsize(exp) if os.path.exists(exp) else -1
            r.eq("DICTEXPORT 文件字节数一致", size, int(pe[3]))
            with open(exp, encoding="utf-8") as f:
                tsv = f.read()
            data_lines = [ln for ln in tsv.splitlines() if ln.strip() and not ln.startswith("#")]
            r.check("导出 TSV 首行为表头「词 编码 次数 权重 时间」",
                    bool(data_lines) and data_lines[0].split("\t")[:2] == ["词", "编码"], data_lines[:1])
            r.eq("导出 TSV 数据行数 == 用户词条数", len(data_lines) - 1, user_n)
            r.check("导出 TSV 以 # 注释开头", tsv.startswith("#"), tsv[:30])
            # 原样导回：幂等（不新增、不更新、条数不变），不污染真实用户词库
            # 空词库导出的只有表头 → DICTIMPORT 按「没有可导入的词条」拒绝，属预期
            imp = srv.rq("DICTIMPORT " + hx(exp))
            if user_n > 0:
                r.eq("DICTIMPORT 原样导回幂等（0 新增 0 更新）", imp, "OK dictimport 0 0 %d" % user_n)
                r.eq("导入后 DICTINFO.user 不变", dict_info(srv).get("user"), d.get("user"))
            else:
                r.check("空词库导出仅表头 → 导回提示无可导入词条",
                        imp.startswith("ERR dictimport "), imp[:40])

        # 错误路径（均不改动用户词库）
        r.check("DICTIMPORT 不存在的文件 → ERR dictimport <hex 原因>",
                srv.rq("DICTIMPORT " + hx(os.path.join(tmp, "missing.tsv"))).startswith("ERR dictimport "), "")
        empty = os.path.join(tmp, "empty.tsv")
        with open(empty, "w", encoding="utf-8") as f:
            f.write("# 只有注释\n词\t编码\n")
        r.check("DICTIMPORT 无可导入词条 → ERR dictimport",
                srv.rq("DICTIMPORT " + hx(empty)).startswith("ERR dictimport "), "")
        r.eq("DICTDEL 不存在的词 → ERR dictdel notfound",
             srv.rq("DICTDEL %s %s" % (hx("词库里没有这个词"), hx("zzzzzz"))), "ERR dictdel notfound")
        r.check("DICTEXPORT 目标为目录 → ERR dictexport",
                srv.rq("DICTEXPORT " + hx(tmp)).startswith("ERR dictexport "), "")

        # 学习开关：关 → build 方案 translator 段 enable_user_dict: false + 上屏不学新词 → 开回
        if kv0.get("learn") == "1":
            build_yaml = os.path.join(user_dir, "build", idd + ".schema.yaml")

            def build_txt():
                try:
                    with open(build_yaml, encoding="utf-8", errors="replace") as f:
                        return f.read()
                except OSError:
                    return ""

            try:
                r.eq("SET learn 0", srv.rq("SET learn 0"), "OK learn 0")
                r.eq("CONF learn=0", conf(srv).get("learn"), "0")
                r.eq("DICTINFO learn=0", dict_info(srv).get("learn"), "0")
                b0 = translator_section(build_txt())
                r.check("关闭后 build 方案 translator 段 enable_user_dict: false",
                        "enable_user_dict: false" in b0, build_yaml)
                before = int(dict_info(srv).get("user", "0"))
                srv.rq("SET page 9")
                cands(srv, "nihao")
                srv.rq("COMMIT %s 2" % hx("nihao"))
                srv.rq("HIDE")
                r.eq("关闭学习后 COMMIT 不新增用户词", srv.rq("DICTSYNC").split()[-1], str(before))
            finally:
                r.eq("SET learn 1", srv.rq("SET learn 1"), "OK learn 1")
                r.eq("CONF learn=1", conf(srv).get("learn"), "1")
                b1 = translator_section(build_txt())
                r.check("恢复学习后 build 方案 translator 段无 enable_user_dict: false",
                        "enable_user_dict: false" not in b1, "")

        # 同步目录：相对路径拒绝；指到临时目录（写 installation.yaml）再恢复默认
        orig_sync = kv0.get("syncdir", "-")
        try:
            r.eq("SET syncdir 相对路径拒绝", srv.rq("SET syncdir " + hx("relative\\dir")), "ERR syncdir absolute")
            r.eq("非法 syncdir 不改配置", conf(srv).get("syncdir"), orig_sync)
            cust = os.path.join(tmp, "sync_custom")
            r.eq("SET syncdir <绝对路径> → OK syncdir <hex 生效目录>",
                 srv.rq("SET syncdir " + hx(cust)), "OK syncdir " + hx(cust))
            r.eq("CONF syncdir=hex", conf(srv).get("syncdir"), hx(cust))
            r.eq("DICTINFO.sync 跟随新目录", unhx(dict_info(srv).get("sync", "-")), cust)
            inst = os.path.join(user_dir, "installation.yaml")
            inst_txt = ""
            try:
                with open(inst, encoding="utf-8", errors="replace") as f:
                    inst_txt = f.read()
            except OSError:
                pass
            want = 'sync_dir: "%s"' % cust.replace("\\", "\\\\")
            r.check("installation.yaml 的 sync_dir 已指向新目录", want in inst_txt, want)
            r.check("新同步目录已建好", os.path.isdir(cust), cust)
            r.check("SET syncdir - 恢复默认", srv.rq("SET syncdir -").startswith("OK syncdir "), "")
            r.eq("恢复后 CONF syncdir=-", conf(srv).get("syncdir"), "-")
            dflt = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "rime", "sync")
            r.eq("DICTINFO.sync 回到默认目录", unhx(dict_info(srv).get("sync", "-")).lower(), dflt.lower())
        finally:
            if orig_sync and orig_sync != "-":
                srv.rq("SET syncdir " + orig_sync)
            else:
                srv.rq("SET syncdir -")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# ---------------------------------------------------------------------------
# 6. UI 截图基线（PrintWindow 抓窗口内容，不受桌面遮挡影响）
# ---------------------------------------------------------------------------

u = ctypes.windll.user32
g = ctypes.windll.gdi32
u.GetDC.restype = ctypes.c_void_p
u.GetDC.argtypes = [ctypes.c_void_p]
g.CreateCompatibleDC.restype = ctypes.c_void_p
g.CreateCompatibleDC.argtypes = [ctypes.c_void_p]
g.CreateCompatibleBitmap.restype = ctypes.c_void_p
g.CreateCompatibleBitmap.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int]
g.SelectObject.restype = ctypes.c_void_p
g.SelectObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
g.DeleteObject.argtypes = [ctypes.c_void_p]
g.DeleteDC.argtypes = [ctypes.c_void_p]
u.ReleaseDC.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
g.GetDIBits.argtypes = [ctypes.c_void_p, ctypes.c_void_p, wt.UINT, wt.UINT, ctypes.c_void_p,
                        ctypes.c_void_p, wt.UINT]
u.PrintWindow.argtypes = [wt.HWND, ctypes.c_void_p, wt.UINT]
u.PrintWindow.restype = wt.BOOL
u.SetCursorPos.argtypes = [ctypes.c_int, ctypes.c_int]
u.mouse_event.argtypes = [ctypes.c_uint, ctypes.c_uint, ctypes.c_uint, ctypes.c_uint, ctypes.c_size_t]
u.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
u.SetWindowPos.argtypes = [wt.HWND, wt.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                           ctypes.c_uint]
u.SetForegroundWindow.argtypes = [wt.HWND]
u.SetForegroundWindow.restype = wt.BOOL
u.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
u.IsWindowVisible.argtypes = [wt.HWND]
u.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
u.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]


class BIH(ctypes.Structure):
    _fields_ = [("biSize", wt.DWORD), ("biWidth", ctypes.c_long), ("biHeight", ctypes.c_long),
                ("biPlanes", wt.WORD), ("biBitCount", wt.WORD), ("biCompression", wt.DWORD),
                ("biSizeImage", wt.DWORD), ("biXPelsPerMeter", ctypes.c_long),
                ("biYPelsPerMeter", ctypes.c_long), ("biClrUsed", wt.DWORD), ("biClrImportant", wt.DWORD)]


def print_window(hwnd):
    rc = wt.RECT()
    u.GetWindowRect(hwnd, ctypes.byref(rc))
    w, h = rc.right - rc.left, rc.bottom - rc.top
    hdc = u.GetDC(0)
    mdc = g.CreateCompatibleDC(hdc)
    bmp = g.CreateCompatibleBitmap(hdc, w, h)
    g.SelectObject(mdc, bmp)
    ok = u.PrintWindow(hwnd, mdc, 2)
    bi = BIH()
    bi.biSize = ctypes.sizeof(bi)
    bi.biWidth = w
    bi.biHeight = -h
    bi.biPlanes = 1
    bi.biBitCount = 32
    buf = ctypes.create_string_buffer(w * h * 4)
    g.GetDIBits(mdc, bmp, 0, h, buf, ctypes.byref(bi), 0)
    g.DeleteObject(bmp)
    g.DeleteDC(mdc)
    u.ReleaseDC(0, hdc)
    arr = np.frombuffer(buf.raw, dtype=np.uint8).reshape(h, w, 4)[:, :, 2::-1]
    if not ok:
        return None
    return arr.copy()


def save_bmp(path, arr):
    h, w, _ = arr.shape
    row = (w * 3 + 3) & ~3
    data = np.zeros((h, row), dtype=np.uint8)
    data[:, :w * 3] = arr[:, :, ::-1].reshape(h, w * 3)
    rows = data[::-1]
    hdr = b"BM" + struct.pack("<IHHI", 54 + rows.size, 0, 0, 54)
    bih = struct.pack("<IiiHHIIiiII", 40, w, h, 1, 24, 0, rows.size, 0, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(hdr + bih + rows.tobytes())


def load_bmp(path):
    with open(path, "rb") as f:
        d = f.read()
    assert d[:2] == b"BM"
    off = struct.unpack_from("<I", d, 10)[0]
    w, h = struct.unpack_from("<ii", d, 18)
    bpp = struct.unpack_from("<H", d, 28)[0]
    assert bpp == 24 and h > 0, "只支持 24 位 BMP"
    row = (w * 3 + 3) & ~3
    a = np.frombuffer(d, dtype=np.uint8, count=row * h, offset=off).reshape(h, row)[:, :w * 3]
    img = a.reshape(h, w, 3)[:, :, ::-1]
    return img[::-1].copy()


def find_window(cls=None, title_sub=None):
    res = []
    proc_t = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)

    def cb(h, l):
        cb_buf = ctypes.create_unicode_buffer(256)
        u.GetClassNameW(h, cb_buf, 256)
        tb = ctypes.create_unicode_buffer(256)
        u.GetWindowTextW(h, tb, 256)
        if cls is not None and cb_buf.value != cls:
            return True
        if title_sub is not None and title_sub not in tb.value:
            return True
        if u.IsWindowVisible(h):
            res.append(h)
        return True

    u.EnumWindows(proc_t(cb), 0)
    return res


def wait_window(cls=None, title_sub=None, timeout=8.0):
    t0 = time.time()
    while time.time() - t0 < timeout:
        ws = find_window(cls=cls, title_sub=title_sub)
        if ws:
            return ws[0]
        time.sleep(0.1)
    return None


def click(x, y):
    u.SetCursorPos(x, y)
    time.sleep(0.15)
    u.mouse_event(0x0002, 0, 0, 0, 0)
    time.sleep(0.05)
    u.mouse_event(0x0004, 0, 0, 0, 0)


def kill_settings():
    subprocess.run(["taskkill", "/IM", "zime-settings.exe", "/F"], capture_output=True)
    time.sleep(0.4)


# --- 全屏避让验证用的模拟全屏窗口（无边框、置顶、盖住主显示器） -----------------

_WNDPROC_T = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM)


class _WNDCLASSEXW(ctypes.Structure):
    _fields_ = [
        ("cbSize", wt.UINT), ("style", wt.UINT), ("lpfnWndProc", _WNDPROC_T),
        ("cbClsExtra", ctypes.c_int), ("cbWndExtra", ctypes.c_int),
        ("hInstance", ctypes.c_void_p), ("hIcon", wt.HICON), ("hCursor", wt.HANDLE),
        ("hbrBackground", wt.HBRUSH), ("lpszMenuName", wt.LPCWSTR),
        ("lpszClassName", wt.LPCWSTR), ("hIconSm", wt.HICON),
    ]


class _MONITORINFO(ctypes.Structure):
    _fields_ = [("cbSize", wt.DWORD), ("rcMonitor", wt.RECT), ("rcWork", wt.RECT), ("dwFlags", wt.DWORD)]


_FS_CLASS = "ZimeRegressFullscreenSim"
_FS_PROC = _WNDPROC_T(lambda h, m, w, l: u.DefWindowProcW(h, m, w, l))


def make_fullscreen_window():
    """建一个覆盖主显示器、无边框置顶的模拟全屏窗口并尝试置前台（验证状态栏全屏避让用）。"""
    k32 = ctypes.windll.kernel32
    k32.GetModuleHandleW.restype = ctypes.c_void_p
    k32.GetModuleHandleW.argtypes = [wt.LPCWSTR]
    k32.GetCurrentThreadId.restype = wt.DWORD
    hinst = k32.GetModuleHandleW(None)
    u.DefWindowProcW.restype = ctypes.c_ssize_t
    u.DefWindowProcW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
    u.RegisterClassExW.restype = ctypes.c_ushort
    u.RegisterClassExW.argtypes = [ctypes.c_void_p]
    u.CreateWindowExW.restype = wt.HWND
    u.CreateWindowExW.argtypes = [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD,
                                  ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                  wt.HWND, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
    u.ShowWindow.argtypes = [wt.HWND, ctypes.c_int]
    u.UpdateWindow.argtypes = [wt.HWND]
    u.DestroyWindow.argtypes = [wt.HWND]
    u.UnregisterClassW.argtypes = [wt.LPCWSTR, ctypes.c_void_p]
    u.GetForegroundWindow.restype = wt.HWND
    u.GetWindowThreadProcessId.restype = wt.DWORD
    u.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
    u.MonitorFromWindow.restype = ctypes.c_void_p
    u.MonitorFromWindow.argtypes = [wt.HWND, wt.DWORD]
    u.GetMonitorInfoW.restype = wt.BOOL
    u.GetMonitorInfoW.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    u.AttachThreadInput.restype = wt.BOOL
    u.AttachThreadInput.argtypes = [wt.DWORD, wt.DWORD, wt.BOOL]
    u.BringWindowToTop.argtypes = [wt.HWND]

    wc = _WNDCLASSEXW()
    wc.cbSize = ctypes.sizeof(wc)
    wc.lpfnWndProc = _FS_PROC
    wc.hInstance = hinst
    wc.lpszClassName = _FS_CLASS
    u.RegisterClassExW(ctypes.byref(wc))
    mon = u.MonitorFromWindow(0, 1)  # MONITOR_DEFAULTTOPRIMARY
    mi = _MONITORINFO()
    mi.cbSize = ctypes.sizeof(mi)
    if mon and u.GetMonitorInfoW(mon, ctypes.byref(mi)):
        l, t, rr, bb = mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right, mi.rcMonitor.bottom
    else:
        l, t, rr, bb = 0, 0, u.GetSystemMetrics(0), u.GetSystemMetrics(1)
    hwnd = u.CreateWindowExW(0x00000008 | 0x00000080, _FS_CLASS, "ZimeRegressFS",
                             0x80000000 | 0x10000000, l, t, rr - l, bb - t,
                             0, 0, hinst, 0)
    if not hwnd:
        return None
    u.ShowWindow(hwnd, 5)  # SW_SHOW
    u.UpdateWindow(hwnd)
    fg = u.GetForegroundWindow()
    pid = wt.DWORD()
    tid_fg = u.GetWindowThreadProcessId(fg, ctypes.byref(pid)) if fg else 0
    tid_me = k32.GetCurrentThreadId()
    attached = False
    if tid_fg and tid_fg != tid_me:
        attached = bool(u.AttachThreadInput(tid_fg, tid_me, True))
    u.SetForegroundWindow(hwnd)
    u.BringWindowToTop(hwnd)
    if attached:
        u.AttachThreadInput(tid_fg, tid_me, False)
    return hwnd


def destroy_fullscreen_window(hwnd):
    if not hwnd:
        return
    hinst = ctypes.windll.kernel32.GetModuleHandleW(None)
    u.DestroyWindow(hwnd)
    u.UnregisterClassW(_FS_CLASS, hinst)


# --- 设置界面状态文件 settings-ui.ini：截图段固定态备份 / 还原 -----------------

SETTINGS_UI_INI = os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "settings-ui.ini")


def backup_settings_ui_ini():
    try:
        with io.open(SETTINGS_UI_INI, "r", encoding="utf-8") as f:
            return f.read()
    except OSError:
        return None


def restore_settings_ui_ini(raw):
    try:
        if raw is None:
            if os.path.exists(SETTINGS_UI_INI):
                os.remove(SETTINGS_UI_INI)
        else:
            with io.open(SETTINGS_UI_INI, "w", encoding="utf-8") as f:
                f.write(raw)
    except OSError as e:
        print("[ui] 恢复 settings-ui.ini 失败：%s" % e)


def preset_settings_ui_ini(seen_version):
    """压成固定态：已读本版本更新说明、不沿用窗口记忆，保证各标签页画面与尺寸确定。"""
    d = os.path.dirname(SETTINGS_UI_INI)
    if d:
        os.makedirs(d, exist_ok=True)
    with io.open(SETTINGS_UI_INI, "w", encoding="utf-8") as f:
        f.write("seen_version=%s\n" % seen_version)


def sec_ui(r, srv, update):
    print("\n[ui] UI 截图基线（%s）" % ("重建基线" if update else "对比基线"))
    if update:
        os.makedirs(BASE_DIR, exist_ok=True)
    elif not os.path.isdir(BASE_DIR):
        r.check("基线目录存在", False, "缺少 %s（先运行 --update-baseline）" % BASE_DIR)
        return

    def shoot(name, arr):
        path = os.path.join(BASE_DIR, name + ".bmp")
        if arr is None:
            r.check("截图 %s" % name, False, "PrintWindow 失败")
            return
        if update:
            save_bmp(path, arr)
            r.check("基线已保存 %s %dx%d" % (name, arr.shape[1], arr.shape[0]), True)
            return
        if not os.path.exists(path):
            r.check("截图 %s" % name, False, "缺少基线 %s" % path)
            return
        b = load_bmp(path)
        if b.shape != arr.shape:
            r.check("截图 %s 尺寸一致" % name, False, "now=%s base=%s" % (arr.shape, b.shape))
            return
        diff = np.abs(arr.astype(np.int16) - b.astype(np.int16))
        md = float(diff.mean())
        frac = float((diff.max(axis=2) > 16).mean())
        ok = md <= 3.0 and frac <= 0.02
        r.check("截图 %s（平均差 %.2f，明显差异像素 %.2f%%）" % (name, md, frac * 100), ok,
                "mean=%.3f frac=%.4f" % (md, frac))

    snap = conf(srv)
    welcome_old = set_welcome("1")  # 跳过首启欢迎卡片，保证标签栏位置与基线一致
    # 设置界面状态（settings-ui.ini）先备份再压成固定态（已读本版本更新说明、无窗口记忆）：
    # 否则升级后首次打开会多出「本次更新」卡片，或沿用上次窗口尺寸/位置导致截图与基线不一致。
    # 全部截图结束后原样还原（原本不存在则删除）。
    ui_ini_old = backup_settings_ui_ini()
    hello_v = srv.rq("HELLO 5")
    cur_ver = hello_v.split("zime-server-", 1)[1].strip() if "zime-server-" in hello_v else ""
    preset_settings_ui_ini(cur_ver)
    # 候选窗基线按「横排 9 候选、默认字形与配色」录制：每页候选数、排列方向与外观自定义
    # 全部固定下来（结束时由 restore 还原）
    srv.rq("SET layout horizontal")
    srv.rq("SET page 9")
    srv.rq("SET fontsize 21")
    srv.rq("SET fontweight 400")
    srv.rq("SET cand_bg auto")
    srv.rq("SET cand_text auto")
    srv.rq("SET cand_hl auto")
    srv.rq("SET cand_style double")
    srv.rq("SET single_py 1")
    srv.rq("SET sel_fill 1")
    # 截图固定为「自动隐藏开、等待 60 秒」：常用页基线呈现默认开启态（胶囊开关亮起、时长 60）；
    # 候选窗/状态栏只在前两轮拍（约 2 秒内完成，远小于 60 秒不会中途收起），原值由 restore 还原
    srv.rq("SET bar_auto_hide 1")
    srv.rq("SET bar_hide_secs 60")

    # 状态栏现在只在有输入活动时显示（下方循环里的 CAND 已触发并保持显示），
    # IMEACTIVE 上报保留：只刷新激活态记录，不再控制状态栏显隐。
    fg_ident = []
    try:
        fg = u.GetForegroundWindow()
        if fg:
            fpid = wt.DWORD()
            ftid = u.GetWindowThreadProcessId(fg, ctypes.byref(fpid))
            fg_ident = [fpid.value, ftid]
            srv.rq("IMEACTIVE 1 %d %d" % (fpid.value, ftid))
            time.sleep(0.25)
    except Exception as e:  # noqa: BLE001
        print("[ui] IMEACTIVE 上报失败：%s" % e)

    # --- 候选窗 / 状态栏（浅色、深色）
    for mode in ("light", "dark"):
        srv.rq("SET theme %s" % mode)
        time.sleep(0.5)
        srv.rq("CAND %s 300 300 0" % hx("nihao"))
        time.sleep(0.6)
        h = find_window(cls="ZimeCandidateWindow")
        shoot("cand_%s" % mode, print_window(h[0]) if h else None)
        srv.rq("HIDE")
        time.sleep(0.3)
        hb = find_window(cls="ZimeStatusBar")
        shoot("bar_%s" % mode, print_window(hb[0]) if hb else None)

    # --- 设置界面 8 个标签页（浅色、深色各 8 次）：用 ZIME_SETTINGS_TAB 直接开在对应页，
    #     不模拟真实鼠标点击——桌面上别的窗口（置顶应用/游戏）会把屏幕坐标上的点击吃掉，
    #     基线测试也不应该动用户的光标。
    for mode in ("dark", "light"):
        srv.rq("SET theme %s" % mode)
        time.sleep(0.4)
        for tab in ("general", "appearance", "shortcuts", "im", "voice", "dict", "update", "about"):
            hwnd = None
            # 偶发启动慢或上一次实例尚未退净：最多启动两次，每次等 20 秒
            for _attempt in range(2):
                kill_settings()
                env = dict(os.environ)
                env["ZIME_SETTINGS_TAB"] = tab
                p = subprocess.Popen([SETTINGS_EXE], env=env)
                hwnd = wait_window(title_sub="Zime 设置", timeout=20)
                if hwnd:
                    break
                try:
                    p.kill()
                except OSError:
                    pass
            if not hwnd:
                r.check("设置窗口出现（%s/%s）" % (mode, tab), False, "等不到 Zime 设置 窗口")
                continue
            time.sleep(0.35)
            # 只挪位置，不置顶、不抢前台（用户在桌面上用别的程序时也不打扰）；
            # PrintWindow(PW_RENDERFULLCONTENT) 抓的是窗口自己的渲染内容，被遮挡也不影响
            u.SetWindowPos(hwnd, 0, 20, 20, 0, 0, 0x1 | 0x4 | 0x10)  # NOSIZE|NOZORDER|NOACTIVATE
            rc = wt.RECT()
            u.GetWindowRect(hwnd, ctypes.byref(rc))
            if (rc.left, rc.top) != (20, 20):
                r.check("设置窗口移到 (20,20)（%s/%s）" % (mode, tab), False,
                        "rect=%d,%d" % (rc.left, rc.top))
            time.sleep(0.9)
            shoot("settings_%s_%s" % (mode, tab), print_window(hwnd))
            u.PostMessageW(hwnd, 0x0010, 0, 0)  # WM_CLOSE
            time.sleep(0.3)
            kill_settings()

    # 还原主题与界面
    if fg_ident:
        try:
            srv.rq("IMEACTIVE 0 %d %d" % (fg_ident[0], fg_ident[1]))
        except Exception:  # noqa: BLE001
            pass
    srv.rq("SET theme %s" % snap.get("theme", "auto"))
    srv.rq("HIDE")
    if welcome_old is not None:
        set_welcome(welcome_old)
    restore_settings_ui_ini(ui_ini_old)


# ---------------------------------------------------------------------------
# 还原 / 主流程
# ---------------------------------------------------------------------------


def restore(srv, snap):
    cur = conf(srv)
    steps = []
    if cur.get("schema") != snap.get("schema"):
        steps.append("SET schema %s" % snap["schema"])
        steps.append("SET emoji %s" % snap.get("emoji", "0"))
    for k in ("emoji", "layout", "page", "theme", "fontsize", "fontweight", "cand_bg", "cand_text",
              "cand_hl", "cand_style", "single_py", "sel_fill", "sym_mid", "punct_map", "bar_auto_hide",
              "bar_hide_secs", "bar_hide_fullscreen", "autostart", "fuzzy", "voice_mode"):
        if cur.get(k) != snap.get(k):
            steps.append("SET %s %s" % (k, snap.get(k, "")))
    # 词库：学习开关（CONF 里是 0/1）与同步目录（CONF 里是 hex 或 `-`，可直接回填）
    if cur.get("learn") != snap.get("learn"):
        steps.append("SET learn %s" % snap.get("learn", "1"))
    if cur.get("syncdir") != snap.get("syncdir"):
        steps.append("SET syncdir %s" % (snap.get("syncdir") or "-"))
    for k in ("ascii", "full", "punct", "trad"):
        if cur.get(k) != snap.get(k):
            steps.append("SET %s %s" % (k, snap.get(k, "0")))
    for i in IDS:
        if cur.get("hot_%s_key" % i) != snap.get("hot_%s_key" % i):
            steps.append("SET hot_%s_key %s" % (i, snap.get("hot_%s_key" % i, KEY_DEFAULT[i])))
    for i in IDS:
        if cur.get("hot_%s" % i) != snap.get("hot_%s" % i):
            steps.append("SET hot_%s %s" % (i, snap.get("hot_%s" % i, KEY_ON_DEFAULT[i])))
    # 语音云端槽位（Key 只支持还原到未设置）
    for k, dflt, cmd in (("voice_provider", "none", "SET voice_provider %s"),
                         ("cloud_agree", "0", "SET cloud_agree %s"),
                         ("voice_base_url", "-", "SET voice_base_url %s"),
                         ("voice_model", "-", "SET voice_model %s")):
        if cur.get(k) != snap.get(k):
            steps.append(cmd % (snap.get(k) or dflt))
    if cur.get("voice_key_set") != snap.get("voice_key_set") and snap.get("voice_key_set") == "0":
        steps.append("SET voice_key -")
    if not steps:
        return
    print("[restore] 恢复测试前配置：%d 条" % len(steps))
    for s in steps:
        resp = srv.rq(s)
        print("  %-32s -> %s" % (s, resp))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-ui", action="store_true", help="跳过 UI 截图段")
    ap.add_argument("--update-baseline", action="store_true", help="重建 tools/baseline/*.bmp")
    ap.add_argument("--only", default="", help="逗号分隔：proto,set,phrase,cfg,fuzzy,hotkey,check,voice,dict,ui")
    args = ap.parse_args()

    try:
        srv = Srv()
    except Exception as e:  # noqa: BLE001
        print("连不上服务 %s：%s\n先运行 python tools/start_srv.py" % (PIPE, e))
        return 2

    r = Runner()
    snap = conf(srv)
    orig_learn = snap.get("learn", "1")
    # 除 [dict] 段外先关掉学习：否则各段 COMMIT 会把词写进用户词库，
    # 既让后续「首候选」断言随排序漂移，也污染下一次回归的词库基线。
    srv.rq("SET learn 0")
    want = [x.strip() for x in args.only.split(",") if x.strip()]
    do = lambda name: (not want or name in want) and not (name == "ui" and args.no_ui)  # noqa: E731

    try:
        if do("proto"):
            sec_proto(r, srv)
        if do("barhide"):
            sec_barhide(r, srv)
        if do("set"):
            sec_set(r, srv)
        if do("phrase"):
            sec_phrase(r, srv)
        if do("cfg"):
            sec_cfg(r, srv)
        if do("fuzzy"):
            sec_fuzzy(r, srv)
        if do("hotkey"):
            sec_hotkey(r, srv)
        if do("check"):
            sec_check(r, srv)
        if do("voice"):
            sec_voice(r, srv)
        if do("dict"):
            srv.rq("SET learn %s" % orig_learn)
            # 先把此前积压的学习词条落定（SET learn 恢复后才会写入自造词库），
            # 否则段内读到的基线条数比随后 DICTSYNC 少一截，6 项条数断言全部误报。
            srv.rq("DICTSYNC")
            sec_dict(r, srv)
        if do("ui"):
            sec_ui(r, srv, args.update_baseline)
    finally:
        try:
            restore(srv, snap)
        except Exception as e:  # noqa: BLE001
            print("[restore] 失败：%s" % e)
        srv.close()

    fails = r.summary()
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
