"""UI 调试：直接通过命名管道让 zime-server 画一组候选，便于截图比对外观。

用法：
  python tools/ui_send.py [--hide] [拼写] [x] [y]
    python tools/ui_send.py chengdu 600 400   # 在 (600,400) 处弹出 chengdu 的候选
    python tools/ui_send.py --hide            # 收起候选窗
"""
import sys

PIPE = r"\\.\pipe\zime-server"


def hexs(s: str) -> str:
    return s.encode("utf-8").hex()


def connect():
    try:
        return open(PIPE, "r+b", buffering=0)
    except FileNotFoundError:
        print("管道不存在：zime-server 未运行")
        return None


def readline(f) -> str:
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


def main():
    args = [a for a in sys.argv[1:]]
    hide = "--hide" in args
    args = [a for a in args if not a.startswith("--")]
    spelling = args[0] if args else "chengdu"
    x = args[1] if len(args) > 1 else "600"
    y = args[2] if len(args) > 2 else "400"

    f = connect()
    if f is None:
        return
    f.write(b"HELLO 5\n")
    print("HELLO ->", readline(f))
    if hide:
        f.write(b"HIDE\n")
        print("HIDE ->", readline(f))
        f.close()
        return
    f.write(f"CAND {hexs(spelling)} {x} {y} 0\n".encode())
    resp = readline(f)
    print("CAND ->", resp[:200] + ("…" if len(resp) > 200 else ""))
    f.close()
    print("候选窗已弹出（用 zime-sim --shot 配合 SHOT_X/Y/W/H 截图），收尾记得带 --hide")


if __name__ == "__main__":
    main()
