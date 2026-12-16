# -*- coding: utf-8 -*-
"""通过命名管道发一组命令（脚本文件形式，避免 bash 吞反斜杠）。"""
import io
import sys
import time

PIPE = r"\\.\pipe\zime-server"

f = io.open(PIPE, "r+b", buffering=0)


def rq(line):
    f.write((line + "\n").encode())
    r = f.readline().decode("utf-8", "replace").strip()
    print("%-14s -> %s" % (line, r))
    return r


rq("HELLO 5")
for cmd in sys.argv[1:]:
    t = time.time()
    rq(cmd)
    dt = time.time() - t
    if dt > 0.3:
        print("           (耗时 %.2fs)" % dt)
