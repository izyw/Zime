# 变更记录（CHANGELOG）

格式参照 Keep a Changelog；版本号规则见 README「版本号管理」：Cargo 里维护三段版本号（当前 `2.1.6`，对外显示 `V2.1.3`；默认末段 +1、逢 9 进位并让末段回到 1，如 1.6.9 → 1.7.1；大版本里程碑可按用户指定取整百，如 2.0.0）。

## [V2.1.6] — 2027-01-02

- 设置 → 关于：新增「项目主页」与「官方网站」两个按钮，点击用系统默认浏览器打开 https://github.com/izyw/Zime 与 https://zime-site.github.io/（官网域名迁移目标）。
**改动归属：输入法（宿主）2.1.5 → 2.1.6；引擎保持 0.2.0（无引擎改动）**

- **修复在线更新卡在「正在安装…」**：打包顺序错误导致 payload 在重新编译前收集，2.1.4/2.1.5 安装包里打进了上一轮旧宿主二进制（server/settings 版本落后），安装完成后版本校验永远不匹配，界面一直停留在「正在安装…」。
  - 修复 `tools/pack.py`：先编译 64 位宿主程序与 32 位 TSF DLL，再收集并压缩 payload，最后编译嵌入 payload 的安装器；
  - 重新发布 V2.1.6，安装包内 server / settings / probe 均为 2.1.6 本版本二进制。
- 本版包含 V2.1.5 全部改动：移除候选窗小三角；紧凑状态栏“>”窄箭头（仅指向箭头时从箭头处单侧展开）；独立「我的词管理」窗口；统一「备份」标签页；选中底色/下划线色自定义；移除开机自启卡片；云端识别关闭时卡片收起；官网文案同步。
- 验证：宿主 104 passed / 0 failed；设置 15 passed / 0 failed；安装包静默安装后 `HELLO 5` 返回 `zime-server-2.1.6` 核对。
- 安装包 `Zime-2.1.6-setup.exe`（`123442176` 字节，SHA-256 `6e7bc2a11dc2fd57f75ba1dc06db0b11ec8d20359f2c7d5aaed0ac0ec10bbfe7`）。

## [V2.1.5] — 2027-01-02

**改动归属：输入法（宿主）2.1.4 → 2.1.5；引擎保持 0.2.0（无引擎改动）**

- 候选窗：移除指向光标的小三角。
- 状态栏紧凑模式：展开入口由「⋯」改为更窄的「>」，仅在鼠标指向「>」时展开；展开/收起时「>」的屏幕位置保持不动，从箭头处向左展开，避免两侧同时伸展；移出自动收起。
- 设置 → 词库：「我的词」与「学习数据管理」迁移到独立「我的词管理」窗口（`zime-settings --dict`），内分「我的词」「学习记录」两页；设置词库页只保留词库概况（附打开窗口按钮）与自定义短语，解决内容过长、入口重复。
- 设置 → 外观：将「选中底色」「选中下划线色」移到配色最前并统一命名，保留预设、自定义 `#RRGGBB`、恢复自动与实时预览。
- 设置 → 常用：移除「开机自启」说明卡片；输入法保持默认强制自启（服务端不再提供关闭入口）。
- 设置 → 语音：云端识别供应商为「关闭（仅本地识别）」时整张云端卡片收起，只保留标题与供应商选择。
- 官网：同步最新版本号、安装包大小与 SHA-256，重写候选窗、状态栏紧凑模式、设置页、独立我的词管理窗口等介绍文案及最近更新记录。
- 验证：宿主 104 passed / 0 failed；设置 15 passed / 0 failed；Win11 实机/截图核对。
- 安装包 `Zime-2.1.5-setup.exe`（`123437056` 字节，SHA-256 `7eb014d3fe7a48e38f9c244626957715a269e0324f5fec63bd9c500bc37d75ef`）。

## [V2.1.4] — 2027-01-02

**改动归属：输入法（宿主）2.1.3 → 2.1.4；引擎保持 0.2.0（无引擎改动）**

- 候选窗字体渲染启用类 macOS 灰度平滑参数：DirectWrite 灰度抗锯齿 + `NATURAL_SYMMETRIC` 自然对称光栅化 + gamma 1.8 + enhancedContrast 0.45，笔画更饱满细腻；Win11 截图复核清晰无粘连。
- 设置 → 外观新增「首选项背景色」（`sel_bg`）与「首选项下划线色」（`sel_line`）两个独立颜色选项，默认 `auto` 分别沿用强调色浅底与强调色；支持预设、自定义 `#RRGGBB`、恢复自动、`SET` 热更新与实时预览；关闭浅底开关仍可单独保留自定义下划线色。
- 验证：宿主 104 passed / 0 failed；设置 15 passed / 0 failed；Win11 候选窗截图检查字体平滑与配色方案。
- 安装包 `Zime-2.1.4-setup.exe`（`123437056` 字节，SHA-256 `8709229f8f611ad015af4eef5f880686d326fb59fdafbce2d2b824863456dacc`）。

## [V2.1.3] — 2027-01-02

**改动归属：输入法（宿主）2.1.2 → 2.1.3；引擎保持 0.2.0（无引擎改动）**

- 配色：设置 → 外观新增「首选项背景色」与「首选项下划线色」两个独立颜色选项（`sel_bg` / `sel_line`，默认 `auto` 分别沿用强调色浅底与强调色）；支持预设、自定义 `#RRGGBB`、恢复自动、`SET` 热更新与实时预览；关闭「首选项浅底开关」仍可只保留自定义下划线色。
- 候选窗字体：DirectWrite 灰度抗锯齿启用类 macOS 平滑参数（gamma 1.8、enhancedContrast 0.45、NATURAL_SYMMETRIC 自然对称光栅化），笔画更饱满细腻；Win11 截图复核清晰无粘连。
- **输入体验**
  - 新增上屏回退纠错：2~12 个纯汉字词/短语上屏后 5 秒内按 `Backspace` 可重新打开原拼音候选（`Esc` 恢复原文）；严格校验上下文与文档文本，失败自动放行普通删除。
  - 拼音串支持内部光标编辑：`←`/`→` 移动光标，字母在光标处插入，`Backspace` 删除光标前字母，`Delete` 删除光标后字母，`'` 在光标处插入；候选切换改为 `Tab`/`Shift+Tab`，候选窗拼音光标同步显示。
  - 纯英文输入词表未命中时自动补当前输入的大小写变体（如 `okr → okr/Okr/OKR`、`hello → hello/Hello/HELLO`）；仅对非拼音前缀生效，不打断 `zhongg`/`bug` 等中文拼音输入。
  - 候选窗多音节拼音预编辑分层显示（已完成音节浅墨、当前最后音节深墨）；新增指向光标的小三角（在光标下方时顶部朝上、翻到上方时底部朝下）。
  - 状态栏新增紧凑胶囊模式（默认开，`bar_compact`）：平时显示图标 + 中/英 + `⋯`，悬停展开全部按钮，移出自动收起；支持设置开关与 `SET bar_compact 0|1`。
- **设置与交互**
  - 设置 → 常用 → 输入辅助新增两个开关：上下文预测与短句补全（`predict`）、上屏后 Backspace 回退（`undo_backspace`）。
  - 设置 → 常用 → 状态栏新增紧凑模式开关。
  - 首启欢迎升级为三步向导（快速了解 → 输入辅助 → 开始使用，可上一步/下一步/跳过）。
  - 我的词新增按词/编码搜索、当前搜索提示与清空搜索。
  - 按键说明与 README 同步更新键位；`zime-settings --check` 新增 `undo_backspace` / `bar_compact` 字段。
- **验证**
  - 宿主单元测试 104 passed / 0 failed；设置测试 15 passed / 0 failed。
  - Win11 记事本实测：上屏回退重开候选、拼音串光标编辑（`nihao` + `←←` + `x` → `nihxao` → Backspace → `nihao` → 空格 → `你好`）。
  - Win11 实机验证状态栏紧凑模式：收起 98px、悬停展开 288px、移出收回 98px；候选窗小三角下方/上方两向截图检查通过。
  - 安装包 `Zime-2.1.3-setup.exe`（123436544 字节，SHA-256 `244adba2c6b485cfbee22af09b0d4829dd55a12390e5a39c767aa1891345c1ca`）。

## [V2.1.2] — 2027-01-02

**改动归属：输入法（宿主）2.1.1 → 2.1.2；引擎 0.1.9 → 0.2.0**

- **输入法宿主（2.1.2）**
  - 语音模型默认不再启动预热：`voice_warmup=0`，首次语音输入才懒加载（约 5~6 秒，采集先排队不丢语音）；配置 `voice_warmup=1` 或 `SET voice_warmup 1` 可恢复启动预热。
  - 新增语音引擎闲置释放：`voice_idle_secs` 默认 300 秒（5 分钟，范围 30..86400，`SET voice_idle_secs` 与 `ZIME_VOICE_IDLE_SECS` 可调）；闲置巡检动态读取配置并释放模型，下次语音再懒加载。
  - 实测（Win11）：无语音模型常驻时工作集 61.8 MB / 私有 50.6 MB / 句柄 302；带语音模型自动预热 301.7 / 283.9 MB；闲置 30s 释放后 93.3 / 70.1 MB；宿主测试 `cargo test --release -p zime-server` 102/0。
  - 新增 Windows 验收工具：`tools/win_lifecycle.ps1`（check/upgrade/cycle，备份/校验/回滚清单）、`tools/verify_release.py`（manifest/安装包/payload 校验）。
  - Win11 实测：2.0.7→2.1.1 升级用户数据 0 丢失，卸载/重装恢复注册与自启；64/32 位 TSF DLL PE/加载导出/注册验证通过；远程回归 363/385（22 项状态栏/全局热键受非前台远程桌面限制），干净安装 `--only proto` 71/71。
- **引擎（0.2.0）**
  - 新增 `engine-ffi` 跨平台 C ABI v1（`rlib`/`staticlib`/`cdylib` + `zime_engine.h`），覆盖引擎/会话/事件/候选/preedit/effect/选项/上下文时间/用户 TSV；FFI 边界捕获 panic，engine-core 保持 `#[deny(unsafe_code)]`。
  - 轻量数据分层：`WorkspaceOptions.extra_dirs`/`allow_missing_ext`、`Workspace::open_layered`、`engine-cli --extra-data/--allow-missing-ext`、`scripts/build_data_layers.py`；拆为 core（84,943,883 B）与 extras（108,999,068 B），分层与完整数据候选/分数一致。
  - 多个方案共用同一词典文件时只建立一份 mmap 视图并共享 `Lex`，减少重复映射/打开与校验；`engine-replay` 保持 220/220、449/449、top1 91.98%/top7 100%。
- **验证与工具**
  - `zime-bench --trials 200` 全过（CAND nihao P50 0.355 ms、长句 0.486 ms；压力后工作集 +1.2 MB、私有 +0.3 MB、句柄 +0）；发布校验脚本对 2.1.2 安装包核验通过。
  - 安装包 `Zime-2.1.2-setup.exe`（123408420 字节，SHA-256 `4a42aa37bbac5b6da9771c69d641165635118a279edc70ee4315728333e9ad1b`）。

## [V2.1.1] — 2027-01-01

**双字短词宿主展示重排（宿主 2.0.9 → 2.1.1；引擎代码保持 0.1.9，随包新增短词频数据）**

- **宿主（2.1.1）**
  - 对全拼 `rime_ice` 的双字完整词典词增加首页展示重排：当原首项在通用短词表中缺失/低频、且首屏内存在高频候选（词频 ≥120）时，仅交换首页 `items` 与对应 `slots`，保证展示顺序与 `COMMIT` 下标一致。
  - 增加公文领域双字词回退；只作用于首页展示层，不改引擎完整候选流，避免影响 `engine-replay` 会话翻页契约、上下文重排和用户短语/置顶词。
  - 新增宿主单测覆盖 `items`/`slots` 同步、领域回退、高频首选保护和边界条件；宿主编译及测试 `cargo test --release -p zime-server` **102 passed / 0 failed**。
- **引擎数据（0.1.9 不变）**
  - 新增 `engine/data/short-word-freq.bin`（2,628,960 B，131,448 条有序 2 字短词记录，mmap 二分查询）：由完整训练语料（82.58M 字符）重算通用词频，并结合公文 28 篇训练集生成领域权重；不增加引擎代码改动。
- **验证**
  - 办公室电脑真实管线：`tailang→太郎`、`dandang→担当`、`qingshi→请示`，`CAND` 首项与 `COMMIT 0` 一致，`slots` 同步通过。
  - 真实短输入评测：RS2 双字 432→438（+6）、GW2 公文双字 104→107（+3）、全集 1279→1288（+9）；官方 query top1 1335→1336（零回归、零破坏）。
  - 引擎 `engine-replay --modes query,session`：退出 0，会话 220/220、`EXPECT_COMMIT` 449/449、官方 query top1 91.98%、top7 100%；c8 会话基线翻页位置已适配纠错候选插入。
  - `engine-bench --repeats 3 --gate`：通过（冷启动 P99 3.4893 ms、长输入 P99 2.8692 ms、长退格 P99 2.8890 ms、kernel P99 0.3214 ms）。
  - 安装包 `Zime-2.1.1-setup.exe`（123402581 字节，SHA-256 `df85346782f6653c71fc751446c025a5a714d35b1074825bbd1bc41ed1330e57`）。

## [V2.0.9] — 2026-12-31

**上下文感知重排 v2、场景用户词库、长输入 beam40、邻键纠错补候选（宿主 2.0.8 → 2.0.9，引擎 0.1.8 → 0.1.9）**

- **引擎（0.1.9）**
  - 上下文感知重排：新增 `ctx-rerank.json`（17 维 LR：5 基础 + 4 字级 + 8 词级上下文特征，词级复用 `rerank-word.bin` 词表/最长匹配分词）；`Session::set_context_text` 保留末尾 160 字符，`apply_context` 以 gate 0.5 重排完整候选并含 `cache_bonus=0.8`（最近前文出现过的 ≥2 字词加权）；无上下文/无数据时行为不变。
  - 长输入优化：`rerank-char.json` 采用 `beam_width=40, nbest_full=40`（替代 0.1.8 的 32）；clean 2,834 句 top1 **799→814（+15，修18/回归3）**；Windows bench 长输入 P99 **3.5433 ms**、长退格 **3.5308 ms**、双拼长串 **0.8834 ms**、PSS 34.77 MB / 1 万词 37.38 MB，全部预算内。
  - 邻键纠错补候选：`neighbor_alternatives` 对合法拼音低分输入（len 4–12、完整候选首分≤0）生成单键邻键变体；高置信变体插入第 2/3 位，仅当存在汉字前文且 v2 上下文 logit 优势 > `corr_min_ctx_gain=0.5`、扣 `typo_penalty` 后分差 ≥ `corr_min_gap=0` 才置顶；原输出为空才置顶补充。带前文 typo 评测 1,524 条 top1 **285→394（+109）**，正常带前文组 top1/top7 零回归；官方无上下文 query top1/top7 保持 **1335/1457**。
  - 引擎测试 `cargo test --release --workspace` 全部通过；默认 replay 退出 0（会话 220/220、`EXPECT_COMMIT` 449/449、top1 91.98%）。
- **宿主（2.0.9）**
  - 探针：`predict=1` 且非敏感窗口时发送 `CAND ... P ... C <hex前文160字符>`，并支持按应用场景的 `S <hex词>` 回传；成功上屏纯汉字词写入本机 `scene_freq.tsv`（`exe\t拼写\t词`），敏感窗口跳过、不写原文日志。
  - 服务端：`CTX_TEXT` 透传上下文、`SCENE_WORDS` 首页前置/注入场景词（items/slots 同步，COMMIT 下标一致）；上下文重排默认仍由 `predict` 开关控制。
  - Windows 宿主 `cargo test --release --workspace` 通过（`TEST_EXIT=0`）；默认 replay/既有回归不退化。
  - 说明：`ctx-rerank.json`、`rerank-char.json`（beam40）随 `engine/data` 进入安装包；`predict` 默认关。

  - 安装包 `Zime-2.0.9-setup.exe`（122851618 字节，SHA-256 `66f924ac7483238f17814b2c591ea822d2b794d9ae7d624b3079d2faa0cbd256`）；`--no-build` 重打逐字节一致；随包含 `ctx-rerank.json`（17 维上下文重排模型）与 `rerank-char.json`（beam_width=40/nbest_full=40）。

## [V2.0.8] — 2026-12-31

**长输入词槽同音替换候选（宿主 2.0.7 → 2.0.8，引擎 0.1.7 → 0.1.8）**：长输入（≥10 音节）统计重排后，对 top1 完整候选做同音词槽替换扩展，尝试修复引擎束/候选池漏掉的同音词（如 `s2-0048`「随后潜入…」→「随后迁入…」）。

- **引擎（0.1.8）**：`rerank.rs` 增加可选词槽重排路径：
  - 数据：`engine/data/rerank-slot.bin`（4,975,988 B；145,178 词 / 51,229 同音词槽组，每组按词频前 25 同音词）与 `rerank-slot.json`（38 维混合 LR 权重）。
  - 流程：原有 27 维重排后取 top1 完整候选，按词槽表最长匹配切分，产品组合数 ≤512 时展开全部同音词替换；引擎候选与变体分别按各自池计算 base12 + 相对 12 维，再拼引擎 3 维与槽 10 维（替换数/比例/排名均值/max/权重均值/首末变化位置/位置均值/字符差异/池大小 log）打分；仅当最佳变体优于最佳引擎候选 ≥ gate_margin(-0.2) 且引擎 top1 分数 ≤ `max_engine_score=15000` 时注入候选首位。
  - 无 `rerank-slot.bin/json` 时行为与旧版完全一致；默认数据随包携带上述两文件，即默认启用。
- **验证**：
  - Windows `cargo test --release --workspace`：引擎 **137/0**、宿主 **254/0**；`accept.py --stage p2 --repeats 3` 退出 0（fuzz 10 万步 0 异常、replay 会话 220/220、`EXPECT_COMMIT` 449/449、整体 top1 91.98%、bench 13/13 预算内）。
  - `engine-replay` 默认/启用词槽均退出 0：会话 **220/220**、`EXPECT_COMMIT` **449/449**、整体 top1 **91.98%（1399/1521）**、`require` 违规 0。
  - `engine-bench --gate --repeats 3`：默认数据 长输入 P99 **2.48 ms** / 长退格 **2.48 ms** / PSS **33.22 MB**；启用词槽 长输入 P99 **2.74 ms** / 长退格 **2.71 ms** / 双拼长串 **0.71 ms** / PSS **34.06 MB**（1 万词 36.70 MB），全部预算内。
  - 大样本 clean 2,834 句：整体 top1 **799 → 803（28.19% → 28.33%）**；已覆盖 1,295 句 **799 → 799（61.70%，零退化）**；未覆盖 1,539 句 **0 → 4**；top1 变动 4 条全修复、0 回归。
  - 安装包 `Zime-2.0.8-setup.exe`（122815488 字节，SHA-256 `2e4f1b6b49c41f3d09b27139e3730c866c6d6bfd850ff2f0ec8052eb88d71a97`），`--no-build` 重打逐字节一致；随包首次带入长输入统计重排数据（`rerank-char.bin` 64 MB、`rerank-word.bin` 1.9 MB）与词槽数据（`rerank-slot.bin` 5.0 MB），安装包约 117 MB。

## [V2.0.7] — 2026-12-30

**简拼 v 容错 + 同码占位词词频排序；多音节首页补字前移（宿主 2.0.6 → 2.0.7，引擎 0.1.6 → 0.1.7，词库重建）**：用户反馈「传男不传女」这类组合在简拼下排错/打不出（`cnbcn` 首位「传女不传男」、`cnbcnv` 无候选；全拼正常）；`geiwo` 首页只有「给我 / 给」两项，翻第二页才有常用单字。

- **引擎（0.1.7）**：
  - 简拼含 `v`（ü 的常见补写）时去掉 `v` 再查一次（`cnbcnv` → `cnbcn`、`nv` → `n`）；
  - `encode_abbrev`：同码同分且整段为占位词（`phrase_lib`）时按 `zh_wordfreq.tsv` 词频重排并加 1 分/档微差（`cnbcn` → 传男不传女 先于 传女不传男）；`base` / `zime_extra` 真实词权重不变；
  - `assets/lm/zh_wordfreq.tsv` 增 1 条 Zime 手工补充词频「传男不传女 200」（`NOTICE.md` 注明）；重建数据：`manifest.bin` 919 B `511d6de1…`、`abbrev.bin` `cab025ab…`、`pinyin.full.lex` 81,884,166 B `6067e0d5…` 不变。
- **宿主（2.0.7）**：
  - `LongState::home_taken`：多音节补充字页在首页候选不足一页时把前几项提前并入首页（`PSlot::Long` 原槽位，上屏仍为「前缀整句 + 该字」）；`long_extra_total`；`long_extra_page` / `long_flip` / `long_active` 按剩余补充字计页；`page_items` 重绘首页时补回；
  - 新增单测 `long_extra_pages_respect_home_taken`；本机 `user.tsv` 清掉误学「给握」1 条（备份 `.bak-fix2-20261230`）。
- **验证**：
  - 引擎 `cargo test --release --workspace` **134/0**（Linux）/ 137/0（Windows）；`engine-replay` 退出 0：top1 **91.98%（1399/1521）**、top7 100%、会话 220/220、`EXPECT_COMMIT` 449/449；
  - 宿主 `cargo test --release --workspace` **254/0**；`tools/regress.py --no-ui` 387 项（PASS 385 / FAIL 2（真实按键注入受远程会话环境限制，功能项全过））；`/S /UPDATE` 后握手 `OK 5 zime-server-2.0.7`；
  - 真机实测：`geiwo` 首页 7 项「给我 给 我 握 窝 卧 沃」（翻页「喔 倭 涡 龌 蜗 渥 斡…」）；`cnbcn` / `cnbcnv` 首候选「传男不传女」；
  - 安装包 `Zime-2.0.7-setup.exe`（70601445 字节，SHA-256 `f3743c0dd43d4acf437deced4514819fbc940d2d9ab17e7fcc45641501e92a10`），`--no-build` 重打逐字节一致。

## [V2.0.6] — 2026-12-30

**假词治理（宿主 2.0.5 → 2.0.6，引擎 0.1.5 → 0.1.6；词典重建）**：用户实测候选里出现大量「编造的、事实不存在的词」，甚至排在真词前面（`geiwo` → 给握、`zhendeci` → 真的此、`jilingchong` → 吉林冲/级林冲/吉林充/集林冲、`woxiwang` → 我西望）。从引擎、词典、用户学习层三处根治。

- **引擎（`engine-core`，0.1.6）**：
  - 短输入主切分的多边拼接不发射：`rank.rs::ASSEMBLED_MAX_SYLLABLES = 3`；`pipeline.rs` 对 `k == ctx.min_syl && k <= 3` 的主切分，凡切分边数 `edges >= 2` 的拼接（完整覆盖与部分覆盖前缀）一律跳过，词典整词（`edges == 1`）与单字候选不受影响——`gei+wo` 的「给握」、`zhen+de+ci` 的「真的此」这类编造词不再出现；≥4 音节长句拼接与次级切分路径不变；
  - 次级切分纯单字整句不发射：`k > ctx.min_syl` 且 `edges == k`（每个音节都是一个单字）的整句候选跳过（修 `nihxao` 的 你哈哦/尼哈哦）；
  - 词典碎片过滤 `rank.rs::is_fragment_word(text, base)`：代词开头（我/你/他/她/它/咱/俺/您）+ 3 个纯汉字 + `base < 31_133`（权重 < 2000），在 `abbrev_candidates`、`emit_prefix_key`、`translate_path` 三处词典循环生效；保留 我爱你（169455）/ 你好吗（24275）/ 我明天（19955）等有语料权重的真实口语，2 字一律不动（长案/信安/何难/考释等低权真词受保护）。
- **词典（`engine-compiler`）**：
  - `phrase_dropped_pronoun_phrase`：占位短语库（ext / tencent）中「代词开头纯汉字 3 字」条目不编译（`skipped_pronoun_phrase = 3115`），避免统一占位先验 100_000 压过同键真词（`nihaoma` 的「你好嘛」压「你好吗」）；≥4 字组合短语保留；
  - `calibrate_phrase_lm`：同键只要存在 base 真实词（`!phrase_lib`）即把占位短语整组降权（不再要求占位分高于真实词最高分）；本轮校准：词频条目 136,547，改分同键组 17,409（降占位 18,795 条、重排 1,910 条）；
  - 正式数据重建（`E:\test\engine\data`，旧数据备份 `data-old-20261230`）：1,882,936 条目 / 1,746,593 键 / 1,867,506 词文本，`pinyin.full.lex` 81,884,166 字节（78.09 MB），音节表 414。
- **用户学习层（宿主 `zime-server`）**：
  - `correct::chars_match_spelling(word, spelling)`：词表未就绪时放行；否则要求单词逐字为汉字、拼写为纯字母，按「字数 = 音节数」回溯匹配（多音字与切分歧义任一可行即算匹配）；
  - `learned_add` 写入前拒绝读音与拼写不符的自造词（日志 `LEARNED skip 读音与拼写不符`）；`learned_list` 读取时过滤残留的不符条目；
  - `inject_words` 改为返回 `(head, tail)`：引擎候选里已有「字数 = 音节数」的完整汉字词时，自造词库只追加到候选尾部，不再抢首页；没有完整词时仍前插；`page_items` 首页与 demo 兜底路径同步；
  - 清理本机历史误学数据（`%LOCALAPPDATA%\Zime`，均留 `.bak-20261230` 备份）：`learned_words.tsv` 83 → 56 行（删 27 条，如 `woxiwwang 我西望`、`ggeiwo 给握`、`wentri 问提`）、`user\user.tsv` 260 → 249 行（删 11 条）、`userfreq.tsv` 9,027 → 8,999 行（删 28 行）。
- **语料同步**：`gen_session_scripts.py` 的 s06 / s07 / s13 / s14 期望改为真实单字分页（不再出现 尼好/你号/你哈哦/尼哈哦）；`gen_c14_scripts.py` 13 条 body 反向同步（回环 13/13，干跑 53/53 通过）；`gen_c14_scripts.py` 干跑 `dry run 全过`。
- **验证**：
  - 引擎 `cargo test --release --workspace` **137/0**；宿主 `cargo test --release --workspace` **253/0**（新增 `chars_match_spelling_checks_each_syllable`）；
  - `engine-replay`（新引擎 + 新数据）退出 0：会话 **220/220**、`EXPECT_COMMIT` **449/449**、`require` 违规 **0**、整体 top1 **91.98%（1399/1521）**、top7 100%、C1 93.96%（基线 92.15%）、C2 100%、C8 100%；
  - `engine-fuzz` 100,000 步 ok（提交 6,507 步 / 44,238 字，panic 0、不变量 0、error 0）；
  - `accept.py --stage p2`（`E:\test\engine\accept-p2-2.0.6`）退出 0：build、data、tests.engine 137/0、tests.zime 253/0、privacy、fuzz、replay、migrate 全绿；bench 12/13 预算内、PSS 26.932 MB（1.2× 容差内）、1 万词 29.975 MB；
  - 实测（引擎 + 正式数据）：`geiwo` → 给我 / 给（无「给握」）；`zhendeci` → 真的 / 震得 / 针的 / 贞德 / 朕的（无「真的此」）；`jilingchong` → 机灵 / 激灵（无「吉林冲/级林冲/吉林充/集林冲」）；`woxiwang` → 我希望（无「我西望」）；真实 `user.tsv` 下 `kaihsi` → 开始、`yihou` → 以后、`wenti` → 问题、`shouxuanxiang` → 首选项；
  - `tools/regress.py --no-ui` **387/387**（装前 2.0.5 服务、装后 2.0.6 服务各一次）；`accept.py --stage p3 --skip-real --with-zime` 退出 0（G1 13/13、G2 1/1、G3 1/1；G4 清单待用户确认）；
  - 安装包 `Zime-2.0.6-setup.exe`（70,528,950 字节，SHA-256 `dffb05293da30556c9d72be76cef0d9b34ba4e18d6511cddf069670ed5629d0a`）载荷 69,767,074 字节（原始 147.7 MB → 压缩 66.5 MB），`--no-build` 重打逐字节一致；
  - `/S /UPDATE` 静默安装后握手 `OK 5 zime-server-2.0.6`，安装目录 `engine\data` 与构建产物一致（`manifest.bin` 919 B `3f685da1…`、`pinyin.full.lex` 81,884,166 B `6067e0d5…`）；
  - 组件大小/哈希：`zime-server.exe` 3,243,008 `e71e225ba665cf5157d96bb18f773a874b42c5b9d20501144c04866134773f70`；`zime-settings.exe` 13,306,368 `c063d86b21a7d698fca25589f59567f6c1e49c18b9bcd0edf7cea7e4e0580fa0`；`zime-ctl.exe` 430,080 `a9082d5db75af0d29358a5e4009c9081f2cfb106c6c969aeb57a6f506cdb0b5e`；`zime_tsf_probe.dll`（x64）528,896 `d985f78196c01bb650982ae0702b4d269f7072c7aa2f2ffe8f2471b5c49a1c17`；`x86\zime_tsf_probe.dll` 437,760 `d6e212b6ce58a869835fb8dea0ea96e1e3f73a6b574328ef1acae824919b8cf9`。

## [V2.0.5] — 2026-12-30

**体验细节 8 项（宿主 2.0.4 → 2.0.5，引擎 0.1.5 不变）**：后台自动检查更新、安装包瘦身、开机自启开关、安装器占用提示、候选窗预热与连打不跳、状态/诊断可读性、配置迁移核实。

- **后台自动检查更新（`update_auto`，默认开）**：
  - 设置「更新」页新增「启动后自动检查更新」开关；服务启动 25 秒后首查、之后每 6 小时一次（线程 `zime-update-check`），只拉公开更新清单（GitHub Releases `manifest.txt`）与 `zime_reg::VERSION` 比较，不自动下载安装、不传任何本机信息；
  - 有新版本时仅在状态栏图标点一个红点：右键菜单打开设置「更新」页；设置页可手动关闭，关闭后清理红点；`SET update_auto <0|1>` 落盘并即时生效；新增单测 `parse_updatecheck_reads_flag_and_latest`；
  - 配置导入（`CFGIMPORT`）后 `update_auto` 立即生效：开 → 立刻重查一次，关 → 清掉红点。
- **安装包瘦身（主包 79,042,877 → 70,568,120 字节，约 −8.47 MB）**：
  - 语音运行库 `sherpa-onnx-c-api.dll`、`onnxruntime.dll`、`onnxruntime_providers_shared.dll` 与 `silero_vad.onnx` 移出主包，改由语音包随模型分发到 `models\<id>\runtime\`；
  - `crates/zime-server/src/voice.rs`：`lib_dir()` 依次取 `ZIME_VOICE_LIB` → 程序目录（含完整运行库时）→ 模型 `runtime\` → 旧布局 → 程序目录；`vad_model_file()` 同步支持模型 `runtime\`；新增单测 `lib_dir_falls_back_to_installed_pack_runtime`；
  - `tools/make_voice_pack.py` 增 `--runtime-dir` / `--vad`，运行库写入 zip 的 `<id>/runtime/…` 并记入 `manifest.txt`（file / size / sha256）；`tools/pack.py` 不再拷贝运行库与 VAD；
  - 升级安装时 `crates/zime-setup/src/main.rs` 新增 `remove_legacy_voice_runtime`：清掉旧版留在安装目录的 4 个运行库，避免继续被「程序目录优先」规则加载；
  - 新语音包 `Zime-voicepack-streaming-2026-12-30.zip`（141,060,352 字节，SHA-256 `1e1724583a3c787ee4414838f1dd3570fcb3d30e2fda131f3861d1ea25d13ed6`，解包 191,905,179 字节）发布在 Release `voicepack-2026-12-30`，客户端默认下载地址与分档指向新包。
- **设置「常用」页新增「开机自启」开关**：
  - 开/关即时写/删当前用户启动项 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Zime`（`"C:\Program Files\Zime\zime-server.exe" --autostart`），成功才落盘；
  - 失败时状态栏显示原因并保留原设置（服务端回 `ERR autostart <hex 详情>`，设置端解析为「写入系统启动项失败（…），已保留原设置」）；卡片支持恢复默认。
- **更新后占用提示**：安装器结束检测仍加载旧版探针 DLL 的宿主进程（WPS / 浏览器等），逐个列出并提示关闭重开，新版本才会生效。
- **候选窗细节**：
  - 首帧预热 `warmup_first_frame`：启动时按光标所在屏 DPI 预建候选窗离屏缓冲，并在窗口 DC 上测量正文/选中/序号/拼音/空态等字体样本串，减少首次弹出的字体与缓冲延迟；
  - 连打时若上一帧出现动效尚未播完，先收掉旧动效再按新内容刷新，避免旧动效帧套新几何回跳；`clamp_candidate_pos` 单测新增负坐标上方副屏与超宽窗口断言。
- **`zime-ctl status` 可读性**：首行显示注册表实际生效的 DLL 路径（未注册才回退开发构建），开发构建另列副行；「服务」行按生效 DLL 同目录推服务路径。
- **诊断包增强**：`export_diag` 新增 `overview.txt` 一页概览——版本 / 注册状态 / 安装目录 / x64 与 x86 DLL 存在性 / 服务状态（管道可连 + PING）/ 开机自启项 / 仍加载探针 DLL 的宿主进程 / `server.log` 与 `probe.log` 各最后 20 行；关于页说明文案同步。
- **配置导入导出核实补强**：复核 `CFGEXPORT` / `CFGIMPORT` 既有链路（脱敏、白名单、`.bak` 回滚、保留本机 `voice_key`、导入后即时应用外观/状态栏/热键/自启/自动更新），补单测并实测换机迁移链路。
- **验证**：
  - 宿主 `cargo test --release --workspace` **252/0**；`tools/regress.py --no-ui` **387/387**（装前装后各一次）；
  - `Zime-2.0.5-setup.exe`（70,568,120 字节，SHA-256 `81159076ac8223b10753f5dc0f00dd5eb97af28d1dab88cacc6052b8c4993d7c`）载荷 69,806,244 字节（原始 147.8 MB → 压缩 66.6 MB）；
  - `/S /UPDATE` 静默安装后服务为安装版 `C:\Program Files\Zime\zime-server.exe`（PID 14916），旧版 4 个运行库已被安装器清理；`zime-ctl status` 首行为 `C:\Program Files\Zime\zime_tsf_probe.dll`，注册状态 64/32 位均为安装目录，服务行指向安装目录；
  - 管道实测：`SET autostart 0/1` 同步删/写 Run 项、`SET update_auto 0/1` 落盘生效、非 1 值按 0 处理；`CFGEXPORT` → 改备份 `autostart=0`、`update_auto=0` → `CFGIMPORT` 后 `CONF` 为 0 且 Run 项删除，导入原始备份恢复为 1；
  - 设置页实测（`ZIME_SETTINGS_TAB`）：更新页「启动后自动检查更新」开关显示并默认开；通用页「开机自启」卡片点击关闭 → 「设置已保存并生效」→ `CONF autostart=0` 且 Run 项删除；再点开 → 恢复为 1；关于页导出诊断包生成 `Zime-diag-20261230-112702.zip`，其 `overview.txt` 含上述全部字段；
  - 语音：`VPACKIMPORT` 导入 `Zime-voicepack-streaming-2026-12-30.zip` 成功（2.0 s），`models\x-asr-…\runtime\` 落盘 4 个文件、`VPACKLIST` ok=1；`zime-voice-cli decode --lib <模型>\runtime` 识别测试音频输出「今天天气不错，我们出去走走」（sherpa 2.0.4）；
  - 组件大小/哈希：`zime-server.exe` 3,232,768 `8eca1515b63cbd5b332cd2fc37aeeed2a168bd847b3b7dd4f45ed1cbae14ea46`；`zime-settings.exe` 13,306,368 `786296474f33529b9445a439eddbc1489e418142b2e6acd5960dead6b5566aa7`；`zime-ctl.exe` 430,080 `325626cd77a6bae51aeb362975a7df6821064ce653337400429c513fc8a10576`；`zime_tsf_probe.dll`（x64）528,896 `d1d88ac3ed7ee32e6ac4f8aeaf5661e3b5bce76347cd141d10b670252ea9f5fb`；`x86\zime_tsf_probe.dll` 437,760 `34ee6dd5d84e8a7bca7e76d50120302f971764325ee67f5e705ac668b5ab1a27`。

## [V2.0.4] — 2026-12-30

**32 位程序输入支持（宿主 2.0.3 → 2.0.4，引擎 0.1.5 不变）**：针对反馈「在 WPS 里不可用，打不出拼音，怎么切换都是英文输出」。

- **根因**：WPS 为 32 位程序，而 Zime 此前只在 64 位注册表视图登记 TSF 组件（`HKLM\SOFTWARE\Classes\CLSID\{8E8E…}\InprocServer32` 仅 64 位视图有键），32 位宿主进程查找组件失败，切换后不进入 Zime 输入态，只能输出英文。
- **32 位 TSF 组件随包分发（`tools/pack.py`）**：构建 `i686-pc-windows-msvc` 目标下的 `zime_tsf_probe.dll`（PE machine `0x14c`，437,760 字节），写入载荷 `x86\zime_tsf_probe.dll`；载荷 21 个文件，压缩前 169.4 MB → 压缩后 74.7 MB，安装器 exe 0.72 MB。
- **注册/反注册（`crates/zime-reg/src/lib.rs`）**：
  - 新增 `register_tip_x86`：64 位进程以 `RegCreateKeyExW(..., KEY_WRITE | KEY_WOW64_32KEY)` 写 32 位视图 `Software\Classes\CLSID\{8E8E…}\InprocServer32`（默认值 = `x86\zime_tsf_probe.dll` 绝对路径、`ThreadingModel=Apartment`）；`register_tip` 尾部检测同目录 `x86\zime_tsf_probe.dll` 存在即登记（开发期无该文件的目录自动跳过）；`write_raw` 拆出 `write_raw_ex` 支持透传 `REG_SAM_FLAGS`；
  - `unregister_tip` 增 `delete_tree_x86`：把 `Software\Classes\…` 映射为物理键 `Software\Classes\WOW6432Node\…` 后复用 `delete_tree`（`RegDeleteTreeW`），卸载后 32 位视图 CLSID 无残留；新增 `registered_dll_path_x86` 供状态查询；
  - 新增单测 `x86_dll_lives_under_x86_subdir`；CTF LanguageProfile/Category 与用户输入法列表由 64 位注册写入后系统自动镜像到 `WOW6432Node`，无需重复写。
- **安装器与部署工具**：
  - `crates/zime-setup/src/main.rs`：控制台与 GUI 安装流程均校验 `x86\zime_tsf_probe.dll` 存在并纳入安装自检列表，缺文件即报错退出；
  - 卸载修复：`uninstall_files` 在 `stop_server` 前先把 `zime-server.exe` 改名为 `zime-server.exe.old.<unix秒>`，防止清理期间加载着 DLL 的宿主自动把服务拉起导致安装目录移不进回收站（此前卸载退出码 1、目录残留）；
  - `crates/zime-ctl/src/main.rs`：`deploy`/`install` 同步 `x86\zime_tsf_probe.dll`，`uninstall` 一并删除，`status` 增加「32 位注册」路径显示。
- **验证**：
  - 宿主 `cargo test --release --workspace` **250/0**（含新增单测）；`tools/regress.py --no-ui` **387/387**（装前装后各一次）；引擎未改（0.1.5，`manifest.bin` `5f7b66bd…` 不变）；
  - `Zime-2.0.4-setup.exe`（79,042,877 字节）`--no-build` 重打逐字节一致；`/S /UPDATE` 静默安装后 64 位与 32 位 `InprocServer32` 分别指向 `C:\Program Files\Zime\zime_tsf_probe.dll` 与 `C:\Program Files\Zime\x86\zime_tsf_probe.dll`（`ThreadingModel=Apartment`），安装文件与载荷逐字节一致，服务正常启动（PID 38556）；
  - 删除 32 位 CLSID 后重跑安装器可重新写回；卸载后两个注册表视图均无 CLSID 残留、安装目录成功移走（被占用时改名为 `Zime.old.<stamp>` 入重启删除队列）；
  - 32 位 PowerShell 进程 `CoCreateInstance` 成功加载 `C:\Program Files\Zime\x86\zime_tsf_probe.dll`；32 位进程经 `TF_PROFILETYPE_INPUTPROCESSOR` 激活后加载该 DLL；服务日志有 32 位 WPS 进程 `IMEACTIVE on=1` 记录；真实 WPS 中的按键上屏需重启 WPS 后复测。
  - 组件哈希：`zime_tsf_probe.dll`（x64）528,896 字节 `5de3fd10f152b0fa9f12af65a666f8be99b3353808ddb6986bf606a6f87ad46c`；`x86\zime_tsf_probe.dll` 437,760 字节 `017b587a14432e0a3d083e0cf6e922f9a02c423ed8c79e6dc720d13dd669bf74`；`zime-server.exe` 3,229,696 字节 `580faaf69173abfeab3dea847becdc1fb13ea8652ffade4dcde691f93a41b38e`。
安装包 `Zime-2.0.4-setup.exe`（79,042,877 字节，SHA-256 `667a4da9f67772c23e0603cb7af4c88efe3a11659058d13ff5e3c259d492bfdd`）。

## [V2.0.3] — 2026-12-30

**候选窗逐键流畅度修复（宿主 2.0.2 → 2.0.3，引擎 0.1.5 不变）**：针对反馈「随着打字母的过程候选窗一闪一闪的，不丝滑」。

- **根因**：逐键刷新走「直接往窗口 DC 绘制整帧（实测 16–24 ms）→ `SetWindowPos` 改几何与尺寸 → 再等 `WM_PAINT` 补画」的多步流程，`WM_ERASEBKGND` 还会先擦背景；DWM 在绘制中途与两步更新之间合成出「铺好底未画完字」「旧内容套新尺寸 / 新内容被旧宽度裁切」「双箭头并存」的过渡帧，肉眼即闪烁。
- **整帧离屏合成 + 原子上屏（`crates/zime-server/src/window.rs`）**：
  - 线程局部 32 位 top-down DIB 后缓冲（`BackBuf`，只增不缩），整帧先渲染到后缓冲，绘制不维护的 alpha 通道统一补 `0xFF`（`opaque_back`），再以 `UpdateLayeredWindow(ULW_ALPHA)` 把**位置、尺寸、内容、整窗不透明度**一次提交，消除半帧与两步更新之间的中间态；
  - 出现动画（上浮+淡入）、翻页淡入、隐藏淡出、悬停/选中重绘全部改为用 `present()` 重放同一后缓冲并带 alpha 提交；`SetLayeredWindowAttributes` / `LWA_ALPHA` / `SWP_SHOWWINDOW` 全部移除，`WM_ERASEBKGND` 返回 1（不交系统擦背景），各 `InvalidateRect` 改为不擦背景；
  - 首次出现：先 `present(..., 0)` 定位定格 → `raise_topmost` → `ShowWindow(SW_SHOWNOACTIVATE)` → 15 ms 定时推动出现动画，首帧可见延迟由约 150 ms 降到约 4.5 ms；`WM_PAINT` 仅按最近上屏几何/不透明度重放后缓冲（DPI 切换 / 系统强制重绘时不闪）；
  - 保留 `WS_EX_LAYERED` 与 `WS_THICKFRAME`，DWM 圆角与投影、`cand_opacity` 整窗不透明度、`reduced_motion` 减弱动效行为不变。
- **实测（`diag_multi.py` / `diag_seq2.py` / `diag_burst.py` / `diag_flip.py` 抓屏帧分析）**：
  - 逐键 9 个过渡（`jin → jint → … → jintiantianq`）过渡中间帧 **0**（改造前 9/9 键在 23–43 ms 出现中间帧）；
  - 单键突发抓帧：按键后由旧帧直接跳到完整新帧，无半行/旧箭头残留；
  - 翻页淡入后稳定帧与满不透明参考帧零差异；隐藏淡出后窗口隐藏；
  - 首次出现：按键后约 4.5 ms 窗口可见（内容已完整，淡入/上浮动效按 120 ms 完成）；`server.log` 无上屏失败。
- **验证**：宿主 `cargo test --release --workspace` **249/0**（16 个测试程序）；`tools/regress.py --no-ui` **387/387**；`/S /UPDATE` 静默覆盖安装后握手 `OK 5 zime-server-2.0.3`、`zime-server.exe` SHA-256 `a78cf870ac54f8ff5b53f84d4776044968fdee8542d1b08e5df6acb7e847c6cd`，装后回归 **387/387**；引擎未改（0.1.5，数据 `manifest.bin` `5f7b66bd…` 不变）。
安装包 `Zime-2.0.3-setup.exe`（78,821,484 字节，SHA-256 `d6667b1f2774aa7141d729f80c461c7a3fc48cc02be17c12d0d007289a19c42e`）。

## [V2.0.2] — 2026-12-30

**词库质量与输入纠错修复（引擎 0.1.4 → 0.1.5）**：针对反馈「词库里出现很多不常用、甚至不是词的候选；模糊音和纠错有问题，想打的字词打不出来」的三项修复。

- **占位短语降权（编译器 `calibrate_phrase_lm`）**：
  - 降权判定由「占位分高于同键真实词最高分」改为「同键存在真实词典词、且该真实词在词频表有记录（`f > 0`）」即整组下沉：此前如 `fuwuqi` 的 tencent 占位词「副武器」(权重 100) 低于「服务器」(500960) 不触发降权，却仍靠整词加成挤进首屏；
  - 新增 `PHRASE_DEMOTE_GAP = 16×4096`：降权后 `max_real − 16×SCALE − 1 − tier`（基础分饱和到 0，只余整词加成），占位词不再参与首屏竞争（`fuwuqi` 的 `副武器` 16437 → −30720 掉出首屏）；未冲突的占位短语（只在长句里拼接使用）保持原权重；
  - 重建数据：1,886,290 条目 / 1,749,469 键 / 1,870,619 词文本，`pinyin.full.lex` 82,002,235 字节，`manifest.bin` 919 字节；词频校准 136,547 词条、改分同键组 3594（降占位 3188、重排 1910）；`engine-compiler verify` 通过（两次重建逐字节一致）；新数据已随包部署；
  - 已评估并回退两种「整词存在即抑制拼句」方案（`whole_word && edge_count≥2`、`whole_word && tail_word_single`）：均导致 `qingnian` 的 `请你按`、`tashiwodepengyou` 的 `他是我的朋友`、`nihaoma` 会话分页等 C2/C3/C7 必需项回归；未设整词加成门槛（已撤销的 `EXACT_WORD_MIN_BASE` 曾令 8 条 C3/C8 必保同音词掉出 top7）。`fuwuqi` 的 `服务起/服务气` 属 DP 束拼接，`种过/点化/快了` 等为 base 词库既有低权重实词且受 C3/C8 语料保护（如 `zhongguo` top7 须含 `种过`、`youxi` top7 须含 `有喜/右膝`），保持可见但分数远低于首候选。
- **模糊音增强**：
  - `pinyin::segment_fuzzy` + `pinyin::fuzzy::fuzzy_token_id`：全拼开启模糊音时，非规范音节串可按掩码映射回规范音节（`zuang` + zh-z → `zhuang`、`suang` + sh-s → `shuang`、`cuai` + ch-c → `chuai`），精确规范切分仍优先；双拼不走此路径；
  - `fuzzy_variants`：单音节替换 `cost=1`，另在 2–6 音节短跨度补双音节同时替换 `cost=2`，每跨度上限 `MAX_FUZZY_VARIANTS=96`；`build_fuzzy_hits` 按 `base − cost × FUZZY_SYLLABLE_PENALTY` 排序；
  - `FUZZY_SYLLABLE_PENALTY` 由 `2×SCALE` 降为 `1×SCALE`（双音节为 2×），模糊命中（`hit.cost != 0`）不给整词精确加成；常用单音节模糊词不再被压到首屏之外（`siji`+sh-s → 实际、`lihao`+n-l → 你好）。
- **纠错增强**：
  - 新增「移动一个字母」（`jiasngu` → `jiangsu`）、「补一个漏打字母」（字母表 `iunghaeov`：`beijng` → `beijing`、`zhonguo` → `zhongguo`、`zhogguo` → `zhongguo`）、「改一个错字母」（`nohao` → `nihao`、`nihap` → `nihao`），这三类仅对 5–10 字母启用；`MAX_ALTERNATIVES` 16 → 64；长度 > 16 的非法串不再纠错；枚举顺序：相邻对调 → 删字母 → 移动 → 补字母 → 改字母；
  - `typo_penalty`：同长单字符替换且新旧字母在键盘上不相邻时扣 `1×SCALE`，邻键错键不扣（`nihap` 优先纠正为 `nihao` 而非 `nihai`）；`CORRECTION_GOOD_SCORE = 20_000`：某纠正拼写首候选分（扣罚后）达到该值即提前结束备选探测，控制延迟；
  - `INCOMPLETE_NEXT_MIN_BASE = 40_000`：不完整前缀尾串补全键 `S+[c]` 的最低词条基础分（挡住占位短语与低频词，保留 `guojiaoweih` → 国际奥委会、`fuwuq` → 服务器）；
  - `ENGLISH_EXACT_BASE` 由 `−6×SCALE` 改为 `−5×SCALE`：英文精确候选在首屏仍可见（`beijing` → Beijing 约第 9 位）；
  - 会话工具输入校验：`Session::on_text` 要求含数字/表达式字节的整串 raw 仍处于工具输入态（如 `r3` 后再接字母则 Beep），不留非法 raw；fuzz 不变量允许合法工具态字符，模糊时音节上界用 `segment_fuzzy`。
- **宿主 2.0.2 排序适配**：`zime-server::rank_items` 的 `word_tier` 对尾音补全候选（读音为输入真前缀，`fuwuq` → 服务器、`kexuefazhangua` → 科学发展）视为 tier 2 与精确整词同层，不再被字数/音节数机械分层压后。
- **测试与门禁**：引擎 `cargo test --release --workspace` **137/0**（14 个测试程序）；宿主 **249/0**（16 个测试程序）；`engine-replay` 退出 0（整体 top1 **91.91%（1398/1521）**、top7 100%、C1 **93.96%**、C2 100%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0）；`engine-fuzz` 100,000 步 `ok`（panic 0、不变量 0、error 0）；`engine-bench --gate --repeats 3` 通过（PSS 26.4–26.6 MB 在 1.2× 容差内、1 万词 29.2–29.8 MB）；`tools/regress.py --no-ui` **387/387**；`engine/scripts/accept.py --stage p3 --skip-real --with-zime` 退出 0（G1 13/13、G2/G3/G4 各 1/1，`zime.sim`、`zime-bench` 0 FAIL、`zime.regress` 387/387、`zime.rare_words` 120 词/378 字 PASS）。
安装包 `Zime-2.0.2-setup.exe`（78,819,327 字节，SHA-256 `6da73896f636472cb66c34b7c9592eae1ae1a652b63ddded1f8e71194b7ba109`）。

## [V2.0.1] — 2026-12-30

**输入体验优化（UX）**：1–5 字母短输入与「词拼音少打最后一个字母」场景的候选流优化（引擎 0.1.3 → 0.1.4）。详细规则见 `docs/engine/api-v0.md §7.11`。

- **短串 / 未完成音节常用字**：全拼下 `sh`/`zh`/`ch`/`zhon`/`gon`/`be`/`me`/`co` 等非完整切分但为音节前缀的输入，新增 `partial_syllable_candidates`：按所有可能音节给常用单字（每个音节取权重前 6 条、加 `PARTIAL_SYLLABLE_BOOST = 8×SCALE`），中文常用字排在英文前缀与简拼词之前。实测 `sh` → 是/说/上/时/神/深/手/生。
- **尾音补全候选**：整串可完整切分但末尾音节少打一个字母时新增 `tail_completion_candidates`（`shangha`→上海、`jintia`→今天、`dianhu`→电话、`zhonggu`→中国、`meiyo`→没有、`guojiaoweih`→国际奥委会）：
  - 只在最小音节切分边界补全，尾串须纯小写（`'` 强制分隔后不补全，`ni'ha` 不出「你好」）；
  - `PREFIX_MAX_PATHS` 2 → 8（长串歧义路径全取），`PREFIX_MAX_SPLITS` 保持 8（曾试 24 使长输入退格 P99 超预算）；
  - 2–3 音节短补全词设条目分门槛 `TAIL_COMPLETE_MIN_BASE = 50_000`（过滤「我盟」「复航」「老光」等弱词插队），≥4 音节长词豁免（保留「进一步加强」等 5 字高频词）；3 音节强补全词加 `1×SCALE`；
  - 短补全词仅前 2 条保持原分、其余下沉 `3×SCALE`，保证同音异义短词仍可发现（`youxi` top7 含 有戏/右膝/由西/有喜）。
- **宿主排序适配**：`rank_items` 对尾音补全候选（读音以拼写为真前缀，如 `zhonggu`→中国、`jintia`→今天、`zhihu`→只会、`dianhu`→电话）与精确匹配同层，不再当作模糊/邻键纠错降级；`correct::syllable_count_for_rank` 允许末尾未完成音节（`jintia` 计 2 音节而非 `jin+ti+a` 3 音节），`correct::{pinyin_has_prefix_match, FuzzyFold::has_prefix_match_folded}` 识别补全候选；补全候选不叠加旧 `userfreq.tsv` 排序，保持引擎顺序；真机探针 `shangha`→上海、`jintia`→今天、`dianhu`→电话、`zhonggu`→中国、`zhihu`→只会、`youxi`→游戏均与引擎首位一致，`correct.rs` 新增 2 项单测（宿主 248/0）。
- **长词精确加成按音节分档**：4 / 5 / ≥6 音节整词精确命中分别 `+5 / +7 / +6.5×SCALE`（原统一 `+6.5×SCALE`）；长词不再因存在更少音节切分而丢掉精确加成。
- **实测**：`t13_trunc`（2–5 字高频词各 250 个、输入少打末字母）top1 分别 **209 / 239 / 250 / 248**（top3 239 / 248 / 250 / 249）；`t13_full` 2–5 字 250 / 249 / 250 / 250；`t14` 494 个 1–5 字母前缀空页 0、无中文 0；`sh`→是、`shangha`→上海、`jintia`→今天、`dianhu`→电话、`zhihu`→只会、`wenxu`→文学、`jijian`→几件。
- **测试与门禁**：引擎 `cargo test --release --workspace` **136/0**；宿主 **248/0**；`tools/regress.py --no-ui` **387/387**；`engine-replay` 退出 0（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 **91.91%（1398/1521）**、top7 100%、C1 **93.96%**、C2 **100%**、C8 100%、C9 82%、同批 203 例 94.58%）；`engine-bench --gate --repeats 3` 通过（B1 P50/P99 0.0247/0.2703 ms、B2 Text/退格 P99 0.4101/0.4472 ms、B3 短/长 0.1354/0.1066 ms）。
安装包 `Zime-2.0.1-setup.exe`（78,819,994 字节，SHA-256 `b7eaf3441348cc23f323c224075c78c1c172f7d39640b3cb68ddac037bb7d8f9`）。


## [V2.0.0] — 2026-12-30

版本号 `1.6.7 → 2.0.0`（用户指定的大版本里程碑；首个搭载自研纯 Rust 拼音引擎的正式发布，引擎独立版本 0.1.3）。相对已发布的 V1.6.7，本版核心变化：

- **输入法引擎整体替换**：librime 彻底移除，改为自研纯 Rust 拼音引擎（`engine/`，独立仓 `izyw/zime-engine`，GPL-3.0-only），全拼 + 自然码 / 微软 / 小鹤双拼、四方案共享一份 mmap 二进制数据（`engine\data`，8 文件约 120 MB）；旧 `rime\` 用户目录与遗留组件由安装器清理。性能：稳态内存 PSS 约 430 MB → 25 MB 级，首候选与逐键延迟降低一个量级，细节见 `docs/engine/p4-report.md`。
- **输入增强**：日历 `rl` / `rlYYYYMM` / `rlYYYYMMDD`（全角等宽月历网格）、`rq` 日期 6 格式、`sj` 时间 6 格式（24 / 12 小时制）、农历 `nl`、计算器（算式直接出结果）、人民币大写金额 `rmb`、UUID、Unicode 码位 `u4f60` → 你；单字母输入出该字母下常用汉字；用户层时间衰减、负反馈、弱记录与旧 `userfreq.tsv` 单字降权；编译期占位权重词条同码词频校准（jieba 词频表，MIT）。
- **体验修复**：候选多行显示改 GDI 度量（月历列对齐）、`sj` 重复候选（表情尾巴误判）、设置「关于」页组件说明校正；许可改 GPL-3.0-only。

**验证**：宿主 `cargo test --release --workspace` **246/0**；引擎 workspace **136/0**；`tools/regress.py --no-ui` **387/387**；`engine-replay` 退出 0（整体 top1 **92.04%（1400/1521）**、top7 100%、C1 **94.72%（251/265）**、C12 13/18、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、同批 203 例 94.58%）；`engine-bench --gate --repeats 3` 退出 0（PSS 25.40 MB 在 1.2× 容差内、1 万词 28.40 MB）；`engine-compiler verify` 退出 0。
安装包 `Zime-2.0-setup.exe`（78,811,956 字节，SHA-256 `003b7542aab1e13aae30ec1c9a1d45ea08cf7f06d85b0c957d27e56d9ddec66b`）。

### A. 2026-12-30：日历与日期/时间多格式、月历全角网格、引擎 0.1.3 / 宿主 1.6.9

20. **日历 + 日期/时间多格式（#38/#39）**：
   - **日历**：引擎新增 `rl` 触发词——`rl` 出今日条目（公历日期+星期+农历、ISO 日期+星期、完整农历）与本月概览（`2026年12月 共31天` + 整月月历，共 5 项）、`rlYYYYMM` 出指定月 2 项、`rlYYYYMMDD` 出指定日 3 项（`engine-core/src/calendar.rs` 新模块，月历全角等宽网格：每列 2 个全角宽，数字左对齐列起点，个位 `６　`、十位 `１０`、空位 `　　`；星期行 `日　一　二　三　四　五　六`）。`date.rs`/`tools.rs`/`lib.rs` 扩展，契约与 `c13_06_phrase_context.zscript` 同步。
   - **日期格式**：`rq` 返回今天的 6 种格式——`2026-12-30`、`2026/12/30`、`2026.12.30`、`20261230`、`2026年12月30日`、`2026年12月30日 星期三`。
   - **时间格式**：`sj` 返回当前的 6 种格式——24 小时制 `02:39`、`02:39:11`、`凌晨 02:39`；12 小时制 `02:39 AM`、`凌晨 2:39`、`2:39 AM`（时段前缀 早上 5–10 / 中午 11–12 / 下午 13–17 / 晚上 18–23 / 其余凌晨，0 时写 12）。
   - **宿主多行候选项改走 GDI**：`window.rs` 新增 `text_width_gdi` / `draw_gdi_line`，含 `\n` 的多行候选（月历）量宽与逐行绘制改用纯 GDI，修复 DirectWrite 把全角数字按半角宽排版导致月历列错位（GDI `Microsoft YaHei UI` 21px 下全角数字/汉字/全角空格均 21px 等宽）。
   - **宿主 `sj` 去重**：`native.rs::is_emoji_attachment_tail` 收紧——纯 ASCII 数字/标点串（`02:28`、`2026-12-30`、`1.5`）不再被误判为表情尾巴拆成两项，修复 `sj` 出现两条「凌晨」/两条 `02:xx`。
   - **数据**：`zime_extra.dict.yaml` 蔚来权重 `550000 → 490000`（`weilai` top1 未来），两份备份词源同步；`engine-compiler verify` 退出 0（`manifest.bin` sha 随编译器版本 0.1.3 由 `d825540e…` 变 `90a4d316…`，其余 7 文件逐字节不变）。
   - **C1 top1 94.72%（251/265，基线 92.15%，+2.57pp）**：剩余 14 条 miss 均为 `require=top7` 设计内（top7 100%、`require` 违规 0），属词典先验/近音并列（同前轮归因），不是排序缺陷，继续靠压缩词频先验收益有限且有回归风险。
   - **验证**：引擎 workspace `cargo test --release` **136 通过 / 0 失败**；宿主 `cargo test --release --workspace` **246 通过 / 0 失败**；`engine-replay` 退出 0——整体 top1 **92.04%（1400/1521）**、top7 100%、C1 **94.72%（251/265）**、C2 100%、C12 13/18（72.22%）、C4 85.96%、C6 97.37%、C9 82.00%、C10 97.79%、C11 93.02%、C15 95.65%、C16 100%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、同批 203 例 94.58%（192/203，基线 92.12%，+2.46pp）；`engine-bench --gate --repeats 3` 退出 0（B1 P50/P99 0.0224/0.2608 ms、B2 长串 P99 0.3976 / 退格 P99 0.4083 ms、B3 短 0.1366 / 长 0.1084 ms、PSS 25.3983 MB 在 1.2× 容差 30 内、1 万词 28.3983 MB）；`tools/regress.py --no-ui` **387/387 PASS**。
21. **版本与部署（#40）**：引擎 `0.1.2 → 0.1.3`、宿主 `1.6.8 → 1.6.9`（`tools/regress.py` 默认期望同步）；重建全部 release 二进制，`deploy_169_data.py` 部署 `zime-server.exe`（sha256 `ad388c55…`）与 0.1.3 数据（manifest `90a4d316…`、lex `1bbfaf83…`）后 `HELLO OK 5 zime-server-1.6.9`；真机探针 `rq` 6 格式、`sj` 6 格式、`rl` 5 项（含全角月历）、`rl20261230` 3 项、`rl202603` 2 项、`weilai` top1 未来；期间发现电源方案被改回「节能」，已切回高性能并改为常驻不切换。
22. **关于页文案校正**：设置界面「关于」的组件说明由「引擎：自研纯 Rust 拼音引擎 + 内置词库；服务端 / 探针 / 安装器为纯 Rust，设置界面为 iced 0.14。」改为「引擎：自研纯 Rust 拼音引擎 + 内置词库；服务端 / 探针 / 安装器 / 设置界面全部为纯 Rust 自研实现。」（设置界面同为自研项目，不在关于页单独标第三方 GUI 框架；iced 的 MIT 署名保留在随包 `README.md` 第三方组件表）。重建 `zime-settings.exe`（sha256 `ff9a84c1…`，旧件备份 `E:/test/temp-archive/zime-settings-old-20261230.exe`）并部署到安装目录，`--check` 退出 0。

### B. 2026-12-30：引擎增强五项、GPL-3.0 与版本规则（宿主 1.6.8 / 引擎 0.1.2）

16. **引擎增强五项（#31–#33，不改变宿主协议）**：
   - **单字母常用汉字**：单字母输入不再只出英文，`SINGLE_LETTER_BOOST` 抬升该字母下的常用汉字、`SINGLE_LETTER_LIMIT=40` 截断，常用汉字排在英文前缀之前；契约 `single_letter_cjk_rules`。
   - **内置小工具**（`engine-core::tools`/`lunar`/`calc`/`rmb`，纯 Rust 原生规则，不引入 Lua）：农历（`nl` 前缀）、计算器（四则/百分数）、人民币大写金额（`rmb` 前缀）、UUID（`uuid`，会话内缓存防抖）、Unicode 码位（`u`/`U`+十六进制，如 `U4f60` → 你）；统一分数 `TOOL_BASE_SCORE=26×SCALE`、候选源 `CandidateSource::ToolRule`，带输入门控（整串为触发词/格式才进入），工具候选不学习、不简繁；契约 `tool_rules_route_and_input_gating`。
   - **用户层时间衰减、负反馈、弱记录与 TSV 扩展**（`engine-core::user`）：记录新增 `last_used`/`neg`/`weak`；`decay_permille`（`DECAY_GRACE_DAYS=14` 天宽限后每 30 天 −50‰、下限 300‰）、负反馈 `neg` 封顶 4（`-2×SCALE`）、`weak` 记录不加分（仅置顶/去重提示）；`export_tsv`/`import_tsv` 6/7 列扩展兼容旧 TSV v1（4 列仍可读）；旧 `userfreq.tsv` 单字计数按 `demote_legacy_single_count = 1+(count-1)/16` 降权；契约 `user_time_decay_and_negative_feedback`。
   - **编译期占位权重词条同码词频校准**：新增资产 `engine/assets/lm/zh_wordfreq.tsv`（136,547 条，jieba `dict.txt` 派生，MIT，`assets/lm/LICENSE-jieba.txt` + `NOTICE.md` 署名）；`engine-compiler` 仅对 `ext`/`tencent` 占位权重（`PHRASE_PRIOR_WEIGHT`）词条做同键组内校准：占位词压过真实词且真实词有词频记录时整体降到真实最高分之下并按词频排序，纯占位组按词频重排，档差 `PHRASE_LM_TIER_STEP=1` 定点单位不改跨键量级；运行期零改动、零额外内存。修复 `shunqiziran→顺其自然`、`chuliqi→处理器`；`BuildReport` 增校准统计；数据重建到 `E:/test/engine/data`（源 `E:/test/backup/zime_install_pre_p3e/rime/shared`，`engine-compiler verify` 通过）。**部署前须同步用新编译器重建 `engine/data`**。
   - **验证**：`engine-replay` 退出码 0（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 **91.98%（1399/1521）**、top7 100%、C1 **94.34%（250/265）**、C2 100%）；`engine-bench --gate --repeats 3` 退出码 0（13 项可评预算全过：PSS 25.61 MB 在 1.2× 容差内、1 万词 28.47 MB、B1 P50/P99 0.0230/0.2827 ms、B2 Text/退格 P99 0.4038/0.4646 ms、B3 0.1406/0.1145 ms）；引擎 `cargo test --workspace --release` 全过（契约 26 项，新增 3 项）；2 条新增 miss 改善 + 0 回归。
17. **许可换 GPL-3.0-only（#34）**：`engine/LICENSE` 为 GNU GPL v3 官方全文（替换原 `LICENSE-MIT`/`LICENSE-APACHE`），`Cargo.toml` `license = "GPL-3.0-only"`，`NOTICE.md`/`README.md`/`QUICKSTART.md`/docs 许可表述同步；保留 OpenCC（Apache-2.0）与 jieba（MIT）署名。
18. **版本号与规则（#36）**：引擎 `0.1.0 → 0.1.2`、宿主 `1.6.7 → 1.6.8`（`tools/regress.py` 默认期望同步）；版本递增规则改为「每次升级末位 +1、逢九进一」（`api-v0.md §10`）。
19. **Linux 跨平台评估（#35）**：`cargo check --workspace --release --target x86_64-unknown-linux-gnu` 通过（引擎核心仅依赖 `memmap2`；`engine-bench` PSS 与 `pipe_replay` 两处 `cfg(windows)` 仅影响测试工具）；宿主输入法前端（Win32 TSF/窗口、`native.rs`）仍仅 Windows，完整 Linux 输入法暂不做。

### C. 2026-12-28 起：自研拼音引擎替换（P3 完成）

P3 收尾记录：**未升版本号、尚未重新出包/发布**（下一版号仍为 `1.6.8`）。输入法引擎整体由 librime 替换为自研纯 Rust 拼音引擎（`engine/`，`engine-core` 仅依赖 `memmap2`），旧引擎彻底移除。

1. **引擎替换**：`crates/zime-server/src/native.rs` 作为宿主原生适配层（`Backend::Native` 为唯一后端），按公共前缀增量喂给 `engine-core::Session`，覆盖候选查询/翻页/选词上屏与部分提交/学习开关/四方案（全拼、自然码、微软、小鹤）/模糊音 8 组/页大小/简繁/Emoji/英文回显/日期/标点/`v` 面板/自定义短语。数据改为随包 `engine\data\`（`manifest.bin`、`pinyin.full.lex`、`abbrev.bin`、`emoji.bin`、`english.bin`、`symbols.bin`、`punct.bin`、`traditional.bin`，约 136 MB）与 `engine\host\`（`base.dict.yaml`、`8105.dict.yaml`，宿主纠错/词频用）；个人词库改存 `%LOCALAPPDATA%\Zime\user`（`user.tsv` + 学习日志 `user.log`），同步快照改 `<dict>.user.tsv`（如 `pinyin.full.user.tsv`）；旧数据由 `engine-compiler migrate` 只读导入。
2. **旧引擎与 librime 依赖移除**：删除 `crates/zime-server/src/legacy.rs` 与迁移期 `ZIME_ENGINE_BACKEND`/`ZIME_RIME_USER`/`SHADOWSTAT` 等开关；删除 `tools/optimize_rime.py`、`tools/rime_extra/`、`tools/rime_opencc/`；安装器 `remove_legacy_engine` 安装时清理旧 `rime.dll`/`librime.dll`/`rime\` 等残留；`tools/pack.py` 不再打包任何 rime 运行库或数据；`accept.py --stage p3` 以 `p3.no_legacy_engine` 静态检查仓库脚本、`crates/**/*.rs`、crates 产物、安装目录与运行中模块。
3. **候选与展示修复**：适配层 `render_page` 整页展开不截断（超出 `page_size` 的项由宿主溢出页接住，修复 `che` 首页「砗」被带表情的「车 🚗」挤掉而永久翻不到）；宿主新增跨页候选去重（`SHOW_SEEN` / `long_pieces` 排除集 / `engine_nonempty_page`，首页→溢出页→多音节补充字页→引擎后续页互不重复，被去重成空的引擎页自动跳过、正反翻页对称）；`tools/regress.py` 两处断言按新引擎口径适配（`hao` 等字词填满首页时允许无符号位；`emoji=1` 时 `xiao` 表情集合接受 `😄/😊/😂/🤣/😆`）。
4. **验证（真机替换安装后）**：`cargo test --workspace --release` **202/202**（宿主）+ 引擎 **97/97**；隔离 `tools/regress.py --no-ui` 386/386、协议探针 34/34、`rare_words_test.py` 120/120 词 378/378 字；批量去重检查 443 拼写/2055 页 0 重复 0 空页；`python engine/scripts/accept.py --stage p3 --skip-real --target-dir E:/test/cargo-target/engine` 退出码 0（`E:\test\engine\accept-20261228-232625`，G1/G2/G3 通过、G4 待用户真机确认）：fuzz 100,000 步零 panic，replay 会话 220/220、`EXPECT_COMMIT` 449/449、整体 top1 91.85%（C1 93.58%、C2 100%），`bench` 11/13 原始预算内（PSS 28.69 MB、用户 1 万词 31.21 MB，2 项在 1.2× 容差内），`zime.bench` `[FAIL]` 0 条，`zime.sim` **0 失败**（冷启动首键→候选窗可见 498.8 ms、首键候选就绪 P50 4.69 ms、后续键更新 P50 8.93 ms、空格上屏 P50 15.55 ms、整句 36/36、快速连打 16/16、长文 24/24、候选完整性 9/9 拼写无重复无空页每页 ≤9、实机词库首候选 80.0% 前 9 95.0%、无句柄/GDI 泄漏），`zime.regress` 387/387，`zime.rare_words` 120/120，`p3.no_legacy_engine` PASS。安装目录 `C:\Program Files\Zime` 实测无 `rime.dll`/`rime\`，日志 `native: engine ready schema=rime_ice ...`；替换前整目录备份 `E:\test\backup\zime_install_pre_p3e`，代码回退点 `c7ecc04`。详见 `docs/engine/p3-report.md §6`。
5. **真机修复（G4 反馈，2026-12-29，不升版本号）**：
   - **不完整拼音前缀补汉字候选**（`buz`/`buzh`/`buzhengc`/`buzhengch` 此前候选窗只有英文、没有汉字）：`engine-core` 新增 `pinyin::incomplete_splits(raw, 2, 8)` 枚举「完整音节前缀 + 末尾未完成音节」的切分，`pipeline.rs` 在仅全拼且无完整路径时补充前缀补全候选（词典前缀补全、末尾残缺音节按 `INCOMPLETE_PREFIX_PENALTY=1×SCALE` / `INCOMPLETE_TAIL_PENALTY=0` 参与排序）并与英文/简拼候选合并排序（`finalize_mixed_candidates`）；契约 `incomplete_pinyin_prefix_rules`，语料 C6/C16/3 条会话脚本同步，详见 `api-v0.md §7.7`。
   - **扩展区生僻字与 `lue`/`nue` 输入别名**：宿主 `correct.rs` 新增 `is_han_char`（CJK 全部区块：`3400–4DBF`/`4E00–9FFF`/`F900–FAFF`/`20000–2EBEF`/`2EBF0–2EE5F`/`2F800–2FA1F`/`30000–323AF`），`char_index`/`is_word_text`/`is_han_word`/`long_pieces` 统一改用它（修复 287 个非基本区字被丢弃导致 `cei`→𤭢、`baba`→㞎、`biang`→𰻝 打不出）；引擎 `pinyin::canonical_input` 与宿主 `canonical_syllable`/`canonical_spelling` 统一 `lue→lve`、`nue→nve` 别名（规范 id、音节表、词库键不变，数据无需重建；`lu'e` 强制分隔不受影响；宿主 `pinyin_matches`/`FuzzyFold::fold_syl`/`char_index` 同步归一），修复 `lue`/`nue` 打不出 略/虐；单测 `input_alias_lue_nue`、`han_char_covers_extensions`、`lue_nue_input_alias`，契约 `lue_nue_input_alias_and_ext_rare_chars`，详见 `api-v0.md §7.8`。
   - **真机验证（重打包 `dist\Zime-1.6.7-setup.exe` 75,889,045 B 并 `/S /UPDATE` 覆盖安装）**：`rare_words_test.py` **120/120 词、378/378 字**、覆盖 44 个扩展区单字、别名探针 `lue→略 / nue→虐 / lueguo→略过 / nuedai→虐待` 全过；真实管道 `baba` 含 㞎/㞎㞎、`cei` 含 𤭢、`biang` 含 𰻝、`buzhengchang` 14 页含 不正常；`cargo test --release --workspace` 宿主 **209/209**、引擎 **102/102**（14 套件）；`engine-replay` 全量退出码 0：会话 220/220、`EXPECT_COMMIT` 449/449、整体 top1 91.85%（1397/1521）、top7 100%，各项与修复前一致零回退。单栏首选项居中（G4 ②）本轮代码未动，已重装新包，待用户重启宿主后复测。详见 `docs/engine/p3-report.md §7`。
6. **开源准备（P4 完成，2026-12-29，不升版本号）**：
   - **许可与资产声明**：新增 `engine/LICENSE-MIT`、`engine/LICENSE-APACHE`（Apache-2.0 官方全文）、`engine/NOTICE.md`——`crates/` 与 `scripts/` 为 MIT OR Apache-2.0；随仓资产 `assets/opencc/STCharacters.txt`、`STPhrases.txt` 为 OpenCC Apache-2.0，`assets/symbols/symbols.tsv` 为项目自有；`manifest.bin`/`pinyin.full.lex`/`abbrev.bin` 等编译产物为派生数据不随仓分发（`traditional.bin` 派生自 OpenCC）；依赖 `memmap2`、`serde_json`。`engine/` 内不再出现旧引擎名称字样（含注释）。
   - **文档与示例**：新增 `engine/README.md`、`engine/QUICKSTART.md`（6 节：minidict 编译、最小嵌入示例、CLI 交互、真实词库源约定、Rust 嵌入、测试与 FAQ）、最小嵌入示例 `engine/crates/engine-core/examples/minimal.rs`、最小示例词库 `engine/examples/minidict/`（47 条目/44 键，`inspect` 4 方案/3 扩展产物）；实测 `minimal` 输出「上屏：你好」、`engine-cli` 交互 `Commit("你好")` + `Persist` 均通过。
   - **拆仓准备与自包含验证**：新增 `engine/scripts/prepare_split.py`（复制 `engine/`→独立仓库根、`docs/engine/`→`docs/`、改写 `../docs/engine/` 等路径、写 `.gitignore`，`--verify` 离线自包含验证：`cargo build --release --offline --workspace --bins --examples` → 数据编译（`--data`/`ZIME_ENGINE_DATA` 完整数据则契约真跑，否则现场编译 `examples/minidict`）→ `cargo test --release --offline --workspace` → `minimal` 示例断言「上屏：你好」→ `engine-cli` 交互冒烟）；`engine/scripts/accept.py` 与 `engine-compiler/tests/migrate.rs` 兼容宿主/独立两种布局；`engine/.gitignore` 扩充。独立树 `E:\test\engine-split-v5`（完整数据）与 `E:\test\engine-split-v6`（无外部数据、minidict）均退出 0：14 套件 **102 passed / 0 failed**、示例与 CLI 冒烟通过；`engine/` 内旧引擎名称 0 命中。
   - **C ABI 再评估**：新增 `docs/engine/c-abi-eval.md`，结合需求侧与成本风险（所有权/生命周期、UTF-8 字符串、panic 边界、`#[non_exhaustive]` 枚举演进、线程模型、构建分发、许可）给出结论 **v1 不提供 C ABI**（维持 P0-D5），附替代路径（Rust API / `engine-cli batch`）与重新立项触发条件及最小 `zime_engine.h` 草案。
   - **验证与报告**：`docs/engine/p4-report.md`；`cargo test --release --workspace` 引擎 14 套件 **102/0**、`py_compile scripts/prepare_split.py scripts/accept.py` 通过（宿主未改，仍 209/0）；不升版本号（下一版仍 `1.6.8`）。
7. **实际拆仓（2026-12-29，不升版本号）**：独立仓库 `https://github.com/izyw/zime-engine`（公开，`izyw`，MIT OR Apache-2.0）已创建并推送 `main`；保留 `engine/` 历史 5 个提交（`git filter-branch --subdirectory-filter engine`）+ 布局提交 `9458d97`（引入 `docs/`、改写路径、`README.md`/`QUICKSTART.md`/`examples/`/`LICENSE-*`/`NOTICE.md`，共 335 个受控文件）；从 GitHub 新克隆离线按 `QUICKSTART.md` 验证通过（`engine-compiler` 19.5 s、minidict 47 条目/44 键、`minimal` 输出「上屏：你好」）；宿主仓库 `docs/engine/` 为权威主副本、单向同步；宿主提交推送 `origin/main`。详见 `docs/engine/p4-report.md §8`。
8. **自测与核查（2026-12-29，不升版本号）**：
   - **#11 单栏首选项居中复测**：新记事本进程截图测量，拼音串字形中心 ≈158–158.5、首项批注线中心 157.5（偏差 ≤1px）；探针 `cx=Some(1084)` 与窗口矩形 `(1046,585)-(1416,629)` 一致。
   - **文档修正**：`api-v0.md §9`/`p2-report.md` 的 `--rime-user`/`--rime-syncdir` 改为实际参数 `--legacy-user`/`--legacy-syncdir`（错误码 `legacy-user-dir-missing`）。
   - **真实旧数据迁移隔离验证**：`engine-compiler migrate --legacy-user %LOCALAPPDATA%\Zime --data E:/test/engine/data` → `OK migrate words=1321 pins=2 erases=99 bad_lines=0 skipped=5002 unmapped=8`（`self_check roundtrip=true`；warning `local-userdb-skipped` 旧 LevelDB）；隔离服务验证 `le/liao` 置顶「了」、`anshi` 墓碑移除「按时」、`nihao/nishi/buhao/zhongguo/buzhengchang` 首项正确。发现旧 `userfreq.tsv` 含 248 条单字计数与测试遗留，整包导入会使长句首项偏移（「今天天气很好」第 1→第 8），故**不覆盖真实用户层**（保留 72 词不变），迁移产物留 `E:/test/scratch/migrate_real/` 可选导入。
   - **G4 第 9 项回退验证**：以 `E:/test/backup/zime_install_pre_p3e` 副本启动旧引擎验证 `HELLO/PING/CONF/CAND/FLIP` 正常（`nihao → 你好,拟好,你是,不好,你还…`），恢复当前服务后 `nihao → 你好,拟好,你,尼,泥,逆,拟`；真实用户数据/配置哈希前后一致。
   - **测试**：宿主 `cargo test --release --workspace` **209/0**；引擎 **102/0**（14 套件）；`tools/regress.py --no-ui` **387/387 PASS**。详见 `docs/engine/p4-report.md §9`。
9. **`engine-cli batch` 扩展 JSONL 输入与 `.zscript` 播放（2026-12-29，不升版本号）**：`--cases` 自动识别 TSV / `.jsonl`/`.ndjson`（每行对象或 JSON 数组，字段 `id/cat/schema/options/input/expect/require`，`expect` 支持 `a|b` 或数组，其它字段忽略可回灌）/ `.zscript` 单文件或目录（复用 `engine-testkit::script` 逐脚本断言，输出 `{"kind":"script",…}` JSONL，有失败退出码 1）；实测 TSV 1544 例 0 失败、JSONL 冒烟 4/4、会话脚本目录 220/220（5440 步、449 提交全过）、失败路径退出码 1；`engine-cli` 新增 4 个单元测试，引擎测试 **106/0**（15 个测试二进制）。详见 `docs/engine/api-v0.md §9`、`docs/engine/p4-report.md §10`。
10. **小项核查（2026-12-29，不升版本号）**：C1 17 条 top1 miss 全部 `require=top7`（top7 100%、违规 0；12 条旧基线亦未中、4 条分差 ≤11、2 条并列），属词典词频先验/近音并列，不改排序；`zime-bench` 压力循环在隔离服务复跑 1500 轮/6000 请求 **0 失败 `[PASS]`**（原 750 次失败不复现）；`zime-voice-cli.rs` `DecodeResult.trace` 未读字段警告移除（`cargo check -p zime-voice` 0 警告，宿主测试仍 209/0）。详见 `docs/engine/p4-report.md §10`。
11. **引擎程序完整性检查（2026-12-29，不升版本号）**：修复独立仓库 `docs/` 6 个文档 29 处残留宿主路径 `docs/engine/...`（按 `prepare_split.py` 规则归一化为 `docs/...`），统一独立仓 `.gitignore` 工作区换行为 LF，清理独立仓 `target/`（104 MB ignored 构建产物）；复验两仓受控文件 61+274 一一对应、归一化逐字节一致、禁用名 `rime` 在 `engine/` 及独立仓非 docs 区域 0 命中、脚本 `py_compile` 通过、独立仓离线测试 **106 passed / 0 failed**。详见 `docs/engine/p4-report.md §11`。
12. **引擎全方面性能检测与优化（2026-12-29，不升版本号）**：对引擎延迟/内存/冷启动全量检测，用分段 mmap 驻留探针定位到词典随机读页为主要 PSS 来源，将词典格式升至 `LEX_VERSION=2`（头 128 B；段顺序 头→桶→键 8 B→条目 5 B→词 6 B→词文本→键串→键布隆过滤器；桶槽 4 B = 24 位键下标 + 8 位哈希标签、桶数 1.6×；条目位域 `word_id(22)|score(18)`；文件尾 2 MiB 键布隆过滤器 `k=4`，未命中跳过桶/键/条目访问）。改动仅 `engine/crates/engine-core/src/data.rs` 与 `engine/crates/engine-compiler/src/main.rs`（排序/候选逻辑零改动）。结果：`pinyin.full.lex` 99.94 → **80.98 MB**（−18.97%）；`engine-bench --gate --repeats 3` 退出码 0、13 项可评预算全部 `within_budget`，**PSS 43.55 → 24.19 MB**（预算 25）、**用户 1 万词 46.12 → 26.65 MB**（预算 35）；延迟整体改善（B1 P99 0.326 → 0.250 ms、长输入 0.461 → 0.403 ms、退格 0.500 → 0.440 ms、open→首候选 0.710 → 0.685 ms）。验证：与优化前 v1 引擎逐字节对比 `query` 1544 例与 `session` 220 脚本**输出完全一致**；`engine-replay` 退出码 0（17 gates、会话 220/220、`EXPECT_COMMIT` 449/449、top1 91.85%、同批 94.09%）；`engine-compiler verify` 通过（格式 2、可复现）；引擎 **106/0**、宿主 **209/0**。负收益尝试“热度聚簇”已回退并记录原因。**注意**：词典数据格式升至 v2，出包/部署前须用新编译器重建 `engine/data`（不升版本号，下一版仍 `1.6.8`）。详见 `docs/engine/p4-report.md §12`、`design.md §6`。
13. **第二轮性能优化与质量兼容（2026-12-29，不升版本号）**：针对与最后一版旧引擎对比列出的 5 条方向逐项实施：
   - **宿主 CAND 热路径（#20）**：协议 LIST 单缓冲直写与 `hex_decode` 查表、`render_page` 普通候选零拷贝/借用、`rank_items` 缓存命中不克隆整表、`long_pieces` 切片与去重复用、`correct.rs` 紧凑 arena 表（替代 `HashMap<String, WordInfo>`）+ 分块并行解析 + `persist_batch` 常驻句柄；`CAND` P50/P99（ms）：`ni` 0.028/0.073、`nihao` 0.071/0.275、`shijie` 0.084/0.264、`zhongguo` 0.080/0.251、长串 0.122/0.327（旧 rime：0.062/0.191、0.113/0.301、0.145/0.377、0.165/0.523、0.233/0.486）。
   - **启动首 CAND 与瞬态内存（#21）**：`correct::init` 改后台并行 arena 构建；候选窗 `warmup` 改 `D2D1_RENDER_TARGET_TYPE_SOFTWARE`（不再唤起核显 D3D11 预留 ~90 MB）；稳态 PSS 147–154 → **约 55 MB**，首 CAND 409 → **29.7–35.3 ms**（旧 rime 46.571 ms），加软件渲染目标单测。
   - **引擎内核复用（#22）**：`pipeline::Scratch` 挂 `Session`（束 arena、跨度边缓存 ≤2048、beam、首音节去重集等），`generate` 输出缓冲复用、`emit`/去重/排序/收尾原地改写与借用文本；输出逐字节一致，短词 P50 0.0277→0.0184 ms、退格 P99 0.4627→0.3931 ms。
   - **词典 v2 内存微调（#23）**：桶槽 21+11 位 + 桶数 1.333×、键布隆过滤器 1 MiB `k=3`、`abbrev.bin` v2 尾附过滤器（256 KiB、`k=4`）、`emoji.bin` v2 偏移表零堆二分（删除懒加载 HashMap）；`pinyin.full.lex` **82,002,235 B（78.20 MB）**、`abbrev.bin` 35,207,290 B、`emoji.bin` 162,062 B；`engine-bench --gate --repeats 3` 退出码 0、13 项可评预算全部 `within_budget`，**PSS 22.1486 MB、1 万用户词 24.8015 MB**；数据内容 sha256 `0663f4e4…26e0`（8 文件，两次重建逐字节一致，`verify` 通过）。本轮代码改动全部为查询端，**不改变数据格式与候选流**（`query.tsv` 1544 例逐字节一致 `QUERY_IDENTICAL`）；出包前仍建议按既有事项用新编译器重建 `engine/data`。
   - **质量兼容（#24）**：宿主 `native.rs::render_page` 新增 `is_emoji_attachment_tail` 拆分「词 + 空格 + 符号」附加候选（覆盖 `⌚ ® © ¥ ™ ⬛ ⏰ ฿ € $ HK$ MOP$` 等，不误拆 `New York`/`卡拉 OK`），修复 `shijian`→时间、`zhuce`→注册、`renminbi`→人民币首位；引擎 `codec.rs::decode` 增加双拼 `j/q/x/y + u → ü` 键回退（自然码 `igxu`→程序、三方案 `uijm`→时间，`lu`/`lv` 原义优先）；**#24 第二轮（候选池宽度 + 双拼排序）**：引擎 `MAX_STREAM` 256→384、全拼单音节完整输入附带 ≤320 条英文前缀补全（`PINYIN_ENGLISH_PREFIX_LIMIT=320`、`SHORT_ENGLISH_PREFIX_BASE=-20×SCALE`，排在全部中文之后、首屏不变；无切分仍 16 条、双拼不启用）、多音节完整输入整词直出 `DIRECT_FULL_WORD=64`（`shijie` 第 8 位起为真实同音整词）；宿主 `correct::dp_syllable_paths` + `rank_items` 按解码音节路径判 `word_tier`/`exact_check`/模糊折叠，`long_pieces_for` 对双拼键码按解码音节归字（`nihk`→`ni+hao`）；新端短输入全池 a 327 / de 326 / e 360 / o 322 / ai 60（旧引擎宿主 322/322/322/322），中文全在英文前缀前、跨页无重复。
   - **验证**：宿主 `cargo test --release --offline --workspace` 全过、`zime-server` **95/0**（含 3 个新单测）、引擎全工作区 0 失败（`engine-core` 55 + `contract` **23/23** + `engine-compiler` 7+3+6 + `engine-testkit` 5 + `engine-replay` 3 + `engine-cli` 4 + `pipe_replay` 3，含新增 `short_input_pool_width_rules` 及 `ai`/`yi` 跨页断言修正；独立仓同套件同结果）；候选流 `query` 1544 例对比改前 126 行变化（首候选 0 变化，首 7 仅 `run` 2 条为单音节英文前缀追加）；`engine-replay` 退出码 0（`require` 违规 0、整体 top1 91.85%（1397/1521）、同批 203 例 94.09% vs 基线 92.12%（Δ+1.97pp）、会话 220/220、`EXPECT_COMMIT` 449/449；C8/C14 脚本按新流同步）；`engine-bench --gate --repeats 3` 退出码 0、13 项可评预算全部 `within_budget`（PSS 22.73 MB、1 万用户词 25.25 MB、B1 P50/P99 0.0205/0.2648 ms、B2 Text/退格 P99 0.3560/0.4033 ms、B3 短/长 P99 0.1276/0.1012 ms）；宿主基准四方案各 **29/29**、203 例首候选 **191/203（94.1%）**、前 9 **203/203（100%）**（旧 rime 首候持平、前 9 反超）；两仓代码/文档同步。详见 `docs/engine/p4-report.md §13–§14`。
14. **第三轮性能优化：宿主每键开销（2026-12-29，不升版本号）**：与最后一版旧引擎（librime 1.6.7 构建）全面对比并对宿主每键热路径实施 4 项优化（引擎零改动）：① `window.rs` 状态共享引用（`Arc<str>`/`Arc<[String]>`/`Arc<Layout>`），paint/measure 不再持锁克隆整页字符串与布局；② `window.rs` 刷新消息合并（`REFRESH_PENDING` 原子标志 + `post_refresh()`，`WM_APP_REFRESH` 只保留一条待处理）；③ `main.rs` `rank_items`/`engine_candidates` 改用 `load_config_fast()`；④ `bar.rs` `note_input` 快速路径（状态栏已可见/未手动隐藏/非全屏/定时器正常时只更新 `LAST_INPUT`，不再每键 `PostMessageW(WM_APP_INPUT)`；`HIDE_TIMER_ARMED`/`HIDE_SOON_ARMED` 跟踪定时器）。同口径逐键（`ZIME_PROF`，1200 键）：CAND 总耗时 212–347 → **145.6–145.8 µs**、`win_show` 80.5–82.1 → **19.8–20.3 µs**（其中 `PostMessageW(WM_APP_REFRESH)` 77.6 → 18.9–19.3 µs）、`engine_candidates` 127–258 → 117.5–118.2 µs。对比（`probe_rime_vs_native.py`/`prog_typing.py`，高性能电源）：旧 rime→新引擎 首候选 155.650→0.710 ms、HELLO 156.3→95.8 ms、PSS 447.6→51.3 MB（−88.5%）、CAND `ni` P50 0.258→0.049 ms、`nihao` 0.303→0.076、`shijie` 0.428→0.084、`zhongguo` 0.408→0.112、长串 0.586→0.246、FLIP 0.179→0.047 ms；真实逐键（2000 键）P50/P99 0.757/2.698→**0.284/0.762 ms**、每词首键 0.377→0.177 ms、COMMIT P50/P99 2.205/6.093→**0.721/2.143 ms**。验证：宿主 `cargo test --release --offline --workspace` **217/0**；引擎零改动仍 `engine-bench --gate --repeats 3` 退出码 0（B1 P50/P99 0.0211/0.2578 ms、B2 0.0314/0.3667 ms、B3 0.0083/0.1298 ms）、`engine-cli batch` 1544 例 0 失败且两次输出逐字节一致；常驻服务恢复、电源保持高性能。详见 `docs/engine/p4-report.md §15`。
15. **第四轮小额优化：引擎计数字符优化与宿主每键分配复用（2026-12-29，不升版本号）**：把 §15 末尾列出的可选方向全部实施，不改候选流/数据格式/API。
   - 引擎（`engine/crates/engine-core/src/{rank.rs,pipeline.rs,punct.rs,user.rs}`）：`rank.rs` 新增 `pub(crate) fn is_one_char`（UTF-8 首字节推算字节长度与 `s.len()` 比较，O(1) 替 `chars().count() == 1`，首字节非法时保守退回 `chars().count() == 1`），`text_char_len` 提为 `pub(crate)`，`cmp_candidates_text` 显式早退；`pipeline.rs` 6 处、`punct.rs` 2 处、`user.rs` 1 处 `chars().count()` 改 `is_one_char`/`text_char_len`；`pipeline.rs` 规则候选短路经逐函数确认已天然早退无分配，未改。
   - 宿主（`crates/zime-server/src/{correct.rs,main.rs}`）：`correct.rs` 的 `split_syllables` 三份 DP `Vec` 改线程局部 `SPLIT_SCRATCH` 复用（`split_core` + `with_split_ranges`，重入退回局部缓冲），新增 `dp_first_syllables`（解码首条全 id 可映射路径，与 `dp_syllable_paths` 首条同口径）及单测 `split_ranges_match_split_syllables_and_dp_first_matches_paths`；`main.rs` 新增 `LongSyllables`（单 `String` + 偏移）替每音节 `String`、`LongPiece.word: Arc<str>`、`long_pieces_for` 用 `FastHashSet<Arc<str>>` + 扁平字符/跨度、`long_flip` 锁内只拼前后缀并 `Arc::clone`、`SHOW_SEEN` 改 `LazyLock<Mutex<(String, Arc<Vec<String>>)>>` + `OnceLock` 空表、`arrange_slots` 返回四元组带 `extra`（`rank_items` 结果 `mem::take` 移动）、`page_items` 复用 `extra` 且溢出页锁内借用。
   - 验证（高性能电源）：引擎 workspace 测试全过、`engine-cli batch` 1544 例 0 失败且与上一轮基线逐字节一致（`QUERY_IDENTICAL`）、`engine-replay`（`replay_opt2`）退出 0、`engine-bench --gate --repeats=3`（`p6_bench_opt`）退出 0 预算通过；宿主 release 构建 0 警告、`cargo test --release --offline --workspace` 全过（`zime-server` **96/0**）。`ZIME_PROF` 两轮：CAND **138.42/141.25 µs**（上轮 145.55/145.79）、`page_items` **7.82/7.54**（上轮 8.36/8.54）、`long_pieces` **11.33/11.80**（上轮 13.45/13.03）、`eng_query` 86.37/90.34、`win_show` 20.16/20.14；真实逐键（2000 键）P50/P99 **0.172/0.608** vs 旧 rime 0.630/2.409 ms、COMMIT 0.567/1.655 vs 1.954/5.930 ms；协议对比 HELLO 61.5 vs 104.9 ms、首候选 0.672 vs 66.481 ms、PSS 49.8 vs 433.5 MB、CAND `nihao` 0.068/0.213 vs 0.218/0.568 ms、batch 3.123 vs 4.317 ms/req。报告 `docs/engine/p4-report.md §16`。

16. **第五轮小额优化：宿主共享文本句柄与引擎边缓冲复用（2026-12-29，不升版本号）**：把 §16.2 末尾列出的可选方向全部实施，不改候选流/数据格式/API。
   - 引擎（`engine/crates/engine-core/src/{user.rs,pipeline.rs}`）：`user.rs` 新增 `for_each_phrase`（读锁内按插入序逐条回调、零克隆，`phrases_for` 保留）、`phrase_title` 改 `char_indices().nth(PHRASE_TITLE_MAX)` 直接切片去 `Vec<char>`；`pipeline.rs` `Scratch` 增 `dups`/`edges_buf`/`edge_texts` 会话级复用（`dedup_by_text(list, dups)` 清空复用，`finalize_word_candidates`/`finalize_mixed_candidates` 传 `dups`）、`phrase_candidates` 改 `for_each_phrase` 回调式（标题去重改线性比较）、`EdgeWord` 去生命周期（`DICT_EDGE = u32::MAX` + `own_idx: u32` + `edge_str` 取文本）、`translate_path` 增 `edges_texts: &mut Vec<String>`、去 `use std::borrow::Cow`；`attach_emoji` 逐行确认无可省未改。
   - 宿主（`crates/zime-server/src/{main.rs,window.rs}`）：新增 `type SharedStr = Arc<str>` 与共享空值 `empty_shared()`/`empty_words()`/`empty_slots()`；`LAST_SPELLING`/`LAST_EFF`/`LAST_RAW`/`VPAGE`/`LAST_PAGE`/`LAST_ITEMS`/`SHOWN_SYMS`/`SHOW_SEEN`/`LongState.spelling` 全部共享句柄化；`page_items`/`engine_candidates` 返回 `Arc<Vec<String>>`，`FlipOut`/`v_panel_show`/`v_sym_show`/`long_flip`/`engine_nonempty_page`/`overflow_flip`/`flip_page` 改 `Arc<Vec<...>>` 传递（`Arc::clone` 取代整页/整表克隆）；`page_items` 末尾去 `items.clone()`、`SHOWN_SYMS` 追加用 `Arc::make_mut` 原地扩展；`window.rs` `State.items: Arc<Vec<String>>`，`show`/`update_items` 直接接管 `Arc<str>`/`Arc<Vec<String>>`。
   - 验证（高性能电源）：引擎独立 workspace 测试 **109/0**、`engine-cli batch` 1544 例 0 失败且与基线逐字节一致（`QUERY_IDENTICAL`）、`engine-replay`（`replay_opt3`）退出 0、`engine-bench --gate --repeats=3`（`p7_bench_opt`）退出 0（B1 P50/P99 0.0241/0.2953→**0.0215/0.2597 ms**、B2 退格 P99 0.4482→0.4365、B3 短/长 P99 0.1472/0.1143→0.1325/0.1069、冷启动首候选 P99 0.8109→0.7555、内存持平 22.92 MB / 1 万用户词 25.27 MB）；宿主 `cargo test --release --offline --workspace` **218/0**（`zime-server` 96/0）、release 0 警告；`ZIME_PROF` 两轮 CAND **137.39/138.50 µs**（上轮 138.42/141.25）、`page_items` 6.84（上轮 7.82/7.54）；真实逐键 2000 键 P50/P99 0.166/0.642 ms（上轮 0.172/0.608）；协议对比 旧 rime→新引擎 HELLO 79.5→37.8 ms、首候选 54.045→0.603 ms、PSS 429.7→51.2 MB、FLIP P50/P99 0.123/0.592→0.050/0.123 ms、batch 3.730→3.054 ms/req。**补充（同日）**：`OverflowPage.spelling` 也改 `SharedStr`（`page_items` 入口与 `arrange_slots` 各一次构造共享句柄，溢出页/`VPAGE`/`SHOWN_SYMS`/`LAST_PAGE`/`LAST_ITEMS` 共用，不再每键首页 `to_string()`）；宿主 release 0 警告、测试仍 **218/0**、`prof_typing` 复跑 CAND 141.99 µs、隔离翻页冒烟（10 拼写 CAND→FLIP±）正常；报告 `docs/engine/p4-report.md §17–§18`。

17. **引擎独立版本号启用（2026-12-29，宿主不升版本号）**：`engine/Cargo.toml` 的 `[workspace.package] version` 由占位 `0.0.1` 定为 **`0.1.0`**（引擎首个独立对外发布版本，与 Zime 宿主版本号解耦；`engine-core`/`engine-compiler`/`engine-cli`/`engine-testkit` 继承，`engine/Cargo.lock` 同步）；规则写入 `docs/engine/api-v0.md §10`（0.x 契约可破：不兼容变更 minor+1、向后兼容功能/性能/修复 patch+1，1.0 起严格 semver；不随宿主出包自动递增），`engine/README.md` 顶部标注当前版本；`engine-cli --version` → `0.1.0`、`engine-compiler --version` → `0.1.0`、`engine-oracle --version` → `0.1.0`；引擎 workspace 测试 **109/0**；宿主 Zime 版本仍 `1.6.7`（下一版 `1.6.8`）。报告 `docs/engine/p4-report.md §19`。

18. **修复：拼音串与第一候选词中心线垂直对齐回归（2026-12-29，不升版本号）**：用户定义「拼音串和第一候选词中心线垂直对齐」，V1.6.7 第 2 条只覆盖单栏窗口形态，本轮查实两处缺口并修复——
    - **单栏首键拿不到 `cx`**：每段新拼写首键（新组合）宿主还没排版出新串，探针 `place_caret_end`（`crates/zime-tsf-probe/src/lib.rs`）整段 `GetTextExt` 量不到外接矩形，回退时把 `cx` 置 `None`，候选窗退回贴光标（修复前日志 `candidates(n) → cx=None`，第 2 键起才有）。修复：整段拿不到 `cx` 且回退点有效时，克隆 range → `Collapse(TF_ANCHOR_START)` → 对串首插入点 `GetTextExt` 取左缘，`cx = (左缘 + 回退点 x) / 2`；`view` 改 `Option`。
    - **双行 / 面板窗内拼音串从未居中**：`crates/zime-server/src/window.rs` 新增纯函数 `first_word_center` / `py_center_left` / `single_want_x`；`Kind::Double` 与 `Kind::Panel` 的 `py_left` 改按首选项词条中心居中（不越过内边距 / EN 徽标后起点），`refresh_window` 调 `single_want_x`；单栏行为、空候选态、`Vertical` 不变。
    - **防回归**：单测 `window::tests::preedit_center_aligns_with_first_word`（`double`/`panel` 断言 `py_rect` 中心与首选项词条中心 ≤1px；`single`/`single_wrap` 断言窗口左缘 + 词条中心 == `cx`、无 `cx` 时退回 `sx`），`THEME_LOCK` 串行化全局 `cand_style`。
    - **验证**：宿主 `cargo test --release --offline --workspace` **219/0**（上轮 218，新增 1 条；`window::tests` 4/4）、引擎 **109/0**（仅 `pipeline.rs` 顶部过时注释改准）；新构建覆盖安装（探针 525,824 B、server 3,062,272 B，旧件备份 `.old.*`），`HELLO OK 5 zime-server-1.6.7`。实机记事本逐形态截图实测（批注线中心 ↔ 拼音串字形中心）：`single` `nihao` 0px / 首键 `n` 1px；`double` ≤1.5px / ≤1px；`panel` 0px / 1px；首键日志 `candidates(n) ... cx=Some(1068)`。测后恢复 `cand_style=single` 并核对 `config.ini`。报告 `docs/engine/p4-report.md §20`。
19. **修复：打不出汉字、Shift 切不了中英文（2026-12-29，不升版本号）**：根因是 `C:\Program Files\Zime\engine\data\` 仍为词典 v1 数据（`ZLEX\x01`、`pinyin.full.lex` 104,797,723 B），而部署的 `zime-server.exe` 只支持 v2——启动日志 `native: 加载失败: 打开引擎数据失败（…）：UnsupportedFormat { found: 1, supported: 2 }`，引擎未加载：候选退到演示词表（`src=demo`）故打不出汉字，`ascii_mode` 无引擎可写、`STATUS` 恒 0 故 Shift 切不动。修复：安装目录 v1 数据备份到 `E:/test/temp-archive/zime-install-data-v1-20261229/`，部署 `E:/test/engine/data/` v2 8 文件（`pinyin.full.lex` 82,002,235 B `ZLEX\x02`、`abbrev.bin` 35,207,290 B `ZABV\x02` 等），重启服务（`native: engine ready … ms=3 warm_us=510.1`）。顺带纠正探针 `request_edit_ex`（`crates/zime-tsf-probe/src/lib.rs`）：`0x80040209` 是 `TF_E_READONLY`（`TF_E_SYNCHRONOUS = 0x80040208`，此前误判）；仅 `TF_E_SYNCHRONOUS` 才以 `TF_ES_ASYNC | TF_ES_READWRITE` 重试（成功后 `pump_edit_session(800)`），`TF_E_READONLY` 直接记日志立即返回、不再空等 800ms。验证：`SET ascii 1/0` 往返、Shift 单击 `STATUS ascii` 0→1→0；记事本 `nihao` → 候选 `["你好",…]` → 空格上屏、读回 `'你好'`（`RequestEditSession ok hr=0x00000000 ran=true`）；探针 528,896 B（旧件备份 `.old.233301`）。详见 `docs/engine/p4-report.md §21`。

## [V1.6.7] — 2026-12-28

版本号 `1.6.6 → 1.6.7`。本版修复升级后候选栏首次透明、单栏首选项居中、右键候选后左键不上屏三处问题，并统一状态栏配色与图标、安装默认值、设置页信息架构（11 项）：

1. **升级后首次切换输入法候选栏透明**（`crates/zime-server/src/window.rs`、`main.rs`、`theme.rs`）：根因是候选窗出现淡入动画的定时器 `SetTimer` 在部分时机失败，`ANIM_T0` 残留导致窗口 alpha 停在 0，直到下一次重触发动画才恢复（表现为「打一个字后就好了」）。修复：`start_show_anim` 检查 `SetTimer` 返回值，失败时清掉 `ANIM_T0`、直接写回满 alpha；`tick_show_anim` 与 `refresh_window` 在未处于淡入 / 淡出时兜底写回 `theme::with_opacity(255)`；服务启动与窗口线程初始化前先 `theme::refresh_system()` 刷新系统动画与高对比状态。实测 `CAND` 首次 alpha 序列 `0→95→142→182→214→236→250→255`（约 150ms 到满），记事本首键 370ms 内到 255 且底色为纸白。
2. **单栏形态首选项居中于拼音串正下方**（`window.rs`、`main.rs`）：`CAND` 新增可选拼音中心坐标 `cx`（经 `pos_sane` 过滤后传入窗口）；单行紧凑 / 单行折行形态把首选项词条（划红线的候选）的水平中心对准预编辑拼音串中心（`want_x = cx - 首选项中心`），正落在拼音串下方，取不到坐标时退回原定位。实机截图核对首选项与上方拼音串中心在同一条垂直线上。
3. **安装默认值调整**（`main.rs`、`hotkey.rs`）：外观主题默认 `light`（浅色）；候选窗形态默认 `single`（单栏紧凑）；每页候选数默认 `7`；框选截图热键默认 `alt+a`（`hotkey::DEFAULT_SHOT`）；自定义标点键默认内置 `91=「」;123=〔〕`（`[` → `「」`、`{` → `〔〕`），设置列表中可逐条删除或继续新增；旧配置与旧 hex 写法兼容读取。
4. **英文字母后句号半角化**（`crates/zime-tsf-probe/src/lib.rs`）：新增 `half_punct_after`，把「数字后句号用英文 `.`」扩展到英文字母后；`Action::InsertPunct` 读取光标前字符做替换，`compose_punct_commit` 对处于组合中的直打英文词（先上屏候选再拼标点）同样按末字符半角化，覆盖拼音串回车原样上屏后、Shift 单击上屏后与直打英文后按句号三种场景（`。` → `.`，数字后 `：` / `，` 同步半角）。
5. **状态栏默认 / 非默认配色**（`bar.rs`）：`is_on` 改为只有非默认状态为真（`ascii / full / punct / trad`），默认组合「中文 / 半角 / 中文符号 / 简体」一律深墨字，仅英文 / 全角 / 英文符号 / 繁体显示朱砂红；悬停与按下仍以墨色变化区分。
6. **状态栏最左侧输入法图标**（`bar.rs`）：新增朱砂圆角方形内含白色 Z 的图标（`T::LOGO` / `Zone::Logo` / `draw_logo_box`，与托盘图标同款），左键或右键点击均弹出状态栏菜单；命中区、分隔线与布局随图标重算；`WM_SETTINGCHANGE` 同步刷新自动主题与系统动画状态。
7. **首选项批注线下移**（`window.rs`）：选中候选下方 2px 朱砂横线下移 3px，与候选文字留出间距。
8. **右键候选后左键不上屏修复**（`zime-tsf-probe/src/lib.rs`）：根因是候选右键菜单阻塞宿主 UI 线程，点菜单外导致宿主终止组合并在文档残留原始拼音，之后的左键候选把残留拼音直接上屏。修复：右键菜单期间以 `INTERNAL_END`（`InternalEndGuard` / `mark_internal_end`）标记主动结束，`OnCompositionTerminated` 记录外部遗弃的拼音（`Host.orphan_spelling`），`WM_ZIME_CLICK` 以 `spelling` 与 `orphan_spelling` 是否都为空判断；`resolve_commit` 回落 orphan，新增 `replace_orphan_with`（按选区核对原拼音一致后替换为汉字），提交 / 取消 / 语音结束 / 激活停用均清理并打标。回归用例：「右键候选后点菜单外（标题栏）再左键候选 → 仍上屏汉字且无残留拼音」。
9. **移除两处设置冗余**（`crates/zime-settings/src/main.rs`）：外观页删除「字体筛选」输入框（中文字体 / 拼音字体仍可在全部已装字体中直接下拉选择）；语音页「已安装的模型」与上方档位卡片按模型 id 去重，同一语音模型只显示一次。
10. **输入方案改为下拉筛选**（`zime-settings/src/main.rs`）：常用页「输入方案」不再平铺全部方案卡片，改为下拉框选择（全拼 / 双拼·自然码 / 双拼·微软 / 双拼·小鹤），下方显示所选方案说明。
11. **外观页重新分组排版**（`zime-settings/src/main.rs`）：实时预览固定顶部；「外观」卡片（主题、不透明度、投影）与「候选窗口」卡片（形态与排列 / 字号与字体 / 配色三组；下拉框与复选行左缘对齐、两列栅格）重新排布，保留全部原有可设置项（含中文字体与拼音字体）。
12. **验证**：`cargo test --workspace --release --offline` **141/141**；`tools/regress.py` 全量 **407/407**（20 张 UI 基线按 V1.6.7 重录并同步 `docs/screenshots`，含默认标点 `punct_map` 恢复、新默认值断言）；`tools/run_daily_isolated.py --fresh` 92/92 + 引擎快检 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字；#38 / #45 专项复现脚本、状态栏图标左键 / 右键菜单实机点击、单栏居中实机截图与设置页目检均通过。

## [V1.6.6] — 2026-12-27

版本号 `1.6.5 → 1.6.6`。本版集中改进设置界面的易用性与人性化（6 项）：

1. **关窗 / 取消时未保存改动先确认**：点窗口关闭按钮或底栏「取消」时，如有未保存改动先弹半透明遮罩确认层（`Stack` 遮罩 + 居中卡片；`App.close_confirm`、`Message::CloseRequested / CloseConfirmSave / CloseConfirmDiscard / CloseConfirmCancel`，统一入口 `request_exit()`），三选一「返回继续编辑 / 不保存，直接关闭 / 保存并关闭」；无改动或已应用后直接退出。确认层弹出期间 `update` 只响应确认层三操作与系统主题变化（模态守卫）。「保存并关闭」若草稿非法（如隐藏等待时长填 0）则不退出、留在界面并在底栏显示红色原因，不写坏配置。
2. **升级后「本次更新」提示卡片**：通用页顶部对尚未看过的版本显示「已更新到 Vx.y.z · 本次更新」卡片（要点 + 「知道了」），点击后记住已读（新文件 `%LOCALAPPDATA%\Zime\settings-ui.ini` 的 `seen_version`）；每个版本首次打开设置出现一次，不影响日常操作。
3. **设置窗口记住大小与位置**：移动 / 缩放后去抖 600ms 写入 `settings-ui.ini`（`win_x / win_y / win_w / win_h`，iced 内尺寸），下次打开恢复上次位置与尺寸；坐标越界（显示器变化或非法值）自动回退默认居中，尺寸仍沿用。由 `window::Event::Moved / Resized` 驱动、单定时器代次去抖（`schedule_window_persist()`），干净退出时也会落盘。
4. **自定义短语管理升级**（词库页）：已有短语逐条列出（缩写代码、首行摘要 + 「共 N 行」、编辑 / 删除按钮，编辑中的条目高亮）；点「编辑」把该条填入表单、按钮变「保存修改」（先删原条目再加新条目，缩写代码与正文都可改，改代码等于改名），可「取消编辑」；表单右侧新增「换行」按钮，点一下在正文里插入换行，不必手输 `\n`（提交时由服务端还原为真实换行）；文案标明正文最长 1000 字；「刷新列表」可手动刷新；添加 / 保存成功才清空表单，失败保留内容并提示（编辑场景提示「已保存修改 / 保存失败」）；新增单测 `parse_phraselist_and_results`。
5. **按卡片「恢复默认」**：各设置卡片标题右侧新增「恢复默认」（`CardKind` + `reset_card()`），只把该卡片的字段恢复默认值到草稿，其余卡片不动；底栏显示「「某卡」已恢复为默认（点「应用」或「确定」生效）」，仍需点「应用 / 确定」才落盘。
6. **全屏应用时暂不显示状态栏**：状态栏卡片新增开关「全屏应用时暂不显示状态栏」（`bar_hide_fullscreen`，默认开；`CONF` 可读、`SET bar_hide_fullscreen 0/1` 可改，`--check` 含 `bar_hide_fullscreen=`）；前台是独占全屏的游戏 / 视频时输入不弹出状态栏，退出全屏或下次输入时恢复。判定用「窗口外框四边恰好贴合整块显示器且非最大化窗口」（`rect_fills_monitor()` + `IsZoomed` 排除），避免 Win10+ 最大化窗口的不可见边框被误判成全屏。新增实机回归：模拟全屏窗口下 `CAND ni` 不显示状态栏、销毁全屏窗口后恢复显示。
7. **验证**：`cargo test --workspace --release --offline` **141/141**（+2）；`tools/regress.py` 全量 **406/406**（含全屏避让实机、`SET bar_hide_fullscreen` 往返 / 非法值 / 配置不改、`--check` 新字段；20 张界面基线按 V1.6.6 重录：设置页 16 张 + 候选 2 张 + 状态栏 2 张）；`tools/run_daily_isolated.py --fresh` 88/88 + 引擎快检 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字；实机验证关窗确认三路径（含非法草稿留页）、升级提示卡片（`seen_version` 1.6.5 → 1.6.6）、窗口记忆与越界回退、短语添加（「换行」生成真实多行）/ 编辑改名 / 删除、卡片级恢复默认（只改草稿、应用落盘）。

## [V1.6.5] — 2026-12-27

版本号 `1.6.4 → 1.6.5`。本版优化设置「常用 → 符号输入 → 自定义标点键」的交互与可自定义范围：

1. **默认收起、点击展开**：常用页「自定义标点键」改为折叠行（左侧标题 + 已定义条数，右侧「展开 ▾ / 收起 ▴」），点击标题行展开 / 收起（`Message::PunctToggle`、`App.punct_open` 默认 `false`）；「成对符号自动补全」开关与说明保持常显。
2. **按键列表补全到主键盘全部 32 个符号键**：`PUNCT_KEYS` 由 19 个扩为 32 个，新增 `Shift + 1..0` 的 `! @ # $ % ^ & * ( )` 与 `` ` `` `~` `-` `_` `=` `+` `\` `|`（及 `[ { ] } ; : ' " , < . > / ?` 原有项统一按键位排布）；按键盘排布排序，标签直接标明按键与符号。小键盘 `* + - . /` 的 keysym 与主键盘相同自然覆盖，宿主 `punct_vk` / `punct_keysym` 原本就对这些键发 `PUNCT`，服务端 `parse_punct_map` 本就接受全部 ASCII 非字母数字 keysym，无需改宿主与服务端校验。新增单测 `punct_keys_cover_all_keyboard_symbols`（与 ASCII `0x21–0x7E` 非字母数字全集比对）、`punct_map_accepts_all_keyboard_symbol_keysyms`（服务端侧同口径）。
3. **目标符号输入框改为下拉**：右侧文本框换成 `pick_list`，先列 60 个键盘不能直接打出的常用符号预设（成对 / 对称符号 12 个：`「」 『』 “” ‘’ 【】 〔〕 〖〗 《》 〈〉 （） ［］ ｛｝`；单一标点 11 个：`、 。 ， ； ： ？ ！ …… —— · ～`；常用符号 / 单位 / 带圈数字 37 个：`￥ ¥ ℃ ° ± × ÷ ≠ ≤ ≥ ≈ ∞ √ → ← ↑ ↓ ★ ☆ ※ § © ® ™ ♪ ①–⑩`）；最下方「自定义…」选中后出现文本输入框可输入任意 1–8 字符符号（`Message::PunctPick`、`App.punct_pick`）。新增单测 `punct_presets_valid_and_unique`。
4. **验证**：`cargo test --workspace --release --offline` **139/139**（+3）；`tools/regress.py` 全量 **397/397**（常用页基线只拍滚动区顶部，默认收起后的变化未超阈值，20 张基线无需重录）；`rare_words_test.py` 120/120 词、378/378 字；`verify_fixes.py`、`verify_polish.py`、`verify_realtime.py`、`verify_longword.py` 全过；管道实测 `SET punct_map 33=！;45=——;61=→;124=｜` 落盘明文 `punct_map=33=！;45=——;61=→;124=｜`，`PUNCT 33/45/61/124` 分别返回 `！`、`——`、`→`、`｜`；实机截图确认收起态与展开态（下拉与添加按钮同行无裁切）。

## [V1.6.4] — 2026-12-27

版本号 `1.6.3 → 1.6.4`。本版修复 V1.6.2 加入的设置→常用→符号输入「自定义标点键」不生效，并把候选栏文字渲染从 GDI 改为 DirectWrite 灰度抗锯齿（候选词不再发虚、楷体/仿宋不再糊）：

1. **自定义标点键不生效修复**（`crates/zime-settings/src/main.rs`、`crates/zime-server/src/main.rs`）：根因是设置端 `apply_draft` 成功回调把协议用的 hex 串（如 `33343de3808ce3808d`）写回设置端配置副本，随后 `save_config` 整份覆盖 config.ini，把服务端刚写的明文 `punct_map=34=「」` 覆盖成 hex；服务端重读时 `parse_punct_map` 找不到 `=` 得到空映射，自定义标点全部失效。修复：设置端 `punct_map` 成功回调写回明文 `d.punct_map.trim()`；设置端 `Draft::load` 新增 `punct_map_from_config_ui`（明文规范化 + 旧 hex 串兼容解码，顺序先判纯 hex 再解码，避免对明文做十六进制切片）；服务端 `load_config` 新增 `punct_map_from_config` 兼容解码曾被写坏的 hex 配置。新增单测 `punct_map_from_config_recovers_hex`、`punct_map_from_config_ui_reads_plain_and_hex`。
2. **候选窗文字渲染改 DirectWrite 灰度抗锯齿**（`crates/zime-server/src/emojitext.rs`、`crates/zime-server/src/window.rs`）：候选词、序号、组拼串、`EN` 角标、页码、无候选提示全部由 GDI `DrawTextW`（`ANTIALIASED_QUALITY`）改为 DirectWrite 排版 + D2D 灰度 AA（与 emoji 路径、设置预览同一套字形光栅化），支持任意字体族（中文字体 / 拼音字体 / 等宽 Consolas）与左 / 右 / 居中对齐；量宽 `tw` / `item_width` 同步改走 DirectWrite `measure_face`，与绘制同源。`emojitext::draw_text` 按底色缓存位图（未变项直接 BitBlt）、DirectWrite 失败回退 GDI。实测微软雅黑 / 宋体 / 楷体 / 仿宋的中文族名与对应英文族名渲染像素完全一致（DirectWrite 正确识别中文族名）；候选栏文字笔画更实更清晰，楷体 / 仿宋不再糊。
3. **验证**：`cargo test --workspace --release --offline` **136/136**（+2）；`tools/regress.py` 全量 **397/397**（`cand_light` / `cand_dark` 基线按新渲染重录并同步 `docs/screenshots`，其余 18 张不动）；`verify_fixes.py`、`verify_polish.py`、`verify_realtime.py`、`verify_longword.py`、`tools/rare_words_test.py`（120/120 词、378/378 字）全过；本机管道实测 `SET punct_map` → 磁盘明文 → `PUNCT 34` 返回自定义符号，模拟 hex 污染配置重启后仍可恢复。

## [V1.6.3] — 2026-12-27

版本号 `1.6.2 → 1.6.3`。本版修复多音节生僻词逐字选时「词里看到的字翻不到单字」「三个字及以上第二、三字选不全」：

1. **生僻字逐字选补全**（`crates/zime-server/src/main.rs`、`crates/zime-server/src/correct.rs`）：多音节拼写的补充字页（`long_pieces`）改为每音节依次列出：① 词频前 15 个常用字；② 首页候选词中出现过但不在常用字里的该音节字；③ 第二个音节起补该音节全部字表（`correct::syllable_chars(syl, usize::MAX)`，新增 `correct::syllable_has_char` / `syllable_index_ready` 用于按读音归位与核验）。修复「词里看到的字翻不到单字」「三个字及以上生僻词第二、三字选不全」：librime 后续单字页只列第一个音节的字，此前每音节只补 15 个常用字，`yuhan` 的「晗」、`jujingyi` 的「婧 / 祎」等生僻字在任何一页都无法作为单字选中。
2. **验证**：`cargo test --workspace --release --offline` **134/134**（新增 `long_pieces_includes_chars_from_candidate_words`）；`tools/regress.py` 全量 **397/397**；`rare_words_test.py` 120/120 词、378/378 字；`E:\test\scratch\verify_longword.py` 实测 `yuhan`（御 → 晗）、`jujingyi`（鞠 → 婧 → 祎）与 `shiyan`（试 / 食 / 盐）均能选到单字并正确上屏。

## [V1.6.2] — 2026-12-26

版本号 `1.6.1 → 1.6.2`。本版在 V1.6.1 之后整理设置界面信息架构、收敛界面与输入体验，并修复语音首次点麦克风不出字：

1. **外观页移除主题预设，只保留高度自定义**：删掉设置「外观」的四套主题预设下拉与色卡、服务端 `theme_preset` 配置与 `SET theme_preset` 协议，默认素笺只作自定义色选「自动」时的底层 token；外观主题（跟随系统 / 浅色 / 深色）与候选窗口逐项自定义全部保留。
2. **移除候选词小字微标**：去掉 `短 / 词 / 造 / 符 / 补 / 糊 / 纠` 徽标、面板角标与组字串下沿浅点线及其标签计算与 hook，候选列表不再出现看不清的小字；排序、自动纠错、模糊音与长句按音节补字功能本身不变。
3. **恢复精确符号码候选且不挤占字词**：`si → 4️⃣ ④`、`yinhao → “” “` 等 47 组符号候选重新在首页出现，以额外槽位追加在字词排满之后（合计不超过 2 个符号），任何字词槽位都不被替换、被挤出的引擎词仍进溢出页可翻到。
4. **新增自定义标点键映射**：`Config.punct_map` + `SET punct_map <hex>` + `PUNCT` 优先查自定义映射，设置「常用 → 符号输入」可把任意标点键（如 `Shift + '`）改为 `「」` 等目标符号；填单个左半符号自动补成一对并让光标居中，未配置的键继续走原标点规则。
5. **语音首次点麦克风不出字修复**：根因两处叠加——① 空闲监视把「尚未记录过语音活动」当成已闲置，服务启动预热好的流式引擎在约 15 秒后的首次巡检被释放，之后首次点麦克风要重新加载约 4 秒；② 点麦克风时胶囊已弹出、采集却要等引擎加载完才启动，加载期说的话全部丢失（会话结束 0 帧、空提交，表现为「只有关掉胶囊再点第二次才正常」）。修复：`release_if_idle` 不再把未记录活动判为闲置，预热开始/成功刷新活动时间，并在 `STARTING` 启动期跳过释放；`start_inner` 改为先启动采集、再确保引擎就绪，加载期语音在进程内队列缓存，引擎就绪后补喂解码。新增 `last_active_is_idle` 单测。实测默认配置预热 20 秒后引擎仍在、首次点击 6 ms 开录即出字；`ZIME_VOICE_IDLE_SECS=3` 强制释放后首次点击重载 3.59 秒，期间 378 帧音频完整保留、`commit` 成功。
6. **验证**：`cargo test --workspace --release --offline` **133/133**；`tools/regress.py` 全量 **397/397**（20 张界面基线按 V1.6.2 重录并同步 `docs/screenshots`，复跑一致）；`run_daily_isolated.py --fresh` 88/88 + 快检 13/13；`rare_words_test.py` 120/120 词、378/378 字；`E:\test\scratch\voice_repro.py` 两种场景（默认常驻 / 强制释放重载）首次点击均正常出字；`verify_fixes.py`、`verify_polish.py`、`verify_realtime.py` 全过。

### 设置界面信息架构整理

1. **移除界面中的「同步」概念**：删除「立即同步」按钮、同步目录选择与「更改目录 / 恢复默认」、最近同步时间、快照文件路径，以及对应的设置消息与格式化函数；`DICTSYNC` 底层自动合并机制与协议保留（导入 / 导出 / 删除词条 / 引擎启动时仍自动执行），不向用户暴露。
2. **词库页按职责重排**：由三张概念交叠的卡片改为「词库概况 / 我的词 / 自定义短语 / 学习数据管理」四张单一职责卡片，短语录入独立成卡；清理 `.tsv` 文件名、TSV 列格式与内部路径等实现细节，维护按钮按「维护 / 按类别清空」分组。
3. **文案瘦身与口径修正**：压缩状态栏、符号输入、外观配色、配置导入导出、输入法管理等长段说明；修正外观页残留的「不透明度 60%–100%」为 85%–100%；README 用户向说明同步去掉「立即同步 / 更改同步目录」并更正自定义短语上限。

## [V1.6.1] — 2026-12-26

版本号 `1.5.1 → 1.6.1`。本版在 V1.5.1 之后做复查打磨，覆盖隐私口径、短语正确性、设置交互、空闲与热路径性能、热键冲突检测、测试脚本恢复安全与实机覆盖：

1. **诊断包脱敏**：`zime-reg::sanitize_config_text()` 作为配置脱敏单真源，服务端 `CFGEXPORT` 与设置界面 `export_diag()` 共用；诊断包内 `config.ini` 恒定清空 `voice_key`，不再随 zip 带出 DPAPI 密文，与配置导出口径一致。
2. **自定义短语按代码精确展开**：新增 `PSlot::Phrase { code, title }`，注入时候选绑定短语代码，COMMIT 按 `code` 精确反查正文，消除不同短语首行标题撞车时误展开；短语已删除时退回标题而不误展开别条。
3. **全角开关不改写短语正文**：`commit_text_fullwidth()` 对展开后的自定义短语正文跳过全角转换，`{date}` / `{time}` 展开结果保持半角，普通候选仍按全角开关转换。
4. **移除「设置搜索」功能**：删除 `SEARCH_ITEMS` 静态索引、顶部搜索框、搜索结果页与相关消息/状态，界面改为纯标签页导航，避免静态索引与控件漂移；README 设置界面说明同步。
5. **配置导入 / 导出增加系统文件选择框**：新增「浏览…」按钮与导入/导出 `IFileOpenDialog` / `IFileSaveDialog` 复用，路径留空时点导出/导入直接弹框，同时保留手填绝对路径。
6. **胶囊气泡空闲重绘回收**：`capsule.rs` 的 `SetTimer`/`KillTimer` 本就按需启停；补充 `bubble_frame_unchanged()`，仅显示失败气泡且内容/缩放未变时跳过 16 ms 全缓冲重绘。
7. **排序缓存热路径去读盘**：新增 `CFG_GEN` 配置代次（`load_config()` 读盘时递增），`RANK_CACHE` 键由模糊音字符串改存 `CFG_GEN`，`rank_items` 命中缓存不再 `metadata()` / 克隆整个 `Config`；`arrange_slots` 提前一次读配置保证外部编辑即时失效。
8. **设置页「状态栏按钮」布局与文案**：7 个复选按钮原单行排在 100px 标签右侧，宽度超出卡片右边界造成右侧裁切；改为通栏 4 + 3 两行排布，说明文案通栏完整显示；同步修正 `ERR cand_opacity` 提示中的旧范围 `60–100` → `85–100`。
9. **热键冲突检测**：新增 `hotkey::probe()` 与 `HOTCHECK <hex>` 只读探测（0 空闲 / 1 外部占用 / 2 本服务已注册 / 3 非法），与热键线程注册循环互斥、探测后立即注销不抢占按键；设置页录制热键时实时检查草稿内部重键与外部占用并拒绝冲突键位，进入「快捷键」页与切换开关时批量探测，页内标出「被占用」与具体组合；`regress.py` 引入 `HOTCHECK` 环境占用容错，在第三方占用默认截图键时断言拒绝并回滚，不再误报代码回归。
10. **隔离测试脚本服务恢复安全**：`tools/run_daily_isolated.py` 停机前记录普通服务是否运行，用 `finally` + `atexit` + `SIGINT`/`SIGTERM` 保证异常与中断都会恢复；原本未运行则结束时不凭空拉起；停机状态文件写在隔离目录上级（不受 `--fresh` 清理），进程被强杀留下停机状态时下次运行自动恢复，启动失败重试并给出手动恢复命令。
11. **实机覆盖与用户词表清理**：提取 `window::clamp_candidate_pos` / `bar::clamp_to_area` 纯函数并补多屏负坐标、混合 DPI、小工作区单测；`write_freq_entries` 改原子写；备份用户数据后通过 `ZFREQ DEL` 清理「中國」测试残留并将 `userfreq.tsv` 重复历史压缩为每词最高词频（17606 → 1100 行，备份 `E:\test\zime-userdata-backup-20261226`）；新增 `E:\test\scratch\verify_realtime.py` 实测 HOTCHECK、真实显示器/DPI 钳制、音频输入设备、语音胶囊窗口（LAYERED | NOACTIVATE、不抢焦点、自动隐藏）与输入法移除/恢复成对可逆（IMLIST 与注册表完全一致）。
12. **验证**：`cargo test --workspace --release --offline` **130/130**；`tools/regress.py` **396/396**（20 张界面基线重录并同步 `docs/screenshots`）；`run_daily_isolated.py --fresh` 88/88 + 快检 13/13；`rare_words_test.py` 120/120 词、378/378 字；`verify_fixes.py`、`verify_polish.py`、`verify_realtime.py` 真实管道与实机专项全过。

## [V1.5.1] — 2026-12-26

版本号 `1.4.9 → 1.5.1`（逢 9 进位）。本版对 V1.4.9 落地后的复查缺口做安全加固、未完成项补齐与性能/无障碍回收：

### 安全与配置备份（T9 加固）

1. **`CFGEXPORT` / `CFGIMPORT` 脱敏与全量备份**：导出恒定清空 `voice_key`（DPAPI 密文也不导出），并追加 `# ZIME_BACKUP_BEGIN` / `# FILE <name> <hex>` 数据段，携带 `pinned.tsv`、`custom_words.tsv`、`learned_words.tsv`、`userfreq.tsv`、`phrases.tsv`、`suppressed.tsv` 六份用户数据；导入整包校验白名单与 hex，严格拒绝任何非空 `voice_key`（防明文密钥落盘与跨机密文误用），保留本机原有 DPAPI 密钥；`save_config` 与配置/数据落盘统一走原子写（临时文件 + rename），写前逐一备份 `.bak`，任一步失败自动回滚；导入后清空用户词表缓存并推进 `RANK_GEN`。设置页「配置导入 / 导出」文案与结果提示同步说明范围与脱敏口径。
2. **vendor 版本元数据**：修复 `vendor/version-info.txt` 与 `vendor/msvc/version-info.txt` 尾随空格与拆行损坏，修正 `vendor/dist/lib/pkgconfig/rime.pc` 为 `1.19.0`；核验实际随包 `rime.dll` 内嵌 `1.19.0` 字符串且含 lua / octagram / predict 三插件。

### 补齐未完成项（T10 / T6）

3. **语音失败提示改为柔和气泡**：`voice.rs::alert` 不再弹模态 `MessageBoxW`，改调 `capsule::show_bubble(msg, 5000)`；胶囊分层窗口复用顶部透明区渲染 360×56 多行自动换行气泡，不抢焦点、5 秒后自动消失，且会话未激活时也可单独显示，首帧不闪现胶囊本体。
4. **自定义短语支持多行与变量**：`phrases.tsv` 正文以 `\n` 转义保存真实换行，长度上限 200 → 1000 字；候选窗只显示首行标题（超 24 字截断），上屏时按 `PSlot::Inj` 标题反查完整正文并展开 `{date}` / `{time}` / `{datetime}`（不实现 `{clipboard}`，遵守隐私红线）；短语正文不进用户词频，添加/删除/提交日志只记长度与行数，不落盘正文。

### 性能与无障碍回收（T13 / T12 / T14）

5. **来源微标按页一次计算**：新增 `window::set_page_tag_hook` 与 `main::window_page_tags`，一次读取 `LAST_PAGE` 与四份词表算出整页标签，消除每候选多次加锁与 `Arc` 克隆；补「糊」（模糊音命中）/「纠」（自动纠错命中）匹配解释标签，`panel` 形态在格右上角轻标，双行形态在组字串下沿加 1px 浅点线；`correct::fuzzy_hit_with_pinyin` 纯函数化便于单测。
6. **候选窗不透明度下限 60% → 85%**：整窗 alpha 下 85% 是文字对比度底线，同步 `theme::OPACITY_MIN`、设置页选项与 `regress.py` 断言。
7. **安装器强调色对齐**：`zime-setup` 的 `c_accent()` 由 `#D65440` 改为素笺唯一强调色 `#C2462C`（`194,70,44`），悬停/按下/禁用态同步。

### 验证

8. `cargo test --workspace --release --offline` 122 项全过；`tools/regress.py` 396/396 PASS（20 张界面基线差异 ≤0.05%，无需重录）；`tools/run_daily_isolated.py` 隔离 88/88 + 引擎快检 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字；真实管道专项验证通过（导出脱敏、拒绝明文密钥、合法包携带数据段且保留本机密钥、多行短语标题候选与变量展开、日志脱敏、不透明度下限 85）。

## [V1.4.9] — 2026-12-26

版本号 `1.4.8 → 1.4.9`。本版完成改进方案 T3 / T6 / T8 / T9 / T10 / T12 / T13 / T14 八项：Rime 内核升级至 librime 1.19.0；候选窗新增 4 套主题预设（素笺 / 护眼 / 靛青 / 绯樱）、不透明度 60–100% 与投影开关；状态栏按钮可逐项显示 / 隐藏，状态栏与候选窗按所在显示器工作区钳制；新增自定义短语（`phrases.tsv` / `ZPHRASE`）与候选来源微标（词 / 造 / 符 / 补 / 短）；设置界面新增搜索直达与配置导入 / 导出（`CFGEXPORT` / `CFGIMPORT`）；语音胶囊重做为 420 宽柔和气泡并新增实时预览草稿气泡；候选窗、状态栏、语音胶囊与设置预览完成调色板同源审计。验证：`cargo test --workspace --release` 115 项全过（`zime-server` 78、`zime-settings` 9、`zime-voice` 20、`zime-setup` 4、`zime-bench` 2、`zime-reg` 2）；`tools/regress.py` 全量 396/396 PASS（20 张界面基线重录后对比，差异 0.00%–0.01%）；`tools/run_daily_isolated.py --fresh` 88/88 + 引擎快检 13/13；`zime-sim --e2e` 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字。安装包 `dist\Zime-1.4.9-setup.exe`（65623414 字节，SHA-256 `f5af15f02eb7ef103e2b9a1f99cf0b8a47289b2201af4451d84584cfdd301ad1`），在线更新清单 `manifest.txt`。

### Rime 内核

1. **librime 1.19.0**（`crates/zime-server/src/rime.rs`、随包运行库）：Rime 运行时由 1.18.0 升级至 1.19.0，`crates/zime-server/assets/zime-server.manifest` 与 README 依赖表同步为 1.19.0 / 1.19。

### 主题预设与候选窗外观（T12）

2. **四套主题预设**（`crates/zime-server/src/theme.rs`、`main.rs`、`crates/zime-settings`）：新增 `paper` 素笺（默认）/ `eyecare` 护眼 / `indigo` 靛青 / `blossom` 绯樱，每套各含浅 / 深色完整 token（`surface / border / line / hover / press / ink / ink2 / ink3 / accent`），一次切换整组覆盖候选窗、状态栏、语音胶囊与设置界面。配置项 `theme_preset`，协议 `SET theme_preset <id>` 立即换肤并落盘；设置「外观 → 主题预设」四色卡（表面 + 墨字示例 + 强调色点）选中即更新预览，自定义颜色仍叠加在预设之上并走 `theme::cur()` 同一推导。
3. **候选窗不透明度与投影**（`theme.rs`、`window.rs`、`main.rs`、`zime-settings`）：`cand_opacity` 60–100（默认 100），仅作用于候选窗整窗底色与混色（状态栏 / 设置不透明）；`cand_shadow` 默认开，关闭后窗口边缘不画阴影。协议 `SET cand_opacity` / `SET cand_shadow` 即时生效，设置「外观 → 候选窗口」区新增不透明度输入与「候选窗投影」开关，顶部实时预览同步。

### 状态栏按钮与多屏钳制（T8）

4. **状态栏按钮可选显示**（`crates/zime-server/src/bar.rs`、`main.rs`、`zime-settings`）：配置 `bar_show`（逗号分隔按钮 id：`ascii, full, punct, trad, shot, voice, settings`），`canon_show` 规范化（空 / `all` → 全部；未知 id 忽略；至少保留一项），状态栏按可见按钮重算宽度、分隔线与点击命中区；协议 `SET bar_show`。设置「常用」页新增「状态栏按钮」勾选清单（与 `bar::SHOW_ITEMS` 同序，已勾选的最后一项不可取消）。
5. **按所在显示器工作区钳制**（`bar.rs`、`window.rs`）：状态栏拖动 / 还原与候选窗定位改为 `MonitorFromPoint` + `GetMonitorInfoW` 取落点显示器工作区（而非整屏或主屏），多显示器、混合 DPI 或任务栏在侧边时都不越界出屏。

### 自定义短语（T6）与候选来源微标（T13）

6. **自定义短语**（`main.rs`、`window.rs`、`zime-settings`）：新增 `phrases.tsv`（每行 `代码<Tab>短语`，独立于 `custom_words.tsv`，最多 500 条、代码 ≤32 位英文字母 / 数字不区分大小写、短语 ≤200 字）；协议 `ZPHRASE LIST [<hex 过滤>]` → `OK zphrase <n> <hex(code\tphrase)…>`、`ZPHRASE ADD <hex code> <hex phrase>` → `OK zphraseadd <1 新增|0 已存在>`、`ZPHRASE DEL <hex phrase> [<hex code|->]` → `OK zphrasedel <n>`；非法参数 `ERR zphrase` / `ERR badarg`。输入完整代码时短语注入到该拼写候选最前并带「短」微标；`ZFREQ CLEAR` 新增 `phrase` 来源，`ZFREQ LIST` 合并短语来源，删除 / 清空同步。设置「词库 → 自定义短语」支持添加 / 清空并给出明确错误提示。
7. **候选来源微标**（`window.rs`、`main.rs`）：非引擎直接来源的候选词后绘制一枚小徽标：`词` 自定义词、`造` 自造词、`符` 符号 / 表情注入、`补` 长句按音节补充的常用字、`短` 自定义短语；布局计算为徽标预留宽度，正文省略号与「更多」按钮不被挤压；新增 `tag_label` 单测覆盖。

### 设置搜索与配置导入导出（T9）

8. **设置搜索**（`zime-settings`）：顶部「搜索设置项（如 候选字号 / 语音 / 热键）」输入关键词后切换为结果列表，按设置项标题、关键词、所属标签页名匹配；点击结果或右侧按钮跳到对应标签页并高亮定位目标设置项；无匹配时提示可尝试的关键词。
9. **配置导入 / 导出**（`main.rs`、`zime-settings`）：协议 `CFGEXPORT <hex 绝对路径>` 把当前 `config.ini` 写到指定文件（`OK cfgexport <字节数>` / `ERR cfgexport` 拒绝相对路径或写入失败）；`CFGIMPORT <hex 绝对路径>` 校验导入文件（必须是合法配置键值行）后自动将旧配置备份为 `config.ini.bak` 再回写并即时应用（`OK cfgimport <配置项数>` / `ERR cfgimport`）。设置「常用 → 配置导入 / 导出」填绝对路径导出，导入需二次确认。

### 语音胶囊与实时预览（T10）

10. **柔和胶囊与草稿预览气泡**（`crates/zime-server/src/capsule.rs`、`voice.rs`）：胶囊窗口加高为 420 宽 × 100（设计像素）分层布局：上方预览气泡（宽 112–360 按文本量自适应、高 30、圆角 15、浅底 94% 不透明 + 淡边环）+ 下方胶囊主体（高 34、圆角 10、底色 94% 不透明）；流式识别每出文本即 `capsule::set_draft()` 写入 `DRAFT_TEXT`，`tick()` 检测变化重建 GDI 蒙版（`DT_END_ELLIPSIS` 单行省略）并重绘合成，隐藏 / 取消 / 提交时清空。新增 `preview_bubble_shows_draft_text_and_stays_soft` 等单测（capsule 共 12 项）。

### 三处渲染一致性审计（T14）

11. **设置预览调色板同源**（`zime-settings`）：`preview_palette()` 改为委托纯函数 `pv_palette_of()`，逐项对齐服务端 `theme::cur()` 与 `sel_bg()`——预设整组 token（`PresetDef` 全量等于 `theme::PRESETS`）、自定义 bg→surface、text→ink 或按背景亮度自动配 `#1B1A18` / `#F3F1EC`、hl→accent，并重算 `ink2 = mix(surface, ink, .68)`、`ink3 = mix(.60)`、`line = mix(.10)`、border 仅 bg 自定义时改为 `mix(.08)`、选中底浅色 4% / 深色 8%；`PV_ITEM_RADIUS` 常量化并删除废弃的 `Ui.preview_border`。
12. **胶囊调色板纯函数化**（`capsule.rs`）：`palette()` 改为 `palette_from(theme::Tokens, dark, hc)`，确保胶囊底色 / 预览气泡 / 描边 / 渐变全部取自当前主题 token（高对比时底色与边环全不透明）。
13. **一致性测试**：`theme.rs` 新增 `all_presets_tokens_consistent`（4 预设 × 浅深：表面亮度、墨 / 墨 2 / 墨 3 对比递减、强调色 / 悬停 / 按下对比下限、hover < press 等）；`zime-settings` 新增 `preview_palette_matches_theme_tokens` 与 `preview_constants_match_window_design`（`PV_*` 与服务端 `T` 设计常量逐项相等）；`capsule.rs` 新增 `palette_derives_from_theme_tokens_for_all_presets`。

### 验证与发布

14. **回归与基线**（`tools/regress.py`）：新增 T12（主题预设 / 不透明度 / 投影 `SET` 与非法值）、T8（`bar_show` 规范化与未知项）、T6（`ZPHRASE LIST/ADD/DEL`）、T9（`CFGEXPORT` / `CFGIMPORT` 正常与错误路径）断言，共 396 项；`ZIME_VER` 默认值更新为 `1.4.9`；20 张界面基线按新版本号与新设置页重录，`tools/baseline/*.bmp` 与 `docs/screenshots/*.png` 同步。
15. **版本与文档**：`Cargo.toml` / `Cargo.lock` / `zime-server.manifest` / README 同步至 `1.4.9`（`V1.4.9`），README 新增自定义短语、来源微标、主题预设、不透明度 / 投影、状态栏按钮、设置搜索、配置导入导出与语音预览气泡说明，并修正「版本号管理」示例为 `1.4.9 → 1.5.1`、librime 引用为 1.19.0。

## [V1.4.8] — 2026-12-26

版本号 `1.4.7 → 1.4.8`。本版围绕热路径性能与可维护性，以及词频 / 自造词 / 输入法列表管理：日志改为批量缓冲写盘（完整候选日志由 `ZIME_LOG_VERBOSE=1` 开启）、候选排序结果按代次缓存、启动时以实际部署产物同步每页候选数；测试支持 `ZIME_DATA_DIR` 数据目录隔离；新增 `ZFREQ` 词频/自造词/降权管理协议与设置页「Zime 学习与词频」分区、候选右键降权与删除自造词；英文态改用 ink3 墨灰并在高对比下加 `EN` 角标；输入法管理器记录被移除的输入法并支持按原顺序恢复。验证：`cargo test --workspace --release` 107 项全过（`zime-server` 72、`zime-voice` 20、`zime-settings` 7、`zime-setup` 4、`zime-bench` 2、`zime-reg` 2）；`tools/regress.py` 全量 347/347 PASS（含 20 张界面基线重录后对比）；隔离数据目录专项 `zfreq_iso_test.py` 34/34 PASS、`tools/run_daily_isolated.py` 88/88 + 引擎快检 13/13；`zime-sim --e2e` 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字。安装包 `dist\Zime-1.4.8-setup.exe`（65604848 字节，SHA-256 `e911794500f5386e9b35919eedea41b00d1b3469003da10fae3d3688b273b732`），在线更新清单 `manifest.txt`。

### 状态栏显隐与候选窗层级

0. **状态栏按等待时长收起 + 候选窗压回最上层**（`crates/zime-server/src/bar.rs`、`window.rs`、`main.rs`）：点击 Zime 宿主输入处（探针 `IMEACTIVE 1 … doc` 或鼠标左键按下）即显示并重置等待计时；失焦 / 切窗口不立即收起，只有切到别的输入法才在 200ms 后收起（期间有新输入或重新激活则撤销）；停止输入满等待时长自动隐藏。状态栏每次显示 / 拖动后调用 `window::raise_topmost()` 把候选窗重新压回最上面，避免候选字被状态栏遮挡。`tools/regress.py` 的 `barhide` 段同步覆盖该语义。

### 性能与日志

1. **日志批量缓冲**（`crates/zime-server/src/main.rs`）：快路径（每键 `CAND` / `FLIP` 等）只把格式化好的行追加到内存缓冲，由主循环每 100ms 或在缓冲 ≥8KB / 滞留 ≥100ms 时批量落盘；文件超过 256KB 先冲刷再轮转删除重建。`log_candidates` 默认只保留摘要行（拼写、条数、首候选），设 `ZIME_LOG_VERBOSE=1` 恢复完整候选表。退出前（`SHUTDOWN` 的进程级退出路径与主循环）显式 `log_flush()`，修掉最后 ~100ms 日志丢失。
2. **候选排序缓存**（`crates/zime-server/src/main.rs`）：`rank_items` 结果按 `(拼写, 候选集合哈希, RANK_GEN 代次, 模糊音, 纠错开关)` 缓存（上限 256，满则清空）；词频 / 自造词 / 置顶 / 自定义 / 降权 / 词表 / 配置 / 学习状态变更处调用 `bump_rank_gen()` 使缓存失效。
3. **每页候选数与部署产物一致**（`crates/zime-server/src/rime.rs`、`main.rs`）：新增 `effective_page_size`（优先用户 `build`，回退随包 `shared\build`）；启动时与配置 `page` 对比，不一致即调用 `set_page_size` 重写 patch + 重新部署（修复首次安装/隔离目录默认 9 与配置 7 不一致；普通启动日志改为 `rime: page_size=7 (与配置一致)`）。

### 测试数据隔离

4. **`ZIME_DATA_DIR` 数据目录覆盖**（`crates/zime-reg/src/lib.rs`）：设置后 `config.ini`、日志、词频、自造词、置顶、自定义词、降权、`im_removed.tsv`、`rime\user` 全部落在指定目录；新增 `tools/run_daily_isolated.py`（停普通服务 → 隔离启动 → 跑 `daily_use_test.py` → 恢复普通服务，支持 `--fresh` / `--only`）。隔离全量实测 88/88、引擎快检 13/13、日志无异常关键字。

### 词频 / 自造词 / 降权管理

5. **协议 `ZFREQ`**（`crates/zime-server/src/main.rs`）：`LIST [<hex 过滤>]` 返回合并行（`sp\tword\tcount\tsource\tts`，source ∈ `userfreq / learned / pinned / custom / suppressed`）；`DEL <hex 词> [<hex 拼写|->]` 同时从词频/自造词/置顶/自定义/降权移除；`DOWN <hex 词> [<hex 拼写>]` 写入 `suppressed.tsv`（`spelling \t word \t unix_ts`）；`CLEAR <freq|learned|pinned|custom|suppressed|all>`；`DECAY` 一次性词频减半（归零丢弃）。`CMENU` 新增 `op=4`（降低该词权重/不再提示并移出各类人工词表）与 `op=5`（删除当前拼写的自造词）。被降权的词不再被注入、不计词频，排序保留原位次但降权重。
6. **设置页「Zime 学习与词频」分区**（`crates/zime-settings/src/main.rs`）：显示各来源条数，列出词条/拼写/次数/来源/降权时间，逐条提供「降权」「删除」，操作栏提供刷新、衰减词频 ×½、清空词频/自造词/置顶/自定义/降权/全部（清空带二次确认）；`ZFREQ` 失败统一提示原因。
7. **TSF 探针右键菜单**（`crates/zime-tsf-probe/src/lib.rs`）：菜单补充 `op=4 / op=5` 两项并回发 `CMENU`；支持 `CommitKeep` 部分提交（选词后保留剩余预编辑）。

### 英文态可见性

8. **预编辑墨色与 EN 角标**（`crates/zime-server/src/window.rs`、`main.rs`）：英文模式下候选窗预编辑串与光标改用中性墨灰 `ink3`（不再占用朱砂强调色）；系统高对比模式下在预编辑串前加 `EN` 文字角标，并在各候选窗形态中为角标让位。服务在状态更新处调用 `window::set_ascii_mode`，切换英文态时即时刷新已显示的候选窗。

### 输入法管理器：恢复已移除的输入法

9. **移除记录与恢复**（`crates/zime-server/src/im.rs`、`main.rs`）：删除输入法时把 `UTC 时间 / 原顺序(1 起) / spec / 名称 / 是否默认` 追加到 `im_removed.tsv`；新增 `IMREMOVED`（列出记录）与 `IMRESTORE <hex spec>`（校验 spec、当前不在列表、程序仍已安装、存在移除记录后按原序号插回，必要时恢复默认输入法，广播 `WM_SETTINGCHANGE` 并刷新系统语言列表）。错误路径均返回 `ERR imrestore <hex 原因>`。
10. **设置页「已移除的输入法」**（`crates/zime-settings/src/main.rs`）：输入法页底部列出已移除项（名称、原第 N 位、移除时间），逐条「恢复」需二次确认；无可恢复项时给出说明。

### 诊断与测试修复

11. **`CURITEMS` 只读诊断命令**（`crates/zime-server/src/window.rs`、`main.rs`）：返回候选窗当前显示的一页候选（不重算、不改状态）；`crates/zime-sim/src/main.rs` 的 `--e2e` 改用它获取翻页后的期望候选，不再依赖服务日志完整候选表，实测 13/13 通过。
12. **回归套件**（`tools/regress.py`）：新增 `CURITEMS`、`ZFREQ LIST/坏参数`、`CMENU 越界/未知操作`、`IMREMOVED`、`IMRESTORE` 错误路径等无副作用断言（347 项）；20 张界面基线按新版本号与设置页新增分区/已移除区重录，并同步 `docs/screenshots/*.png`；`ZIME_VER` 默认值更新为 `1.4.8`。

## [V1.4.7] — 2026-12-25

版本号 `1.4.6 → 1.4.7`。本版两处改动：任务栏与「键盘布局」浮窗里的 Zime 图标由蓝底白 Z 换成与设置 → 关于品牌块一致的红底白 Z（朱砂 `#C2462C`）；修复闲置几分钟后输入法自动从中文切到英文的问题（按 Shift 能切回）。验证：`cargo test --workspace --release` 100 项全过（`zime-server` 67，含新增 6 个 Shift 单击判定单测；`zime-voice` 20；其余 13）；`tools/regress.py` 全量 324/324 PASS（20 张界面基线差异 ≤0.22%）；`E:\test\tmp\zime_shift_verify.py` 实测 5/5；本机 1.4.7 服务 `HELLO → OK 5 zime-server-1.4.7`。安装包 `dist\Zime-1.4.7-setup.exe`（65541439 字节，SHA-256 `ff38dc8c90ed5824726fddcb926ab14e6a6ed7fc9de2bbd28a0198d966c89c09`），在线更新清单 `manifest.txt`。

### 图标：任务栏 / 键盘布局改为红底白 Z

1. **`tools/make_icon.py`**：底色由蓝色纵向渐变改为纯朱砂红 `#C2462C`（等于设置界面浅色主题的 `ACCENT`，与「关于」页品牌块同色）；圆角（0.235）、白 Z 多边形与 6× 超采样不变。
2. **资源同步**：重新生成 `crates/zime-settings/assets/zime.ico`（16/20/24/32/40/48/64/128/256 九个尺寸）与 `zime-64.rgba`（设置窗口 / 任务栏按钮图标），并同步 `crates/zime-setup/assets/zime.ico`；两份 ico 哈希一致。
3. **生效路径**：任务栏与 `Win+Space`「键盘布局」浮窗显示的是 `zime-settings.exe` 的嵌入图标（注册表 `IconFile = C:\Program Files\Zime\zime-settings.exe`、`IconIndex = 0`），替换安装目录 exe 后重启 explorer 刷新图标缓存即生效。

### 修复：闲置后自动切英文（Shift 单击判定）

4. **根因**（`crates/zime-server/src/hotkey.rs`）：Shift 单击判定原先对「孤立松开」——锁屏、安全桌面或睡眠恢复时只补发松开、没有配对的按下——也会进入结算，满足条件即调用 `shift_toggle_ascii()` 把 `ascii_mode` 置真；空闲几分钟后恰好出现这类事件，表现就是自动切英文。
5. **修法**：抽出可单测的 `ShiftTap` 状态机——松开必须与本侧按下配对（`old & bit != 0`）、期间不得按其它键（`other_key_down`）、以 `KBDLLHOOKSTRUCT.time` 计按住时长 ≤ 600ms 才判定单击；孤立松开只清状态、返回否。`main.rs` 的 SHIFT 日志追加 `flags=0x{:X}`，便于日后排查。新增 6 个单测：单击触发、长按/带修饰不触发、中途按其它键中断、孤立松开忽略、双 Shift、记录注入标志。
6. **实测**：正常单击 Shift 切英文（`ascii=1`，日志 `SHIFT tap ascii=1 flags=0x90`）、再单击切回中文；注入左/右 Shift 孤立松开不切换、无 `SHIFT tap` 日志；长按 0.8 秒与 `Shift+F24` 不触发。
7. **注意**：安装包文件名与版本号同步更新为 `Zime-1.4.7-setup.exe`，在线更新清单 `manifest.txt` 指向本版。

## [V1.4.6] — 2026-12-25

版本号 `1.4.5 → 1.4.6`。本版修四处问题：状态栏改为「光标在输入处即显示」与「切到别的输入法立即收起」；候选栏右键菜单改由探针在宿主 UI 线程弹出，修掉右键后第一候选变红圈、以及右键后左键点候选输出拼音串两个问题。验证：`cargo test --workspace --release` 94 项全过（`zime-server` 61、`zime-voice` 20、其余 13）；`tools/regress.py` 全量 324/324 PASS（含 `barhide` 15 项与 20 张界面基线对比，差异 ≤0.18%）；真实环境实测 17/17（见下）；`tools/daily_use_test.py` 85/88 + 引擎快检 13/13（3 个失败场景为既有本机词频数据：`biden→壁灯`、`shangpin→上屏`、`laoshi→老是`，与本批改动无关；日志无异常关键字）；`zime-sim --e2e` 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字（100%）。本机 1.4.6 服务 `HELLO → OK 5 zime-server-1.4.6`。安装包 `dist\Zime-1.4.6-setup.exe`（65549660 字节，SHA-256 `63c2fee217dfa0d701d230ca6078a30b3feecbd9ef7f5cda4907355c3e7f4994`），在线更新清单 `manifest.txt`。

### 状态栏：点击输入处即显示、切走输入法立即收起

1. **点击输入框即显示**（`crates/zime-tsf-probe/src/lib.rs`、`crates/zime-server/src/main.rs`）：探针在 `ITfThreadMgrEventSink::OnSetFocus` 新增上报 `IMEACTIVE 1 <pid> <tid> doc`（此前仅 `Activate` → `act`、`ITfKeyEventSink::OnSetFocus` → `foc`，只点击输入框、不按键也不切输入法时没有上报）；服务端收到 `IMEACTIVE 1` 且本输入法处于激活态时调 `bar::note_input()`，`bar::set_ime_active(false→true)` 同样触发 `note_input()`，光标进入输入处即出现状态栏。
2. **切到别的输入法立即收起**（`crates/zime-server/src/bar.rs`、`main.rs`）：`bar::set_ime_active` 由单向改为双向驱动显隐——`true→false` 调新增的 `bar::hide_now()`（`KillTimer` + `tip_hide` + `SW_HIDE`，不置 `USER_HIDDEN`），`false→true` 时 `note_input()`；`ime_watcher` 每 100ms 核对前台窗口进程，前台离开 Zime 即收起状态栏。

### 候选栏：右键菜单不再抢焦点（修复首项红圈、右键后点候选输出拼音）

3. **根因**：右键菜单原先在服务端线程对候选窗 `SetForegroundWindow` 后 `TrackPopupMenu`：候选窗拿到焦点便在 `paint()` 画焦点环并按不透明底色整块重绘，把第一候选文字盖成红框；同时宿主 TSF 失活、`host.spelling` 被清空，之后左键点候选时 `empty` 判定不 `commit_candidate`，于是直接把拼音串上屏；且非前台线程弹出的菜单 Esc / 点外部关不掉。
4. **修法**（`crates/zime-server/src/main.rs`、`crates/zime-server/src/window.rs`、`crates/zime-tsf-probe/src/lib.rs`）：
   - 服务端 `cand_menu(i)` 不再自己弹菜单，改为向探针 sink 发 `WM_ZIME_MENU`（wParam=候选下标，lParam 位标志 bit0 已置顶 / bit1 已在自定义词库）；删除已无引用的 `window::cand_hwnd`。
   - 探针 `dispatch_cand_menu`：TSF 线程即前台窗口 UI 线程时直接弹；否则用 `SetWindowsHookExW(WH_GETMESSAGE)` 挂一次性钩子并以 `PostThreadMessageW(WM_NULL)` 唤醒 UI 线程，在钩子回调里卸钩、建 message-only 窗口 `ZimeProbeMenuUi`，由其窗口过程调用 `TrackPopupMenu(TPM_RETURNCMD | TPM_RIGHTBUTTON)`（owner=前台窗口），Esc / 点外部正常关闭。
   - 菜单选中后探针经管道发 `CMENU <idx> <op>` 回服务端；服务端新增 `CMENU` 命令：op=1 置顶/取消置顶，op=2/3 加入/删除自定义词库，执行后 `menu_refresh()` 并回 `OK cmenu <0|1>`。全程不切前台窗口、不让候选窗取焦点：候选窗保持原貌，左键点候选正常上屏该候选。

### 测试与回归

5. **`tools/regress.py`**：`barhide` 段为三项新语义断言（无关键 `IMEACTIVE` 不闪现、`doc` 上报即显示、`off` 立即隐藏），15/15 通过；`dict` 段前先发 `DICTSYNC` 把此前学习积压写入自造词库，消除词库条数误报。
6. **真实环境实测 17/17**（记事本 + SendInput + 服务/探针日志 + 截图像素对比）：点击输入处零按键状态栏出现且探针 `ev=doc`；按 `Win+Space` 切走立即隐藏（`ev=off`）、切回再显示；输入 `hao` 右键菜单弹出、Esc 关闭、候选窗仍在且首候选区像素变化 0.00%；右键→Esc→左键点首候选上屏「号」；右键→直接左键点首候选上屏「号」（一次点击即上屏）。菜单项「置顶该词」实测：探针 `op=1` → 服务端 `CMENU idx=4 op=1 done=1`、`PIN "👌" spelling="hao" -> 1`；自定义词库加入/删除同链路生效（测试后词库文件已还原）。

## [V1.4.5] — 2026-12-24

版本号 `1.4.4 → 1.4.5`。本版修复单行候选窗受 452px 宽度上限限制、词稍长就折到第二行的问题：单行形态拆为「单行 · 紧凑」（候选栏宽度随候选词变宽，不折行）与「单行 · 折行」（保留原 452px 上限，放不下折到下一行），设置 → 外观 → 候选窗形态可选。验证：`cargo test --workspace --release` 94 项全过（`zime-server` 61、`zime-voice` 20、其余 13；新增布局测试 `single_compact_widens_without_wrap_and_single_wrap_wraps`）；`tools/regress.py` 全量 321/321 PASS（新增 `single_wrap` 的 `SET`/`CONF` 2 项，319 → 321；20 张界面基线对比通过）；`tools/daily_use_test.py` 85/88 + 引擎快检 13/13（3 个失败场景为既有本机词频数据：`biden→壁灯`、`shangpin→上屏` 与 `da→打`、`laoshi→老是`，与本批改动无关；日志无异常关键字）；`zime-sim --e2e` 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字（346 个不同单字，平均 6.3 页/字、最深第 20 页）；实测候选窗（96 DPI）：`single` 9 候选 `weiyi` 586×44（超过旧上限 452、不折行）、`single` 3 候选 288×44（最小宽 288 下限）、`single_wrap` 9 候选 406×76（折两行、宽 ≤ 452）、`double` 406×104；本机 1.4.5 服务 `HELLO → OK 5 zime-server-1.4.5`。安装包 `dist\Zime-1.4.5-setup.exe`（65544758 字节，SHA-256 `88372b47ef37a4faae8daa1719e6df4514eea81c02b02ad072934906f65ad3ac`），在线更新清单 `manifest.txt`。

### 单行候选窗：单行紧凑不折行 / 单行折行

1. **新配置值 `single_wrap`（`crates/zime-server/src/theme.rs`）**：`CAND_STYLES` 扩为 `double / single / single_wrap / panel`；`single` 为单行紧凑（不折行、宽度随候选内容变宽），`single_wrap` 为单行折行（沿用原 MAX_W=452 上限，一行放不下折到下一行）。`parse_cand_style` / `set_cand_style` / `cand_style` 与 `CONF` / `SET` / 配置文件往返；旧配置 `cand_style=single` 自动按单行紧凑生效。
2. **候选窗布局（`crates/zime-server/src/window.rs`）**：`Kind` 新增 `SingleWrap`；单行紧凑形态以屏幕工作区可用宽作为折行判定上限，窗口宽度随候选内容变宽（上限为屏幕宽，最小宽 288 不变），不再受 452px 限制；单行折行形态仍按 `MAX_W` 与 `min(工作区宽)` 取小者限制宽度并折行；空态候选提示、更多按钮、分隔线与命中逻辑同步支持两种单行形态。新增单元测试 `single_compact_widens_without_wrap_and_single_wrap_wraps`。
3. **设置 → 外观（`crates/zime-settings/src/main.rs`）**：候选窗形态下拉新增「单行 · 折行」，「单行 · 紧凑」改为不折行；形态说明随选项更新；预览 `pv_single` 按紧凑（随内容变宽）/ 折行（PV_MAX_W 上限、多行行高）分别渲染；`cand_style()` 解析放行 `single_wrap`；`describe_err` 提示补齐可选值。
4. **回归与实测**：`tools/regress.py` 新增 `SET cand_style single_wrap` → `OK cand_style single_wrap`、`CONF cand_style=single_wrap` 2 项；`zime-sim` 点击定位对 `single_wrap` 按单行行心 22px 处理。

## [V1.4.4] — 2026-12-24

版本号 `1.4.3 → 1.4.4`。本版重做状态栏显隐：输入时必显、停止输入满等待时长自动隐藏、下一次输入立即重现，并把「自动隐藏」开关（胶囊滑块）与等待时长（秒）加入「设置 → 常用」。验证：`cargo test --workspace --release` 93 项全过（`zime-server` 60、`zime-voice` 20、其余 13）；`tools/regress.py` 全量 319/319 PASS（新增 `barhide` 段 12 项，286 → 319；20 张界面基线重录后对比通过，常用页两张为默认开启态、其余 18 张像素不变）；`tools/daily_use_test.py` 85/88 + 引擎快检 13/13（新增状态栏可见 / 自动隐藏 2 项均通过，3 个失败场景为既有本机词频数据：`biden→壁灯`、`shangpin→上屏` 与 `da→打`、`laoshi→老是`，与本批改动无关；日志无异常关键字）；`zime-sim --e2e` 13/13；`tools/rare_words_test.py` 120/120 词、378/378 字（340 个不同单字，平均 4.9 页/字、最深第 15 页）；本机 1.4.4 服务 `HELLO → OK 5 zime-server-1.4.4`。安装包 `dist\Zime-1.4.4-setup.exe`（65543785 字节，SHA-256 `ce179371aa8be54ab33929474cda71f50b1b462588f9740b0ae59a7cf7393682`），在线更新清单 `manifest.txt`。

### 状态栏：输入即显、停手自动隐藏

1. **新显隐模型（`crates/zime-server/src/bar.rs`）**：状态栏显隐只由「输入活动」驱动。输入活动（候选更新 `CAND`、翻页 `FLIP`、选中 `SEL`、上屏 `COMMIT`、标点上屏 `PUNCT`、在状态栏上按下鼠标、语音会话开始 / 结束）调用 `bar::note_input()`（任意线程投递 `WM_APP_INPUT` 到状态栏窗口线程）：刷新最后输入时刻、立即显示状态栏（手动隐藏除外），并按「等待时长」重挂一次性自动隐藏定时器。
2. **停止输入自动隐藏**：定时器到点（`on_hide_timer`）按最后输入时刻复核，确实已满等待时长才收起状态栏；期间有新输入则重新计时。鼠标正悬停 / 按下 / 拖动状态栏时先不收起（0.8 秒后再看），移出后按剩余时长安排；语音会话进行中保持显示，会话结束后从零计时；状态栏初始不显示（`show_initial`）。
3. **不再随输入法激活态闪显闪隐**：`set_ime_active` 只记录激活态并返回当前可见性；`IMEACTIVE` 上报与 `ime_watcher` 每 100ms 轮询只刷新激活态记录，不再切换状态栏显隐；`HIDE`（收候选窗 / 清组合痕迹）不再收起状态栏。切换窗口、切换输入法不再让状态栏闪现或闪退。手动热键（默认 `Ctrl+Alt+B`）收起（`USER_HIDDEN`）后，输入活动不会重新弹出，直到再按一次热键呼出（呼出后重新计时）。
4. **新配置项**：`bar_auto_hide`（`0`/`1`，默认 `1` 开启）、`bar_hide_secs`（秒，`1`–`3600`，默认 `60`，越界钳制 / 拒绝）。`CONF` 输出、`SET` 校验（非法值回 `ERR bar_auto_hide` / `ERR bar_hide_secs` 且不改配置）、`load_config` / `save_config`、`apply_style` 启动即生效；修改设置后立即按新值重算计时（`WM_APP_AUTOHIDE`）。
5. **设置 → 常用新增「状态栏」卡片（`crates/zime-settings/src/main.rs`）**：放在常用页首个卡片。自动隐藏开关为胶囊滑块（iced `toggler` + 自绘 `toggler_style`：开启朱砂轨道 + 纸白圆钮，关闭暖灰轨道 + 纸白圆钮，悬停微亮 / 加深，禁用置灰，圆角按高度自算）；「隐藏等待时长」输入框只收数字（最多 4 位），应用时校验 1–3600、非法只报错不提交，保存成功后文本规范化；`Draft` / `Message::BarAutoHide` / `Message::BarHideSecs` / `--check` / `label_of` / `describe_err` 全链路同步。
6. **回归与实测**：`tools/regress.py` 新增 `barhide` 段（12 项：输入即显、停手隐藏、再输入重现、持续输入续期、修改等待时长即时生效、关闭自动隐藏后 `HIDE` 不收起且一直显示、关→开切换生效、`IMEACTIVE 1/0` 不闪现不立即隐藏、切换开关后到点收起），`proto` / `set` / `check` / `ui` 段补新字段、非法值与基线设置（286 → 319 项）；`tools/daily_use_test.py` 新增「状态栏在有输入时可见」与「状态栏自动隐藏：停止输入 1 秒后收起、再输入重现（再还原）」两项。

## [V1.4.3] — 2026-12-24

版本号 `1.4.2 → 1.4.3`。本版为皮肤 / 界面 / 显示优化 21 项（设置界面素笺化与跟随系统、候选窗四态与无障碍 / Per-Monitor V2 DPI、语音胶囊主题化与状态栏悬停提示），并包含自 v1.4.2 起累积的候选不丢字、多音节逐字补充、检查更新多源回退、繁体不写自造词库与生僻词逐字测试脚本。验证：`cargo test --workspace --release` 93 项全过（`zime-server` 60、`zime-voice` 20、其余 13）；`tools/regress.py` 全量 286/286 PASS（20 张界面基线重录后对比通过）；`tools/daily_use_test.py` 84/87 + 引擎快检 13/13（3 个失败场景均为既有本机词频数据：`biden→壁灯`、`shangpin→上屏` 与 `da→打`、`laoshi→老是`，与本批改动无关；日志无异常关键字）；`zime-sim --e2e` 13/13；本机 1.4.3 服务 `HELLO → OK 5 zime-server-1.4.3`。安装包 `dist\Zime-1.4.3-setup.exe`（65531198 字节，SHA-256 `3a491fef21b67afd66b1c541b76f582220bb2f43736b076cab0aae24b5fa0178`），在线更新清单 `manifest.txt`。

### 界面、皮肤与显示优化（21 项，用户确认「全部采纳」）

**一、设置界面（`crates/zime-settings/src/main.rs`，11 项）**

1. **深色标题栏**：`apply_titlebar_dark` 按当前界面深浅设置 DWM 标题栏属性（Win11 属性 20，旧 Win10 回退 19）；窗口创建后轮询补设，主题切换立即同步。
2. **控件素笺化**：`primary_button`（朱砂底主按钮，压在强调色上的文字浅色取纸白、深色取深墨）、`checkbox_style`（选中朱砂底勾选框）、`scrollable_style`（细圆角滚动条）、`menu_style` / `option_style` / `pick_style`（下拉菜单同底同描边、选中项朱砂底）。
3. **「跟随系统」实时刷新**：`App` 每秒轮询系统深浅偏好，「跟随系统」时界面与标题栏随系统切换即时换肤，无需重启。
4. **浅色层次与字色统一**：`TXT` / `MUTED` 文字层级常量、`label_of` 字段名统一、`ghost_button` / `input_field` 式样统一；朱砂上的文字按深浅换算保证对比度。
5. **窗口高度自适应**：`initial_window_size` 默认 700×760；1366×768 这类矮屏按「工作区高 − 100」收窄，底部「确定」不出屏。
6. **颜色自定义**：颜色项改「色块 + 预设下拉 + 自定义…」，`color_edit_row` 支持输入 `#RRGGBB`（`default_hex` 预填、格式提示「格式应为 #RRGGBB（如 #1F2328）」、使用此颜色 / 恢复自动 / 关闭）。
7. **选中候选浅底开关**：外观页新增「选中候选浅底」勾选框（`Draft.sel_fill`，CONF / SET / `--check` 同步），预览显示浅朱砂底（浅 4% / 深 8%）。
8. **「恢复默认」二次确认**：首次点击变为「确认恢复默认」，再点一次才重置，旁提示「再点一次『确认恢复默认』才会重置全部设置」。
9. **更新页状态补齐**：`UpdState` 记录上次检查时间（`now_local_hm`，`YYYY-MM-DD HH:MM`），显示当前版本 / 最新版本与「已是最新 / V{}（可更新）」。
10. **关于页与错误提示**：品牌卡（图标、`Zime 输入法`、`{} · 全拼 / 双拼 · 纯 Rust 实现`）；`describe_err` 把协议错误转成人话（如「{}：取值无效（可选 0 / 1）」「格式应为 #RRGGBB（如 #1F2328）」）。
11. **各页信息补齐与预览同步**：输入法页类型标签（文本服务 / 键盘布局）、词库页「展开全部（N 条）」「用过 N 次」与目录信息卡、语音页目录 / 快照与更新源、欢迎卡补充说明；`pv_*` 预览场景与真实候选窗同步（字号、列数、浅底、空态）。

**二、候选窗与显示（`crates/zime-server/src/window.rs`、`theme.rs`、`main.rs`，8 项）**

12. **选中候选浅朱砂底（`sel_fill`）**：`theme::sel_bg()` 按浅色 4% / 深色 8% 混出浅底；`sel_fill` 配置默认开（`Config.sel_fill`、`SET sel_fill`、`CONF`、`--check` 均支持）；高对比模式不铺；置顶钉子与 emoji 底色跟随 `under`。
13. **组字串音节分隔与超宽渐隐**：`spelling_display` 用 `split_syllables` 切音节后以撇号连接（`huxiaowei → hu'xiao'wei`）；超宽时 `py_fade` 截断并在右端 24px 渐隐（`shapes::fade`），双行 / 单行 / 面板三形态统一，不再压页码与翻页器；长拼音把窗口加宽到 `MAX_W` 为止。
14. **末页提示**：`page_text` 末页显示 `-N- 末页`；`hit_test` / 绘制在 `is_last` 时不认「更多」按钮（灰化禁用、无悬停 / 按下底）。
15. **展开面板多列随字号**：`panel_cols_w` 按当前字号算一格至少容「两位序号 + 两字词 + 内边距」的宽度，先加宽（≤ `MAX_W`）再降到 4 / 3 列，29px 大字号两字词不再被截成省略号；候选与空态同。
16. **翻页淡入 / 隐藏淡出**：翻页（`update_items` 页号变化）置 `fade_in`，`refresh_window` 消费并 `start_fade_in`（80ms、起始透明度 92）；隐藏走 `start_hide_fade`（80ms 淡出后 `SW_HIDE`）；出现动画接管前先收掉未完成的内容淡入 / 隐藏淡出（`TIMER_FADE`、`tick_fade`）。
17. **减少动画**：`theme::reduced_motion()`（`SPI_GETCLIENTAREAANIMATION`）为真时不做出现动画、翻页淡入淡出、隐藏淡出，光标不闪常亮；`WM_SETTINGCHANGE` 时 `refresh_system()` 重读并刷新生效（候选窗与状态栏同）。
18. **高对比主题**：`theme::high_contrast()`（`SPI_GETHIGHCONTRAST`）为真时 `hc_tokens()` 取 `GetSysColor`（`COLOR_WINDOW` / `COLOR_WINDOWTEXT` / `COLOR_HIGHLIGHT`），辅助文字不再灰化混色，不铺选中底，胶囊气泡不透明；同样在 `WM_SETTINGCHANGE` 重读。
19. **Per-Monitor V2 高 DPI**：`main()` 在任何窗口创建前 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`（失败回退 `SetProcessDPIAware`）；候选窗按光标落点屏幕 DPI（`GetDpiForMonitor` / `screen_scale` / `sync_dpi_at`）量布局，`WM_DPICHANGED` 重建；`MAX_W` 按落点屏可用工作区钳制；`layout_stale` 把缩放纳入失效条件。

**三、语音胶囊与状态栏（`crates/zime-server/src/capsule.rs`、`bar.rs`、`assets/zime-server.manifest` + `.rc` + `build.rs`，2 项）**

20. **语音胶囊主题化**：`capsule::palette()` 全部从 `theme::cur()` 派生——浅色主题墨色胶囊（悬停向纸白提亮 14%）、深色主题墨夜表面胶囊；波形从写死的青→蓝紫改为强调色（朱砂）提亮→原色渐变；悬停气泡由深灰底白字改为表面色 + 外描边 + 墨字；高对比下胶囊 / 气泡 100% 不透明。
21. **状态栏按钮悬停提示 + Common Controls v6 清单**：`bar::set_tips` 由 `main::hotkey_tips` 写入 7 个按钮文案「动作名 · 当前生效热键」（热键关闭 / 被占用时只显示动作名，`hotkey_disp` 首字母大写）；`tip_sync` 首次悬停延迟 380ms（`TIP_DELAY_MS`，定时器到点且鼠标仍在该按钮才弹），已显示时相邻按钮立即切换，移出 / 点击 / 隐藏收起；系统 tooltip（`tooltips_class32` track 模式）显示在状态栏下方、鼠标右侧。修复根因：`zime-server.exe` 无内嵌清单时加载 comctl32 v5，`TTM_ADDTOOLW` 恒返回 0 → 新增 `assets/zime-server.manifest`（Common-Controls 6.0.0.0 + `supportedOS` + PerMonitorV2 感知）、`assets/zime-server.rc`（`1 24`）与 `build.rs`（`rc.exe` 编译后 `cargo:rustc-link-arg` 链接），实测 `ADDTOOL=1 cnt=1`；附带弹出菜单随 v6 变圆角主题样式（截图确认正常）。

**测试与验证（本批）**

- `theme.rs` 新增单测 `sel_fill_toggles_and_derives_underlay`（开关生效、代次 bump、高对比返回 None、浅底值等于 4% / 8% 混色）；`capsule.rs` 单测同步新配色（浅 / 深主题胶囊底均暗、波形两端取 `palette()` 渐变、气泡取 `tip_text` / `tip_bg`，高对比下跳过亮度断言）。`cargo test --workspace --release` 93 项全过（`zime-server` 60、`zime-voice` 20、其余 13）。
- `tools/regress.py`：`CHECK_FIELDS` 增 `sel_fill`，`sec_set` 增 4 条 `sel_fill` 断言，`sec_ui` 录制前 `SET sel_fill 1`，`restore` 增 `sel_fill` 回填；全量 **286/286 PASS**；20 张界面基线重录并对比通过（`cand_*` 449×104、`bar_*` 249×36、`settings_*` 716×799；平均差 ≤0.08、明显差异像素 ≤0.08%）。
- 修复 `zime-sim --e2e` 与 `tools/daily_use_test.py` 的候选点击坐标：原写死 `y=顶+22` 只适用单行紧凑，双行时落到拼音行点不中；一度按窗口高度区分单行（22）/ 双行（47），但 `cand_style=single` 在 25px 字号下 9 项也折成两行（高度 ≥ 56 阈值）被误判成双行、点到第二行第一项（第 7 个候选「你」）→ 改为读 `config.ini` 的 `cand_style=` 按形态取第一行中心：单行 22（`S_PAD_T` 6 + `S_ROW_H/2` 16）、双行 47（`D_PAD_T` 8 + `D_TOP_H` 20 + `D_GAP` 2 + `(D_ROW_H−ITEM_H)/2` 1 + `ITEM_H/2` 16）、面板 24（`P_PAD_T` 8 + `ITEM_H/2` 16），并乘窗口 DPI 缩放（`GetDpiForWindow`）。`zime-sim --e2e` **13/13**（单行 25px 折行态实测）；`tools/daily_use_test.py` **84/87** + 引擎快检 13/13（3 个失败均为既有本机词频：`biden→壁灯`、`shangpin→上屏`+`da→打`、`laoshi→老是`；日志无异常关键字）。
- 实机：tooltip `TIP init addtool_ret=1 cnt=1`，4 个按钮悬停分别出现 66×22 / 170×22 / 104×22 / 37×22 提示窗（含「简体/繁体切换 · Ctrl+Shift+F」「语音输入 · Alt+V」），移开消失、相邻按钮 80ms 切换；状态栏拖动正常、右键菜单正常弹出并可用 `WM_CLOSE` 关闭。
- 文档：`README.md` 更新素笺配色（选中浅底）、候选项四态与无障碍、三种形态（音节撇号、末页、多列随字号、Per-Monitor V2）、外观可定制、状态栏悬停提示、设置界面说明、显示与缩放限制、技术表与测试数字；`docs/screenshots/*.png` 20 张全部由新基线重转；`CHANGELOG.md` 本段。

### 修复

- **多音节拼音串逐字选不到常用字（`huxiaowei` 找不到「胡」）**（`crates/zime-server/src/main.rs`）：
  - 新增多音节补充模式（`LONG_MIN_SYLLABLES = 2`、`LONG_CHARS_PER_SYL = 15`；`LongState` / `LongPiece` / `long_pieces` / `long_extra_page` / `long_flip` / `long_active` / `long_in_extra` / `PSlot::Long`）：纯小写字母且可切成不少于 2 个音节时，按音节顺序为每个音节补充词频最高的 15 个常用单字，每 `page_size` 个字一页（与设置「每页候选数」一致）。
  - 翻页顺序：首页（原有整句 / 词候选）→ 溢出页（若有）→ 补充字页（显示页号 `1..N`）→ librime 引擎第 2 页起（显示页号 `N+1..`），反向对称；补充页期间 librime 停在首页，`long_in_extra` 防止 `overflow_flip` 把补充页当首页处理，从补充首页翻回溢出页时复位 `extra_page`；首页 / 溢出页的尾页标志计入 `long_active`，不提前显示为最后一页。
  - 上屏：`PSlot::Long(pi)` 提交「已确定音节前缀整句＋该字」并回 `REM` 剩余音节。实测 `huxiaowei`：p2 含「胡」→ 上屏「胡」`REM=xiaowei` → p1 含「小」→ 上屏「小」`REM=wei` → p2 含「伟」→ 上屏「伟」；`SET page 7` 下 p2 / p4 / p8 分别含「胡 / 小 / 伟」，每页 7 项不丢。

- **候选窗一行放不下时尾部候选被隐藏（每页 7 个时第 8、9 个找不回；每页 9 个时首页只显示 6 个）**（`crates/zime-server/src/window.rs`、`crates/zime-server/src/main.rs`）：
  - `window.rs`：候选窗由固定单行宽度改为放不下自动换行（`rows` 行），不再截断隐藏尾部候选。
  - `main.rs`：`page_items` 首页注入词（置顶 / 自定义 / 自造词）超 `page_size` 的尾部顺延到溢出页最前，修复 `zhongguo` 首页一次返回 10 项（每页 9）或 8 项（每页 7）；首页字词先占满 `page_size`，剩余空位才补引擎自带符号 / 表情；非首页 `arrange_slots` 改为「汉字词在前、非汉字（emoji / 符号 / 英文）在后」稳定分区，并按 `SHOWN_SYMS` 剔除首页已出现过的符号——表情与字共存、不互相替换，跨页不丢不重。
  - 测试同步：`zime-sim` e2e 与 `tools/daily_use_test.py` 点击第 1 候选的坐标改为首行中心（`x = 左 + 28`、`y = 顶 + 22`），适配两行候选窗（整窗纵向中心会点到第二行）；`tools/baseline/*.bmp` 6 张重录（`cand_light` / `cand_dark` 452×70 → 449×104 两行，`settings_*` 随词条数据更新）。

- **繁体模式上屏的词污染 Zime 自造词库**（`crates/zime-server/src/main.rs`，`learn_gate_commit`）：
  - 现象：繁体模式选「中國」后，简体模式 `zhongguo` 首位也变成「中國」。根因：繁体候选来自 librime 繁简转换，却写入 `%LOCALAPPDATA%\Zime\learned_words.tsv`，简体模式又被 `inject_words` 注入首位。
  - 修复：`status_now().trad` 为真时只让 librime 自己记录，不写入 Zime 自造词库。本机测试遗留的 `zhongguo 中國` 条目已删除（备份 `E:\test\scratch\learned_words.20261224.bak.tsv`），`zhongguo` 首选恢复「中国」。

- **检查更新只连单个 github.com 地址，连不上就永远查不到新版**（`crates/zime-voice/src/cloud.rs`、`crates/zime-server/src/main.rs`）：
  - 新增 `http_get_text_first`（`cloud.rs`）：并发请求一组候选 URL（每源 `try_ms` 超时、总等待上限 `total_ms`），取最先返回且 `accept` 通过的内容；单源被墙、限流、超时或返回错误页面均跳过；全部失败时按 `源0：…；源1：…` 汇总原因返回（超过 4 个源追加「等 N 个源」）。
  - `update_check_line` 清单地址改用 `vpack_sources(update_manifest_url())`（与安装包下载同一套候选源：直链 + 8 个加速镜像 + kkgithub 域名镜像共 10 源；自定义 `update_url=` 不套镜像），调用参数 `try_ms = 4_000`、`total_ms = 9_000`。此前实测直链不可达时经 `gh-proxy.com` 镜像 1.54 秒取到清单。`README.md`「在线更新」「版本发现」与 mermaid 流程图 3 处同步。

### 测试

- `crates/zime-server/src/main.rs` 新增 3 条不依赖词典的纯逻辑单测：`long_pieces_rejects_non_lowercase_or_empty`、`long_extra_pages_split_and_number`（18 字 / 每页 7 个 → 7 / 7 / 4 三页、显示页号 1..3、引擎只有一页时仅补充末页为尾页、整除不多空页、`page_size = 0` 不除零）、`arrange_slots_keeps_symbols_after_words_on_later_pages`（非首页汉字词在前、emoji / 英文在后，`PSlot::Engine` 仍指向引擎原始下标）。
- `crates/zime-voice/src/cloud.rs` 新增 2 条：`http_get_text_first_reports_each_failed_source`（空候选列表 / 全失败按源汇总）、`http_get_text_first_skips_rejected_source_and_picks_valid`（本地回环 HTTP 服务：坏源被 `accept` 拒绝后改取合法源并返回其下标），不访问外网。
- 新增随机生僻词逐字输入测试脚本 `tools/rare_words_test.py`（纯标准库）：
  - 从 `8105.dict.yaml` 取字频最低 N 字（`--pool`，默认 2000）为生僻字池，按 2/3/4/5/6 字 = 38% / 30% / 17% / 8% / 7% 比例随机组词（词内不重复用字，`--seed` 可复现、`--count` 默认 120，`--words-file` 可载入已有词表），词表落 `E:\test\workbuddy\rare_words_<seed>.txt`（`词 / 拼式 / 逐字拼音`）。
  - 测评方法：先用整词拼式查首页有无整词候选；再逐字按该字主读音 `CAND <py>` 在单字候选中找，未命中则 `FLIP 1` 翻页（上限 `--max-pages`，默认 60），找到即 `COMMIT <py> <idx>` 并断言回包 `TEXT` 等于该字；主读音翻完仍无则改试字典里该字的其它读音。整词无候选时验证的就是「没有词也能逐字敲上去」。
  - 无副作用：单字提交会追加 `%LOCALAPPDATA%\Zime\userfreq.tsv`，脚本跑前备份到 `E:\test\workbuddy\userfreq_before_rare_<时间>.tsv`，`finally` 中原样恢复（原先不存在则删除），再重启 `zime-server`（`--autostart`）清空内存词频。
  - 实测（2026-12-24，部署的 1.4.2 服务、每页 9）：6 轮合计 3767 词 / 11865 字次（2 字 1453、3 字 1119、4 字 634、5 字 300、6 字 261）全过、0 失败——12 词 seed 42（41 字）、120 词 seed 500734（378 字）、600 词 seed 20261224（1896 字）、1500 词 seed 20261225（池 2000，4740 字，覆盖 1814 字 = 90.7%）、1500 词 seed 20261226（池 4000，4740 字，覆盖 2789 字 = 69.7%）、35 词定点补测（把 2000 字池三轮未抽中的剩余 70 字两两配成 2 字词，70 字全过，词表 `E:\test\workbuddy\rare_words_uncovered_2000.txt`）；合计 2000 字池 2000/2000 字、两池并集 3383 个不同单字全部经逐字提交正确上屏；平均 4.3~5.1 页/字，最深第 16 页（「枍」），整词首页命中 0（全部靠逐字）；每轮 `userfreq.tsv` 均恢复为 186573 字节，服务重启 0.2~0.5 s 就绪。

## [V1.4.2] — 2026-12-24

版本号 `1.4.1 → 1.4.2`。本版修复两项用户反馈：成对符号（括号 / 引号 / 书名号等）中间输入内容后光标不会自动移到右符号右边（选词上屏、粘贴两条路径），以及设置「输入法」页调整系统输入法顺序 / 默认输入法后系统实际切换顺序不生效。验证：`cargo test --workspace` 86 项全过（2+2+55+5+4+18）；`tools/regress.py` 全量 281 项 PASS 280、FAIL 1（唯一失败为既有数据问题：学习词库繁体「中國」致 `词库 中国` 1 项；20 张界面基线已重录并对比通过，含「关于」页 V1.4.2）；`tools/daily_use_test.py` 85/87 + 引擎快检 12/13（差异项均为既有词频 / 学习库数据：`da` 首位「打」、`zhongguo` 首位「中國」、`laoshi` 首位「老是」）；`zime-sim --e2e` 13/13；实机 / 管道验证见各条目；本机 1.4.2 服务 `HELLO → OK 5 zime-server-1.4.2`。安装包 `dist\Zime-1.4.2-setup.exe`（65482208 字节，SHA-256 `953e1f6ca567f611a3ed8361fe1b438777228f3b685b062af3781af97379d72c`），在线更新清单 `manifest.txt`。

### 修复

- **成对符号中间输入完内容后光标不自动跳到右符号右边**（`crates/zime-tsf-probe/src/lib.rs`）：
  - 选词路径：左括号上屏后光标居中并记录配对状态（`PairArm{close, ctx}`）；选词上屏（`Action::Commit`）时若光标右邻仍是配对的闭符号，则 `arm_arrow(0x27)` 把光标移到右符号右边，随后无需点鼠标或按方向键即可继续输入。
  - 粘贴路径：`Ctrl+V` / `Shift+Insert` 手势识别原先只在 `OnTestKeyDown` 里，但 Win11 记事本等宿主不调用它，只调 `OnKeyDown`。现移入 `OnKeyDown`（`wants_key` 放行前）识别并启动 `SetTimer` 粘贴监视（只读探测左侧快照 + 右邻仍为闭符号），粘贴落地即跳右；超时、失焦、进入组合或其它按键即取消。

- **设置「输入法」页调整系统输入法顺序 / 默认输入法后不生效**（`crates/zime-server/src/im.rs`）：
  - 根因：只改 `HKCU\Control Panel\International\User Profile\<语言>` 的序号并广播 `WM_SETTINGCHANGE` 时，注册表与 `Get-WinUserLanguageList` 都已更新，但系统运行中的切换顺序（`Win+空格` / 任务栏切换器）是 `TextInputFramework` 内存缓存，不会跟随刷新。
  - 修复：`IMORDER` 写完注册表后调用 `Set-WinUserLanguageList` 重设该语言的 `InputMethodTips`，`IMDEFAULT` 后调用 `Set-WinDefaultInputMethodOverride`（`powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass`，`CREATE_NO_WINDOW` 不闪黑框），与 Windows 设置页同一条路径；接口失败时返回「已写入注册表，但通知系统即时生效失败（重新登录后生效）」，不阻止注册表落盘。实测改成非旋转顺序后 `Win+空格` 切换循环即时变为新顺序。

### 测试

- `tools/daily_use_test.py`：4 条成对符号用例同步新行为（`( nihao 空格 shi 空格` → `（你好）是` 等，选词上屏后自动跳右并可直接继续输入）；单独复跑标点分类 17/17 通过。
- 其余回归：见本条目开头验证记录；`tools/regress.py --no-ui` 非界面部分 261 项中除 1 项既有词库「中國」外在回归途中出现 6 项用户词条数瞬态差异（内存计数 604 vs 磁盘 677），单独复跑词库段 46/46 通过。

## [V1.4.1] — 2026-12-22

版本号 `1.3.9 → 1.4.1`（三段版本号逢 9 进位）。本版新增 `v` 键特殊符号面板，并修复用户反馈的 4 项问题：设置界面候选栏预览与真实候选窗观感不一致（真实窗 ClearType 彩边）、从其它输入法切回 Zime 经常默认英文、输入法管理器显示名不准（`WeType` / `Microsoft Pinyin`）且不能删除、许多汉字（如「键」）打不出来。验证：`cargo test --workspace` 86 项全过（2+2+55+5+4+18）；`tools/regress.py` 全量 281 项 PASS 280、FAIL 1（唯一失败为既有数据问题：学习词库繁体「中國」致 `词库 中国` 1 项；20 张界面基线全部重录并对比通过，含输入法页「删除」按钮与「关于」页 V1.4.1）；`tools/daily_use_test.py` 85/87 + 引擎快检 12/13（差异项均为既有本机词频 / 学习库数据：`da` 首位「打」、`zhongguo` 首位「中國」、`laoshi` 首位「老是」）；`zime-sim --e2e` 13/13；全量扫描 414 个音节缺失字 0；实机 / 管道验证见各条目；本机 1.4.1 服务 `HELLO → OK 5 zime-server-1.4.1`。安装包 `dist\Zime-1.4.1-setup.exe`（65472367 字节，SHA-256 `228f2d3d0d158c9cdb345e0349121c75b1d6e8c314135ee4880dd74dcaf2386e`），在线更新清单 `manifest.txt`。

### 新增

- **v 键特殊符号面板**（`crates/zime-server/src/main.rs`、`crates/zime-server/src/symbols_v.rs`、`crates/zime-tsf-probe/src/lib.rs`）：
  - 服务端：输入 `v` 弹出 72 类特殊符号分类面板（`V_SYMBOL_CATS`：标点、数学、箭头、货币、音标、序号、几何图形等，每页项数与候选窗每页候选数一致），`FLIP ±1` 翻分类页（`v_panel_show`）；选中分类返回 `ENTER <hex code>`（16 进制分类键，如 `v11`→`76663131`）；内置 `symbols_v.rs` 共 264 个分类键、4826 个符号（`lookup(code)`）；输入分类键（`v11`、`v32`、`vfh1`…）或经面板选中后进入分页符号网格（`v_sym_show`，`PSlot::VStr` 上屏，来源 `vsym`），`Esc` / `HIDE` 退出。
  - 探针：新增 `Trans::Enter`——收到 `ENTER <code>` 时把当前拼写替换为分类键并 `Action::Update`，让面板选中的分类与直接键入该分类键等价。
  - 实测：管道 / 真机 `v` → 分类面板 → 选分类 → 选符号上屏全链路通过；`v11`→`©`、`v32`→`↓`、`vfh1`→`©`、`vyy4`→`♯`。

### 修复

- **设置界面候选栏预览比真实候选窗更平滑，真实候选窗的字有彩色毛刺**（`crates/zime-server/src/window.rs`）：
  - 根因：真实候选窗用 GDI `DrawTextW` + `CLEARTYPE_QUALITY`（ClearType 子像素渲染，细笔画边缘出现橙 / 蓝彩边），设置「外观」页预览是 iced 灰度抗锯齿，两者观感不一致。
  - 修复：`make_font` 改用 `ANTIALIASED_QUALITY`（灰度抗锯齿），与设置预览同观感；Emoji 走 Direct2D `D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE` 不变。改前 / 改后 / 设置预览三张放大截图对照：改后无彩边、平滑度与预览一致。

- **从其它输入法切回 Zime 后经常默认英文（状态栏最左显示「英」）**（`crates/zime-tsf-probe/src/lib.rs`、`crates/zime-server/src/main.rs`）：
  - 根因：`ascii_mode` 是引擎会话态、不落盘；切走再切回时 TSF 只触发 Activate / OnSetFocus，不经过重置路径，服务端 `IMEACTIVE` 分支原先只更新 `IME_THREADS` 与状态栏、不复位英文模式。
  - 修复：探针 `report_ime_active` 增加事件参数 `ev`（`act`=Activate、`foc`=OnSetFocus、`off`=Deactivate），协议变为 `IMEACTIVE <0|1> <pid> <tid> <ev>`。服务端在 `ev == "act"` 或该线程新进入激活集合（reentered）时 `set_option("ascii_mode", false)` 并刷新 `status_now()` / `bar_set`。实机（记事本）验证：Shift 切英文 → 切到其它输入法 → 切回 Zime，`STAT ascii=0`，上屏「你好」；日志 `IMEACTIVE reset ascii_mode=0 ev=act ascii=0`。

- **设置-输入法：名称显示不准（微信输入法显示 `WeType`、微软拼音显示 `Microsoft Pinyin`），且无法删除输入法**（`crates/zime-server/src/im.rs`、`crates/zime-server/src/main.rs`、`crates/zime-settings/src/main.rs`）：
  - 名称根因：TSF 语言配置的 `Description` 是安装时写死的英文名，系统语言栏实际显示的是 `Display Description` 间接字符串（如 `@C:\Windows\system32\wetype_tip.dll,-102`、`@%SystemRoot%\SYSTEM32\input.dll,-5300`）。修复：`display_name` 优先解析 `Display Description`（`SHLoadIndirectString`），为空或仍以 `@` 开头再依次回退 `Description` → CLSID 默认名 → TIP 根 `Description` → 键盘布局名 → `spec`；`query_str` 同时接受 `REG_SZ` / `REG_EXPAND_SZ`。实测 `IMLIST` 返回「美式键盘 / Zime 输入法 / 微信输入法 / 豆包输入法 / 微软拼音」。
  - 删除：`im::remove(spec)` 删除 `HKCU\Control Panel\International\User Profile\<语言>` 下的对应值，剩余项重排为 1..n；被删项若是默认输入法则清掉 `InputMethodOverride`；被删记录追加到 `%LOCALAPPDATA%\Zime\im_removed.tsv`（UTC 时间、原顺序、标识、名称）；Zime 自身与最后一项禁止删除，返回 `ERR imremove <hex 原因>`。新增管道命令 `IMREMOVE <hex spec>` → `OK imremove <剩余数量>`；`IMLIST` 每项追加 `me` 字段（`<spec>:<name>:<default>:<tip>:<me>`）。
  - 设置端：每行右上角新增「删除」按钮（Zime 自身或只剩一项时置灰），点击弹出行内二次确认「确定从系统移除「X」？移除后需重新安装或在 Windows 设置里重新添加才能恢复」+「确认删除 / 取消」；删除走草稿，「应用」时先发 `IMREMOVE` 再 `IMORDER` / `IMDEFAULT`，任一步失败即中止后续写入并提示原因；应用成功后清掉「已标记删除…」草稿提示。实测：管道删除 Zime 自身被拒、删除微软拼音 → `OK imremove 4` 且列表重排；设置界面真实点击（删除 → 确认删除 → 标记 → 应用）后 `IMLIST` 变 4 项且 Zime 排第 1；测试后注册表已用备份 `up_backup.reg` 恢复原样，测试留痕 `im_removed.tsv` 已清。

- **许多汉字打不出来（如「键」）**（`crates/zime-server/src/main.rs`）：
  - 根因：首页布局 `page_layout` 让符号 / Emoji 固定挤占首页候选位，把部分汉字词挤出首页；librime 下一页从第 10 项起，被挤掉的词与单字翻页也找不回。
  - 修复：首页改为「字词优先占满首页、符号只补剩余空位」；保留溢出页兜底（`OVERFLOW` / `VPAGE` / `overflow_flip`：正向从首页进溢出页、反向回首页，承接原本属于 librime 第 0 页却未显示的候选），`flip_page` 顺序为 v 面板 → 溢出页 → 长句补充 → librime 翻页。全量扫描 414 个音节缺失字 0（仅 `dia` / `ei` / `lia` 三个音节的首选字不在首页、翻页可找到）；`jian` 首页即见「键」（第 2 项：建、键、见、间、剑、件、渐、简）。
  - 同步测试：`tools/regress.py` 符号排位断言由「前 4 位汉字、第 5 位起是符号」改为「前 4 位汉字、汉字之后补符号」（`_sym_from` 找首个非汉字位置再断言与提交）；`tools/daily_use_test.py` 数字键 7 用例同时接受整词与单字部分提交（单字 + 剩余拼音保留）。

## [V1.3.9] — 2026-12-22

版本号 `1.3.8 → 1.3.9`。本版新增「输入法管理器」（设置「输入法」页）：列出本机系统已安装的输入法，可调整系统输入法顺序、设定系统默认输入法、为每款输入法录制全局切换快捷键并立即切换。验证：`cargo test --workspace` 86 项全过（zime-server 55 项，含新增 `im_hot_parse`）；`tools/regress.py` 全量 281 项 PASS 271、FAIL 10（4 项为既有环境 / 数据问题：`ctrl+alt+a` 被本机占用致 `hot_shot_key` 3 项、学习词库「中國」致 `词库 中国` 1 项；6 项词典条数断言因测试期间用户实时打字写入学习词库出现瞬态变化，停手后复跑 `--only dict` 46/46 PASS）；20 张界面基线全部重录（含新增「输入法」页浅 / 深两张），UI 段全部通过；`tools/daily_use_test.py` 82/87（两次运行失败项不同，差异项为实时操作干扰，另含既有词频 / 学习库项），引擎快检 12/13；`zime-sim --e2e` 13/13；设置端真实点击全链路实测：设为默认（草稿徽章变化）、立即切换（0.39 秒成功，界面转「使用中」+「已切换到「WeType」。」）、录制快捷键 + 应用（`config.ini` `im_hot=…=ctrl+alt+shift+f9`，日志 `HOTKEY im0 register ok=true`、`SET im_hot n=1`）、清除 + 应用（`im_hot=` 空、`SET im_hot n=0`）、上移 + 设为默认 + 应用（系统注册表顺序变为 `1*WeType …`、`IMORDER ok n=5`、`IMDEFAULT ok spec=…`，实测后已恢复原顺序与原默认）；本机 1.3.9 服务 `HELLO → OK 5 zime-server-1.3.9`。安装包 `dist\Zime-1.3.9-setup.exe`（65430864 字节，SHA-256 `2e4d6042650f6373252f0d0723c7b0d11ebf4bd796aef12bcc0f1b67c804c2c4`），在线更新清单 `manifest.txt`。

### 新增

- **输入法管理器（设置「输入法」页）**（新增 `crates/zime-server/src/im.rs`，`crates/zime-server/src/main.rs`、`crates/zime-server/src/hotkey.rs`、`crates/zime-settings/src/main.rs`）：
  - 服务端 `im.rs`：枚举当前用户的系统输入法与顺序（`HKCU\Control Panel\International\User Profile\<语言>` 下的 DWORD 值，值名即输入法标识 `0804:{CLSID}{GUID}` 文本服务或 `0804:00000409` 键盘布局，数据 1..n 为 `Win+空格` 顺序）；显示名取 TSF `LanguageProfile` 的 `Description`、退而取 CLSID 默认名，键盘布局取 `Keyboard Layouts\<KLID>` 显示名；`reorder` 校验提交清单与系统现有清单一致后改写顺序并广播设置变更（任务栏输入指示器会重读列表）；`set_default` 写 `InputMethodOverride`（与系统「高级键盘设置 → 默认输入法」同一处）；`active_spec` 每次新开线程调 `GetActiveProfile` 读取桌面全局激活项；`switch_to` 等修饰键松开后注入系统自己的 `Win+空格` 循环至目标输入法，每次注入后 60ms 轮询全局激活变化（单步上限 1800ms，最多 n+2 次）。
  - 新增管道命令：`IMLIST` → `OK imlist <hex active> <n>` 后跟每项 `<spec hex>:<name hex>:<default 0/1>:<tip 0/1>`；`IMORDER <hex spec>…` → `OK imorder <n>` / `ERR imorder <hex原因>`；`IMDEFAULT <hex spec>` → `OK imdefault <hex spec>` / `ERR imdefault <hex原因>`；`IMSWITCH <hex spec>` → `OK imswitch <hex spec>` / `ERR imswitch <hex原因>`；`SET im_hot <hex|->`：解码后为 `spec=key;spec=key`，逐项校验输入法与键位（非法 `ERR im_hot badspec`，重复键 `ERR im_hot dupkey`，同一输入法重复出现后者覆盖），注册成功才落盘并 `OK im_hot <n>`，被占用则回滚旧热键并 `ERR hotkey busy`；`CONF` 增加 `im_hot=` 字段。
  - 热键模块 `hotkey.rs`：`apply` 扩展为 `apply_all`（槽位 = 8 个固定动作 + 每款输入法的切换热键；槽位数量变化时先全部注销再按新表注册）；输入法切换槽位回调按 `im_spec(j)` 取目标输入法并调用 `switch_to`，日志 `HOTKEY im0 register ok=true spec=…`、`HOTKEY im switch ok spec=…`。
  - 设置端：新增「输入法」标签页（标签顺序：常用 / 外观 / 快捷键 / 输入法 / 语音 / 词库 / 更新 / 关于，共八个）；每款输入法一行——序号徽章、名称、文本服务 / 键盘布局类型、「默认」「使用中」徽章、上移 / 下移、切换快捷键（「设置快捷键 / 改键 / 取消录制」与「清除」）、「立即切换」、「设为默认」；底部「刷新列表」。顺序、默认与快捷键走草稿，点「应用」或「确定」后发送 `IMORDER` / `IMDEFAULT` / `SET im_hot`；「立即切换」经 `Task::perform` 异步发送 `IMSWITCH` 并由 `ImSwitched` 回执更新「使用中」徽章与提示「已切换到「X」。」；录制快捷键与 8 个固定热键或其它输入法重键时当场提示并放弃本次录制。
  - 同步测试：`tools/regress.py` UI 段设置页标签列表加入 `im`（基线共 20 张）、默认期望版本改为 `1.3.9`。

### 修复

- **设置窗口在前台时「立即切换」与输入法切换快捷键无法切换输入法**（`crates/zime-server/src/im.rs`）：
  - 根因：注入的 `Win+空格` 被前台的 Zime 设置窗口（iced/winit）吞掉——实测设置窗口前台直发 `IMSWITCH` 耗时 10.95 秒、连续 7 次注入激活项仍停在旧值；微信等其它窗口前台则约 0.10 秒 / 次、12 次走完整轮循环。
  - 修复：`YieldFg` 在前台窗口属 `zime-settings.exe` 时，先用 `GetShellWindow()` + `AttachThreadInput` + `SetForegroundWindow` 把焦点让给桌面（失败兜底 `ShowWindow(SW_MINIMIZE)`），注入完成由 `Drop` 调 `bring_to_front` 还给设置窗口（失败补一次单按 `Alt` 解除前台锁）；实测让位后 `IMSWITCH` 0.13~0.27 秒成功，恢复焦点后全局激活保持新值。
- **设置端同步请求管道会阻塞界面消息循环**（`crates/zime-settings/src/main.rs`）：「立即切换」由同步调用改为 `Task::perform` 异步执行并新增 `ImSwitched` 回执，请求期间显示「正在切换…」，界面保持响应。

## [V1.3.8] — 2026-12-22

版本号 `1.3.7 → 1.3.8`。本版修复两处用户反馈：截图复制后粘贴到 WorkBuddy 提示「文件 image.png 处理失败，请重试」；设置-外观「实时预览」的候选栏与实际候选窗不一致。验证：`cargo test --workspace` 81 项全过；`tools/regress.py` 全量 279 项 PASS 275、FAIL 4（4 项均为既有环境 / 数据问题，与本次改动无关：`ctrl+alt+a` 被本机占用，恢复 `hot_shot_key` 默认 / CONF 默认 / badspec 不改已有键位 3 项均保留旧键位 `ctrl+shift+9`；学习词库「中國」繁体条目致 `词库 中国` 返回 `中國` 1 项；18 张界面基线已重录，截图对比全部通过，平均差 ≤ 0.04）；`tools/daily_use_test.py` 85/87（`da` 首位「搭」、`zhongguo` 首位「中國」、`laoshi` 首位「老是」为历史词频 / 学习库数据，与 V1.3.7 同源）；引擎快检 12/13 同因；`zime-sim --e2e` 13/13；截图剪贴板三格式实测 16/16（`CF_DIB` 480040 B、`CF_DIBV5` 480124 B 含 `LCS_sRGB` / `LCS_GM_IMAGES`、注册格式 `PNG` 可解码 400×300 RGBA，WorkBuddy 宿主粘贴需用户复验）；设置-外观实时预览单行 / 双行 / 面板 / 竖向 / 深色 / 雅黑与真实候选窗逐像素对照一致（用户配置楷体_GB2312、字号 21、字重 400 下前 6 项序号与词条起点、截断位置、渐隐一致，批注线 y30–31 精确 `(194,70,44)` 与真实窗逐值相同）；本机 1.3.8 服务 `HELLO → OK 5 zime-server-1.3.8`。安装包 `dist\Zime-1.3.8-setup.exe`（65379869 字节，SHA-256 `ad3711c014bbd0ba3cd2328a8d994e784fb2bbbf065490e27981a65f4fae52fe`），在线更新清单 `manifest.txt`。

### 修复

- **截图复制后在 WorkBuddy 等宿主粘贴提示「文件 image.png 处理失败，请重试」**（`crates/zime-server/src/shot.rs`）：
  - 根因：截图写剪贴板只有 `CF_DIB` 一种格式；微信等截图工具同时提供注册格式 `PNG` 与 `CF_DIBV5`，Chromium / Electron 系宿主粘贴图片优先读 `PNG` 字节，读不到时转换 `CF_DIB` 失败即报该错。
  - 修复：`put_clipboard_formats` 在 `CF_DIB` 之外追加 `CF_DIBV5`（`BITMAPV5HEADER` 124 字节，`BI_BITFIELDS`，RGBA 掩码，`LCS_sRGB` / `LCS_GM_IMAGES`）与注册格式 `PNG`（GDI+ `GdipSaveImageToStream` 编码到内存流再拷出）；附加格式尽力而为，失败只记日志（`SHOT clipboard …`）不拖累 `CF_DIB`。

- **设置-外观「实时预览」的候选栏与实际候选窗不一致**（`crates/zime-settings/src/main.rs`、`Cargo.toml`）：
  - 根因：预览是 iced 控件拼的简化版，字号 / 序号与词条间距 / 项宽 / 截断渐隐 / 更多按钮 / 页码位置都与 `window.rs` 的 GDI 绘制不同；宽度按 em 系数估算，楷体_GB2312 每字 16px（加粗 17px）而估算按 15px，导致第 2 项起逐项左移、9 项全排下挤进更多按钮区。
  - 修复：预览改为 `canvas::Program` 画布，按 `window.rs` 同一套设计像素（圆角 12、行高 / 内边距、更多按钮 28、等宽页码 `-1-`、面板 5 列网格 + 底栏翻页器、竖向行高与尖角翻页）绘制；设置进程内用 GDI `GetTextExtentPoint32W`（与真实窗 `tw()` 同源，缓存 HFONT 与量宽结果）实测序号（500 字重）、词条（`max(常规, 选中加粗)`）、拼音、等宽页码宽度；选中批注线宽取加粗量宽 `min(ww_b, 可用宽)`；选中词条叠画三遍模拟合成粗体（楷体_GB2312 无粗体字面，iced 不合成）；画布内容按布局给的小数偏移取整对齐物理像素，2px 批注线不再被抗锯齿摊成 3 行；示例候选改为双字词为主 + 单字穿插；`iced` 开启 `advanced` feature 以取文字对齐类型。

- **候选窗选中项序号字重与批注线位置校准**（`crates/zime-server/src/window.rs`）：
  - 选中项序号改为加粗 700，批注线从行中收窄为紧贴文字下沿的 2px（`y1 = 行顶 + (行高 + 正文字号) / 2 + 1`，宽 = 加粗量宽 `uw`），与设置预览逐像素一致。

## [V1.3.7] — 2026-12-22

版本号 `1.3.6 → 1.3.7`。本版修复 V1.3.6 的两处遗留问题：设置-外观「实时预览」不跟随所选字体、对称符号补全后光标在 Chromium 系宿主中不居中。验证：`cargo test --workspace` 81 项全过；`tools/regress.py` 全量 279/279（重录 16 张受版本号 / 预览文案影响的界面基线；词库计数在测试提交后由 383 刷到 414，复跑即 279/279）；`tools/daily_use_test.py` 85/87（2 项失败均为本机历史词频数据所致，与本次改动无关：da 首位「搭」（V1.3.6 同样复现）、zhongguo 首位「中國」（历史繁体测试上屏累积进学习词库）；引擎快检 12/13 同因；select 第 3 候选用例改测 zhongguo——原 nihao 第 3 项「你哈」只匹配 niha、余下 o 按设计续组合）；`zime-sim --e2e` 13/13；Chrome 实测 `(`→`（a）`、`nihao(`→`你好（a）`、`(zhongguo`→`（zhongguo）`、`"`→`“a”`、`()`→`（）` 后 `a` 得 `（）a`、`[`→`【a】`，记事本成对符号光标居中回归全过；设置外观页以 font_cn=楷体_GB2312 与 font_cn=SimHei / font_py=Georgia 双行预览实测截图确认候选词 / 序号 / 组字串均随所选字体渲染；本机 1.3.7 服务 `HELLO → OK 5 zime-server-1.3.7`。安装包 `dist\Zime-1.3.7-setup.exe`（65270962 字节，SHA-256 `551dbb7a4f520deec666b9c23a8a8c199c60972ad0c6acd3483bea0055f7fa1d`），在线更新清单 `manifest.txt`。

### 修复

- **设置-外观「实时预览」不跟随所选字体（始终显示微软雅黑）**（`crates/zime-settings/src/main.rs`）：
  - 根因：预览组件里序号、候选词、组字串的字体全部写死 `Microsoft YaHei UI`，`Pv` 也不携带草稿里的 `font_cn` / `font_py`，换下拉只改了草稿与配置，预览不变。
  - 修复：`Pv` 新增 `f_cn` / `f_py`（取自 `draft.font_cn` / `draft.font_py`，空串按默认 `Microsoft YaHei UI`）；新增 `ui_font_with` 与 `static_font_name`（字体族名按名缓存为 `&'static str`）；`pv_chip` 的序号与候选词改用 `f_cn`，`pv_pinyin` 的组字串改用 `f_py`；提示文案改为「上方预览会立刻按所选字体渲染，点应用或确定后候选窗才换字体并保存生效」。

- **对称符号补全后光标没有移进两个符号中间（Chrome / Edge / Electron 等 Chromium 系宿主）**（`crates/zime-tsf-probe/src/lib.rs`）：
  - 根因：Chromium 的 `TSFTextStore` 对输入法（`IsInputIME()` 为真）在插入 / 提交会话内调用的 `SetSelection` 只更新 TSF 内部选区，不会通过 `SetEditableSelectionRange` 转发给渲染进程；渲染进程的光标由 `InsertText(..., kMoveCursorAfterText)` 放在文本末尾，光标停在右半符号之后。
  - 修复：探针不再在编辑会话内移动光标（删除 `set_caret_mid`、`Action::CaretIntoPair` 与延迟定时器），`InsertPunct` / `CommitMid` 完成后调用 `arm_arrow(0x25)` 登记补发 ←（输入右半符号跳过时 `arm_arrow(0x27)` 补发 →），由 message-only 隐藏窗口的 `WM_TIMER` 每 10 ms 轮询，等 Shift / Ctrl / Alt / Win 全部松开、当前拼写为空且无组合、TSF 焦点仍在原输入上下文（`focused_is_host_context`）后，用 `keybd_event` 发一次扩展方向键，由宿主自己移动光标；600 ms 内条件不满足自动取消。记事本等原生宿主同样生效。

## [V1.3.6] — 2026-12-22

版本号 `1.3.5 → 1.3.6`。本版按用户反馈集中修复 10 项输入体验：切换输入法后总默认英文、对称符号补全失效/光标不居中、语音胶囊波动太小、自造词与动态词频失效、单行紧凑仍显示拼音、模糊音候选对不上、Shift 不能切中英文也不能把组合串原样上屏、设置无法更换中英文字体、长句拼音找不到想要的单字。验证：`cargo test --workspace` 81 项全过、`tools/regress.py` 全量 279/279（含 18 张界面基线重录）、`tools/daily_use_test.py` 86/87（引擎快检 13/13；2 项失败为既有历史词频数据导致，V1.3.5 同数据同样复现：nihao 第 3 项「你哈」、da 首位「搭」）、`zime-sim --e2e` 13/13、本机 1.3.6 服务 `HELLO → OK 5 zime-server-1.3.6`。安装包 `dist\Zime-1.3.6-setup.exe`（65269807 字节，SHA-256 `71aa959565d8473195a7e761e1572565d3a8f964016ff7b9ab445f206b486684`），在线更新清单 `manifest.txt`。

### 修复

- **切换到 Zime 后总是默认英文输入（状态栏最左显示「英」）**（`crates/zime-server/src/main.rs`、`crates/zime-server/src/rime.rs`）：
  - 根因：语言切换/会话初始化时把上一次的 `ascii` 状态读回来并写回配置，或引擎初始化时带上了 `ascii_mode` 选项，切回 Zime 就停在英文模式。
  - 修复：启动/切回时不再采用旧的 `ascii` 状态（`init_engine` 固定 `ascii:false`，`Rime::load` 显式 `set_option("ascii_mode", false)`），配置保存时 `ascii` 恒写 0；用户手动按 Shift 切换的状态只保留在本次会话内存中。`STATUS` 开局即为 `ascii=0`。

- **对称符号自动补全（`（`→`（）`）失效；有时补全了但光标没有停在两个符号中间**（`crates/zime-server/src/main.rs`、`crates/zime-tsf-probe/src/lib.rs`）：
  - 根因：服务端引号归一/配对补全被全角/中文标点开关间接影响，开关组合一变就只回单个符号；探针补全后沿用旧的光标位置或只按 `ShiftEnd` 一次，遇到宿主不响应/末尾位置不对时居中失败。
  - 修复：服务端 `PUNCT` 的引号归一与 `pair_complete` 统一只由「光标居中 `sym_mid`」开关控制（不受全角/中文标点/英文模式影响）；探针补全后走 `Action::CommitMid`，`set_caret_mid` 先负向 `ShiftEnd` 折叠到末尾、失败再折叠起点后正向 `ShiftEnd len-1` 兜底，仍失败才退回末尾；`InsertPunct` 同样走 `set_caret_mid`。方括号/引号等成对符号均生效。

- **语音输入胶囊在有语音时内部波动太小**（`crates/zime-server/src/capsule.rs`）：
  - 采集到的语音 RMS 中位数约 0.016、响亮时约 0.27，旧映射把轻声压得只有满幅的 20%~30%，波形几乎不动。
  - 修复：`level_from_rms` 增益由约 8 提到 32 再做开方压缩（0.016 → 0.72，0.156 即封顶 1.0）；`dot_height` 波谷抬高到 0.42、包络衰减 0.42→0.18、振幅同样开方压缩，安静帧保持原有低幅；同步新增/更新单测覆盖「轻声也要明显高于静音」与「响读高于轻声」。

- **自造词几乎失效（疑似门槛太高）**（`crates/zime-server/src/main.rs`、`crates/zime-server/src/correct.rs`）：
  - 根因：旧门槛要求同一条词连续出现满 2 次才学，且强制「字数 == 音节数」，带省写/重复/超长组合的自造词永远进不了用户库；librime 侧学词在沙盒观测不稳定，候选顺序常不变。
  - 修复：学习门槛 `LEARN_THRESHOLD` 降为 1（首次完整上屏即放行），门槛判定放宽为「2~8 个纯汉字」；放行时除 librime 提交外还写入 Zime 自造词库 `%LOCALAPPDATA%\Zime\learned_words.tsv`（已收录于主词典的不收，上限 500 条先入先出）；候选阶段把命中的自造词注入首页并在排序中置于「置顶 > 自定义词库 > 自造词库 > 词级 > 精确匹配 > 使用次数」的优先级位。

- **自动调整词频似乎失效（选了很多次也不重排）**（`crates/zime-server/src/main.rs`）：
  - 根因：`rank_items` 只给「拼音精确匹配」的词计入选词次数，词典查不到读音的自造词/用户词被当成不匹配而权重恒为 0，选了也不上移。
  - 修复：`freq_weight` 仅在明确不匹配（`Some(false)`）时归零，`None`（自造词/用户词）按使用次数加权；排序 key 预计算为六元组再 `sort_by`，同层级内按使用次数稳定降序。

- **单行紧凑形态下候选窗仍显示拼音串**（`crates/zime-settings/src/main.rs`、`crates/zime-server/src/window.rs`、`crates/zime-server/src/theme.rs`）：
  - 候选窗单行完整态与空候选态都不再绘制拼音与分隔线，候选直接从左排起；设置界面外观页的预览同步去掉拼音/光标/分隔线，并移除单行形态下的「显示拼音」勾选项（配置项 `single_py` 保留兼容）；组字串仍显示在宿主光标处。

- **模糊音很难用（`mingming` 与 `minmin` 候选完全不同）**（`crates/zime-server/src/correct.rs`、`crates/zime-server/src/main.rs`）：
  - 根因：librime 侧虽按模糊规则召回同一批候选，但服务端排序用精确读音比对，把非精确拼写的候选全部打到「不精确」层级，两个拼写各自又被精确匹配位拉开，结果顺序完全不一致。
  - 修复：新增 `correct::FuzzyFold`（与 `rime::fuzzy_derive` 的代码一一对应，支持旧档 `zcs/nl/fh/ng` 与细项 `zh-z/zh=z` 等）把词典读音与输入拼写折叠后比较，`rank_items` 模糊感知：开启模糊时等价拼写同样视为精确匹配，`mingming` 与 `minmin` 得到完全一致的候选顺序；补充 `fuzzy_fold_equivalence` / `split_syllables_dp` 单测。

- **Shift 无法切换中英文；组合中按 Shift 应把当前拼音串原样作为英文上屏**（`crates/zime-server/src/main.rs`、`crates/zime-tsf-probe/src/lib.rs`）：
  - 修复：单击 Shift 统一走 `shift_toggle_ascii`——若当前正在组合（存在原始拼写且已记录候选窗汇点 `LAST_SINK`），服务端向探针隐藏窗口投递 `WM_ZIME_SHIFT_SURF`（`0x8024`），探针用 `Action::Commit` 把原文拼写（如 `nihao`）直接上屏并切换英文模式；无组合时只切换中/英状态并刷新状态栏。`CAND` 记录 `LAST_SINK`，`COMMIT`（完整上屏或部分提交后）与 `HIDE` 清理组合痕迹，避免误判。配置 `ascii` 仍不落盘，重启回到中文。

- **长句拼音输入支持差（长串候选里找不到想要的字）**（`crates/zime-server/src/main.rs`、`crates/zime-server/src/correct.rs`）：
  - 根因：librime 对长拼写只给 1 个整句候选 + 首音节/局部切分，翻到尾页后只有「wo」相关单字，且继续翻页重复同一尾页；其余音节的常用字根本没有出口。
  - 修复：音节数 ≥ 4 的纯拼音拼写启用长句补充候选：从主词典（base + 8105）按词频建立「音节 → 常用单字」索引（`correct::syllable_chars`），翻到引擎尾页后再往后翻依次给出每个音节的常用单字（每音节 3 个，按音节顺序分页）；选中某个字时上屏「前面音节的整句候选 + 该字」（前段整句由引擎按前缀取首候选，取不到退回逐音节首字），剩余拼写通过 `REM` 交回探针继续组合（如选「超」→ 上屏「我今天想去超」+ 剩余 `shichifan`）；补充页可回翻到引擎尾页，尾页重复问题一并修正。`COMMIT`/`HIDE`/新 `CAND` 清理长句状态。

### 新增

- **设置 → 外观支持更换中文字体与拼音字体（带下拉筛选）**（`crates/zime-settings/src/main.rs`、`crates/zime-server/src/main.rs`、`crates/zime-server/src/theme.rs`、`crates/zime-server/src/window.rs`）：
  - 通过 GDI `EnumFontFamiliesExW` 枚举本机字体族，外观页新增「字体筛选」关键字输入框与「中文字体」「拼音字体」两个下拉（首项「默认（Microsoft YaHei UI）」，筛选时保留当前选值）；中文字体用于候选词/序号/提示，拼音字体用于候选窗组字串。
  - 新增协议 `SET font_cn <hex|->` / `SET font_py <hex|->`（空串→`-` 恢复默认，字体名不得为空、不超过 64 字符且不含控制字符，否则 `ERR font_family`），`CONF` 增加 `font_cn=`/`font_py=` 字段（hex 或 `-`）；服务端持久化到 `config.ini` 并立即重建候选窗字体缓存，应用后候选窗即时换字。

## [V1.3.5] — 2026-12-19

版本号 `1.3.4 → 1.3.5`。本版三项改动：语音输入胶囊升级为可点击按钮（鼠标指向胶囊显示「结束对话」气泡并提亮，点击即结束本次语音输入，启动中点击则取消本次启动）；扩展词库补入「出包」一词（原来打 `chubao` 默认两字词里没有它，需按 `+` 往后翻到极稀有单字页）；修复候选数量超过一行显示上限（出现「更多」截断）时候选窗鼠标悬停与点击选词全部失效的问题。验证：`cargo test --workspace` 79 项全过（含语音胶囊 11 项、候选窗截断命中 1 项）、真机实测胶囊悬停气泡/手型光标/透明区点击穿透/不抢焦点/点击结束与冷启动取消、`CAND chubao` 首选「出包」且翻页各页正常、`tools/regress.py` 全量 279/279、`tools/daily_use_test.py` 87/87 + 引擎快检 13/13、`zime-sim --e2e` 13/13、本机 1.3.5 服务 `HELLO → OK 5 zime-server-1.3.5`。安装包 `dist\Zime-1.3.5-setup.exe`（65234328 字节，SHA-256 `b6527f1ea9fb37d16e732dd6cb81d2dd82c36e99ada18920de2ccb6272aa5d3f`），在线更新清单 `manifest.txt`。

### 新增

- **语音输入胶囊可作为按钮结束本次语音输入**（`crates/zime-server/src/capsule.rs`、`crates/zime-server/src/voice.rs`）：
  - 悬浮胶囊分层窗口去掉 `WS_EX_TRANSPARENT`，改为按透明度命中：胶囊本体（窗口底部 34 设计像素）接收鼠标，上方提示区与间隔透明区继续穿透到下层窗口；`WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`，点击不抢焦点。窗口尺寸由 `128×34` 变为 `128×64`（提示 24 + 间隔 6 + 胶囊 34），胶囊底边位置不变（`GAP_BOTTOM=14`）。
  - 悬停：16ms 定时器轮询 `GetCursorPos` 维护悬停态（指针进入透明区收不到 `WM_MOUSEMOVE`，透明区上移时保持悬停不闪退）；悬停时胶囊底从 `PILL_RGB` 提亮为 `PILL_RGB_HOVER=(26,27,34)`，顶部居中原位合成「结束对话」气泡（76×24、圆角 8、96% 深灰底 + 20% 淡描边、近白 12.5px `Microsoft YaHei UI` 500 字重，关闭 ClearType 改用灰阶抗锯齿），文字由 GDI DIB 生成灰阶 alpha 蒙版（`build_tip_mask`）再预乘 over 合成（`composite_tip`）；胶囊内 `WM_SETCURSOR` 切为手型光标 `IDC_HAND`，窗口其它区域保持箭头。
  - 点击：`WM_LBUTTONDOWN` 胶囊内 `SetCapture`，`WM_LBUTTONUP` 仅在「胶囊内按下、胶囊内松开、胶囊可见」时 `ReleaseCapture` 并调 `voice::end_from_capsule()`（`WM_CAPTURECHANGED` 清除按下态）；运行中记日志 `VOICE capsule -> stop` 并在后台线程 `stop(false)` 提交当前草稿结束，启动中置 `START_CANCEL=true` 取消本次启动（日志 `VOICE capsule -> cancel pending start`，与 toggle 启动中取消走同一收尾），空闲时只记 `VOICE capsule click ignored: idle`。

### 修复

- **候选词 `chubao`（出包）缺失：默认两字词无「出包」，按 `+` 翻页后全是极稀有单字**（`tools/rime_extra/gen_extra.py`、`tools/rime_extra/zime_extra.dict.yaml`）：
  - 经全链路核对，按 `+` 后第 2~7 页的候选（如 `触 厨 础 储 畜 褚 搐`、`橱 躇 雏 锄 矗 杵 楮`、`怵 黜 绌 蜍 刍 滁 樗`）在候选窗中均有正常字形渲染，并非空白或不出字；问题是它们属于词库中权重最低的极稀有单字，而默认两字词与扩展热词表里都没有「出包」。翻页逻辑正常（每页 7 项，末页 `last=true` 后继续翻仍停留末页，回翻正常）。
  - 修复：在 `tools/rime_extra/gen_extra.py` 的 400000 档热词组首位加入「出包」，重新生成 `zime_extra.dict.yaml`（212 词）/ `zime_extra_pin.dict.yaml`（6 词）并安装到 `C:\Program Files\Zime\rime\shared\cn_dicts`，用 `zime-server.exe --deploy rime_ice` 重新部署（10 个方案部署成功，产物同步到共享 `rime/shared/build`）。修复后 `CAND chubao` 返回 `出包 出报 除暴 吃饱 迟报 出奶 吃奶`，首位即「出包」。

- **每页候选超过一行可容纳数量（右侧出现「更多」截断）时，候选窗的鼠标悬停高亮与点击选词全部失效**（`crates/zime-server/src/window.rs`、`tools/daily_use_test.py`）：
  - 根因：双行/单行布局把候选项水平排成一行，放不下的收进「更多」按钮，`Layout::rects` 只保存实际显示的项（如 9 个候选中只有前 7 个有矩形）。但布局命中测试和“布局是否与当前候选匹配”的判断都要求 `rects.len() == items.len()`，当每页候选数超过一行可容纳数量（本机 `page=9` 时 9 > 7）时该等式永假：`hit_test` 恒返回 `None`（悬停不变色、按下无反应、点击不上屏），每次鼠标移动还会重复重算整份布局。默认每页 7 项时一行恰好放得下，所以之前未暴露。
  - 修复：`Layout` 新增 `items_len` 记录生成该布局时的候选总数，布局是否过期只看 `items_len` 与 `kind`（及 `w > 0`）；`hit_test` 只要求候选与热区非空且布局未过期，不再要求矩形数与候选数相等（被截断未显示的候选没有热区，不命中）；新增单测 `hit_test_truncated_row_still_hits_visible_item` 覆盖截断命中与过期不命中。
  - 同步修正 `tools/daily_use_test.py` 的「← 左方向键循环到本页最后一项」用例：每页 9 项时末项是只消耗前半段拼音的单字「尼」，提交后余下 `hao` 按 Rime 语义继续组词成为预编辑，用例改为检测到剩余预编辑时按 Esc 收起后再断言已上屏的末项。

## [V1.3.4] — 2026-12-19

版本号 `1.3.3 → 1.3.4`。本版修复 V1.3.3 安装后仍出现的「服务活着但输入法用不了」：输入不生效、切换输入法或按键严重卡顿，设置界面右上角显示「服务未运行」且找不到启动入口。根因是重装后后台服务由管理员安装器/管理员设置界面以高完整性令牌启动，命名管道沿用系统默认安全描述符，普通权限程序里的 TSF 探针与设置界面连不上管道；探针又把每次连接失败都当成「服务没启动」反复拉起新进程并同步等待约 1.5 秒，新进程因单实例互斥立刻退出，形成卡顿风暴。验证：`cargo test --workspace` 74 项全过、本机中完整性客户端连接 1.3.4 服务 `HELLO → OK 5 zime-server-1.3.4`、管道压测（8 线程 240 次 / 32 线程 6400 次 / 毒丸 2400 正常 + 1200 异常连接 / 占满 64 槽后恢复）全部成功且服务日志无管道错误、隔离目录实测点击「服务未运行 · 点击启动」后拉起服务并转为「服务运行中」；`tools/regress.py` 全量 279/279（重录 18 张 UI 截图基线并导出 `docs/screenshots`）、`tools/daily_use_test.py` 87/87 + 引擎快检 13/13、`zime-sim --e2e` 13/13。安装包 `dist\Zime-1.3.4-setup.exe`（65229417 字节，SHA-256 `9e47e98ee089157dc72ecb7dcb9f854ca293669576e36a042536fc48d982f5bc`），在线更新清单 `manifest.txt`。

### 修复

- **管理员权限启动的服务拒绝普通权限探针连接：输入失效、切换/按键卡顿、设置显示未运行**（`crates/zime-server/src/main.rs`、`crates/zime-tsf-probe/src/lib.rs`）：
  - **根因**（诊断包日志）：升级/重装后 `zime-server.exe` 由管理员安装器拉起，进程处于高完整性级别；命名管道 `\\.\pipe\zime-server` 使用默认安全描述符，普通程序（中完整性）里的 TSF 探针 `CreateFile` 被拒。服务日志显示该进程只成功处理过管理员设置界面的 `DICTSYNC`/语音预热，之后再无任何探针请求；探针日志里每次按键、获焦、激活都 `spawn_server: started pid=...`（新进程撞单实例互斥 `another instance is running, exiting` 立即退出）、`resp=None`、`candidates: server unreachable`，每次请求同步等待约 1.5 秒，表现为按键/切换卡顿且无法输入；设置界面 `ensure_server_ready` 探测失败后显示「服务未运行」，界面没有任何启动入口。
  - 服务端创建管道时显式设置安全描述符：`D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;WD)S:(ML;;NW;;;LW)`（SYSTEM、管理员、本地所有用户可读写，强制完整性标签为低），无论服务由管理员还是普通权限启动，普通/低权限客户端都能连接；保留 `PIPE_REJECT_REMOTE_CLIENTS` 拒绝远程连接。
  - 工作线程 `ConnectNamedPipe` 返回 `ERROR_PIPE_CONNECTED(535)` 时视为客户端已连接并直接服务（旧实现把它当错误立刻 `DisconnectNamedPipe`，会把刚连上的客户端反复踢掉）；其它错误才断开重试（5ms），日志带错误码；并发长连接槽位 `32 → 64`，避免多宿主多线程把连接槽占满后新连接 `ERROR_PIPE_BUSY`。
  - 探针请求加固：`HELLO` 400ms、单条请求 1000ms 超时（`PeekNamedPipe` 轮询），服务端卡死不再无限阻塞宿主 UI 线程；连接失败后进入 1~1.5 秒冷却，冷却期内后续请求立即返回；服务拉起限频（2 秒最多一次）并记录不可达错误码（日志限频）；遇到 `ERROR_PIPE_BUSY(231)` 只短暂等待 1 秒，不重复拉起服务进程。
- **设置界面新增手动启动服务入口**（`crates/zime-settings/src/main.rs`）：
  - 顶栏服务状态在未运行时变为可点击按钮「服务未运行 · 点击启动」；点击后在后台线程拉起同目录 `zime-server.exe` 并轮询到就绪（最多 8 秒），仍连不上则结束残留无响应进程后再重试一次；期间显示「正在启动服务…」，成功后状态转为「服务运行中」、自动拉取语音模型/词库数据并提示「后台服务已启动。」，失败则提示检查安装目录或导出诊断包。
  - 快捷键页未运行提示同步改为指引点击右上角启动入口。

## [V1.3.3] — 2026-12-18

版本号 `1.3.2 → 1.3.3`（V1.3.2 已撤回）。本版修复严重缺陷：卸载后（或上一次卸载的文件清理尚未结束时）立即重新安装，刚解压的新文件会被清理进程整目录移走 / 改名并登记「重启后删除」，安装器却报告「安装完成」——重启电脑后 `C:\Program Files\Zime` 已不存在，输入法 DLL 加载失败、后台服务起不来，输入法完全无法输入任何字符，切换输入法或开机选择 Zime 严重卡顿。验证：`cargo test --workspace` 74 项全过、本机复现原竞态（旧版重装报成功但目录被移走）并验证修复后卸载→重装、卸载中重装、过期清理不删新装均正确；`tools/regress.py` 全量 279/279、`tools/daily_use_test.py` 87/87 + 引擎快检 13/13、`zime-sim --e2e` 13/13、`shot_test.py` 64/64。安装包 `dist\Zime-1.3.3-setup.exe`（65226823 字节，SHA-256 `fa1e5154125b8f26f459b6fa4872db90fbce9bec6ba780a9ec8b94709a478a66`），在线更新清单 `manifest.txt`。

### 修复

- **卸载与重装竞态：安装报成功但文件被移走，重启后输入法完全不可用**（`crates/zime-setup/src/main.rs`、`crates/zime-setup/src/gui.rs`）：
  - **根因**：视窗卸载器 `gui_uninstall_flow` 把清理交给 `%TEMP%` 副本进程后立即返回「卸载完成」；副本进程先 `sleep(1200ms)` 再停服务、把整个安装目录移入回收站（被占用时改名 `Zime.old.<时间戳>` 并登记 `PendingFileRenameOperations` 重启删除）。用户此时马上重新安装，安装器正在解压的前半段文件就被整目录移走/改名，后半段又重新创建目录写入，或整目录被移走而安装器仍报成功；重启后安装目录为空/不存在，TSF 注册指向缺失的 DLL、自启服务不存在 → 无法输入字符，切换输入法卡顿。
  - 卸载（视窗与静默）改为**等清理子进程真正退出才报告「卸载完成」**（检查其退出码，失败时界面/控制台给出可重试的错误，而非假成功）；视窗与静默卸载启动时都先把自身复制到 `%TEMP%\zime-uninstall-<pid>.exe` 再由副本执行（提权后复制，副本继承管理员令牌，不重复弹 UAC）：安装目录里的 `zime-setup.exe` 不再被占用，目录可以直接移入回收站，仅在 DLL 被宿主加载时才改名 + 重启后删除；副本通过 `--dir` 显式接收原进程解析好的安装目录，清理进程删目录前还会核对目录中确有 Zime 核心文件（安全阀，路径解析异常时不会误删临时目录等无关目录）；
  - 安装时清理 `PendingFileRenameOperations` 中已不存在的 `Zime.old.<时间戳>` 残留条目与过期的 `%TEMP%\zime-uninstall-*.exe` 条目（其他软件写入的条目原样保留）；
  - 新增命名互斥体 `Local\Zime-setup-busy`：安装（视窗与静默）与卸载（含清理子进程）全程串行化；安装器发现上一次卸载仍在清理时最多等待 20 秒再动手，超时给出明确提示；
  - 清理子进程携带「待卸载目录特征」（`zime_tsf_probe.dll` 的大小 + 修改时间）：若卸载请求发出后目录已被新安装覆盖，放弃删除并返回成功，绝不删掉新装；
  - 安装流程（视窗与静默）收尾自检 `zime_tsf_probe.dll`、`zime-server.exe`、`zime-settings.exe` 都在安装目录中，缺失时报「安装校验失败」而非「安装完成」。

## [V1.3.2] — 2026-12-18

> **本版本已撤回**：安装器卸载后立即重装存在文件被移走的竞态缺陷（重启后输入法不可用），请改用 [V1.3.3](#v133--2026-12-18)。

版本号 `1.3.1 → 1.3.2`。本版修复「检查更新」发现新版本后下载更新包极慢、几乎停滞不动的问题：更新包下载与语音包共用候选源（GitHub 直链 + 8 个加速镜像 + kkgithub）并行测速排序、从最快源下载、停滞或失败自动换源，下载加接收/总时限与 `Range` 续传，任务卡死可被重试接管。验证：`cargo test --workspace` 全过（含更新/语音包多源与接管单测）、`tools/regress.py` 全量 279/279、`tools/daily_use_test.py` 87/87 + 引擎快检 13/13、`zime-sim --e2e` 13/13、本机模拟更新下载（正常 / 下载中重复请求 / 卡住后续传 / 全程卡住有界失败并重试）实测。安装包 `dist\Zime-1.3.2-setup.exe`（65206747 字节，SHA-256 `29570afda098e5358c8da47287bee848adf193f9e5f3189b9e5634becbc1f9d6`），在线更新清单 `manifest.txt`。

### 修复

- **更新包下载极慢或停滞不动**（`crates/zime-server/src/main.rs`、`crates/zime-settings/src/main.rs`、`crates/zime-voice/src/cloud.rs`）：
  - 更新包与语音包共用多源候选（`update_mirror_sources`，GitHub 直链 + gh-proxy.com / gh-proxy.org / hk.gh-proxy.com / ghfast.top / ghproxy.net / gh.llkk.cc / gitproxy.click / ghproxy.cfd + kkgithub 域名替换），下载前并行测速（每源 512KB / 2.5 秒，直连优先、失败回退系统代理），按实测速度从快到慢依次尝试。
  - 单源下载改用 `http_get_to_file_bounded`（15 秒无新字节即中止、总时限 4 分钟、直连失败自动系统代理、按已下载字节 `Range` 续传最多 2 轮），失败/停滞自动换下一个源；全部失败时汇总各源原因（「所有下载源都失败了（共 N 个）：…」）。
  - `UpdateState` 增加任务代号 `gen` 与最近进展时刻 `progress_ms`：只在活跃且 30 秒内有进展时拒绝重复请求，超时无进展视为卡死，新请求接管（代号递增，旧线程发现代号不匹配即停手）；临时文件按代号命名，大小与 SHA-256 校验通过后才改名为正式安装包，失败清理无残留。
  - 检查更新拉取 `manifest.txt` 也加 15 秒接收 / 60 秒总时限。
  - 设置界面更新页：下载中显示「正在测速选择最快的下载源…」「正在从下载源 k/n 下载…」或「已下载 X MB（约 N KB/s）」；重复请求不再直接报错，而是接上已有任务进度；连续约 32 秒无进展自动重发让服务端接管。

## [V1.3.1] — 2026-12-18

版本号 `1.2.12 → 1.3.1`（版本号规则改为三段每段 1~9、逢 9 进位：1.3.9 的下一版是 1.4.1，不出现 1.3.10 / 1.4.0；原 1.2.12 第三段已超位，按进位规则进入 1.3.1）。本版修复全新安装反馈的问题：安装器改为视窗界面、设置预览候选序号显式字体族、语音页启动即显示下载选项、语音包下载多源并行测速与失败自动换源，以及下载卡死后重试报 `ERR busy`。验证：`cargo test --workspace` 全过、`tools/regress.py` 全量 279/279、`tools/daily_use_test.py` 87/87 + 引擎快检 13/13、`zime-sim --e2e` 13/13、安装器视窗流程与设置界面截图实测。安装包 `dist\Zime-1.3.1-setup.exe`（65205554 字节，SHA-256 `3d1cc1851fc02e226b4832fa58e0f784f13a83037a52cc67fea56b6d243f5c2f`），在线更新清单 `manifest.txt`。

### 修复

- **安装器改为视窗界面（不再弹命令提示符窗口）**（`crates/zime-setup`）：
  - 新增 `src/gui.rs`：Windows GUI 子系统 + 原生 Win32 GDI 自绘窗口（暖白纸底 / 朱砂主按钮，与设置界面同一风格，Per-Monitor V2 DPI）：版本标题、安装目录输入框、`浏览…` 系统文件夹选择框、进度条、状态文案、「安装 / 取消」按钮；完成后主按钮为「完成」（打开设置界面），失败显示红色原因与「重试」。
  - 安装 / 卸载与静默模式共用 `main.rs` 核心流程（停旧服务与清理残留 / 带进度解压 / 注册 TSF / 卸载项与快捷方式 / 词库预热 / 启动后台服务）；`--uninstall` 非静默改为视窗确认。保留 `/S`、`/S /UPDATE`、`/D=`、`--version`、`--help` 等命令行行为（GUI 子系统下静默输出继承管道或附加父控制台）。
  - 新增 `crates/zime-setup/build.rs` 与 `assets/zime.ico`：安装器 exe 与窗口沿用 Zime 图标。
- **设置界面预览候选序号显示成符号**（`crates/zime-settings/src/main.rs`）：iced 未指定字体族时走泛型 sans-serif 回退，部分全新系统上 Medium 字重的数字会落到符号字体。改为显式字体族 `Microsoft YaHei UI`（应用 `.default_font` + 预览项字重显式带字体族），序号选中用 Bold、未选中用 Normal。
- **语音页等待很久才出现下载选项**：设置界面启动先确认后台服务在跑（`ensure_server_ready`：PING 不通时自动无窗口拉起同目录 `zime-server.exe`，最多等 8 秒），再并行拉取语音清单（`VoiceReady`：PING / VPACKLIST / VPACKTIERS / VPACKDIR）与词库数据，语音页不再被词库同步与词条列表阻塞；清单未到时显示「正在读取模型列表…」占位。
- **语音包下载极慢**：新增 `zime_voice::cloud::http_probe` 小流量测速（最多 512KB / 2.5 秒，直连优先、失败回退系统代理）；服务端 `VPACKDOWNLOAD` 对 GitHub 直链与 8 个加速镜像（gh-proxy.com / gh-proxy.org / hk.gh-proxy.com / ghfast.top / ghproxy.net / gh.llkk.cc / gitproxy.click / ghproxy.cfd，以及 kkgithub.com 域名替换式）并行测速排序，从最快源开始下载，失败自动换下一源；自定义 `vpack_url` 只测它自己。测速阶段界面提示「正在测速选择最快的下载源…」。
- **语音包下载中途卡死、重试报 `ERR busy`**（`crates/zime-voice/src/cloud.rs`、`crates/zime-server/src/main.rs`、`crates/zime-settings/src/main.rs`）：
  - 新增 `http_get_to_file_bounded`：单源下载有接收超时（15 秒无新数据即中止）与总时限（4 分钟），单源停滞/失败立刻返回并换下一个源；直连失败自动试系统代理，有字节进账可 `Range` 续传（最多 2 轮）；全部源失败时汇总原因（「所有下载源都失败了（共 N 个）：…」）。
  - 服务端 `VPACK_DL` 增加任务代号与最近进展时刻：只在「正在下载且 30 秒内有进展」时回 `ERR busy`；旧任务超过 30 秒无任何进展（测速/换源/收到字节）视为卡死，新请求直接接管重开（代号递增，旧线程发现代号不匹配自行停手、不再写状态与换源），临时文件按任务代号分开互不干扰。
  - 设置界面：点下载遇 `ERR busy` 不再报错，改为接上已有任务的进度显示；轮询发现约 32 秒既无新字节也无阶段变化会自动重发接管；下载阶段显示已下载大小与实时速度（「正在下载语音包… 12.3 MB（约 65 KB/s）」），测速与换源阶段显示对应提示。

### 版本号规则

- 三段版本号每段只能取 1~9，逢 9 进位到前一段、末段回到 1：`1.3.9` 的下一版是 `1.4.1`（不是 `1.3.10` 也不是 `1.4.0`）。README「版本号管理」与本条同步固化。


## [V1.2.12] — 2026-12-18

版本号 `1.2.11 → 1.2.12`。本版重做截图功能（状态栏相机入口 + 参考微信截图的交互：窗口预选 / 拖框不闪烁 / 选区保持 / 选区下方工具栏标注、撤销、旋转、保存与剪贴板），并合并打包与发布链路的修复（载荷内 README 去自引用、zip 固定时间戳可复现、stage 清理走回收站、旧安装包移入回收站）。验证：`shot_test.py` 64/64、`cargo test --workspace` 70 项全过、`tools/regress.py` 全量 279/279、`tools/daily_use_test.py` 87/87 + 引擎快检 13/13、`zime-sim --e2e` 13/13。安装包 `dist\Zime-1.2.12-setup.exe`（65092131 字节，SHA-256 `e7a5fdcfda1e7554fb18a45aa3652e2f771549d0c382f5bb877b62fd85593407`），在线更新清单 `manifest.txt`。

### 新增

- **截图重做（参考微信截图，`crates/zime-server/src/shot.rs` 整体重写）**：修复旧实现的三个问题——画框频闪、画完框消失、无法保存。
  - **状态栏入口**：状态栏右侧新增相机按钮（位于分隔线与麦克风之间，`bar.rs` `draw_shot_icon` 16px 线性图标，浅 / 深色主题适配），点击进入截图，与热键 `Ctrl+Alt+A` 共用 `shot::open()`；状态栏右键菜单新增「截图」项（`ID_SHOT=22`）。`main.rs` `bar_cmd` 新增 `Toggle::Shot` 分支并记日志 `SHOT open from=bar ok=…`。
  - **不再闪烁**：整屏抓图后预压暗一份 dim 副本；每帧在离屏 `frame` 位图上合成完整一帧（压暗底 → 还原悬停窗口 / 选区 / work 图 → 边框、手柄、标签、标注预览、工具栏），`WM_PAINT` 只做一次 `frame → 窗口 DC` 的 `BitBlt`，`WM_ERASEBKGND` 返回 1 不再擦背景；鼠标移动只整窗重合成一帧，不再 `InvalidateRect` 脏矩形反复整屏重绘。
  - **独立线程 + 防重入**：每次截图起独立线程 `zime-shot`，遮罩窗与消息循环都在该线程，`open()` 从热键线程或状态栏线程调用均可；`ACTIVE: AtomicBool` 拦住连按；保存对话框的模态循环也不卡状态栏 / 热键线程。
  - **窗口预选与区域框选**：未按下时鼠标悬停自动识别顶层窗口（`EnumWindows` + `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)`，跳过自身进程、不可见 / 最小化 / 幽灵窗 / 透明窗 / 小于 24px 的窗），高亮并标注「标题 · 宽 × 高」，单击确认；按住拖动超过 4px 即框选任意区域并实时显示尺寸。选中后选区保持不消失：指针工具下可拖动选区、拖四边 / 四角改大小（最小 8×6），未编辑前可直接重新框选。
  - **选区下方工具栏**（放不下依次改到上方 / 选区内侧靠底，水平居中）：指针、矩形、椭圆、箭头、画笔、马赛克、文字｜撤销、旋转｜保存、完成、关闭，共 12 个 16px 线性图标；带圆角纸面底、分隔线、悬停 / 按下 / 激活态，撤销为空时置灰禁用。
  - **编辑能力**：标注直接用 GDI+ 光栅化进选区图像 `work`（朱砂色、线宽 3px：新增 `gfx::ellipse` 画椭圆；矩形 / 椭圆 / 箭头 / 画笔 / 马赛克，马赛克按 10px 块取均值）；文字工具在选区内弹出 EDIT 子控件（子类化接管 Enter / Tab 提交、Esc 取消，支持中文输入法），经 `emojitext` 落图；撤销为 20 步全量像素快照；旋转为顺时针 90°（可撤销，选区按原中心重定位并夹在屏内）。
  - **保存 / 复制 / 取消**：保存经 `GetSaveFileNameW` 另存为对话框（默认名 `Zime截图_YYYYMMDD_HHMMSS.png`），GDI+ 写 PNG 并回验文件大小，日志 `SHOT save path=… WxH at x,y ok=…`；「完成」写剪贴板 `CF_DIB`（32bpp，回读校验）并关窗，日志 `SHOT region WxH at x,y ok=…`；`Esc` / 右键 / 关闭取消，日志 `SHOT cancelled`。快捷键 `Ctrl+C` / `Ctrl+S` / `Ctrl+Z` / `Ctrl+A`；光标随状态切换（十字 / 手形 / 缩放箭头 / 移动）。窗口关闭时统一释放 DIB、位图、字体与捕获。
  - **配置**：`Cargo.toml` workspace `windows` features 增 `Win32_UI_Controls_Dialogs`、`Win32_System_SystemInformation`。
  - **验证**：`E:\test\scratch\shot_test.py` 端到端真鼠标键盘 **64/64 PASS**（热键 / 状态栏按钮两条路径、拖框、选区不消失、六种标注、文字输入、撤销、旋转、另存为 PNG 且校验尺寸 400×300 与朱砂像素、剪贴板 CF_DIB 400×200 32bpp、悬停预选 420×260 窗口、连按防重入、连续 6 轮开关稳定）；`cargo test --workspace` 70 项全过；`tools/regress.py` 全量 **279/279 PASS**（状态栏加入相机按钮后 18 张 UI 基线已重录，`docs/screenshots/bar_*.png` 同步更新）。

### 打包与发布

- **载荷内 README 不再内嵌安装包自身的大小 / SHA-256（自引用）**：文件不可能内嵌自己的哈希。`tools/pack.py` 新增 `sanitize_readme`：进载荷的 README 把「`Zime-<ver>-setup.exe`，N 字节」与「大小 / SHA-256」两处自引用数字换成「见发布页 `manifest.txt`」的说明（仓库 README 仍写终包真实数值）；README 格式变化导致匹配数不是 1/1/1、或替换后仍残留 64 位十六进制串时直接报错中止，避免悄悄打进过时数字。
- **载荷 zip 固定时间戳与属性（可复现打包）**：`make_zip` 所有条目统一使用固定 `date_time=(2026,1,1,0,0,0)` 与 `0644` 权限位，同输入重复 `pack.py` 产物字节完全一致。先 `pack` 得到大小/SHA 填进 README/CHANGELOG、再 `pack` 一次包不变，数值与安装包始终对得上——V1.2.10 / V1.2.11 那种「首轮与终包差 60 字节」的自引用重打不再出现。
- **stage 清理改走回收站**：`_clean_stage` 在 Windows 上优先用 `tools/rm_recycle.py` 把上次 `dist/stage` 移入回收站（失败再 `rmtree`），构建脚本不再硬删大量文件。

### 安全

- 本机遗留的 1.2.6 及更早安装包与载荷（`dist/Zime-1.{0,1,2.1~2.6}-setup.exe`、`dist/payload-1.{0,1,2.1~2.6}.zip`）内嵌旧网盘 WebDAV 明文凭据，已移入回收站；GitHub 仓库历史（首个提交即 V1.2.7 开源首发）与 Releases（v1.2.7 起）经核查不含旧凭据。

## [V1.2.11] — 2026-12-18

版本号 `1.2.10 → 1.2.11`。本版修复两项输入问题：自造词录入门槛（新词需两次上屏才收录，防止打错词进词库）与长英文候选被截断；同步清理了本机词库里的历史错词（用户词条 346→309）并按新基线重录 UI 截图。验证：`verify_learn.py` 51/51、`cargo test --workspace` 全过、`tools/regress.py` 全量 279/279、`tools/daily_use_test.py` 87/87 + 引擎快检 13/13。安装包 `dist\Zime-1.2.11-setup.exe`（65050618 字节，SHA-256 `fda895cba273fc5f9d8763f7b0ad8a4de9ebedda0ab45d3787bffff57e45300b`），在线更新清单 `manifest.txt`。

### 修复

- **自造词录入门槛太低（打错一次就进词库）**：服务端新增用户词典收录门槛 `LearnGate`（待定记录存 `%LOCALAPPDATA%\Zime\learn_pending.tsv`，30 天未再出现自动过期）。
  - 只收录「完整上屏的纯汉字多字词」且字数 == 拼写音节数；单字、英文、表情/符号、部分提交前缀、注入词与演示词上屏时一律不学词；`learn=0` 时门槛不介入（沿用原关闭学习行为）。
  - 不在用户词库里的新词第一次上屏只记待定（日志 `LEARN pending word=… count=1 (未写入词库)`），同一个词第二次上屏才放行写入用户词库（`LEARN allow`）；已在词库里的旧词照常累加词频。词库删除/导入/清空/同步后门槛缓存自动失效、按最新快照重载。
  - 实现说明：librime 1.18 已没有 `private_mode` 选项，学词全部挂在 `Context::commit_notifier` 的 `Memory::OnCommit` 上。不放行时走新增的 `rime::commit_quiet`：选中整串候选时 librime 会直接提交并把这次选词记进用户词典的待定事务，随即补一个「空组合退格」触发 `Memory::OnUnhandledKey → DiscardSession`，把整笔事务回滚（等于没学）；部分提交不调用 `CommitComposition`，按预编辑拆出「前缀 + 剩余拼写」后以 `AbortComposition` 清空组合，也不会把补全串学进词库。
- **长英文候选显示不全（被省略号截断、选中下划线偏短）**：候选窗布局按常规字重预留宽度，选中项却用加粗字重绘制；汉字粗体等宽看不出来，拉丁字母粗体变宽后超出预留矩形被 `DT_END_ELLIPSIS` 截断（`DeepSeek` → `DeepSe…`）。`window.rs` 的 `item_width` 增加字重参数（emoji 量宽跟随字重），Double/Single/Panel/Vertical 四种形态都按 `max(普通宽, 粗体宽)` 预留，`word_w`（选中下划线宽）取粗体宽；`DeepSeek`、`internationalization` 等长英文候选现在完整显示、下划线等长。

### 测试

- `E:\test\scratch\verify_learn.py` 学习门槛端到端验证 **51/51 PASS**：新词首次不写入/第二次放行、旧词照常累加、`learn=0` 不学不记账、单字/英文/部分提交不学、过期待定记录重置计数。
- `cargo test --workspace` 全过；`tools/regress.py` 全量 **279/279 PASS**（16 张 UI 截图基线全部通过）；`tools/daily_use_test.py --only basic` **12/12 + 引擎快检 13/13**。

## [V1.2.10] — 2026-12-18

版本号 `1.2.9 → 1.2.10`。本版为响应速度专项（候选窗绘制去 GDI+、emoji 缓存与首次绘制预热、服务热路径减负、探针优先级与快速重试）+ 测试夹具时序加固。候选窗单帧 `paint` 热态 P50 5.33→1.04 ms；实机端到端后续字母→候选 P50 9.4~10.2 ms / P95 13.5~17.8 ms、空格→上屏 P50 11.4~13.3 ms、冷启动 384~396 ms（均低于红线：16 ms / 400 ms / 1 s）；服务 CPU 每千键 6678→约 5100~5500 ms；全量日常场景 **87/87 + 引擎快检 13/13**、`cargo test --workspace` 全过、`zime-sim --e2e` 13/13、端到端基准失败记录 0。安装包 `dist\Zime-1.2.10-setup.exe`（65,040,128 字节，SHA-256 `734b8c3ed8e45c1ff82d3907b5718f68ae7efa24969292522a240114be93f5c9`），在线更新清单 `manifest.txt`。

### 性能（实测数据见 `memory\2026-12-18.md`）

- **候选窗绘制去 GDI+ 热路径**：新增 `zime-server/src/shapes.rs`，抗锯齿小图形（圆角悬停/按下底、焦点环、更多/翻页折角、图钉、溢出渐隐）首次用 GDI+ 渲染进 32 位 DIB 位图缓存，之后每帧 `BitBlt`/`AlphaBlend` 贴图；候选窗单帧 `paint` 热态 P50 5.33→**1.04 ms**、P99 21.8→2.14 ms，热路径 GDI+ 调用为 0。
- **Emoji 候选缓存改堆像素 + 单块 scratch DIB**：`emojitext.rs` 不再每条目各持一对 DC/位图，进程 GDI 对象恒定（19→19，修掉一次涨 114 的问题）；`draw_bg` 命中直接拷像素贴图。
- **服务热路径减负**：配置 `CFG_CACHE`（mtime+长度校验）、状态栏 `BAR_ST` 缓存、置顶/自定义词表 `Arc` 化、`arrange_slots/page_items` 去重复计算、`bar::update` 状态不变不重绘、`CAND` 不再二次克隆候选表；线程命名便于归因；`main()` 启动自保优先级（被降到 BelowNormal/Idle 时拉回 Normal）。
- **Emoji 首次绘制预热**：候选窗线程建窗后用自身窗口 DC 预热 DirectWrite/D2D 渲染目标与 emoji 字体回退表，把进程内首次 emoji 的 40~110 ms 冷启动挪出按键热路径（同条件 A/B：候选窗 `paint` 最大 61.4→25.4 ms、P99 26.5→22.3 ms；`emop` 最大 38.7→21.1 ms）。
- **探针**：`zime-tsf-probe` 拉起服务时显式使用 `NORMAL_PRIORITY_CLASS`，服务未就绪时的重试间隔 20→4 ms。

### 测试

- **`tools/daily_use_test.py` 时序加固**：`Ctx.text()` 改为轮询到连续两次读数一致（最多 1.2 s）再判定，`Ctx.eq()` 期望值不等时再兜底等 0.8 s，`Notepad.start` 失败自动重试 3 次（超时放宽到 15 s）——消除 Win11 记事本响应慢造成的假 FAIL，全量 87 场景 87/87 + 引擎快检 13/13（156.9 s）。
- **`zime-sim --bench`**：资源基线采样前先预热候选窗（`hao`/`shi`/`nihao`），消除首次懒加载句柄导致的资源项假 FAIL。
- **候选精准度/回归**：上一版 V1.2.9 内容见下节。

## [V1.2.9] — 2026-12-18

版本号 `1.2.8 → 1.2.9`。本版聚焦输入体检与候选精准度：`tools/daily_use_test.py` 扩展到 87 个真实键盘场景 + 13 项引擎快检，三轮累计发现并修复 12 项输入缺陷（5 + 5 + 2），新增候选精准度批量测试（`accuracy` 分类 10 项，修复前基线 7/10）；安装包实测后补齐安装器 7 项体验修复。修复后全量 **87/87 + 引擎快检 13/13**、`cargo test --workspace` 全过、`tools/regress.py` 全量通过。安装包 `dist\Zime-1.2.9-setup.exe`（65,022,092 字节，SHA-256 `e66884418b3b2e5efb5b94257920f8c81f3a00dc95f4ee11b736bb7b940bd41f`），在线更新清单 `manifest.txt`。

### 修复

- **组合中按住 Shift 先把原始拼音上屏**：`zime-tsf-probe` 的 `wants_key` 现在一律放行修饰键（Shift/Ctrl/Alt/Win 及左右变体），不再把它们送进 `OnKeyDown` 的兜底分支。此前 `nihao` + Shift+A 得 `nihaoA`、`Tab Tab` 后 Shift+Tab 得 `nihao\t`；修复后分别为 `你好A` 与回到第 2 候选。
- **Shift+1..8 的中文标点失效**：`punct_vk` 对主键盘数字键改为仅按住 Shift 时接管，`punct_keysym` 补齐 `Shift+1..0` → `! @ # $ % ^ & * ( )` 映射，走 librime 标点表；`?!`、`^`、`$` 分别输出 `？！`、`……`、`¥`（按 rime-ice `half_shape`）。
- **简体↔繁体开关无效**：`rime/shared/opencc` 缺少 OpenCC `s2t.json` 及词典（`STPhrases.ocd2`、`STPhrases_GeneratedFromRegionalPhrases.ocd2`、`STCharacters.ocd2`、`CJK_Compatibility_Ideographs.ocd2`），`simplifier@traditionalize` 静默失效。补齐数据并纳入 `tools/rime_opencc/` 与 `tools/pack.py` 打包收集，切换繁体后 `zhongguo` 候选首位为「中國」，切回简体为「中国」。
- **关闭 Emoji 开关后仍有表情候选**：`symbol_slice` 现在受 `config.ini` 的 `emoji` 开关控制，关闭时用 `symbols::is_emoji_text` 过滤符号表中的表情词条（`weixiao`/`kaixin`/`ku`/`zan` 等），首页与 `COMMIT` 取词下标保持一致；`SET emoji 0` 后 `weixiao` 前 7 项无表情。
- **翻页候选重复**：首页注入过的符号候选记入 `SHOWN_SYMS`，非首页排布时从引擎候选中剔除同文本项（保留原引擎下标供 `COMMIT` 取词）；`shi` 连续翻 12 页不再出现 `🔟` 二次上屏。
- **组合中 Shift+数字被当成数字选词**：`OnKeyDown` 的数字选词分支未判 Shift，`zhongguo` 后按 `! @ # $ % ^ & * ( )` 被当成选第 1..9 个候选并丢掉标点（`!` 得 `中国`、`@` 得 `中果`、`#` 得 `中过`、`$` 得 `种过`、`%` 得 `🇨🇳`、`^` 得 `终归`）。现在按住 Shift 走标点分支（`punct_keysym` → `PUNCT`），先上屏当前候选再跟标点；成对符号（`(` → `（`）在组合中只取左半。
- **中文模式直打英文词首选不是英文**：`rank_items` 的 `word_tier` 把多音节拼写的汉字词排在英文候选前（`hello` → `合理里`、`chatgpt` → `差太过普通`、`aigc` → `是词`、`deepseek` → `第二批散热孔`、`biden` → `你分`）。现在纯英文拼写且引擎原始首选不是「覆盖全部音节的词典汉字词」时，整词英文候选层级最高（`ChatGPT`/`AIGC`/`DeepSeek`/`Biden`/`hello` 均为首位）；`women` 仍首选「我们」。
- **引号光标居中状态泄漏**：librime punctuator 的引号配对状态跨会话残留（`clear composition` 不清），单独连按 `"` 交替得 `“”`/`”`/`“”`/`”`，单引号得 `‘’`/`’`，`"nihao <right>"` 得 `“你好””`。`sym_mid=1` 时服务端 `PUNCT` 把 `”`/`’` 归一为左引号 `“`/`‘`，开合由探针的成对补全（光标居中）与「光标后已有闭引号则跳过」统一处理。
- **组合中撇号不能作拼音分隔符**：协议层 `CAND xi'an` 返回西安，但探针对组合中的 `'` 走标点分支（`xi'an` → `洗’按`、`fang'an` → `放’按`）。现在组合中未按 Shift 的 `'` 拼进拼写，`xi'an`/`fang'an`/`tian'anmen` 分别得 西安/档案/天安门。
- **数字后冒号/逗号仍被全角化**：`12:30` → `12：30`、`1,000` → `1，000`（rime-ice `digit_separators` 依赖引擎上下文，而数字键由宿主直接输入）。`PUNCT` 响应在全角模式下追加 `FULL 1` 标记，探针 `InsertPunct` 在非全角模式按光标前字符为 ASCII 数字把 `。`/`：`/`，` 换成半角 `.`/`:`/`,`（全角模式保持全角）。
- **超长组合短语压过完整词**：`rank_items` 的 `word_tier` 原以「字数 ≥ 音节数」判为完整词（tier 2），`youxianzerengongsi` 首位成「有限责任公司规范意见」、`baoxiangongsi` 首位成「保险公司治理结构」、`youxiangongsi` 首位成「有限公司董事长」、`gufenyouxiangongsi` 首位成「股份有限公司注册」。现改为严格「字数 == 音节数」为 tier 2，且 `correct::syllable_count` 由逐字符最长匹配贪心改为 DP 最少音节切分（贪心会把 `bao+xiang+o+n+g+si` 切成 6 音，实际 4 音），新增单测 `syllable_boundary_ambiguity`。修复后 4 个拼写首选分别为有限责任公司 / 保险公司 / 有限公司 / 股份有限公司。
- **非精确候选靠选词次数压过精确词**：全拼方案下引擎经模糊音、邻键纠错或次翻译器带入的候选（拼音与当前拼写不一致，如 `moshi` 里的「你是」、`bufen` 里的「你分」、`shangpin` 里的「上屏」、`haizi` 里的「数字」、`da` 里的「法」）在别处被选过多次后，凭 `userfreq.tsv` + Rime 用户词库的选词次数排到精确词前面（实测 10 组高频拼写首位全错）。`correct.rs` 新增 `info_map` 存词条读音（`base.dict.yaml` / `8105.dict.yaml`）与 `pinyin_matches(word, spelling) -> Option<bool>`；`rank_items` 排序键改为 `(置顶, 自定义词库, 词/字层级, exact_rank, freq_weight)`——`exact_rank` 把拼音明确不一致的候选降到精确候选之后；`freq_weight` 只给拼音明确一致的词计选词次数（读音未知的用户词/新词不给加权，避免「你分」这类词典查无读音的纠错词靠次数翻身）。双拼方案拼写为键位码，`exact_rank` / `freq_weight` 校验仅在全拼方案启用（`CORRECTION_ON`）。修复后 `moshi→模式`、`bufen→部分`、`shangpin→商品`、`zhihui→只会`、`touxian→头衔`、`buhui→不会`、`haizi→孩子`、`bushi→不是`、`yiqie→一切`、`da→大` 全部回到首位，双拼 `nihk→你好` 行为不变。
- **交互安装把随意输入当路径**：交互模式输入 `y` 被原样当作安装目录，在启动器当前目录下建出 `.\y` 并把卸载项写成 `InstallLocation=y`。现在提示改为「直接回车开始安装；要装到其它目录，请输入带盘符的完整路径（例如 D:\Zime）」，非完整路径不采纳、打印说明后重新询问；管道/重定向没有后续输入时按当前目录继续。
- **`/D` 接受相对路径**：`/S "/D=rel_dir"` 曾装到当前目录下的 `rel_dir`。现在 `/D`/`--dir` 不是绝对路径直接报错「安装目录需要完整的绝对路径…」并以 rc=2 退出；卸载端遇到非完整路径的 `/D` 打印提示并忽略，按自身所在目录处理。
- **覆盖安装残留 `.old_<时间戳>` 让位文件**：`cleanup_old_files` 原只认 `.old` 与 `.old.`，手工部署留下的 `xxx.old_1797557625` 一直清不掉。新增 `is_old_file_name` 识别 `.old` / `.old.` / `.old_<纯数字>` 三种后缀，普通文件（如 `keep_me.old_abc`）不误删；实测覆盖安装清理 2 个残留文件、误命名文件保留。
- **提权重启丢失带空格参数引号**：非管理员时 `relaunch_elevated` 用参数数组以空格直拼，`/D=C:\My Dir\Zime` 会被拆成多个参数。新增 `quote_arg`（MSVC 反斜杠/引号转义规则）与 `join_args`，安装与卸载两条提权路径均改用它。
- **安装器启动的设置界面挂住调用方管道**：交互安装结束时以 `Command::spawn` 起 `zime-settings.exe`，常驻窗口继承控制台/管道句柄，在脚本或 `| tee` 里运行会把调用方一直挂到关闭设置窗口（实测挂 3 分 51 秒）。`zime-reg` 新增 `shell_open`（`ShellExecuteW open`，不继承句柄、不弹黑框），改由 `[6/6]` 调用；实测交互安装 4.1 秒内返回。
- **跨目录覆盖安装不提示旧目录残留**：装到与旧版本不同的目录时，旧目录不会被清理却没有任何提示。`zime-reg` 新增 `installed_dir()` 读取卸载项 `InstallLocation`，安装时用 `same_path` 比较，不同则提示「检测到旧版本在 …，本次装到 …。旧目录不会被自动清理…」（静默模式同样打印）。
- **`--version` 未实现**：传入 `--version` 曾会直接进入安装流程。现在 `--version`/`-V` 打印版本号（`V1.2.9`）并以 rc=0 退出。

### 测试

- 新增 `tools/daily_use_test.py`：用 `SendInput` 真实键盘注入模拟 70 个日常输入场景（基础输入、编辑改错、选词翻页、标点、中英切换、全局热键、双拼、候选窗与鼠标点击、Emoji/符号/模糊音、整句）并回读 Win11 记事本断言，外加 13 项引擎快检（首选词与 `shi` 跨页查重）。修复后全量 **70/70**、引擎快检 **13/13**；`cargo test --workspace` 全部通过。
- 追加 7 个场景固化第二轮体检发现的问题（分类 `compose` 新增，`punct`/`english` 补充）：组合中 Shift+1..0 标点、组合中撇号分隔符、中文模式直打英文词首选、数字后冒号/逗号保持半角、清空后连按引号/单引号、引号闭合后开新一对。修复前 7 项全部失败（即问题复现条件），修复后全量 **77/77** + 引擎快检 **13/13**；`cargo test --workspace` 全过；`tools/regress.py` 279 项 271 PASS（8 项失败为既有词库条数/候选截图漂移，非本批改动）。
- 新增候选精准度大批量测试（分类 `accuracy`，场景 77→87）：从 rime-ice `base.dict.yaml` 按权重取两字词前 300 条、三字及以上词前 200 条（跳过次高权重 ≥ 最高 0.9 的歧义拼写），经 `CAND` 断言——两字词首选 ≥ 98%、前 3 ≥ 99.5%；三字以上首选 ≥ 99%；超长组合拼写（`youxianzerengongsi` 等 3 组）首选为完整词；10 组高频拼写防非精确候选（`moshi` 等）；23 个常用多音节词首选；12 组同音词常用度顺序；15 个单音节高频字首选；30 组多音节拼写首页前 4 位仅汉字词；30 组首页 7 项无重复。修复前基线 7/10 通过、3 失败（三字以上 196/200 < 99%、超长短语、非精确候选 10 项全错）；修复后 `accuracy` 10/10、全量 **87/87 + 引擎快检 13/13**、`cargo test --workspace` 全过；`tools/regress.py` 279 项 271 PASS / 8 FAIL（6 项用户词条数基线 247→250 漂移 + `cand_light`/`cand_dark` 截图漂移 4.21/3.93，均属既有漂移类别）。同时修正一条旧用例错误期望：`fang'an` 首选应为 `方案`（补 `dang'an → 档案` 保持校验）。
- **安装包实测**（V1.2.9 重打包后）：交互输入 `y` 被拒并重新询问、空行装到默认目录；`/S "/D=rel_dir"` 报错 rc=2、未建目录；`/S "/D=E:\test\tmp\zime custom2"`（带空格的自定义目录）安装成功并提示旧版本位于 `C:\Program Files\Zime`；覆盖安装清理 2 个 `.old` 让位文件且不删 `keep_me.old_abc`；交互卸载移入回收站、注册表卸载项/快捷方式/自启项清空；干净安装后 `HELLO 5 → OK 5 zime-server-1.2.9`、首次输入 `nihao` → `你好`，`daily_use_test.py` 全量 **87/87 + 13/13**，`cargo test --workspace` 全过（新增 `quote_arg`/`same_path`/`is_old_file_name` 3 项单测）。期间发现测试夹具对 Win11 记事本响应延迟敏感：同一构建前 3 次运行出现随机 FAIL（文字滞后、热键切换未生效、记事本启动超时），清理残留记事本进程后第 4 次 87/87，属测试时序问题待后续加固。

## [V1.2.8] — 2026-12-17

版本号 `1.2.7 → 1.2.8`；安装包 `dist\Zime-1.2.8-setup.exe`（64,378,739 B，SHA-256 `43130ebacdd28fd0cf5156a05787ba3e5456aa5b78a2749faa3e65afea46aba9`）。本版含素笺皮肤 / 候选窗三形态 / 语音输入胶囊，以及用户反馈的 7 项输入体验修复。

### 新增

- **语音输入胶囊**（`zime-server/src/capsule.rs`，豆包输入法风格）：开启语音输入后屏幕下方居中弹出黑色圆角胶囊（128×34 逻辑像素、距工作区底 14px、按 `GetDpiForWindow/96` 缩放、定位到前台窗口所在显示器 `rcWork`），内含 19 根点状竖线；静音为小圆点，说话时按实时电平拉高起伏，颜色自青 `(54,216,206)` 渐变至蓝紫 `(96,108,255)`。三条入口均触发——状态栏麦克风按钮、hotkey toggle（再按关闭）、hotkey hold（按住说话，松手提交），以及 `Esc` 取消——均在 `voice::start()` / `stop()` 中统一 `capsule::show()` / `hide()`。采集回调每帧以 RMS 经 `level_from_rms = (rms*4.5).clamp(0,1).powf(0.65)` 驱动电平（起音 35 ms / 回落 160 ms 平滑，`set_level` 线程安全）。实现为独立顶层窗口线程 `ZimeVoiceCapsule`：`WS_POPUP` + `WS_EX_LAYERED|TRANSPARENT|NOACTIVATE|TOOLWINDOW|TOPMOST`（点击穿透、不抢焦点），`CreateDIBSection` 预乘 BGRA + SDF 圆角解析抗锯齿，`UpdateLayeredWindow` 合成，`SetTimer(16ms)` 60fps 动画，隐藏即停表。新增单测 7 项（DPI 缩放、电平映射、静音底色与渐变、电平越高竖线越高、波形随时间变化、高 DPI 不出界、缓冲区复用）。

- **默认皮肤「素笺 SuJian」**（替换原微信式品牌蓝皮肤）：语义 token 重写 `theme.rs`——亮色纸白表面 + 墨色字、暗色暖墨 `#1B1B19` + 纸白字 `#F3F1EC`；唯一强调色朱砂（亮 `#C2462C` / 暗 `#EC6A4C`），只用于输入光标、组字串下划线、选中候选的序号与词下 2px 批注线、状态栏激活键；悬停为墨色 5%、按下为墨色 9% 的叠层；选中不铺底色，只靠朱砂序号 + 字重加粗 + 批注线；次级 / 弱化文字由表面与墨色按 68% / 60% 派生。自定义 `cand_bg` / `cand_text` 时自动按同规则派生整套配色。
- **候选项四态**（`window.rs`）：悬停 / 按下（`SetCapture` 捕获，移出即取消）/ 选中 / 焦点（窗口获焦时选中项外绘 2px 朱砂圆角焦点环）；组字串光标改为 1.2×12 朱砂细竖条，约 1 秒周期闪烁（530ms 定时器）。
- **无候选态与出现动效**（`window.rs`）：候选为空时不再静默收起，而是照常弹窗并在候选区显示 13px `ink-3` 提示「无候选，回车可上屏拼音」（双行 / 单行 / 面板 / 竖排均适配，拼音串与光标照常显示，面板不显示翻页器）；候选窗由隐藏转为显示时 120ms 内自下上移 4px 并淡入（`WS_EX_LAYERED` + 15ms 定时器，ease-out），首帧不闪白，隐藏时复位不透明度。设计稿中的「加载中骨架条」未接入：候选由服务端同步返回，协议里没有进行中状态，实际不会出现加载阶段。
- **候选窗三种形态**（默认双行）：`config.ini` 新增 `cand_style=double|single|panel`（默认 `double`）与 `single_py=1|0`（默认 `1`，仅单行形态生效）。`double` 双行（上行组字串 + 光标 + 页码，下行候选）；`single` 单行（行首组字串 + 1×14 分隔线 + 候选 + 右端「更多」按钮，字号较窄时右上角可展开/收起；`single_py=0` 时隐藏拼音与光标）；`panel` 展开面板（固定宽 392，5 列网格，底栏组字串 + `‹ 页码 ›` 翻页，禁用按钮弱化）。竖排候选固定单列。
- **命名管道协议**：新增 `SEL <idx>`（`OK`）把选中项同步到候选窗焦点环；`SET cand_style` / `SET single_py`（非法值 `ERR cand_style` / `ERR single_py`，`single_py` 规范化为 `0` / `1`）；`CONF` 与 `zime-settings --check` 输出新增 `cand_style=`、`single_py=`。
- **键盘选词**（`zime-tsf-probe`）：`←` `→` `Tab` 在当前页候选间切换选中并通过 `SEL` 同步候选窗，`空格` / `回车` 上屏当前选中项（默认第一候选）。
- **设置界面「外观」页**（iced）：新增「候选窗口」分组——候选窗形态下拉（双行 · 默认 / 单行 · 紧凑 / 展开面板）、单行形态下的「单行时在行首显示拼音」勾选与说明、候选排列、每页候选数、字号、字重；「颜色」分组——候选背景色、候选文字色、强调色（默认朱砂，含浅 / 深朱砂预设）。顶部实时预览按素笺重绘，随形态、单行拼音开关、字号、字重与颜色实时变化。整页配色切换为素笺（纸白 / 暖墨、朱砂强调、焦点环），「首选字背景色」文案改为「强调色」。
- **状态栏重绘**（`bar.rs`）：左侧改为「中 / 英」文字开关（激活态朱砂），其后半 / 全、标点、简繁文字开关与 1×14 分隔线，右侧麦克风与设置齿轮矢量图标；按钮高 28 圆角 8，窗口高 36。
- **回归脚本** `tools/regress.py`：`proto` 段新增 `SET cand_style`（合法三值 / 非法值不改配置）、`SET single_py` 断言；`check` / `conf` 字段一致性增 `cand_style=`、`single_py=`；`ui` 段固定外观时显式复位 `cand_style double`、`single_py 1`。

### 修改

- 设置「外观」页主题说明与预设名称改为素笺文案；`CAND_HL_OPTS` 默认项改名「默认（朱砂）」，补充 `#C2462C` / `#EC6A4C`。
- 设置「快捷键」页帮助补充 `← → / Tab` 切换选中、`空格 / 回车` 上屏选中。
- 候选窗度量按素笺重排：宽 288–452、内边距 `8/10/6/12`、圆角 12、候选项高 32 圆角 8、序号 11px、词 15px、拼音 13px、页码等宽 10.5px、单行高 44、状态栏按钮字 12.5px。
- `gfx.rs` 新增 `argb_a`（渐隐叠层用）；修复竖排候选词宽按 DC 当前字体量宽被截成省略号的问题（`item_width` 改为显式传入词字体）。
- `theme.rs` 单测更新为素笺 token 断言，新增 `cand_style_roundtrip` 等，共 6 项。
- **候选置顶钉子重绘**（`window.rs` `draw_pin`）：由实心大块改为 11×12 细线描边图钉（扁圆角胶囊钉帽 + 上宽下窄梯形钉身 + 短针尖，1.15px 描边），颜色改中性墨色（未选中 `ink3`、选中 `ink2`），不再用朱砂也不再铺实心块；面板网格内不绘制；占位 `PIN_W=13` / `PIN_GAP=3` 不变。

### 修复

- **点击状态栏麦克风误报「请先在文本输入框里点一下、激活 Zime」**：根因是服务端 `voice_sink()` 只读 `VOICE_SINK` 缓存——服务未启动时探针的 `SINK` 注册会丢失（`resp=None`），或缓存停留在旧宿主进程的句柄上，`voice::start()` 判 `sink==0` / `!sink_ok(sink)` 失败后 `toggle()` 弹出该引导文案，即便光标实际就在输入框中。修复：
  - `zime-server/src/main.rs`：`voice_sink()` 先校验缓存句柄的进程是否仍为前台窗口进程；否则枚举全部 message-only 的 `ZimeProbeSink` 窗口，按进程号匹配前台窗口，候选按「同线程 3 > 激活输入线程 2 > 同进程 1」择优，回写缓存并记 `VOICE sink resolve hwnd=… pid=… tid=… score=…`；`voice_send_cmd` 改用动态解析。
  - `zime-tsf-probe/src/lib.rs`：`Activate` 后台线程注册 `SINK` 增加最多 12 次 ×150ms 重试（服务刚拉起 / 重启时不再注册丢失）。

- **数字后按句号仍上屏「。」**：`zime-tsf-probe` 新增 `char_before_caret`（读光标前一个字符），`InsertPunct.dot` 为真且前一字符是 ASCII 数字时直接上屏英文 `.`，不再交给 Rime 中文标点；中文句末标点、英文模式行为不变。
- **长串拼音按回车上了首选词**：`VK_RETURN` 改为 `Action::Commit(host.spelling)`，有组合 / 无候选时都把当前拼音原样（英文）上屏，不再输出候选栏第一个词；记事本实测输入 `nihao` 回车 → 文档 `nihao`。
- **纠错矫枉过正**：`zime-server/src/correct.rs` 改为先按拼音音节表校验拼写——`jiucuo` / `caijian` / `yinhao` / `kuohao` / `duicheng` / `shejigao` / `huxian` / `anni` 等合法拼音直接放行，不再被模糊「纠」成 举措 / 财经 / 一号；仅对非法拼写（`baiidu` → 百度、`shejih` → 设计、`zhuangtail` → 状态）纠错。新增 `syllable_count` 与单测 `valid_pinyin_never_corrected` / `invalid_pinyin_typo_still_corrected`。
- **词库里有词却先显示单字**：`rank_items` 新增词/字层级（按 `syllable_count` 判定）：多音节拼写时完整覆盖音节的词 > 不足音节的词 > 单字，同层级内才按选词次数/引擎顺序；`anniu` 不再把「按」排在最前（现为「按钮」等词在前），`shurufa` 仍「输入法」优先。
- **对称符号自动配对与光标居中**（设置项 `sym_mid`，默认开）：新增 `symbols::pair_complete`；服务端 `PUNCT` 在 `sym_mid` 开启时把左半符号补全成对（`（`→`（）`、`【`→`【】`、`“`→`“”`、`《`→`《》`、`(`→`()`、`"`→`""` 等）并回 `TEXT <hex> MID 1`；探针 `InsertPunct` 插入后把光标移到两符号中间，随后输入右半符号且光标后已是该右符号时跳过不重复插入（`skip over`）；探针新增 Shift+9 / Shift+0 圆括号键识别（`punct_keysym` 映射 `(` `)`）。`SET sym_mid 0|1`、`CONF` / `zime-settings --check` 输出 `sym_mid=`；设置「常用」页新增「符号输入」卡片：输入括号、引号等对称符号时自动补全另一半并把光标停在中间（关闭则只输入单个符号）。
- **按语音快捷键 / 状态栏麦克风没反应**：`voice.rs` 根因修复——① 闲置自动释放引擎 300s → 24h 常驻，服务启动即后台 `spawn_warmup()` 预热流式模型（避免首次按键同步加载 ~4s）；② `toggle()` 改为立即展示反馈（显示胶囊 + 状态栏麦克风高亮），后台线程加载 / 启动，启动中再按一次即取消（`START_CANCEL`）；③ hold 模式松键早于启动完成时取消并不提交空草稿；④ 启动失败或全程无有效音频时 `alert` 明确提示（含「没有检测到麦克风声音，请检查系统默认麦克风…」）；⑤ 日志新增 `VOICE warmup ready/skip`、`VOICE audio frames=… dur_ms=… peak_rms=…`。
- **点状态栏齿轮弹出设置界面太慢**：`zime-settings` 启动改为异步——首帧不再同步做管道探测 / 语音包 / 词库 / 更新地址 9 次请求（原每次新开命名管道往返），改为 `Task::perform(fetch_boot_responses)` 首帧后单连接批量拉取再回填 `Message::Booted`；`open_settings()` 先 `FindWindowW("Zime 设置")`，已打开则还原置前不再重复冷启进程。实测弹出耗时 ~2223 ms → ~350 ms。
- **候选窗四角灰色弧形线 + 页码费解**：根因是 GDI+ 自绘 1px 抗锯齿描边（`border=(237,237,236)`）叠在 Win11 DWM 系统圆角之外，重绘后露出灰弧；Win11 改用 `DWMWA_BORDER_COLOR`（属性 34，`COLORREF 0x00BBGGRR`）由 DWM 统一画圆角与描边，仅老系统保留 `SetWindowRgn` + 自绘边框（`paint` 只在 `!DWM_ROUND` 时画边框）；状态栏同步改 `round_window(h, None)`。页码由 `1` 改为 `-1-`（`window.rs` `page_text`）。

### 验证

- 语音胶囊：`cargo test -p zime-server` 36 passed（语音胶囊 7 项）；release 构建含 `capsule.rs` 的终版 `zime-server.exe` 部署到 `C:\Program Files\Zime`；`target/step7_capsule.py` 56/56 PASS（状态栏点击 / hotkey toggle / hotkey hold 三入口：尺寸 128×34、水平居中、底边距 14、`ex=0x080800A8`、静音 `hmax=4` → 说话峰值 18–22 且高度档 ≥3 个、亮度峰值 > 静音 1.5 倍、前台窗口不失焦、日志含 `CAPSULE show/hide`、结束后胶囊隐藏）；`target/step5_mic.py` 46/46 PASS（更新为素笺 217×36 几何与当前模型输出）；`tools/regress.py` 261/272（11 项 FAIL 均为环境漂移：用户词库条数 80→108 的 `词库`/`DICTSYNC`/`DICTINFO`/`DICTEXPORT`/`TSV`/`DICTIMPORT` 6 项，及依赖词库与语音模型列表状态的 4 张设置页截图 + `cand_light/cand_dark` 基线误差，与胶囊无关，未重录基线）。
- `cargo build --release -p zime-server -p zime-settings -p zime-tsf-probe` 通过；`cargo test -p zime-server` 29 项通过（含 `theme` 6 项）；`zime-settings` 0 警告。
- 隔离环境实机验证（测试 `LOCALAPPDATA` + 测试 rime 目录，未污染真实安装与用户配置）：双行亮 / 暗、单行亮（有 / 无拼音）、展开面板亮 / 暗、状态栏亮 / 暗、悬停 / 按下 / 焦点环 / `SEL` 移动选中、设置界面外观页亮 / 暗。
- 部署到 `C:\Program Files\Zime`（旧文件备份为 `.old_*`）后 `tools/regress.py --update-baseline` 重录 18 张 UI 基线，再全量 `tools/regress.py`：**272 项全部通过（PASS 272 / FAIL 0）**；新截图同步到 `docs/screenshots/`（候选窗、状态栏、设置界面 7 个浅色标签页与深色外观页）。
- 框选截图遮罩强调色 `shot.rs` `ACCENT` 由品牌蓝改为朱砂 `(236,106,76)`（压暗遮罩上更醒目）。
- 隔离测试环境实测空候选态（Light/Dark、双行 288×70、单行 288×44、面板 392×80）与出现动效（窗口从 y+4 经约 100ms 归位），桌面实拍确认圆角与投影正常。
- 语音 sink 修复：隔离环境用假前台进程 + `ZimeProbeSink` 窗口实测服务日志出现 `VOICE sink resolve hwnd=… pid=… tid=… score=3`，`VOICE ping` 返回 `ERR timeout`（不再走 `nosink` 弹窗分支）；改动后重新 release 构建并部署 `zime-server.exe` / `zime_tsf_probe.dll`（旧文件 `.old_*` 备份），重启真实服务 `HELLO 5 → OK 5 zime-server-1.2.7`，全量 `tools/regress.py` **272 PASS / 0 FAIL**，`cargo test -p zime-server` 29 passed。置顶钉子改动在隔离环境（`pinned.tsv` 写入 `你好 / 拟好`）放大 4 倍截图确认小巧不抢眼，不影响无置顶环境的 18 张 UI 基线。注：`zime_tsf_probe.dll` 已更新的部分需宿主应用重新加载（重启应用或重新切换输入法）后生效。
- **1.2.8 输入体验修复验证**：
  - `cargo test --workspace` 全通过（`zime-server` 40、`zime-voice` 17、`zime-settings` 5、`zime-reg` 2、`zime-bench` 2；新增单测：合法拼音不纠错 / 非法拼写仍纠错 / `pair_complete` / `syllable_count`）。
  - 记事本实机 TSF 路径：`12.` → `12.`（日志 `punct vk=0xBE ks=0x2E`、`InsertPunct "。" dot=true … final="."`）；`nihao`+回车 → 文档 `nihao`（`Enter commit spelling="nihao"`）；`(` → `（）` 且 `InsertPunct "（）" mid=true`，再按 `)` 日志 `skip over '）'` 不重复；`"` → `“”` 且再按 `"` `skip over '”'`；`SET sym_mid 0` 后 `(` → 单个 `（`。
  - 候选协议：`CAND jiucuo` 首选「纠错」、`caijian` 首选「裁剪」、`shurufa` 首选「输入法」、`anniu` 词候选排在单字「按」之前（不再首显示「按」）、`yinhao` 不再出现「一号」（「引号」回到候选）；`PUNCT 40` 在 `sym_mid=1` 回 `TEXT <hex(（）)> MID 1`、`sym_mid=0` 回单个 `TEXT <hex(（)>`。
  - 设置界面弹出耗时：旧版 `zime-settings.exe` 实测 ~2223 ms，新版 ~350 ms（4 次 347–354 ms）；`zime-settings --check` 含 `sym_mid=1` 且与 `CONF` 一致；「常用」页新增「符号输入」卡片。
  - 真实桌面截屏（浅 / 深色）：候选窗圆角由 DWM 绘制，四角无灰色弧形残留；页码显示 `-1-`。
  - 语音回归：`target/step5_mic.py` 46/46 PASS、`target/step7_capsule.py` 56/56 PASS（`start_voice_server.py` loopback 隔离服务：状态栏麦克风 / 热键 toggle / hold 三入口录音、草稿滚动、定稿上屏、胶囊显示隐藏与波形起伏）；本机默认录音端点无声时日志出现 `VOICE no mic signal peak_rms=…` 并弹窗提示检查麦克风。
  - 回归套件：`tools/regress.py` 新增 `sym_mid` 字段 / `PUNCT` 断言 / `SET sym_mid` 往返 / `emoji` 还原，全量 **279 项 PASS / 0 FAIL**（18 张 UI 基线已按 1.2.8 重录）。
  - 出包 `python tools\pack.py` → `dist\Zime-1.2.8-setup.exe`（64,378,739 B，SHA-256 `43130ebacdd28fd0cf5156a05787ba3e5456aa5b78a2749faa3e65afea46aba9`）；部署到 `C:\Program Files\Zime` 后 `HELLO 5 → OK 5 zime-server-1.2.8`、`PING → PONG`；GitHub `main` 推送与 Release `v1.2.8` 见下。

## [V1.2.7] — 2026-12-16

版本号 `1.2.6 → 1.2.7`；安装包 `dist\Zime-1.2.7-setup.exe`（64,326,811 B，SHA-256 `fcbf1cc639f56d8727f9edcc736c21ab5cecb94382616bad13da5bd3f4e3c3a0`）；开源首发，仓库 <https://github.com/izyw/zime>。

### 修改

- **在线更新与语音包默认源改为 GitHub Releases**：`zime-server` 内置默认地址改指向公开仓库（无需账号、不含任何凭据）：`DEFAULT_UPDATE_URL = https://github.com/izyw/zime/releases/latest/download/manifest.txt`（每次发版把 `manifest.txt` 与安装包作为同一 Release 的附件，`latest/download/` 恒指向最新正式版）、`DEFAULT_VPACK_URL = https://github.com/izyw/zime/releases/download/voicepack-2026-06-05/Zime-voicepack-streaming-2026-06-05.zip`、`VPACK_DIR_URL` 为同前缀目录；仍可用 `config.ini` 的 `update_url=` / `vpack_url` 覆盖为自建镜像。网盘源与回退本轮暂不接入（后续可再作为备选）。
- **移除内嵌网盘账号密码**：1.2.6 及更早版本编译进二进制的 WebDAV 地址含明文账号密码，已从源码全部删除；已释出的旧安装包仍含旧凭据，网盘密码须更换、旧共享须清理。
- **下载策略改为「直连优先，失败回退系统代理」+ 断点续传与自动重试**：`cloud.rs` `http_get_to_file` 两阶段循环——直连（`NO_PROXY`，连接超时 8 s，最多 3 次；收到非 200 明确响应直接报错不换代理）→ 系统自动代理（`AUTOMATIC_PROXY`，连接超时 20 s，最多 6 次）。每次断流/出错后按已落盘字节发 `Range: bytes=<offset>-` 续传（206 追加写、200 自动从头覆盖、HTTP 416 丢弃残片重试），按 `Content-Length` 判定是否读满，连续两次无新增字节才放弃。兼容直连 GitHub 不通但系统代理可用的网络，并解决慢速代理中途断开导致整包下载失败的问题。
- **设置「更新」页文案**：改为指向项目 GitHub Releases（公开仓库、无需账号），并提示可在 `config.ini` 用 `update_url=` 改成镜像地址。
- **新增单测** `default_sources_are_public_github_without_credentials`：三个默认地址须为 `https://github.com/izyw/zime/releases/…` 且不含 `@`（无内嵌凭据）。

### 测试与出包

- `cargo test`：zime-server 28、zime-voice 16、zime-settings 5 全通过。
- 出包 `python tools\pack.py`：release 构建 → `dist\Zime-1.2.7-setup.exe`（64,326,811 B，SHA-256 见上，含下载续传修复的终版）；核对 `zime-server.exe` 内含 GitHub 默认源且不含旧网盘域名。
- 实机部署 → `HELLO 5 → OK 5 zime-server-1.2.7`；全量重录 18 张 UI 基线后 `tools\regress.py` 全量通过（详见 memory）。
- GitHub 仓库首次推送（`main` 分支）与 Releases：`v1.2.7`（`Zime-1.2.7-setup.exe` + `manifest.txt`）、`voicepack-2026-06-05`（`Zime-voicepack-streaming-2026-06-05.zip`）；实机验证 `UPDATECHECK`/`UPDATEURL` 走 GitHub 与下载回退。

## [V1.2.6] — 2026-12-16

版本号 `1.2.5 → 1.2.6`；安装包 `dist\Zime-1.2.6-setup.exe`（64,322,888 B，SHA-256 `aa136139f1517d9ef4edc3345429d0351af9257fee0fecba7982a96608012a88`）。

### 新增

- **在线更新（设置 → 更新）**：设置界面新增第 7 个标签页「更新」，显示当前版本、更新源（账号密码脱敏为 `https://***@…`）、「检查更新」；发现新版时展示版本号、安装包大小与 SHA-256、清单 `notes` 更新说明，以及「下载更新（N MB）→ 安装更新并重启服务 → 重新打开设置」全流程。
  - 更新源：发布端清单 `manifest.txt`（V1.2.6 时托管于网盘 WebDAV；V1.2.7 起默认改为 GitHub Releases，见上；编译期默认 `DEFAULT_UPDATE_URL`，可在 `config.ini` 用 `update_url=` 覆盖）；清单为 `key=value` 文本（UTF-8，`#` 注释）：`version=`、`file=`（仅文件名，与清单同目录）、可选 `url=`（http/https 完整地址覆盖）、`sha256=`（64 位 hex）、`size=`（字节）、`notes=`（可重复多行）；版本按 `.` 分段数值比较，`-` 后预发布段忽略。
  - 服务端：后台线程下载到 `%LOCALAPPDATA%\Zime\update\<file>`，核对清单大小与 SHA-256；`UPDATEINSTALL` 再次校验后 `ShellExecuteW runas` 启动安装包 `/S /UPDATE`。
  - 安装器：新增 `/UPDATE`（或 `--update`）模式——静默覆盖安装完成后直接拉起新版 `zime-server.exe`（不再停在停止态）。
  - 协议 v5：`UPDATEURL`、`UPDATECHECK`、`UPDATEDOWNLOAD`、`UPDATESTATUS`、`UPDATEINSTALL`、`SET update_url <hex|->`；`CONF` 末尾新增 `update_url=<hex|->`。
  - 设置界面：`ZIME_SETTINGS_TAB` 新增 `update`；`--check` 输出末尾新增 `update_url=`（脱敏）；「关于」页说明指向「更新」页。
- **单档语音包 X-ASR 480ms**：`VPACK_TIERS` 由三档（轻量/均衡/整句精修）改为单档 `xasr`（`Zime-voicepack-streaming-2026-06-05.zip`，131,685,241 B；V1.2.6 时默认指向网盘，V1.2.7 起改为 GitHub Releases `voicepack-2026-06-05`）；设置「语音」页改为单张 X-ASR 流式高精度模型卡片；`voice.rs` 默认模型改 X-ASR，`refine_enabled()` 仅显式选用精修模型才启用；语音包下载/更新下载统一走直连（见下；V1.2.7 起直连失败自动回退系统代理）。
- **连续大写缩写合并**：`lang.rs` 新增 `collapse_spaced_letters`，只合并前后不紧邻字母/数字的独立单字母大写链（`P P T → PPT`、`A P I → API`），不误并 `MEETING ROOM` 等普通英文词。

### 修改

- **下载改直连**：`cloud.rs` `http_get_to_file` 由 `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` 改为 `NO_PROXY`，不再随系统代理（实测本机代理路径 ~85 KB/s，直连 2.1–2.4 MB/s，快约 24 倍）：64.3 MB 安装包 30.0 s 下完、131.7 MB 语音包 59.2 s 下完并导入成功。`http_post`（云端识别接口）保持原代理行为。（V1.2.7 起改为「直连优先、失败回退系统代理」。）

### 修复

- **X-ASR 句尾丢字**：流式解码结束前先补 600 ms 静音再 flush（`Stream::finish`），100 条基准 CER 3.67% → 0.64%（低于精修 0.78%），松手定稿平均 33.8 ms（归档 `output\voice\bench-xasr480-finishpad-fast.json`）。
- **大写缩写误并**：修正 `collapse_spaced_letters` 只认独立单字母大写，不再把英文短语并成一个词。

### 测试与出包

- `cargo test`：zime-voice 16、zime-server 27（含 `update_manifest_parse` / `update_version_compare` / `update_download_url_resolve`）、zime-settings 5 全通过。
- 协议端到端（旧版 1.2.5 服务 → 网盘 1.2.6 清单）：`UPDATECHECK → OK updatecheck 1 latest=1.2.6 size=64322888 sha256=…`、`UPDATEDOWNLOAD` 30.0 s 完成（2.09 MB/s）、`UPDATESTATUS` code=2 且本地文件 SHA-256 与清单一致、`SET update_url` 非 http(s) 拒绝/清空回默认；`VPACKDOWNLOAD` 131,685,241 B 59.2 s、导入 `x-asr-480ms-streaming-…-2026-06-05` 并成为当前选用。
- 安装器 `/S /UPDATE`：`DisplayVersion=1.2.6`、`HELLO 5 → OK 5 zime-server-1.2.6`、服务自动拉起；设置界面「更新」页实拍 8 态（初始/检查中/已是最新/发现新版/下载中/下载完成/正在安装/安装后）并重录浅/深色基线；`tools\regress.py` 适配后全量 **258/258 PASS**（含 18 张 UI 截图基线）。

## [V1.2.5] — 2026-12-16

版本号 `1.2.4 → 1.2.5`；安装包 `dist\Zime-1.2.5-setup.exe`。

### 新增

- **动态词频**：每次整词上屏记一次选词次数（`%LOCALAPPDATA%\Zime\userfreq.tsv`，只记纯汉字词，追加写），候选首页按使用次数降序重排（用得越多越靠前）；同时兼容读取 Rime 用户词库快照里各词的 commits，老用户已有记录直接生效。
- **候选右键菜单**：候选窗右键任一候选弹出菜单——「置顶该词 / 取消置顶」「加入到自定义词库（仅未加入可选）/ 删除出自定义词库（仅已加入可选）」；置顶词排在首位并在序号与词之间画钉子图标；自定义词常驻该拼写候选、插在已有置顶词之后（保持 置顶 > 自定义 > 词频 > 原顺序）。落盘 `pinned.tsv` / `custom_words.tsv`。首页显示位置与 `COMMIT` 下标一一对应（`LAST_PAGE` 槽位表，翻页/注入/符号均不错位）。
- **三档语音包下载与选用**：`VPACKTIERS` 返回轻量极速（`streaming-zipformer-zh-14M-2023-02-23`，约 20.2 MB）、均衡流式（`streaming-zipformer-zh-int8-2025-06-30`，约 130.5 MB，已装默认）、整句精修（`sense-voice-zh-en-ja-ko-yue-int8-2025-09-09`，约 156.6 MB）三档及直链、大小、说明；`SET voice_stream|voice_refine <模型 id|->` 校验已安装后生效（非法 `ERR voice_model`），语音页按档位卡片列出「下载 / 选用 / 使用中」，已装模型可单独选用。
- **状态栏重绘（微信输入法风格）**：白底圆角胶囊、品牌蓝 Z 标 + 四枚线性开关（中/半/。，/简）横排、无分隔线；关闭态中性灰字灰图标，开启态品牌蓝字/图标；悬停浅灰胶囊底；麦克风同款（语音中淡品牌蓝底 + 品牌蓝图标）。

### 修改

- **模糊音简化**：设置页由 16 项单向细项改为 8 个对称项（`zh=z`、`ch=c`、`sh=s`、`n=l`、`f=h`、`an=ang`、`en=eng`、`in=ing`），勾一次两个方向同时生效；旧配置（单向细项与 zcs/nl/fh/ng 旧档位）自动映射兼容。
- **用户词条列表防拖长**：默认只显示最近 12 条，可「展开全部（N 条）/ 收起」；单页最多读取 300 条，超出提示用「导出 TSV…」查看全部；词库页其余交互（删除 / 导入 / 导出 / 同步 / 清空）不变。

### 测试与出包

- `cargo test -p zime-server -p zime-settings -p zime-voice`：24 + 5 + 15 通过；`tools/regress.py --no-ui` 237/237；`--only ui` 16/16（重录状态栏/候选/语音页基线）。
- 协议实测：三档 `VPACKTIERS` 解析、`SET voice_stream` 非法拒绝/合法生效/复位、提交 4 次后候选前移且 `userfreq.tsv` 记账、置顶 + 自定义词注入与 `COMMIT 0/1` 对齐、其他拼写不受污染。

## [V1.2.4] — 2026-12-16

- **自动纠错**：`baiidu/badiu/baiduu/baiud → 百度`（重复字母折叠 + 相邻对调/删字母后按词频择优，仅全拼 `rime_ice` 生效）。
- **标点全/半角与中英标点**：`PUNCT` 服务端按 `ascii/full/punct` 状态定形（全角转全角、英文/半角透传 ASCII、中文走 Rime 标点映射）。
- **Shift 单击切中英、按住 Shift / CapsLock 直接打大写字母**；`STATUS` 报告当前四开关。

## [V1.2.3] — 2026-12-16

版本号 `1.2.2 → 1.2.3`；安装包 `dist\Zime-1.2.3-setup.exe`（64,226,752 B，约 61.3 MB；载荷 `payload-1.2.3.zip`）；握手 `OK 5 zime-server-1.2.3`。

- 修复：首页候选前 4 位只放汉字/词，符号/数字/表情类候选最早排到第 5 位（含 emoji 开启时引擎自带的 emoji 词条），翻页回首屏与上屏下标同步按同一排布换算。
- 修复：多音节词先选其中一段时保留剩余拼音继续候选（如 telangpu 选「特」后继续输入 langpu，不再吞掉剩余拼音）。
- 修复：zime-server 改为 GUI 子系统，开机自启不再弹出黑色控制台窗口。
- 修复：截图（Ctrl+Alt+A）拖动选框闪烁、选完消失且剪贴板没有图——overlay 吞掉 `WM_ERASEBKGND` 不再每帧擦白、鼠标移动只重画「旧选区 ∪ 新选区」外扩脏矩形、左键按下不再整窗 Invalidate；剪贴板写入 `OpenClipboard` 重试 60×25 ms，`SetClipboardData(CF_DIB)` 后立即 `GetClipboardData` 回读校验（失败写日志 `SHOT clipboard fail: …` 且 `ok=false`）。真实鼠标拖 120×84：剪贴板出现 CF_DIB 40360 B，日志 `SHOT region 120x84 … ok=true`。
- 修复：全角/半角与中文标点失效（只能出英文符号）——探针接管标点键（`; , . / [ ] \ - = ` '` 的按下/Shift 态与小键盘运算符）发 `PUNCT <keysym>`，服务走 librime `punct_translator`（`rime::punct`）按全角开关二次映射回 `TEXT <hex>`，探针用 `ITfInsertAtSelection::InsertTextAtSelection` 上屏；`ascii_punct` 开或英文模式下回 `NONE` 让原键透传；组合中按标点先提交首候选再附标点。协议层实测 `ascii/full/punct` 8 种组合语义正确。
- 修复：状态栏麦克风点击无反应——启动失败改为弹系统提示框（`MessageBoxW`，按原因给「还没有安装离线语音包…」「请先点一下文本输入框激活 Zime…」等文案），不再只写日志。
- 修复：状态栏开关开启态原为实心深色胶囊压白字，改为淡品牌底（品牌蓝与白 78%/88% 混合）+ 品牌蓝字/图标；候选窗字体质量 `ANTIALIASED_QUALITY → CLEARTYPE_QUALITY`，候选字不再发虚。
- 增强：词库——内置 `cn_dicts/zime_extra.dict.yaml`（211 词，自动注音）+ `cn_dicts/zime_extra_pin.dict.yaml`（5 词手写注音：拜登/哪吒/单依纯/钟睒睒/转化率），`rime_ice.dict.yaml` 的 `import_tables` 置顶（权重 30–80 万）：时政人物、科技 AI/新能源、影视游戏体育、热词品牌、政策经济、商业新词；生成/安装脚本 `tools\rime_extra\gen_extra.py`。纯英文输入把「整词即该英文」候选提前且把英文候选当词（不再压到第 5 位后）：实测 `chatgpt→ChatGPT`、`aigc→AIGC`、`deepseek→DeepSeek`、`biden→Biden` 均第一位；`baideng→拜登`、`nezha→哪吒`、`shanyichun→单依纯`、`haoyangmao→薅羊毛` 第一位。
- 新增：语音包下载——设置「语音」页主按钮改「下载语音包…」（原「导入语音包…」保留为「从本地文件安装…」兜底）：`zime-voice::cloud::http_get_to_file`（WinHTTP GET 流式写盘、自动跟随 3xx 重定向、30 s / 60 s 超时）；协议 `VPACKURL`（地址 = config.ini `vpack_url` 或编译期 `DEFAULT_VPACK_URL`）、`VPACKDOWNLOAD <hex url>`（后台线程下载到 `%LOCALAPPDATA%\Zime\voice\downloads\` → `import_pack` 校验安装 → 删临时包）、`VPACKSTATUS`（`0 空闲/1 下载中/2 完成/3 失败` + 已下载字节 + 提示）；设置页每 400 ms 轮询显示「正在下载语音包… N MB」并完成后刷新列表。本地 HTTP 端到端实测 21 MB 流式包：下载 → SHA-256 校验 → 安装 `streaming-zipformer-zh-14M-2023-02-23` 成功。`DEFAULT_VPACK_URL` 目前留空（待用户网盘链接），未配置时按钮提示改从本地 zip 安装。
- 测试与文档（V1.2.3 出包）：`cargo test`（zime-server 21 + zime-settings 5 + zime-voice 14）通过；`tools/regress.py` 非 UI 236/236、UI 16/16（重录 16 张基线：状态栏/候选条外观、字形及语音页文案变化）；`target/step6_dict.py` 39/39（隔离用户目录）；`VPACKDOWNLOAD` 端到端（本地 HTTP 21 MB）通过；静默覆盖安装 `Zime-1.2.3-setup.exe /S` 后 `DisplayVersion=1.2.3`、`HELLO 5 → OK 5 zime-server-1.2.3`、安装版复验回归 236/236 + UI 16/16。

词库二期 + 学习同步（第 14 稿第十三章「用户数据与学习记忆」；D-060）。自定义短语管理本轮未实现（列为后续可选项）。

### 新增

- **用户词库快照处理（纯 Rust，`crates/zime-server/src/dict.rs`，612 行，7 个单测）**：解析 librime 纯文本用户词典快照 `<sync>/<user_id>/<词典>.userdb.txt`（`#@/db_name / db_type / rime_version / tick / user_id` 头 + `编码(音节空格结尾)\t词\tc=次数 d=权重 t=逻辑时钟` 行，`c<0` 为删除标记；字段转义与 librime TextDb 一致）；合并规则同 `UserDbMerger`——同一 (编码, 词) `|commits|` 大者胜、`dee` 与 `tick` 取大；单删写负频标记且绝对值大于现有次数；面向用户的 TSV（表头 `词\t编码\t次数\t权重\t时间`，`#` 注释行，次数 ≤ 0 表示删除）导出/导入（导入按「词 + 编码」合并，次数大者胜、权重与时间取大，重复导入幂等不叠加）；主词库规模从 `rime_ice.dict.yaml` 的 `import_tables` 逐表统计（剥 `#` 注释、只认子表 `.dict.yaml`，实测 **1,873,909** 条）；translator 词典名解析、`installation_id` 读取、快照读写与 mtime。
- **Rime 用户目录迁移到 `%LOCALAPPDATA%\Zime\rime\user`**（`crates/zime-server/src/main.rs`）：不再读写安装目录 `C:\Program Files\Zime\rime\user`（标准用户不可写、多用户共用）；首次启动从 `exe\rime\user` 种子拷贝（跳过 LevelDB `LOCK`，不覆盖已有文件），自动补 `installation.yaml` 的 `installation_id` 并把 `sync_dir` 对齐到 `%LOCALAPPDATA%\Zime\rime\sync`（或配置的 `syncdir`）。隐藏环境变量 `ZIME_RIME_USER` 可覆盖（测试隔离用）。
- **同步子进程 `--sync`**（`crates/zime-server/src/rime.rs`）：`RimeSyncUserData` 在无会话路径下只加载 `deployer` 模块（`modules = ["deployer"]`）即可跑通——读 `installation.yaml` 先跑配置备份，再合并/备份用户词库快照；常驻服务经 `sync_in_child()` 暂停引擎（userdb 是 LevelDB 独占锁）→ 拉起 `zime-server --sync` 子进程（`CREATE_NO_WINDOW`，等待并取退出码）→ 重建引擎、恢复方案与开关。
- **学习开关 `learn`**（默认 `1`）：`SET learn <0|1>` 写受管 patch（关闭时 `translator/enable_user_dict: false`）→ 子进程全量部署（约 5.6 s）→ 重载引擎并恢复方案与开关；部署后校验 `build/<方案>.schema.yaml` 的顶层 `translator:` 段确实带上/去掉了开关（失败回滚配置原值并返回 `ERR learn <hex原因>`）；关闭后新选词不再写入用户词库，已有用户词继续生效。
- **同步目录 `syncdir`**（默认空 = `%LOCALAPPDATA%\Zime\rime\sync`）：`SET syncdir <hex 绝对路径|->`（非空且非绝对路径 → `ERR syncdir absolute` 且不改配置；`-` 恢复默认）；落盘 `config.ini` 并改写 `installation.yaml` 的 `sync_dir`、创建目录；`CONF`、`--check` 与 `DICTINFO` 同步反映。
- **协议扩展（仍为 v5）**：`DICTINFO`（`OK dictinfo main=<n> user=<n> learn=<0|1> lastlearn=<unix秒> lastsync=<unix秒> has_snap=<0|1> path=<hex> sync=<hex> snap=<hex> dict=<id>`）；`DICTWORDS [limit]`（`OK dictwords <total> <shown> <hex词>:<hex编码>:<次数>:<tick> …`，按最近使用排序，默认 200 条、上限 1000）；`DICTDEL <hex词> <hex编码>`（`OK dictdel <剩余条数>` / `ERR dictdel notfound`）；`DICTEXPORT <hex路径>`（先同步再写 TSV，`OK dictexport <条数> <字节数>`）；`DICTIMPORT <hex路径>`（`OK dictimport <新增> <更新> <总数>`）；`DICTCLEAR`（删用户目录 `*.userdb` 与同步目录 `<uid>/*.userdb.txt` 后重建空快照，`OK dictclear <删除文件数> <剩余条数>`）；`DICTSYNC`（`OK dictsync <用户条数>`）；`CONF` 末尾追加 `learn=<0|1> syncdir=<hex|->`；`SET learn`、`SET syncdir`。
- **设置界面第 6 个标签「词库」**（`crates/zime-settings/src/main.rs`，5 → 6 标签：常用 / 外观 / 快捷键 / 语音 / 词库 / 关于）：「词库与学习」卡——用户词典学习勾选（走草稿，点「应用」生效，约 5 秒重编译；说明已有用户词仍生效）、主词库条数（千分位 + 词典库名）、用户词条数、最近学习 / 同步时间（本地时间）、同步目录行（「更改目录…」文件夹选择框 /「恢复默认」，草稿与已保存不同标「（点「应用」后生效）」）、用户目录与快照文件路径；「用户词条」卡——按最近使用前 100 条（词 / 编码 / 用过 N 次 / 删除，操作中按钮禁用）、空态说明、「立即同步」「导入 TSV…」（打开文件框过滤 `*.tsv;*.txt`）「导出 TSV…」（保存框默认 `Zime-用户词库.tsv`）「打开目录」「刷新」、「清空用户词库…」二次确认（确认清空 / 取消），操作结果与失败原因就位显示。标签页进入与「应用」后自动刷新（先 `DICTINFO`，仅当学习时间晚于上次同步才 `DICTSYNC`，再 `DICTWORDS 100`）。`ZIME_SETTINGS_TAB=dict` 内部测试入口；`--check` 追加 `learn=… syncdir=…`。5 个界面单测（千分位、`dictinfo` 解析、`dictwords` 解析、结果文案、本地时间格式化）。
- **设置界面新增文件/文件夹选择**：通用 `pick_open_file`（Open 对话框 + 过滤器）服务于语音包 zip 与词库 TSV；`pick_tsv_save`（Save 对话框，默认扩展名 `tsv`）；`pick_folder`（`FOS_PICKFOLDERS`）选同步目录。

### 修复

- **状态栏切换到其他输入法后仍常驻显示**（`crates/zime-server/src/bar.rs` / `main.rs`、`crates/zime-tsf-probe/src/lib.rs`）：原状态栏是服务启动即 `show_initial()` 常驻置顶窗，没有任何路径感知输入法是否激活。现在探针在 `Activate` / `ITfKeyEventSink::OnSetFocus` 上报 `IMEACTIVE 1 <pid> <tid>`、`Deactivate` 上报 `IMEACTIVE 0 <pid> <tid>`（新增协议命令 `IMEACTIVE`），服务维护激活宿主集合并每 100 ms 按前台窗口进程兜底匹配（`ime_watcher`/`ime_sync_bar`），仅当前台窗口所在进程在激活集合里才显示状态栏；切到其他输入法、其他应用或桌面自动 `SW_HIDE`，切回 Zime 自动 `SW_SHOWNOACTIVATE` 并保持置顶；前台为服务自身窗口（状态栏、候选窗、右键菜单、关于框）时保持原状；热键「显示/隐藏状态栏」仍可手动切换，手动隐藏后切回不自动恢复（`USER_HIDDEN`），启动时默认隐藏。按进程匹配（WinUI/记事本 TSF 激活线程不等于窗口线程，实测探针 tid 与前台窗口 tid 不同但 pid 相同）。
  测试适配：`tools/regress.py` UI 段截图状态栏前按当前前台进程/线程上报 `IMEACTIVE 1`、结束后 `IMEACTIVE 0`；`target/step5_mic.py` 打开记事本后同样上报、`finally` 撤回；新增 `target/bar_ime_test.py` 11 项（默认隐藏、前台/非前台匹配、真实记事本探针激活、Win+Space 切走隐藏与循环切回恢复、Win+D 桌面隐藏、关闭隐藏）。实测：`bar_ime_test.py` 11/11 PASS；另测切到其他输入法应用（无探针事件）时由前台进程匹配在约 0.2 s 内隐藏；`regress.py` 243/243 PASS（`bar_light`/`bar_dark` 截图平均差 0.00）；`step5_mic.py` 46/46 PASS；`step6_dict.py` 39/39 PASS；单测 `zime-server` 21/21。`zime-tsf-probe.dll` 需重启宿主进程（或注销/重启）才在旧进程中生效。

### 测试与文档

- `crates/zime-server` 单测 **21/21 PASS**（含 `dict.rs` 7 项）；`crates/zime-settings` 单测 **5/5 PASS**。
- `tools/regress.py` 扩到 **243 项**（新增 `dict` 段 46 项：`DICTINFO` 字段与规模、`learn` 与 `CONF` 一致、用户/同步目录与快照路径、`DICTWORDS` 头与格式/`limit` 截断、`DICTSYNC` 幂等、`DICTEXPORT` 文件大小与表头/数据行数、`DICTIMPORT` 原样导回幂等、不存在文件/空 TSV/不存在词删除/导出到目录等错误路径、`SET learn 0` 后 build 产物带 `enable_user_dict: false` 且 `COMMIT` 不再学新词、恢复 `learn 1`、`SET syncdir` 相对路径拒绝/绝对路径生效并改写 `installation.yaml`/`-` 恢复默认、`restore()` 还原 `learn` 与 `syncdir`；`CONF`/`--check` 增 `learn=`、`syncdir=`；`ui` 段改为 6 标签循环，UI 基线 16 张含新增 `settings_{dark,light}_dict.bmp`），实跑 **243/243 PASS**（`--no-ui` 227/227）。
- `target/step6_dict.py` 隔离用户目录（`ZIME_RIME_USER`）实机验证 **38/38 PASS**：`DICTINFO`/`DICTWORDS`/`DICTSYNC`/`DICTEXPORT`/`DICTIMPORT`/`DICTDEL`/`DICTCLEAR`、导入词「兹姆测试」候选可见与删除后消失、`SET learn 0`（5.66 s）后 `COMMIT` 不再增长、`SET learn 1` 恢复、`DICTCLEAR` 后 user=0 且主词库「你好」仍可用、默认同步目录恢复。
- `target/ui_dict_test.py` 实机 UI 自动化：设置「词库」页点选学习开关 → 点「应用」→ `config.ini` 的 `learn` 1→0→1 生效；点「立即同步」提示「同步完成：用户词库快照现有 2 条。」。深浅色截图核对布局正常。
- README：六标签「词库」页、`CONF`/`SET learn`/`SET syncdir`、词库命令、用户数据目录、回归项数 243 / 基线 16 张、`--check` 字段、已知边界更新。

## [V1.2.2] — 2026-12-16

状态栏麦克风按钮 + 语音热键双模式：版本号 `1.2.1 → 1.2.2`，安装包 `dist\Zime-1.2.2-setup.exe`（64,091,814 B，约 61.1 MB；载荷 `payload-1.2.2.zip`），握手 `OK 5 zime-server-1.2.2`。

### 新增

- **状态栏麦克风按钮**（`crates/zime-server/src/bar.rs`）：状态栏由 193×38 加宽为 240×38，四枚开关按钮右侧加一条分隔线与麦克风按钮（自绘线条图标：话筒头 + U 形支架 + 底座 + 横线底座；关闭态灰、悬停浅底、录音中品牌蓝实心胶囊白图标）。左键点击切换语音会话——空闲时开始录音、录音中再点结束并提交精修；与热键模式无关始终可用；点它不抢前台焦点（`MA_NOACTIVATE`）。高亮由 `bar::set_voice(bool)` 同步：`voice::start` 成功后点亮、`voice::stop` 收尾（含热键 toggle/hold 开始与结束）时熄灭。
- **语音热键双触发模式**（`voice_mode`，默认 `hold`）：`SET voice_mode hold|toggle`（大小写不敏感，其他值 `ERR voice_mode` 并保持原值），写入 `config.ini`，`CONF` 追加 `voice_mode=<hold|toggle>`，`zime-settings --check` 同步输出。`hold` 保持原行为（按住主键说话、松开提交）；`toggle` 按一下开始、再按一下结束（`voice::toggle()` 另起后台线程执行，热键线程不阻塞）；两种模式都支持按 `Esc` 取消（toggle 由会话监视线程轮询，记 `VOICE toggle cancel by esc`）。
- **设置界面「快捷键」页**：语音输入热键行下方新增「语音模式」下拉（按住说话，松手结束 / 按一下开始，再按一下结束），走既有草稿→应用流程；语音输入行说明同步更新。
- **并发保护**：`voice.rs` 新增 `STARTING` 原子标志与 `StartGuard`，连点麦克风或热键+按钮并发触发时第二个 `start()` 直接返回 `starting`，不会起两路采集。

### 测试与文档

- `tools/regress.py` 扩到 **194 项**（`CONF`/`--check` 增 `voice_mode` 字段；`SET voice_mode` 往返、大小写、非法值拒绝；`restore()` 还原；UI 基线 14 张重录：状态栏 240×38 含麦克风、快捷键页含「语音模式」下拉），实跑 **194/194 PASS**，基线平均差 0.00。
- `target/step5_mic.py` 端到端实测 **46/46 PASS**（测试机 WASAPI 回环 + 模拟 WAV + 记事本宿主）：A 状态栏麦克风按钮点击开始→高亮 `[74,128,237]`→草稿滚动→再点结束（含精修提交）→定稿「我把文件上传到GitHub上了」→按钮恢复、不抢焦点；B `voice_mode=toggle` 热键按一下开始、热键松开期间会话继续、再按一下结束同样定稿；B2 toggle 下 Esc 取消无新增文本；C `hold` 回归（按前重新聚焦记事本并校验前台）按住→松开定稿「今天天气不错我们出去走走吧」。旧热键回归 `tools/voice_step2_hotkey.py` **14/14 PASS**。
- 发版复验（安装版）：`python tools\pack.py` → `dist\Zime-1.2.2-setup.exe`（64,091,814 B）、`payload-1.2.2.zip`（63,458,962 B）；`Zime-1.2.2-setup.exe /S` 静默覆盖安装到 `C:\Program Files\Zime`（212 个文件、161.3 MB）；卸载项 `DisplayVersion=1.2.2`；安装版服务 `HELLO 5` → `OK 5 zime-server-1.2.2`；`zime-settings.exe --check` 含 `voice_mode=hold`；安装版 + 空模型根跑 `tools\regress.py` **194/194 PASS**；安装版 + 模型环境跑 `target\step5_mic.py` **46/46 PASS**。
- README：状态栏尺寸/麦克风按钮、快捷键双模式、`CONF`/`SET voice_mode`、回归项数、版本引用升 V1.2.2。

## [V1.2.1] — 2026-12-16

语音输入正式版：第 3 步「功能纵深」的语音主线按第 14 稿第二十六章表 26-6 四步走（D-042~D-045、D-052~D-057）全部落地，并纳入正式安装包 `dist\Zime-1.2.1-setup.exe`（64,077,763 B，约 61.1 MB；载荷 `payload-1.2.1.zip`）。版本号 `1.1.0 → 1.2.1`（出包即升版本，安装包随之重打），握手 `OK 5 zime-server-1.2.1`。本轮同时补齐此前列为遗留的三项：silero-vad 接入采集链路、14M 轻量流式语音包、安装包随附语音运行库与 VAD 模型。

### 新增

- **纯本地语音输入（第 1~3 步）**：
  - 第 1 步：TSF composition 通道探针（草稿虚线下划线边识别边改写、稳定前缀、松手提交、Esc 取消；记事本 / Chrome / Typora 13/13 PASS，Word 与 Windows Terminal 列降级清单）。
  - 第 2 步：`crates/zime-voice`（sherpa-onnx 2.0.4 绑定 + WASAPI 采集 + 流式识别 + 稳定前缀追踪），服务端 `voice.rs` 接线，探针语音通道；按住热键说话（`Ctrl+Alt+V`，默认关，快捷键页可开可改），流式草稿经 composition 上屏；均衡档流式模型（`streaming-zipformer-zh-int8-2025-06-30`，133MB int8）100 条基准总 CER 6.14%。
  - 第 3 步：松手整句精修（SenseVoice-Small int8，100 条基准总 CER 0.78%，精修 150–190ms）+ 语言层 `lang.rs`（中英间空格消除、品牌/缩写/英文词大小写规范化、用户同音替换表 `%LOCALAPPDATA%\Zime\voice\lexicon.tsv`）；精修模型开始会话时后台预热。
- **离线语音包管理（第 4 步）**：`crates/zime-voice/src/pack.rs` + `tools/make_voice_pack.py`。模型不随安装包分发，打包为 `dist/voice/Zime-voicepack-{streaming-2025-06-30,refine-2025-09-09}.zip`（含 `manifest.txt`：id/kind/name/version/license + 每个文件的字节数与 SHA-256）；模型根 `%LOCALAPPDATA%\Zime\voice\models\<id>\`；导入走系统 `tar.exe` 解包到临时目录 → 逐文件校验 SHA-256 → 原子换位，坏包（校验不符/无清单/路径穿越/文件不存在）一律拒绝且不留残留；旧版无 manifest 目录继续兼容并标注「未做 SHA-256 校验」。兼容模型名常量与目录联接。
- **设置界面「语音」标签页**：5 个标签页（常用 / 外观 / 快捷键 / 语音 / 关于）。「语音模型」卡：已装模型列表（类型、名称、体积、版本、许可、生效中/已就绪/文件不完整/旧版目录提示）、「导入语音包…」（系统文件选择框，只选 zip，后台导入不卡界面）、「刷新列表」「打开模型目录」「打开用户词典」（首次自动写模板）；「云端识别（可选）」卡：供应商（默认关闭 / OpenAI 兼容接口）、接口地址、模型名、API Key（DPAPI 加密保存、界面与日志绝不回显明文，可一键清除）、同意发送音频的勾选（默认不勾）、「测试连接」。
- **云端自备接口**：`crates/zime-voice/src/cloud.rs`（WinHTTP POST、multipart WAV、`Authorization: Bearer`、JSON `text` 解析、DPAPI、URL 校验）。`config.ini` 新增 `voice_provider`（默认 `none`）、`voice_base_url`、`voice_model`、`voice_key`（DPAPI 密文 hex）、`cloud_agree`（默认 `0`）。只有 `provider=openai` 且勾选同意时，松手才把整句 16k PCM 以 WAV 发往 `POST {接口地址}/audio/transcriptions`；返回非空则再过语言层并跳过本地精修，失败、空文本或未配置一律回退本地精修。未经同意不发任何网络请求（含「测试连接」）。
- **引擎闲置释放**：流式/精修模型懒加载，默认闲置 300 秒无会话即释放（`ZIME_VOICE_IDLE_SECS` 可覆盖，测试用）；下次说话自动重新加载。
- **silero-vad 接入采集链路**：`crates/zime-server/src/voice.rs`（`vad_model_file / new_vad / trim_by_vad` + `run_decode` 集成）加载 sherpa 内置 silero-vad（threshold 0.25、min_silence 0.5 s、min_speech 0.25 s、window 512、16 kHz），模型找 `ZIME_VAD_DIR\silero_vad.onnx` 或 exe 同目录，`ZIME_VOICE_VAD=0/false` 可关。只用于**松手后送精修/云端音频裁首尾静音**与语音段统计，流式草稿逐帧照喂不变（首字延迟不变）。余量取保守值：前留 600 ms、后留 1000 ms；首尾静音各自不足 1.2 s 不裁；未检到人声或裁后不足 100 ms（1600 采样）原样使用。日志 `VOICE vad frames=<N> speech_ms=<N> lead_trim_ms=<N> tail_trim_ms=<N> used_ms=<N> (of <N>)`，关闭/缺失记 `VOICE vad off: silero_vad.onnx not found`。
- **14M 轻量流式语音包**：`sherpa-onnx-streaming-zipformer-zh-14M-2023-02-23`（Apache-2.0）只取 int8 权重与 tokens.txt 打包为 `dist/voice/Zime-voicepack-streaming-2023-02-23.zip`（21,144,559 B，解包 25,354,625 B，SHA-256 `179026ea…c1aa`，包 id `streaming-zipformer-zh-14M-2023-02-23`）。体积约为默认均衡档 zip 的 1/6，字错率明显更高，定位低配/下载受限备选；额外安装不会自动替换默认均衡档（列表显示「已就绪」）。
- **安装包随附语音运行库与 VAD 模型**：`tools/pack.py` 打载荷时把 sherpa-onnx v2.0.4 shared 的 `sherpa-onnx-c-api.dll`、`onnxruntime.dll`、`onnxruntime_providers_shared.dll` 与 `silero_vad.onnx` 放到安装目录（与 `zime-server.exe` 同目录），服务端未设 `ZIME_VOICE_LIB`/`ZIME_VAD_DIR` 时自动按 exe 同目录查找；离线识别模型仍不随包分发。
- **协议 v5 扩展**：`CONF` 追加 5 个语音字段；`SET voice_provider|voice_base_url|voice_model|voice_key|cloud_agree`；`VPACKLIST`、`VPACKDIR`、`VPACKIMPORT <hex zip>`、`VTESTCLOUD`；语音会话 `VOICE …` / `VOICESTART` / `VOICESTOP` / `VSTATE`（第 2 步起）。

### 改进

- **云端请求 User-Agent 跟随版本**：`crates/zime-voice/src/cloud.rs` 由写死 `Zime/1.1` 改为 `Zime/<CARGO_PKG_VERSION>`（现为 `Zime/1.2.1`）。
- **回归基线口径写明**：`tools/regress.py` 说明 14 张 UI 基线录于干净安装态（模型根为空、语音页显示「尚未安装任何语音模型」）；开发机挂模型的以空模型根起服务（`ZIME_MODELS_ROOT_OVERRIDE=<空目录>`）再跑，避免 `settings_{dark,light}_voice` 两帧因模型列表不同误报。

### 修复 / 稳定性

- **闲置释放与收尾竞态**：`stop()` 取出解码线程到 join 完成之间，闲置线程可能把引擎提前释放（日志出现 `idle release` 早于 `VOICE stopped`）。新增 `STOPPING` 标志，判定与取走放入同一把锁，`stop()` 锁内置位并重置活动时间、join 完清零；`start()` 拒绝并发启动。

### 测试与文档

- `cargo test -p zime-voice -p zime-server` 14/14 + 14/14。
- 语音实测（VAD 开启的新服务端）：`target/step4_vad.py` **11/11**（3.0 s 首静音 + 2.5 s 尾静音填充：`lead_trim_ms=2820 tail_trim_ms=1270 used_ms=4350 (of 8440)`，定稿「我把文件上传到GitHub上了」不变；无填充短句 `lead_trim_ms=0 tail_trim_ms=0 used_ms=3450 (of 3450)`）；`tools/voice_step3.py` **26/26**；`target/step4_t3.py`（云端 mock）**49/49**；`target/step4_t4.py`（闲置释放）**13/13**；`tools/voice_step2.py notepad`（流式→精修→上屏）**16/16**；导入/校验/回滚 **18/18**；14M 轻量包经 `VPACKIMPORT` 实机导入成功（0.5 s，`OK vpackimport streaming-zipformer-zh-14M-2023-02-23 streaming 25355231`，列表显示三包并存、默认均衡档仍生效）。
- `tools/regress.py` **186/186 PASS**（含 `[voice]` 段 20 项、UI 基线 14 张）。
- 打包与安装复验：`python tools/pack.py --no-build` → `dist\Zime-1.2.1-setup.exe`（64,077,763 B）；静默覆盖安装 `/S` 到 `C:\Program Files\Zime`（212 个文件、161.3 MB，含新增 3 个 DLL 与 `silero_vad.onnx`）；卸载项 `DisplayVersion=1.2.1`；`HELLO 5` → `OK 5 zime-server-1.2.1`；`zime-settings --check` 含五个语音字段；安装版服务跑 `regress.py` **186/186**；不设 `ZIME_VOICE_LIB`/`ZIME_VAD_DIR` 以安装版服务跑 `step4_vad.py` **11/11**（随包运行库与 VAD 模型被正确加载）。
- 文档：`output/voice/step4-report.md`、`step4-vad-results.json`、`step1~3-report.md`；README 更新到 V1.2.1；桌面《Zime 输入法：架构设计与实现方案（第 14 稿）》补第二十八章「语音输入落地（V1.2.1）」（7 节 + 6 张表，目录与封面同步；段落 644、表格 69）。

## [V1.1] — 2026-12-16

实机反馈五项整改，正式版安装包 `dist\Zime-1.1-setup.exe`。

### 修复

- **候选窗乱跑（跳到屏幕左上角）**：输入第二个字母起，候选窗偶尔贴到屏幕左上角，根因是探针取光标矩形时把 range `Clone + Collapse` 成空 range 再 `GetTextExt`，部分宿主（实测记事本 / EDIT 控件为稳定复现路径）对已有组合串的空 range 会返回全 0 矩形，回退的 `GetCaretPos()` 又是跨线程调用只能得到 (0,0)，服务端把 (0,0) 当作合法坐标，窗口便贴到左上角。三层修复：
  - 探针：先对整段非折叠 range 取 `(rc.right, rc.bottom)`，对返回值做 `valid_point` 校验；线程局部 `LAST_CARET` 记住最近一次有效光标，失败时兜底复用；`caret_fallback` 先走 `GetGUIThreadInfo(fg 线程) → ClientToScreen(hwndCaret, rcCaret)` 再退回 `GetCaretPos()`。
  - 服务端：新增 `sane_cand_pos(x, y)` 与 `LAST_CAND_POS`，拒绝显然不可能的坐标。
  - 窗口层：`refresh_window()` 收到 (0,0) 且窗口已显示过时，沿用上次有效几何 `WIN_GEO` 而不是贴左上角。
  - 验证：自写 TSF 宿主（EDIT 控件）真实走通 `n → ni → nih → niha → nihao`，`probe.log` 记录坐标 (514,147)/(508,149)/(512,149)/(520,149)/(528,149)，不再出现 `@0,0`。
- **候选栏 Emoji 乱码**：GDI `DrawTextW` 不支持彩色字体与 ZWJ/变体选择符序列，候选里出现 emoji 时显示为方框/乱码。新增 `emojitext.rs`：DirectWrite 排版 + Direct2D `ID2D1DCRenderTarget` 渲染，开启 `D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT`，支持非 BMP 表情、`FE0F` 变体、`200D` ZWJ 组合（🙆‍♂️/🙆‍♀️）、键帽与符号；灰度抗锯齿避免深色底上的彩色镶边。候选项量宽与绘制自动切换该路径，普通中文候选仍走原 GDI 路径（字形、基线不变）。

### 新增

- **首选字背景色可配置**：`config.ini` 与协议新增 `cand_hl`（`auto` 为默认品牌蓝 `#2C6BEA`，或任意 `#RRGGBB`）；`theme.rs` 新增原子量 `CAND_HL`，选中项底色随之变化，选中文字按底色亮度自动切深/白字；`SET cand_hl`、`CONF`、`zime-settings --check`、设置界面「首选字背景色」下拉与实时预览全部接通，非法规格 `ERR cand_hl color`。

### 改进

- **设置界面「外观 / 候选窗口」重排**：候选排列、每页候选数、字号、字重、候选背景色、候选文字色、首选字背景色全部改为统一样式的下拉选择框（两列规整对齐、左标签右控件、带说明文字）；外观主题也改为下拉。颜色预设大幅扩充：候选背景 26 种、候选文字 16 种、首选字背景 25 种（含马卡龙/莫兰迪/深色系列），预设之外的当前值自动显示为「自定义 · #RRGGBB」，每项附色值说明。
- **状态栏重新设计**：窗口由 161×36 改为 193×38，白/深色浮层圆角 8px；左侧品牌蓝圆角 Z 标 + 竖向分隔线；四枚 32×28 胶囊按钮：开启态为品牌蓝实心胶囊 + 白色 DirectWrite 700 字重居中汉字，关闭态为透明底 + 次级灰字，悬停有浅底；汉字统一由 DirectWrite 居中渲染（失败退回 GDI 加粗），中英文标点按钮重绘为空心环 + 收尖逗号尾巴图标。

### 测试与文档

- `tools/regress.py` 扩至 **161 项**（新增 `cand_hl` 往返 / 非法 / 大写规范化、`CONF` 与 `--check` 字段断言），UI 基线重建（`bar` 193×38、设置 4 标签浅/深各 4 张、`cand` 650×40），全量 161/161 PASS；`cargo test --workspace` 全绿（zime-server 14/14）；`zime-ctl e2e` 13/13；`pipe_check.py` 全通。
- 版本号 `1.0.0 → 1.1.0`（唯一真源根 `Cargo.toml`），设置界面副标题改用 `zime_reg::version_tag()` 不再手写；`zime-reg` 版本一致性测试改为按当前 Cargo 版本动态校验；`README.md` 更新到 V1.1；桌面文档更新为《Zime 输入法：架构设计与实现方案（第 14 稿）》。

## [V1.0] — 2026-12-15

第一个可以安装、可以发给别人使用的版本。

### 新增

- **TSF 输入法外壳**（`zime_tsf_probe.dll`，x64）：文本服务注册、按键汇、预编辑串与虚线下划线、提交与取消、光标位置上报、服务失联时回退本地演示词表。
- **常驻服务**（`zime-server.exe`）：命名管道服务端（协议 v5）、librime 1.18 引擎接入、候选窗 GDI 绘制、配置读写、日志。
- **四套输入方案**：全拼（雾凇拼音 rime-ice，含预编译词库）与双拼·自然码 / 微软 / 小鹤，可在设置界面切换、即时生效并落盘。
- **候选窗**：圆角白底 + 细描边 + 系统投影，蓝色圆角高亮块、序号与正文分色，右侧 `‹ ›` 翻页指示，屏幕右/下越界保护；支持鼠标点选上屏与点击翻页。（后经「界面与输入增强」改为微信式浅色皮肤）
- **键盘操作**：字母组词、空格/数字选词、`-`/`=` 与 PageUp/PageDown 翻页、`Esc` 取消、`退格` 删字母。
- **Emoji 候选开关**：默认关闭，开启后候选里混排 Emoji。
- **设置界面**（`zime-settings.exe`，iced 0.14）：四套方案单选、Emoji 开关、运行状态卡（服务状态、版本、注册位置、配置文件路径），一键重启服务 / 打开配置目录；`--check` 供脚本自检。（后经「界面与输入增强」重做为草稿式三键收口）
- **注册公共库**（`zime-reg`）：HKLM 的 CLSID/InprocServer32、CTF Profile 与类别、输入法列表、卸载项、快捷方式、提权与以管理员重启，被开发工具与安装器共用。
- **单文件安装包**（`Zime-1.0-setup.exe`）：zip 载荷挂在 exe 尾部，安装流程为提权 → 停旧服务 → 解压 → 注册 → 写卸载项与快捷方式 → 预热词库 → 启动设置界面；支持 `/D=` 指定目录、`/S` 静默安装，旧文件被占用时改名让位，可直接覆盖升级。
- **卸载**：`zime-setup.exe --uninstall [--silent]`，停服务、注销输入法、删卸载项与快捷方式，安装目录整体移入回收站。
- **开发与测试工具**：`zime-ctl`（部署 / 状态 / 自检 / 日志 / 停服务 / 注销）、`zime-sim --e2e` 一键验收（13 条用例：预编辑、候选窗、上屏、收起、连续输入、翻页数字选词、Esc、退格、鼠标点选、日志链路断言）、`tools/pipe_check.py`、`tools/pack.py`。
- **文档**：`README.md`（安装使用、开发部署、协议 v5、打包发布、版本号管理、已知边界）、桌面《Zime 输入法：架构设计与实现方案（第 7 稿）》。

### 界面与输入增强（实机体验反馈整改，同版本重打包）

- **候选窗改版（微信式浅色皮肤，蓝色主调）**：纯白卡片无描边，选中项为品牌蓝 `#2C6BEA` 圆角胶囊 + 白色正文/序号，序号左对齐紧贴正文；圆角收紧（兜底半径 8 / 高亮半径 6）；Win11 上改用 DWM 原生圆角（`DWMWA_WINDOW_CORNER_PREFERENCE=ROUND` + `DWMWA_BORDER_COLOR=NONE`，`WS_POPUP|WS_THICKFRAME` + `WM_NCCALCSIZE`/`WM_NCHITTEST`），四角 alpha 抗锯齿并带系统投影，老系统退回 `SetWindowRgn`。
- **状态栏**：改为独立常驻置顶小窗（默认右下角、不随光标/候选窗移动），可鼠标拖动并记住位置（`config.ini` 的 `barx/bary`）；左键切中/英、半/全角、中/英文标点、简/繁；右键菜单：设置、关于、四项状态开关、候选竖排、每页候选数 3/5/7/9。字重 14px/400 → 15px/600；标点按钮改为 GDI+ 自绘图标（空心句号 + 带尾逗号 / 句点 + 逗号），不再显细。
- **模糊音**（仅全拼）：平翘舌 / 鼻边音 / 唇齿舌根 / 前后鼻音四档可组合；解析 rime-ice 基础 `speller/algebra` 后全量写入 `<方案>.custom.yaml` 的受管块（保留超级简拼、自动纠错等原规则，只动 `# >>> Zime` … `# <<< Zime` 块），经 `--deploy` 子进程全量部署（`full_check=1`）并重载引擎，实测开/关各约 1.7s。
- **符号候选**：47 组符号（引号、数字序号、数学标点、箭头星形表情等）在服务层按拼写精确注入候选最前（最多 3 条，其余位置留给引擎候选），上屏下标自动换算；如 `yinhao → “” “ ”`、`si → 4️⃣ ④ ❹`、`guikeyinhao → 〔〕 「」 『』`。
- **设置界面重做**：草稿模型（`saved` / `draft`），底部固定「取消 / 应用（有改动才可点）/ 确定」三键，应用时仅推送差异项并落盘；新增模糊音卡片、候选窗口卡片（Emoji / 竖排 / 每页候选数 3·5·7·9 / 候选预览条）、快捷键卡片；配置读写改为保留式，不再冲掉界面不认识的键；窗口 700×860 → 700×760。
- **全局快捷键**（服务内 `hotkey` 线程 + `RegisterHotKey`）：`Alt+Ctrl+A` 全屏截图到剪贴板（虚拟桌面 32 位 DIB → `CF_DIB`，alpha 补 0xFF）；`Ctrl+Shift+F` 简繁切换（同步状态栏并落盘）；设置界面可分别开关，`SET hot_shot/hot_trad` 热注册/注销。
- **协议 v5 扩展**：`CONF` 回复追加 `layout/page/fuzzy/hot_shot/hot_trad`；`SET` 新增 `layout/page/fuzzy/hot_shot/hot_trad`。
- **文档**：`README.md` 功能一览/协议表/已知边界更新；桌面《Zime 输入法：架构设计与实现方案（第 9 稿）》（新增第二十二章）。

### 体验补齐（第一步：热键可改键、框选截图、全角、滚轮与多屏、安装器收尾，同版本重打包）

- **热键可改键**：`config.ini` 新增 `hot_shot_key` / `hot_trad_key`（规范写法如 `ctrl+alt+a`、`shift+f8`，至少一个修饰键 + 一个主键）；`hotkey::parse/normalize` 解析、`apply()` 等注册结果；`SET hot_shot_key|hot_trad_key` 成功才落盘，非法写法 `ERR hotkey badspec`、被别的程序占用 `ERR hotkey busy` 并回滚旧键位；`CONF` 追加两个键位字段。
- **设置界面快捷键卡片**：每条热键增加「改键」按钮 → 录制态显示「请按下新组合…」（Esc 取消）→ 按下组合即显示新键位；应用时如被占用在底部提示「部分设置未生效」并回填实际值；服务未运行时卡片内明示「后台服务未运行，服务启动后才生效」。提示文案同步写入「↑↓ / 滚轮 / - = 翻页」。
- **框选截图**（新 `shot.rs`）：热键触发先抓整个虚拟桌面 32 位位图，盖一层无边框全屏遮罩（画面冻结 + 半透明变暗 + 十字光标），拖拽选区实时显示尺寸，松开左键写选区 `CF_DIB` 到剪贴板并关窗；Esc / 右键 / 空选区点击取消；反向拖拽自动归一化。实测 200×100 选区 → 剪贴板 DIB 200×100 32bpp，Esc 与右键日志 `SHOT cancelled`。
- **全角开关实测与补齐**：确认 rime 的 `full_shape` 只管标点映射、字母数字仍半角 → 服务端 `COMMIT` 上屏前统一 `to_fullwidth()`（ASCII 可打印 `!`–`~` → 全角、空格 → U+3000、键帽表情 `4️⃣` 等保持原样）。实测 `abc` → `ａｂｃ`，中文与 `si → 4️⃣` 不受影响。
- **候选窗滚轮翻页 + 多屏定位**：`WM_MOUSEWHEEL` 向下下一页、向上上一页，与点击尖角同一回调（日志 `FLIP(win)`）；定位与越界保护改为按光标所在显示器的 `rcWork`（扣任务栏）限制，放不下贴边/翻到光标上方。
- **安装器收尾**：解压后清理安装目录里可删的历史 `*.old*` 让位文件；从注册表 `PendingFileRenameOperations` 摘掉历史 `zime-uninstall-*.exe` 删除条目（实测清掉 3 条，其它条目保留）；`/S` 静默安装（或 `--silent`）不再拉起设置界面。实测静默覆盖安装：208 文件 138.3 MB、清理 1 个让位文件、3 条过期队列、`[6/6] 静默安装，不启动设置界面`，安装后无 `zime-settings` 常驻进程。
- **文档与测试**：`README.md` 功能一览/协议表/安装流程/已知边界更新；新增验证脚本覆盖全角映射、热键改键/非法/占用、框选与取消、滚轮翻页；`cargo test -p zime-server` 7/7；`pipe_check` 全通；安装版 `e2e` 13/13。

### 性能（实机基准驱动的三轮优化，同版本重打包）

- **测试工具**：`zime-bench`（协议级基准 + 候选完整性 + 词库 + 方案切换 + 压力/泄漏 + 多客户端并发）、`zime-sim --bench`（真实按键端到端：首字母候选窗、后续键候选更新、空格上屏/收起、快速连打、长文、无等待压力、9 拼写分页完整性、词库强度、CPU/句柄/GDI）、`ZIME_PROFILE=1` 探针微秒级剖析（`prof update/commit/key/re_ret/cb`）、`tools\optimize_rime.py`（精简 rime-ice 方案的 Lua 组件）。
- **服务端**：改名管道工作线程池（32 线程各自持连接循环，支持多宿主并发）、持久日志句柄 + 256KB 轮转、候选窗复用字体/布局/几何缓存、`rime.commit` 去掉多余的状态读取。
- **探针**：持久管道连接（避免每次按键建连）、候选列表本地缓存（空格/数字上屏零额外往返）、`Commit` 先收起候选窗、显示属性 atom 与分类管理器缓存、光标定位与窗口坐标合并为一次 `range.Clone + Collapse`。
- **引擎**：四套方案 `engine` 精简为 4 个滤镜 + 6 个翻译器（去掉逐键走 Lua 的拆字反查、以词定字、错音提示、自动大写、英文降权、长词优先、`lunar/uuid/unicode/number/calc` 等），`ProcessKey+GetContext` P50 0.82 → 0.12–0.18 ms，候选与上游几乎一致。
- **候选窗**：背景画刷/高亮画刷/画笔/边框笔/序号字宽缓存；修复“鼠标点击候选上屏后候选栏未立即收起”。
- **实测效果**（P50）：首字母→候选窗 5.24 → 2.20 ms；后续字母→列表更新 12.48 → 8.37 ms；空格→上屏 14.24 → 10.90 ms；冷启动首键 142 → 96 ms；24 句长文 1616 → 2442 字/分；协议级 CAND+COMMIT 5.57 → 0.92 ms；1500 轮压力 9.88 → 1.85 s；服务每 1000 键 CPU 4620 → 3040 ms；并发与无泄漏均 PASS，e2e 13/13、协议基准全 PASS。
- **测试脚本修正**：`zime-sim --e2e` 日志断言兼容探针日志在运行中轮转（旧偏移失效不再误报「新增 0 字节」）；清掉全部编译警告。

### 工程底座（第二步：#14 主题、#15/#设置重做 标签页、#16 自启/崩溃/诊断、#17 性能收尾、#18 回归扩容、#19 从零安装实测，同版本重打包）

- **主题与深色模式**：候选窗 / 状态栏 / 设置界面统一语义 token（背景、卡片、描边、主/次/弱文字、悬停、选中胶囊、状态色；品牌蓝 `#2C6BEA` 不变）；`SET theme auto|light|dark` 立即换肤并落盘；设置「外观」页三键切换并实时预览；当前系统解析结果随附说明。
- **设置界面重做为标签页结构**（实机反馈整改）：顶部「常用 / 外观 / 快捷键 / 关于」四个标签（选中态为品牌蓝圆角胶囊），底部「恢复默认 / 取消 / 应用 / 确定」与提示条；每个标签各自保留滚动位置。
  - 「常用」：首启欢迎卡、输入方案 4 卡、输入状态 4 开关、**模糊音 16 项逐条勾选**（两列，平舌/翘舌 6、鼻音/边音 2、唇齿/舌根 2、前鼻音/后鼻音 6；仅全拼可勾）。
  - 「外观」：主题（跟随系统/浅色/深色）、Emoji 候选、横排/竖排、每页 3/5/7/9 与候选预览条。
  - 「快捷键」：7 个全局热键逐条开关 + 改键录制 + 「输入时按键」速查卡。
  - 「关于」：版本（`V1.0`）、GPLv3、librime 1.18 + 雾凇、64 位宿主说明、默认自启说明；诊断卡（导出诊断包 / 打开配置 / 日志 / 崩溃目录）。
  - **去掉「启动与维护」卡片**：开机自启改为默认开启（设置界面不再暴露开关，仅在「关于」页说明）。
- **细粒度模糊音（服务端）**：`rime.rs` 新增 16 个细项规则（`zh-z/ch-c/sh-s/z-zh/c-ch/s-sh/n-l/l-n/f-h/h-f/an-ang/ang-an/en-eng/eng-en/in-ing/ing-in`），旧档位 `zcs/nl/fh/ng` 保留并展开为对应细项（老配置兼容、规则去重保序）；`SET fuzzy <csv>` 接受细项列表；`fuzzy_list` 白名单改用 `fuzzy_code_known`；设置界面加载时把旧档位映射回细项勾选。
- **全局快捷键扩容（7 个动作）**：`hotkey.rs` 重写为动作表（id / 默认开关 / 默认键位，`ID_BASE=100`）：框选截屏（默认开 `ctrl+alt+a`）、简/繁（默认开 `ctrl+shift+f`）、中/英（`ctrl+alt+e`）、半/全角（`ctrl+alt+f`）、中/英标点（`ctrl+alt+h`）、显示/隐藏状态栏（`ctrl+alt+b`）、打开设置（`ctrl+alt+s`）；状态栏 `bar::toggle_visible()`；协议 `SET hot_<id>` / `SET hot_<id>_key`（`ERR badarg|hotkey badspec|hotkey busy`，失败回滚重新注册旧值），`CONF` 追加 7 组开关与键位；录制支持 F13–F24 与方向键；热键线程启动前等待 TID 就绪，避免刚启动 `apply()` 丢 `WM_APP_RELOAD` 误报 busy。
- **单实例守卫（#17 根因修复）**：命名互斥量 `Local\zime-server-singleton`——此前重复拉起（自启与首键竞态、脚本重复启动）会出现两个服务并存：请求被随机分流、后启动者热键注册失败、`zime-bench --restart` 冷启读数失真（连到未退出的旧实例，曾测得 2052.7 ms）。现在新实例等旧实例退出（最多 1.5 s）后接管，否则安静退出。
- **配置健壮性**：`SET schema` 只接受内置四套方案（librime 对未知 id 也返回成功，原先会把坏值写进配置），切换后按配置重灌 emoji 与四项输入状态。
- **性能与日志（#17）**：librime 日志目录挪到 `logs\rime\`（启动与 `--deploy` 子进程共用）；`engine ready … ms=` 计时日志；冷启动独立实测 70.7–130.6 ms（其中 librime 加载 45–87 ms），协议级 PING P50 0.011 ms / P99 0.030 ms，1500 轮压力无失败无泄漏（`output/perf/15-protocol-step2.md`）。已知：librime 1.18 仍向 stderr 打约 548 行 INFO 启动日志（`min_log_level` / `log_dir` 未抑制），无控制台宿主下不可见。
- **回归套件（#18）**：`tools/regress.py` 共 131 项——协议基础与错误路径、`SET` 全部配置往返（含 HKCU Run 注册表实测）、细粒度模糊音逐项效果与旧档位、7 热键开关/改键/非法键位/真实按键触发（`keybd_event`）、`zime-settings --check` 字段，以及 12 张 UI 截图基线（`PrintWindow` 抓窗口内容，浅/深色候选窗与状态栏、设置 4 标签 × 浅/深色；像素级比对，本机多次运行差值为 0）。`tools/baseline/*.bmp` 入库；`tools/cold.py` 冷启计时；`cargo test -p zime-server` 12/12。
- **从零安装/卸载实测（#19）**：清空 `%ProgramFiles%\Zime`、`%LOCALAPPDATA%\Zime`、输入法注册与自启项后，用最终安装包做「卸载 → 全清 → 静默安装 → 回归」两轮全流程，发现并修掉三个真问题：
  - **卸载被占用目录清不掉**：`move_to_recycle_bin` 因记事本/浏览器等宿主仍加载 `zime_tsf_probe.dll` 返回失败，`C:\Program Files\Zime` 原样留下。新增 `park_for_delete`：同盘改名为 `Zime.old.<时间戳>` 后对每个文件/子目录（自底向上）调 `MoveFileExW(..., MOVEFILE_DELAY_UNTIL_REBOOT)`；安装开头 `cleanup_parked_dirs` 清掉上次的 `.old.*` 目录。实测占用时改名成功、重启队列登记 282 条 zime 条目，再安装时自动清掉残留并提示「已清理 N 个上次卸载残留的旧目录」。卸载文案改为如实说明「正在移入回收站 / 占用文件重启后清除 / `%LOCALAPPDATA%\Zime` 保留」。
  - **全新安装后 `SET page` 把引擎丢在停止态**：新装 `rime\user` 为空、没有 `build\`，`Rime::set_page_size` 先 `stop()` 再改产物失败提前返回，引擎停在 stop —— 之后全部退回本地演示词表，`SET schema` / `SET fuzzy` 连锁全报错。修复：缺 `rime\user\build` 时先跑 `deploy_in_child(&schema)`（子进程 `zime-server --deploy rime_ice`，实测生成 12 MB build），且无论成败都 `restart()` + `select_schema` + 恢复 `saved_options` 后再把错误上抛。
  - **UI 基线测试依赖真实鼠标点击**：桌面上其他置顶窗口（中国象棋、棋圣等）抢走前台，`SendInput` 点击落空、`PrintWindow` 偶发异形位图。`zime-settings.exe` 新增内部测试环境变量 `ZIME_SETTINGS_TAB=general|appearance|shortcuts|about` 直接开在指定标签页；regress UI 段改为 8 次独立启动、只挪窗口位置不置顶不抢前台、`PrintWindow(PW_RENDERFULLCONTENT)` 抓图。另为适配全新安装：`sec_proto` 开头 `SET page 9`，`sec_ui` 临时写 `welcome=1`、横排、`page 9`，结束时 `restore()` 还原原 `CONF` 与 `welcome` 行。
  - 新装默认值与老用户配置不同：`page=7`、`welcome=0`（显示首启欢迎卡）；12 张截图基线在全新安装状态（空 `rime\user`、`page 9`、跳过欢迎卡）重建。
  - 实测结论：卸载（静默）撤 Run / Uninstall 项 / 快捷方式 / 停服 / 注销 CTF TIP，注册表零残留；静默 `/S` 从零安装 208 文件 138.8 MB、`已注册为「Zime 输入法」`、`词库已就绪`、rc=0；单实例复验第二次拉起立即退出（日志 `another instance is running, exiting`）；`pipe_check.py` 全通；`zime-sim --e2e` 13/13；`cargo test` 全绿（zime-server 12）；`tools/regress.py` 全量 **131/131 PASS**（UI 12 张差值 ≤ 0.64）。

### 实机反馈整改（设置界面与外观定制九项，同版本重打包）

- **标签与分隔线重合**：标签栏底部留 10px 呼吸区，选中胶囊不再压在下方细线上。
- **打开设置前的黑色终端框**：`zime-settings` 改以 GUI 子系统（`#![windows_subsystem = "windows"]`）编译，PE Subsystem=2；服务端 `open_settings()` 与安装器 `[6/6]` 拉起设置时均加 `CREATE_NO_WINDOW`（0x08000000）双保险；`--check` / `--panic-test` 管道输出不受影响。
- **外观定制程度差（外观页重做）**：新增候选窗字号（小 17 / 标准 21 / 大 25 / 特大 29，服务端范围 15–32）、字重（常规 400 / 中黑 500 / 半粗 600 / 粗体 700）、候选文字颜色（自动 + 墨黑/深灰/浅灰/纯白/品牌蓝）、候选背景色（自动 + 纯白/米白/浅灰/浅蓝/深灰/墨黑/藏蓝）；`theme.rs` 由静态 token 改为按值计算：`cand_text=auto` 按背景亮度自动配深/浅字，序号、悬停、翻页箭头与右箭头禁用色由背景与文字混色派生，选中胶囊保持品牌蓝白字；候选窗按字号/字重重算行高、序号列宽、序号字号并缓存 HFONT（缓存键含字重），竖向同步缩放；新增 `SET fontsize/fontweight/cand_bg/cand_text`、`CONF` 四字段、`config.ini` 四项持久化、`--check` 四字段；「外观」页顶部钉一条「实时预览」（预览条按草稿字号/字重/文字色/背景色/横竖排即时渲染），选项按 2×4 色块+文字排列；默认值下候选窗几何与旧版逐像素一致（候选窗/状态栏基线差 0.00）。
- **「常用」页删除「输入状态」卡片**：`view_state`、草稿字段、消息分支一并删除（中/英等状态由状态栏与快捷键切换）；`--check` 仍只读输出 `ascii/full/punct/trad` 以兼容脚本。
- **去掉「雾凇拼音」提示**：方案描述改为「标准拼音输入，词库最全，适合大多数人」；设置顶栏副标题改「V1.0 · 全拼 / 双拼 · 纯 Rust 实现 · GPLv3」；「关于」页与状态栏关于对话框文案改为「librime 1.18 内核 + 内置词库」；安装器横幅改为「librime 内核 + 内置词库 · GPLv3」。
- **设置窗口没有图标**：新增 `tools/make_icon.py`（纯标准库 6× 超采样 + 自写 PNG/ICO 编码器）生成蓝底白 Z 应用图标（9 尺寸 16–256 的 `zime.ico` 与 64×64 RGBA），新增 `crates/zime-settings/build.rs` 用 Windows SDK `rc.exe` 把 `zime.rc` 编成 `.res` 并作为链接参数嵌入 exe（找不到 rc 只告警）；运行时用 `iced::window::Settings { icon: iced::window::icon::from_rgba(…) }` 给窗口标题栏/任务栏设置图标。
- **底部按钮风格与操作逻辑**：新增 `primary_button`（品牌蓝实心）/`secondary_button`（同高同圆角描边）/`ghost_button`（无底无框弱化文字）三套样式；「确定」为主按钮、「取消」「应用」为同款次按钮（应用仅在草稿有改动时可点，禁用态置灰）、「恢复默认」弱化为左侧文字按钮。
- **Win11 任务栏输入法指示器只有「简体」**：`zime-reg` 注册 TIP 后向 `HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID}\LanguageProfile\0x0804\{ProfileGUID}` 写 `IconFile`（REG_SZ，按「DLL 同目录 zime-settings.exe → `%ProgramFiles%\Zime\zime-settings.exe` → DLL 自身」解析）与 `IconIndex`（REG_DWORD 0，实测系统里微软拼音/微信输入法等 TIP 均为 DWORD）；重启资源管理器后任务栏右下角实测显示蓝底白 Z 图标而非「简体」。
- **测试与文档**：`tools\regress.py` 扩至 154 项（新增 `SET fontsize/fontweight/cand_bg/cand_text` 往返与非法值拒绝 18 条、`CONF`/`--check` 新字段一致性、`sec_ui` 固定默认外观）；`cargo test -p zime-server` 14/14；全量回归 154/154；e2e 13/13；12 张 UI 基线重建（cand 650×40、bar 161×36、settings 716×799×8）；`pack.py` 增加 rime 源目录回退（开发目录被清时用安装目录）。

### 已知边界

- 仅提供 x64；32 位宿主进程会落回系统输入法（设置「关于」页与 README 已注明）。
- 安装包未做代码签名，首次运行会被 SmartScreen 提示。
- 设置界面已含常用/外观/快捷键/关于四页；词库管理仍缺。
- 双拼仅提供键位，未逐方案调优词频；模糊音仅支持全拼；候选窗按光标所在显示器的可用工作区定位，但混合 DPI 多屏（不同显示器不同缩放）尚未独立缩放、未实机验证（本机单屏 96 DPI）。
- Alt+Ctrl+A 框选截图只写剪贴板 `CF_DIB`，无标注/编辑/存盘；热键由服务注册，服务未运行时热键不生效（设置界面有提示）；Win10 及更早系统无 DWM 原生圆角（退回硬裁剪）。
- librime 1.18 启动 INFO 日志写到 stderr（无控制台宿主下不可见）；`logs\rime\` 目录保留备用。
- 卸载时如安装目录被占用：目录会改名为 `Zime.old.<时间戳>` 并登记重启后删除，**重启前该残留目录仍在**（下次安装会自动清理）；重启后是否被系统完全清空本机尚未复验。
- 多用户共享机器：`rime\user`（用户词库与补丁）位于 `%ProgramFiles%\Zime` 下，本机仅验证了安装者（管理员）账户可写；标准用户能否写入与多用户词库隔离未实测。
- 桌面有其他置顶窗口活动时，`zime-sim --e2e` 依赖真实按键与窗口焦点的步骤可能被抢焦点卡住（测试环境限制，非产品问题；e2e 结束时若有临时记事本没关掉，需手动关闭）。
- Win11 输入法指示器图标由资源管理器缓存：安装或升级后若右下角仍显示旧文字「简体」，重启一次资源管理器（或重新登录）即刷新为蓝底白 Z 图标（本机已实测）。

## 规划中（尚未发布）

- **V1.2（计划）**：词库管理/学习与同步、混合 DPI 多屏独立缩放与实机验证、x86/ARM64、安装包签名与自动更新。
- **更远**：纯 Rust 引擎（zime-core，Engine 抽象双轨替换）、语音输入三档（本地极速 / 本地均衡 / 云端增强入口）。
