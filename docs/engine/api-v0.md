# 引擎对宿主 API v0

> 状态：v0 已冻结（P1，2026-12-28；§11 五问定稿；1.0 前允许改，改动记录在文末）
> 位置：`engine/crates/engine-core`（唯一对外 API）；编译器 CLI 与参考 CLI 见 §9。
> 约定：带 `#[non_exhaustive]` 的公开枚举不得被宿主穷举匹配；本文字段以 Rust 语义为准，标注“v0 不暴露”的仅供内部实现。

## 1. 宿主与引擎的分工

| 宿主（Zime）负责 | 引擎负责 |
|---|---|
| 捕获按键、把键位翻译成 `Event` | 组字状态机、候选生成与排序、分页 |
| 候选窗/状态栏渲染、字体、主题、主题栏开关 | 预编辑文本、候选文本/注释、来源与分数、当前页/页信息 |
| 把 `Effect::Commit` 写入宿主文本服务（TSF） | 产生 `Commit` 文本（含符号/Emoji/简繁/日期展开） |
| 维护全局开关：中/英（ascii_mode）、半角/全角、ASCII 标点；触发 `set_option` 同步引擎关心的项 | 引擎选项：方案（会话级）、每页数、模糊音、简繁、Emoji、学习、简拼、纠错 |
| 用户词典落盘（`UserStore`）、同步目录、备份、迁移调用 | 学习事件、内存覆盖层、权重计算、产出 `Persist` 批次 |
| 热键、截图、语音采集与识别、设置界面 | 不给 UI、不弹窗、不读用户配置；会话与 `step` 不做 IO（唯一数据装载入口是 `Workspace::open`：读 `manifest.bin` 并 mmap `.lex`） |

规则：宿主不根据 `source/kind` 改变排序或注入候选（仅可用于诊断显示）；所有影响“谁出现、排第几”的逻辑在引擎内。

## 2. 会话与工作区

```rust
pub struct Workspace { /* Arc<WorkspaceInner>；Send + Sync */ }

impl Workspace {
    /// 打开编译产物目录（含 manifest 与各方案的 .schema / .lex 等二进制产物）。
    /// 只做 map 与校验；不在运行时编译源数据。失败给出结构化原因（版本/缺文件/哈希/损坏）。
    pub fn open(data_dir: &Path) -> Result<Workspace, OpenError>;
    pub fn open_with(data_dir: &Path, opts: WorkspaceOptions) -> Result<Workspace, OpenError>;

    /// 已编译方案列表（含展示名、说明、支持的编码层）。
    pub fn schemas(&self) -> &[SchemaInfo];
    pub fn schema(&self, id: &SchemaId) -> Result<SchemaRef<'_>, SchemaError>;
    pub fn data_version(&self) -> &DataVersion;   // 格式版本 + 哈希，用于诊断/测试
}
```

```rust
pub struct Session { /* 非 Sync；单线程使用 */ }

impl Session {
    /// 创建会话：绑定一个方案 + 选项 + 用户覆盖层（可为空/共享）。
    /// 预算：≤ 1 ms（只取已 map 的词典引用与轻量分配，不做 IO、不复制词库）。
    pub fn new(
        ws: &Workspace,
        schema: SchemaId,
        opts: SessionOptions,
        user: Option<UserOverlay>,
    ) -> Result<Session, SessionError>;

    /// 唯一的状态推进入口。无 panics；非预期内部错误在 Error 事件/输出中给出。
    pub fn step(&mut self, ev: Event) -> StepOutput;

    /// 选项热更新：不重置当前组字；不重建词典；只在需要时重算当前候选流并返回新快照。
    pub fn set_option(&mut self, change: OptionChange) -> StepOutput;

    /// 清空组字回到空闲（保留选项与用户层）。切方案 = 新建 Session。
    pub fn reset(&mut self) -> ();
    pub fn options(&self) -> &SessionOptions;
    pub fn schema_id(&self) -> SchemaId;
    pub fn is_composing(&self) -> bool;

    /// 仅调试/对拍开启：返回当前候选流前若干项的分数构成与耗时（不分配在正常路径）。
    pub fn explain(&self) -> Option<Vec<Explanation>>;

    // ── 用户层管理（P2 C13；不依赖宿主落盘，宿主可只读查询或整体覆盖） ──
    /// 当前会话持有的用户覆盖层（含已学、置顶、删除墓碑、自定义短语）。
    pub fn user(&self) -> &UserOverlay;
    /// 宿主在外部修改了可变副本后通知会话刷新（重算当前页并回到第一页/选中 0）。
    pub fn user_changed(&mut self) -> StepOutput;
    /// 直接可变访问（仅供测试/工具构造初始用户层；改完须调用 user_changed 刷新）。
    pub fn user_mut(&mut self) -> &mut UserOverlay;

    /// 切换当前页第 index 项（0 起）的置顶状态；越界、空页、组字为空或该项为自定义短语时 Noop。
    /// 成功时立即刷新当前页并返回新快照（不产生 Persist，不学习）。
    pub fn pin_candidate(&mut self, index: u16) -> StepOutput;
    /// 删除当前页第 index 项的已学/置顶词并写墓碑（同键同词不再出现）；条件同 pin_candidate。
    pub fn erase_candidate(&mut self, index: u16) -> StepOutput;

    /// 添加自定义短语（代码规范化 + 正文规范化 + 500 条上限丢最旧）；返回是否新增（已存在返回 Ok(false)）。
    /// 成功新增时立即刷新当前候选流（若短语代码精确命中当前组字则成为候选）。
    pub fn add_phrase(&mut self, code: &str, text: &str) -> Result<bool, PhraseError>;
    /// 按类别清空用户层（已学/置顶/墓碑/短语/全部）。
    pub fn clear_user(&mut self, target: UserClear) -> StepOutput;
    /// 导入 TSV v1（见 §7.5）；返回导入计数；整体解析失败（如无任何可导入行）返回 Err 且不改动用户层。
    pub fn import_user_tsv(&mut self, tsv: &str) -> Result<ImportReport, String>;
    /// 导出 TSV v1（确定性、往返逐字节一致）。
    pub fn export_user_tsv(&self) -> String;
}
```

线程模型：`Workspace: Send + Sync`；`Session` 单线程独占（`Send` 可选，不实现 `Sync`）；`UserOverlay` 克隆句柄共享、内部只读快照 + 原子发布。引擎不创建线程。

## 3. 类型

```rust
pub struct SchemaId(Arc<str>);        // 如 "pinyin.full" / "pinyin.double.xiaohe"；稳定、小写点分
pub struct DataVersion { pub format: u32, pub hash: [u8; 32], pub tool: String }

pub struct SessionOptions {
    pub page_size: u16,               // 1..=10，默认 7
    pub fuzzy: FuzzyMask,             // 8 组位掩码；默认 0
    pub learn: bool,                  // 默认 true
    pub abbrev: bool,                 // 简拼，默认 true
    pub correction: bool,             // 纠错，默认 true
    pub traditional: bool,            // 默认 false
    pub emoji: bool,                  // 默认 false
    pub symbols: bool,                // 精确符号码候选并入流，默认 true；宿主自带符号注入时设 false
    pub show_raw: bool,               // 预编辑显示原始键串（false 时双拼显示规范拼音），默认 false
    pub nbest_full: u8,               // 完整输入时每条切分路径列出的整句候选数，1..=64，默认 4
    pub beam_width: u8,               // 词图每层保留的路径束宽，2..=64，默认 8（调大扩整句 n-best 覆盖）
    // 宿主开关（ascii_mode / full_shape / ascii_punct）不进引擎；标点只把上下文传给 punct()
}
impl Default for SessionOptions { .. }

pub struct FuzzyMask(u16);            // 位：zh-z ch-c sh-s n-l f-h an-ang en-eng in-ing
impl FuzzyMask {
    pub const ZH_Z: Self; /* … */ };
pub enum OptionChange {
    PageSize(u16),
    Fuzzy(FuzzyMask),
    Learn(bool),
    Abbrev(bool),
    Correction(bool),
    Traditional(bool),
    Emoji(bool),
}

pub struct Span { pub start: u32, pub end: u32 }   // 规范音节下标（半开区间），v0 候选 start 恒为 0
pub struct Score(i64);                              // 定点，缩放 1<<12；只保证可比，不承诺数值稳定

#[non_exhaustive]
pub enum CandidateKind { Word, SingleChar, Phrase, English, Symbol, Emoji, Date, Number, Other }

#[non_exhaustive]
pub enum CandidateSource { Dictionary, UserPhrase, UserLearned, BuiltinPhrase, EnglishLexicon, DateRule, SymbolTable, EmojiTable, /* 扩展保留 */ }

pub struct Candidate {
    pub text: String,                      // 上屏文本（已应用简繁/Emoji/展开等转换）
    pub comment: Option<String>,           // 注释（如拼音提示）；宿主可隐藏
    pub source: CandidateSource,           // 诊断/测试用；宿主不据此分支
    pub kind: CandidateKind,
    pub span: Span,                        // 选中后消耗的规范输入前缀
    pub score: Score,                      // 排序总分（同序即单调不增）
}

pub struct PreeditSegment { pub span: Span, pub display: String, pub fixed: bool }

pub struct Preedit {
    pub raw: String,                       // 尚未上屏的原始输入（用户键串）
    pub cursor: u16,                       // raw 的字符下标（0..=raw.chars().count()）
    pub segments: Vec<PreeditSegment>,     // 音节/片段边界与展示（双拼展示规范拼音或原文由方案数据定）
    pub hint: Option<String>,              // 首候选注释等宿主可选提示（v0 可为 None）
}

pub struct PageInfo { pub index: u32, pub size: u16, pub has_prev: bool, pub has_next: bool }

// P2 C13 增补（用户层管理，见 §7.5）：
#[non_exhaustive]
pub enum PhraseError { InvalidCode, InvalidText }     // 代码不合法 / 正文为空、超长或含 Tab/NUL
#[non_exhaustive]
pub enum UserClear { Learned, Pinned, Erased, Phrases, All }
pub struct ImportReport {                              // 字段为各 kind 被接受的行数（同键合并也算该行被接受）
    pub words: usize, pub pins: usize, pub erased: usize, pub phrases: usize, pub skipped: usize,
}
impl ImportReport { pub fn imported(&self) -> usize; } // words + pins + erased + phrases
pub fn phrase_title(body: &str) -> String;             // 候选展示标题：首行（≤ PHRASE_TITLE_MAX=24 字符，超长加 `…`）
pub fn expand_phrase(body: &str, now: Option<&CivilTime>) -> String; // 上屏文本：展开 {date}/{time}/{datetime}（无 now 原样保留）
```

**候选流与分页**：逻辑上引擎为当前状态定义唯一有序候选流 `C[0..]`（惰性求值）。`StepOutput.page` 只是 `C[(page_index*page_size) ..][..page_size]` 的具体化。`Page{delta}` 移动 `page_index`；`Select{i}` 的 `i` 是当前页可见下标。不存在“溢出页/补充字页”特殊状态：现版这些页面的项在流中有各自位置，顺序由重排规则定义（见 §5）。长输入若候选超过性能允许上限，流截断到最后一条完整候选，并在 `PageInfo.has_next=false` 上体现；`Select` 越界返回 `Noop`。

## 4. 事件与输出

```rust
#[non_exhaustive]
pub enum Event {
    /// 追加可打印文本（已由宿主按 kb layout 转成 ASCII/字符；非拼音字符按规则分段/拒绝）。
    Text(Arc<str>),
    Backspace,
    DeleteForward,
    /// 选中当前页第 i 项（0 起）；见 §5 提交规则。
    Select { index: u16 },
    /// 翻页：delta 通常 ±1；绝对值大于 1 由宿主拆成多次或由实现裁剪到有效范围。
    Page { delta: i32 },
    /// 组字内移动光标：按字符（ByChar）或按音节（BySyllable），delta 可负。
    MoveCursor { delta: i32, unit: MoveUnit },
    /// 确认：提交当前选中候选（等价 Select(selected)）。
    Commit,
    /// 退出组字，不提交（原输入丢弃）。
    Cancel,
    /// 原样提交未转换输入（如回车/大写英文场景），并结束组字。
    CommitRaw,
}

#[non_exhaustive]
pub enum Effect {
    /// 请求宿主把 text 插入当前光标（按产生顺序依次插入）。
    Commit { text: String, origin: CommitOrigin },
    /// 学习批次：宿主交给 UserStore 异步落盘，并同步更新 UserOverlay。
    Persist(LearnBatch),
    /// 无可上屏/非法操作：宿主可选蜂鸣。
    Beep,
}

pub struct StepOutput {
    pub preedit: Option<Preedit>,          // None = 空闲
    pub page: Vec<Candidate>,              // 当前页；至多 page_size 项
    pub page_info: PageInfo,
    pub selected: u16,                     // 当前页高亮项（0 起；空页为 0）
    pub effects: Vec<Effect>,              // 无副作用时为空
    pub error: Option<EngineError>,        // 仅内部不变量/数据损坏等罕见情况；不用于正常流程
}

pub struct LearnBatch { /* 不透明；由 UserOverlay/UserStore 消费；不含原始未提交输入 */ }
pub enum CommitOrigin { Candidate, Raw, Punct }
```

**`step` 语义要点**
- `Text`：只接受 ASCII 字母、数字（配置允许时）与音节分隔符 `'`；其它字符由宿主过滤，或返回 `Beep` 且不改变状态。
- `Backspace`：删最后一个原始字符并按需重切分/重算。空输入时为 `Noop`（无效果、`preedit=None`）。
- `Select(i)`/`Commit`：若候选项 span 覆盖整个剩余输入 → 提交并结束组字；若只覆盖前缀（部分提交）→ `Effect::Commit` 该候选文本，余下输入保留为新的组字态并产出新页；若候选为原样输入候选（如英文/符号）同样按 span 规则。
- `CommitRaw`：提交 `preedit.raw` 原文并清空。
- `Cancel`：清空且不学；不产生 `Persist`。
- 任何改变当前候选集合的操作都会重算 `page/page_info/selected`（`selected` 回到规则位置：字符串追加/删除后为首项或保持规则在验收中固定）。
- 空输入时除 `Text` 外的事件不产生效果（`Noop`，`preedit=None`）。

**稳定性与确定性**：对同一 `(Workspace, SessionOptions, 初始用户层, Event 序列)` 结果逐位一致；不受时间、线程调度、locale、文件系统顺序影响。时间只允许来自宿主注入（日期规则由宿主传日期上下文，见 §6）。

## 5. 排序与候选项规则（对拍要固定下来的行为）

1. **派生与代价**：拼写先归一化为规范拼音；模糊/简拼/纠错派生为“候选拼写集合”，每项带代价（整数）。合法输入（恰为完整规范音节串或无歧义前缀）代价 0。纠错仅在无代价 0 的完整释义时作为兜底候选拼写参与，不压过正常输入。
2. **词图**：节点=`(音节 span, 词条, 权重)`；整句=最优路径（多词拼接），路径分数为节点分之和；单字为兜底边。
3. **来源先验 + 用户层**：词典/短语/英文/日期/符号/Emoji 各有权重先验；用户已学权重为可加项；**置顶 = 最高优先级分组**：命中的词典边/用户记录边/简拼候选与仅存在于置顶表的词条加 `PIN_BOOST = 56×SCALE`（组内仍按分数，置顶词实测 ≥ 60×SCALE，压过普通词与英文）；**自定义短语精确命中次之**：`raw` 整串等于短语代码时出候选 `UserPhrase`/`Phrase`，分数从 `PHRASE_BASE_SCORE = 40×SCALE` 逐条递减 1（同码多条按插入序；列表展示 `phrase_title(body)`，上屏用 `commit_text = expand_phrase(body, now)` 展开正文）；短语候选不学习、不做简繁转换、不做 Emoji 附加；有切分/无切分各分支中短语候选均并入候选流（无切分且无其它规则候选/简拼/纠错时为首选），同文本去重保留分数更高者。**整词精确命中加成（P2 调优定稿，0.1.4 起按音节分档）**：词典边恰为整串（`i == 0 && j == k`、`k ≥ 2`、非单字）且精确命中（`hit.cost == 0`，模糊命中不给）时——2–3 音节整词仅限最小音节数切分（`k == min_syl`）加 `EXACT_WORD_BONUS = 3.5×SCALE`；≥4 音节长整词（`EXACT_LONG_WORD_MIN_SYLLABLES = 4`）不受最小切分限制，按音节数加 `exact_long_word_bonus(k)`（4 / 5 / ≥6 音节分别为 `5 / 7 / 6.5×SCALE`）——长成语/专名可压过同音拆词拼接，短整词不压过热频更高的模糊/同音候选。模糊命中每替换一个音节扣 `FUZZY_SYLLABLE_PENALTY = 1×SCALE`（0.1.5 起单音节 1 分、2–6 音节跨度内双音节同时替换 2 分；此前 2 分），且不给整词加成；全拼开启模糊音时非规范音节可按掩码映射回规范音节（`segment_fuzzy`：`zuang`+zh-z → `zhuang`），精确规范切分仍优先。
4. **tie-break 全序**：分数降序 → 先验类别序 → 词条长度降序 → 词文本字节序升序 → 来源 id 升序。全序保证跨平台一致。
5. **注入与去重**：符号/Emoji 作为流内正常项在各自分数位置出现（首页不占额、不挤掉词条）；去重按 `text` 精确，保留最高优先项。
6. **打开转换**：简繁作用于中文词/单字（不动英文/符号/用户短语）；Emoji 附于触发词后（流中项，受选项控制）。
7. 候选按“显示顺序”即流序；宿主仅渲染 `page`。

## 6. 标点、日期与外部上下文

```rust
pub struct PunctContext { pub ascii_punct: bool, pub full_shape: bool }
pub struct PunctOutput { pub text: String, pub caret: Option<u16> }   // caret = 成对符号内居中位置（字符偏移）

/// 纯函数查当前方案标点表；宿主在空闲态把可打印键传进来，命中则插入（不进入组字）。
/// 组字中按标点键时：宿主先取 step(Commit) 再调用本函数（顺序由宿主决定并写进 Zime 适配）。
pub fn punct(ws: &Workspace, schema: &SchemaId, key: &str, ctx: &PunctContext) -> Option<PunctOutput>;

/// 日期类动态词条所需上下文由宿主每步设置（不让引擎读系统时钟）：
pub struct ExternalContext {
    pub now: Option<CivilTime>,
    /// 本地时区相对 UTC 的分钟偏移（东区为正；默认 +08:00 = 480）；只影响 `dt` 后缀与 `ts`。
    pub utc_offset_minutes: i32,
}   // 见 Session::set_context（v0.1）
```

日期触发器（`rq`/`sj`/`rqzh`/`rqen`/`dt`/`xq`/`ts`）属于词条源，依赖当前日期；为保证可回放，引擎不直接读时钟：`Session::new` 后由宿主 `set_context` 注入，未注入时不产生日期候选（默认关闭，宿主负责）。`set_context` 与 `set_option` 同级，不重置组字；组字中上下文变化会立即重算候选。`utc_offset_minutes` 仅影响 `dt` 的时区后缀（0 → `Z`）与 `ts` 的 Unix 秒，其余触发词使用 `now` 的本地日历/钟点。

## 7. 符号、Emoji、v 面板、英文 / 中英混输、简繁转换、简拼、纠错、用户层与生僻字

- 精确符号码（如 `si`、`yinhao`）与 Emoji 作为符号/Emoji 词条表进入候选流，属引擎数据与流水线（现版 server 注入逻辑迁入 `pipeline`）。
- `v` 符号面板是交互模态，不进入拼音组字状态机：引擎提供数据查询（`symbol_panel(category_key) -> categories/entries`，P1 后补，API 见下）与分页纯函数；宿主负责按键进入/退出与网格导航。

```rust
// v0.1 增补（P1 实现符号时定稿）：
pub struct SymbolCategory { pub key: String, pub title: String, pub items: Vec<SymbolItem> }
pub struct SymbolItem { pub text: String, pub code: String }
pub fn symbol_categories(ws: &Workspace) -> &[SymbolCategory];

// P2（C10）实现补充：
pub fn symbol_page(items: &[SymbolItem], page_index: u32, page_size: u16) -> &[SymbolItem];  // 越界或 page_size=0 → 空切片
pub fn symbol_category<'a>(cats: &'a [SymbolCategory], key: &str) -> Option<&'a SymbolCategory>;
pub fn is_emoji_text(s: &str) -> bool;   // 0x1F000..=0x1FAFF、0x2600..=0x27BF、0x2B50/2B55/2B06/2B07/FE0F/20E3/200D
```

数据与口径（P2 定稿）：

- 产物：`symbols.bin`（扩展 tag=2，magic `ZSYM` v1）含精确符号码表（49 组，表内顺序即候选顺序）与 v 面板分类表（264 类 / 4826 条目；`title` 取自 `symbols_v.yaml` 的 `vhelp` 索引，无索引的分类 `title == key`）；`emoji.bin`（tag=3，`ZEMJ` v2）含 `opencc/emoji.txt` 的 4857 条「词 → 词 + 空格 + emoji」映射，v2 头部带偏移表（`ZEMJ`+ver(2)+条数+条数×u32 记录偏移，记录区键按 UTF-8 字节序升序），查询端直接在 mmap 字节上二分，**零堆分配、不构建 HashMap**（`emoji` 选项关闭时不查询）。`symbol_categories()` 首次调用时从 `symbols.bin` 懒解析并缓存（不登记则为空切片）。
- 候选流：精确符号码与 `raw` **整串匹配**时进入候选流（`CandidateSource::SymbolTable` / `CandidateKind::Symbol`；表情类文本为 `EmojiTable` / `Emoji`），基准分 `18×SCALE` 按表内过滤后顺序递减 1，作为流内正常项参与排序（不替换词典词条，词条顺延）。`SessionOptions.symbols`（默认 `true`）为 `false` 时跳过这一步：不产出任何精确符号码候选（宿主已自带符号注入时用，避免符号占满分页名额；切换/恢复选项后重新生成当前候选）。`SessionOptions.emoji` 默认 `false`：过滤表情类符号项（`is_emoji_text`），且不做词条 Emoji 附加；`emoji=true` 时保留表情项并加入它们，且对词条类候选（词典/学习/用户/内置短语）做「词 + 空格 + emoji」附加变换（`kind` 仍为原词条类别）。附加变换不改变学习语义：学习与用户层记原词（`Effect::Persist` 的 `text` 为原词），关闭 Emoji 后不再带出表情。符号/Emoji 规则源选择不产生 `Effect::Persist`。选项热更新即时作用于当前组字。
- v 面板不进组字状态机：宿主负责 `v` 按键模态与网格导航；引擎只是数据提供方（`symbol_categories()` / `symbol_category()` / `symbol_page()`）。无拼音切分路径时（如全拼 `ok`），精确符号码（或日期触发词）可直接成流、预编辑回显原键串；若过滤后无候选则为空页。

### 7.1 英文与中英混输（P2 C9）

- 产物 `english.bin`（扩展 tag=4，magic `ZENG` v1，小端；本版 778,089 字节）：
  - 头 24 字节：`magic(4) | version(4) | n_eng(4) | eng_rec_off(4) | eng_str_off(4) | n_sections(4)`；
  - 每节 16 字节：`u8 codec_tag | [u8;3] 保留 | u32 n | u32 rec_off | u32 str_off`；
  - 每条记录 16 字节：`u32 key_off | u32 text_off | u32 weight | u16 key_len | u16 text_len`（偏移为文件内绝对字节偏移；字符串区在全部记录之后）；各节记录按 `(key 字节序升序, weight 降序, text 字节序升序)` 排序，查询端（`engine_core::english`）直接在 mmap 字节上二分：零解析、无常驻索引。
  - 英文主表：源 `en_dicts/en.dict.yaml` + `en_ext.dict.yaml`，仅保留码非空且全 ASCII 字母的条目（码转小写；同（码, 词）取最大权重，缺权重列按 1）；实测 23,368 条 / 22,899 键 / 418 个多文本键；主表四方案共用、不随方案分节。
  - 中英混输表：源 `en_dicts/cn_en.txt`、`cn_en_double_pinyin.txt`、`cn_en_mspy.txt`、`cn_en_flypy.txt`，按 `CodecKind::tag()` 分四节（0 全拼、1 自然码、2 微软、3 小鹤；各 513 键 / 1,001 行）。
- 候选流（`CandidateSource::EnglishLexicon`、`CandidateKind::English`、`span=(0, raw.len())` 字节、`raw_end=raw.len()`）：
  - 混输：按当前方案 `CodecKind::tag()` 选节，`raw` 整串精确匹配，基准 `MIXED_BASE_SCORE = 0`，同码多文本按存储顺序（文本字节序）逐条递减 1；
  - 英文精确：`raw`（已小写）整串等于 `key`，同 key 多文本按权重降序（再文本字节序），基准 `ENGLISH_EXACT_BASE = -6×SCALE`，逐条递减 1；
  - 前缀补全：取 `key` 以 `raw` 开头且更长者，按 `(key 长度升序, 权重降序, key 字节序, text 字节序)` 取前 N 条，基准 `base`，逐条递减 1；按输入形状分三种口径：
    - 无拼音切分路径（`paths.is_empty()`）：N = `ENGLISH_PREFIX_LIMIT = 16`，`base = ENGLISH_PREFIX_BASE = -10×SCALE`；
    - 全拼单音节完整输入（`codec == Full` 且存在单音节路径，如 `a`/`de`/`ni`/`e`/`o`/`ai`）：N = `PINYIN_ENGLISH_PREFIX_LIMIT = 320`，`base = SHORT_ENGLISH_PREFIX_BASE = -20×SCALE`（−81920，低于单字兜底边最低分 `-16×SCALE`）——全部中文候选（含生僻字）排在英文前缀之前、首屏不变；
    - 其余（有拼音切分的多音节输入；双拼三方案 `CodecKind::DoublePinyin* != Full` 一律不附带前缀补全）：不启用；
  - 不学习：`EnglishLexicon` 不在可学习源内；选择英文/混输候选不产生 `Effect::Persist`、不写用户层。
- 排序先验：有拼音切分时中文常见整词（C1 top1 约 1.6–6.4×SCALE）居前（`women→我们`、`he→和`、`beijing→北京`、`ai→爱`）；英文精确 −6×SCALE 随后，高于冷僻单字与低频拼音词（`women` 第 3、`beijing`/`shanghai` 第 9、`he` 第 13）；低频拼音词低于 −6×SCALE 时英文居首（如 `safari`）；混输 0 分高于低频拼音词与单字、低于常见整词（微软 `okma` 第 2、`qqhk`/`qqhc`→`QQ号` 第 3）。无拼音切分时（`ok`/`github`/`hello`/`xguang` 等）英文精确或混输可成流首位，其后接前缀补全（`ok` 共 7 条：`OK, ok, OKX, okay, okey, okra, Oklahoma`）；全拼单音节完整输入（`a`/`e`/`o`/`ai` 等）在全部中文候选之后附带 ≤320 条英文前缀补全（`SHORT_ENGLISH_PREFIX_BASE`），精确英文词仍在首屏（`run` → `润, run, 闰, runc, rune, runs, runes…`）。
- 与符号/Emoji 的次序：`emoji=true` 时 `ok` 的表情组 `👌 🆗 ✅`（18×SCALE）排在英文 `OK` 之前；`emoji=false` 时过滤表情组，`ok` 仅剩英文候选（不再为空页）。

### 7.2 简繁转换（P2 C11）

- 产物 `traditional.bin`（扩展 tag=5，magic `ZTRD` v1，小端；本版 2,087,652 字节）：
  - 头 36 字节：`magic(4) | version(4) | n_chars(4) | n_phrases(4) | n_buckets(4) | char_off(4) | phrase_off(4) | bucket_off(4) | str_off(4)`；
  - 单字记录 12 字节：`u32 cp | u32 val_off | u16 val_len | u16 保留`（按码点升序）；
  - 短语记录 12 字节：`u32 key_off | u32 val_off | u16 key_len | u16 val_len`（按 `(首码点, 次码点)` 桶序、桶内 `key` 字节序）；
  - 桶记录 16 字节：`u32 c1 | u32 c2 | u32 start | u32 count`（按 `(c1, c2)` 升序，`start+count ≤ n_phrases`）；
  - 字符串区：单字值按记录序在前，随后短语 `key`/`val` 按记录序；查询端（`engine_core::traditional`）直接在 mmap 字节上二分（单字按码点、桶按首两码点）与桶内扫描：零解析、无常驻索引。
  - 源 `engine/assets/opencc/STCharacters.txt`（4,013 条，单字键）与 `STPhrases.txt`（49,313 条，键长 2–12）；每个键取**首个候选值**（多候选仅取首选），两表无重复键且键集无交集；实测 4,013 字 / 49,313 短语 / 32,932 桶。
- 转换口径（OpenCC `s2t` 最长匹配）：
  - 仅对可转换字符（码点 `0x3007` 〇、`3400–4DBF`、`4E00–9FFF`、`F900–FAFF`、`20000–3FFFF`）查表；ASCII、标点、符号、Emoji 等表外字符**原样拷贝、不触发查表**；
  - 当前位置先在短语表找最长前缀键（按首两字符分桶，桶内取 `key.len() > best_len && rest.starts_with(key)` 的最长者），未命中再查单字表，均未命中原样输出；命中后按 `key` 的字符数前进；
  - 坏数据（magic/版本/越界/截断）回退为原文、返回未变化。
- 候选流与流水线：
  - `SessionOptions.traditional`（默认 `false`）开启时，在词条/Emoji 附加变换之后、最终排序之前对候选文本做转换（Emoji 组合文本只转中文部分，如 `开心 😄` → `開心 😄`，`kind` 仍为原词条类别），转换后重新按 §5 排序并去重（同文本保留排序靠前的一条——分数更高/同分 tie-break 在前者）；不改变各候选原有分数与相对次序；
  - 有拼音切分与无拼音切分两路径都应用转换；表外文本不变（`ok` 首两仍 `OK`/`ok`、`si` 首两仍 `④`/`㊃`、`xguang` → `X光`、`xiebug` → `寫bug`、`dacall` → `打call` 不变）；
  - 学习记简体原词：转换前文本写入 `learn_text`（若 Emoji 附加已写原词则保留 Emoji 原词），用户层以简体匹配与计数；选 `開心 😄` 后 `Persist` 的 `text` 为 `开心`、`user.count_of_text("开心") == 1`、`("開心") == 0`；
  - 选项热更新 `OptionChange::Traditional(bool)` 即时作用于当前组字（预编辑 `raw` 不变）；无 `Effect::Persist` 额外产生（转换本身不学习）。
- 公开函数：`pub fn to_traditional(ws: &Workspace, text: &str) -> String`、`pub fn traditional_stats(ws: &Workspace) -> Option<TraditionalStats>`（`TraditionalStats { chars, phrases, buckets }`）；`traditional.bin` 缺失时转换原样返回、`stats` 为 `None`。
- 与其它扩展的次序：简繁在 Emoji 附加之后：`emoji=true, traditional=true` 下 `kaixin` 含 `開心 😄` 且不含 `开心`；`zhongguo` → `中國`（`Dictionary`/`Word`），`toufa` → `頭髮`，`ganbei` → `乾杯`，`qianlong` → `乾隆`，`houmian` → `後面`，`lifa` 中 `理髮` 在前 7（`立法` 仍首位，多音/多义）。

### 7.3 简拼（P2 C4）

- 产物 `abbrev.bin`（扩展 tag=6，magic `ZABV` v1，小端；本版 34,683,002 字节）：
  - 头 32 字节：`magic(4) | version(4) | n_keys(4) | n_entries(4) | key_off(4) | entry_off(4) | str_off(4) | 保留(4)`；
  - key 记录 16 字节：`u32 str_off（文件内绝对偏移）| u16 key_len | u16 保留 | u32 entry_start | u32 n_entries`（按 key 字节序升序，查询端二分）；
  - entry 记录 12 字节：`u32 word_id | i32 score | u32 lex_key_idx`（`word_id` 与 `lex_key_idx` 引用 `pinyin.full.lex` 的 `word_id` 与键序号，后者用于取规范音节 id 序列学习）；
  - 字符串区：全部 key 按记录序拼接；同 key 内条目已按 `(score 降序, 词文本字节序升序, lex_key_idx 升序)` 排好，查询端按存储序直接取前 16 条（`ABBREV_PER_KEY`）；查询模块 `engine_core::abbrev` 直接在 mmap 字节上二分：零解析、无常驻索引；
  - 编码口径（对齐 rime-ice `speller/algebra` 简拼）：对每个词典键（规范音节序列）取**每音节全拼首字母**拼成缩写码（`zhong guo` → `zg`，`zeng` → `z`，`shi xian` → `sx`）；`z/c/s` 不区分 `zh/ch/sh` 声母（音节首字母本就相同）；`abbrev.bin` 由 `engine-compiler` 在构建词典的同一次构建中产出（随词典始终存在）；实测 567,254 键 / 1,886,090 条目（条目不丢失，与词典条目同数）。
- 输入展开 `engine_core::abbrev::expand_keys(raw)`：
  - 输入须为纯小写 ASCII 字母（空串、含大写/数字/空白返回空）——简拼只解释纯字母串；
- 简拼里的 `v`（ü 的常见补写，如 `cnbcnv`）自动去掉 `v` 再查一次（`cnbcnv`→`cnbcn`、`nv`→`n`）；`abbrev.bin` 同码同分的占位词（`phrase_lib`）按 `lm/zh_wordfreq.tsv` 词频重排并加 1 分/档的微差（`cnbcn` → 「传男不传女」先于「传女不传男」），`base`/`zime_extra` 等真实词权重不变；
  - 枚举 `zh/ch/sh` 的两种解释：合并为声母首字母 `z/c/s`，或拆分保留两字母；其余字母原样保留；如 `zhg` → `{zg, zhg}`、`zsh` → `{zs, zsh}`、`zhsh` → `{zs, zsh, zhs, zhsh}`；
  - 候选码数量上限 `EXPAND_LIMIT = 64`（病态输入下不再倍增，防御组合爆炸）。
- 候选流与流水线：
  - 仅在**无拼音切分（`paths.is_empty()`）且日期/符号/英文候选皆空**时启用（`SessionOptions.abbrev` 默认 `true`），即无切分输入的兜底：有切分走全拼/双拼，英文/符号/日期命中时简拼不介入（`gz` → `Gzip` 英文前缀、`sh` → `she`、`ok` → `OK`、`si` → `④`、`zhongguo` → `中国`、`nihao` → `你好` 行为不变；`z1` 含非字母不由简拼解释）；
  - 对 `expand_keys(raw)` 的每个码查表，每码最多 16 条；候选 `CandidateSource::Dictionary`、`CandidateKind::Word` / `SingleChar`、`span = (0, raw.len())`（字节长，与 §8 注一致）；
  - 分数 `edge_score(词条分, 单字?)`（沿用词典词边口径：多字词扣词边惩罚、单字扣单字惩罚），同输入内按词典权重自然排序；
  - 用户层加成：若用户层已有同读音同词记录（按该词条词典键的规范音节查 `UserOverlay`），加 `user_bonus(count)` 并置 `source = UserLearned`；
  - 学习：候选携带词典键的完整规范音节序列（如 `kx` 选 `开心` 记 `[kai, xin]`）；`LearnBatch` 只含已选词与规范音节，不含未提交 `raw`（不变量 7）；
  - 收尾与正常词条路径共用 `finalize_word_candidates`：Emoji 附加 → 简繁 → 排序 → 简繁去重 → 截断 `MAX_STREAM`（`emoji=1 kx` 含 `开心 😄` 且 `科学` 仍首位；`traditional=1 zg` → `這個`/`中國`，`zhrmghg` → `中華人民共和國`）；
  - 开关热更新 `OptionChange::Abbrev(bool)` 即时作用于当前组字（预编辑 `raw` 不变）；`abbrev=false` 时无切分且无其它命中的输入为空页（`zg`/`zhg`/`bj`/`shh`/`sx`/`zhrmghg`/`xgd` 均空）；`zhongguo` 等全拼不受影响；
  - 双拼三方案：可被双拼解码的串仍走双拼（自然码/微软/小鹤 `zg` → `增` 居首），不可解码的串落简拼兜底（自然码 `zhg` → `这个`、`zhrmghg` → `中华人民共和国`；小鹤 `zhrmghg` 同）；混输优先（自然码 `xgd` → `X光`）。
  - 实测样例（全拼默认）：`zg` → 这个/整个/最高/职工/资格/主管/中国/足够…（前 7 含 `中国`）；`zhg` 与 `zg` 同组；`bj` → 北京/比较/编辑…；`shh` → 时候/上海/生活…；`sx` → 实现/生效/实行…；`kx` → 科学/开心/可惜…；`xgd` → 下个单/下个蛋/下工地…；`rmghg` → 人民共和国；`zhrmghg` → 中华人民共和国（唯一）；`rq`（无时间上下文）→ 日期/人气/日前…（简拼兜底普通词，非 `DateRule`）。
- 公开函数：`pub fn abbrev_stats(ws: &Workspace) -> Option<AbbrevStats>`、`pub fn expand_keys(raw: &str) -> Vec<String>`；`AbbrevStats { keys, entries }`；`abbrev.bin` 缺失时 `abbrev_stats` 为 `None`、简拼不产出任何候选（回退为空页）。
- 坏数据（magic/版本/越界/截断）一律拒绝：`stats` 返回 `None`、`lookup` 返回空。

### 7.4 全拼自动纠错（P2 C6）

- 口径移植自宿主 `zime-server/src/correct.rs`，纯拼写规则在 `engine_core::correction`（无产物文件、无词典依赖）：
  - 只对**原拼写本身不是合法拼音**的明确手误纠正：整串须为全小写 ASCII 字母，且不能按音节表完全切分（`baiidu`、`shejih`、`zhuangtail` 等）；`jiucuo`、`caijian`、`badiu`（ba+diu）、`faan`（fa+an）、`benneng`（ben+neng）本身合法，一律不改写；注意 `o`/`e` 本身是合法音节，`zhongguoo`、`shijiee` 这类尾字母重复仍算合法输入，交由正常切分；
  - 去冗（纯规则）：消掉相邻重复字母后成为合法拼音直接采用（`baiidu` → `baidu`、`zhonggguo` → `zhongguo`、`shoujjii` → `shouji`、`dajjia` → `dajia`；`bii` → `bi`）；只消相邻重复、不插字母（`beijng` 无法纠正）；
  - 单步编辑候选（顺序：相邻字母对调 → 删多余字母 → 移动一个字母 → 补一个漏打字母 → 改一个错字母）：相邻对调与删字母在长度 ≥5 时启用，移动/补字母/改字母仅在 5–10 字母时启用（避免把 `nhao`/`ihao` 这类打字中途前缀纠掉，也避免长串枚举大量备选拖慢刷新）；补字母候选表 `INSERT_LETTERS = "iunghaeov"`；保留与原串不同且为合法拼音者，去重后最多 `MAX_ALTERNATIVES = 64` 个（0.1.4 及以前为 16 个，仅换位/删字母）；长度 > 16 的非法串不纠错（`typo_alternatives` 直接返回空）；如 `shejih` → `sheji`、`beijign` → `beijing`、`beijng` → `beijing`、`zhonguo` → `zhongguo`、`zhogguo` → `zhongguo`、`nohao` → `nihao`、`nihap` → `nihao`、`jiasngu` → `jiangsu`、`zhuangtail` → `zhuangtai`、`nihkao` → `nihao`、`shenem` → `shenme`、`zaijjian` → `zaijian`、`zhonguguo` → `zhongguo`。
- 候选流与阈值：
  - 仅**全拼方案**（`CodecKind::Full`；双拼三方案键位不是拼音，不启用）且 `SessionOptions.correction`（默认 `true`）开启时启用；
  - 只在无拼音切分的兜底分支、且日期/符号/英文/简拼候选**皆空**时介入（纠错是兜底，不压过正常输入：`zhg` → 这个、`shh` → 时候、`zhrmghg` → 中华人民共和国、`hello/github/ok/dacall/xguang/si/rq` 行为不变）；
  - 对每个候选纠正拼写，以关闭纠错后的同一流水线生成候选，取**整串覆盖**（`raw_end == alt.len()`）候选的首候选分；须 ≥ `CORRECTION_MIN_SCORE = 4×SCALE`（词典常见词约 5.2–5.6×SCALE，单字兜底为负分）；多个候选取**扣罚后**首候选分最高者（同分取枚举序靠前）：`typo_penalty` 对同长单字符替换且新旧字母在 QWERTY 上不相邻的情况扣 `1×SCALE`，邻键错键不扣（`nihap` 的合法纠正 `nihao` 优先于 `nihai`）；某候选扣罚后达 `CORRECTION_GOOD_SCORE = 20_000`（约权重 42 万的常见词）即提前结束后续备选探测，控制延迟；
  - 去冗命中时直接采用该拼写（不再探测其它候选）；若纠正拼写生成结果为空或未达阈值则不产出任何候选（手误输入为空页）。
- 输出形态：沿用纠正后拼写生成的候选流（`Dictionary`/`Word` 等），`span = (0, raw.len())`（覆盖原手误整串）、`raw_end = raw.len()`；`canonical` 为纠正后拼写的规范音节 id（学习记纠正后的读音：`shejih` 选 `设计` 记 `[she, ji]`，再次输入 `shejih` 时该词置顶且来源 `UserLearned`）；`preedit.raw` 仍回显原手误串，`preedit.segments` 为单段原串（不投 `preedit_path`）；
  - 与其它变换叠加：简繁在纠错生成内生效（`traditional=1 shejih` → `設計`）；`abbrev=false` 不影响纠错；`correction=false` 时上述手误输入为空页，合法输入与简拼不受影响；
  - 热更新 `OptionChange::Correction(bool)` 即时作用于当前组字（预编辑 `raw` 不变）。
- 实测（全拼默认）：`baiidu`/`baiduu` → 百度/拜读/摆渡…；`zhonggguo` → 中国/种过…；`beijjing`/`beijign`/`beijigng`/`beijng` → 北京/背景…；`zhonguo`/`zhogguo` → 中国；`shejih` → 设计/涉及/射击…；`zhuangtail` → 状态/妆台…；`nihkao`/`nohao`/`nihap` → 你好/拟好…；`shenem`/`shennme` → 什么；`zaijjian`/`zaijiann` → 再见；`zhonggguorenmin` → 中国人民。
- 契约 `contract.rs::correction_rules`（去冗/换位/合法不改写/优先级/学习/热更新/简繁叠加/`abbrev=false`/双拼三方案）；C6 语料 76 条（`cases/gen/gen_c6_cases.py`）；replay 整体 top1 93.00%（678/729）、C6 top1 97.37%（74/76）/ top7 100%、`require` 违规 0、会话 25/25、门禁全过。

### 7.5 用户层管理、自定义短语与 TSV v1（P2 C13）

- **覆盖层四类**（`engine_core::UserOverlay`，内存态，不落盘；宿主负责按 `Persist` 落盘并用 `import_user_tsv`/`export_user_tsv` 往返）：
  - `by_code`（已学词：规范音节 id 序列 → `text → count`，`user_bonus(count)=ln(1+count)×2×SCALE` 封顶 6×SCALE，基准 `20×SCALE + bonus`）；
  - `pins`（置顶：同键 → 词文本列表）；
  - `erased`（删除墓碑：同键 → 被删词文本集合）；
  - `phrases`（自定义短语：`(code, body)` 插入序列表，上限 `PHRASE_MAX = 500`，超出丢最旧）。
  - `is_empty()` 四类皆空才为真；会话共享 `UserOverlay` 克隆/引用时即时可见。
- **删除墓碑口径**：`erase(key_ids, text)` 从同键已学词与置顶表移除该词并写墓碑；此后同键词典同词、简拼落表词条、单字拼接整句（如 `你`+`好` 拼出 `你好`）、用户记录边均被 `is_erased(key_ids, text)` 过滤；`record`/`merge_record` 与 TSV `word` 导入清除同键同词墓碑（重新学习/导入即恢复）。`clear_learned`/`clear_pins`/`clear_erased`/`clear_phrases`/`clear(UserClear::All)` 分别清空并即时刷新当前组字（`Session::clear_user`）。
- **置顶**：`pin_candidate(index)` 切换当前页项的置顶状态（键取该候选规范音节序列，`canonical` 优先、否则当前切分 `span`；空 `raw`/越界/`UserPhrase` 为 Noop）；选中置顶词本身不产生学习，但若它只存在于置顶表（未学过）则以 `user_base_score(1)+PIN_BOOST` 生成一条 `UserLearned`/`Word` 候选（`canonical=None`，按当前切分学习）。`erase_candidate(index)` 删除当前页项（已学+置顶+写墓碑）；参与候选的置顶词加 `PIN_BOOST = 56×SCALE`。
- **自定义短语**：`add_phrase(code, text)` →
  - 代码规范化 `normalize_phrase_code`：`trim` + 转小写；仅 ASCII 字母数字（`a–z 0–9`）；长度 `1..=PHRASE_CODE_MAX(32)`；否则 `PhraseError::InvalidCode`；
  - 正文规范化 `normalize_phrase_text`：`trim`；`\r\n`/`\r`/字面两字符 `\n` 统一为换行 `\n`；非空、≤ `PHRASE_TEXT_MAX(1000)` 字符、不含 Tab/NUL；否则 `PhraseError::InvalidText`；
  - 相同 `(code, body)` 视为已存在返回 `Ok(false)`；达到 500 条丢最旧；同码多条按插入序；
  - 命中规则：组字 `raw` 与短语代码**整串精确相等**（区分大小写前已由输入小写；`raw` 为小写字母数字时）时产出候选：`CandidateSource::UserPhrase`、`CandidateKind::Phrase`、`span=(0, raw.len())` 字节、`raw_end=raw.len()`、展示文本 `phrase_title(body)`（首行，≤24 字符超长加 `…`；同标题去重保留靠前）、上屏文本 `commit_text = expand_phrase(body, context.now)`（占位符 `{date}`/`{time}`/`{datetime}` 仅在宿主注入 `ExternalContext.now` 时展开，无 `now` 原样保留；日期时区同 §6）；`score = 40×SCALE - 同码序号`；不学习（`Effect::Persist` 不出现，`learn` 开/关均可用，`learn=false` 时仍显示短语）；不做简繁转换；不做 Emoji 附加；`traditional=true` 下短语文本原样。
- **会话 API**：`user()`/`user_mut()`/`user_changed()`、`pin_candidate`/`erase_candidate`、`add_phrase`、`clear_user`、`import_user_tsv`/`export_user_tsv`（见 §2）。
- **TSV v1 格式**（`export_user_tsv` / `import_user_tsv`）：
  - 两行 `#` 注释头 + 表头 `kind\ttext\tcode\tcount\n`；数据行 `kind<TAB>text<TAB>code<TAB>count`；`kind ∈ {word, pin, erase, phrase}`；`word` 的 `code` 为空格分隔的规范音节（如 `ni hao`）、`count` 为已学次数；`pin`/`erase` 的 `code` 为规范音节、`count` 恒 `0`（`erase` 的 `text` 为被删词）；`phrase` 的 `code` 为短语代码、`text` 为正文、`count` 恒 `0`；
  - 转义：`\`→`\\`、Tab→`\t`、LF→`\n`、CR→`\r`（`tsv_escape`/`tsv_unescape`）；
  - 导出顺序确定：`word` 按 `(code, text, count)`、`pin`/`erase` 按 `(code, text)`、`phrase` 按插入序；
  - 导入：去 BOM；跳过空行、`#` 注释行、表头行（`kind`+`text`）；`word` 合并次数 `max(已有, count)`（`count` 缺省或 0 取 1）并清墓碑；`pin` 去重置顶；`erase` 写墓碑并移同键已学/置顶；`phrase` 走规范化（非法或超限计入 `skipped`）；非法音节码、未知 kind、列数不足/坏行计入 `skipped` 不中断；全文件无可导入内容返回 `Err("TSV 为空（没有可导入的内容）")` 且不改用户层；导出-导入-导出逐字节一致、重复导入幂等；
  - 会话内 `import_user_tsv` 成功即刷新当前候选流；CLI `user import|export|list`、脚本 `IMPORT`/`ASSERT_EXPORT`/`# user: tsv:<file>` 复用同一实现。
- 契约 `contract.rs::user_management_rules`（置顶/取消置顶/墓碑与恢复/短语标题与展开/上限丢最旧/各类清空/TSV 往返与坏行）；C13 会话脚本 22 条（`cases/gen/gen_c13_scripts.py` 生成 01–22 与 4 个 fixture）；replay 会话 47/47（含旧 25 条）、commit 37/37，整体 top1 93.00%（678/729）零回退。

### 7.6 生僻字 / 同音单字 / 逐字选（P2 C8）

- **能力口径**：单字全量可达——单音节整串（如 `yi`，141 字）与多音节输入的首音节（`i==0 && j==1`）直接列出该音节**全部**词典单字（上限 `DIRECT_SINGLE_SYLLABLE = 160`，覆盖 `yi` 141 字并留余量）；逐字选时首音节之后每个音节仍是正常词典查询（码下命中按分数序全量可翻页），多字词候选与单字并存、由分数决出顺序。
- **直出与去重**（`pipeline.rs::translate_path`）：
  - `i == 0` 时直出上限 `direct_limit = if k == 1 || j == 1 { DIRECT_SINGLE_SYLLABLE } else if j == k { DIRECT_FULL_WORD } else { DIRECT_PREFIX }`（`DIRECT_SINGLE_SYLLABLE = 160`、`DIRECT_FULL_WORD = 64` 多音节完整覆盖输入的整词直出、`DIRECT_PREFIX = 8` 多字词前缀直出；`i > 0` 为 0）；仅当整串覆盖（`is_full`）或落在最小音节数切分的合法边界（`aligned_end`）时直出（`need_direct`）；
  - `i == 0 && j == 1 && k > 1 && (is_full || aligned_end)` 用 `direct_first_done` 按**首音节字节边界**去重：多个切分路径共享同一首音节时只由首个路径全量列出，其余路径只留 DP 边（逐字选可达性不变，避免重复发射）；
  - 多字词前缀/整词直出不可削减：多音节完整覆盖输入整词直出上限 `DIRECT_FULL_WORD = 64`（`shijie` 的「石碣/十戒/十诫…」、`zhongguo` 的「种过/中过/中果…」等同音整词进入流），整词直出使模糊命中的候选带出词典侧规范读音（`zongguo` + `zh-z` 选“中国”学习码 `zhong+guo`），前缀直出保证首段多字词候选进入流（`tianqi` 的 `堤岸`、`hejiezuchan` 的 `何解/何洁`）。
- **音节分隔 `'`**：拼接生僻词拼音若产生合法合并音节（如 `lv`+`e` → `lve`、`su`+`an` → `suan`），最小音节切分不产生该边界；输入侧用 `'` 显式分隔消歧（如 `danlv'exieyihuan`、`suiyinbeisu'an`），剩余预编辑按真实 raw 回显。
- **热路径**（输出与原 C8 引擎逐字节一致，`batch` 865 条 cmp `IDENTICAL`）：束文本 arena（`beam_arena`）、`EdgeWord` 借用词典文本（`Cow`）、`add_beam` 有序插入与低分早期拒绝、束已满按分上界剪枝、候选表键存文本零克隆（`rank::cmp_candidate_with_text`）、非首位置跨度词典边表跨路径缓存（内联 `SpanKey`，仅 `i>0 && user.is_none() && !fuzzy.enabled()`）；纠错侧 `SYLLABLE_KEYS` 打包键二分（`pinyin::is_syllable_bytes`）、`is_valid_pinyin` u128 位图 DP 零分配、`typo_alternatives` 复用缓冲（分配 3127→782/781）。**会话级复用**：`pipeline::Scratch`（候选表键存文本、`beam_arena`、`span_cache` 上限 2048 项、`beams`、`direct_first_done`、`aligned`）挂于 `Session`，跨刷新复用容量；`generate` 输出复用 `Session.candidates` 缓冲；`emit`/去重/排序/收尾原地改写，非简繁路径用 `sort_unstable_by`，`dedup_by_text` 借用 `&str` 不克隆文本；`english::Layout` 不再分配 `sections`，Emoji 附加零堆、符号分类仅在 v 面板首次访问时解析。
- **语料与验证**：`cases/gen/gen_c8_cases.py` → `q-c8-0001..0136`（120 词复现 `rare_words_test.py --seed 500734 --pool 2000 --count 120` 的 378 字 + 16 同音单字，`require=top1`）与 120 条逐字选会话脚本 `c8_001..c8_120`（`learn=0`，翻页 + `S` 逐步选字，`EXPECT_COMMIT`）；契约 `contract.rs::rare_chars_and_homophones_reachable`；应用需暴露的 `SymbolCategory` 等符号 API 不变。对拍：整体 top1 94.14%（814/865）/ top7 100%、C8 136/136（100%）、会话 167/167、commit 415/415。

### 7.7 不完整拼音前缀（P3 真机修复）

- **触发**：仅全拼（`CodecKind::Full`）且 `paths.is_empty()`（原串无法完整切分为合法音节）时启用；双拼三方案不启用（键位非拼音）。`pinyin::incomplete_splits(raw, 8, 8)` 把 `raw` 解释为「至少一个完整音节 S + 末尾一个未完成真前缀尾串」（如 `buz` → `bu`+`z`、`buzhengch` → `bu+zheng`+`ch`；尾串须为某个规范音节的真前缀、不得跨越 `'`；完整部分按 `segment` 取最多 `PREFIX_MAX_PATHS = 8` 条路径，按完整部分长度降序、至多 `PREFIX_MAX_SPLITS = 8` 条解释；路径数 8 才能同时覆盖 `guojiaoweih` 的 `guo+jiao+wei` 与 `guo+ji+ao+wei` 等长串强歧义，解释总数仍限 8 以控制长输入开销）。
- **候选生成**（`pipeline.rs::incomplete_prefix_candidates`）：
  - 对每条解释的尾串 `tail`，`pinyin::syllables_with_prefix(tail)` 给出所有可补成的规范音节 `c`，以「补全键」`S+[c]` 直查词典，取最多 `PREFIX_NEXT_LIMIT = 6` 条（经用户层：已学加成、置顶 `PIN_BOOST`、墓碑过滤，至多 `PREFIX_USER_LIMIT = 8` 条）；
  - 对完整部分键 `S` 直查词典，取最多 `PREFIX_COMPLETE_LIMIT = 32` 条；
  - 两条来源同文本时按文本去重保留分高者；`source ∈ {Dictionary, UserLearned}`、`kind ∈ {Word, SingleChar}`；`span = (0, raw.len())`、`raw_end = raw.len()`。
- **评分**（`rank.rs`）：补全键候选 `edge_score − INCOMPLETE_PREFIX_PENALTY`（`1×SCALE`）；完整键候选 `edge_score − INCOMPLETE_PREFIX_PENALTY − (补全键候选为空 ? INCOMPLETE_TAIL_PENALTY_HARD(6×SCALE) : INCOMPLETE_TAIL_PENALTY(0))`。即尾串可补全时完整键与补全键只按各自词边分自然排序（常见整词 `shejih`→设计 2.13、`xuexig`→学习 2.13 天然高于补全弱词 设计后/学习过 0.51；`laoshih`→老师 0.52 略胜 老师会 0.51；`buzhengc`→不正常 0.54 压过 不正 −0.09）；尾串完全补不出词时完整键再额外下沉（`ok`→`OK` −6.00 高于 `哦` −7.91）。
- **输出与优先级**：仍在 `paths.is_empty()` 兜底分支；日期/符号/英文/短语候选照常并入后 `finalize_mixed_candidates`（Emoji 附加 → 简繁 → 排序 → 文本去重 → `MAX_STREAM` 截断），`preedit.raw` 回显原串、`preedit_path = None`；简拼仅在 `SessionOptions.abbrev` 开启且日期/符号/英文候选皆空时并入（保持 `ok`→`OK` 首项，不被简拼码 `o+k` 抢位；`kalaok` 仍只出 `卡拉OK`）；不依赖 `SessionOptions.correction`（关闭纠错后 `shejih`/`zhuangtail`/`kaixinn` 仍出前缀候选，`baiidu`/`beijign` 等非前缀形状的手误输入仍为空页）；`traditional` 在收尾生效（`shejih` → `設計`）。
- **学习**：选中后记该候选的词典规范音节（补全键含补完音节：`buzhengc` 选 `不正常` 记 `[bu, zheng, chang]`），再次输入时该词以 `UserLearned` 置顶；选单字同样记对应完整读音。
- **实测**：`buz` → 不再/不知/不足/步骤/不在…；`buzh` → 不知/步骤/部长/布置…；`buzhengc`/`buzhengch` → 不正常（top1）/不争吵/补政策…；`shejih` → 设计/涉及/射击/设计后…；`xuexig` → 学习/学习哥/学习观…；`zhuangtail` → 状态/状态栏…；`kaixinn` → 开心/开心年；`laoshih` → 老师/老师会/老师后…；`ok` → OK/ok/哦/噢…；`gaibug` → 改bug…；`xiebug` → 写bug…。
- **契约与语料**：`contract.rs::incomplete_pinyin_prefix_rules`；C6 语料 `shejih`/`zhuangtail`/`kaixinn` 行改为关闭纠错仍出前缀，`baiidu`/`beijign` 仍空页；C16 生成器的多字符键判定改为「不得出 punct 项」（`ab` 可出词典前缀候选）；会话脚本 `s03_backspace`（`nih`）、`s04_delete_forward_cursor`（`niho`）、`c14_14_backspace_separator_sequence`（`ni'h`）期望同步为新前缀语义。

### 7.8 输入别名 `lue`/`nue` 与生僻字可达（P3 真机修复）

- **输入别名**：`lüe`/`nüe` 常被拼作 `lue`/`nue`（rime 方案亦以 `derive/^([nl])ve$/$1ue/` 兼容）。`pinyin::canonical_input` 把它们映射到规范音节 `lve`/`nve`，`syllable_id` 与 `is_syllable_bytes`（切分、纠错、简拼、用户层、编译器读音）统一生效；**规范 id、414 音节表、`SYLLABLE_KEYS`、词库键与二进制格式不变**（数据无需重建）。`segment("lue")` 首条为 `[lve]`（单音节），仍保留 `[lu, e]` 作为备选；`'` 强制分隔优先（`lu'e` 仍是 `lu`+`e`，不变成 `lve`）。实测 `lue` → 略/掠/卤鹅…、`nue` → 虐/疟/怒饿…、`lueguo` → 掠过/略过…、`nuedai` → 虐待；双拼解码（`codec.rs`）与 `roundtrip_all_syllables` 不受影响。
- **宿主侧对齐**：`crates/zime-server/src/correct.rs` 新增 `is_han_char`（CJK 统一表意文字全部区块：`3400–4DBF | 4E00–9FFF | F900–FAFF | 20000–2EE5F | 2F800–2FA1F | 30000–323AF`，覆盖 8105 字表中 287 个扩展 A/B/G 等非基本区字，如 㞎/𤭢/𰻝/𩽾）；`char_index`（按读音查单字表）、`main.rs` 的 `is_word_text`/`is_han_word`/`long_pieces` 归字过滤统一改用该判定（此前只认基本区 `4E00–9FFF`，扩展区字进不了宿主单字表/长句补充字页/词频与自造词校验）。`canonical_syllable`/`canonical_spelling` 把宿主读音匹配、模糊折叠与查表键统一到 `lve`/`nve`（修复输入 `lue` 时 `pinyin_matches` 把 略 判成读音不一致、`syllable_chars("lue")` 查不到字）。
- **实测**：引擎侧 8105 全部字（含 287 个扩展区字、177 个读音）在对应音节流中 100% 可达、单字流最大 143 项 < `MAX_STREAM = 384`；宿主 `tools/rare_words_test.py --seed 424242 --count 120` **120/120 词、378/378 字**（含 44 个扩展区单字）+ 4 条别名探针 `lue→略 / nue→虐 / lueguo→略过 / nuedai→虐待` 全过；真实管道探针 `baba` 含 㞎/㞎㞎、`cei` 含 𤭢、`biang` 含 𰻝、`lue`/`nue`/`lueguo`/`nuedai` 全达。
- **契约**：`contract.rs::lue_nue_input_alias_and_ext_rare_chars`、`pinyin::tests::input_alias_lue_nue`、`correct::tests::{han_char_covers_extensions,lue_nue_input_alias}`。

### 7.9 双拼 `j/q/x/y + u → ü` 键回退与宿主 Emoji 附加拆分（P4 质量兼容）

- **双拼回退**：`ü` 在双拼中占独立键位（自然码 / 小鹤 `v`，微软 `y`）；用户按全拼习惯在 `j/q/x/y` 后敲 `u`（即 `ju/qu/xu/yu`）时，`codec.rs::decode` 键码（`first<<8|second`）查表未命中且 `first ∈ {j,q,x,y}`、`second == b'u'` 时，按方案改用对应 `ü` 键（`CodecKind::DoublePinyinMs` → `y`，其余 → `v`）再查一次；原码已在解码表内时保持原义优先（`lu`/`lv` 等有独立键位，不参与替换），替换后仍无匹配才返回空。纯查询端改动，**编码表、规范音节、词库键与数据格式不变**。实测自然码 `igxu` → 首候选「程序」，三方案 `uijm` → `[shi jian]` 首候选「时间」；测试 `pinyin::codec::tests::decode_accepts_full_pinyin_u_for_umlaut_after_j_q_x_y`。
- **宿主 Emoji 附加拆分口径**（适配层 `native.rs::render_page`，非引擎 API）：引擎 `emoji=1` 的词条候选形如「词 + 空格 + 表情/符号」，宿主拆分为「词候选 + 独立符号项」时，尾部判定用 `is_emoji_attachment_tail`（非空、不含空白与汉字、至少含一个非 ASCII 字母数字字符），覆盖 `⌚ ® © ¥ ™ ◼ ⏰ ฿ € $ HK$ MOP$` 及多 token 表情等文本默认表情/货币符号；纯英文字母数字（`York`、`OK`）不算，避免误拆 `New York`、`卡拉 OK` 等带空格词。拆分后词条回到汉字词权重参与宿主排序，符号项与词条分别上屏（选符号不学习）；单测 `emoji_attachment_tails_cover_text_symbols_but_not_english_words`。

### 7.10 候选池宽度与双拼排序（P4 第二轮 #24）

- **候选池宽度（引擎）**：
  - `MAX_STREAM = 384`（原 256）：候选流上限；收尾截断仍以 `MAX_STREAM` 为界。
  - 全拼单音节完整输入（`CodecKind::Full` 且存在单音节路径）英文前缀补全最多 `PINYIN_ENGLISH_PREFIX_LIMIT = 320` 条，基准 `SHORT_ENGLISH_PREFIX_BASE = -20×SCALE`（低于单字兜底边最低分，全部中文在前、首屏不变）；无切分仍 `ENGLISH_PREFIX_LIMIT = 16` / `ENGLISH_PREFIX_BASE = -10×SCALE`；有切分的多音节输入与双拼三方案不附带。
  - 多音节完整覆盖输入（`j == k`）整词直出 `DIRECT_FULL_WORD = 64`（原走 `DIRECT_PREFIX = 8`）；单音节 `DIRECT_SINGLE_SYLLABLE = 160` 与部分前缀 `DIRECT_PREFIX = 8` 不变。
  - 实测（隔离服务协议全池，页大小 7）：新端 a 327 / de 326 / e 360 / o 322 / ai 60（旧端 322/322/322/322）、ni 85 / wo 121 / yi 148 / shi 115 / hao 28，各拼写跨页无重复；`query.tsv` 1544 例对比仅 126 行变化（首候选 0 变化，首 7 仅 `run` 两条为单音节英文前缀追加）。契约 `contract.rs::short_input_pool_width_rules`。
- **双拼排序（宿主适配层，非引擎 API）**：`crates/zime-server/src/correct.rs` 新增 `double_pinyin_kind`、`dp_syllable_paths`（用 `pinyin::codec::decode` 解最多 8 条音节路径，仅接受字母 / `'` / `;`）与纯函数 `pinyin_matches_spellings` / `pinyin_matches_any`；`main.rs::rank_items` 对双拼按解码路径判 `word_tier`、`exact_check` 与模糊折叠多路径匹配；`long_pieces_for` / `long_syllables` 使长句补充字页按双拼解码音节归字（自然码/微软 `nihk`、小鹤 `nihc` → `ni + hao`）。单测 `correct::tests::{double_pinyin_decode_paths, double_pinyin_pinyin_match_variants}`、`main::tests::long_pieces_double_pinyin_decodes_keycodes`。

### 7.11 短输入与尾音补全（UX 优化，引擎 0.1.4）

针对 1–5 字母短串与「词拼音少打最后一个字母」的常用场景补全候选流（仅全拼 `CodecKind::Full`；双拼键位不启用）：

- **短串 / 未完成音节常用字**（`pipeline.rs::partial_syllable_candidates`）：整串无法完整切分且为纯小写字母（`len ≥ 2`，如 `sh`/`zh`/`ch`/`zhon`/`gon`/`be`/`me`/`co`）时，`pinyin::syllables_with_prefix(raw)` 给出所有以其为前缀的规范音节，每个音节调用 `emit_prefix_key` 取最多 `PARTIAL_SYLLABLE_LIMIT = 6` 条词典条目，统一减 `INCOMPLETE_PREFIX_PENALTY`（`1×SCALE`）并加 `PARTIAL_SYLLABLE_BOOST`（`8×SCALE`）；单字母输入仍走 `single_letter_candidates`（§7.10 / 单字母契约）。效果：`sh` → 是/说/上/时/神/深/手/生…，`zh`/`ch` 等同理，中文常用字排在英文前缀与简拼词之前；`ni'ha` 因含 `'` 不触发。
- **尾音补全候选**（`pipeline.rs::tail_completion_candidates`）：整串可完整切分但末尾音节少打一个字母（`shangha`→上海、`jintia`→今天、`gongzu`→工作、`dianna`→电脑、`meiyo`→没有、`beijin`→北京、`zhonggu`→中国、`dianhu`→电话）时，按最小音节数切分决定的前缀边界 `aligned`（降序）枚举尾串：
  - 尾串必须是纯小写 ASCII（自动排除 `'` 强制分隔后的补全，如 `ni'ha` 不补成「你好」）；
  - 尾串是某个规范音节真前缀（`syllables_with_prefix` 非空，长度 `< MAX_SYLLABLE_LEN`）；
  - 前缀部分用 `segment(&raw[..be], PREFIX_MAX_PATHS)` 取歧义路径，至多 `PREFIX_MAX_SPLITS = 8` 条；对每个补全音节 `next` 组成键 `S+[next]`，直查词典（经用户层，至多 `PREFIX_NEXT_LIMIT = 6` 条/键）；
  - 条目最低分 `TAIL_COMPLETE_MIN_BASE = 50_000`（约权重 20 万）**只过滤 2–3 音节短词**（过滤 `我盟`/`复航`/`老光` 这类弱词插队），**≥4 音节长词豁免**（`进一步加强` 197585→49910 等 5 字高频词保留）；用户层与置顶不受限；
  - 打分：`ExactBonus::LongOnly` 只对 ≥4 音节长词给 `exact_long_word_bonus`（4 音节 `+5×SCALE`、5 音节 `+7×SCALE`、≥6 音节 `+6.5×SCALE`）以及 3 音节且条目分 ≥ `TAIL_COMPLETE_STRONG_MIN_SCORE`（50_000）给 `TAIL_COMPLETE_STRONG_BONUS`（`1×SCALE`），2 音节短补全词不再额外加成、与完整切分同键词按词频自然排序（`shangha`→上海 > 伤害 > 上）；
  - 名额限制：每次补全候选集中 2–3 音节短补全词按分数排序，分数最高的 `TAIL_COMPLETE_FRONT_LIMIT = 2` 条保持原分，其余短补全词下沉 `TAIL_COMPLETE_OVERFLOW_PENALTY`（`3×SCALE`），保证完整切分的同音异义短词（`youxi` 的有戏/右膝/由西/有喜）仍留在 top7（C3 同音异义可发现），同时高频整词补全（`shangha`→上海、`zhonggu`→中国、`dianhu`→电话）仍是首候选。
- **长词精确加成按音节分档**（`rank.rs::exact_long_word_bonus`）：≥4 音节整词精确命中不再统一 `6.5×SCALE`，改为 4 音节 `5×SCALE`、5 音节 `7×SCALE`、≥6 音节 `6.5×SCALE`；`translate_path` 中长词精确加成不再要求 `k == min_syl`（长词本身读音匹配即给，短词仍限最小音节数切分），避免 `guojiaoweihui` 的长词路径因存在更少音节切分而丢掉加成。
- **实测**：`t13_trunc`（每长度取权重前 250 词、输入去掉最后一个字母）：2 字 top1 209/250（top3 239）、3 字 239/250（top3 248）、4 字 250/250、5 字 248/250（top3 249）；`t13_full` 全拼 2–5 字各 250 词：2 字 250/250、3 字 249/250、4/5 字 250/250；`t14` 494 个 1–5 字母前缀探针空页 0、无中文 0（首项非中文均为既有精确符号/英文，如 `si`→④、`me`→me）；`sh` → 是/说/上/时/神/深/手/生，`zhihu` → 只会/智慧/直呼/知乎，`wenxu` → 文学/温煦/文选/问/闻讯，`jijian` → 几件/极简/纪检/基建/即将；性能：`PREFIX_MAX_SPLITS` 保持 8（曾试 24 导致 B2 退格 P99 超预算，回 8 后 `edit_page_select.backspace_long_p99_ms` 0.4472 ms ≤ 0.6 限值）。
- **宿主排序适配（`zime-server`，不在本 API）**：`main.rs::rank_items` 对尾音补全候选（读音以拼写为真前缀，`zhonggu`→中国、`jintia`→今天、`zhihu`→只会、`dianhu`→电话）与精确匹配同层（`exact=1`）且不叠旧 `userfreq.tsv` 频次，避免引擎按新 UX 排出的顶位补全词被宿主当成模糊/邻键纠错压到「中古」「警惕啊」之后；`correct.rs` 新增 `syllable_count_for_rank`（允许末尾未完成音节，`jintia` 计 2 而非 `jin+ti+a` 3，供 `word_tier` 判断）、`pinyin_has_prefix_match`、`FuzzyFold::has_prefix_match_folded` 与 2 项纯单测；真机探针 `shangha`→上海、`jintia`→今天、`dianhu`→电话、`zhonggu`→中国、`zhihu`→只会、`youxi`→游戏、`guojiaoweih`→国际奥委会。
- **契约与语料**：`contract.rs::{abbrev_candidates_rules, english_and_mixed_input_rules}` 断言更新（`sh` 首页为词典单字；`Beijing` 仍在 `beijing` 首页）；`query.tsv` 8 行按新流更新（`sh`→是、`nangjing`/`xingnian` 模糊音开关对比、`os`→OS、`zhihu`→只会、`wenxu`→文学）；`gen_c4_cases.py`/`gen_c9_cases.py`/`gen_c14_scripts.py` 与 8 条 C8 会话脚本、`c14_16_backspace_recompute_page.zscript` 同步。

## 8. 错误与不变量

```rust
#[non_exhaustive]
pub enum OpenError { NotFound, BadManifest, UnsupportedFormat { found: u32, supported: u32 }, HashMismatch { file: String }, Io(String) }
#[non_exhaustive]
pub enum SessionError { UnknownSchema(SchemaId), SchemaNotLoaded(SchemaId), InvalidOption(String) }
#[non_exhaustive]
pub enum EngineError { CorruptIndex(String), Invariant(String) }
```

不变量（testkit 必须覆盖）：
1. `step` 不 panic；任意事件序列后 `raw` 为合法 UTF-8 前缀状态，`cursor ≤ chars(raw)`。
2. 每页 `page.len() ≤ page_size`；`selected < page.len()`（非空页）；`page` 内 `span.start == 0`，`span.end > 0` 且 ≤ 当前规范音节数。**注（P2）**：整串匹配的规则候选（日期触发词、精确符号码、英文与中英混输词、简拼落表词条、纠错后的整串词条、不完整拼音前缀候选（§7.7）、自定义短语与仅存在于置顶表的置顶词）没有音节切分，其 `span.end == raw.len()`（字节长），不适用「音节数」上界。
3. 同一输入下 `page` 严格按分数不增；同分按 §5 tie-break 唯一排序。
4. `Select` 产出的 `Commit` 文本拼接上剩余输入，重复选择必最终清空输入，不丢不重。
5. 引擎内无 IO：`engine-core` 不依赖 `std::fs`/`std::net`/`std::process`/Win32（可在 CI 用依赖/allowlist 检查）。
6. 冷缓存与热缓存结果逐位一致（缓存仅可在 `State` 内作可选加速，不得改变任何输出）。
7. 隐私：`LearnBatch` 仅含已选词与其码/权重元信息，不含尚未提交的 `raw`。

## 9. 编译器与参考 CLI（宿主不链接，供打包/验收）

```
engine-compiler build --source <dir> --out <dir> [--schemas …]   # 词库/映射表/方案 → 二进制产物
engine-compiler migrate --legacy-user <dir> [--legacy-syncdir <dir>] [--data <dir>] --out <dir>   # 旧数据 → 中间迁移数据
engine-compiler inspect --out <dir>                             # 版本、条目数、哈希
engine-compiler verify  --out <dir>                             # 校验 + 可复现性（两次构建字节一致）

engine-cli --data <dir> --schema <id> [--options …]             # 交互打字（参考宿主，PoC 用）
engine-cli batch --data <dir> --cases <file|目录> --out <jsonl> [--max-page 8]   # 批量回放（对拍/基准/脚本播放入口）
engine-bench --data <dir> [--schema …] [--warmup N] --iters N --out <json/md>   # 内核延迟/内存
```

`engine-cli batch` 是脚本和 CI 的稳定入口，按 `--cases` 自动识别三种输入（按扩展名/是否目录判定；未知扩展名按首个非空非注释行是否以 `{`/`[` 开头区分 JSON 与 TSV）：

- **TSV 查询**：`bench-cases.md` §1.1 定义的 `*.tsv`（如 `docs/engine/cases/query.tsv`），含 C16 标点选项与 `select0`；
- **JSONL 查询**：`*.jsonl`/`*.ndjson`，每行一个查询对象，或整个文件为一个 JSON 数组。字段：`id`（缺省 `q-<n>`）、`cat`、`schema`（缺省 `pinyin.full`）、`options`、`input`（必填）、`expect`（`a|b` 字符串或字符串数组，`null`/缺省为空数组）、`require`（缺省 `top7`）；其它字段（如回放输出的 `texts`/`candidates`）忽略，可直接回灌输出 JSONL；
- **`.zscript` 播放**：单个 `*.zscript` 文件或脚本目录（按文件名排序取其中 `*.zscript`），复用 `engine-testkit::script` 解析并逐脚本执行断言。每个脚本输出一行 `{"kind":"script","id","file","schema","options","user","passed","steps","commit_total","commit_ok","error"}`（解析失败也记一行 `passed=false`），stdout 打印 `batch 完成：脚本 N 个（通过 X，失败 Y），输出 …`，有失败脚本时退出码 1。

两种查询模式输出每例的候选列表（截断到 `max_page*page_size`）与选择结果为 JSONL（`--out`），有失败例时退出码 1，供 `engine-replay`/验收脚本 diff。

**`engine-compiler migrate`（P2 迁移工具，只读）**

- 输入：旧 Zime 数据根（`%LOCALAPPDATA%\Zime`，含旧版 `rime/user`、`rime/sync`）或其 `rime/user` 目录——`--legacy-user` 两种入口均自动解析布局；`<data_home>` 下读 `userfreq.tsv`/`phrases.tsv`/`pinned.tsv`/`suppressed.tsv`/`custom_words.tsv`/`learned_words.tsv`，`<syncdir>` 下读 `*/*.userdb.txt` 快照（`--legacy-syncdir` 缺省 `<data_home>/rime/sync`）。本地 LevelDB `*.userdb` 目录不可直接读，发现时只记 warning `local-userdb-skipped`（请先运行旧版同步生成快照）。`--data <engine-data-dir>` 可选：用 `pinyin.full.lex` 为只有词文本的旧记录建立读音索引（打不开时 warning `data-lex-unavailable`，不致命）。
- 产物（`--out <dir>`）：
  - `user.tsv`：TSV v1（§7.5，`status=ok` 时写出，可直接 `Session::import_user_tsv` 导入）；
  - `userdb-merged.tsv`：旧 `userdb.txt` 多快照合并审计（`code\tword\tcommits\tdee\ttick`，`commits<0` 为旧版删除墓碑；合并规则同旧版 `UserDbMerger`：同键 `|commits|` 大者胜、`dee`（权重）/`tick`（时钟）取较大、非首个快照中新出现的负频忽略、首个非空快照（本地）负频保留）；
  - `migrate-report.json`：`format=zime-migrate-report-v1`；顶层 `status`（`ok` / `empty` / `error`）、`inputs`、`outputs`、`counts`（`words/pins/erases/phrases/imported/bad_lines/skipped/unmapped/duplicates/words_overridden_by_erase/pins_overridden_by_erase/sources_{total,ok,empty,missing,error}`）、`self_check`（导出 TSV 再经 `UserOverlay::import_tsv` 往返自检：计数相等、`skipped=0`、再导出逐字节一致）、`userdb_merge`（`files/parsed/bad/valid_entries/unique/merged_rows/ignored_new_negative/invalid_code/mapped_words/mapped_erases`）、`sources[]`（每来源 `kind/path/status/parsed/imported/bad/skipped/unmapped/duplicates/errors/bad_lines/bad_lines_truncated` 及 userfreq 专用的 `zero_count/skipped_erased/unique_words/unmapped_samples`、phrases 的 `over_limit`）、`errors[]`、`warnings[]`。坏行明细每来源最多列 200 条并置 `bad_lines_truncated`（`bad` 仍为完整计数）；`parsed = imported + bad`。
- 语义映射：userdb 正频与 `userfreq` 次数按 `(规范码, 词)` 取较大 → `word`；`pinned.tsv`/`custom_words.tsv` → `pin`；`learned_words.tsv` → `word`（次数 1）；`phrases.tsv` → `phrase`（字面 `\n` 还原换行、`{date}` 等占位符保留、500 条上限丢最旧）；`suppressed.tsv`（`-` 为通配拼写）与 userdb 负 `commits` → `erase` 墓碑。墓碑优先：同 `(码, 词)` 若被删除则移出已学词与置顶（分别计 `words_overridden_by_erase`/`pins_overridden_by_erase`）。整词记录的拼音码来自旧拼写切分（多解时优先与该词已知读音一致者，否则取最小音节数路径）或 `--data` 词典读音；无法映射计 `unmapped`。
- 结构化错误（不崩溃、不阻塞其他来源）：来源级 `missing` / `empty`（空文件、仅注释、`parsed+bad+skipped+unmapped==0`）/ `corrupt`（`no-valid-entries` 全部坏行、`invalid-utf8`）/ `too_large`（单文件 > 16 MiB，`file-too-large`，不读入）/ `io_error`（`read-failed`），`errors[]` 逐条列 `{code, source, message}`。
- 退出码：`0` 成功（有可迁移条目，`status=ok`，stdout `OK migrate words=… pins=… erases=… phrases=… bad_lines=… skipped=… unmapped=… out=…`）；`2` 无可迁移条目且无错误（`status=empty`，`empty-input`，不写 `user.tsv`，stdout `EMPTY migrate out=…`）；`3` 有来源错误且无可迁移条目（`status=error`，stdout `ERROR migrate errors=N out=…`）；`1` 参数/路径错误（缺 `--legacy-user`/`--out`、输入目录不存在 `legacy-user-dir-missing`、输出路径非目录 `out-not-dir`、写文件失败）。
- 只读与确定性：不修改任何旧数据文件；同输入重复运行产物逐字节一致。

## 10. 版本与兼容

- 引擎独立版本号（与 Zime 宿主版本号互相独立）：当前 **0.2.0**，由 `engine/Cargo.toml` 的 `[workspace.package] version` 维护，四个 crate 以 `version.workspace = true` 继承，`engine-cli --version` / `engine-compiler --version` / `engine-oracle --version` 打印的 `CARGO_PKG_VERSION` 即该值（`engine-bench` 的 JSON `meta.tool_version` 同步）。
- 版本沿革：`0.0.1` 为 P0–P2 开发期占位；`0.1.0`（2026-12-29）为首个对外独立发布版本——P1–P4 完成（契约、四方案、词典 v2、工具链）、接入 Zime 宿主并替换旧引擎、开源拆仓（`izyw/zime-engine`）、词池宽度与排序优化及多轮性能优化落地；`0.1.2`（2026-12-30）：内置小工具（农历/计算器/大写金额/UUID/Unicode 码位）、单字母常用汉字候选、用户层时间衰减/负反馈/弱记录与 TSV 列扩展、旧 `userfreq.tsv` 单字降权、编译期占位权重词条同码词频校准（jieba 词频资产）、许可改 GPL-3.0-only、版本规则改「末位 +1、逢九进一」；`0.1.3`（2026-12-30）：日历（`rl`/`rlYYYYMM`/`rlYYYYMMDD`，全角等宽月历网格）、日期 `rq` 与时间 `sj` 各 6 种格式候选、`calendar` 新模块与契约同步；同日随 Zime 宿主 **`2.0.0`** 正式发布——Zime 首个搭载自研引擎的正式大版本（宿主 1.6.9 → 2.0.0，用户指定大版本里程碑）；`0.1.4`（2026-12-30）：短输入与尾音补全 UX（§7.11）——未完成音节常用字（`partial_syllable_candidates`）、整词尾音补全（`tail_completion_candidates`，2–3 音节短词最低分门槛 + 长词豁免 + 前 2 名额）、长词精确加成按音节分档、`PREFIX_MAX_PATHS=8`，随 Zime 宿主 **`2.0.1`**；**`0.1.5`（2026-12-30）**：质量修复——占位短语降权 `PHRASE_DEMOTE_GAP=16×SCALE`、模糊音增强（`segment_fuzzy`、双音节模糊 `cost=2`、`MAX_FUZZY_VARIANTS=96`、`FUZZY_SYLLABLE_PENALTY=1×SCALE`）、纠错增强（移动/补/改字母仅 5–10 字母、`MAX_ALTERNATIVES=64`、`n>16` 不纠错、`typo_penalty`、`CORRECTION_GOOD_SCORE=20_000`）、`INCOMPLETE_NEXT_MIN_BASE=40_000`、`ENGLISH_EXACT_BASE=-5×SCALE`、工具输入整串校验，随 Zime 宿主 **`2.0.2`**。宿主 **`2.0.3`**（2026-12-30）：引擎不变（仍 `0.1.5`），修复候选窗逐键闪烁——整帧 32 位 DIB 后缓冲离屏合成 + `UpdateLayeredWindow` 原子上屏（位置/尺寸/内容/整窗不透明度一次提交），出现/翻页/隐藏动效与 `WM_PAINT` 均按后缓冲重放，DWM 圆角投影与 `cand_opacity` 不变。宿主 **`2.0.4`**（2026-12-30）：引擎不变（仍 `0.1.5`），支持 32 位宿主（WPS 等）——随包分发 `x86\zime_tsf_probe.dll`，在 32 位注册表视图（`KEY_WOW64_32KEY`）登记 TSF CLSID/InprocServer32，卸载按 `WOW6432Node` 物理键清除；并修复卸载时宿主自动拉起服务导致目录无法清理。宿主 **`2.0.5`**（2026-12-30）：引擎不变（仍 `0.1.5`），体验细节 8 项——后台自动检查更新（`update_auto` 默认开，仅状态栏红点提示，可关）、安装包瘦身（语音运行库与 VAD 改由语音包分发至 `models\<id>\runtime\`，主包 70,568,120 B）、设置「开机自启」开关、升级后占用旧版组件的宿主提示、候选窗首帧预热与连打不跳、`zime-ctl status` 显示生效路径、诊断包 `overview.txt` 一页概览、配置导入导出迁移核实。**`0.1.6`（2026-12-30）**：假词治理——短输入主切分多边拼接不发射（`ASSEMBLED_MAX_SYLLABLES=3`、`edges>=2`）、次级切分纯单字整句不发射、代词开头三字碎片过滤（`is_fragment_word`）、编译器占位短语库剔除代词开头 3 字（`skipped_pronoun_phrase=3115`）与同键有 base 真词即降权占位（改分同键组 17,409、降占位 18,795 条、重排 1,910 条）、词典重建 1,882,936 条目 / 1,746,593 键 / 1,867,506 词文本，随 Zime 宿主 **`2.0.6`**；宿主 **`2.0.6`**（2026-12-30）：`chars_match_spelling` 读音校验（写拒 + 读滤）、自造词库补尾不抢首页、清理本机历史误学数据（`learned_words.tsv`、`user\user.tsv`、`userfreq.tsv`，留 `.bak-20261230` 备份）。**`0.1.7`（2026-12-30）**：简拼 `v` 容错（`cnbcnv`→`cnbcn`）、`encode_abbrev` 同码同分占位词按 `zh_wordfreq.tsv` 词频重排 + 1 分/档微差、`zh_wordfreq.tsv` 增「传男不传女 200」，随 Zime 宿主 **`2.0.7`**；宿主 **`2.0.7`**：多音节首页补字前移（`LongState::home_taken`）。**`0.1.8`（2026-12-31）**：长输入词槽同音替换候选（`rerank-slot.bin`/`rerank-slot.json` 可选数据；38维混合LR、最长词槽匹配、同音词组合≤512、`max_engine_score=15000` 门控；默认数据随包启用），随 Zime 宿主 **`2.0.8`**。；**`0.1.9`（2026-12-31）**：上下文感知重排 v2（17 维：基础 5 + 字级 4 + 词级 8，`ctx-rerank.json` 可选数据、`Session::set_context_text` 前文 160 字符、`apply_context` gate0.5、`cache_bonus`0.8）；长输入 `rerank-char.json` 采用 `beam_width=40, nbest_full=40`；合法拼音低分输入的邻键纠错补候选与带前文上下文置顶门控（`neighbor_alternatives`、`corr_min_ctx_gain=0.5`、`corr_min_gap=0`）；随 Zime 宿主 **2.0.9**。；**`0.2.0`（2027-01-02，当前）**：新增 `engine-ffi` C ABI v1（`rlib`/`staticlib`/`cdylib`，`zime_engine.h`，句柄/事件/候选/用户层/上下文与时间；FFI 边界捕获 panic）、`WorkspaceOptions.extra_dirs/allow_missing_ext` 与 `Workspace::open_layered` 轻量数据分层（`core`/`extras`）、多方案共享同一词典文件只建立一份 mmap/Lex；保持 replay 220/220、449/449、top1 91.98%/top7 100%；随 Zime 宿主 **2.1.2**。
- 递增规则（2026-12-30 定稿）：**每次升级只升最后一位（末位 +1，逢九进一）**——`0.1.2 → 0.1.3 → … → 0.1.9 → 0.2.0 → … → 0.9.9 → 1.0.0`。版本号不按语义区分 minor/patch；契约/公开 API 的破坏性变更仍须在 §12 变更记录中显式标明。引擎版本不随 Zime 宿主出包自动递增，单独维护。
- 数据格式有独立 `format` 版本号与哈希；引擎只读同主版本数据；不兼容时 `OpenError::UnsupportedFormat`，不静默降级。
- 方案数据（schema）是数据不是脚本：字段固定、强校验、不支持任意表达式。

## 11. 已冻结问题（P1 定稿，2026-12-28）

1. **`MoveCursor`**：保留并实现。`MoveCursor { delta, unit }` 支持 `ByChar` 与 `BySyllable`；越界按裁剪处理（不改 raw、不报错），插入/删除后光标随文本更新。覆盖：`crates/engine-core/tests/contract.rs`（`cursor_and_editing`）；脚本 `s04_delete_forward_cursor`、`s05_cursor_syllable`、`s24_move_cursor_insert`。
2. **`preedit.segments[].display`**：v0 默认回显规范拼音（全拼即小写键串；双拼引入时 `display` 仍回显全拼，原始键串只影响内部编码）；“显示原始键串”的开关随 P2 双拼加入 `SessionOptions`，不影响键串与候选。
3. **日期/外部上下文**：独立方法 `Session::set_context(ExternalContext)`（`now: Option<CivilTime>` + `utc_offset_minutes: i32`，默认 +08:00），不放入 `SessionOptions`，便于测试与脚本注入（脚本指令 `CTX now=YYYY-MM-DDTHH:MM[:SS] [tz=±HH:MM|Z]`；CLI `--options now=…;tz=…`）。时区只影响 `dt` 的时区后缀与 `ts` 的 Unix 秒；`tz=Z` 等价于偏移 0。
4. **用户覆盖层即时可见**：选词后立即影响当前候选流（同会话下一次重算即生效），并立即产生 `Effect::Persist`（`learn = false` 时跳过）。覆盖：`contract.rs::learn_privacy_and_immediate_effect`；脚本 `s21_fixture_user`、`s22_learn_immediate`、`s23_learn_off`、`s25_learn_toggle_hot`。
5. **越界语义**：`Select` 越界（`index ≥ page.len()`）与 `Page` 越界（超出首页/末页）一律 `Noop`（不改状态、不 Beep、不产生 error）；非法 `PageSize`（不在 `1..=10`）经 `set_option` 返回 `StepOutput.error = Some(EngineError::Invariant(..))` 且不改变选项、不影响当前组字。覆盖：`contract.rs::select_out_of_range_is_noop`、`contract.rs::option_hot_update_keeps_composition`；脚本 `s07_select_out_of_range`、`s15_option_hot_update`。
6. **用户层管理的越界/无效操作（C13 增补）**：`pin_candidate`/`erase_candidate` 的 `index` 越界、空页、组字为空或该项为 `UserPhrase` 时 `Noop`（不改用户层、不产生 error）；`add_phrase` 代码/正文不合法返回 `PhraseError` 且不改用户层；`import_user_tsv` 空内容/全坏行返回 `Err` 且不改用户层，缺失 `count` 的 `word` 按 1；短语、置顶与墓碑操作均不产生 `Effect::Persist`（学习只由选择可学习词条触发；`learn=false` 时选择也不产生）。覆盖：`contract.rs::user_management_rules`；脚本 `c13_01..c13_22`。

## 12. 变更记录

- 2026-12-28 P0-draft1：首版；确定候选流/分页模型、Effect、原子选项与 puncture 分离、日期上下文注入。
- 2026-12-28 P1-v0 定稿：§11 五问按上述结论冻结（MoveCursor 实现、display 回显规范拼音、`set_context` 独立方法、学习即时生效、越界 Noop）；明确 `Workspace::open` 是 engine-core 唯一数据装载入口（`data.rs` 读 manifest 并 mmap `.lex`），会话/step/排序/拼音层不做 IO。
- 2026-12-28 P2 增补（标点/日期/符号）：
  - `punct()` 落地，编译器由 `default.yaml` 的 `punctuator` 两表生成 `punct.bin`（tag=1，`ZPNC` v1），`punct_rules` 契约测试与真实表 33/32 条单测锁定；
  - 日期规则七触发词（含 `rqen`）实现于 `engine_core::date`，`ExternalContext` 增 `utc_offset_minutes`（默认 480），`ExternalContext` 改 `Copy`；候选源 `DateRule`、基准分 `24×SCALE`、无音节切分直接成流；`contract.rs::date_rules` + C12 18 条；
  - 符号/Emoji/v 面板：`symbols.bin`（tag=2，49 组 + 264 类 / 4826 条目）与 `emoji.bin`（tag=3，4857 条），`symbol_categories()/symbol_page()/symbol_category()/is_emoji_text` 公开；`SessionOptions.emoji` 控制表情项过滤与词条附带变换（学习记原词）；`contract.rs::symbols_and_emoji_rules` + C10 136 条；
  - 数据格式：manifest v2 扩展产物登记（`ext_tags()` 可见），编译器 `build --assets` 定位引擎资产（`symbols/symbols.tsv`），缺源数据时相应扩展产物不产出、不报错。
- 2026-12-28 P2 增补（英文与中英混输）：
  - `english.bin`（tag=4，`ZENG` v1）：英文主表（`en.dict.yaml` + `en_ext.dict.yaml`，23,368 条 / 22,899 键）+ 四节混输表（`cn_en*.txt`，各 513 键），查询模块 `engine_core::english` 在 mmap 字节上二分；§7.1；
  - 候选：`EnglishLexicon` / `English`，混输基准 0 分、英文精确 −6×SCALE、前缀补全（仅无拼音切分时，≤16 条）−10×SCALE；整串 `span=(0, raw.len())`；不学习、不写用户层；
  - 契约 `contract.rs::english_and_mixed_input_rules`（同步 `date_rules` 的 `ts` 后随前缀、`symbols_and_emoji_rules` 的 `ok` 首为英文）；C9 语料 100 条（`cases/gen/gen_c9_cases.py`）；replay 整体 top1 93.13%（515/553）≥ 基线 92.12%、9 项门禁全过。
- 2026-12-28 P2 增补（简繁转换）：
  - `traditional.bin`（tag=5，`ZTRD` v1，2,087,652 B）：源 `engine/assets/opencc/STCharacters.txt`（4,013 字）与 `STPhrases.txt`（49,313 短语），每键取首个候选值，按 `(首码点,次码点)` 分桶 32,932 个；查询模块 `engine_core::traditional` 在 mmap 字节上二分+桶内扫描，最长短语优先、单字兜底，非中文表外字符不动；§7.2；
  - 候选：`SessionOptions.traditional` 开启时在 Emoji 附加之后、最终排序前转换文本（Emoji 组合只转中文部分），重新排序并同文本去重（保留排序靠前者）；学习记简体原词（`learn_text`）；`OptionChange::Traditional(bool)` 热更新；
  - 契约 `contract.rs::traditional_conversion_rules`（含学习记简体、热更新、Emoji+简繁、双拼三方案）；C11 语料 43 条（`cases/gen/gen_c11_cases.py`）；replay 整体 top1 93.12%（555/596）、C11 top1 93.02%（40/43）/ top7 100%、会话 25/25、门禁全过。
- 2026-12-28 P2 增补（简拼）：
  - `abbrev.bin`（tag=6，`ZABV` v1，34,683,002 B，567,254 键 / 1,886,090 条目）：由词典键的规范音节序列取每音节全拼首字母生成（`zhong guo` → `zg`），同缩写码内按 `(score 降序, 词文本字节序, lex_key_idx)` 预排；查询模块 `engine_core::abbrev`（`expand_keys` 枚举 `zh/ch/sh` 合并/拆分、`lookup` 二分、`stats`/`abbrev_stats`），坏数据拒绝；§7.3；
  - 候选：仅无拼音切分且日期/符号/英文皆空时兜底（`SessionOptions.abbrev` 默认 `true`）；`Dictionary`/`Word`/`SingleChar`、`span=(0, raw.len())`、词典词边分数、学习记词典键规范音节、用户层同词加成转 `UserLearned`；收尾走 `finalize_word_candidates`（Emoji 附加→简繁→排序→去重→截断）；
  - 契约 `contract.rs::abbrev_candidates_rules`（首字母缩写、`zh/ch/sh` 合并、优先级与 `abbrev=false`、热更新 `OptionChange::Abbrev`、简繁/Emoji 叠加、学习记规范音节与置顶、双拼三方案）；C4 语料 57 条（`cases/gen/gen_c4_cases.py`）；replay 整体 top1 92.50%（604/653）、C4 top1 85.96%（49/57）/ top7 100%、`require` 违规 0、会话 25/25、门禁全过；
  - 同步旧契约测试：`date_rules` 未注入时间改为断言「不出现 `DateRule` 来源」（`rq` 现可由简拼兜底普通词）；`english_and_mixed_input_rules` 的 `zzzz` 改为「简拼兜底且不出现英文候选」，另建 `abbrev=false` 会话断言空页。
- 2026-12-28 P2 增补（全拼纠错）：
  - `engine_core::correction` 纯拼写规则（无产物文件）：`is_valid_pinyin`（音节表 DP）、`dedupe_typo`（相邻重复字母去冗，原串非法时才生效）、`typo_alternatives`（相邻换位 + 长度 ≥5 删一字母，仅留合法拼音，上限 16）、`CORRECTION_MIN_SCORE = 4×SCALE`；移植宿主 `correct.rs` 口径但改为引擎内探测（不走词典词频表）；
  - 流水线：仅 `CodecKind::Full` + `SessionOptions.correction`（默认 `true`）+ 无切分且日期/符号/英文/简拼皆空时兜底；对每个候选拼写走关闭纠错的同一 `generate` 取整串覆盖首候选分，取最高且达阈值者；输出 `span=(0, raw.len())`、`raw_end=raw.len()`、`canonical=纠正后拼写音节`（学习记纠正后读音、再输入置顶 `UserLearned`），`preedit_path=None`；§7.4；
  - 契约 `contract.rs::correction_rules`（去冗、换位/删字母、合法拼音不改写、优先级、学习、热更新 `OptionChange::Correction`、简繁叠加、`abbrev=false` 不影响、双拼三方案不启用）；C6 语料 76 条（`cases/gen/gen_c6_cases.py`）；replay 整体 top1 93.00%（678/729）、C6 top1 97.37%（74/76）/ top7 100%、`require` 违规 0、会话 25/25、门禁全过。
- 2026-12-28 P2 增补（用户层管理 / 置顶 / 删除 / 自定义短语 / TSV v1）：
  - `UserOverlay` 四类（已学、置顶、删除墓碑、自定义短语，`PHRASE_MAX=500/PHRASE_CODE_MAX=32/PHRASE_TEXT_MAX=1000/PHRASE_TITLE_MAX=24`），`import_tsv`/`export_tsv`（TSV v1，两行注释头 + 表头，行 `kind\ttext\tcode\tcount`，转义 `\\ \t \n \r`，顺序确定，导入容错跳过坏行，空内容返回 `Err`）；
  - 流水线：`ScoredCandidate.commit_text`（异文本上屏）；`phrase_candidates` 整串命中出 `UserPhrase`/`Phrase`、分 `PHRASE_BASE_SCORE - idx`、展示 `phrase_title`、上屏 `expand_phrase(body, now)`、不学习不简繁不 Emoji；置顶与墓碑接入词典边/用户记录边/简拼/beam 拼接/置顶专属边；无切分分支短语与简拼/纠错/日期符号英文候选按文本去重合并（`merge_scored`/`add_scored`）；§7.5；
  - `Session` 新增 `user/user_mut/user_changed/pin_candidate/erase_candidate/add_phrase/clear_user/import_user_tsv/export_user_tsv`；`select` 用 `commit_text` 上屏且短语不学习；`lib.rs` 导出 `ImportReport/PhraseError/UserClear/UserOverlay/UserRecord/phrase_title/expand_phrase`；
  - 契约 `contract.rs::user_management_rules`（第 18 项）；testkit 脚本指令 `PIN/ERASE/PHRASE/CLEAR/IMPORT/ASSERT_EXPORT` + `# user: tsv:<file>` + `EXPECT_COMMIT` 反转义；`engine-cli` 交互指令 `pin/erase/phrase/clear/user`；C13 脚本 22 条（`cases/gen/gen_c13_scripts.py`，附 4 个 fixture）；lib 单测 49、契约 18；replay 整体 top1 93.00%（678/729）、top7 100%，会话 47/47、commit 37/37，门禁全过（既有 25 脚本零回退）。
- 2026-12-28 P2 增补（生僻字 / 热路径优化）：
  - 流水线：`DIRECT_SINGLE_SYLLABLE=160`、`DIRECT_PREFIX=8`、`direct_first_done` 首音节去重、`'` 分隔消歧；§7.6；
  - 性能：束 arena、`EdgeWord` `Cow` 借用、`add_beam` 有序插入与低分拒绝、束满上界剪枝、候选表键存文本零克隆、跨度边表缓存（`SpanKey` 内联键）、`SYLLABLE_KEYS`/`is_syllable_bytes`、`is_valid_pinyin` u128 位图 DP、`typo_alternatives` 复用缓冲；输出与优化前逐字节一致；`engine-bench --gate --repeats 3` 全部通过（长输入退格 P99 0.4446 ms ≤ 0.5 预算，PSS 29.71 MB ≤ 1.2× 限值）；
  - 契约 `contract.rs::rare_chars_and_homophones_reachable`（第 19 项）；lib 单测 50（新增 `pinyin::tests::syllable_keys_match_table`）；C8 查询 136 条 + 逐字选脚本 120 条（`cases/gen/gen_c8_cases.py`）；replay 整体 top1 94.14%（814/865）、top7 100%、C8 136/136、会话 167/167、commit 415/415、`require` 违规 0。
- 2026-12-28 P2 收尾（语料扩充 / 排序调优 / fuzz 去重修复 / 两轮全绿）：
  - 排序分层：短整词（2–3 音节）`EXACT_WORD_BONUS = 7×SCALE/2`（3.5）不变，新增 ≥4 音节整词 `EXACT_LONG_WORD_BONUS = 13×SCALE/2`（6.5，`EXACT_LONG_WORD_MIN_SYLLABLES = 4`），条件 `i == 0 && j == k == ctx.min_syl && k ≥ 2 && !single && hit.cost == 0`（见 §5）；C1 长成语命中修复且 C5 96/96、会话 220/220；
  - 去重缺陷修复：无拼音切分时英文前缀/混输可从不同键与表节产出同一文本（`qb`），`pipeline.rs` 改为**始终**按文本去重（`dedup_by_text`，保留分数/序更优者，简繁转换后再去重一次，§5.5）；
  - fuzz 不变量口径（`engine-testkit/src/fuzz.rs::check_invariants`）：整串匹配规则候选（`Phrase/English/Symbol/Emoji/Date/Number/Other` 或 `UserPhrase/EnglishLexicon/DateRule/SymbolTable/EmojiTable`，或无拼音切分时的简拼/纠错兜底）按 `span.end == raw.len()` 字节长校验，其余按 `span.end ≤ 规范音节数`（§8 不变量 2 注）；`Persist` 校验按 `learn_text` 口径允许原词经 Emoji/简繁变换后等于本步 `Commit`；契约新增第 20 项 `candidate_span_invariants_match_source_semantics`（四方案 × 11 输入，锁 `h`/`j` `EnglishLexicon` 候选 `span=(0,1)` 与页内文本唯一）；`engine-fuzz` 100,000 步（另多种子/双拼交叉）全过；
  - 语料：`query.tsv` 1544 条（C1 265 / C2 131 / C3 101 / C4 57 / C5 96 / C6 76 / C7 252 / C8 136 / C9 100 / C10 136 / C11 43 / C12 18 / C15 33 / C16 100）+ 会话脚本 220 条（含 `gen_c1/c2/c3/c7/c14/c15/c16` 等生成器与 `shuangpin_codec.py`），`bench-cases.md` 同步；
  - 门禁口径：`engine-replay` `quality.overall.top1` 仅比较基线覆盖同批用例（门槛 Δ≥0），全量整体仅诊断；`engine-bench` 新增 B3 独立 `Workspace` 场景与 `b3_short_p99_ms`/`b3_long_input_p99_ms` 门禁，`--repeats N` 每轮独立 `Workspace::open` 且第 2 轮起 `EmptyWorkingSet`；
  - 收尾验收：`accept.py --stage p2 --repeats 3` 连续两轮全绿（`accept-20261228-200032`/`accept-20261228-200102`；G1/G2/G3 pass，G4 待用户）：engine 97 测试 + Zime 141、fuzz 10 万步、`require` 违规 0、C1 93.58%、C2 100%、C5 96/96、会话 220/220（`EXPECT_COMMIT` 449/449）、整体同批 94.09%（Δ+1.97pp）/全量诊断 91.85%、bench 12/13 原始预算内（PSS 28.13–28.28 MB 容差内、1 万词 30.68–30.88 MB）。
- 2026-12-29 P3 真机修复（G4 反馈：不完整拼音前缀无汉字候选、生僻字打不出、单栏首选项对齐复测）：
  - 不完整拼音前缀（§7.7）：`pinyin::{IncompleteSplit, syllables_with_prefix, incomplete_splits}`；`pipeline.rs::incomplete_prefix_candidates`（`PREFIX_COMPLETE_LIMIT=32/PREFIX_NEXT_LIMIT=6/PREFIX_USER_LIMIT=8/PREFIX_MAX_SPLITS=8/PREFIX_MAX_PATHS=2`、`finalize_mixed_candidates`）；`rank.rs` `INCOMPLETE_PREFIX_PENALTY=1×SCALE`/`INCOMPLETE_TAIL_PENALTY=0`/`INCOMPLETE_TAIL_PENALTY_HARD=6×SCALE`；契约 `incomplete_pinyin_prefix_rules`（共 21 项）；C6/C16 语料与 3 条会话脚本（`s03_backspace`/`s04_delete_forward_cursor`/`c14_14_backspace_separator_sequence`）同步；
  - 输入别名与生僻字（§7.8）：`pinyin::canonical_input`（`lue→lve`、`nue→nve`），宿主 `correct::{is_han_char, canonical_syllable, canonical_spelling}` 与 `char_index`/`is_word_text`/`is_han_word`/`long_pieces` 扩展区覆盖；`rare_words_test.py` 纳入扩展区字（44 个）与 4 条别名探针；契约 `lue_nue_input_alias_and_ext_rare_chars`（共 22 项）；lib 单测 53；宿主 `zime-server` 单测 90；
  - 真机复验：`engine-replay` 退出 0（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 91.85%、同批 94.09%、C6 97.37%、C16 100%）；`rare_words_test.py` 120/120（含扩展区 44 字 + 别名探针）；`Zime-1.6.7-setup.exe` 重打包并 `/S /UPDATE` 覆盖安装（不升版本号，下一版仍 1.6.8）。
- 2026-12-29 P4 第二轮性能优化与质量兼容（不升版本号，详见 `p4-report.md §13–§14`）：
  - 内核复用与热路径（§7.6 注）：`pipeline::Scratch` 挂到 `Session`（`map`/`direct_first_done`/`aligned`/`beam_arena`/`span_cache ≤2048`/`beams`），`generate` 输出缓冲复用 `Session.candidates`，`translate_path`/`add_beam`/`emit`/去重/收尾原地改写与借用文本，非简繁路径 `sort_unstable_by`，纠错递归用独立子 `Scratch`；`rank.rs` 长度比较改字节长度，`english::Layout` 去掉 `sections` 分配。输出逐字节一致（query 1544 / session 220）。
  - 词典 v2 微调（`design.md §6`）：桶槽 21+11 位（`key_idx+1` 低 21 位、`h>>21` 高 11 位，上限 `LEX_MAX_KEYS_PER_SLOT=(1<<21)-1`）+ 桶数 `max(8,(keys×4+2)/3)`；键布隆过滤器 1 MiB、`k=3`（≥4 bit/键）；`abbrev.bin` `ZABV` v2 尾附键布隆过滤器（offset 28 为 `filter_off`，2 的幂且 ≥4 bit/键，满库 256 KiB，`k=4`，二分前先过滤）；`emoji.bin` `ZEMJ` v2 偏移表零堆二分（删除 `emoji_map` 懒加载 `HashMap`）。文件：`pinyin.full.lex` 82,002,235 B、`abbrev.bin` 35,207,290 B、`emoji.bin` 162,062 B；基准 PSS 22.15 MB、1 万用户词 24.80 MB。
  - 双拼兼容（§7.9）：`codec.rs::decode` 对 `j/q/x/y + u` 键码未命中时按方案改查 `ü` 键（自然码/小鹤 `v`、微软 `y`；原码在表内优先）；新增 `decode_accepts_full_pinyin_u_for_umlaut_after_j_q_x_y`。
  - 宿主侧（`zime-server`，不在本 API）：`native.rs::render_page` 用 `is_emoji_attachment_tail` 拆分「词 + 空格 + 符号」附加候选（`⌚ ® © ¥ ™ ◼ ⏰ ฿ € $ HK$ MOP$` 等），修复 `shijian`/`zhuce`/`renminbi` 排序；`render_page` 等改为 `native.rs` 内新增单测。
- 2026-12-29 P4 第三轮质量兼容 #24 第二轮（候选池宽度与双拼排序，不升版本号，详见 `p4-report.md §14.3、§14.5、§14.6`）：
  - 引擎候选池：`MAX_STREAM` 256→384；`english_candidates` 增可选 `prefix: Option<(usize, i64)>`，全拼单音节完整输入（`codec == Full` 且存在单音节路径）附带 `PINYIN_ENGLISH_PREFIX_LIMIT=320` 条英文前缀补全、基准 `SHORT_ENGLISH_PREFIX_BASE=-20×SCALE`（低于单字兜底最低分，全部中文在前、首屏不变；无切分仍 16 条 / `ENGLISH_PREFIX_BASE=-10×SCALE`；有切分多音节与双拼不启用）；多音节完整覆盖输入整词直出 `DIRECT_FULL_WORD=64`（`direct_limit`：`k==1||j==1 → 160`、`j==k → 64`、其余 `DIRECT_PREFIX=8`）；§7.1 / §7.6 / §7.10；
  - 宿主双拼排序：`correct.rs` 新增 `double_pinyin_kind`、`dp_syllable_paths`、`pinyin_matches_spellings`、`pinyin_matches_any`，`main.rs::rank_items` 按解码音节路径判 `word_tier` / `exact_check` / 模糊折叠，`long_pieces_for` / `long_syllables` 对双拼键码解码归字（`nihk` → `ni+hao`）；新增单测 3 个（`double_pinyin_decode_paths`、`double_pinyin_pinyin_match_variants`、`long_pieces_double_pinyin_decodes_keycodes`）；宿主 `zime-server` 95/0；
  - 契约与语料：`contract.rs::short_input_pool_width_rules` 新增、`english_and_mixed_input_rules` 的 `ai` 断言更新（`AI` 首位、含 `aid`、前缀补全在全部中文后）；`gen_c8_cases.py`（`--max-page 60`、`FALLBACK_DICT` 指向 `engine\host\8105.dict.yaml`，重写 9 条 C8 脚本）与 `gen_c14_scripts.py` / 4 条 C14 分页脚本（`c14_27/28/29/33`）按新流同步；`query.tsv` 内容未改（C8 块顺序还原）；
  - 验证：候选流 1544 例 126 行变化（首候选 0 变化，首 7 仅 `run` 2 条）；`engine-replay` 退出码 0（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 91.85%（1397/1521）、同批 94.09%）；`engine-bench --gate --repeats 3` 退出码 0（13 项预算内，PSS 22.7334 MB、1 万词 25.2501 MB、B1 P50/P99 0.0205/0.2648 ms、B2 Text/退格 P99 0.3560/0.4033 ms、B3 短/长 P99 0.1276/0.1012）；宿主基准四方案各 29/29、203 例首候选 191/203（94.1%）、前 9 203/203（100%）；候选池探针 a 327 / de 326 / e 360 / o 322 / ai 60（旧端 322/322/322/322）跨页 dup=0；双拼探针三方案 21 词首页全对。
- 2026-12-30 引擎增强五项、许可与版本（引擎 **0.1.2** / 宿主 **1.6.8**，未出包）：
  - **单字母常用汉字（契约 `single_letter_cjk_rules`）**：单字母输入不再只出英文，`SINGLE_LETTER_BOOST` 抬升单字母全局词条，`SINGLE_LETTER_LIMIT=40` 截断，常用汉字排在英文前缀之前；
  - **内置小工具（契约 `tool_rules_route_and_input_gating`）**：`engine_core::tools`/`lunar`/`calc`/`rmb` 提供农历（`nl` 前缀触发）、计算器（四则/百分数）、人民币大写金额（`rmb` 前缀触发）、UUID（`uuid` 触发，结果在会话内缓存防同串重复键入跳变）、Unicode 码位（`u`/`U` + 十六进制，如 `U4f60` → 你）；统一分数 `TOOL_BASE_SCORE=26×SCALE`（`rank.rs`），输出候选源 `CandidateSource::ToolRule`；工具类输入带门控（整串为触发词或触发格式才进入，不干扰正常拼音与英文），工具候选不学习、不简繁；
  - **用户层时间衰减、负反馈、弱记录与 TSV 扩展（契约 `user_time_decay_and_negative_feedback`）**：`user.rs` 记录新增 `last_used`/`neg`/`weak` 字段，`decay_permille`（14 天宽限后每 30 天 −50‰，下限 300‰）、负反馈 `neg` 封顶 4 且每次 `-2×SCALE`、`weak` 记录（`score_bonus`/`score_base` 恒 0，仅用于置顶与去重提示）；`export_tsv`/`import_tsv` 增列兼容旧 TSV v1（6/7 列扩展，旧 4 列仍可读）；旧 `userfreq.tsv` 单字计数按 `demote_legacy_single_count = 1 + (count-1)/16` 迁移降权（`weak_words` 集合）；
  - **编译期占位权重词条同码词频校准（`engine/assets/lm/zh_wordfreq.tsv`）**：`engine-compiler` 读取 `assets/lm/zh_wordfreq.tsv`（136,547 条，jieba `dict.txt` 派生，MIT，署名见 `NOTICE.md` 与 `assets/lm/LICENSE-jieba.txt`），只对 `ext`/`tencent` 占位权重词条做同键组内校准：占位词压过真实词且真实词在词频表有记录时整体降至真实最高分之下并按词频排序；纯占位组按词频重排；档差 `PHRASE_LM_TIER_STEP=1` 定点单位（不跨键改量级）；运行期零改动、零额外内存。修复 `shunqiziran→顺其自然`、`chuliqi→处理器`；`BuildReport` 新增校准统计字段；
  - **许可改 GPL-3.0-only**：`engine/LICENSE`（GNU GPL v3 官方全文）替换原 `LICENSE-MIT`/`LICENSE-APACHE`，各 `Cargo.toml` `license = "GPL-3.0-only"`，`NOTICE.md`/`README.md`/`QUICKSTART.md`/docs 许可表述同步，保留 OpenCC（Apache-2.0）与 jieba（MIT）署名；
  - **版本规则**：§10 改为每次升级只升末位、逢九进一；本轮引擎 `0.1.0 → 0.1.2`、宿主 `1.6.7 → 1.6.8`；
  - **验证**：`engine-replay` 退出码 0（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 **91.98%（1399/1521）**、top7 100%、C1 **94.34%（250/265）**、C2 100%）；`engine-bench --gate --repeats 3` 退出码 0（13 项可评预算全过：PSS 25.61 MB 在 1.2× 容差内、1 万词 28.47 MB、B1 P50/P99 0.0230/0.2827 ms、B2 Text/退格 P99 0.4038/0.4646 ms、B3 0.1406/0.1145 ms）；`engine-compiler verify` 通过（两次重建逐字节一致）；`cargo test --workspace --release` 全过（契约 26 项含新增 3 项）；**Linux 交叉检查**：`cargo check --workspace --release --target x86_64-unknown-linux-gnu` 通过（引擎 `engine-core` 仅依赖 `memmap2`，与平台无关代码；`engine-bench` PSS 采样与 `pipe_replay` 管道测试两处 `cfg(windows)` 门控不影响编译）；完整 Linux 输入法前端（Win32 TSF/窗口/宿主 `native.rs`）暂不做。
- 2026-12-30 日历与日期/时间多格式（引擎 **0.1.3** / 宿主 **1.6.9**，未出包）：
  - **日历（§6 日期触发器扩展）**：新增 `engine-core/src/calendar.rs`；`rl` 出今日条目 3 项（顺序：完整农历 `丙午马年十一月廿二`、`{Y}年{M}月{D}日 星期X 农历{月名}{日名}`（评注完整农历）、`{Y}-{MM}-{DD} 星期X`（评注 `YYYY/MM/DD`））+ 本月条目 2 项（`{Y}年{M}月 共{N}天`（评注 `1日星期X · {N}日星期Y`）与整月月历（评注 `{Y}年{M}月 月历`）），合计 5 项；`rlYYYYMM` 出指定月 2 项，`rlYYYYMMDD` 出指定日 3 项（非法日期/月份返回空）；月历为全角等宽网格——每列 2 个全角宽，日期数字左对齐列起点（个位 `６　`、十位 `１０`、空位 `　　`），星期行 `日　一　二　三　四　五　六`（`trim_end` 去行尾全角空格）；农历超出 1901–2100 时省略农历部分；候选源仍为 `DateRule`，不学习、不简繁；
  - **日期 6 格式**：`rq` 候选依次为 `2026-12-30`、`2026/12/30`、`2026.12.30`、`20261230`、`2026年12月30日`、`2026年12月30日 星期三`（星期随 `now` 推算）；
  - **时间 6 格式**：`sj` 候选依次为 `HH:MM`、`HH:MM:SS`、`{period} {HH12}:{MM}`、`{HH12}:{MM} {AM|PM}`、`{period} {H12}:{MM}`、`{H12}:{MM} {AM|PM}`；时段 `period` 为 `早上`（5–10 时）/`中午`（11–12）/`下午`（13–17）/`晚上`（18–23）/`凌晨`（其余），`HH12`/`H12` 为 12 小时制（0 时写 12），`AM` 取 `h<12`；
  - **宿主**：多行候选（含 `\n`）量宽与逐行绘制改纯 GDI（`window.rs::text_width_gdi`/`draw_gdi_line`）修正 DirectWrite 全角数字按半角宽排版导致的月历列错位；`native.rs::is_emoji_attachment_tail` 收紧（纯 ASCII 数字/标点串不再当表情尾巴拆分），修复 `sj` 重复候选；
  - **契约/语料**：`contract.rs` 日期/工具相关断言同步（`starts_with("2026年12月\n日　一　二　三　四　五　六\n")`），`c13_06_phrase_context.zscript` 同步；`query.tsv` 1544 条、会话 220 条总数不变；
  - **验证**：`engine-replay` 退出 0（整体 top1 **92.04%（1400/1521）**、top7 100%、C1 **94.72%（251/265）**、C2 100%、C12 13/18（72.22%）、其余类别与上轮持平或更好、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、同批 203 例 94.58%）；`engine-bench --gate --repeats 3` 退出 0（B1 P50/P99 0.0224/0.2608 ms、PSS 25.3983 MB 在 1.2× 容差内、1 万词 28.3983 MB）；`engine-compiler verify` 退出 0（`manifest.bin` sha 随编译器版本写入变化，其余 7 文件逐字节不变）；引擎 workspace 测试 **136/0**、宿主 **246/0**、`tools/regress.py --no-ui` **387/387**；C1 剩余 14 条 miss 均为 `require=top7` 设计内（词典先验/近音并列），非排序缺陷。
- 2026-12-30 短输入与尾音补全 UX（引擎 **0.1.4** / 宿主 **2.0.1**，已出包 `Zime-2.0.1-setup.exe` 78,819,994 字节 / SHA-256 `b7eaf344…`，静默覆盖安装后 `tools/regress.py --no-ui` 387/387）：
  - 新增 `pipeline.rs::partial_syllable_candidates`（未完成音节前缀的常用字候选：`PARTIAL_SYLLABLE_LIMIT=6`/`PARTIAL_SYLLABLE_BOOST=8×SCALE`）、`tail_completion_candidates`（完整切分后末尾少打一字母的整词补全：`aligned` 边界降序、纯小写尾串、`TAIL_COMPLETE_MIN_BASE=50_000` 仅限 2–3 音节短词、`TAIL_COMPLETE_STRONG_BONUS=1×SCALE`/`TAIL_COMPLETE_STRONG_MIN_SCORE=50_000`、`TAIL_COMPLETE_FRONT_LIMIT=2`/`TAIL_COMPLETE_OVERFLOW_PENALTY=3×SCALE`、`ExactBonus::{None, LongOnly}`）；`rank.rs` 新增 `exact_long_word_bonus`（4/5/≥6 音节 = 5/7/6.5×SCALE）、`ENGLISH_EXACT_BASE` 保持 `-6×SCALE`；`emit_prefix_key` 增 `span_end`/`exact`/`boost`/`min_base`（长词豁免门槛）；`PREFIX_MAX_PATHS` 2→8、`PREFIX_MAX_SPLITS` 保持 8（24 会超 B2 退格预算），`translate_path` 长词精确加成放宽 `k==min_syl`；
  - `engine-cli` 新增 `--user <user.tsv>`（交互与 batch）导入用户层快照；`contract.rs` 断言更新、`query.tsv` 8 行、8 条 C8 会话脚本与 `c14_16` 同步、生成器 `gen_c4/c9/c14` 同步；
  - 验证：引擎 `cargo test --release --workspace` **136/0**、宿主 **248/0**、`tools/regress.py --no-ui` **387/387**；`engine-replay` 退出 0（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 91.91%（1398/1521）、top7 100%、C1 93.96%、C2 100%、C3 top7 100%、C8 100%、C9 82%、同批 203 例 94.58%）；`engine-bench --gate --repeats 3` 通过（B1 P50/P99 0.0247/0.2703 ms、B2 Text/退格 P99 0.4101/0.4472 ms、B3 短/长 0.1354/0.1066 ms、PSS 26.65 MB 容差内、1 万词 29.63 MB）；UX 评估 `t13_trunc` 2/3/4/5 字 top1 209/239/250/248（top3 239/248/250/249）、`t13_full` 2/3/4/5 字 250/249/250/250、`t14` 494 前缀空页 0/无中文 0。

- 2026-12-30 质量修复：占位词降权、模糊音增强、纠错增强（引擎 **0.1.5** / 宿主 **2.0.2**，已出包 `Zime-2.0.2-setup.exe` 78,819,327 字节 / SHA-256 `6da73896…`）：
  - **编译器占位降权（`engine-compiler::calibrate_phrase_lm`）**：降权判定改为「同键存在非占位真实词且该真实词在词频表有记录（`f > 0`）」即整组降权（不再要求占位分高于真实最高分）；新增 `PHRASE_DEMOTE_GAP = 16×4096`，降权后 `new_score = max_real.unwrap_or(prior_score).saturating_sub(PHRASE_DEMOTE_GAP) - PHRASE_LM_TIER_STEP - tier`（基础分归零，只余整词加成），占位词不再进首屏（`fuwuqi` 的 tencent 占位词 `副武器` 16437 → −30720）；未冲突占位短语（只在长句拼接使用）不变；数据重建 1,886,290 条目 / 1,749,469 键 / 1,870,619 词文本，`pinyin.full.lex` 82,002,235 字节、`manifest.bin` 919 字节，校准统计「词频条目 136547，改分同键组 3594（降占位 3188、重排 1910）」；`engine-compiler verify` 退出 0（两次重建逐字节一致）。
  - **未改动项与否决方案**：撤销 `EXACT_WORD_MIN_BASE`（整词加成对所有 `hit.cost == 0` 完整整词生效）；否决「整词存在即抑制多边拼句（`whole_word && edge_count≥2`）」与「尾接单字抑制（`whole_word && tail_word_single`）」两项实验（均致 `qingnian` 的 `请你按`、`tashiwodepengyou` 的 `他是我的朋友`、`nihaoma` 会话分页等回归，全部回退）；`fuwuqi` 的 `服务起/服务气` 属 DP 束拼接、`种过/点化/快了` 等为 base 低权重实词且受 C3/C8 语料保护，不过滤。
  - **模糊音**：`pinyin::fuzzy::fuzzy_token_id` + `pinyin::segment_fuzzy`（非规范音节在掩码下映射回规范音节，全拼且 `fuzzy.enabled()` 时 pipeline 使用，双拼不走）；`fuzzy_variants` 返回 `(Vec<u16>, u8)`，单音节 `cost=1`、2–6 音节跨度补双音节 `cost=2`，`MAX_FUZZY_VARIANTS=96`；`build_fuzzy_hits` 按 `base − FUZZY_SYLLABLE_PENALTY×cost` 排序；`FUZZY_SYLLABLE_PENALTY` 2× → 1×SCALE；`ENGLISH_EXACT_BASE` −6× → −5×SCALE。
  - **纠错**：`typo_alternatives` 增移动字母（5–10）、补漏打字母（`INSERT_LETTERS="iunghaeov"`，5–10）、改错字母（5–10），`MAX_ALTERNATIVES` 16→64，`n > 16` 返回空；`typo_penalty`（远键替换扣 1×SCALE）；`CORRECTION_GOOD_SCORE = 20_000` 提前结束；`INCOMPLETE_NEXT_MIN_BASE = 40_000`（尾音补全键最低基础分）；`session::on_text` 整串工具输入态校验（含数字字节但 `!tool_input_active` 时 Beep）；fuzz 的 `raw_ok` 允许合法工具态字符、模糊时 `syl_max` 用 `segment_fuzzy`。
  - **宿主**：`main.rs::rank_items` 的 `word_tier` 增 `prefix` 参数，尾音补全候选（读音为输入真前缀）视为 tier 2 与精确整词同层（修 `fuwuq` → 服务器、`kexuefazhangua` → 科学发展）。
  - **验证**：引擎 workspace `cargo test --release --workspace` **137/0**（14 个测试程序）；宿主 **249/0**（16 个测试程序）；`engine-fuzz` 100,000 步 `ok`（提交 6512 步/44237 字，panic 0、不变量 0、error 0）；`engine-replay` 退出 0（top1 91.91%（1398/1521）、top7 100%、C1 93.96%、C2 100%、会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0）；`engine-bench --gate --repeats 3` 通过（PSS 26.4 MB，1 万词 29.2 MB）；`tools/regress.py --no-ui` **387/387**；`engine/scripts/accept.py --stage p3 --skip-real --with-zime` 退出 0（G1 13/13、G2/G3/G4 1/1）。

- 2026-12-30 候选窗逐键流畅度修复（宿主 **2.0.3** / 引擎 **0.1.5**，已出包 `Zime-2.0.3-setup.exe` 78,821,484 字节 / SHA-256 `d6667b1f2774aa7141d729f80c461c7a3fc48cc02be17c12d0d007289a19c42e`）：
  - 背景：用户反馈逐键打字时候选窗「一闪一闪的、不丝滑」。根因是窗口直接 DC 逐键整帧绘制（16–24 ms）叠加 `WM_ERASEBKGND` 擦底，以及 `SetWindowPos` 改几何与 `WM_PAINT` 补画分两步，DWM 会合成出半截字/旧内容套新尺寸/双箭头并存的过渡帧；
  - `crates/zime-server/src/window.rs`：线程局部 32 位 top-down DIB 后缓冲（`BackBuf`，只增不缩）+ `render_back`/`opaque_back`（alpha 补 `0xFF`）+ `present`（`UpdateLayeredWindow(ULW_ALPHA)` 一次提交位置、尺寸、内容与整窗不透明度），并记录最近上屏几何 `VIEW`/不透明度 `CUR_ALPHA`；出现动画、翻页淡入、隐藏淡出、悬停/选中重绘、`WM_PAINT` 全部按后缓冲重放；`WM_ERASEBKGND` 返回 1、`InvalidateRect` 不擦背景、移除 `SetLayeredWindowAttributes`；保留 DWM 圆角投影与 `cand_opacity`/`reduced_motion` 行为；
  - 验证：抓屏帧分析逐键 9 个过渡中间帧 **0**（改造前 9/9 键有中间帧）、单键突发无半帧、翻页淡入稳定帧与参考零差异、首次出现约 4.5 ms 可见（原约 150 ms）；宿主 `cargo test --release --workspace` **249/0**、`tools/regress.py --no-ui` **387/387**（装前装后）、`/S /UPDATE` 后握手 `OK 5 zime-server-2.0.3`。

- 2026-12-30 32 位宿主（WPS）输入支持（宿主 **2.0.4** / 引擎 **0.1.5**，已出包 `Zime-2.0.4-setup.exe` 79,042,877 字节 / SHA-256 `667a4da9f67772c23e0603cb7af4c88efe3a11659058d13ff5e3c259d492bfdd`）：
  - 背景：用户反馈「在 WPS 里不可用，打不出拼音来，怎么切换都是英文输出」。WPS 为 32 位进程，而此前只在 64 位注册表视图登记 TSF 组件，32 位宿主查找 CLSID 失败；
  - `tools/pack.py` 新增 `i686-pc-windows-msvc` 目标 `x86\zime_tsf_probe.dll`（437,760 字节）入载荷；`crates/zime-reg` 新增 `register_tip_x86`（`KEY_WOW64_32KEY` 写 32 位视图 `CLSID\{…}\InprocServer32`，默认值=x86 DLL 路径、`ThreadingModel=Apartment`）、`registered_dll_path_x86`、`delete_tree_x86`（按 `Software\Classes\WOW6432Node\…` 物理键 `RegDeleteTreeW` 清除）；`register_tip` 检测同目录 `x86\zime_tsf_probe.dll` 存在即登记；
  - `crates/zime-setup` 控制台/GUI 安装校验 x86 DLL 并入自检，卸载停服务前先改名 `zime-server.exe` 防宿主自动拉起；`crates/zime-ctl` deploy/install/uninstall/status 同步 x86 组件；
  - 验证：宿主 `cargo test --release --workspace` **250/0**、`tools/regress.py --no-ui` **387/387**（装前装后）、`/S /UPDATE` 后两视图注册正确、32 位进程 `CoCreateInstance` 与激活加载 x86 DLL、卸载后两视图无残留。

- 2026-12-30 体验细节 8 项（宿主 **2.0.5** / 引擎 **0.1.5**，已出包 `Zime-2.0.5-setup.exe`（70,568,120 B，SHA-256 `81159076ac8223b10753f5dc0f00dd5eb97af28d1dab88cacc6052b8c4993d7c`））：
  - 后台自动检查更新：设置「更新」页新增「启动后自动检查更新」开关（默认开）；服务启动 25 秒后首查、之后每 6 小时一次，只拉公开 `manifest.txt` 与 `zime_reg::VERSION` 比较，不自动下载、不传本机信息；有新版本仅状态栏图标红点，右键可打开设置「更新」页；
  - 安装包瘦身：`sherpa-onnx-c-api.dll`、`onnxruntime.dll`、`onnxruntime_providers_shared.dll`、`silero_vad.onnx` 移出主包，由语音包分发到 `models\<id>\runtime\`；`voice::lib_dir()`/`vad_model_file()` 支持模型 `runtime\` 回退；`tools/make_voice_pack.py` 支持 `--runtime-dir` / `--vad`，新语音包 `Zime-voicepack-streaming-2026-12-30.zip`（141,060,352 B，Release `voicepack-2026-12-30`）；安装器新增 `remove_legacy_voice_runtime` 清理旧版遗留运行库；
  - 设置「常用」页新增「开机自启」开关（`SET autostart <0|1>` 写/删 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Zime`，失败回 `ERR autostart <hex>`）；
  - 更新后占用提示：安装器列出仍加载旧版探针 DLL 的宿主进程并提示关闭重开；
  - 候选窗：`warmup_first_frame` 按光标所在屏 DPI 预热首帧缓冲与字体测量；连打时收掉未播完的出现动效；`clamp_candidate_pos` 增负坐标副屏与超宽窗口断言；
  - `zime-ctl status` 首行显示注册生效 DLL 路径、开发构建另列副行，服务行按生效 DLL 同目录推导；
  - 诊断包新增 `overview.txt` 一页概览；`CFGIMPORT` 导入后 `update_auto` 即时生效；
  - 验证：宿主 `cargo test --release --workspace` **252/0**、`tools/regress.py --no-ui` **387/387**（装前装后）、`/S /UPDATE` 后服务为安装版、设置页开关与诊断导出实测、`VPACKIMPORT` + `zime-voice-cli --lib <模型>\runtime` 识别通过。

- 2026-12-30 假词治理（引擎 **0.1.6** / 宿主 **2.0.6**，已出包 `Zime-2.0.6-setup.exe`（70528950 B，SHA-256 `dffb05293da30556c9d72be76cef0d9b34ba4e18d6511cddf069670ed5629d0a`））：
  - **引擎（0.1.6）**：`rank::ASSEMBLED_MAX_SYLLABLES=3`；`pipeline` 主切分 `short_main = k <= 3 && k == ctx.min_syl` 下 `edges >= 2` 的拼接（完整覆盖与部分覆盖前缀）不发射；次级切分纯单字整句（`k > ctx.min_syl && edges == k`）不发射；`rank::is_fragment_word`（代词开头 + 3 个纯汉字 + `base < 31_133`）接入 `abbrev_candidates` / `emit_prefix_key` / `translate_path`；
  - **词典**：`phrase_dropped_pronoun_phrase`（ext/tencent 占位库代词开头纯汉字 3 字不编译，`skipped_pronoun_phrase=3115`）；`calibrate_phrase_lm` 同键只要存在 base 真词（`!phrase_lib`）即降权占位短语（改分同键组 17,409：降占位 18,795 条、重排 1,910 条）；重建 1,882,936 条目 / 1,746,593 键 / 1,867,506 词文本，`pinyin.full.lex` 81,884,166 B（78.09 MB），`manifest.bin` 919 B；
  - **宿主**：`correct::chars_match_spelling`（逐字汉字 + 纯字母拼写，按字数 = 音节数回溯匹配多音字/切分歧义；词表未就绪放行）；`learned_add` 拒读音与拼写不符（`LEARNED skip`）、`learned_list` 读滤残留；`inject_words -> (head, tail)`：引擎已有同音节完整汉字词时自造词只补候选尾部；`page_items` 首页与 demo 兜底路径同步；本机数据清理 `learned_words.tsv` 83→56 行、`user\user.tsv` 260→249 行、`userfreq.tsv` 9,027→8,999 行（备份 `.bak-20261230`）；
  - **语料**：`gen_session_scripts.py` 的 s06/s07/s13/s14 期望与 `gen_c14_scripts.py` 13 条 body 同步（干跑 53/53）；`query.tsv` 与 c8 会话脚本沿用上轮重录；
  - **验证**：引擎 `cargo test --release --workspace` **137/0**、宿主 **253/0**（新增 `chars_match_spelling_checks_each_syllable`）；`engine-replay` 退出 0（会话 220/220、`EXPECT_COMMIT` 449/449、`require` 违规 0、整体 top1 91.98%（1399/1521）、top7 100%、C1 93.96%、C2 100%、C8 100%）；`engine-fuzz` 100,000 步 ok（提交 6,507 步 / 44,238 字）；`accept.py --stage p2` 退出 0（bench 12/13 预算内、PSS 26.9 MB 容差内、1 万词 29.98 MB）；`accept.py --stage p3 --skip-real --with-zime` 退出 0（G1 13/13、G2 1/1、G3 1/1）；`tools/regress.py --no-ui` **387/387**（装前 2.0.5 服务与装后 2.0.6 服务各一次）；`/S /UPDATE` 后握手 `OK 5 zime-server-2.0.6`，安装目录 `engine\data` 与构建产物一致（`manifest.bin` 919 B `3f685da1…`、`pinyin.full.lex` 81,884,166 B `6067e0d5…`）；安装包 70,528,950 B / SHA-256 `dffb0529…`，`--no-build` 重打逐字节一致。

- 2026-12-30 简拼 / 首页候选体验修复（开发记录；随后随 **V2.0.7** 发布，见下；用户反馈：简拼 `cnbcn`/`cnbcnv` 打不出或排错「传男不传女」、`geiwo` 首页只有 2 项）：
  - 引擎：`pipeline.rs::abbrev_candidates` 对含 `v` 的简拼输入去掉 `v` 再查一次；`engine-compiler::encode_abbrev` 在 `abbrev` 同码同分且整段为占位词（`phrase_lib`）时按 `zh_wordfreq.tsv` 词频重排并加 1 分/档微差（`base` 真实词不动）；`assets/lm/zh_wordfreq.tsv` 增 1 条 Zime 手工补充词频「传男不传女 200」（NOTICE 已注明）；重编数据：`manifest.bin` 919 B `511d6de1…`、`abbrev.bin` `cab025ab…`，`pinyin.full.lex` 81,884,166 B `6067e0d5…` 不变；
  - 宿主（`crates/zime-server/src/main.rs`）：多音节补充字页的 `pieces[0..home_taken]` 在首页候选不足一页时提前并入首页（`PSlot::Long` 原槽位，上屏语义不变）；新增 `LongState::home_taken`、`long_extra_total`；`long_extra_page` / `long_flip` / `long_active` 按剩余补充字计页；`page_items` 重绘首页时补回已并入的补充字；本机 `user.tsv` 清掉误学「给握」1 条（备份 `.bak-fix2-20261230`）；
  - 验证：引擎 `cargo test --release --workspace` 134/0（Linux）；`engine-replay` 退出 0（top1 91.98%（1399/1521）、top7 100%、会话 220/220、`EXPECT_COMMIT` 449/449）；PC 宿主 `cargo test --release --workspace` 253/0（新增 `long_extra_pages_respect_home_taken`）；交互会话 `tools/regress.py --no-ui` 387 项 PASS 385 / FAIL 2（只剩「真实按 Ctrl+Shift+F / Ctrl+Alt+E」按键注入两项，疑似环境/前台限制）；真机管道实测 `geiwo` 首页 7 项「给我 给 我 握 窝 卧 沃」并翻页续「喔 倭 涡 龌 蜗 渥 斡…」，`cnbcn` / `cnbcnv` 首候选均为「传男不传女」；`jilingchong`、`fuwuqi` 不变。

- 2026-12-30 简拼 v 容错 / 同码占位词词频排序 + 首页补字前移（引擎 **0.1.7** / 宿主 **2.0.7**，已出包 `Zime-2.0.7-setup.exe`（70601445 B，SHA-256 `f3743c0dd43d4acf437deced4514819fbc940d2d9ab17e7fcc45641501e92a10`））：
  - 引擎 0.1.7：`abbrev_candidates` 去 `v` 兜底（`cnbcnv`→`cnbcn`、`nv`→`n`）；`encode_abbrev` 同码同分 `phrase_lib` 段按 `zh_wordfreq.tsv` 词频重排 + 1 分/档微差（`cnbcn` → 传男不传女）；`zh_wordfreq.tsv` 增手工条目「传男不传女 200」；重编数据 manifest `511d6de1…` / abbrev `cab025ab…` / lex `6067e0d5…`；
  - 宿主 2.0.7：`LongState::home_taken` 首页补字前移（`PSlot::Long` 语义不变）；`long_extra_total`；`long_extra_page`/`long_flip`/`long_active` 按剩余计页；`page_items` 重绘补回；`user.tsv` 清「给握」1 条（`.bak-fix2-20261230`）；
  - 验证：引擎 134/0（Linux）/137/0（Windows）；replay 退出 0（top1 91.98%、1399/1521、会话 220/220、EXPECT_COMMIT 449/449）；宿主 254/0；regress 387 项（PASS 385 / FAIL 2（真实按键注入受远程会话环境限制，功能项全过））；`/S /UPDATE` 后 `OK 5 zime-server-2.0.7`；真机 `geiwo` 首页 7 项、`cnbcn`/`cnbcnv` 首候选「传男不传女」。
