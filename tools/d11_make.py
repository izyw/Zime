#!/usr/bin/env python3
"""生成《Zime 输入法：架构设计与实现方案（第 11 稿）》：在第 10 稿基础上新增第二十四章
「工程底座（第二步）」：主题 token 与深色、设置界面标签页、模糊音 16 项、7 个全局热键、
自启/崩溃/诊断/单实例、性能收尾、回归 131 项与截图基线、从零安装实测。

沿用第 10 稿的克隆式生成：
  1. 打开第 10 稿，克隆既有标题/正文/表题/目录条目段落与 2 列表格；
  2. 在正文末尾（body 最后一个非 sectPr 元素之后）追加第二十四章（含 5 张表）；
  3. 在目录末尾插入本章与小节条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 另存为桌面第 11 稿。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
SRC = DESKTOP / "Zime输入法：架构设计与实现方案（第10稿）.docx"
DST = DESKTOP / "Zime输入法：架构设计与实现方案（第11稿）.docx"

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


H1 = find_para("二十三、", "Heading 1")
H2 = find_para("（六）回归与验收", "Heading 2")
BODY = None
for p in reversed(paras):
    if p.text.startswith("服务端单元测试 7/7"):
        BODY = p
        break
if BODY is None:
    raise SystemExit("找不到 BODY 结论段")
CAPTION = None
for p in reversed(paras):
    if p.text.startswith("表 23-2"):
        CAPTION = p
        break
if CAPTION is None:
    raise SystemExit("找不到表题")
toc1 = toc2 = None
for p in paras:
    if p.style is not None and p.style.name == "toc 1" and p.text.startswith("二十三、"):
        toc1 = p
    if p.style is not None and p.style.name == "toc 2" and p.text.startswith("（六）回归与验收"):
        toc2 = p
if toc1 is None or toc2 is None:
    for p in paras:
        sn = p.style.name if p.style is not None else ""
        if sn.startswith("toc") and p.text.startswith("二十三、") and toc1 is None:
            toc1 = p
        if sn.startswith("toc") and p.text.startswith("（六）回归与验收") and toc2 is None:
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


# 第 10 稿末元素是表 23-2 的表格（不是段落），必须取 body 最后一个非 sectPr 子元素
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

h1("二十四、工程底座（第二步）：标签页设置、自启与诊断、性能收尾、回归与从零安装实测")

para(
    "第 10 稿交付第一步之后，按「先修用户硬伤、再补工程底座、最后做功能纵深」的三步走继续推进第二步（问题 14、3、9、11、7、8 前半）："
    "主题 token 与深色模式、设置界面补全并应实机反馈重做、开机自启与崩溃/诊断、性能收尾与单实例根因修复、回归扩容到 131 项与截图基线、"
    "以及干净机从零安装/卸载实测。第二步中途实机反馈「设置界面太另类、模糊音要逐项勾、不要启动与维护卡、快捷键功能太少」，"
    "设置界面随即重做为「常用 / 外观 / 快捷键 / 关于」四个顶部标签页，模糊音改为 16 项逐条勾选，去掉开机自启的界面开关（改为默认开启），"
    "全局快捷键从 2 个扩到 7 个动作。本章记录整段设计、实现与实测证据。"
)
caption("表 24-1 第二步问题清单与处理结果")
table([
    ["问题", "处理"],
    ["14 配色散落、没有深色模式", "候选窗/状态栏/设置界面统一语义 token，品牌蓝 #2C6BEA 不变；SET theme auto|light|dark 即时换肤并落盘"],
    ["3 / 设置补全 + 实机反馈「界面另类」", "四个顶部标签页（常用/外观/快捷键/关于）；模糊音 16 项逐条勾选；去掉「启动与维护」卡；首启欢迎卡"],
    ["快捷键功能太少", "全局快捷键 2 → 7 个动作（截图/简繁/中英/全半角/中英标点/状态栏显隐/打开设置），逐条开关 + 改键"],
    ["9 开机自启、崩溃目录、诊断包", "自启默认开启（写 HKCU Run）；panic 落盘 crashes；关于页一键导出诊断包 zip"],
    ["11 性能收尾与冷启读数失真", "librime 日志挪 logs\\rime\\、engine ready 计时；单实例互斥量根因修复；冷启 70.7–130.6 ms"],
    ["7 回归扩容与截图基线", "tools\\regress.py 131 项；12 张 UI 截图基线（候选窗/状态栏/设置 4 标签 × 浅深色），像素级比对"],
    ["8 干净机从零安装/卸载实测", "静默卸载→全清→静默安装→回归两轮；修掉卸载占用、新装 SET page 停引擎、UI 基线点击不稳三处真问题"],
])

h2("（一）主题 token 与深色模式")
para(
    "第一步收口时，候选窗、状态栏、设置界面的颜色分别写死在各自的绘制代码里（候选窗 GDI 色值、状态栏 GDI+ 色值、设置界面 iced 样式），"
    "系统切到深色模式时三处各亮各的，也不统一。第二步把它们收进同一套语义 token：背景、卡片、描边、主文字、次文字、弱文字、悬停、选中胶囊、状态色"
    "（品牌蓝 #2C6BEA 作为主色调在浅/深两套里保持一致）。三处消费的是同一套 token，改一处即三处生效。"
)
para(
    "开关走协议 `SET theme auto|light|dark`：`auto` 跟随系统（读注册表 `AppsUseLightTheme`），`light`/`dark` 强制；"
    "切换后候选窗、状态栏、设置界面立即换肤，并把结果写进 `config.ini` 的 `theme=`；`CONF` 回复里带 `theme=` 字段。"
    "设置界面「外观」页用三个胶囊按钮（跟随系统 / 浅色 / 深色）切换，点下即实时换肤预览，再经底部「应用 / 确定」统一落盘；"
    "当前系统解析出的明暗状态在按钮下方随附说明。"
)
para(
    "实测：协议回归里 `theme` 的三值往返与 `CONF` 字段核对全过；12 张 UI 截图基线里有 8 张设置界面（4 标签 × 浅/深）和 4 张候选窗/状态栏（浅/深），"
    "两套皮肤各自成图、互不相同（深/浅设置页彼此平均差 6.3–14.6），说明换肤覆盖了三个窗口而不是只改了其中一处。"
)

h2("（二）设置界面重做为标签页结构")
para(
    "实机反馈原话：「设置界面能不能不要这么另类啊？做成标签形式进行分类也行，尤其是模糊音能不能让人自己去勾选。逐个勾。"
    "还有这个设置里面为什么有启动和维护。启动不是默认就应该自动启？还有是快捷键设置是不是功能有点太少了？」"
    "据此把设置界面重做为顶部四个标签：选中标签为品牌蓝圆角胶囊，每个标签各自保留滚动位置，底部固定「恢复默认 / 取消 / 应用（有改动才可点）/ 确定」与提示条。"
    "「启动与维护」卡片整块去掉——开机自启本就该默认开启，不再作为界面开关暴露（详见本章第五节）；需要关闭时改 `config.ini` 的 `autostart=0` 或卸载时自动清理 Run 项。"
)
caption("表 24-2 设置界面四个标签页的内容")
table([
    ["标签", "内容"],
    ["常用", "首启欢迎卡；输入方案 4 卡（全拼 / 双拼·自然码 / 微软 / 小鹤）；输入状态 4 开关（中英、半全角、中英标点、简繁）；模糊音 16 项逐条勾选（两列，仅全拼可勾）"],
    ["外观", "主题（跟随系统 / 浅色 / 深色）；Emoji 候选；横排 / 竖排；每页候选数 3/5/7/9；候选预览条（实时预览当前样式）"],
    ["快捷键", "7 个全局热键逐条开关 + 改键录制（按 Esc 取消）+ 输入时按键速查卡（空格/数字选词、- = 翻页、Esc、退格、Shift 中英）"],
    ["关于", "版本 V1.0；许可证 GPLv3；引擎 librime 1.18 + 雾凇拼音 rime-ice；仅 64 位宿主说明；开机自启默认开启说明；诊断卡（导出诊断包 / 打开配置 / 日志 / 崩溃目录）"],
])
para(
    "首启欢迎卡在 `welcome=0` 时显示新版本亮点与三步上手（选择方案、试试打字、按 Win+空格 切换），点「知道了」后 `welcome=1` 不再出现；"
    "设置界面顶部不再是「另类」的整页卡片堆叠，而是常规设置程序惯用的标签页导航。"
)

h2("（三）细粒度模糊音：16 项逐条勾选")
para(
    "原先是四档笼统开关（平翘舌 `zcs`、鼻边音 `nl`、唇齿舌根 `fh`、前后鼻音 `ng`）：勾上「平翘舌」就同时打开 zh→z、ch→c、sh→s，"
    "想要 zh→z 却不想 ch→c 的用户没有选择。现在拆成 16 个细项，界面上两列 16 个复选框逐个勾。"
)
caption("表 24-3 模糊音 16 个细项（按界面分组）")
table3([
    ["分组", "细项（代码 → 含义）", "个数"],
    ["平舌 / 翘舌", "zh-z ch-c sh-s z-zh c-ch s-sh", "6"],
    ["鼻音 / 边音", "n-l l-n", "2"],
    ["唇齿 / 舌根", "f-h h-f", "2"],
    ["前鼻音 / 后鼻音", "an-ang ang-an en-eng eng-en in-ing ing-in", "6"],
])
para(
    "服务端：`rime.rs` 定义 16 条细项规则，`SET fuzzy <csv>` 用 `fuzzy_code_known` 做白名单；旧档位 `zcs/nl/fh/ng` 继续接受并展开为对应细项"
    "（老配置兼容、规则去重保序），设置界面加载时把旧档位映射回细项勾选；模糊音仍只有全拼方案可勾，双拼方案下置灰并说明。"
    "生效机制不变：把勾选项写进 `rime\\user\\rime_ice.custom.yaml` 的受管块（`# >>> Zime` … `# <<< Zime`，保留超级简拼、自动纠错等原有 `speller/algebra` 规则），"
    "经 `zime-server --deploy rime_ice` 子进程全量部署后重载引擎。"
)

h2("（四）全局快捷键扩容到 7 个动作")
para(
    "原先只有 2 个全局热键（截图、简繁）且开关分开存放。`hotkey.rs` 重写为一张动作表：每项含 id、默认开关、默认键位（`ID_BASE=100` 起编）；"
    "协议统一为 `SET hot_<id> <0|1>` 与 `SET hot_<id>_key <规范键位>`，成功才落盘、失败回滚并重新注册旧值（写法非法 `ERR hotkey badspec`，"
    "被别的程序占用 `ERR hotkey busy`）；`CONF` 追加 7 组开关与键位。"
)
caption("表 24-4 7 个全局快捷键（设置界面「快捷键」页逐条开关 + 改键）")
table4([
    ["动作", "id", "默认键位", "默认开关"],
    ["框选截图到剪贴板", "shot", "Ctrl+Alt+A", "开"],
    ["简 / 繁切换", "trad", "Ctrl+Shift+F", "开"],
    ["中 / 英切换", "ascii", "Ctrl+Alt+E", "关"],
    ["半角 / 全角切换", "full", "Ctrl+Alt+F", "关"],
    ["中文 / 英文标点切换", "punct", "Ctrl+Alt+H", "关"],
    ["显示 / 隐藏状态栏", "bar", "Ctrl+Alt+B", "关"],
    ["打开 Zime 设置", "settings", "Ctrl+Alt+S", "关"],
])
para(
    "改键录制支持到 F13–F24 与方向键（企业键盘/多媒体键位也能用）。实现上还修了一个启动竞态：热键线程刚起时 TID 尚未就绪，"
    "`apply()` 发出的重载消息可能丢失导致启动瞬间误报 busy；现在热键线程启动前先等 TID 就绪再注册，实测启动日志 7 条 `HOTKEY … register ok=true`。"
    "「显示/隐藏状态栏」由状态栏模块新增 `bar::toggle_visible()` 实现；「打开设置」拉起 `zime-settings.exe`。「输入时按键」速查卡同步列出 7 个热键之外的打字按键。"
)

h2("（五）开机自启、崩溃目录、诊断包与单实例")
para(
    "开机自启默认开启：服务首次启动即写 `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Zime = \"C:\\Program Files\\Zime\\zime-server.exe\" --autostart`，"
    "登录后后台起服务；安装器安装时同样写入。`SET autostart <0|1>` 写/删该注册表值并落盘 `autostart=`，`CONF` 带 `autostart=`；"
    "卸载时撤掉 Run 项。设置界面不再露出这个开关，只在「关于」页说明。实测启动日志 `AUTOSTART enabled=1 ok=1`。"
)
para(
    "崩溃与诊断：服务端 panic 钩子把崩溃信息落盘到 `%LOCALAPPDATA%\\Zime\\crashes\\crash-*.txt`；设置「关于 → 导出诊断包」调用 `export_diag()`，"
    "把下列内容打成一个 zip 到 `%LOCALAPPDATA%\\Zime\\diag\\Zime-diag-<时间戳>.zip`：`config.ini`、`logs\\server.log` 与 `logs\\probe.log` 各取最后 64KB、"
    "`crashes\\` 下最近 10 份崩溃文本，以及后续追加的系统信息条目（版本、系统、进程状态等）。诊断卡另有「打开配置 / 日志 / 崩溃目录」三个按钮。"
)
para(
    "单实例（问题 11 根因修复）：此前重复拉起服务（自启与首键竞态、脚本重复启动）会出现两个 `zime-server` 并存——请求被随机分流、后启动者热键注册失败、"
    "`zime-bench --restart` 冷启读数失真（曾测出 2052.7 ms，其实是连到了未退出的旧实例）。现在服务启动时先 `CreateMutexW(None, false, \"Local\\\\zime-server-singleton\")`，"
    "已有实例在跑时新实例最多等旧实例退出 1.5 s 后接管，否则记日志 `another instance is running, exiting` 并安静退出（退出码 0）。"
    "实测：第二次拉起第二个进程立即退出、`tasklist` 只剩一个服务。另加配置健壮性：`SET schema` 只接受内置四套方案（librime 对未知 id 也返回成功，原先会把坏值写进配置），"
    "切换方案后按配置重灌 Emoji 与四项输入状态。"
)

h2("（六）性能收尾：librime 日志治理与冷启计时")
para(
    "librime 的日志目录挪到 `logs\\rime\\`（服务启动与 `--deploy` 子进程共用），启动就绪时记 `rime: engine ready schema=… ms=` 计时日志，"
    "冷启动可脱离基准工具单独核对。独立冷启实测（`tools\\cold.py`，起 3 次服务量 spawn → 管道可连接并核对 engine ready）：70.7–130.6 ms，"
    "其中 librime 加载 45–87 ms；协议级 `PING` P50 0.011 ms / P99 0.030 ms；1500 轮压力循环无失败无泄漏（`output\\perf\\15-protocol-step2.md`）。"
    "仍需说明：librime 1.18 还是会把约 548 行 INFO 级启动日志写到 stderr（实测 `RimeTraits.min_log_level` 与 `log_dir` 均未抑制），"
    "实机由 TSF 无控制台拉起时不可见，`logs\\rime\\` 目录保留备用。"
)

h2("（七）回归套件 131 项与截图基线")
para(
    "`tools\\regress.py` 从第一步的规模扩到 131 项：协议基础与错误路径、`SET` 全部配置项往返（含 HKCU Run 注册表的自启实测）、细粒度模糊音逐项效果与旧档位兼容、"
    "7 个热键的开关/改键/非法键位/占用/真实按键触发（`keybd_event`）、`zime-settings --check` 字段核对，以及 12 张 UI 截图基线。"
    "`--no-ui` 跳过 UI 段（119 项），`--only proto,fuzzy` 只跑指定段，`--update-baseline` 重建基线；另配 `tools\\cold.py` 冷启计时，"
    "`cargo test -p zime-server` 12/12。"
)
para(
    "UI 截图段用 `PrintWindow(PW_RENDERFULLCONTENT)` 直接抓窗口内容（被别的窗口遮挡也能抓到），逐像素对比基线 `tools\\baseline\\*.bmp`："
    "平均差 ≤ 3.0 且明显差异像素（任一通道差 > 16 的像素占比）≤ 2% 判 PASS。基线共 12 张：候选窗 `cand_{light,dark}`（650×40，9 候选横排 `nihao`）、"
    "状态栏 `bar_{light,dark}`（161×36）、设置界面 `settings_{dark,light}_{general,appearance,shortcuts,about}`（716×799）。"
    "基线是在全新安装状态（空 `rime\\user` 无学习记录、`page=9`、跳过欢迎卡）录的——新装候选排序与老用户词库不同，换状态需 `--update-baseline` 重建。"
)
para(
    "截图段踩过一个环境相关的坑：桌面有其他置顶窗口（中国象棋、棋圣、文件资源管理器）抢前台时，按屏幕坐标 `SendInput` 点击标签会落空"
    "（`WindowFromPoint` 校验不过），`PostMessage` 合成点击 iced 在窗口失活时又不应答。最终改法是把「切标签」这件事从界面交互挪成启动参数："
    "`zime-settings.exe` 支持内部环境变量 `ZIME_SETTINGS_TAB=general|appearance|shortcuts|about`（平时不设即默认「常用」页），回归段对 8 个（2 皮肤 × 4 标签）组合"
    "各起一次独立进程，窗口只用 `SetWindowPos(…, NOSIZE|NOZORDER|NOACTIVATE)` 挪到固定位置、绝不置顶抢前台；`PrintWindow` 抓图后 `WM_CLOSE` + 结束进程。"
    "脚本同时适配全新安装默认值：`sec_proto` 开头先 `SET page 9`，`sec_ui` 临时把 `welcome` 改 1、切横排并 `SET page 9`，结尾由 `restore()` 还原原来的 `CONF` 与 `welcome` 行。"
    "改完连续两次 `--only ui` 对比 12/12 全过、平均差 0.00；本次全量回归 131/131 PASS（UI 12 张差值 0.00–0.64）。"
)

h2("（八）从零安装/卸载实测：三个真问题的修复")
para(
    "为了验证「发给别人也能装上用」，把本机清成干净状态做实测：撤输入法注册与自启项、清空 `C:\\Program Files\\Zime` 与 `%LOCALAPPDATA%\\Zime`，"
    "然后用最终安装包 `Zime-1.0-setup.exe` 跑「静默卸载 → 全清 → 静默安装（/S） → 起服务 → pipe_check + 回归 + e2e」，前后两轮。"
    "第一轮就暴露了三处只有干净机才会出现的问题，逐一修掉后第二轮全绿。"
)
para(
    "问题一：卸载被占用目录清不掉。`move_to_recycle_bin` 因记事本/浏览器等宿主仍加载着 `zime_tsf_probe.dll` 返回失败，`C:\\Program Files\\Zime` 原样留下。"
    "修复：`uninstall_files` 在回收站失败且目录仍在时走 `park_for_delete`——同盘改名为 `Zime.old.<时间戳>`（改名不需要文件句柄释放），"
    "收集其中全部文件与子目录（自底向上）逐个调 `MoveFileExW(…, MOVEFILE_DELAY_UNTIL_REBOOT)` 登记重启后删除；安装流程开头新增 `cleanup_parked_dirs`，"
    "删掉同级残留的 `*.old.*` 目录并提示「已清理 N 个上次卸载残留的旧目录」。卸载文案也改成如实说明三件事：正在移入回收站、占用文件重启后清除、`%LOCALAPPDATA%\\Zime` 保留。"
)
para(
    "问题二：全新安装后 `SET page` 把引擎丢在停止状态。干净机的 `rime\\user` 是空的、没有 `build\\` 目录（引擎靠随包的 `rime\\shared\\build` 启动）。"
    "`Rime::set_page_size` 原先先 `stop()` 再改产物文件，缺 `build` 时 `apply_build_page_size` 报错提前返回，引擎就停在 stop——"
    "之后候选全部退回本地演示词表，`SET schema`、`SET fuzzy`（报「模糊音目前仅支持全拼方案」，因为读不到当前方案）、热键状态全部连锁失败，回归只有 104/132。"
    "修复：缺 `rime\\user\\build` 时先跑 `deploy_in_child(&schema)`（子进程 `zime-server --deploy rime_ice`，实测生成约 12 MB 的 `rime\\user\\build`）；"
    "且无论改产物与部署成功与否，都先 `restart()` + `select_schema` + 恢复 `saved_options` 把引擎拉回来，再把错误上抛。"
)
para(
    "问题三：UI 基线测试依赖真实鼠标点击（见上一节），以及在全新安装状态下的两个默认值差异：新装 `page=7`、`welcome=0`（显示首启欢迎卡），"
    "与老用户配置不同；新装空词库的候选排序也与旧基线不一致。对应用 `ZIME_SETTINGS_TAB` 环境变量 + `regress.py` 的 `SET page 9` / 临时 `welcome=1` 解决，"
    "并在全新安装状态下重建了 12 张基线。"
)
caption("表 24-5 从零安装/卸载实测结果（最终版安装包 52.7 MB）")
table([
    ["检查项", "实测结果"],
    ["卸载（静默 --uninstall /S）", "rc=0；撤 Run 项、Uninstall 项、桌面与开始菜单快捷方式、停服务、注销 CTF TIP；注册表搜索 0 残留；保留 %LOCALAPPDATA%\\Zime"],
    ["卸载时目录被占用", "递归移入回收站失败 → 改名 Zime.old.<时间戳> 成功；PendingFileRenameOperations 登记 282 条 zime 项；重装开头清理旧目录并提示"],
    ["从零安装（静默 /S）", "208 文件 138.8 MB；「已注册为「Zime 输入法」并加入当前用户输入法列表」「词库已就绪」「静默安装，不启动设置界面」；rc=0；无设置界面进程"],
    ["全新安装默认配置", "schema=rime_ice emoji=0 layout=horizontal page=7 welcome=0 theme=auto autostart=1 fuzzy= 空；hot_shot=1(ctrl+alt+a) hot_trad=1(ctrl+shift+f)，其余 5 热键默认关；barx/bary=-1"],
    ["单实例", "第二次拉起进程立即退出（日志 another instance is running, exiting），tasklist 仅 1 个服务进程"],
    ["功能验收", "pipe_check.py 全通；zime-sim --e2e 13/13；cargo test 全绿（zime-server 12/12）"],
    ["回归套件", "tools\\regress.py 全量 131/131 PASS；UI 12 张基线差值 0.00–0.64（门槛 ≤ 3.0）"],
])
para(
    "全新安装默认配置落盘后与老用户不同，是本次实测确认的事实：`page` 默认 7（设置里可选 3/5/9 调大），`welcome=0` 让新用户第一次打开设置时看到欢迎卡；"
    "`autostart=1` 表示自启默认开启。首启后 `rime\\user` 为空，第一次 `SET page` 会先子进程部署一次（约 1.6 s），之后恢复正常速度。"
)

h2("（九）已知边界与小结")
para(
    "本次实测确认或新增的边界：卸载时被占用的安装目录在重启前仍以 `Zime.old.<时间戳>` 留在 `C:\\Program Files` 下（下次安装自动清理；重启后系统是否完全清空尚未复验）；"
    "`rime\\user` 位于 `%ProgramFiles%` 下，本机只验证了安装者（管理员）账户可写，标准用户账户能否写入与多用户词库隔离未实测；"
    "桌面有其他置顶窗口活动时，依赖真实按键与窗口焦点的 `zime-sim --e2e` 可能被抢焦点卡住（测试环境限制，且测试结束可能留下临时记事本需手动关闭）；"
    "32 位宿主仍落回系统输入法、安装包未签名（SmartScreen 提示）、混合 DPI 多屏未实机验证、截图只写剪贴板、Win10 无 DWM 原生圆角、librime stderr INFO 日志等既有边界不变。"
)
para(
    "小结：第二步（工程底座）以「干净机从零安装 → 131 项全过 → e2e 13/13」收官——主题、标签页设置、16 项模糊音、7 个热键、自启/诊断/单实例、性能与回归基线都已落地并重新打包为 `dist\\Zime-1.0-setup.exe`。"
    "三步走至此完成前两步；第三步（功能纵深：词库管理/学习同步、混合 DPI 多屏、x86/ARM64、签名与自动更新、纯 Rust 引擎、语音输入）待用户指令后启动。"
)

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十四、工程底座（第二步）：标签页设置、自启与诊断、性能收尾、回归与从零安装实测", True),
    ("（一）主题 token 与深色模式", False),
    ("（二）设置界面重做为标签页结构", False),
    ("（三）细粒度模糊音：16 项逐条勾选", False),
    ("（四）全局快捷键扩容到 7 个动作", False),
    ("（五）开机自启、崩溃目录、诊断包与单实例", False),
    ("（六）性能收尾：librime 日志治理与冷启计时", False),
    ("（七）回归套件 131 项与截图基线", False),
    ("（八）从零安装/卸载实测：三个真问题的修复", False),
    ("（九）已知边界与小结", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.0（第 11 稿，含第二步工程底座与从零安装实测记录）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十三章沿用第 10 稿，只更新封面版本行；新增第二十四章，记录第二步工程底座——主题 token 与深色、"
            "设置界面标签页与 16 项模糊音、7 个全局热键、自启/崩溃/诊断与单实例、性能收尾、131 项回归与 12 张截图基线、从零安装/卸载实测及三处修复。"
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
