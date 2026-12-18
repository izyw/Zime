# Zime 输入法

**纯 Rust 编写的 Windows 中文输入法 · 本地离线语音 · 开源（GPL-3.0-or-later）**

[![Version](https://img.shields.io/badge/version-V1.3.3-2C6BEA)](CHANGELOG.md)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-2C6BEA)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D6)](https://github.com/izyw/zime/releases/latest)
[![Rust](https://img.shields.io/badge/language-Rust-orange)](https://www.rust-lang.org/)

Zime 面向 Windows 10/11（64 位）的简体中文输入：输入方案基于 Rime（雾凇拼音），支持全拼与三套双拼、模糊音、符号与 Emoji 候选、可定制的候选窗与状态栏，并内置纯本地的离线语音输入。程序由「进程内 TSF 轻量外壳 + 常驻后台服务 + 独立设置界面」协作运行，配置、词库与语音数据全部留在本机。

- **当前版本**：`V1.3.3`（[更新日志](CHANGELOG.md)）
- **下载安装包**：[GitHub Releases · 最新版](https://github.com/izyw/zime/releases/latest)（`Zime-1.3.3-setup.exe`，65226823 字节）
- **问题反馈**：[GitHub Issues](https://github.com/izyw/zime/issues)

**目录**：[这是什么](#这是什么) · [核心特性](#核心特性) · [安装与使用](#安装与使用) · [实现方式与原理](#实现方式与原理) · [技术方案与质量](#技术方案与质量) · [开发与构建](#开发与构建) · [版权与致谢](#版权与致谢)

---

## 这是什么

Zime 是一款 **Windows 中文输入法**（基于 Text Services Framework 文本服务），不是文本编辑器，也不是键盘皮肤或输入统计工具。安装并启用后，它会出现在系统输入法列表中，在任意支持 TSF 的 64 位应用中通过 `Win+空格` 切换使用。

| 项目 | 说明 |
|---|---|
| 软件类别 | 系统级中文输入法（全拼 / 双拼 · 智能候选 · 离线语音） |
| 运行平台 | Windows 10 / Windows 11，64 位（x64） |
| 软件形态 | TSF 外壳 DLL + 常驻后台服务 + 独立设置界面 + 单文件安装器；无主窗口，登录后自动在后台运行 |
| 输入方案 | 全拼（雾凇拼音 `rime_ice` + 增强词库）、双拼（自然码 / 微软 / 小鹤） |
| 主要功能 | 智能候选与用户词库学习、模糊音、自动纠错、符号与 Emoji 候选、候选窗与状态栏外观定制、全局快捷键、截图（窗口预选 / 标注 / 旋转 / 保存）、本地离线语音输入、在线更新 |
| 语音识别 | 默认纯本地离线（X-ASR 480ms 流式模型，按需下载语音包）；可选自备 OpenAI 兼容云端接口（默认关闭） |
| 网络与账号 | 无需注册或登录；除检查更新、下载安装包 / 语音包及用户主动开启的云端识别外，不访问网络 |
| 开发语言 | 纯 Rust（直接调用 Windows 原生 API，无 Electron / WebView 等运行时） |
| 开源许可 | GNU GPL v3.0 或更新版本（`GPL-3.0-or-later`） |

**适合谁**：希望使用开源、可审计、默认离线的中文输入法；需要全拼 / 双拼与个性化候选窗外观；或希望在 Windows 上不依赖网络完成中英混说语音输入的 64 位系统用户。

**不做什么**：不提供账号、云同步、皮肤商店或插件市场；不修改系统级键盘驱动；32 位宿主进程不由 Zime 接管。

---

## 核心特性

### 输入与选词

输入体验的目标是：全拼与双拼都好用，候选排序随使用越来越准，符号与 Emoji 不打断打字。

- **四套输入方案**：全拼（雾凇拼音 `rime-ice` + 增强词库，约 187 万条词条）、双拼·自然码、双拼·微软、双拼·小鹤。设置中一键切换、即时生效并记住选择。
- **模糊音**：全拼下提供 8 组双向模糊音（`zh=z`、`ch=c`、`sh=s`、`n=l`、`f=h`、`an=ang`、`en=eng`、`in=ing`），逐项勾选，勾选一次双向生效。
- **自动纠错**：常见拼写笔误自动纠正（例如 `baiidu`、`badiu` → 百度），保留简拼与常用筛选规则。
- **符号与 Emoji 候选**：`yinhao` → `“” “ ”`、`si` → `4️⃣ ④ ❹` 等 47 组符号候选排在最前；Emoji 支持 ZWJ 组合、变体选择符与键帽，经 DirectWrite + Direct2D 彩色渲染，不再显示为方框。
- **个人词库自学习**：选过的词按使用次数记入个人词库，候选排序随之优化；设置中可浏览、置顶 / 取消置顶、加入自定义词库、单条删除、导入 / 导出 TSV、立即同步或清空。
- **完整的输入状态**：中 / 英、半角 / 全角、中文 / 英文标点、简体 / 繁体，状态栏一键切换或绑定全局热键；`Shift` 切中英，`Shift` 按住或 `Caps Lock` 直接输入大写英文。

### 候选窗与状态栏

默认皮肤「素笺 SuJian」：纸白表面（深色为暖墨 `#1B1B19`）+ 墨色文字 + 唯一强调色朱砂（浅 `#C2462C` / 深 `#EC6A4C`）。朱砂只出现在四处——输入光标、组字串下划线、选中候选的序号与词下 2px 批注线、状态栏激活键；选中候选不铺色块，靠序号变色、字重加粗与批注线区分。窗口圆角 12、候选项圆角 8，Win11 上由 DWM 与自绘阴影提供柔和层次；浅 / 深色主题统一覆盖候选窗、状态栏与设置界面。

- **候选项四态**：悬停（墨色 5% 浅底）、按下（墨色 9% 深底，移出即取消）、选中（朱砂序号 + 加粗 + 2px 批注线）、焦点（键盘焦点在候选窗上时，选中项外加 2px 朱砂圆角焦点环）。输入光标为 1.2×12 朱砂细竖条，约 1 秒闪烁。候选窗出现时 120ms 自下上移 4px 淡入；无候选时提示「无候选，回车可上屏拼音」，回车直接上屏拼音串。
- **三种候选窗形态**（设置「外观 → 候选窗口」）：**双行**（默认，上行组字串 + 页码，下行候选）、**单行 · 紧凑**（组字串缩到行首与候选同行，右端「更多」按钮展开 / 收起）、**展开面板**（5 列网格 + 底栏 `‹ 页码 ›` 翻页）。单行形态可再勾选「单行时在行首显示拼音」。候选窗跟随光标正下方，并按显示器可用工作区做越界保护。
- **外观可定制**：候选窗形态、排列（横排 / 竖排，竖排固定单列）、每页 3–10 个候选、字号 15–32 px、字重、候选背景色、候选文字色、强调色；文字颜色设为「自动」时按背景明暗配深 / 浅字。设置「外观」页顶部带实时预览。
- **状态栏**：随 Zime 激活自动显隐的置顶小窗。左侧「中 / 英」文字开关（激活态朱砂），其后半 / 全角、中 / 英文标点、简 / 繁文字开关与分隔线，右侧相机按钮（点击进入截图，与截图热键同一入口）、麦克风按钮（点击开始 / 结束语音输入）与设置齿轮。可拖动并记住位置，右键菜单可切换方案、排列方向、每页候选数、截图或打开设置。
- **8 个全局热键**（设置「快捷键」逐个开关、录制改键，冲突时当场提示并保留原键）：截图（`Ctrl+Alt+A`，默认开）、简繁切换（`Ctrl+Shift+F`，默认开）、中英切换（`Ctrl+Alt+E`）、半角 / 全角（`Ctrl+Alt+F`）、中英标点（`Ctrl+Alt+H`）、显示 / 隐藏状态栏（`Ctrl+Alt+B`）、打开设置（`Ctrl+Alt+S`）、语音输入（`Ctrl+Alt+V`，默认关）。

### 截图

按 `Ctrl+Alt+A`、点状态栏相机按钮或状态栏右键菜单「截图」进入；流程与微信截图一致，整屏冻结压暗、离屏合成后整帧呈现，画框与悬停预选不闪烁。

- **选窗口 / 选区域**：进入后鼠标悬停的顶层窗口自动预选（朱砂边框高亮 + 标题与尺寸标签），单击确认；也可以按住左键直接拖出任意区域，拖动中实时显示尺寸。
- **选区保持并可调整**：松开鼠标后选区不消失，保持可编辑状态；指针工具下可拖动选区、拖四边 / 四角改大小，未落笔前也可直接重新框选。
- **选区下方工具栏**：指针、矩形、椭圆、箭头、画笔、马赛克、文字｜撤销（最多 20 步）、旋转（顺时针 90°，可撤销）｜保存、完成、关闭。选区下方放不下时自动改放到上方或选区内侧；工具栏按钮带悬停 / 按下 / 激活态。
- **标注与文字**：在选区内拖拽即画，标注直接写入截图像素；文字工具在选区内弹出输入框，支持中文输入法，回车 / Tab 落图、Esc 取消。
- **保存与复制**：保存走系统「另存为」对话框写 PNG（默认文件名 `Zime截图_日期_时间.png`）；「完成」把结果以位图写入剪贴板并关闭遮罩；关闭或 `Esc` 取消。快捷键：`Esc` 取消、`Ctrl+C` 复制、`Ctrl+S` 保存、`Ctrl+Z` 撤销、`Ctrl+A` 落字。

### 本地离线语音输入

语音默认完全在本机完成：边说边出字，松手即上屏，识别模型按需安装。

- **边说边出字**：按住语音热键说话，草稿以虚线下划线的预编辑随说随改；松手定稿直接提交，`Esc` 取消。也支持「按一下开始、再按一下结束」，或直接点状态栏麦克风按钮开始 / 结束。
- **默认模型**：X-ASR 480ms 流式模型（中英混说、自动标点、int8 量化），100 条基准整句字错率（CER）0.64%，松手到定稿平均 33.8 ms；一个语音包同时覆盖中文、英文与中英混说。
- **语言层整理**：消除中英之间多余空格、规范化品牌 / 缩写大小写（`github → GitHub`、`ppt → PPT`），并支持用户同音替换词典（`lexicon.tsv`）。
- **安静场景优化**：Silero VAD 在松手送精修 / 云端前裁掉首尾长静音（首 / 尾静音各自 ≥1.2 秒才裁，短静音原样保留），流式草稿不受影响。
- **语音包按需安装**：识别模型不随安装包分发。设置「语音」页点「下载语音包…」（约 131.7 MB，131,685,241 字节）自动下载并校验；也可下载 zip 后「从本地文件安装…」。逐文件核对大小与 SHA-256，坏包一律拒绝且不留残留。
- **资源可控**：模型懒加载，闲置 300 秒自动释放，下次说话自动重载。
- **可选云端识别**：可配置 OpenAI 兼容语音转写接口（自备接口地址、模型名与 API Key，Key 用 Windows DPAPI 加密保存且不回显）。必须手动勾选「同意发送音频到云端」才会发出请求；失败或返回为空自动回退本地结果。

### 隐私、更新与维护

输入法会接触用户最私密的文字，Zime 把联网面压到最小：无账号、无遥测，联网只发生在检查更新、下载语音包与用户明确同意的云端识别这三个动作上。

- **数据留在本机**：配置、词库、语音模型与日志均保存在 `%LOCALAPPDATA%\Zime`；无账号、无遥测、无广告、无云端同步。
- **公开的更新通道**：在线更新与语音包默认来自本仓库的 GitHub Releases（公开仓库，无需账号）；`config.ini` 的 `update_url` / `vpack_url` 可改为自建镜像。
- **可靠的下载**：语音包先对 GitHub 直链与 8 个加速镜像并行测速、从最快的源开始下载，单源 15 秒无新数据或下载/校验失败自动换下一个源，全部失败给出汇总原因；下载先直连，失败自动回退系统代理；经代理中途断流时按已下载字节用 `Range` 续传；完成后按清单校验大小与 SHA-256。卡住的旧任务超过 30 秒无进展会被新的下载请求自动接管，重试不会卡在 `ERR busy`。
- **安静地安装与更新**：单文件安装器含语音运行库与 VAD 模型；自动注册 TSF 输入法、创建快捷方式、开启开机自启；在线更新以管理员权限静默覆盖安装并自动拉起新版服务，无需手动卸载旧版。
- **可诊断、易清理**：崩溃记录写入 `%LOCALAPPDATA%\Zime\crashes`；设置「关于」页一键导出诊断包；卸载时撤销输入法注册、自启项与快捷方式，保留用户配置与词库。

### 界面一览

**候选窗与状态栏**

| 候选窗 · 浅色 | 候选窗 · 深色 |
|:---:|:---:|
| <img src="docs/screenshots/cand_light.png" width="520" alt="候选窗 浅色"> | <img src="docs/screenshots/cand_dark.png" width="520" alt="候选窗 深色"> |

| 状态栏 · 浅色 | 状态栏 · 深色 |
|:---:|:---:|
| <img src="docs/screenshots/bar_light.png" width="300" alt="状态栏 浅色"> | <img src="docs/screenshots/bar_dark.png" width="300" alt="状态栏 深色"> |

**设置界面（七个标签页，另附深色主题示例）**

| 常用 | 外观 | 快捷键 |
|:---:|:---:|:---:|
| <img src="docs/screenshots/settings_light_general.png" width="240" alt="常用"> | <img src="docs/screenshots/settings_light_appearance.png" width="240" alt="外观"> | <img src="docs/screenshots/settings_light_shortcuts.png" width="240" alt="快捷键"> |
| **语音** | **词库** | **更新** |
| <img src="docs/screenshots/settings_light_voice.png" width="240" alt="语音"> | <img src="docs/screenshots/settings_light_dict.png" width="240" alt="词库"> | <img src="docs/screenshots/settings_light_update.png" width="240" alt="更新"> |
| **关于** | **深色主题（外观页）** | |
| <img src="docs/screenshots/settings_light_about.png" width="240" alt="关于"> | <img src="docs/screenshots/settings_dark_appearance.png" width="240" alt="深色主题外观页"> | |

> 截图取自项目回归测试的自动截图基线（`tools/baseline/`），设置界面为 `716×799` 的实际窗口内容。

---

## 安装与使用

### 获取安装包

正式安装包**只从本仓库的 GitHub Releases 获取**。普通用户无需下载源码，也不需要运行仓库里的任何 `.cmd` 脚本：`dev.cmd` 等仅用于开发者本地编译和部署，不是安装入口。

1. 打开 [GitHub Releases · 最新版](https://github.com/izyw/zime/releases/latest)。
2. 在最新正式版（当前 `v1.3.3`）的 **Assets** 中下载 `Zime-1.3.3-setup.exe`。
   直链：<https://github.com/izyw/zime/releases/latest/download/Zime-1.3.3-setup.exe>
3. 可选：核对文件大小与 SHA-256：
   - 大小：`65226823` 字节
   - SHA-256：`fa1e5154125b8f26f459b6fa4872db90fbce9bec6ba780a9ec8b94709a478a66`
   - PowerShell 校验：`Get-FileHash .\Zime-1.3.3-setup.exe -Algorithm SHA256`

> 请仅使用 `V1.2.7` 及之后的安装包。自 V1.2.7 起，源码与安装包已移除历史遗留的内嵌第三方网盘凭据，在线更新与语音包全部通过公开的 GitHub Releases 分发；更早的安装包不再分发。

### 安装步骤

1. 双击 `Zime-1.3.3-setup.exe`，在 UAC 提示中点击「是」。
2. 出现视窗安装界面：默认安装到 `C:\Program Files\Zime`，可直接点「安装」，也可在输入框里改成其它带盘符的路径（或点「浏览…」选择文件夹）。
3. 等待进度条完成：程序注册 TSF 输入法、创建开始菜单与桌面快捷方式、开启开机自启、预热词库并启动后台服务；完成后点「完成」打开设置界面。
4. 打开任意 64 位可打字应用（记事本、浏览器等），按 `Win+空格` 切换到「Zime 输入法」。若输入法列表中尚未出现，注销或重启一次。

静默参数：`Zime-1.3.3-setup.exe /S` 为静默安装（控制台 / 脚本用，不显示窗口）；`/S /UPDATE` 供在线更新静默覆盖安装使用（完成后自动启动新版后台服务）。

### 基本使用

打开设置：开始菜单 / 桌面「Zime 输入法」，或按 `Ctrl+Alt+S`（状态栏右键菜单也能打开）。

- **打字与选词**：输入 `nihao`，光标下方出现候选窗，按 `空格` 或数字键上屏；`←` `→` 或 `Tab` 在当前页候选间切换选中项，`空格` / `回车` 上屏当前选中（默认第一候选）。
- **翻页**：`-` / `=` 或 `PageUp` / `PageDown`，也可点击候选窗右侧 `‹ ›` 或滚动鼠标滚轮。
- **候选右键菜单**：左键点击候选上屏；右键候选可「置顶该词 / 取消置顶」或「加入自定义词库 / 从自定义词库删除」，置顶词带图钉标记排在前。
- **键盘**：`Esc` 取消当前组合，`退格` 删除拼写字母；中文状态下按住 `Shift` 或开 `Caps Lock` 直接输入大写英文（组合中按字母会先上屏当前组合词）。

### 设置界面

七个标签页；改动先保存在界面草稿中，点底部「应用」或「确定」后立即生效并写入 `%LOCALAPPDATA%\Zime\config.ini`，点「取消」放弃未应用的改动。

| 标签页 | 功能 |
|---|---|
| 常用 | 选择输入方案（全拼 / 双拼·自然码 / 双拼·微软 / 双拼·小鹤）；逐项勾选模糊音 |
| 外观 | 外观主题（跟随系统 / 浅色 / 深色）；候选窗口：形态（双行 · 默认 / 单行 · 紧凑 / 展开面板）、单行时是否在行首显示拼音、排列（横排 / 竖排）、每页候选数、字号、字重；颜色：候选背景色、候选文字色、强调色；是否显示 Emoji 候选；顶部实时预览 |
| 快捷键 | 逐个开关并录制 8 个全局热键；设置语音热键触发方式（按住说话，松手结束 / 按一下开始，再按一下结束） |
| 语音 | 查看、下载或从本地安装离线语音包；打开模型目录与用户词典；配置可选的云端识别 |
| 词库 | 开关用户词典学习；查看主词库 / 用户词库规模；浏览与删除最近词条；导入 / 导出 TSV；立即同步；更改同步目录；清空用户词库 |
| 更新 | 检查更新、查看版本说明与校验信息、下载并安装新版本 |
| 关于 | 版本、许可与引擎信息；导出诊断包；打开配置、日志与崩溃目录 |

### 语音输入

1. **安装语音包**：打开「设置 → 语音」，点「下载（…）」自动测速选择最快的下载源（GitHub 直链与 8 个加速镜像并行测速，单源停滞或失败自动换源），界面显示已下载大小与速度；并校验安装（X-ASR 480ms 流式模型，`Zime-voicepack-streaming-2026-06-05.zip`）；也可从 [Release `voicepack-2026-06-05`](https://github.com/izyw/zime/releases/tag/voicepack-2026-06-05) 手动下载 zip，再用「从本地文件安装…」。
2. **开启语音热键**：打开「设置 → 快捷键」，开启「语音输入」并确认键位（默认 `Ctrl+Alt+V`，默认关闭），按习惯选择按住说话或切换模式。
3. **说话上屏**：将光标置于输入框，按住热键说话（或点状态栏右侧麦克风按钮开始 / 结束）。草稿随说随改，松手自动整理并上屏；`Esc` 取消本次语音。
4. **自定义词典**：在「设置 → 语音」点「打开用户词典」，编辑 `%LOCALAPPDATA%\Zime\voice\lexicon.tsv`（每行 `识别结果<Tab>期望结果`），保存后对下一次识别生效。
5. **云端识别（可选）**：在「设置 → 语音」的云端识别卡把供应商改为「OpenAI 兼容接口」，填写接口地址（如 `https://api.openai.com/v1`）、模型名与 API Key，并**勾选「同意发送音频到云端」**。不勾选同意时不会发出任何云端请求；云端调用失败自动回退本地结果。

### 在线更新

打开「设置 → 更新」：点「检查更新」→ 读取 `https://github.com/izyw/zime/releases/latest/download/manifest.txt` 并与当前版本比较 → 有新版时显示版本号、大小、SHA-256 与更新说明 → 点「下载更新」→ 校验通过后点「安装更新并重启服务」：程序以管理员权限静默运行新版安装包 `/S /UPDATE`，覆盖安装并自动拉起新版后台服务，配置、词库与语音包都保留。

下载优先直连，失败自动回退系统代理；中途断开时按已下载字节续传重试。

**使用自建镜像**：在 `%LOCALAPPDATA%\Zime\config.ini` 中设置 `update_url=` 指向自建 `manifest.txt` 地址（空值或 `-` 恢复默认）；语音包下载地址可用 `vpack_url=` 覆盖。`manifest.txt` 为 `key=value` 文本，至少包含 `version=` 与 `file=`（安装包与清单同目录），可附带 `size=`、`sha256=` 与多行 `notes=`。

### 卸载

- 「设置 → 应用 → 已安装的应用」中找到「Zime 输入法」卸载；或以管理员身份运行安装目录中的 `zime-setup.exe --uninstall`（加 `/S` 静默）。
- 卸载会停止后台服务、撤销输入法注册与开机自启、删除快捷方式和卸载项；**保留** `%LOCALAPPDATA%\Zime` 下的配置、词库、语音模型与日志，彻底清除请手动删除该目录。
- 卸载时若安装目录文件被占用，会改名为 `Zime.old.<时间戳>` 并登记为重启后删除，重启后自动清理。
- 卸载会等安装目录清理结束才报告「卸载完成」，随后即可立即重新安装；安装器若发现上一次卸载仍在收尾会自动等待，不会出现「装完又被卸载进程删掉」的情况。
- 安装到自定义目录后升级：建议直接用设置中的在线更新，或再次运行新版安装包并选择同一目录覆盖安装。

### 使用提示与已知限制

- **仅支持 64 位宿主进程**：安装包注册 64 位 TSF 输入通道，32 位程序（如旧版 32 位 Office、IE）由系统其他输入法接管，不加载 Zime。
- **双拼与模糊音范围**：双拼提供自然码 / 微软 / 小鹤三套键位；模糊音仅在全拼下生效。
- **语音输入**：只提供 X-ASR 480ms 单档离线模型，使用前需下载语音包；在 Word、Windows Terminal 等使用特殊文本接口的宿主中，语音草稿注入走兼容降级路径，表现可能不同。云端识别仅内置 OpenAI 兼容适配，需自备接口与 Key，未对具体付费云服务做兼容性保证。
- **显示与缩放**：多显示器不同缩放比例（混合 DPI）尚未按显示器逐屏适配；Win10 没有 DWM 原生圆角，候选窗与状态栏改为区域裁剪，圆角效果略逊于 Win11。
- **词库同步**：只在本机同步目录（默认 `%LOCALAPPDATA%\Zime\rime\sync`）生成用户词库快照，并支持 TSV 导入 / 导出；不做云端同步或多机自动合并。同步目录可指向网盘文件夹由外部工具搬运，但多机并发写入冲突未处理。
- **升级后旧程序**：覆盖升级后，仍在运行的记事本 / 浏览器等进程可能继续使用旧版探针 DLL（状态栏在这些进程中可能暂不显示）；重启这些程序或注销一次即可加载新版。

---

## 实现方式与原理

### 设计原则

Zime 的架构取舍来自《Zime 输入法：架构设计与实现方案》的四条原则：

1. **DLL 里不跑业务**：进程内 DLL 会被注入到每个前台进程，引擎计算、模型推理、词库重建全部放在常驻服务里，DLL 只做协议转发与 TSF 调用。
2. **服务失联必须可降级**：命名管道断开、服务崩溃或正在重建词库时，DLL 结束当前组合并把按键原样交还系统——用户感知是「这会儿打不出中文」，而不是「打字卡住了」。
3. **一次按键一次往返**：外壳与服务之间用同步请求-响应，候选与预编辑在同一响应里返回，少一次往返就少一份延迟。
4. **学习必须确认后再记**：提交是否成功以宿主回执为准，不把「发出去了」当作「上屏了」。

### 整体架构

外壳只负责与 Windows TSF 交互并转发按键，较重的计算与窗口绘制都在独立的后台服务进程里，因此单个应用崩溃或升级不拖累宿主，后台服务也可独立升级和重启。

```mermaid
flowchart LR
    HOST["64 位应用（记事本 / 浏览器 / Office…）<br/>TSF 输入焦点"]
    DLL["zime_tsf_probe.dll<br/>TSF 外壳：预编辑、提交、按键转发"]
    SRV["zime-server.exe<br/>后台服务：引擎调度、候选窗、热键、配置"]
    RIME["librime 1.18 + 雾凇拼音<br/>全拼 / 双拼 · 模糊音 · 符号 · 用户词库"]
    VOICE["zime-voice<br/>sherpa-onnx 流式识别 · WASAPI · VAD"]
    WIN["候选窗 / 状态栏<br/>Win32 自绘窗口"]
    UI["zime-settings.exe<br/>iced 设置界面（7 个标签页）"]
    DATA[("本地数据<br/>%LOCALAPPDATA%/Zime")]
    GH["GitHub Releases<br/>manifest.txt · 安装包 · 语音包"]

    HOST <-->|"TSF 接口"| DLL
    DLL <-->|"命名管道 · 文本行协议"| SRV
    SRV --> RIME
    SRV --> VOICE
    SRV --> WIN
    UI <-->|"配置命令 / 状态查询"| SRV
    SRV <--> DATA
    SRV <-->|"HTTPS"| GH
```

- **`zime_tsf_probe.dll`（TSF 外壳）**：由宿主进程加载，注册为文本服务，接管按键、维护预编辑文本（虚线下划线）与最终上屏，经本机命名管道与后台服务通信。
- **`zime-server.exe`（后台服务）**：单实例常驻进程，承载 Rime 输入引擎、候选窗与状态栏窗口、全局热键、配置落盘、语音会话调度与在线更新下载。
- **`zime-voice`（语音库）**：编译进后台服务，封装音频采集、sherpa-onnx 流式识别、语音包校验安装、语言后处理与可选云端适配。
- **`zime-settings.exe`（设置界面）**：独立的 iced GUI 进程，启动时读取服务状态与配置，应用修改时经管道命令通知后台服务。
- **通信**：本机命名管道 `\\.\pipe\zime-server`，UTF-8 文本行协议，连接时以 `HELLO <协议版本>` 握手；协议版本与产品版本解耦。

### 从按键到上屏

1. 用户在宿主应用按键，TSF 外壳收到按键事件；中文组合状态下把拼写与按键语义经命名管道发给后台服务，同时通过 TSF 预编辑在宿主中显示虚线下划线草稿。
2. 后台服务调用 librime 计算候选，叠加符号候选、Emoji 过滤、用户词频重排、手动置顶与自定义词库词条，把候选窗绘制在光标下方，并把候选列表回传外壳缓存。
3. 用户按空格 / 数字键、点击候选或滚动翻页时，服务确定最终上屏文本（含简转繁、全角转换等状态处理）并回传外壳，由外壳经 TSF 提交到宿主应用，随后收起候选窗。
4. 候选窗、状态栏由后台服务直接创建和自绘：外壳把光标屏幕坐标随候选请求一并上报，服务据此定位候选窗；状态栏按「前台窗口所属进程是否正在使用 Zime」自动显示或隐藏。

### 词库、模糊音与学习

- **词库构成**：主词库基于雾凇拼音 `rime-ice`，叠加项目整理的增强词库 `zime_extra` / `zime_extra_pin`（按方案 `import_tables` 引入）；四套方案共享核心词库，双拼方案只切换键位映射。
- **模糊音与候选设置**：模糊音、每页候选数、用户词典学习开关等写入 Rime 用户目录下方案补丁的受管块（`rime_ice.custom.yaml` 中的 `# >>> Zime` 区块），再调用子进程完整部署；不改动用户在补丁文件里自行添加的其他配置。
- **个人词库**：选词时由 librime 用户词典记录词频与最近使用时间，服务读取并整理为用户词条（词、编码、次数、权重、时间）；可在设置中删除单条、清空、按「词 + 编码」合并规则导入 TSV，导入重复执行结果一致。
- **同步机制**：只在本机用户词库快照与同步目录之间进行（通过 Rime 的 `RimeSyncUserData`），不上传任何数据。用户目录固定在 `%LOCALAPPDATA%\Zime\rime\user`（按 Windows 用户隔离），同步目录可改为任意绝对路径或恢复默认。
- **性能优化**：方案在 `engine` 段保留必要的滤镜与翻译器（常用字置顶、简繁转换、Emoji、符号与标点等），去掉按字母逐键执行的高开销 Lua 组件；候选窗复用字体、画刷与布局缓存，按键路径尽量减少重复的 TSF 查询与重绘。

### 语音输入链路

```mermaid
flowchart LR
    MIC["麦克风 / 状态栏按钮"] --> CAP["WASAPI 采集 + 重采样 16 kHz"]
    CAP --> ASR["X-ASR 480ms 流式 Zipformer<br/>（sherpa-onnx · 中英混说 · 标点）"]
    ASR --> DRAFT["流式草稿<br/>TSF 预编辑（虚线下划线）"]
    DRAFT --> FINAL["松手定稿：补齐尾静音 → 语言层整理"]
    FINAL --> COMMIT["提交上屏"]
    FINAL -.->|"可选：显式同意后"| CLOUD["OpenAI 兼容云端识别<br/>（失败自动回退本地）"]
    FINAL -.->|"可选：已装 refine 模型"| REFINE["历史整句精修路径"]
    VAD["Silero VAD<br/>裁首尾长静音"] -.-> FINAL
```

- **采集与识别**：会话启动后经 WASAPI 采集音频并送入 sherpa-onnx 流式识别器，识别结果逐帧更新草稿；草稿借 TSF 预编辑实时显示在当前输入框，不插入真实文本，取消时不留下内容。
- **定稿与整理**：松手后先补齐约 0.6 秒尾静音，避免句尾字被截断；再经语言层（中英空格、专有名词大小写、用户词典同音替换）得到最终文本并提交。若用户手动安装过标记为「精修」的历史模型（如 SenseVoice-Small），松手音频会先经整句精修；当前默认不再提供该类语音包下载。
- **VAD 裁剪**：`silero_vad.onnx` 随安装包放在程序目录；松手送精修 / 云端前，首尾静音各自达到 1.2 秒的段落会被裁掉（前留 0.6 秒、后留 1.0 秒），短静音与流式草稿逐帧识别不受影响。
- **语音包安装与校验**：语音包是带 `manifest.txt` 的 zip（含 `id`、`kind`、`name`、`version`、`license` 与每个模型文件的字节数和 SHA-256）。服务下载或读取本地 zip 后解包到临时目录、按清单逐文件校验，全部通过才原子换位到 `%LOCALAPPDATA%\Zime\voice\models\<id>`；缺清单、路径穿越、文件缺失或校验失败一律拒绝并清理临时目录。
- **资源管理**：模型首次使用时加载，闲置 300 秒后释放内存，下次说话自动重载；云端 API Key 用 Windows DPAPI（当前用户范围）加密存储，界面与日志均不回显明文。

### 在线更新链路

```mermaid
flowchart TD
    A["设置 → 更新 → 检查更新"] --> B["读取 GitHub Releases latest 的 manifest.txt"]
    B --> C{"version 比当前版本新？"}
    C -- "否" --> D["已是最新版本"]
    C -- "是" --> E["展示版本、大小、SHA-256 与更新说明"]
    E --> F["下载安装包<br/>直连优先 → 系统代理回退 → 中断续传"]
    F --> G{"大小与 SHA-256 校验通过？"}
    G -- "否" --> H["提示失败，保留已下载部分以便续传"]
    G -- "是" --> I["管理员权限运行 setup.exe /S /UPDATE"]
    I --> J["静默覆盖安装并启动新版服务"]
```

- **版本发现**：更新清单固定从 `https://github.com/izyw/zime/releases/latest/download/manifest.txt` 读取（可用 `config.ini` 的 `update_url=` 覆盖）。正式版 Release 同时上传 `manifest.txt` 与安装包，`latest` 始终指向最新正式版；清单中的 `file=` 相对清单地址解析。
- **下载与续传**：使用 WinHTTP 下载到 `%LOCALAPPDATA%\Zime\update\`。优先直连；直连失败或有非 200 响应时回退系统代理重试；连接中途正常结束但字节未读满时，按已落盘字节发 `Range: bytes=<offset>-` 续传（206 追加、200 从头覆盖、416 丢弃残片重试），连续无进展才判定失败并保留半成品。语音包下载使用同一套逻辑。
- **校验与安装**：下载完成后按清单核对大小与 SHA-256，一致才允许安装；安装阶段再次校验 SHA-256，然后以管理员权限运行 `setup.exe /S /UPDATE`，安装器覆盖程序与运行库后直接拉起新版 `zime-server.exe`，并清理上一次卸载 / 安装遗留的临时文件。
- **语音包发布**：语音包作为单独 Release（`voicepack-2026-06-05`）的附件 `Zime-voicepack-streaming-2026-06-05.zip` 发布，客户端内置默认下载地址指向它；语音包 Release 不占用 `latest`，不影响更新清单解析。

### 配置与数据目录

| 路径 | 内容 |
|---|---|
| `%LOCALAPPDATA%\Zime\config.ini` | 用户配置（输入方案、主题、候选窗样式、热键、语音与更新源等） |
| `%LOCALAPPDATA%\Zime\rime\user` | Rime 用户目录（方案补丁、用户词典、构建产物，按 Windows 用户隔离） |
| `%LOCALAPPDATA%\Zime\rime\sync` | 用户词库同步快照（可在设置「词库」页更改目录） |
| `%LOCALAPPDATA%\Zime\voice\models` | 已安装的离线语音模型 |
| `%LOCALAPPDATA%\Zime\voice\lexicon.tsv` | 语音语言层用户词典（同音替换表） |
| `%LOCALAPPDATA%\Zime\logs`、`crashes` | 运行日志、崩溃记录 |
| `%LOCALAPPDATA%\Zime\update` | 在线更新下载缓存 |
| `C:\Program Files\Zime`（默认安装目录） | 程序、Rime 运行库、语音运行库、VAD 模型、卸载器 |

---

## 技术方案与质量

技术选型围绕三点：**外壳足够轻**（TSF DLL 只依赖系统库，降低对宿主程序的影响）、**默认本地化**（输入、词库、语音识别都在本机完成）、**升级链路可控**（公开清单 + 校验 + 静默覆盖安装）。

| 领域 | 技术方案 | 说明 |
|---|---|---|
| 开发语言 | Rust（2021 edition，MSVC 工具链） | 全部业务代码为纯 Rust；`.cargo/config.toml` 启用静态 CRT（`+crt-static`），TSF 外壳只依赖系统 DLL；release 启用 thin LTO 与符号裁剪 |
| 系统集成 | Windows TSF（`windows` crate 0.62.2） | 注册文本服务、`ITfTextInputProcessor` 接入、预编辑与显示属性、输入法列表与注册表项；仅注册 64 位通道 |
| 进程通信 | 命名管道 `\\.\pipe\zime-server` + UTF-8 文本行协议 | 外壳、服务、设置界面三方解耦；`HELLO` 握手校验协议版本；单实例互斥量防重复启动 |
| 输入引擎 | librime 1.18.0（含 librime-lua、librime-octagram、librime-predict 插件） | 预编译 Windows x64 运行库；负责全拼 / 双拼方案解析、候选生成、用户词典与同步 |
| 词库数据 | 雾凇拼音 `rime-ice` + 增强词库 `zime_extra` / `zime_extra_pin` | 通过 `tools/optimize_rime.py` 精简方案组件，保留常用滤镜与翻译器，兼顾词库规模与按键延迟 |
| 用户词库 | Rime 用户词典（LevelDB）+ 同步快照 + TSV | 候选重排、置顶词与自定义词注入、TSV 幂等导入导出、本机同步目录 |
| 候选窗与状态栏 | Win32 + GDI 自绘，DWM 合成（Win11），DirectWrite / Direct2D 彩色 Emoji | 素笺 SuJian 视觉体系（纸白 / 暖墨 + 朱砂 `#C2462C` / `#EC6A4C`），浅 / 深色主题，候选窗双行 / 单行 / 展开面板三形态与悬停 / 按下 / 选中 / 焦点四态，高 DPI 感知，越界保护与鼠标交互 |
| 设置界面 | iced 0.14 + `zip` 2.x | 独立 GUI 进程（Windows GUI 子系统，不弹控制台）；草稿式编辑与管道命令；内嵌多尺寸应用图标 |
| 音频采集 | WASAPI（Windows 音频会话 API） | 采集麦克风 / 回环音频，重采样为识别模型输入 |
| 离线语音识别 | sherpa-onnx v2.0.4 C API + X-ASR 480ms 流式 Zipformer 模型 | `sherpa-onnx-c-api.dll`、`onnxruntime.dll`、`onnxruntime_providers_shared.dll` 随安装包分发；模型以语音包按需安装；流式草稿 + 松手定稿 |
| 语音活动检测 | Silero VAD（`silero_vad.onnx`） | 随安装包分发，用于松手后裁首尾长静音；可通过环境变量 `ZIME_VOICE_VAD=0` 关闭 |
| 语言后处理 | 规则表 + 用户词典 `lexicon.tsv` | 中英空格、专有名词大小写、同音替换 |
| 云端识别（可选） | OpenAI 兼容 `/audio/transcriptions` + WinHTTP + DPAPI | 默认关闭；需勾选同意才发送；API Key 经 Windows DPAPI 加密保存 |
| 网络下载 | WinHTTP（直连优先，失败回退系统代理）+ Range 续传 | 处理 206 / 200 / 416，按 `Content-Length` 与 `Range` 判断完整性；清单大小与 SHA-256 双重校验 |
| 安装部署 | 单文件安装器 `zime-setup`（自解压载荷）+ 注册库 `zime-reg` | 视窗安装 / 卸载界面（Win32 GDI 自绘，不弹命令提示符窗口）：提权安装、目录选择与浏览、进度条与重试；TSF 注册、自启项、快捷方式、词库预热、静默安装 `/S` 与静默更新 `/S /UPDATE`、卸载移入回收站或登记重启后删除 |
| 安全与隐私 | 最小联网面 + DPAPI + SHA-256 | 无账号、无遥测；只有检查更新、下载资源或用户明确同意的云端识别才会联网 |
| 测试与质量 | Rust 单元测试 70 项 + 279 项集成回归 + 18 张 UI 截图基线 | `cargo test` 覆盖服务、语音与设置；`tools/regress.py` 覆盖协议、配置、热键、词库、语音包与界面回归；`zime-bench` / `zime-sim` / `zime-ctl` 提供性能与端到端验收工具 |

**性能实测**（本机 i9-13900H、记事本宿主）：首字母到候选窗可见 P50 约 2.2 ms，空格上屏约 10.9 ms，连续长文输入约 2442 字 / 分；语音 100 条基准整句 CER 0.64%，松手到定稿平均 33.8 ms。实际表现随硬件与宿主程序而异。

---

## 开发与构建

> 面向希望自行编译或参与开发的人；普通用户直接下载 Releases 安装包即可。

- **源码结构**：`crates/` 按职责拆分——`zime-tsf-probe`（TSF 外壳）、`zime-server`（后台服务与候选窗 / 状态栏）、`zime-voice`（语音与语音包）、`zime-settings`（设置界面）、`zime-reg`（输入法注册公共库）、`zime-setup`（安装器 / 卸载器），以及 `zime-ctl`、`zime-sim`、`zime-bench` 等开发、自动化与性能工具。
- **环境要求**：Windows 10/11 x64、Rust（MSVC 工具链）；`.cargo/config.toml` 默认开启静态 CRT。仓库不包含第三方二进制构建输入（`.gitignore` 已排除 `vendor/` 与 `dist/`），自行构建前需按 `tools/pack.py`、`tools/optimize_rime.py` 与 `tools/make_voice_pack.py` 的说明准备 librime 运行库、rime-ice 数据及 sherpa-onnx 运行库。
- **常用命令**：`cargo test` 运行单元测试；`python tools/regress.py` 运行集成回归套件（需要后台服务在运行）；`python tools/pack.py` 生成 `dist/Zime-<版本>-setup.exe`。
- **版本号管理**：产品版本号唯一来源是根 `Cargo.toml` 的 `[workspace.package] version`（当前 `1.3.3`），各 crate 通过 `version.workspace = true` 继承。版本号三段每段只能取 1~9，逢 9 进位到前一段、末段回到 1：`1.3.9` 的下一版是 `1.4.1`，不出现 `1.3.10` 也不出现 `1.4.0`；每次发版同步更新 `CHANGELOG.md`，并在 GitHub 创建对应 tag 的 Release，上传安装包与 `manifest.txt`。
- **问题反馈**：欢迎通过 [GitHub Issues](https://github.com/izyw/zime/issues) 反馈问题或提交改进建议；反馈时请附上版本号、复现步骤，以及设置「关于」页导出的诊断包（如适用）。

---

## 版权与致谢

### 版权声明

Copyright (C) Zime 项目作者及贡献者
项目地址：<https://github.com/izyw/zime>

本程序是自由软件：你可以依据自由软件基金会发布的 **GNU 通用公共许可证第 3 版**（或你选择的任何更新版本，即 `GPL-3.0-or-later`）的条款，重新分发和 / 或修改本程序。

本程序的分发是希望它有用，但**不附带任何担保**，甚至不担保适销性或特定用途适用性。完整条款请阅读仓库根目录的 [LICENSE](LICENSE) 文件（GNU General Public License v3.0）。

- **第三方组件**：安装包与语音包中包含的 librime、雾凇拼音、sherpa-onnx、ONNX Runtime、Silero VAD 及离线语音模型等第三方成果，其版权归各自作者所有，并分别遵循各自的许可证（见下表）；本项目对它们的引用不改变其原有许可条件。
- **用户数据**：`%LOCALAPPDATA%\Zime` 下的配置、个人词库、日志与语音模型归用户所有，本项目不收集、不上传。
- **再分发**：分发本项目的修改版本或安装包时，请遵守 GPLv3 的相应义务，并保留 `LICENSE` 以及第三方组件的许可与署名信息。

### 致谢所使用的开源软件

Zime 的实现离不开以下开源项目、词库与模型。感谢所有作者与社区的无私分享。

| 项目 / 软件 | 在 Zime 中的用途 | 许可证 |
|---|---|---|
| [Rust](https://www.rust-lang.org/) 及 Cargo 生态 | 开发语言、编译器、标准库与构建工具 | MIT / Apache-2.0 |
| [windows-rs](https://github.com/microsoft/windows-rs)（`windows`、`windows-core`、`windows-numerics`） | Windows Win32 / TSF / 图形 / 音频 / 网络 API 的 Rust 绑定 | MIT / Apache-2.0 |
| [iced](https://github.com/iced-rs/iced) 0.14 | 设置界面 GUI 框架 | MIT |
| [zip-rs](https://github.com/zip-rs/zip2)（`zip` 2.x） | 安装器与设置界面的 zip 解包处理 | MIT |
| [librime](https://github.com/rime/librime) 1.18.0 | Rime 输入法引擎核心（方案解析、候选计算、用户词典、同步） | BSD-3-Clause |
| [librime-lua](https://github.com/hchunhui/librime-lua)、[librime-octagram](https://github.com/lotem/librime-octagram)、[librime-predict](https://github.com/rime/librime-predict) | librime 插件（Lua 组件、语言模型与联想词支持） | BSD-3-Clause |
| librime 的依赖库（LevelDB、OpenCC、yaml-cpp、marisa-trie、glog 等） | 随 librime 运行库一同构建与分发 | 各自开源许可证 |
| [雾凇拼音 rime-ice](https://github.com/iDvel/rime-ice) | 全拼词库与输入方案基础（`rime_ice`） | GPL-3.0 |
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) v2.0.4 | 离线语音识别运行时与 C API | Apache-2.0 |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | sherpa-onnx 使用的神经网络推理引擎（`onnxruntime.dll`） | MIT |
| X-ASR 480ms 流式 Zipformer 模型（中英混说、带标点、int8，`Zime-voicepack-streaming-2026-06-05.zip`） | 默认离线语音识别模型 | Apache-2.0 |
| [SenseVoice-Small](https://github.com/FunAudioLLM/SenseVoice) | 历史「整句精修」兼容路径使用的识别模型（当前不作为默认下载档位） | MIT |
| [Silero VAD](https://github.com/snakers4/silero-vad)（`silero_vad.onnx`） | 语音活动检测与首尾长静音裁剪 | MIT |
| Cargo.lock 中列出的其余 Rust 依赖 crate | 构建与运行依赖 | 各自许可证（MIT / Apache-2.0 / BSD 等） |

同时感谢 [Rime 输入法社区](https://rime.im/)、雾凇拼音作者以及所有公开词库、模型与工具的贡献者。
