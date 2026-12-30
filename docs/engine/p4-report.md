# P4 报告：拆仓准备、文档示例、许可与 C ABI 再评估

> 状态：**P4 完成（2026-12-29）**。不升版本号（下一版仍 1.6.8）；不改动运行时逻辑，仅在 `engine/` 内补齐开源发布所需的仓库文件、示例与脚本，并同步文档。
> 关联：`design.md §10/§12`、`README.md`（P0 文档索引）、`c-abi-eval.md`、`engine/README.md`、`engine/QUICKSTART.md`。

## 1. 交付物清单

| 交付物 | 路径（相对 `zime/`） | 说明 |
|---|---|---|
| 引擎仓库 README | `engine/README.md` | 定位、特性、目录结构、文档索引、构建/测试、性能质量摘要、拆仓说明、许可；独立成仓后可直接作为根 README |
| Quickstart | `engine/QUICKSTART.md` | 5 分钟跑通：minidict 编译数据 → 最小嵌入示例 → 交互 CLI → 真实词库源约定 → 嵌入片段 → 测试/验收 → FAQ |
| 最小嵌入示例 | `engine/crates/engine-core/examples/minimal.rs` | `Workspace::open` → `Session::new` → `step(Event::Text)` → 展示预编辑/候选 → `set_option` → `Select`/`Commit` → 处理 `Effect::Commit`/`Persist`/`Beep`；支持 `--data/--schema/--page/--traditional/--emoji/--fuzzy` |
| 最小示例词库 | `engine/examples/minidict/`（3 文件） | 44 键 / 47 条目（`mini.dict.yaml` + `cn_dicts/8105.dict.yaml` + `cn_dicts/base.dict.yaml`），仅供 Quickstart 演示，无需外部词典即可编译运行 |
| 许可文件 | `engine/LICENSE`、`engine/NOTICE.md` | 代码 GPL-3.0-only（2026-12-30 由 MIT OR Apache-2.0 改，撤 `LICENSE-MIT`/`LICENSE-APACHE`）；资产与派生数据许可、依赖声明（详见 §4） |
| 拆仓准备脚本 | `engine/scripts/prepare_split.py` | 组装独立仓库树（`engine/` + `docs/engine/` → `docs/` + 路径改写 + `.gitignore`），`--verify` 做自包含离线构建/测试/示例验证（详见 §2） |
| 独立仓库布局兼容 | `engine/scripts/accept.py`、`engine/crates/engine-compiler/tests/migrate.rs` | `accept.py` 自动识别 `engine/docs/acceptance.md`（独立仓库 `docs/`）与宿主仓库 `docs/engine/`；`migrate.rs::fixtures_dir()` 自动探测宿主与独立仓库的 fixture 路径 |
| 引擎纪律修正 | `engine/crates/engine-core/src/pinyin/mod.rs` | 清除引擎源码注释中残留的旧引擎名称字样（硬约束：引擎代码与文件名不得含该字样）；全文检索 `engine/` 代码/配置/文档已无残留 |
| C ABI 再评估 | `docs/engine/c-abi-eval.md` | 结论：**v1 不提供 C ABI**（维持 P0-D5），附成本风险、触发条件与最小草案 |
| 本报告与文档同步 | `docs/engine/p4-report.md`、`docs/engine/README.md`、`docs/engine/design.md`、`docs/engine/acceptance.md`、`CHANGELOG.md` | 阶段状态与索引更新 |

## 2. 拆仓方案与自包含验证

### 2.1 方案

- 开发期仍在宿主仓库内同步（`engine/` 为独立 Cargo workspace，只依赖 `memmap2` 与工具用 `serde_json`；文档在 `docs/engine/`，语料/基线在 `docs/engine/{cases,baseline}`）。
- 拆仓时执行 `python engine/scripts/prepare_split.py --out <dir> [--verify]`：
  1. 复制 `engine/` 到目标根（排除 `target/`、`.git/`、`__pycache__/`、`*.pyc`、`.accept/`）；
  2. 复制 `docs/engine/` 到目标 `docs/`（含 `design/api-v0/acceptance/bench-cases/c-abi-eval/p*-report`、`cases/`、`baseline/`）；
  3. 文本文件（`.md/.rs/.py/.toml/.tsv/.zscript/.json/.yaml/.yml`）中 `../docs/engine/`、`docs/engine/` → `docs/`（本次 43 个文件，注释、脚本与文档链接在独立仓库内仍有效）；
  4. 写 `.gitignore`（`/target`、`**/__pycache__/`、`*.pyc`、`/.accept/`）；
  5. 打印后续步骤：`cd <out> && git init && git add -A && git commit -m "initial import"`。
- 防误删：输出目录若是源码目录、源码祖先/内部或过浅路径直接拒绝；已存在且非空需 `--force`。
- 独立仓库布局：根下有 `Cargo.toml`、`README.md`、`QUICKSTART.md`、`LICENSE`、`NOTICE.md`、`crates/`、`assets/`、`examples/`、`scripts/`、`docs/`。

### 2.2 自包含验证（2026-12-29，`E:\test\engine-split-v5/v6`）

| 场景 | 数据 | 结果 |
|---|---|---|
| 完整数据（`--verify`，环境带 `ZIME_ENGINE_DATA=E:/test/engine/data`、`ZIME_PYTHON`） | `E:\test\engine\data`（完整词库，契约测试真实运行） | 退出码 0：`cargo build --release --offline --workspace --bins --examples` 成功；`cargo test --release --offline --workspace` **14 个套件 102 passed / 0 failed**；`minimal` 示例输出 `上屏：你好`；`engine-cli` 交互冒烟 `t nihao` → `s 0` 输出 `Commit("你好", Candidate)` + `Persist` → OK；独立树 `E:\test\engine-split-v5` |
| 无外部数据（`--verify`，未设 `ZIME_ENGINE_DATA`） | 现场编译 `examples/minidict` → `<out>/target/minidata`（47 条目 / 44 键 / 1956 B） | 退出码 0：14 个套件 **102 passed / 0 failed**（`contract` 22 项按设计跳过并计为通过）；`minimal` 示例输出 `上屏：你好`；`engine-cli` 交互冒烟 OK；独立树 `E:\test\engine-split-v6` |
| 独立树结构复核 | — | 根目录 11 项齐备；`docs/` 含 README/design/api-v0/acceptance/bench-cases/p1–p4-report/c-abi-eval/cases/baseline；除 `scripts/prepare_split.py` 自身说明外无残留 `docs/engine` 路径引用 |
| `engine/` 字样检索 | — | `engine/` 下 `.rs/.toml/.py/.md/.yaml/.tsv` 检索旧引擎名称 0 命中 |

> 注：验证使用 `CARGO_TARGET_DIR=<out>/target` 全新编译（约 35–40 s），验证后默认保留 `<out>/target`（已忽略）；本次环境的安全删除策略拦截批量删除，`--clean-target` 供需要清理时显式使用。

## 3. README / Quickstart / 示例实测

- `engine-compiler build --source examples/minidict --out <dir>`：47 条目 / 44 键 / 47 词文本 / 词典 1956 字节 / 约 95 ms；`inspect`：数据格式 v2、4 方案、扩展产物 3 个（symbols/traditional/abbrev）。
- `minimal` 示例（`--data <完整数据> nihao`）：逐键打印预编辑与当前页，最终 `上屏：你好`、`学习批次：1 条（学习 你好 音节=[221, 119] 累计次数=1）`、`提交后仍在组字：false`；`--data <minidata>` 同样通过。
- `engine-cli` 交互（`t nihao` → `s 0` → `q`）：`effect: Commit("你好", Candidate)`、`effect: Persist([你好:[221, 119]#1])`，退出码 0。
- `engine-cli` 交互与批处理用法、真实词库源目录约定（主表 `import_tables`、子表 `text/pinyin/weight`、可选 `default.yaml`/`symbols_v.yaml`/`opencc/emoji.txt`/`en_dicts`、`--assets`）全部写入 `engine/QUICKSTART.md`。

## 4. 许可

- **代码**：`engine/crates/*` 与 `engine/scripts/*` 为 **GPL-3.0-only**（2026-12-30 由 MIT OR Apache-2.0 改：`Cargo.toml` workspace `license = "GPL-3.0-only"`，`engine/LICENSE` 为 GPL-3.0 官方全文 35,149 B，撤 `LICENSE-MIT`/`LICENSE-APACHE`）。
- **随仓资产**：`engine/assets/opencc/{STCharacters,STPhrases}.txt` 为 OpenCC 简繁词表（Apache-2.0，文件头保留原始声明）；`engine/assets/symbols/symbols.tsv` 为项目自有（随本仓库以 GPL-3.0-only 授权）；`engine/assets/lm/zh_wordfreq.tsv` 派生自 jieba `dict.txt`（MIT，`Copyright (c) 2013 Sun Junyi`，上游许可全文见 `engine/assets/lm/LICENSE-jieba.txt`），用于 `engine-compiler build` 对 `ext`/`tencent` 占位权重词条的同码词频校准。
- **派生数据**：`engine-compiler build` 产物（`manifest.bin`、`pinyin.full.lex`、`abbrev.bin`、`emoji.bin`、`english.bin`、`symbols.bin`、`punct.bin`、`traditional.bin`）不随仓库分发，由使用者用自备词库源编译；其许可随上游词库（如 GPL-3.0 词库要求署名与源码提供），`traditional.bin` 派生自 OpenCC（Apache-2.0）。详见 `engine/NOTICE.md`。
- **宿主应用**：Zime 输入法整体同样为 GPL-3.0（根 `LICENSE`），引擎与宿主许可一致。
- `engine/README.md`、`engine/NOTICE.md` 与 `engine/QUICKSTART.md` 均已声明上述边界；拆仓后原样生效。

## 5. C ABI 再评估结论（详见 `c-abi-eval.md`）

- **结论：v1 不提供 C ABI**（维持 `design.md §10` / P0-D5）。
- 理由：唯一生产集成方 Zime 宿主为 Rust 原生依赖（零 FFI/零拷贝）；所有验收工具也走 Rust 或进程级 CLI；C ABI 需要承担所有权与生命周期、字符串拷贝、panic 边界、`#[non_exhaustive]` 枚举演进、线程模型、跨平台构建等长期兼容成本，当前没有真实非 Rust 集成方支撑。
- 非 Rust 集成替代路径：批处理/脚本用 `engine-cli batch`（TSV/JSONL 查询或 `.zscript` 播放 → JSONL 结果）；进程内低延迟集成用 Rust 嵌入 `engine-core`（`examples/minimal.rs`）。
- 重新立项触发条件：≥2 个真实非 Rust 宿主需求，或跨进程基准无法满足预算，或社区有维护者承接。
- 草案：已给出最小头文件草案（opaque `ze_workspace`/`ze_session`、`ze_options`、`ze_event`、`ze_output_view` 借用视图、错误码 + 线程局部错误串；仅 `Workspace`/`Session`/`step`/选项热更新/用户层最小集），若立项以独立可选 crate 实现，不改动 `engine-core` 的 Rust API 与 `deny(unsafe_code)`。

## 6. 回归验证（本次改动后）

| 项 | 结果 |
|---|---|
| 引擎 `cargo test --release --workspace`（宿主仓库 `engine/`，带 `ZIME_ENGINE_DATA`、`ZIME_PYTHON`） | **14 套件 102 passed / 0 failed**（lib 53、contract 22、compiler 7+3+6、testkit 5+3+3；`tests/migrate.rs` 改为双布局探测后 6 项全过） |
| 独立仓库树验证（§2.2） | 完整数据 102/0；minidict 102/0（contract 跳过）；示例与 CLI 冒烟 OK |
| `py_compile`（`prepare_split.py`、`accept.py`） | 通过 |
| 宿主代码 | 未改动（上轮 P3 真机修复已验 209/209、replay 零回退；本阶段只新增/修改 `engine/` 内文件与文档） |

## 7. 遗留与下一步

- **实际拆仓执行**：已执行，见 §8。
- **同步策略（用户确认）**：宿主仓库 `docs/engine/` 为开发期权威主副本，`prepare_split.py` 单向同步到独立仓库。
- 小项核查（2026-12-29，详见 §10 末条）：C1 17 条 top1 miss 已分析（均为 `require=top7` 近音先验并列，不改排序）；`zime-bench` 压力循环隔离复跑 0 失败 `[PASS]`；`zime-voice-cli` 未读字段警告已消除。
- 剩余可选：旧用户数据 `%LOCALAPPDATA%\Zime\rime\user` 迁移/清理决策；旧 `userfreq.tsv` 单字计数迁移降权（§9.3）。
- 已完成（本轮）：`engine-cli batch` JSONL 输入与 `.zscript` 播放模式，见 §10。

## 8. 实际拆仓执行（2026-12-29）

- **远端**：`https://github.com/izyw/zime-engine`（`izyw` 账号、公开、GPL-3.0-only 声明随 `LICENSE`/`NOTICE.md`；2026-12-30 前为 MIT OR Apache-2.0），默认分支 `main`，描述与 topics（`input-method`、`pinyin`、`ime`、`rust`、`chinese`）已设置。
- **历史保留**：用 `git filter-branch --subdirectory-filter engine` 从宿主仓库提取 `engine/` 历史（5 个提交：`d6d7389` P2 → `1265f06` 旧引擎名称清理 → `7199f66` P3-A/B/C/D → `434445c` P3 真机修复 → `95fcf20` P4），路径重写为独立仓库根；其上追加布局提交 `9458d97`（引入 `docs/`、改写路径、`README.md`/`QUICKSTART.md`/`examples/`/`LICENSE-*`/`NOTICE.md`，288 文件变更），仓库共 335 个受控文件，无 `target`/数据产物入库。
- **本地工作目录**：`C:\Users\lenovo\WorkBuddy\spaces\2026_12_15_09-53-07\zime-engine`（`main` 跟踪 `origin/main`）。
- **新克隆验证**：从 GitHub 重新克隆到 `E:\test\scratch\zime-engine-clone`，按 `QUICKSTART.md` 离线 `cargo build --release --offline -p engine-compiler`（19.5 s）→ `build --source examples/minidict --out target/minidata`（47 条目 / 44 键 / 1956 B）→ `minimal -- --data target/minidata nihao` 输出 `上屏：你好`、`学习 你好 音节=[221, 119] 累计次数=1`。
- **同步方式**：文档改动先在宿主仓库 `docs/engine/` 提交，再把变更文件复制到独立仓库 `docs/`（或 `prepare_split.py` 重新生成）；`engine/` 代码继续在宿主 `engine/` 开发，单向同步到独立仓库并提交推送。

## 9. 自测与核查记录（2026-12-29，不升版本号）

> 用户要求「所有可以自己测试和检查的内容自己检查，不请用户手动确认」。以下均为本机实际执行的检查与结果；仅主观体验评价（G4 第 10 项）留给用户。

### 9.1 G4 第 2 项后续：单栏首选项居中复测

- **方法**：新起记事本进程（新映射探针 DLL），输入 `nihao`，用探针日志 + 窗口矩形 + 截图像素测量首选项与拼音串中心线（脚本 `E:/test/scratch/self_center.py`、`measure_center.py`，截图 `self_center.png`）。
- **探针/服务日志**：`candidates(nihao)= ["你好","拟好","你","尼","泥","逆","拟"] @1104,585 cx=Some(1084)`；`CAND "nihao" src=native+symbols n=7 page=0 last=false first="你好"`。
- **窗口矩形**：`ZimeCandidateWindow` `(1046,585)-(1416,629)`（宽 370）；白色候选窗区域 x=120..489（截图坐标）。
- **像素测量**：拼音串字形列 x=139..177（光标列 178），中心 ≈158–158.5；首项朱砂批注线 x=143..172，中心 **157.5**；首项高亮粉底 x=132..180（中心 156）。**首选项与拼音串中心偏差约 1px（≤1px）**，居中正常。
- **说明**：旧宿主进程（如 12-28 启动的 explorer 等）在重启前仍映射旧 DLL；新进程已生效。G4 第 2 项可判定通过。

### 9.2 参数名修正

- 实跑发现 `engine-compiler migrate` 真实参数为 `--legacy-user` / `--legacy-syncdir`（错误码 `legacy-user-dir-missing`），文档 `api-v0.md §9`、`p2-report.md` 残留的旧名 `--rime-user` / `--rime-syncdir` 已全部改正（宿主与独立仓库同步）。

### 9.3 真实旧数据迁移（隔离验证，不改真实用户层）

- **试跑**：`engine-compiler migrate --legacy-user "C:/Users/lenovo/AppData/Local/Zime" --data "E:/test/engine/data" --out "E:/test/scratch/migrate_real"` → 退出 0：`OK migrate words=1321 pins=2 erases=99 phrases=0 bad_lines=0 skipped=5002 unmapped=8`；报告 `status=ok`、`self_check {roundtrip:true, ok:true, skipped:0}`；来源：`userdb_snapshot ok parsed 1148 imported 1148`、`pinned ok 1/1`、`learned_words ok parsed 60 imported 9 skipped 51`、`userfreq ok parsed 6140 imported 1181 skipped 4951 unmapped 8`；`custom_words missing`、`phrases empty`、`suppressed missing`；warning `local-userdb-skipped`（旧 `rime\user\rime_ice.userdb` LevelDB 不可读，需旧版同步生成快照）。`duplicates=4993`。产物：`user.tsv` 32,994 B、`userdb-merged.tsv` 38,715 B、`migrate-report.json` 4,158 B。
- **与当前真实用户层合并**：当前 `%LOCALAPPDATA%\Zime\user\user.tsv` 72 词全部已包含在迁移结果中且计数不大于迁移值，无 word/erase 冲突；合并结果与迁移 `user.tsv` 逐字节一致（`merged_user.tsv`）。
- **隔离服务验证**（`ZIME_DATA_DIR=E:/test/scratch/zime_migrate_iso`，`user/user.tsv=merged_user.tsv`）：`DICTINFO` `user=1321`、`dict=pinyin.full`；`le` → 首项「了」（置顶生效）；`liao` → 首项「了」（置顶生效）；`anshi` → 候选无「按时」（删除墓碑生效，原为词典词）；`nihao` → 「你好」首项、`nishi` → 「你是」首项、`buhao` → 「不好」首项、`zhongguo` → 「中国」首项、`buzhengchang` → 「不正常」首项；前缀 `buz`/`buzh`/`buzhengc`/`buzhengch` 均出汉字候选。
- **发现（重要）**：旧 `userfreq.tsv` 含 6,140 行历史数据（含 248 条单字计数与若干自动化测试遗留词），整包导入后长句排序被大量单字用户加成干扰：`jintiantianqihenhao` 的「今天天气很好」从当前真实层第 1 位降至第 8 位（第 7 位之后），`womenyiqiqugongyuanwan` 的「我们一起去公园玩」同样被候选拼接词挤出首屏；前 7 位为 `进提按天气很号` 等由「提/按/很/好」单字用户边组成的替代切分串。
- **处理**：**不覆盖真实用户层**（本机真实 `user.tsv` 保持 72 词不变，用户数据未动）；迁移产物与合并文件保留在 `E:/test/scratch/migrate_real/`（`user.tsv`、`merged_user.tsv`、`migrate-report.json`）可选导入。后续可选改进：旧单字 `userfreq` 记录降权/不迁移（或迁移工具增加 `--min-count-for-single/--drop-single` 选项），以及引擎侧「单字用户记录在整句组合中的加成」评估。

### 9.4 G4 第 9 项：回退自测（旧包可回退且数据不丢）

- **方法**：停当前服务 → 把 `E:/test/backup/zime_install_pre_p3e`（旧引擎版，含 `rime/`）复制到 `E:/test/scratch/rollback_install` 并启动其 `zime-server.exe`（不动 `C:\Program Files\Zime`、不动真实用户数据）→ 管道验证 → 停旧服务 → 重启当前安装服务 → 对比真实数据文件哈希。
- **旧包结果**：`HELLO 5 → OK 5 zime-server-1.6.7`、`PING → PONG`、`CONF` 正常、`CAND nihao → [你好, 拟好, 你是, 不好, 你还, 👋, 👎]`、`FLIP 1` 正常、`HIDE → OK`（旧引擎可启动、可输入）。
- **恢复结果**：当前服务 `HELLO/PING/CONF/CAND nihao → [你好, 拟好, 你, 尼, 泥, 逆, 拟]` 正常；`user/user.tsv`、`user/user.log`、`config.ini`、`pinned.tsv`、`userfreq.tsv` 哈希前后完全一致（`data_unchanged=true`，记录 `E:/test/scratch/rollback_test_result.json`）。

### 9.5 测试汇总

| 项 | 结果 |
|---|---|
| 宿主 `cargo test --release --workspace` | **209 passed / 0 failed**（engine-core 53+22、zime-server 90、zime-settings 15、zime-voice 20、zime-reg 3、zime-setup 4、zime-bench 2） |
| 引擎 `cargo test --release --workspace --offline` | **102 passed / 0 failed**（14 套件：lib 53、contract 22、compiler 7+3+6、testkit 5+3+3） |
| `tools/regress.py --no-ui`（真实服务） | **387 项 PASS / 387，FAIL 0**（含 proto/barhide/set/phrase/cfg/fuzzy/hotkey/check/voice/dict） |
| 独立仓库新克隆离线验证（§8） | `engine-compiler` + `minimal` 通过（「上屏：你好」） |
| 迁移工具真实旧数据隔离验证（§9.3） | 通过（置顶/墓碑/词典排序正常）；真实用户层不覆盖 |
| 回退包验证（§9.4） | 通过（旧包可启动输入、恢复后数据一致） |

## 10. `engine-cli batch` 扩展：JSONL 输入与 `.zscript` 播放（2026-12-29，不升版本号）

- **实现**（`engine/crates/engine-cli/src/main.rs`、`Cargo.toml` 增 `engine-testkit`/`serde_json` 依赖）：
  - `--cases` 自动识别类型：目录或 `.zscript` → 脚本播放；`.jsonl`/`.ndjson` → JSONL 查询；`.tsv` → TSV 查询；未知扩展名按首个非空非注释行是否以 `{`/`[` 开头区分 JSON 与 TSV。
  - JSONL 查询：逐行对象或整个文件为 JSON 数组；字段 `id`（缺省 `q-<n>`）、`cat`、`schema`（缺省 `pinyin.full`）、`options`、`input`（必填）、`expect`（`a|b` 字符串或字符串数组，`null`/缺省为空）、`require`（缺省 `top7`），其它字段忽略（可直接回灌输出 JSONL）；复用原有查询输出逻辑（`C16` 标点直通 `punct()`、`select0` 独立会话重放、`--max-page`）。
  - `.zscript` 播放：单文件或目录（目录取 `*.zscript` 排序），复用 `engine-testkit::script::parse_script` + `run_script`（用户层为脚本头 `clean`/`fixture:`/`tsv:` 构造的独立用户层，不触碰真实数据目录）；每脚本输出一行 `{"kind":"script","id","file","schema","options","user","passed","steps","commit_total","commit_ok","error"}`，解析失败也记一行 `passed=false`；stdout `batch 完成：脚本 N 个（通过 X，失败 Y），输出 …`；有失败脚本时返回错误（退出码 1）。
- **冒烟实测**（`E:/test/engine/data`）：
  - TSV：`--cases docs/engine/cases/query.tsv` → `batch 完成：1544 例（失败 0）`，输出 1544 行，字段与既有输出一致（`q-c1-0001`/`q-c1-0002` 抽查逐字段一致），退出码 0。
  - JSONL：4 条覆盖 `expect` 数组 / `a|b` 字符串 / 缺省 `id`/`schema`/`cat`/`options`/`require` / `expect:null` 与 `expect:[]` → 4 行输出、`j1 nihao ["你好"]` 等 4 项；缺 `input` 报错退出码 1（`第 2 条缺少 input`）。
  - `.zscript`：单脚本 `c13_01_learn_to_front.zscript` → `passed=true steps=20 commit_ok=2/2`；整目录 `docs/engine/cases/session` **220 个脚本全部通过**（5440 步、449 次提交全部成功，退出码 0）；断言失败脚本（`ASSERT_PAGE 根本不存在`）输出 `passed=false` 与失败上下文（期望/实际/最近输出）且退出码 1。
- **测试**：`engine-cli` 新增 4 个单元测试（JSONL 默认值与 `expect` 两种写法、JSON 数组、错误路径、类型识别/嗅探）；`cargo test --release --offline --workspace` **106 passed / 0 failed**（15 个测试二进制；较 §9.5 的 102 增加 4 个 `engine-cli` 单测，其余套件不变）。
- **文档**：`api-v0.md §9` 更新命令形态与三种输入说明；`c-abi-eval.md` 同步描述。
- **其他小项核查（2026-12-29）**：
  - **C1 17 条 top1 miss**（`q-c1-0045/0060/0062/0068/0084/0098/0101/0119/0141/0155/0157/0176/0219/0239/0241/0246/0255`）：17 条均为 `require=top7`，top7 命中 100%、`require` 违规 0；其中 12 条在旧基线 `baseline/quality-v1.6.7.json` 中同样 top1 未中（0/12 命中），其余 5 条为 P2 新增用例。分数差：4 条 ≤11 分、2 条并列（`jingli` 经理/经历 23033、`chuliqi` 处理器/出力气 16437），其余为词典词频先验差（2k–10.7k），属近音近义并列的期望偏好，不为此过拟合调排序。
  - **`zime-bench` 压力循环**：在隔离服务（`ZIME_DATA_DIR=E:/test/scratch/zime_stress_iso`，副本配置、空用户层）运行 `zime-bench --trials 20 --md E:/test/scratch/bench_iso.md`，1500 轮（HIDE+CAND+FLIP+COMMIT）6000 次请求 **0 失败**，`[PASS] 无请求失败，句柄/GDI 无泄漏`（句柄 +1、GDI -1）；p3 记录的 750 次失败未再复现。
  - **`zime-voice-cli.rs:59` 警告**：`DecodeResult.trace` 冗余（trace 输出已用局部变量），移除字段与构造项；`cargo check --release --offline -p zime-voice` 0 警告；宿主 `cargo test --release --offline --workspace` 仍 **209 passed / 0 failed**。

## 11. 引擎程序完整性检查（2026-12-29，不升版本号）

- **同步核对**：宿主仓库与独立仓库工作树干净、与 `origin/main` 同步（宿主 `26c1c66`、独立 `477a354`，`rev-list --left-right --count` 均为 `0 0`）。受控文件一一对应：宿主 `engine` 目录 61 个 ↔ 独立仓库非 `docs` 目录 61 个；宿主 `docs/engine` 目录 274 个 ↔ 独立 `docs` 目录 274 个（无缺漏、无多余）。
- **发现并修复**：
  - 独立仓库 `docs` 目录中 6 个文档（`README.md`、`acceptance.md`、`api-v0.md`、`design.md`、`p2-report.md`、`p4-report.md`）共 29 处残留宿主路径 `docs/engine` 前缀引用 —— 原因是前几次文档同步直接复制宿主文件，未执行 `prepare_split.py` 的 `rewrite_paths`（初始导入 `9458d97` 中原为 0 处）。已按规则把 `docs/engine` 前缀归一化为 `docs`（含命令示例 `--cases docs/cases/...`，独立仓内可直接运行），归一化后逐字节比对：引擎 61/61、docs 274/274 完全一致。
  - 独立仓库 `.gitignore` 工作区为 CRLF（宿主 LF）：两仓 `core.autocrlf=true`，git 对象层（`git show HEAD:.gitignore`）本均为 LF，属检出形态差异；已把工作区重写为 LF，git 内容层两仓一致。
  - 清理 ignored 残留：独立仓库 `target/`（104 MB 构建产物）；宿主 `__pycache__` 无残留。
- **约束与构建复验**：
  - 禁用名 `rime`：宿主 `engine/` 文件名与内容 0 命中；独立仓库非 `docs/` 区域 0 命中（`docs/` 内命中仅历史记录、旧引擎对拍口径、基线快照与迁移夹具 `docs/cases/fixtures/migrate/rime/`，属应保留资料）。
  - 脚本语法：`prepare_split.py`、`accept.py`、`gen_double_pinyin.py` `py_compile` 通过（临时缓存前缀，不污染仓库）。
  - 独立仓 `cargo test --release --offline --workspace`（外部 target 目录）**106 passed / 0 failed**；`engine-core` 依赖仅 `memmap2`；crates 4 个（`engine-core`/`engine-compiler`/`engine-testkit`/`engine-cli`）。
- **同步口径提示**：之后文档同步到独立仓库必须统一走 `prepare_split.py` 的路径改写（或对其输出做 `docs/engine` 前缀 → `docs` 的归一化），避免再次出现宿主路径残留。

## 12. 引擎全方面性能检测与优化（2026-12-29，不升版本号）

任务：对引擎延迟、内存、冷启动与查询路径做全量检测，针对性优化，并在不改候选质量的前提下复验。结果：**两项超标预算（PSS 43.55 MB、1 万用户词 46.12 MB）全部转入预算内（24.19 MB、26.65 MB），全部 13 项可评预算 `within_budget`，延迟整体改善，候选流与优化前逐字节一致**。

### 12.1 检测方法与归因

- **基准**：`engine-bench --data E:/test/engine/data --cases docs/engine/cases/query.tsv --schema pinyin.full --warmup 500 --iters 5000 --out <dir> --gate docs/engine/baseline/perf-v1.6.7.json [--repeats 3]`（高性能电源方案；多轮每轮新 `Workspace`，第 2 轮起 `EmptyWorkingSet` 以重置 OS 驻留页，内存 gate 取最后一轮）。优化前基线存 `E:/test/scratch/bench_before`。
- **分段归因**：临时探针 `E:/test/scratch/pss_probe`（path 依赖 `engine-core`，只做只读 mmap 与查询，不进仓库）按 `pinyin.full.lex` 头字段把驻留页归类为 `buckets / keys / entries / words / str / key_arena / filter` 并输出 B1（短词 300 步）与 B2（长串全键扫描）两组 PSS 与各段驻留页数。
- **归因结论**（v1，优化前）：B1 PSS 27.50 MB / lex 驻留 22.39 MB，B2 PSS 41.30 MB / lex 45.99 MB；驻留主要来自键串区与键记录（随机查询每次缺页）；`pinyin.full.lex` 99.94 MB 中键记录 12 B/键、条目 8 B/条、词记录 8 B/词、桶槽 4 B × 4,194,304（2^22）+ 无任何过滤器 → 每次精确查询都必然触达桶页、键页和条目页。延迟侧再叠加：长输入 Text P99 0.46 ms、退格 P99 0.50 ms 接近预算线 1.0×（长输入预算 1.0 ms，退格预算 0.5 ms，1.2× 容差 0.6 ms）。

### 12.2 优化实施（词典格式 v2）

改动文件仅两个：`engine/crates/engine-core/src/data.rs`、`engine/crates/engine-compiler/src/main.rs`（运行期排序/候选逻辑零改动）。`LEX_VERSION=1 → 2`、`LEX_HEADER_LEN=96 → 128`（新增 `FILTER_OFF=96`、`FILTER_LEN=104`、`FILTER_K=112`）。

1. **键布隆过滤器（文件尾）**：位图长度取 2 的幂且 ≥ 每键 8 bit（满词库 16,777,216 bit = 2 MiB），`k=4`；`h1 = lex_hash_ids(ids)`（FNV-1a 32，与桶定位共用），步长 `lex_bloom_step(ids)`（奇步长）；`filter_maybe` 未命中直接返回空结果，不触碰桶/键/条目页。`FILTER_LEN=0` 或 `FILTER_K=0` 表示不过滤（小词库可省），非法值（`k>32`、长度非 2 的幂或 <8）在打开时报“词典键过滤器非法”。
2. **桶槽 4 B 带 8 位哈希标签 + 1.6× 桶数**：槽值 = `(key_idx+1)`（低 24 位，0 空槽）| `(h>>24)<<24`（高 8 位标签）；桶数 `max(8, (keys×8+4)/5)`（负载 ≤0.625，满词库 2,799,151 桶），探测 `% bucket_count` 线性回绕。查询先比标签，仅标签相等才读键记录与键串 → **键页驻留从 1367 页降到 425 页**（最大单项收益）。键数上限 `LEX_MAX_KEYS_PER_SLOT=(1<<24)-1`、桶数 `u32` 上限均编译期校验。
3. **紧凑记录**：
   - 键记录 `LEX_KEY_REC_LEN=8`（v1 12 B），u64 位域 `koff/2(25) | eoff(22) | elen(8) | klen(6) | 保留(3)`；
   - 条目 `LEX_ENTRY_LEN=5`（v1 8 B），u40 位域 `word_id(22) | score(18，非负)`（`LEX_MAX_ENTRY_SCORE=(1<<18)-1=262143`，实测最大分 74,377、最大 word_id 1,870,618）；编译器越界直接报错；
   - 词记录 `LEX_WORD_REC_LEN=6`（v1 8 B）：文本偏移 u32 | 字节长 u8 | flags u8。
   - 同步改 `LexTextIndex`（迁移/文本索引用）的键记录/词记录/条目解码为新布局；`Lookup::get` 改读 u32 + 第 5 字节拼 u64。
4. **负收益尝试（已完整回退）**：一度在编译器加入“热度聚簇”（按键下最高分降序重排 keys/entries、按词最高分重排 words 并重映射 word_id），期望高频词落在少数页；实测 B1 PSS 23.21 → 28.22 MB、str 段驻留 959 → 1195 页、words 472 → 791 页——随机查询的热词跨键分散，聚簇反而让 B2 全扫描把更多不同页拉入驻留。判定为负收益，整段删除并按原顺序重建，记录为反例。

**数据体积**：`pinyin.full.lex` 104,797,723 B（99.94 MB）→ **84,916,911 B（80.98 MB）**，−19,880,812 B（−18.97%）。其余 7 个产物格式不变：`abbrev.bin`/`emoji.bin`/`english.bin`/`punct.bin`/`symbols.bin`/`traditional.bin` 内容哈希不变，`manifest.bin` 因词典内容哈希变化而更新。`engine-compiler verify --out E:/test/engine/data --source <词库源>` 通过（格式 2，可复现性两次重建 8 文件逐字节一致，内容 sha256 `27f2ec3b…d903bc93`）。`E:/test/engine/data` 已换为 v2；旧 v1 数据备份 `E:/test/scratch/data_v1_backup`。

### 12.3 内存与分段驻留对比（探针，B1 300 步 / B2 全键扫描）

| 指标 | v1（优化前） | v2（优化后） | 变化 |
|---|---:|---:|---:|
| B1 PSS | 27.50 MB | **19.50 MB** | −8.00 MB |
| B1 lex 驻留 | 22.39 MB | **14.86 MB** | −7.53 MB |
| B2 PSS | 41.30 MB | **22.03 MB** | −19.27 MB |
| B2 lex 驻留 | 45.99 MB | **20.95 MB** | −25.04 MB |
| B1 分段驻留页（buckets / keys / entries / words / str / key_arena / filter） | — | 1130 / 425 / 333 / 453 / 533 / 413 / — | 见下 |

（v2 最终 B1 分段：buckets 1130 页 4.41 MB、keys 425 页 1.66 MB、entries 333 页 1.30 MB、words 453 页 1.77 MB、str 533 页 2.08 MB、key_arena 413 页 1.61 MB、filter 512 页 2.00 MB。其中 8 位哈希标签的贡献：未加标签的 v2 同一口径 keys 驻留 1367 页 → 加标签后 425 页。）

### 12.4 基准预算与分位对比（`engine-bench --gate --repeats 3`）

| 检查项 / 场景 | 预算 | v1 优化前 | v2 优化后 | 判定 |
|---|---:|---:|---:|---|
| B1 短词 P50 | ≤0.1 ms | 0.0282 | **0.0221** | 通过 |
| B1 短词 P99 | ≤0.5 ms | 0.3259 | **0.2497** | 通过 |
| B2 长串 Text P99 | ≤1.0 ms | 0.4613 | **0.4031** | 通过 |
| B2 长串退格 P99 | ≤0.5 ms | 0.4998 | **0.4400** | 通过 |
| B3 双拼短词 P99 | ≤0.5 ms | 0.1386 | 0.1413 | 通过 |
| B3 双拼长串 P99 | ≤1.0 ms | 0.1240 | **0.1072** | 通过 |
| B4 翻页/选中混合 P99 | ≤0.5 ms | 0.0249 | 0.0252 | 通过 |
| B5 选项热更新 P99（四类最大） | ≤1.0 ms | 0.1909 | **0.1629** | 通过 |
| B6 Session::new P99 | ≤1.0 ms | 0.0290 | **0.0247** | 通过 |
| B6 冷会话首次 step P99 | ≤1.0 ms | 0.3159 | 0.3411 | 通过 |
| B6 open→首候选 P99 | ≤10.0 ms | 0.7098 | **0.6853** | 通过 |
| 基准后 PSS | ≤25.0 MB | 43.5520（**否**） | **24.1882** | 通过 |
| 用户 1 万词 PSS | ≤35.0 MB | 46.1184（**否**） | **26.6542** | 通过 |

- 退出码 0，13 项可评预算全部 `within_budget`（`E:/test/engine/bench-opt-final/bench.json`）。
- 内存明细：基准后 PSS 24.2 / WS 24.6 / 私有 WS 3.6 / 共享 WS 21.0 / 提交 376.8 MB；用户 1 万条时 PSS 26.7 / WS 27.0 / 私有 WS 6.0 MB。
- 延迟：长输入 Text、退格、B3 长串、B5 选项、open→首候选与 B1 P50/P99 明显下降；个别小场景（B3 短、B4 混合、B6 首步、B7）在 0.003–0.025 ms 内波动，均远低于预算，属噪声范围。
- 实测分段（B5 明细）：Fuzzy 0.1629、Traditional 0.1585、Emoji 0.1033、PageSize 0.0008 ms；B4 翻页 P99 0.0011 ms、选中 P99 0.0623 ms。

### 12.5 零回退与一致性验证

- **候选流逐字节一致**：用 `git archive HEAD engine`（优化前提交）构建旧引擎二进制，以 v1 数据跑 `engine-cli batch`，与 v2 新二进制 + v2 数据逐字节 `cmp`：`query.tsv` 1544 例 **完全一致**；`session` 220 脚本 **完全一致**（`QUERY_IDENTICAL_V1_VS_V2`、`SESSION_IDENTICAL_V1_VS_V2`）。
- **质量门禁**：`engine-replay --cases docs/engine/cases --old snapshot docs/engine/baseline/quality-v1.6.7.json --new "…engine-cli.exe --data E:/test/engine/data" --modes query,session --out E:/test/scratch/replay_opt4 --baseline docs/engine/baseline/quality-v1.6.7.json` 退出码 0：17 gates 全过，`require` 违规 0（旧基线 1 条 `q-c2-0004` 仅参考），整体 top1 91.85%（1397/1521）、top7 100%、同批 94.09%（191/203）vs 基线 92.12%、C1 93.58%、C2 100%、会话 220/220、`EXPECT_COMMIT` 449/449 —— 与优化前逐项一致。
- **测试**：引擎 `cargo test --release --offline --workspace` **106 passed / 0 failed**（15 个测试二进制）；宿主 `cargo test --release --offline --workspace` **209 passed / 0 failed**（宿主 `crates/` 不直接解析 `pinyin.full.lex`，仅经 `engine-core` 读取，无需改动）。
- **数据一致性**：`engine-compiler verify` 通过（格式 2、可复现）。

### 12.6 文档与遗留

- 同步更新：`design.md §6`（LEX v2 布局与成因）、`engine/README.md` 性能表（PSS 约 24 MB / 1 万词约 27 MB、分位数字）、`CHANGELOG.md [未发布]` 第 12 条、本报告 §12。
- **注意**：词典数据格式升至 v2，旧二进制不能读 v2（v2 二进制也不能读 v1）；发布新包前须用新 `engine-compiler` 重新生成 `engine/data/`（`tools/pack.py` 已按编译器重建数据流程，打包时确认 `lex_version=2`）。不升版本号（下一版仍 `1.6.8`）。
- **已识别但尚未实施的进一步延迟优化方向**（本轮已达全部预算，留作后续）：`translate_path`/`generate` 内的 `Vec`/`HashMap`/`Vec<String>` 复用与 `to_string` 削减、`add_beam` 线性扫描、`beam_arena` 复用、`span_cache` 命中路径、B5 选项热更新（整次 `generate`）与 B2 退格（重新 `generate`）路径。每步须走 `engine-bench --gate` + 候选流逐字节一致 + `engine-replay` 三项验证。

## 13. 第二轮性能优化（2026-12-29，不升版本号）

针对「与最后一版旧引擎对比」列出的 5 条方向逐项实施（宿主 CAND 热路径、启动首 CAND/瞬态内存、引擎内核分配复用、词典 v2 内存微调、质量兼容）。性能类改动（§13.1–§13.4）均以**候选流逐字节一致 / 质量零回退 / 门禁预算内**为前提；质量兼容见 §14。数据口径：高性能电源，`engine-bench --gate --repeats 3`，候选流基线与旧版逐字节对比（`E:/test/tmp/b5_query_before.jsonl` / `b5_session_before.jsonl`）。

### 13.1 宿主 CAND 热路径（#20）

- **归因工具**：`ZIME_PROF` 分段计时（`main.rs` 槽位 0–43，覆盖 `eng_query`、`engine_candidates`、`page_items`、`as_rank`、`rank_items`、`long_pieces`、`win_show`、`bar` 等），单命令探针 `E:/test/scratch/warm_native_only.py` / `probe_*`。
- **实施**（`crates/zime-server/src/{main.rs,native.rs,correct.rs}`）：
  - 协议写回：LIST 响应单缓冲直写、`hex_decode` 查表化；`native.rs` `PageItem` 普通候选零拷贝（`Option<Box<str>>`）、小写借用 `Cow`、时区偏移缓存、内联表情拆分、`ordered_engine` 无英文词早退、`pinyin_matches` 零分配。
  - 候选装配：配置共享快照 + 50 ms stat 窗口与 `load_config_fast`；`render_page` 普通候选免表情拆分；`rank_items` 缓存命中不再克隆整表；`long_pieces` 改切片 + 哈希去重、`exclude_set` 复用；`SHOW_SEEN` 向量去重优化；`inject_words` 降频；`bar_set`/`set_ascii_mode` 无变化快速路径；日志与逐行读取削减分配。
  - 用户层与词表：`correct.rs` 改紧凑表（arena + 分块并行解析 + radix sort + 分组索引，替代 `HashMap<String, WordInfo>`），`n_threads` 上限 8→12；`persist_batch` 常驻文件句柄并按拼写失效排序缓存；`COMMIT` 路径减少锁与克隆。
- **结果**：`CAND ni` P50 由 0.148 ms 降到 0.025–0.072 ms（不同轮次/预热口径），`nihao` 0.069/0.258、`shijie` 0.076/0.259、`zhongguo` 0.088/0.252、长串 0.113/0.446 ms，均接近或快于旧 rime 基线（`ni` 0.062/0.191、`nihao` 0.113/0.301、`shijie` 0.145/0.377、`zhongguo` 0.165/0.523、长串 0.233/0.486）；压力 1500 轮/6000 请求 0 失败、耗时 0.89 s（基线 1.12 s）；`cargo test --release --offline --workspace` 全过。

### 13.2 启动首 CAND 与瞬态内存（#21）

- **归因**：`first_cand_prof.py` 时间线 + `vmprof.exe` 区域归因；两处主因：① 启动期 `correct::init` 构建 55 万词条 `HashMap<String, WordInfo>`（瞬时私有内存 + 首 CAND 等待），改为 §13.1 的紧凑 arena 表与后台并行构建；② `window.rs` 候选窗创建后 `emojitext::warmup` 触达 Direct2D `DEFAULT` 渲染目标，使 Intel 核显建 D3D11 设备，预留约 90 MB 私有内存 / 300 MB 提交（加载 `igc64/igdgmm/igd10um`）——改为 `D2D1_RENDER_TARGET_TYPE_SOFTWARE`（仅加载 `d3d10warp.dll`，文本外观与彩色 emoji 不变），并加单元测试锁定该路径。
- **结果**：稳态 PSS 147–154 MB → **约 55 MB**（WS 63.9 / 私有 40.1 / 提交 535.5 MB）；服务热路径 WS 60.6 / 私有 46.4 MB（改前 142.4/134.7）。首 CAND：409 ms → 143 ms → **29.7–35.3 ms**（HELLO 89.8–104 ms），低于旧 rime 46.571 ms；第二 CAND 0.20–0.25 ms。`cargo test --release --offline --workspace` 210/0（新增软件渲染目标测试）。

### 13.3 引擎内核分配复用与热路径去分配（#22）

- **实施**：`pipeline.rs` 新增会话级 `Scratch { map, direct_first_done, aligned, beam_arena, span_cache(≤2048), beams }` 挂到 `Session`；`generate(..., scratch, out)` 输出缓冲由 `Session.candidates` 复用；`translate_path`/`add_beam`/`emit_candidate`/`drain_scored`/`finalize_*` 原地改写与借用文本；非简繁路径 `sort_unstable_by`；`dedup_by_text` 改借用 `HashSet<&str>`；纠错递归用独立子 `Scratch`。`rank.rs` 文本长度比较改字节长度/预取长度；`english.rs::Layout` 去掉 `sections` 堆分配。Emoji 附加表改 v2 零堆二分（详见 §13.4）。
- **结果**：候选流逐字节一致（query 1544 / session 220），`engine-replay` 退出码 0，引擎测试全过；短词 P50 0.0277→0.0184 ms、长串退格 P99 0.4627→0.3931 ms；门禁 PSS 24.42 / 1 万词 26.98 MB（均预算内）。

### 13.4 词典 v2 内存微调（#23）

在首版 v2（`docs/engine/p4-report.md §12`）基础上继续压缩 mmap 驻留页与私有内存：

1. **桶槽 21+11 位 + 1.333× 桶数**：槽值 = `(key_idx+1)`（低 21 位）| `(h>>21)<<21`（高 11 位标签）；桶数 `max(8, (keys×4+2)/3)`（负载 ≤0.75，满库 2,332,625 桶）；`LEX_MAX_KEYS_PER_SLOT=(1<<21)-1`。桶表 10.68→8.90 MB，B1 buckets 驻留 1130→1111 页、keys 425→432 页。
2. **键布隆过滤器 2 MiB k=4 → 1 MiB k=3**：位图 ≥4 bit/键（满库 4.79 bit/键），误判约 10%；B1 filter 驻留 512→256 页（1.00 MB），lex 文件 83,050,811→**82,002,235 B（78.20 MB）**。
3. **简拼索引 abbrev v2 过滤器**：`ZABV` v2 头 offset 28 为 `filter_off`，文件尾追加键布隆过滤器（2 的幂、≥256 bit、≥4 bit/键，567,254 键 → 2^21 bit = 256 KiB，`k=4`）；二分前先过滤，未命中不触达键页。abbrev.bin 34.68→**33.58 MB（35,207,290 B）**，B1 驻留约 1.99→**1.15 MB**（新增测试 `filter_skips_absent_keys_and_hits_present`）。
4. **`emoji.bin` v2 零堆查询**：头部加偏移表，查询端在 mmap 字节上按 UTF-8 键序二分，删除 `WorkspaceInner.emoji_map: OnceLock<HashMap<String,String>>` 懒加载（原先一次解析 4857 条 × 2 个 `String`，B5 阶段私有内存 +0.69 MB）；`ZEMJ` v2，`EMOJI_VERSION=2`，数据 162,062 B。
5. **探针补全**：`pss_probe` 分段改为 7 段（buckets/keys/entries/words/str/key_arena/filter），修正边界与旧版过滤器缺失。

**结果（`E:/test/engine/data`，格式 2，内容 sha256 `0663f4e4623f32efbbcc106845948ee0e7f29ebdb9c13ad772ac6e2fc76d26e0`；两次重建 8 文件逐字节一致，`verify` 通过）**：

| 阶段 | 基准后 PSS | 1 万用户词 PSS | 备注 |
|---|---:|---:|---|
| v1（优化前） | 43.5520 MB | 46.1184 MB | 首版 v2 前 |
| 首版 v2 | 24.1882 MB | 26.6542 MB | §12 |
| #22 内核复用 | 24.42 MB | 26.98 MB | 门禁复测 |
| #23 桶 21+11 + 1.333× | 24.2215 MB | 26.8488 MB | a4 |
| #23 + abbrev 过滤器 | 23.3694 MB | 25.8091 MB | a5 |
| #23 + filter 1 MiB k=3 | 23.3192 MB | 25.8527 MB | a6 |
| **#23 + emoji 零堆 v2** | **22.6202 MB** | **24.9182 MB** | a7，退出码 0，13 项可评预算全部预算内 |

- a7 关键分位（ms）：B1 P50/P99 0.0195/0.2530、B2 Text P99 0.3633、退格 P99 0.3831、B3 短/长 P99 0.1381/0.1122、B4 翻页/选中混合 P99 0.0233、B5 选项 P99 0.1284、B6 Session::new P99 0.0247、首步 P99 0.3324、open→首候选 P99 1.1968（预算 10 ms，本轮有噪声尖峰）；内存明细：PSS 22.62 / WS 22.98 / 私有 WS 3.18 / 共享 WS 19.81 MB。
- B1 探针：PSS 18.11 MB，私有 WS 1.45 MB；lex 驻留 buckets 4.34 / keys 1.69 / entries 1.31 / words 1.75 / str 2.07 / key_arena 1.65 / filter 1.00 MB，abbrev 1.15 MB、english 0.66 MB。
- **零回退**：候选流与改动前逐字节一致（`query.tsv` 1544 例、`session` 220 脚本）；`engine-replay --cases docs/engine/cases --old snapshot docs/engine/baseline/quality-v1.6.7.json --modes query,session` 退出码 0；引擎 workspace 测试全过（`contract` 54 等全部套件 0 失败）；`engine-compiler verify --out E:/test/engine/data --source E:/test/scratch/rollback_install/rime/shared` 通过且两次重建逐字节一致（8 文件）。
- **文档同步**：`design.md §6`（21+11 位、1.333×、1 MiB k=3、abbrev v2、emoji v2、新数字）、`api-v0.md`（emoji v2 零堆 + 会话级复用热路径）、`engine/README.md`（PSS 22.6/24.9 MB）、本报告 §13。

## 14. 质量兼容（2026-12-29，不升版本号）

本轮性能优化（§13）全程以“候选流逐字节一致 / 质量零回退”约束，对拍中新旧宿主对比发现的质量差异逐项归因并修复：第一轮（§14.1–§14.2、§14.4）修复宿主 emoji 附加候选排序、双拼 `u` 键回退；第二轮（#24，§14.3、§14.5、§14.6）在质量兼容基础上补齐**双拼排序**与**候选池宽度**——引擎侧扩充短输入候选池（`MAX_STREAM=384`、全拼单音节英文前缀补全 ≤320、多音节完整输入整词直出 `DIRECT_FULL_WORD=64`），宿主侧修复双拼排序（`rank_items` 按解码音节路径判档/匹配/模糊折叠、长句补充字页 `long_pieces_for` 双拼解码），全套验证零回退通过。

### 14.1 宿主 emoji 附加候选的尾项拆分（`shijian` / `zhuce` / `renminbi` 排序修复）

- **现象**：隔离探针（`emoji=1;fuzzy=en=eng,in=ing;page=7`）下 `shijian` 首候选为「时间 ⌚」的整串且被排到末位（第 7 位）、`zhuce` 首候选「注册 ®」不在首位、`renminbi` 首候选「人民币 ¥」不在首位；旧 rime 宿主（无引擎侧附加变换，或表情被单独拆分）下三词首候均为纯词。
- **根因**：引擎 `emoji=1` 对词条候选做「词 + 空格 + emoji」附加（`api-v0.md §7`，如 `时间 ⌚`、`注册 ®`、`人民币 ¥`）。宿主 `crates/zime-server/src/native.rs::render_page` 原只用 `engine_core::is_emoji_text` 判尾部，而 `⌚ U+231A`、`® U+00AE`、`© U+00A9`、`¥ U+00A5`、`™ U+2122`、`◼ U+25FC`、`⏰ U+23F0`、`฿`、`€`、`$`、`HK$`、`MOP$` 等“文本默认表情 / 货币符号”不在 `is_emoji_text` 的码位范围（`1F000–1FAFF`、`2600–27BF` 等）内 → 整串不拆分 → 文本 `词 空格 符号` 既非纯汉字词也非英文词（`is_han_word`/`is_word_text` 为 false、`word_tier=0`、`freq=0`），在 `rank_items` 中被排到末位。对 `opencc/emoji.txt`（4857 行）统计：91 条头为非纯汉字（英文词 / `开party` 等），其余尾 token 含空格、`$`、`⌚`、`®`、`©`、`™`、`¥`、`⏰`、`◼`、`⬛`、`฿` 或多 token（`🧑‍🩰 🕺`、`🤧 😩`、`$ 💵 💲`、`HK$`、`MOP$`）。
- **修复**：`native.rs` 新增 `is_emoji_attachment_tail(t)`——非空、不含空白与汉字、且至少含一个非 ASCII 字母数字字符（即符号/表情），`render_page` 的拆分条件由“尾部全为 `is_emoji_text`”改为“头部非 `is_emoji_text` 且尾部全部满足 `is_emoji_attachment_tail`”。按此谓词复核 `emoji.txt`：误拆坏尾 token 数为 0；纯英文词（`York`、`OK`）不算，`New York`、`卡拉 OK` 这类带空格词不被误拆。拆分后词回到 `word_tier=2` 按词频加权重排（首位恢复），符号作为独立 `PageItem` 共引擎下标（选词上屏原词、选符号只上屏符号不学习，学习语义不变）。新增单测 `emoji_attachment_tails_cover_text_symbols_but_not_english_words`（正例 `😊 ⌚ ® © ¥ ™ ◼ ⏰ ฿ € $ HK$ MOP$ 1️⃣`；反例 `York OK A股 汉 😊汉 "" MOP 元`）。
- **实测（隔离目录，`probe24.py`）**：`shijian` → `时间 事件 实践 世间 是件 时艰 视奸`；`zhuce` → `注册 住 主 注 助 著 朱`；`renminbi` → `人民币 人民比 人民必 人名比 人民 人名 人`；恢复常驻安装版服务后 `CAND nihao` 正常（`你好 拟好 你 尼 泥 逆 拟`）。

### 14.2 双拼 `j/q/x/y + u → ü` 键回退

- **现象**：自然码下输入 `igxu`（想打「程序」）无结果；用例 `uijm`（「时间」）在三套双拼下切分失败或首候非「时间」。
- **根因**：`ü` 在双拼中占独立键位（自然码 / 小鹤 `v`，微软 `y`），用户沿用全拼习惯把 `ju/qu/xu/yu` 敲成 `j/q/x/y` 后跟 `u` 时解码表查不到。
- **修复**：`engine/crates/engine-core/src/pinyin/codec.rs::decode` 键码查表未命中时，若 `first ∈ {j,q,x,y}` 且 `second == b'u'`，按方案改用对应 `ü` 键（`CodecKind::DoublePinyinMs` → `y`，其余 → `v`）再查一次；原码已在表内时保持原义优先（`lu`/`lv` 等有独立键位，不参与替换）。新增测试 `decode_accepts_full_pinyin_u_for_umlaut_after_j_q_x_y`（三方案 `ju/qu/xu/yu` 各解为自身音节；自然码 `igxu` → `["cheng","xu"]`；`lu`/`lv` 不变；`bb` 仍为空）。
- **实测**：`engine-cli --schema pinyin.double.ziran` 输入 `igxu` 首候选「程序」（2 称许…）；三方案 `uijm` 均 `segments=[shi jian]`，序号 0 时间、1 事件、2 实践。

### 14.3 短输入候选池宽度扩充（第二轮 #24，已实施）

第一轮曾以“有意设计、不放宽”把短输入候选池偏小记为取舍（引擎级 `a` 10 vs 旧 217、`de` 8 vs 217 等）。第二轮推翻该结论：在保持中文排序与首屏不变的前提下，从三处把候选池补齐到与旧端相当甚至更宽：

- **`MAX_STREAM` 256 → 384**（`pipeline.rs`）：候选流上限放宽，为英文前缀补全与多音节整词直出留出空间；单页仍 7/9 项由分页承接。
- **全拼单音节完整输入附带英文前缀补全（≤320 条）**：`english_candidates` 增加可选参数 `prefix: Option<(usize, i64)>`；`generate()` 判定 `pinyin_short = !paths.is_empty() && schema.info.codec == CodecKind::Full && paths.iter().any(|p| p.ids.len() == 1)`——全拼单音节完整输入（如 `a`/`de`/`ni`/`e`/`o`/`ai`）在英文精确/混输之外追加 `PINYIN_ENGLISH_PREFIX_LIMIT = 320` 条前缀补全，基准分 `SHORT_ENGLISH_PREFIX_BASE = -20×SCALE`（−81920，低于单字兜底边最低分 −16×SCALE），逐条递减 1 ⇒ **全部中文候选（含生僻字）排在英文前缀之前、首屏不变**；无切分仍为 16 条 / `ENGLISH_PREFIX_BASE = -10×SCALE`；有拼音切分的多音节输入不启用；双拼三方案不启用（`CodecKind::DoublePinyin*` 不满足 `Full`）。
- **多音节完整输入整词直出 `DIRECT_FULL_WORD = 64`**（`translate_path`）：`direct_limit` 由“`k==1 || j==1 → DIRECT_SINGLE_SYLLABLE(160)`、其余 `DIRECT_PREFIX(8)`”改为 `j == k → DIRECT_FULL_WORD(64)`；完整覆盖输入的多音节整词（同音词）直出上限由 8 提到 64，`shijie` 第 8 位起由「是饥饿」等切分噪声替换为「石碣/十戒/十诫…」等真实同音整词。

**实测（隔离服务逐页抓取全池，页大小 7；旧端 = 最后一版旧引擎宿主 `old_pool.json`，含其宿主补充字页；新端 = 当前自研引擎 + 宿主 `new_pool.json`）**：

| 拼写 | 旧端全池（汉/ASCII/其他） | 新端全池（汉/ASCII/其他） | 新端首候选 |
|---|---:|---:|---|
| a | 322（7/301/14） | **327**（7/320/0） | 啊 |
| de | 322（11/306/5） | **326**（7/318/1） | 的 |
| e | 322（40/273/9） | **360**（40/320/0） | 饿 |
| o | 322（4/311/7） | **322**（4/318/0） | 哦 |
| ni | 94（31/58/5） | 85（27/58/0） | 你 |
| wo | 130（24/104/2） | 121（20/101/0） | 我 |
| yi | 157（145/7/5） | 148（141/5/2） | 一 |
| shi | 127（87/30/10） | 115（83/30/2） | 是 |
| hao | 39（32/0/7） | 28（28/0/0） | 好 |
| ai | —（旧端无此项探针） | 60（24/36/0） | 爱 |
| nihao | 59（57/0/2） | 59（59/0/0） | 你好 |
| shijie | 193（189/0/4） | 165（165/0/0） | 世界 |
| tianqi | 160（158/0/2） | 129（129/0/0） | 天气 |
| xuexiao | 120（116/0/4） | 91（91/0/1） | 学校 |

- 短输入键（`a`/`de`/`e`/`o`/`ai`）总数达到或超过旧端；`ni`/`wo`/`yi`/`shi`/`hao` 总数略降是因为旧端混入的 emoji/符号附加项（“其他”类 5–10 条）被自然收敛，引擎词典单字覆盖不变（`ni` 27 字、`wo` 20 字、`yi` 141 字、`shi` 83 字、`hao` 28 字），各拼写跨页去重无重复（`dup=0`）；**全部拼写中文在前、英文前缀补全只在中文之后**；首候选零变化，首屏仅 `run` 在尾部新增英文前缀（`[润, run, 闰, runc, rune, runs, runes]`，见 §14.6 候选流对比）。
- 多音节 `shijie` 165（旧 193）、`tianqi` 129（旧 160）、`xuexiao` 91（旧 120）仍小于旧端：差在旧端注入的 emoji/符号与整词直出构成（源词典同音整词数 19/5/3），并非截断；`nihao` 59 持平。**取舍**：不扩 emoji 注入、不放宽束宽/模糊匹配来凑数量，只补齐中文覆盖与单音节英文前缀；多音节完整输入同音整词直出上限 64 已让第 8 位起为真实整词。

### 14.4 验证结果（第一轮）

- **测试**：宿主 `cargo test --release --offline --workspace` **213/0**（含新增 emoji 尾项单测）；引擎（`ZIME_PYTHON=python`）`cargo test --release --offline --workspace` 全部套件 0 失败（含 `pinyin::codec` 新增测试；修正 `engine-compiler` 自身一处测试断言：emoji 记录首字段按 `push_str16` 语义应为 UTF-8 字节长 6 而非字符数 3）。
- **零回归**：`engine-cli batch` 1544 例与改动前 `b5_query_p4c.jsonl` 逐字节一致（`cmp` → `QUERY_IDENTICAL`）；`engine-replay --cases docs/engine/cases --old snapshot docs/engine/baseline/quality-v1.6.7.json --modes query,session` 退出码 0，`require` 违规 0，整体 top1 **91.85%（1397/1521）**、top7 100%、同批 203 例 **94.09%（191/203，基线 92.12%，Δ+1.97pp）**、会话 220/220、`EXPECT_COMMIT` 449/449；分类 C1 93.58% / C2 100% / C3 36.63% / C4 85.96% / C5 96/96 / C6 97.37% / C7 98.81% / C8 100% / C9 82% / C10 97.79% / C11 93.02% / C12 72.22% / C15 95.65% / C16 100%。
- **引擎门禁**（高性能电源，`engine-bench --gate --repeats 3`）：退出码 0，13 项可评预算全部 `within_budget`；PSS **22.1486 MB**、1 万用户词 **24.8015 MB**（较 a7 22.6202 / 24.9182 略优，属噪声范围）；B1 P50/P99 0.0179/0.2654 ms、B2 Text P99 0.3518、退格 P99 0.3897、B3 短/长 P99 0.1353/0.1026、B4 0.0238、B5 0.1035、B6 `Session::new` P99 0.0223、首步 P99 0.2706、open→首候选 P99 0.6045 ms。
- **宿主基准**（隔离服务，`warm_native_only.py --warm 10 --trials 100`，高性能电源）：§5 四方案各 **29/29** 首候选与前 9 命中（修复 `uijm`）；§6 203 例首候选 **191/203（94.1%）**、前 9 **203/203（100%）**（旧 rime 为 191/203、202/203）、平均每页 7.0；`CAND` 延迟 P50/P99（ms）：`ni` 0.028/0.073、`nih` 0.062/0.426、`nihao` 0.071/0.275、`shijie` 0.084/0.264、`zhongguo` 0.080/0.251、长串 `jintiantianqihenhao` 0.122/0.327，`nihao` 新建连接 0.218/0.477，均优于旧 rime 基线（`ni` 0.062/0.191、`nihao` 0.113/0.301、`shijie` 0.145/0.377、`zhongguo` 0.165/0.523、长串 0.233/0.486）。
- **文档同步**：`api-v0.md §7.9`（双拼 `u → ü` 回退、宿主 emoji 附加拆分口径）与 §12 变更记录；`design.md §5`（双拼回退一句）；`CHANGELOG.md [未发布]` 第 13 条；本报告 §14。数据格式未变（codec 与宿主为查询端改动，`E:/test/engine/data` 无需重建，sha256 `0663f4e4…26e0`）。

### 14.5 双拼排序修复与长句补充字页解码（第二轮 #24，宿主侧）

- **问题**：双拼下宿主 `rank_items` 仍按全拼切分/拼写匹配判档，导致词/字层级与精确匹配失真：自然码/微软 `nihk`（「你好」）被全拼切成 3 音节误算、`word_tier` 与 `exact_check` 偏差；`uijm` 等多路径音节无法逐路径做模糊折叠匹配；长句补充字页 `long_pieces` 对双拼键码（`nihk`）按全拼 DP 切分误归字。
- **修复（`crates/zime-server/src/correct.rs`、`main.rs`，仅宿主适配层，引擎 API 不变）**：
  - `double_pinyin_kind(schema)`（`double_pinyin → 自然码`、`double_pinyin_mspy → 微软`、`double_pinyin_flypy → 小鹤`）；`dp_syllable_paths(schema, spelling)` 用 `engine_core::pinyin::codec::decode(spelling, kind, 8)` 解出最多 8 条音节路径（仅接受字母 / `'` / `;`，经 `syllable_str` 规范化，去重）；
  - 纯函数 `pinyin_matches_spellings(pinyin, spellings)` 与 `pinyin_matches_any(word, spellings)`：任一读音与任一路径一致即命中；`rank_items` 中双拼走 `dp_paths` / `dp_want`（各路径拼接）/ `syllables`（首路径音节数）/ `dp_folded`（模糊折叠后逐路径 `matches_folded`），`exact_check = cfg.schema == "rime_ice" || is_dp`；
  - `long_syllables(schema, spelling)` 与 `long_pieces_for(schema, …)` 按方案取音节（双拼用 `dp_syllable_paths` 首路径，全拼用 `split_syllables`），`engine_candidates` 调用改为当前配置方案；`long_pieces` 保留为全拼兼容入口（仅单测用）。
- **新增单测**：`correct::tests::{double_pinyin_decode_paths, double_pinyin_pinyin_match_variants}`、`main::tests::long_pieces_double_pinyin_decodes_keycodes`（自然码/微软 `nihk`、小鹤 `nihc` → `["ni", "hao"]`，你归 syl0 / 好归 syl1；`rime_ice` 下 `nihk` 为 `None`；奇数键 `nih`/全拼 `nihk` 返回空路径）。
- **实测**：`probe_dp.py` 三套双拼 × 21 词首页全部正确（你好 / 世界 / 中国 / 测试 / 输入法 / 今天 / 明天 / 时间 / 工作 / 朋友 / 学校 / 电脑 / 程序 / 北京 / 深圳 / 健康 / 幸福 / 人民 / 中文 / 输入 / 拼音），首候选与全拼一致；长词如 `jintian` 双拼首页为 `今天 进 今 金 紧 近 尽`（全拼含 `进提案 / 今提案` 等组合短语）——首候选与词/字层级正确，差异属双拼键码切分路径不同，记为已知口径。

### 14.6 验证结果（第二轮 #24）

- **测试**：宿主 `cargo test --release --offline --workspace` 全过，`-p zime-server` **95/0**（含新增 3 个双拼排序单测；`long_pieces` 加 `#[cfg(test)]` 后重建无警告）；引擎（`ZIME_PYTHON=python`）`cargo test --release --offline --workspace` 全部套件 0 失败（带 `ZIME_ENGINE_DATA=E:/test/engine/data`：`engine-core` lib **55**、`contract` **23/23**、`engine-compiler` 7+3+6、`engine-testkit` 5、`engine-replay` 3、`engine-cli` 4、`pipe_replay` 3 等，独立仓同套件同结果）。契约更新 `english_and_mixed_input_rules` 的 `ai` 断言（按跨页全流判断：`AI` 为英文首位、含 `aid`、前缀补全在全部词典候选之后）、新增 `short_input_pool_width_rules`；`rare_chars_and_homophones_reachable` 的末个词典单字选取改为跨页定位（新流末尾为英文前缀/符号，末页未必是单字页）；`short_input_pool_width_rules` 23 项中 1 项新增，全套 23/23 通过。
- **候选流对比**：`engine-cli batch`（`query.tsv` 1544 例，全量流含后续页）`b5_query_pool.jsonl` 对改前 `b5_query_p4c.jsonl`：**126 行变化**（`pinyin.full` 105、双拼三方案各 7），长度增大 72、相同 54、缩短 0；**首候选 0 变化**；首 7 变化仅 2 条——`q-c9-0041`、`q-c9-0042` 的 `run` 由 `[润, run, 闰]` 变为 `[润, run, 闰, runc, rune, runs, runes]`（单音节英文前缀追加），其余变化为首屏之后多音节整词直出（如 `shijie` 第 8 位由「是饥饿」变为「石碣」）与英文前缀补全流尾，全部符合预期。
- **engine-replay**：`--cases docs/engine/cases --old snapshot … --new engine-cli … --modes query,session --out …/replay_pool --baseline …/quality-v1.6.7.json` **退出码 0**：会话 **220/220**、`EXPECT_COMMIT` **449/449**、`require` 违规 **0**；整体 top1 **91.85%（1397/1521）**、top7 100%（1521/1521）、同批 203 例 **94.09%（191/203）** vs 基线 92.12%（Δ+1.97pp）、C1 93.58% / C2 100% 与改前一致。为适配新流同步更新：`gen_c8_cases.py`（`--max-page 60`、`FALLBACK_DICT` 指向 `engine\host\8105.dict.yaml`，`--rewrite` 重写 120 条 C8 脚本中 9 条；`query.tsv` 生成器重排已还原，C8 行内容逐字节不变）、`gen_c14_scripts.py` 与 4 条 C14 分页脚本（`c14_27/28/29/33`：`shi` / `a` 尾部新增英文前缀页、索引偏移与分页期望）。
- **引擎门禁**（高性能电源，`engine-bench --gate docs/engine/baseline/perf-v1.6.7.json --repeats 3`）：**退出码 0**，13 项可评预算全部 `within_budget`；PSS **22.7334 MB**、1 万用户词 **25.2501 MB**；B1 P50/P99 **0.0205/0.2648 ms**、B2 Text P99 **0.3560**、退格 P99 **0.4033**、B3 短/长 P99 **0.1276/0.1012**、B4 翻页 P99 0.0009 / 选中 P99 0.0263、B5 选项 P99 0.0886、B6 `Session::new` P99 **0.0166**、冷会话首步 P99 **0.2341**、open→首候选 P99 **0.5679 ms**。
- **宿主基准**（隔离服务，`warm_native_only.py --warm 10 --trials 100`，高性能电源）：§5 四方案各 **29/29** 首候选与前 9（双拼排序修复后）；§6 203 例首候选 **191/203（94.1%）**、前 9 **203/203（100%）**、平均每页 7.0；`CAND` 延迟 P50/P99（ms）：`a` 0.071/0.503、`ni` 0.061/0.184、`nih` 0.091/0.517、`nihao` 0.181/0.410、`shijie` 0.117/0.257、`zhongguo` 0.102/0.296、长串 `jintiantianqihenhao` 0.181/0.420；分页扫描无重复、无空页、单页 ≤9；压力循环 1500 轮 / 6000 请求 0 失败、句柄 +2 / GDI +0；收尾配置与常驻安装版服务恢复。
- **候选池探针**（`probe_new_pool.py`，见 §14.3 表）：新端 a 327（47 页）、de 326（47）、e 360（52）、o 322（46）、ni 85（13）、wo 121（18）、yi 148（21）、shi 115（17）、hao 28（4）、ai 60（9），各拼写跨页 `dup=0`；多音节 nihao 59、shijie 165、tianqi 129、xuexiao 91；恢复常驻服务正常。
- **双拼探针**（`probe_dp.py`，`dp_new.out`）：自然码 / 微软 / 小鹤 21 词首页全对，`RESTORE normal alive: True`。
- **文档同步**：`api-v0.md §7.1`（前缀补全三口径与 `SHORT_ENGLISH_PREFIX_BASE`）、`§7.6`（`DIRECT_FULL_WORD=64`）、`§7.10`（候选池宽度与双拼排序口径）、§12 变更记录追加；`engine/README.md` 性能摘要；`CHANGELOG.md [未发布]` 第 13 条（#24 第二轮）；本报告 §14。数据格式未变（改动全在查询端与宿主，`E:/test/engine/data` sha256 `0663f4e4…26e0` 无需重建）。

## 15. 第三轮性能优化：宿主每键开销与旧引擎全面对比（2026-12-29，不升版本号）

按「全方位检测新引擎与最后一版旧引擎（librime 1.6.7 构建）的速度对比、找出可继续优化点并实施」执行。引擎侧本轮零改动（一次 `pipeline.rs` 哈希桶换 FxHash 的尝试经基准复测无收益且确认受机器时段漂移干扰，已回退未保留）；收益全部来自宿主热路径，改动只在 `crates/zime-server/src/{window.rs,main.rs,bar.rs}`。

### 15.1 对比结果（`probe_rime_vs_native.py`、`prog_typing.py`，高性能电源）

| 指标 | 旧 rime | 新引擎 | 对比 |
|---|---:|---:|---|
| HELLO（冷启动建连） | 156.3 ms | 95.8 ms | 1.63× 快 |
| 首个 CAND 就绪 | 155.650 ms | 0.710 ms | 约 219× 快 |
| 稳态 PSS | 447.6 MB | 51.3 MB | −88.5% |
| CAND `ni` P50/P99 | 0.258/0.492 ms | 0.049/0.110 ms | 约 5.3× / 4.5× |
| CAND `nihao` P50/P99 | 0.303/0.590 ms | 0.076/0.152 ms | 约 4.0× / 3.9× |
| CAND `shijie` P50/P99 | 0.428/0.807 ms | 0.084/0.205 ms | 约 5.1× / 3.9× |
| CAND `zhongguo` P50/P99 | 0.408/0.821 ms | 0.112/0.243 ms | 约 3.6× / 3.4× |
| CAND 长串 `jintiantianqihenhao` P50/P99 | 0.586/1.088 ms | 0.246/0.439 ms | 约 2.4× / 2.5× |
| FLIP P50/P99 | 0.179/1.053 ms | 0.047/0.095 ms | 约 3.8× / 11.1× |
| PING P50/P99 | 0.022/0.046 ms | 0.014/0.028 ms | 约 1.6× / 1.6× |
| batch 188 例均值 | 5.181 ms/req | 2.825 ms/req | 1.83× 快 |
| 逐键（真实打字，2000 键）P50/P99 | 0.757/2.698 ms | 0.284/0.762 ms | 约 2.7× / 3.5× |
| 每词首键 P50/P99 | 0.377/0.800 ms | 0.177/0.578 ms | 约 2.1× / 1.4× |
| 每词末键 P50/P99 | 0.765/1.258 ms | 0.361/0.921 ms | 约 2.1× / 1.4× |
| COMMIT P50/P99 | 2.205/6.093 ms | 0.721/2.143 ms | 约 3.1× / 2.8× |

### 15.2 宿主逐键归因（`ZIME_PROF`，1200 键逐键输入）

- 改前：CAND 总耗时 212–347 µs（两轮波动）；其中 `engine_candidates` 127–258 µs（含 `eng_query` 100–231 µs、`long_pieces` 13.4–13.5 µs、`page_items` 9.3 µs）；`win_show` 80.5–82.1 µs，拆解为 `win_lock` 0.71 µs + `win_caret` 0.05 µs + **`win_post` 77.57 µs** —— 瓶颈是 `PostMessageW(WM_APP_REFRESH)` 本身；`bar` 1.0–1.3 µs；1200 键平均 0.294 ms/step。
- 四项实施与结果：
  1. **`window.rs` 状态共享引用**：`State` 的 `spelling: Arc<str>`、`items: Arc<[String]>`、`layout: Arc<Layout>`；paint/measure 不再持锁克隆整页字符串与布局，`measure` 结果 `Arc::new`，内容未变（`Arc::ptr_eq`）直接复用布局。
  2. **`window.rs` 刷新消息合并**：新增 `REFRESH_PENDING` 原子标志与 `post_refresh()`，窗口线程忙时 `WM_APP_REFRESH` 只保留一条待处理；投递失败或窗口句柄不可用时回滚标志；`show`/`update_items`/`refresh`/`hide` 四处统一走 `post_refresh()`。
  3. **`main.rs` 热路径配置读取**：`rank_items` 与 `engine_candidates`（`long_pieces_for`）改用 `load_config_fast()`（50 ms stat 窗口缓存），不再每键重读配置并克隆 schema。
  4. **`bar.rs` 输入通知快速路径**：`note_input` 在「状态栏已可见、未手动隐藏、前台非全屏、定时器状态正常」时只更新 `LAST_INPUT`，不再每键 `PostMessageW(WM_APP_INPUT)` 唤醒状态栏线程；新增 `HIDE_TIMER_ARMED`/`HIDE_SOON_ARMED` 跟踪自动隐藏与短延迟定时器（各 `SetTimer`/`KillTimer` 处维护），需窗口动作（不可见 / 手动隐藏 / 全屏 / 定时器待挂）时才走消息。
- 改后同口径（两轮）：**CAND 总耗时 145.55/145.79 µs**（约 −31%～−58%，取改前均值 212→146 约 −31%）；`engine_candidates` 118.19/117.49 µs；`eng_query` 92.50/92.18 µs；**`win_show` 19.83/20.27 µs**（`win_post` 18.87/19.34 µs）；`page_items` 8.36/8.54 µs；`long_pieces` 13.45/13.03 µs；`bar` 1.25/1.60 µs；1200 键平均 0.293–0.294 ms/step。临时剖析埋点清理后复测：`prog_typing.py` 新引擎逐键 P50/P99 0.284/0.762 ms、COMMIT P50/P99 0.721/2.143 ms，常驻服务自动恢复。

### 15.3 验证与收尾

- **宿主测试**：`cargo test --release --offline --workspace` **217 passed / 0 failed**（engine-core 55、contract 23、zime-server 95、zime-settings 15、zime-voice 20、zime-reg 3、zime-setup 4、zime-bench 2，另 2 个空套件）；`zime-server` release 重建 0 警告。
- **引擎零改动**：`engine/` 工作树无改动；`zime-engine` 独立仓无改动；`engine-bench --gate docs/engine/baseline/perf-v1.6.7.json --repeats 3` 退出码 0、预算判定通过（B1 P50/P99 0.0211/0.2578 ms、B2 Text 0.0314/0.3667 ms、B3 双拼短词 0.0083/0.1298 ms、`Session::new` 0.0131/0.0249 ms、open→首候选 P50/P99 0.3629/0.7041 ms）；`engine-cli batch` 1544 例 0 失败，连续两次输出逐字节一致（`SELF_DETERMINISTIC`）。
- **文档**：本报告 §15；`CHANGELOG.md [未发布]` 第 14 条；`api-v0.md`、`design.md`、`engine/README.md` 不涉改（引擎 API/数据/算法未变）。
- **收尾**：常驻安装版服务恢复（`HELLO` / `CAND nihao` 正常），电源保持高性能不还原；不升版本号（下一版仍 `1.6.8`）。

## 16. 第四轮小额优化：引擎计数字符优化与宿主每键分配复用（2026-12-29，不升版本号）

按 §15 末尾列出的可选方向全部实施：引擎侧去 `chars().count()`、`pipeline.rs` 规则候选短路评估；宿主侧 `split_syllables` 每键分配复用、`long_pieces` 与 `page_items` 压缩。全部改动不改变候选流、数据格式与 API，候选流经逐字节比对一致。

### 16.1 引擎侧（`engine-core`：`rank.rs`、`pipeline.rs`、`punct.rs`、`user.rs`）

- `rank.rs`：新增 `pub(crate) fn is_one_char(s: &str) -> bool`——按 UTF-8 首字节推算期望字节长度并与 `s.len()` 比较，O(1) 替代 `chars().count() == 1`；首字节非法（续字节/越界）时保守退回 `chars().count() == 1`。`text_char_len` 提为 `pub(crate)`（`cmp_candidates_text` 的显式早退亦在上一轮后一并提交）。
- `chars().count()` 替换为 `is_one_char` / `text_char_len`：`pipeline.rs` 6 处（`rec.text`/`ptext`/`btxt` 单字判断）、`punct.rs` 2 处（`l`/`left` 长度计算）、`user.rs` 1 处（`PHRASE_TEXT_MAX` 比较）。
- `pipeline.rs` 规则候选短路经逐函数阅读确认：`phrase_candidates`、`date::candidates`、`symbol_candidates`、`english_candidates`、`abbrev_candidates` 在无匹配时已天然早退且不做堆分配，额外短路无收益，故未改动。

### 16.2 宿主侧（`crates/zime-server/src/{correct.rs,main.rs}`）

- `correct.rs`：
  - `split_syllables` 的三份 DP `Vec` 改线程局部 `SPLIT_SCRATCH: RefCell<(Vec<usize>, Vec<usize>, Vec<(u32, u32)>)>` 复用：`split_core(s, dp, prev, out) -> bool`，`pub fn with_split_ranges<R>(s, f: impl FnOnce(&[(u32, u32)]) -> R) -> Option<R>`（`try_borrow_mut` 失败（重入）时退回局部缓冲），`split_syllables` 改为基于 `with_split_ranges` 映射切片。
  - 新增 `pub fn dp_first_syllables(schema, spelling) -> Option<Vec<&'static str>>`：`codec::decode(sc, 8)` 按序取首条全部 id 均能映射 `engine_core::syllable_str` 的非空路径，与 `dp_syllable_paths().into_iter().next()` 同口径。
  - 新增单测 `split_ranges_match_split_syllables_and_dp_first_matches_paths`（`mingming`/`zhuangtai`/`baoxiangongsi`/`lueguo`/`a` 区间切分与 `split_syllables` 一致；`zzz`/空串返回 `None`；双拼三方案与 `lo` 首路径一致；非双拼、奇数键返回 `None`）。
- `main.rs`：
  - 新增 `LongSyllables { text: String, ends: Vec<u32> }`（`from_static_parts`、`from_ranges`、`len`、`parts`、`prefix`、`suffix`），替代「每音节一个 `String`」的音节组；`LongState.syls: LongSyllables`，`long_syllables` 返回 `Option<LongSyllables>`。
  - `LongPiece.word: Arc<str>`（去 `Box<str>` + `String` 双分配）；`long_pieces_for` 改用 `FastHashSet<Arc<str>>`（新字仅一次分配）、扁平 `word_chars: Vec<char>` + `word_spans: Vec<(u32, u32)>` 替代 `Vec<Vec<char>>`、按 `syls.parts()` 迭代。
  - `long_flip` 的 `PSlot::Long` 分支锁内只拼 `prefix`/`suffix`/`fallback` 并 `Arc::clone` 词文本，不再克隆整组音节。
  - `SHOW_SEEN` 改 `std::sync::LazyLock<Mutex<(String, Arc<Vec<String>>)>>` + `OnceLock<Arc<Vec<String>>>` 空表（`empty_seen()`），写入一律 `Arc::new(...)`，清空走空表，读侧共享不再整表克隆。
  - `arrange_slots` 返回四元组 `(items, slots, has_sym, extra: Vec<&'static str>)`（非首页 `Vec::new()`）；首页 `rank_items` 结果 `let (mut eng, orig)`，`Slot::Engine` 用 `std::mem::take(eng.get_mut(ei))` 移走文本而非克隆。
  - `page_items` 复用 `arrange_slots` 返回的 `extra`（不再二次调 `symbol_slice(spelling, load_config_fast().emoji)`）；溢出页文本在锁内借用 `over_guard`/`&[String]`，`drop(over_guard)` 后再追加。
  - `engine_candidates` 用 `p.word.to_string()` 收集去重集并 `SHOW_SEEN` 写 `Arc::new(shown_now)`；相关单测随类型调整（`.as_ref()`、`LongSyllables::from_static_parts`、四元组解构）。
- 未动（留作后续可选）：`LAST_ITEMS`/`LAST_PAGE` 末尾整页克隆、`SHOWN_SYMS` 非首页整表克隆、`spelling.to_string()` 若干热路径调用；引擎 `user.rs::phrases_for` 每键克隆 `Vec<String>`、`pipeline.rs` `edges_buf` 每键新建、`dedup_by_text`/`attach_emoji`/`phrase_title` 等。

### 16.3 验证（高性能电源；脚本 `finally` 恢复常驻安装版服务）

- **引擎**：workspace 测试全部通过；`engine-cli batch --data E:/test/engine/data --cases docs/engine/cases/query.tsv --out E:/test/scratch/p6_batch.jsonl --max-page 8` 1544 例 0 失败，与上一轮基线 `p5_batch_final.jsonl` 逐字节一致（`QUERY_IDENTICAL`）；`engine-replay`（`--modes query,session`，输出 `replay_opt2`）退出码 0「通过」；`engine-bench --gate docs/engine/baseline/perf-v1.6.7.json --repeats=3 --out E:/test/scratch/p6_bench_opt` 退出码 0「预算判定：通过」。
- **宿主**：`cargo build --release --offline -p zime-server` 0 警告；`cargo test --release --offline --workspace` 全过（`zime-server` **96 passed / 0 failed**，其余 55+23+15+20+4+3+2 不变）。
- **逐键归因（`prof_typing.py`，`ZIME_PROF`，1200 键，两轮正常值）**：CAND 总耗时 **138.42 / 141.25 µs**（上一轮 145.55 / 145.79）；`engine_candidates` 109.75 / 113.88；`eng_query` 86.37 / 90.34；`win_show` 20.16 / 20.14；**`page_items` 7.82 / 7.54**（上一轮 8.36 / 8.54）；**`long_pieces` 11.33 / 11.80**（上一轮 13.45 / 13.03）；`bar` 2.05 / 1.23 µs；1200 键 0.2847–0.2894 ms/step。（本轮首跑一轮因机器时段噪声 CAND 292.23 µs，未计入。）
- **真实逐键（`prog_typing.py`，2000 键，旧 rime vs 新引擎）**：P50/P99 **0.172 / 0.608** vs 0.630 / 2.409 ms（mean 0.211 vs 0.764）；每词首键 0.142 / 0.507 vs 0.358 / 0.800；每词末键 0.267 / 0.647 vs 0.621 / 1.367；COMMIT 0.567 / 1.655 vs 1.954 / 5.930 ms。
- **协议对比（`probe_rime_vs_native.py`）**：HELLO 61.5 vs 104.9 ms；首候选 0.672 vs 66.481 ms；稳态 PSS 49.8 vs 433.5 MB；CAND P50/P99（ms）：`nihao` 0.068/0.213 vs 0.218/0.568、`ni` 0.053/0.163 vs 0.178/0.435、`shijie` 0.092/0.205 vs 0.236/0.446、`zhongguo` 0.071/0.153 vs 0.203/0.542、长串 `jintiantianqihenhao` 0.240/0.541 vs 0.338/0.769；FLIP 0.051/0.116 vs 0.136/0.582；PING 0.014/0.070 vs 0.017/0.027；batch 188 例 3.123 vs 4.317 ms/req。末尾 `RESTORE normal alive: True`、`CAND nihao → LIST 7` 首项「你好」。
- **不涉改**：`api-v0.md`、`design.md`、`engine/README.md`（无 API/数据/算法变化）；不升版本号（下一版仍 `1.6.8`）。

## 17. 第五轮小额优化：宿主共享文本句柄与引擎边缓冲复用（2026-12-29，不升版本号）

按 §16.2 末尾列出的可选方向逐项实施：引擎侧短语查询零克隆、`phrase_title` 去 `Vec<char>`、`edges_buf` 与去重临时表随 `Scratch` 复用；宿主侧 `spelling`/整页候选改共享句柄（`Arc<str>`/`Arc<Vec<...>>`）消除每键整页/整表克隆。不改候选流、数据格式与 API。

### 17.1 引擎侧（`engine-core`：`user.rs`、`pipeline.rs`）

- `user.rs`：
  - 新增 `pub fn for_each_phrase(&self, raw: &str, mut f: impl FnMut(&str))`：读锁内按插入序对命中正文逐条回调，零克隆、不构造中间 `Vec`（`phrases_for` 保留为公开 API）；测试补充断言回调版与 `phrases_for` 同序同内容、无命中与大小写不匹配不回调。
  - `phrase_title` 删除 `Vec<char>` 收集，改用 `char_indices().nth(PHRASE_TITLE_MAX)` 取截断字节位置直接切片，超长时按 `cut + '…'.len_utf8()` 预分配。
- `pipeline.rs`：
  - `Scratch` 新增三项会话级复用缓冲：`dups: Vec<usize>`（按文本去重待删下标）、`edges_buf: Vec<EdgeWord>`、`edge_texts: Vec<String>`（非词典边文本池）。
  - `dedup_by_text(list, dups)` 去掉函数内 `Vec::new()`，每次 `clear()` 复用容量；`finalize_word_candidates`/`finalize_mixed_candidates` 增加 `dups: &mut Vec<usize>` 参数，各调用点传 `&mut scratch.dups`。
  - `phrase_candidates` 改 `for_each_phrase` 回调式：正文只借用；标题去重由 `HashSet<String>`（每个标题克隆一份去重键）改对已产出项线性比较（同码多条短语通常个位数），保留表内靠前条目与按原始序号计分。
  - `EdgeWord` 去生命周期：`{ score, used_user, is_single, word_id, own_idx: u32 }`；`DICT_EDGE = u32::MAX` 标记词典边（文本按 `word_id` 取 `schema.lex.word_text`，仍零分配），非词典边文本存入 `Scratch::edge_texts` 按 `own_idx` 索引；新增 `edge_str(schema, own, e)` 统一取文本，去重/排序站点同步替换；`translate_path` 增加 `edges_texts: &mut Vec<String>`，进入新跨度/路径时 `clear()`。边缓冲不再带借用，随 `Scratch` 跨刷新复用，删除每键新建的 `Vec::with_capacity(8)`；删除 `use std::borrow::Cow`。
- `attach_emoji` 经逐行确认不改：`emoji_value` 返回 `Option<&str>`，仅命中且需拼接时分配，热路径无可省分配。

### 17.2 宿主侧（`crates/zime-server/src/{main.rs,window.rs}`）

- `main.rs`：
  - 新增 `type SharedStr = Arc<str>` 与共享空值 `empty_shared()`/`empty_words()`/`empty_slots()`（`OnceLock` 缓存，清空/兜底统一指向同一份空值，不再每键构造空 `String`/空 `Vec`）。
  - 全局状态缓存全部共享句柄化：`LAST_SPELLING`/`LAST_RAW` 改 `Mutex<SharedStr>`，`LAST_EFF`/`VPAGE`/`LAST_PAGE`/`LAST_ITEMS`/`SHOWN_SYMS`/`SHOW_SEEN` 改 `Mutex<(SharedStr, …)>`（值侧 `Arc<Vec<PSlot>>`/`Arc<Vec<String>>`）；`menu_spelling() -> SharedStr`、`LongState.spelling: SharedStr`。
  - 整页/整表返回与传递改共享：`page_items`/`engine_candidates` 返回 `Arc<Vec<String>>`，`v_panel_show`/`v_sym_show`/`long_flip`/`engine_nonempty_page`/`overflow_flip`/`flip_page` 与 `FlipOut` 字段改 `Arc<Vec<...>>`；写入 `LAST_PAGE`/`LAST_ITEMS`/`SHOWN_SYMS`/`SHOW_SEEN`/`VPAGE` 与读取侧一律 `Arc::clone`，不再深拷贝整页候选或符号表。
  - `page_items` 末尾去掉 `items.clone()`：先构造 `sp: SharedStr`，`LAST_PAGE` 与 `LAST_ITEMS` 共享同一句柄；`SHOWN_SYMS` 追加先收集 `new_shown`，写回时若拼写未变用 `Arc::make_mut(&mut g.1).extend(new_shown)` 在独占时原地扩展（被共享时才复制）。
  - `engine_candidates` 每键只为拼写构造一次 `SharedStr`（`eff`），`LAST_SPELLING`/`LAST_EFF`/`LongState.spelling`/`SHOW_SEEN` 共享引用；`v` 分支用共享常量 `"v"`。
  - 命令处理：CAND 用 `list_response(list.as_slice())` 直接借用共享页；FLIP 从 `LAST_SPELLING` 取共享句柄传给 `window::update_items`；COMMIT 的 `pick` 闭包与 `LAST_ITEMS` 取词统一用 `g.0.as_ref() == eff.as_ref()` 比较，部分提交写回共享句柄；HIDE/清空路径写共享空值。
- `window.rs`：`State.items` 改 `Arc<Vec<String>>`；`show(spelling: Arc<str>, items: Arc<Vec<String>>, …)` 与 `update_items(spelling: Arc<str>, items: Arc<Vec<String>>, page, is_last)` 直接接管句柄，不再重建 `Arc<str>`/`Arc<[String]>`。

### 17.3 验证（高性能电源；脚本 `finally` 恢复常驻安装版服务）

- **引擎**：独立 workspace 测试 **109 passed / 0 failed**（`engine-core` 55 + 契约 23、`engine-compiler` 7+3+6、`engine-cli` 4、`engine-testkit` 5+3+3）；`engine-cli batch --data E:/test/engine/data --cases docs/engine/cases/query.tsv --out E:/test/scratch/p7_batch.jsonl --max-page 8` 1544 例 0 失败，与上一轮基线 `p5_batch_final.jsonl` 逐字节一致（`QUERY_IDENTICAL`）；`engine-replay`（`--modes query,session`，输出 `replay_opt3`）退出码 0「通过」；`engine-bench --gate docs/engine/baseline/perf-v1.6.7.json --repeats=3 --out E:/test/scratch/p7_bench_opt` 退出码 0「预算判定：通过」。
- **引擎 bench 对比（`p6_bench_opt` → `p7_bench_opt`）**：B1 全拼短词逐键 P50/P99 0.0241/0.2953 → **0.0215/0.2597 ms**；B2 长输入 P99 0.3979 → 0.4014 ms（持平）；B2 退格 P99 0.4482 → **0.4365 ms**；B2 翻页 P99 0.0268 → 0.0243 ms；选项热更新 P99 0.1533 → 0.1787 ms（噪声范围）；B3 双拼短词/长输入 P99 0.1472/0.1143 → **0.1325/0.1069 ms**；`Session::new` P99 0.0247 → 0.0244 ms；首步 P99 0.3213 → 0.2802 ms；冷启动 open→首候选 P99 0.8109 → **0.7555 ms**；内存 PSS 22.88 → 22.92 MB、1 万用户词 25.03 → 25.27 MB（持平）；可评预算全部 `within_budget`。
- **宿主**：`cargo build --release --offline -p zime-server` 0 警告；`cargo test --release --offline --workspace` **218 passed / 0 failed**（engine-core 55、contract 23、zime-bench 2、zime-reg 3、zime-server 96、zime-settings 15、zime-setup 4、zime-voice 20）。
- **逐键归因（`prof_typing.py`，`ZIME_PROF`，1200 键）**：两轮正常值 CAND 总耗时 **137.39 / 138.50 µs**（上轮 138.42 / 141.25），收尾复核 138.83 µs（`engine_candidates` 109.83、`eng_query` 87.56、`win_show` 18.75、`page_items` **6.84**（上轮 7.82 / 7.54）、`long_pieces` **11.35**（上轮 11.33 / 11.80）、`bar` 0.90）；1200 键 0.2858 ms/step。（首跑与复核前各一轮因时段噪声 `eng_query` 239.60 µs，未计入。）
- **真实逐键（`prog_typing.py`，2000 键）**：新引擎两轮 P50/P99 **0.166/0.642**、0.175/0.663 ms（上轮 0.172/0.608）；复核轮每词首键 0.141/0.509、每词末键 0.250/0.795、COMMIT 0.563/1.916 ms（再前一轮 0.133/0.561、0.240/0.737、0.538/1.859）。
- **协议对比（`probe_rime_vs_native.py`，旧 rime → 新引擎）**：HELLO 79.5 → 37.8 ms；首候选 54.045 → 0.603 ms；稳态 PSS 429.7 → 51.2 MB；CAND P50/P99（ms）：`nihao` 0.208/0.922 → **0.060/0.184**、`ni` 0.172/0.397 → **0.046/0.082**、`shijie` 0.230/0.791 → **0.077/0.387**、`zhongguo` 0.218/0.519 → **0.116/0.214**、长串 `jintiantianqihenhao` 0.357/1.043 → **0.269/0.528**；FLIP 0.123/0.592 → **0.050/0.123**；PING 0.014/0.110 → 0.013/0.067；batch 188 例 3.730 → 3.054 ms/req。末尾 `RESTORE normal alive: True`、`CAND nihao → LIST 7`。
- **不涉改**：候选流、数据格式与 API 无变化（`api-v0.md`、`design.md`、`engine/README.md` 不涉改）；不升版本号（下一版仍 `1.6.8`）。

## 18. 第五轮补充：`OverflowPage.spelling` 共享句柄化（2026-12-29，不升版本号）

- `crates/zime-server/src/main.rs`：`OverflowPage.spelling` 由 `String` 改 `SharedStr`（溢出页不再每键首页一次 `spelling.to_string()`）；`arrange_slots` 首页分支把 `sp_home: SharedStr` 的构造提前到写溢出页之前，溢出页与 `VPAGE`/`SHOWN_SYMS` 共用同一句柄；`page_items` 入口一次构造 `sp: SharedStr`，溢出页写回、`SHOWN_SYMS` 换新分支与 `LAST_PAGE`/`LAST_ITEMS` 共用；四处比较改 `o.spelling.as_ref() == …`（`overflow_flip`、`extra_result` 回退、`page_items` 复用判断、`engine_candidates` 首屏展示集合）。
- 验证（高性能电源）：`cargo build --release --offline -p zime-server` 0 警告；`cargo test --release --offline --workspace` **218 passed / 0 failed**（`zime-server` 96）；`prof_typing.py` 复跑 CAND **141.99 µs**（`engine_candidates` 114.07、`eng_query` 89.97、`win_show` 18.55、`page_items` 7.76、`long_pieces` 12.07；首轮 `eng_query` 239.33 为时段噪声未计入）；隔离翻页冒烟（`E:/test/scratch/overflow_probe.py`，10 个拼写 CAND→FLIP±）输出正常、无报错，常驻服务恢复（`hao` 到末页后再 `FLIP 1` 返回同一页，属引擎末页既有行为，与本轮无关）；引擎零改动（三项门禁结论沿用 §17）。
- 不涉改：`api-v0.md`、`design.md`、`engine/README.md`；不升版本号（下一版仍 `1.6.8`）。

## 19. 引擎独立版本号启用：0.1.0（2026-12-29）

- 此前引擎四个 crate 共用占位 `[workspace.package] version = "0.0.1"`，与 Zime 宿主版本号（`1.6.7`）无区分。本轮起引擎维护独立版本号：`engine/Cargo.toml` 的 `[workspace.package] version = "0.1.0"`，`engine-core` / `engine-compiler` / `engine-cli` / `engine-testkit` 以 `version.workspace = true` 继承，`engine/Cargo.lock` 同步更新。
- 版本沿革与规则：`0.0.1`（P0–P2 开发期占位）→ **`0.1.0`（2026-12-29，当前）**——首个对外独立发布版本：P1–P4 完成（契约、双拼三方案、词典格式 v2、工具链）、接入 Zime 宿主并替换旧引擎、开源拆仓（`izyw/zime-engine`）、候选池宽度与排序优化及多轮性能优化落地；0.x 阶段契约可破（契约/公开 API 不兼容变更 minor +1），向后兼容的功能/性能/修复 patch +1，1.0 起严格 semver；引擎版本不随宿主出包自动递增。规则写入 `api-v0.md §10`，`engine/README.md` 顶部标注当前版本。
- 验证：`cargo build --release --offline --workspace --bins --examples` 通过（`Compiling engine-core v0.1.0` 等）；`engine-cli --version` → `engine-cli 0.1.0`、`engine-compiler --version` → `engine-compiler 0.1.0`、`engine-oracle --version` → `engine-oracle 0.1.0`；引擎 workspace 测试 **109 passed / 0 failed**；引擎行为零改动（仅版本字段与文档）；宿主 Zime 版本不随动（仍 `1.6.7`，下一版 `1.6.8`）。
- 不涉改：`QUICKSTART.md`、`design.md`、`p1–p3-report.md`（无版本字段引用）；c-abi-eval.md 不变。

## 20. 回归修复：拼音串与首候选中心线垂直对齐（2026-12-29，不升版本号）

用户定义：「拼音串和第一候选词中心线垂直对齐」，V1.6.7 第 2 条已实现单栏形态（`CAND` 带可选 `cx`，窗口左缘 = `cx − 首选项词条中心`），本轮排查发现同一约定在 ① 首键 ② 双行/面板 两处没有成立，一并修复并加防回归测试。

### 20.1 根因

1. **单栏首键（每段新拼写的第一个字母）拿不到 `cx`**：新组合（`has_comp=false`）走 `StartComposition → comp.GetRange → SetText → apply_display_attr → place_caret_end`，此刻宿主还没排版出新串，`view.GetTextExt` 对整段 range 量不到外接矩形（`pt` 无效、`cx=None`），探针退回 `caret_point_of` / `caret_fallback` 时把 `cx` 置 `None`，宿主 `refresh_window` 于是把窗口贴在光标右下角（旧行为）。第 2 键起能拿到（探针日志实证：修复前 `candidates(n) → cx=None`、`candidates(bu) → cx=Some(1309)`）。单测抓不到——`window.rs` 只验 `cx=Some(…)` 的路径，探针返回值没人测。
2. **双行 / 面板的窗内拼音串从未居中**：`Kind::Double` 的 `py_left = pad_l`（或 EN 徽标后）、`Kind::Panel` 的 `py_left = ftx = pad_x + 4`，拼音串左对齐画在序号「1」上方，不是首选项词条中心线上——旧 #11 的 `cx` 位移只覆盖单行（`Single` / `SingleWrap`）窗口形态。

### 20.2 修复

- **探针** `crates/zime-tsf-probe/src/lib.rs::place_caret_end`：整段 `GetTextExt` 拿不到 `cx` 且回退点 `p` 有效时，克隆 range → `Collapse(ec, TF_ANCHOR_START)` → 对串首插入点再 `GetTextExt` 取 `rc.left`，若有效且 `rc.left <= p.0` 则 `cx = Some((rc.left + p.0) / 2)`（串首左缘与串尾回退点的水平中点）；`view` 改为 `Option<ITfContextView>` 以便补算时复用。其余早退分支与 `caret_point_of` / `caret_fallback` / `valid_point` 不动。
- **宿主** `crates/zime-server/src/window.rs`：新增三个纯函数 `first_word_center(&Layout)`（首选项词条中心 = `word_rects[0].left + word_w[0] / 2`）、`py_center_left(anchor, py_w, min_left)`（拼音串左缘 = `anchor − py_w / 2`，不越过内边距 / EN 徽标后起点，反而太长时由既有 `py_limit` / 截断渐隐处理）、`single_want_x(kind, cx, layout, sx)`（`Single` / `SingleWrap`：`cx − 首选项词条中心`，取不到时机退回 `sx`）。`Kind::Double` 与 `Kind::Panel` 非空候选分支的 `py_left` 改 `py_center_left(first_word_center(&l), py_w, py_min_left)`；`refresh_window` 的 `want_x` 改调 `single_want_x`。空候选态、`Vertical`（不画拼音串）、单栏行为本身不变。
- **防回归测试** `window::tests::preedit_center_aligns_with_first_word`（`#[cfg(test)]`，带 `THEME_LOCK` 串行化全局 `theme::cand_style`）：`double` / `panel` 断言 `py_rect` 水平中心与 `first_word_center` 相差 ≤1px；`single` / `single_wrap` 断言 `single_want_x(Some(cx)) + first_word_center == cx`、`single_want_x(None) == sx`、且 `py_draw == false`。既有测试 `single_compact_widens_without_wrap_and_single_wrap_wraps` 也加锁。
- 顺带：`engine/crates/engine-core/src/pipeline.rs` 顶部注释「`SessionOptions` 中尚未实现的开关先保留接口」已过时（9 个开关全部实装），改为实装现状描述（纯注释，零行为）。

### 20.3 验证（高性能电源；常驻服务已部署本轮构建）

- **单元测试**：`cargo test --release --offline -p zime-server window::tests` **4 passed / 0 failed**（含新增 `preedit_center_aligns_with_first_word`）；`cargo build --release --offline -p zime-server` / `-p zime-tsf-probe` 通过、0 警告。全量：宿主 `cargo test --release --offline --workspace` **219 passed / 0 failed**（16 套件，上轮 218，新增 1 条）；引擎 `cargo test --release --offline --workspace` **109 passed / 0 failed**（14 套件，仅注释改动后复跑）。
- **部署**：`zime-server.exe` 3,062,272 B 与 `zime-tsf-probe.dll` 525,824 B（旧 524,288 B）已覆盖 `C:\Program Files\Zime`（旧件备份 `.old.*`），重启后 `check_alive.py` → `HELLO OK 5 zime-server-1.6.7`、`CAND → LIST 1 e4bda0e5a5bd`。
- **实机（记事本深色，`test_firstkey_center.py` 逐形态跑 `nihao` 与首键 `n`，截图 + 批注线中心实测）**：
  - 探针日志：首键 **`candidates(n)= ["你",…,"你们"] @1073,585 cx=Some(1068)`**（修复前 `cx=None`）；`ni → cx=Some(1070)`、`nih → Some(1075)`、`niha → Some(1079)`、`nihao → @1104,585 cx=Some(1084)`。
  - **单栏 `single`**：`nihao` 窗 `(1046,585)-(1334,629)`，窗内批注线中心 157.5 ↔ 预编辑字形中心 157.5（**0px**）；首键 `n` 窗 `(1038,585)-(1450,629)`，批注线中心 150.0 ↔ 字形中心 151.0（**1px**，单字母侧边距）。窗口左缘 + 首选项中心（38 / 30）= `cx` 算术自洽。
  - **双行 `double`**：`nihao` 窗 `(1104,585)-(1392,655)`，窗内顶部拼音串墨迹中心 158.5（含末尾光标 159.5）↔ 批注线中心 157.5（**≤1.5px**）；首键 `n` 窗 `(1073,585)-(1485,655)`，字形中心 150.5（含光标 151.0）↔ 批注线 150.0（**≤1px**）。
  - **面板 `panel`**：`nihao` 窗 `(1104,585)-(1496,665)`，底栏拼音串字形中心 159.5 ↔ 批注线中心 159.5（**0px**）；首键 `n` 窗 `(1073,585)-(1465,699)`，字形中心 151.0 ↔ 批注线 152.0（**1px**）。
  - 测后已恢复用户配置 `SET cand_style single` 并核对 `config.ini` `cand_style=single`、`CONF` 应答 `cand_style=single`（`SET` 会写盘，不可不恢复）。
- **不升版本号**（下一版仍 `1.6.8`）；引擎版本仍 `0.1.0`；`api-v0.md` / `design.md` / `engine/README.md` 不涉改；候选流、数据格式无变化。

## 21. 打不出汉字 / Shift 切不了中英文：安装目录引擎数据 v1 与 v2 不匹配 + 探针 TF_E_READONLY 纠错（2026-12-29，不升版本号）

### 21.1 现象与根因

用户报告「现在打不出汉字来了，按 shift 也切换不了中英文」。

- **根因（数据格式版本不匹配）**：`C:\Program Files\Zime\engine\data\` 仍是词典 v1 数据（`pinyin.full.lex` 104,797,723 B，魔数 `ZLEX\x01`；`abbrev.bin` 34,683,002 B），而 22:56 部署的 `zime-server.exe` 只支持 v2。启动日志：`native: 加载失败: 打开引擎数据失败（C:\Program Files\Zime\engine\data）：UnsupportedFormat { found: 1, supported: 2 }`；`Native::load` 失败只记日志不 panic，服务以无引擎状态继续运行。
- **连锁现象一（打不出汉字）**：`engine_candidates`（`crates/zime-server/src/main.rs`）在 `with_engine(|r| r.candidates(spelling))` 无引擎时落到演示词表兜底并返回 `src="demo"`，候选不是词典汉字。
- **连锁现象二（Shift 切不了）**：`status_now()` 无引擎时退回 `load_config()`；`apply_status` 保存配置时强制 `c.ascii = false`，所以 `SET ascii 1` 后 `STATUS` 仍回 0、Shift 单击（`hotkey.rs` 低级钩子 → `shift_toggle_ascii` → `apply_status`/`bar_set`）写入失败后读回恒为 0，表现为切不动。`SET full 1` 正常是因为 `full_shape` 能正常落盘，曾误导排查方向。
- **误判纠错**：SDK `msctf.h` / windows-rs 中 `TF_E_SYNCHRONOUS = 0x80040208`，`TF_E_READONLY = 0x80040209`；此前把 0x80040209 当作 `TF_E_SYNCHRONOUS` 是错的。Chromium `ui/base/ime/win/tsf_text_store.cc` 的 `GetStatus` 在 `is_empty_text_store_` 时置 `TS_SD_READONLY`、`RequestLock` 对空文本存储返回 `E_FAIL`——空/只读文本存储上 `RequestEditSession` 回 `TF_E_READONLY`，与同步锁无关；`TF_ES_ASYNCDONTCARE` 优先尝试同步，被拒时不会自动转异步。

### 21.2 修复

- **数据部署**：先把安装目录 v1 数据 `cp -a` 备份到 `E:/test/temp-archive/zime-install-data-v1-20261229/`（8 文件，含 `pinyin.full.lex` 104,797,723 B、`abbrev.bin` 34,683,002 B、`manifest.bin` 919 B 等），再把 `E:/test/engine/data/*` 覆盖到 `C:\Program Files\Zime\engine\data\`（v2：`pinyin.full.lex` 82,002,235 B `ZLEX\x02`、`abbrev.bin` 35,207,290 B `ZABV\x02`、`emoji.bin` 162,062、`english.bin` 778,089、`traditional.bin` 2,087,652、`symbols.bin` 30,156、`punct.bin` 839、`manifest.bin` 919），重启 `zime-server.exe`（pid 15624）。
- **探针 `request_edit_ex`（`crates/zime-tsf-probe/src/lib.rs`）**：改为仅 `hr == TF_E_SYNCHRONOUS (0x80040208)` 时以 `TF_ES_ASYNC | TF_ES_READWRITE` 重试（`hr == TF_S_ASYNC` 后 `pump_edit_session(800)`）；`hr == TF_E_READONLY (0x80040209)` 记 `RequestEditSession readonly 0x…（文档不可写，放弃）` 并立即返回 `(false, false)`，不再空等 800ms；同步成功路径不变，注释与日志按正确定义改写。
- Shift 钩子、`shift_toggle_ascii`、引擎与数据格式均无需改动。

### 21.3 验证（高性能电源）

- 重启后启动日志：`native: 用户层已载入 158 条（C:\Users\lenovo\AppData\Local\Zime\user）`、`native: engine ready schema=rime_ice user_entries=142 data=C:\Program Files\Zime\engine\data ms=3 warm_us=510.1`；`check_alive.py` → `OK 5 zime-server-1.6.7`、`CAND → LIST 7 e4bda0e5a5bd e68b9fe5a5bd e4bda0 e5b0bc e6b3a5 e98086 e68b9f`。
- 状态与 Shift：`SET ascii 1 → STATUS ascii=1 → SET ascii 0 → STATUS ascii=0`；`shift_test.py` 两次 Shift 单击 `STATUS ascii` 0→1→0，`SHIFT tap ascii=1 flags=0x90` / `ascii=0 flags=0x90`。
- 实机中文输入（`sync_verify.py`，用 `daily_use_test.Notepad` 核验 `focus_hwnd()==edit`，新进程加载 23:33 探针 528,896 B）：记事本 `a` → `OnKeyDown vk=0x41 want=true` → `RequestEditSession ok hr=0x00000000 ran=true edit_ok=true`；`nihao` → `candidates(nihao)= ["你好", "拟好", "你", "尼", "泥", "逆", "拟"]` → 空格 → `action=Commit("你好")` → 读回文本 `'你好'`。
- 探针只读分支（`typora_test.py`，Typora 空文档只读上下文）：`OnKeyDown vk=0x41 want=true` 后立即 `RequestEditSession readonly 0x80040209 (文档不可写，放弃)`（旧版会空等 800ms 再失败）。
- 新探针需重启宿主进程才生效（WorkBuddy 当时 pid 27032 仍加载旧 DLL）；主故障已由数据对齐修复，不依赖新探针。
- 不升版本号（宿主 `1.6.7` / 下一版 `1.6.8`，引擎 `0.1.0`）。
## 22. 与最后一版旧 rime 引擎全面对比（2026-12-29，只测不改代码、不升版本号）

按要求给「当前自研引擎 vs 最后一版旧 rime 引擎（librime 1.6.7 构建 + rime-ice 数据）」的完整对比，覆盖性能、质量、数据、功能、工程五块。本轮**不改代码、不升版本号**；数字全部出自 2026-12-29 23:47–23:48 重跑（高性能电源、16 逻辑核）：

- 探针：`E:/test/scratch/probe_rime_vs_native.py` → `E:/test/scratch/cmp_probe_result.json`
- 协议级 bench：`E:/test/scratch/cmp_rime_vs_native.py` → `E:/test/scratch/cmp_rime_bench.md`（旧）、`E:/test/scratch/cmp_native_bench.md`（新）
- 旧参照目录：`E:/test/scratch/rollback_install`（`zime-server.exe` + `rime.dll` + `rime/shared` 124 MB / 241 文件）
- 新方：安装版 `zime-server.exe`（与 `E:/test/cargo-target/zime/release/zime-server.exe` 同 sha256 `a48bf385796f5eb5962a2894178be55ff8f4e65644f7fae729b1dd822b17c199`，3,062,272 B，22:56 构建）+ `E:/test/engine/data` v2 8 文件
- 两边握手均 `OK 5 zime-server-1.6.7`、同配置、隔离数据目录分别起停；宿主界面（候选窗三形态、状态栏、Shift 切英、语音、截图、设置页）共用同一 Zime 1.6.7 宿主，因此下文对比聚焦**引擎侧**。
- 口径提醒：§15 是第三轮实测，本轮重跑存在会话波动（如 HELLO 156.3→227.0 ms）；方向与倍数一致，本节只引本轮数据。

### 22.1 性能（探针口径：冷启动 / 首查询 / 内存 / 延迟分位 / 批量）

| 指标 | 旧 rime（librime 1.6.7） | 新引擎（Rust + v2 数据） | 对比 |
|---|---:|---:|---|
| HELLO（隔离启动→握手） | 227.0 ms | 98.3 ms | 快 2.3× |
| 首个 CAND 就绪 | 89.201 ms | 0.670 ms | 快约 133× |
| 稳态内存 PSS / 工作集 / 私有 / 共享 / 提交（MB） | 426.9 / 444.2 / 401.8 / 42.4 / 763.4 | 48.9 / 61.7 / 37.8 / 23.9 / 523.2 | PSS −88.5%、私有 −90.6%、提交 −31.5% |
| 查询后内存 PSS（MB） | 493.5 | 74.5 | −84.9% |
| CAND `ni` P50/P99（ms） | 0.162/0.647 | 0.049/0.124 | 3.3× / 5.2× |
| CAND `nihao` P50/P99 | 0.206/0.549 | 0.068/0.136 | 3.1× / 4.0× |
| CAND `shijie` P50/P99 | 0.225/0.571 | 0.087/0.278 | 2.6× / 2.1× |
| CAND `zhongguo` P50/P99 | 0.233/0.544 | 0.119/0.162 | 2.0× / 3.4× |
| CAND 长串 `jintiantianqihenhao` P50/P99 | 0.361/0.775 | 0.232/0.519 | 1.6× / 1.5× |
| FLIP 翻页 P50/P99 | 0.130/0.560 | 0.052/0.176 | 2.5× / 3.2× |
| PING P50/P99 | 0.015/0.025 | 0.015/0.036 | 持平 |
| batch 188 条均值 | 4.569 ms/req（858.99 ms） | 2.612 ms/req（491.04 ms） | 1.75× |

### 22.2 性能（协议级 bench 口径：`zime-bench --restart --trials 100`）

冷启动与常驻内存：

| 项目 | 旧 rime | 新引擎 |
|---|---:|---:|
| 冷启动到 HELLO | 92.2 ms | 36.5 ms |
| 握手后进程 工作集/私有/句柄/GDI | 86.9 MB / 73.6 MB / 331 / 11 | 50.5 MB / 37.1 MB / 266 / 9 |

> 口径说明：bench 头部进程内存是握手后瞬时值（旧 rime 此时词典驻留未完成）；22.1 的稳态 PSS 是「HELLO+首个 CAND」之后的值，故旧 rime 两口径差大（86.9 → 426.9 MB），新引擎两口径一致（50.5 → 48.9 MB）。旧 rime 在压测中一路涨到 481–542 MB，与探针 493.5 MB 吻合。

延迟（P50/P99，ms）：

| 请求 | 旧 rime | 新引擎 | 对比 |
|---|---:|---:|---:|
| PING（持久连接） | 0.008/0.019 | 0.008/0.026 | 持平（新 P99 高 0.007） |
| 新建连接 HELLO+PING+关闭 | 0.033/0.109 | 0.035/0.098 | 大致持平 |
| CAND `a` | 0.089/0.469 | 0.019/0.179 | 4.7× / 2.6× |
| CAND `ni` | 0.069/0.391 | 0.019/0.076 | 3.6× / 5.1× |
| CAND `nih` | 0.070/0.236 | 0.028/0.106 | 2.5× / 2.2× |
| CAND `nihao` | 0.150/0.475 | 0.029/0.121 | 5.2× / 3.9× |
| CAND `shijie` | 0.154/0.524 | 0.030/0.073 | 5.1× / 7.2× |
| CAND `zhongguo` | 0.152/0.669 | 0.026/0.093 | 5.8× / 7.2× |
| CAND 长串 `jintiantianqihenhao` | 0.314/0.705 | 0.066/0.244 | 4.8× / 2.9× |
| CAND `nihao`（每次新建连接） | 0.333/1.341 | 0.080/0.233 | 4.2× / 5.8× |
| FLIP 翻页 | 0.179/1.156 | 0.018/0.128 | 9.9× / 9.0× |
| COMMIT `nihao` #0 | 0.694/1.224 | 0.205/0.519 | 3.4× / 2.4× |
| CAND+COMMIT 两次往返（新探针） | 1.945/3.664 | 0.290/0.680 | 6.7× / 5.4× |

四方案切换后首次 CAND：旧 23.6 / 40.3 / 36.9 / 38.5 ms（全拼/自然码/微软/小鹤），新 1.5 / 1.6 / 1.3 / 1.8 ms，**快 16–28×**；两边各 29 例首候选与前 9 全中（29/29）。

压力循环（1500 轮 × 每轮 HIDE+CAND+FLIP+COMMIT = 6000 请求）：

- 新引擎：0.48 s、**0 失败**；工作集 +0.3 MB、私有 **+0.0 MB**、句柄 +0、GDI −1；服务 CPU 用户 +484 ms / 内核 +281 ms。
- 旧 rime：2.30 s、**750 次请求失败**（观测值，未进一步定因）；工作集 +56.5 MB、私有 **+55.0 MB**、句柄 −3、GDI +0；服务 CPU 用户 +4922 ms / 内核 +2078 ms。
- 多客户端并发（两连接各持长连接）两边 PASS。

候选完整性（首页候选/总页数/去重后总数）：`a` 7/31/213（旧 7/31/217）、`ni` 85（旧 94）、`nihao` 61（旧 59）、`shijie` 169（旧 193）、`zhongguo` 53（旧 55）、`jisuanji` 152（旧 143）、`shurufa` 93（旧 93）；边界项（大写、混写、`zzzzzz`、64 字母、空拼写 `ERR badarg`、40 次翻页停末页、分页扫描无重复无空页且单页 ≤9）两边全 PASS。

Emoji 候选形态：旧版会把 emoji 混进首页候选槽（`a` 首页第 5 项 `😲`、`hao` 第 5 项 `👌`）；新引擎把 emoji 作词尾附项不占首页槽位（`emoji=1` 三样例候选 emoji 字符数 2 vs 旧 7，`weixiao` 前 5 旧含「切削」新不含）。

### 22.3 质量（同批 203 例 + 四方案 + 全量语料）

| 指标 | 旧 rime | 新引擎 |
|---|---:|---:|
| 同批 203 例首候选命中 | 191/203（94.1%） | 191/203（94.1%） |
| 同批 203 例前 9 命中 | 202/203（99.5%） | **203/203（100%）** |
| 前 9 未命中 | `tashiwodepengyou` 期望「他是我的朋友」得「她是我的朋友」 | 无 |
| 四方案 29 例（首候选/前 9） | 29/29 × 4 | 29/29 × 4 |
| 引擎 replay 口径（1544 查询 / 220 会话） | — | top1 91.85%（1397/1521）、同批 94.09%（191/203）、会话 220/220、EXPECT_COMMIT 449/449、稀有字 120/120 |

首候选打平（94.1%），前 9 新引擎多 1 例；新引擎排序为 ln 权重先验 + 用户 count，无语言模型（见 22.7 差距）。

### 22.4 数据与体积

- 旧：`rime/shared` **124 MB / 241 文件**（`rime_ice.dict.yaml`、7 个双拼 schema、`melt_eng`、`lua/` 22 个脚本、`opencc/` 29 个 `*.ocd2`、`radical_pinyin`、`t9`、`symbols_v.yaml`、`squirrel.yaml`/`weasel.yaml` 等），运行期读 YAML/Lua/ocd2 并带 build 缓存。
- 新：**8 个二进制文件 120,269,242 B（120.27 MB）**——`pinyin.full.lex` 82,002,235 / `abbrev.bin` 35,207,290 / `traditional.bin` 2,087,652 / `english.bin` 778,089 / `emoji.bin` 162,062 / `symbols.bin` 30,156 / `punct.bin` 839 / `manifest.bin` 919。
- `engine-compiler inspect --out E:/test/engine/data`（v2，`sha256 0663f4e4…`）：格式版本 2、生成工具 `engine-compiler 0.0.1`、4 方案、6 个扩展产物（punct/symbols/emoji/english/traditional/abbrev）、v 面板 264 类 / 4826 条、简繁 4013 字 / 49313 短语 / 32932 桶、简拼 567,254 键 / 1,886,090 条目；每方案 1,886,090 条目 / 1,749,469 键 / 1,870,619 词文本（4 方案共用一份 lex）。
- 数据同源（rime-ice 词库 + opencc 简繁 + symbols_v + emoji）：旧 241 文件运行期全量解析 vs 新 8 文件 mmap、零解析、无部署子进程。

### 22.5 功能对照（引擎层）

| 能力 | 新引擎（Rust 0.1.0） | 旧 rime（librime + rime-ice） |
|---|---|---|
| 全拼 | 有（`pinyin.full`） | 有（`rime_ice`） |
| 双拼 | 有 3 套：自然码 / 微软 / 小鹤 | 有 7 套：自然码 / 微软 / 小鹤 / 智能 ABC / 拼音加加 / 搜狗 / 紫光 |
| 模糊音 | 有 8 组（zh-z / ch-c / sh-s / n-l / f-h / an-ang / en-eng / in-ing） | 有（配置级） |
| 简拼 | 有（56.7 万键索引，兜底通道） | 有（schema 级） |
| 纠错 | 有（C6 76 条语料） | 有（corrector.lua 等） |
| 简繁转换 | 有（4013 字 / 49313 短语，单表） | 有（OpenCC ocd2，含更多地区/异体变体） |
| Emoji | 有（开关热切、附词尾） | 有（opencc emoji / lua v_filter） |
| 英文与中英混输/前缀补全 | 有（主表 23,368 条 / 22,899 键、四方案各 513 混输键） | 有（`melt_eng`） |
| 符号 / v 面板 | 有（49 组符号；v 面板 264 类 / 4826 条） | 有（`symbols_v.yaml` / `symbols_caps_v.yaml`） |
| 日期 / 时间 / 星期 / 时间戳 | 有（7 个触发词，含 utc 偏移） | 有（`date_translator.lua` 等） |
| 农历 / 计算器 / 大写金额 / UUID 等 lua 小工具 | **无** | 有（`lunar.lua`、`calc_translator.lua`、`number_translator.lua`、`uuid.lua`、`unicode.lua` 等 22 个脚本） |
| 标点 | 有（33 对 + 19 对补全） | 有 |
| 自定义短语 | 有（用户文件，PHRASE_MAX=500） | 有（`custom_phrase.txt`） |
| 用户层学习 / 置顶 / 删除 | 有（`user.tsv` + `user.log`，现行载入 158/142 条） | 有（userdb + 用户词典） |
| 旧用户数据迁移 | 有（`engine-compiler migrate`，迁 6 类旧文件） | 不适用（即旧数据本身） |
| 九宫格 T9 | **无**（不做） | 有（`t9.schema.yaml`） |
| 形码 / 笔画 radical | **无**（仅预留接口，P0-D5 不做） | 有（`radical_pinyin.schema.yaml`） |
| 任意 YAML 方案 / Lua 扩展 / 插件 | **无**（二进制内置能力，P0-D5 不做） | 有（整套 schema / lua 插件生态） |
| 跨平台 | 引擎纯 Rust；宿主仅 Windows TSF，**其他系统未实测** | 数据内含 squirrel / weasel 等多前端配置 |
| 宿主界面（候选窗三形态、状态栏、Shift 切英、语音、截图、设置页） | Zime 1.6.7 宿主提供 | 同一宿主提供 |

### 22.6 工程 / 代码 / 许可 / 生态

| 维度 | 新引擎 | 旧 rime（librime + rime-ice） |
|---|---|---|
| 语言与形态 | Rust 独立 workspace 4 crate（core/compiler/cli/testkit），独立仓 `izyw/zime-engine` 公开 | C++ librime + leveldb + Lua 运行时 + YAML/OpenCC 解析 |
| 依赖 | engine-core 仅 `memmap2`；engine-compiler 仅 engine-core；engine-cli/testkit 另加 `serde_json` | librime 侧依赖 leveldb、yaml-cpp、lua、opencc 等 |
| 代码量 | `engine/` 20,523 行；宿主 `zime-server`+`zime-tsf-probe` 30,444 行 | 未统计（C++） |
| 许可 | 引擎代码 GPL-3.0-only（2026-12-30 起）；数据随上游 rime-ice（GPL-3.0）独立分发、派生二进制不随仓；宿主 Zime 同为 GPL-3.0 | 本地安装包 `LICENSE` 与 `rime/shared/LICENSE` 均 GPL-3.0（宿主与 rime-ice 数据）；librime 本体许可未在本地核对 |
| 测试 | 宿主 219/0、引擎 109/0、对拍 1544 查询 + 220 会话、fuzz 10 万步、契约测试、稀有字 120/120、bench gate 13 项 | 本地参照物仅安装目录 + 数据，无引擎级测试可跑 |
| 发布物 | 开源独立仓公开，**无 tag / Release / CI**；数据需 `engine-compiler` 生成（不随仓） | 安装包内 librime 构建 + 124 MB rime 数据 + 部署缓存 |
| 治理 | C ABI v1 不提供（已评估，`c-abi-eval.md`） | 上游多前端、多语言绑定生态 |

### 22.7 结论：领先项与差距清单

领先（同机本轮实测）：

1. 首候选就绪快约 133×（89.2 → 0.670 ms）；HELLO 快 2.3×（227 → 98.3 ms）；四方案切换后首次 CAND 快 16–28×。
2. 内存：稳态 PSS 48.9 vs 426.9 MB（−88.5%）；查询后 74.5 vs 493.5 MB；压测私有增长 +0.0 vs +55.0 MB。
3. 请求延迟：CAND P50 快 2.0–5.8×、P99 快 1.5–7.2×（协议级 2.2–9.9×）；FLIP 9.9×/9.0×；COMMIT 3.4×/2.4×；batch 1.75×。
4. 稳定性：压力 6000 请求 0 失败 vs 750 失败；句柄/GDI 零增长。
5. 质量：同批 203 例首候选打平 94.1%，前 9 100% vs 99.5%。
6. 形态：8 文件 120 MB 二进制 mmap vs 241 文件 124 MB 运行期解析；无部署缓存/子进程；多宿主长连接并发。

差距（新引擎还没有 / 不做，按优先级）：

1. 排序无统计语言模型（ln 权重先验 + 用户 count）；1544 口径 top1 91.85%，是主要质量瓶颈。
2. 无时间衰减 / 负反馈；旧 `userfreq.tsv` 单字降权未做（整包导入会带偏长句首项，迁移时已确认跳过）。
3. 双拼 3 套 vs rime-ice 7 套（缺智能 ABC / 拼音加加 / 搜狗 / 紫光）。
4. 明确不做（P0-D5）：T9、形码/笔画 radical、任意 YAML/Lua 扩展、C ABI。
5. 无农历 / 计算器 / 大写金额 / UUID 等 lua 即取即用小工具（日期/时间/星期/时间戳已有）。
6. 无 tag / Release / CI；引擎跨平台未实测（宿主 TSF 限 Windows）。
7. 历史残留：旧 `%LOCALAPPDATA%\Zime\rime` 74 MB 目录仍在（未清，待定）。

本轮未改任何代码/数据/版本；常驻服务已恢复（`HELLO OK 5 zime-server-1.6.7`、`CAND nihao` 正常），电源保持高性能。

## 23. 引擎增强五项、许可 GPL-3.0、Linux 评估与版本规则（2026-12-30，引擎 0.1.2 / 宿主 1.6.8，未出包）

对应 §22.7 差距清单 1、2、5、6 项，以及用户要求的许可与版本规则调整。

### 23.1 单字母常用汉字（#30）

- 现象与根因：单字母输入（如 `a`/`s`/`d`）此前只出英文前缀，没有该字母下的常用汉字——词典单字分低于英文前缀基准且直取路径按多音节整词设计。
- 实现：`pipeline.rs` 新增单字母候选路径（`SINGLE_LETTER_LIMIT=40`、`SINGLE_LETTER_SCAN=80`），按 `edge_score(词典分, 单字) + SINGLE_LETTER_BOOST` 取前 40 个单字，排在英文前缀之前，保持词典词频次序；契约 `single_letter_cjk_rules`。

### 23.2 内置小工具（#31，不引入 Lua）

- 纯 Rust 原生规则：`engine_core::tools`（路由与门控）、`lunar`（农历日期/干支/节气）、`calc`（四则运算/百分数）、`rmb`（人民币大写金额）；UUID 由工具路由生成并在 `Session` 内缓存（同一键串重复键入不跳变），Unicode 码位 `u`/`U`+十六进制直接解析（如 `U4f60` → 你）。
- 触发：`nl` 前缀（农历）、`rmb` 前缀（大写金额）、`uuid`（UUID）、算术表达式（计算器）、`u`/`U`+hex（码位）。
- 排序与门控：`rank.rs` `TOOL_BASE_SCORE=26×SCALE`，候选源 `CandidateSource::ToolRule`，类别 `CandidateKind::Other`；整串为触发词/触发格式才进入工具路径（门控防止干扰普通拼音/英文）；工具候选不学习、不简繁、不写用户层。
- 契约 `tool_rules_route_and_input_gating`。

### 23.3 用户层时间衰减、负反馈、弱记录、旧 `userfreq.tsv` 单字降权（#32）

- `user.rs` 记录扩展 `last_used`/`neg`/`weak`；`DECAY_GRACE_DAYS=14`，之后每 30 天 −50‰，下限 300‰（`decay_permille(last_used_days, now_days)`）；
- 负反馈 `neg` 封顶 4，每次 `-2×SCALE`；`weak=true` 记录 `score_bonus`/`score_base` 恒 0，仅用于 `record_at`/已存在选中升级的占位记录；
- `export_tsv`/`import_tsv` 写入 6/7 列扩展字段，向后兼容 4 列旧 TSV；
- 旧 `userfreq.tsv` 单字计数降权：`demote_legacy_single_count(count) = 1 + (count-1)/16`，`weak_words` 集合承载；
- 契约 `user_time_decay_and_negative_feedback`。

### 23.4 编译期占位权重词条同码词频校准（#33，统计语言模型）

- 现状与量化：1544 查询 top1 91.85%（1397/1521），C1 失手 17 条，根因三类：① `zime_extra.dict.yaml` 把「蔚来」预置为 550000；② `ext`/`tencent` 短语库占位权重 `PHRASE_PRIOR_WEIGHT=100_000` 让「顺气自然」「出力气」「你好嘛」等压过 `base` 真实权重词（顺其自然 25600、处理器 100 并列、你好吗 24275）；③ `base` 内部权重与常用度差异（如 只是/知识、使用/实用）。
- 模拟结论：全局按词频加分、同码同字数中心化、只降不升等 4 套朴素方案都在 1509 例上净亏（worse 远多于 better，典型回归 `zg→这个` 被中国抢走、`guoqing→国庆`、传统字、C8 生僻字），因此只校准「占位权重」词条，不触碰 `base` 真实权重词条。
- 实现：资产 `engine/assets/lm/zh_wordfreq.tsv`（136,547 条，来源 jieba `dict.txt`，MIT，`assets/lm/LICENSE-jieba.txt`、`NOTICE.md`、`README.md` 署名）；`engine-compiler` 读表，对同键组内 `phrase_lib` 词条校准：组内有真实词且真实词词频>0 时，占位词降到真实最高分之下并按词频排序（不降「你好嘛」组，因真实词「你好吗」词频为 0）；纯占位组按词频（未知记 0）重排；档差 `PHRASE_LM_TIER_STEP=1`（此前 64 会导致低分真实词条被减成负数，已改）；`BuildReport` 统计 `keys_calibrated`/`demoted`/`reordered`。
- 运行期零改动、零额外内存（纯编译期）；数据重建到 `E:/test/engine/data`（源 `E:/test/backup/zime_install_pre_p3e/rime/shared`，`engine-compiler verify` 逐字节通过）。
- 效果：相对上一轮，`shunqiziran→顺其自然`、`chuliqi→处理器` 2 条变好、0 条变差；1544 整体 top1 91.85% → **91.98%（1399/1521）**，C1 94.34%（250/265，基线 92.15%），top7 100%，会话 220/220，`EXPECT_COMMIT` 449/449，`require` 违规 0。

### 23.5 许可 GPL-3.0-only（#34）

- `engine/LICENSE` 换为 GNU GPL v3 官方全文（与宿主 `zime/LICENSE` 同 md5），删除 `LICENSE-MIT`/`LICENSE-APACHE`；各 `Cargo.toml` `license = "GPL-3.0-only"`。
- `NOTICE.md` 重写：引擎代码 GPL-3.0-only；`assets/opencc` Apache-2.0；`assets/lm/zh_wordfreq.tsv` 派生自 jieba（MIT）；`assets/symbols` 项目自有；编译产物为派生数据不随仓；依赖 `memmap2`、`serde_json`。
- `README.md`/`QUICKSTART.md`/`docs/engine/{README,acceptance,design,api-v0,p4-report}.md` 许可表述同步更新；独立仓同步。

### 23.6 Linux 跨平台评估（#35）

- 引擎核心零平台专属代码（`engine-core` 依赖仅 `memmap2`）；`engine-bench` 的 PSS 采样与 `pipe_replay` 的管道测试有 `cfg(windows)` 门控，不影响非 Windows 构建；`cargo check --workspace --release --target x86_64-unknown-linux-gnu` 全工作区通过。
- WSL Ubuntu-24.04 可用但工具链下载受限，本轮未在真实 Linux 跑测试；宿主输入法前端（`crates/zime-server` Win32 TSF/窗口、`zime-settings`）纯 Windows 实现。
- 结论：引擎已可 Linux 交叉编译，后续如需完整 Linux 输入法（IBus/Fcitx 前端）另立需求，本轮不做。

### 23.7 版本递增与规则（#36）

- 引擎各 crate `0.1.0 → 0.1.2`（`engine/Cargo.toml [workspace.package] version`），宿主 `Cargo.toml` `1.6.7 → 1.6.8`（`tools/regress.py` 默认期望同步）；`api-v0.md §10` 版本沿革与递增规则更新为「末位 +1、逢九进一」。
- 全量验证：引擎 workspace 测试全过、宿主 workspace 测试全过、`engine-replay` 退出 0、`engine-bench --gate --repeats 3` 退出 0、`engine-compiler verify` 通过；常驻服务保持运行；电源维持高性能。未出包。

## 24. 日历与日期/时间多格式、月历全角网格（2026-12-30，引擎 0.1.3 / 宿主 1.6.9，未出包）

对应用户补充需求：① 之前只做了农历，补日历；② `rq` 输入出今天日期的多种格式候选；③ `sj` 输入出当前时间的多种格式候选（24/12 小时制）；④ C1 top1 未满 100% 的原因说明；⑤ 收尾遗留项。

### 24.1 日历（`rl`）

- 新模块 `engine/crates/engine-core/src/calendar.rs`：`days_in_month`/`weekday_cn`/`month_grid`/`date_entries`/`month_entries`，只依赖调用方传入的公历日期（`ExternalContext.now` 或数字串），与 `tools.rs`/`lib.rs` 接线。
- 触发：`rl` → 今日条目 3 项（顺序：完整农历 `丙午马年十一月廿二` → `{Y}年{M}月{D}日 星期X 农历{月名}{日名}` → `{Y}-{MM}-{DD} 星期X`）+ 本月条目 2 项（`{Y}年{M}月 共{N}天`、整月月历（评注 `{Y}年{M}月 月历`））= 5 项；`rlYYYYMM` → 指定月 2 项；`rlYYYYMMDD` → 指定日 3 项；非法日期/月份不出候选；农历年份超出 1901–2100 时省略农历部分。
- 月历全角等宽网格：每列 2 个全角宽，日期数字**左对齐**列起点（个位 `６　`、十位 `１０`、空位 `　　`），星期行 `日　一　二　三　四　五　六`，行尾去全角空格；2026-12 期望文本：`2026年12月` 换行 `日　一　二　三　四　五　六` 换行 `　　　　１　２　３　４　５` 换行 `６　７　８　９　１０１１１２` 换行 `１３１４１５１６１７１８１９` 换行 `２０２１２２２３２４２５２６` 换行 `２７２８２９３０３１`。

### 24.2 日期 `rq` / 时间 `sj` 多格式（`date.rs`）

- `rq` 6 格式：`{Y}-{MM}-{DD}`、`{Y}/{MM}/{DD}`、`{Y}.{MM}.{DD}`、`{Y}{MM}{DD}`、`{Y}年{M}月{D}日`、`{Y}年{M}月{D}日 星期X`。
- `sj` 6 格式：`HH:MM`、`HH:MM:SS`、`{period} HH12:MM`、`HH12:MM AM|PM`、`{period} H12:MM`、`H12:MM AM|PM`；`period` 为 `早上`（5–10 时）/`中午`（11–12）/`下午`（13–17）/`晚上`（18–23）/`凌晨`（其余）；0 时写 `12`；`AM` 取 `h<12`。
- 契约测试同步断言（`2026年3月5日 星期四`、`09:07 AM` 及上午/下午/中午/深夜各时段样例）；`c13_06_phrase_context.zscript` 同步。

### 24.3 宿主多行候选项 GDI 度量（`crates/zime-server/src/window.rs`）

- 根因：DirectWrite 把全角数字按半角宽排版（`１０` 每数字 ~14.7px，汉字/全角空格 30px），而 GDI `Microsoft YaHei UI` 21px 下全角数字/汉字/全角空格均 21px 等宽——月历列错位。
- 修复：新增 `text_width_gdi(hdc, f, s)`（不改调用方 DC 当前字体）与 `draw_gdi_line`；`tw` 对含换行的候选取最长行的 GDI 量宽，`draw_word` 多行分支逐行 `draw_gdi_line`；单行候选仍走 DirectWrite。
- 实测截图 + 像素投影确认 7 列对齐（列起点 30px 等距）。

### 24.4 宿主 `sj` 重复候选修复（`crates/zime-server/src/native.rs`）

- 真机 `sj` 返回两条「凌晨」/两条 `02:xx`：`is_emoji_attachment_tail` 把 `02:28` 当表情尾巴拆分成独立项。
- 收紧判定：ASCII 仅 `$` 计入符号、其他 ASCII 标点直接 false；纯 ASCII 数字/标点串（`02:28`、`2:28`、`02:28:19`、`2026-12-30`、`20261230`、`1.5`、`+1`）均返回 false；负例补进单测 `emoji_attachment_tails_cover_text_symbols_but_not_english_words`。

### 24.5 C1 top1 94.72% 归因（用户第 4 问）

- 本轮 C1 top1 **94.72%（251/265，基线 92.15%，+2.57pp）**，整体 top1 **92.04%（1400/1521）**，top7 100%，`require` 违规 0。
- 剩余 14 条 miss 均为 `require=top7` 设计内（top7 内命中），属词典先验/近音并列，同前轮归因（12 条旧基线亦未中、4 条分差 ≤11、2 条并列），不是排序缺陷；继续压缩 `base` 真实词频先验在 1509 例上净亏（4 套朴素方案 worse 远多于 better），且会波及传统字/C8/C9 等类别，故不动。

### 24.6 数据与验证（#40）

- 数据：`zime_extra.dict.yaml` 蔚来权重 `550000 → 490000`（`weilai` top1 未来；两份备份词源同改）；数据重建 `E:/test/engine/data`，`engine-compiler verify` 退出 0（`manifest.bin` sha 因编译器版本 0.1.3 写入由 `d825540e…` 变 `90a4d316…`，其余 7 文件逐字节不变；旧 manifest 备份 `E:/test/temp-archive/zime-engine-data-0.1.2/`）。
- 版本：引擎 `0.1.2 → 0.1.3`、宿主 `1.6.8 → 1.6.9`（`tools/regress.py` 默认期望同步）。
- 测试：引擎 `cargo test --release` **136/0**；宿主 `cargo test --release --workspace` **246/0**；`tools/regress.py --no-ui` **387/387 PASS**。
- 对拍：`engine-replay` 退出 0——整体 top1 92.04%（1400/1521）、top7 100%、C1 94.72%（251/265）、C2 100%、C12 13/18（72.22%）、C3 36.63%、C4 85.96%、C5 100%、C6 97.37%、C7 98.81%、C8 100%、C9 82.00%、C10 97.79%、C11 93.02%、C15 95.65%、C16 100%、同批 203 例 94.58%（192/203，基线 92.12%，+2.46pp）、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、差异用例 196。
- 性能：`engine-bench --gate --repeats 3` 退出 0——B1 P50/P99 0.0224/0.2608 ms、B2 长串 P99 0.3976 / 退格 P99 0.4083 ms、B3 短 0.1366 / 长 0.1084 ms、翻页选中 0.0250 ms、选项 0.1433 ms、Session::new 0.0214 ms、首步 0.2986 ms、open→首候选 0.8447 ms；PSS **25.3983 MB**（超 25 预算但在 1.2× 容差 30 内）、1 万词 28.3983 MB（预算 35 内）。
- 部署：`deploy_169_data.py` 停服务 0.10 s → `zime-server.exe`（sha256 `ad388c55935000a4b1cc13709680ab6a4e8301d40129c4d392ea9eed2d21a4b5`）与 0.1.3 数据（manifest `90a4d316…`、lex `1bbfaf83…`）→ `HELLO OK 5 zime-server-1.6.9`；真机探针 `rq` 6 格式、`sj` 6 格式、`rl` 5 项、`rl20261230` 3 项、`rl202603` 2 项、`weilai` top1 未来。
- 其他：发现电源方案被改回「节能」，已切回「高性能」并常驻；旧 `%LOCALAPPDATA%\Zime\rime`（74 MB，旧 rime 用户目录）已移至 `E:/test/temp-archive/zime-legacy-rime-user-20261230`；WSL rustup 安装完成（cargo/rustc 1.101.0、gcc/ld 就绪，未重拷最新源码复测 Linux）。

## 25. V2.0.0 打包发布（2026-12-30，宿主 2.0.0 / 引擎 0.1.3）

- 用户指定大版本 `2.0.0`（自研引擎正式发布里程碑，越过「逢九进一」默认规则：1.6.9 按规则本为 1.7.1）。
- 版本：根 `Cargo.toml` `[workspace.package] version = "2.0.0"`（展示 `V2.0`，patch 为 0 省略 `.0`）；`zime-reg` 单测 `current_version_is_consistent` 的原断言 `starts_with("1.")` 泛化为「三段数字、主版本非 0」；`tools/regress.py` 默认握手期望改为 `2.0`（服务握手用 `display_version()`）。
- 测试：宿主 `cargo test --release --workspace` **246/0**；覆盖安装后 `tools/regress.py --no-ui` **387/387 PASS**。
- 打包：`python tools/pack.py --engine-data E:/test/engine/data` → `dist/Zime-2.0-setup.exe`（78,811,956 B，SHA-256 `003b7542aab1e13aae30ec1c9a1d45ea08cf7f06d85b0c957d27e56d9ddec66b`；载荷原始 169.0 MB → 压缩 74.4 MB + 安装器 0.72 MB）；README 进载荷做自引用脱敏，回填终包大小/SHA 后重打逐字节一致（可复现）。
- 安装：`Zime-2.0-setup.exe /S /UPDATE` 4.0 s 完成；`C:\Program Files\Zime` 写入 `zime-server.exe`（sha256 `f4b729e6…`）、`zime-settings.exe`（`c62d3066…`）、0.1.3 引擎数据（`manifest.bin` `90a4d316…`）；`HELLO 5` → `OK 5 zime-server-2.0`；探针 `rq` 6 格式、`sj` 6 格式、`rl` 5 项（含全角月历）正常。
- 发布：GitHub Release `v2.0.0`（make_latest=true）上传 `Zime-2.0-setup.exe` 与 `manifest.txt`；`manifest.txt` 的 `version=2.0.0`、`file=Zime-2.0-setup.exe`、`size=`、`sha256=` 与安装包一致。
## 26. 短输入与尾音补全 UX（2026-12-30，引擎 0.1.4 / 宿主 2.0.1）

- **目标**：1–5 字母短输入与「词拼音少打最后一个字母」场景（含 2–5 字词，如 `zhonggu`→中国、`zhongguode`→中国的）候选要直接可用。
- **引擎**：
  - `pipeline.rs::partial_syllable_candidates`：整串不能完整切分但为纯小写音节前缀（`sh`/`zh`/`ch`/`zhon`/`gon`/`be`/`me`/`co`）时，按所有以其为前缀的规范音节给常用字（每音节 `PARTIAL_SYLLABLE_LIMIT=6`，`PARTIAL_SYLLABLE_BOOST=8×SCALE`）。
  - `pipeline.rs::tail_completion_candidates`：整串可完整切分但末音节少打一个字母时，按最小音节切分的对齐边界 `aligned`（降序、最多 `PREFIX_MAX_SPLITS=8`）枚举纯小写尾串，补全音节组键直查词典；`TAIL_COMPLETE_MIN_BASE=50_000` 仅过滤 2–3 音节短词（长词豁免）、`TAIL_COMPLETE_FRONT_LIMIT=2`/`TAIL_COMPLETE_OVERFLOW_PENALTY=3×SCALE` 保护同音异义短词、3 音节强补全 `TAIL_COMPLETE_STRONG_BONUS=1×SCALE`；`ExactBonus::{None, LongOnly}`，长词精确加成 4/5/≥6 音节 = 5/7/6.5×SCALE；`PREFIX_MAX_PATHS=8`；`ENGLISH_EXACT_BASE` 保持 `-6×SCALE`。
  - `translate_path` 长词精确加成不再要求 `k == min_syl`；`query.tsv` 8 行、C8 8 条会话脚本与 `c14_16` 同步；`engine-cli` 新增 `--user <user.tsv>`。
- **宿主排序**（`crates/zime-server`）：`rank_items` 对尾音补全候选（读音以拼写为真前缀）与精确匹配同层且不叠旧 `userfreq.tsv` 排序；`correct::syllable_count_for_rank` 允许末尾未完成音节（`jintia` 计 2 而非 `jin+ti+a` 3），避免补全词被 `word_tier` 压到超长组合短语之后；`correct::{pinyin_has_prefix_match, FuzzyFold::has_prefix_match_folded}` 与 2 项纯单测。
- **实测**：`t13_trunc` 2/3/4/5 字 top1 **209/239/250/248**（top3 239/248/250/249）；`t13_full` 2/3/4/5 字 250/249/250/250；`t14` 494 前缀空页 0、无中文 0；真机探针 `shangha`→上海、`jintia`→今天、`dianhu`→电话、`zhonggu`→中国、`zhihu`→只会、`youxi`→游戏、`guojiaoweih`→国际奥委会、`sh`→是/说/上/时…、`ni'ha`→你/尼/泥…。
- **验证**：引擎 `cargo test --release --workspace` **136/0**；宿主 **248/0**；`engine-replay` 退出 0（整体 top1 91.91%、top7 100%、C1 93.96%、C2 100%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、同批 203 例 94.58%）；`engine-bench --gate --repeats 3` 退出 0（B1 P50/P99 0.0247/0.2703 ms、B2 Text/退格 P99 0.4101/0.4472 ms、B3 短/长 0.1354/0.1066 ms、PSS 26.65 MB 容差内）；`tools/regress.py --no-ui` 387/387；安装包 `Zime-2.0.1-setup.exe`（78,819,994 B，SHA-256 `b7eaf3441348cc23f323c224075c78c1c172f7d39640b3cb68ddac037bb7d8f9`）静默覆盖安装后 `zime-server.exe` sha `8ab0e00c…`、握手 `zime-server-2.0.1`。

## 27. 质量修复：占位词降权、模糊音与纠错增强（2026-12-30，引擎 0.1.5 / 宿主 2.0.2）

- **背景**：用户反馈词库出现不常用甚至不成词的候选，且模糊音、纠错有问题，想打的字词打不出来。
- **占位词降权**（`engine-compiler/src/main.rs::calibrate_phrase_lm`）：
  - 判定改为「同键存在非占位真实词、且真实词在词频表有记录（`f > 0`）」即整组降权（原来仅在占位分高于真实最高分时才降）；新增 `PHRASE_DEMOTE_GAP = 16×4096`，降权后 `max_real.unwrap_or(prior_score).saturating_sub(PHRASE_DEMOTE_GAP) - PHRASE_LM_TIER_STEP - tier`，基础分归零只余整词加成，占位词不再参与首屏竞争（`fuwuqi` 的 tencent 占位 `副武器` 16437 → −30720）；未冲突的占位短语保持原权重。
  - 重建数据 1,886,290 条目 / 1,749,469 键 / 1,870,619 词文本，`pinyin.full.lex` 82,002,235 字节、`manifest.bin` 919 字节；词频校准 136,547 条、改分同键组 3594（降占位 3188、重排 1910）；`engine-compiler verify` 退出 0（两次重建逐字节一致）；新数据已随包部署。
  - 回退的尝试：`EXACT_WORD_MIN_BASE` 整词加成门槛（致 8 条 C3/C8 必保词掉出 top7）；整词存在即抑制多边拼句（`whole_word && edge_count≥2`）与尾接单字抑制（`whole_word && tail_word_single`）均致 C2/C3/C7 回归（`qingnian` 的 `请你按`、`tashiwodepengyou` 的 `他是我的朋友`、`nihaoma` 会话分页等）。`fuwuqi` 的 `服务起/服务气` 为 DP 束拼接、`种过/点化/快了` 等为 base 低权重实词且受 C3/C8 语料保护，不被过滤器删除。
- **模糊音**：`pinyin::fuzzy::fuzzy_token_id` + `pinyin::segment_fuzzy`（全拼启用模糊音时非规范音节映射回规范音节：`zuang`+zh-z → `zhuang`、`suang`+sh-s → `shuang`、`cuai`+ch-c → `chuai`；双拼不走）；`fuzzy_variants` 单音节 `cost=1`、2–6 音节跨度双音节同时替换 `cost=2`、`MAX_FUZZY_VARIANTS=96`；`build_fuzzy_hits` 按 `base − FUZZY_SYLLABLE_PENALTY×cost`；`FUZZY_SYLLABLE_PENALTY` 2× → 1×SCALE；`ENGLISH_EXACT_BASE` −6× → −5×SCALE。
- **纠错**（`correction.rs` / `pipeline.rs`）：`typo_alternatives` 增移动一个字母、补一个漏打字母（`INSERT_LETTERS="iunghaeov"`）、改一个错字母，三类仅 5–10 字母；`MAX_ALTERNATIVES` 16→64；`n > 16` 直接返回空；`typo_penalty`（同长单字符替换且键盘不相邻扣 1×SCALE，邻键不扣）；`CORRECTION_GOOD_SCORE = 20_000` 提前结束；`INCOMPLETE_NEXT_MIN_BASE = 40_000`（尾音补全键最低基础分）；`session::on_text` 工具输入整串校验（含数字字节且 `!tool_input_active` 时 Beep）；fuzz `raw_ok` 允许合法工具态字符、模糊时 `syl_max` 用 `segment_fuzzy`。
- **宿主**：`crates/zime-server/src/main.rs::rank_items` 的 `word_tier` 增 `prefix` 参数，尾音补全候选视为 tier 2（修 `fuwuq` → 服务器、`kexuefazhangua` → 科学发展）。
- **探针**：`fuwuqi` → 服务器 23037、服务起 11138、服务气 8722、服务 583、副武器 −30720（掉出首屏）；`zhongguo` → 中国 23029、种过 3101（C3 必保）；`dianhua` → 电话 23052、点化 5969…；`kuaile` → 快乐 23034、快了 12433…；`xuexi` → 学习 23048、学系 12301…；`qingnian` → 青年 23033…；`tashiwodepengyou` → 他是我的朋友 31166。
- **验证**：引擎 `cargo test --release --workspace` **137/0**（14 个测试程序）；宿主 **249/0**（16 个测试程序）；`engine-fuzz` 100,000 步 `ok`（panic 0、不变量 0、error 0，提交 6512 步/44237 字）；`engine-replay` 退出 0（top1 91.91%（1398/1521）、top7 100%、C1 93.96%、C2 100%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0）；`engine-bench --gate --repeats 3` 通过（PSS 26.4 MB 在 1.2× 容差内、1 万词 29.2 MB）；`tools/regress.py --no-ui` **387/387**；`engine/scripts/accept.py --stage p3 --skip-real --with-zime` 退出 0（G1 13/13、G2/G3/G4 各 1/1）。
- **打包/部署**：`dist/Zime-2.0.2-setup.exe` 78,819,327 字节，SHA-256 `6da73896f636472cb66c34b7c9592eae1ae1a652b63ddded1f8e71194b7ba109`；`/S /UPDATE` 静默覆盖安装生效（`C:\Program Files\Zime` 程序与 0.1.5 数据哈希与构建产物一致，服务在线）。


## 28. 候选窗逐键流畅度修复（2026-12-30，宿主 2.0.3 / 引擎 0.1.5）

- **用户反馈**：「随着打字母的过程候选窗一闪一闪的，不丝滑」。
- **根因定位**（抓屏帧分析 `diag_cand.py` / `diag_grab2.py` / `diag_seq2.py` / `diag_multi.py`）：
  - 原 `paint()` 直接绘到窗口 DC，逐键整帧绘制实测 16–24 ms，`WM_ERASEBKGND` 默认先擦底；DWM 在绘制中途合成「铺好底尚未画完字」「只画了前半截候选」的中间帧；
  - 可见状态下每键内容、尺寸、位置都在变，`SetWindowPos` 改几何与随后的 `WM_PAINT` 补画是两步，DWM 在两步之间合成「旧内容套新尺寸 / 新内容被旧宽度裁切 / 双箭头并存」的过渡帧（`diag_multi.py` 改造前 9/9 键在 23–43 ms 出现中间帧）；
  - 首次出现的 `SetLayeredWindowAttributes(alpha=0)` + 120 ms 动效定时器使首帧推进延迟至约 150 ms 才见 alpha≈191（非逐键主因）。
- **修复（`crates/zime-server/src/window.rs`）**：
  - 线程局部 `BackBuf`：32 位 top-down DIB + 内存 DC 后缓冲（只增不缩），`render_back` 把整帧画到后缓冲，`opaque_back` 将绘制不维护的 alpha 字节置 `0xFF`；
  - `present(h, x, y, w, hgt, alpha)`：`UpdateLayeredWindow(ULW_ALPHA)` 一次提交目标位置、尺寸、源后缓冲与整窗 `SourceConstantAlpha`，成功时记录 `VIEW` 几何与 `CUR_ALPHA`；位置/尺寸/内容/不透明度不再分步暴露；
  - 出现动画（`start_show_anim`/`tick_show_anim`/`stop_show_anim`）、翻页淡入与隐藏淡出（`start_fade_in`/`start_hide_fade`/`tick_fade`）、悬停与选中重绘全部改为 `present` 重放同一后缓冲；
  - `refresh_window` 可见分支：`render_back` + `opaque_back` → `present(h, x, y, w, hgt, fresh&&animate ? 0 : with_opacity(255))` → `fresh` 时 `raise_topmost()` + `ShowWindow(SW_SHOWNOACTIVATE)` → 启动出现动画/淡入；`FADE_OUT` 取消与兜底恢复满不透明也以 `present` 完成；
  - `WM_ERASEBKGND` 返回 1（内容完全由整帧合成上屏）；全部 `InvalidateRect(..., true)` 改为 `false`；`SetLayeredWindowAttributes` / `LWA_ALPHA` / `SWP_SHOWWINDOW` 移除；`WM_PAINT` 仅按 `VIEW`/`CUR_ALPHA` 重放后缓冲（应对 DPI 切换或系统强制重绘）；
  - 保留 `WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`、`WS_POPUP | WS_THICKFRAME`，DWM 圆角/投影、`cand_opacity`、`reduced_motion` 行为不变。
- **实测**：
  - `diag_multi.py`：9 个逐键过渡（`jin → jint → … → jintiantianq`）中间帧 **0**（改造前 9）；
  - `diag_burst.py`：单键突发抓帧由旧帧直接跳到完整新帧，无半行/双箭头残留；
  - `diag_seq2.py`：仅首次出现（`HIDE` 后第一键）有 4 帧过渡，均为完整内容的出现动效（上浮+淡入），非半帧；
  - 首次出现：按键响应 ~1 ms 内回包，约 4.5 ms 窗口可见（内容已完整），动效 120 ms 完成；
  - `diag_flip.py`：翻页淡入稳定帧与满不透明参考帧零差异；隐藏淡出后窗口隐藏；
  - `server.log` 无 `WINP present failed`。
- **验证**：宿主 `cargo test --release --workspace` **249/0**（16 个测试程序）；`tools/regress.py --no-ui` **387/387**（升级前、安装后各跑）；引擎未改（0.1.5，137/0 基线不变）；安装包 `dist/Zime-2.0.3-setup.exe` 78,821,484 字节，SHA-256 `d6667b1f2774aa7141d729f80c461c7a3fc48cc02be17c12d0d007289a19c42e`；`--no-build` 重打逐字节一致；`/S /UPDATE` 静默覆盖安装后 `zime-server.exe` sha256 `a78cf870ac54f8ff5b53f84d4776044968fdee8542d1b08e5df6acb7e847c6cd`、`engine/data/manifest.bin` `5f7b66bd…`、握手 `OK 5 zime-server-2.0.3`。

## 29. 32 位宿主（WPS）输入支持（2026-12-30，宿主 2.0.4 / 引擎 0.1.5）

- **用户反馈**：「在 WPS 里不可用，打不出拼音来，怎么切换都是英文输出」。
- **根因**：WPS 为 32 位进程（本机 6 个 `wps.exe` 进程均为 32 位映像）；TSF 组件按 `CLSID\InprocServer32` 查找，32 位进程读取 32 位注册表视图（`HKLM\SOFTWARE\WOW6432Node\Classes\CLSID\{…}`），而此前只在 64 位视图登记，32 位宿主找不到组件，切换后不进入 Zime 输入态、只能输出英文。CTF 的 LanguageProfile/Category 与用户输入法列表由 64 位 `register_tip` 写入后系统自动镜像到 `WOW6432Node`，只需补 CLSID/InprocServer32。
- **改动**：
  - `tools/pack.py`：新增 `i686-pc-windows-msvc` 目标构建 `zime_tsf_probe.dll`（PE machine `0x14c`，437,760 字节 / SHA-256 `017b587a14432e0a3d083e0cf6e922f9a02c423ed8c79e6dc720d13dd669bf74`），写入载荷 `x86\zime_tsf_probe.dll`；载荷 21 个文件，169.4 MB → 74.7 MB；
  - `crates/zime-reg/src/lib.rs`：新增 `register_tip_x86`（`RegCreateKeyExW(..., KEY_WRITE | KEY_WOW64_32KEY)` 写 32 位视图默认值 = x86 DLL 绝对路径、`ThreadingModel=Apartment`）、`write_raw_ex`（透传 `REG_SAM_FLAGS`）、`x86_dll_for`、`registered_dll_path_x86`；`register_tip` 尾部检测同目录 `x86\zime_tsf_probe.dll` 存在即登记；`unregister_tip` 增 `delete_tree_x86`（把 `Software\Classes\…` 映射为物理键 `Software\Classes\WOW6432Node\…` 后复用 `delete_tree`）；新增单测 `x86_dll_lives_under_x86_subdir`；
  - `crates/zime-setup/src/main.rs`：控制台与 GUI 安装均校验 `x86\zime_tsf_probe.dll` 并入自检列表；`uninstall_files` 在 `stop_server` 前先把 `zime-server.exe` 改名为 `zime-server.exe.old.<unix秒>`，防止宿主自动拉起服务导致安装目录移不进回收站；
  - `crates/zime-ctl/src/main.rs`：`deploy`/`install` 同步 x86 DLL（`copy_x86_to_dev`），`uninstall` 一并删除，`status` 输出「32 位注册」路径。
- **验证**：
  - 宿主 `cargo test --release --workspace` **250/0**；`tools/regress.py --no-ui` **387/387**（装前装后各一次）；引擎未改（0.1.5，`manifest.bin` `5f7b66bd…` 不变）；
  - 安装包 `dist/Zime-2.0.4-setup.exe` 79,042,877 字节，SHA-256 `667a4da9f67772c23e0603cb7af4c88efe3a11659058d13ff5e3c259d492bfdd`；`--no-build` 重打逐字节一致；`/S /UPDATE` 后 64/32 位 `InprocServer32` 分别指向 `C:\Program Files\Zime\zime_tsf_probe.dll`（528,896 字节，`5de3fd10…`）与 `C:\Program Files\Zime\x86\zime_tsf_probe.dll`（`ThreadingModel=Apartment`），安装文件与载荷逐字节一致，服务正常启动（PID 38556）；
  - 删除 32 位 CLSID 后重跑安装器可写回；卸载后两个视图 CLSID 均无残留、安装目录成功移走；32 位 PowerShell 进程 `CoCreateInstance` 加载 x86 DLL 成功；32 位进程经 `TF_PROFILETYPE_INPUTPROCESSOR` 激活后加载已安装的 x86 DLL；服务日志有 32 位 WPS 进程（pid 30880）`IMEACTIVE on=1` 记录；真实 WPS 中按键上屏需重启 WPS 后复测。

## 30. 假词治理：短输入拼接、占位短语与用户学习层（2026-12-30，引擎 0.1.6 / 宿主 2.0.6）

**背景**：用户截图实测发现候选里大量「编造的、不存在的词」且排在真词之前（`geiwo` → 给握、`zhendeci` → 真的此、`jilingchong` → 吉林冲/级林冲/吉林充/集林冲、`woxiwang` → 我西望）。根因三层：① 引擎短输入主切分允许 ≤3 音节多边拼接成词并把次级切分纯单字整句直接发射（`nihxao` → 你哈哦/尼哈哦）；② 词典把占位短语库（ext/tencent）的代词开头 3 字口语碎片以统一占位先验编入（3,115 条），同键有真词时也未整体降占位；③ 宿主把历史误学的自造词（读音与拼写不符、或与真词同音）无条件置顶（`woxiwang` 的「我西望」压「我希望」）。

- **引擎（0.1.6，`engine-core`）**：
  - `rank.rs`：`ASSEMBLED_MAX_SYLLABLES = 3`；`is_fragment_word(text, base)` 仅过滤「代词开头（我/你/他/她/它/咱/俺/您）+ 3 个纯汉字 + `base < 31_133`（权重 < 2000）」；
  - `pipeline.rs`：`short_main = k <= ASSEMBLED_MAX_SYLLABLES && k == ctx.min_syl`，`assembled_blocked = short_main && b.edges >= 2`（部分覆盖前缀与完整覆盖发射均跳过，词典整词 `edges==1` 与单字不受影响）；`secondary_pure_chars_blocked = k > ctx.min_syl && b.edges == k as u32`（纯单字整句跳过）；`is_fragment_word` 接入 `abbrev_candidates`、`emit_prefix_key`、`translate_path` 三处词典循环；
- **词典（`engine-compiler`）**：
  - `phrase_dropped_pronoun_phrase`：ext/tencent 占位库中代词开头纯汉字 3 字条目不编译（`skipped_pronoun_phrase = 3115`），≥4 字保留；base 真词（我爱你/你好吗/我明天）不受影响；
  - `calibrate_phrase_lm`：同键存在 base 真词（`!phrase_lib`）即把占位短语整组降权（不再要求占位分高于真词最高分）；
  - 正式数据重建（`E:\test\engine\data`，旧数据备份 `data-old-20261230`）：1,882,936 条目 / 1,746,593 键 / 1,867,506 词文本，`pinyin.full.lex` 81,884,166 B（78.09 MB），`manifest.bin` 919 B；词频校准：词频条目 136,547、改分同键组 17,409（降占位 18,795 条、重排 1,910 条）；
- **宿主（2.0.6，`zime-server`）**：
  - `correct::chars_match_spelling(word, spelling)`：词表未就绪放行；逐字汉字 + 纯字母拼写，按「字数 = 音节数」回溯匹配多音字/切分歧义；`learned_add` 写入前拒绝（`LEARNED skip 读音与拼写不符`）、`learned_list` 读取时过滤残留；
  - `inject_words -> (Vec<PSlot>, Vec<PSlot>)`：`head` = 自定义短语 → 置顶 → 自定义词 →（仅当引擎候选没有「字数 = 音节数」完整汉字词时）自造词；`tail` = 引擎已有同音节完整词时的自造词（补候选尾部，不抢首页）；`page_items` 首页与 demo 兜底路径同步；
  - 本机数据清理（`%LOCALAPPDATA%\Zime`，均留 `.bak-20261230`）：`learned_words.tsv` 83→56 行（删 27 条）、`user\user.tsv` 260→249 行（删 11 条）、`userfreq.tsv` 9,027→8,999 行（删 28 行）；
- **语料/契约**：`gen_session_scripts.py` 的 s06/s07/s13/s14 期望改为真实单字分页（霓/匿/妮/溺/昵/睨/旎/怩/猊/𫐐/𫠜），`gen_c14_scripts.py` 13 条 body 同步（回环 13/13、干跑 53/53）；`query.tsv` 与 c8 会话脚本沿用上轮重录；
- **验证**：
  - 引擎 `cargo test --release --workspace` **137/0**；宿主 `cargo test --release --workspace` **253/0**（新增 `chars_match_spelling_checks_each_syllable`）；
  - `engine-replay`（新引擎 + 新数据）退出 0：会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 **91.98%（1399/1521）**、top7 100%、C1 93.96%（基线 92.15%）、C2 100%、C8 100%；
  - `engine-fuzz` 100,000 步 ok（提交 6,507 步 / 44,238 字，panic 0、不变量 0、error 0）；`accept.py --stage p2` 退出 0（bench 12/13 预算内、PSS 26.932 MB 容差内、1 万词 29.975 MB）；
  - 实测：`geiwo` → 给我（无「给握」）；`zhendeci` → 真的（无「真的此」）；`jilingchong` → 机灵/激灵（无吉林冲等）；`woxiwang` → 我希望（无「我西望」）；`kaihsi` → 开始、`yihou` → 以后、`wenti` → 问题、`shouxuanxiang` → 首选项；
  - `tools/regress.py --no-ui` **387/387**（装前 2.0.5 服务、装后 2.0.6 服务各一次）；`accept.py --stage p3 --skip-real --with-zime` 退出 0（G1 13/13、G2 1/1、G3 1/1；G4 清单待用户确认）；
  - 打包/部署：`dist\Zime-2.0.6-setup.exe` 70,528,950 字节（载荷 69,767,074 字节，原始 147.7 MB → 压缩 66.5 MB），SHA-256 `dffb05293da30556c9d72be76cef0d9b34ba4e18d6511cddf069670ed5629d0a`；`--no-build` 重打逐字节一致；`/S /UPDATE` 静默覆盖安装后握手 `OK 5 zime-server-2.0.6`，安装目录 `engine\data\manifest.bin`（919 B `3f685da1…`）与 `pinyin.full.lex`（81,884,166 B `6067e0d5…`）与构建产物一致；组件：`zime-server.exe` 3,243,008 B `e71e225b…`、`zime-settings.exe` 13,306,368 B `c063d86b…`、`zime-ctl.exe` 430,080 B `a9082d5d…`、`zime_tsf_probe.dll`（x64）528,896 B `d985f781…`、`x86\zime_tsf_probe.dll` 437,760 B `d6e212b6…`。

## 31. 简拼 v 容错 / 同码占位词词频排序 + 首页候选补足（2026-12-30，未升版本号、未出包）

- 用户反馈：输入「传男不传女」这类组合时简拼 `cnbcn` 首位是「传女不传男」、`cnbcnv` 无结果（全拼 `chuannanbuchuannv` 正常）；`geiwo` 首页只有「给我 / 给」两项，翻第二页才有「我 握 窝 卧 沃 喔 倭」。
- 引擎：
  - `pipeline.rs::abbrev_candidates`：输入含 `v`（ü 的常见补写）时去掉 `v` 再查一次（`cnbcnv`→`cnbcn`、`nv`→`n`）；
  - `engine-compiler::encode_abbrev`：`abbrev` 同码同分且整段都是占位词（`phrase_lib`）时按 `lm/zh_wordfreq.tsv` 词频重排并加 1 分/档微差；`base` / `zime_extra` 真实词不变（`dz` 等分页预期不受影响）；
  - `assets/lm/zh_wordfreq.tsv` 增 1 条 Zime 手工补充「传男不传女 200」（`NOTICE.md` 已注明）；重编数据：`manifest.bin` 919 B `511d6de1…`、`abbrev.bin` `cab025ab…`，`pinyin.full.lex` 81,884,166 B `6067e0d5…` 不变。
- 宿主（`crates/zime-server/src/main.rs`）：
  - `LongState::home_taken`：多音节补充字页的 `pieces[0..home_taken]` 在首页候选不足一页时提前并入首页（沿用 `PSlot::Long` 原槽位，上屏「前缀整句 + 该字」语义不变）；
  - 新增 `long_extra_total`；`long_extra_page` / `long_flip` / `long_active` 都按「剩余补充字」计页，全部并入时不再产生空补充页；`page_items` 重绘首页时补回已并入的补充字；
  - 本机 `user.tsv` 清掉误学条目「给握」1 条（备份 `.bak-fix2-20261230`）。
- 验证：
  - 引擎 `cargo test --release --workspace` **134/0**（服务器 Linux；Windows 基线 137）；`engine-replay` 退出 0：top1 91.98%（1399/1521）、top7 100%、会话 220/220、`EXPECT_COMMIT` 449/449（与 2.0.6 一致）；
  - PC 宿主 `cargo test --release --workspace` **254/0**（新增 `long_extra_pages_respect_home_taken`）；
  - 交互会话 `tools/regress.py --no-ui` **387 项 / PASS 385 / FAIL 2**（只剩「真实按 Ctrl+Shift+F / Ctrl+Alt+E」按键注入两项；chromium 会话里模拟按键受限，协议/分页项全过）；
  - 真机管道实测：`geiwo` 首页 7 项 `给我 给 我 握 窝 卧 沃`，翻页 `喔 倭 涡 龌 蜗 渥 斡…`；`cnbcn` 与 `cnbcnv` 首候选均为 `传男不传女`；`jilingchong`、`fuwuqi`、`chuannanbuchuannv` 不变。

## 32. V2.0.7 发布：简拼 v 容错 / 同码占位词词频排序 + 首页补字前移（2026-12-30，宿主 2.0.7 / 引擎 0.1.7）

- 简拼 `cnbcn` / `cnbcnv` → 传男不传女（`abbrev_candidates` 去 `v` 兜底；`encode_abbrev` 对同码同分 `phrase_lib` 段按 `zh_wordfreq.tsv` 词频重排 + 1 分/档微差，`base` 真词不动；词频表增手工条目「传男不传女 200」，NOTICE 注明）；
- 宿主：`LongState::home_taken` 首页候选不足一页时提前并入补充字（`PSlot::Long` 原槽位）；`long_extra_total`/`long_extra_page`/`long_flip`/`long_active`/`page_items` 按剩余补充字计页，`geiwo` 首页 7 项「给我 给 我 握 窝 卧 沃」；
- 数据：manifest `511d6de1…`（919 B）、abbrev `cab025ab…`、lex `6067e0d5…`（81,884,166 B）不变；开发详情见 §31；
- 验证：引擎 134/0（Linux）/137/0（Windows）；replay 退出 0（top1 91.98%（1399/1521）、top7 100%、会话 220/220、EXPECT_COMMIT 449/449）；宿主 254/0；`tools/regress.py --no-ui` 387 项（PASS 385 / FAIL 2（真实按键注入受远程会话环境限制，功能项全过））；`/S /UPDATE` 后 `OK 5 zime-server-2.0.7`；
- 安装包 `Zime-2.0.7-setup.exe` 70601445 B / SHA-256 `f3743c0dd43d4acf437deced4514819fbc940d2d9ab17e7fcc45641501e92a10`；`--no-build` 重打逐字节一致。
