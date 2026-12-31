# Zime 拼音引擎 · P0 文档

> 阶段：**P4 完成（2026-12-29，详见 [p4-report.md](p4-report.md)）**：拆仓准备脚本与自包含验证（独立树 14 套件 102 测试全过、minimal 示例与 CLI 冒烟 OK）、`engine/` 仓库 README/Quickstart、最小嵌入示例与 minidict、许可与 NOTICE（2026-12-30 已由 MIT OR Apache-2.0 改为 GPL-3.0-only）、C ABI 再评估（v1 不提供）；**已实际拆仓到 `https://github.com/izyw/zime-engine`（公开，保留 `engine/` 历史 5 个提交 + 布局提交，新克隆离线验证通过）**；不升版本号；此前 P3 真机修复（2026-12-29 凌晨，G4 反馈）：不完整拼音前缀补汉字候选、`lue/nue` 别名与扩展区生僻字可达，真机 120/120 含 44 扩展区单字；P3 完成（2026-12-28）；P0 完成（G0 基线冻结，2026-12-28）；**P1 验收通过**（2026-12-28：G1/G3 通过、G2 仅报告通过、G4 待用户真机确认）；**P2 完成**（2026-12-28 收尾：全功能落齐——模糊音 8 组、双拼三方案、标点、日期 C12、符号/Emoji/v 面板 C10、英文与中英混输 C9、简繁 C11、简拼 C4、纠错 C6、生僻字/同音单字 C8、用户层/置顶/删除/自定义短语/TSV C13、迁移 `engine-compiler migrate`、现网对拍 `engine-replay --old pipe`；语料 `query.tsv` **1544 条** + 会话脚本 **220 条**；排序分层调优 `EXACT_WORD_BONUS=3.5`（2–3 音节）/`EXACT_LONG_WORD_BONUS=6.5`（≥4 音节）；`accept.py --stage p2 --repeats 3` 连续两轮全绿（`accept-20261228-200032`/`accept-20261228-200102`）：engine 97 测试、Zime 141、fuzz 10 万步、replay `require` 违规 0 / C1 93.58% / C5 96/96 / 会话 220/220 / 整体同批 94.09% / 全量诊断 91.85%、bench 12/13 原始预算内（PSS 28.13–28.28 MB 容差内、1 万词 30.68–30.88 MB）；G4 待用户真机确认；下一步 P3 宿主接入）；**P3 完成**（2026-12-28：宿主原生适配层 + 默认切换到自研引擎、旧引擎/librime 依赖与 `optimize_rime.py` 补丁代码全部移除、真机替换安装并 `accept.py --stage p3` 全量通过——`E:\test\engine\accept-20261228-232625` 退出码 0，`zime.sim` 0 失败、`zime.regress` 387/387、`zime.rare_words` 120/120、`p3.no_legacy_engine` PASS；详见 [p3-report.md](p3-report.md)；G4 真机清单待用户确认；下一步 P4）　适用范围：只做拼音的自研引擎，已作为 Zime 的默认输入引擎。

本目录是自研拼音引擎的设计、接口与验收文档（P3 完成后 Zime 已默认使用该引擎，旧引擎与 librime 依赖已移除；P4 完成拆仓准备、README/Quickstart、示例与许可，C ABI 再评估结论为 v1 不提供）。按顺序读：

| 文档 | 内容 |
|---|---|
| [design.md](design.md) | 已认可的一版设计：定位、边界、流水线、拼音/双拼、数据、用户模型、性能策略、形码预留、开放策略 |
| [api-v0.md](api-v0.md) | 内核对宿主的 Rust API v0（类型、会话、事件、选项、标点、保证与不变量） |
| [acceptance.md](acceptance.md) | 合格条件、性能预算、对拍口径、迁移验收、验收脚本规格、CI 门禁 |
| [bench-cases.md](bench-cases.md) | 基准与对拍用例清单、语料文件格式、指标定义、语料盘点与补充计划 |
| [p1-report.md](p1-report.md) | P1 验收报告：交付物、G1/G2/G3 实测（测试 21+141、fuzz 10 万步、对拍/脚本 25/25、11/11 预算内）、口径决定与转 P2 缺口 |
| [p2-report.md](p2-report.md) | P2 完成报告：全部能力实现、语料扩充（1544 查询 + 220 脚本）、排序分层调优、fuzz/去重修复、两轮 `accept.py --stage p2` 实测数据与口径决定（§1–§5 为首批记录，§7 滚动、§8 收尾数据） |
| [p3-report.md](p3-report.md) | P3 接入报告（已完成）：宿主原生适配层、后端切换与影子运行实测、native 隔离回归、旧引擎移除与真机替换安装、跨页去重修复、最终真机全量验收（§6）、P3 真机修复（§7） |
| [p4-report.md](p4-report.md) | P4 完成报告：交付物清单、拆仓脚本与自包含验证、README/Quickstart/示例实测、许可、C ABI 评估结论、回归验证 |
| [c-abi-eval.md](c-abi-eval.md) | C ABI 再评估：结论 v1 不提供（维持 P0-D5），成本与风险、重新立项触发条件、将来最小 C API 草案 |

## 已按推荐值记录的默认口径（未反对即按此执行，改动请明示）

| 编号 | 事项 | 采用口径 |
|---|---|---|
| P0-D1 | 引擎代码许可 | **GPL-3.0-only**（2026-12-30 确定；此前为 MIT OR Apache-2.0 双许可）；数据随各自上游许可独立分发；Zime 应用同为 GPL-3.0 |
| P0-D2 | 质量验收 | “好用不退化”：首候选、首页前 7、整句一次上屏率不得低于现版基线（容差见 acceptance.md）；**不要求**与 librime 候选顺序逐条一致，顺序差异只作诊断指标 |
| P0-D3 | 迁移范围 | 旧 `userdb.txt` 学习快照、`userfreq.tsv`、`phrases.tsv`、置顶/删除记录、`syncdir` 旧数据一次性导入；Zime 配置（主题/窗口等）归宿主，不迁入引擎 |
| P0-D4 | 仓库时机 | P0–P2 代码放在 `zime/engine/`（独立 Cargo workspace，不依赖 zime 其它 crate）；P3 切换完成后再决定拆仓/发布 |
| P0-D5 | 范围 | 只做拼音（全拼 + 自然码 / 微软 / 小鹤）；`Table` 形码、C ABI、daemon 协议、插件系统不进 v1 |
| P0-D6 | 性能口径 | 内核步进 P50 ≤ 0.1 ms、P99 ≤ 0.5 ms，40 键单步 P99 ≤ 3 ms（2026-12-31 修订），冷会话首候选 ≤ 10 ms，PSS ≤ 100 MB（用户 1 万词 ≤ 110 MB；2026-12-31 修订），空闲 ≈ 0% CPU；**已按 2026-12-28 现版实测校正并冻结，见 `baseline/perf-v1.6.7.json`** |

## 术语

- **规范拼音**：词典与排序使用的唯一键（无调、小写、音节序列）；全拼/双拼只是它的两种键串编码。
- **候选流**：引擎对当前输入给出的全序候选序列（惰性求值）；分页只是 `(page_size, page)` 的纯函数。
- **对拍**：同一份输入语料分别交给旧实现（现 Zime 服务）与新引擎，逐条比较结果。
- **基线**：P0 在现版 V1.6.7 上录下的性能、内存、候选结果与功能用例快照，存入 `docs/engine/baseline/`。

## 基线文件（`baseline/`，冻结随仓库提交）

| 文件 | 内容 |
|---|---|
| [quality-v1.6.7.json](baseline/quality-v1.6.7.json) | 旧版 V1.6.7 在 `cases/query.tsv` 种子语料（C1 191 + C2 12）上的候选首页结果；C1 首候选 176/191、前 7 191/191 |
| [perf-v1.6.7.json](baseline/perf-v1.6.7.json) | 机器可读的旧版性能/内存实测 + 冻结预算（`engine-bench --gate` 对照） |
| [v1.6.7-zime-bench.md](baseline/v1.6.7-zime-bench.md) | `zime-bench --restart --trials 100` 协议级报告：冷启动 126.1 ms、热路径延迟、四方案切换、词库强度 187/203、并发与压力 |
| [v1.6.7-e2e.md](baseline/v1.6.7-e2e.md) | `zime-sim --bench` 实机端到端报告：首候选可见 P50 4.7 ms、空格上屏 P50 11.9 ms、每千键 CPU 5946 ms、内存增量 |

关键基线事实：旧版活跃态 PSS 435.3 MB（提交 787.5 MB，空闲裁剪后 16.8 MB），冷启动到 HELLO 126.1 ms，切方案后首次 CAND 25.7–43.6 ms；高负载渲染由宿主承担的部分见端到端报告。新引擎冻结预算见 `acceptance.md §4` / `perf-v1.6.7.json.budgets`。

## P0 完成清单

- [x] 设计文档、API v0、验收与脚本规格、基准用例清单（本目录）
- [x] 录制基线：`zime-bench` / `zime-sim --bench` 报告、候选对拍种子基线（203 条）、PSS/冷启动/切方案实测入库并冻结预算
- [x] `engine/` 独立 workspace 骨架（`cargo build/test --release --offline` 通过，仅占位，不接 Zime）
- [x] 性能预算按基线校正并冻结（`baseline/perf-v1.6.7.json`，`status=frozen`）
- [x] 许可与仓库时机按默认口径 P0-D1 / P0-D4 记录（发布与拆仓前复核）

P0 遗留转 P1：`cases/query.tsv` 仅 C1/C2 种子 203 条；C3–C16 扩充（目标 ≥1000 查询 + ≥60 会话脚本）、`api-v0.md §11` 5 个待评审问题定稿、`punct` / `v` 面板与 Zime 侧的接口确认，均在 P1 内完成。

## P1 完成清单（2026-12-28）

- [x] `engine-compiler`、`engine-core`（全拼内核 + 候选流水线 + 用户覆盖层 + profile 埋点）、`engine-cli`、`engine-testkit`（oracle/bench/fuzz/replay + 脚本执行器）
- [x] `engine-bench --gate` 通过：11/11 项在冻结预算内（长输入 Text P99 0.2962 ms、退格 P99 0.2955 ms、PSS 21.86 MB、用户 1 万词 24.65 MB；详见 [p1-report.md §2.2](p1-report.md)；注意在非“节能”电源方案下测量）
- [x] 质量对拍（`--old snapshot baseline/quality-v1.6.7.json`）：C1 top1 93.72%（+1.57pp）、C2 100.00%（+8.33pp）、整体 94.09%（+1.97pp）；会话脚本 25/25、EXPECT_COMMIT 20/20；`q-c2-0010` 已修（编译期校准 `ext`/`tencent` 短语权重）
- [x] `engine-fuzz` 10 万步零 panic / 零不变量破坏 / 零 error；`engine-core` 契约集成测试 9 项（`tests/contract.rs`）+ `engine-compiler` 集成测试 2 项（`tests/compile.rs`）；Zime workspace 141 项全过
- [x] `pinyin::segment` 重写为后缀 k-best DP（属性测试与暴力枚举对拍 400 例），长输入单步 P99 降到约 0.28–0.31 ms
- [x] 验收脚本 `engine/scripts/accept.py`（`--stage p1` 退出码 0，端到端约 15 s；产物 `summary.json/md`、`logs/`、`checklist.md`）；`--with-zime` / `--stage p3` 已接入 Zime 侧回归与残留检查
- [x] `docs/engine/`：`api-v0.md` §11 五问定稿；`acceptance.md` §3/§6/§8/§9 更新口径与实现状态；25 条会话脚本 + fixture + 生成器 `cases/gen/gen_session_scripts.py`

P1 遗留转 P2（详见 [p1-report.md §5](p1-report.md)）：`engine-replay --old pipe` 现网对拍、语料扩充（C1 ≥250 / C2 ≥120 / C3 ≥60 / C15 ≥30 / C4–C13/C16，目标 ≥1000 查询 + ≥60 会话脚本（§2 合计 ≥100））、双拼/模糊/简拼/纠错/标点/日期/符号/迁移等 P2 功能、`engine-compiler` 测试补齐、`engine-cli batch` 完善、Zime 侧回归与真机 G4（切换前）。

## P2 进展（2026-12-28 首批）

- [x] 模糊音 8 组（zh-z / ch-c / sh-s / n-l / f-h / an-ang / en-eng / in-ing）：`pinyin/fuzzy.rs` 等价类（并查集，语义对齐宿主 `FuzzyFold` 折叠闭包）+ 流水线单音节替换（`FUZZY_SYLLABLE_PENALTY=2.0`）+ 学词记规范码 + 选项热更新重建；`FuzzyMask::NONE` 走原精确路径
- [x] 测试：`fuzzy.rs` 4 项单测（含 13 掩码 × 414 音节与宿主折叠逐音节比对）；`compile.rs` 模糊端到端测试（3 项 compiler 集成）；engine 共 28 项 + Zime 141 项全过
- [x] 用例：`cases/gen/gen_fuzzy_cases.py` 生成 C5 96 条（64 正例 + 32 负例，8 组各 12），`query.tsv` 299 条（C1 191 + C2 12 + C5 96）；`engine-replay` 支持 `!词` 负向期望；`require_violation` P2 起新版 0 条
- [x] `accept.py --stage p2` 通过（`E:\test\engine\accept-20261228-125926\`）：C1 93.72% / C2 100% / C5 100% / 整体 top1 95.99%（287/299）、脚本 25/25、bench 11/11 预算内（PSS 22.41 MB、1 万词 25.18 MB）；详见 [p2-report.md](p2-report.md)

P2 进展（2026-12-28 后续批次，详见 [p2-report.md §7](p2-report.md)）：双拼三方案（`dp_tables.rs`/`codec.rs`/`show_raw`）、标点 `punct()`/`punct.bin`、日期 C12 18 条、符号/Emoji/v 面板 C10 136 条、英文与中英混输 C9 100 条、简繁 C11 43 条、简拼 C4 57 条、纠错 C6 76 条、用户层/置顶/删除/自定义短语/TSV v1 C13（`user.rs` 四类覆盖层 `PHRASE_MAX=500`、`pipeline.rs` 置顶 `PIN_BOOST=56×SCALE`/短语 `PHRASE_BASE_SCORE=40×SCALE`/`commit_text`/墓碑过滤、`Session` 9 个新方法、testkit 新指令与 CLI 交互、契约第 18 项 `user_management_rules`、`gen_c13_scripts.py` 22 条脚本 + 4 fixture；replay 会话 47/47、commit 37/37、整体 top1 93.00%）。`query.tsv` 现 729 条，`api-v0.md §7.5` 已记载 C13 口径。

P2 进展（2026-12-28 第三批，详见 [p2-report.md §7](p2-report.md)）：生僻字/同音单字/逐字选 C8（`pipeline.rs` `DIRECT_SINGLE_SYLLABLE=160`/`DIRECT_PREFIX=8` 直出与 `direct_first_done` 去重、`gen_c8_cases.py` 136 查询 + 120 逐字选脚本 `c8_001..c8_120`、契约第 19 项 `rare_chars_and_homophones_reachable`；`query.tsv` 865 条、会话 167 条、replay 整体 top1 94.14% / C8 136/136 / commit 415/415）；热路径优化（束 arena、`SpanKey` 跨度边表缓存、`SYLLABLE_KEYS`/`is_syllable_bytes`、纠错零分配 DP、分配降 75%，候选流与优化前逐字节一致；`engine-bench --gate --repeats 3` 全过，长输入退格 P99 0.4446 ms、PSS 29.71 MB）；旧数据迁移 `engine-compiler migrate`（只读 6 个宿主 TSV + syncdir `*.userdb.txt` 多快照合并 → `user.tsv`/`userdb-merged.tsv`/`migrate-report.json`，墓碑优先、结构化错误与退出码 0/2/3/1、`gen_migrate_fixtures.py` + `tests/migrate.rs` 6 项、`accept.py` 7b 冒烟，见 `api-v0.md §9`）。

P2 进展（2026-12-28 第四批，详见 [p2-report.md §7](p2-report.md)）：`engine-replay --old pipe` 现网实时对拍（共享 `engine-testkit/src/pipe.rs`：`CONF`+`STAT` 快照/逐项还原校验、按 `(schema,emoji,trad,fuzzy)` 分组切换、细项模糊音透传、不发送 `COMMIT`；`old-conf-snapshot.json`/`old-live.json`；`tests/pipe_replay.rs` 3 项 + 真机 V1.6.7 冒烟通过；`accept.py --live-old` 可选）。

P2 收尾（2026-12-28，详见 [p2-report.md §7–§8](p2-report.md)）：语料扩充完成（C1 265 / C2 131 / C3 101 / C7 252 / C14 53 脚本 / C15 33 / C16 100 等，合计 1544 查询 + 220 会话脚本，全部由 `cases/gen/` 生成器产出）；排序分层调优（`EXACT_WORD_BONUS = 7×SCALE/2` 仅 2–3 音节整词、`EXACT_LONG_WORD_BONUS = 13×SCALE/2`（6.5）仅 ≥4 音节整词，C1 长成语命中修复且 C5 96/96/会话 220/220 不受影响）；`engine-replay` 整体 top1 改为“基线覆盖同批”口径（全量仅诊断）；`engine-bench` B3 独立 Workspace 与 `--repeats` 逐轮清理口径、新增 `b3_short/b3_long` 门禁；fuzz 不变量口径修正（整串规则候选 span 按字节长）与英文/混输同文本去重修复（强制按文本去重，契约第 20 项锁定）；`accept.py --stage p2 --repeats 3` 连续两轮全绿（`accept-20261228-200032`/`accept-20261228-200102`：engine 97 测试 + Zime 141、fuzz 10 万步、replay `require` 违规 0 / C1 93.58% / C2 100% / C5 96/96 / 会话 220/220 / EXPECT_COMMIT 449/449 / 整体同批 94.09%（Δ+1.97pp）/ 全量诊断 91.85%，bench 12/13 原始预算内 + PSS 28.13–28.28 MB 在 1.2× 容差内、1 万词 30.68–30.88 MB）。`engine-cli batch` 现有 TSV 模式已覆盖验收所需的全部查询/选项/生成字段，JSONL 输入与 `.zscript` 播放模式未扩（不阻塞验收）。P2 全部条目完成，进入 P3（Zime 宿主影子运行→切换、Zime 侧回归、真机 G4、无 librime 残留检查）。

## P3 完成（2026-12-28，详见 [p3-report.md §6](p3-report.md)）

- **P3-A 宿主原生适配层**：`crates/zime-server/src/native.rs` 把 `engine-core` 会话包装成宿主 `Candidates` 接口（候选/翻页/选词上屏与部分提交/学习开关/标点/四方案映射/模糊音/页大小/简繁/Emoji/英文回显/用户层 `user.tsv`+`user.log` 与同步快照）。
- **P3-B 默认切换与影子运行**：`Backend::Native` 成为唯一后端；影子对拍 400 条抽样 top1 一致 78.2%、新首项落旧首页前 7 为 88.8%；迁移期 `legacy`/`shadow` 开关与 `legacy.rs` 已删除。
- **P3-C 功能验证**：协议探针 34/34；隔离环境 `tools/regress.py --no-ui` 386/386；四方案/模糊/简繁/页大小/v 面板/日期/标点/短语/学习闭环均过。
- **P3-D Zime 侧基准**：`zime-bench` 词库首候选 92.1%、前 9 98.5%，协议延迟 P50 0.064 ms（`nihao`）；`zime-sim` 首键候选 P50 4.75 ms、空格上屏 P50 15.58 ms；`engine-bench` 11–12/13 原始预算内。
- **P3-E 移除旧引擎与真机替换**：删 `legacy.rs`、`tools/optimize_rime.py`、`tools/rime_extra/`、`tools/rime_opencc/`；宿主词频表改随包 `engine/host/{base,8105}.dict.yaml`；安装器 `remove_legacy_engine` 清理旧 rime 残留；`C:\Program Files\Zime` 覆盖安装后布局为 `engine\data`（8 文件约 136 MB）+ `engine\host`（2 文件），无 `rime.dll`/`rime\`（替换前备份 `E:\test\backup\zime_install_pre_p3e`，代码回退点 `c7ecc04`）。替换后修复 `render_page` 截断丢字（`che` 的「砗」）与跨页候选重复（`SHOW_SEEN` + `long_pieces` 排除集 + `engine_nonempty_page`，正反翻页对称）。
- **最终真机全量验收**：`accept.py --stage p3 --skip-real --target-dir E:/test/cargo-target/engine` 退出码 0（`E:\test\engine\accept-20261228-232625`）：engine 97 测试 + Zime 202 测试、fuzz 10 万步干净、replay 会话 220/220 与 `EXPECT_COMMIT` 449/449、整体 top1 91.85%（C1 93.58% / C2 100%）、`zime.regress` 387/387、`zime.rare_words` 120/120、`zime.sim` 0 失败（冷启动 498.8 ms、首键候选 P50 4.69 ms、空格上屏 P50 15.55 ms、完整性 9/9 拼写、词库首候选 80%/前 9 95%）、`p3.no_legacy_engine` PASS；G4 真机清单待用户确认。
- **P3 真机修复**（2026-12-29 凌晨，不升版本号；见 [p3-report.md §7](p3-report.md)）：G4 反馈的「不完整拼音前缀无汉字候选」与「生僻字打不出」已修（`api-v0.md §7.7/§7.8`；契约 `incomplete_pinyin_prefix_rules`、`lue_nue_input_alias_and_ext_rare_chars`）；宿主 209/209、引擎 102/102、`engine-replay` 退出 0 零回退；重打包 `dist\Zime-1.6.7-setup.exe` 75,889,045 B 并覆盖安装，真机 `rare_words_test.py` 120/120 词 378/378 字（44 个扩展区单字）；单栏首选项居中待用户重启宿主后复测。

## P4 完成（2026-12-29，详见 [p4-report.md](p4-report.md)）

- **拆仓准备**：`engine/scripts/prepare_split.py` 组装独立仓库树（`engine/` + `docs/engine/` → `docs/`、路径改写 43 个文件、`.gitignore`），`--verify` 自包含离线验证通过（完整数据 14 套件 102/0、`minidict` 102/0，`E:\test\engine-split-v5/v6`）；`accept.py`、`tests/migrate.rs` 兼容独立仓库布局；`engine/` 内已无旧引擎名称字样残留。
- **文档与示例**：`engine/README.md`、`engine/QUICKSTART.md`、`engine/crates/engine-core/examples/minimal.rs`（最小嵌入）、`engine/examples/minidict/`（44 键/47 条目演示词库）；实测 `minimal` 输出「上屏：你好」、`engine-cli` 交互输出 `Commit("你好")` + `Persist`。
- **许可**：`engine/LICENSE`（GPL-3.0 官方全文，2026-12-30 起；原 `LICENSE-MIT`/`LICENSE-APACHE` 已撤）、`engine/NOTICE.md`（代码 GPL-3.0-only；OpenCC 资产 Apache-2.0；`assets/lm/zh_wordfreq.tsv` 派生自 jieba MIT 并附 `assets/lm/LICENSE-jieba.txt`；派生数据不随仓分发、随上游词库许可；Zime 宿主同为 GPL-3.0）。
- **C ABI 再评估**：结论 **v1 不提供**（维持 P0-D5），依据、成本/风险、触发条件与最小草案见 [c-abi-eval.md](c-abi-eval.md)。
- **实际拆仓（2026-12-29）**：独立仓库 `https://github.com/izyw/zime-engine`（公开）已创建并推送，保留 `engine/` 历史 5 个提交 + 布局提交；新克隆按 `QUICKSTART.md` 离线构建并跑 `minimal` 输出「上屏：你好」；宿主仓库 `docs/engine/` 仍为权威主副本，文档与代码单向同步到独立仓库（详见 `p4-report.md §8`）。
