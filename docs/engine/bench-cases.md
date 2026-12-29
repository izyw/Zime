# 基准与对拍用例清单

> 状态：P2 收尾（2026-12-28）；P3 真机修复（2026-12-29）同步不完整拼音前缀语义进 C6（`shejih`/`zhuangtail`/`kaixinn` 关闭纠错仍出前缀 设计/状态/开心，`baiidu`/`beijign` 仍空页）、C16（多字符键不得出 punct 项）与会话脚本 `s03_backspace`/`s04_delete_forward_cursor`/`c14_14_backspace_separator_sequence`（`nih`/`niho`/`ni'h` 页出 你会/你回/你还、霓虹/你/尼），**条数不变**：查询用例 **1544 条**入 `query.tsv` = C1 265 + C2 131 + C3 101 + C4 57 + C5 96 + C6 76 + C7 252 + C8 136 + C9 100 + C10 136 + C11 43 + C12 18 + C15 33 + C16 100（全部由 `cases/gen/*.py` 可复现；`expect` 支持 `!词` 负向项，含 `|` 或空白串的期望在 TSV 留空、精确文本由生成器实跑断言）；会话脚本 **220 条**落 `session/` = 旧 25 条 s01–s25 + C13 22 条（4 fixture）+ C8 逐字选 120 条 + C14 状态机 53 条（c14_01–c14_53）；配套：[acceptance.md](acceptance.md)（门槛与脚本规格）、[api-v0.md](api-v0.md)（事件与输出）
> 位置：`docs/engine/cases/`；旧版结果基线：`docs/engine/baseline/quality-v1.6.7.json`。
> 来源限制：全部用例由词库、公开规则表与固定构造语料生成，**不含真实用户输入日志**（隐私红线）。

## 1. 目录与文件格式

```
docs/engine/cases/
  query.tsv              # 查询类：一次输入 → 候选流快照（主要质量指标）
  session/               # 会话脚本：事件序列 → 提交/页/状态断言
    s01_partial_commit.zscript …
  fixtures/              # 隔离用户词/短语/旧 userdb 快照样本（迁移与学习用例）
  waivers.tsv            # 经用户确认的豁免（不参与门槛统计）
```

### 1.1 `query.tsv`（UTF-8，无 BOM，`#` 开头为注释，制表符分隔，字段内不得含 Tab/换行；P2 起 `expect` 支持 `!词` 负向项）

```
id	cat	schema	options	input	expect	require	note
```
| 字段 | 说明 |
|---|---|
| `id` | `q-<类别>-<序号>`，如 `q-c1-0001`；稳定不复用 |
| `cat` | `C1`…`C16` |
| `schema` | `pinyin.full` / `pinyin.double.ziran` / `pinyin.double.ms` / `pinyin.double.xiaohe` |
| `options` | `default` 或分号分隔 `key=val`：`fuzzy=zh-z,ch-c,sh-s,n-l,f-h,an-ang,en-eng,in-ing`、`traditional=1`、`emoji=1`、`abbrev=0`、`correction=0`、`learn=0`、`show_raw=1`、`page=7`；上下文项 `now=YYYY-MM-DDTHH:MM[:SS]`、`tz=±HH:MM\|Z`（默认 `+08:00`，仅影响 `dt`/`ts`）；可只列非默认项 |
| `input` | 原始键串（全拼方案为全拼，双拼方案为对应双拼键；不含空格；音节分隔可用 `'`） |
| `expect` | 期望文本；多个可接受结果用 `\|` 分隔；为空表示无人工期望（仅作与旧版的差异诊断，不计入门槛）。**P2 扩展**：以 `!` 开头的项为负向期望（如 `!苹果`），表示该词不得出现在被测范围（`top1` 看第 1 项、`top7` 看前 7 项）内；可与正向项混用（须同时满足：正向命中且不踩禁止词）；全部为负向项时“命中”= 该范围不出现任何禁止词（用于模糊关闭/纠错负例） |
| `require` | `top1` 或 `top7`（默认 `top7`）；指标仍同时统计首候选与前 7；`require_violation` 即按此判定“带期望但未达标”（P2 起新版须 0 条） |
| `note` | 说明（可空） |

示例：
```
q-c1-0001	C1	pinyin.full	default	nihao	你好		基础词
q-c5-0001	C5	pinyin.full	fuzzy=zh-z	zongguo	中国	top1	模糊 zh-z 开：zhong→zong
q-c5-0096	C5	pinyin.full	default	pinguo	!苹果	top1	模糊 in-ing 关：不得命中
q-c10-0001	C10	pinyin.full	default	si	④	top1	精确符号码（默认过滤表情项）
q-c7-0001	C7	pinyin.double.xiaohe	default	ul	双		shuang→ul
```

### 1.2 会话脚本 `.zscript`（每行一条指令，`#` 注释；Tab/空格分隔）

```
# id: s01-partial-commit
# schema: pinyin.full
# options: page=7
# user: clean               # clean | fixture:<文件名> | tsv:<文件名>（TSV v1 用户层导入，见 api-v0.md §7.5）
T nihao
ASSERT_PAGE 你好|拟好|你
S 0
EXPECT_COMMIT 你好
ASSERT_IDLE
T shijie
P +1
ASSERT_PAGE ...
C
EXPECT_COMMIT 世界
ASSERT_IDLE
```

指令集：
| 指令 | 含义（对应 `Event`/API） |
|---|---|
| `T <text>` | `Event::Text` |
| `B` / `DEL` | Backspace / DeleteForward |
| `S <i>` | Select 当前页第 i 项 |
| `P <+1\|-1\|n>` | Page 翻页 |
| `M <±n> c\|s` | MoveCursor 按字符 / 按音节 |
| `ENTER` / `RAW` / `ESC` | `Commit` / `CommitRaw` / `Cancel` |
| `OPT <key>=<val> [<key>=<val>…]` | `Session::set_option` 一次多项；`schema` 变更只能写在头部 |
| `CTX now=<YYYY-MM-DDTHH:MM[:SS]> [tz=±HH:MM\|Z]` | 注入 `ExternalContext`（日期用例必填；`tz` 默认 `+08:00`，只影响 `dt`/`ts`） |
| `ASSERT_PAGE <a\|b\|c>` | 当前页文本顺序完全等于；空页写 `-` |
| `ASSERT_SELECTED <i>` | 当前高亮项下标 |
| `ASSERT_IDLE` | `preedit=None`（无组字） |
| `ASSERT_COMPOSING` | 仍在组字 |
| `ASSERT_PREEDIT <raw>` | `preedit.raw` 相等（`cursor` 另有 `ASSERT_CURSOR <n>`） |
| `ASSERT_EFFECTS <none\|commit\|persist\|commit+persist>` | 本步 effects 类型集合 |
| `EXPECT_COMMIT <text>` | 本步（或下一连续步）必须出现该 `Commit.text`，顺序匹配；多条按序；支持转义 `\n` `\t` `\r` `\\`（其余反斜杠序列原样） |
| `PIN <i>` / `ERASE <i>` | 置顶/取消置顶、删除当前页第 i 项（`Session::pin_candidate`/`erase_candidate`；越界/空页/短语项为 Noop） |
| `PHRASE <code> <text>` | 添加自定义短语（`Session::add_phrase`；正文到行尾，空格保留，`\n` 支持字面与真实换行） |
| `CLEAR learned\|pinned\|erased\|phrases\|all` | 清空用户层指定类别（`Session::clear_user`；别名 `learn/pins/pin/phrase`） |
| `IMPORT <file>` | 从 fixture 导入 TSV v1 用户层（`Session::import_user_tsv`） |
| `ASSERT_EXPORT <file>` | 断言 `Session::export_user_tsv()` 与期望文件逐字节一致 |

执行器（`engine-testkit`）解析脚本、构造 `Session`（按 `user` 加载 fixture / TSV 或空），逐步断言；首个失败步输出行号、实际 `StepOutput` 摘要与期望，便于定位。`IMPORT`/`ASSERT_EXPORT` 的文件名按「脚本所在目录 → `fixtures/` → `../fixtures/`」顺序解析。

### 1.3 `waivers.tsv`
```
id	reason	approved_by	date
```
豁免只针对“旧版本身错误/新引擎有意改进且用户认可”的用例（例如旧版排序明显不当），逐条附对比证据；每季度复核一次。

## 2. 类别清单（首批目标量）

| 类别 | 内容 | 目标条数 | 种子来源 | 期望/指标 | 阶段 |
|---|---|---:|---|---|---|
| C1 基础词与短语 | 常用词、成语、短语、人名地名 | ≥250 | `zime-bench` `DICT_CASES` 203 条 + 词库常用表补充 | 人工期望；首候选/前 7 | P1/P2（已完成 265 条 = P0 种子 191 + `gen_c1_cases.py` 扩充 74：成语/四字短语 30、科技/常用短语 20、地名/景点 16、人名/称呼 8；`require=top7`） |
| C2 整句/长句 | 4–20 音节整句、多词拼接 | ≥120 | 现有整句用例 + 从常用词表构造（人工抽检） | 整句首候选等于期望；另计首词命中 | P1/P2（已完成 131 条 = P0 种子 12 + `gen_c2_cases.py` 扩充 119：4–6 音节 55、7–11 音节 50、12–20 音节 10，全部 `require=top1`） |
| C3 歧义切分 | `xian`/`fangan`/`changan`/`piao`/`jianshe` 等 | ≥60 | 文献常见歧义表 + 词库多音切分 | 人工期望 | P1/P2（已完成 101 条：`gen_c3_cases.py` 覆盖 28 组双音节 vs 单音节/跨词切分、`'` 分隔消歧与长串对照；`require=top1` 37 条、`top7` 64 条） |
| C4 简拼 | 首字母缩写、双音节缩写、长词优先 | ≥40 | 从 C1 生成 + rime-ice 简拼习惯样例 | 人工期望 | P2（已完成 57 条：每音节首字母、`zh/ch/sh` 合并/拆分、长串唯一命中、英文/符号/全拼优先与负例、`abbrev=0` 开关、简繁/Emoji 叠加、双拼三方案兜底） |
| C5 模糊音 | 8 组 × 开/关、双向（声母/韵母） | ≥60 | 由 C1 词表按规则替换生成 | 开启模糊时命中；关闭时不应错配（负例） | P2（已完成 96 条 = 8 组 × 8 正例 + 4 负例；`gen_fuzzy_cases.py`） |
| C6 纠错 | `baiidu`/`badiu`→百度 等 + 负例 | ≥50 | 现 `correct.rs` 用例 + 手补 | 人工期望；不得压过正常输入（负例 top1 不得是纠错词） | P2（已完成 76 条：去冗 20、换位/删字母 13、合法拼音不改写负例 14、优先级 11、`correction=0` 7、双拼三方案 9、简繁叠加 2；P3 起 `correction=0` 仅对非前缀形状手误输入（`baiidu`/`beijign`）为空页，`shejih`/`zhuangtail`/`kaixinn` 属不完整前缀分支不依赖纠错开关） |
| C7 双拼 | 三方案各 ≥80：常用词/整句/零声母/`ü`/简拼 | ≥240 | 由 C1/C2 按各方案键位表编码（编码器独立实现并抽查官方键位） | 人工期望；`require=top1` 占比 ≥60% | P2（已完成 252 条 = 自然码/微软/小鹤各 84：常用词 46 + 整句 16 + 零声母 8 + `ü` 8 + 简拼兜底 4 + 其余人工补例；独立编码器 `shuangpin_codec.py` 直接解析 rime `speller/algebra` 并附三方案人工键位抽查表；`require=top1` 234/252 = 92.9%） |
| C8 生僻字/单字 | 逐字选、同音单字、罕见字 | ≥40 脚本 + 120 词 | `rare_words_test.py`（120 词 378 字）+ 会话脚本 | 会话脚本全过；查询首候选 | P2（已完成 136 查询 + 120 脚本：`gen_c8_cases.py` 复现 120 词 / 378 字 + 16 同音单字，`require=top1`；逐字选 `learn=0`、翻页 + `S` 选字、断言剩余预编辑与 `EXPECT_COMMIT`；`'` 分隔消歧；C8 top1 136/136） |
| C9 英文/中英混输 | `github`、`ok`、`iphone`、混合句 | ≥40 | 现有 `melt_eng`/`cn_en` 词表与人工 | 人工期望 | P2（已完成 100 条：英文精确/多文本权重/前缀补全/中文优先与英文入流/全拼混输短语/三方案双拼混输） |
| C10 符号与 Emoji | 49 组精确符号码 + Emoji（ZWJ/键帽/变体）+ v 面板数据 | ≥80 | 引擎资产 `symbols.tsv`（49 组 / 227 候选，自宿主 `symbols.rs` 迁入）+ `symbols_v.yaml`（264 类 / 4826 条目）+ `opencc/emoji.txt`（4857 条） | 指定项在前 7；`emoji=1` 时表情项与词条附带表情命中、默认过滤表情项；数据完整性断言（分类 264、条目 4826、Emoji 4857） | P2（已完成 136 条） |
| C11 简繁 | 词/句简转繁，英文与符号不动 | ≥30 | C1/C2 转换生成 | 人工期望（每条附转换表来源） | P2（已完成 43 条：整词/短语最长匹配、整句、非中文不动与中英混输、Emoji+简繁、双拼三方案） |
| C12 日期 | rq/sj/rqzh/dt/xq/ts 等 | ≥8 | 固定 `CTX` | 精确文本 | P2（已完成 18 条：七触发词、多时段/周几与 `tz=Z`；`gen_c12_cases.py`） |
| C13 用户/置顶/短语 | 选词学习后前移、置顶、删除、TSV 导入导出、自定义短语展开 | ≥20 脚本 | 构造 fixture | 会话脚本断言 | P2（已完成 22 条：c13_01–c13_22 + 4 个 fixture：学习前移/置顶切换/短语压过词典/多行与占位符展开/标题截断/500 上限/墓碑与导入恢复/各类 CLEAR/TSV 往返与导出精确比对/越界 noop/简繁与短语） |
| C14 会话状态机 | 部分提交、退格、光标移动、翻页边界、取消、原样提交、page=3/5/7/9、溢出/补充项顺序 | ≥40 脚本 | 按现版行为录制 + 人工审视 | 脚本断言 | P1/P2（已完成 53 条 `c14_01–c14_53`：部分提交 8、退格/前删/光标 15、翻页与每页数 1/2/3/5/7/9/10 与边界 14、取消/原样提交 7、选项热更新与溢出/非法字符/引号/英文等 9；`gen_c14_scripts.py` 生成并实跑校验） |
| C15 鲁棒性 | 空、单字母、64+ 键、数字、`'` 分隔符、重复分隔符、非法字符、页越界、选越界 | ≥30 | 构造 | 不崩溃、无错状态、合理 Beep/Noop | P1/P2（已完成 33 条：空输入、单字母、64+ 键、数字、`'` 与重复分隔符、非法/中文/大小写混合、尾随数字等；有明确期望的 23 条、纯鲁棒性 10 条 expect 留空仅诊断；`gen_c15_cases.py`） |
| C16 标点 | 默认 `punct_map=91=「」;123=〔〕`、成对符号、全角、ASCII 标点、自定义映射 | ≥30 | 现 `punct` 回归 + 人工 | `punct()` 返回精确文本与 caret | P2（已完成 100 条：半角/全角表、`full_shape=1` 回落、`ascii_punct=1` 直通与优先、成对补全与 caret、多字符/未知键 None；`gen_c16_cases.py` 实跑核对 caret；期望为空白/含 `|` 的用例 TSV 留空、生成器内部精确断言；P3 起多字符键的「None」口径为候选流不得出 punct 项——`ab` 可出词典不完整前缀候选） |

合计首批：查询类 ≥ 1000 条 + 会话脚本 ≥ 100 条。之后每次线上候选类 bug 修复都追加一条用例（“修一个 bug，锁一条用例”）。

## 3. 指标定义与统计口径

| 指标 | 定义 |
|---|---|
| `top1_hit(cat)` | 流第 1 项 `text` 满足 `expect`（正向项任一命中且不踩 `!` 负向项；全为负向项时不踩任何禁止词）计命中；分母为该类带人工期望的用例数 |
| `top7_hit(cat)` | 流前 7 项满足 `expect`（正向项任一出现且不踩 `!` 负向项；全为负向项时前 7 项均非禁止词） |
| `sentence_exact(cat=C2)` | 流第 1 项 `text` 等于整句期望（整句一次上屏） |
| `require_violation` | 带人工期望但 `require` 未满足的用例数：`require=top1` 而 `top1_hit=false`，或 `require=top7` 而 `top7_hit=false`（P1 口径“新版 ≤ 旧基线”，**P2 起新版须为 0**） |
| `order_identical`（诊断） | 与旧版同 `page_size` 下流前 7 文本与顺序完全一致的比例（只报告） |
| `commit_match`（脚本） | 会话脚本中每个 `EXPECT_COMMIT` 与实际提交一致的步数 / 总步数（门槛为 100%） |
| 性能 | 见 acceptance.md §4（`engine-bench` 输出 P50/P90/P99/max、meta、预算判定） |

**基线采集注意**：旧版（现服务）通过管道 `CAND` 只返回当前页，取流前 7 需要连续 `CAND` + `FLIP`；`page_size=7` 时前 7 即首页，前 9 需要翻一页。基线以同一 `page_size` 对齐；旧版无法表达的选项组合（如模糊音+双拼某些组合）先在旧服务实测确认行为，再决定用例是否只看新版并人工标注。

## 4. 生成与审核流程

1. **种子整理**：把 `DICT_CASES`（203）、`regress.py` 中引擎相关项（从 407 项筛出输入/候选/翻页/用户词等，UI 项不进）、`rare_words_test.py`（120 词 378 字）、`correct.rs` 测试、`symbols` 组整理为 `query.tsv` 初稿。
2. **补充生成**：长句、模糊、双拼、简繁、标点由脚本按规则表生成；脚本随用例入库（`docs/engine/cases/gen/`），保证可复现；生成后人工抽检 ≥10% 且每类至少 10 条。
3. **旧版取期望对照**：对每条带期望用例跑旧版，记录基线；若旧版不命中或与人工期望冲突，标 `waiver` 或修正用例，逐条可追溯。
4. **双拼编码器校验**：编码器独立于主实现（Python 版，按公开键位表），另挑每个方案 ≥20 条与已知规范/输入法实际行为核对，防止“自证正确”。
5. **更新规则**：新增用例只追加不改旧 id；确需改期望值须 `git` 记录原因；语料基线版本随引擎数据版本记录（`DataVersion`），数据升级后全量重跑并审差异。

## 5. 语料规模与性能用例参数

`engine-bench` 的场景清单（`bench` 模式复用 `query.tsv` 的输入分布 + 构造长串）：
- B1 全拼短词（2–6 键，固定 P0 种子 `DICT_CASES` 的 C1 种子输入 100 条，不随语料扩充漂移）：测 `step(Text)` 逐键；
- B2 全拼长串（20–40 键，固定 P0 种子 C2 长句 12 条循环/拼接为 50 条长串）：测整串逐键含退格；
- B3 双拼短/长（C7 三方案各取该方案 2–8 键短词均匀抽样 ≤50 条，长串以抽样短词循环拼接 ≥20 键并截断 40 键；按各方案建会话）：测短词/长串逐键 Text（P99 预算分别沿用 `kernel_step.p99_ms` / `long_input_p99_ms`）；放在 B7 之后并使用**独立 `Workspace`**（测完即 `drop`），不把新增双拼语料触发的词典切页计入既有“基准后 PSS”门禁（延迟仍按内核步进预算判定）；
- B4 翻页/选中/提交（单页 7，翻到末页，Select 首/尾）；
- B5 选项热更新（`PageSize`、`Fuzzy`、`Traditional`、`Emoji` 各 200 次）；
- B6 会话创建（`Session::new` 500 次）+ 首次 `step` 100 次（冷会话）；
- B7 内存：加载后空闲 PSS、连续输入 1 万键后 PSS 增量、用户词 1 万条时 PSS 与单步 P99；
- B8 空闲：静置 30 s 的 CPU 时间与线程数（应≈0 增量）。

所有 B 场景的输入均来自语料文件（确定性），基准结果只保存统计量不含输入原文以外的新数据。
`--repeats N` 下每轮独立 `Workspace::open`（上一轮词典切页随 unmap 释放），且第 2 轮起先清空本进程工作集（Windows `EmptyWorkingSet`，非 Windows 空操作），避免跨轮词典切页残留计入本轮 PSS；B7 在入口处采“基准后 PSS”，随后创建 1 万用户词采 `mem_user10k`；B3 在 B7 之后用独立 Workspace 执行，不影响 B7 采样的两组内存数字。多轮结果按各分位数取中位数聚合后与冻结预算（1.2× 容差）判定。

## 6. 待办的语料盘点项（P0 执行）

- [x] 把 `DICT_CASES` 203 条导出为 `query.tsv`（C1 191 + C2 12，`cases/gen/import_dict_cases.py`），旧版结果已录 `baseline/quality-v1.6.7.json`（C1 首候选 176/191、前 7 191/191；C2 11/12）
- [ ] 从 `tools/regress.py` 筛出引擎相关用例映射到 C1/C10/C14/C16；
- [x] 把 `rare_words_test.py` 的 120 词 378 字导入 C8 并配套会话脚本（136 条查询 `q-c8-0001..0136` + 120 条逐字选脚本 `c8_001..c8_120`，`cases/gen/gen_c8_cases.py` 生成并实跑校验；`'` 分隔消歧；C8 top1 136/136、会话 167/167）；
- [x] `cases/gen/` 已建：`import_dict_cases.py`（`query.tsv` 203 条）、`gen_session_scripts.py`（25 条会话脚本 s01–s25 + `fixtures/user_basic.tsv`，2026-12-28 P1）、`gen_fuzzy_cases.py`（C5 模糊音：从 C1 逐音节替换生成候选并经 `engine-cli batch --max-page 1` 实跑筛选；2026-12-28 P2 首批 64 正例 + 32 负例 = 96 条，8 组各 8 正 + 4 负）；
- [x] C5 模糊音首批入库（96 条，`query.tsv` 299 条）：每组正例 `fuzzy=<组>` 期望原词 top1、负例 `default` 期望 `!原词`（不得命中）；`engine-replay` 已支持 `!词` 负向期望，`--stage p2` 对拍 C5 96/96、整体 top1 95.99%（287/299）；
- [x] C12 日期入库（18 条，`query.tsv` 317 条）：覆盖 `rq/sj/xq/dt/ts/rqzh/rqen` 七触发词、多时段/周几与 `tz=Z`；`engine-cli batch` 317 例 0 失败、C12 18/18 命中；`contract.rs::date_rules` 锁定七词精确文本与学习不产生 `Persist`；
- [x] C10 符号与 Emoji 入库（136 条，`query.tsv` 453 条）：49 组精确符号码各 2 条（默认过滤表情项 + `emoji=1` 全量首位）、19 个常用词的 `emoji=1` 附带变换与默认不带表情各 1 条；由 `cases/gen/gen_c10_cases.py` 生成并经 `engine-cli batch` 实跑 136/136 通过（`contract.rs::symbols_and_emoji_rules` 另断言 v 面板 264 类 / 4826 条目与分页）；note 取生成脚本内常量（候选首项由 `symbols.tsv` / `emoji.txt` 推出后实测），不改旧 id；
- [x] C9 英文与中英混输入库（100 条，`query.tsv` 553 条）：全拼英文精确 20（`ok`/`hello`/`github`/`iphone`/`macos`/`windows`/`go` 等无拼音切分键）、多文本权重与前缀补全 8（`iphone` 权重序、`ok→OKX/okay`、`github→GitHub Copilot`、`python→pythonic`、`macos→macOS Sequoia`、`app→apple`）、有拼音切分中文优先且英文入流 17（`women→我们` 且 `women` 第 3、`he→和`、`beijing→北京`、`can/min/run` 英文进前 7、`api→API`、`safari` 英文居首、`ppt→PPT`）、全拼混输短语 29（`xguang→X光`、`txu→T恤`、`dacall→打call`、`okma→OK吗/OK嘛`、`xiebug→写bug`、`holdzhu→hold住`、`citybucity→city不city` 等）、三方案双拼 26（自然码 `xxbug/holdvu/ipdivi`、微软 `qqhk→QQ号`/`okma→OK吗` 进前 7、小鹤 `xgl/xpbug/qqhc→QQ号` 进前 7 等）；由 `cases/gen/gen_c9_cases.py` 生成并经 `engine-cli batch` 实跑 100/100 通过；`contract.rs::english_and_mixed_input_rules` 锁定精确/前缀/沉底/混输分节与不学习，另同步 `date_rules`（`ts` 后随英文前缀 `tsunami`）与 `symbols_and_emoji_rules`（`ok` 首为英文 `OK`、`emoji=1` 时表情项仍在前）；
- [x] C11 简繁入库（43 条，`query.tsv` 596 条）：整词/短语最长匹配 15（`zhongguo→中國`、`toufa→頭髮`、`ganbei→乾杯`、`qianlong→乾隆`、`houmian→後面`、`diannao→電腦`、`shouji→手機`、`ruanjian→軟件`、`hanyu→漢語`、`shurufa→輸入法`、`meiyou→沒有`、`ganzao→乾燥`、`fajian→發件`、`lifa→理髮`(top7)、`nihao→你好`）、整句/常用词 8（`womenyiqiqugongyuanwan→我們一起去公園玩`、`zhonghuarenmingongheguo→中華人民共和國`、`women/nimen/tamen/xuexi/kaixin/gongzuo`）、非中文不动与中英混输 9（`ok→OK`、`hello`、`github→GitHub`、`si→④`、`xguang→X光`、`xiebug→寫bug`、`dacall→打call`、`upan→U盤`、`qqyouxiang→QQ郵箱`）、Emoji+简繁 4（`yifu→衣服 👔`、`kaixin→開心 😄`(top7)、`weixiao→微笑 😊`(top7)、`xinnian`）、双拼三方案 7（`vsgo→中國`、`xgd/xgl→X光`、`xxbug→寫bug`）；由 `cases/gen/gen_c11_cases.py` 生成并经 `engine-cli batch` 实跑 43/43 通过；`contract.rs::traditional_conversion_rules` 锁定转换、学习记简体、热更新、Emoji+简繁与三方案；`engine-replay` 对拍 C11 top1 93.02%（40/43）、top7 100%，整体 top1 93.12%（555/596）、会话 25/25、门禁全过；
- [x] C4 简拼入库（57 条，`query.tsv` 653 条）：每音节首字母缩写 29（`zg→这个` 且含 `中国`、`zhg→这个`、`bj→北京`、`shh→时候/上海`、`sx→实现`、`kx→科学/开心`、`xgd→下个单`、`zhrmghg→中华人民共和国` 唯一、`rmghg→人民共和国`、`wx→微信`、`hz→或者/杭州`、`tj→推荐/天津`、`qd→确定`、`jn→今年`、`zfb→支付宝`、`wsm→为什么`、`zm→怎么`、`zgrm→中国人民`、`njdx→南京电信`、`bzd→不知道`、`wmy→万美元`、`awsl→安慰失恋`、`rq→日期`（无时间上下文时简拼兜底普通词））、优先级与负例 8（`gz→Gzip` 且 `!广州`、`sh→she`、`ok→OK`、`si→④`、`zhongguo→中国`、`nihao→你好`、`z1` `!这个`）、`abbrev=0` 开关 7（`zg/zhg/bj/zhrmghg/shh/sx` 均不得命中、`zhongguo` 不受影响）、简繁/Emoji 叠加 5（`traditional=1 zg→這個/中國`、`zhrmghg→中華人民共和國`、`emoji=1 kx→开心 😄` 且 `科学` 仍首位）、双拼三方案 8（自然码 `zhg→这个`、`zhrmghg→中华人民共和国`、`zg→增` 且 `!这个`、`xgd→X光`；微软/小鹤 `zg→增`；小鹤 `zhrmghg→中华人民共和国`）；由 `cases/gen/gen_c4_cases.py` 生成并经 `engine-cli batch` 实跑 57/57 通过；`contract.rs::abbrev_candidates_rules` 锁定上述行为与学习记规范音节（`kx` 选 `开心` 记 `[kai, xin]`、再输入置顶为 `UserLearned`）、热更新 `OptionChange::Abbrev`；`engine-replay` 对拍 C4 top1 85.96%（49/57，未 top1 的 8 条为 `require=top7`/负例设计内）、top7 100%、`require` 违规 0，整体 top1 92.50%（604/653）vs 基线 92.12%、会话 25/25、EXPECT_COMMIT 20/20、门禁全过（既有 C1/C2/C5/C9/C10/C11/C12 数字与上一轮逐项一致）；
- [x] C6 纠错入库（76 条，`query.tsv` 729 条）：去冗 20（`baiidu/baiduu→百度`、`zhonggguo→中国`、`beijjing→北京`、`shoujjii→手机`、`shejjii→设计`、`renmmin→人民`、`kaixinn→开心`、`dajjia→大家`、`woshii→我是`、`gongzuuo→工作`、`laoshii→老师`、`shoouji→手机`、`shennme→什么`、`pengyouu→朋友`、`xuexii→学习`、`zaijiann→再见`、`zhuangtaii→状态`、`tamenn→他们`；含 `baiidu` 的 top7 候选流一致断言）、换位/删字母 13（`shejih→设计`、`zhuangtail→状态`、`beijign/beijigng→北京`、`nihkao→你好`、`xuexig→学习`、`laoshih→老师`、`zhonguguo→中国`、`shenem→什么`、`zaijjian→再见`、`zhonggguorenmin/zhongguorrenmin→中国人民`；含 `shejih` 的 top7 流断言）、合法拼音不改写负例 14（`jiucuo→纠错` 且 `!举措`、`caijian→裁剪`、`duicheng→堆成`、`shejigao→设计稿`、`faan→法案`、`benneng→本能`、`baidu`/`sheji`/`zhuangtai` 正常、`badiu→把` 且 `!百度`、`yinhao→“”`、`kuohao→（）`）、优先级 11（`zhg→这个` 且 `!设计`、`shh→时候`、`zhrmghg→中华人民共和国`、`hello/github/ok/dacall/xguang/si/rq` 均不被纠错抢走）、`correction=0` 7（`baiidu`/`beijign` 仍空页；`shejih`/`zhuangtail`/`kaixinn` 为不完整前缀、关闭纠错仍出 设计/状态/开心；`baidu→百度` 与 `zhg→这个` 不受影响）、双拼三方案 9（自然码/微软/小鹤 `baiidu`/`beijign` 均 `!百度`/`!北京`、`shejih` 空页（双拼不启用不完整前缀）、自然码 `zhuangtail` `!状态`、自然码 `vsgo→中国` 正常）、简繁叠加 2（`traditional=1 shejih→設計`、显式 `correction=1`）；由 `cases/gen/gen_c6_cases.py` 生成并经 `engine-cli batch` 实跑 76/76 通过；`contract.rs::correction_rules` 锁定去冗/换位/合法不改写/优先级/学习记纠正后读音（`shejih` 选 `设计` 记 `[she, ji]`、再输入置顶 `UserLearned`）/热更新 `OptionChange::Correction`/简繁叠加/`abbrev=false` 不影响/双拼三方案不启用；`engine-replay` 对拍 C6 top1 97.37%（74/76，未 top1 的 2 条为 `require=top7` 设计内）、top7 100%、`require` 违规 0，整体 top1 93.00%（678/729）vs 基线 92.12%、会话 25/25、EXPECT_COMMIT 20/20、门禁全过（既有类别逐项零回退）；
- [x] C13 用户/置顶/短语会话脚本入库（22 条，`session/` 共 47 条；`cases/gen/gen_c13_scripts.py` 生成，附 `fixtures/c13_user_full.tsv`、`c13_word_hello.tsv`、`c13_import_pin_phrase.tsv`、`c13_export_expected.tsv`）：`c13_01` 学习前移、`c13_02` 置顶/取消置顶切换、`c13_03` 短语+置顶+`PIN` 组合（置顶 > 短语 > 词典）、`c13_04` 短语压过词典并锁定 `commit` 效果、`c13_05` 多行短语上屏（`EXPECT_COMMIT` 转义）、`c13_06` `CTX now` 下滑占位符展开且标题截断为 25 字符、`c13_07` 无上下文占位符原样、`c13_08` 同码多条按插入序、`c13_09` 30 字首行截断、`c13_10` `learn=0` 短语仍可用、`c13_11` 拼音代码短语、`c13_12` 短语压过日期候选、`c13_13` `ERASE` 墓碑与新组字不复活、`c13_14` 删除后 `IMPORT` 恢复墓碑并置前学习、`c13_15` `IMPORT` 置顶+短语即时生效、`c13_16` `CLEAR phrases`、`c13_17` `CLEAR` 各类序列、`c13_18` `CLEAR erased`、`c13_19` `# user: tsv:` 加载含四类 fixture 并 `ASSERT_EXPORT` 逐字节一致、`c13_20` 学习+删除+置顶+短语后 `ASSERT_EXPORT` 精确比对、`c13_21` `PIN`/`ERASE` 越界 noop、`c13_22` `traditional=1` 不转换短语；`contract.rs::user_management_rules` 锁定四种覆盖层与 TSV 往返/坏行/上限/清空；`engine-replay` 对拍会话 47/47、commit 37/37、729 查询整体 top1 93.00%（678/729）、top7 100%，门禁全过（旧 25 脚本零回退）；
- [x] `cases/gen/` 已齐（P2 收尾）：`import_dict_cases.py`、`gen_session_scripts.py`、`gen_fuzzy_cases.py`、`gen_c1_cases.py`（C1 扩充 74）、`gen_c2_cases.py`（C2 扩充 119）、`gen_c3_cases.py`（C3 101）、`gen_c4_cases.py`（C4 57）、`gen_c6_cases.py`（C6 76）、`gen_c7_cases.py` + `shuangpin_codec.py`（C7 252 + 独立 Python 双拼编码器，直接解析 rime `speller/algebra` 并附三方案人工键位抽查表）、`gen_c8_cases.py`（C8 136 + 120 逐字选脚本）、`gen_c9_cases.py`、`gen_c10_cases.py`、`gen_c11_cases.py`、`gen_c12_cases.py`、`gen_c13_scripts.py`、`gen_c14_scripts.py`（C14 53）、`gen_c15_cases.py`（C15 33）、`gen_c16_cases.py`（C16 100，实跑核对 caret；空白/含 `|` 期望在 TSV 留空）、`gen_migrate_fixtures.py`；
- [x] 补 C3 歧义表的人工用例（101 条）；C15 鲁棒性 33 条（空态/单字母/64+ 键/数字/`'` 与重复分隔符/非法字符/大小写/尾随数字等，另有 s16–s20 会话覆盖）；C14 状态机 53 条脚本 `c14_01–c14_53`；
- [x] C1 扩至 265、C2 扩至 131、C3 101、C15 33、C7 252、C16 100、C14 53 脚本；`query.tsv` 共 1544 条、会话脚本 220 条（超首批目标 ≥1000 查询 + ≥60 脚本）；旧版基线仍为 203 条种子（`quality-v1.6.7.json`），新类别/扩充用例按“基线覆盖同批”口径比较整体、类别无基线时记未评估；
- [x] 运行旧版生成 `baseline/quality-v1.6.7.json` 并冻结（P0，203 条）；`DICT_CASES` 之外的“无人工期望”差异由 `diff-cases.tsv`（每条对拍输出）诊断；
- [x] `engine-replay` 整体门禁口径修正（P2 收尾）：`quality.overall.top1` 只在“基线覆盖的同一批用例”（新端有 expect 且旧快照该 id 有 expect）上比较 Δ≥0；全量整体 top1 仍输出到 `overall` 与 detail 作诊断（含基线未覆盖的新类别/扩充用例）；
- [x] `engine-bench` B3 双拼场景与内存口径（P2 收尾）：B3 实现并入门禁（`b3_short_p99_ms`/`b3_long_input_p99_ms`），B1/B2 固定 P0 种子输入（100/50），B3 放 B7 之后用独立 Workspace，每轮独立 Workspace + 轮间 `EmptyWorkingSet`；`--repeats 3 --gate` 全过（PSS 28.12 MB / 1 万词 30.70 MB，均在 1.2× 容差内；详见 `p2-report.md §7`）；
- [x] 排序调优（P2 收尾）：`EXACT_WORD_BONUS` 2–3 音节维持 3.5，新增 `EXACT_LONG_WORD_BONUS = 6.5`（仅 ≥4 音节整词精确命中，`EXACT_LONG_WORD_MIN_SYLLABLES = 4`）；C1 93.58%（248/265）、C5 96/96、会话 220/220、`require_violation` 0。
- [x] P3 真机修复同步用例（2026-12-29）：C6 `correction=0` 行改为「非前缀形状仍空页 / 不完整前缀仍出候选」（`baiidu`/`beijign` 空页，`shejih`/`zhuangtail`/`kaixinn` 关闭纠错仍出 设计/状态/开心）；C16 多字符键「None」口径改为「不得出 punct 项」（`ab` 可出词典前缀）；会话脚本 `s03_backspace`（`nih`）/`s04_delete_forward_cursor`（`niho`）/`c14_14_backspace_separator_sequence`（`ni'h`）期望改为新前缀语义；`gen_c6_cases.py`/`gen_c16_cases.py` 自检 76/76、100/100，`query.tsv` 仍 1544 条、会话 220 条；`engine-replay` 全绿（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、C6 97.37%、C16 100%、整体 top1 91.85%/同批 94.09%）。
- [x] 引擎增强五项后复测（2026-12-30，引擎 0.1.2 / 宿主 1.6.8）：语料无改动（`query.tsv` 1544 条、会话 220 条不变）；占位权重词条同码词频校准后 `shunqiziran→顺其自然`、`chuliqi→处理器` 2 条变好 0 条变差，整体 top1 **91.98%（1399/1521）**、top7 100%、C1 94.34%（250/265）、C2 100%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0；`engine-bench --gate --repeats 3` 退出码 0（PSS 25.61 MB 容差内、1 万词 28.47 MB）。
- [x] 日历与日期/时间多格式后复测（2026-12-30，引擎 0.1.3 / 宿主 1.6.9）：语料无改动（`query.tsv` 1544 条、会话 220 条不变）；`engine-replay` 退出 0——整体 top1 **92.04%（1400/1521）**、top7 100%、C1 **94.72%（251/265）**、C2 100%、C12 13/18（72.22%）、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0；`engine-bench --gate --repeats 3` 退出 0（B1 P50/P99 0.0224/0.2608 ms、B2 长串/退格 P99 0.3976/0.4083 ms、B3 短/长 0.1366/0.1084 ms、PSS 25.3983 MB 在 1.2× 容差内、1 万词 28.3983 MB）。
