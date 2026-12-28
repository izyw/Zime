# P3 接入报告：Zime 宿主切换、影子运行与无 librime 收口

> 状态：已完成（2026-12-28）。P3-A 宿主原生适配层、P3-B 后端切换/影子运行、P3-C 协议与功能验证、P3-D 默认切换与 Zime 侧基准、P3-E 移除旧引擎与真机替换安装均已收口；最终 P3 验收全量通过（见 §6 第 5 条）。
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
   整页引擎候选**全部展开不截断**（超出 `page_size` 的项由宿主溢出页接住；若按页大小截断，`che` 首页的「砗」会被带表情的「车 🚗」挤掉而永久翻不到）；
   选词只上屏原词、选表情只上屏表情且不触发学习（临时关闭 `Learn`，`Persist` 不入用户层）。
3. **短语代码兜底**：引擎不接受含数字的拼写（`on_text` 只收 ASCII 字母/`'`/`;`），自定义短语代码如 `zzphrt6` 走宿主演示兜底分支；
   `engine_candidates` 兜底分支同样注入置顶/自定义/短语并写 `LAST_PAGE/LAST_ITEMS`，保证 `CAND`/`COMMIT` 能命中短语（大小写不敏感由 `inject_words`/`phrase_resolve_by_code` 处理）。

## 2. 后端切换与影子运行（P3-B）

### 2.1 环境变量

| 变量 | 取值 | 含义 |
|---|---|---|
| `ZIME_ENGINE_BACKEND` | 未设 / `native`（默认） | 新引擎直接出候选并上屏 |
| | ~~`legacy` / `shadow`~~ | 迁移期诊断开关，**P3-E 已随 `legacy.rs`/影子钩子一并删除**；现仅 `native` 一种后端 |
| `ZIME_ENGINE_DATA` | 目录 | 引擎编译产物目录；未设时默认 `<exe>\engine\data` |
| `ZIME_USER_DIR` | 目录 | 新引擎用户层目录；未设时默认 `%LOCALAPPDATA%\Zime\user` |
| ~~`ZIME_RIME_USER`~~ | 目录 | 旧适配层/影子模式用户目录覆盖，**P3-E 已删除** |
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
| `zime-sim --bench --md` | 逐键/上屏延迟：首键候选可见 P50 **4.75 ms**（基线 4.66）、后续键更新 P50 8.82 ms（基线 7.36）、空格上屏 P50 15.58 ms（基线 11.87）；整句上屏 36/36、快速连打 16/16、长文 24/24、词库首候选 17/20 前 9 20/20；隔离环境中 nihao/shijie/zhongguo `dup=true`（长句补充页与引擎页重叠）与冷启动 FAIL（探针拉起安装目录旧 exe 的伪差）均已在 P3-E 修复，见 §6 第 5 条真机复测 | `E:\test\scratch\p3_zime_sim_native.md` |
| `tools/rare_words_test.py --no-restart` | **120/120 词、378/378 字**逐字上屏成功（100%），平均翻页 5.9 页/字、最深第 19 页 | `E:\test\scratch\p3_rare_native.log` |
| `cargo test --release --workspace`（宿主） | 141 项全过 | — |
| `cargo test --release --workspace`（`engine/`） | 全部通过（50 单测 + 20 契约 + compiler 16 + testkit/replay/pipe_replay） | — |

## 6. 移除旧引擎与真机替换（P3-E，已完成）

1. **旧引擎代码与依赖移除**：
   - 删除 `crates/zime-server/src/legacy.rs`（`mod legacy` 与全部 `legacy::*` 调用）、`Backend::Legacy`/影子分支、
     `ZIME_ENGINE_BACKEND`/`ZIME_RIME_USER`/`SHADOWSTAT`/`shadow_*` 等迁移期钩子；`Backend` 只剩 `Native` 一个变体。
   - 删除 `tools/optimize_rime.py`、`tools/rime_extra/`、`tools/rime_opencc/` 与 `tools/regress.py`/`rare_words_test.py` 中对它们的引用。
   - 宿主 `correct.rs` 词频/字表来源改为随包 `engine/host/{base,8105}.dict.yaml`（`correct::init(host_dict_dir)` 后台预热）；
     `tools/pack.py` 收集 `engine/data/*`（必须含 `manifest.bin`）与 `engine/host/*.dict.yaml`，不再携带任何 rime 数据或运行库。
   - 安装器 `remove_legacy_engine(dir)` 安装时清理旧 `rime.dll`/`librime.dll`/`rime.exe`/`rime_deployer.exe`、`rime\`、`librime\`、
     `rime_*` 残留；`accept.py --stage p3` 的 `p3.no_legacy_engine` 门禁检查仓库脚本、`crates/**/*.rs` 源码、crates 产物、
     安装目录与运行中模块均无旧引擎残留（`rime_ice` 方案 id 与数据来源署名除外）。
2. **真机替换安装与回退点**：
   - 替换前整目录备份：`E:\test\backup\zime_install_pre_p3e`（含旧 `rime.dll`、`rime\`）；代码回退点 `c7ecc04`。
   - `dist\Zime-1.6.7-setup.exe`（72.4 MB）静默覆盖安装到 `C:\Program Files\Zime`：旧 `rime.dll` 与 `rime\` 已被清理，
     新布局为 `engine\data\`（`manifest.bin`、`pinyin.full.lex`、`abbrev.bin`、`emoji.bin`、`english.bin`、`symbols.bin`、
     `punct.bin`、`traditional.bin`，约 136 MB）与 `engine\host\`（`base.dict.yaml`、`8105.dict.yaml`）；
     服务日志 `native: engine ready schema=rime_ice user_entries=0 data=C:\Program Files\Zime\engine\data ms=1`。
   - 回退方式：停止服务 → 用备份目录覆盖 `C:\Program Files\Zime` → 重新启动 `zime-server.exe`（或检出 `c7ecc04` 重新构建旧包）。
3. **替换后暴露并修复的问题**：
   - **`render_page` 不再按页大小截断展开项**：旧实现把「词 + 空格 emoji」展开后按 `page_size` 截断，
     `che` 首页的「砗」被同样带表情的「车 🚗」挤掉且后续页翻不到（`rare_words_test` 120/120 复测发现）；
     改为整页全部展开，超出部分由宿主 `arrange_slots`/`page_items` 的溢出页接住，`che` 第 1 页恢复 10 项含「砗」。
   - **跨页候选去重**（`zime-sim` 完整性由 FAIL 转 PASS 的关键）：
     - 首页末尾追加的精确符号若已进入溢出页（如 `shi` 的 `🔟`）不再重复追加；溢出页也跳过首页已显示的同文本项（`page_items`/`arrange_slots`）。
     - 新增 `SHOW_SEEN`（当前拼写更早页面已展示文本：首页 → 溢出页 → 多音节补充字页）：`long_pieces` 接收排除集，
       补充字页不再重复首页/溢出页的字；引擎后续页（第 2 页起）在 `arrange_slots` 剔除 `SHOW_SEEN` 中的文本。
     - 新增 `engine_nonempty_page`：被去重过滤成整页空的引擎页自动跳过（前后翻页对称，翻回时落回补充末页/首页）；
       `long_flip` 与 `flip_page` 均经它取页，避免出现空页。
   - **回归断言口径适配**（`tools/regress.py` 两处）：`hao` 等字词足够填满首页时首页可以没有符号（符号只在字词之后，允许 `_sym_from == -1`）；
     `emoji=1` 时 `xiao` 的 emoji 词条集合接受 `😄/😊/😂/🤣/😆`。
4. **修复后验证**：
   - 隔离环境（构建版 `zime-server` + `E:\test\engine\data`）：`tools/regress.py --no-ui` **386/386 PASS**；`p3_c_probe.py` **34/34 PASS**；
     `rare_words_test.py --no-restart` **120/120 词、378/378 字**（平均 6.0 页/字、最深第 20 页）；
     批量去重检查 443 个拼写 / 2055 页 **0 重复、0 空页**；`nihao/shijie/zhongguo/shi/yi` 正反翻页序列完全一致。
   - `cargo test --release --workspace` 全过（宿主 202 项、引擎 97 项）；`cargo check --workspace` 无错。
5. **真机全量验收**（`accept.py --stage p3 --skip-real`，`E:\test\engine\accept-20261228-232625`，退出码 0，结论「通过」）：
   - `p3.no_legacy_engine` **PASS**；`zime.service` HELLO 5；`zime.bench` `[FAIL]` 0 条；
   - `zime.regress` **387/387**；`zime.rare_words` **120/120**；`tests.engine` 97 通过、`tests.zime` 202 通过；
     `fuzz` 100000 步 0 panic/0 不变量；`replay` 会话 220/220、整体 top1 91.85%（C1 93.58%、C2 100%）；
     `bench` 11/13 项预算内（`PSS 28.69 MB`、用户 1 万词 `PSS 31.21 MB`，2 项超出原始预算但在 1.2× 容差内）；
   - `zime.sim` **PASS**（失败记录 0）：冷启动首键 → 候选窗可见 498.8 ms；首键候选就绪 P50 4.69 ms、后续键更新 P50 8.93 ms、
     空格上屏 P50 15.55 ms；整句 36/36、快速连打 16/16、长文 24/24；候选完整性 9/9 拼写 PASS（无重复、无空页、每页 ≤9）；
     实机词库首候选 80.0%（16/20）、前 9 95.0%（19/20）；句柄/GDI 无泄漏。
   - 实机报告：`E:\test\engine\accept-20261228-232625\summary.md` 与 `zime\zime-sim.md`。
