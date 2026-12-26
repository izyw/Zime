# -*- coding: utf-8 -*-
"""在隔离数据目录里跑 daily_use_test.py（不污染真实用户数据）。

用法：
  python tools\\run_daily_isolated.py                # 隔离目录跑全量日常测试，结束后恢复普通服务
  python tools\\run_daily_isolated.py --only basic   # 透传参数给 daily_use_test.py
  python tools\\run_daily_isolated.py --fresh        # 跑前清空隔离目录（重部署 Rime 用户目录）
  python tools\\run_daily_isolated.py --no-restore   # 结束后不重启普通服务

隔离目录默认 `E:\\test\\scratch\\zime_test_data`（E 盘不存在回退 %TEMP%\\zime_test_data）；
服务进程以 `ZIME_DATA_DIR=<隔离目录>` 启动，config.ini / logs / userfreq / learned /
rime\\user / rime\\sync 全部落在隔离目录，测试结束后真实用户目录保持不变。
probe.log 由宿主进程里的探针写，仍在真实 %LOCALAPPDATA%\\Zime\\logs。

安全保证（第 15 项）：
  - 停机前记录普通服务是否运行；原本未运行则测试结束后不凭空拉起。
  - 用 finally + atexit + SIGINT/SIGTERM 保证中断、异常时都会恢复普通服务。
  - 停机期间写状态文件（放在隔离目录的上级，不受 --fresh 清理影响）；
    若进程被强杀留下状态且普通服务未运行，下次运行会自动恢复并提示。
"""
import argparse
import atexit
import io
import json
import os
import shutil
import signal
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
PIPE = r"\\.\pipe\zime-server"
SERVER_EXE = r"C:\Program Files\Zime\zime-server.exe"
if not os.path.exists(SERVER_EXE):
    SERVER_EXE = os.path.join(ROOT, "target", "release", "zime-server.exe")
DEFAULT_DATA = r"E:\test\scratch\zime_test_data" if os.path.isdir("E:\\test") else os.path.join(
    os.environ.get("TEMP", "."), "zime_test_data")

# 状态文件放在隔离目录的上级：--fresh 清空隔离目录时不会把它一起删掉
STATE_FILE = os.path.join(os.path.dirname(os.path.abspath(DEFAULT_DATA)),
                          "zime_isolated_service_state.json")


def pipe_rq(line, timeout=6.0):
    """向正在运行的服务发一条管道命令；连不上返回 None。"""
    try:
        f = io.open(PIPE, "r+b", buffering=0)
    except OSError:
        return None
    try:
        f.write((line + "\n").encode("utf-8"))
        buf = b""
        t0 = time.time()
        while not buf.endswith(b"\n") and time.time() - t0 < timeout:
            c = f.read(1)
            if not c:
                break
            buf += c
        return buf.decode("utf-8", "replace").strip()
    except OSError:
        return None
    finally:
        try:
            f.close()
        except OSError:
            pass


def server_alive():
    return pipe_rq("HELLO 5") is not None


def stop_server(wait=8.0):
    if not server_alive():
        return True
    pipe_rq("SHUTDOWN")
    t0 = time.time()
    while time.time() - t0 < wait:
        if not server_alive():
            return True
        time.sleep(0.2)
    return not server_alive()


def start_server(env_extra, wait=30.0):
    env = os.environ.copy()
    env.update(env_extra)
    # 探测/设置等其它进程不继承环境变量；服务端自己按 ZIME_DATA_DIR 落盘
    p = subprocess.Popen([SERVER_EXE], cwd=os.path.dirname(SERVER_EXE), env=env,
                         creationflags=0x8 | 0x200,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    t0 = time.time()
    while time.time() - t0 < wait:
        r = pipe_rq("HELLO 5", timeout=2.0)
        if r and r.startswith("OK 5 "):
            return p
        time.sleep(0.3)
    raise RuntimeError("隔离服务 30s 内未就绪（%s）" % SERVER_EXE)


def save_state(state):
    try:
        os.makedirs(os.path.dirname(STATE_FILE), exist_ok=True)
        with open(STATE_FILE, "w", encoding="utf-8") as f:
            json.dump(state, f, ensure_ascii=False)
    except OSError:
        pass


def load_state():
    try:
        with open(STATE_FILE, "r", encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def clear_state():
    try:
        os.remove(STATE_FILE)
    except OSError:
        pass


def restore_normal_server(wait=15.0):
    """幂等恢复普通服务；启动失败会重试一次，返回是否确认可用。"""
    if server_alive():
        return True
    for attempt in range(2):
        try:
            subprocess.Popen([SERVER_EXE], cwd=os.path.dirname(SERVER_EXE),
                             creationflags=0x8 | 0x200,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except OSError as e:
            print("恢复普通服务失败：%s" % e)
            return False
        t0 = time.time()
        while time.time() - t0 < wait:
            if server_alive():
                print("普通服务已恢复")
                return True
            time.sleep(0.3)
        print("普通服务第 %d 次启动未在 %.0fs 内就绪" % (attempt + 1, wait))
    print("恢复普通服务失败！请手动运行：%s" % SERVER_EXE)
    return False


def recover_leftover_state():
    """上次运行被强杀时自愈：若状态显示曾替换普通服务且当前未运行，则恢复。"""
    st = load_state()
    if not st or st.get("no_restore"):
        return
    if st.get("was_alive") and not server_alive():
        print("检测到上次隔离测试异常中断留下的停机状态，正在自动恢复普通服务…")
        if restore_normal_server():
            clear_state()
    else:
        clear_state()


def main():
    global STATE_FILE
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default=DEFAULT_DATA)
    ap.add_argument("--fresh", action="store_true")
    ap.add_argument("--no-restore", action="store_true")
    ap.add_argument("rest", nargs=argparse.REMAINDER)
    args = ap.parse_args()
    extra = [a for a in args.rest if a != "--"]

    data_dir = os.path.abspath(args.data)
    # 状态文件跟随 --data 所在目录，避免与隔离数据目录混在一起
    STATE_FILE = os.path.join(os.path.dirname(data_dir), "zime_isolated_service_state.json")
    recover_leftover_state()

    if args.fresh and os.path.isdir(data_dir):
        # 仅允许清 E:\test 下的隔离目录，防止误删
        if not data_dir.lower().startswith("e:\\test\\") and not data_dir.startswith(
                os.environ.get("TEMP", "\0")):
            print("拒绝清理不在测试目录下的路径：%s" % data_dir)
            return 2
        shutil.rmtree(data_dir, ignore_errors=True)
    os.makedirs(os.path.join(data_dir, "logs"), exist_ok=True)

    was_alive = server_alive()
    hello = pipe_rq("HELLO 5") if was_alive else None
    if not stop_server():
        print("无法停止当前 zime-server（请先手动关闭）")
        return 2

    state = {"was_alive": was_alive, "hello": hello, "no_restore": args.no_restore,
             "ts": time.time()}
    save_state(state)

    # 中断（Ctrl+C / SIGTERM）时转为 SystemExit，确保 finally 执行恢复
    def _on_signal(signum, _frame):
        raise SystemExit(128 + signum)

    def _atexit_restore():
        # 兜底：若状态文件仍在且普通服务应恢复，再尝试一次（幂等）
        if state["was_alive"] and not args.no_restore and os.path.isfile(STATE_FILE):
            if restore_normal_server():
                clear_state()

    atexit.register(_atexit_restore)
    old_int = signal.signal(signal.SIGINT, _on_signal)
    old_term = signal.signal(signal.SIGTERM, _on_signal)
    srv = None
    rc = 1
    try:
        srv = start_server({"ZIME_DATA_DIR": data_dir})
        print("隔离服务已启动 pid=%d 数据目录=%s" % (srv.pid, data_dir))
        env = os.environ.copy()
        env["ZIME_DATA_DIR"] = data_dir
        rc = subprocess.call([sys.executable, os.path.join(HERE, "daily_use_test.py")] + extra,
                             cwd=ROOT, env=env)
    except Exception as e:
        print("隔离测试启动失败：%s" % e)
        rc = 2
    finally:
        signal.signal(signal.SIGINT, old_int)
        signal.signal(signal.SIGTERM, old_term)
        # 停掉隔离服务，再按需要恢复普通服务
        pipe_rq("SHUTDOWN")
        for _ in range(40):
            if not server_alive():
                break
            time.sleep(0.2)
        if srv is not None:
            try:
                srv.wait(timeout=5)
            except Exception:
                pass
        restored = True
        if not args.no_restore and was_alive:
            restored = restore_normal_server()
        if restored:
            clear_state()
        else:
            print("保留停机状态文件供下次自愈：%s" % STATE_FILE)
    return rc


if __name__ == "__main__":
    sys.exit(main())
