#!/usr/bin/env python3
"""生成《Zime 输入法：架构设计与实现方案（第 8 稿）》：在第 7 稿基础上新增第二十一章「性能实测与优化」。

做法（沿用第 7 稿的克隆式生成，保证样式/版式与全文一致）：
  1. 打开第 7 稿，克隆既有 Heading 1 / Heading 2 / 正文 / 表题 / 目录条目的段落与表格；
  2. 在正文末尾追加第二十一章（含 5 张表）；
  3. 在目录末尾插入本章与 6 个小节的条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 另存为桌面第 8 稿。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
SRC = DESKTOP / "Zime输入法：架构设计与实现方案（第7稿）.docx"
DST = DESKTOP / "Zime输入法：架构设计与实现方案（第8稿）.docx"

doc = docx.Document(str(SRC))
body = doc.element.body
paras = doc.paragraphs


def find_para(prefix, style=None):
    for p in paras:
        if style is not None:
            if p.style is None or p.style.name != style:
                continue
        if p.text.startswith(prefix):
            return p
    raise SystemExit(f"找不到段落：{prefix}")


H1 = find_para("二十、安装包与分发", "Heading 1")
H2 = find_para("（一）产物与结构", "Heading 2")
BODY = paras[271]
CAPTION = paras[272]
toc1 = paras[83] if paras[83].text.startswith("二十") else None
for p in paras:
    if p.style is not None and p.style.name == "toc 1" and p.text.startswith("二十、"):
        toc1 = p
        break
toc2 = None
for p in paras:
    if p.style is not None and p.style.name == "toc 2" and p.text.startswith("（七）往下走"):
        toc2 = p
        break
assert toc1 is not None and toc2 is not None

# ---------- 段落工具 ----------

def new_para(tmpl, text):
    el = copy.deepcopy(tmpl._p)
    p = docx.text.paragraph.Paragraph(el, tmpl._parent)
    runs = p.runs
    if runs:
        runs[0].text = text
        for r in runs[1:]:
            r._r.getparent().remove(r._r)
    else:
        p.add_run(text)
    return el


def new_toc(tmpl, title, page="1"):
    el = copy.deepcopy(tmpl._p)
    p = docx.text.paragraph.Paragraph(el, tmpl._parent)
    # 目录条目的结构：run[3]=标题文字，run[9]=页码（域结果），其余是域分隔符
    changed = False
    for r in p.runs:
        if r.text and not r.text.startswith("\t") and r.text.strip() and r.text != "1":
            r.text = title
            changed = True
            break
    if not changed:
        raise SystemExit(f"目录条目结构异常：{tmpl.text!r}")
    return el


# ---------- 表格工具 ----------

T2 = doc.tables[35]   # 2 列
T3 = doc.tables[1]    # 3 列
T4 = doc.tables[8]    # 4 列


def new_table(tmpl, rows):
    """rows: [[c1, c2, ...], ...]；第一行按表头样式，其余按数据行样式。"""
    el = copy.deepcopy(tmpl._tbl)
    t = Table(el, doc._body)
    assert len(t.rows) >= 2
    hdr = copy.deepcopy(t.rows[0]._tr)
    data_tmpl = copy.deepcopy(t.rows[1]._tr)
    for r in list(t.rows):
        t._tbl.remove(r._tr)
    for i in range(len(rows)):
        t._tbl.append(copy.deepcopy(hdr if i == 0 else data_tmpl))
    t2 = Table(t._tbl, doc._body)
    for i, cells in enumerate(rows):
        row = t2.rows[i]
        if len(cells) != len(row.cells):
            raise SystemExit(f"列数不匹配：{cells}")
        for cell, text in zip(row.cells, cells):
            ps = cell.paragraphs
            for extra in ps[1:]:
                extra._p.getparent().remove(extra._p)
            p = cell.paragraphs[0]
            if p.runs:
                p.runs[0].text = text
                for r in p.runs[1:]:
                    r._r.getparent().remove(r._r)
            else:
                p.add_run(text)
    return el



# ---------- 内容 ----------

def anchor_of(p):
    return p._p


last = anchor_of(paras[-1])


def emit(el):
    global last
    last.addnext(el)
    last = el


def h1(text):
    emit(new_para(H1, text))


def h2(text):
    emit(new_para(H2, text))


def para(text):
    emit(new_para(BODY, text))


def caption(text):
    emit(new_para(CAPTION, text))


def table(tmpl, rows):
    emit(new_table(tmpl, rows))


h1("二十一、性能实测与优化（V1.0 收尾）")
para(
    "本章记录 V1.0 打包前最后一轮“用实测数据驱动优化”的过程：先把“打字快不快”拆成可测的指标，再逐层定位到服务进程、"
    "librime 引擎、TSF 探针与候选窗，最后用同一套脚本复测，确认既没换来功能退步、也没引入泄漏。"
)

h2("（一）测试工具与三条命令")
para(
    "性能不能只凭手感。除了既有的 `zime-sim --e2e` 功能验收，本轮补了两个基准：协议级 `zime-bench`（直接对管道施压，"
    "排除宿主与输入法框架的干扰）和实机端到端 `zime-sim --bench`（SendInput 注入 + 临时记事本 + QPC 高频钟 + 候选窗可见性轮询 + "
    "探针/服务日志毫秒戳），后者正是用户会遇到的真实路径。"
)
caption("表 21-1 性能工具箱")
table(T3, [
    ["工具", "测什么", "怎么用"],
    ["zime-bench", "协议级延迟分布、候选完整性与分页边界、Emoji 往返、四套方案、203 条词库命中率、1500 轮压力、句柄/GDI/内存泄漏、多客户端并发",
     "`zime-bench --restart \"C:\\Program Files\\Zime\\zime-server.exe\" --md output\\perf\\x.md`"],
    ["zime-sim --bench", "首字母→候选窗可见、后续字母→列表更新、空格→上屏/收起、0/5/10/20ms 连打、24 句长文、9 拼写逐页完整性、20 条词库、每 1000 键 CPU",
     "`ZIME_BENCH_REPS=3 zime-sim --bench --md output\\perf\\y.md`"],
    ["zime-sim --e2e", "13 条功能回归（预编辑、候选窗、上屏、收起、翻页数字选词、Esc、退格、鼠标点选、日志链路）", "`zime-sim --e2e`"],
    ["ZIME_PROFILE=1", "按键内部的微秒级分段：SetText / 显示属性 / 光标 / 候选往返、Commit 各阶段、RequestEditSession 返回时刻、显示属性回调时刻",
     "设环境变量后跑 `--bench`，日志里出现 `prof update/commit/key/re_ret/cb`"],
    ["tools\\optimize_rime.py", "把四套方案的 `engine` 段精简为必要组件（幂等，可对安装版/开发版数据各跑一次）", "`python tools\\optimize_rime.py [rime 目录]`"],
])
para(
    "所有报告落在 `zime\\output\\perf\\`：01/02 是优化前基线，03/04 第一轮（代码路径），05/06 第二轮（精简引擎），"
    "08/10 第三轮（窗口与光标），07/09 是剖析轮。报告里有分布（min/P50/P90/P95/P99/max/mean）、失败记录与资源增量。"
)

h2("（二）基线：慢在哪")
para(
    "优化前的实机 P50 是「首字母→候选窗 5.24ms、后续字母→列表更新 12.48ms、空格→上屏 14.24ms、冷启动首键 142ms」，"
    "协议级 `CAND+COMMIT` 两次往返 5.57ms。这些数字还不能直接说明问题在哪，于是用三轮二分定位："
)
caption("表 21-2 三次定位与结论")
table(T2, [
    ["现象", "根因（实测）"],
    ["协议级 `CAND+COMMIT` 配对恒为 5ms 以上，但单独 `COMMIT` 只有 0.38ms",
     "`rime.clear()` 清空组合后，下一次 CAND 要重新查词，耗时随拼写长度线性增长（a 1.55ms、abcd 5.63ms、jintian 5.96ms）；同拼写增量查词仅 0.07–0.09ms"],
    ["服务端 CPU 高、每键都要等引擎",
     "rime-ice 四套方案的 `engine` 挂了 12 个 Lua 组件，每次按键逐个走 Lua 虚拟机。ctypes 直调 `rime.dll` 实测 `ProcessKey+GetContext` P50 0.818ms，去掉 Lua 后 0.12–0.18ms"],
    ["探针内部耗时与“手感”不符",
     "`ZIME_PROFILE=1` 显示 `do_edit` 只有 1.2ms（SetText 0.26 / 属性 0.01 / 光标 0.43 / 候选往返 0.39），其后约 3ms 花在 TSF/宿主内部；相邻 OnKeyDown 间隔 P50 8ms"],
])

h2("（三）三项优化")
para(
    "第一项是代码路径。服务端把“一个连接一个线程”改成 32 个线程各自持一条管道实例循环复用（255 实例上限内），"
    "日志改持久句柄 + 256KB 轮转；探针改持久连接（不再每键建连）、候选列表本地缓存（空格上屏不再多一次 COMMIT 往返）、"
    "Commit 先收候选窗、显示属性 atom 与分类管理器缓存；候选窗缓存字体、布局、几何，位置与尺寸未变就不再 SetWindowPos、不重建圆角区域。"
)
para(
    "第二项是引擎。`tools\\optimize_rime.py` 只重写四套方案的 `engine` 段（源码与 `build/` 两份都改，源码 mtime 早于 build，"
    "避免运行期误判需要重新部署），保留“常用字置顶 + Emoji + 简繁 + 去重”四个滤镜与“标点 / 脚本翻译 / 日期 / 自定义短语 / 英文 / 中英混输”六个翻译器，"
    "其余逐键走 Lua 的组件全部移除。69 条样本拼写对比，候选与上游几乎完全一致（差异只有时间戳与 `xuexiao` 的「学习啊」位次）。"
)
caption("表 21-3 引擎组件的取舍")
table(T3, [
    ["组件", "处置", "影响"],
    ["`script_translator`（60MB 词库）、`custom_phrase`、`melt_eng`、`cn_en`", "保留", "候选覆盖范围与词库命中率不变"],
    ["`pin_cand_filter`、`emoji`、`traditionalize`、`uniquifier`", "保留", "常用字置顶、Emoji 开关、简繁转换、候选去重照旧"],
    ["`date_translator`", "保留", "`rq`/`sj` 等日期时间触发词仍可用（约 +0.007ms/键）"],
    ["拆字反查（`u`/`U` 前缀）、以词定字、错音提示、自动大写、英文降权、长词优先", "移除", "这些是少数场景的辅助功能；长词优先对少数整句排序有细微影响"],
    ["`lunar`、`uuid`、`unicode`、`number`、`calc`、`force_gc` 等 Lua 组件", "移除", "特殊前缀输入不可用；换来单键翻译快 4.5–7 倍"],
])
para(
    "第三项是窗口与光标。候选窗原来每帧 `WM_PAINT` 都要创建/销毁背景画刷、高亮画刷、高亮画笔、边框画笔（5 个 GDI 对象），"
    "序号宽度也每帧重算；现在全部缓存成进程内对象。探针原来“把光标移到串尾”和“取候选窗坐标”各做一次 `range.Clone + Collapse`，"
    "合计约 0.8ms；现在只克隆折叠一次，先量位置再拿去 `SetSelection`。"
)

h2("（四）实测对比")
para(
    "同一台机器、同一个记事本宿主、同一份配置（`schema=rime_ice emoji=0`），`ZIME_BENCH_REPS=3`，每轮都跑完整七节。"
    "中列是精简引擎后的数据，末列是窗口与光标优化后的最终值。"
)
caption("表 21-4 三轮优化前后对比（实机端到端，P50）")
table(T4, [
    ["指标", "优化前", "精简引擎后", "最终"],
    ["冷启动首键→候选窗可见", "142.3 ms", "99.1 ms", "96.0 ms"],
    ["首字母→候选窗可见", "5.237 ms", "2.411 ms", "2.204 ms"],
    ["后续字母→候选列表更新", "12.484 ms", "8.600 ms", "8.367 ms"],
    ["空格→记事本上屏", "14.243 ms", "11.061 ms", "10.902 ms"],
    ["24 句长文墙钟 / 速度", "2.78 s / 1616 字每分", "2.36 s / 1908 字每分", "1.84 s / 2442 字每分"],
    ["协议级 CAND+COMMIT 配对", "5.571 ms", "0.757 ms", "0.923 ms"],
    ["协议级 1500 轮压力", "9.88 s", "1.78 s", "1.85 s"],
    ["服务每 1000 键 CPU", "约 4620 ms", "3269 ms", "3040 ms"],
])
para(
    "第一轮（代码路径）的贡献是首字母 5.24→3.33ms、空格上屏 14.24→11.47ms、每 1000 键服务 CPU 4620→4010ms；"
    "第二轮（引擎）把 `CAND+COMMIT` 从 3.99ms 压到 0.76ms、压力循环 6.86→1.78s、CPU 再降到 3269ms；"
    "第三轮把首字母、长文与 CPU 又推进一小步，并消掉了上一轮长文段偶发的 676ms 离群值（本轮 max 169ms）。"
)

h2("（五）按键内部账单与剩余空间")
para(
    "剖析把一次字母键拆成：OnKeyDown → `do_edit` 总计 1.33ms（`SetText` 0.29、显示属性 0.01、光标定位+取候选窗坐标 0.52、"
    "候选往返 0.46）→ 显示属性回调 0.2ms 内跟进 → `RequestEditSession` 返回到按键约 4.5ms。也就是说，约 3ms 落在 TSF 与宿主内部的"
    "同步编辑会话调度里，不在本 DLL 内；这是 `TF_ES_SYNC` 读写会话的固有成本，改用异步会牺牲候选与预编辑的时序正确性，不划算。"
)
para(
    "空格上屏的内部账单是 1.38ms（收窗 0.06、SetText 0.51、清属性 0、结束组合 0、光标 0.81），`resolve` 命中候选缓存仅 0.01ms；"
    "端到端 10.9ms 的其余部分在注入、TSF 与记事本回写。剩余可压的空间主要两点：一是服务内核态 CPU（候选窗 GDI 绘制与日志写入，"
    "每 1000 键约 3.0s，其中内核态约 3.5s 里的 GDI 部分由 win32k 计入）；二是更激进的日志裁剪（探针每键约 5–8 行）。两者都不影响“按键到候选”的时延。"
)

h2("（六）功能取舍与回归")
para(
    "性能不能拿正确性换。每轮改动后都跑同一套回归：13 条功能用例、协议基准的全部断言、9 个拼写的逐页完整性（页数与条数与优化前一致："
    "ni 10 页 87 条、shi 13 页 114 条、de 57 页 510 条……）、20 条常用语料的词库强度（首候选 17/20、前 9 20/20）、四套方案各 29 条用例全中。"
)
caption("表 21-5 收尾回归结果")
table(T2, [
    ["检查项", "结果"],
    ["`zime-sim --e2e` 功能验收", "13/13 通过（安装版覆盖升级后复验）"],
    ["协议级基准全部断言", "PASS：并发、边界、Emoji 往返、四方案切换、203 条词库、1500 轮压力零失败、句柄/GDI 无泄漏"],
    ["实机基准七节", "失败 0；9 拼写完整性 PASS；20 条词库首候选 85%、前 9 100%；无等待连打 306 字全对"],
    ["资源", "服务工作集 16.6→25.3MB、句柄 157→157、GDI 6→6；记事本句柄 1218→1222、GDI 46→46"],
    ["安装包", "`tools\\pack.py` 重打 52.4MB，静默覆盖安装 208 文件、词库预热就绪、`OK 5 zime-server-1.0`"],
])
para(
    "本轮还修掉一个真实的交互缺陷：鼠标点击候选上屏后候选栏不消失——点击时先把窗口状态置为不可见，随后探针提交发来的 `HIDE` "
    "因“本来就没显示”而跳过刷新，窗口就留在屏幕上；现在点击命中后在窗口线程里立刻真正收起，再通知探针提交。"
)
para(
    "结论：V1.0 的“快”不再依赖手感，而是三条可复现的基准守着——引擎侧单键翻译 0.12–0.18ms、"
    "管道侧两次往返不到 1ms、实机侧首字母 2.2ms 出候选窗、空格 10.9ms 上屏。再往下压需要动 TSF 会话模型或候选窗渲染方式，"
    "收益与风险不成比例，留给 V1.1 之后按需评估。"
)

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十一、性能实测与优化（V1.0 收尾）", True),
    ("（一）测试工具与三条命令", False),
    ("（二）基线：慢在哪", False),
    ("（三）三项优化", False),
    ("（四）实测对比", False),
    ("（五）按键内部账单与剩余空间", False),
    ("（六）功能取舍与回归", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.0（第 8 稿，含性能实测与优化记录）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十章沿用第 7 稿，只更新封面版本行；新增第二十一章，记录以三条基准为标尺的三轮性能优化"
            "（代码路径、rime 引擎精简、候选窗与光标），以及按键内部的分段账单与收尾回归数据。"
        )

# ---------- 清掉克隆带来的重复 paraId / textId（Word 会自行重编） ----------
W14 = "{http://schemas.microsoft.com/office/word/2010/wordml}"
for el in body.iter():
    for attr in (W14 + "paraId", W14 + "textId"):
        if attr in el.attrib:
            del el.attrib[attr]

doc.save(str(DST))
print("已生成：", DST)
print("段落", len(doc.paragraphs), "表格", len(doc.tables))
