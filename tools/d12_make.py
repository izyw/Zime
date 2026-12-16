#!/usr/bin/env python3
"""生成《Zime 输入法：架构设计与实现方案（第 12 稿）》：在第 11 稿基础上新增第二十五章
「实机反馈整改（九项）：界面细节、外观定制、应用图标与任务栏指示器」。

沿用第 11 稿的克隆式生成：
  1. 打开第 11 稿，克隆既有标题/正文/表题/目录条目段落与 2/3/4 列表格；
  2. 在正文末尾（body 最后一个非 sectPr 元素之后）追加第二十五章（含 4 张表）；
  3. 在目录末尾插入本章与小节条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 另存为桌面第 12 稿。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
SRC = DESKTOP / "Zime输入法：架构设计与实现方案（第11稿）.docx"
DST = DESKTOP / "Zime输入法：架构设计与实现方案（第12稿）.docx"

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


H1 = find_para("二十四、", "Heading 1")
H2 = find_para("（九）已知边界与小结", "Heading 2")
BODY = None
for p in reversed(paras):
    if p.text.startswith("小结：第二步（工程底座）"):
        BODY = p
        break
if BODY is None:
    raise SystemExit("找不到 BODY 结论段")
CAPTION = None
for p in reversed(paras):
    if p.text.startswith("表 24-5"):
        CAPTION = p
        break
if CAPTION is None:
    raise SystemExit("找不到表题")
toc1 = toc2 = None
for p in paras:
    if p.style is not None and p.style.name == "toc 1" and p.text.startswith("二十四、"):
        toc1 = p
    if p.style is not None and p.style.name == "toc 2" and p.text.startswith("（九）已知边界与小结"):
        toc2 = p
if toc1 is None or toc2 is None:
    for p in paras:
        sn = p.style.name if p.style is not None else ""
        if sn.startswith("toc") and p.text.startswith("二十四、") and toc1 is None:
            toc1 = p
        if sn.startswith("toc") and p.text.startswith("（九）已知边界与小结") and toc2 is None:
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
T3 = next(t for t in doc.tables if len(t.columns) == 3)
T4 = next(t for t in doc.tables if len(t.columns) == 4)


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

h1("二十五、实机反馈整改：界面细节、外观定制、应用图标与任务栏指示器")

para(
    "第二步交付后，用户在 Windows 11 实机上逐项试用设置界面与任务栏，一次性反馈了九个问题：标签与下方分隔线重合、打开设置前闪出黑色终端框约一秒、"
    "外观设置只能选主题/横竖排/每页候选数而无法调字号字重文字色与背景色、「常用」页的「输入状态」卡片与状态栏重复且浪费空间、"
    "方案描述里出现用户从未听过的「雾凇拼音」、设置窗口没有图标、底部「恢复默认/取消/应用」与「确定」按钮风格和操作逻辑不一致、"
    "以及任务栏右下角输入法指示器只显示「简体」两个字而没有图标或名称。本章逐项记录成因、改法与实测结果。"
)
caption("表 25-1 九项实机反馈与处理结果")
table3([
    ["问题", "成因", "处理结果"],
    ["标签与下方边框重合", "标签胶囊底部无留白，压在分隔线 hairline 上", "标签栏底部留 10px 呼吸区，胶囊与细线分开"],
    ["打开设置前闪黑色终端框", "iced 程序默认按控制台子系统编译，拉起时系统新建并闪烁控制台窗口", "设置程序改 GUI 子系统（PE Subsystem=2）；服务端与安装器拉起时加 CREATE_NO_WINDOW"],
    ["外观定制程度差", "主题之外只有横竖排与每页候选数，字号/字重/颜色写死在绘制代码里", "新增字号 15–32（4 档预设）、字重 400–700（4 档）、候选文字色 6 项、候选背景色 8 项；按值派生全套颜色并重算布局；外观页顶部钉实时预览"],
    ["「输入状态」卡片多余", "与状态栏、全局热键的功能重复", "整卡删除（含草稿字段、消息分支），状态改由状态栏与快捷键切换"],
    ["「雾凇拼音」文案", "方案描述与关于页直接沿用了上游词库名称", "方案描述改为「标准拼音输入，词库最全，适合大多数人」；关于页与状态栏关于框改为「librime 内核 + 内置词库」"],
    ["设置窗口没有图标", "exe 未链接图标资源，窗口也未设置运行时图标", "自绘蓝底白 Z 图标（9 尺寸 ICO），build.rs 用 rc.exe 嵌入 exe；窗口运行时设置 64×64 RGBA 图标"],
    ["底部按钮风格不符、逻辑差", "四键共用两种样式，且「应用」与「确定」语义不清", "确定=品牌蓝主按钮、取消/应用=同款描边次按钮（应用仅在有改动时可点）、恢复默认=弱化文字按钮"],
    ["任务栏指示器只有「简体」", "TSF 注册未写 LanguageProfile 的 IconFile/IconIndex，Win11 回落到语言显示名", "注册时写入 IconFile（zime-settings.exe）与 IconIndex（REG_DWORD 0）；重启资源管理器后实测显示 Z 图标"],
    ["先改完再谈第三步", "用户明确前两步已做完，本轮只整改不推进新功能", "九项全部修完、回归与安装复验通过；第三步等待放行"],
])

h2("（一）界面细节：标签间距、无黑框、按钮体系统一")
para(
    "标签与分隔线重合：标签栏容器原来只有左右内边距，选中胶囊（内边距 7×18）的底边直接压到下面的 1px 分隔线上。"
    "改为 `Padding { top: 0, right: 24, bottom: 10, left: 24 }`，胶囊与细线之间留出 10px，四个标签页在浅/深两套皮肤下均验证不再重合。"
)
para(
    "黑色终端框：这是 iced 程序在 Windows 上的默认行为——未声明子系统时按控制台程序编译，进程一创建系统就分配控制台窗口，"
    "即使程序立刻创建 GUI 窗口，那个黑框也会闪现约一秒再随控制台退出。修复分两层：`zime-settings` 顶部声明 `#![windows_subsystem = \"windows\"]`"
    "（MSVC 链接后 PE OptionalHeader.Subsystem=2，窗口程序）；同时服务端 `open_settings()` 与安装器最后一步拉起设置时都加 `CREATE_NO_WINDOW`（0x08000000），"
    "即使将来误用控制台构建也不会闪黑框。子系统切到 GUI 后 `--check`、`--panic-test` 的标准输出仍可被管道捕获（回归里的 `--check` 段与 `zime-settings --check` 实测通过）。"
)
para(
    "底部按钮体系：原来「取消/应用」是 iced 默认按钮样式、「确定」是品牌蓝、「恢复默认」又是一种样式，四键圆角、描边、高度各不相同，"
    "「应用」在无改动时也亮着可点。现在收成三档语义样式并统一 8px 圆角与 13px 字号："
    "「确定」为品牌蓝实心主按钮（禁用态浅蓝）；「取消」「应用」为同款描边次按钮（悬停/按下描边转品牌蓝，禁用置灰）；"
    "「恢复默认」降级为无底无框的弱化文字按钮放在左侧，与右侧三键通过弹性空白分开——破坏性操作在左、中性在次、确认在右，符合常规对话框的操作逻辑。"
)

h2("（二）外观定制：候选窗字号、字重、文字色与背景色")
para(
    "原先候选窗的字体、颜色、行高、序号列宽全部是编译期常量：字号 21px、字重 400、颜色来自主题 token，用户除了换整套主题什么也改不了。"
    "本轮把它们拆成可配置项并贯穿整条链路：`config.ini` 持久化（`fontsize=/fontweight=/cand_bg=/cand_text=`）→ 服务端协议 `SET`/`CONF` → `--check` 输出 → "
    "主题层按值派生颜色 → 候选窗按字号/字重重算几何并重绘 → 设置界面草稿与实时预览。"
)
caption("表 25-2 候选窗外观可配置项")
table4([
    ["配置项", "可选值", "存储键 / 协议", "说明"],
    ["字号", "小 17 / 标准 21 / 大 25 / 特大 29（服务端范围 15–32）", "fontsize / SET fontsize <n>", "横向：行高 = max(36, 字号+19)、序号列宽按字号比例放大、正文字号即字号；竖向按 19/21 比例换算并同步放大序号与行高"],
    ["字重", "常规 400 / 中黑 500 / 半粗 600 / 粗体 700", "fontweight / SET fontweight <n>", "非四档取值返回 ERR fontweight range；字体缓存键加入字重，切换即重绘"],
    ["候选文字颜色", "自动、墨黑 #1F2328、深灰 #4B5563、浅灰 #7A828F、纯白 #FFFFFF、品牌蓝 #2C6BEA", "cand_text / SET cand_text <auto|#RRGGBB>", "「自动」按背景相对亮度选 (51,51,51) 或 (232,234,238)；非法色值 ERR cand_text color"],
    ["候选背景色", "自动、纯白 #FFFFFF、米白 #F7F5EF、浅灰 #F1F4F9、浅蓝 #E8F1FF、深灰 #232529、墨黑 #111317、藏蓝 #1E2A45", "cand_bg / SET cand_bg <auto|#RRGGBB>", "「自动」跟随主题（浅色纯白、深色深灰）；自定义后覆盖底色并派生序号/悬停/箭头色；颜色统一规范化为大写 #RRGGBB"],
])
para(
    "配色不再是一组固定常量，而是由「背景 + 文字」两个输入按规则算出来：未自定义时直接沿用浅/深主题 token（与旧版逐像素一致），"
    "自定义背景时序号色 = 背景与文字按 0.42 混合、悬停底 = 按 0.08 混合、翻页箭头 = 按 0.45 混合、不可用箭头 = 按 0.22 混合，"
    "选中胶囊始终保持品牌蓝底白字，状态栏颜色不受候选窗自定义影响。"
)
caption("表 25-3 主题层按值派生的规则（theme.rs）")
table3([
    ["元素", "取值来源", "规则"],
    ["候选窗背景", "cand_bg", "auto → 主题 token；自定义 → 直接使用"],
    ["候选正文", "cand_text", "auto → 背景亮度 lum > 0.5 取深字否则浅字；自定义 → 直接使用"],
    ["序号 / 悬停底 / 箭头", "cand_bg + 正文", "mix(bg, text, 0.42 / 0.08 / 0.45)，箭头禁用 mix(bg, text, 0.22)"],
    ["选中项胶囊", "主题 token", "品牌蓝 #2C6BEA 底、白字，不随自定义变化"],
])
para(
    "候选窗（window.rs）据此改为运行时布局：横向行高 = sc(max(ROW_H, fs+19))，序号列宽 = sc(max(round(fs×0.52), IDX_W))，"
    "序号字号 = sc(max(round(fs×17/21), 9))；竖向先按 19/21 换算得 fs_v，再算行高与序号；默认值（21px / 400）下所有几何与原常量逐值相同，"
    "因此候选窗与状态栏的四张截图基线保持 650×40、161×36 不变且差值 0.00。"
)
para(
    "设置界面「外观」页重排为两块：「外观」卡只留主题三选一；「候选窗口」卡依次为显示 Emoji、竖向排列、每页候选数 3/5/7/9、字号 4 档、字重 4 档、"
    "候选文字颜色（一行 6 个色块按钮）、候选背景色（两行 4 个），每项选中即写入草稿并即时刷新预览。「实时预览」条钉在滚动区上方不随页面滚动，"
    "滚动到下面的颜色选项时也能看到效果；说明文字注明只有点「应用」或「确定」才真正保存并生效。"
)

h2("（三）应用图标：自绘 ICO → 嵌入 exe → 窗口与壳层复用")
para(
    "此前整个应用没有图标资源，exe、快捷方式、卸载项、任务栏都用系统默认占位图。本轮新增 `tools/make_icon.py`（纯标准库，不依赖 Pillow）："
    "按 6× 超采样在 256×256 画布上渲染品牌蓝纵向渐变（#3D7CF2 → #2156D6）的圆角方块与白色 Z 字多边形，逐尺寸缩小并做 alpha 抗锯齿，"
    "再用自写的 PNG/ICO 编码器写出 9 个尺寸（16/20/24/32/40/48/64/128/256，256 以 PNG 压缩内嵌）的 `zime.ico` 与 64×64 RGBA 原始字节 `zime-64.rgba`。"
)
para(
    "嵌入 exe 的方式是新增 `crates/zime-settings/build.rs`：在 Windows 目标下查找 `rc.exe`（先看环境变量 RC_EXE，再找 Windows Kits 10 下最新版本的 x64 rc.exe，"
    "最后查 PATH），在 assets 目录执行 `rc /nologo /fo OUT_DIR/zime.res zime.rc`（内容仅一行 `1 ICON \"zime.ico\"`），把生成的 .res 作为 `cargo:rustc-link-arg` 交给链接器；"
    "找不到 rc.exe 时只打印警告不阻断编译。实测产物 PE 中有 `.rsrc` 节、内嵌 9 段 PNG 图标数据，资源管理器、快捷方式（SetIconLocation 指向 zime-settings.exe，索引 0）"
    "与卸载项的 DisplayIcon 无需改动即自动带上新图标。"
)
para(
    "窗口与任务栏按钮图标由运行时设置：`iced::window::Settings { size: (700, 760), icon: iced::window::icon::from_rgba(include_bytes!(…/zime-64.rgba), 64, 64) }`，"
    "不依赖 iced 的图片解码特性。实测四个标签页截图的标题栏左上角均显示蓝底白 Z 图标。"
)

h2("（四）任务栏「简体」问题：TSF LanguageProfile 的 IconFile / IconIndex")
para(
    "Win11 右下角的输入法指示器读取正在使用的 TSF 文本服务的图标：位置在 "
    "`HKLM\\SOFTWARE\\Microsoft\\CTF\\TIP\\{CLSID}\\LanguageProfile\\0x0804\\{ProfileGUID}` 下的 `IconFile`（REG_SZ，带图标的 exe 或 dll 路径）与 `IconIndex`（REG_DWORD，图标序号）。"
    "我们的 `register_tip()` 只调用了 CTF 的 RegisterProfile，没有写这两个值；系统找不到图标，就回落到语言显示名「简体」——既没有图标也没有名称。"
)
para(
    "改法：`zime-reg` 在 RegisterCategory 之后调用 `write_profile_icon(dll)`，按「DLL 同目录的 zime-settings.exe（安装版）→ `%ProgramFiles%\\Zime\\zime-settings.exe`（开发版 DLL 在 dev 目录时）→ DLL 自身」"
    "的顺序解析图标来源，写入 `IconFile` 与 `IconIndex = 0`。实现前先在本机逐个查看系统里其它输入法的同一键（微软拼音、微信输入法、日语/韩语 IME 等约 20 个 TIP）："
    "`IconIndex` 全部是 REG_DWORD（如微信输入法 `wetype_tip.dll` 索引 0、微软拼音 `ResourceDll.dll` 索引 0），因此本实现用 `set_dword` 而不是字符串写入。"
    "开发版部署（`zime-ctl install`，DLL 在 `%LOCALAPPDATA%\\Zime\\dev`）已实测写入 `IconFile = C:\\Program Files\\Zime\\zime-settings.exe`、`IconIndex = 0`。"
)
para(
    "验证：图标由资源管理器缓存，写完注册表后托盘仍显示旧文字「简体」。重启一次资源管理器后截图核对任务栏右下角——指示器已显示蓝底白 Z 图标，不再是「简体」。"
    "安装/升级后同样需要重启一次资源管理器或重新登录才刷新（已写入 README 已知边界与 CHANGELOG）。"
)

h2("（五）「常用」页清理与文案更正")
para(
    "「输入状态」卡片（中/英、半/全角、中/英文标点、简/繁四个开关）与状态栏、7 个全局热键完全重复，用户原话「是什么鬼？有什么用？有状态栏还需要这个设置吗？浪费空间」，"
    "本轮整卡删除：`view_state()`、草稿里的四个字段、`Message::State` 与草稿应用逻辑一并移除；服务端 `SET ascii|full|punct|trad`、`STAT` 与 `--check` 仍只读输出这四项以兼容脚本与回归。"
    "「常用」页现在只有首启欢迎卡、输入方案四卡与模糊音 16 项。"
)
para(
    "文案：输入方案「全拼」下的说明原为「雾凇拼音，全拼输入，词库最全」——雾凇拼音是底层词库 rime-ice 的社区名称，对只想用自己输入法的用户没有意义。"
    "改为「标准拼音输入，词库最全，适合大多数人」；顶栏副标题由带雾凇字样的说明改为「V1.0 · 全拼 / 双拼 · 纯 Rust 实现 · GPLv3」；"
    "设置「关于」页与状态栏关于对话框的「引擎：librime 1.18 内核 + 雾凇拼音词库」改为「librime 1.18 内核 + 内置词库」；欢迎卡第 3 条也改为指向右下角状态栏的灰色「Z」按钮。"
    "README 与 CHANGELOG 等技术文档仍如实注明词库来源 rime-ice。"
)

h2("（六）回归、基线与验收")
para(
    "回归套件扩到 154 项：协议段新增 `SET fontsize/fontweight/cand_bg/cand_text` 的成功往返、规范化（`#f7f5ef` → `#F7F5EF`）与非法值拒绝"
    "（`fontsize 99 → ERR fontsize range`、`fontweight 550 → ERR fontweight range`、`cand_bg zzz → ERR cand_bg color`）共 18 条；`CONF` 与 `--check` 的一致性环各加四个字段；"
    "UI 段开头先把外观固定回默认（21 / 400 / auto / auto），结束时由 `restore()` 还原。12 张截图基线全部重建：候选窗 650×40、状态栏 161×36、设置 4 标签 × 浅/深 716×799。"
    "本机全量回归 154/154 PASS（UI 12 张差值均为 0.00），`cargo test -p zime-server` 14/14，`pipe_check.py` 全通，`zime-sim --e2e` 13/13。"
)
caption("表 25-4 本轮验收结果")
table([
    ["检查项", "实测结果"],
    ["PE 头与资源", "zime-settings.exe：Subsystem=2（GUI）、节表含 .rsrc、内嵌 9 段 PNG 图标"],
    ["设置窗口", "四标签页浅/深 8 张截图：标签与细线分离、无「输入状态」卡、外观页含字号/字重/文字色/背景色与顶部实时预览、页脚三档按钮统一、标题栏显示 Z 图标"],
    ["任务栏指示器", "注册表 IconFile=C:\\Program Files\\Zime\\zime-settings.exe、IconIndex=0（REG_DWORD）；重启资源管理器后右下角显示 Z 图标"],
    ["回归套件", "tools\\regress.py 全量 154/154 PASS；12 张基线差值 0.00；--check 含 fontsize/fontweight/cand_bg/cand_text"],
    ["e2e 与测试", "zime-sim --e2e 13/13；cargo test -p zime-server 14/14；pipe_check.py 全通"],
])
para(
    "回归过程中还确认了一件事：套件里的候选顺序断言（如 `nihao` 首页第一候选「拟好」、`xing` 基线）依赖输入时的用户配置状态（`emoji=0`、模糊音为空）。"
    "当时机上的 `config.ini` 残留着上一轮手工测试的 `emoji=1` 与四项模糊音，导致 6 项失败；把配置恢复为默认（emoji=0、fuzzy 为空）后无代码改动即 142/142 全过，"
    "再次说明回归前应让配置回到默认态（`sec_ui` 已固定外观项，`restore()` 负责收尾还原）。"
)

h2("（七）已知边界与小结")
para(
    "本轮新增的边界：任务栏指示器图标由资源管理器缓存，安装或升级后若仍显示旧文字「简体」，重启一次资源管理器或重新登录即刷新；"
    "设置程序改为 GUI 子系统后没有控制台窗口，调试输出只能靠日志文件与 `--check` 管道；"
    "候选窗外观自定义不改变状态栏配色（状态栏仍跟随主题 token）；颜色输入走十六进制 `#RRGGBB`，界面只提供预设色块，不支持自定义任意色值的取色器；"
    "既有边界（仅 x64、未签名、混合 DPI 多屏、Win10 无 DWM 圆角、librime stderr 日志等）不变。"
)
para(
    "小结：九项实机反馈全部整改并重新打包为 `dist\\Zime-1.0-setup.exe`——设置界面去掉了重合的线、黑框、多余的卡片和陌生文案，"
    "补上了字号/字重/文字色/背景色的完整外观定制与实时预览，统一了底部按钮语义，做出了应用图标并让 Win11 任务栏显示 Z 图标；"
    "前两步（体验补齐、工程底座）与本轮整改均已完成，第三步（功能纵深）等待用户指令后启动。"
)

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十五、实机反馈整改：界面细节、外观定制、应用图标与任务栏指示器", True),
    ("（一）界面细节：标签间距、无黑框、按钮体系统一", False),
    ("（二）外观定制：候选窗字号、字重、文字色与背景色", False),
    ("（三）应用图标：自绘 ICO → 嵌入 exe → 窗口与壳层复用", False),
    ("（四）任务栏「简体」问题：TSF LanguageProfile 的 IconFile / IconIndex", False),
    ("（五）「常用」页清理与文案更正", False),
    ("（六）回归、基线与验收", False),
    ("（七）已知边界与小结", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.0（第 12 稿，含实机反馈九项整改记录）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十四章沿用第 11 稿，只更新封面版本行；新增第二十五章，记录第二轮实机反馈九项整改——"
            "界面细节（标签间距、无黑框、按钮体系）、候选窗字号/字重/文字色/背景色定制与实时预览、应用图标、Win11 任务栏指示器图标、常用页清理与文案更正。"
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
