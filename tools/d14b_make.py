#!/usr/bin/env python3
"""补第 14 稿：在桌面《第14稿.docx》末尾追加第二十八章「语音输入落地（V1.2.1）」。

沿用 d14_make.py 的克隆式做法：
  1. 打开第 14 稿，克隆既有标题/正文/表题/目录条目段落与 3/4 列表格；
  2. 正文末尾追加第二十八章（7 节 + 6 张表）；
  3. 目录末尾插入本章与小节条目；
  4. 改封面「版本」行与「本稿说明」；
  5. 去重 paraId/textId 后原位保存。
"""
import copy
import pathlib

import docx
from docx.table import Table

DESKTOP = pathlib.Path.home() / "Desktop"
DOC = DESKTOP / "Zime输入法：架构设计与实现方案（第14稿）.docx"

doc = docx.Document(str(DOC))
body = doc.element.body
paras = doc.paragraphs


def find_para(prefix, style=None, last=False):
    found = None
    for p in paras:
        if style is not None:
            if p.style is None or p.style.name != style:
                continue
        if p.text.startswith(prefix):
            if not last:
                return p
            found = p
    if found is None:
        raise SystemExit(f"找不到段落：{prefix}")
    return found


H1 = find_para("二十七、", "Heading 1")
H2 = find_para("（六）已知边界与小结", "Heading 2", last=True)
BODY = find_para("小结：V1.1 修掉", None, last=True)
CAPTION = find_para("表 27-", None, last=True)
toc1 = toc2 = None
for p in paras:
    sn = p.style.name if p.style is not None else ""
    if sn.startswith("toc") and p.text.startswith("二十七、"):
        toc1 = p
    if sn.startswith("toc") and p.text.startswith("（六）已知边界与小结"):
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


T3 = next(t for t in doc.tables if len(t.columns) == 3 and len(t.rows) >= 3)
T4 = next(t for t in doc.tables if len(t.columns) == 4 and len(t.rows) >= 3)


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


def table3(rows):
    emit(new_table(T3, rows))


def table4(rows):
    emit(new_table(T4, rows))


# ---------- 内容 ----------

h1("二十八、语音输入落地（V1.2.1）：纯本地流式与精修、离线语音包、云端自备接口、VAD 与发版")

para(
    "第二十六章是方案与四步路线，本章记录落地结果：第 1~4 步（通道探针、流式接入、精修与语言层、包管理与云端自备接口）"
    "全部完成后，版本号由 `1.1.0` 升到 `1.2.1` 并重新出包 `dist\\Zime-1.2.1-setup.exe`；同时把此前列为遗留的三项一并补齐——"
    "silero-vad 接入采集链路、14M 轻量流式语音包、安装包随附语音运行库与 VAD 模型。"
    "语音的默认形态仍是纯本地：安装包不带模型，用户导入离线语音包后离线可用；云端识别可选、默认关闭、需自备 Key。"
)

h2("（一）工程结构：crates/zime-voice 与服务端会话调度")
para(
    "语音能力拆成独立库 `crates/zime-voice`，不把推理依赖塞进输入法服务主体：DLL 在运行期动态加载，"
    "缺库或模型缺失时输入法照常打字，只是语音不可用。服务端 `crates/zime-server/src/voice.rs` 负责会话调度："
    "起停、采集、流式草稿逐帧回传、松手后裁静音并送精修（或云端）、语言层整理后经 TSF composition 通道上屏。"
)
caption("表 28-1 crates/zime-voice 模块划分")
table3([
    ["模块", "职责", "要点"],
    ["ffi", "运行期动态加载 sherpa-onnx-c-api.dll 与 onnxruntime.dll", "缺库不阻塞输入法主体启动，仅语音不可用"],
    ["engine", "流式 Engine 与离线 OfflineEngine", "pick_onnx 优先取 .int8. 量化权重；离线精修包与流式包分别解析"],
    ["capture", "WASAPI 麦克风/回环采集，10 ms 一帧（16 kHz / 160 采样）", "ZIME_VOICE_LOOPBACK=1 切回环，供自动化实测使用"],
    ["resample", "设备采样率到 16 kHz 重采样", "与真实设备解耦，回环与麦克风共用同一条解码链路"],
    ["vad", "sherpa 内置 silero-vad 检测器", "threshold 0.25 / min_silence 0.5 s / min_speech 0.25 s / window 512"],
    ["text / lang", "文本整理与语言层（标点、改写、词典）", "精修结果过语言层后再上屏；词典为每行「识别结果 → 想要的结果」"],
    ["pack", "离线语音包的清单解析、SHA-256 校验、导入与生效档解析", "纯 Rust 实现哈希与清单解析，不依赖外部工具"],
    ["cloud", "OpenAI 兼容云端转写（可选）", "WinHTTP + multipart，自备地址、模型与 Key"],
])

h2("（二）会话线程模型：互斥、离线串行与闲置释放")
para(
    "语音会话是长生命周期、带音频线程回调的状态机，难点不在识别而在并发与生命周期。实现上用三个同步点把状态收拢："
    "全局会话锁 `G` 保护会话上下文；`OFFLINE_LOCK` 让离线会话串行（流式草稿退出后、精修与云端音频加工不抢同一运行时）；"
    "停止时先置 `STOPPING` 原子量，迟到的解码结果直接丢弃、不回传探针。"
    "闲置 300 s 无会话即释放流式与离线引擎（`ZIME_VOICE_IDLE_SECS` 可调，自动化用小值验证），下次使用自动重载。"
)
caption("表 28-2 并发与生命周期要点")
table3([
    ["要点", "做法", "验证"],
    ["会话互斥（G）", "会话状态由全局锁保护，VOICESTART / VOICESTOP / 解码回调串行进出", "并发起停不再交叉写状态"],
    ["离线会话串行（OFFLINE_LOCK）", "流式退出后，精修与云端音频加工共用离线会话时加锁串行", "精修与草稿不抢同一离线运行时"],
    ["停止竞态（STOPPING）", "停止置 STOPPING 原子量，迟到的解码结果直接丢弃", "第 4 步收尾时修复的竞态：快速连按不再出现旧会话定稿覆盖新会话"],
    ["闲置释放", "无会话 300 s 释放流式与离线引擎，下次使用自动重载", "闲置测试 13/13（阈值设 3 s，实测 4.0 s 释放；重载 engine ≈2.99 s、offline ≈1.05 s）"],
])

h2("（三）silero-vad 接入：只裁首尾静音，流式路径不动")
para(
    "VAD 只做一件事：松手后、送精修或云端之前，把整段录音首尾的长静音裁掉，并统计语音段时长；"
    "流式草稿仍逐帧照喂，不经过裁切，首字延迟不受影响。模型查找顺序为 `ZIME_VAD_DIR\\silero_vad.onnx` 或 `zime-server.exe` 同目录"
    "（安装包随附），`ZIME_VOICE_VAD=0/false` 可关闭，找不到模型记 `VOICE vad off: silero_vad.onnx not found` 并退回不裁。"
)
para(
    "接入时踩过的坑决定了阈值必须保守：silero 的 `detected()` 约在说话开始 0.25 s 后才置真，低声尾音又可能提前落假。"
    "最初按 200 ms 前留实测，短句开头「这份」「文静」被裁掉导致精修退步；改为前留 600 ms、后留 1000 ms，并且首尾静音各自不足 1.2 s 一律不裁、"
    "裁后不足 100 ms 或未检测到人声则原样使用整段音频，短句恢复正常（前/后裁剪均为 0），长静音录音则稳定裁掉绝大部分空白。"
)
caption("表 28-3 VAD 参数与行为")
table3([
    ["参数 / 行为", "取值", "说明"],
    ["检测器与模型", "sherpa 内置 silero-vad，silero_vad.onnx", "ZIME_VAD_DIR 或 exe 同目录查找；缺模型记 VOICE vad off 并退回不裁"],
    ["阈值 / 最短静音 / 最短语音 / 窗长 / 采样率", "0.25 / 0.5 s / 0.25 s / 512 / 16 kHz", "低阈值短窗，宁可多留语音也不误裁"],
    ["前留 / 后留", "600 ms / 1000 ms", "detected() 约晚 0.25 s 置真、尾音可能提前落假，余量给足"],
    ["最小裁剪量", "首 1.2 s（120 帧）/ 尾 1.2 s（120 帧）", "静音不足 1.2 s 不裁，短句原样送精修"],
    ["保护条件", "未检测到人声，或裁后不足 100 ms（1600 采样）", "原样使用，日志标 (no-speech, untrimmed) 或 (too short, untrimmed)"],
    ["作用范围", "仅松手后送精修/云端的整段音频", "流式草稿逐帧照喂，首字延迟不变"],
])
para(
    "日志口径：每次松手后记一行 `VOICE vad frames=<N> speech_ms=<N> lead_trim_ms=<N> tail_trim_ms=<N> used_ms=<N> (of <N>)`。"
    "实测（记事本宿主、回环采集）：3.0 s 首静音 + 2.5 s 尾静音的填充录音 `lead_trim_ms=2820 tail_trim_ms=1270 used_ms=4350 (of 8440)`，定稿「我把文件上传到GitHub上了」不变；"
    "无填充的同一句 `lead_trim_ms=0 tail_trim_ms=0 used_ms=3450 (of 3450)`，不裁。VAD 专项 11/11 通过，精修回归 26/26 保持。"
)

h2("（四）离线语音包与新增的 14M 轻量包")
para(
    "每个离线语音包是一个 zip，顶层目录为包 id，内含纯文本 `manifest.txt` 与模型文件；清单声明包 id、类别（streaming / refine）、版本、许可与逐文件大小和 SHA-256。"
    "导入时解压到 `.import-<pid>` 临时目录，逐文件核对哈希，旧目录改名为 `.old` 备份后整目录 rename 原子换位。"
    "模型根为 `%LOCALAPPDATA%\\Zime\\voice\\models`（`ZIME_VOICE_MODELS_DIR` 可覆盖），旧版直接放置的模型目录按 legacy 兼容识别（无清单、不做哈希校验，界面注明）。"
    "默认均衡档的 id 一旦就绪即生效，否则取首个完整的同类包，因此额外装 14M 轻量包不会自动替换默认档，列表里显示「已就绪」而非「生效中」。"
)
caption("表 28-4 随 V1.2.1 分发的三个离线语音包")
table4([
    ["包（zip 文件名）", "内容", "体积", "定位"],
    ["streaming-zipformer-zh-int8-2025-06-30（Zime-voicepack-streaming-2025-06-30.zip）", "流式草稿，int8 量化", "130,494,736 B（124.5 MB）", "默认均衡档：边说话边出草稿"],
    ["sense-voice-zh-en-ja-ko-yue-int8-2025-09-09（Zime-voicepack-refine-2025-09-09.zip）", "整句精修，int8 量化", "164,201,584 B（156.6 MB）", "松手后整句校正并补标点"],
    ["streaming-zipformer-zh-14M-2023-02-23（Zime-voicepack-streaming-2023-02-23.zip，V1.2.1 新增）", "流式草稿，14M int8 + tokens.txt", "21,144,559 B（20.2 MB）", "轻量备选：Apache-2.0，官方示例集字错率约 11.23%，定位低配/下载受限场景，不自动替换默认档"],
])
para(
    "14M 轻量包只取上游 `sherpa-onnx-streaming-zipformer-zh-14M-2023-02-23` 的 int8 权重与 tokens.txt（解包后 25,354,625 B，zip 的 SHA-256 为 `179026ea…c1aa`），"
    "经服务端 `VPACKIMPORT` 实机导入成功（0.5 s，返回 `OK vpackimport streaming-zipformer-zh-14M-2023-02-23 streaming 25355231`），`VPACKLIST` 显示三包并存且默认均衡档仍为生效档；"
    "导入/校验/回滚专项 18/18 通过。"
)

h2("（五）云端识别自备接口与门禁")
para(
    "按第二十六章的取舍，不做内置云端也不提供默认实现：`voice_provider` 默认 `none`，`cloud_agree` 默认 0，"
    "用户填写地址、模型与 Key 并勾选同意后，松手时整句音频才会以 OpenAI 兼容的 multipart 请求发到 `{base_url}/audio/transcriptions`。"
    "Key 用 Windows DPAPI 加密后以十六进制写入配置，界面与日志只暴露「是否已设置」（`voice_key_set`），不回显明文。"
    "云端成功则跳过本地精修；失败、返回空或未配置则回退本地精修，不阻塞出字。"
)
caption("表 28-5 云端自备接口要点")
table3([
    ["项", "约定", "说明"],
    ["默认状态", "voice_provider=none，cloud_agree=0", "默认纯本地；未勾选同意前不发送任何请求，测试连接同样拒绝并说明原因"],
    ["接口形态", "OpenAI 兼容 POST {base_url}/audio/transcriptions，multipart", "地址、模型、Key 均由用户自备；无内置云端、无默认实现"],
    ["Key 存储", "DPAPI 加密后以十六进制存配置", "界面与日志只显示 voice_key_set，不落明文"],
    ["传输", "WinHTTP；本机地址直连，其余走系统代理", "User-Agent 取自编译期版本（Zime/1.2.1），不再写死"],
    ["回退", "云端失败、空结果或未配置 → 本地精修；成功 → 跳过本地精修", "云端只是可选项，失败不影响出字"],
])

h2("（六）协议 v5、设置页与回归套件")
para(
    "协议仍是 v5 并做了向后兼容的扩展：新增会话类命令 `VOICESTART / VOICESTOP / VSTATE` 与语音文本 `VOICE / VOICEGET / VOICEACK`（语音文本走 TSF composition 通道上屏），"
    "包管理 `VPACKLIST / VPACKDIR / VPACKIMPORT / VTESTCLOUD`，配置类 `SET voice_provider|voice_base_url|voice_model|voice_key|cloud_agree`；"
    "`CONF` 追加 `voice_provider / voice_base_url / voice_model / voice_key_set / cloud_agree` 五个字段供设置界面回填。"
    "设置界面由四标签扩为五标签，新增「语音」页，两张卡片：语音模型（导入语音包、刷新、打开模型目录与用户词典）与云端识别（可选，默认关闭）。"
)
para(
    "回归套件扩到 186 项：新增 `voice` 段 20 项（字段一致性、SET 往返、Key 只写不回读、未同意时 `VTESTCLOUD` 拒绝），设置自检同步覆盖新字段；"
    "UI 截图基线重建为 14 张（候选窗 2 + 状态栏 2 + 设置五标签×浅深 10）。注意：「语音」页基线录于干净安装态（未装任何语音包，显示「尚未安装任何语音模型」），"
    "开发机挂着模型目录跑回归时应以空模型根启动服务（`ZIME_MODELS_ROOT_OVERRIDE=<空目录>`），否则该页两帧会因模型列表不同而对比失败，其余不受影响。"
)
caption("表 28-6 语音相关测试与结果")
table3([
    ["测试", "覆盖内容", "结果"],
    ["cargo test -p zime-voice -p zime-server", "语音库（VAD/语言层/包/云端）单测 + 服务端单测", "14 + 14 全过"],
    ["target/step4_vad.py", "长静音裁首尾且定稿不变、短静音不裁", "11/11"],
    ["tools/voice_step3.py", "精修与语言层（标点、改写、词典、CER）", "26/26"],
    ["target/step4_t3.py", "云端自备接口（mock 服务）与门禁", "49/49"],
    ["target/step4_t4.py", "闲置释放与自动重载", "13/13"],
    ["tools/voice_step2.py notepad", "流式草稿 → 松手精修 → 上屏（记事本宿主）", "16/16"],
    ["tools/regress.py", "协议 v5 / 配置 / 模糊音 / 热键 / 自检 / UI 基线 14 张", "186/186"],
])

h2("（七）V1.2.1 发版、安装包复验与已知边界")
para(
    "版本号仍以根 `Cargo.toml` 为唯一真源：本轮 `1.1.0 → 1.2.1`（出包即升版本，安装包随版本号重打），按 `display_version_of` 规则显示 `V1.2.1`，"
    "握手为 `OK 5 zime-server-1.2.1`，安装包 `dist\\Zime-1.2.1-setup.exe`（64,077,763 B，约 61.1 MB），载荷 `payload-1.2.1.zip`（63,444,911 B）。"
    "载荷由 6 个程序文件 + rime 数据 + 本轮新增的语音运行库与 VAD 模型组成：`sherpa-onnx-c-api.dll`、`onnxruntime.dll`、`onnxruntime_providers_shared.dll` 与 `silero_vad.onnx` 直接放在安装目录（与 `zime-server.exe` 同目录）。"
    "服务端的 `lib_dir()` 未设 `ZIME_VOICE_LIB` 时取 exe 所在目录，`vad_model_file()` 也把 exe 同目录作为候选，因此安装版无需任何语音环境变量即可找到运行库与 VAD 模型；离线识别模型仍不随包分发，由用户按需导入。"
)
para(
    "静默覆盖安装复验（`Zime-1.2.1-setup.exe /S`，安装到 `C:\\Program Files\\Zime`）：212 个文件、161.3 MB；卸载项 `DisplayVersion=1.2.1`；"
    "重启服务后 `HELLO 5` 返回 `OK 5 zime-server-1.2.1`；`zime-settings --check` 输出含五个语音字段；全量回归 186/186 PASS（干净安装态基线与 12 张一致）；"
    "进一步以安装版服务端（不设 `ZIME_VOICE_LIB`/`ZIME_VAD_DIR`，仅给模型根、词典与回环开关）跑 `step4_vad.py`，11/11 通过，证明随包运行的 `sherpa-onnx-c-api.dll` 与 `silero_vad.onnx` 被正确加载。"
)
para(
    "已知边界：① 测试机无真实麦克风设备，采集链路实测走 WASAPI 回环，真实麦克风下的电平、回声与噪声表现待有设备时复验；"
    "② 语音文本上屏依赖 TSF composition 通道，已支持记事本等常规 EDIT/RichEdit 宿主，Word 与 Windows Terminal 的降级注入路径未实现（回退原文上屏）；"
    "③ 云端识别只与本地 mock 服务对通，未对公网真实服务做过端到端联调；"
    "④ 14M 轻量包体积小但字错率明显高于默认均衡档，只作低配或下载受限时的备选；"
    "⑤ 离线模型不随安装包分发，导入仍需用户手动放置 zip 或在设置页导入。"
)
para(
    "小结：语音输入四步全部落地并纳入 V1.2.1 正式安装包——流式草稿 + 整句精修 + 语言层的纯本地主链路、可校验可回滚的离线语音包管理（含 14M 轻量包）、"
    "默认关闭且需明示同意的云端自备接口、只裁首尾静音的 silero-vad，以及运行期随包可用的运行库与 VAD 模型；"
    "单测 14+14、VAD 11/11、精修 26/26、云端 49/49、闲置 13/13、流式 16/16、回归 186/186，安装版复验口径以本章为准。"
)

# ---------- 目录条目 ----------
toc_anchor = toc2._p
entries = [
    ("二十八、语音输入落地（V1.2.1）：纯本地流式与精修、离线语音包、云端自备接口、VAD 与发版", True),
    ("（一）工程结构：crates/zime-voice 与服务端会话调度", False),
    ("（二）会话线程模型：互斥、离线串行与闲置释放", False),
    ("（三）silero-vad 接入：只裁首尾静音，流式路径不动", False),
    ("（四）离线语音包与新增的 14M 轻量包", False),
    ("（五）云端识别自备接口与门禁", False),
    ("（六）协议 v5、设置页与回归套件", False),
    ("（七）V1.2.1 发版、安装包复验与已知边界", False),
]
for title, is_h1 in entries:
    el = new_toc(toc1 if is_h1 else toc2, title)
    toc_anchor.addnext(el)
    toc_anchor = el

# ---------- 封面 ----------
for p in doc.paragraphs[:8]:
    if p.text.startswith("版本："):
        p.runs[0].text = "版本：V1.2.1（第 14 稿，含 V1.1 五项整改与 V1.2.1 语音输入落地记录）"
    if p.text.startswith("本稿说明："):
        p.runs[0].text = (
            "本稿说明：前二十七章沿用第 13 稿的正文结构（第二十七章为 V1.1 整改记录）；本稿新增第二十八章，记录语音输入第 1~4 步落地与 V1.2.1 发版——"
            "crates/zime-voice 模块划分与服务端会话调度、并发与闲置释放、silero-vad 只裁首尾静音的参数与踩坑、"
            "三个离线语音包（含 14M 轻量包）、云端自备接口与门禁、协议 v5 与五标签设置页、186 项回归与安装包复验结果。"
        )

# ---------- 清掉克隆带来的重复 paraId / textId ----------
W14 = "{http://schemas.microsoft.com/office/word/2010/wordml}"
for el in body.iter():
    for attr in (W14 + "paraId", W14 + "textId"):
        if attr in el.attrib:
            del el.attrib[attr]

doc.save(str(DOC))
print("已更新：", DOC, DOC.stat().st_size, "B")
print("段落", len(doc.paragraphs), "表格", len(doc.tables))
heads = [p.text[:30] for p in doc.paragraphs if p.style is not None and p.style.name.startswith("Heading")]
print("末 3 标题:", heads[-3:])
tocs = [p.text[:30] for p in doc.paragraphs if p.style is not None and p.style.name.startswith("toc")]
print("末 2 目录:", tocs[-2:])
for i, p in enumerate(doc.paragraphs[:8]):
    if p.text.startswith(("版本：", "本稿说明：")):
        print(i, p.text[:90])
