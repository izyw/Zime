# -*- coding: utf-8 -*-
"""语音第 1 步（TSF composition 通道探针）驱动库。

提供：
- 管道客户端（对 zime-server 发 HELLO / VOICE / readall）
- probe.log 追加读取（解析探针日志里的 voice/readall/失败行）
- 窗口聚焦、鼠标点击、按键注入、剪贴板读取等取证小工具
"""
import ctypes
import ctypes.wintypes as wt
import os
import re
import time

PIPE = r"\\.\pipe\zime-server"
LOG_PATH = os.path.join(os.environ.get("LOCALAPPDATA", "."), "Zime", "logs", "probe.log")

u = ctypes.windll.user32
k = ctypes.windll.kernel32

u.GetForegroundWindow.restype = wt.HWND
u.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
u.GetWindowThreadProcessId.restype = wt.DWORD
u.AttachThreadInput.argtypes = [wt.DWORD, wt.DWORD, wt.BOOL]
u.ShowWindow.argtypes = [wt.HWND, ctypes.c_int]
u.SetForegroundWindow.argtypes = [wt.HWND]
u.BringWindowToTop.argtypes = [wt.HWND]
u.IsWindowVisible.argtypes = [wt.HWND]
u.IsWindow.argtypes = [wt.HWND]
u.SetCursorPos.argtypes = [ctypes.c_int, ctypes.c_int]
u.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
u.GetClientRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
u.ClientToScreen.argtypes = [wt.HWND, ctypes.POINTER(wt.POINT)]
u.ScreenToClient.argtypes = [wt.HWND, ctypes.POINTER(wt.POINT)]
u.mouse_event.argtypes = [wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, ctypes.c_size_t]
u.keybd_event.argtypes = [wt.BYTE, wt.BYTE, wt.DWORD, ctypes.c_size_t]
u.MapVirtualKeyW.argtypes = [wt.UINT, wt.UINT]
u.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
u.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
u.GetWindowTextLengthW.argtypes = [wt.HWND]
u.IsWindowEnabled.argtypes = [wt.HWND]
u.OpenClipboard.argtypes = [wt.HWND]
u.GetClipboardData.restype = wt.HANDLE
u.CloseClipboard.restype = wt.BOOL
k.GlobalLock.argtypes = [wt.HANDLE]
k.GlobalLock.restype = ctypes.c_void_p
k.GlobalUnlock.argtypes = [wt.HANDLE]
k.GlobalAlloc.argtypes = [wt.UINT, ctypes.c_size_t]
k.GlobalAlloc.restype = wt.HANDLE
k.GetCurrentThreadId.restype = wt.DWORD

CF_UNICODETEXT = 13
GMEM_MOVEABLE = 0x0002

EnumProc = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)


def log_read():
    try:
        with open(LOG_PATH, "r", encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return ""


def log_size():
    try:
        return os.path.getsize(LOG_PATH)
    except OSError:
        return 0


def log_since(pos):
    """读 pos 之后追加的日志（文件被探针清空过则从头读）。"""
    try:
        with open(LOG_PATH, "rb") as f:
            f.seek(0, 2)
            end = f.tell()
            if end < pos:
                pos = 0
            f.seek(pos)
            return f.read().decode("utf-8", "replace")
    except OSError:
        return ""


class Ser:
    def __init__(self):
        self.f = None
        self.buf = b""
        self.connect()

    def connect(self):
        for _ in range(50):
            try:
                self.f = open(PIPE, "r+b", buffering=0)
                self.buf = b""
                r = self.rq("HELLO 5")
                if r and r.startswith("OK 5"):
                    return
            except OSError:
                time.sleep(0.1)
        raise RuntimeError("cannot connect zime-server pipe")

    def rq(self, line):
        try:
            self.f.write((line + "\n").encode("utf-8"))
            while b"\n" not in self.buf:
                chunk = self.f.read(4096)
                if not chunk:
                    raise OSError("pipe closed")
                self.buf += chunk
            pos = self.buf.index(b"\n")
            out = self.buf[: pos + 1].decode("utf-8", "replace")
            self.buf = self.buf[pos + 1 :]
            return out.strip()
        except OSError:
            self.connect()
            return self.rq(line)


def hex_utf8(s):
    return s.encode("utf-8").hex()


def unescape_debug(s):
    return s.replace('\\"', '"').replace("\\n", "\n").replace("\\t", "\t").replace("\\\\", "\\")


class Voice:
    """对服务发语音组合命令，并从 probe.log 取证。"""

    def __init__(self, ser):
        self.ser = ser
        self.seq = 0

    def raw(self, op, text=None):
        line = "VOICE " + op
        if text is not None:
            line += " " + hex_utf8(text)
        self.seq += 1
        return self.ser.rq(line)

    def op(self, op, text=None):
        pos = log_size()
        resp = self.raw(op, text)
        appended = log_since(pos)
        return resp, appended

    def readall(self):
        resp, appended = self.op("readall")
        m = None
        for line in appended.splitlines():
            mm = re.search(
                r"readall len=(\d+) caret=(-?\d+) sellen=(-?\d+) text=\"(.*)\"$", line
            )
            if mm:
                m = mm
        if not m:
            return resp, None, appended
        info = {
            "len": int(m.group(1)),
            "caret": int(m.group(2)),
            "sellen": int(m.group(3)),
            "text": unescape_debug(m.group(4)),
        }
        return resp, info, appended


# ---- 窗口与输入小工具 ----


def text_of(h):
    n = u.GetWindowTextLengthW(h)
    buf = ctypes.create_unicode_buffer(n + 2)
    u.GetWindowTextW(h, buf, n + 2)
    return buf.value


def class_of(h):
    buf = ctypes.create_unicode_buffer(256)
    u.GetClassNameW(h, buf, 256)
    return buf.value


def enum_windows():
    out = []

    def cb(h, lp):
        if u.IsWindowVisible(h):
            out.append(h)
        return True

    u.EnumWindows(EnumProc(cb), 0)
    return out


def find_window(pred):
    for h in enum_windows():
        try:
            if pred(h):
                return h
        except Exception:
            pass
    return None


def pid_of(h):
    pid = wt.DWORD(0)
    u.GetWindowThreadProcessId(h, ctypes.byref(pid))
    return pid.value


def focus_window(h):
    """把窗口拉到前台并获得键盘焦点（AttachThreadInput 绕开前台锁）。"""
    for _ in range(3):
        fg = u.GetForegroundWindow()
        if fg == h:
            break
        cur_tid = k.GetCurrentThreadId()
        fg_tid = u.GetWindowThreadProcessId(fg, None) if fg else 0
        tgt_tid = u.GetWindowThreadProcessId(h, None)
        u.ShowWindow(h, 9)  # SW_RESTORE
        if fg_tid:
            u.AttachThreadInput(cur_tid, fg_tid, True)
        u.AttachThreadInput(cur_tid, tgt_tid, True)
        u.BringWindowToTop(h)
        u.SetForegroundWindow(h)
        u.AttachThreadInput(cur_tid, tgt_tid, False)
        if fg_tid:
            u.AttachThreadInput(cur_tid, fg_tid, False)
        time.sleep(0.25)
    return u.GetForegroundWindow() == h


def click_at_screen(x, y):
    u.SetCursorPos(int(x), int(y))
    time.sleep(0.05)
    u.mouse_event(0x0002, 0, 0, 0, 0)  # LEFTDOWN
    time.sleep(0.05)
    u.mouse_event(0x0004, 0, 0, 0, 0)  # LEFTUP
    time.sleep(0.3)


def click_client_frac(h, fx, fy):
    rc = wt.RECT()
    u.GetClientRect(h, ctypes.byref(rc))
    pt = wt.POINT(int(rc.right * fx), int(rc.bottom * fy))
    u.ClientToScreen(h, ctypes.byref(pt))
    click_at_screen(pt.x, pt.y)


def key_vk(vk, up=False):
    scan = u.MapVirtualKeyW(vk, 0)
    u.keybd_event(vk, scan, 2 if up else 0, 0)


def tap(vk, hold=0.03):
    key_vk(vk, False)
    time.sleep(hold)
    key_vk(vk, True)
    time.sleep(0.05)


def chord(mods, vk, gap=0.06):
    for m in mods:
        key_vk(m, False)
        time.sleep(gap)
    key_vk(vk, False)
    time.sleep(0.08)
    key_vk(vk, True)
    for m in reversed(mods):
        time.sleep(gap)
        key_vk(m, True)
    time.sleep(0.15)


VK_CONTROL = 0x11
VK_SHIFT = 0x10
VK_MENU = 0x12
VK_ESCAPE = 0x1B
VK_RETURN = 0x0D
VK_A = 0x41
VK_C = 0x43
VK_V = 0x56
VK_Z = 0x5A
VK_N = 0x4E


def clip_get():
    for _ in range(20):
        if u.OpenClipboard(None):
            try:
                h = u.GetClipboardData(CF_UNICODETEXT)
                if not h:
                    return ""
                p = k.GlobalLock(h)
                if not p:
                    return ""
                try:
                    return ctypes.wstring_at(p)
                finally:
                    k.GlobalUnlock(h)
            finally:
                u.CloseClipboard()
        time.sleep(0.05)
    return ""


def clip_set(s):
    data = (s + "\0").encode("utf-16-le")
    u.SetClipboardData.argtypes = [ctypes.c_uint, ctypes.c_void_p]
    u.SetClipboardData.restype = ctypes.c_void_p
    k.GlobalAlloc.argtypes = [ctypes.c_uint, ctypes.c_size_t]
    k.GlobalAlloc.restype = ctypes.c_void_p
    k.GlobalLock.argtypes = [ctypes.c_void_p]
    k.GlobalLock.restype = ctypes.c_void_p
    k.GlobalUnlock.argtypes = [ctypes.c_void_p]
    for _ in range(20):
        if u.OpenClipboard(None):
            try:
                u.EmptyClipboard()
                h = k.GlobalAlloc(GMEM_MOVEABLE, len(data))
                p = k.GlobalLock(h)
                ctypes.memmove(p, data, len(data))
                k.GlobalUnlock(h)
                u.SetClipboardData(CF_UNICODETEXT, h)
                return True
            finally:
                u.CloseClipboard()
        time.sleep(0.05)
    return False


class _RECT(ctypes.Structure):
    _fields_ = [("left", ctypes.c_long), ("top", ctypes.c_long),
                ("right", ctypes.c_long), ("bottom", ctypes.c_long)]


def close_office_dialogs():
    """关掉 Word 的「登录以设置 Office」等 NetUI 弹窗（无子控件可点，点右上角 X）。"""
    u.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(_RECT)]
    closed = 0
    for h in enum_windows():
        if class_of(h) != "NUIDialog":
            continue
        title = text_of(h)
        if "Office" not in title and "登录" not in title:
            continue
        r = _RECT()
        u.GetWindowRect(h, ctypes.byref(r))
        focus_window(h)
        time.sleep(0.25)
        click_at_screen(r.right - 16, r.top + 22)
        time.sleep(0.6)
        if not u.IsWindow(h):
            closed += 1
    return closed
