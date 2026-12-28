# P1 阶段报告：编译器 + 全拼内核 + 候选流水线 + 验收工具链

> 状态：P1 验收通过（2026-12-28）　门禁：G1 通过、G2 仅报告（通过，P2 起强制）、G3 通过、G4 待用户真机确认
> 配套：[design.md](design.md)、[api-v0.md](api-v0.md)、[acceptance.md](acceptance.md)、[bench-cases.md](bench-cases.md)

## 1. 阶段目标与完成情况

| 目标 | 结果 |
|---|---|
| `engine-compiler`：rime 词库 YAML → 版本化二进制（`.lex` + `manifest.bin`），构建期 mmap 产物 | 完成（格式 v1，1,886,090 条目 / 1,749,469 键 / 1,870,619 词文本，词典 99.94 MB；两次构建逐字节一致） |
| `engine-core`：纯逻辑内核（Workspace / Session 状态机 / 候选流水线 / 排序 / 用户覆盖层） | 完成（`#![deny(unsafe_code)]`，仅 `data.rs` 的 mmap 建立一处就地 `allow`；feature `profile` 埋点） |
| `engine-cli`：参考 CLI（`batch` 批量用例、交互调试） | 完成（`batch` 输出 `texts/candidates/select0/error` JSONL） |
| `engine-testkit`：对拍/基准/模糊测试/会话脚本执行器 | 完成（`engine-oracle`、`engine-bench`、`engine-fuzz`、`engine-replay` + `src/script.rs`、`src/fuzz.rs`） |
| `engine-bench --gate` 对照冻结预算 | 通过：11/11 项在预算内 |
| 质量对拍（`query.tsv` 203 条 + 会话脚本） | 通过：C1 top1 93.72%（+1.57pp）、C2 100.00%（+8.33pp）、整体 94.09%（+1.97pp）；脚本 25/25、EXPECT_COMMIT 20/20 |
| fuzz ≥ 10 万步 | 通过：100,000 步，0 panic、0 不变量破坏、0 非预期 error |
| 验收脚本 `engine/scripts/accept.py` | 完成，`--stage p1` 退出码 0（端到端 15 s） |
| 会话脚本与 fixture | 25 条脚本（s01–s25）+ `fixtures/user_basic.tsv`，生成器 `cases/gen/gen_session_scripts.py` |

## 2. P1 验收结果（`python engine/scripts/accept.py --stage p1`）

产物目录示例：`E:\test\engine\accept-20261228-124412\`（不提交）；摘要见 `summary.md`、机器可读 `summary.json`。

| 步骤 | 门禁 | 结果 | 摘要 |
|---|---|---|---|
| `build` | G1 | 通过 | engine-compiler / engine-cli / engine-fuzz / engine-replay / engine-bench（release） |
| `data` | G1 | 通过 | `engine-compiler inspect`：pinyin.full 1,886,090 条目（`E:\test\engine\data`） |
| `tests.engine` | G1 | 通过 | 23 通过 / 0 失败（engine-core 12 单测 + 9 契约集成测试 + engine-compiler 2 集成测试：`tests/compile.rs`） |
| `tests.zime` | G1 | 通过 | 141 通过 / 0 失败（`cargo test --release --workspace`，宿主无回归） |
| `privacy` | G1 | 通过 | engine-core 仅 `data.rs` 使用 `std::fs`/`File`（Workspace::open 入口）；无网络/进程/Win32；依赖仅 `memmap2` |
| `fuzz` | G1 | 通过 | 100,000 步 / 100,000 事件；提交 5,464 步 / 42,279 字；panic 0、不变量 0、error 0（seed=1） |
| `replay` | G1+G2 | 通过 | 会话脚本 25/25（EXPECT_COMMIT 20/20）；整体 top1 94.09%（191/203） |
| `bench` | G3 | 通过 | 11/11 项预算内；PSS 21.86 MB（预算 25）；用户 1 万词 PSS 24.65 MB（预算 35） |
| `zime.*` | G1 | 跳过 | P1/P2 宿主未接入新引擎；`--with-zime` 或 `--stage p3` 时执行 |
| `p3.no_librime` | G4 | 跳过 | 仅 `--stage p3` 检查 |
| `real.checklist` | G4 | 待确认 | `checklist.md`（10 项，用户执行；脚本不代签） |

### 2.1 质量对拍（`engine-replay --old snapshot baseline/quality-v1.6.7.json`）

| 类别 | 用例 | 新 top1 | 基线 top1 | Δpp | 新 top7 | 基线 top7 |
|---|---:|---:|---:|---:|---:|---:|
| C1 基础词与短语 | 191 | 179 / 93.72% | 176 / 92.15% | +1.57 | 191 / 100% | 191 / 100% |
| C2 整句/长句 | 12 | 12 / 100.00% | 11 / 91.67% | +8.33 | 12 / 100% | 11 / 91.67% |
| 整体 | 203 | 191 / 94.09% | 187 / 92.12% | +1.97 | 203 / 100% | 202 / 99.51% |

- `quality.require_violation`：新版 0 条，旧基线 1 条（`q-c2-0004`）；按“不高于基线”判定通过——门槛口径见 §4。`q-c2-0010` 已修（§5 第 1 条）。
- 所有类别门槛（top1 ≥ 基线 −1.0pp、top7 ≥ 基线 −0.5pp、整体 ≥ 基线）通过；顺序一致率只报告不设门槛。
- 会话脚本 25 条覆盖：部分提交（s01/s02）、退格（s03/s04）、光标移动与音节边界（s04/s05/s24）、翻页与边界（s06/s07）、取消（s08）、原样提交（s09）、回车（s10）、page=3/5/7/9 翻页选中后部分提交（s11–s14）、选项热更新（s15/s25）、单字母（s16）、空态 Noop（s17）、非法字符 Beep（s18）、长键 64（s19）、超长截断 128 + Beep（s20）、fixture 用户词（s21）、学习即时生效（s22）、learn=0（s23）。
- `--old pipe`（现网命名管道）尚未实现，当前报错退出 20；离线验收用 `--old snapshot`（见 §5）。

### 2.2 性能（release，warmup 500 / iters 5000，实测见 `bench/bench.json`）

| 预算项 | 实测 | 预算 | 判定 |
|---|---:|---:|---|
| `kernel_step.p50_ms`（B1 短词） | 0.0047 ms | ≤ 0.1 | 预算内 |
| `kernel_step.p99_ms`（B1 短词） | 0.0185 ms | ≤ 0.5 | 预算内 |
| `kernel_step.long_input_p99_ms`（B2 长串 Text） | 0.2962 ms | ≤ 1.0 | 预算内 |
| `edit_page_select.backspace_long_p99_ms` | 0.2955 ms | ≤ 0.5 | 预算内 |
| `edit_page_select.page_select_long_p99_ms`（翻页/选中） | 0.0207 ms | ≤ 0.5 | 预算内 |
| `option_hot_update.p99_ms`（每页数/模糊/简繁/Emoji） | 0.0804 ms | ≤ 1.0 | 预算内 |
| `session_new.p99_ms` | 0.0001 ms | ≤ 1.0 | 预算内 |
| `session_first_step.p99_ms` | 0.0022 ms | ≤ 1.0 | 预算内 |
| `cold_start.open_first_candidate_p99_ms` | 0.0544 ms | ≤ 10.0 | 预算内 |
| `memory.pss_max_mb` | 21.86 MB | ≤ 25 | 预算内 |
| `memory.user_entries_10k_pss_max_mb` | 24.65 MB | ≤ 35 | 预算内 |

- 基准后进程：PSS 21.86 MB / 工作集 25.03 MB / 私有工作集 1.50 MB / 提交 112.6 MB；用户 1 万词：PSS 24.65 MB / 私有工作集 4.27 MB。较旧版 V1.6.7 活跃 PSS 435.3 MB 下降约 20×。
- 两次连续验收（`124007` / `124412`）均在预算内：长输入 0.2959 / 0.2962 ms、退格 0.3057 / 0.2955 ms，波动属同量级；上表取最近一次 `124412`。
- **测量环境**：以上数字在电源方案非“节能”（CPU 可睿频）时采集。节能方案会把 i5-13400 固定在 2.5GHz，整套数字约慢 2.3×（同一二进制、同一数据的 `backspace_long_p99` 0.71–0.73 ms，超 0.6 ms 门限）；跑 `accept.py` 的 `bench` 步骤前需确认电源方案。引擎本身不读电源状态，改动不涉及节能行为。
- `idle.cpu_pct_max` 由宿主/真机采样（引擎无线程/定时器/轮询，`engine-bench` 不测量该项）。
- 微基准读法：`kernel_step`/`long_input` 来自 B1/B2 场景（`Session::step` 全程含分配与当前页格式化，不含宿主渲染与 IPC）；本次实测值与上一轮记录相比处于同一量级（0.28–0.31 ms 区间波动），无退化。

### 2.3 本轮完成的工程改动

1. **`pinyin::segment` 重写为后缀 k-best DP**：节点头 arena（`SegNode{parent,id,byte_end,len}`）+ 后缀切分表 + 每后缀 top-k，按长度/音节序列稳定排序并截断 `max_paths`。修复了重建 `SyllablePath` 时多余 `.reverse()` 导致音节逆序的 bug；新增 `segment_matches_bruteforce` 属性测试（400 个随机串 × 5 个 `max_paths`，与暴力枚举逐项一致）。长输入单步 P99 从 0.796 / 0.762 ms（Text/退格）降到约 0.28–0.31 ms。
2. **候选流水线收口**：`pipeline::translate_path` 按码取词典边（束内每码前 2 条）、`need_direct` 直出、束宽 8、`MAX_STREAM=256`、`MAX_WORD_SYLLABLES=12`、`PARTIAL_BEAM_EMIT=2`、`FULL_BEAM_EMIT=4`；清理 dead code 与未使用可变绑定，release 构建无告警。
3. **会话脚本执行器 `engine-testkit/src/script.rs`**：解析 `.zscript` 头部（`id/schema/options/user`）与 17 类指令（`T/B/DEL/S/P/M/ENTER/RAW/ESC/OPT/CTX/ASSERT_PAGE/ASSERT_SELECTED/ASSERT_IDLE/ASSERT_COMPOSING/ASSERT_PREEDIT/ASSERT_CURSOR/ASSERT_EFFECTS/EXPECT_COMMIT`）；支持 `fixture:` 用户层（`音节 id 文本 [计数]` TSV）；失败时报告行号、原始行、最近一次 `StepOutput` 摘要。
4. **确定性 fuzz（`src/fuzz.rs` + `engine-fuzz.rs`）**：SplitMix64 伪随机生成 Text/Backspace/DeleteForward/Select/Page/MoveCursor/Commit/Cancel/CommitRaw/选项热更新；`catch_unwind` 捕获 panic；逐步校验 api-v0 §8 不变量（页大小、选中范围、span 约束、页内全序与去重、idle/composing 一致性、`Effect::Persist` 条目合法性且只含本步已提交文本）；输出 `zime-engine-fuzz-v1` JSON。
5. **对拍工具 `engine-replay.rs`**：`--old snapshot <json>`（旧基线）/`--old pipe`（占位，退出 20）；`--new "engine-cli --data <dir>"`；`--modes query,session`；输出 `quality.json` / `quality.md` / `diff-cases.tsv`；退出码 0/10/20/30。质量门禁：`quality.require_violation`、`quality.<cat>.pp`、`quality.overall.top1`，加 `session.scripts`；`require_violation` 口径见 §4。
6. **性能工具 `engine-bench.rs`**：B1–B7 场景 + `--gate` + `--profile` + `--repeats` + `--allow-short`；内存以 `QueryWorkingSetEx` 逐页统计 PSS，并测用户词 1 万条时的 PSS 与步进延迟。
7. **契约集成测试 `engine-core/tests/contract.rs`**（9 项，需 `ZIME_ENGINE_DATA`）：Workspace 元数据；分页/排序不变量；越界 Select 为 Noop；部分提交与清空；Cancel/CommitRaw/Beep；光标编辑；选项热更新保持组字；学习隐私（LearnBatch 不含未提交原文）与共享 UserOverlay 即时生效；独立两次重放 + 双线程并发逐位一致。
8. **验收脚本 `engine/scripts/accept.py`**：按 acceptance §8 编排（构建 → 数据 → 单测 → 隐私检查 → fuzz → 对拍 → 性能 → 可选 Zime 回归 → p3 残留检查 → 真机清单），产出 `summary.json` / `summary.md` / `logs/` / `checklist.md`；退出码 0/1。
9. **用例与生成脚本**：`docs/engine/cases/gen/gen_session_scripts.py` 生成 25 条 `.zscript` 与 `fixtures/user_basic.tsv`；`import_dict_cases.py` 负责 `query.tsv` 种子（203 条）。
10. **编译期短语权重校准（修 `q-c2-0010`）**：`ext`/`tencent` 词库的 weight 是统一占位值（90–100，无词频区分），直接取对数让整词短语远低于“高频二字词+单字”拆分。`engine-compiler` 对 `PHRASE_LIBS = ["ext","tencent"]` 统一用 `PHRASE_PRIOR_WEIGHT = 100_000` 计算条目分；重建后 `去公园玩` 整词路径胜出，C2 12/12（+1 用例），C1 不变（179/191），重编两次哈希一致（`d332ddee…`）。曾同时尝试放宽 DP 每码边数（多字 2 条 + 单字 4 条）无额外质量收益且使长输入 P99 升到 0.81 ms，已回退。
11. **告警清理**：`engine-compiler` 的 `unused_mut`（`push` 闭包）已修，release 构建无告警。
12. **`engine-compiler/tests/compile.rs`**：2 项端到端测试——最小词库 fixture（8105/base/ext/tencent）`build` 两次产物逐字节一致 + `inspect`/`verify --source` 可复现校验；`qugongyuanwan` 首候选“去公园玩”、`zhenhaobang` 首候选“真好棒”（验证 `ext`/`tencent` 短语权重校准对排序生效）。

## 3. 验收脚本的门禁适用性（与 acceptance.md §1/§8 对齐）

| 阶段 | G1 功能正确 | G2 质量不退化 | G3 性能达标 | G4 真机可用 |
|---|---|---|---|---|
| p1 | 必须（tests/fuzz/replay 脚本/zime 回归） | **仅报告**：`replay` 因 `quality.*` 不过记为 warn，不影响退出码；会话脚本失败仍属 G1 | 必须 | 待用户确认 |
| p2 | 必须 | 必须 | 必须 | 待用户确认 |
| p3 | 必须（含 Zime 侧回归，服务必须在线） | 必须 | 必须 | 额外检查无 librime 残留；真机清单仍由用户确认 |

- `--with-zime` 会实际调用 `zime-bench --trials 100`、`zime-sim --bench`、`tools/regress.py --no-ui`、`tools/rare_words_test.py`（需服务在线并占用桌面/可能重启服务；P1/P2 默认跳过，避免干扰现版日常使用）。`--stage p3` 自动强制这组。
- 数据产物缺失时 `accept.py` 自动 `engine-compiler build --source <rime/shared> --out <data>`；存在则 `inspect` 快检。`--source` 默认 `C:\Program Files\Zime\rime\shared`（可用 `ZIME_RIME_SHARED` 覆盖）。
- 数据目录默认 `ZIME_ENGINE_DATA` 或 `E:\test\engine\data`；构建目录默认 `E:\test\cargo-target\engine`（存在时），否则用 `engine/target`。

## 4. 口径与决定记录

- **`require_violation` 门禁（P1 调整）**：旧基线本身有 1 条 `require=top1` 未满足（`q-c2-0004`）。P1 口径定为“新版违规数 ≤ 旧基线违规数”，并在 `detail` 列出双方违规 id。修 `q-c2-0010` 后新版违规 0 条；P2 起收紧为“新版 0 条”。`q-c2-0010` 不豁免、不隐藏，保留在统计中。
- **`api-v0 §11` 五问定稿**（已写入 api-v0.md §11，均有测试/脚本覆盖）：MoveCursor 保留并实现（ByChar/BySyllable）；`preedit.segments[].display` 默认回显规范拼音（全拼即键串；双拼引入时回显全拼，原始键串选项随 P2 双拼加入）；日期上下文走独立 `Session::set_context(ExternalContext)`；用户覆盖层选词后立即影响当前候选流；`Select`/`Page` 越界为 Noop（非法 `PageSize` 经 `set_option` 返回 `error` 且不改选项）。
- **学习隐私**：`Effect::Persist` 的 `LearnBatch` 只含已选词文本、规范音节 id 与计数/权重，不含未提交 `raw`（测试断言 `Debug` 输出不含原始输入）。
- **`engine-core` 的文件 IO 口径**：`Workspace::open`（`data.rs`）是唯一文件入口（读 `manifest.bin`、mmap `.lex`）；会话/step/排序/拼音层无 IO、无线程、无全局锁、无 Win32。`accept.py` 的 `privacy` 步骤静态校验这一点，依赖白名单仅 `memmap2`。

## 5. 已知缺口与转 P2 的项

1. **`q-c2-0010`（`womenyiqiqugongyuanwan`，期望“我们一起去公园玩”）— 已修（P1 收尾，2026-12-28）**：根因不是 DP 边数，而是 `ext`/`tencent` 词库权重统一为占位值 100，整词“去公园玩”节点分被对数压远低于“公园+完/万/晚”拆分路径；编译期校准为 `PHRASE_PRIOR_WEIGHT = 100_000` 后首候选即“我们一起去公园玩”（19572 vs 18233）。放宽 DP 边数（多字 2 + 单字 4）无额外收益且性能超预算，已回退。
2. **`--old pipe` 对拍现网**：`engine-replay --old pipe` 目前直接退出 20。P2 需要与现网 Zime 服务联调时实装（抽 `engine-oracle` 的命名管道客户端：`HELLO 5/SET/CONF/CAND <hex>/FLIP/COMMIT/HIDE`，开始快照并结束还原方案与引擎相关配置，学习类脚本在隔离数据目录执行）。离线验收在 P1–P2 全程可用 `--old snapshot`。
3. **语料规模**：当前 203 查询（C1 191 + C2 12）+ 25 脚本。目标首批 ≥1000 查询 + ≥60 会话脚本（bench-cases.md §2 表格合计 ≥100；P1 批次：C1 ≥250、C2 ≥120、C3 ≥60、C15 ≥30、C14 ≥40 脚本；C4–C13/C16 按表在 P2 补齐）。C1/C2 扩充与 C3/C15 人工用例、`cases/gen/` 的生成/抽检脚本为下一步工作。（**2026-12-28 更新：P2 首批已加 C5 模糊音 96 条（`gen_fuzzy_cases.py`），`query.tsv` 现 299 条，见 [p2-report.md](p2-report.md)。**）
4. **P2 功能**：双拼三方案（自然码/微软/小鹤）、模糊 8 组、简拼、自动纠错、英文/中英混输、简繁、Emoji/精确符号码、`v` 面板、自定义短语、日期/标点 `punct()`、生僻字、迁移工具（`engine-compiler migrate`）；当前 `SessionOptions` 已接收相关选项并做热更新重算触发，但内核语义以 P2 实现为准。（**2026-12-28 更新：模糊 8 组已完成并验收，见 [p2-report.md](p2-report.md)；其余仍待做。**）
5. **`engine-cli batch`**：`select0` 字段当前为占位空值；`options` 仅部分影响流水线；`--max-page/--page` 与脚本模式待补。
6. **`engine-compiler`**：清理未使用告警；`others` 等无注音行策略与 `inspect/verify` 回归测试待补；`tests/` 目录待填。
7. **Zime 侧回归**：本轮未运行（宿主仍是 librime 版）；脚本已就绪，P3 切换前用 `--stage p3` 或 `--with-zime` 运行。
8. **真机（G4）**：`accept.py` 每次在输出目录生成 `checklist.md`（acceptance §7 的 10 项），待用户逐项确认。

## 6. 下一步（P2 起点）

1. 语料扩充：从 `tools/regress.py` 筛引擎相关项映射 C1/C10/C14/C16；`rare_words_test.py` 120 词 378 字导入 C8；补 C3 歧义表、C4 简拼、C6 纠错、C9 英文、C15 鲁棒性人工用例；`cases/gen/` 增加长句/模糊/简繁生成与独立 Python 双拼编码器（键位表核对记录）。
2. `engine-replay --old pipe` 实装（抽共用 `pipe.rs`），在隔离用户数据目录下跑学习类脚本。
3. 排序与功能：排序模型调优（长词/权重先验、束多样性）并复测 G2/G3；模糊/简拼/纠错/整句；`engine-cli batch` 补全。
4. `engine-compiler` 清理与测试；迁移工具设计冻结（§5 验收表）。
5. P2 末按 `accept.py --stage p2` 跑全量（G2 转强制），通过后再进入 P3 影子运行。
