//! Zime 拼音引擎内核。
//!
//! 设计见 `docs/engine/design.md`，对宿主的 API 见 `docs/engine/api-v0.md`。
//!
//! 硬约束：本 crate 不依赖 Win32 / 网络 / 进程启动；文件访问只允许在 `data` 模块
//! 读取编译产物（mmap 读取），不得出现宿主配置、日志落盘或用户原文写出。
//! 全 crate 禁止 `unsafe`，唯一例外是 `data::map_readonly` 中的 mmap 建立（就地 `allow`）。

#![deny(unsafe_code)]

/// 类型：码 token、span、候选、事件、选项、效果、错误（api-v0 §3–§4）。
pub mod types;

/// 会话状态机：建会话、步进、选项热更新（api-v0 §2、§4）。
pub mod session;

/// 拼音层：规范拼音、音节表、全拼切分（design §5；双拼/模糊/简拼/纠错在 P2）。
pub mod pinyin;

/// 排序：定分与 tie-break 全序（api-v0 §5；top-k 惰性枚举在后续优化阶段）。
pub mod rank;

/// 候选流水线：词典、整句、前缀、用户词（后续阶段追加英文/日期/Emoji/简繁等）。
pub mod pipeline;

/// 长输入字 n-gram 统计重排（实验特性；数据文件存在时启用）。
pub mod rerank;

/// 用户模型：学习事件、权重、覆盖层（design §7）。
pub mod user;

/// 编译产物读取：版本、哈希、mmap 索引（design §6）。
pub mod data;

/// 标点：方案标点表查询与成对符号补全（api-v0 §6）。
pub mod punct;

/// 日期/时间触发词规则（P2，C12）：只依赖注入的 `CivilTime`，不读时钟。
pub mod date;

/// 内置小工具路由（农历 / 数字金额大写 / 计算器 / UUID / Unicode）。
pub mod tools;

/// 公历转农历（1901–2100 内置数据表）。
pub mod lunar;

/// 公历日历（`rl`）：日期条目与整月月历文本。
pub mod calendar;

/// 数字与金额大写（`R`/`r` + 数字）。
pub mod rmb;

/// 计算器（`cC`/`cc` + 表达式，纯 Rust 求值）。
pub mod calc;

/// 符号 / Emoji / v 面板数据（P2，C10）：`symbols.bin`、`emoji.bin` 解析与查询。
pub mod symbols;

/// 英文词表与中英混输表（P2，C9）：`english.bin` 只读查询（零解析、mmap 直接二分）。
pub mod english;

/// 简繁转换表（P2，C11）：`traditional.bin` 只读查询（短语最长匹配 + 单字表，OpenCC s2t 口径）。
pub mod traditional;

/// 简拼索引（P2，C4）：`abbrev.bin` 只读查询（每音节首字母缩写码 → 词典词条）。
pub mod abbrev;

/// 全拼自动纠错（P2，C6）：相邻重复字母去冗与换位/删字母候选（纯拼写规则）。
pub mod correction;

/// 可选阶段埋点（feature `profile`；默认关闭，不影响正常测量）。
pub mod prof;

pub use crate::data::{
    sha256, LexStats, Schema, SchemaRef, Workspace, MANIFEST_FILE,
};
pub use crate::pinyin::{segment, syllable_count, syllable_id, syllable_str, SyllablePath};
pub use crate::punct::punct;
pub use crate::session::Session;
pub use crate::symbols::{is_emoji_text, symbol_categories, symbol_category, symbol_page};
pub use crate::traditional::{to_traditional, traditional_stats};
pub use crate::abbrev::{abbrev_stats, AbbrevStats};
pub use crate::types::*;
pub use crate::user::{
    expand_phrase, phrase_title, ImportReport, PhraseError, UserClear, UserOverlay, UserRecord,
};
