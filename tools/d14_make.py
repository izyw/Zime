#!/usr/bin/env python3
"""生成《Zime 输入法：架构设计与实现方案（第 14 稿）》：在第 13 稿基础上新增第二十七章
「V1.1 五项整改：候选窗定位、彩色 Emoji、首选字底色、下拉式外观页与状态栏重设计」。

沿用克隆式生成：
  1. 打开第 13 稿，克隆既有标题/正文/表题/目录条目段落与 2/3/4 列表格；
  2. 在正文末尾追加第二十七章（含 3 张表）；
  3. 在目录末尾插入本章与小节条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 另存为桌面第 14 稿。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
SRC = DESKTOP / "Zime输入法：架构设计与实现方案（第13稿）.docx"
DST = DESKTOP / "Zime输入法：架构设计与实现方案（第14稿）.docx"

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


H1 = find_para("二十六、", "Heading 1")
H2 = find_para("（七）已知边界与小结", "Heading 2")
BODY = None
for p in reversed(paras):
    if p.text.startswith("小结：语音输入方案定稿"):
        BODY = p
        break
if BODY is None:
    raise SystemExit("找不到 BODY 结论段")
CAPTION = None
for p in reversed(paras):
    if p.text.startswith("表 26-6"):
        CAPTION = p
        break
if CAPTION is None:
    raise SystemExit("找不到表题")
toc1 = toc2 = None
for p in paras:
    if p.style is not None and p.style.name == "toc 1" and p.text.startswith("二十六、"):
        toc1 = p
    if p.style is not None and p.style.name == "toc 2" and p.text.startswith("（七）已知边界与小结"):
        toc2 = p
if toc1 is None or toc2 is None:
    for p in paras:
        sn = p.style.name if p.style is not None else ""
        if sn.startswith("toc") and p.text.startswith("二十六、") and toc1 is None:
            toc1 = p
        if sn.startswith("toc") and p.text.startswith("（七）已知边界与小结") and toc2 is None:
            toc2 = p
assert toc1 is not None and toc2 is not None, "目录条目未找到"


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


def new_toc(tmpl, title):
    el = copy.deepcopy(tmpl._p)
    p = docx.text.paragraph.Paragraph(el, tmpl._parent)
    changed = False
    for r in p.runs:
        if r.text and not r.text.startswith("\t") and r.text.strip() and r.text != "1":
            r.text = title
            changed = True
            break
    if not changed:
        raise SystemExit(f"目录条目结构异常：{tmpl.text!r}")
    return el


T2 = None
T3 = next(t for t in doc.tables if len(t.columns) == 3)
T4 = next(t for t in doc.tables if len(t.columns) == 4)
T2 = T3


def new_table(tmpl, rows):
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


kids = [c for c in body.iterchildren() if not c.tag.endswith("}sectPr")]
last = kids[-1]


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


def table(rows):
    emit(new_table(T2, rows))


def table3(rows):
    emit(new_table(T3, rows))


def table4(rows):
    emit(new_table(T4, rows))


# ---------- 内容 ----------

h1("二十七、V1.1 五项整改：候选窗定位、彩色 Emoji、首选字底色、下拉式外观页与状态栏重设计")

para(
    "V1.0 实机试用后用户提出五项整改：① 首选字背景色不可改；② 输入第二个字母时候选窗会跳到屏幕左上角；"
    "③ 外观页选项是按钮块、排列杂乱、颜色可选太少；④ 状态栏的汉字与符号不好看；⑤ 候选栏里 Emoji 显示为乱码。"
    "五项全部改完并发布正式版 V1.1（根 Cargo.toml `1.1.0`，安装包 `dist\\Zime-1.1-setup.exe`）。"
    "其中②和⑤是真正的缺陷，本章把根因、修复层次与验证方法记清楚，避免以后回退。"
)

h2("（一）候选窗跳到屏幕左上角：根因与三层防护")
para(
    "现象：记事本里输 nihao，按 n 时候选窗正常贴在光标下方，按 i 后候选窗跳到屏幕左上角 (0,0)。"
    "根因在探针取光标矩形的路径上：`place_caret_end` 把整段组合 range `Clone` 后 `Collapse` 成空 range，再 `GetTextExt(ec, caret, ...)`。"
    "部分宿主对已有组合串的空 range 会返回全 0 矩形（本次用真实 TSF 复现路径实测稳定复现）；随后 `caret_point_of` 回退到 `caret_fallback()`，"
    "而 `GetCaretPos()` 是跨线程调用，取到的是调用线程的光标——(0,0)。探针把 `CAND ... 0 0` 发给服务端，服务端把 (0,0) 当合法屏幕坐标，"
    "`refresh_window()` 的 `work_area(0,0)` 也合法，窗口于是贴到左上角。"
)
para(
    "修复按「探针取不到 → 服务端不认 → 窗口不乱放」三层做防御，任意一层生效都不会再贴左上角："
)
caption("表 27-1 候选窗定位三层防护")
table3([
    ["层", "改动", "效果"],
    ["探针 zime-tsf-probe", "先对整段非折叠 range 调 GetTextExt 取 (rc.right, rc.bottom)；对结果做 valid_point 校验；线程局部 LAST_CARET 记住最近一次有效光标；caret_fallback 改为先 GetGUIThreadInfo(前台线程) → ClientToScreen(hwndCaret, rcCaret) 再退回 GetCaretPos()", "空 range 不再返回 0 矩形；偶发失败时用上一次有效光标兜底；跨线程也能拿到真实光标"],
    ["服务端 zime-server", "新增 sane_cand_pos(x, y) 与 LAST_CAND_POS：明显不可能的坐标一律不采用", "脏坐标进不了窗口层"],
    ["窗口 window.rs", "refresh_window() 收到 (0,0) 且窗口已显示过时，沿用上次有效几何 WIN_GEO", "即使前两层都失效，窗口也不会跳走"],
])
para(
    "验证方法：新版 Win11 记事本会自动注入 TSF，外部无法保持其激活（`Activate ok` 后立刻 `Deactivate`），"
    "因此写了一个 ctypes 最小 TSF 宿主（EDIT 控件 + 消息循环 + `keybd_event`），真实走通 `n → ni → nih → niha → nihao`。"
    "`probe.log` 里五次定位坐标分别为 (514,147)/(508,149)/(512,149)/(520,149)/(528,149)，全程跟随光标、无 (0,0)、无 invalid/reuse 告警；"
    "随后安装版 `zime-ctl e2e` 在记事本里也记录了 @106,111 → @110,111 → @119,111 → @127,111 → @137,111 的连续递进坐标。"
    "注：RichEdit50W 宿主每次按键后会 OnCompositionTerminated（组合被终止），EDIT 控件才稳定保持组合，这是测试宿主的差异，与本次缺陷无关。"
)

h2("（二）候选栏 Emoji 乱码：DirectWrite + Direct2D 彩色文本路径")
para(
    "现象与根因：GDI 的 `DrawTextW` 对非 BMP 表情（U+1F000 以上）、变体选择符 (FE0F)、ZWJ 序列 (200D) 与键帽序列 (20E3) 既不做字体回退也不做彩色字形合成，"
    "候选格内只显示方框或拆散的字符。修复是新增 `emojitext.rs`：用 DirectWrite 建 TextFormat / TextLayout 排版，"
    "用 Direct2D 的 `ID2D1DCRenderTarget` 绑定候选窗的 GDI DC，在 `DrawTextLayout` 时开启 `D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT` 走 COLR/CBDT 彩色字形；"
    "候选项含 emoji/符号序列时切到这条路径量宽与绘制，普通中文仍走原 GDI 路径，字形与基线不变。"
)
caption("表 27-2 彩色文本路径的三个实现要点")
table3([
    ["要点", "做法", "踩过的坑"],
    ["触发条件", "needs(s)：任一字满足 u ≥ 0x1F000、U+2190..=0x2BFF 符号区，或 FE0F / 200D / 20E3", "只在需要时切换，避免影响普通候选的像素基线"],
    ["坐标系", "BindDC(dc, &rc) 后渲染目标原点已是 rc 左上角，DrawTextLayout 的 origin 传 (0,0)", "最初传 (rc.left, rc.top) 导致字形画到格位外，候选格只剩序号"],
    ["抗锯齿", "SetTextAntialiasMode(GRAYSCALE)", "DC 渲染目标默认会走 ClearType，深色/圆角底上出现彩色镶边；改灰度后干净"],
])
para(
    "实测：开启 `emoji=1` 后输入 xiao / hao / ai / n 等，候选里的 😂 🤣 😆 👌 🙆‍♂️ 🙆‍♀️ ❤️ 💗 😍 💨 均以彩色表情显示（含 ZWJ 组合与 VS16 变体），"
    "并随首选字底色变化保持清晰；`emoji=0` 时不影响任何既有基线。"
)

h2("（三）首选字背景色与外观页重排")
para(
    "首选字（选中项）背景色此前写死为品牌蓝 `#2C6BEA`。V1.1 把它做成配置：`config.ini` 与协议新增 `cand_hl`（`auto` = 品牌蓝，或 `#RRGGBB`），"
    "`theme.rs` 增原子量 `CAND_HL` 与 `set_cand_hl/cand_hl`，`cur()` 在计算选中文字色时按首选底色亮度自动切深/白字（亮度 > 0.6 用深色字 (31,35,40)，否则白字）；"
    "`SET cand_hl` 规范化大写、非法值 `ERR cand_hl color` 且不落盘；`CONF`、`zime-settings --check` 同步输出。"
)
para(
    "外观页重排：原来是一排按钮块，用户反馈杂乱。现在「外观主题」与「候选窗口」全部改为统一 `pick_list` 下拉框——"
    "两列网格（左标签 100px + 右侧控件填满）、行距一致、每项附说明与色值；颜色预设大幅扩充：候选背景 26 种、候选文字 16 种、首选字背景 25 种；"
    "预设之外的已有配置值自动追加为「自定义 · #RRGGBB」选项，不会因打开设置而被改掉；每页候选数也从 3/5/7/9 放宽到 3–10。"
    "顶部「实时预览」条按草稿的底色/文字色/首选底色即时渲染。"
)

h2("（四）状态栏重设计")
para(
    "原状态栏 161×36、汉字为 GDI 15px 细字、标点按钮像散落的笔画。V1.1 重做为 193×38 的圆角浮层：左侧品牌蓝圆角 Z 标 + 18px 高竖向分隔线，"
    "右侧四枚 32×28 圆角胶囊按钮；开启态为品牌蓝实心胶囊 + 白字（悬停按底色与白混色 14%），关闭态为透明底 + 次级灰字（悬停浅底）；"
    "汉字统一用 DirectWrite 700 字重居中渲染（失败退回 GDI 加粗），中英文标点按钮重绘为「空心环 + 实心点 + 收尖尾巴」的自绘图标。"
    "点击热区（`zone_at`）、右键菜单、拖拽记忆位置逻辑全部不变，窗口常量自动跟随新尺寸，回归基线与行为断言同步重建。"
)

h2("（五）版本、测试与交付")
para(
    "版本号仍以根 `Cargo.toml` 为唯一真源，本轮 `1.0.0 → 1.1.0`（对外 `V1.1`），设置界面副标题不再手写版本而是取 `zime_reg::version_tag()`，"
    "`zime-reg` 的版本一致性测试改为按当前 Cargo 版本动态校验；`README.md`/`CHANGELOG.md` 同步。"
    "回归套件扩到 161 项（新增 `cand_hl` 往返/非法/大写规范化、`CONF` 与 `--check` 字段断言），UI 截图基线 12 张重建（状态栏 193×38，设置界面 8 张，候选窗 650×40）；"
    "`cargo test --workspace` 全绿（zime-server 14/14），全量回归 161/161 PASS，`zime-ctl e2e` 13/13，`pipe_check.py` 全通，"
    "`dist\\Zime-1.1-setup.exe` 静默覆盖安装后复验：卸载项 `DisplayVersion=1.1`、握手 `OK 5 zime-server-1.1`、设置自检输出含 `cand_hl`、回归与 e2e 全部通过。"
)

h2("（六）已知边界与小结")
para(
    "本章新增边界：Emoji 彩色渲染依赖 DirectWrite/Direct2D（Windows 8.1 及以上系统自带，Win7 不可用；本机 Win11 实测正常）；"
    "候选窗定位的根因在宿主对空 range 的 GetTextExt 行为，已做三层防护但仍以本机可复现路径验证为主，若个别宿主表现异常可查 `probe.log` 的 `GetTextExt(caret) invalid` / `reuse last` 行；"
    "状态栏新尺寸改变了窗口宽度，旧版记住的 `barx/bary` 若贴近屏幕右缘会在首次显示时按新宽自动夹回工作区；"
    "候选窗与状态栏仍按 96 DPI 单屏设计，混合 DPI 多屏独立缩放留待 V1.2。"
)
para(
    "小结：V1.1 修掉两个影响使用的缺陷（候选窗跳左上角、Emoji 乱码），补齐首选字底色配置，外观页改为规整的下拉式并大幅扩充颜色，"
    "状态栏重做为品牌蓝胶囊风格；五项整改全部进入正式安装包 `Zime-1.1-setup.exe`，回归 161/161、e2e 13/13、单测全绿，交付口径以本章为准。"
)

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十七、V1.1 五项整改：候选窗定位、彩色 Emoji、首选字底色、下拉式外观页与状态栏重设计", True),
    ("（一）候选窗跳到屏幕左上角：根因与三层防护", False),
    ("（二）候选栏 Emoji 乱码：DirectWrite + Direct2D 彩色文本路径", False),
    ("（三）首选字背景色与外观页重排", False),
    ("（四）状态栏重设计", False),
    ("（五）版本、测试与交付", False),
    ("（六）已知边界与小结", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.1（第 14 稿，含 V1.1 五项整改记录）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十六章沿用第 13 稿，只更新封面版本行；新增第二十七章，记录 V1.1 五项整改的根因、"
            "修复与验收——候选窗定位三层防护、DirectWrite/Direct2D 彩色 Emoji、首选字背景色可配置、"
            "外观页下拉化与颜色扩充、状态栏重设计，以及 161 项回归与安装包复验结果。"
        )

# ---------- 清掉克隆带来的重复 paraId / textId ----------
W14 = "{http://schemas.microsoft.com/office/word/2010/wordml}"
for el in body.iter():
    for attr in (W14 + "paraId", W14 + "textId"):
        if attr in el.attrib:
            del el.attrib[attr]

doc.save(str(DST))
print("已生成：", DST)
print("段落", len(doc.paragraphs), "表格", len(doc.tables))
print("末 3 标题:", [p.text[:28] for p in doc.paragraphs if p.style is not None and p.style.name.startswith("Heading")][-3:])
print("末 2 目录:", [p.text[:28] for p in doc.paragraphs if p.style is not None and p.style.name.startswith("toc")][-2:])
