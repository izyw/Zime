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
- 非 Rust 集成替代路径：批处理/脚本用 `engine-cli batch`（TSV 查询 → JSONL 结果）；进程内低延迟集成用 Rust 嵌入 `engine-core`（`examples/minimal.rs`）。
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
- 可选后续：`engine-cli batch` 支持 JSONL 输入与 `.zscript` 播放模式；C1 17 条 miss 调优；`zime-bench` 压力循环基准脚本缺陷；旧用户数据 `%LOCALAPPDATA%\Zime\rime\user` 迁移/清理决策。

## 8. 实际拆仓执行（2026-12-29）

- **远端**：`https://github.com/izyw/zime-engine`（`izyw` 账号、公开、MIT OR Apache-2.0 声明随 `LICENSE-*`/`NOTICE.md`），默认分支 `main`，描述与 topics（`input-method`、`pinyin`、`ime`、`rust`、`chinese`）已设置。
- **历史保留**：用 `git filter-branch --subdirectory-filter engine` 从宿主仓库提取 `engine/` 历史（5 个提交：`d6d7389` P2 → `1265f06` 旧引擎名称清理 → `7199f66` P3-A/B/C/D → `434445c` P3 真机修复 → `95fcf20` P4），路径重写为独立仓库根；其上追加布局提交 `9458d97`（引入 `docs/`、改写路径、`README.md`/`QUICKSTART.md`/`examples/`/`LICENSE-*`/`NOTICE.md`，288 文件变更），仓库共 335 个受控文件，无 `target`/数据产物入库。
- **本地工作目录**：`C:\Users\lenovo\WorkBuddy\spaces\2026_12_15_09-53-07\zime-engine`（`main` 跟踪 `origin/main`）。
- **新克隆验证**：从 GitHub 重新克隆到 `E:\test\scratch\zime-engine-clone`，按 `QUICKSTART.md` 离线 `cargo build --release --offline -p engine-compiler`（19.5 s）→ `build --source examples/minidict --out target/minidata`（47 条目 / 44 键 / 1956 B）→ `minimal -- --data target/minidata nihao` 输出 `上屏：你好`、`学习 你好 音节=[221, 119] 累计次数=1`。
- **同步方式**：文档改动先在宿主仓库 `docs/engine/` 提交，再把变更文件复制到独立仓库 `docs/`（或 `prepare_split.py` 重新生成）；`engine/` 代码继续在宿主 `engine/` 开发，单向同步到独立仓库并提交推送。
