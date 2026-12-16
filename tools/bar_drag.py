# 模拟拖动状态栏：在窗口内按下 -> 移动光标若干步 -> 松手；打印前后位置与配置。
import ctypes, sys, time, subprocess, re
from ctypes import wintypes
u = ctypes.windll.user32
u.FindWindowW.restype = wintypes.HWND
u.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
h = u.FindWindowW("ZimeStatusBar", None)
if not h:
    print("no bar"); sys.exit(1)
rc = wintypes.RECT()
u.GetWindowRect(h, ctypes.byref(rc))
print("before", rc.left, rc.top, rc.right, rc.bottom, "topmost=", bool(u.GetWindowLongW(h, -20) & 0x8))
dx = int(sys.argv[1]) if len(sys.argv) > 1 else -300
dy = int(sys.argv[2]) if len(sys.argv) > 2 else -200
sx, sy = rc.left + 60, rc.top + 18
u.PostMessageW(h, 0x0201, 1, (sy << 16) | sx)   # WM_LBUTTONDOWN
time.sleep(0.1)
steps = 10
for i in range(1, steps + 1):
    u.SetCursorPos(sx + dx * i // steps, sy + dy * i // steps)
    time.sleep(0.03)
    u.PostMessageW(h, 0x0200, 1, 0)             # WM_MOUSEMOVE
    time.sleep(0.03)
u.SetCursorPos(sx + dx, sy + dy)
u.PostMessageW(h, 0x0202, 0, ((sy + dy) << 16) | (sx + dx))  # WM_LBUTTONUP
time.sleep(0.5)
u.GetWindowRect(h, ctypes.byref(rc))
print("after ", rc.left, rc.top, rc.right, rc.bottom)
