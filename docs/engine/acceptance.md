# 验收标准与脚本规格

> 状态：P0 草案；**P3 已完成（2026-12-28）**：自研引擎已默认接入 Zime、旧引擎与 librime 依赖已移除、真机替换安装并全量验收通过（`E:\test\engine\accept-20261228-232625`，退出码 0；G4 真机清单待用户确认）；**P4 已完成（2026-12-29，详见 `p4-report.md`）**：拆仓脚本与独立树自包含验证、README/Quickstart/示例、许可文件、C ABI 再评估（v1 不提供）；**P4 质量修复（2026-12-30，引擎 0.1.5 / 宿主 2.0.2）**：占位短语降权、模糊音与纠错增强，全量验收通过（`E:\test\engine\accept-final-zime`，退出码 0；G4 真机清单待用户确认）；**候选窗流畅度修复（2026-12-30，宿主 2.0.3 / 引擎 0.1.5）**：整帧离屏合成 + `UpdateLayeredWindow` 原子上屏，逐键过渡中间帧 0，宿主 249/0、`tools/regress.py --no-ui` 387/387、安装包 `Zime-2.0.3-setup.exe`（78,821,484 B，SHA-256 `d6667b1f2774aa7141d729f80c461c7a3fc48cc02be17c12d0d007289a19c42e`）；**32 位程序输入支持（2026-12-30，宿主 2.0.4 / 引擎 0.1.5）**：WPS 等 32 位宿主此前只登记 64 位 TSF 组件导致切换后仍输出英文，改为随包分发 `x86\zime_tsf_probe.dll` 并以 `KEY_WOW64_32KEY` 登记 32 位视图 CLSID、卸载按 `WOW6432Node` 物理键清除；宿主 250/0（含新增单测）、`tools/regress.py --no-ui` 387/387、32 位进程加载 x86 DLL 成功、卸载后两视图无残留，安装包 `Zime-2.0.4-setup.exe`（79,042,877 B，SHA-256 `667a4da9f67772c23e0603cb7af4c88efe3a11659058d13ff5e3c259d492bfdd`）；**体验细节 8 项（2026-12-30，宿主 2.0.5 / 引擎 0.1.5）**：后台自动检查更新（默认开，仅状态栏红点提示，可关）、安装包瘦身（语音运行库与 VAD 改由语音包分发到 `models\<id>\runtime\`，主包 79,042,877 → 70,568,120 B）、新增「开机自启」开关、更新后提示占用旧版组件的程序、候选窗首帧预热与连打不跳、`zime-ctl status` 生效路径、诊断包 `overview.txt` 一页概览、配置导入导出迁移核实；宿主 252/0、`tools/regress.py --no-ui` 387/387、/S /UPDATE 静默安装后服务为安装版且旧运行库已清理，安装包 `Zime-2.0.5-setup.exe`（70,568,120 B，SHA-256 `81159076ac8223b10753f5dc0f00dd5eb97af28d1dab88cacc6052b8c4993d7c`）；**假词治理（2026-12-30，宿主 2.0.6 / 引擎 0.1.6）**：短输入主切分多边拼接不发射（`ASSEMBLED_MAX_SYLLABLES=3`、`edges>=2`）、次级切分纯单字整句不发射、代词开头三字碎片过滤（`is_fragment_word`）、编译器占位短语库剔除代词开头 3 字（3,115 条）与同键有 base 真词即降权占位、宿主 `chars_match_spelling` 读音校验与自造词补尾不抢首页、清理本机历史误学数据；引擎 137/0、宿主 253/0、`engine-replay` 会话 220/220、`EXPECT_COMMIT` 449/449、require 违规 0、top1 91.98%（1399/1521）；`tools/regress.py --no-ui` 387/387（装前装后）、`accept.py --stage p3 --skip-real --with-zime` 退出 0、/S /UPDATE 后握手 `OK 5 zime-server-2.0.6`；安装包 `Zime-2.0.6-setup.exe`（70528950 B，SHA-256 `dffb05293da30556c9d72be76cef0d9b34ba4e18d6511cddf069670ed5629d0a`）　配套：[api-v0.md](api-v0.md)、[bench-cases.md](bench-cases.md)、[design.md](design.md)、[p3-report.md](p3-report.md)、[p4-report.md](p4-report.md)、[c-abi-eval.md](c-abi-eval.md)
> 原则：**候选质量是门槛，性能是硬预算，好用是最终裁决**。任何一项不过，不做默认切换；时间顺延而不是降门槛。

## 1. 四道门禁

| 门禁 | 何时 | 内容 | 通过条件 |
|---|---|---|---|
| G0 基线冻结 | P0 末 | 现版 V1.6.7 性能、内存、语料结果、真机清单快照入库 | 基线文档落盘、预算数字冻结 |
| G1 功能正确 | P1 末、P2 末 | 单测、性质测试、fuzz、回放会话脚本、迁移用例 | 全部通过，无 panic、无丢字/重字 |
| G2 质量不退化 | P2 末、P3 切换前 | 对拍（§3）+ 分类语料 | 全部类别达到 §3 门槛 |
| G3 性能达标 | P1 起每版、P2 末、P3 切换前 | `engine-bench` + 端到端不回退 + 资源 | §4 全部预算满足 |
| G4 真机可用 | P3 切换前后 | §7 真机清单（用户执行/确认） | 全部勾选，用户明确说“好用” |

## 2. 功能验收范围

功能以现版 Zime 的拼音相关能力为清单（来源：README「核心特性」与 `zime-server/src/main.rs` Config）。归属：**E**=引擎验收，**H**=宿主验收（保持现行为，不计入引擎）。

| 能力 | 归属 | 验收证据（用例类别见 bench-cases.md） |
|---|---|---|
| 四套方案：全拼、自然码、微软、小鹤 | E | C1/C7；切方案 ≤1 ms 且不需要重启 |
| 模糊音 8 组、逐项开关 | E | C5；逐组开关结果 |
| 自动纠错（baiidu/badiu→百度 等） | E | C6；不得压过正常输入 |
| 简拼、首字母缩写、长词优先规则 | E | C4 |
| 整句与候选排序、单字兜底、生僻字逐字选 | E | C2/C3/C8、会话脚本 |
| 用户词学习/置顶/取消置顶/删除/清空/导入导出 TSV | E（逻辑）+ H（界面/存储） | C13 会话脚本 + 迁移验收 §5 |
| 自定义短语（`dz`→地址，`\n`、`{date}`/`{time}`/`{datetime}` 展开，500 条上限） | E（匹配与展开）+ H（编辑/存盘） | C13 |
| 英文词与中英混输（melt_eng / cn_en） | E | C9 |
| 日期/时间触发（rq/sj/rqzh/dt/xq/ts 等） | E（表与展开）+ H（注入上下文） | C12 |
| 精确符号码（49 组）与 Emoji 候选 | E | C10 |
| 简繁转换（开关、非中文不动） | E | C11 |
| 中文标点、自定义标点映射、半/全角、ASCII 标点、成对符号居中 | E（映射表+`punct`）+ H（按键时机、光标居中） | C16 |
| 候选形态：单/双栏、每页 3/5/7/9、不折行/折行/面板 | H（渲染）+ E（page_size 与流） | 真机清单；引擎断言 page 长度与页信息 |
| 状态栏、主题、字号、透明度、状态栏按钮、快捷键、截图、系统输入法管理 | H | 不回归（现回归脚本） |
| 离线语音、在线更新、安装器 | H | 不回归（现回归脚本） |

**引擎验收不包含 UI 外观**，但必须保证 `StepOutput` 足以支撑现 UI：预编辑原文与分段、候选文本/注释、选中与页信息、部分提交的 Commit 序列。

## 3. 质量对拍与门槛

**数据集**：`bench-cases.md` 定义的 C1–C16（首版 ≥ 1000 条查询用例 + ≥ 60 条会话脚本）。
**基线**：现版 V1.6.7 在同一套语料上的结果（`docs/engine/baseline/quality-v1.6.7.json`）。需求特例（例如新引擎刻意改进、基线本身是错的）进 `docs/engine/cases/waivers.tsv`，逐条写明原因并经用户确认，不算进门槛统计。

**查询类指标与门槛**（按类别分别计算，不只看总数）：
| 指标 | 定义 | 门槛 |
|---|---|---|
| 首候选命中 | 流中第 1 项 `text` == 期望 | 每类 ≥ 基线 − 1.0 pp，且整体 ≥ 基线 |
| 首页命中（page 7） | 前 7 项含期望 | 每类 ≥ 基线 − 0.5 pp |
| 整句一次上屏 | 期望整句 == 首候选 | ≥ 基线 − 1.0 pp；C2 单独统计 |
| 类别惨案 | 单类首候选远低于基线 | 任何类别 < 基线 − 2.0 pp 直接失败 |
| 顺序一致率（诊断） | 与旧版流逐项相同 | **只报告不设门槛**（P0-D2） |

容差理由：自研打分不可能与 librime 逐位相同；门槛保证“用户可感的命中率不降”，诊断指标用于定位退化原因。若基线本身偏低（如生僻字），以绝对命中率为主、两者取更严。

**会话类（脚本模式）**：每条脚本有期望的 `Commit` 文本序列、最终是否组字、页变化；必须全部逐步一致（新引擎对脚本演绎与现版相同）。学习类脚本：指定“连续选第 k 项 N 次后，该词进入首页前 M”必须满足（与现版同门槛）。

**`require_violation` 门禁口径（P1，2026-12-28 调整）**：旧基线本身有 1 条 `require=top1` 未满足（`q-c2-0004`）。P1 起按“新版违规数 ≤ 旧基线违规数”判定并在 `detail` 列出双方违规 id，违规用例保留在统计中不隐藏。`q-c2-0010` 已于 P1 收尾修复（编译期校准 `ext`/`tencent` 短语权重），新版违规 0 条；**P2 起已收紧为“新版 0 条”**（`engine-replay` 已按新口径实现：`require_ok = new_violation_ids.is_empty()`，旧基线违规仅在 `detail` 中作参考列出）。
**`expect` 负向项（P2 新增）**：`expect` 中以 `!` 开头的项表示禁止词（如 `!苹果`），该词不得出现在被测范围内（`require=top1` 看流第 1 项，`require=top7` 看前 7 项）；可与正向项混用，全部为负向项时“命中”= 范围不出现任何禁止词。命中判定与 `require_violation` 按同一规则计算（详见 `bench-cases.md §1.1/§3`）。
**整体 top1 门禁口径（P2 定稿，2026-12-28）**：离线基线 `quality-v1.6.7.json` 只覆盖 P0 种子 203 条（C1 191 + C2 12），P2 新增类别与扩充用例在旧基线中无对应结果。因此 `quality.overall.top1`（及分类 `*.vs_baseline`）只在“基线覆盖的同一批用例”上比较（新端有 expect 且旧快照该 id 有 expect），门槛 Δ≥0；分类无基线时 `evaluated:false` 记为通过（仅新版统计）。全量整体 top1（当前 1521 条有 expect）仍写入 `overall` 与 gate detail，只作诊断不作门槛。

**失败处理**：任一类别不过 → 生成 `diff-cases.tsv`（按类别/切分/打分归因）→ 修 → 重跑；P3 前必须连续两轮全绿才允许切换。

## 4. 性能与资源验收

**预算（2026-12-28 已按基线冻结，机器可读版见 `baseline/perf-v1.6.7.json`）**
| 维度 | 场景 | 预算 |
|---|---|---|
| 内核步进 | 词级（2–6 键）与长输入（20–40 键） | P50 ≤ 0.1 ms；P99 ≤ 0.5 ms；长输入单步 P99 ≤ 3 ms（2026-12-31 修订） |
| 退格 / 翻页 / 选中 | 长输入下 | P99 ≤ 3 ms（2026-12-31 修订） |
| 选项热更新 | 改每页数、模糊音、简繁、Emoji | P99 ≤ 1 ms，不重建词典 |
| 会话创建 / 切方案 | `Session::new`（含一次首字母） | P99 ≤ 1 ms |
| 冷启动 | 进程起 → 首候选可用 | ≤ 10 ms（冷页缓存场景另记） |
| 内存 | 引擎进程 PSS，含 187 万词词典 | ≤ 100 MB（多进程共享页按 PSS 计；2026-12-31 修订，含长输入统计重排数据）；用户词 1 万条时 ≤ 110 MB，增长随用户词线性且有界 |
| 空闲开销 | 空闲 30 s | CPU ≈ 0%（≤ 0.5% 采样容差），内核无线程/定时器/轮询 |
| 端到端 | `zime-sim --bench` 与现版对比 | 不劣于基线（系统门禁，见 §6） |

冻结说明（G0，2026-12-28）：现版 V1.6.7 实测见 `baseline/perf-v1.6.7.json` → `old`——协议级 `CAND nihao` P50 0.087 ms（含 IPC）、长串 P99 0.670 ms、翻页 P99 0.801 ms、切方案后首次 CAND 25.7–43.6 ms、冷启动到 HELLO 126.1 ms、活跃态 PSS 435.3 MB、提交内存 787.5 MB。旧版较慢的场景不成为新引擎放宽预算的理由；旧版很快的场景（PING 等）不属于内核步进口径。全部数字按上表冻结，不再保留“预备值”。

**2026-12-31 修订（用户确认“更新性能预算”）**：长输入实时统计重排（字+词 n-gram，可选数据 62.1MB，≥10 音节自动 beam32/nbest32）加入后，办公室 i5-13400 实测长输入单步 P99 2.1577ms、长退格 P99 2.127ms、PSS 35.49MB（1 万词 38.18MB）；据此上调长输入/长编辑 P99 至 3ms、PSS 至 100MB（1 万词 110MB），依据与数值同步写入 `baseline/perf-v1.6.7.json` 的 `freeze_notes`。

**测量规范**
- 仅同机对比；记录 CPU/内存/电源模式/系统版本/版本号/构建配置到 `bench.json.meta`。
- `engine-bench`：预热 ≥ 500 步，测量 ≥ 5000 步/场景；报告 min/P50/P90/P99/max 与样本量；禁用 debug 构建（必须 `--release`）。
- 单步计时覆盖 `Session::step` 全程（含分配、格式化当前页），不含宿主渲染与 IPC；另单列 `step` 内各阶段耗时（仅在 `--profile` 模式，避免影响主测量）。
- 内存以 PSS 为准（P0 记录现版 PSS 作为对照；私有工作集辅记）。
- 基准产物：`docs/engine/baseline/`（冻结基线，随仓库提交）与每次验收的 `E:\test\engine\accept-<时间戳>\`（不提交）。
- CI/门禁：`engine-bench --gate` 对照冻结基线，超过预算 1.2 倍或较上一版恶化 >10% 即失败；机器噪声大时取连续 3 次中位数并在报告中标注。

## 5. 迁移与回退验收

| 项目 | 验收 |
|---|---|
| 旧 `userdb.txt` 导入 | 解析条目数 = 导入成功数 + 明确列出的坏行数；导入后抽样 200 词的对拍/学习位次不低于旧版 |
| `userfreq.tsv` / `phrases.tsv` | 与旧版语义逐条一致（含 500 条/1000 字/`\n` 与 `{date}` 占位、最长 32 位码） |
| 置顶 / 删除 | 置顶词仍置顶；删除词负极墓碑不复活；重新学习可恢复 |
| `syncdir` 旧数据 | 只读导入不破坏原文件；合并规则（同键取较大计数/权重/时钟）与旧版一致 |
| 空/损坏/超大文件 | 不崩溃、不阻塞启动、返回结构化错误 |
| 回退 | 切换后切回 V1.6.7：原有目录与数据未被破坏，仍能启动并使用旧引擎；切换期双写的内容可被旧版读取或被明确忽略且不报错 |
| 测试隔离 | 所有迁移测试在隔离目录（`E:\test\engine\migrate\`）进行，不碰真实用户目录 |

**P2 实现状态（2026-12-28）**：`engine-compiler migrate` 已实装并有 6 项集成测试（`engine-compiler/tests/migrate.rs`，fixture 由 `cases/gen/gen_migrate_fixtures.py` 生成）+ `accept.py` 7b 冒烟（隔离 `E:/test/engine/migrate/accept-smoke/`，`ZIME_MIGRATE_TEST_ROOT` 可改测试根）。覆盖：旧 `userdb.txt` 多快照合并（`parsed == imported + bad`、坏行明细最多 200 条、合并规则 `|commits|` 大者胜/`dee`/`tick` 取大/新负频忽略）、`userfreq`/`phrases`/`pinned`/`custom_words`/`learned_words`/`suppressed` 语义映射与墓碑优先、`user.tsv` 可被 `Session::import_user_tsv` 导入且置顶/删除不复活/重学可恢复/短语 `{date}`/500 条上限/1000 字、只读旧目录（逐文件哈希不变）、空/损坏/超大/缺失返回结构化错误与退出码 0/2/3/1。**回退项**：迁移只读旧目录、不修改 Zime 宿主与 `%LOCALAPPDATA%\Zime`，真机回退在 P3 切换时验证。

## 6. 稳定性、隐私与回归

- **单测/性质测试**：`cargo test --release` 全绿；不变量（api-v0 §8）逐条有对应测试或 fuzz 性质。
- **fuzz**：事件序列模糊测试 ≥ 10 万步（随机 Text/Backspace/Select/Page/MoveCursor/Commit/Cancel/选项切换），零 panic、零不变量破坏、无非预期 `error`。
- **确定性与缓存**：冷缓存 vs 热缓存、重放两次、双线程各跑一遍，候选文本与顺序逐位相同。
- **隐私**：引擎 crate 不引用 `std::fs`/`std::net`/`std::process` 与 Win32（CI 依赖树检查）；唯一例外是 `engine-core/src/data.rs` 的 `Workspace::open` 数据装载入口（读 `manifest.bin` 并 mmap `.lex`），由 `accept.py` 的 `privacy` 步骤静态校验（`data.rs` 之外不得出现 `std::fs`/`File::`/`std::net`/`std::process`/Win32/`unsafe`；依赖白名单仅 `memmap2`）；`LearnBatch` 不含未提交输入的测试断言；诊断日志无用户原文（grep 检查）。
- **Zime 侧不回归**：切换后原有 `cargo test --workspace --release`（141 项）与 `tools/regress.py`（407 项）必须全过；其中与引擎行为相关的基线更新需逐项说明原因。**P3 切换后口径（2026-12-28）**：workspace 测试 202 项（新增自研引擎适配层/去重等单测）、`tools/regress.py` 真机 387 项（隔离 386 项）；与引擎行为相关的口径调整仅 2 处（`hao` 等首页无符号位、`emoji=1` 的 `xiao` 表情集合），其余均为按自研引擎数据与目录口径适配，详见 `p3-report.md §6`。
- **无 librime 残留**：安装包、`C:\Program Files\Zime`、仓库产物中不再含 `rime.dll`、`rime` 数据、`optimize_rime.py`、部署子进程与补丁逻辑（P3 退出检查用文件清单比对）。

## 7. 真机验收清单（G4，用户执行）

按 `acceptance` 报告提供的候选窗测试输入逐项确认；每项记录 通过/不通过/感受备注：

1. 四套方案切换即时生效、记忆选择；无“部署中/候选暂不可用/需重启”。
2. 每页 3/5/7/9、单栏/双栏/折行/面板显示正确，首选项对齐光标、不透明异常、不折行破损。
3. 长句（≥10 字）整句一次上屏，候选排序主观不差于现版；不认可的用例记入 `feedback.md` 并转语料。
4. 简拼、模糊音、纠错、生僻字逐字选、英文/中英混输、简繁、Emoji 与精确符号码、`v` 面板、自定义短语、日期、标点（含 `punct_map` 与成对符号居中）。
5. 用户词：选几次后词序前移、置顶/删除生效；导入导出往返；重开服务后保留。
6. 记事本 / Word / Windows Terminal / 浏览器输入框至少各打一段；无丢字、无残留拼音、无候选窗错位；`Shift`/`CapsLock`/中英切换正常。
7. 开关 `learn`、模糊音、每页数后立刻生效；服务空闲内存与 CPU 正常（任务管理器）。
8. 旧数据迁移后：常打词仍在首页；设置里可看到并管理迁入的词与短语。
9. 回退到 V1.6.7 安装包可正常输入、原配置/词库未丢。
10. 用户总体结论：“比现版好用或至少一样好用”。不通过则不开 P3 切换。

## 8. 验收脚本规格

**组件与位置**（P1 起实现在 `engine/` 下；`accept.py` 放 `engine/scripts/`）

```
engine/
  crates/engine-testkit/
    src/bin/engine-replay.rs    # 对拍：旧（pipe/快照） vs 新（engine-cli batch / 进程内）
    src/bin/engine-bench.rs     # 内核性能/内存（--profile 输出阶段耗时）
    src/fuzz.rs                 # 随机事件序列（cargo-fuzz 或自写确定性伪随机）
  scripts/accept.py             # 门禁编排：单测→fuzz→回归→对拍→性能→报告
docs/engine/
  cases/*.tsv                   # 用例（查询/会话脚本，见 bench-cases.md）
  baseline/*.json|md            # 冻结基线（性能/质量/资源）
  waivers.tsv                   # 经确认的特例豁免
E:\test\engine\accept-<ts>\     # 每次运行产物（不入库）
```

**`engine-replay` 规格**
```
engine-replay --cases docs/engine/cases \
              --old pipe \                 # pipe=现网 Zime 服务；或 --old snapshot <json>（离线基线）
              --new "engine-cli --data <dir>" \
              --modes query,session \
              --out <dir> [--baseline docs/engine/baseline/quality-v1.6.7.json]
```
- 旧端：共用 `engine-testkit/src/pipe.rs` 命名管道客户端（`HELLO 5`、`CONF`/`STAT`/`SET`/`CAND <hex> …`/`FLIP`/`COMMIT`/`HIDE`；`--pipe-name` 或 `ZIME_PIPE_NAME` 可指向隔离实例）。`--old pipe` 开始时读 `CONF` + `STAT` 快照（`old-conf-snapshot.json`；`trad` 不在 `CONF` 中），按 `(schema, emoji, trad, fuzzy)` 分组对可精确表达的查询取候选（`skipped` 记录不支持选项，保持输入原序），结束时逐项还原并回读校验（失败退出 20，仍写 `old-live.json`）；全程**不发送 `COMMIT`**（不触发学习、不写真实 `userfreq.tsv`）；session 模式旧端不参与。对拍学习类行为由新端 `engine-testkit` 脚本在内存 `UserOverlay`/`# user: tsv:` fixture 上执行，不触碰真实用户数据目录。
- 新端：`engine-cli batch --cases … --out <jsonl>`（`api-v0 §9`），每条用例输出流前 `max_page × page_size` 项的 `text/comment/source/span/score` 与选择后的提交串。
- 输出：`<out>/quality.json`（分类别指标、逐例通过位）、`quality.md`（本次 vs 基线表）、`diff-cases.tsv`（不一致用例，含类别与首处差异）。
- 退出码：`0` 全部通过；`10` 质量门槛不过；`20` 旧端不可用/配置恢复失败；`30` 新端异常/输出格式坏。

**`engine-bench` 规格**
```
engine-bench --data <dir> --cases <bench.tsv> --schema pinyin.full \
             --warmup 500 --iters 5000 [--profile] --gate docs/engine/baseline/perf-v1.6.7.json \
             --out <dir>
```
输出 `bench.json`（每场景全部分位数、meta、预算与是否通过）、`bench.md`（人读表）；退出码 `0` 过、`40` 预算不过、`41` 测量无效（样本不足/负载异常）。

**`accept.py` 规格**
```
python engine/scripts/accept.py [--stage p1|p2|p3] [--skip-real] [--out E:\test\engine\accept-<ts>]
```
顺序与门禁：`cargo test --release`（引擎 + Zime workspace）→ fuzz 冒烟（≥10 万步或 `--fuzz-steps`）→ 引擎对拍（`engine-replay`，默认离线 `--old snapshot`；`--live-old` 可切换为现网 `--old pipe`）→ `engine-bench --gate` → Zime 侧回归（`zime-bench` 协议/词库体检、`zime-sim --bench`、`regress.py`、`rare_words_test.py`，按现有调用方式与隔离数据）→ 汇总 `summary.json` + `summary.md`。`--skip-real` 仅跳真机人工项（默认本来就只输出清单不代签）。退出码 `0` 全过；`1` 有门禁失败，并列出 `Gx` 与失败项。`--stage p3` 额外检查“无 librime 残留”（文件清单/进程/依赖）。

**P1 实现状态（2026-12-28）**

- `engine/scripts/accept.py` 已实现上述编排：`python engine/scripts/accept.py [--stage p1|p2|p3] [--skip-real] [--out <dir>] [--data <dir>] [--source <dir>] [--target-dir <dir>] [--fuzz-steps N] [--warmup N] [--iters N] [--repeats N] [--rebuild-data] [--with-zime|--skip-zime] [--verbose]`。
- 门禁适用性：G1/G3 在 p1 起必须；G2 在 p1 仅报告（`replay` 因 `quality.*` 不过记为 warn，不影响退出码；会话脚本失败仍属 G1 并失败），p2 起必须；G4 始终由用户按输出目录的 `checklist.md` 确认（脚本不代签），p3 额外执行「无 librime 残留」静态检查（仓库 `tools/optimize_rime.py`、源码/产物引用、`C:\Program Files\Zime` 文件清单、运行中 `zime-server` 模块）。
- Zime 侧回归（`zime-bench --trials 100`、`zime-sim --bench`、`tools/regress.py --no-ui`、`tools/rare_words_test.py`）：P1/P2 默认跳过（宿主尚未接入新引擎）；`--with-zime` 时按序执行（需服务在线），`--stage p3` 自动强制执行。服务检测用命名管道 `HELLO 5`。
- 输出：`summary.json`（`zime-engine-accept-v1`：stage、steps、gates、failed_steps、passed/exit_code、产物路径）、`summary.md`、`logs/*.log`、`fuzz.json`、`replay/`、`bench/`、`checklist.md`。
- `engine-replay --old pipe` 已实装（2026-12-28，P2）：共享 `pipe.rs` 客户端；开始时 `CONF` + `STAT` 快照（`old-conf-snapshot.json`，`trad` 由 `STAT` 读取），按 `(schema, emoji, trad, fuzzy)` 分组对可表达选项的查询取候选（不支持选项按原序记入 `skipped`，如 `now`/`tz`/`abbrev`/`correction`/`page`），8 组细项模糊音代码直接透传（V1.6.7 旧引擎 `rime::fuzzy_derive` 逐项支持；该旧引擎已随 P3-E 移除，此段仅记录当年对拍口径），结束时按 `schema→emoji→trad→fuzzy` 还原并回读 `CONF`/`STAT` 校验，管道不可用/还原失败退出 20；全程不发 `COMMIT`。输出 `old-live.json`（`zime-old-live-v1`）与 `old-conf-snapshot.json`（`zime-old-conf-snapshot-v1`）。测试：`engine-testkit/tests/pipe_replay.rs` 3 项（假命名管道）+ `engine-replay` 单测 3 项 + `pipe.rs` 单测 4 项；真机 V1.6.7 冒烟通过（退出 0、`restored=true`、前后快照逐字节一致）。离线验收仍默认 `--old snapshot docs/engine/baseline/quality-v1.6.7.json`；`accept.py --live-old` 可切到 `--old pipe`（以 live 旧端结果为基线）。
- 首轮结果见 `p1-report.md`：`--stage p1` 退出码 0（23 引擎测试 + 141 Zime 测试、fuzz 10 万步、脚本 25/25、整体 top1 94.09%、11/11 预算内、PSS 21.86 MB）。`bench` 步骤须在非“节能”电源方案下运行（节能方案 CPU 固定在 2.5GHz，内存带宽与睿频受限，长输入退格 P99 实测 0.71–0.73 ms 会超 0.6 ms 门限）。
- **P2 实现状态（2026-12-28 首批）**：`--stage p2` 已实跑退出码 0（`E:\test\engine\accept-20261228-125926\`：28 引擎测试 + 141 Zime 测试、fuzz 10 万步、脚本 25/25、query 整体 top1 95.99%（287/299：C1 93.72%、C2 100%、C5 100%）、`require_violation` 新版 0 条、bench 11/11 预算内、PSS 22.41 MB、1 万词 25.18 MB）。P2 起 G2 转强制门禁（`--stage p2` 下 `quality.*` 不过即失败）；`--old pipe` 仍为占位。进展详见 `p2-report.md`。
- **P2 滚动状态（2026-12-28，migrate 与 `--old pipe` 完成后）**：`engine-core` 单测 50 项、契约 19 项、compiler 测试 16 项（单测 7 + `compile.rs` 3 + `migrate.rs` 6）；会话脚本 167 条（旧 25 + C13 22 + C8 120）、查询 865 条；`engine-replay --modes query,session` 整体 top1 94.14%（814/865）、top7 100%、C8 136/136（100%）、`require` 违规 0、会话 167/167、commit 415/415；热路径优化后 `engine-bench --gate --repeats 3` 全过（长输入退格 P99 0.4446 ms ≤ 0.5 预算，PSS 29.71 MB ≤ 1.2× 限值）；`engine-compiler migrate` 集成测试 6 项 + `accept.py` 7b 冒烟通过（§5 实现状态）；`engine-replay --old pipe` 实装（`engine-testkit/src/pipe.rs` 共享客户端、`CONF`+`STAT` 快照/还原、按选项分组、不发 `COMMIT`，`tests/pipe_replay.rs` 3 项 + 真机 V1.6.7 冒烟通过，`accept.py --live-old` 可选）。`--stage p2` 连续两轮全绿将在 P2 全部条目收尾（语料扩充与排序调优、`engine-cli batch`）后统一执行。
- **P2 完成（2026-12-28 收尾）**：`accept.py --stage p2 --target-dir E:/test/cargo-target/engine --repeats 3` 连续两轮全绿（`E:\test\engine\accept-20261228-200032\`、`E:\test\engine\accept-20261228-200102\`，退出码 0，G1 8 pass + 4 skip、G2/G3 pass、G4 待用户真机确认）。测试：engine **97 项**（14 程序：engine-core lib 50 + 契约 **20**（含新增 `candidate_span_invariants_match_source_semantics`）+ engine-compiler 单测 7 + `compile.rs` 3 + `migrate.rs` 6 + engine-testkit lib 5 + engine-replay 单测 3 + `pipe_replay.rs` 3）、Zime 141 项；fuzz 100,000 步 0 异常（另多种子/双拼交叉验证通过）；语料 `query.tsv` **1544 条**（C1 265 / C2 131 / C3 101 / C4 57 / C5 96 / C6 76 / C7 252 / C8 136 / C9 100 / C10 136 / C11 43 / C12 18 / C15 33 / C16 100；1521 条有 expect）、会话脚本 **220 条**（旧 25 + C13 22 + C8 120 + C14 53）、`EXPECT_COMMIT` 449/449；replay：`require` 违规 0、C1 top1 93.58%（248/265，Δ+1.44pp）、C2 100%（131/131，Δ+8.33pp）、C5 96/96、整体同批 203 例 94.09%（191/203，Δ+1.97pp）、全量诊断 91.85%（1397/1521）；bench：12/13 原始预算内（`gate.passed=true`），两轮 PSS 28.1328 / 28.2839 MB（1.2× 容差内）、1 万词 30.6769 / 30.8760 MB、短词 P99 0.2495 / 0.2613 ms、长输入 Text P99 0.3928 / 0.4114 ms、退格 P99 0.4004 / 0.4140 ms、B3 短词 0.1415 / 0.1476 ms、B3 长串 0.1095 / 0.1122 ms。收尾变更：排序分层加成（`EXACT_WORD_BONUS=3.5` 短词、`EXACT_LONG_WORD_BONUS=6.5` ≥4 音节长词）、fuzz 不变量口径（整串规则候选 span 按字节长）与英文/混输同文本去重修复、`quality.overall.top1` 同批口径；详见 `p2-report.md §7–§8`。P3 入口：Zime 宿主接入（影子运行→切换）、Zime 侧回归、真机 G4、无 librime 残留检查。
- **P3 完成（2026-12-28 收尾）**：P3-A 宿主原生适配层（`crates/zime-server/src/native.rs`，`Backend::Native` 唯一后端）、P3-B 默认切换（迁移期 `legacy`/`shadow` 开关与钩子已于 P3-E 删除）、P3-C 34 项协议探针 + 隔离全量回归、P3-D 基准、P3-E 移除旧引擎（删 `legacy.rs`、`tools/optimize_rime.py`、`tools/rime_extra/`、`tools/rime_opencc/`；安装器 `remove_legacy_engine`）与真机替换安装（`C:\Program Files\Zime` 无 `rime.dll`/`rime\`，新布局 `engine\data` 8 文件 + `engine\host` 2 文件；替换前备份 `E:\test\backup\zime_install_pre_p3e`，代码回退点 `c7ecc04`）。替换后修复 `render_page` 整页展开不截断（`che` 的「砗」不再丢）与跨页候选去重（`SHOW_SEEN`/`long_pieces` 排除集/`engine_nonempty_page`；正反翻页对称、443 拼写 2055 页 0 重复 0 空页）。最终 `python engine/scripts/accept.py --stage p3 --skip-real --target-dir E:/test/cargo-target/engine` 退出码 0（`E:\test\engine\accept-20261228-232625\`）：G1 通过 13/失败 0、G2/G3 通过、G4 待用户；`tests.engine` 97 通过、`tests.zime` 202 通过、fuzz 10 万步干净、replay 会话 220/220 / `EXPECT_COMMIT` 449/449 / 整体 top1 91.85%（C1 93.58%、C2 100%）、bench 11/13 原始预算内（PSS 28.69 MB、用户 1 万词 31.21 MB，2 项在 1.2× 容差内）、`zime.bench` `[FAIL]` 0 条、`zime.sim` 0 失败（冷启动首键候选窗 498.8 ms、首键候选就绪 P50 4.69 ms、空格上屏 P50 15.55 ms、候选完整性 9/9 拼写无重复无空页每页 ≤9、实机词库首候选 80.0% 前 9 95.0%、无句柄/GDI 泄漏）、`zime.regress` 387/387、`zime.rare_words` 120 词 378 字、`p3.no_legacy_engine` PASS。详见 `p3-report.md §6`。P4 入口：拆仓准备、README/Quickstart、示例、许可文件、C ABI 再评估。

**基线录制步骤（P0 已执行，2026-12-28）**
1. [x] `zime-bench --restart "C:\Program Files\Zime\zime-server.exe" --trials 100 --md docs/engine/baseline/v1.6.7-zime-bench.md`（含冷启动；版本 `OK 5 zime-server-1.6.7`；压力循环中现版 6000 次请求失败 750 次为既有缺陷，仅记录）。
2. [x] `zime-sim --bench --md docs/engine/baseline/v1.6.7-e2e.md`（端到端；完整性 3 项 FAIL 为现版跨页重复的既有缺陷，仅记录，配置已还原）。
3. [x] `query.tsv` 种子语料（203 条：C1 191 + C2 12）入库；`engine-oracle` 生成 `baseline/quality-v1.6.7.json`（旧版 C1 首候选 176/191、前 7 191/191；C2 首候选 11/12）。**C3–C16 扩充见 `bench-cases.md` §6 待办，P1 内补齐。**
4. [x] 旧版进程 PSS/工作集/提交内存（`proc-pss` + `zime-bench`/`zime-sim` 数据）、启动与切方案耗时写入 `baseline/perf-v1.6.7.json`；预算数字已冻结（§4）。
5. [x] 机器/系统/版本/构建元数据写入 `perf-v1.6.7.json.meta`（Windows 11 26300、i5-13400、release）。

## 9. 待定与依赖

- 语料库扩充（**已完成**，2026-12-28 P2 收尾）：`query.tsv` **1544 条**（C1 265 / C2 131 / C3 101 / C4 57 / C5 96 / C6 76 / C7 252 / C8 136 / C9 100 / C10 136 / C11 43 / C12 18 / C15 33 / C16 100；其中 1521 条有 expect）＋会话脚本 **220 条**（旧 25 + C13 22 + C8 120 + C14 53），远超“≥1000 查询 + ≥60 脚本”目标。全部由 `cases/gen/` 生成器产出入库：P1 种子 203 条（C1 191 + C2 12）与 25 脚本；P2 新增 `gen_c1_cases.py`（+74）、`gen_c2_cases.py`（+119）、`gen_c3_cases.py`（101）、`gen_c4_cases.py`（57）、`gen_fuzzy_cases.py`（C5 96）、`gen_c6_cases.py`（76）、`gen_c7_cases.py`（252，附独立 Python 双拼编码器 `shuangpin_codec.py`）、`gen_c8_cases.py`（136 查询 + 120 脚本）、`gen_c9_cases.py`（100）、`gen_c10_cases.py`（136）、`gen_c11_cases.py`（43）、`gen_c12_cases.py`（18）、`gen_c13_scripts.py`（22 脚本 + 4 fixture）、`gen_c14_scripts.py`（53 脚本）、`gen_c15_cases.py`（33）、`gen_c16_cases.py`（100）、`gen_migrate_fixtures.py`。契约测试 20 项、engine-core 单测 50 项；详见 `p2-report.md §7–§8`。
- `punct` 在组字中按键的先后顺序、`v` 面板是否走引擎数据 API，P1 前与 Zime 侧适配方案一起确认（P2 功能范围）。
- `api-v0.md` §11 的 5 个待评审问题：**P1 已定稿**（MoveCursor 实现；`display` 回显规范拼音、双拼原始键串开关随 P2；`set_context` 独立方法；学习即时生效；越界 Noop/非法 PageSize 返回 error 且不改选项），见该文档 §11/§12。
- 许可（P0-D1）与拆仓时机（P0-D4）按默认口径记录，发布/拆仓前最终确认。**P4 更新（2026-12-29）**：许可文件已落地（`engine/LICENSE-MIT`、`engine/LICENSE-APACHE`、`engine/NOTICE.md`）；**2026-12-30 改为 GPL-3.0（`engine/LICENSE` 为 GPL-3.0 官方全文，撤 `LICENSE-MIT`/`LICENSE-APACHE`；`Cargo.toml` `license = "GPL-3.0-only"`；`assets/lm/zh_wordfreq.tsv` 派生自 jieba 并附 `assets/lm/LICENSE-jieba.txt`）；随仓资产 OpenCC 为 Apache-2.0，编译产物为派生数据不随仓分发；拆仓脚本 `engine/scripts/prepare_split.py` 已在独立树完成离线自包含验证（`E:\test\engine-split-v5` 完整数据、`E:\test\engine-split-v6` minidict，均 14 套件 102 passed / 0 failed、示例与 CLI 冒烟通过）。实际拆仓已执行：`https://github.com/izyw/zime-engine`（公开，保留 `engine/` 历史 5 提交 + 布局提交 `9458d97`），新克隆离线验证通过（详见 `p4-report.md §8`）；自测（G4 #11 居中复测、真实旧数据迁移隔离验证、pre-P3 回退包验证、宿主/引擎/回归测试）见 `p4-report.md §9`。
- **P4 引擎增强（2026-12-30，引擎 0.1.2 / 宿主 1.6.8，未出包）**：单字母常用汉字、内置小工具（农历/计算器/人民币大写/UUID/Unicode 码位，纯 Rust 无 Lua）、用户层时间衰减/负反馈/弱记录/旧 `userfreq.tsv` 单字降权、编译期占位权重词条同码词频校准（`assets/lm/zh_wordfreq.tsv`，jieba MIT）、许可 GPL-3.0-only、Linux 交叉 `cargo check` 通过（完整 Linux 前端暂不做）；验证 `engine-replay` 退出 0（top1 91.98%（1399/1521）、C1 94.34%、会话 220/220、`EXPECT_COMMIT` 449/449）、`engine-bench --gate --repeats 3` 通过、`engine-compiler verify` 通过；详见 `p4-report.md §23`。
- **P4 日历与日期/时间多格式（2026-12-30，引擎 0.1.3 / 宿主 1.6.9，未出包）**：日历 `rl`/`rlYYYYMM`/`rlYYYYMMDD`（全角等宽月历网格）、`rq` 6 格式、`sj` 6 格式、宿主多行候选 GDI 度量修复月历列错位、`sj` 表情尾巴误判修复；验证：引擎 **136/0**、宿主 **246/0**、`engine-replay` 退出 0（整体 top1 92.04%（1400/1521）、C1 94.72%、会话 220/220、`EXPECT_COMMIT` 449/449）、`engine-bench --gate --repeats 3` 退出 0、`engine-compiler verify` 退出 0、`tools/regress.py --no-ui` 387/387；详见 `p4-report.md §24`。
- **P4 短输入与尾音补全 UX（2026-12-30，引擎 0.1.4 / 宿主 2.0.1）**：短串 / 未完成音节常用字（`sh`→是/说/上/时…）、整词尾音补全（`shangha`→上海、`jintia`→今天、`dianhu`→电话、`zhonggu`→中国、`meiyo`→没有、`guojiaoweih`→国际奥委会）、短补全词最低分门槛与长词豁免、短补全前 2 名额、长词精确加成按音节分档；宿主 `rank_items` 对尾音补全与精确匹配同层并修正排序用音节数（允许末尾未完成音节）；验证：引擎 **136/0**、宿主 **248/0**、`engine-replay` 退出 0（整体 top1 91.91%、top7 100%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0）、`engine-bench --gate --repeats 3` 退出 0、`engine-compiler verify` 退出 0、`tools/regress.py --no-ui` 387/387、安装包 `Zime-2.0.1-setup.exe`（78,819,994 B，SHA-256 `b7eaf3441348cc23f323c224075c78c1c172f7d39640b3cb68ddac037bb7d8f9`）；详见 `p4-report.md §26`。
- **P4 质量修复（2026-12-30，引擎 0.1.5 / 宿主 2.0.2）**：占位短语降权（`PHRASE_DEMOTE_GAP=16×SCALE`，`fuwuqi` 的占位词 `副武器` 掉出首屏）、模糊音增强（`segment_fuzzy`、双音节模糊、`FUZZY_SYLLABLE_PENALTY=1×SCALE`）、纠错增强（移动/补/改字母、`MAX_ALTERNATIVES=64`、`typo_penalty`、`CORRECTION_GOOD_SCORE`、`n>16` 不纠错）、`INCOMPLETE_NEXT_MIN_BASE=40_000`、`ENGLISH_EXACT_BASE=-5×SCALE`、工具输入整串校验、宿主 `word_tier` 前缀适配；验证：引擎 **137/0**、宿主 **249/0**、`engine-fuzz` 100000 步 `ok`、`engine-replay` 退出 0（整体 top1 91.91%（1398/1521）、top7 100%、C1 93.96%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0）、`engine-bench --gate --repeats 3` 通过、`engine-compiler verify` 退出 0、`tools/regress.py --no-ui` 387/387、`accept.py --stage p3 --skip-real --with-zime` 退出 0、安装包 `Zime-2.0.2-setup.exe`（78,819,327 B，SHA-256 `6da73896f636472cb66c34b7c9592eae1ae1a652b63ddded1f8e71194b7ba109`）；详见 `p4-report.md §27`。
- **候选窗逐键流畅度修复（2026-12-30，宿主 2.0.3 / 引擎 0.1.5）**：候选窗改为线程局部 32 位 DIB 后缓冲整帧渲染（`opaque_back` 补 alpha）+ `UpdateLayeredWindow(ULW_ALPHA)` 一次提交位置/尺寸/内容/整窗不透明度（`present`），出现/翻页/隐藏动效与 `WM_PAINT` 全部按后缓冲重放；移除 `SetLayeredWindowAttributes`，`WM_ERASEBKGND` 返回 1、`InvalidateRect` 不擦背景；逐键 9 个过渡中间帧 **0**（改造前 9/9 键有中间帧）、首次出现约 4.5 ms 可见、翻页淡入稳定帧与参考零差异、DWM 圆角投影与 `cand_opacity` 不变；验证：宿主 `cargo test --release --workspace` **249/0**、`tools/regress.py --no-ui` **387/387**（装前装后）、`/S /UPDATE` 后握手 `OK 5 zime-server-2.0.3`、安装包 `Zime-2.0.3-setup.exe`（78,821,484 B，SHA-256 `d6667b1f2774aa7141d729f80c461c7a3fc48cc02be17c12d0d007289a19c42e`）；详见 `p4-report.md §28`。
- **32 位宿主（WPS）输入支持（2026-12-30，宿主 2.0.4 / 引擎 0.1.5）**：WPS 为 32 位进程，此前只在 64 位注册表视图登记 TSF 组件，32 位宿主找不到组件故切换后仍输出英文；打包新增 `i686-pc-windows-msvc` 目标 `x86\zime_tsf_probe.dll`（437,760 B），`zime-reg` 以 `KEY_WOW64_32KEY` 写 32 位视图 `Software\Classes\CLSID\{…}\InprocServer32`（`ThreadingModel=Apartment`），反注册按 `WOW6432Node` 物理键清除，`zime-setup`/`zime-ctl` 校验并同步该组件；卸载修复：停服务前先改名 `zime-server.exe`，防止加载 DLL 的宿主自动拉起服务导致目录移不进回收站；验证：宿主 `cargo test --release --workspace` **250/0**（新增单测 `x86_dll_lives_under_x86_subdir`）、`tools/regress.py --no-ui` **387/387**（装前装后）、`/S /UPDATE` 后 64/32 位 `InprocServer32` 分别指向 `zime_tsf_probe.dll` 与 `x86\zime_tsf_probe.dll`、32 位进程 `CoCreateInstance` 与激活均加载 x86 DLL、卸载后两视图 CLSID 无残留；安装包 `Zime-2.0.4-setup.exe`（79,042,877 B，SHA-256 `667a4da9f67772c23e0603cb7af4c88efe3a11659058d13ff5e3c259d492bfdd`）；详见 `p4-report.md §29`。
- **体验细节 8 项（2026-12-30，宿主 2.0.5 / 引擎 0.1.5）**：后台自动检查更新（`update_auto` 默认开，启动 25 s 后首查、每 6 h，只拉公开清单不传本机信息，有新版本仅状态栏红点并可在设置关闭）；安装包瘦身：`sherpa-onnx-c-api.dll`/`onnxruntime.dll`/`onnxruntime_providers_shared.dll`/`silero_vad.onnx` 移出主包，改由语音包分发到 `models\<id>\runtime\`，`voice.rs` 查找顺序支持模型 `runtime\` 回退，升级安装器清理旧版留在安装目录的 4 个运行库，新语音包 `Zime-voicepack-streaming-2026-12-30.zip`（141,060,352 B）；设置「常用」页新增「开机自启」开关（`SET autostart` 写/删 HKCU Run，失败回 `ERR autostart` 并保留原设置）；安装器结束列出仍加载旧版探针 DLL 的宿主进程并提示重开；候选窗首帧预热（`warmup_first_frame`）与连打时收掉未播完的旧动效；`zime-ctl status` 首行显示注册生效路径、服务行按生效 DLL 同目录推导；诊断包新增 `overview.txt` 一页概览（注册态/服务态/宿主进程/日志尾 20 行）；`CFGEXPORT`/`CFGIMPORT` 链路核实并补 `update_auto` 导入即时生效；验证：宿主 `cargo test --release --workspace` **252/0**、`tools/regress.py --no-ui` **387/387**（装前装后）、`/S /UPDATE` 后服务为 `C:\Program Files\Zime\zime-server.exe`、`zime-ctl status` 首行为安装版 DLL、设置页开关/诊断导出实测通过、`VPACKIMPORT` 导入新语音包后 `zime-voice-cli --lib <模型>\runtime` 识别成功、VPACKLIST ok=1；安装包 `Zime-2.0.5-setup.exe`（70,568,120 B，SHA-256 `81159076ac8223b10753f5dc0f00dd5eb97af28d1dab88cacc6052b8c4993d7c`）。
- **假词治理（2026-12-30，宿主 2.0.6 / 引擎 0.1.6）**：候选里大量编造词（`geiwo` → 给握、`zhendeci` → 真的此、`jilingchong` → 吉林冲/级林冲、`woxiwang` → 我西望）三层根治——引擎 `rank::ASSEMBLED_MAX_SYLLABLES=3`，主切分（`k == min_syl && k <= 3`）`edges >= 2` 的拼接（完整/部分覆盖）不发射，次级切分纯单字整句（`k > min_syl && edges == k`）不发射，`is_fragment_word`（代词开头 + 3 纯汉字 + `base < 31_133`）在三处词典循环过滤；编译器 `phrase_dropped_pronoun_phrase` 使 ext/tencent 代词开头 3 字纯汉字不编译（3,115 条），`calibrate_phrase_lm` 同键有 base 真词即降权占位（改分同键组 17,409：降占位 18,795、重排 1,910），数据重建 1,882,936 条目 / 1,746,593 键 / 1,867,506 词文本（`pinyin.full.lex` 81,884,166 B）；宿主 `correct::chars_match_spelling` 拒写/滤读读音与拼写不符的自造词，`inject_words` 改 `(head, tail)` 使自造词在引擎已有同音节完整词时只补尾；清理本机 `learned_words.tsv`（83→56）、`user\user.tsv`（260→249）、`userfreq.tsv`（9,027→8,999），均留 `.bak-20261230` 备份；语料 `gen_session_scripts.py` s06/s07/s13/s14 与 `gen_c14_scripts.py` 13 条同步（干跑 53/53）；验证：引擎 `cargo test --release --workspace` **137/0**、宿主 **253/0**；`engine-replay` 退出 0（会话 220/220、`EXPECT_COMMIT` 449/449、require 违规 0、整体 top1 91.98%（1399/1521）、top7 100%、C1 93.96%、C2 100%、C8 100%）；`engine-fuzz` 100,000 步 ok；`accept.py --stage p2` 退出 0；`accept.py --stage p3 --skip-real --with-zime` 退出 0（G1 13/13、G2 1/1、G3 1/1）；`tools/regress.py --no-ui` **387/387**（装前 2.0.5 服务与装后 2.0.6 服务各一次）；`/S /UPDATE` 后握手 `OK 5 zime-server-2.0.6`，安装目录 `engine\data` 与构建产物一致；安装包 `Zime-2.0.6-setup.exe`（70528950 B，SHA-256 `dffb05293da30556c9d72be76cef0d9b34ba4e18d6511cddf069670ed5629d0a`）；详见 `p4-report.md §30`。
- **简拼 v / 同码占位词词频 + 首页补字前移（2026-12-30，宿主 2.0.7 / 引擎 0.1.7）**：`abbrev_candidates` 去 v 兜底；`encode_abbrev` 同码同分 phrase_lib 段按 `zh_wordfreq.tsv` 词频重排 + 1 分/档（`base` 真词不动）；宿主 `LongState::home_taken` 首页候选不足时提前并入补充字（`PSlot::Long`）；replay top1 91.98%（1399/1521）、会话 220/220、EXPECT_COMMIT 449/449；宿主 254/0。
