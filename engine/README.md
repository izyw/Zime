# Zime 拼音引擎

纯 Rust 实现的拼音输入法引擎内核：**只做拼音**（全拼 + 自然码 / 微软 / 小鹤双拼），面向低延迟、低内存与整句输入质量，由 [Zime 输入法](../README.md) 作为默认（且唯一）输入引擎使用。

> 当前版本：**0.1.7**（引擎独立版本号，与 Zime 宿主版本号无关；规则见 [api-v0.md §10](../docs/engine/api-v0.md)）。

- 内核无 `unsafe`（唯一例外是 `data::map_readonly` 的 `mmap` 建立，就地 `allow`；`#![deny(unsafe_code)]`）
- `engine-core` 运行时只依赖 `memmap2`；不访问网络、不创建线程、不在 `step()` 内做文件 IO
- 词典编译为内存映射的二进制产物，单步候选生成 P50 远低于 0.1 ms（见下文性能）
- 四套方案共享一份词库；选项（页大小 / 模糊音 / 简繁 / Emoji / 简拼 / 纠错 / 学习 / 符号）可热更新
- 功能覆盖：整句一次上屏、生僻字逐字可达、不完整拼音前缀补全、英文与中英混输、简拼、自动纠错、标点与成对符号、日期/时间触发词、精确符号码、Emoji、`v` 符号面板、简繁转换、用户层（学习 / 置顶 / 删除墓碑 / 自定义短语 / TSV 导入导出）、旧用户数据迁移

## 快速开始

见 [QUICKSTART.md](QUICKSTART.md)：无需外部词库，用仓库自带最小示例词库即可在几分钟内完成「编译数据 → 交互试打 → 嵌入示例」。

```sh
# 在 engine/ 目录下（或独立仓库根目录）
cargo run --release -p engine-compiler -- build --source examples/minidict --out target/minidata
cargo run --release -p engine-core --example minimal -- --data target/minidata nihao
cargo run --release -p engine-cli -- --data target/minidata
```

## 目录结构

| 路径 | 内容 |
|---|---|
| `crates/engine-core` | 唯一对外 API：`Workspace` / `Session` / `Event` / `StepOutput` / `Effect`，拼音切分、词图 DP、排序、用户层、简繁、标点、符号、英文、纠错、简拼等全部运行时模块 |
| `crates/engine-compiler` | 词典编译器与迁移工具：`build`（词库源 → 二进制产物）、`inspect`、`verify`、`migrate`（旧用户数据 → 用户层 TSV v1） |
| `crates/engine-cli` | 参考宿主命令行：交互打字（`t/b/d/s/p/c/raw/opt` 指令）与 `batch` 批量回放 |
| `crates/engine-testkit` | 测试与基准工具：`engine-oracle` / `engine-bench` / `engine-fuzz` / `engine-replay` 与 `.zscript` 会话脚本执行器 |
| `assets/` | 随仓资产：OpenCC 简繁词表（Apache-2.0）、精确符号码表、中文词频表（`lm/zh_wordfreq.tsv`，jieba 派生，MIT） |
| `examples/minidict/` | 最小示例词库源（仅供 Quickstart 演示，不是完整词典） |
| `crates/engine-core/examples/minimal.rs` | 最小嵌入示例（Rust 宿主如何喂键、取候选、处理提交与学习） |
| `scripts/` | 验收编排 `accept.py`、双拼表生成 `gen_double_pinyin.py`、拆仓准备 `prepare_split.py` |
| 文档 | 宿主仓库 `docs/engine/`：设计、API、验收、基准、报告；独立仓库中位于 `docs/`（见「拆仓准备」） |

## 设计文档（设计、API、验收、报告）

| 文档 | 内容 |
|---|---|
| [docs/engine/README.md](../docs/engine/README.md) | 文档索引与阶段记录 |
| [docs/engine/design.md](../docs/engine/design.md) | 定位、边界、流水线、拼音/双拼、数据、用户模型、性能策略、开放策略 |
| [docs/engine/api-v0.md](../docs/engine/api-v0.md) | 内核对宿主的 Rust API v0（类型、会话、事件、选项、保证与不变量） |
| [docs/engine/acceptance.md](../docs/engine/acceptance.md) | 合格条件、性能预算、对拍口径、验收脚本规格 |
| [docs/engine/bench-cases.md](../docs/engine/bench-cases.md) | 基准与对拍用例清单、语料格式、指标定义 |
| [docs/engine/p1-report.md](../docs/engine/p1-report.md) / [p2-report.md](../docs/engine/p2-report.md) / [p3-report.md](../docs/engine/p3-report.md) / [p4-report.md](../docs/engine/p4-report.md) | 各阶段完成报告与实测数据 |
| [docs/engine/c-abi-eval.md](../docs/engine/c-abi-eval.md) | C ABI 再评估（v1 不提供；触发条件与最小草案） |
| [NOTICE.md](NOTICE.md) | 代码 GPL-3.0、资产与派生数据许可说明 |

> 独立成仓后，文档路径由 `../docs/engine/` 变为 `docs/`（`prepare_split.py` 自动改写）。

## 构建与测试

```sh
cargo build --release --workspace
cargo test  --release --workspace
```

- 契约集成测试需要编译产物目录：设置 `ZIME_ENGINE_DATA=<data-dir>` 后 `tests/contract.rs` 才会真正运行（未设置时跳过并提示）。
- 验收编排（可选）：`python scripts/accept.py --stage p2 --data <data-dir>`（宿主仓库内 `--stage p3` 额外跑 Zime 宿主侧回归）。
- 详细步骤见 [QUICKSTART.md](QUICKSTART.md)。

## 性能与质量（实测摘要）

| 指标 | 实测 |
|---|---|
| 单步延迟（`engine-bench`） | 短词 P50 约 0.02 ms、长输入 Text P99 约 0.36 ms、退格 P99 约 0.40 ms |
| 内存（PSS） | 约 22.7 MB（用户 1 万词约 25.3 MB） |
| 协议级（宿主集成后 `zime-bench`） | `CAND nihao` P50 0.181 ms、P99 0.410 ms；长串 0.181 / 0.420 ms |
| 候选池宽度（协议全池） | 单音节 a 327 / de 326 / e 360 / o 322 / ai 60；中文候选全部排在英文前缀补全之前 |
| 候选质量（`engine-replay`，全量 1544 条查询） | 整体 top1 91.98%（1399/1521 有期望项），top7 100%；C1 94.34%、C2 100%、C5 96/96、C7 98.81%、C8 100%、C16 100% |
| 会话脚本 | 220/220 通过、`EXPECT_COMMIT` 449/449 |
| fuzz | 100,000 步零 panic / 零不变量破坏 |

> 完整报告与原始数据见 `docs/engine/p*-report.md`、`docs/engine/baseline/`。

## 拆仓准备

`engine/` 已是独立 Cargo workspace（不依赖宿主其它 crate），可直接拆为独立仓库：

```sh
python engine/scripts/prepare_split.py --out <目标目录> --verify
```

脚本会复制 `engine/` 为独立仓库根、把 `docs/engine/` 放到其 `docs/`、改写文档/注释中的相对路径（`../docs/engine/` 与 `docs/engine/` → `docs/`）、生成 `.gitignore`，并可在独立树中离线执行 `cargo test` 与嵌入示例做自包含验证（`--verify`；带 `--data <完整数据目录>` 时契约测试一并运行，否则用 `examples/minidict` 现场编译最小数据）。独立仓库根自带 `README.md`、`QUICKSTART.md`、`LICENSE`、`NOTICE.md` 与 `Cargo.toml`，无需宿主仓库即可构建、测试与运行示例。

## 许可

- 引擎代码（`crates/`、`scripts/`）：**GPL-3.0-only**（GNU GPL v3.0 仅第 3 版），见 [LICENSE](LICENSE)。
- 随仓资产：OpenCC 简繁词表为 Apache-2.0；精确符号码表随本仓库以 GPL-3.0-only 授权；中文词频表 `assets/lm/zh_wordfreq.tsv` 派生自 jieba（MIT，上游许可全文见 `assets/lm/LICENSE-jieba.txt`）；详见 [NOTICE.md](NOTICE.md)。
- `engine-compiler build` 生成的编译产物为派生数据，不随仓库分发；其许可随使用者自备的词库源（见 [NOTICE.md](NOTICE.md) §3）。
- Zime 输入法应用（宿主）同为 GPL-3.0。
