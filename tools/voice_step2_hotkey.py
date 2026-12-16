# -*- coding: utf-8 -*-
"""语音第 2 步：真实热键「按住说话 → 松开提交 / Esc 取消」端到端测试。

前置：服务端以 ZIME_VOICE_LOOPBACK=1 启动、热键 voice 键位默认 ctrl+alt+v。
用法：python tools/voice_step2_hotkey.py
输出：追加写入 output/voice/step2-results.json 的 hotkey 段。
"""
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
VK_CONTROL, VK_MENU, VK_V = 0x11, 0x12, 0x56


def vstate(ser):
    st = ser.rq("VSTATE")
    m = dict(kv.split("=", 1) for kv in st.split()[2:] if "=" in kv)
    return int(m.get("running", "0")), int(m.get("updates", "0")), \
        bytes.fromhex(m.get("text", "")).decode("utf-8", "ignore"), \
        bytes.fromhex(m.get("final", "")).decode("utf-8", "ignore")


def wait_running(ser, want, timeout=10.0):
    t0 = time.time()
    while time.time() - t0 < timeout:
        r, _, _, _ = vstate(ser)
        if r == want:
            return True, time.time() - t0
        time.sleep(0.05)
    return False, time.time() - t0


def main():
    rec = S1.Recorder("hotkey")
    ser = V.Ser()
    vo = V.Voice(ser)
    rec.check("打开 hot_voice", ser.rq("SET hot_voice 1") == "OK hot_voice 1", "")
    hwnd, fx, fy, pid, cleanup = S1.prepare_notepad()
    try:
        time.sleep(1.2)
        for _ in range(30):
            if V.focus_window(hwnd) and V.u.GetForegroundWindow() == hwnd:
                break
            time.sleep(0.3)
        V.click_client_frac(hwnd, fx, fy)
        time.sleep(0.6)
        resp, base, _ = vo.readall()
        rec.check("基线为空文档", base is not None and base["text"] == "", repr(base))
        rec.check("宿主在前台", V.u.GetForegroundWindow() == hwnd, "")

        # ---- 1) 按住说话 → 松开提交
        V.key_vk(VK_CONTROL, False)
        V.key_vk(VK_MENU, False)
        V.key_vk(VK_V, False)
        t0 = time.time()
        ok, dt = wait_running(ser, 1, timeout=12.0)
        rec.check("按住 Ctrl+Alt+V 进入录音（含首次模型加载）", ok, "%.2fs" % (time.time() - t0))
        rec.note("热键按下到 running=1：%.0fms" % (dt * 1000))
        # 等采集真正开始后再放音（首帧）
        time.sleep(0.45)
        winsound.PlaySound(os.path.join(WAVS, "v001.wav"), winsound.SND_FILENAME)
        time.sleep(0.5)
        _, upd, draft, _ = vstate(ser)
        rec.check("说话期间草稿已在滚动更新", upd >= 3, "updates=%d draft=%r" % (upd, draft))
        V.key_vk(VK_V, True)
        V.key_vk(VK_MENU, True)
        V.key_vk(VK_CONTROL, True)
        ok2, dt2 = wait_running(ser, 0, timeout=4.0)
        rec.check("松开主键后会话结束提交", ok2 and dt2 < 1.0, "%.0fms" % (dt2 * 1000))
        time.sleep(0.3)
        _, _, _, fin = vstate(ser)
        rec.check("定稿文本正确", fin == "今天天气不错我们出去走走吧", fin)
        _, info, _ = vo.readall()
        rec.check("文档文本 == 定稿", info is not None and info["text"] == fin,
                  repr(info["text"] if info else None))

        # ---- 2) 按住说话 → 按 Esc 取消
        V.key_vk(VK_CONTROL, False)
        V.key_vk(VK_MENU, False)
        V.key_vk(VK_V, False)
        ok3, _ = wait_running(ser, 1, timeout=4.0)
        rec.check("再次按住进入录音", ok3, "")
        time.sleep(0.45)
        winsound.PlaySound(os.path.join(WAVS, "v002.wav"), winsound.SND_FILENAME)
        V.tap(0x1B)  # Esc
        V.key_vk(VK_V, True)
        V.key_vk(VK_MENU, True)
        V.key_vk(VK_CONTROL, True)
        ok4, dt4 = wait_running(ser, 0, timeout=4.0)
        rec.check("Esc 取消后会话结束", ok4, "%.0fms" % (dt4 * 1000))
        time.sleep(0.3)
        _, info2, _ = vo.readall()
        rec.check("取消后文档保持上一段文本不变", info2 is not None and info2["text"] == fin,
                  repr(info2["text"] if info2 else None))

        # ---- 3) 服务端日志
        lp = os.path.join(os.environ["LOCALAPPDATA"], "Zime", "logs", "server.log")
        tail = open(lp, "rb").read().decode("utf-8", "replace")[-6000:]
        rec.check("日志：热键开始", "HOTKEY voice begin vk=0x56" in tail, "")
        rec.check("日志：松开提交", "HOTKEY voice stop by release" in tail, "")
        rec.check("日志：Esc 取消", "HOTKEY voice cancel by esc" in tail, "")
    finally:
        ser.rq("SET hot_voice 0")
        if cleanup:
            try:
                cleanup()
            except Exception:
                pass
        try:
            if V.u.IsWindow(hwnd):
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(V.pid_of(hwnd))], capture_output=True)
        except Exception:
            pass
    results = {}
    if os.path.exists(RESULT_PATH):
        try:
            results = json.load(open(RESULT_PATH, encoding="utf-8"))
        except Exception:
            results = {}
    results["hotkey"] = {"ok": rec.ok, "checks": rec.checks, "metrics": rec.metrics, "notes": rec.notes}
    json.dump(results, open(RESULT_PATH, "w", encoding="utf-8"), ensure_ascii=False, indent=2)
    print("  => hotkey %s (%d/%d)" % ("PASS" if rec.ok else "FAIL",
                                      sum(1 for c in rec.checks if c["ok"]), len(rec.checks)))


if __name__ == "__main__":
    main()
