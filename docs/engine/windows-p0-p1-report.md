# Windows 10/11 P0/P1 实测记录（2027-01-02）

目标环境：办公室电脑 Windows 11 家庭中文版（`Microsoft Windows NT 10.0.26300.0`），
已安装 Zime 2.0.7 升级到 V2.1.1。Windows 10 实机不在本次范围（按要求搁置）。

## P0：Win11 兼容性 / 64+32 位 TSF / 安装升级卸载

### 1. 升级安装（2.0.7 → 2.1.1）
- 安装包：`Zime-2.1.1-setup.exe`，校验 size=`123402581`、SHA-256=`df853467...1330e57` 通过。
- 备份：安装前完整备份 `C:\Program Files\Zime` 与 `%LOCALAPPDATA%\Zime` 到
  `E:\test\zime-p0-backup-2.0.7`（用户数据 43 个文件）。
- 执行 `Zime-2.1.1-setup.exe /S /UPDATE`，退出码 0。
- 升级后：注册表 `DisplayVersion=2.1.1`；`Program Files\Zime` 文件齐全（`zime-server.exe`、
  `zime-settings.exe`、`zime-ctl.exe`、`zime_tsf_probe.dll`、`x86\zime_tsf_probe.dll`、`predict.tsv` 等）；
  用户数据 43 个原文件 0 丢失（运行后日志/词频更新属正常写入）。
- 开机自启键 `HKCU\...\Run\Zime` 更新为 `"C:\Program Files\Zime\zime-server.exe" --autostart`。

### 2. 64 / 32 位 TSF
- `zime-ctl status`：注册状态已注册（`Program Files\Zime\zime_tsf_probe.dll`），
  32 位注册为 `Program Files\Zime\x86\zime_tsf_probe.dll`。
- PE 机器码校验：64 位 DLL=`0x8664`，32 位 DLL=`0x014C`。
- 分别用 64 位和 32 位 Windows PowerShell 进程 `LoadLibraryW` 加载对应 DLL 并定位
  `DllGetClassObject`：均 `load_ok DllGetClassObject=ok`（32 位进程加载 64 位 DLL 正确返回 error 193，
  确认位数隔离正常）。
- 运行中 64 位宿主已加载探针 DLL：`explorer.exe`、`WorkBuddy-app.exe`、`msedgewebview2.exe`、
  `v2rayN.exe`、`OPWB.exe`。
- 本机 WPS Office 为 32 位程序（`wps.exe` PE 机器码 `0x014C`），已安装并位于 32 位注册路径；
  当前 WPS 进程未因本次测试自动切换输入法加载探针（需要人工在 WPS 内切到 Zime）。

### 3. 自动化回归
- 从桌面交互会话（Session 1）运行 `tools/regress.py --no-ui`：**385 项，PASS 363，FAIL 22**。
  - 失败全部集中在**状态栏显示/隐藏**和**全局热键**两组：终端通过计划任务在远程非前台桌面运行，
    状态栏窗口枚举为空、8 个全局热键均 `ERR hotkey busy`（服务端无法在当前窗口站注册热键），
    并非协议/词典/引擎失败。
  - 其余 proto、配置、词典、模糊音、表情/符号等均通过。
- 干净安装后在 Session 1 启动服务，`tools/regress.py --no-ui --only proto`：**71/71 通过**。
- 服务运行正常；`zime-server.exe` 在 Session 1 运行，管道就绪。

### 4. 卸载 / 重新安装
- 执行 `zime-setup.exe --uninstall /S`：
  - 已撤销输入法注册、清理开机自启、移除卸载项、移除快捷方式；
  - 安装目录移入回收站/被占用时改名 `Zime.old.<ts>`（因 explorer 等宿主仍加载 DLL，
    这是现有设计：重启后自动清理；本次未重启验证清理阶段）；
  - `%LOCALAPPDATA%\Zime` 配置与日志按设计保留。
- 再执行 `Zime-2.1.1-setup.exe /S` 干净安装：退出码 0，版本 2.1.1，文件与 32/64 位注册恢复，
  开机自启恢复；再次用 Session 1 启动服务后 proto 71/71 通过。
- 用户自定义配置（`config.ini`、热键、用户词）保留，未丢失。

### 未完成/受限项
- 状态栏与全局热键需要真实前台桌面会话（本机远程会话被锁屏/非交互导致 22 项失败）；
  需要一次本机解锁桌面后复跑 `tools/regress.py --no-ui` 或人工点测。
- 64/32 位 TSF 已做 DLL 加载/类工厂与注册表验证；未在 WPS 内人工切换输入法做上屏点测。
- `Zime.old.*` 残留目录的“重启后自动清理”未重启验证。

## P1：打包体积 / 发布流程 / 候选质量

### 1. 安装包体积构成（2.1.1）
payload：原始 **229,561,323 B**，zip 压缩 **122,638,715 B**，最终安装包 **123,402,581 B**
（压缩率约 53.4%）。压缩后分组：

| 分组 | 原始 B | 压缩 B | 压缩占比 |
|---|---:|---:|---:|
| rerank（长输入/词槽重排表） | 71,199,229 | 51,898,081 | 42.3% |
| dict（pinyin.full.lex） | 81,884,166 | 39,757,777 | 32.4% |
| abbrev（简拼索引） | 35,169,423 | 15,589,549 | 12.7% |
| app（宿主/引擎/设置可执行） | 18,407,463 | 7,145,726 | 5.8% |
| yaml（宿主词频 YAML） | 16,725,021 | 6,388,579 | 5.2% |
| data_small（标点/符号/emoji/英文/繁简） | 3,059,717 | 1,067,171 | 0.9% |
| short-word-freq.bin | 2,628,960 | 552,623 | 0.5% |
| x86 zime_tsf_probe.dll | 485,888 | 238,413 | 0.2% |

结论：重排表（42.3%）和词典（32.4%）占压缩体积 74.7%。Windows 包当前保留全功能；
可选优化项（未改安装器）：更高压缩率（zstd/LZMA 估计可再降 10~20%）、将宿主词频 YAML 转成二进制
（压缩后最多省数 MB）、长输入 rerank 作为可选数据包（需安装器与宿主降级逻辑配套，风险较高）。

### 2. 发布流程
新增 `tools/verify_release.py`，用于发布前校验：
- manifest 与 setup 的版本/文件名/字节数/SHA-256；
- 可选 `--payload` 校验 payload 必需文件（server、64/32 DLL、ctl、settings、manifest）并输出体积分组；
- 已对 2.1.1 实测：`[OK] Zime-2.1.1-setup.exe: version=2.1.1 size=123,402,581 sha256=df853467...`。

现有发布流程保持：PC `tools/pack.py` 打包 → 复制到服务器 → `gh release create v<ver>` → 官网更新。
打包后执行上述校验脚本即可避免错包/哈希不符。

### 3. 候选质量迭代
- 当前 V2.1.1 真实短输入 1,500 条：top1 **1288/1500 = 85.87%**，top7 **1473/1500 = 98.20%**；
  剩余 27 条 top7 未命中主要为单音节生僻义/多音字预期（如 `chong→种`、`xian→县`、`yi→亦`），
  属于强歧义或低频语义，继续堆词频规则容易误伤常用首选。
- 建议下一轮优先做可测的专项：为 2 音节词剩余错例建立独立回归集，再决定是否调整短词重排；
  每次候选改动仍必须通过 `engine-replay query,session`（220/220、449/449）与 bench gate。

## 追加：长时/压力与性能（2027-01-02）

在办公室电脑已安装 2.1.1 服务上运行 `zime-bench --trials 200 --md E:\test\p1_zime_bench.md`：
- 全部检查通过（含候选完整性、四方案、词库强度、压力循环、多客户端并发、配置恢复）。
- 延迟 P50/P99（持久连接）：
  - PING 0.019 / 0.081 ms
  - CAND `nihao` 0.355 / 0.719 ms；`zhongguo` 0.430 / 0.756 ms；长句 0.486 / 0.937 ms
  - FLIP 翻页 0.091 / 0.315 ms
  - CAND+COMMIT 两次往返 1.608 / 2.428 ms
- 压力循环前/后：工作集 64.5→65.7 MB（+1.2 MB），私有内存 289.3→289.7 MB（+0.3 MB），
  句柄 545→545（+0），GDI 0→0；无请求失败、无句柄泄漏。
- 注：该进程私有内存为 288~290 MB，明显高于未加载长输入重排表时的基线，主要来自 mmap/私有映射的
  重排表页；若做移动端/低配版应配合 core/extras 分层禁用 rerank。

（说明：本轮为协议级压测；实机 UI 状态栏/热键仍需前台桌面人工确认。）

## 追加：安装生命周期自动化（tools/win_lifecycle.ps1）

- 新增 `tools/win_lifecycle.ps1`：
  - `-Mode check`：备份并检查版本、文件、64/32 DLL PE、注册、自启、DLL 加载与导出、用户文件无丢失；
  - `-Mode upgrade`：备份 → `/S /UPDATE` → 校验；
  - `-Mode cycle`：备份 → `--uninstall /S` → `/S` 干净重装 → 校验。
- 已在本机实测 `check` 与 `upgrade`（2.1.1→2.1.1 覆盖）均 `RESULT FAIL=0`；
  备份目录 `E:\test\zime-lifecycle-backup\*`（含用户文件清单 JSON，可用于回滚）。
- 脚本使用 UTF-8 BOM 保存，兼容 Windows PowerShell 5.1；安装/卸载等待改用 `WaitForExit`，避免
  `/UPDATE` 拉起常驻 `zime-server` 导致 `Start-Process -Wait` 卡住。

## 追加：更高压缩率实测（未改安装器）

在服务器用同一批主数据文件测 `zstd -19`（对比现 ZIP deflate-9）：

| 文件 | 原始 | zstd -19 | 现 deflate 压缩（payload） |
|---|---:|---:|---:|
| pinyin.full.lex | 81,884,166 | 36,191,773 | 39,757,777 |
| abbrev.bin | 35,169,423 | 12,186,937 | 15,589,549 |
| base.dict.yaml | 16,609,293 | 5,267,409 | 约 6.39 MB 组总计 |
| 8105.dict.yaml | 115,728 | 54,387 | （含上组） |
| rerank-char.bin | 64,323,873 | 45,405,030 | rerank 组 51,898,081 |

- 仅上述大头估算，换 zstd 可再省约 12~13 MB（安装包约 123.4→110 MB 量级）；
- 但安装器 `crates/zime-setup` 目前只启用 `zip/deflate` 解码，改成 zstd/LZMA 需要改载荷格式、
  解码依赖与安装器自身体积，属于下一轮发布工程改造，本轮未切换默认格式。
- 低风险可做的小项：`engine/host` YAML 去注释/转二进制（最高约数 MB），不影响完整包默认功能。

## 追加：语音模型常驻内存治理（2027-01-02）

排查发现此前 289MB 私有内存并非文本引擎/重排表，而是 `%LOCALAPPDATA%\Zime\voice\models` 中已下载的
sherpa-onnx 流式语音模型被 `voice::spawn_warmup()` 在服务启动时自动加载常驻。实测：

- 隐藏语音模型目录（不预热）：工作集 61.8 MB / 私有 50.6 MB / 句柄 302；
- 有语音模型并预热：工作集 301.7 MB / 私有 283.9 MB；
- 对照 Rime（V1.6.7 基线）：工作集 143.3 MB / 私有 124.3 MB / 句柄 467。

改造：
- `voice_warmup` 默认 `0`：启动只写日志 `VOICE warmup skipped`，首次 `VOICESTART`/语音热键时懒加载；
  配置 `voice_warmup=1` 或 `SET voice_warmup 1` 可恢复启动预热；
- `voice_idle_secs` 默认 `300`（5 分钟，`30..86400`，`ZIME_VOICE_IDLE_SECS` 覆盖）；
  闲置释放后内存回落（实测 30s 阈值：284→70 MB 私有，93 MB 工作集；正常懒加载启动 49 MB/62 MB）；
- 宿主单测 102/102 通过。
