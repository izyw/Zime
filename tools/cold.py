# -*- coding: utf-8 -*-
"""测服务冷启动：spawn → 命名管道可连接耗时，并打印服务日志启动段。"""
import subprocess
import time

PIPE = r"\\.\pipe\zime-server"
EXE = r"C:\Program Files\Zime\zime-server.exe"

for trial in range(3):
    t0 = time.perf_counter()
    p = subprocess.Popen([EXE], cwd=r"C:\Program Files\Zime",
                         creationflags=0x8 | 0x200,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ok = False
    while time.perf_counter() - t0 < 10:
        try:
            f = open(PIPE, "r+b", buffering=0)
            f.close()
            ok = True
            break
        except OSError:
            time.sleep(0.002)
    dt = (time.perf_counter() - t0) * 1000
    print("trial %d: connect ok=%s in %.1f ms (pid %d)" % (trial + 1, ok, dt, p.pid))
    # 优雅关闭：发 SHUTDOWN 或杀掉
    time.sleep(0.3)
    subprocess.run(["taskkill", "/PID", str(p.pid), "/F"], capture_output=True)
    time.sleep(0.6)
