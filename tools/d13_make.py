#!/usr/bin/env python3
"""生成《Zime 输入法：架构设计与实现方案（第 13 稿）》：在第 12 稿基础上新增第二十六章
「语音输入：纯本地两档、离线语音包与云端接口预留」。

沿用克隆式生成：
  1. 打开第 12 稿，克隆既有标题/正文/表题/目录条目段落与 2/3/4 列表格；
  2. 在正文末尾追加第二十六章（含 6 张表）；
  3. 在目录末尾插入本章与小节条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 另存为桌面第 13 稿。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
SRC = DESKTOP / "Zime输入法：架构设计与实现方案（第12稿）.docx"
DST = DESKTOP / "Zime输入法：架构设计与实现方案（第13稿）.docx"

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


H1 = find_para("二十五、", "Heading 1")
H2 = find_para("（七）已知边界与小结", "Heading 2")
BODY = None
for p in reversed(paras):
    if p.text.startswith("小结：九项实机反馈全部整改"):
        BODY = p
        break
if BODY is None:
    raise SystemExit("找不到 BODY 结论段")
CAPTION = None
for p in reversed(paras):
    if p.text.startswith("表 25-4"):
        CAPTION = p
        break
if CAPTION is None:
    raise SystemExit("找不到表题")
toc1 = toc2 = None
for p in paras:
    if p.style is not None and p.style.name == "toc 1" and p.text.startswith("二十五、"):
        toc1 = p
    if p.style is not None and p.style.name == "toc 2" and p.text.startswith("（七）已知边界与小结"):
        toc2 = p
if toc1 is None or toc2 is None:
    for p in paras:
        sn = p.style.name if p.style is not None else ""
        if sn.startswith("toc") and p.text.startswith("二十五、") and toc1 is None:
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

h1("二十六、语音输入：纯本地两档、离线语音包与云端接口预留")

para(
    "语音输入是本项目用户最看重、也是技术不确定性最大的一块。第 11 稿把「像豆包」拆成三个可独立验收的维度并给了三档策略；"
    "本轮围绕四个具体问题把方案收敛到可实施：纯本地究竟能做到什么、字怎么边识别边回改、离线模型包怎么分发、没有云端服务怎么办。"
    "结论是：默认纯本地两档、语音文本走 TSF composition 承载、语义层不引入本地大模型、离线语音包分轻量包与标准包、"
    "云端增强档只留自备接口且无默认实现。本章是语音实施的准绳，与第 7 章、表 11-4 冲突处以本章为准（修订点见本章第七节）。"
)

h2("（一）定位与验收口径：舒适度与准确率分开定")
para(
    "先把两件事分开。舒适度指「边说边出字、速度、能改前面的字」这套体感，它由工程决定：首字延迟、滚字节奏、稳定前缀、"
    "松手定稿与标点，纯本地可以做到接近云端产品的体感，甚至因为省去网络往返而更稳。准确率由模型规模决定：纯本地能达到「常规场景可用」，"
    "达不到云端大模型的在线水平，这一点不能承诺也不应模糊。据公开资料，同类产品（豆包输入法）采用云端 Seed-ASR 大模型加端侧离线模型的双轨，"
    "端侧模型约 150MB 级；纯本地只能对齐它的离线档。"
)
para(
    "本地准确率的预期按场景列清楚，均需自测确认，测试集口径不同数字差异很大：第三方开源项目在朗读语料上的实测显示，2026 版流式中文模型"
    "（约 169MB）字错率 3.9%–6.2%，SenseVoice 13%–15%；另一份混语料移动端对照里 SenseVoice INT8 最好（11.24%），"
    "2025-06-30 版流式模型 13.79%；官方给 streaming-zipformer-zh-int8-2025-06-30 的 WenetSpeech meeting CER 为 7.91%；"
    "14M 参数级小模型（对应手机离线包的体积档）约 22%。据此：安静室内、普通话、日常短句精修后字错率目标 5% 上下（约 30 字错 1–2 字，可用但要顺手改）；"
    "带人名、产品名、中英混说目标 10% 以内，靠热词与替换表兜底；噪声、口音、方言不设承诺。"
)
caption("表 26-1 纯本地两档定位与延迟预期（设计目标，须在目标机型实测）")
table4([
    ["档位", "组成", "延迟预期", "适用与代价"],
    ["极速（轻量包）", "14M 级流式小模型 + 规则后处理", "首字 300–400ms；松手定稿 ≤100ms", "低配机器与随手短句；字错率明显高于标准包，是“能用”的下限"],
    ["均衡（标准包，默认）", "流式 Zipformer 2025-06-30（133MB）+ 松手整句精修（选型待实测）+ 语言层", "首字 300–500ms；松手定稿 250–500ms", "日常输入主档位；常规句字错率目标 ≤5%，专名与中英混说 ≤10%"],
])
para(
    "验收线（建议值，可调整）：自录 100 条真实句子测试集（日常、专名、中英混说各占一部分）并人工标参考文本；常规句字错率 ≤5% 才算达标，"
    "5%–8% 算勉强可用，超过 8% 语音不设为默认开启。不过线时只有两条回退路：降级为「松手后整句识别」（放弃边说边出字，准确率略高），"
    "或把语音标为实验性功能、默认关闭。明确不承诺「本地准确率等同云端大模型」，对外文案只讲离线可用、音频不出本机。"
)

h2("（二）五段链路与上屏载体：语音文本改走 TSF composition")
para(
    "第 7 章把上屏写成「短文本 SendInput 逐字符、长文本走剪贴板」，那是对已定稿文本的注入方式，不适用于语音：逐字符注入等于每个字都是已提交文本，"
    "后面的话无法更正前面听错的字。要满足「边说边出字、还能改前面的字」，语音文本必须全程待在 TSF 的未定稿组合（composition）里："
    "开始识别即创建 ITfComposition，每次识别增量用 ITfRange::SetText 重写整段或差异段，松手定稿后 EndComposition 一次提交，成为一次可撤销的编辑。"
    "组合态下划线由 ITfDisplayAttributeProvider 提供（颜色不可控）；部分终端、自绘控件、游戏不支持组合文本，降级为定稿后一次性 SendInput/剪贴板注入，"
    "不提供回改。"
)
caption("表 26-2 五段链路：组件、做法与预算")
table3([
    ["环节", "组件与做法", "预算与说明"],
    ["采集与触发", "WASAPI 共享模式事件驱动，10ms 帧，重采样 16kHz 单声道；音频设备常驻，热键只做开关；silero-vad（ONNX 约 2MB）做静音剔除与长句断句，松手为硬端点", "热键到首帧 <50ms；VAD 只负责断句与静音，不阻塞首字"],
    ["流式草稿", "sherpa-onnx（Apache-2.0，官方 Rust 绑定）加载 streaming-zipformer-zh-int8-2025-06-30（压缩包 133MB，带标点）；模型常驻内存；chunk 320ms 起，实测后可降到 160ms", "首字目标 ≤300ms，预期 300–500ms；稳态每 160–320ms 滚一次新字；官方 WenetSpeech meeting CER 7.91%，单线程 RTF 0.15"],
    ["上屏载体", "ITfComposition + ITfRange::SetText 重写差异段；稳定前缀（连续两次解码一致）锁死，尾部允许变；UI 更新节流 30–60ms 防闪烁；定稿 EndComposition 提交", "文本注入 <20ms；组合态不可用的宿主走定稿后一次性注入的降级路径"],
    ["松手精修", "整句模型再识别（SenseVoice-Small int8 或实测更优者），与流式草稿做词级 diff，只替换差异段；结果仍在 composition 内替换后提交", "定稿 250–500ms（不含 LLM）；精修模型不与草稿抢同一路径，失败则保留草稿提交"],
    ["语言层", "热词偏置（用户词表、联系人、前台应用词表）、同音替换表、数字单位规范化（ITN）、标点、可选 n-gram 重打分", "零额外延迟；词典与规则几 MB；专名与格式错误的主要收益来源"],
])
para(
    "防闪烁的规则要定死：只把连续两次一致的前缀当稳定文本锁死，尾部始终允许变动；每次只重写差异段而不是整段清空重填；"
    "渲染更新按 30–60ms 节流，解码线程与界面线程解耦。否则屏幕会持续抖动、光标跳动，体感比慢更差。"
)
para(
    "上屏载体是整套语音的地基，必须先验证再往里填模型：做一个最小探针，在记事本、浏览器、编辑器、办公文档、终端五类宿主里各跑「说一句、改两次、松手提交」，"
    "看 SetText 重写是否稳定、光标与选区是否正常、撤销是否一次生效；能通则继续，不通的宿主列入降级清单。"
)

h2("（三）语义纠错的三层与本地 LLM 的取舍")
para(
    "「通过语义更正前面错误的字」拆成三层，越往下越便宜、越可靠：声学层是松手后整句再识别一遍，修正听错字的主体；"
    "语言层是热词、同音表、数字单位、标点与 n-gram 重打分，零额外延迟、确定性高；语义层才是大模型改写。"
    "本轮讨论的结论是：语义层默认不引入本地小 LLM。"
)
caption("表 26-3 语义纠错三层与资源取舍")
table3([
    ["层", "手段", "取舍与结论"],
    ["声学层", "松手整句重识别（SenseVoice-Small int8 等，候选模型实测后定）", "200MB 级内存，与流式模型共享语音 300MB 预算；放在默认路径"],
    ["语言层", "热词偏置、同音替换表、ITN、标点、n-gram 重打分", "词典与规则几 MB、n-gram 几十 MB；放在默认路径，收益最高"],
    ["语义层", "本地小 LLM（0.6B/1.7B 量化）改写错字与标点、去口头禅", "默认不引入：权重 0.4–1.1GB、推理占 2–4 核、松手后 1–3 秒，突破内存预算且小模型纠错质量不可靠；只保留「手动润色」可选开关，用户点了才加载、用完卸载，不进 V1"],
])
para(
    "理由有两条。第一是资源账：输入法空载内存预算 ≤60MB、语音常驻 ≤300MB，再挂一个 LLM 权重 0.4–1.1GB、推理 2–4 核，"
    "待机时也占着，只为偶尔一次润色，不划算。第二是质量账：0.6B 量级模型的中文纠错会把原话改坏，误改风险高于收益，投入产出为负。"
    "同类产品的公开描述也是「第二次识别只改听错的词和标点，口语说法原样保留」——修正范围受约束、忠于原意；我们默认路径的声学层与语言层正是这个口径，"
    "不需要 LLM 来实现。"
)

h2("（四）离线语音包：轻量包与标准包")
para(
    "形态学手机输入法的离线语音包：一个 zip，内含 onnx 模型、tokens 与一份 manifest.json（模型 id、版本、体积、sha256、采样率、推荐线程数、模型目录、模型许可），"
    "安装到 `%LOCALAPPDATA%\\Zime\\voice\\models\\<id>\\`，sha256 校验通过才启用；支持删除与「导入本地 zip」。"
    "模型全部来自开源社区现成发布（sherpa-onnx 官方模型发布页），不训练、不微调；两种包同一套代码，只读 manifest，程序端不区分轻量/标准，换模型不改代码。"
)
caption("表 26-4 离线语音包规格")
table4([
    ["包", "内容与体积", "分发方式", "定位"],
    ["轻量包", "14M 级流式小模型（几十 MB 量级）+ 规则后处理，约 40–60MB", "安装包内置，装完即可用", "开箱可用、首字最快；第三方实测字错率约 22%，错字多，是能用下限"],
    ["标准包", "streaming-zipformer-zh-int8-2025-06-30（133MB）+ 整句精修模型（200MB 级，选型待实测），约 300MB 量级", "设置页一键下载（GitHub Releases / HuggingFace 直链）或导入本地 zip", "默认推荐档；常规场景接近可用，专名靠热词救"],
])
para(
    "分发原则：项目不架模型下载服务器（开源项目没有云成本与运营主体），下载直链指向模型官方发布页，失败可重试；完全断网或下载不通时用「导入本地 zip」，"
    "这是兑现纯本地承诺的唯一方式。安装包内置轻量包，使安装后开箱即有语音，安装包体积从约 50MB 涨到约 100MB；标准包留给用户按需获取。"
)
para(
    "内存控制：模型懒加载（第一次按语音热键才加载，HUD 显示「模型加载中」），闲置 5 分钟自动释放；设置里可勾「常驻内存加快首字」。"
    "热词、用户词表是独立小文件，换包不丢。工程落点：新增 `crates\\zime-voice`（采集、识别封装、热词，约 1000–1500 行 Rust），"
    "包管理模块（manifest 读写、解压、校验、删除、导入，约 300–500 行），一次性打包脚本 `tools\\make_voice_pack.py`（重打包并生成 manifest 与校验和），"
    "设置页「语音模型」卡片（约 200–300 行）；模型许可逐个核对并列入关于页第三方许可清单。"
)

h2("（五）云端增强档改为自备接口：无内置云端、无默认实现")
para(
    "项目没有云端服务，也没有运营云服务的成本与资质，因此第 11 稿的「云端增强（显式开启）」落地为：只保留 AsrBackend 接口、一个 OpenAI 兼容适配器与设置页里的配置槽位，"
    "默认 provider 为 none、不提供任何默认实现。音频出本机前必须由用户显式同意；不配置不影响纯本地两档正常使用。"
)
para(
    "适配器的现实边界要写清楚：填一个 URL 就能通只对 OpenAI 兼容的音频转写接口（POST /v1/audio/transcriptions 这一类）成立；"
    "讯飞、火山、阿里、腾讯等是各自私有协议（WebSocket 私有帧、二进制包），一个通用输入框配不出四家都通的配置，需按服务商另写适配器，后续按需增加。"
    "自建路线同样走这个适配器：在局域网带 GPU 的机器上部署带 OpenAI 兼容端点的识别服务，endpoint 填内网地址，Key 可留空。"
    "V1 云端路径只做非流式整段上传：松手后把 16kHz 单声道 PCM 编成 WAV 一次 POST，返回文本只用于整句精修；流式上云留到以后。"
)
caption("表 26-5 云端接口配置项（`%LOCALAPPDATA%\\Zime\\config.ini` 的 `[voice]` 节）")
table3([
    ["键", "含义", "约定"],
    ["cloud_provider", "服务商适配器", "默认 none；可选 openai_compatible，后续按需增加 xfyun / volcengine / custom"],
    ["cloud_endpoint", "接口地址", "如 `https://<服务地址>/v1/audio/transcriptions`；自建填内网 IP"],
    ["cloud_model", "模型名", "如 whisper-1 或自建服务声明的模型名"],
    ["cloud_api_key", "密钥", "DPAPI（CryptProtectData）用户级加密存放，不落明文；设置界面只显示尾 4 位"],
    ["cloud_agree", "上云同意开关", "默认 0；必须由用户显式置 1 才允许音频出本机"],
    ["cloud_timeout_ms", "超时", "默认 8000；超时按失败处理并保留本地草稿"],
])
para(
    "设置交互：语音页增加「云端增强（未配置）」分组——选服务商（首次只有 OpenAI 兼容接口）→ 填 endpoint、模型名、Key → 点「测试连接」（发 1 秒测试音频，返回文本即通过）→ "
    "通过后才允许打开总开关，同时提示「音频将发送到该地址，不经过 Zime 服务器」。任何下载或上云失败都不阻塞本地路径。"
)

h2("（六）实施顺序、回退与验收")
para(
    "语音实施分四步，每步有出口条件，前一步不过不进入下一步；不先做包管理界面，也不先把精修模型焊死。"
)
caption("表 26-6 语音实施四步与出口条件")
table3([
    ["步骤", "内容", "出口条件"],
    ["1 通道探针", "最小 TSF 探针：记事本、浏览器、编辑器、办公文档、终端五类宿主各跑「说一句、改两次、松手提交」", "五类宿主可用或有明确降级清单；光标/选区/撤销正常"],
    ["2 流式接入", "zime-voice 接 WASAPI + 流式模型（先轻量包），自录 100 条测试集，量首字延迟、松手延迟、字错率", "首字 ≤300ms（目标）或有结论；CER 与延迟数据入档，定 chunk 与模型选型"],
    ["3 精修与语言层", "接整句精修与词级 diff；热词、同音表、ITN、标点", "精修后常规句 CER 提升 ≥1 个点且无退化，否则只用流式；常规句目标 ≤5%"],
    ["4 包管理与云端接口", "设置页语音模型卡：下载/导入/校验/删除；[voice] 配置与 OpenAI 兼容适配器、测试连接", "导入/下载/删除/测试连接四项闭环；未配置云端时本地两档可用"],
])
para(
    "回退口径与第（一）节一致：第 2、3 步实测不到线，就退回「松手整句识别」或实验性默认关闭；通道探针不通的宿主列降级清单，不做逐应用硬适配。"
)

h2("（七）已知边界与小结")
para(
    "本章新增边界：组合态文本的颜色与下划线不可控（受 TSF 显示属性限制）；部分终端、自绘控件、游戏不支持组合态重写，只能定稿后一次性注入；"
    "低配 CPU 上流式模型可能跟不上实时，降级为整句识别；轻量包字错率高、标准包体积 300MB 级；模型下载依赖外部发布页，断网或下载不通时只能手动导入 zip；"
    "云端档无内置实现，只有用户自备第三方服务或自建才成立；不承诺本地准确率等同云端大模型。第 7 章的既有边界（管理员窗口、UILess、隐私不出网等）不变。"
)
para(
    "对前文章节的修订：第七章（三）「上屏与失败回退」的 SendInput/剪贴板路径仅作为组合态不可用宿主的降级手段，语音文本默认走 TSF composition；"
    "表 11-4 中「本地均衡 = 流式草稿 + 松手整句精修 + 小模型纠错」的小模型纠错改为语言层（热词、同音表、ITN、标点、n-gram），"
    "「云端增强」改为自备接口、无默认实现；第 7 章模型选型的流式模型更新为 streaming-zipformer-zh-int8-2025-06-30，整句精修模型选型以实测为准；"
    "资源预算沿用第 11 章口径（空载 ≤60MB、语音常驻 ≤300MB），语音包按第（四）节轻量/标准两档落地。"
)
para(
    "小结：语音输入方案定稿为纯本地两档（极速/均衡）+ 可选云端自备接口——语音文本在 TSF composition 里边识别边改写，松手整句精修加语言层纠错，"
    "不引入本地 LLM；离线语音包分轻量包（安装包内置）与标准包（设置页下载或导入），不依赖项目服务器；准确率按自建测试集验收、过线才默认开启，不过线有回退。"
    "本章只定方案，尚未写实现代码、未实测延迟与字错率；实施待第三步放行后按第（六）节顺序推进。"
)

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十六、语音输入：纯本地两档、离线语音包与云端接口预留", True),
    ("（一）定位与验收口径：舒适度与准确率分开定", False),
    ("（二）五段链路与上屏载体：语音文本改走 TSF composition", False),
    ("（三）语义纠错的三层与本地 LLM 的取舍", False),
    ("（四）离线语音包：轻量包与标准包", False),
    ("（五）云端增强档改为自备接口：无内置云端、无默认实现", False),
    ("（六）实施顺序、回退与验收", False),
    ("（七）已知边界与小结", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.0（第 13 稿，含语音输入实施方案）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十五章沿用第 12 稿，只更新封面版本行；新增第二十六章，定稿语音输入实施方案——"
            "纯本地两档（流式草稿 + 松手整句精修 + 语言层纠错）、composition 上屏、离线语音包（轻量包/标准包）、"
            "默认不引入本地 LLM、云端增强改为自备接口，并给出验收线、回退口径与四步实施顺序。"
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
