//! 用户模型（P1 基础版 + P2 C13 扩展）：内存覆盖层 + 学习权重 + 置顶 / 删除墓碑 /
//! 自定义短语 / 清空 / TSV 导入导出（纯字符串，无文件 IO——落盘归宿主 `UserStore`）。
//!
//! 存储（append-only 日志 / 快照 / 落盘）归宿主；引擎只维护内存覆盖层，
//! 由选词产生 `LearnBatch` 并同步写入本覆盖层（选词后立即影响当前会话候选流）。
//! 管理操作（置顶 / 取消置顶 / 删除 / 短语 / 清空 / 导入）既可经 `Session::*_candidate`、
//! `add_phrase`、`import_user_tsv` 等调用（会重算当前候选流），也可直接在本类型上操作后
//! 用 `Session::user_changed()` 触发重算。

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use crate::types::{CivilTime, Score};

/// 自定义短语表上限（超出时丢弃最旧的一条；与宿主旧版 `PHRASE_MAX` 一致）。
pub const PHRASE_MAX: usize = 500;
/// 短语代码最大长度（ASCII 字母/数字，1..=32）。
pub const PHRASE_CODE_MAX: usize = 32;
/// 短语正文最大字符数。
pub const PHRASE_TEXT_MAX: usize = 1000;
/// 候选窗标题（首行）最大字符数，超出截断并加 `…`（与宿主旧版一致）。
pub const PHRASE_TITLE_MAX: usize = 24;

/// 学习次数到加分的定点映射：ln(1+count) * 2 * SCALE，封顶 6 * SCALE。
pub fn user_bonus(count: u32) -> i64 {
    if count == 0 {
        return 0;
    }
    let v = ((1.0 + count as f64).ln() * 2.0 * Score::SCALE as f64).round() as i64;
    v.min(6 * Score::SCALE)
}

/// 覆盖层里一个已学词条的边分基线（扣边惩罚之前）：20 * SCALE + 加分。
/// 扣除词边/单字边惩罚后，已学词边约 9 起、已学单字约 4 起，都高于任何词典条目
/// （词典最高词边 ≈ ln(1.2e6) - 11 ≈ 3，最高单字边 ≈ 18.2 - 16 ≈ 2.2）。
pub fn user_base_score(count: u32) -> i64 {
    20 * Score::SCALE + user_bonus(count)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRecord {
    pub text: String,
    pub count: u32,
}

/// 自定义短语入参错误（`add_phrase`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhraseError {
    /// 代码为空、超过 32 字节或含非 ASCII 字母/数字字符。
    InvalidCode,
    /// 正文为空、超过 1000 字符或含制表符 / NUL。
    InvalidText,
}

impl fmt::Display for PhraseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PhraseError::InvalidCode => {
                f.write_str("短语代码非法（需 1..=32 位 ASCII 字母/数字）")
            }
            PhraseError::InvalidText => {
                f.write_str("短语正文非法（需非空且不超过 1000 字符、不含制表符/NUL）")
            }
        }
    }
}

impl std::error::Error for PhraseError {}

/// 清空用户层的目标（`Session::clear_user` / `UserOverlay::clear_*`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserClear {
    /// 已学词（含次数）。
    Learned,
    /// 置顶。
    Pinned,
    /// 删除墓碑。
    Erased,
    /// 自定义短语。
    Phrases,
    /// 全部四类。
    All,
}

/// TSV 导入结果统计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// 成功导入的已学词行数。
    pub words: usize,
    /// 成功导入的置顶行数。
    pub pins: usize,
    /// 成功导入的删除墓碑行数。
    pub erased: usize,
    /// 成功导入的自定义短语行数。
    pub phrases: usize,
    /// 格式非法 / 未知类型被跳过的行数。
    pub skipped: usize,
}

impl ImportReport {
    pub fn imported(&self) -> usize {
        self.words + self.pins + self.erased + self.phrases
    }
}

#[derive(Default)]
struct UserState {
    /// 规范音节 id 序列 -> 该码下学过的词。
    by_code: HashMap<Vec<u16>, Vec<UserRecord>>,
    /// 规范音节 id 序列 -> 置顶词文本（插入序，去重）。
    pins: HashMap<Vec<u16>, Vec<String>>,
    /// 规范音节 id 序列 -> 删除墓碑文本（负极记录：该 (码, 词) 不再出现）。
    erased: HashMap<Vec<u16>, Vec<String>>,
    /// 自定义短语（代码小写 ASCII 字母/数字 -> 正文；按插入序）。
    phrases: Vec<(String, String)>,
}

/// 可克隆的共享句柄：内部只读快照 + 原子写（单进程内并发只读安全）。
#[derive(Clone, Default)]
pub struct UserOverlay {
    inner: Arc<RwLock<UserState>>,
}

fn read_lock(inner: &RwLock<UserState>) -> std::sync::RwLockReadGuard<'_, UserState> {
    inner.read().unwrap_or_else(|e| e.into_inner())
}

fn write_lock(inner: &RwLock<UserState>) -> std::sync::RwLockWriteGuard<'_, UserState> {
    inner.write().unwrap_or_else(|e| e.into_inner())
}

impl UserOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    /// 覆盖层是否完全为空（四类皆无）。含墓碑/置顶/短语时不算空——
    /// 否则流水线会跳过用户层导致墓碑失效。
    pub fn is_empty(&self) -> bool {
        let g = read_lock(&self.inner);
        g.by_code.values().all(|v| v.is_empty())
            && g.pins.values().all(|v| v.is_empty())
            && g.erased.values().all(|v| v.is_empty())
            && g.phrases.is_empty()
    }

    // -- 已学词 ----------------------------------------------------------

    /// 记录一次选词；返回该 (code,text) 的新累计次数。同时清除该 (码, 词) 的删除墓碑
    /// （重新学习即恢复）。
    pub fn record(&self, syllables: &[u16], text: &str, delta: u32) -> u32 {
        let mut g = write_lock(&self.inner);
        let key = syllables.to_vec();
        let list = g.by_code.entry(key.clone()).or_default();
        let count = if let Some(r) = list.iter_mut().find(|r| r.text == text) {
            r.count = r.count.saturating_add(delta);
            r.count
        } else {
            list.push(UserRecord {
                text: text.to_string(),
                count: delta,
            });
            delta
        };
        remove_text(&mut g.erased, &key, text);
        count
    }

    /// 合并导入一条已学词：次数取 `max(已有, count)`（与宿主导入合并规则一致，保证幂等）；
    /// 清除该 (码, 词) 的删除墓碑。返回合并后的次数。
    pub fn merge_record(&self, syllables: &[u16], text: &str, count: u32) -> u32 {
        let count = count.max(1);
        let mut g = write_lock(&self.inner);
        let key = syllables.to_vec();
        let list = g.by_code.entry(key.clone()).or_default();
        let merged = if let Some(r) = list.iter_mut().find(|r| r.text == text) {
            r.count = r.count.max(count);
            r.count
        } else {
            list.push(UserRecord {
                text: text.to_string(),
                count,
            });
            count
        };
        remove_text(&mut g.erased, &key, text);
        merged
    }

    /// 查询某码下学过的词（按次数降序、文本升序，稳定顺序）。
    pub fn lookup(&self, syllables: &[u16]) -> Vec<UserRecord> {
        let g = read_lock(&self.inner);
        let Some(list) = g.by_code.get(syllables) else {
            return Vec::new();
        };
        let mut v = list.clone();
        v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.text.cmp(&b.text)));
        v
    }

    /// 已学该词的总次数（所有码合计；用于对词典候选加用户权重）。
    pub fn count_of_text(&self, text: &str) -> u32 {
        let g = read_lock(&self.inner);
        let mut total = 0u32;
        for list in g.by_code.values() {
            if let Some(r) = list.iter().find(|r| r.text == text) {
                total = total.saturating_add(r.count);
            }
        }
        total
    }

    pub fn len_entries(&self) -> usize {
        let g = read_lock(&self.inner);
        g.by_code.values().map(|v| v.len()).sum()
    }

    // -- 置顶 ------------------------------------------------------------

    /// 置顶一个 (码, 词)。已置顶返回 `false`。
    pub fn pin(&self, syllables: &[u16], text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let mut g = write_lock(&self.inner);
        let list = g.pins.entry(syllables.to_vec()).or_default();
        if list.iter().any(|t| t == text) {
            return false;
        }
        list.push(text.to_string());
        true
    }

    /// 取消置顶一个 (码, 词)。确曾置顶返回 `true`。
    pub fn unpin(&self, syllables: &[u16], text: &str) -> bool {
        let mut g = write_lock(&self.inner);
        let key = syllables.to_vec();
        let removed = match g.pins.get_mut(&key) {
            Some(list) => {
                let before = list.len();
                list.retain(|t| t != text);
                before != list.len()
            }
            None => false,
        };
        if g.pins.get(&key).map_or(false, |v| v.is_empty()) {
            g.pins.remove(&key);
        }
        removed
    }

    pub fn is_pinned(&self, syllables: &[u16], text: &str) -> bool {
        let g = read_lock(&self.inner);
        g.pins
            .get(syllables)
            .map_or(false, |list| list.iter().any(|t| t == text))
    }

    /// 某码下的置顶词（插入序）。
    pub fn pins_for(&self, syllables: &[u16]) -> Vec<String> {
        let g = read_lock(&self.inner);
        g.pins.get(syllables).cloned().unwrap_or_default()
    }

    pub fn pin_count(&self) -> usize {
        let g = read_lock(&self.inner);
        g.pins.values().map(|v| v.len()).sum()
    }

    // -- 删除（墓碑） ----------------------------------------------------

    /// 删除一个 (码, 词)：移除已学记录与置顶，并写入墓碑（负极记录，词典同词不再出现）。
    /// 有新变化（移除或墓碑新增）返回 `true`。重新 `record`/`merge_record` 即可恢复。
    pub fn erase(&self, syllables: &[u16], text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let mut g = write_lock(&self.inner);
        let key = syllables.to_vec();
        let mut changed = false;
        if let Some(list) = g.by_code.get_mut(&key) {
            let before = list.len();
            list.retain(|r| r.text != text);
            if list.len() != before {
                changed = true;
            }
            if list.is_empty() {
                g.by_code.remove(&key);
            }
        }
        if let Some(list) = g.pins.get_mut(&key) {
            let before = list.len();
            list.retain(|t| t != text);
            if list.len() != before {
                changed = true;
            }
            if list.is_empty() {
                g.pins.remove(&key);
            }
        }
        let tomb = g.erased.entry(key).or_default();
        if !tomb.iter().any(|t| t == text) {
            tomb.push(text.to_string());
            changed = true;
        }
        changed
    }

    pub fn is_erased(&self, syllables: &[u16], text: &str) -> bool {
        let g = read_lock(&self.inner);
        g.erased
            .get(syllables)
            .map_or(false, |list| list.iter().any(|t| t == text))
    }

    pub fn erased_count(&self) -> usize {
        let g = read_lock(&self.inner);
        g.erased.values().map(|v| v.len()).sum()
    }

    // -- 清空 ------------------------------------------------------------

    /// 清空已学词（含次数），返回移除条数。
    pub fn clear_learned(&self) -> usize {
        let mut g = write_lock(&self.inner);
        let n: usize = g.by_code.values().map(|v| v.len()).sum();
        g.by_code.clear();
        n
    }

    /// 清空置顶，返回移除条数。
    pub fn clear_pins(&self) -> usize {
        let mut g = write_lock(&self.inner);
        let n: usize = g.pins.values().map(|v| v.len()).sum();
        g.pins.clear();
        n
    }

    /// 清空删除墓碑，返回移除条数。
    pub fn clear_erased(&self) -> usize {
        let mut g = write_lock(&self.inner);
        let n: usize = g.erased.values().map(|v| v.len()).sum();
        g.erased.clear();
        n
    }

    /// 清空自定义短语，返回移除条数。
    pub fn clear_phrases(&self) -> usize {
        let mut g = write_lock(&self.inner);
        let n = g.phrases.len();
        g.phrases.clear();
        n
    }

    /// 按 `UserClear` 清空，返回移除条数。
    pub fn clear(&self, target: UserClear) -> usize {
        match target {
            UserClear::Learned => self.clear_learned(),
            UserClear::Pinned => self.clear_pins(),
            UserClear::Erased => self.clear_erased(),
            UserClear::Phrases => self.clear_phrases(),
            UserClear::All => {
                let mut g = write_lock(&self.inner);
                let n = g.by_code.values().map(|v| v.len()).sum::<usize>()
                    + g.pins.values().map(|v| v.len()).sum::<usize>()
                    + g.erased.values().map(|v| v.len()).sum::<usize>()
                    + g.phrases.len();
                g.by_code.clear();
                g.pins.clear();
                g.erased.clear();
                g.phrases.clear();
                n
            }
        }
    }

    // -- 自定义短语 ------------------------------------------------------

    /// 新增自定义短语：代码规范化为小写 ASCII 字母/数字（1..=32）；正文去首尾空白、
    /// `\r\n`/`\r`/字面 `\n` 统一为换行、非空、≤1000 字符、不含制表符/NUL。
    /// 已存在相同 (代码, 正文) 返回 `Ok(false)`；超 500 条时丢弃最旧一条再追加。
    pub fn add_phrase(&self, code: &str, text: &str) -> Result<bool, PhraseError> {
        let code = normalize_phrase_code(code).ok_or(PhraseError::InvalidCode)?;
        let text = normalize_phrase_text(text).ok_or(PhraseError::InvalidText)?;
        let mut g = write_lock(&self.inner);
        if g.phrases.iter().any(|(c, t)| *c == code && *t == text) {
            return Ok(false);
        }
        if g.phrases.len() >= PHRASE_MAX {
            let drop = g.phrases.len() + 1 - PHRASE_MAX;
            g.phrases.drain(0..drop);
        }
        g.phrases.push((code, text));
        Ok(true)
    }

    /// 删除某代码下的全部自定义短语，返回移除条数（代码非法视为 0）。
    pub fn remove_phrase(&self, code: &str) -> usize {
        let Some(code) = normalize_phrase_code(code) else {
            return 0;
        };
        let mut g = write_lock(&self.inner);
        let before = g.phrases.len();
        g.phrases.retain(|(c, _)| *c != code);
        before - g.phrases.len()
    }

    /// 删除指定 (代码, 正文) 的一条短语；返回是否删除。
    pub fn remove_phrase_exact(&self, code: &str, text: &str) -> bool {
        let (Some(code), Some(text)) = (normalize_phrase_code(code), normalize_phrase_text(text))
        else {
            return false;
        };
        let mut g = write_lock(&self.inner);
        let before = g.phrases.len();
        let mut removed = false;
        g.phrases.retain(|(c, t)| {
            if !removed && *c == code && *t == text {
                removed = true;
                false
            } else {
                true
            }
        });
        before - g.phrases.len() == 1
    }

    /// 全部自定义短语（插入序，`(code, 正文)`）。
    pub fn phrases(&self) -> Vec<(String, String)> {
        let g = read_lock(&self.inner);
        g.phrases.clone()
    }

    pub fn phrase_count(&self) -> usize {
        let g = read_lock(&self.inner);
        g.phrases.len()
    }

    /// 输入串（小写）精确命中的短语正文列表（插入序，未展开变量）。
    pub fn phrases_for(&self, raw: &str) -> Vec<String> {
        let g = read_lock(&self.inner);
        if g.phrases.is_empty() {
            return Vec::new();
        }
        g.phrases
            .iter()
            .filter(|(c, _)| c == raw)
            .map(|(_, t)| t.clone())
            .collect()
    }

    /// 输入串（小写）精确命中的短语正文逐条回调（读锁内、零克隆，插入序，未展开变量）。
    /// 查询热路径用：避免为每条命中克隆正文，也不构造中间 `Vec`。
    pub fn for_each_phrase(&self, raw: &str, mut f: impl FnMut(&str)) {
        let g = read_lock(&self.inner);
        if g.phrases.is_empty() {
            return;
        }
        for (c, t) in &g.phrases {
            if c == raw {
                f(t.as_str());
            }
        }
    }

    // -- TSV 导入导出（引擎格式 v1，见 api-v0 §7.5）-----------------------

    /// 导出用户层为确定性 TSV 文本（v1）：注释头 + 表头 + 行
    /// `kind<TAB>text<TAB>code<TAB>count`。顺序：word（码串, 词）→ pin → erase → phrase（插入序）。
    pub fn export_tsv(&self) -> String {
        let g = read_lock(&self.inner);
        let mut out = String::new();
        out.push_str("# Zime 引擎用户层 TSV v1（kind=word 已学词 / pin 置顶 / erase 删除墓碑 / phrase 自定义短语）\n");
        out.push_str("# 列：kind<TAB>text<TAB>code<TAB>count；word/pin/erase 的 code 为空格分隔的规范音节；text 中 \\t \\n \\r \\\\ 转义\n");
        out.push_str("kind\ttext\tcode\tcount\n");
        let code_str = |ids: &[u16]| -> String {
            ids.iter()
                .map(|&id| crate::pinyin::syllable_str(id).unwrap_or(""))
                .collect::<Vec<_>>()
                .join(" ")
        };
        // word
        let mut words: Vec<(String, String, u32)> = Vec::new();
        for (ids, list) in g.by_code.iter() {
            let code = code_str(ids);
            for r in list {
                words.push((code.clone(), r.text.clone(), r.count));
            }
        }
        words.sort();
        for (code, text, count) in words {
            out.push_str(&format!(
                "word\t{}\t{}\t{}\n",
                tsv_escape(&text),
                code,
                count
            ));
        }
        // pin
        let mut pins: Vec<(String, String)> = Vec::new();
        for (ids, list) in g.pins.iter() {
            let code = code_str(ids);
            for text in list {
                pins.push((code.clone(), text.clone()));
            }
        }
        pins.sort();
        for (code, text) in pins {
            out.push_str(&format!("pin\t{}\t{}\t0\n", tsv_escape(&text), code));
        }
        // erase
        let mut erases: Vec<(String, String)> = Vec::new();
        for (ids, list) in g.erased.iter() {
            let code = code_str(ids);
            for text in list {
                erases.push((code.clone(), text.clone()));
            }
        }
        erases.sort();
        for (code, text) in erases {
            out.push_str(&format!("erase\t{}\t{}\t0\n", tsv_escape(&text), code));
        }
        // phrase（保持表内顺序）
        for (code, text) in g.phrases.iter() {
            out.push_str(&format!("phrase\t{}\t{}\t0\n", tsv_escape(text), code));
        }
        out
    }

    /// 导入用户层 TSV（v1，与 `export_tsv` 互逆；容忍 BOM / 注释 / 空行 / 表头）。
    /// 规则：
    /// - `word`：次数取 `max(已有, count)`（缺省 1），并清除同键墓碑；
    /// - `pin`：置顶；`erase`：删除墓碑（移除同键已学与置顶）；`phrase`：`add_phrase`（校验同新增）；
    /// - 行字段不足 / 未知 kind / 音节非法 / 短语非法 → 计入 `skipped`，不报错；
    /// - 完全没有内容行（全空/全注释）→ `Err`。
    pub fn import_tsv(&self, text: &str) -> Result<ImportReport, String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut report = ImportReport::default();
        let mut content_rows = 0usize;
        for raw in text.lines() {
            let line = raw.trim_end_matches('\r');
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            // 表头行（kind<TAB>text<TAB>code<TAB>count）忽略
            if cols.first().map(|s| s.trim()) == Some("kind")
                && cols.get(1).map(|s| s.trim()) == Some("text")
            {
                continue;
            }
            content_rows += 1;
            if cols.len() < 3 {
                report.skipped += 1;
                continue;
            }
            let kind = cols[0].trim();
            let text = tsv_unescape(cols[1].trim());
            let code = cols[2].trim();
            let count = cols
                .get(3)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            match kind {
                "word" | "pin" | "erase" => {
                    let Some(ids) = parse_code_syllables(code) else {
                        report.skipped += 1;
                        continue;
                    };
                    if text.is_empty() {
                        report.skipped += 1;
                        continue;
                    }
                    match kind {
                        "word" => {
                            self.merge_record(&ids, &text, count);
                            report.words += 1;
                        }
                        "pin" => {
                            self.pin(&ids, &text);
                            report.pins += 1;
                        }
                        _ => {
                            self.erase(&ids, &text);
                            report.erased += 1;
                        }
                    }
                }
                "phrase" => match self.add_phrase(code, &text) {
                    Ok(_) => report.phrases += 1,
                    Err(_) => report.skipped += 1,
                },
                _ => report.skipped += 1,
            }
        }
        if content_rows == 0 {
            return Err("TSV 为空（没有可导入的内容）".to_string());
        }
        Ok(report)
    }
}

fn remove_text(map: &mut HashMap<Vec<u16>, Vec<String>>, key: &[u16], text: &str) {
    if let Some(list) = map.get_mut(key) {
        list.retain(|t| t != text);
        if list.is_empty() {
            map.remove(key);
        }
    }
}

/// TSV 字段转义：`\` → `\\`，Tab → `\t`，LF → `\n`，CR → `\r`（其余字符原样）。
pub fn tsv_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

/// `tsv_escape` 的逆操作；未知转义（如 `\x`）原样保留。
pub fn tsv_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(ch) = it.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match it.next() {
            Some('\\') => out.push('\\'),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// 解析 TSV / 夹具里的音节码串（空格或 `'` 分隔的规范音节）；任一音节未知返回 `None`。
pub fn parse_code_syllables(code: &str) -> Option<Vec<u16>> {
    let mut ids = Vec::new();
    for tok in code.split(|c: char| c == ' ' || c == '\t' || c == '\'') {
        if tok.is_empty() {
            continue;
        }
        let id = crate::pinyin::syllable_id(tok)?;
        ids.push(id);
    }
    if ids.is_empty() || ids.len() > 64 {
        return None;
    }
    Some(ids)
}

/// 规范化短语代码：去空白转小写，仅 ASCII 字母/数字，长度 1..=32 字节。
pub fn normalize_phrase_code(code: &str) -> Option<String> {
    let c = code.trim().to_ascii_lowercase();
    if c.is_empty()
        || c.len() > PHRASE_CODE_MAX
        || !c.chars().all(|ch| ch.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(c)
}

/// 校验并规范化短语正文：去首尾空白、`\r\n`/`\r`/字面 `\n` 统一为换行、非空、
/// ≤1000 字符、不含制表符与 NUL。
pub fn normalize_phrase_text(text: &str) -> Option<String> {
    let t = text
        .trim()
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("\\n", "\n");
    if t.is_empty() || crate::rank::text_char_len(&t) > PHRASE_TEXT_MAX || t.contains('\t') || t.contains('\0') {
        return None;
    }
    Some(t)
}

/// 候选窗标题：正文首行（去首尾空白），超过 24 字符截断并加 `…`。
/// 按 `char_indices` 定位截断字节位置直接切片，不收集 `Vec<char>`。
pub fn phrase_title(body: &str) -> String {
    let first = body.split('\n').next().unwrap_or("").trim();
    match first.char_indices().nth(PHRASE_TITLE_MAX) {
        Some((cut, _)) => {
            let mut t = String::with_capacity(cut + '…'.len_utf8());
            t.push_str(&first[..cut]);
            t.push('…');
            t
        }
        None => first.to_string(),
    }
}

/// 展开短语变量：`{date}` → `YYYY-MM-DD`、`{time}` → `HH:MM`、`{datetime}` → `YYYY-MM-DD HH:MM`。
/// 时间只来自宿主注入的 `now`；未注入时占位符原样保留（确定性）。
pub fn expand_phrase(body: &str, now: Option<&CivilTime>) -> String {
    if !body.contains('{') {
        return body.to_string();
    }
    let Some(t) = now else {
        return body.to_string();
    };
    let date = format!("{:04}-{:02}-{:02}", t.year, t.month, t.day);
    let time = format!("{:02}:{:02}", t.hour, t.minute);
    let datetime = format!("{date} {time}");
    body.replace("{datetime}", &datetime)
        .replace("{date}", &date)
        .replace("{time}", &time)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pinyin::syllable_id;

    #[test]
    fn record_and_lookup() {
        let u = UserOverlay::new();
        assert!(u.is_empty());
        assert_eq!(u.record(&[1, 2], "你好", 1), 1);
        assert_eq!(u.record(&[1, 2], "你好", 1), 2);
        let v = u.lookup(&[1, 2]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].text, "你好");
        assert_eq!(v[0].count, 2);
        assert_eq!(u.count_of_text("你好"), 2);
    }

    #[test]
    fn bonus_monotonic_capped() {
        let mut last = -1;
        for c in [0u32, 1, 2, 5, 20, 100, 100_000] {
            let b = user_bonus(c);
            assert!(b >= last);
            last = b;
        }
        assert_eq!(user_bonus(0), 0);
        assert!(user_bonus(1) > 0);
        assert!(user_bonus(1_000_000) <= 6 * Score::SCALE);
    }

    #[test]
    fn pin_unpin_and_is_empty() {
        let u = UserOverlay::new();
        assert!(u.is_empty());
        assert!(u.pin(&[1, 2], "拟好"));
        assert!(!u.pin(&[1, 2], "拟好"), "重复置顶返回 false");
        assert!(!u.is_empty(), "只有置顶时覆盖层不算空");
        assert!(u.is_pinned(&[1, 2], "拟好"));
        assert_eq!(u.pins_for(&[1, 2]), vec!["拟好".to_string()]);
        assert_eq!(u.pin_count(), 1);
        assert!(u.unpin(&[1, 2], "拟好"));
        assert!(!u.unpin(&[1, 2], "拟好"));
        assert!(u.is_empty());
    }

    #[test]
    fn erase_tombstone_and_restore() {
        let u = UserOverlay::new();
        u.record(&[1, 2], "拟好", 3);
        u.pin(&[1, 2], "拟好");
        assert!(u.erase(&[1, 2], "拟好"));
        assert!(!u.erase(&[1, 2], "拟好"), "已删过再删无变化");
        assert!(u.is_erased(&[1, 2], "拟好"));
        assert!(u.lookup(&[1, 2]).is_empty());
        assert!(!u.is_pinned(&[1, 2], "拟好"));
        assert!(!u.is_empty(), "只有墓碑时覆盖层不算空");
        // 重新学习恢复
        assert_eq!(u.record(&[1, 2], "拟好", 1), 1);
        assert!(!u.is_erased(&[1, 2], "拟好"));
        assert_eq!(u.lookup(&[1, 2]).len(), 1);
        // 不同码互不影响
        u.erase(&[1, 2], "拟好");
        assert!(!u.is_erased(&[3], "拟好"));
    }

    #[test]
    fn merge_is_idempotent_max() {
        let u = UserOverlay::new();
        u.record(&[1], "你", 2);
        assert_eq!(u.merge_record(&[1], "你", 5), 5);
        assert_eq!(u.merge_record(&[1], "你", 3), 5);
        assert_eq!(u.count_of_text("你"), 5);
        u.erase(&[1], "你");
        assert_eq!(u.merge_record(&[1], "你", 1), 1);
        assert!(!u.is_erased(&[1], "你"));
    }

    #[test]
    fn phrase_normalize_and_add() {
        assert_eq!(normalize_phrase_code(" DZ "), Some("dz".to_string()));
        assert_eq!(normalize_phrase_code("dz1"), Some("dz1".to_string()));
        assert_eq!(normalize_phrase_code("d-z"), None);
        assert_eq!(normalize_phrase_code(""), None);
        assert_eq!(normalize_phrase_code(&"a".repeat(33)), None);
        assert_eq!(
            normalize_phrase_text(" 第一行\\n第二行 "),
            Some("第一行\n第二行".to_string())
        );
        assert_eq!(normalize_phrase_text("  a\r\nb\r c "), Some("a\nb\n c".to_string()));
        assert_eq!(normalize_phrase_text("   "), None);
        assert_eq!(normalize_phrase_text("a\tb"), None);
        assert_eq!(normalize_phrase_text(&"x".repeat(1001)), None);
        assert_eq!(normalize_phrase_text(&"x".repeat(1000)).unwrap().len(), 1000);

        let u = UserOverlay::new();
        assert_eq!(u.add_phrase("DZ", "地址一"), Ok(true));
        assert_eq!(u.add_phrase("dz", "地址一"), Ok(false), "重复返回 false");
        assert_eq!(u.add_phrase("dz", "地址二"), Ok(true));
        assert_eq!(u.add_phrase("bad-code", "x"), Err(PhraseError::InvalidCode));
        assert_eq!(u.add_phrase("dz", "   "), Err(PhraseError::InvalidText));
        assert_eq!(u.phrases_for("dz"), vec!["地址一".to_string(), "地址二".to_string()]);
        assert_eq!(u.phrases_for("DZ"), Vec::<String>::new(), "按小写输入精确匹配");
        // 零克隆回调版与 `phrases_for` 同序同内容；无命中不回调
        let mut seen: Vec<String> = Vec::new();
        u.for_each_phrase("dz", |b| seen.push(b.to_string()));
        assert_eq!(seen, vec!["地址一".to_string(), "地址二".to_string()]);
        let mut n = 0usize;
        u.for_each_phrase("nomatch", |_| n += 1);
        u.for_each_phrase("DZ", |_| n += 1);
        assert_eq!(n, 0);
        assert_eq!(u.remove_phrase("dz"), 2);
        assert_eq!(u.remove_phrase("dz"), 0);
        assert!(u.phrases_for("dz").is_empty());
    }

    #[test]
    fn phrase_cap_drops_oldest() {
        let u = UserOverlay::new();
        for i in 0..(PHRASE_MAX + 3) {
            assert_eq!(u.add_phrase("c", &format!("p{i}")), Ok(true));
        }
        assert_eq!(u.phrase_count(), PHRASE_MAX);
        let list = u.phrases_for("c");
        assert_eq!(list.len(), PHRASE_MAX);
        assert_eq!(list[0], "p3");
        assert_eq!(list[PHRASE_MAX - 1], format!("p{}", PHRASE_MAX + 2));
    }

    #[test]
    fn title_and_expand() {
        assert_eq!(phrase_title("第一行\n第二行"), "第一行");
        let long = "一二三四五六七八九十".repeat(3); // 30 字
        let t = phrase_title(&long);
        assert_eq!(t.chars().count(), 25);
        assert!(t.ends_with('…'));
        let ct = CivilTime {
            year: 2026,
            month: 12,
            day: 28,
            hour: 9,
            minute: 5,
            second: 7,
            weekday: 1,
        };
        assert_eq!(
            expand_phrase("日期 {date} 时间 {time} 完整 {datetime}", Some(&ct)),
            "日期 2026-12-28 时间 09:05 完整 2026-12-28 09:05"
        );
        assert_eq!(expand_phrase("原样 {date}", None), "原样 {date}");
        assert_eq!(expand_phrase("无变量", Some(&ct)), "无变量");
    }

    #[test]
    fn tsv_escape_roundtrip() {
        for s in ["abc", "a\tb", "第一行\n第二行", "x\\y", "p\\n q", "a\rb"] {
            assert_eq!(tsv_unescape(&tsv_escape(s)), s);
        }
        assert_eq!(tsv_unescape("a\\xb"), "a\\xb");
        assert_eq!(tsv_escape("a\\b\tc\nd"), "a\\\\b\\tc\\nd");
    }

    #[test]
    fn tsv_export_import_roundtrip() {
        let ni = syllable_id("ni").unwrap();
        let hao = syllable_id("hao").unwrap();
        let u = UserOverlay::new();
        u.record(&[ni], "你", 2);
        u.record(&[ni], "拟", 1);
        u.pin(&[ni], "您");
        u.erase(&[hao], "好");
        u.add_phrase("dz", "第一行\\n第二行").unwrap();
        let exported = u.export_tsv();
        assert!(exported.starts_with("# Zime 引擎用户层 TSV v1"));
        assert!(exported.contains("kind\ttext\tcode\tcount\n"));
        assert!(exported.contains("word\t你\tni\t2\n"));
        assert!(exported.contains("pin\t您\tni\t0\n"));
        assert!(exported.contains("erase\t好\thao\t0\n"));
        assert!(exported.contains("phrase\t第一行\\n第二行\tdz\t0\n"));

        let v = UserOverlay::new();
        let r = v.import_tsv(&exported).unwrap();
        assert_eq!(r.words, 2);
        assert_eq!(r.pins, 1);
        assert_eq!(r.erased, 1);
        assert_eq!(r.phrases, 1);
        assert_eq!(r.skipped, 0);
        assert_eq!(v.count_of_text("你"), 2);
        assert!(v.is_pinned(&[ni], "您"));
        assert!(v.is_erased(&[hao], "好"));
        assert_eq!(v.phrases_for("dz"), vec!["第一行\n第二行".to_string()]);
        assert_eq!(v.export_tsv(), exported, "导出-导入-导出 逐字节一致");
    }

    #[test]
    fn tsv_import_skips_bad_and_merges() {
        let ni = syllable_id("ni").unwrap();
        let u = UserOverlay::new();
        u.record(&[ni], "你", 5);
        let tsv = "\u{feff}# 注释\nkind\ttext\tcode\tcount\n\
                   word\t你\tni\t3\n\
                   word\t好\thao\n\
                   pin\t您\tni\t0\n\
                   erase\t坏\tbadsyll\n\
                   bad\tX\tni\t0\n\
                   onlyone\n\
                   phrase\t地址\tdz\t0\n\
                   phrase\t坏\td-z\t0\n";
        let r = u.import_tsv(tsv).unwrap();
        assert_eq!(r.words, 2, "短行缺 count 仍导入");
        assert_eq!(r.pins, 1);
        assert_eq!(r.erased, 0, "非法音节跳过");
        assert_eq!(r.phrases, 1);
        assert_eq!(r.skipped, 4);
        assert_eq!(u.count_of_text("你"), 5, "同词取较大次数");
        assert_eq!(u.count_of_text("好"), 1, "缺省次数 1");
        assert!(u.import_tsv("# 只有注释\n\n").is_err());
    }
}
