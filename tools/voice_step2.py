# -*- coding: utf-8 -*-
"""语音第 2 步：服务端接入端到端实测（WASAPI 回环 + 流式识别 + composition 草稿 + 松手提交）。

用法：python tools/voice_step2.py [notepad|browser|editor|all]
前置：服务端已按 ZIME_VOICE_LOOPBACK=1 启动（target/start_voice_server.py）。
输出：output/voice/step2-results.json
"""
import ctypes
import json
import os
import subprocess
import sys
import time
import winsound

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import voice_lib as V  # noqa: E402
import voice_step1 as S1  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "output", "voice")
WAVS = os.path.join(OUT, "testset", "wavs")
RESULT_PATH = os.path.join(OUT, "step2-results.json")


V.u.PostMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_ssize_t]
V.u.PostMessageW.restype = ctypes.c_int
WM_CLOSE = 0x0010


def dismiss_popups(target, pid):
    """关掉同进程里抢前台的提示弹窗（Typora 启动几秒后会弹更新提示，会把焦点抢走）。"""
    closed = 0
    for h in V.enum_windows():
        if h == target:
            continue
        try:
            if V.pid_of(h) != pid:
                continue
            c = V.class_of(h)
            if c == "Chrome_WidgetWin_1" or c == "#32770":
                V.u.PostMessageW(h, WM_CLOSE, 0, 0)
                closed += 1
        except Exception:
            pass
    return closed


def settle_focus(hwnd, pid, seconds=5.0):
    """开始会话前稳住前台：弹窗一出现就关掉并重新聚焦宿主。"""
    t_end = time.time() + seconds
    while time.time() < t_end:
        if dismiss_popups(hwnd, pid):
            time.sleep(0.4)
        if V.u.GetForegroundWindow() != hwnd:
            V.focus_window(hwnd)
            time.sleep(0.25)
        time.sleep(0.35)
    return V.u.GetForegroundWindow() == hwnd


def server_log_tail(pos):
    p = os.path.join(os.environ["LOCALAPPDATA"], "Zime", "logs", "server.log")
    try:
        with open(p, "rb") as f:
            f.seek(0, 2)
            end = f.tell()
            if end < pos:
                pos = 0
            f.seek(pos)
            return f.read().decode("utf-8", "replace"), end
    except OSError:
        return "", pos


def server_log_size():
    p = os.path.join(os.environ["LOCALAPPDATA"], "Zime", "logs", "server.log")
    try:
        return os.path.getsize(p)
    except OSError:
        return 0


def run_session(ser, vo, rec, tag, wavs, final_wait=1.0, cancel=False):
    """开一次语音会话：VOICESTART → 播放 TTS 句子 → VOICESTOP → readall 校验。"""
    resp = ser.rq("VOICESTART")
    rec.check("[%s] VOICESTART ok" % tag, resp == "OK voice start", resp)
    if not resp.startswith("OK"):
        return None
    t_start = time.time()
    max_draft = ""
    draft_samples = []
    final_shown = None
    for wav in wavs:
        winsound.PlaySound(os.path.join(WAVS, wav), winsound.SND_FILENAME)
    t_audio_done = time.time()
    # 播放期间采样草稿（composition）文本，确认流式边出字边上屏
    while time.time() - t_audio_done < final_wait:
        st = ser.rq("VSTATE")
        m = dict(kv.split("=", 1) for kv in st.split()[2:] if "=" in kv)
        txt = bytes.fromhex(m.get("text", "")).decode("utf-8", "ignore")
        if txt:
            draft_samples.append(txt)
            if len(txt) > len(max_draft):
                max_draft = txt
        time.sleep(0.05)
    t_stop0 = time.time()
    resp = ser.rq("VOICESTOP cancel" if cancel else "VOICESTOP")
    t_stop = time.time() - t_stop0
    rec.check("[%s] VOICESTOP ok" % tag, resp == "OK voice stop", resp)
    st = ser.rq("VSTATE")
    m = dict(kv.split("=", 1) for kv in st.split()[2:] if "=" in kv)
    final_text = bytes.fromhex(m.get("final", "")).decode("utf-8", "ignore")
    updates = int(m.get("updates", "0"))
    time.sleep(0.25)
    _, info, _ = vo.readall()
    rec.metrics[tag] = {
        "updates": updates,
        "final_text": final_text,
        "draft_max": max_draft,
        "draft_samples": len(draft_samples),
        "stop_ms": round(t_stop * 1000, 1),
        "audio_to_stop_ms": round((t_stop0 - t_start) * 1000, 1),
        "doc_text": info["text"] if info else None,
    }
    rec.note("[%s] updates=%d final=%r max_draft=%r stop_ms=%.1f" % (tag, updates, final_text, max_draft, t_stop * 1000))
    return final_text, info, max_draft, updates


def run_host(key, ser, vo):
    title, prep = S1.ADAPTERS[key]
    print("=" * 72)
    print("宿主：%s" % title)
    rec = S1.Recorder("step2-" + key)
    hwnd, fx, fy, pid, cleanup = prep()
    if not hwnd:
        rec.check("找到宿主窗口", False, "未找到")
        return rec
    try:
        # 宿主刚起来时窗口标题/内容还在加载（Typora 先显示 splash 再切到编辑器），先等稳定再聚焦
        time.sleep(1.2)
        for _ in range(30):
            if V.focus_window(hwnd) and V.u.GetForegroundWindow() == hwnd:
                break
            time.sleep(0.3)
        time.sleep(0.3)
        V.click_client_frac(hwnd, fx, fy)
        time.sleep(0.6)
        settle_focus(hwnd, V.pid_of(hwnd), 5.0)
        V.click_client_frac(hwnd, fx, fy)
        time.sleep(0.5)
        for _ in range(10):
            resp, base, _ = vo.readall()
            if base is not None and not base["text"].startswith("<") and base["text"] == "":
                break
            time.sleep(0.4)
        if base is None:
            rec.check("readall 基线", False, resp)
            return rec
        rec.check("基线为空文档", base["text"] == "", repr(base["text"]))
        rec.check("宿主在前台", V.u.GetForegroundWindow() == hwnd,
                  "hwnd=0x%X class=%s" % (hwnd, V.class_of(hwnd)))

        # ---- 会话 1：说一句（v001），松手提交
        pos = server_log_size()
        r = run_session(ser, vo, rec, "session1", ["v001.wav"], final_wait=0.9)
        if r is None:
            return rec
        final_text, info, max_draft, updates = r
        rec.check("流式草稿出现过（边识别边上屏）", len(max_draft) > 0, "max_draft=%r samples=%d" % (max_draft, updates))
        rec.check("松手提交文本 == 宿主文档", info["text"] == final_text,
                  "doc=%r final=%r" % (info["text"], final_text))
        want = "今天天气不错我们出去走走吧"
        rec.check("最终文本与参考一致（int8 模型）", final_text == want, final_text)
        rec.check("提交后无组合残留（文档全文即提交文本）", info["text"] == want, info["text"])

        # ---- 撤销：Ctrl+Z 回到空文档
        V.chord([V.VK_CONTROL], V.VK_Z)
        time.sleep(0.4)
        _, info2, _ = vo.readall()
        rec.check("Ctrl+Z 一次撤销回到空文档", info2 is not None and info2["text"] == "",
                  repr(info2["text"] if info2 else None))

        # ---- 会话 2：取消（Esc 路径由服务端 reason=1 表示，这里走 VOICESTOP cancel）
        r2 = run_session(ser, vo, rec, "session2-cancel", ["v002.wav"], final_wait=0.9, cancel=True)
        if r2 is not None:
            _, info3, _ = vo.readall()
            rec.check("取消后文档无残留", info3 is not None and info3["text"] == "",
                      repr(info3["text"] if info3 else None))

        # ---- 服务端日志取证
        log, _ = server_log_tail(pos)
        rec.raw_logs.append(log)
        rec.check("日志出现 VOICE start ok", "VOICE start ok" in log, "")
        rec.check("日志出现 VOICE update", "VOICE update n=" in log, "")
        rec.check("日志出现 VOICE commit res=Ok", "VOICE commit res=Ok" in log, "")
        rec.check("日志出现 VOICE cancel", "VOICE cancel" in log, "")
        lines = [ln.strip() for ln in log.splitlines() if "VOICE commit res=" in ln]
        rec.note("commit 行：" + (lines[0] if lines else "<无>"))
        for ln in log.splitlines():
            if "VOICE update n=" in ln:
                rec.note("  " + ln.strip())
    finally:
        if cleanup:
            try:
                cleanup()
            except Exception:
                pass
        try:
            if V.u.IsWindow(hwnd):
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(V.pid_of(hwnd))], capture_output=True)
            elif pid:
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(pid)], capture_output=True)
        except Exception:
            pass
    return rec


def main():
    which = sys.argv[1] if len(sys.argv) > 1 else "all"
    keys = ["notepad", "browser", "editor"] if which == "all" else [which]
    ser = V.Ser()
    vo = V.Voice(ser)
    results = {}
    if os.path.exists(RESULT_PATH):
        try:
            results = json.load(open(RESULT_PATH, encoding="utf-8"))
        except Exception:
            results = {}
    for k in keys:
        rec = run_host(k, ser, vo)
        results[k] = {
            "ok": rec.ok,
            "checks": rec.checks,
            "metrics": rec.metrics,
            "notes": rec.notes,
        }
        json.dump(results, open(RESULT_PATH, "w", encoding="utf-8"), ensure_ascii=False, indent=2)
        print("  => %s %s (%d/%d)" % (k, "PASS" if rec.ok else "FAIL",
                                      sum(1 for c in rec.checks if c["ok"]), len(rec.checks)))


if __name__ == "__main__":
    main()
