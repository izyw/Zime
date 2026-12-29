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
| 许可文件 | `engine/LICENSE-MIT`、`engine/LICENSE-APACHE`、`engine/NOTICE.md` | 代码 MIT OR Apache-2.0；资产与派生数据许可、依赖声明（详见 §4） |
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
- 独立仓库布局：根下有 `Cargo.toml`、`README.md`、`QUICKSTART.md`、`LICENSE-MIT`、`LICENSE-APACHE`、`NOTICE.md`、`crates/`、`assets/`、`examples/`、`scripts/`、`docs/`。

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

- **代码**：`engine/crates/*` 与 `engine/scripts/*` 为 **MIT OR Apache-2.0**（`Cargo.toml` workspace `license = "MIT OR Apache-2.0"` 既有；新增 `engine/LICENSE-MIT`、`engine/LICENSE-APACHE`（Apache-2.0 官方全文 11,358 B））。
- **随仓资产**：`engine/assets/opencc/{STCharacters,STPhrases}.txt` 为 OpenCC 简繁词表（Apache-2.0，文件头保留原始声明）；`engine/assets/symbols/symbols.tsv` 为项目自有（MIT OR Apache-2.0）。
- **派生数据**：`engine-compiler build` 产物（`manifest.bin`、`pinyin.full.lex`、`abbrev.bin`、`emoji.bin`、`english.bin`、`symbols.bin`、`punct.bin`、`traditional.bin`）不随仓库分发，由使用者用自备词库源编译；其许可随上游词库（如 GPL-3.0 词库要求署名与源码提供），`traditional.bin` 派生自 OpenCC（Apache-2.0）。详见 `engine/NOTICE.md`。
- **宿主应用**：Zime 输入法整体仍为 GPL-3.0（根 `LICENSE`），与引擎代码双许可相互独立。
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

- **远端**：`https://github.com/izyw/zime-engine`（`izyw` 账号、公开、MIT OR Apache-2.0 声明随 `LICENSE-*`/`NOTICE.md`），默认分支 `main`，描述与 topics（`input-method`、`pinyin`、`ime`、`rust`、`chinese`）已设置。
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
