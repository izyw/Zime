# P3 接入报告：Zime 宿主切换、影子运行与无 librime 收口

> 状态：进行中（2026-12-28）。P3-A 宿主原生适配层、P3-B 后端切换/影子运行、P3-C 协议与功能验证、P3-D 默认切换与 Zime 侧基准已完成；剩余 P3-E 移除旧引擎与真机替换安装见 §6。
> 关联：`design.md §12`、`acceptance.md §6/§9`、`api-v0.md`、`p2-report.md`。

## 1. 宿主原生适配层（P3-A）

新引擎作为 `zime-server` 内部依赖（`crates/zime-server/Cargo.toml` 依赖 `engine-core` 路径 crate），
适配层在 `crates/zime-server/src/native.rs`（由 `main.rs` 的 `Backend::Native` 调用），把引擎事件流包装成与旧适配层同形的
`Candidates` / `candidates / flip / commit_ex / commit_quiet / punct / set_option ...` 接口：

| 宿主行为 | 新引擎口径 |
|---|---|
| 候选查询 `candidates(spelling)` | 按公共前缀增量退格/追加喂给 `Session::step`，取当前页展开成宿主显示页 |
| 翻页 `flip` / 页面缓存 | `Event::Page { delta }`；`page_map` 保存显示项 → 引擎候选下标 |
| 选词上屏 / 部分提交 | `Event::Select`；`Effect::Commit` 上屏、剩余预编辑留在会话；`Effect::Persist` 写学习日志 |
| 学习开关 `learn` | 不学词时临时 `OptionChange::Learn(false)` 再恢复，仍返回同样的文本/剩余拼写 |
| 方案切换 | 宿主 4 方案映射：`rime_ice→pinyin.full`、`double_pinyin→pinyin.double.ziran`、`double_pinyin_mspy→pinyin.double.ms`、`double_pinyin_flypy→pinyin.double.xiaohe` |
| 模糊音 / 页大小 / 简繁 / emoji | `SessionOptions` 与 `OptionChange` 热更新 |
| 英文模式 `ascii_mode` | 适配层特例：候选=单个小写键串回显，提交=小写键串（全角由宿主 `commit_text_fullwidth` 处理），切换时清空会话 |
| 标点 | 引擎 `punct()` 查方案标点表；与旧口径一致只返回单字符（成对补全/居中留给宿主 `sym_mid`） |
| 用户层 | `UserOverlay` 快照 `<user_dir>/user.tsv` + 学习日志 `<user_dir>/user.log`（超 2048 行压缩）；`<user_dir>=%LOCALAPPDATA%\Zime\user`（`ZIME_USER_DIR` 可覆盖） |
| 同步 | 本地快照 + 同步目录 `<sync>/<installation_id>/<dict>.user.tsv` 合并（`<dict>` 为引擎方案 id 如 `pinyin.full`），默认同步目录 `%LOCALAPPDATA%\Zime\sync` |

**与旧宿主界面口径对齐的两个关键设计**：

1. **符号由宿主注入**：`SessionOptions.symbols`（默认 `true`，见 `api-v0.md`）在 `native.rs` 设为 `false`，引擎只出词典/用户/日期/英文等候选；
   宿主沿用现有符号表（与引擎 `symbols.tsv` 同源 49 组）按首页规则在字词槽位排满后追加（`EXTRA_SYM_ON_HOME=2`），
   避免符号候选在引擎流内按 18×SCALE 抢占首页词条导致旧断言「前四位都是汉字/汉字之后补符号」失效。
   其中「肆/亖」等同时是词典词的符号不占用补位名额（`page_items` 的 `added` 只统计非汉字符号）。
2. **Emoji 展示项拆分**：引擎 `emoji=true` 会把词条变形成「词 + 空格 + emoji」单个候选；旧界面把表情当独立候选项展示。
   适配层 `render_page`/`split_emoji_candidate` 把这种候选拆成「词」与若干独立表情项（共享同一引擎下标），
   显示页长度 ≤ `page_size`；选词只上屏原词、选表情只上屏表情且不触发学习（临时关闭 `Learn`，`Persist` 不入用户层）。
3. **短语代码兜底**：引擎不接受含数字的拼写（`on_text` 只收 ASCII 字母/`'`/`;`），自定义短语代码如 `zzphrt6` 走宿主演示兜底分支；
   `engine_candidates` 兜底分支同样注入置顶/自定义/短语并写 `LAST_PAGE/LAST_ITEMS`，保证 `CAND`/`COMMIT` 能命中短语（大小写不敏感由 `inject_words`/`phrase_resolve_by_code` 处理）。

## 2. 后端切换与影子运行（P3-B）

### 2.1 环境变量

| 变量 | 取值 | 含义 |
|---|---|---|
| `ZIME_ENGINE_BACKEND` | 未设 / `native`（默认） | 新引擎直接出候选并上屏 |
| | `legacy` / `old` / `0` | 回退旧宿主适配层（需要安装/构建目录带 `rime.dll` 与 `rime\shared`） |
| | `shadow` | 影子运行：旧宿主照常出候选并上屏，新引擎旁路用同一拼写独立求候选，仅统计/记差异日志 |
| `ZIME_ENGINE_DATA` | 目录 | 引擎编译产物目录；未设时默认 `<exe>\engine\data` |
| `ZIME_USER_DIR` | 目录 | 新引擎用户层目录；未设时默认 `%LOCALAPPDATA%\Zime\user` |
| `ZIME_RIME_USER` | 目录 | 旧适配层/影子模式下旧引擎用户目录覆盖（仅迁移期保留，P3-E 删除） |
| `ZIME_DATA_DIR` | 目录 | 与设置/注册模块共用的数据根覆盖（测试隔离用） |

### 2.2 影子运行协议与日志

- 影子模式启动日志：`shadow: 影子会话就绪 schema=... data=...（上屏仍由旧宿主决定）`；与旧后端加载日志并存。
- 每次 `CAND` 在 `engine_candidates` 算出旧引擎结果后调用 `shadow_compare(eff, queried)`：
  新引擎旁路会话对同一拼写求首页候选（只读用户层，不学习、不上屏）；
  逐条累计 `total / top1_same / native_top1_in_active（旧首页前 9 含新首项） / active_top1_in_native（新首页前 9 含旧首项） / active_empty / native_empty / diffs`。
- 差异日志最多记前 300 条：`shadow: diff sp=<拼写> active_top1=<旧首项> native_top1=<新首项>`；每 100 条查询输出一行 `shadow: summary ...`。
- 协议命令 `SHADOWSTAT` → `OK shadow enabled=<0|1> total=<n> top1_same=<n> native_in_active=<n> active_in_native=<n> active_empty=<n> native_empty=<n> diffs=<n>`（未启用影子模式各项为 0）。

### 2.3 影子实测（2026-12-28，隔离环境，真实配置种子 `emoji=1 page=7 fuzzy=en=eng,in=ing`）

- **影子模式内跑 `docs/engine/cases/query.tsv` 的 400 条抽样全拼查询**（`p3_shadow_run.py`，构建版 exe + 旁挂旧版安装目录的 `rime.dll/rime`）：
  `total=399`、`top1_same=312`（78.2%）、`native_top1_in_active=341`（85.5%）、`active_top1_in_native=329`（82.5%）、
  `active_empty=18`、`native_empty=19`、`diffs=87`；查询 400 条耗时 4.06 s（含两侧各一次求候选）。
- **离线逐条对照 400 条**（分别以旧后端/新后端整轮抓首页候选）：旧 9.16 s vs 新 1.03 s（约 8.9×，含协议与进程内候选生成）；
  `top1_same=322/400`（80.5%）、新首项落在旧首页前 7 为 `355/400`（88.8%）、完整首页列表完全一致 54/400。
- 典型差异（只作诊断，按 `P0-D2` 不要求逐条一致）：
  - 排序次序差：`jingli` 旧 `['经理','经历','精力']` / 新 `['经历','经理','精力']`；
  - 长成语/惯用语：`tashiwodepengyou` 旧 `['她是我的朋友', ...]` / 新 `['他是我的朋友', '她是我的朋友', ...]`；
  - 单字/生僻组合排序：`shenzen` 旧 `['神怎','神','深']` / 新 `['神','深','生']`；`xianzhai` 旧 `['先摘', ...]` / 新 `['西安', '先', ...]`；
  - 用户层差异：影子/离线环境旧引擎侧用户词库与引擎侧 `user.tsv` 相互独立，旧引擎已学词不会出现在新引擎侧；
  - 新首项落在旧首页前 7 的比例（88.8%）说明绝大多数差异只是同页内次序不同；质量以 P2 对拍门禁为准
    （`engine-replay` 整体 top1 94.09%（同批 203）、C1 93.58%、C5 96/96、会话 220/220、`require` 违规 0）。

## 3. Zime 侧验证（P3-C）

隔离环境（`p3_run.py` 造完整虚拟 `LOCALAPPDATA`，复制真实 `config.ini` 种子，`ZIME_ENGINE_BACKEND=native`、`ZIME_ENGINE_DATA=E:\test\engine\data`、`ZIME_USER_DIR=<appdata>\Zime\user`）下：

- `tools/regress.py --no-ui` 全量通过（结果见 §3.1 实测记录）。
- 专项修复（P3-A 后半段）：
  - 符号/Emoji：`weixiao/xiao/hao/a/si/shi/yinhao` 首页词条数与尾部符号/表情结构对齐旧后端（`emoji=0` 过滤表情、`emoji=1` 追加）；
  - 英文/全角：`SET ascii 1` 后 `CAND abc/ABC → ['abc']`、`COMMIT abc 0 → abc`、`SET full 1` → `ａｂｃ`、`SET full 0` → `abc`；
  - 短语：`ZPHRASE ADD` 后 `CAND zzphrt6/ZZPHRT6` 首页首项为短语文本；
  - 词库/同步：`DICTINFO main=<主词典词条数> user=<用户词条数> ... dict=<引擎方案 id>`、`DICTWORDS/DICTDEL/DICTEXPORT/DICTIMPORT/DICTCLEAR/DICTSYNC` 走 `Native` 用户层；
    路径为 `%LOCALAPPDATA%\Zime\user`、同步 `%LOCALAPPDATA%\Zime\sync`、快照 `<dict>.user.tsv`；
    `tools/regress.py` 词库段路径/快照/学习开关断言已按新口径适配（旧口径 `rime_ice`、`rime\user`、`rime_ice.userdb.txt`、`enable_user_dict` build yaml 仅在 legacy 后端需要，native 下跳过）。

### 3.1 实测记录（2026-12-28 native 最终一轮）

- `tools/regress.py --no-ui`（隔离 `E:\test\scratch\p3_regress_native_final`，真实配置种子）：
  **386 项 PASS / 0 FAIL**（段：proto/barhide/set/phrase/cfg/fuzzy/hotkey/check/voice/dict；含词库 65 项与主词典 1,886,090 条、同步/快照/导入导出/清空闭环）。
- 引擎侧 `cargo test --release --workspace`（`engine/`）：全部通过（含 50 单测 + 20 契约 + compiler 16 + testkit/replay/pipe_replay 等）。
- 宿主侧 `cargo test --release --workspace`：141 项全部通过（`SessionOptions.symbols` 新增字段未破坏任何测试）。

## 4. 扩展功能验证（P3-C，隔离 native）

自写探针（`p3_c_probe.py`，只走协议）：**34/34 PASS**，覆盖：
- 四方案：`rime_ice/nihao`、`double_pinyin/nihk`、`double_pinyin_mspy/nihk`、`double_pinyin_flypy/nihc` 首项均为 `你好`；
- `emoji=0` `weixiao` 无表情、`emoji=1` 出现独立表情项且首项仍为 `微笑`；
- `trad=1` `zhongguo`→`中國`、`trad=0` 恢复 `中国`；
- `fuzzy en=eng` 生效（`shenzen` 出候选）；`page=5` 首页 ≤5（+符号位）且 `CONF page` 同步；
- `v` 分类面板与 `vfh` 分类内页均有候选；日期 `rq`/`sj` 候选形如 `YYYY-MM-DD`/`HH:MM`；
- `PUNCT 44` → 中文逗号；`si` 首页含 `④`；`ok` 含 `OK`；
- 自定义短语 `zzp3c7`（含数字，走宿主兜底注入）`CAND` 大小写均首页首项为短语文本；
- 长句 `nihaoshijie` 出整句 `你好世界`；
- 学习闭环：`learn=1` 选 `nihao` 后 `DICTSYNC` 用户词条 +1、`DICTWORDS` 含 `你好`/`ni hao`/次数；`learn=0` 选词不新增。

## 5. Zime 侧基准（P3-D，native 隔离）

| 工具 | 结果 | 说明 |
|---|---|---|
| `zime-bench --trials 100 --md` | 词库强度首候选 **187/203（92.1%）**、前 9 **200/203（98.5%）**；四方案首候选 28/29（全拼）/27/29（双拼×3）；协议延迟 P50：`nihao` 0.064 ms、`jintiantianqihenhao` 0.182 ms、COMMIT 0.535 ms；压力循环 1500 轮 **1.09 s**（旧后端同机 2.22 s）；报告 `[FAIL]` 仅 1 项：压力循环 750 次失败——旧后端同跑亦为 750（基准脚本在单页词上翻下一页取不到结果，既有缺陷非本次回归） | `E:\test\scratch\p3_zime_bench_native.md`；旧后端对照 `p3_zime_bench_legacy.md` |
| `zime-sim --bench --md` | 逐键/上屏延迟：首键候选可见 P50 **4.75 ms**（基线 4.66）、后续键更新 P50 8.82 ms（基线 7.36）、空格上屏 P50 15.58 ms（基线 11.87）；整句上屏 36/36、快速连打 16/16、长文 24/24、词库首候选 17/20 前 9 20/20；完整性 nihao/shijie/zhongguo `dup=true` 与旧基线完全一致（既有长句补充页重叠问题）；冷启动 FAIL 为隔离环境伪差（探针自动拉起的是安装目录旧 exe，读不到隔离配置/引擎数据，非 native 引擎问题；替换安装后需复测） | `E:\test\scratch\p3_zime_sim_native.md` |
| `tools/rare_words_test.py --no-restart` | **120/120 词、378/378 字**逐字上屏成功（100%），平均翻页 5.9 页/字、最深第 19 页 | `E:\test\scratch\p3_rare_native.log` |
| `cargo test --release --workspace`（宿主） | 141 项全过 | — |
| `cargo test --release --workspace`（`engine/`） | 全部通过（50 单测 + 20 契约 + compiler 16 + testkit/replay/pipe_replay） | — |

## 6. 待办（P3-E）

1. 移除旧引擎：删 `crates/zime-server/src/legacy.rs`、`mod legacy`、旧初始化分支与 `rime` 环境变量、
   `tools/optimize_rime.py`、`tools/rime_extra/`、影子模式临时钩子；收起 `rime/` 数据依赖（宿主 `correct.rs` 词频源改为随包 `engine/host`）。
2. `tools/pack.py` 打包 `engine/data`（manifest + 各 bin + lex）；真机 `C:\Program Files\Zime` 替换安装与回退验证。
3. `accept.py --stage p3`（含无残留检查）；`CHANGELOG.md`；`docs/engine/` 旧引擎字样清理；`memory/` 记录并提交。
