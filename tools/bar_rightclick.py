# -*- coding: utf-8 -*-
"""给状态栏发一次右键（模拟鼠标右键），用于验证右键菜单。

用法：python tools/bar_rightclick.py [x y]
x,y 是状态栏客户区坐标（默认点在白条中部，避开按钮）。
"""
import ctypes
import sys
import time

u32 = ctypes.windll.user32
WM_RBUTTONUP = 0x0205

hwnd = u32.FindWindowW("ZimeStatusBar", None)
if not hwnd:
    print("未找到 ZimeStatusBar 窗口")
    sys.exit(1)

x = int(sys.argv[1]) if len(sys.argv) > 1 else 80
y = int(sys.argv[2]) if len(sys.argv) > 2 else 18
lparam = (y << 16) | (x & 0xFFFF)
u32.PostMessageW(hwnd, WM_RBUTTONUP, 0, lparam)
time.sleep(0.8)
print("已发送右键 (x=%d y=%d)" % (x, y))

# 弹菜单是模态的，稍等再截图由外部完成；这里只保证消息已投递
time.sleep(0.4)
