#!/usr/bin/env python3
"""生成《Zime 输入法：架构设计与实现方案（第 9 稿）》：在第 8 稿基础上新增第二十二章
「界面改版、词库增强与快捷键（V1.0 体验收尾）」。

做法沿用第 8 稿的克隆式生成（保证样式/版式与全文一致）：
  1. 打开第 8 稿，克隆既有 Heading 1 / Heading 2 / 正文 / 表题 / 目录条目的段落与表格；
  2. 在正文末尾追加第二十二章（含 4 张表）；
  3. 在目录末尾插入本章与 8 个小节的条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 另存为桌面第 9 稿。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
SRC = DESKTOP / "Zime输入法：架构设计与实现方案（第8稿）.docx"
DST = DESKTOP / "Zime输入法：架构设计与实现方案（第9稿）.docx"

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


H1 = find_para("二十一、性能实测与优化", "Heading 1")
H2 = find_para("（五）按键内部账单与剩余空间", "Heading 2")
BODY = paras[383]   # 第二十一章最后的结论段（正文样式）
CAPTION = paras[374]  # 表 21-4 题注
toc1 = None
toc2 = None
for p in paras:
    if p.style is not None and p.style.name == "toc 1" and p.text.startswith("二十一、"):
        toc1 = p
    if p.style is not None and p.style.name == "toc 2" and p.text.startswith("（六）功能取舍与回归"):
        toc2 = p
assert toc1 is not None and toc2 is not None
assert BODY.text.startswith("结论"), BODY.text[:20]
assert CAPTION.text.startswith("表 21-4"), CAPTION.text[:20]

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


# ---------- 表格工具 ----------

T2 = doc.tables[35]   # 2 列
assert len(T2.columns) == 2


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


last = paras[-1]._p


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


# ---------- 内容 ----------

h1("二十二、界面改版、词库增强与快捷键（V1.0 体验收尾）")
para(
    "第一版实机试用后，用户按真实使用感受提了一串整改意见：候选窗四角不干净、圆角太大、序号离正文太远，更喜欢微信输入法那种无边框浅色卡片，"
    "主色调要蓝色；状态栏的字和符号太细；设置界面要有正常的「取消 / 应用 / 确定」并补模糊音；还要能打 yinhao 出引号、si 出 4️⃣、"
    "guikeyinhao 出〔〕；再加快捷键（Alt+Ctrl+A 截图）与对应设置。本章记录这些改动的技术方案与实测证据。"
)

h2("（一）状态栏：常驻、可拖动、置顶")
para(
    "状态栏从“跟随候选窗”改为独立常驻的置顶小窗：创建后立即以 HWND_TOPMOST 显示在屏幕右下（离边 24px、任务栏之上 56px），"
    "不再随光标或候选窗移动。左键按下记录偏移，位移超过 3px 才算拖动（否则算点击），松手时把新坐标落盘到 config.ini 的 barx/bary，"
    "下次启动按记住的位置出现并夹回当前屏幕内；右键弹出原生菜单：设置、关于、中/英、半/全角、中文/英文标点、简/繁、候选竖排、每页候选数（3/5/7/9）。"
)
para(
    "状态栏尺寸 161×36、内边距 6、品牌标识 22×22（圆角 7）、分隔线 16px、四枚按钮各 26×24（圆角 6），"
    "按钮依次为「中/英」「半/全」「标点」「简/繁」，激活态为品牌蓝、未激活为中性灰，悬停为淡蓝底。"
)

h2("（二）微信式浅色皮肤与 DWM 原生圆角")
para(
    "用户反馈“候选窗四个角都不干净”，根因有两层：一是 `SetWindowRgn` 的区域裁剪是硬边（按像素阈值裁剪，无 alpha 过渡），"
    "二是 `CS_DROPSHADOW` 的旧式阴影会沿被裁剪的窗框透出不均匀的灰边。根治办法是把圆角交给 DWM：弹窗以 `WS_POPUP | WS_THICKFRAME` 创建，"
    "在 `WM_NCCALCSIZE`（wParam≠0 时返回 0）去掉系统边框、在 `WM_NCHITTEST` 返回 HTCLIENT 让它不响应改变大小；再用 "
    "`DwmSetWindowAttribute(h, 33, DWMWCP_ROUND=2)` 打开系统圆角、`DwmSetWindowAttribute(h, 34, 0xFFFFFFFE)`（DWMWA_COLOR_NONE）去掉系统 1px 描边。"
    "四个角由系统按 alpha 抗锯齿裁出，外带柔和投影，任何 DPI 下都圆润。Win10 及更早系统 `DwmSetWindowAttribute` 返回错误，"
    "自动退回 `CreateRoundRectRgn(w+1, h+1, 2r+1, 2r+1)`（椭圆直径必须等于 2×半径）。"
)
para(
    "皮肤按微信输入法样式重做并改回蓝色主调：纯白卡片、无任何描边；选中项是一枚品牌蓝 (44,107,234) 的圆角胶囊（半径 6、横向内缩 1、纵向内缩 4），"
    "序号与正文同为白色；未选正文 (51,51,51)、序号 (153,153,153) 且左对齐紧贴正文（原为居中，视觉上离正文太远）；悬停 (240,244,252)；"
    "翻页箭头 (153,153,153)/(214,216,220)。候选行高 40、正文字号 21、序号 17；竖排行高 34、正文字号 19、序号 15；文本统一灰度抗锯齿。"
)

h2("（三）状态栏字重与自绘标点图标")
para(
    "用户反馈状态栏“字和符号都太细”。汉字按钮由微软雅黑 UI 14px/400 改为 15px/600，灰度抗锯齿，放大 3 倍观察笔画明显更实。"
    "标点按钮原先直接用字体渲染全角「。，」，但全角标点在字框里只占左下角一小点，放大字号（试过 17px、19px）后仍是「。小、，贴底」。"
    "最终改为 GDI+ 自绘图标：中文标点是空心环「。」（外径 6.6、线宽 1.9）+ 实心圆带左下尾巴的「，」；英文标点是实心小圆「.」+ 带尾逗号「,」，"
    "两种状态共用同一套几何比例，蓝色/灰色跟随激活态。"
)

h2("（四）模糊音：全量 speller/algebra 与受管补丁块")
para(
    "Rime 的模糊音只能通过拼写代数（`speller/algebra`）表达。rime-ice 的 algebra 是全量列表，patch 会整段替换，"
    "所以不能只追加模糊规则——那样会把超级简拼、v/u 转换、自动纠错等原有规则全部冲掉。实现上：先解析共享目录 `<方案>.schema.yaml` 的 speller.algebra 基础规则，"
    "再把模糊规则排在前面一起写进 `<方案>.custom.yaml` 的受管块（`# >>> Zime` … `# <<< Zime`，同时管 `menu/page_size`），"
    "升级或反复修改时只重写这一块，用户自己加的其余 patch 原样保留。"
)
caption("表 22-1 模糊音档位与派生规则")
table([
    ["档位（设置界面文案）", "写入 algebra 的派生规则"],
    ["zcs 平舌/翘舌（z-zh、c-ch、s-sh 互认）", "derive/^([zcs])h/$1/；derive/^([zcs])([^h])/$1h$2/"],
    ["nl 鼻音/边音（n-l 互认）", "derive/^l/n/；derive/^n/l/"],
    ["fh 唇齿音/舌根音（f-h 互认）", "derive/^f/h/；derive/^h/f/"],
    ["ng 前鼻音/后鼻音（an-ang、en-eng、in-ing）", "derive/ang$/an/；derive/an$/ang/；derive/eng$/en/；derive/en$/eng/；derive/in$/ing/；derive/ing$/in/"],
])
para(
    "改代数必须完整部署并重编译棱镜，而同进程调用 `RimeStartMaintenance` 第二次起不可靠，因此走 `zime-server --deploy <方案>` 子进程："
    "先放开引擎 → 子进程里 `RimeStartMaintenance` + `RimeJoinMaintenanceThread` → 回来重建会话并恢复六个选项。"
    "实测踩到一个坑：最初 `RimeStartMaintenance(0)`（非全量）在第二次部署时被判定“无变化”直接跳过，导致关闭模糊音后产物里仍保留模糊规则；"
    "改为 `RimeStartMaintenance(1)`（full_check）后，开→关两次部署分别 1.7s 与 1.65s，产物里的 algebra 正确回到基础表。"
    "模糊音目前仅对全拼（rime_ice）开放，双拼的代数表是键位折叠后的规则，不能直接叠加，设置界面会给出说明。"
)

h2("（五）符号候选：服务层精确注入")
para(
    "需求是输入 yinhao 出「“」、si 出「4️⃣」、guikeyinhao 出「〔〕」。如果写进 Rime 词库，每次都要重编 60MB 的 table.bin；"
    "而符号集合小、规则简单，在服务层做一次拼写精确匹配注入即可：47 组符号（引号、数字序号、数学标点、方向/星形/表情等），任何方案通用、即时生效、零部署开销。"
    "合并规则：符号排在最前（最多取 3 条，给引擎候选留位置），其余引擎候选去重后追加，首页按每页候选数截断；上屏时按显示下标换算：下标小于符号数直接取符号，否则交给引擎提交 `idx - 符号数`。"
)
caption("表 22-2 符号候选实测（开启默认配置，每页 9）")
table([
    ["输入", "候选（前 9 条）"],
    ["yinhao", "“”  “  ”  引号  印好（符号 3 条 + 引擎候选）"],
    ["si", "4️⃣  ④  ❹  死  四  思  似  斯  司"],
    ["shi", "🔟  ⑩  ❿  失  始  是  时  事  实"],
    ["guikeyinhao", "〔〕  「」  『』  贵客引号  贵客"],
    ["liujiaoyinhao", "〔〕  〖〗  「」  『』  【】  …（引擎候选）"],
])
para(
    "验证：`COMMIT` 上屏「“”」（src=symbol）、「4️⃣」（src=symbol）；关闭模糊音后 si 恢复为「4️⃣ ④ ❹ 死 四 …」，开启 zcs 后 si 与 shi 候选一致（均为「失 始 是 时 事 实」），"
    "证明模糊音与符号注入互不干扰。"
)

h2("（六）设置界面重做：草稿模型与三键收口")
para(
    "用户指出旧设置界面“点一下立即生效、没有应用/确认/取消，很 low”。第二版改为标准桌面软件的草稿模型：界面持有 `saved`（已生效）与 `draft`（正在编辑）两份状态，"
    "所有改动只改草稿；底部固定页脚有「取消 / 应用 / 确定」三键，应用仅在草稿与已生效值不同时可用，「确定」= 应用并退出、「取消」= 放弃并退出。"
    "点「应用」时只把差异项逐条 `SET <键> <值>` 推给服务并落盘，任一项失败会在页脚提示「部分设置未生效：…」。"
)
para(
    "卡片依次为：输入方案（四套单选）→ 模糊音（四档复选，仅全拼可选，附耗时说明）→ 候选窗口（Emoji、竖排、每页候选数 3/5/7/9 与候选预览条）"
    "→ 快捷键（截图到剪贴板 Alt+Ctrl+A、简繁切换 Ctrl+Shift+F，以及输入时按键说明）。配置读写改为保留式：界面只改自己认识的键，"
    "服务端 config.ini 里的其它键（barx/bary、ascii 等）原样保留。窗口尺寸由 700×860 调到 700×760，避免在 1080p 屏上被任务栏切掉页脚。"
)

h2("（七）全局快捷键：截图与简繁")
para(
    "服务新增 `hotkey` 模块，单独起一个线程跑 `GetMessageW` 消息循环：`RegisterHotKey(None, id, MOD_ALT|MOD_CONTROL|MOD_NOREPEAT, 'A')` 与 "
    "`MOD_CONTROL|MOD_SHIFT|MOD_NOREPEAT` + `'F'`。收到 `WM_HOTKEY` 时：Alt+Ctrl+A 抓取整个虚拟桌面（`GetDC(NULL)` → `CreateDIBSection` 32 位 top-down → `BitBlt` + CAPTUREBLT），"
    "把 BITMAPINFOHEADER + 像素拷进 GMEM_MOVEABLE 并写入剪贴板 `CF_DIB`（把 alpha 字节补成 0xFF，避免 Word 等程序当透明），打开剪贴板失败时重试 20 次共 300ms；"
    "Ctrl+Shift+F 翻转 `traditionalization`，同步状态栏与落盘。设置界面开关通过 `SET hot_shot/hot_trad` 写入配置后，用 `PostThreadMessageW` 唤醒热键线程重新注册或注销，关闭后不再吞掉用户按键。"
)
caption("表 22-3 快捷键实测")
table([
    ["检查项", "结果"],
    ["服务启动注册", "日志 `HOTKEY shot register ok=true` / `HOTKEY trad register ok=true`"],
    ["Ctrl+Shift+F（模拟按键两次）", "config.ini 的 trad 0→1→0；日志 `HOTKEY trad=1`、`HOTKEY trad=0`"],
    ["Alt+Ctrl+A（模拟按键）", "日志 `HOTKEY shot ok=true`；剪贴板出现 CF_DIB，1920×1080、32bpp（同时提供 CF_BITMAP / CF_DIBV5）"],
    ["SET hot_shot 0 / hot_trad 0", "日志 `HOTKEY shot unregistered` / `HOTKEY trad unregistered`；再置 1 恢复注册成功"],
])

h2("（八）协议扩展与回归")
para(
    "管道协议仍为 v5，仅扩展字典：`CONF` 回复追加 `fuzzy= hot_shot= hot_trad= `；`SET` 新增 `fuzzy`、`hot_shot`、`hot_trad` 三个键。"
    "回归：服务端单元测试 4/4 通过；设置界面 `--check` 输出与 config.ini 一致；受管补丁块反复开关模糊音后仍只有一个块；恢复测试残留（page=9、fuzzy 空、状态栏位置回到默认右下角）。"
)

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十二、界面改版、词库增强与快捷键（V1.0 体验收尾）", True),
    ("（一）状态栏：常驻、可拖动、置顶", False),
    ("（二）微信式浅色皮肤与 DWM 原生圆角", False),
    ("（三）状态栏字重与自绘标点图标", False),
    ("（四）模糊音：全量 speller/algebra 与受管补丁块", False),
    ("（五）符号候选：服务层精确注入", False),
    ("（六）设置界面重做：草稿模型与三键收口", False),
    ("（七）全局快捷键：截图与简繁", False),
    ("（八）协议扩展与回归", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.0（第 9 稿，含界面改版、模糊音、符号候选与快捷键记录）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十一章沿用第 8 稿，只更新封面版本行；新增第二十二章，记录 V1.0 实机试用后的体验收尾——"
            "状态栏常驻/拖动/置顶、微信式浅色皮肤与 DWM 原生圆角、状态栏字重与自绘标点图标、模糊音（全量代数 + 受管补丁块）、"
            "符号候选注入、设置界面草稿模型重做、Alt+Ctrl+A 截图与 Ctrl+Shift+F 简繁热键及实测数据。"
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
