# -*- coding: utf-8 -*-
"""Zime 输入法「用户日常使用场景」端到端测试。

模拟真实用户：打开记事本 → 切到 Zime 输入法 → 用 SendInput 注入键盘按键 →
读回记事本文本 → 断言。每个场景等价于一个普通用户天天会做的操作。

用法：
  python tools\\daily_use_test.py                  # 全部场景（需要桌面会话 + 服务已启动）
  python tools\\daily_use_test.py --list           # 只列出场景
  python tools\\daily_use_test.py --only basic,punct   # 只跑指定分类
  python tools\\daily_use_test.py --verbose        # 打印日志异常明细
  python tools\\daily_use_test.py --keep           # 测试后不关闭记事本、不删临时文件（调试）

前置：
  服务需在跑：python tools\\start_srv.py
  脚本自己保存/还原 CONFIG、输入状态、输入法选择；结束删除临时文档。
  产物（报告 JSON / 控制台摘要）写到 E:\\test\\scratch\\zime_daily_use\\（E 盘不存在则回退 %TEMP%）。

退出码：0 全过；1 有 FAIL；2 环境不可用（服务/记事本/输入法切换失败）。
"""
import argparse
import ctypes
import io
import json
import os
import subprocess
import sys
import time
from ctypes import wintypes

PIPE = r"\\.\pipe\zime-server"
USER32 = ctypes.windll.user32
KERNEL32 = ctypes.windll.kernel32
OUT_DIR = r"E:\test\scratch\zime_daily_use"
if not os.path.isdir("E:\\test"):
    OUT_DIR = os.path.join(os.environ.get("TEMP", "."), "zime_daily_use")

KEY_GAP = 0.045      # 普通按键间隔（接近真实打字）
KEY_HOLD = 0.012
SETTLE = 0.22        # 操作后等待服务处理/界面刷新
TEXT_POLL = 0.03     # 读文本轮询间隔（等文本连续两次读数一致＝输入已落屏）
TEXT_WAIT = 1.2      # 读文本最多等多久（慢记事本兜底）
EQ_WAIT = 0.8        # 断言值不等时再等多久（慢记事本兜底）


# ===========================================================================
# 管道客户端
# ===========================================================================
def hx(s):
    return s.encode("utf-8").hex()


def unhx(s):
    return bytes.fromhex(s).decode("utf-8", "replace")


class Srv:
    def __init__(self):
        self.f = io.open(PIPE, "r+b", buffering=0)
        r = self.rq("HELLO 5")
        if not r.startswith("OK 5 "):
            raise RuntimeError("HELLO 失败: %r" % r)

    def rq(self, line):
        self.f.write((line + "\n").encode("utf-8"))
        buf = b""
        while not buf.endswith(b"\n"):
            c = self.f.read(1)
            if not c:
                break
            buf += c
        return buf.decode("utf-8", "replace").strip()

    def close(self):
        try:
            self.f.close()
        except OSError:
            pass

    # ---- 便捷命令 ----
    def conf(self):
        r = self.rq("CONF")
        d = {}
        for tok in r.split()[1:]:
            if "=" in tok:
                k, v = tok.split("=", 1)
                d[k] = v
        return d

    def stat(self):
        r = self.rq("STATUS")
        d = {}
        for tok in r.split()[1:]:
            if "=" in tok:
                k, v = tok.split("=", 1)
                d[k] = int(v)
        return d

    def cand(self, spelling, x=300, y=300):
        r = self.rq("CAND %s %d %d 0" % (hx(spelling), x, y))
        if r.startswith("LIST "):
            return [unhx(t) for t in r.split()[2:]]
        return []

    def flip(self, d):
        r = self.rq("FLIP %d" % d)
        if r.startswith("LIST "):
            return [unhx(t) for t in r.split()[2:]]
        return []

    def hide(self):
        self.rq("HIDE")


# ===========================================================================
# Win32：SendInput 键盘注入
# ===========================================================================
ULONG_PTR = ctypes.c_size_t


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [
        ("wVk", wintypes.WORD),
        ("wScan", wintypes.WORD),
        ("dwFlags", wintypes.DWORD),
        ("time", wintypes.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    ]


class MOUSEINPUT(ctypes.Structure):
    _fields_ = [
        ("dx", wintypes.LONG),
        ("dy", wintypes.LONG),
        ("mouseData", wintypes.DWORD),
        ("dwFlags", wintypes.DWORD),
        ("time", wintypes.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    ]


class _INPUTUNION(ctypes.Union):
    _fields_ = [("ki", KEYBDINPUT), ("mi", MOUSEINPUT)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", wintypes.DWORD), ("u", _INPUTUNION)]


INPUT_KEYBOARD = 1
KEYEVENTF_KEYUP = 0x0002
KEYEVENTF_EXTENDEDKEY = 0x0001

SPECIAL = {
    "space": 0x20, "enter": 0x0D, "esc": 0x1B, "bs": 0x08, "tab": 0x09,
    "left": 0x25, "up": 0x26, "right": 0x27, "down": 0x28,
    "pgup": 0x21, "pgdn": 0x22, "home": 0x24, "end": 0x23, "del": 0x2E,
    "shift": 0xA0, "ctrl": 0x11, "alt": 0x12, "win": 0x5B, "capslock": 0x14,
}
EXTENDED = {0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E}
MODS = {"ctrl": 0x11, "alt": 0x12, "shift": 0x10, "win": 0x5B}

CHAR_VK = {}
for _c in "abcdefghijklmnopqrstuvwxyz":
    CHAR_VK[_c] = (ord(_c.upper()), False)
for _c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ":
    CHAR_VK[_c] = (ord(_c), True)
for _c in "0123456789":
    CHAR_VK[_c] = (ord(_c), False)
for _c, _vk, _sh in [
    (" ", 0x20, False), ("-", 0xBD, False), ("_", 0xBD, True), ("=", 0xBB, False), ("+", 0xBB, True),
    (",", 0xBC, False), ("<", 0xBC, True), (".", 0xBE, False), (">", 0xBE, True),
    ("/", 0xBF, False), ("?", 0xBF, True), (";", 0xBA, False), (":", 0xBA, True),
    ("'", 0xDE, False), ('"', 0xDE, True), ("[", 0xDB, False), ("{", 0xDB, True),
    ("]", 0xDD, False), ("}", 0xDD, True), ("\\", 0xDC, False), ("|", 0xDC, True),
    ("`", 0xC0, False), ("~", 0xC0, True), ("!", 0x31, True), ("@", 0x32, True),
    ("#", 0x33, True), ("$", 0x34, True), ("%", 0x35, True), ("^", 0x36, True),
    ("&", 0x37, True), ("*", 0x38, True), ("(", 0x39, True), (")", 0x30, True),
]:
    CHAR_VK[_c] = (_vk, _sh)


def _vk_scan(vk):
    sc = USER32.MapVirtualKeyW(vk, 0)
    return sc & 0xFF


def _send(vk, up=False):
    flags = KEYEVENTF_KEYUP if up else 0
    if vk in EXTENDED:
        flags |= KEYEVENTF_EXTENDEDKEY
    inp = INPUT()
    inp.type = INPUT_KEYBOARD
    inp.u.ki = KEYBDINPUT(vk, _vk_scan(vk), flags, 0, 0)
    n = USER32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT))
    return n == 1


def key_down(vk):
    _send(vk, False)


def key_up(vk):
    _send(vk, True)


def tap(vk, hold=KEY_HOLD):
    _send(vk, False)
    time.sleep(hold)
    _send(vk, True)


def tap_shift_tap():
    """单击 Shift（切中/英）：按下到松开期间不按其它键。"""
    tap(0xA0, 0.03)
    time.sleep(0.35)


def combo(*vks):
    """依次按下修饰键+主键，再逆序松开。"""
    for v in vks:
        key_down(v)
        time.sleep(0.02)
    for v in reversed(vks):
        key_up(v)
        time.sleep(0.02)


def win_space():
    combo(0x5B, 0x20)
    time.sleep(0.35)


def type_char(ch, gap=KEY_GAP):
    vk, sh = CHAR_VK[ch]
    if sh:
        key_down(0x10)
        time.sleep(0.008)
    _send(vk, False)
    time.sleep(KEY_HOLD)
    _send(vk, True)
    if sh:
        time.sleep(0.008)
        key_up(0x10)
    time.sleep(gap)


def parse_tokens(seq):
    """把序列串解析成操作列表：('char', c) / ('key', name) / ('combo', [names])。"""
    ops = []
    i = 0
    while i < len(seq):
        c = seq[i]
        if c == "<" and seq[i:i + 2] == "<<":
            ops.append(("char", "<"))
            i += 2
        elif c == "<":
            j = seq.find(">", i)
            if j < 0:
                raise ValueError("未闭合的 <...>: %r" % seq[i:])
            name = seq[i + 1:j].strip().lower()
            if "+" in name:
                ops.append(("combo", name.split("+")))
            else:
                ops.append(("key", name))
            i = j + 1
        else:
            if c not in CHAR_VK:
                raise ValueError("不支持的字符: %r" % c)
            ops.append(("char", c))
            i += 1
    return ops


def send_seq(seq, gap=KEY_GAP):
    for kind, val in parse_tokens(seq):
        if kind == "char":
            type_char(val, gap)
        elif kind == "key":
            if val not in SPECIAL:
                raise ValueError("未知按键名: %r" % val)
            tap(SPECIAL[val])
            time.sleep(gap)
        else:  # combo
            parts = val
            vks = []
            for p in parts[:-1]:
                if p not in MODS:
                    raise ValueError("未知修饰键: %r" % p)
                vks.append(MODS[p])
            last = parts[-1]
            if len(last) == 1 and last in CHAR_VK:
                vks.append(CHAR_VK[last][0])
            elif last in SPECIAL:
                vks.append(SPECIAL[last])
            else:
                raise ValueError("未知组合键主键: %r" % last)
            combo(*vks)
            time.sleep(gap if gap > 0.01 else 0.02)


# ===========================================================================
# Win32：记事本窗口
# ===========================================================================
EnumWindowsProc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
EnumChildProc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

user32 = USER32


def visible_windows():
    out = []

    def cb(hwnd, lp):
        if user32.IsWindowVisible(hwnd):
            cls = ctypes.create_unicode_buffer(128)
            title = ctypes.create_unicode_buffer(512)
            user32.GetClassNameW(hwnd, cls, 128)
            user32.GetWindowTextW(hwnd, title, 512)
            pid = wintypes.DWORD()
            user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            out.append((hwnd, pid.value, cls.value, title.value))
        return True

    user32.EnumWindows(EnumWindowsProc(cb), 0)
    return out


def find_child(parent, pred):
    found = []

    def cb(hwnd, lp):
        cls = ctypes.create_unicode_buffer(128)
        user32.GetClassNameW(hwnd, cls, 128)
        if pred(cls.value):
            found.append(hwnd)
            return False
        return True

    user32.EnumChildWindows(parent, EnumChildProc(cb), 0)
    return found[0] if found else None


def read_text(hwnd):
    n = user32.SendMessageW(hwnd, 0x000E, 0, 0)  # WM_GETTEXTLENGTH
    if n <= 0:
        return ""
    buf = ctypes.create_unicode_buffer(n + 1)
    user32.SendMessageW(hwnd, 0x000D, n + 1, buf)  # WM_GETTEXT
    return buf.value


def force_foreground(hwnd):
    if user32.GetForegroundWindow() == hwnd:
        return True

    def once():
        fg = user32.GetForegroundWindow()
        fg_tid = user32.GetWindowThreadProcessId(fg, None)
        cur_tid = KERNEL32.GetCurrentThreadId()
        user32.AttachThreadInput(cur_tid, fg_tid, True)
        user32.ShowWindow(hwnd, 9)  # SW_RESTORE
        user32.BringWindowToTop(hwnd)
        user32.SetForegroundWindow(hwnd)
        user32.AttachThreadInput(cur_tid, fg_tid, False)
        return user32.GetForegroundWindow() == hwnd

    if once():
        return True
    tap(0x12)  # Alt 拿前台许可
    if once():
        return True
    try:
        user32.SwitchToThisWindow(hwnd, True)
    except Exception:
        pass
    time.sleep(0.05)
    return user32.GetForegroundWindow() == hwnd


class _GTI(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("flags", wintypes.DWORD), ("hwndActive", wintypes.HWND),
                ("hwndFocus", wintypes.HWND), ("hwndCapture", wintypes.HWND), ("hwndMenuOwner", wintypes.HWND),
                ("hwndMoveSize", wintypes.HWND), ("hwndCaret", wintypes.HWND), ("rcCaret", wintypes.RECT)]


def focus_hwnd():
    fg = user32.GetForegroundWindow()
    tid = user32.GetWindowThreadProcessId(fg, None)
    g = _GTI()
    g.cbSize = ctypes.sizeof(_GTI)
    user32.GetGUIThreadInfo(tid, ctypes.byref(g))
    return g.hwndFocus


def click_at(x, y):
    user32.SetCursorPos(x, y)
    time.sleep(0.06)
    user32.mouse_event(0x0002, 0, 0, 0, 0)
    user32.mouse_event(0x0004, 0, 0, 0, 0)
    time.sleep(0.06)


class Notepad:
    def __init__(self, doc_path):
        self.doc_path = doc_path
        self.pid = None
        self.hwnd = None
        self.edit = None

    def _kill_proc(self):
        try:
            if self.proc and self.proc.poll() is None:
                self.proc.kill()
                self.proc.wait(timeout=2.0)
        except Exception:
            pass

    def start(self, timeout=15.0, retries=3):
        """起记事本并聚焦编辑区；Win11 记事本偶发起动慢/多实例抢焦点，失败整轮重来。"""
        for attempt in range(1, retries + 1):
            self.hwnd = None
            self.edit = None
            if self._start_once(timeout):
                return True
            self._kill_proc()
            time.sleep(0.5)
            if attempt < retries:
                print("(记事本启动第 %d 次失败，重试)" % attempt, end=" ", flush=True)
        return False

    def _start_once(self, timeout):
        with open(self.doc_path, "w", encoding="utf-8") as f:
            f.write("")
        self.proc = subprocess.Popen(
            ["notepad.exe", self.doc_path],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        self.pid = self.proc.pid
        stem = os.path.splitext(os.path.basename(self.doc_path))[0].lower()
        deadline = time.time() + timeout
        while time.time() < deadline:
            time.sleep(0.15)
            for h, pid, cls, title in visible_windows():
                low = (cls + " " + title).lower()
                if ("notepad" in low or "记事本" in title) and (
                    pid == self.pid or stem in title.lower()
                ):
                    self.hwnd = h
                    break
            if self.hwnd:
                break
        if not self.hwnd:
            return False
        time.sleep(0.45)
        self.refresh_edit()
        if not self.edit:
            self.edit = find_child(self.hwnd, lambda c: "richedit" in c.lower() or "edit" in c.lower()) or self.hwnd
        return self.focus_edit()

    def refresh_edit(self):
        """Win11 记事本会在窗口激活/清空后重建 RichEdit 控件、句柄会变；每次读写前重新解析。"""
        if self.hwnd:
            h = find_child(self.hwnd, lambda c: "richedit" in c.lower() or "edit" in c.lower())
            if h:
                self.edit = h
        return self.edit

    def focus_edit(self):
        """置前并把键盘焦点落到编辑区（必要时点击编辑区中部）。"""
        rc = wintypes.RECT()
        for _ in range(4):
            self.refresh_edit()
            if force_foreground(self.hwnd) and focus_hwnd() == self.edit:
                time.sleep(0.08)
                return True
            if user32.GetWindowRect(self.hwnd, ctypes.byref(rc)):
                click_at((rc.left + rc.right) // 2, (rc.top + rc.bottom) // 2)
            time.sleep(0.18)
        self.refresh_edit()
        return force_foreground(self.hwnd) and focus_hwnd() == self.edit

    def front(self):
        return self.focus_edit()

    def read(self):
        self.refresh_edit()
        return read_text(self.edit)

    def clear(self):
        # 先 Esc 取消可能残留的组合，再全选删除
        tap(0x1B)
        time.sleep(0.05)
        combo(0x11, 0x41)
        time.sleep(0.04)
        tap(0x2E)
        time.sleep(0.06)

    def close(self):
        try:
            combo(0x11, 0x53)  # Ctrl+S
            time.sleep(0.15)
            user32.PostMessageW(self.hwnd, 0x0010, 0, 0)  # WM_CLOSE
        except Exception:
            pass
        for _ in range(15):
            time.sleep(0.08)
            if not any(h == self.hwnd for h, *_ in visible_windows()):
                break


# ===========================================================================
# 输入法切换（Win+Space + 探针日志探测）
# ===========================================================================
# 数据目录：设置 ZIME_DATA_DIR 时与服务端一起落到隔离目录（config.ini / logs / 词频等），
# 不再读写真实用户目录；probe.log 由宿主进程里的探针写，始终在真实 %LOCALAPPDATA%\Zime\logs。
def _zime_data_dir():
    return os.environ.get("ZIME_DATA_DIR") or os.path.join(
        os.environ.get("LOCALAPPDATA", ""), "Zime")


def log_path(name):
    if name == "probe.log":
        return os.path.join(os.environ.get("LOCALAPPDATA", ""), "Zime", "logs", name)
    return os.path.join(_zime_data_dir(), "logs", name)


def config_path():
    return os.path.join(_zime_data_dir(), "config.ini")


def file_size(p):
    try:
        return os.path.getsize(p)
    except OSError:
        return 0


def probe_log_len():
    return file_size(log_path("probe.log"))


def ime_switch_to_zime(limit=8):
    """用 Win+Space 轮询切到 Zime。返回 (presses, cycle)；失败 (None, None)。
    判定：按一下 'a'，探针日志增长 → 当前是 Zime（再 Esc 取消预编辑）。
    非 Zime 时把误输入的字母清掉（Backspace×2）。"""
    presses = 0
    while presses <= limit:
        mark = probe_log_len()
        tap(0x41)  # 'a'
        time.sleep(0.22)
        if probe_log_len() > mark:
            tap(0x1B)  # Esc 取消
            time.sleep(0.2)
            if presses == 0:
                # 已经在 Zime：测一圈循环长度
                cycle = 0
                while cycle < limit:
                    win_space()
                    cycle += 1
                    m2 = probe_log_len()
                    tap(0x41)
                    time.sleep(0.2)
                    if probe_log_len() > m2:
                        tap(0x1B)
                        time.sleep(0.15)
                        return presses, cycle
                    tap(0x08)
                    tap(0x08)
                    time.sleep(0.08)
                return presses, None
            # 测 cycle：继续按直到回到 Zime
            cycle = 0
            while cycle < limit:
                win_space()
                cycle += 1
                m2 = probe_log_len()
                tap(0x41)
                time.sleep(0.2)
                if probe_log_len() > m2:
                    tap(0x1B)
                    time.sleep(0.15)
                    return presses, cycle
                tap(0x08)
                tap(0x08)
                time.sleep(0.08)
            return presses, None
        # 当前不是 Zime：清掉误输入的字符
        tap(0x08)
        time.sleep(0.06)
        tap(0x08)
        time.sleep(0.08)
        win_space()
        presses += 1
    return None, None


# ===========================================================================
# 测试会话
# ===========================================================================
class Ctx:
    def __init__(self, srv, np, out_dir):
        self.srv = srv
        self.np = np
        self.out_dir = out_dir
        self.base_conf = srv.conf()
        self.base_stat = srv.stat()
        self.touched = []
        self.current = None  # 当前用例

    # ---- 基础动作 ----
    def seq(self, s, gap=KEY_GAP):
        send_seq(s, gap)
        time.sleep(SETTLE)

    def text(self):
        """读编辑区文本：先等连续两次读数一致（输入已落屏），最多等 TEXT_WAIT 秒。
        慢机器上按键到上屏有几百毫秒的可见延迟，直接读会读到旧文本造成假 FAIL。"""
        deadline = time.time() + TEXT_WAIT
        last = self.np.read()
        while time.time() < deadline:
            time.sleep(TEXT_POLL)
            cur = self.np.read()
            if cur == last:
                return cur
            last = cur
        return last

    def cand(self, sp):
        return self.srv.cand(sp)

    def stat(self):
        return self.srv.stat()

    def conf(self):
        return self.srv.conf()

    # ---- 配置临时修改（用例结束自动还原） ----
    def set_conf(self, key, val):
        if key not in self.touched:
            self.touched.append(key)
        if key == "fuzzy" and (val == "" or val is None):
            return self.srv.rq("SET fuzzy")
        return self.srv.rq("SET %s %s" % (key, val))

    def restore(self):
        for key in reversed(self.touched):
            orig = self.base_conf.get(key, "")
            if key == "fuzzy":
                if orig:
                    self.srv.rq("SET fuzzy %s" % orig)
                else:
                    self.srv.rq("SET fuzzy")
            else:
                self.srv.rq("SET %s %s" % (key, orig))
        self.touched = []
        # 输入状态
        for k, v in self.base_stat.items():
            if self.srv.stat().get(k) != v:
                self.srv.rq("SET %s %d" % (k, v))

    def reset(self):
        """每个用例前的干净状态：文档清空、拼写取消、四个状态开关回基线。"""
        self.np.front()
        self.np.clear()
        self.restore()
        time.sleep(0.05)

    def wait(self, ms=250):
        time.sleep(ms / 1000.0)

    # ---- 断言封装：返回 (ok, detail) ----
    def eq(self, expect, got=None, note=""):
        if got is None:
            got = self.text()
        if expect != got:
            # 兜底：刚读到的可能是落屏前的旧文本，再等一会儿看期望值是否出现
            deadline = time.time() + EQ_WAIT
            while time.time() < deadline:
                time.sleep(0.05)
                got = self.np.read()
                if got == expect:
                    break
        ok = expect == got
        d = "期望 %r，实际 %r" % (expect, got)
        if note:
            d += "（%s）" % note
        return ok, d


# ===========================================================================
# 场景定义
# ===========================================================================
CASES = []


def case(cat, name, group="e2e"):
    def deco(fn):
        CASES.append({"cat": cat, "name": name, "fn": fn, "group": group})
        return fn
    return deco


# ------------------------------ 基础输入与上屏 ------------------------------
@case("basic", "输入 nihao + 空格 → 你好")
def t_basic_nihao(c):
    c.seq("nihao")
    pre = c.text()
    c.seq(" ")
    return c.eq("你好", note="预编辑=%r" % pre)


@case("basic", "连续两次输入 nihao + 空格 → 你好你好")
def t_basic_twice(c):
    c.seq("nihao ")
    c.seq("nihao ")
    return c.eq("你好你好")


@case("basic", "空格上屏结果 = 候选首位（zhongguo → 中国）")
def t_basic_top1(c):
    top = c.cand("zhongguo")[0]
    c.seq("zhongguo ")
    return c.eq(top)


@case("basic", "数字键 1 选第一个候选（shi → 首位）")
def t_basic_digit1(c):
    top = c.cand("shi")[0]
    c.seq("shi1")
    return c.eq(top)


@case("basic", "数字键 3 选第三个候选（shi）")
def t_basic_digit3(c):
    cs = c.cand("shi")
    c.seq("shi3")
    return c.eq(cs[2], note="CAND=%r" % cs[:7])


@case("basic", "回车把拼音原样上屏（nihao + 回车 → nihao）")
def t_basic_enter_raw(c):
    c.seq("nihao<enter>")
    return c.eq("nihao")


@case("basic", "数字选词后继续输入：zhongguo 1 + ren 空格 → 中国人")
def t_basic_continue(c):
    z = c.cand("zhongguo")[0]
    r = c.cand("ren")[0]
    c.seq("zhongguo1")
    c.seq("ren ")
    return c.eq(z + r)


@case("basic", "长句整句输入（wojintianqugongyuansanbu → 首选整句）")
def t_basic_long(c):
    sp = "wojintianqugongyuansanbu"
    top = c.cand(sp)[0]
    c.seq(sp + " ")
    ok, d = c.eq(top)
    if ok and len(top) < 6:
        return False, "长句候选过短：%r（候选=%r）" % (top, c.cand(sp)[:3])
    return ok, d


@case("basic", "分次上屏组成句子：women + yiqi + quchuanba")
def t_basic_phrase(c):
    w = c.cand("women")[0]
    y = c.cand("yiqi")[0]
    q = c.cand("quchuanba")[0]
    c.seq("women ")
    c.seq("yiqi ")
    c.seq("quchuanba ")
    return c.eq(w + y + q)


@case("basic", "中文状态按住 Shift 打大写：全大写 NIHAO → 直接输出英文 NIHAO（设计行为）")
def t_basic_upper_shift(c):
    c.seq("NIHAO")
    return c.eq("NIHAO")


@case("basic", "极快连打不丢键（8 字母零间隔连发）")
def t_basic_fast(c):
    sp = "shijie"
    top = c.cand(sp)[0]
    c.seq(sp, gap=0.0)
    c.seq(" ", gap=0.0)
    time.sleep(0.3)
    return c.eq(top, note="快速连打 %s" % sp)


@case("basic", "上屏后按空格插入空格（nihao 空格 + 空格）")
def t_basic_space_after(c):
    c.seq("nihao ")
    c.seq(" ")
    return c.eq("你好 ")


# ------------------------------ 改错与取消 ------------------------------
@case("edit", "退格删一个字母（nihao + BS → niha）")
def t_edit_bs(c):
    c.seq("nihao<bs>")
    pre = c.text()
    top = c.cand("niha")[0]
    c.seq(" ")
    return c.eq(top, note="退格后预编辑=%r" % pre) if pre == "niha" else (False, "退格后预编辑期望 'niha'，实际 %r" % pre)


@case("edit", "退格删光后拼写取消（ni + BS×2 + 空格 → 空格）")
def t_edit_bs_empty(c):
    c.seq("ni<bs><bs> ")
    return c.eq(" ")


@case("edit", "Esc 取消组合（nihao + Esc → 空）")
def t_edit_esc(c):
    c.seq("nihao<esc>")
    return c.eq("")


@case("edit", "退格到空后换词（nihao BS×5 zhongguo 空格 → 中国首位）")
def t_edit_bs_then_type(c):
    top = c.cand("zhongguo")[0]
    c.seq("nihao<bs><bs><bs><bs><bs>")
    c.seq("zhongguo ")
    return c.eq(top)


@case("edit", "上屏后再输入再 Esc 不破坏已上屏文本")
def t_edit_esc_after_commit(c):
    c.seq("nihao ")
    c.seq("shi<esc>")
    return c.eq("你好")


@case("edit", "连按两次 Esc 无异常")
def t_edit_esc_twice(c):
    c.seq("nihao<esc><esc>")
    return c.eq("")


@case("edit", "上屏后接退格（删除已上屏的汉字）")
def t_edit_bs_after_commit(c):
    c.seq("nihao ")
    c.seq("<bs>")
    return c.eq("你")


# ------------------------------ 选词与翻页 ------------------------------
@case("select", "→ 右方向键后空格选第 2 个候选（nihao）")
def t_sel_right(c):
    cs = c.cand("nihao")
    c.seq("nihao<right> ")
    got = c.text()
    # 「你哈」只消耗 niha、余下 o 会按部分提交继续组合（见 t_sel_right2 注释）；
    # 文档读数带续组合文本时按 Esc 取消剩余预编辑，只核对已上屏的候选词。
    if len(got) > len(cs[1]) and got.startswith(cs[1]):
        c.seq("<esc>")
        got = c.text()
    return c.eq(cs[1], got, note="CAND=%r" % cs[:7])


@case("select", "→→ 两次右方向键选第 3 个候选（zhongguo）")
def t_sel_right2(c):
    # 用 zhongguo 而不是 nihao：后者的第 3 项「你哈」只消耗 niha、余下 o 会继续组合（CommitKeep），
    # 上屏文本变成「你哈」+ 续组合的 o；zhongguo 首页候选都是完整匹配，选第 3 项必然整词上屏。
    cs = c.cand("zhongguo")
    c.seq("zhongguo<right><right> ")
    return c.eq(cs[2], note="CAND=%r" % cs[:7])


@case("select", "← 左方向键从第 1 项循环到本页最后一项（nihao）")
def t_sel_left_wrap(c):
    cs = c.cand("nihao")
    page = int(c.conf().get("page", "7"))
    last = cs[page - 1]
    c.seq("nihao<left> ")
    got = c.text()
    # 末项可能是只消耗前半段拼音的字（如每页 9 项时第 9 项「尼」，余下 hao 继续组词挂成预编辑）。
    # 此时按 Esc 取消剩余预编辑，文档里应只留下已上屏的末项。
    if len(got) > len(last) and got.startswith(last):
        c.seq("<esc>")
        got = c.text()
    return c.eq(last, got, note="CAND=%r" % cs[:page])


@case("select", "Tab 选下一个候选后空格（nihao）")
def t_sel_tab(c):
    cs = c.cand("nihao")
    c.seq("nihao<tab> ")
    got = c.text()
    if len(got) > len(cs[1]) and got.startswith(cs[1]):
        c.seq("<esc>")
        got = c.text()
    return c.eq(cs[1], got, note="CAND=%r" % cs[:7])


@case("select", "Tab Tab 再 Shift+Tab 回到第 2 个候选（nihao）")
def t_sel_shift_tab(c):
    cs = c.cand("nihao")
    c.seq("nihao<tab><tab><shift+tab> ")
    got = c.text()
    if len(got) > len(cs[1]) and got.startswith(cs[1]):
        c.seq("<esc>")
        got = c.text()
    return c.eq(cs[1], got, note="CAND=%r" % cs[:7])


@case("select", "= 下一页后数字 2 选该页第 2 项（shi）")
def t_sel_flip_plus(c):
    c.cand("shi")
    page2 = c.srv.flip(1)
    c.srv.hide()
    c.seq("shi=2")
    return c.eq(page2[1], note="第2页=%r" % page2[:7])


@case("select", "PageDown 下一页 + PageUp 回首页 + 1（shi）")
def t_sel_pgdn_pgup(c):
    page1 = c.cand("shi")
    c.seq("shi<pgdn><pgup>1")
    return c.eq(page1[0], note="首页=%r" % page1[:7])


@case("select", "= 翻到第 3 页后数字 3 选第 3 项（shi）")
def t_sel_flip2(c):
    c.cand("shi")
    c.srv.flip(1)
    page3 = c.srv.flip(1)
    c.srv.hide()
    c.seq("shi==3")
    return c.eq(page3[2], note="第3页=%r" % page3[:7])


@case("select", "连续翻页到底不崩溃，Esc 后恢复正常输入")
def t_sel_flip_end(c):
    c.seq("shi==========<esc>")
    top = c.cand("nihao")[0]
    c.seq("nihao ")
    return c.eq(top)


@case("select", "数字键 7 选本页第 7 项（nihao）")
def t_sel_digit7(c):
    # 先打到预编辑态再读候选：候选顺序随用户选词词频动态变化，按键前的探测才算数。
    # 首页字词优先占满后，第 7 项可能是单字（如「你」属 ni 音节）：选中它只上屏该字，
    # 余下 hao 作预编辑保留（部分提交设计），因此同时接受「整词」与「单字 + 剩余拼音」。
    c.seq("nihao")
    cs = c.cand("nihao")
    c.seq("7")
    pick = cs[6] if len(cs) > 6 else None
    ok, d = c.eq(pick, note="CAND=%r" % cs[:7])
    if not ok and pick and len(pick) == 1:
        ok, d = c.eq(pick + "hao", note="单字部分提交，剩余拼音保留")
    return ok, d


# ------------------------------ 标点与符号 ------------------------------
@case("punct", "中文逗号（, → ，）")
def t_punct_comma(c):
    c.seq(",")
    return c.eq("，")


@case("punct", "组合中按逗号：先上屏首候选再跟标点（zhongguo, → 中国，）")
def t_punct_during_comp(c):
    top = c.cand("zhongguo")[0]
    c.seq("zhongguo,")
    return c.eq(top + "，")


@case("punct", "中文问号与感叹号（? !）")
def t_punct_qe(c):
    c.seq("?!")
    return c.eq("？！")


@case("punct", "中文冒号与分号（: ;）")
def t_punct_cs(c):
    c.seq(":;")
    return c.eq("：；")


@case("punct", "成对括号 + 光标居中、选词后自动跳右：( nihao 空格 shi 空格 → （你好）是")
def t_punct_paren_mid(c):
    top = c.cand("nihao")[0]
    nxt = c.cand("shi")[0]
    c.seq("(")
    mid = c.text()
    c.seq("nihao ")
    c.seq("shi ")
    return c.eq("（%s）%s" % (top, nxt), note="左括号后=%r" % mid)


@case("punct", "成对引号 + 光标居中、选词后自动跳右：\" nihao 空格 shi 空格 → “你好”是")
def t_punct_quote_mid(c):
    top = c.cand("nihao")[0]
    nxt = c.cand("shi")[0]
    c.seq('"')
    mid = c.text()
    c.seq("nihao ")
    c.seq("shi ")
    return c.eq("“%s”%s" % (top, nxt), note="左引号后=%r" % mid)


@case("punct", "书名号《》 + 选词后自动跳右：< zhongguo 空格 shi 空格 → 《中国》是")
def t_punct_book(c):
    top = c.cand("zhongguo")[0]
    nxt = c.cand("shi")[0]
    c.seq("<<")
    mid = c.text()
    c.seq("zhongguo ")
    c.seq("shi ")
    return c.eq("《%s》%s" % (top, nxt), note="左书名号后=%r" % mid)


@case("punct", "默认自定义标点 [ → 「」、{ → 〔〕 + 选词后自动跳右")
def t_punct_bracket(c):
    for key, l, r in (("[", "「", "」"), ("{", "〔", "〕")):
        c.reset()
        top = c.cand("shi")[0]
        nxt = c.cand("nihao")[0]
        c.seq(key)
        mid = c.text()
        c.seq("shi ")
        c.seq("nihao ")
        ok, d = c.eq("%s%s%s%s" % (l, top, r, nxt), note="%s 后=%r" % (key, mid))
        if not ok:
            return False, d
    return True, ""


@case("punct", "中文破折号（Shift+- → ——）")
def t_punct_dash(c):
    c.seq("_")
    return c.eq("——")


@case("punct", "中文省略号（^ → ……）")
def t_punct_ellipsis(c):
    c.seq("^")
    return c.eq("……")


@case("punct", "中文顿号（\\ → 、）")
def t_punct_dun(c):
    c.seq("\\")
    return c.eq("、")


@case("punct", "数字后按句号仍是英文点（12. → 12.）")
def t_punct_digit_dot(c):
    c.seq("12.")
    return c.eq("12.")


@case("punct", "拼音串回车原样上屏后按句号用英文点（nihao 回车 . → nihao.）")
def t_punct_enter_then_dot(c):
    c.seq("nihao<enter>.")
    return c.eq("nihao.")


@case("punct", "拼音串 Shift 单击上屏后按句号用英文点（nihao Shift . → nihao.）")
def t_punct_shift_surface_then_dot(c):
    c.seq("nihao")
    c.seq("<shift>")
    if c.stat().get("ascii") == 1:
        c.seq(".")
        c.seq("<shift>")
    else:
        c.seq(".")
    return c.eq("nihao.")


@case("punct", "中文模式直打英文词后按句号用英文点（hello. → hello.）")
def t_punct_alpha_then_dot(c):
    c.seq("hello.")
    return c.eq("hello.")


@case("punct", "中文货币符号（Shift+4 → ¥，按 rime-ice half_shape 配置）")
def t_punct_yen(c):
    # 标点器的 half_shape 把 '$' 映射为 '¥'（U+00A5）；
    # 全角形状 full_shape 才映射 '￥'（U+FFE5）。此处按项目自带配置断言。
    c.seq("$")
    return c.eq("¥")


@case("punct", "数字后按冒号/逗号保持半角（12:30 → 12:30，1,000 → 1,000）")
def t_punct_digit_colon_comma(c):
    # 标点器的数字分隔符虽是 ",.:"，但数字键由宿主直接
    # 输入、Rime 看不到光标前字符；探针需按光标前是否为 ASCII 数字自行保持半角。
    bad = []
    for seq, want in (("12:30", "12:30"), ("1,000", "1,000"), ("3.14", "3.14"), ("12.5%", "12.5%")):
        c.reset()
        c.seq(seq)
        got = c.text()
        if got != want:
            bad.append((seq, got))
    return (not bad), "期望全半角保持，实际不符（输入, 上屏）=%r" % bad


@case("punct", "独立按双引号不出现单个右引号：清空后连按 4 次每次都是成对 “”")
def t_punct_quote_alone(c):
    # 引擎标点器的引号配对状态跨会话残留，旧实现交替输出 “” / ” / “” / ”。
    bad = []
    for i in range(1, 5):
        c.reset()
        c.seq('"')
        t = c.text()
        if t != "“”":
            bad.append((i, t))
    return (not bad), "期望 4 次均为 “”，实际=%r（次序, 上屏）" % bad


@case("punct", "独立按单引号不出现单个右单引号：清空后连按 4 次每次都是成对 ‘’")
def t_punct_apos_alone(c):
    bad = []
    for i in range(1, 5):
        c.reset()
        c.seq("'")
        t = c.text()
        if t != "‘’":
            bad.append((i, t))
    return (not bad), "期望 4 次均为 ‘’（或组合分隔符行为另测），实际=%r（次序, 上屏）" % bad


@case("punct", "引号闭合后光标在右引号后，再按引号开新一对：\"nihao <right>\" → “你好”“”")
def t_punct_quote_reopen(c):
    top = c.cand("nihao")[0]
    c.seq('"')
    c.seq("nihao ")
    c.seq("<right>")
    c.seq('"')
    return c.eq("“%s”“”" % top)


# ------------------------------ 中英与英文输入 ------------------------------
@case("english", "Shift 单击切英文：hello 空格 → hello，再切回中文 nihao 空格 → 你好")
def t_en_shift_toggle(c):
    c.seq("<shift>")
    st1 = c.stat().get("ascii")
    c.seq("hello ")
    mid = c.text()
    c.seq("<shift>")
    st2 = c.stat().get("ascii")
    top = c.cand("nihao")[0]
    c.seq("nihao ")
    ok = (st1 == 1 and mid == "hello " and st2 == 0)
    ok2, d = c.eq("hello " + top, note="切换后 ascii=%r→%r，英文段=%r" % (st1, st2, mid))
    return (ok and ok2), d


@case("english", "英文模式输入邮箱（切英文后 test@example.com）")
def t_en_email(c):
    c.seq("<shift>")
    c.seq("test@example.com")
    got = c.text()
    c.seq("<shift>")
    return c.eq("test@example.com")


@case("english", "英文模式输入网址（切英文后 www.baidu.com）")
def t_en_url(c):
    c.seq("<shift>")
    c.seq("www.baidu.com")
    c.seq("<shift>")
    return c.eq("www.baidu.com")


@case("english", "空串 Shift+A 直接输入大写 A，再打 nihao → A你好")
def t_en_shift_a(c):
    top = c.cand("nihao")[0]
    c.seq("A")
    a = c.text()
    c.seq("nihao ")
    return c.eq("A" + top, note="Shift+A 后=%r" % a)


@case("english", "组合中按住 Shift 按 A：先上屏当前词再输出大写 A（nihao + Shift+A → 你好A）")
def t_en_shift_a_while_comp(c):
    top = c.cand("nihao")[0]
    c.seq("nihao")
    combo(0x10, 0x41)
    time.sleep(SETTLE)
    return c.eq(top + "A")


@case("english", "英文模式下数字/标点原样（切英文后 123,456.78）")
def t_en_digits(c):
    c.seq("<shift>")
    c.seq("123,456.78")
    c.seq("<shift>")
    return c.eq("123,456.78")


@case("english", "英文模式按回车换行（切英文后 hello 回车 world）")
def t_en_enter(c):
    c.seq("<shift>")
    c.seq("hello<enter>world")
    c.seq("<shift>")
    return c.eq("hello\r\nworld") if c.text() in ("hello\r\nworld", "hello\nworld", "hello\rworld") else c.eq("hello\r\nworld")


@case("english", "中文状态下大写后继续中文（A + nihao 空格）")
def t_en_caps_then_cn(c):
    top = c.cand("nihao")[0]
    c.seq("A")
    c.seq("nihao ")
    return c.eq("A" + top)


@case("english", "中文模式直打英文词+空格首选英文词（chatgpt/aigc/deepseek/biden/hello）")
def t_en_ascii_word_top(c):
    # 纯英文拼写时整词英文候选应排第一（ordered_engine 已提，但 rank_items 的词层级
    # 把多音节汉字词排在英文候选之前，导致 chatgpt → 插图共同、hello → 合理里）。
    bad = []
    for w in ("chatgpt", "aigc", "deepseek", "biden", "hello"):
        c.reset()
        cs = c.cand(w)
        top = cs[0] if cs else ""
        c.seq(w + " ")
        got = c.text()
        if not (top.lower() == w and got == top):
            bad.append((w, top, got, cs[:4]))
    return (not bad), "期望候选首位=原词且空格上屏该词；不符=%r（词, 首位候选, 上屏, 前4候选）" % bad


# ------------------------------ 组合中的标点与分隔符 ------------------------------
@case("compose", "组合中 Shift+数字逐个输入标点：zhongguo + ! @ # $ % ^ & * ( ) → 中国+标点")
def t_compose_shift_digit(c):
    # Shift+1..0 对应 vk 0x31..0x39，旧实现在组合中落进数字选词分支（未判 Shift），
    # 直接选第 1..9 个候选并丢掉标点（zhongguo@ → 种过）。
    top = c.cand("zhongguo")[0]
    # 成对补全开启后，左括号上屏会自动补出右括号（光标居中），故「(」的期望是「（）」。
    want = [
        ("!", "！"), ("@", "@"), ("#", "#"), ("$", "¥"), ("%", "%"),
        ("^", "……"), ("&", "&"), ("*", "*"), ("(", "（）"), (")", "）"),
    ]
    bad = []
    for key, sym in want:
        c.reset()
        c.seq("zhongguo" + key)
        got = c.text()
        if got != top + sym:
            bad.append((key, got, top + sym))
    return (not bad), "期望 %r+标点；不符=%r（按键, 上屏, 期望）" % (top, bad)


@case("compose", "组合中撇号作拼音分隔符：xi'an → 西安，fang'an → 方案，dang'an → 档案，tian'anmen → 天安门")
def t_compose_apostrophe_sep(c):
    # 协议层 CAND("xi'an") 已返回西安，但探针对组合中的 ' 走标点分支 → 洗’按。
    words = [("xi'an", "西安"), ("fang'an", "方案"), ("dang'an", "档案"), ("tian'anmen", "天安门")]
    bad = []
    for sp, expect in words:
        c.reset()
        cs = c.cand(sp)
        top = cs[0] if cs else ""
        c.seq(sp + " ")
        got = c.text()
        if got != top or top != expect:
            bad.append((sp, expect, top, got))
    return (not bad), "期望（拼写, 期望词, 候选首位, 上屏）；不符=%r" % bad


# ------------------------------ 全局热键切换状态 ------------------------------
@case("hotkey", "Ctrl+Shift+F 简繁切换：切繁体后 zhongguo 空格的候选变化 / 回简体")
def t_hk_trad(c):
    c.seq("<ctrl+shift+f>")
    time.sleep(0.2)
    st1 = c.stat().get("trad")
    top_t = c.cand("zhongguo")[0]
    c.seq("zhongguo ")
    got_t = c.text()
    c.seq("<ctrl+shift+f>")
    time.sleep(0.2)
    st2 = c.stat().get("trad")
    top_s = c.cand("zhongguo")[0]
    c.reset()
    c.seq("zhongguo ")
    got_s = c.text()
    ok = st1 == 1 and st2 == 0 and got_t == top_t and got_s == top_s
    detail = "trad 切换 %r→%r；繁体候选首位=%r，上屏=%r；简体首位=%r，上屏=%r" % (
        st1, st2, top_t, got_t, top_s, got_s)
    if ok and got_t == "中国" and top_s == "中国":
        ok = False
        detail += "；切繁体后上屏仍是简体「中国」"
    return ok, detail


@case("hotkey", "Ctrl+Alt+E 中英切换（临时开热键）：切英文 hello 空格 → hello，切回中文")
def t_hk_ascii(c):
    if c.base_conf.get("hot_ascii") != "1":
        c.set_conf("hot_ascii", "1")
    c.seq("<ctrl+alt+e>")
    time.sleep(0.2)
    # Win11 记事本收到 Alt 会进入菜单模式并吞掉后续键入（与输入法无关：微软拼音下按 Alt 单键同样丢字）；
    # 按 Esc 退出菜单模式后再验证热键效果，否则测的只是记事本的菜单态。
    c.seq("<esc>")
    time.sleep(0.15)
    st1 = c.stat().get("ascii")
    c.seq("hello ")
    mid = c.text()
    c.seq("<ctrl+alt+e>")
    time.sleep(0.2)
    c.seq("<esc>")
    time.sleep(0.15)
    st2 = c.stat().get("ascii")
    top = c.cand("nihao")[0]
    c.seq("nihao ")
    ok = st1 == 1 and mid == "hello " and st2 == 0
    ok2, d = c.eq("hello " + top, note="ascii %r→%r" % (st1, st2))
    return (ok and ok2), d


@case("hotkey", "Ctrl+Alt+H 中英标点切换（临时开热键）：切英文标点 , → ,")
def t_hk_punct(c):
    if c.base_conf.get("hot_punct") != "1":
        c.set_conf("hot_punct", "1")
    c.seq("<ctrl+alt+h>")
    time.sleep(0.2)
    c.seq("<esc>")  # 退出记事本 Alt 菜单模式（见 t_hk_ascii 注释）
    time.sleep(0.15)
    st1 = c.stat().get("punct")
    c.seq(",")
    mid = c.text()
    c.seq("<ctrl+alt+h>")
    time.sleep(0.2)
    c.seq("<esc>")
    time.sleep(0.15)
    st2 = c.stat().get("punct")
    c.reset()
    c.seq(",")
    tail = c.text()
    ok = st1 == 1 and mid == "," and st2 == 0
    ok2, d = c.eq("，", note="punct %r→%r，英文标点输出=%r" % (st1, st2, mid))
    return (ok and ok2), d


@case("hotkey", "Ctrl+Alt+F 全角切换（临时开热键）：full=1 后 , → ，（全角）")
def t_hk_full(c):
    if c.base_conf.get("hot_full") != "1":
        c.set_conf("hot_full", "1")
    c.seq("<ctrl+alt+f>")
    time.sleep(0.2)
    c.seq("<esc>")  # 退出记事本 Alt 菜单模式（见 t_hk_ascii 注释）
    time.sleep(0.15)
    st1 = c.stat().get("full")
    c.seq(",")
    mid = c.text()
    c.seq("<ctrl+alt+f>")
    time.sleep(0.2)
    c.seq("<esc>")
    time.sleep(0.15)
    st2 = c.stat().get("full")
    ok = st1 == 1 and mid == "，" and st2 == 0
    return ok, "full %r→%r，逗号输出=%r" % (st1, st2, mid)


# ------------------------------ 方案切换 ------------------------------
@case("schema", "双拼·自然码：nihk 空格 → 你好，uijx 空格 → 世界")
def t_schema_natural(c):
    c.set_conf("schema", "double_pinyin")
    time.sleep(0.3)
    a = c.cand("nihk")[0]
    b = c.cand("uijx")[0]
    c.seq("nihk ")
    c.seq("uijx ")
    return c.eq(a + b)


@case("schema", "双拼·微软：nihk 空格 → 你好")
def t_schema_mspy(c):
    c.set_conf("schema", "double_pinyin_mspy")
    time.sleep(0.3)
    a = c.cand("nihk")[0]
    c.seq("nihk ")
    return c.eq(a)


@case("schema", "双拼·小鹤：nihc 空格 → 你好")
def t_schema_flypy(c):
    c.set_conf("schema", "double_pinyin_flypy")
    time.sleep(0.3)
    a = c.cand("nihc")[0]
    c.seq("nihc ")
    return c.eq(a)


@case("schema", "切回全拼：nihao 空格 → 你好")
def t_schema_back(c):
    c.set_conf("schema", "double_pinyin")
    time.sleep(0.3)
    c.restore()
    time.sleep(0.3)
    a = c.cand("nihao")[0]
    c.seq("nihao ")
    return c.eq(a)


# ------------------------------ 候选窗与鼠标 ------------------------------
def cand_rect():
    h = USER32.FindWindowW("ZimeCandidateWindow", None)
    if not h or not USER32.IsWindowVisible(h):
        return None
    rc = wintypes.RECT()
    USER32.GetWindowRect(h, ctypes.byref(rc))
    return rc.left, rc.top, rc.right, rc.bottom


def cand_visible():
    h = USER32.FindWindowW("ZimeCandidateWindow", None)
    return bool(h) and bool(USER32.IsWindowVisible(h))


@case("cand", "输入时候选窗出现，上屏后收起")
def t_cand_visible(c):
    c.seq("nihao")
    v1 = cand_visible()
    c.seq(" ")
    time.sleep(0.15)
    v2 = cand_visible()
    ok = v1 and not v2
    return ok, "输入中可见=%s，上屏后可见=%s" % (v1, v2)


@case("cand", "Esc 取消后候选窗收起")
def t_cand_esc_hide(c):
    c.seq("nihao<esc>")
    time.sleep(0.15)
    return (not cand_visible()), "Esc 后候选窗可见=%s" % cand_visible()


@case("cand", "鼠标点击第 1 个候选上屏 → 你好，候选窗收起")
def t_cand_click(c):
    import ctypes as _ct
    top = c.cand("nihao")[0]
    c.seq("nihao")
    rc = cand_rect()
    if not rc:
        return False, "候选窗不可见"
    old = wintypes.POINT()
    USER32.GetCursorPos(ctypes.byref(old))
    # 候选项命中点按 96 DPI 设计度量乘 DPI 缩放：第 1 项永远在第一行，点第一行的纵向中心；
    # 纵向中心只取决于形态（`cand_style`，服务端 SET 后即时落盘到 config.ini）、与折成几行无关：
    #   单行紧凑 S_PAD_T 6 + S_ROW_H/2 16 = 22；双行 D_PAD_T 8 + D_TOP_H 20 + D_GAP 2 +
    #   (D_ROW_H 34 - ITEM_H 32)/2 + ITEM_H/2 16 = 47；展开面板 P_PAD_T 8 + ITEM_H/2 16 = 24。
    # 不能按窗口高度猜：单行紧凑放不下时同样折行（两行高 76 ≥ 56 设计像素），按双行取 47
    # 会落到第二行第一项（第 7 个候选）。
    try:
        with open(config_path(), encoding="utf-8", errors="ignore") as f:
            style = "double"
            for ln in f:
                ln = ln.strip()
                if ln.startswith("cand_style="):
                    style = ln.split("=", 1)[1].strip()
                    break
    except Exception:
        style = "double"
    h = USER32.FindWindowW("ZimeCandidateWindow", None)
    try:
        scale = (USER32.GetDpiForWindow(h) or 96) / 96.0
    except Exception:
        scale = 1.0
    x = rc[0] + int(round(28 * scale))
    y0 = {"single": 22, "panel": 24}.get(style, 47)
    y = rc[1] + int(round(y0 * scale))
    USER32.SetCursorPos(x, y)
    time.sleep(0.12)
    USER32.mouse_event(0x0002, 0, 0, 0, 0)
    USER32.mouse_event(0x0004, 0, 0, 0, 0)
    time.sleep(0.30)
    USER32.SetCursorPos(old.x, old.y)
    got = c.text()
    vis = cand_visible()
    ok = (got == top and not vis)
    return ok, "点击第1项期望=%r 实际=%r 候选窗可见=%s" % (top, got, vis)


@case("cand", "右键候选后点菜单外（标题栏）再左键候选 → 仍上屏汉字且无残留拼音")
def t_cand_rclick_outside(c):
    top = c.cand("nihao")[0]
    c.seq("nihao")
    rc = cand_rect()
    if not rc:
        return False, "候选窗不可见"
    old = wintypes.POINT()
    USER32.GetCursorPos(ctypes.byref(old))
    h = USER32.FindWindowW("ZimeCandidateWindow", None)
    try:
        scale = (USER32.GetDpiForWindow(h) or 96) / 96.0
    except Exception:
        scale = 1.0
    try:
        with open(config_path(), encoding="utf-8", errors="ignore") as f:
            style = "single"
            for ln in f:
                ln = ln.strip()
                if ln.startswith("cand_style="):
                    style = ln.split("=", 1)[1].strip()
                    break
    except Exception:
        style = "single"
    x = rc[0] + int(round(28 * scale))
    y0 = {"single": 22, "panel": 24}.get(style, 47)
    y = rc[1] + int(round(y0 * scale))
    menu = []
    try:
        # 右键第 1 个候选：弹出候选右键菜单
        USER32.SetCursorPos(x, y)
        time.sleep(0.12)
        USER32.mouse_event(0x0008, 0, 0, 0, 0)
        time.sleep(0.05)
        USER32.mouse_event(0x0010, 0, 0, 0, 0)
        time.sleep(0.5)
        menu = [w for w in visible_windows() if w[2] in ("#32768", "#32769")]
        if not menu:
            return False, "右键菜单未弹出"
        # 点菜单外的标题栏：宿主收到点击后提前终止组合，原样拼音 nihao 会被留在文档里
        nrc = wintypes.RECT()
        USER32.GetWindowRect(c.np.hwnd, ctypes.byref(nrc))
        tx = (nrc.left + nrc.right) // 2
        ty = nrc.top + int(round(12 * scale))
        USER32.SetCursorPos(tx, ty)
        time.sleep(0.12)
        USER32.mouse_event(0x0002, 0, 0, 0, 0)
        time.sleep(0.05)
        USER32.mouse_event(0x0004, 0, 0, 0, 0)
        time.sleep(0.55)
        # 再左键候选窗里的第 1 项：应把残留拼音替换成汉字候选
        rc2 = cand_rect()
        if not rc2:
            return False, "点菜单外后候选窗消失"
        px = rc2[0] + int(round(28 * scale))
        py = rc2[1] + int(round(y0 * scale))
        USER32.SetCursorPos(px, py)
        time.sleep(0.12)
        USER32.mouse_event(0x0002, 0, 0, 0, 0)
        time.sleep(0.05)
        USER32.mouse_event(0x0004, 0, 0, 0, 0)
        time.sleep(0.45)
        got = c.text()
    finally:
        USER32.SetCursorPos(old.x, old.y)
    ok = got == top
    return ok, "期望=%r 实际=%r（右键菜单=%d）" % (top, got, len(menu))


@case("cand", "无候选拼音 vv：候选窗提示仍可见，回车原样上屏")
def t_cand_empty(c):
    c.seq("vv")
    vis = cand_visible()
    c.seq("<enter>")
    return (vis and c.text() == "vv"), "候选窗可见=%s，回车后=%r" % (vis, c.text())


@case("cand", "状态栏在有输入时可见（ZimeStatusBar）")
def t_cand_bar(c):
    # 状态栏由输入活动驱动：发一次候选请求触发输入再查可见性（HIDE 不再收起状态栏）
    c.cand("ni")
    time.sleep(0.15)
    h = USER32.FindWindowW("ZimeStatusBar", None)
    vis = bool(h) and bool(USER32.IsWindowVisible(h))
    c.srv.hide()
    return vis, "ZimeStatusBar hwnd=%r 可见=%s" % (h, vis)


@case("cand", "状态栏自动隐藏：停止输入 1 秒后收起、再输入重现（再还原）")
def t_cand_bar_autohide(c):
    old = wintypes.POINT()
    USER32.GetCursorPos(ctypes.byref(old))
    USER32.SetCursorPos(200, 12)  # 避开状态栏，避免鼠标悬停阻止自动收起
    try:
        c.set_conf("bar_auto_hide", "1")
        c.set_conf("bar_hide_secs", "1")
        c.cand("ni")
        time.sleep(0.25)
        h = USER32.FindWindowW("ZimeStatusBar", None)
        v1 = bool(h) and bool(USER32.IsWindowVisible(h))
        c.srv.hide()
        time.sleep(1.6)
        v2 = bool(h) and bool(USER32.IsWindowVisible(h))
        c.cand("hao")
        time.sleep(0.25)
        v3 = bool(h) and bool(USER32.IsWindowVisible(h))
        c.srv.hide()
        time.sleep(1.6)
        v4 = bool(h) and bool(USER32.IsWindowVisible(h))
        ok = v1 and (not v2) and v3 and (not v4)
        return ok, "输入后可见=%s，停手1.6s后可见=%s，再输入后可见=%s，再停手1.6s后可见=%s" % (v1, v2, v3, v4)
    finally:
        c.restore()
        USER32.SetCursorPos(old.x, old.y)


# ------------------------------ 候选附加：Emoji / 符号 / 模糊音 ------------------------------
@case("extra", "Emoji 候选：weixiao 第 5 项上屏（数字 5）")
def t_extra_emoji(c):
    cs = c.cand("weixiao")
    if len(cs) < 5:
        return False, "候选不足 5 项: %r" % cs
    c.seq("weixiao5")
    return c.eq(cs[4], note="CAND[4]=%r" % cs[4])


@case("extra", "符号候选：shi 第 6 项上屏（数字 6）")
def t_extra_symbol(c):
    cs = c.cand("shi")
    if len(cs) < 6:
        return False, "候选不足 6 项: %r" % cs
    c.seq("shi6")
    return c.eq(cs[5], note="CAND[5]=%r" % cs[5])


@case("extra", "关闭 Emoji 候选后 weixiao 无表情（再还原）")
def t_extra_emoji_off(c):
    c.set_conf("emoji", "0")
    time.sleep(0.2)
    cs = c.cand("weixiao")
    non_word = [x for x in cs[:7] if not all("\u3400" <= ch <= "\u9fff" for ch in x)]
    c.restore()
    time.sleep(0.2)
    return (len(non_word) == 0), "关闭 emoji 后 weixiao 前 7 项=%r，非汉字=%r" % (cs[:7], non_word)


@case("extra", "开启模糊音 sh-s 后 si 候选出现「是」（再还原）")
def t_extra_fuzzy(c):
    c.set_conf("fuzzy", "sh-s")
    time.sleep(0.2)
    cs = c.cand("si")
    ok = "是" in cs
    c.restore()
    time.sleep(0.2)
    return ok, "fuzzy=sh-s 时 CAND(si)=%r" % cs[:7]


# ------------------------------ 综合日常句 ------------------------------
@case("daily", "口语短句：jintiantianqihenhao + 空格 → 首选整句")
def t_daily_sentence(c):
    sp = "jintiantianqihenhao"
    top = c.cand(sp)[0]
    c.seq(sp + " ")
    ok, d = c.eq(top)
    if ok and len(top) < 6:
        return False, "整句候选过短 %r（候选=%r）" % (top, c.cand(sp)[:3])
    return ok, d


@case("daily", "标点后接词：, nihao 空格 → ，你好")
def t_daily_punct_then_word(c):
    top = c.cand("nihao")[0]
    c.seq(",")
    c.seq("nihao ")
    return c.eq("，" + top)


@case("daily", "一句话含标点：woaibeijing, + 空格? 分步（woaibeijing 空格 ,）")
def t_daily_mixed_sentence(c):
    a = c.cand("woaibeijing")[0]
    c.seq("woaibeijing ")
    c.seq(",")
    b = c.cand("women")[0]
    c.seq("women ")
    c.seq("shijie ")
    sj = c.cand("shijie")[0]
    return c.eq(a + "，" + b + sj)


# ===========================================================================
# 候选精准度（走管道只读 CAND：只查不选，不增加用户词频）
# 真值集取自宿主词表 base.dict.yaml（engine/host）：每个拼写取权重最高的多字汉字词，
# 同拼写有次高词权重 ≥ 90% 最高权重的（同音歧义、期望不唯一）跳过。
# ===========================================================================
_HERE_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
_RIME_BASE_DICT_CANDIDATES = [
    r"C:\Program Files\Zime\engine\host\base.dict.yaml",
    r"E:\test\engine\host\base.dict.yaml",
    os.path.join(_HERE_ROOT, "engine", "host", "base.dict.yaml"),
    os.path.join(_HERE_ROOT, "vendor", "rime-ice", "rime-ice-main", "cn_dicts", "base.dict.yaml"),
]
RIME_BASE_DICT = next((p for p in _RIME_BASE_DICT_CANDIDATES if os.path.exists(p)), _RIME_BASE_DICT_CANDIDATES[0])

_DICT_ENTRIES = None
_ACC_CACHE = {}


def _is_han_text(s):
    return bool(s) and all("\u4e00" <= ch <= "\u9fff" for ch in s)


def _base_dict_entries():
    """返回 [(weight, spelling, word)] 按权重降序（首次调用解析词典，之后缓存）。"""
    global _DICT_ENTRIES
    if _DICT_ENTRIES is not None:
        return _DICT_ENTRIES
    by_sp = {}
    started = False
    with io.open(RIME_BASE_DICT, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if not started:
                if line.strip() == "...":
                    started = True
                continue
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            if len(parts) < 3:
                continue
            word, py = parts[0], parts[1]
            if not _is_han_text(word) or not (2 <= len(word) <= 6):
                continue
            sy = py.split()
            if len(sy) != len(word) or not all(s.isascii() and s.isalpha() and s.islower() for s in sy):
                continue
            try:
                w = int(parts[2])
            except ValueError:
                continue
            by_sp.setdefault("".join(sy), []).append((w, word))
    items = []
    for sp, lst in by_sp.items():
        lst.sort(reverse=True)
        if len(lst) > 1 and lst[1][0] >= lst[0][0] * 0.9:
            continue
        items.append((lst[0][0], sp, lst[0][1]))
    items.sort(key=lambda x: (-x[0], x[1]))
    _DICT_ENTRIES = items
    return items


def _acc_cand(c, sp):
    """同一拼写只查一次 CAND 首页（不翻页、不提交）。"""
    if sp not in _ACC_CACHE:
        _ACC_CACHE[sp] = c.cand(sp)
    return _ACC_CACHE[sp]


def _acc_sets():
    """两字词权重前 300 条；三字及以上词权重前 200 条。"""
    allw = _base_dict_entries()
    two = [e for e in allw if len(e[2]) == 2][:300]
    longw = [e for e in allw if len(e[2]) >= 3][:200]
    return two, longw


def _acc_top_rate(c, entries, topn, min_pct):
    miss = []
    not_in = []
    for _w, sp, word in entries:
        cs = _acc_cand(c, sp)
        top = cs[0] if cs else ""
        if top != word:
            miss.append((sp, word, top))
            if word not in cs[:topn]:
                not_in.append((sp, word, cs[:3]))
    hit = len(entries) - len(miss)
    pct = hit * 100.0 / len(entries)
    ok = pct >= min_pct
    d = "命中 %d/%d（%.1f%%，阈值 %.1f%%）" % (hit, len(entries), pct, min_pct)
    if miss:
        d += "；未进前 %d: %r；未命中示例: %r" % (topn, not_in[:5], miss[:10])
    return ok, d


@case("accuracy", "词典高频两字词 300 条：首选命中率 ≥ 98%")
def t_acc_two_top1(c):
    two, _ = _acc_sets()
    return _acc_top_rate(c, two, 1, 98.0)


@case("accuracy", "词典高频两字词 300 条：目标词进前 3 比例 ≥ 99.5%")
def t_acc_two_top3(c):
    two, _ = _acc_sets()
    miss = []
    for _w, sp, word in two:
        cs = _acc_cand(c, sp)
        if word not in cs[:3]:
            miss.append((sp, word, cs[:3]))
    hit = len(two) - len(miss)
    pct = hit * 100.0 / len(two)
    ok = pct >= 99.5
    return ok, "前 3 命中 %d/%d（%.1f%%，阈值 99.5%%）；未命中 %r" % (hit, len(two), pct, miss[:8])


@case("accuracy", "词典高频三字及以上词 200 条：首选命中率 ≥ 99%")
def t_acc_long_top1(c):
    _, longw = _acc_sets()
    return _acc_top_rate(c, longw, 1, 99.0)


@case("accuracy", "超长短语不压过完整词：有限责任公司 / 保险公司 / 有限公司 首选")
def t_acc_overlong(c):
    want = [
        ("youxianzerengongsi", "有限责任公司"),
        ("baoxiangongsi", "保险公司"),
        ("youxiangongsi", "有限公司"),
    ]
    bad = []
    for sp, w in want:
        cs = _acc_cand(c, sp)
        top = cs[0] if cs else ""
        if top != w:
            bad.append((sp, "期望 %s" % w, "实际首位 %s" % top, cs[:4]))
    return not bad, "全部命中" if not bad else "未命中 %r" % bad[:4]


@case("accuracy", "非精确候选不凭历史选词压过精确词：moshi/bufen/shangpin/zhihui/touxian/buhui/haizi/bushi/yiqie/da")
def t_acc_exact_beats_freq(c):
    want = [
        ("moshi", "模式"), ("bufen", "部分"), ("shangpin", "商品"), ("zhihui", "只会"),
        ("touxian", "头衔"), ("buhui", "不会"), ("haizi", "孩子"), ("bushi", "不是"),
        ("yiqie", "一切"), ("da", "大"),
    ]
    bad = []
    for sp, w in want:
        cs = _acc_cand(c, sp)
        top = cs[0] if cs else ""
        if top != w:
            bad.append((sp, "期望 %s" % w, "实际首位 %s" % top))
    return not bad, "全部命中" if not bad else "未命中 %r" % bad


@case("accuracy", "常用多音节词 23 个：首选应为常用词（计算机/输入法/服务器/…/宠物）")
def t_acc_common_words(c):
    want = [
        ("jisuanji", "计算机"), ("shurufa", "输入法"), ("fuwuqi", "服务器"), ("diannao", "电脑"),
        ("lianxiren", "联系人"), ("zhongguo", "中国"), ("beijing", "北京"), ("shanghai", "上海"),
        ("daxue", "大学"), ("xuexiao", "学校"), ("laoshi", "老师"), ("tongxue", "同学"),
        ("pengyou", "朋友"), ("jiating", "家庭"), ("gongsi", "公司"), ("chengshi", "城市"),
        ("guojia", "国家"), ("shijie", "世界"), ("shijian", "时间"), ("dianhua", "电话"),
        ("shouji", "手机"), ("yinhang", "银行"), ("chongwu", "宠物"),
    ]
    bad = []
    for sp, w in want:
        cs = _acc_cand(c, sp)
        top = cs[0] if cs else ""
        if top != w:
            bad.append((sp, "期望 %s" % w, "实际首位 %s" % top))
    return not bad, "全部命中" if not bad else "未命中 %r" % bad


@case("accuracy", "同音词按常用度排序 12 组：世界/意见/实行/当时/相应/重点/健康/整个/主要/城市/时间/电话")
def t_acc_homophones(c):
    want = [
        ("shijie", "世界"), ("yijian", "意见"), ("shixing", "实行"), ("dangshi", "当时"),
        ("xiangying", "相应"), ("zhongdian", "重点"), ("jiankang", "健康"), ("zhengge", "整个"),
        ("zhuyao", "主要"), ("chengshi", "城市"), ("shijian", "时间"), ("dianhua", "电话"),
    ]
    bad = []
    for sp, w in want:
        cs = _acc_cand(c, sp)
        top = cs[0] if cs else ""
        if top != w:
            bad.append((sp, "期望 %s" % w, "实际首位 %s" % top))
    return not bad, "全部命中" if not bad else "未命中 %r" % bad


@case("accuracy", "单音节高频字 15 个：的/我/你/他/是/在/有/不/了/人/到/中/上/和/这 首选")
def t_acc_single_char(c):
    want = [
        ("de", "的"), ("wo", "我"), ("ni", "你"), ("ta", "他"), ("shi", "是"),
        ("zai", "在"), ("you", "有"), ("bu", "不"), ("le", "了"), ("ren", "人"),
        ("dao", "到"), ("zhong", "中"), ("shang", "上"), ("he", "和"), ("zhe", "这"),
    ]
    bad = []
    for sp, w in want:
        cs = _acc_cand(c, sp)
        top = cs[0] if cs else ""
        if top != w:
            bad.append((sp, "期望 %s" % w, "实际首位 %s" % top))
    return not bad, "全部命中" if not bad else "未命中 %r" % bad


@case("accuracy", "首页前 4 位只放汉字词候选：30 个多音节拼写不含符号/表情/英文")
def t_acc_head_no_symbol(c):
    two, _ = _acc_sets()
    sps = [e[1] for e in two[:30]]
    bad = []
    for sp in sps:
        cs = _acc_cand(c, sp)
        head = cs[:4]
        if len(head) < 4:
            continue
        for x in head:
            if not _is_han_text(x):
                bad.append((sp, head))
                break
    return not bad, "30 组首页前 4 位均为汉字词" if not bad else "出现非汉字词: %r" % bad[:6]


@case("accuracy", "首页候选不重复：30 个多音节拼写首页 7 项无重复词")
def t_acc_no_dup(c):
    two, _ = _acc_sets()
    sps = [e[1] for e in two[:30]]
    bad = []
    for sp in sps:
        cs = _acc_cand(c, sp)
        if len(cs) != len(set(cs)):
            bad.append((sp, cs[:7]))
    return not bad, "30 组首页均无重复" if not bad else "有重复: %r" % bad[:6]


# ===========================================================================
# 引擎/协议层快检（不依赖键盘，走管道只读 CAND）
# ===========================================================================
ENGINE_WORDS = [
    ("nihao", "你好"), ("zhongguo", "中国"), ("shijie", "世界"), ("jisuanji", "计算机"),
    ("shurufa", "输入法"), ("weixiao", "微笑"), ("zhege", "这个"), ("women", "我们"),
    ("yiqi", "一起"), ("ren", "人"), ("jiucuo", "纠错"), ("shijie", "世界"),
]


def run_engine_checks(srv):
    out = []
    for sp, want in ENGINE_WORDS:
        cs = srv.cand(sp)
        got = cs[0] if cs else None
        out.append({
            "name": "引擎首选 %s → %s" % (sp, want),
            "ok": got == want,
            "detail": "实际首位=%r 候选=%r" % (got, cs[:4]),
        })
    # 翻页重复项检查（候选跨页是否重复）
    first = srv.cand("shi")
    seen = {}
    dups = []
    page = first
    for i in range(1, 12):
        for x in page:
            if x in seen:
                dups.append((x, seen[x], i))
            else:
                seen[x] = i
        nxt = srv.flip(1)
        if not nxt:
            break
        page = nxt
    srv.hide()
    out.append({
        "name": "翻页候选无重复（shi 连续翻 12 页）",
        "ok": len(dups) == 0,
        "detail": "重复项=%r（词, 所在页, 再次出现页）" % dups[:6],
    })
    return out


# ===========================================================================
# 日志异常扫描
# ===========================================================================
SUSPECT = (b"FAIL", b"panic", b"panicked", b"server unreachable", b"engine=local fallback",
          b"ERR ", b"timeout", b"FAILED")


def log_marks():
    return {"probe": file_size(log_path("probe.log")), "server": file_size(log_path("server.log"))}


def log_delta(marks):
    res = {}
    for key, name in (("probe", "probe.log"), ("server", "server.log")):
        p = log_path(name)
        try:
            size = os.path.getsize(p)
            with open(p, "rb") as f:
                if size < marks[key]:
                    f.seek(0)
                    data = f.read()
                else:
                    f.seek(marks[key])
                    data = f.read()
        except OSError:
            data = b""
        hits = {}
        for line in data.splitlines():
            for s in SUSPECT:
                if s in line:
                    try:
                        t = line.decode("utf-8", "replace")
                    except Exception:
                        t = repr(line)
                    hits.setdefault(s.decode("ascii", "replace"), []).append(t)
                    break
        res[name] = {k: v for k, v in hits.items()}
    return res


# ===========================================================================
# 主流程
# ===========================================================================
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="", help="逗号分隔的分类")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--verbose", action="store_true")
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--out", default=OUT_DIR)
    args = ap.parse_args()

    if args.list:
        for i, cd in enumerate(CASES, 1):
            print("%2d [%s] %s" % (i, cd["cat"], cd["name"]))
        return 0

    only = [x.strip() for x in args.only.split(",") if x.strip()]
    todo = [cd for cd in CASES if not only or cd["cat"] in only]

    try:
        srv = Srv()
    except Exception as e:
        print("连不上 zime-server（先运行 python tools\\start_srv.py）：%s" % e)
        return 2

    os.makedirs(args.out, exist_ok=True)
    doc_path = os.path.join(args.out, "zime_daily_doc_%d.txt" % os.getpid())
    np = Notepad(doc_path)
    if not np.start():
        print("启动记事本失败")
        srv.close()
        return 2
    if not np.front():
        print("记事本无法置前")
        np.close()
        srv.close()
        return 2
    time.sleep(0.3)

    # 切输入法
    presses, cycle = ime_switch_to_zime()
    if presses is None or cycle is None:
        print("Win+Space 无法切到「Zime 输入法」或测不出循环长度（presses=%r cycle=%r）" % (presses, cycle))
        np.close()
        srv.close()
        return 2
    print("已切到 Zime 输入法（切换 %d 次，循环长度 %d）" % (presses, cycle))
    np.front()

    ctx = Ctx(srv, np, args.out)
    marks = log_marks()
    engine_before = srv.rq("HELLO 5")

    results = []
    t0 = time.time()
    try:
        for idx, cd in enumerate(todo, 1):
            ctx.reset()
            name = cd["name"]
            print("[%2d/%d] %s ..." % (idx, len(todo), name), end=" ", flush=True)
            t1 = time.time()
            try:
                ok, detail = cd["fn"](ctx)
            except Exception as e:
                ok, detail = False, "异常: %r" % (e,)
            dt = time.time() - t1
            try:
                ctx.np.front()
            except Exception:
                pass
            results.append({
                "cat": cd["cat"], "name": name, "ok": bool(ok), "detail": detail,
                "ms": int(dt * 1000),
            })
            print("%s (%.1fs)%s" % ("PASS" if ok else "FAIL", dt,
                                     "" if ok else "  " + str(detail)))
    finally:
        # 还原配置
        try:
            ctx.restore()
        except Exception as e:
            print("还原配置出错:", e)
        try:
            ctx.np.front()
        except Exception:
            pass
        # 引擎层快检
        eng = []
        try:
            srv.rq("HIDE")
            eng = run_engine_checks(srv)
        except Exception as e:
            eng = [{"name": "引擎快检", "ok": False, "detail": repr(e)}]
        # 日志增量
        delta = log_delta(marks)
        # 还原输入法
        try:
            back = (cycle - presses) % cycle
            for _ in range(back):
                win_space()
        except Exception:
            pass
        if not args.keep:
            try:
                np.close()
            except Exception:
                pass
            try:
                if os.path.exists(doc_path):
                    os.remove(doc_path)
            except OSError:
                pass
        srv.close()

    elapsed = time.time() - t0
    passed = sum(1 for r in results if r["ok"])
    failed = [r for r in results if not r["ok"]]
    eng_failed = [e for e in eng if not e["ok"]]

    print("\n================ 结果 ================")
    print("场景: %d/%d 通过，%d 失败，用时 %.1fs" % (passed, len(results), len(failed), elapsed))
    if failed:
        print("\n失败场景：")
        for r in failed:
            print("  [%s] %s\n      %s" % (r["cat"], r["name"], r["detail"]))
    print("\n引擎快检: %d/%d 通过" % (len(eng) - len(eng_failed), len(eng)))
    for e in eng_failed:
        print("  [engine] %s\n      %s" % (e["name"], e["detail"]))

    print("\n日志增量异常关键字：")
    for fn, hits in delta.items():
        if not hits:
            print("  %s: 无" % fn)
        else:
            for k, lines in hits.items():
                print("  %s: %r ×%d" % (fn, k, len(lines)))
                if args.verbose:
                    for ln in lines[:12]:
                        print("      " + ln[:200])

    report = {
        "time": time.strftime("%Y-%m-%d %H:%M:%S"),
        "elapsed_s": round(elapsed, 1),
        "total": len(results), "passed": passed, "failed": len(failed),
        "cases": results,
        "engine": eng,
        "log_delta": delta,
        "env": {"presses": presses, "cycle": cycle, "version": engine_before},
    }
    rp = os.path.join(args.out, "report.json")
    with open(rp, "w", encoding="utf-8") as f:
        json.dump(report, f, ensure_ascii=False, indent=2)
    print("\n报告: %s" % rp)
    return 0 if (not failed and not eng_failed) else 1


if __name__ == "__main__":
    sys.exit(main())
