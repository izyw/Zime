# Zime 输入法 V1.2.7

纯 Rust 编写的 Windows 中文输入法（GPLv3 开源，仓库 <https://github.com/izyw/zime>）：TSF 外壳（薄 DLL） + 独立服务进程（Rime 引擎 / 候选窗 / 语音引擎） + iced 设置界面，
词库采用雾凇拼音（rime-ice），支持全拼与三套双拼（自然码 / 微软 / 小鹤），并支持纯本地语音输入（可选自备云端接口）。

```
宿主(记事本、浏览器…) ──加载──> zime_tsf_probe.dll（薄壳：TSF 接入、预编辑虚线下划线、管道客户端、鼠标点选回传）
                                      │ 命名管道 \\.\pipe\zime-server （文本行协议 v5，HELLO 版本握手）
                                      ▼
                                zime-server.exe（librime 引擎、候选窗 GDI 自绘、配置落盘、日志）
                                      │  ▲                        ▲
                   调用 zime-voice ───┘  └─── 配置/语音包命令 ─── zime-settings.exe
                （sherpa-onnx 流式+精修离线识别、                         （iced 设置界面：常用 / 外观 /
                 WASAPI 采集、语言层、云端适配器）                          快捷键 / 语音 / 词库 / 更新 / 关于 七个标签页）
```

## 功能一览

- **输入方案**：全拼（雾凇拼音 rime-ice）、双拼·自然码、双拼·微软、双拼·小鹤，设置界面一键切换、即时生效、记住选择
- **模糊音**（仅全拼，8 个对称项单向勾选，勾一次双向生效）：zh=z、ch=c、sh=s、n=l、f=h、an=ang、en=eng、in=ing；勾选项写入 Rime `speller/algebra` 全量补丁（保留超级简拼/自动纠错等原有规则），子进程完整部署后生效。旧配置的单向细项与旧档位（zcs / nl / fh / ng）继续兼容并自动映射
- **符号候选**：输入 `yinhao` → `“” “ ”`，`si` → `4️⃣ ④ ❹`，`guikeyinhao` → `〔〕 「」 『』` 等 47 组（引号、数字序号、数学标点、箭头星形表情），服务层精确注入、排在最前（最多 3 条）
- **Emoji 候选**：可开关（设置界面「显示 Emoji 候选」）；候选栏里的 Emoji 经 DirectWrite + Direct2D 彩色字体路径渲染（支持 ZWJ 组合如 🙆‍♂️、变体选择符 ❤️、键帽与符号），不再显示为乱码/方框
- **候选窗**：微信式浅色卡片——纯白无描边、Win11 由 DWM 做原生圆角 + 柔和投影（四角按 alpha 抗锯齿），选中项为品牌蓝 `#2C6BEA`（可改）圆角胶囊、序号紧贴正文；右侧 `‹ ›` 翻页指示；定位与越界保护按光标所在显示器的可用工作区（扣任务栏）计算，候选窗始终跟随输入光标正下方（连续输入每个字母都重新定位，探针/服务端/窗口三层防护避免退化到屏幕左上角）；支持横排/竖排、鼠标滚轮翻页
- **候选窗外观定制**：字号（小 17 / 标准 21 / 大 25 / 特大 29，连续范围 15–32 px）、字重（常规 400 / 中黑 500 / 半粗 600 / 粗体 700）、候选背景色（自动 + 25 种预设）、候选文字颜色（自动 + 15 种预设）、首选字背景色（自动/品牌蓝 + 24 种预设，自定义色值保留为「自定义 · #RRGGBB」）均可单独设置并落盘；文字保持「自动」时按背景明暗自动配深色/浅色字，首选字文字随首选底色明暗自动切深/白字，序号、悬停与翻页箭头随背景/文字派生；「外观」页顶部有实时预览条
- **状态栏**：随输入法激活自动显隐的置顶小窗——当前台窗口所在进程正在用 Zime（探针 Activate 上报、服务按前台进程匹配）才显示；切到其他输入法、其他应用或桌面自动隐藏，切回 Zime 自动恢复；用热键手动隐藏后保持隐藏，直到再按一次热键。不随光标/候选窗移动，可鼠标拖动并记住位置；左键切中/英、半/全角、中/英文标点、简/繁，右键菜单含方案/竖排/每页候选数/关于/设置；微信式白底圆角胶囊（240×40）：左侧品牌蓝 Z 标，四枚线性开关（中/半/。，/简）横排无分隔线，关闭态中性灰字灰图标、开启态品牌蓝字/图标、悬停浅灰胶囊底；右侧为麦克风按钮（同款悬停/语音中淡品牌蓝底 + 品牌蓝图标）（点击开始语音输入、再点结束提交，录音中亮品牌蓝并同步反映热键会话状态；点它不抢前台焦点；不受热键模式影响），汉字由 DirectWrite 700 字重居中渲染，中英文标点按钮为自绘「空心环 + 收尖逗号尾巴」图标，麦克风按钮为自绘「话筒头 + U 形支架 + 底座」线条图标。半/全角开关会把上屏的 ASCII 字母数字与标点转成全角（空格→全角空格，键帽表情如 `4️⃣` 保持原样）
- **全局快捷键**（8 个动作，设置界面可逐个开关、可改键，即录即用）：框选截图到剪贴板（`Ctrl+Alt+A`，默认开）、简/繁切换（`Ctrl+Shift+F`，默认开）、中/英切换（`Ctrl+Alt+E`）、半角/全角切换（`Ctrl+Alt+F`）、中/英标点切换（`Ctrl+Alt+H`）、显示/隐藏状态栏（`Ctrl+Alt+B`）、打开 Zime 设置（`Ctrl+Alt+S`）、语音输入（`Ctrl+Alt+V`，默认关；触发方式在设置「快捷键」页「语音模式」下拉切换：`hold` 按住说话、松手结束（默认），或 `toggle` 按一下开始、再按一下结束；两种模式都支持按 `Esc` 取消）。组合被别的程序占用会当场提示并保持原键
- **语音输入（纯本地，离线）**：按住语音热键（`Ctrl+Alt+V`，默认关闭，在「快捷键」页开启或改键）说话，草稿以虚线下划线的预编辑形式随说随改（当前唯一档位 X-ASR 480ms 流式 Zipformer 中英混说带标点 int8），松手后由流式定稿文本再过语言层直接提交（自带 0.6 秒尾静音补齐，修复句尾掉字）；若曾手动安装并选用精修模型（SenseVoice-Small 等 `kind=refine` 包），松手后仍会经整句精修再提交；`Esc` 或松开前取消则丢弃草稿。精修后再过语言层：中英之间多余空格消除、品牌/缩写/英文词大小写规范化（`github → GitHub`、`ppt → PPT`）、用户同音替换表 `%LOCALAPPDATA%\Zime\voice\lexicon.tsv`（首次在设置页点「打开用户词典」自动写模板）。松手后送精修（或云端）之前，用 sherpa 内置 silero-vad 裁掉首尾长静音：只裁首/尾静音各自 ≥1.2 秒的段落（前留 0.6 秒、后留 1.0 秒），短静音原样送精修，流式草稿逐帧照喂不受影响；`silero_vad.onnx` 随安装包放在安装目录，`ZIME_VOICE_VAD=0` 可关闭。模型懒加载、闲置 300 秒自动释放（`ZIME_VOICE_IDLE_SECS` 可覆盖），下次说话自动重载
- **离线语音包管理（模型不随安装包分发）**：设置「语音」页「下载语音包…」从配置的下载地址下载（或「从本地文件安装…」选一个本地 zip）（当前单档：X-ASR 480ms 流式高精模型 `Zime-voicepack-streaming-2026-06-05.zip`，约 131.7MB，内置默认下载地址指向项目 GitHub Releases 的 `voicepack-2026-06-05` 发布；下载先直连、失败自动回退系统代理，中途断开按已下载字节续传重试），后台解包到临时目录、按 `manifest.txt` 逐文件核对字节数与 SHA-256、全部通过后才原子换位到模型根 `%LOCALAPPDATA%\Zime\voice\models\<id>\`；坏包（校验不符、缺清单、路径穿越、文件缺失）一律拒绝且不留残留。旧版没有 `manifest.txt` 的模型目录继续兼容（列表标「旧版目录（未做 SHA-256 校验）」）。清单格式与打包工具见 `tools\make_voice_pack.py`
- **云端识别（可选，默认关闭，自备 Key）**：「语音」页「云端识别（可选）」卡可把供应商选为「OpenAI 兼容接口」，填接口地址（如 `https://api.openai.com/v1`）、模型名、API Key（DPAPI 加密存盘，界面/日志/配置明文均不出现，可一键清除），并**单独勾选**「同意发送音频到云端」（默认不勾）。只有供应商为 OpenAI 兼容 **且** 已勾选同意时，松手才把整句 16k PCM 以 WAV 发往 `POST {接口地址}/audio/transcriptions`；返回非空则再过语言层并跳过本地精修，失败 / 空文本 / 未配置一律回退本地精修。未勾选同意时任何云端请求（含「测试连接」）都不会发出
- **词库与学习同步（纯本地）**：内置主词库（雾凇拼音 `rime_ice` + 内置增强词库 `zime_extra` / `zime_extra_pin`，实测约 187 万条）之外，上屏时选过的词会按使用次数记进个人词库（librime 用户词典，LevelDB + 纯文本快照）；设置「词库」页可看主词库/用户词条规模与最近学习/同步时间、浏览最近 100 条用户词并单条删除、「立即同步」、清空用户词库（二次确认，主词库不受影响）、用 TSV 导出/导入（表头 `词\t编码\t次数\t权重\t时间`，导入按「词 + 编码」合并：次数大者胜、权重与时间取大，重复导入幂等）；可关闭「用户词典学习」（写受管 patch `translator/enable_user_dict: false` 并重新部署，约 5 秒；关闭后已有用户词照常生效）；同步目录默认 `%LOCALAPPDATA%\Zime\rime\sync`，可在「词库」页改成任意绝对路径或恢复默认，Rime 用户目录固定在 `%LOCALAPPDATA%\Zime\rime\user`（首次从安装目录 `rime\user` 种子拷贝，`ZIME_RIME_USER` 可作测试隔离，多用户各自独立）。同步只在本机快照与同步目录之间做（`zime-server --sync` 子进程调 `RimeSyncUserData`），不上传任何数据、不做云端同步
- **键盘**：空格/数字选词、`-`/`=` 或 PageUp/PageDown 翻页、`Esc` 取消、`退格` 删字母、`Shift` 切中英
- **鼠标**：左键点击候选项上屏；点 `‹ ›` 或滚轮翻页
- **在线更新（设置 → 更新）**：设置界面「更新」标签页显示当前版本与更新源，点「检查更新」读取项目 GitHub Releases 最新的 `manifest.txt`（`https://github.com/izyw/zime/releases/latest/download/manifest.txt`，公开仓库无需账号）与当前版本比较；有新版时展示版本号、大小、SHA-256 与更新说明，「下载更新」经后台线程下到 `%LOCALAPPDATA%\Zime\update\`（先直连、失败自动回退系统代理，中途断开自动 Range 续传重试；校验清单大小 + SHA-256），「安装更新并重启服务」以管理员权限静默运行 `setup.exe /S /UPDATE` 覆盖安装并直接拉起新版后台服务。更新源可用 `config.ini` 的 `update_url=` 覆盖（默认内置 `DEFAULT_UPDATE_URL`，可指向自建镜像）；清单为 `key=value` 文本：`version=`、`file=`（仅文件名，与清单同目录）、可选 `url=`、`sha256=`、`size=`、`notes=`（可重复多行）
- **设置界面**：顶部七个标签页——「常用」（首启欢迎、输入方案 4 选 1、模糊音 16 项逐条勾选；不再放「输入状态」开关，中/英等状态由状态栏和快捷键直接切）、「外观」（顶部钉一条「实时预览」；「外观」卡：外观主题下拉；「候选窗口」卡：Emoji 候选勾选，以及候选排列、每页候选数（3–10）、字号、字重、候选背景色、候选文字色、首选字背景色七项统一下拉框，两列对齐、每项附色值/说明）、「快捷键」（8 个全局热键逐条开关 + 改键录制 + 语音输入热键下方的「语音模式」下拉：按住说话，松手结束 / 按一下开始，再按一下结束 + 输入时按键速查）、「语音」（「语音模型」卡：已装模型列表——类型徽章「流式/精修」、名称、体积、版本、许可、生效中/已就绪/文件不完整/旧版目录提示，以及「下载语音包…」「从本地文件安装…」「刷新列表」「打开模型目录」「打开用户词典」和模型目录/词典路径说明；「云端识别（可选）」卡：供应商、接口地址、模型名、API Key、同意发送音频勾选、「测试连接」）、「词库」（「词库与学习」卡：学习开关（走草稿，点「应用」生效）、主词库/用户词条规模、最近学习与同步时间、同步目录 +「更改目录…」「恢复默认」、用户目录与快照路径；「用户词条」卡：最近使用前 100 条（词 / 编码 / 用过次数 / 删除）、「立即同步」「导入 TSV…」「导出 TSV…」「打开目录」「刷新」、「清空用户词库…」二次确认，操作结果就地显示）、「更新」（当前版本 + 检查更新 + 发现新版面板：更新说明、安装包大小与校验值、下载进度、安装并重启服务）、「关于」（版本/许可/引擎/64 位宿主说明/自启说明 + 诊断：导出诊断包、打开配置/日志/崩溃目录）；草稿式交互，底部「恢复默认（弱化文字按钮）/ 取消 / 应用（有改动才可点）/ 确定（品牌蓝主按钮）」
- **设置窗口与图标**：`zime-settings.exe` 以 GUI 子系统编译（打开设置不再闪黑框，服务端与安装器也用 `CREATE_NO_WINDOW` 拉起），内嵌 9 个尺寸的应用图标（蓝底白 Z）；窗口标题栏、开始菜单/桌面快捷方式、卸载项与任务栏输入法指示器共用同一来源
- **主题**：跟随系统 / 浅色 / 深色，覆盖候选窗、状态栏与设置界面（同一套语义 token，品牌蓝 `#2C6BEA`）
- **开机自启**：默认开启——首次启动即写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Zime`，登录后后台启动服务；设置界面不再露出该开关（需要关闭可改 `config.ini` 的 `autostart=0` 后重启服务，或卸载时自动清理）
- **崩溃与诊断**：panic 落盘 `%LOCALAPPDATA%\Zime\crashes\crash-*.txt`；设置「关于 → 导出诊断包」生成 `diag\Zime-diag-<时间戳>.zip`（配置、日志尾部、崩溃记录、系统信息）
- **单实例服务**：命名互斥量 `Local\zime-server-singleton` 防止重复拉起（自启与首次按键竞态、手动重复启动）；已有实例在跑时新实例最多等 1.5 s 后安静退出，避免两个服务抢热键、分流请求
- **配置**：`%LOCALAPPDATA%\Zime\config.ini`（开发版与安装版共用）；日志在 `%LOCALAPPDATA%\Zime\logs\`（librime 日志目录 `logs\rime\`）；用户词库数据在 `%LOCALAPPDATA%\Zime\rime\user\`（Rime 用户目录：方案补丁、`*.userdb` 本地库、`installation.yaml`），同步快照在 `%LOCALAPPDATA%\Zime\rime\sync\<installation_id>\<词典>.userdb.txt`（同步目录可在设置「词库」页改）
- **安装包**：单文件 `Zime-1.2.7-setup.exe`（约 61MB，含语音运行库 `sherpa-onnx-c-api.dll`/`onnxruntime.dll`/`onnxruntime_providers_shared.dll` 与 `silero_vad.onnx`，不含离线识别模型），双击安装，自带卸载（「设置 → 应用」里可见）；卸载时安装目录移入回收站，若被运行中的程序占用则改名为 `Zime.old.<时间戳>` 并登记为重启后删除，下次安装会自动清掉这类残留；配置、日志与用户词库（`%LOCALAPPDATA%\Zime`）卸载时保留
- **任务栏输入法指示器图标**：注册 TSF 时在 `HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID}\LanguageProfile\0x0804\{ProfileGUID}` 写入 `IconFile = …\zime-settings.exe` 与 `IconIndex = 0`（REG_DWORD）；Win11 右下角不再只显示「简体」文字，而是蓝底白 Z 的应用图标。Windows 会缓存指示器图标，安装/升级后需重启一次资源管理器或重新登录才会刷新

## 给最终用户：安装与使用

1. 双击 `Zime-1.2.7-setup.exe` → UAC 点「是」 → 回车开始安装（默认 `C:\Program Files\Zime`，可输入其它路径更换）。
2. 打开任意能打字的程序（记事本、浏览器），按 `Win+空格` 切到「Zime 输入法」。列表里若还没有，注销一次或重启电脑。
3. 输入 `nihao` → 候选栏出现，空格上屏；`-`/`=` 翻页；鼠标可点候选。状态栏只在 Zime 激活时显示，切到其他输入法会自动隐藏、切回自动恢复。
4. 开始菜单 / 桌面「Zime 输入法」打开设置：七个标签页——「常用」切输入方案、逐项勾选模糊音；「外观」用下拉框选主题，并定制候选窗的排列、每页候选数、字号、字重、候选背景色、候选文字色与首选字背景色（顶部实时预览）；「快捷键」开关或改键 8 个全局热键；「语音」下载离线语音包（或从本地 zip 安装）并可选配置自备云端接口；「词库」看主词库/个人词库规模、浏览与删除个人词条、导入/导出 TSV、立即同步、清空个人词库、开关「用户词典学习」与更改同步目录；「更新」检查新版本、下载并静默安装（自动重启服务）；「关于」看版本与导出诊断包。改动点「应用」或「确定」后立即生效（词库页的删除/导入/导出/同步/清空是即时操作，学习开关与同步目录点「应用」后生效）。
5. 卸载：设置 → 应用 → 「Zime 输入法」→ 卸载；或运行安装目录里的 `zime-setup.exe --uninstall`（静默加 `/S`，需管理员）。卸载会撤掉自启项、输入法注册与快捷方式，但**保留** `%LOCALAPPDATA%\Zime` 下的配置与日志，不需要时可手动删除。

## 仓库结构

```
zime\
├─ dev.cmd                          一键：编译 → 部署 DLL + 服务（开发期实机测试用）
├─ crates\zime-tsf-probe\           最小 TSF 文本服务（cdylib → zime_tsf_probe.dll）
├─ crates\zime-server\              服务进程：librime 引擎、候选窗、管道协议、配置、语音会话调度；dict.rs 用户词库快照/TSV/合并
├─ crates\zime-voice\               语音库：sherpa-onnx 绑定（流式 + 离线精修）、WASAPI 采集、语言层、语音包 pack.rs、云端 cloud.rs
├─ crates\zime-settings\            iced 0.14 设置界面（7 标签：常用/外观/快捷键/语音/词库/更新/关于）
├─ crates\zime-reg\                 注册/反注册公共库（HKLM CLSID、CTF Profile、输入法列表、卸载项、快捷方式）
├─ crates\zime-setup\               安装包/卸载器（读自身尾部载荷，解压 + 注册 + 预热）
├─ crates\zime-ctl\                 开发工具：install / deploy / status / selftest / e2e / logs / stop-server / uninstall
├─ crates\zime-sim\                 自动化：按键注入、读回文本、--e2e 一键验收、--shot 截图
├─ crates\zime-iced-poc\            iced 早期外观 POC（保留）
├─ tools\pack.py                    打包脚本 → dist/Zime-<ver>-setup.exe
├─ tools\optimize_rime.py           精简 rime-ice 方案的 Lua 组件（幂等，安装版/开发版通用）
├─ tools\pipe_check.py              管道冒烟脚本（HELLO/PING/CONF/CAND）
├─ tools\make_voice_pack.py         离线语音包打包器（→ dist\voice\Zime-voicepack-<id>.zip，写 manifest.txt 与 SHA-256）
├─ tools\voice_lib.py               语音实机测试公共库（管道客户端、模拟 WAV 播放、记事本宿主）
├─ tools\voice_step1.py / step2.py / step3.py   语音通道探针 / 流式接入 / 精修与语言层 实测脚本
├─ target\step5_mic.py              状态栏麦克风按钮与语音热键双模式（toggle / hold）端到端实测脚本（结果写 output\voice\step5-results.json）
├─ target\step6_dict.py             词库二期 + 学习同步端到端实测脚本（隔离 ZIME_RIME_USER，39 项）
├─ target\bar_ime_test.py           状态栏随输入法激活自动显隐验证（IMEACTIVE 协议 + 真实探针/Win+Space/Win+D，11 项）
├─ tools\rime_extra\gen_extra.py   增强词库生成/安装（zime_extra / zime_extra_pin，置顶 import_tables）
├─ tools\regress.py                 回归套件（258 项：协议/配置/在线更新/外观自定义/词库/模糊音/热键/语音字段与语音包/语音模式/云端门禁/设置自检/UI 截图基线）
├─ tools\baseline\                  截图基线（候选窗 2 张、状态栏 2 张、设置 7 标签 × 浅/深色 14 张，共 18 张）
├─ dist\voice\                      离线语音包（当前发布仅 X-ASR 480ms 单档 `Zime-voicepack-streaming-2026-06-05.zip` 约 126MB；历史三档 zip 仅留本地不入库）
├─ output\voice\                    语音各步实测报告与结果 JSON
├─ CHANGELOG.md                     版本记录（每个版本的变更）
├─ LICENSE                          GPLv3
└─ vendor\                          构建输入（rime-ice 数据、rime 依赖 DLL 等，不入库）
```

## 开发与本地部署

首次（需要管理员）：双击 `dev.cmd` → 编译并注册、部署到 `%LOCALAPPDATA%\Zime\dev\`。

日常更新：`target\debug\zime-ctl.exe deploy`（或 `dev.cmd`）：
- 先优雅停服务再替换 `zime-server.exe`（改引擎/候选窗/词表不用重启记事本）；
- `zime_tsf_probe.dll` 被占用时改名为 `zime_tsf_probe_old_<时间戳>.dll` 再放新文件；
- 核对注册表 `InprocServer32` 指向部署路径。

验收与调试：
- `zime-ctl e2e`：一键验收（快照原输入法 → `Win+Space` 切到「Zime 输入法」 → 临时记事本 → 断言预编辑/候选栏/上屏/翻页+数字选词/Esc/退格/鼠标点选/日志 → 关窗口 → 复原输入法）。
- `zime-ctl logs`（最后 25 行）/ `logs clear` / `stop-server` / `status`。
- `ZIME_PROBE_LOG=0` 或 `HKCU\Software\Zime\LogLevel=0` 关探针日志。
- `ZIME_E2E_HOLD_MS=7000 zime-sim --e2e`：停留 7 秒便于截图。
- 设置界面：`cargo run -p zime-settings`；`zime-settings --check` 打印服务状态与配置路径。
- 回归套件：`python tools\regress.py`（服务需在跑；退出码 0 = 全过；共 258 项）。覆盖协议基础与错误路径（含在线更新 `UPDATEURL/UPDATECHECK/UPDATEDOWNLOAD/UPDATEINSTALL` 与 `SET update_url` 校验）、`SET` 全部配置项往返（含自启注册表实测）、细粒度模糊音逐项效果、8 个热键的开关/改键/非法键位/真实按键触发、语音配置（`voice_provider`/`voice_base_url`/`voice_model`/`voice_key` DPAPI 不回显/`cloud_agree` 门禁、`voice_mode` 往返与非法值拒绝、`VPACKLIST`/`VPACKDIR`）、词库（`DICTINFO` 字段与规模、`DICTWORDS` 列表/截断、`DICTSYNC` 幂等、`DICTEXPORT`/`DICTIMPORT` 往返与错误路径、`DICTDEL`、`SET learn` 受管 patch 与部署校验、`SET syncdir` 相对路径拒绝/改写 `installation.yaml`/恢复默认，`restore()` 还原 `learn` 与 `syncdir`）、`zime-settings --check` 字段，以及 18 张 UI 截图基线（`PrintWindow` 抓窗口内容，浅/深色候选窗与状态栏、设置 7 个标签页 × 浅/深色）。
  `--no-ui` 跳过截图段；`--update-baseline` 重建 `tools\baseline\*.bmp`（请用**全量**跑：只跑 `--only ui --update-baseline` 录出的候选窗基线宽度 734 与全量跑时的 750 不一致，会让全量回归的 `cand_light/cand_dark` 尺寸检查失败）；`--only proto,fuzzy,dict` 只跑指定段（段名含 `voice`、`dict`）。截图逐像素对比（平均差 ≤ 3 且明显差异像素 ≤ 2%），本机实测多次运行差值为 0。
  - 18 张基线中候选窗/状态栏等 16 张与模型列表无关；`settings_{dark,light}_voice` 两张与模型根现状绑定——本机基线录于已装 `streaming-zipformer-zh-int8-2025-06-30`（旧均衡档，已安装未启用）与 `x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05`（X-ASR，使用中）时。换机器、换模型根或增删/切换语音包后这两张会对比失败，需在全量 `--update-baseline` 下按目标状态重录。
  - 「词库」页两张（`settings_{dark,light}_dict.bmp`）会随**当前用户词库状态**变化（用户词条条数、「用过 N 次」次数、最近学习/同步时间）：基线在 `learn=1`、默认同步目录、用户词条与时间戳为录制当时本机状态时录得；此后机器上学了新词、删过词或次数明显变化，在全量 `--update-baseline` 下重录即可（数字小改动实测差约 0.03 / 0.04%，仍在阈值内）。
  - 设置界面的 14 张截图不靠模拟鼠标点标签：测试时给 `zime-settings.exe` 传环境变量 `ZIME_SETTINGS_TAB=general|appearance|shortcuts|voice|dict|update|about`（内部测试接口，平时不设即默认「常用」页），各标签独立起进程、只挪窗口位置不抢前台——桌面上有别的置顶窗口在动也不会影响结果。
  - 脚本会先把 `SET page 9`、横排与 `welcome=1` 临时写进配置（全新安装默认是 `page=7`、`welcome=0` 显示首启欢迎卡），结束时由 `restore()` 还原原来的 `CONF` 行、`welcome` 行以及 `learn`、`syncdir`。
  - 截图基线是在**全新安装**（`rime\user` 无学习记录、`page=9`、跳过欢迎卡）状态下录的（语音/词库两张另行按机器状态更新，见上）；换了安装状态（如已有用户词库学习记录，候选排序会变）需重新全量 `--update-baseline`。
- 冷启动计时：`python tools\cold.py`（独立起 3 次服务，量「spawn → 管道可连接」并核对日志 `rime: engine ready … ms=`）。

## 性能实测（实机基准）

三条命令覆盖「引擎/管道」「真实按键端到端」「一键功能验收」，报告都写到 `output\perf\`：

```
target\debug\zime-bench.exe --restart "C:\Program Files\Zime\zime-server.exe" --md output\perf\protocol.md
ZIME_BENCH_TAG=mytag ZIME_BENCH_REPS=3 target\debug\zime-sim.exe --bench --md output\perf\e2e.md
target\debug\zime-sim.exe --e2e        # 13 条功能用例
```

- `zime-bench`（协议级，不碰真实宿主）：冷启动、PING/CAND/FLIP/COMMIT 延迟分布、候选完整性与分页边界、Emoji 开关往返、四套方案切换、203 条词库命中率、1500 轮压力循环（句柄/GDI/内存泄漏）、多客户端并发。
- `zime-sim --bench`（实机，SendInput + 记事本）：首字母→候选窗可见、后续字母→候选列表更新、空格→上屏/收起、0/5/10/20 ms 快速连打、24 句长文、无等待压力、9 个拼写逐页翻到底的完整性、20 条语料词库强度、`zime-server`/`notepad` 每 1000 键 CPU 与句柄/GDI 增量。
- `ZIME_PROFILE=1` 打开探针微秒级剖析：日志里追加 `prof update`（settext / attr / caret / query / total）、`prof commit`、`prof re_ret`（`RequestEditSession` 返回时刻）、`prof cb`
  （显示属性回调时刻）、`prof key`（按键到编辑会话返回）。用来判断慢在 DLL、TSF 宿主还是服务。
- `tools\optimize_rime.py`：把四套方案的 `engine` 段精简成“必要组件”（见下），幂等、可对任意 rime 数据目录执行：
  `python tools\optimize_rime.py [%LOCALAPPDATA%\Zime\dev\rime]`。
- `tools\prof_stats.py`：解析探针日志里的 `prof` 行，输出各阶段 P50/P90/P99/max（配合 `ZIME_PROFILE=1`）。

### 实测数据（本机 i9-13900H，16 逻辑核，记事本宿主，`schema=rime_ice emoji=0`）

| 指标（P50） | 优化前 | 第一轮：代码路径 | 第二轮：精简 rime 引擎 | 第三轮：窗口 GDI + 光标合并 |
|---|---:|---:|---:|---:|
| 冷启动首键 → 候选窗可见 | 142.3 ms | 129.5 ms | 99.1 ms | **96.0 ms** |
| 首字母 → 候选窗可见 | 5.237 ms | 3.330 ms | 2.411 ms | **2.204 ms** |
| 后续字母 → 候选列表更新 | 12.484 ms | 9.315 ms | 8.600 ms | **8.367 ms** |
| 空格 → 记事本上屏 | 14.243 ms | 11.467 ms | 11.061 ms | **10.902 ms** |
| 24 句长文墙钟 / 速度 | 2.78 s / 1616 字/分 | 2.17 s / 2073 | 2.36 s / 1908 | **1.84 s / 2442** |
| 协议级 CAND+COMMIT 配对 | 5.571 ms | 3.988 ms | 0.757 ms | 0.923 ms |
| 协议级 1500 轮压力循环 | 9.88 s | 6.86 s | 1.78 s | **1.85 s** |
| `zime-server` 每 1000 键 CPU | ~4620 ms | 4010 ms | 3269 ms | **3040 ms** |

三处主要优化：

1. **代码路径**：服务端 32 个命名管道工作线程 + 持久日志句柄 + 会话复用；候选窗复用自己的字体/布局/几何缓存，不再每次按键重建 `HFONT`、重设窗口位置与圆角区域；
   探针侧改持久管道连接、候选列表本地缓存（空格上屏不再多一次 `COMMIT` 往返）、`Commit` 先收起候选窗、显示属性 atom 缓存。
2. **精简 rime 引擎**：rime-ice 的四套方案在 `engine` 里挂了 12 个 Lua 组件（逐键走 Lua 虚拟机），直接调 `rime.dll` 实测
   `ProcessKey+GetContext` 从 P50 0.82 ms 降到 0.12–0.18 ms（约 4.5–7 倍）。`tools\optimize_rime.py` 只保留
   `pin_cand_filter`（常用字置顶）、`emoji`、`traditionalize`（简繁）、`uniquifier` 四个滤镜与
   `punct/script/date/custom_phrase/melt_eng/cn_en` 翻译器；69 条样本拼写比对，候选与上游几乎完全一致（差异仅时间戳与 `xuexiao` 的「学习啊」位次）。
   去掉的功能：拆字反查（`u`/`U` 前缀）、以词定字、错音提示（corrector）、自动大写、英文降权、长词优先、`lunar/uuid/unicode/number/calc/force_gc` 等 Lua 组件。
3. **窗口与光标**：候选窗把背景画刷、高亮画刷/画笔、边框画笔与序号字宽缓存成进程内对象（原实现每帧创建/销毁 5 个 GDI 对象）；
   探针把“光标移到串尾”和“取候选窗坐标”合并成一次 `range.Clone + Collapse`（原实现各做一次，合计约 0.8 ms）。

按键路径的内部账单（`ZIME_PROFILE=1` 实测，P50）：`do_edit` 总 1.33 ms（`SetText` 0.29 / 显示属性 0.01 / 光标+取位置 0.52 / 候选往返 0.46），
其上还有约 3 ms 花在 TSF/宿主内部的同步编辑会话调度里——这部分不在本 DLL 内，属于 TSF `TF_ES_SYNC` 的固有成本。

## 协议 v5

文本行，UTF-8，空格分隔，字符串 hex 编码：

| 请求 | 响应 | 说明 |
|---|---|---|
| `HELLO <ver>` | `OK 5 zime-server-1.2.7` / `ERR version expect 5` | 握手（`1.2.7` 为当前产品版本 `zime_reg::display_version()`） |
| `PING` | `PONG` | 存活检查 |
| `CAND <hex拼写> <x> <y> <sink句柄>` | `LIST <n> <hex1> …` | 算候选并弹候选窗；sink 是探针 message-only 窗口 |
| `FLIP <1\|-1>` | `LIST …` | 翻页并刷新候选窗 |
| `HIDE` | `OK` | 收起候选窗 |
| `IMEACTIVE <0\|1> <pid> <tid>` | `OK imeactive <0\|1>` | 探针上报 Zime 在某宿主进程/线程的激活态（Activate/OnSetFocus=1、Deactivate=0）；服务记录激活宿主，按「前台窗口所在进程是否在集合里」自动显示/隐藏状态栏（手动热键隐藏优先，切回不自动恢复），响应里的 0/1 为当前是否显示 |
| `COMMIT <hex拼写> [序号]` | `TEXT <hex> [REM <hex剩余拼写>]` | 取第 N 个候选上屏（首页前若干条是符号候选，下标自动换算；全角开启时此处做 ASCII→全角）；多音节词只选其中一段（部分提交）时追加 `REM <hex剩余拼写>`，探针保留剩余组合继续候选 |
| `PUNCT <keysym>` | `TEXT <hex>` / `NONE` | 标点键经 librime `punct_translator` 映射为中文标点（`NONE` = 英文标点透传原键）；全角开启时结果再做全角映射 |
| `CONF` | `CONF schema=<id> emoji=<0\|1> layout=<horizontal\|vertical> page=<n> fuzzy=<csv> theme=<auto\|light\|dark> fontsize=<15–32> fontweight=<400\|500\|600\|700> cand_bg=<auto\|#RRGGBB> cand_text=<auto\|#RRGGBB> cand_hl=<auto\|#RRGGBB> autostart=<0\|1> hot_<id>=<0\|1> hot_<id>_key=<规范键位> … voice_provider=<none\|openai> voice_base_url=<hex\|-> voice_model=<hex\|-> voice_key_set=<0\|1> cloud_agree=<0\|1> voice_mode=<hold\|toggle> learn=<0\|1> syncdir=<hex\|-> update_url=<hex\|->` | 当前配置快照；`<id>` 共 8 个：`shot/trad/ascii/full/punct/bar/settings/voice`；`voice_key` 只回是否已设置（`voice_key_set`），永不回显明文或密文；`syncdir` 未设置（用默认目录）时为 `-`；`update_url` 为空（用内置默认更新源）时为 `-` |
| `STAT` | `STAT ascii=<0\|1> full=<0\|1> punct=<0\|1> trad=<0\|1>` | 四个输入状态开关 |
| `SET schema <id>` | `OK schema <id>` / `ERR schema <id>` | 切换方案并落盘（仅接受 `rime_ice/double_pinyin/double_pinyin_mspy/double_pinyin_flypy`，未知 id 拒绝）；切换后按配置重灌 emoji 与四项输入状态 |
| `SET emoji <0\|1>` | `OK emoji <0\|1>` | 开关 Emoji 并落盘 |
| `SET ascii\|full\|punct\|trad <0\|1>` | `STAT …` | 四项输入状态：改 rime option + 落盘，返回最新状态 |
| `SET layout <horizontal\|vertical>` | `OK layout <…>` | 候选横排/竖排并落盘 |
| `SET page <n>` | `OK page <n>` / `ERR page …` | 每页候选数：写 patch + 对齐产物 + 重载引擎 |
| `SET fuzzy <细项 csv\|旧档位\|空>` | `OK fuzzy <csv>` / `ERR fuzzy …` | 模糊音：细项 16 个（`zh-z,ch-c,sh-s,z-zh,c-ch,s-sh,n-l,l-n,f-h,h-f,an-ang,ang-an,en-eng,eng-en,in-ing,ing-in`），兼容旧档位 `zcs/nl/fh/ng`；未知代码忽略；重写方案代数补丁 → `--deploy` 子进程全量部署 → 重载（仅全拼） |
| `SET hot_<id> <0\|1>` | `OK hot_<id> <0\|1>` / `ERR hotkey busy` | 全局热键开关：落盘并热注册/注销；被占用则回滚旧值 |
| `SET hot_<id>_key <规范键位>` | `OK hot_<id>_key <规范键位>` / `ERR hotkey badspec\|busy` | 改键：如 `ctrl+alt+a`、`shift+f8`（至少一个修饰键 + 一个主键）；成功才落盘，占用则回滚重新注册旧键位 |
| `SET theme <auto\|light\|dark>` | `OK theme <…>` / `ERR theme …` | 主题：候选窗/状态栏/设置界面立即换肤并落盘 |
| `SET fontsize <15–32>` | `OK fontsize <n>` / `ERR fontsize range` | 候选窗字号（px）：候选窗立即重排重绘并落盘 |
| `SET fontweight <400\|500\|600\|700>` | `OK fontweight <n>` / `ERR fontweight range` | 候选窗字重：非四档取值拒绝，成功即重绘并落盘 |
| `SET cand_bg <auto\|#RRGGBB>` | `OK cand_bg <auto\|#RRGGBB>` / `ERR cand_bg color` | 候选背景色：`auto` 跟随主题，否则覆盖底色并派生序号/悬停/箭头色；落盘并即时重绘 |
| `SET cand_text <auto\|#RRGGBB>` | `OK cand_text <auto\|#RRGGBB>` / `ERR cand_text color` | 候选文字颜色：`auto` 按背景明暗自动配深/浅字；落盘并即时重绘 |
| `SET cand_hl <auto\|#RRGGBB>` | `OK cand_hl <auto\|#RRGGBB>` / `ERR cand_hl color` | 首选字（选中项）背景色：`auto` 用默认品牌蓝 `#2C6BEA`；选中文字按底色亮度自动切深/白字；落盘并即时重绘 |
| `SET autostart <0\|1>` | `OK autostart <0\|1>` / `ERR autostart failed` | 写入/删除 `HKCU\…\Run\Zime`，成功才落盘 |
| `SET voice_provider <none\|openai>` | `OK voice_provider <…>` / `ERR voice_provider` | 云端识别供应商，默认 `none`（不联网） |
| `SET voice_base_url <hex\|->` | `OK voice_base_url <hex\|->` / `ERR voice_url` | 云端接口地址；非空须 `http(s)://` 开头，`-` 清空 |
| `SET voice_model <hex\|->` | `OK voice_model <hex\|->` | 云端模型名（如 `whisper-1`），`-` 清空 |
| `SET voice_key <hex明文\|->` | `OK voice_key set` / `OK voice_key cleared` / `ERR voice_key dpapi` | API Key：DPAPI（当前用户）加密后以 hex 存盘；日志与回包永不回显；`-` 清除 |
| `SET cloud_agree <0\|1>` | `OK cloud_agree <0\|1>` | 是否同意发送音频到云端（默认 0）；为 0 时任何云端请求都不发出 |
| `SET voice_mode <hold\|toggle>` | `OK voice_mode <…>` / `ERR voice_mode` | 语音热键触发方式（大小写不敏感，其他值拒绝并保持原值）：`hold` 按住说话、松手结束（默认），`toggle` 按一下开始、再按一下结束；落盘并即时生效；状态栏麦克风按钮始终为点击切换 |
| `SET learn <0\|1>` | `OK learn <0\|1>` / `ERR learn <hex原因>` | 用户词典学习开关（默认 1）：写受管 patch `translator/enable_user_dict: false`（关闭时）→ 子进程部署（约 5.6 s）→ 重载引擎并核验 build 产物；失败回滚旧值并返回原因；成功才落盘 `config.ini` |
| `SET syncdir <hex绝对路径\|->` | `OK syncdir <hex生效目录>` / `ERR syncdir absolute` | 用户词库同步目录：非空须为绝对路径，`-` 恢复默认 `%LOCALAPPDATA%\Zime\rime\sync`；落盘并改写 `installation.yaml` 的 `sync_dir`、建目录 |
| `SET update_url <hex http(s)地址\|->` | `OK update_url <hex\|->` / `ERR update_url` | 在线更新清单地址：非空须 `http://` 或 `https://` 开头（其他如 `ftp://` 拒绝），`-` 恢复内置默认；成功才落盘 `config.ini` |
| `VPACKLIST` | `OK vpack <n> id <kind> <bytes> <ok> <hasman> <active> <hexname> <hexver> <hexlic> <hexproblems> …` | 已装离线语音包列表；每包 10 字段：id、kind（`streaming`/`refine`）、字节数、完整性（0/1）、有无清单、生效中（1 流式 / 2 精修 / 0 未启用）、hex 编码的名称/版本/许可/问题列表 |
| `VPACKDIR` | `OK vpackdir <hex>` | 模型根目录（`%LOCALAPPDATA%\Zime\voice\models`，可被 `ZIME_VOICE_MODELS_DIR` 覆盖） |
| `VPACKIMPORT <hex zip路径>` | `OK vpackimport <id> <kind> <bytes>` / `ERR vpack <hex原因>` | 校验并安装语音包：系统 `tar.exe` 解到 `.import-<pid>` → 逐文件核对大小与 SHA-256 → 旧目录改名备份 → 原子换位 → 清理；失败不留残留 |
| `VPACKURL` | `OK vpackurl <hex url\|->` | 语音包下载地址：config.ini 的 `vpack_url` 优先，其次编译期 `DEFAULT_VPACK_URL`（单档 X-ASR 480ms 流式包，GitHub Releases：`https://github.com/izyw/zime/releases/download/voicepack-2026-06-05/Zime-voicepack-streaming-2026-06-05.zip`） |
| `VPACKDOWNLOAD <hex url>` | `OK vpackdownload started` / `ERR busy\|badarg` | 后台线程 HTTP(S) 下载 zip（WinHTTP 先直连、失败回退系统代理，自动跟随重定向，断流按已落盘字节 Range 续传重试；直连本机实测约 2 MB/s）到 `%LOCALAPPDATA%\Zime\voice\downloads\` → `import_pack` 校验安装 → 删临时包 |
| `VPACKSTATUS` | `OK vpackstatus <0空闲\|1下载中\|2完成\|3失败> <已下载字节> <hex 提示>` | 语音包下载进度/结果（设置页「下载语音包…」轮询显示） |
| `VPACKTIERS` | `OK vpacktiers <n> <key> <hexurl> <hexid> <hexkind> <hexname> <hexdesc> <bytes> …` | 可用语音包档位与下载地址；当前 1 档：`xasr`（X-ASR 480ms 流式高精模型，约 131.7MB） |
| `UPDATEURL` | `OK updateurl <hex url>` | 当前生效的更新清单地址（`config.ini` `update_url` 优先，否则内置默认 `https://github.com/izyw/zime/releases/latest/download/manifest.txt`） |
| `UPDATECHECK` | `OK updatecheck <0\|1> latest=<ver> size=<n> sha256=<hex> notes=<hex>` / `ERR updatecheck <hex原因>` | 拉取更新清单并与当前版本比较（首字段 1 = 有更新版本、0 = 已是最新）；`notes` 为多行说明按 `\n` 连接的 hex；网络失败/清单格式错/缺 `version` 或 `file` 报错 |
| `UPDATEDOWNLOAD` | `OK updatedownload started` / `ERR updatedownload <hex原因>` | 后台线程下载已发现的新版安装包到 `%LOCALAPPDATA%\Zime\update\<file>`，边下边报进度，完成后校验清单 `size` 与 `sha256` |
| `UPDATESTATUS` | `OK updatestatus <0空闲\|1下载中\|2已校验\|3失败> <已下载> <总大小> <0\|1有更新> <latest\|-> <hex 提示>` | 更新下载状态（设置页「更新」轮询）；仅状态 2 才允许安装 |
| `UPDATEINSTALL` | `OK updateinstall started <ver>` / `ERR updateinstall <hex原因>` | 再次校验已下载包的 SHA-256，通过后以管理员权限（UAC 提权）运行 `setup.exe /S /UPDATE` 静默覆盖安装，完成后安装器直接拉起新版 `zime-server.exe` |
| `VTESTCLOUD` | `OK vtestcloud ms=<n> text=<hex\|->` / `ERR cloud <hex原因>` | 用 0.6 s 静音走一次云端转写以测连通；`cloud_agree=0` 时直接拒绝且不发网络请求 |
| `VOICESTART` | `OK voice start` / `ERR voice <原因>` | 开始一次语音会话（热键之外的手动/自动化入口） |
| `VOICESTOP [cancel]` | `OK voice stop` / `ERR voice idle` | 结束会话：默认松手提交（精修/云端/语言层后上屏），`cancel` 丢弃草稿 |
| `VSTATE` | `OK vstate running=<0\|1> updates=<n> text=<hex> final=<hex>` | 语音会话状态（流式草稿与定稿） |
| `VOICE <op> [<hex>]` / `VOICEGET` / `VOICEACK <seq> <0\|1>` | `VOICE <seq> <op> [<hex>]` / `NONE` / `OK` | 服务端 ↔ 探针的语音组合命令投递、拉取与回报（借 TSF 宿主把草稿写进当前输入框） |
| `DICTINFO` | `OK dictinfo main=<n> user=<n> learn=<0\|1> lastlearn=<unix秒> lastsync=<unix秒> has_snap=<0\|1> path=<hex> sync=<hex> snap=<hex> dict=<id>` | 词库概况：主词库条数（按 `import_tables` 统计）、用户词条数（读快照）、学习开关、最近学习（userdb mtime）/ 最近同步（快照 mtime）Unix 秒、快照是否存在、用户目录 / 同步目录 / 快照路径、当前词典名 |
| `DICTWORDS [limit]` | `OK dictwords <total> <shown> <hex词>:<hex编码>:<次数>:<tick> …` | 用户词条列表（按最近使用排序；默认 200 条，`limit` 截到 1–1000；只列未删除词） |
| `DICTDEL <hex词> <hex编码>` | `OK dictdel <剩余条数>` / `ERR dictdel notfound` / `ERR dictdel <hex原因>` | 单条删除：快照写负频删除标记 → 同步回 `sync/<uid>/*.userdb.txt`；找不到返回 `notfound` |
| `DICTEXPORT <hex文件路径>` | `OK dictexport <条数> <字节数>` / `ERR dictexport <hex原因>` | 先同步最新学习再导成 TSV 文件（`#` 注释 + 表头 `词\t编码\t次数\t权重\t时间`，只含未删除词） |
| `DICTIMPORT <hex文件路径>` | `OK dictimport <新增> <更新> <总数>` / `ERR dictimport <hex原因>` | 读 TSV（须至少 `词<Tab>编码` 两列、至少一条有效词；空/只有注释报错）→ 与现有快照按 `UserDbMerger` 规则合并 → 写快照 → 同步；重复导入幂等 |
| `DICTCLEAR` | `OK dictclear <删除文件数> <剩余条数>` / `ERR dictclear lock\|<hex原因>` | 清空用户词库：暂停引擎，删用户目录 `*.userdb` 与同步目录 `<uid>/*.userdb.txt`，恢复引擎后重建空快照；主词库不受影响 |
| `DICTSYNC` | `OK dictsync <用户条数>` / `ERR dictsync <hex原因>` | 立即同步：暂停引擎 → `--sync` 子进程（配置备份 + 合并/备份快照）→ 恢复引擎，返回快照用户条数 |
| `SHUTDOWN` | `BYE` 后退出 | 停服务 |

模糊音会改写 `%LOCALAPPDATA%\Zime\rime\user\rime_ice.custom.yaml` 里的受管块（`# >>> Zime` … `# <<< Zime`，含
`menu/page_size`、`speller/algebra` 全量列表与 `translator/enable_user_dict`），不会动用户自己加的其它 patch。
用户词库相关命令见上表 `DICT*`；快照格式与合并规则见 `crates\zime-server\src\dict.rs` 文件头注释。

鼠标点选：候选窗收到点击后 `PostMessage(sink, WM_ZIME_CLICK=0x8022, idx)`，探针在 sink 窗口过程里取候选并提交。
服务不可用时探针回退本地演示词表（日志记 `engine=local fallback`）。

## 打包发布

```
python tools\pack.py                # release 构建 + 打包 → dist\Zime-1.2.7-setup.exe
python tools\pack.py --no-build     # 复用已编好的 release 产物，只打包（当前发布即用此方式）
python tools\pack.py --profile debug --no-build
```

发布（GitHub Releases，公开仓库 <https://github.com/izyw/zime>）：每次发版新建 Release（tag `v<版本>`，如 `v1.2.7`），把 `dist\Zime-<ver>-setup.exe` 与 `manifest.txt`（`version=`、`file=`、`size=`、`sha256=`、`notes=`）作为同一 Release 的附件上传——客户端固定读取 `https://github.com/izyw/zime/releases/latest/download/manifest.txt`，`latest/download/` 自动指向最新正式版；`manifest.txt` 里的 `file=` 相对清单地址解析，安装包与清单一同上传即可。语音包单独发布在 tag `voicepack-2026-06-05` 的 Release（附件 `Zime-voicepack-streaming-2026-06-05.zip`），客户端内置默认地址指向它。全程无需任何账号凭据。

载荷 = `zime_tsf_probe.dll`、`zime-server.exe`、`zime-settings.exe`、`zime-ctl.exe`、`rime.dll`、
语音运行库 `sherpa-onnx-c-api.dll`、`onnxruntime.dll`、`onnxruntime_providers_shared.dll`（取自
`target\voice_dl\sherpa\sherpa-onnx-v2.0.4-win-x64-shared-MD-Release-no-tts\lib`）与 VAD 模型 `silero_vad.onnx`
（取自 `target\voice_dl\`），这四个文件都放安装目录根，与 `zime-server.exe` 同目录（服务端未设 `ZIME_VOICE_LIB`/`ZIME_VAD_DIR` 时自动按 exe 同目录查找）；
`rime\shared`（含预编译 build）、空的 `rime\user`（仅作首次种子：运行时 Rime 用户目录在 `%LOCALAPPDATA%\Zime\rime\user`，首次启动从这里拷贝）、`LICENSE`、`README.md`。离线识别模型不随包分发。rime 数据的默认来源是
`%LOCALAPPDATA%\Zime\dev\rime\{shared,user}`（开发部署留下的那份）；若该目录被清理过，脚本自动退回
`%ProgramFiles%\Zime\rime`（本机安装目录自带的同源 shared），也可用 `--rime-dir <目录>` 明确指定。
安装包 = `zime-setup.exe` + zip 载荷 + 尾部 `[ZIMEPAYLOAD1][len u64]`。

安装流程：提权 → 停旧服务 → 解压（旧 DLL 被占用则改名让位，`*.old.<时间戳>`）→ 清理安装目录里可删的历史 `*.old*`、
上次卸载留下的 `*.old.*` 整目录与重启队列中过期的 `zime-uninstall-*.exe` 条目 → 注册 CLSID/Profile/Category/输入法列表 →
复制卸载器与卸载项 → 开始菜单/桌面快捷方式 → 预热词库（起一次服务等 `engine ready` 再停）；`/S` 静默安装不拉起设置界面，`/S /UPDATE`（在线更新安装用）静默覆盖安装后直接拉起新版后台服务。
卸载：停服务 → 撤销注册、输入法列表、自启项（`HKCU\…\Run\Zime`）与卸载项 → 删快捷方式 → 复制自身到临时目录后由副本把安装目录
移入回收站；若目录正被运行中的程序（记事本/浏览器等加载着 `zime_tsf_probe.dll`）占用导致回收站失败，则把目录改名为
`Zime.old.<时间戳>`（同盘改名，不必等文件句柄释放），并对其中每个文件/子目录调 `MoveFileExW(..., MOVEFILE_DELAY_UNTIL_REBOOT)`
登记为重启后删除；下次安装开头会清掉这些 `.old.*` 目录。卸载保留 `%LOCALAPPDATA%\Zime` 下的配置、日志与用户词库。

## 版本号管理

- **单真源**：版本号只在根 `Cargo.toml` 的 `[workspace.package] version` 写一次（语义化三段，当前 `1.2.7`），
  8 个 crate 全部 `version.workspace = true` 继承；代码里用 `zime_reg::VERSION` 取回，不手写第二份。
- **显示规则**：对外一律显示成 `V大.小`——patch 为 0 时省略 `.0`（`1.0.0` → `V1.0`，`1.1.0` → `V1.1`），
  patch 非 0 保留三段（`1.0.1` → `V1.0.1`，`1.2.1` → `V1.2.1`），预发布后缀原样保留（`1.2.0-rc.1` → `V1.2-rc.1`）。
  由 `zime_reg::display_version()` / `version_tag()` 生成，安装器横幅、设置界面、卸载项 `DisplayVersion`、握手串
  `zime-server-<ver>` 与打包文件名 `Zime-<ver>-setup.exe` 全部从它派生。
- **变更规则**：加功能升小版本（`1.0.x` → `1.1.0`），只修缺陷升修订号（`1.0.0` → `1.0.1`），不兼容变更升大版本；
  第一个可安装版本定为 `V1.0`（Cargo `1.0.0`）。发布前更新根目录 `CHANGELOG.md`；若代码纳入 git 管理，发布时打 `v` 前缀的 tag（如 `v1.0`），与界面显示一致。
- **协议版本独立**：管道协议用整数 `PROTO_VERSION`（当前 5），只有命令或语义不兼容时才加一，与产品版本解耦。

## 编译环境

- MSVC 工具链（rustup 默认）或 GNU 工具链均可；CI/本机打包用哪个由 `tools\pack.py` 调用时的 PATH 决定。
- 静态 CRT（`.cargo\config.toml`），探针只依赖系统 DLL。
- 手动编译：`cargo build -p zime-tsf-probe -p zime-server -p zime-settings -p zime-ctl -p zime-setup`。
- 新增依赖（`zime-setup` 的 `zip`、`zime-voice` 的 `sherpa-onnx` 绑定与 `windows` 特性）首次编译需要网络（可用 `HTTPS_PROXY=http://127.0.0.1:10808`）；语音库链接的 sherpa-onnx v2.0.4 预编译资产放在 `target\voice_dl\sherpa\`（含 `bin`/`lib`/`include`），VAD 模型 `target\voice_dl\silero_vad.onnx`，离线模型在 `target\voice_dl\model`、`sensevoice`、轻量流式源 `target\voice_dl\light14m\`（已打包到 `dist\voice\`，不参与构建），语音包输出在 `dist\voice\`。

## 已知边界

- 双拼目前只提供键位方案（自然码/微软/小鹤），未做逐方案词频调优；模糊音仅支持全拼。
- **32 位宿主**：本安装包只注册 64 位 TSF 通道（`zime_tsf_probe.dll` 为 x64），仅支持 64 位宿主进程；32 位程序（旧版 32 位 Office、IE 等）里由系统默认输入法接管，不会加载 Zime（设置界面「关于」页亦有说明）。
- 候选窗定位按光标所在显示器的可用工作区做越界保护；混合 DPI 多屏（不同显示器不同缩放）尚未按显示器独立缩放、未实机验证（本机为单屏 96 DPI，1920×1080）。
- librime 1.18 会把约 548 行 INFO 级启动日志写到 stderr（实测 `RimeTraits.min_log_level` / `log_dir` 未改变该行为，`logs\rime\` 为空）；实机由 TSF 无控制台拉起时不可见，不影响使用。
- Win10 及更早系统没有 DWM 原生圆角，候选窗/状态栏退回 `SetWindowRgn` 硬边裁剪（圆角略糙）。
- 框选截图只写剪贴板（CF_DIB），无标注/编辑/直接存盘；热键由服务注册，服务未运行时热键不生效（设置界面会提示）。
- **语音输入**：当前唯一档位为 X-ASR 480ms 流式模型（`Zime-voicepack-streaming-2026-06-05.zip` 约 131.7MB，解压约 169MB，中英混说带标点，单档取代原轻量/均衡/整句精修三档，托管于 GitHub Releases `voicepack-2026-06-05`），不随安装包分发：设置「语音」页「下载语音包…」直连优先/失败回退系统代理下载或「从本地文件安装…」导入 zip，未安装时按住热键会提示去设置页安装。代码仍兼容历史 `refine`（SenseVoice-Small）与旧流式包，仅不再作为档位提供。语音运行库（`sherpa-onnx-c-api.dll`/`onnxruntime.dll`/`onnxruntime_providers_shared.dll`）与 `silero_vad.onnx` 已随安装包放在安装目录；silero-vad 已接入采集链路但只用于松手后送精修/云端音频裁首尾静音（前留 0.6s、后留 1.0s，首尾静音不足 1.2s 不裁；`ZIME_VOICE_VAD=0` 可关），流式草稿逐帧照喂不受影响。真实麦克风采集路径尚未实机验证（测试机无麦克风设备，自动化测试走 WASAPI 回环 + 模拟 WAV 走同一会话接口）；Word 与 Windows Terminal 的语音组合通道处于降级路径（列在实测清单，未逐一适配）。云端识别只做了 OpenAI 兼容适配器且只在本机 mock 服务上端到端实测，未对真实公网服务付费验证；接口地址 / 模型名 / Key 需自备。X-ASR 480ms 100 条基准实测整句 CER 0.64%、松手定稿平均 33.8 ms（`output\voice\bench-xasr480-finishpad-fast.json`）；「整句精修」档位已取消，原精修路径默认不跑。
- 卸载后仍在运行的记事本/浏览器会持有旧 DLL，重启这些程序后文件才彻底释放：目录能移入回收站就移，移不了就改名 `Zime.old.<时间戳>` 并登记重启后删除（本机实测 282 个条目进入 `PendingFileRenameOperations`，实际重启后是否全部清空尚未复验）。
- **全新安装状态**：首次启动时把安装目录 `rime\user`（空）种子拷贝到 `%LOCALAPPDATA%\Zime\rime\user`，此时用户目录没有 `build\`，引擎首次启用时用随包 `rime\shared\build`；首次 `SET page` 会先子进程部署一次（约 1.6 s，在用户目录生成约 12 MB 的 `build`），之后恢复正常速度。新装默认 `page=7`、显示首启欢迎卡（`welcome=0`）。
- **多用户共享机器**：Rime 用户目录（用户词库、方案补丁、`build`）已在 `%LOCALAPPDATA%\Zime\rime\user`，按 Windows 用户各自独立；安装目录 `rime\user` 只是只读种子。标准用户与多用户隔离未做多账户实机复验。
- **状态栏显隐**：依赖探针经 `IMEACTIVE` 上报激活态 + 服务每 100 ms 按前台窗口进程兜底匹配；升级覆盖后仍在运行、已加载旧版探针 DLL 的进程（如未重启的记事本/浏览器/资源管理器）不会上报，状态栏在这些进程里要等重开进程（或注销/重启）后才正常；按进程匹配意味着同一多线程进程里若不同线程用不同输入法，显隐按进程粒度判断（未实机验证这种混用）；服务重启后需宿主再获焦（或触发 Activate）才恢复激活记录。
- **词库与同步**：只做本机同步目录快照（`%LOCALAPPDATA%\Zime\rime\sync\<installation_id>\<词典>.userdb.txt`）与用户词库 TSV 导入导出，不做云端同步/多机合并；`syncdir` 可指到网盘同步文件夹由外部工具搬运快照，但并发写冲突未验证。导入/导出/单删只作用于用户词库，不改主词库；清空用户词库后不可恢复。主词库规模按当前方案 `import_tables` 统计（首次读取要扫各子表，之后按方案缓存）。切换「用户词典学习」需重新部署方案（约 5–6 秒）。自定义短语管理（增删改查/分组）尚未在设置界面实现，短语仍由 Rime 方案自带 `custom_phrase` 提供。
- 安装到非默认目录后升级：请用同一目录再次运行安装包（或卸载后重装）。
