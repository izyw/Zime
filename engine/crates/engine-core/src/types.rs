//! 对外类型（api-v0 §3–§4）。字段与语义以 `docs/engine/api-v0.md` 为准。

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

/// 方案 id：稳定、小写点分，如 `pinyin.full`、`pinyin.double.xiaohe`。
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SchemaId(Arc<str>);

impl SchemaId {
    pub fn new(s: &str) -> Self {
        SchemaId(Arc::from(s))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SchemaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for SchemaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SchemaId({:?})", &*self.0)
    }
}

impl From<&str> for SchemaId {
    fn from(s: &str) -> Self {
        SchemaId::new(s)
    }
}

impl From<String> for SchemaId {
    fn from(s: String) -> Self {
        SchemaId(Arc::from(s.as_str()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataVersion {
    pub format: u32,
    pub hash: [u8; 32],
    pub tool: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodecKind {
    /// 全拼：规范拼音与按键串一致（恒等映射）。
    Full,
    /// 双拼·自然码键位。
    DoublePinyinZiran,
    /// 双拼·微软键位（`ing` 键为 `;`）。
    DoublePinyinMs,
    /// 双拼·小鹤键位。
    DoublePinyinXiaohe,
}

impl CodecKind {
    /// 是否双拼（按音节位置解码，非恒等映射）。
    pub fn is_double_pinyin(self) -> bool {
        !matches!(self, CodecKind::Full)
    }

    /// 产物 manifest 的 codec 标签（0=全拼，1/2/3=自然码/微软/小鹤）。
    pub fn tag(self) -> u8 {
        match self {
            CodecKind::Full => 0,
            CodecKind::DoublePinyinZiran => 1,
            CodecKind::DoublePinyinMs => 2,
            CodecKind::DoublePinyinXiaohe => 3,
        }
    }

    pub fn from_tag(tag: u8) -> Option<CodecKind> {
        match tag {
            0 => Some(CodecKind::Full),
            1 => Some(CodecKind::DoublePinyinZiran),
            2 => Some(CodecKind::DoublePinyinMs),
            3 => Some(CodecKind::DoublePinyinXiaohe),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaInfo {
    pub id: SchemaId,
    pub name: String,
    pub description: String,
    pub codec: CodecKind,
}

#[derive(Clone, Debug, Default)]
pub struct WorkspaceOptions {
    /// 打开时是否对全部产物重算 SHA-256（仅诊断/测试开启；默认只校验头部与长度，避免冷启动触碰整份文件）。
    pub verify_hashes: bool,
    /// 可选数据分层目录：主目录找不到某个数据文件时，按顺序在额外目录中查找。
    /// 用于“基础包 + 可选模型/编码包”的移动端/多端分发；文件仍按 manifest 校验大小与哈希。
    pub extra_dirs: Vec<PathBuf>,
    /// 轻量数据包允许缺少 manifest 登记的扩展产物（如 abbrev/rerank 等可选能力）：
    /// 缺失的扩展会被跳过，引擎按能力不可用降级，而不是拒绝启动。
    /// 词典方案文件仍必须存在。
    pub allow_missing_ext: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionOptions {
    pub page_size: u16,
    pub fuzzy: FuzzyMask,
    pub learn: bool,
    pub abbrev: bool,
    pub correction: bool,
    pub traditional: bool,
    pub emoji: bool,
    /// 是否把精确符号码候选（`symbols.bin`）并入候选流。
    /// 默认 `true`（独立使用引擎时符号随流排序）；宿主已自带符号注入时设 `false`，
    /// 让分页只由词典/用户/日期等候选占满，再由宿主按自身界面规则追加符号。
    pub symbols: bool,
    /// 预编辑是否显示原始键串（false 时双拼显示规范拼音；不影响键串与候选）。
    pub show_raw: bool,
    /// 完整覆盖输入时，每个切分路径列出的整句候选束数量（1..=64，默认 4；实验可开大以扩 n-best 覆盖）。
    pub nbest_full: u8,
    /// 词图每个音节层保留的路径束宽（默认 8；实验可开大以扩整句 n-best 覆盖）。
    pub beam_width: u8,
}

impl Default for SessionOptions {
    fn default() -> Self {
        SessionOptions {
            page_size: 7,
            fuzzy: FuzzyMask(0),
            learn: true,
            abbrev: true,
            correction: true,
            traditional: false,
            emoji: false,
            symbols: true,
            show_raw: false,
            nbest_full: 4,
            beam_width: 8,
        }
    }
}

impl SessionOptions {
    pub const MIN_PAGE_SIZE: u16 = 1;
    pub const MAX_PAGE_SIZE: u16 = 10;
    pub const MIN_NBEST_FULL: u8 = 1;
    pub const MAX_NBEST_FULL: u8 = 64;
    pub const MIN_BEAM_WIDTH: u8 = 2;
    pub const MAX_BEAM_WIDTH: u8 = 64;

    pub fn is_valid(&self) -> bool {
        (Self::MIN_PAGE_SIZE..=Self::MAX_PAGE_SIZE).contains(&self.page_size)
            && (Self::MIN_NBEST_FULL..=Self::MAX_NBEST_FULL).contains(&self.nbest_full)
            && (Self::MIN_BEAM_WIDTH..=Self::MAX_BEAM_WIDTH).contains(&self.beam_width)
    }
}

/// 模糊音 8 组位掩码。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FuzzyMask(pub u16);

impl FuzzyMask {
    pub const ZH_Z: u16 = 1 << 0;
    pub const CH_C: u16 = 1 << 1;
    pub const SH_S: u16 = 1 << 2;
    pub const N_L: u16 = 1 << 3;
    pub const F_H: u16 = 1 << 4;
    pub const AN_ANG: u16 = 1 << 5;
    pub const EN_ENG: u16 = 1 << 6;
    pub const IN_ING: u16 = 1 << 7;

    pub const NONE: FuzzyMask = FuzzyMask(0);

    pub fn bits(self) -> u16 {
        self.0
    }
    pub fn contains(self, bit: u16) -> bool {
        self.0 & bit != 0
    }
    pub fn from_bits(bits: u16) -> Self {
        FuzzyMask(bits & 0x00ff)
    }
    /// 解析 `zh-z,ch-c,...` 列表；未知项返回 Err。
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut bits = 0u16;
        for part in spec.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            bits |= match p {
                "zh-z" | "z-zh" => Self::ZH_Z,
                "ch-c" | "c-ch" => Self::CH_C,
                "sh-s" | "s-sh" => Self::SH_S,
                "n-l" | "l-n" => Self::N_L,
                "f-h" | "h-f" => Self::F_H,
                "an-ang" | "ang-an" => Self::AN_ANG,
                "en-eng" | "eng-en" => Self::EN_ENG,
                "in-ing" | "ing-in" => Self::IN_ING,
                other => return Err(format!("未知模糊音组：{other}")),
            };
        }
        Ok(FuzzyMask(bits))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionChange {
    PageSize(u16),
    Fuzzy(FuzzyMask),
    Learn(bool),
    Abbrev(bool),
    Correction(bool),
    Traditional(bool),
    Emoji(bool),
    ShowRaw(bool),
    NbestFull(u8),
    BeamWidth(u8),
}

/// 规范音节下标半开区间；v0 候选 start 恒为 0。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: u32, end: u32) -> Self {
        Span { start, end }
    }
}

/// 定点分数，缩放 1<<12；只保证可比，不承诺数值稳定。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Score(pub i64);

impl Score {
    pub const SCALE: i64 = 1 << 12;
    pub fn value(self) -> i64 {
        self.0
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CandidateKind {
    Word,
    SingleChar,
    Phrase,
    English,
    Symbol,
    Emoji,
    Date,
    Number,
    Other,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CandidateSource {
    Dictionary,
    UserPhrase,
    UserLearned,
    BuiltinPhrase,
    EnglishLexicon,
    DateRule,
    ToolRule,
    SymbolTable,
    EmojiTable,
}

/// v 面板符号分类（api-v0 §7）：`key` 为分类代码（如 `vfh`），`title` 为分类名，
/// `items` 为该分类下的符号（`SymbolItem.code` 即所属分类代码）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolCategory {
    pub key: String,
    pub title: String,
    pub items: Vec<SymbolItem>,
}

/// v 面板分类下的一个符号条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolItem {
    pub text: String,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    pub comment: Option<String>,
    pub source: CandidateSource,
    pub kind: CandidateKind,
    pub span: Span,
    pub score: Score,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreeditSegment {
    pub span: Span,
    pub display: String,
    pub fixed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preedit {
    pub raw: String,
    pub cursor: u16,
    pub segments: Vec<PreeditSegment>,
    pub hint: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageInfo {
    pub index: u32,
    pub size: u16,
    pub has_prev: bool,
    pub has_next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveUnit {
    ByChar,
    BySyllable,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Text(Arc<str>),
    Backspace,
    DeleteForward,
    Select { index: u16 },
    Page { delta: i32 },
    MoveCursor { delta: i32, unit: MoveUnit },
    Commit,
    Cancel,
    CommitRaw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitOrigin {
    Candidate,
    Raw,
    Punct,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LearnEntry {
    pub text: String,
    /// 规范音节 id 序列（只含已选中的词，不含未提交原文）。
    pub syllables: Vec<u16>,
    /// 学习后的累计次数。
    pub weight: u32,
}

/// 不透明学习批次；宿主交给 UserStore 异步落盘。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LearnBatch {
    entries: Vec<LearnEntry>,
}

impl LearnBatch {
    pub fn new(entries: Vec<LearnEntry>) -> Self {
        LearnBatch { entries }
    }
    pub fn entries(&self) -> &[LearnEntry] {
        &self.entries
    }
    pub fn into_entries(self) -> Vec<LearnEntry> {
        self.entries
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Commit { text: String, origin: CommitOrigin },
    Persist(LearnBatch),
    Beep,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepOutput {
    pub preedit: Option<Preedit>,
    pub page: Vec<Candidate>,
    pub page_info: PageInfo,
    pub selected: u16,
    pub effects: Vec<Effect>,
    pub error: Option<EngineError>,
}

impl StepOutput {
    pub fn idle() -> Self {
        StepOutput {
            preedit: None,
            page: Vec::new(),
            page_info: PageInfo {
                index: 0,
                size: SessionOptions::default().page_size,
                has_prev: false,
                has_next: false,
            },
            selected: 0,
            effects: Vec::new(),
            error: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PunctContext {
    pub ascii_punct: bool,
    pub full_shape: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PunctOutput {
    pub text: String,
    /// 成对符号内光标落点（字符偏移）。
    pub caret: Option<u16>,
}

/// 宿主注入的日期时间（引擎不读时钟）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// 0=周日 … 6=周六
    pub weekday: u8,
}

/// 宿主注入的外部上下文（引擎不读时钟；全部由调用方给定，确定性可回放）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalContext {
    pub now: Option<CivilTime>,
    /// 本地时区相对 UTC 的分钟偏移（东区为正；默认 +08:00 = 480）。
    /// 仅用于 `dt`（ISO 8601 时区后缀）与 `ts`（Unix 秒换算）。
    pub utc_offset_minutes: i32,
}

impl Default for ExternalContext {
    fn default() -> Self {
        ExternalContext {
            now: None,
            utc_offset_minutes: 480,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    pub text: String,
    pub score: i64,
    pub source: CandidateSource,
    pub span: Span,
}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    NotFound,
    BadManifest(String),
    UnsupportedFormat { found: u32, supported: u32 },
    HashMismatch { file: String },
    Io(String),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::NotFound => write!(f, "数据目录或产物不存在"),
            OpenError::BadManifest(s) => write!(f, "manifest 损坏：{s}"),
            OpenError::UnsupportedFormat { found, supported } => {
                write!(f, "不支持的产物格式 {found}（支持 {supported}）")
            }
            OpenError::HashMismatch { file } => write!(f, "产物哈希不匹配：{file}"),
            OpenError::Io(s) => write!(f, "IO 错误：{s}"),
        }
    }
}

impl std::error::Error for OpenError {}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaError {
    UnknownSchema(SchemaId),
    SchemaNotLoaded(SchemaId),
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchemaError::UnknownSchema(id) => write!(f, "未知方案：{id}"),
            SchemaError::SchemaNotLoaded(id) => write!(f, "方案未加载：{id}"),
        }
    }
}

impl std::error::Error for SchemaError {}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionError {
    UnknownSchema(SchemaId),
    SchemaNotLoaded(SchemaId),
    InvalidOption(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::UnknownSchema(id) => write!(f, "未知方案：{id}"),
            SessionError::SchemaNotLoaded(id) => write!(f, "方案未加载：{id}"),
            SessionError::InvalidOption(s) => write!(f, "非法选项：{s}"),
        }
    }
}

impl std::error::Error for SessionError {}

#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    CorruptIndex(String),
    Invariant(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::CorruptIndex(s) => write!(f, "索引损坏：{s}"),
            EngineError::Invariant(s) => write!(f, "不变量被破坏：{s}"),
        }
    }
}

impl std::error::Error for EngineError {}
