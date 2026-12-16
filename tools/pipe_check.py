"""管道冒烟：向正在运行的 zime-server 发 HELLO / CAND / CONF / FLIP / HIDE，打印响应。
用法：python tools/pipe_check.py [--shutdown]
默认不改服务状态；带 --shutdown 才在末尾发 SHUTDOWN（服务直接退出，下一次按键会自动拉起）。
"""
import sys

PIPE = r"\\.\pipe\zime-server"


def hexs(s: str) -> str:
    return s.encode("utf-8").hex()


def main():
    do_shutdown = "--shutdown" in sys.argv[1:]
    try:
        f = open(PIPE, "r+b", buffering=0)
    except FileNotFoundError:
        print("管道不存在：zime-server 未运行（随便打一个字即可拉起服务）")
        return
    send = lambda s: f.write((s + "\n").encode("utf-8"))

    def readline() -> str:
        buf = b""
        while not buf.endswith(b"\n"):
            try:
                ch = f.read(1)
            except OSError:
                break
            if not ch:
                break
            buf += ch
        return buf.decode("utf-8", "replace").strip()

    send("HELLO 5")
    print("HELLO ->", readline())
    for cmd in [
        "PING",
        "CONF",
        "CAND " + hexs("nihao") + " 300 300 0",
        "FLIP 1",
        "HIDE",
        "COMMIT " + hexs("nihao") + " 0",
        "CONF",
    ]:
        send(cmd)
        resp = readline()
        print(cmd, "->", resp[:120] + ("…" if len(resp) > 120 else ""))
    if do_shutdown:
        send("SHUTDOWN")
        print("SHUTDOWN ->", readline())
    f.close()


if __name__ == "__main__":
    main()
