# -*- coding: utf-8 -*-
"""语音第 1 步：TSF composition 通道探针驱动（第 14 稿第二十六章（六）实施顺序第 1 步）。

在五类宿主（记事本 / 浏览器 / 编辑器 / 办公文档 / 终端）里各跑一遍：
  begin（说一句）→ update（改一次，只重写差异段）→ update（再改一次）
  → commit（松手提交）→ Ctrl+Z（撤销一次）→ begin/update/cancel（取消）
核对项：
  1. 预编辑文本回读一致（readback / 文档全文）
  2. 稳定前缀锁死：改写只重写差异段（probe.log 的 prefix/shifted/tail）
  3. 光标位置与选区（提交与组合态均无残留选区、光标在串尾）
  4. 提交结果正确
  5. 撤销是否一次生效（Ctrl+Z 一次回到提交前文本）
用法：python tools/voice_step1.py [notepad|browser|editor|word|terminal|all]
结果：output/voice/step1-results.json（按宿主合并），并打印摘要。
"""
import ctypes
import json
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import voice_lib as V  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "output", "voice")
HOSTS = os.path.join(OUT, "hosts")
RESULT_PATH = os.path.join(OUT, "step1-results.json")

DRAFT0 = "今天天气"
DRAFT1 = "今天天汽"
DRAFT2 = "今天天气不错"
FINAL = "今天天气不错。"
CANCEL0 = "这句要取消"
CANCEL1 = "这句要取消啊"


def u16len(s):
    return len(s.encode("utf-16-le")) // 2


def kill_tree(pid):
    try:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(pid)], capture_output=True, timeout=10)
    except Exception:
        pass


# ---------------------------------------------------------------------------
# 各宿主启动与定位：返回 (hwnd, click_fx, click_fy, pid, cleanup)
# ---------------------------------------------------------------------------


def prepare_notepad():
    subprocess.run(["taskkill", "/F", "/IM", "notepad.exe"], capture_output=True)
    time.sleep(0.5)
    # WinUI 记事本会恢复上次的标签/未保存内容，导致自动化测试落在旧 tab 上：
    # 每次测试前把 TabState 挪开（原用户标签已备份为 TabState.bak_*），新建空目录
    import shutil

    local = os.environ["LOCALAPPDATA"]
    ts = os.path.join(
        local, "Packages", "Microsoft.WindowsNotepad_8wekyb3d8bbwe", "LocalState", "TabState"
    )
    old = ts + "_zime_old"
    if os.path.isdir(old):
        shutil.rmtree(old, ignore_errors=True)
    if os.path.isdir(ts):
        try:
            os.rename(ts, old)
        except OSError:
            pass
    os.makedirs(ts, exist_ok=True)
    path = os.path.join(HOSTS, "notepad.txt")
    with open(path, "w", encoding="utf-8"):
        pass
    exe = os.path.join(local, "Microsoft", "WindowsApps", "notepad.exe")
    p = subprocess.Popen([exe, path])
    hwnd = None
    for _ in range(100):
        time.sleep(0.25)
        hwnd = V.find_window(
            lambda h: V.class_of(h) == "Notepad" and "notepad.txt" in V.text_of(h)
        )
        if hwnd:
            break
    time.sleep(0.8)
    return hwnd, 0.5, 0.55, p.pid, None


HTML = """<!doctype html>
<html><head><meta charset="utf-8"><title>ZimeVoiceBrowser</title>
<style>
html,body{margin:0;height:100%;background:#fff}
textarea{position:absolute;inset:0;width:100%;height:100%;box-sizing:border-box;
  border:0;outline:0;padding:24px;font-size:26px;line-height:1.5;resize:none;font-family:"Microsoft YaHei",sans-serif}
</style></head><body><textarea id="t" autofocus></textarea></body></html>
"""


def close_existing_host(class_name, title_key):
    """关掉上一次测试遗留的宿主窗口，保证每次从干净文本开始。"""
    h = V.find_window(
        lambda x: V.class_of(x) == class_name and title_key in V.text_of(x)
    )
    if h:
        pid = V.pid_of(h)
        subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True)
        time.sleep(1.2)


def prepare_browser():
    close_existing_host("Chrome_WidgetWin_1", "ZimeVoiceBrowser")
    html = os.path.join(HOSTS, "browser.html")
    with open(html, "w", encoding="utf-8") as f:
        f.write(HTML)
    prof = os.path.join(HOSTS, "chrome-prof")
    chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
    url = "file:///" + html.replace("\\", "/")
    p = subprocess.Popen(
        [
            chrome,
            "--user-data-dir=" + prof,
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-session-crashed-bubble",
            "--disable-features=Translate",
            "--app=" + url,
            "--window-size=1000,680",
            "--window-position=140,90",
        ]
    )
    hwnd = None
    for _ in range(100):
        time.sleep(0.25)
        hwnd = V.find_window(
            lambda h: V.class_of(h) == "Chrome_WidgetWin_1"
            and "ZimeVoiceBrowser" in V.text_of(h)
        )
        if hwnd:
            break
    return hwnd, 0.5, 0.5, p.pid, lambda: kill_tree(p.pid)


def prepare_editor():
    close_existing_host("Chrome_WidgetWin_1", "editor.md")
    md = os.path.join(HOSTS, "editor.md")
    with open(md, "w", encoding="utf-8"):
        pass
    exe = r"C:\Program Files\Typora\Typora.exe"
    p = subprocess.Popen([exe, md])
    hwnd = None
    for _ in range(120):
        time.sleep(0.25)
        hwnd = V.find_window(
            lambda h: V.class_of(h) == "Chrome_WidgetWin_1"
            and ("editor.md" in V.text_of(h) or "Typora" in V.text_of(h))
        )
        if hwnd:
            break
    return hwnd, 0.5, 0.5, p.pid, lambda: kill_tree(p.pid)


def make_min_docx(path):
    """最小空白 .docx（只有 document.xml），用真实文档窗口承载 Word 的 TSF 上下文。"""
    import zipfile

    ct = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
        "</Types>"
    )
    rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
        "</Relationships>"
    )
    doc = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        "<w:body><w:p><w:r><w:t></w:t></w:r></w:p><w:sectPr/></w:body></w:document>"
    )
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", ct)
        z.writestr("_rels/.rels", rels)
        z.writestr("word/document.xml", doc)


def prepare_word():
    # 仅当当前没有可见 Word 文档窗口时才重启，避免误杀用户文档
    vis = V.find_window(lambda h: V.class_of(h) == "OpusApp")
    if not vis:
        subprocess.run(["taskkill", "/F", "/IM", "WINWORD.EXE"], capture_output=True)
        time.sleep(0.8)
    path = os.path.join(HOSTS, "voice.docx")
    try:
        os.remove(path)
    except OSError:
        pass
    make_min_docx(path)
    exe = r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE"
    p = subprocess.Popen([exe, path])
    hwnd = None
    for _ in range(160):
        time.sleep(0.25)
        # 启动时「登录以设置 Office」NetUI 弹窗会抢前台，ESC 即可关掉且保留 Word 窗口
        for d in V.enum_windows():
            if V.class_of(d) == "NUIDialog":
                V.focus_window(d)
                time.sleep(0.25)
                V.tap(0x1B)
                time.sleep(0.5)
        hwnd = V.find_window(
            lambda h: V.class_of(h) == "OpusApp" and "voice.docx" in V.text_of(h)
        )
        if hwnd:
            break
    time.sleep(1.2)
    return hwnd, 0.5, 0.45, p.pid, None


def prepare_terminal():
    exe = os.path.join(os.environ["LOCALAPPDATA"], "Microsoft", "WindowsApps", "wt.exe")
    p = subprocess.Popen([exe, "new-tab", "--title", "ZimeVoiceTerm"])
    hwnd = None
    for _ in range(100):
        time.sleep(0.25)
        hwnd = V.find_window(
            lambda h: V.class_of(h) == "CASCADIA_HOSTING_WINDOW_CLASS"
            and "ZimeVoiceTerm" in V.text_of(h)
        )
        if hwnd:
            break
    if not hwnd:
        hwnd = V.find_window(lambda h: V.class_of(h) == "CASCADIA_HOSTING_WINDOW_CLASS")
    return hwnd, 0.5, 0.6, p.pid, None


ADAPTERS = {
    "notepad": ("记事本", prepare_notepad),
    "browser": ("浏览器 Chrome", prepare_browser),
    "editor": ("编辑器 Typora", prepare_editor),
    "word": ("办公文档 Word", prepare_word),
    "terminal": ("终端 Windows Terminal", prepare_terminal),
}


# ---------------------------------------------------------------------------
# 日志解析
# ---------------------------------------------------------------------------


def parse_kv(line):
    """解析探针日志里的 key=value（字符串值带引号，允许含空格）。"""
    out = {}
    for m in re.finditer(r'(\w+)=(?:"((?:[^"\\]|\\.)*)"|\(([^)]*)\)|(-?[\d.]+(?:ms)?))', line):
        if m.group(2) is not None:
            out[m.group(1)] = V.unescape_debug(m.group(2))
        elif m.group(3) is not None:
            out[m.group(1)] = "(" + m.group(3) + ")"
        else:
            out[m.group(1)] = m.group(4)
    return out


def lines_with(log, *keys):
    res = []
    for ln in log.splitlines():
        if all(k in ln for k in keys):
            res.append(ln.strip())
    return res


def op_fails(log):
    """真正的操作失败行：排除多候选上下文试探时的 RequestEditSession FAIL / not usable，
    以及取候选上下文时 GetFocus 不可用的常规诊断（GetFocus FAIL 后会回退到缓存上下文）。"""
    return [
        ln.strip()
        for ln in log.splitlines()
        if "FAIL" in ln
        and "RequestEditSession FAIL" not in ln
        and "not usable" not in ln
        and "GetFocus FAIL" not in ln
    ]


class Recorder:
    def __init__(self, name):
        self.name = name
        self.checks = []
        self.metrics = {}
        self.notes = []
        self.raw_logs = []

    def check(self, label, ok, detail=""):
        self.checks.append({"label": label, "ok": bool(ok), "detail": str(detail)})
        print(("  [PASS] " if ok else "  [FAIL] ") + label + ((" :: " + str(detail)) if detail else ""))
        return bool(ok)

    def note(self, msg):
        self.notes.append(msg)

    @property
    def ok(self):
        return all(c["ok"] for c in self.checks) and len(self.checks) > 0


# ---------------------------------------------------------------------------
# 场景
# ---------------------------------------------------------------------------


def run_host(key, vo):
    title, prep = ADAPTERS[key]
    print("=" * 72)
    print("宿主：%s" % title)
    rec = Recorder(key)
    hwnd, fx, fy, pid, cleanup = prep()
    if not hwnd:
        rec.check("找到宿主窗口", False, "未找到")
        return rec
    try:
        ok_focus = False
        for _ in range(20):
            # Word 启动/激活时会弹「登录以设置 Office」NetUI 弹窗抢前台，先 ESC 关掉
            for d in V.enum_windows():
                if V.class_of(d) == "NUIDialog":
                    V.focus_window(d)
                    time.sleep(0.25)
                    V.tap(0x1B)
                    time.sleep(0.4)
            ok_focus = V.focus_window(hwnd)
            if ok_focus and V.u.GetForegroundWindow() == hwnd:
                break
            time.sleep(0.25)
        time.sleep(0.3)
        V.click_client_frac(hwnd, fx, fy)
        time.sleep(0.5)
        for d in V.enum_windows():
            if V.class_of(d) == "NUIDialog":
                V.focus_window(d)
                time.sleep(0.25)
                V.tap(0x1B)
                time.sleep(0.4)
                V.focus_window(hwnd)
                time.sleep(0.3)
        rec.check("宿主已在前台", V.u.GetForegroundWindow() == hwnd,
                  "hwnd=0x%X class=%s title=%r" % (hwnd, V.class_of(hwnd), V.text_of(hwnd)))

        # Word 启动后头几秒上下文会断/被拒（0x80040504/0x80040201/0x8000FFFF），
        # 而且只有文档区真正获得焦点、插入了光标之后上下文才可写（GetSelection 可用、caret 可读）。
        # 失败时重新聚焦并换着点点文档区再试。
        base = None
        word_clicks = [(fx, fy), (0.5, 0.5), (0.45, 0.4), (0.55, 0.55), (0.5, 0.45)]
        for attempt in range(24):
            resp, base, _ = vo.readall()
            good = base is not None and not base["text"].startswith("<")
            if good and key == "word":
                # Word 必须已有有效插入点：否则 begin 会退到文末兜底路径，range 起点错位
                good = base["caret"] >= 0 and base["sellen"] >= 0
            if good:
                break
            base = None
            if key == "word":
                cx, cy = word_clicks[min(attempt // 2, len(word_clicks) - 1)]
                V.focus_window(hwnd)
                time.sleep(0.25)
                V.click_client_frac(hwnd, cx, cy)
                time.sleep(0.6)
            time.sleep(0.4)
        if base is None:
            rec.check("读取宿主基线（readall）", False, "resp=%s" % resp)
            return rec
        base_text = base["text"]
        base_len = u16len(base_text)
        rec.note("基线：len=%d caret=%d sellen=%d text=%r" % (base["len"], base["caret"], base["sellen"], base_text))
        rec.check("读取宿主基线（readall）", True, "len=%d caret=%d text=%r" % (base["len"], base["caret"], base_text))

        def expect_readall(label, comp_text, caret_extra=0):
            _, info, _ = vo.readall()
            if info is None:
                rec.check(label, False, "readall 失败")
                return None
            want = base_text + comp_text
            # Word 的 GetSelection 在非活动选区下拿不到偏移（caret/sellen=-1）：记降级，只校验文本
            known = info["caret"] >= 0 and info["sellen"] >= 0
            rec.metrics.setdefault("caret_readable", known)
            caret_ok = (not known) or info["caret"] == base_len + u16len(comp_text) + caret_extra
            sellen_ok = (not known) or info["sellen"] == 0
            ok = info["text"] == want and sellen_ok and caret_ok
            rec.check(label, ok, "text=%r caret=%d(期望%d) sellen=%d" % (info["text"], info["caret"], base_len + u16len(comp_text) + caret_extra, info["sellen"]))
            return info

        # ---- 说一句：begin
        resp, log = vo.op("begin", DRAFT0)
        rec.raw_logs.append(log)
        ls = lines_with(log, "voice begin")
        kv = parse_kv(ls[-1]) if ls else {}
        rec.check("begin 成功", resp.startswith("OK") and kv.get("readback") == DRAFT0,
                  "resp=%s readback=%r rlen=%s" % (resp, kv.get("readback"), kv.get("rlen")))
        if "dt" in kv:
            rec.metrics["begin_dt_ms"] = kv["dt"]
        if "caret" in kv:
            rec.note("begin 光标 %s" % kv["caret"])
        expect_readall("begin 后全文/光标正常", DRAFT0)

        # ---- 改一次：update（只重写差异段）
        resp, log = vo.op("update", DRAFT1)
        rec.raw_logs.append(log)
        ls = lines_with(log, "voice draft")
        kv = parse_kv(ls[-1]) if ls else {}
        p1 = 3  # "今天天" 共同前缀
        tail_ok = kv.get("tail") == DRAFT1[p1:]
        rec.check("update1 成功且只重写差异段", resp.startswith("OK") and kv.get("prefix") == str(p1) and kv.get("shifted") == str(p1) and tail_ok and kv.get("readback") == DRAFT1,
                  "prefix=%s tail=%r shifted=%s readback=%r" % (kv.get("prefix"), kv.get("tail"), kv.get("shifted"), kv.get("readback")))
        rec.metrics["update1_dt_ms"] = kv.get("dt")
        expect_readall("update1 后全文/光标正常", DRAFT1)

        # ---- 再改一次：update（前缀仍锁死前 3 字，尾部拉长）
        resp, log = vo.op("update", DRAFT2)
        rec.raw_logs.append(log)
        ls = lines_with(log, "voice draft")
        kv = parse_kv(ls[-1]) if ls else {}
        p2 = 3
        tail_ok = kv.get("tail") == DRAFT2[p2:]
        rec.check("update2 成功且只重写差异段", resp.startswith("OK") and kv.get("prefix") == str(p2) and kv.get("shifted") == str(p2) and tail_ok and kv.get("readback") == DRAFT2,
                  "prefix=%s tail=%r shifted=%s readback=%r" % (kv.get("prefix"), kv.get("tail"), kv.get("shifted"), kv.get("readback")))
        rec.metrics["update2_dt_ms"] = kv.get("dt")
        expect_readall("update2 后全文/光标正常", DRAFT2)

        # ---- 松手提交：commit
        resp, log = vo.op("commit", FINAL)
        rec.raw_logs.append(log)
        rec.check("commit 成功", resp.startswith("OK") and bool(lines_with(log, "Commit ok") or lines_with(log, "VoiceCommitEnd inserted")) and not op_fails(log),
                  "resp=%s okline=%s fails=%s" % (resp, bool(lines_with(log, "Commit ok") or lines_with(log, "VoiceCommitEnd inserted")), op_fails(log)[:2]))
        info = expect_readall("commit 后全文/光标/选区正常", FINAL)
        if info:
            rec.check("commit 后无残留选区", info["sellen"] in (0, -1), "sellen=%d" % info["sellen"])

        # ---- Ctrl+Z：撤销一次
        # 机器上有别的应用会偶发抢前台，发快捷键前再确认一次宿主在前台
        for _ in range(6):
            if V.u.GetForegroundWindow() == hwnd:
                break
            V.focus_window(hwnd)
            time.sleep(0.2)
        if V.u.GetForegroundWindow() != hwnd:
            rec.note("Ctrl+Z 前宿主未在前台（fg=%r）" % V.text_of(V.u.GetForegroundWindow()))
        V.chord([V.VK_CONTROL], V.VK_Z)
        time.sleep(0.6)
        _, info, _ = vo.readall()
        if info is None:
            rec.check("Ctrl+Z 撤销一次生效", False, "readall 失败")
        else:
            undone1 = info["text"] == base_text
            rec.check("Ctrl+Z 撤销一次生效", undone1,
                      "text=%r caret=%d sellen=%d" % (info["text"][-40:], info["caret"], info["sellen"]))
            if not undone1:
                # 记录需要撤销几次（是否把组合拆成多步）
                steps = 1
                while steps < 4 and info["text"] != base_text:
                    V.chord([V.VK_CONTROL], V.VK_Z)
                    time.sleep(0.5)
                    _, info, _ = vo.readall()
                    steps += 1
                rec.note("撤销需要 %d 次才回到基线（text=%r）" % (steps, info["text"][-40:]))

        # ---- 取消：begin → update → cancel，不应留下任何文本
        _, cur_info, _ = vo.readall()
        before_cancel = cur_info["text"] if cur_info else ""
        resp, log = vo.op("begin", CANCEL0)
        rec.raw_logs.append(log)
        ok_begin = resp.startswith("OK")
        resp2, log2 = vo.op("update", CANCEL1)
        rec.raw_logs.append(log2)
        resp3, log3 = vo.op("cancel")
        rec.raw_logs.append(log3)
        time.sleep(0.3)
        _, info, _ = vo.readall()
        ok_cancel = (
            ok_begin
            and resp2.startswith("OK")
            and resp3.startswith("OK")
            and info is not None
            and info["text"] == before_cancel
            and not op_fails(log3)
        )
        rec.check("begin→update→cancel 不残留文本", ok_cancel,
                  "resp=%s/%s/%s text=%r（取消前=%r）" % (resp, resp2, resp3, info["text"][-40:] if info else None, before_cancel[-40:]))
    finally:
        if cleanup:
            try:
                cleanup()
            except Exception:
                pass
    return rec


def main():
    os.makedirs(HOSTS, exist_ok=True)
    which = sys.argv[1] if len(sys.argv) > 1 else "all"
    keys = list(ADAPTERS.keys()) if which == "all" else [which]
    ser = V.Ser()
    vo = V.Voice(ser)
    results = {}
    if os.path.exists(RESULT_PATH):
        try:
            with open(RESULT_PATH, "r", encoding="utf-8") as f:
                results = json.load(f)
        except Exception:
            results = {}
    for key in keys:
        if key not in ADAPTERS:
            print("未知宿主：", key)
            continue
        rec = run_host(key, vo)
        prev = results.get(key, {})
        results[key] = {
            "title": ADAPTERS[key][0],
            "ok": rec.ok,
            "checks": rec.checks,
            "metrics": rec.metrics,
            "notes": rec.notes,
        }
        # 结论（pass / degraded）由人/结论文档维护，重跑时保留
        if "verdict" in prev:
            results[key]["verdict"] = prev["verdict"]
        with open(RESULT_PATH, "w", encoding="utf-8") as f:
            json.dump(results, f, ensure_ascii=False, indent=2)
        print("→ %s: %s" % (ADAPTERS[key][0], "PASS" if rec.ok else "FAIL"))
        for n in rec.notes:
            print("   note:", n)
    print("=" * 72)
    for k, v in results.items():
        print("%-10s %-24s %s" % (k, v["title"], "PASS" if v["ok"] else "FAIL"))


if __name__ == "__main__":
    main()
