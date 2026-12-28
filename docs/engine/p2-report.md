# P2 进展报告（已完成）

> 状态（2026-12-28 收尾）：**P2 全部完成并连续两轮验收全绿**（`accept-20261228-200032`、`accept-20261228-200102`：G1/G2/G3 通过，G4 待用户真机确认）。能力：模糊音 8 组、双拼三方案、标点、日期 C12 18、符号/Emoji/v 面板 C10 136、英文/中英混输 C9 100、简繁 C11 43、简拼 C4 57、纠错 C6 76、生僻字/同音单字 C8 136 查询 + 120 逐字选脚本、用户层/置顶/删除/自定义短语/TSV C13（22 脚本）、旧数据迁移 `engine-compiler migrate`、现网实时对拍 `engine-replay --old pipe`。语料扩充完成：`query.tsv` **1544 条**（C1 265 / C2 131 / C3 101 / C4 57 / C5 96 / C6 76 / C7 252 / C8 136 / C9 100 / C10 136 / C11 43 / C12 18 / C15 33 / C16 100）、会话脚本 **220 条**（旧 25 + C13 22 + C8 120 + C14 53）。排序分层调优：`EXACT_WORD_BONUS=3.5` 仅 2–3 音节、`EXACT_LONG_WORD_BONUS=6.5` 仅 ≥4 音节；fuzz 口径修正与英文前缀同文本去重修复（契约 20 项、引擎测试 97 项）。replay 最终：`require` 违规 0、C1 top1 93.58%、C5 96/96、会话 220/220（EXPECT_COMMIT 449/449）、整体同批（基线覆盖 203 例）94.09%（Δ+1.97pp）、全量诊断 91.85%（1397/1544）；bench `--repeats 3` 通过（12/13 项原始预算内，`memory.pss_max_mb` 28.13–28.28 MB 在 1.2× 容差内，1 万词 30.68–30.88 MB）。滚动记录见 §7，收尾数据见 §8。
> 配套：[acceptance.md](acceptance.md)（门槛）、[bench-cases.md](bench-cases.md)（用例格式与类别）、[api-v0.md](api-v0.md)（选项与不变量）。

## 1. 首批范围与完成情况

| 项 | 状态 | 入口/产物 |
|---|---|---|
| 模糊音 8 组（zh-z / ch-c / sh-s / n-l / f-h / an-ang / en-eng / in-ing，逐项开关） | 完成 | `engine-core/src/pinyin/fuzzy.rs`、`pipeline.rs`、`rank.rs`、`session.rs` |
| `engine-compiler` 集成测试：模糊开/关正负例、组不越权、学词记规范码 | 完成 | `engine-compiler/tests/compile.rs` 第 3 项 `fuzzy_option_expands_equivalent_syllables` |
| `engine-replay` 支持 `!词` 负向期望；`require_violation` 收紧为 P2 口径“新版 0 条” | 完成 | `engine-testkit/src/bin/engine-replay.rs` |
| C5 模糊音语料入库（96 条：8 组 × 8 正例 + 4 负例） | 完成 | `cases/gen/gen_fuzzy_cases.py` → `cases/query.tsv`（现 299 条 = C1 191 + C2 12 + C5 96） |
| `accept.py --stage p2` 全绿（G1/G2/G3 全部 required，G2 转强制） | 完成 | `E:\test\engine\accept-20261228-125926\summary.md` |

## 2. P2 首批验收结果（`python engine/scripts/accept.py --stage p2`）

- 结论：**通过（退出码 0）**；G1 通过（7 步，跳过 4 项 P3/真机项）、G2 通过、G3 通过、G4 待用户确认。
- 测试：`engine` workspace **28 项**（engine-core 单测 16 + 契约 9 + compiler 集成 3）；Zime workspace **141 项**；全过。
- fuzz：100,000 步 / 100,000 事件，提交 5,464 步 / 42,279 字，panic 0 / 不变量 0 / error 0（seed=1）。
- 隐私/依赖静态检查：通过（engine-core 仅 `data.rs` 使用 fs，无网络/进程/Win32，依赖仅 `memmap2`）。

### 2.1 质量对拍（`--old snapshot baseline/quality-v1.6.7.json`，299 条）

| 类别 | n | top1 新 | top1 基线 | Δ | top7 新 |
|---|---:|---:|---:|---:|---:|
| C1 | 191 | 93.72%（179/191） | 92.15% | +1.57pp | 100.00%（191/191） |
| C2 | 12 | 100.00%（12/12） | 91.67% | +8.33pp | 100.00%（12/12） |
| C5 | 96 | 100.00%（96/96） | -（基线无 C5） | 不评估 | 100.00%（96/96） |
| 整体 | 299 | **95.99%（287/299）** | 92.12%（187/203） | +3.87pp | 100.00%（299/299） |

- `quality.require_violation`：通过——**新版 0 条**（门槛 0 条）；旧版基线 1 条 `q-c2-0004` 仅在 detail 参考。
- `quality.C1.pp` / `quality.C2.pp` / `quality.overall.top1`：通过；`quality.C5.vs_baseline`：未评估（基线无 C5 类别，后续随基线版本重录再评）。
- 会话脚本：25/25 通过，EXPECT_COMMIT 20/20。
- 与 P1 收尾对比：C1 179/191、C2 12/12 保持不变，新增 C5 96/96（64 正例 top1 命中 + 32 负例未踩禁止词；负例同时计入 top7）。

### 2.2 性能（release，warmup 500 / iters 5000，高性能电源方案）

`engine-bench --gate` **11/11 项在冻结预算内**（无 1.2× 容差项）：

| 指标 | 实测 | 预算 |
|---|---:|---:|
| 短词步进 P50 / P99 | 0.0047 / 0.0198 ms | 0.1 / 0.5 ms |
| 长输入 Text P99 | 0.3069 ms | 1.0 ms |
| 长输入退格 P99 | 0.3097 ms | 0.5 ms |
| 翻页 / 选中 P99 | 0.0008 / 0.0351 ms | 0.5 ms |
| 选项热更新 P99（四类最大） | 0.1953 ms（模糊音开关） | 1.0 ms |
| Session::new P99 | 0.018 ms | 1.0 ms |
| 冷会话首次 step P99 | 0.0037 ms | 1.0 ms |
| open→首候选 P99 | 0.1749 ms | 10 ms |
| PSS（基准后） | 22.41 MB | 25 MB |
| PSS（用户词 1 万条） | 25.18 MB | 35 MB |

注：`option_hot_update` 由 P1 的 0.0804 ms 升至 0.1953 ms，原因是 `OptionChange::Fuzzy` 会重建 `FuzzyTable`（并查集遍历 414 音节），仍在 1.0 ms 预算内；默认关闭模糊时热路径走精确路径，其他场景与 P1 持平。**bench 须在非“节能”电源方案下测**（见 p1-report §2.2）。

## 3. 实现说明

- **语义**：与宿主 `crates/zime-server/src/correct.rs::FuzzyFold` 对齐——按 8 组启用位做无向折叠，折叠结果相同即等价（等价类取全部启用组的闭包）。例：只开 `zh-z` 时 `zhan` 的等价类含 `zhang`（因 `zhang→zang→zan→zhan` 的链式折叠会合并整类）。`FuzzyTable` 用并查集一次性构建每个音节 id 的等价类区间，`class(id)` 返回升序 id 列表（含自身）。`FuzzyMask::NONE` 时 `enabled()==false`，流水线完全走 P1 原精确路径（零额外开销）。
- **派生方式**：每条词边（span）最多替换 **1 个音节** 为同组等价音节（`cost=1`）生成变体码，查 `lookup_exact`；精确命中与模糊命中合并排序，模糊每个替换音节罚 `FUZZY_SYLLABLE_PENALTY = 2 × SCALE`（2.0 分，小于高频/低频词权重差，故精确候选优先）；模糊命中不加 `EXACT_WORD_BONUS`（仅精确且整词命中时加）；每码取前 `want` 条。
- **用户层与学习**：模糊码命中的用户词同样合并并罚分；选词学习时按**词典侧规范码**（`ScoredCandidate.canonical`）写入 `LearnBatch`（例：输入 `zong` 开启 `zh-z` 选“中”，学习记录音节为 `zhong`），保证全拼/未来双拼及模糊开关间共享用户词。
- **热更新**：`Session` 持 `FuzzyTable`，`new` 与 `set_option(OptionChange::Fuzzy)` 时重建；`set_option` 保持组字状态刷新候选流。
- **测试**：`fuzzy.rs` 单测 4 项（`NONE` 恒等、单组典型对、多组闭包、13 种掩码 × 414 音节与宿主折叠参照实现逐音节比对完备性）；`compile.rs` 端到端验证 `zongguo`+`zh-z`→“中国”、关模糊不含“中国”、只开 `zh-z` 时 `sanghai` 不含“上海”、开 `sh-s` 时 `sanghai`→“上海”、选词 `LearnEntry.syllables == [zhong, guo]`。

## 4. C5 语料生成

- 脚本：`docs/engine/cases/gen/gen_fuzzy_cases.py`（可复现，带 `--check <engine-cli> --data <dir>` 实跑筛选）。
- 方法：从 `query.tsv` 现有 C1 用例（纯小写字母、字数 = 音节数、唯一最小音节切分、单一正向期望）出发，按 8 组规则逐音节替换生成候选；同输入冲突期望剔除；再以 `engine-cli batch --max-page 1` 实跑：正例须 `fuzzy=<组>` 时原词 top1，负例须 `default` 时不出现原词。每组保留 8 正例 + 4 负例（去重按词长/来源/位置优先），共 64 + 32 = 96 条（`q-c5-0001`～`q-c5-0096`）。
- 用例形态：正例 `options=fuzzy=<组>`、`expect=<原词>`、`require=top1`；负例 `options=default`、`expect=!<原词>`、`require=top1`（语义见 `bench-cases.md §1.1`）。
- `query.tsv` 头部注释与 `bench-cases.md` 同步；原 203 条备份在 `E:/test/engine/query.tsv.bak`（仅本机）。

## 5. 口径与决定

- 模糊等价定义取“宿主折叠等价（无向 + 闭包）”，而不是 rime 的 `derive` 单向规则；目的：宿主现有习惯（`FuzzyFold`）与引擎一致，且行为可解释、可测试。
- 模糊不追求“关闭时任何输入都不能命中模糊词”，而是精确优先 + 明确扣分；负例只锁“关闭时该误拼不得把原词顶到 require 范围”。
- 学词记规范码；`FUZZY_SYLLABLE_PENALTY = 2.0` 为当前初值，后续排序调优可复测。
- `require_violation` 自 P2 起按 0 条门禁（`acceptance.md §3` 已更新实现状态）；`!词` 负向期望作为通用语料语法（后续纠错/简拼负例复用）。

## 6. P2 剩余项收尾

1. [x] 双拼三方案（自然码/微软/小鹤）：`CodecKind::DoublePinyin`、`dp_tables.rs`、`preedit` 规范拼音/`show_raw`、独立 Python 双拼编码器 `cases/gen/shuangpin_codec.py` + C7 252 条 + B3 基准。
2. [x] 简拼（C4）、自动纠错（C6）、英文/中英混输（C9）、日期（C12）、标点 `punct()`/`punct_map`（C16 100 条）、简繁（C11）、Emoji/精确符号码（C10）、`v` 面板、自定义短语/置顶（C13）、生僻字（C8）、迁移工具 `engine-compiler migrate`（D3 全范围）。
3. [x] `engine-replay --old pipe` 实装；语料扩充完成：C1 265、C2 131、C3 101、C7 252、C14 53 脚本、C15 33、C16 100 等，合计 1544 查询 + 220 会话脚本（远超 ≥1000 查询 + ≥60 脚本目标）；`engine-cli batch` 现支持 TSV 查询/会话生成所需全部字段与选项（JSONL 输入/`.zscript` 脚本播放模式未扩，验收不依赖，留待需要时补）。
4. [x] 排序分层调优与 G2/G3 复测（C5 基线重录暂不需要：离线基线快照固定 v1.6.7，C5 无基线类别按“未评估/仅新版门槛”处理）；replay 整体 top1 门禁改为“基线覆盖的同批用例”口径并保留全量诊断；`engine-compiler` 测试 16 项。
5. [x] `accept.py --stage p2 --repeats 3` 连续两轮全绿（§8），下一步进入 P3（Zime 影子运行→切换）。

## 7. 滚动进展（2026-12-28，按阶段追加）

- 双拼三方案（自然码/微软/小鹤）：`engine-core/src/pinyin/dp_tables.rs`（由 `engine/scripts/gen_double_pinyin.py` 按 rime `speller/algebra` 生成，414 音节×3 套）、`pinyin/codec.rs`；四方案共享同一份 `pinyin.full.lex`；`SessionOptions.show_raw`/`OptionChange::ShowRaw`（只改预编辑展示，不改候选）；契约 `double_pinyin_schemes`。C7 语料与独立 Python 双拼编码器仍待补。
- 标点链路：`punct.bin`（tag=1，`ZPNC` v1，839 B）由 `default.yaml` 的 `punctuator` 生成；`punct(ws, schema, key, ctx)`（`ascii_punct` 原样、成对符号补全与 caret、全角回退）；契约 `punct_rules`；C16 语料待补。
- 日期规则 C12：`engine_core::date` 七触发词（`rq/sj/xq/dt/ts/rqzh/rqen`），`DATE_BASE_SCORE=24×SCALE`，`DateRule`/`Date`；C12 18 条（`cases/gen/gen_c12_cases.py`）。
- 符号/Emoji/v 面板 C10：`symbols.bin`（tag=2，49 组精确符号码 + 264 类 / 4826 条目 v 面板）、`emoji.bin`（tag=3，4857 条）；`SessionOptions.emoji` 与词条附带变换（学习记原词）；C10 136 条（`gen_c10_cases.py`）。
- 英文/中英混输 C9：`english.bin`（tag=4，`ZENG` v1，778,089 B，23,368 条 / 22,899 键 + 四节混输表各 513 键）；见 `api-v0.md §7.1`；C9 100 条（`gen_c9_cases.py`）。
- 简繁 C11：`traditional.bin`（tag=5，`ZTRD` v1，2,087,652 B，4,013 字 / 49,313 短语 / 32,932 桶），源 `STCharacters.txt`+`STPhrases.txt` 每键取首值；`engine_core::traditional`（`to_traditional`/`traditional_stats`，最长短语优先 + 单字兜底，非中文不动）；`SessionOptions.traditional` 在 Emoji 附加之后、最终排序前转换并重新排序去重（同文本保留排序靠前者），学习记简体原词；C11 43 条（`gen_c11_cases.py`），契约 `traditional_conversion_rules`；见 `api-v0.md §7.2`。
- 简拼 C4：`abbrev.bin`（tag=6，`ZABV` v1，34,683,002 B，567,254 键 / 1,886,090 条目）由词典键规范音节序列取每音节首字母生成（`zhong guo` → `zg`）；`engine_core::abbrev`（`expand_keys` 枚举 `zh/ch/sh` 合并/拆分、`lookup` 二分、`stats`/`abbrev_stats`）；仅在无拼音切分且日期/符号/英文皆空时兜底（`SessionOptions.abbrev` 默认 `true`），词条走词典边分口径、收尾共用 Emoji 附加/简繁/排序/去重，学习记词典键规范音节、用户层同词加重转 `UserLearned`；`OptionChange::Abbrev` 热更新；C4 57 条（`gen_c4_cases.py`），契约 `abbrev_candidates_rules`；见 `api-v0.md §7.3`。
- 纠错 C6：纯拼写规则在 `engine_core::correction`（移植宿主 `correct.rs`，无产物文件）：`is_valid_pinyin` 音节表 DP、`dedupe_typo` 相邻重复去冗（原串非法才生效）、`typo_alternatives`（相邻换位 + 长度 ≥5 删一字母，仅留合法拼音，≤16 个）。流水线仅在 `CodecKind::Full`、`SessionOptions.correction`（默认 `true`）、无切分且日期/符号/英文/简拼候选皆空时兜底；对每个候选拼写以关闭纠错的选项重走 `generate`，取整串覆盖首候选分最高且 ≥ `CORRECTION_MIN_SCORE = 4×SCALE`（16384；常见词 5.2–5.6×SCALE）的一个。输出 `span=(0, raw.len())`、`raw_end=raw.len()`、`canonical=纠正后拼写规范音节`（`shejih` 选 `设计` 记 `[she, ji]`、再输入置顶 `UserLearned`），`preedit_path=None`；`OptionChange::Correction` 热更新；双拼三方案不启用；`abbrev=false` 不影响；简繁在纠错生成内生效（`traditional=1 shejih→設計`）。C6 76 条（`gen_c6_cases.py`），契约 `correction_rules`；见 `api-v0.md §7.4`。
- 最近一次对拍（C6 入库后，`query.tsv` 729 条）：整体 top1 93.00%（678/729）vs 基线 92.12%（Δ+0.89pp），top7 100%（729/729），C6 top1 97.37%（74/76，未 top1 的 2 条为 `require=top7` 设计内）、top7 100%、`require` 违规 0，C4 85.96%（49/57）且 top7 100%，会话 25/25、EXPECT_COMMIT 20/20，门禁全过；C1/C2/C5/C9/C10/C11/C12 各项数字与上一轮逐项一致（零回退）。
- 用户层管理 / 置顶 / 删除 / 自定义短语 / TSV v1 C13：
  - `engine-core/src/user.rs`：`UserOverlay` 四类（已学、置顶、删除墓碑、自定义短语；`PHRASE_MAX=500`、`PHRASE_CODE_MAX=32`、`PHRASE_TEXT_MAX=1000`、`PHRASE_TITLE_MAX=24`）；`phrase_title`（首行截断加 `…`）、`expand_phrase`（`{date}/{time}/{datetime}` 仅依赖 `ExternalContext.now`，无注入原样）；`normalize_phrase_code/text`；`tsv_escape/tsv_unescape`、`export_tsv/import_tsv`（TSV v1：两行 `#` 头 + `kind\ttext\tcode\tcount` 表头；`word/pin/erase/phrase` 四类；坏行/非法音节计入 `skipped`；空内容返回 `Err`；导出-导入-导出逐字节一致、重复导入幂等）。
  - `engine-core/src/pipeline.rs`：`ScoredCandidate.commit_text`（短语展示标题与上屏正文分离）；`phrase_candidates` 整串命中出 `UserPhrase`/`Phrase`，分数 `PHRASE_BASE_SCORE - 同码序号`，不学习、不做简繁、不做 Emoji 附加；墓碑过滤接入词典边（`canonical.unwrap_or(span_ids)` 键）、用户记录边、简拼落表词条、单字拼接整句；置顶命中加 `PIN_BOOST = 56×SCALE` 并支持仅存在于置顶表的词条生成专属边；`merge_scored`/`add_scored` 在无切分兜底/纠错/日期符号英文三处按文本去重合并短语候选。
  - `engine-core/src/session.rs` + `lib.rs`：`Session::{user,user_mut,user_changed,pin_candidate,erase_candidate,add_phrase,clear_user,import_user_tsv,export_user_tsv}`；`select` 用 `commit_text` 上屏、`learnable` 去掉 `UserPhrase`；导出 `ImportReport/PhraseError/UserClear/UserOverlay/UserRecord/phrase_title/expand_phrase`。
  - testkit/CLI：脚本新增 `PIN/ERASE/PHRASE/CLEAR/IMPORT/ASSERT_EXPORT`、`# user: tsv:<file>`、`EXPECT_COMMIT` 转义（`\n \t \r \\`）；`engine-cli` 交互新增 `pin/erase/phrase/clear/user (list|export|import)`。
  - 测试与对拍：`contract.rs::user_management_rules`（第 18 项契约）、lib 49 项全过；`gen_c13_scripts.py` 生成 4 个 fixture + 22 条脚本（c13_01–c13_22）；`engine-replay --modes query,session` 全量通过：整体 top1 93.00%（678/729）/ top7 100%、会话 47/47、commit 37/37、`passed True`、无失败门禁（旧 25 脚本与 729 查询零回退）；见 `api-v0.md §7.5`。
- 生僻字 / 同音单字 / 逐字选 C8：
  - 流水线（`pipeline.rs`）：单音节整串与多音节首音节（`i==0 && j==1`）直出该音节全部词典单字，上限 `DIRECT_SINGLE_SYLLABLE = 160`（最大音节 `yi` 141 字，留余量）；多字词前缀直出上限 `DIRECT_PREFIX = 8`（整词直出保证模糊命中带出词典侧规范读音，前缀直出保证首段多字词候选入流）；`i==0 && j==1 && k>1` 时用 `direct_first_done`（按首音节字节边界）去重，同一首音节只由首个切分路径全量列出；`'` 显式分隔用于消解拼接成合法合并音节的边界（用例生成器自动判定，如 `danlv'exieyihuan`、`suiyinbeisu'an`）；`need_direct`/`want` 口径见 `api-v0.md §7.6`。实测证明去掉前缀/整词直出会丢候选（`tianqi` 丢 `堤岸`、`hejiezuchan` 丢 `何解/何洁`、`zongguo` 模糊选“中国”丢词典侧读音 `zhong+guo`），故保留。
  - 契约 `contract.rs::rare_chars_and_homophones_reachable`（单字全量可达、逐字选与同音字可达）；C8 语料：`cases/gen/gen_c8_cases.py` 生成 136 条查询（`q-c8-0001..0120` 复现 `tools/rare_words_test.py --seed 500734 --pool 2000 --count 120` 的 120 词 / 378 字，`q-c8-0121..0136` 16 个同音单字；`require=top1`，expect=实测流首候选）+ 120 条逐字选会话脚本 `c8_001..c8_120`（翻页 + `S` 选中每个音节单字、断言剩余预编辑与 `EXPECT_COMMIT`，下标由实跑候选流得到；`learn=0` 避免前序选中学习改变后续流）。
  - 对拍（`query.tsv` 865 条、会话脚本 167 条）：整体 top1 94.14%（814/865，未 top1 的 C1 51 条为 require=top7 设计内）/ top7 100%、C8 top1 100%（136/136）、`require` 违规 0；会话 167/167、`EXPECT_COMMIT` 415/415；`passed True` 退出 0；契约 19、lib 单测 50（新增 `pinyin::tests::syllable_keys_match_table`）。见 `api-v0.md §7.6`。
- 热路径性能优化（C8 收尾；候选流与原 C8 引擎输出全量逐字节一致，`batch` 865 条对 `E:/test/tmp/batch_orig.jsonl` `IDENTICAL`）：
  - 评测器/分配：`pipeline.rs` `add_beam` 改有序插入替代全排序、束文本改 arena 偏移（`beam_arena` 跨切分路径复用）；候选表键存文本、`ScoredCandidate.cand.text` 置空（`add_scored`/`drain_scored`），同文本比较用 `rank::cmp_candidate_with_text`；`EdgeWord` 用 `Cow` 借用词典文本；`edges_buf` 每路径复用、`map` 预分配 256；束已满时按分数上界整组跳过/内层提前 break，`add_beam` 最前低分拒绝；`concat_cmp` 改切片比较；`span_cache` 按内联 `SpanKey`（`MAX_WORD_SYLLABLES` 定长数组，无堆分配）跨切分路径缓存非首位置跨度的词典边表（仅 `i>0 && user.is_none() && !fuzzy.enabled()`）；分配次数从 3127/3177 降至 782/781（-75%）。
  - 纠错热路径：`pinyin::SYLLABLE_KEYS`（414 音节 30 bit 打包键表，`is_syllable_bytes` 二分，替代子串 `&str` 二分，单测校验与 `SYLLABLES` 一一对应）；`correction::is_valid_pinyin` 改 u128 位图 DP 零分配；`typo_alternatives` 复用缓冲校验、仅合法候选分配 `String`（B2 退格的非法前缀步提速，消除每步数十次分配）。
  - 结果：`engine-bench --gate --repeats 3`（高性能电源，`E:/test/tmp/bench_c8opt4/`）全部通过：短词 P50/P99 0.0155/0.2359 ms、长输入 Text P99 0.3917 ms、**长输入退格 P99 0.4446 ms（预算 0.5）**、翻页/选中 0.0243 ms、选项热更新 0.1632 ms、Session::new 0.0213 ms、首次 step 0.2738 ms、open→首候选 0.7543 ms、PSS 29.71 MB（≤ 1.2× 25 限值 30，预算内标记“否”但判定通过）、1 万词 PSS 32.00 MB；`stepcost` text 0.186 ms/step、backspace 0.769 ms/step（cal≈0.50 ns/iter 窗口）。注：本机单核速度随测量窗口在 ~0.12↔0.25 ns/iter（`speed2`）波动，bench 绝对数随之漂移，最终验收前须还原节能电源方案。
- 旧数据迁移工具 `engine-compiler migrate`（D3 全范围，只读）：
  - 入口与布局：`migrate --legacy-user <dir> [--legacy-syncdir <dir>] [--data <dir>] --out <dir>`；`--legacy-user` 可为旧数据根（`%LOCALAPPDATA%\Zime` 副本）或 `rime/user`，`resolve_legacy_layout` 自动识别（`rime/user` + `rime/sync`，或根目录下 `*.tsv` + `sync/`）；`--legacy-syncdir` 缺省 `<data_home>/rime/sync`；`--data` 可选，`LexTextIndex::open` 读 `pinyin.full.lex` 建“词文本→读音”索引（失败只 warning `data-lex-unavailable`）。
  - 输入与语义：6 个宿主文件 + 快照目录 `userdb/*.userdb.txt`。快照头 `# Rime user dictionary`/`#@`，数据行 `code \tword\tc=.. d=.. t=..`（`unescape_field` `\t \n \r \\`；`c==0 && d==0.0` 忽略；`c<0` 为删除墓碑），多快照合并沿用 `dict::merge`：同 `(code,word)` 键取 `|commits|` 大者、`dee`/`tick` 取大、新快照新词仅 `commits>0` 才入；`pinned.tsv`/`custom_words.tsv`/`learned_words.tsv` 两列 `spelling<TAB>word`（单列整行作通配词），两列非空取两列；`phrases.tsv` `code<TAB>text`（`normalize_phrase_code/text`：trim+小写+ASCII 字母数字 1..=32、文本保留字面 `\n` 转换行、≤1000 字、无 Tab/NUL；`PHRASE_MAX=500` 丢最旧）；`userfreq.tsv` `word<TAB>n` 同词取 max、`n==0` 跳过、有 `--data` 时 `resolve_word_codes` 映射读音，未映射计入 `unmapped` 与 `unmapped_samples`；`suppressed.tsv` `spelling<TAB>word<TAB>ts`（`spelling=="-"` 为通配，按文本全读音展开）→ 删除墓碑 `erase`。
  - 墓碑优先：所有输入先合并进内存再处理 `erase`，墓碑移出同键 `word`/`pin` 并计 `words_overridden_by_erase`/`pins_overridden_by_erase`；最终导出 `UserOverlay` TSV v1（`word`→`pin`→`erase`→`phrase` 行序与 `user.rs::export_tsv` 一致）。
  - 产物与自检：`--out` 下写 `user.tsv`（仅 `status==ok` 时）、`userdb-merged.tsv`（合并后快照规范行 `code word commits dee tick`，含注释头）、`migrate-report.json`（`format: zime-migrate-report-v1`：`status`、`sources[]` 每来源 `parsed/imported/bad/skipped/duplicates/unmapped/bad_lines` 最多 200 条 + `bad_lines_truncated`、`counts`、`self_check`（`import_tsv` 回读计数相等、`skipped=0`、再导出逐字节一致）、`userdb_merge`、`outputs`、`warnings`、`errors`）；源文件 `>16 MiB` 不读入（`too_large`/`file-too-large`），非 UTF-8 或无可解析行记 `corrupt`（`invalid-utf8`/`no-valid-entries`），读写失败记 `io_error`（`read-failed`）。
  - 退出码与摘要：`0` ok（stdout `OK migrate words=… pins=… erases=… phrases=… bad_lines=… skipped=… unmapped=… out=…`）、`2` 无任何有效输入（`EMPTY migrate out=…`，stderr `empty-input`）、`3` 任一来源错误（`ERROR migrate errors=N out=…`，不写 `user.tsv`，报告仍写出）、`1` 参数/路径错误（`legacy-user-dir-missing`/`out-not-dir` 等）。只读旧目录（测试用 `snapshot_tree` 逐文件哈希校验）；同输入重复迁移输出逐字节一致。
  - fixture 与测试：生成器 `cases/gen/gen_migrate_fixtures.py` → `cases/fixtures/migrate/`（`rime/user/installation.yaml`、两份 `userdb.txt` 多快照合并、6 个 TSV 各含正常/坏行/边界、`dict_source/` 供 `engine-compiler build` 提供 `--data`）；`engine-compiler/tests/migrate.rs` 6 项（fixture 全流程 + `user.tsv` 逐字节 + `Workspace::open` + `Session::import_user_tsv` 后在会话验证置顶/删除/短语 `{date}`/学习词/重学恢复 + 幂等；损坏/超大/缺失结构化错误与 warnings；空输入退出 2；参数错误退出 1；500 条上限与 1000 字；坏行明细 200 截断）、`ZIME_MIGRATE_TEST_ROOT` 可指定隔离目录（缺省临时目录）；compiler 测试合计 16（单测 7 + `compile.rs` 3 + `migrate.rs` 6）。
  - `accept.py`：新增 7b `step_migrate`（G1，隔离 `E:/test/engine/migrate/accept-smoke/`：fixture 迁移 + `user.tsv`/报告断言 + 旧目录哈希只读校验 + 空输入退出 2/损坏退出 3），`step_tests_engine` 注入 `ZIME_MIGRATE_TEST_ROOT=E:/test/engine/migrate`；`docs/engine/api-v0.md §9` 已补完整小节。
- `engine-replay --old pipe`（现网实时对拍，2026-12-28）：
  - 共享管道客户端 `engine-testkit/src/pipe.rs`：`HELLO 5`/`PING`/`CONF`/`STAT`/`SET`（`set_checked` 接受 `OK` 或 `STAT`）/`CAND`/`FLIP`/`COMMIT`/`HIDE`；管道名默认 `\\.\pipe\zime-server`，可用 `--pipe-name` 或 `ZIME_PIPE_NAME` 指向隔离实例；`engine-oracle` 改为复用同一客户端。
  - `--old pipe` 行为：连接现网服务；开始读 `CONF` + `STAT` 快照写 `old-conf-snapshot.json`（`format: zime-old-conf-snapshot-v1`：`raw`/`fields`/`stat_raw`/`stat`；现网 `CONF` 不含 `trad`，`trad` 必须从 `STAT` 取）；可精确表达的选项为 `schema`/`emoji`/`traditional`/`fuzzy`，不可表达的（`now`/`tz`/`abbrev`/`correction`/`page` 等）按输入原序记入 `skipped`（含 reason）；可表达用例按 `(schema, emoji, trad, fuzzy)` 分组执行（同组只切一次配置，避免反复重载引擎），每条 `CAND` 后 `FLIP` 补足 ≥7 条；全程只发 `CONF/STAT/SET/CAND/FLIP/HIDE`，**不发 `COMMIT`**（不触发学习、不污染用户词库）；结束时按 `schema→emoji→trad→fuzzy` 逐项还原并回读 `CONF`（schema/emoji/fuzzy）与 `STAT`（trad）校验；还原失败或管道不可用退出 `20`，仍写 `old-live.json`（`format: zime-old-live-v1`：`pipe`/`server`/`conf_before`/`restored`/`error`/`summary`/`cases[+page]`/`skipped`）；仅 session 模式时 `--old pipe` 不连接服务（`old.pipe.connected=false`）。
  - 模糊音细项直接透传：现网 V1.6.7 `rime::fuzzy_derive` 已逐项支持新引擎 8 组代码（`zh-z`/`ch-c`/`sh-s`/`an-ang`/`en-eng`/`in-ing`/`n-l`/`f-h`），不再局限于旧档位 `zcs`/`nl`/`fh`/`ng`；未知代码或旧档位代码按不支持跳过。`quality.json` 的 `old.kind=pipe`、`old.pipe.{pipe,server,restored,skipped,skipped_cases}`。
  - 测试：`engine-testkit/tests/pipe_replay.rs` 3 项（进程内假命名管道模拟 `zime-server`：实时结果参与对拍 + `skipped` 原序 + `CONF`/`STAT` 快照与逐项还原 + 全程无 `COMMIT` + 同选项分组不重复 `SET`；管道不可达退出 20；配置还原失败退出 20 且写出 `old-live.json`）；`engine-replay` 单测 3 项 + `pipe.rs` 单测 4 项（含 `parse_stat_fields`）。真机冒烟（现网 V1.6.7 服务，6 条样本覆盖 default/emoji/traditional/细项 fuzzy/不支持选项）：退出 0、`restored=true`、`error=null`，连续两次运行前后 `old-conf-snapshot.json` 逐字节一致（配置未被污染）。
  - `accept.py`：新增 `--live-old`（可选：replay 改用 `--old pipe` 对现网实时对拍，默认仍用离线基线快照 `--old snapshot`；`--live-old` 时以 live 旧端结果为基线，不叠 `--baseline`）。
- 语料扩充（P2 收尾，全部可复现）：
  - `cases/gen/gen_c1_cases.py`（+74：成语/四字短语 30、科技/常用短语 20、地名/景点 16、人名/称呼 8，`require=top7`）、`gen_c2_cases.py`（+119：4–6 音节 55、7–11 音节 50、12–20 音节 10，全 `top1`）、`gen_c3_cases.py`（+101：A–AB 28 组歧义 + `'` 分隔消歧 + 长串对照）、`gen_c7_cases.py`（三方案各 84：常用词 46 / 整句 16 / 零声母 8 / ü 8 / 简拼兜底 4 等，独立编码器 `shuangpin_codec.py` 直接解析 rime `speller/algebra`，附 `KEY_CHECK` 人工抽查表与 `ALLOWED_CONFLICT={lo,luo}`）、`gen_c14_scripts.py`（+53 会话脚本 `c14_01..c14_53`）、`gen_c15_cases.py`（33：空串/单字母/数字/长串等边界，23 有期望、10 留空）、`gen_c16_cases.py`（100：`full_shape/ascii_punct`/caret，实跑核对 `candidates[0].comment`，87 有期望、13 留空）。
  - 总量：`query.tsv` **1544 条**（C1 265 / C2 131 / C3 101 / C4 57 / C5 96 / C6 76 / C7 252 / C8 136 / C9 100 / C10 136 / C11 43 / C12 18 / C15 33 / C16 100）、会话脚本 **220 条**（旧 25 + C13 22 + C8 120 + C14 53），远超“≥1000 查询 + ≥60 脚本”目标；`query.tsv` 文件头 3 行注释与 `bench-cases.md`（§2 各分类行、§5、§6）同步。含 `|` 多期望或为空白串的 `expect` 在 TSV 留空（仅诊断，精确文本由生成器实跑断言）。
- 排序分层调优（`rank.rs` / `pipeline.rs`）：
  - `EXACT_WORD_BONUS` 恢复 `7×SCALE/2`（3.5，仅 2–3 音节整词）；新增 `EXACT_LONG_WORD_BONUS = 13×SCALE/2`（6.5）与 `EXACT_LONG_WORD_MIN_SYLLABLES = 4`（仅 ≥4 音节整词）。加成条件：词典边满足 `i == 0 && j == k && k == ctx.min_syl && k >= 2 && !single && hit.cost == 0`（整串精确命中，模糊命中不给），按 `k` 选两档之一。
  - 对照实验：全局提到 6.5 可修 C1 8 条长成语 miss（`q-c1-0194/0195/0202/0205/0211/0212/0230/0234`），但导致 C5 17 条结果变化（15 条 `require` 违规 + 2 条负例 `q-c5-0045/0046` 的 top1 被改）与会话 11 条失败（`c14-01/03/04/05/06/07/08` 的 `nihaoma` 页序、`c8-044/088/118/120` 单字/同音词排序）——短整词加成过高压过了热频更高的模糊命中词/拆词。分层后长词改善全部保留、短词/模糊/页序关系不变（C5 96/96、会话 220/220）。
- `engine-replay` 质量门禁口径修正：`quality.overall.top1` 只在“基线覆盖的同一批用例”上比较（新端有 expect 且旧快照该 id 有 expect，`OldRec.has_expect`），门槛 Δ≥0；全量整体 top1（1544 条中 1521 条有 expect）仍写入 `overall` 与 gate detail 作诊断。原因：离线基线 `quality-v1.6.7.json` 只覆盖 P0 种子 203 条（C1 191 + C2 12），新类别/扩充用例无基线可比；分类门槛仍按“无双端基线则 `evaluated:false` 通过、有基线类别 top1 Δ≥-1.0pp / top7 Δ≥-0.5pp”。
- `engine-bench` B3 与内存口径（`bench-cases.md §5` 同步）：B1 固定 P0 种子 C1 100 输入、B2 固定 C2 12 条循环拼接 50 串（不随语料扩充漂移）；B3 用独立 `Workspace::open` 测三方案抽样短词与 ≥20 键长串（放在 B7 之后测完即 `drop`），新增 `b3_short_p99_ms`（≤ `kernel_step.p99_ms`=0.5）与 `b3_long_input_p99_ms`（≤ `long_input_p99_ms`=1.0）门禁；`--repeats N` 每轮独立 `Workspace::open`，第 2 轮起 `mem::trim_current()`（Win32 `EmptyWorkingSet`），多轮各分位数取中位数，预算容差 1.2×。
- fuzz 不变量口径修正 + 英文候选重复缺陷修复：
  - `engine-testkit/src/fuzz.rs::check_invariants`：span 检查区分两类——整串匹配规则候选（`kind ∈ {Phrase, English, Symbol, Emoji, Date, Number, Other}` 或 `source ∈ {UserPhrase, EnglishLexicon, DateRule, SymbolTable, EmojiTable}`，或 `syl_max == 0` 无拼音切分时的简拼/纠错兜底词条）须 `span.end == raw.len()`（字节长，api-v0 §8 不变量 2）；其余拼音切分候选维持 `span.end ≤ 规范音节数`。`Persist` 校验按 `learn_text` 口径放宽：Emoji 附加/简繁打开时 `Commit` 是变换后文本、`Persist` 记原词，允许“原词经相同变换后等于本步 `Commit` 文本”。（原检查把两类混用“≤ 音节数”，单字母 `h`/`j` 无切分时英文前缀 `span.end=1` 被误判。）
  - 契约新增第 20 项 `contract.rs::candidate_span_invariants_match_source_semantics`（四方案 × 11 输入 `h/j/z/qb/si/rq/ok/shejih/nihao/sr/zhongguo`，锁 `span` 语义与页内文本唯一，并断言全拼 `h`/`j` 必有 `EnglishLexicon` 候选 `span=(0,1)`）。
  - 顺带暴露并修复真实缺陷：无拼音切分时英文前缀/混输候选可从不同键与表节产出同一文本（如 `qb` 出现重复候选），违反 api-v0 §5.5“去重按 text 精确”；`pipeline.rs` 去重由仅 `traditional` 时执行改为**始终**按文本去重（`dedup_by_text`，保留分数/序更优者；简繁转换后再去重一次）。
  - 验证：`engine-fuzz` 100,000 步（seed 1）+ 交叉（seed 2–4 各 50,000 步、双拼三方案各 30,000 步）全过；`cargo test --release --workspace` 引擎 **97 项**（14 个测试程序）全过。
- 收尾验收（`accept.py --stage p2 --target-dir E:/test/cargo-target/engine --repeats 3`，高性能电源，连续两轮全绿）：
  - 第一轮 `E:\test\engine\accept-20261228-200032\`、第二轮 `E:\test\engine\accept-20261228-200102\`；退出码 0、`passed=true`，G1/G2/G3 pass（G1 8 pass + 4 skip：Zime 侧回归与 p3 残留检查、真机清单按阶段跳过）、G4 待用户真机确认。
  - 明细见 §8。

## 8. 收尾验收数据（2026-12-28，`--stage p2 --repeats 3`）

**两轮结果对照**（`accept-20261228-200032` / `accept-20261228-200102`）：

| 项 | 第一轮 | 第二轮 |
|---|---|---|
| 结论（退出码） | 通过（0） | 通过（0） |
| 测试（engine / Zime） | 97 / 141 全过 | 97 / 141 全过 |
| fuzz 100,000 步 | 0 panic / 0 不变量 / 0 error | 同左 |
| 会话脚本 / EXPECT_COMMIT | 220/220 / 449/449 | 220/220 / 449/449 |
| 查询整体（同批 203） | 94.09%（191/203），Δ+1.97pp | 同左（确定性一致） |
| 查询整体（全量诊断 1521） | 91.85%（1397/1521） | 同左 |
| `require_violation` | 新版 0 条 | 新版 0 条 |
| 短词步进 P50 / P99 | 0.016 / 0.2495 ms | 0.0178 / 0.2613 ms |
| 长输入 Text P99 | 0.3928 ms | 0.4114 ms |
| B3 短词 / 长串 P99 | 0.1415 / 0.1095 ms | 0.1476 / 0.1122 ms |
| 长输入退格 P99 | 0.4004 ms | 0.4140 ms |
| 翻页/选中 P99 | 0.0247 ms | 0.0243 ms |
| 选项热更新 P99 | 0.1442 ms | 0.1516 ms |
| Session::new P99 | 0.0241 ms | 0.0185 ms |
| 首次 step P99 | 0.2745 ms | 0.3210 ms |
| open→首候选 P99 | 0.7846 ms | 0.7320 ms |
| PSS（基准后，预算 25，1.2×=30） | 28.1328 MB（容差内） | 28.2839 MB（容差内） |
| PSS（用户词 1 万条，预算 35） | 30.6769 MB | 30.8760 MB |
| bench 门禁 | 12/13 原始预算内，`gate.passed=true` | 12/13 原始预算内，`gate.passed=true` |

注：`memory.pss_max_mb` 连续两轮略超 25 MB 原始预算（28.13–28.28 MB，在 1.2× 容差 30 MB 内，门禁通过）；较首批 22.41 MB 的增长来自 P2 新增数据产物（`abbrev.bin` 34.7 MB 等）的 mmap 触及页。`idle.cpu_pct_max` 在 `engine-bench` 中未评估（由真机/任务管理器确认）。

**查询语义分类别（两轮一致，`engine-replay --modes query,session`，1544 条 / 1521 条有 expect）**：

| 类别 | n（有 expect） | top1 | top7 |
|---|---:|---:|---:|
| C1 | 265（265） | 93.58%（248/265）[基线 92.15%，Δ+1.44pp] | 100%（265/265） |
| C2 | 131（131） | 100%（131/131）[基线 91.67%，Δ+8.33pp] | 100% |
| C3 | 101（101） | 36.63%（37/101，`require=top7` 设计内） | 100% |
| C4 | 57（57） | 85.96%（49/57） | 100% |
| C5 | 96（96） | 100%（96/96） | 100% |
| C6 | 76（76） | 97.37%（74/76） | 100% |
| C7 | 252（252） | 98.81%（249/252） | 100% |
| C8 | 136（136） | 100%（136/136） | 100% |
| C9 | 100（100） | 82.00%（82/100） | 100% |
| C10 | 136（136） | 97.79%（133/136） | 100% |
| C11 | 43（43） | 93.02%（40/43） | 100% |
| C12 | 18（18） | 72.22%（13/18） | 100% |
| C15 | 33（23） | 95.65%（22/23） | 100%（23/23） |
| C16 | 100（87） | 100%（87/87） | 100% |

- `quality.require_violation`：新版 0 条（门槛 0）；旧版基线 1 条 `q-c2-0004` 仅参考。
- `quality.overall.top1`：同批 203 例 94.09%（191/203）vs 基线 92.12%（187/203），Δ+1.97pp，通过。
- 会话脚本 220/220、`EXPECT_COMMIT` 449/449 全过。
- 仍遗留 C1 miss 17 条（全部 `require=top7` 且 top7 100%，不计违规）：除 `q-c1-0219 顺其自然`（顺气自然 28725 vs 23144）与 `q-c1-0239 处理器`（与出力气同分 28725）外，其余 15 条为同音/近义词的页序差异（`q-c1-0045/0060/0062/0068/0084/0098/0101/0119/0141/0155/0157/0176/0241/0246/0255`）；本轮长词加成已另修复 8 条长成语 miss（`q-c1-0194/0195/0202/0205/0211/0212/0230/0234`），属后续调优项。
- 收尾后待做：P3（Zime 宿主接入：影子运行 → 切换、Zime 侧回归 `zime-bench`/`zime-sim`/`regress.py`/`rare_words_test.py`、真机 G4 清单、无 librime 残留检查）；仓库提交。
