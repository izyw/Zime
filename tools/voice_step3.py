# -*- coding: utf-8 -*-
"""语音第 3 步：松手整句精修 + 语言层（大小写/中英空格/用户同音替换表）端到端实测。

用法：python tools/voice_step3.py
前置：
- 服务端已按 ZIME_VOICE_LOOPBACK=1、ZIME_VOICE_OFFLINE_MODEL_DIR 与 ZIME_VOICE_LEXICON 启动
  （target/start_voice_server.py 已带上这些变量；示例词典 output/voice/lexicon-demo.tsv）。
- 使用记事本宿主。
输出：output/voice/step3-results.json
"""
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import voice_lib as V  # noqa: E402
import voice_step1 as S1  # noqa: E402
import voice_step2 as S2  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "output", "voice")
RESULT_PATH = os.path.join(OUT, "step3-results.json")

# (wav, 期望展示文本, 说明)：涵盖 中英空格消除、品牌大小写规范化、用户同音替换表
CASES = [
    ("v094.wav", "我把文件上传到GitHub上了", "中英空格 + GitHub 大小写"),
    ("v081.wav", "这个PPT我明天上午再改一版", "缩写大写 + 空格消除"),
    ("v089.wav", "这份report的数据有点问题", "普通英文词小写"),
    ("v068.wav", "陈静在浙江大学读研究生", "用户词典：沉浸在→陈静在"),
]


def main():
    rec = S1.Recorder("step3-refine")
    ser = V.Ser()
    vo = V.Voice(ser)
    title, prep = S1.ADAPTERS["notepad"]
    print("=" * 72)
    print("宿主：%s（语音第 3 步：整句精修 + 语言层）" % title)
    hwnd, fx, fy, pid, cleanup = prep()
    if not hwnd:
        rec.check("找到宿主窗口", False, "未找到")
        return
    try:
        time.sleep(1.2)
        for _ in range(30):
            if V.focus_window(hwnd) and V.u.GetForegroundWindow() == hwnd:
                break
            time.sleep(0.3)
        time.sleep(0.3)
        V.click_client_frac(hwnd, fx, fy)
        time.sleep(0.6)
        S2.settle_focus(hwnd, V.pid_of(hwnd), 4.0)
        V.click_client_frac(hwnd, fx, fy)
        time.sleep(0.5)
        pos = S2.server_log_size()
        for i, (wav, want, note) in enumerate(CASES, 1):
            r = S2.run_session(ser, vo, rec, "case%d" % i, [wav], final_wait=0.9)
            if r is None:
                continue
            final_text, info, max_draft, updates = r
            doc = info["text"] if info else None
            rec.check("[%s] 精修定稿 == 期望（%s）" % (wav, note), final_text == want,
                      "final=%r want=%r" % (final_text, want))
            rec.check("[%s] 宿主文档 == 精修定稿" % wav, doc == final_text,
                      "doc=%r final=%r" % (doc, final_text))
            rec.check("[%s] 流式草稿出现过" % wav, len(max_draft) > 0, "max_draft=%r" % max_draft)
            # 清空文档，准备下一条
            V.chord([V.VK_CONTROL], V.VK_Z)
            time.sleep(0.35)
            _, info2, _ = vo.readall()
            rec.check("[%s] Ctrl+Z 一次撤销回到空文档" % wav, info2 is not None and info2["text"] == "",
                      repr(info2["text"] if info2 else None))
        log, _ = S2.server_log_tail(pos)
        rec.raw_logs.append(log)
        rec.check("日志出现 VOICE offline loaded", "VOICE offline loaded" in log, "")
        rec.check("日志出现 VOICE refine ms=", "VOICE refine ms=" in log, "")
        for ln in log.splitlines():
            if "VOICE refine ms=" in ln:
                rec.note("  " + ln.strip())
    finally:
        if cleanup:
            try:
                cleanup()
            except Exception:
                pass
        try:
            if V.u.IsWindow(hwnd):
                import subprocess
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(V.pid_of(hwnd))], capture_output=True)
            elif pid:
                import subprocess
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(pid)], capture_output=True)
        except Exception:
            pass
        res = {"ok": rec.ok, "checks": rec.checks, "metrics": rec.metrics, "notes": rec.notes}
        json.dump(res, open(RESULT_PATH, "w", encoding="utf-8"), ensure_ascii=False, indent=2)
        print("  => step3 %s (%d/%d)" % ("PASS" if rec.ok else "FAIL",
                                         sum(1 for c in rec.checks if c["ok"]), len(rec.checks)))


if __name__ == "__main__":
    main()
