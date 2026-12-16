#!/usr/bin/env python3
"""生成《Zime 输入法：架构设计与实现方案（第 10 稿）》：在第 9 稿基础上新增第二十三章
「体验补齐（第一步）：热键改键、框选截图、全角、滚轮与多屏、安装器收尾」。

沿用第 9 稿的克隆式生成：
  1. 打开第 9 稿，克隆既有标题/正文/表题/目录条目段落与 2 列表格；
  2. 在正文末尾追加第二十三章（含 2 张表）；
  3. 在目录末尾插入本章与小节条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 另存为桌面第 10 稿。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
SRC = DESKTOP / "Zime输入法：架构设计与实现方案（第9稿）.docx"
DST = DESKTOP / "Zime输入法：架构设计与实现方案（第10稿）.docx"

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


H1 = find_para("二十二、", "Heading 1")
H2 = find_para("（八）协议扩展与回归", "Heading 2")
BODY = None
for p in reversed(paras):
    if p.text.startswith("管道协议仍为 v5"):
        BODY = p
        break
if BODY is None:
    raise SystemExit("找不到 BODY 结论段")
CAPTION = None
for p in reversed(paras):
    if p.text.startswith("表 22-3"):
        CAPTION = p
        break
if CAPTION is None:
    raise SystemExit("找不到表题")
toc1 = toc2 = None
for p in paras:
    if p.style is not None and p.style.name == "toc 1" and p.text.startswith("二十二、"):
        toc1 = p
    if p.style is not None and p.style.name == "toc 2" and p.text.startswith("（八）协议扩展与回归"):
        toc2 = p
if toc1 is None or toc2 is None:
    # 兼容目录样式名带空格差异
    for p in paras:
        sn = p.style.name if p.style is not None else ""
        if sn.startswith("toc") and p.text.startswith("二十二、") and toc1 is None:
            toc1 = p
        if sn.startswith("toc") and p.text.startswith("（八）协议扩展与回归") and toc2 is None:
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


T2 = doc.tables[-1]
assert len(T2.columns) == 2, len(T2.columns)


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

h1("二十三、体验补齐（第一步）：热键改键、框选截图、全角、滚轮与多屏、安装器收尾")

para(
    "第 9 稿交付后，对 V1.0 做了一次全面盘点，共列出 14 项待改进，并按「先修用户硬伤、再补工程底座、最后做功能纵深」分三步推进。"
    "本章记录第一步（问题 1、2、4、5、10）的设计、实现与实测证据：全角开关实测与补齐、热键可改键与占用提示、框选截图、候选窗滚轮翻页与多屏定位、"
    "安装器三处收尾。"
)
caption("表 23-1 第一步问题清单与处理结果")
table([
    ["问题", "处理"],
    ["5 全角开关只映射标点，字母数字仍是半角", "服务端 COMMIT 上屏前统一 to_fullwidth()，键帽表情保持原样；实测 abc → ａｂｃ"],
    ["1 热键硬编码不可改，Ctrl+Shift+F 容易与软件冲突", "支持录制改键、规范写法校验、占用报忙并回滚旧键；设置界面可按键录制"],
    ["4 候选窗无滚轮翻页；定位只看主屏", "WM_MOUSEWHEEL 翻页（复用翻页回调）；定位按光标所在显示器 rcWork 夹取"],
    ["2 截图只能整屏，没有框选", "新 shot.rs：冻结全屏遮罩 + 拖拽选区 + 松开写 CF_DIB；Esc/右键取消"],
    ["10 安装器残留：.old*、过期重启队列、静默安装弹设置", "解压后清可删旧文件；摘掉 zime-uninstall-*.exe 队列项；/S 不拉起设置界面"],
])

h2("（一）全角开关：先实测，再在上屏前统一映射")
para(
    "设计前先实测 rime 的 full_shape：它对标点映射有效，但对字母数字仍是半角——只在 status 栏点亮全角，用户输入 abc 依然是 abc。"
    "因此把全角转换放在服务端提交路径：`COMMIT` 拿到最终文本后，若全角开启则 `to_fullwidth()` 把 ASCII 可打印区间 `!`–`~` 映射到全角（码位 + 0xFEE0）、"
    "空格映射到全角空格 U+3000，其余字符原样保留；对数字后紧跟 U+FE0F U+20E3 的键帽表情（如 4️⃣）做了例外，保持半角数字否则表情会碎裂。"
)
para(
    "实测（管道协议）：`CAND abc` 中取 ASCII 候选 `abc`，full=0 上屏 `abc`，`SET full 1` 后上屏 `ａｂｃ`；`si` 的首候选 `4️⃣` 在全角开启时仍为 `4️⃣`；"
    "中文候选 `你好` 不受影响。单元测试 `to_fullwidth(\"abc123!\") == \"ａｂｃ１２３！\"`、`\"a b\" == \"ａ　ｂ\"`。"
)

h2("（二）热键改键：规范写法、占用检测与回滚")
para(
    "键位字符串统一为「修饰键+键」的规范写法（如 `ctrl+alt+a`、`shift+f8`，修饰键顺序固定 ctrl → alt → shift → win，至少一个修饰键）："
    "`hotkey::parse()` 接受顺序任意、大小写不敏感，拒绝无修饰键、双主键、f0/f25 与未知键；`normalize()` 返回规范串。"
    "`hotkey::apply(shot_on, trad_on, shot_spec, trad_spec)` 把开关与键位写入共享状态并唤醒热键线程，线程重注册后回填 `shot_ok/trad_ok`，"
    "调用方最多等 1.5 秒拿到结果。`RegisterHotKey` 失败即被别的程序占用。"
)
para(
    "协议与落盘：`SET hot_shot_key|hot_trad_key <规范写法>` 先试着注册，成功才写入 config.ini 并回 `OK`；写法非法回 `ERR hotkey badspec`，"
    "被占用回 `ERR hotkey busy` 并按旧配置回滚重新注册，保证原有热键不丢；`SET hot_shot|hot_trad` 同样改为「注册成功才落盘」。"
    "config.ini 新增 `hot_shot_key`、`hot_trad_key`（缺省回落到默认 ctrl+alt+a / ctrl+shift+f），`CONF` 回复追加两个字段。"
)
para(
    "设置界面快捷键卡片每条热键增加「改键」按钮：点下进入录制态，键位位置显示蓝色「请按下新组合…」、按钮变为「取消录制」、下方出现录制提示；"
    "此时界面订阅 `iced::keyboard::listen()`，按下含修饰键的组合即写回草稿并退出录制（Esc 取消）。点「应用」时若服务返回 busy，"
    "页脚提示「部分设置未生效：…」并以磁盘真实值回填；服务未运行时卡片内明示快捷键由服务注册、服务启动后才生效。"
)

h2("（三）框选截图：全屏冻结遮罩与选区 DIB")
para(
    "热键按下后调用 `shot::open()`：先把整个虚拟桌面（SM_X/Y/CX/CYVIRTUALSCREEN）抓成 32 位 top-down DIB 作为冻结画面，"
    "再创建一个覆盖虚拟桌面的无边框置顶遮罩窗（建在热键线程上，消息由热键线程的消息循环派发）。遮罩窗用 AlphaBlend 把冻结画面叠加一层半透明黑，"
    "十字光标；`SetCapture` 后按 WM_MOUSEMOVE 记录起点与当前位置实时绘制选区（品牌蓝边框 + 选区外保持变暗、内部保持原亮度）与尺寸提示文字；"
    "松开左键时若选区宽高有效，把选区内像素按行拷成新的 top-down 32 位 DIB（alpha 补 0xFF）写入剪贴板 `CF_DIB` 并关窗；"
    "Esc、右键、或没有拖动（点击）则 `SHOT cancelled` 关窗，剪贴板不动。反向拖拽自动归一化为正的宽高。"
)
para(
    "实测：热键贴出遮罩后从 (600,300) 拖到 (800,400)，日志 `SHOT region 200x100 at 600,300 ok=true`，剪贴板格式 [CF_DIB, CF_BITMAP, CF_DIBV5]，"
    "DIB 头显示 200×100、32bpp、top-down；从右下往左上拖 300×200 得到 DIB 300×200；Esc 与右键均记 `SHOT cancelled` 且剪贴板保持为空。"
    "本机该热键注册失败的提示路径由 `ERR hotkey busy` 单测与占用实测覆盖（先用 `RegisterHotKey` 占住 ctrl+alt+j，再让服务改键到同一组合，返回 busy 且键位保持默认）。"
)

h2("（四）候选窗滚轮翻页与按显示器工作区定位")
para(
    "候选窗过程新增 `WM_MOUSEWHEEL`：取 wParam 高 16 位为有符号 delta，向下（delta<0）翻下一页、向上翻上一页，调用与点击尖角相同的翻页回调"
    "（不持窗口状态锁调回调，避免与引擎/回填互相等待）；日志记为 `FLIP(win) ±1`。实测把光标移到候选窗上滚一格：页面 page=0 → page=1（候选变为「阴 印 吟 …」），"
    "再向上滚回 page=0；键盘 `-`/`=`、PageUp/PageDown 与点击尖角行为不变。"
)
para(
    "定位原先按主屏宽高（SM_CXSCREEN/SM_CYSCREEN）夹取，副屏会被误判越界。改为 `work_area(x, y)`：用 `MonitorFromPoint(x, y, MONITOR_DEFAULTTONEAREST)` "
    "取光标所在显示器，`GetMonitorInfoW().rcWork` 得到扣除任务栏后的可用工作区，再在该范围内做右/左边贴齐与上下翻转。"
    "实测在 (1900,1070) 弹出 9 候选横排窗（宽 661），实际窗口矩形为 (1255,992)–(1916,1032)，完全落在工作区内。"
    "混合 DPI（不同显示器不同缩放）下的独立缩放仍未实现，留到第二步配合多屏实测。"
)

h2("（五）安装器收尾：清旧文件、清过期重启队列、静默不弹设置")
para(
    "覆盖安装时旧 DLL 被 explorer 等进程映射，改名让位会留下 `*.old` / `*.old.<时间戳>`；卸载器历史上还会在注册表 "
    "`PendingFileRenameOperations` 里留下 `%TEMP%\\zime-uninstall-<pid>.exe` 的删除条目。安装器现在在解压后："
    "递归清理安装目录里可删的 `*.old*`（被占用删不掉的跳过）；逐条读取 `PendingFileRenameOperations` 的 (源, 目标) 对，"
    "只摘掉临时目录下 `zime-uninstall-*.exe` 且目标为空的行，其它软件的条目与本产品 DLL 的重启删除条目原样保留，改完写回 REG_MULTI_SZ（全空则删值）。"
    "另外静默安装（/S 或 --silent）在最后一步不再拉起设置界面，正常交互安装仍会打开。"
)
para(
    "实测静默覆盖安装：输出「已清理 1 个历史让位文件（*.old）」「已清理重启队列中 3 条过期的卸载副本」「[6/6] 启动设置界面……静默安装，不启动设置界面」，"
    "完成 208 个文件、138.3 MB，注册成功、词库就绪；PowerShell 检查安装后没有 zime-settings / zime-server 进程残留，"
    "重启队列里只剩本产品两个旧 DLL 的删除项（重启后自动清掉），其它条目未受影响。"
)

h2("（六）回归与验收")
para(
    "服务端单元测试 7/7（新增全角映射、热键解析/非法写法用例）；`pipe_check.py` 全通（CONF 含 `hot_shot_key=ctrl+alt+a hot_trad_key=ctrl+shift+f`、CAND/FLIP/HIDE/COMMIT）；"
    "安装版 `zime-sim --e2e` 13/13；配置复测为默认值（emoji=0、layout=horizontal、page=9、barx/bary=-1、fuzzy 空、两热键默认）；"
    "设置界面实机截图确认快捷键卡片出现「改键」、录制态显示「请按下新组合…」，按 Ctrl+Alt+K 后显示「Ctrl + Alt + K」且「应用」按钮从禁用变为可用（未保存直接关窗，配置未被改动）。"
)
caption("表 23-2 第一步实测数据")
table([
    ["检查项", "结果"],
    ["全角映射", "abc 半角 → abc；full=1 → ａｂｃ；si 首候选 4️⃣ 保持；中文 你好 不变"],
    ["热键改键", "SET hot_shot_key shift+q → OK；模拟 Shift+Q 日志 `HOTKEY shot begin ok=true`；改回 ctrl+alt+a 成功"],
    ["改键异常", "a+b → ERR hotkey badspec；占住 ctrl+alt+j 后改键 → ERR hotkey busy 且 CONF 仍为 ctrl+alt+a"],
    ["框选截图", "200×100 选区 → CF_DIB 200×100 32bpp；反向拖拽 300×200；Esc/右键 → SHOT cancelled"],
    ["滚轮翻页", "向下滚 → FLIP(win) 1 page=1；向上滚 → FLIP(win) -1 page=0"],
    ["多屏定位", "在 (1900,1070) 弹出，窗口夹到 (1255,992)–(1916,1032) 不越界"],
    ["安装器收尾", "静默覆盖安装：清 1 个 .old、3 条过期队列、不弹设置；208 文件 138.3 MB；无残留进程"],
    ["回归", "cargo test 7/7；pipe_check 全通；安装版 e2e 13/13"],
])

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十三、体验补齐（第一步）：热键改键、框选截图、全角、滚轮与多屏、安装器收尾", True),
    ("（一）全角开关：先实测，再在上屏前统一映射", False),
    ("（二）热键改键：规范写法、占用检测与回滚", False),
    ("（三）框选截图：全屏冻结遮罩与选区 DIB", False),
    ("（四）候选窗滚轮翻页与按显示器工作区定位", False),
    ("（五）安装器收尾：清旧文件、清过期重启队列、静默不弹设置", False),
    ("（六）回归与验收", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.0（第 10 稿，含第一步体验补齐记录）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十二章沿用第 9 稿，只更新封面版本行；新增第二十三章，记录 V1.0 问题盘点后的第一步体验补齐——"
            "全角开关实测与上屏前映射、热键改键与占用提示、框选截图遮罩窗、候选窗滚轮翻页与按显示器工作区定位、安装器收尾清理及实测数据。"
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
print("末 3 标题:", [p.text[:24] for p in doc.paragraphs if p.style is not None and p.style.name.startswith("Heading")][-3:])
