//! 会话状态机（api-v0 §2、§4）：组字、选择、部分提交、翻页、光标、选项热更新。

use std::sync::Arc;

use crate::data::{Schema, Workspace};
use crate::pipeline::{self, ScoredCandidate};
use crate::pinyin;
use crate::pinyin::fuzzy::FuzzyTable;
use crate::types::{
    Candidate, CandidateSource, CodecKind, CommitOrigin, Effect, EngineError, Event, Explanation,
    ExternalContext, LearnBatch, LearnEntry, MoveUnit, OptionChange, PageInfo, Preedit,
    PreeditSegment, SchemaId, SessionError, SessionOptions, Span, StepOutput,
};
use crate::user::{ImportReport, PhraseError, UserClear, UserOverlay};

const MAX_RAW_CHARS: usize = 128;

pub struct Session {
    ws: Workspace,
    schema: Arc<Schema>,
    schema_id: SchemaId,
    opts: SessionOptions,
    /// 当前模糊选项对应的音节等价类表（建会话/改模糊选项时重建）。
    fuzzy: FuzzyTable,
    user: UserOverlay,
    raw: String,
    /// 光标：raw 的字符下标（raw 恒为 ASCII，字符下标 == 字节偏移）。
    cursor: u16,
    page_index: u32,
    selected: u16,
    candidates: Vec<ScoredCandidate>,
    /// 当前输入规范切分的首条路径（refresh 时随候选流一起计算，供预编辑展示复用）。
    preedit_path: Option<pinyin::SyllablePath>,
    dirty: bool,
    context: ExternalContext,
    /// 跨刷新复用的候选生成工作区（候选表/束表/arena/跨度缓存的容量保留）。
    scratch: pipeline::Scratch,
    /// 光标前文（仅上下文感知重排使用；空串表示关闭，不读不传由宿主决定）。
    ctx_text: String,
}

impl Session {
    pub fn new(
        ws: &Workspace,
        schema: SchemaId,
        opts: SessionOptions,
        user: Option<UserOverlay>,
    ) -> Result<Session, SessionError> {
        if !opts.is_valid() {
            return Err(SessionError::InvalidOption(format!(
                "page_size={} 超出 1..=10",
                opts.page_size
            )));
        }
        let schema_arc = ws
            .schema_arc(schema.as_str())
            .map_err(|e| match e {
                crate::types::SchemaError::UnknownSchema(id) => SessionError::UnknownSchema(id),
                crate::types::SchemaError::SchemaNotLoaded(id) => {
                    SessionError::SchemaNotLoaded(id)
                }
            })?;
        Ok(Session {
            ws: ws.clone(),
            schema: schema_arc,
            schema_id: schema,
            fuzzy: FuzzyTable::new(opts.fuzzy),
            opts,
            user: user.unwrap_or_default(),
            raw: String::new(),
            cursor: 0,
            page_index: 0,
            selected: 0,
            candidates: Vec::new(),
            preedit_path: None,
            dirty: true,
            context: ExternalContext::default(),
            scratch: pipeline::Scratch::default(),
            ctx_text: String::new(),
        })
    }

    pub fn step(&mut self, ev: Event) -> StepOutput {
        match ev {
            Event::Text(text) => self.on_text(&text),
            Event::Backspace => self.on_backspace(),
            Event::DeleteForward => self.on_delete_forward(),
            Event::Select { index } => self.select(index),
            Event::Page { delta } => self.on_page(delta),
            Event::MoveCursor { delta, unit } => self.on_move_cursor(delta, unit),
            Event::Commit => {
                if self.raw.is_empty() {
                    self.output(Vec::new())
                } else {
                    let idx = self.selected;
                    self.select(idx)
                }
            }
            Event::Cancel => {
                if self.raw.is_empty() {
                    return self.output(Vec::new());
                }
                self.clear_composition();
                self.output(Vec::new())
            }
            Event::CommitRaw => {
                if self.raw.is_empty() {
                    return self.output(Vec::new());
                }
                let text = self.raw.clone();
                self.clear_composition();
                self.output(vec![Effect::Commit {
                    text,
                    origin: CommitOrigin::Raw,
                }])
            }
        }
    }

    pub fn set_option(&mut self, change: OptionChange) -> StepOutput {
        match change {
            OptionChange::PageSize(ps) => {
                if !(SessionOptions::MIN_PAGE_SIZE..=SessionOptions::MAX_PAGE_SIZE).contains(&ps) {
                    let mut out = self.output(Vec::new());
                    out.error = Some(EngineError::Invariant(format!(
                        "page_size={ps} 超出 1..=10"
                    )));
                    return out;
                }
                self.opts.page_size = ps;
                self.page_index = 0;
                self.selected = 0;
            }
            OptionChange::Fuzzy(m) => {
                self.opts.fuzzy = m;
                self.fuzzy = FuzzyTable::new(m);
                self.dirty = true;
            }
            OptionChange::Learn(v) => self.opts.learn = v,
            OptionChange::Abbrev(v) => {
                self.opts.abbrev = v;
                self.dirty = true;
            }
            OptionChange::Correction(v) => {
                self.opts.correction = v;
                self.dirty = true;
            }
            OptionChange::Traditional(v) => {
                self.opts.traditional = v;
                self.dirty = true;
            }
            OptionChange::Emoji(v) => {
                self.opts.emoji = v;
                self.dirty = true;
            }
            OptionChange::ShowRaw(v) => self.opts.show_raw = v,
            OptionChange::NbestFull(n) => {
                if !(SessionOptions::MIN_NBEST_FULL..=SessionOptions::MAX_NBEST_FULL).contains(&n) {
                    let mut out = self.output(Vec::new());
                    out.error = Some(EngineError::Invariant(format!(
                        "nbest_full={n} 超出 1..=32"
                    )));
                    return out;
                }
                self.opts.nbest_full = n;
                self.dirty = true;
            }
            OptionChange::BeamWidth(w) => {
                if !(SessionOptions::MIN_BEAM_WIDTH..=SessionOptions::MAX_BEAM_WIDTH).contains(&w) {
                    let mut out = self.output(Vec::new());
                    out.error = Some(EngineError::Invariant(format!(
                        "beam_width={w} 超出 2..=64"
                    )));
                    return out;
                }
                self.opts.beam_width = w;
                self.dirty = true;
            }
        }
        self.output(Vec::new())
    }

    /// 当前方案的编码类型（全拼/三套双拼之一）。
    #[inline]
    fn codec(&self) -> CodecKind {
        self.schema.info.codec
    }

    pub fn reset(&mut self) {
        self.clear_composition();
    }

    pub fn options(&self) -> &SessionOptions {
        &self.opts
    }

    pub fn schema_id(&self) -> &SchemaId {
        &self.schema_id
    }

    pub fn is_composing(&self) -> bool {
        !self.raw.is_empty()
    }

    /// 注入日期等外部上下文；组字中改动会在下次输出时重算候选流。
    pub fn set_context(&mut self, ctx: ExternalContext) {
        if self.context != ctx {
            self.context = ctx;
            if !self.raw.is_empty() {
                self.dirty = true;
            }
        }
    }

    pub fn context(&self) -> &ExternalContext {
        &self.context
    }

    /// 只读访问用户覆盖层（已学词/置顶/删除墓碑/自定义短语）。
    pub fn user(&self) -> &UserOverlay {
        &self.user
    }

    /// 在通过 `user()`（或 `user_mut()`）直接修改覆盖层之后调用：重算候选流并返回当前输出。
    /// 组字中会回到第 1 页、选中 0；置顶/删除/短语变化即时生效。
    pub fn user_changed(&mut self) -> StepOutput {
        self.reload_user();
        self.output(Vec::new())
    }

    /// 可变的用户覆盖层视图（需要直接调用 `UserOverlay` 批量接口时使用，改完须 `user_changed()`）。
    pub fn user_mut(&mut self) -> &mut UserOverlay {
        &mut self.user
    }

    fn reload_user(&mut self) {
        self.dirty = true;
        self.page_index = 0;
        self.selected = 0;
    }

    /// 当前页第 `index` 项的 (规范音节键, 学习/置顶用原词)；无效下标或用不上键（如短语）返回 None。
    fn page_item_key(&mut self, index: u16) -> Option<(Vec<u16>, String)> {
        if self.raw.is_empty() {
            return None;
        }
        let (begin, end, _total) = self.page_range();
        let page_len = end.saturating_sub(begin);
        if page_len == 0 || index as usize >= page_len {
            return None;
        }
        let item = self.candidates[begin + index as usize].clone();
        // 自定义短语按代码管理，不走音节键的置顶/墓碑。
        if item.cand.source == CandidateSource::UserPhrase {
            return None;
        }
        let mut raw_end = (item.raw_end as usize).min(self.raw.len());
        if self.raw[raw_end..].bytes().all(|b| b == b'\'') {
            raw_end = self.raw.len();
        }
        let ids = match &item.canonical {
            Some(c) => c.clone(),
            None => pipeline::canonical_ids_for(
                &self.raw[..raw_end],
                item.cand.span.end as usize,
                self.codec(),
            ),
        };
        if ids.is_empty() {
            return None;
        }
        let text = item
            .learn_text
            .unwrap_or_else(|| item.cand.text.clone());
        Some((ids, text))
    }

    /// 置顶/取消置顶当前页第 `index` 项（切换语义）；越界或短语候选为 Noop。
    pub fn pin_candidate(&mut self, index: u16) -> StepOutput {
        if let Some((ids, text)) = self.page_item_key(index) {
            if self.user.is_pinned(&ids, &text) {
                self.user.unpin(&ids, &text);
            } else {
                self.user.pin(&ids, &text);
            }
            self.reload_user();
        }
        self.output(Vec::new())
    }

    /// 删除当前页第 `index` 项对应的用户词（写墓碑：词典同键同词不再出现，重新学习可恢复）。
    pub fn erase_candidate(&mut self, index: u16) -> StepOutput {
        if let Some((ids, text)) = self.page_item_key(index) {
            self.user.erase(&ids, &text);
            self.reload_user();
        }
        self.output(Vec::new())
    }

    /// 添加自定义短语（`code` 为 ASCII 字母数字，1..=32；`text` 正文 ≤1000 字符）。
    /// 返回是否新增（重复短语为 `Ok(false)`）；失败不变更覆盖层。
    pub fn add_phrase(&mut self, code: &str, text: &str) -> Result<bool, PhraseError> {
        let added = self.user.add_phrase(code, text)?;
        if added {
            self.reload_user();
        }
        Ok(added)
    }

    /// 清空指定类别的用户层数据（已学/置顶/删除墓碑/短语/全部）。
    pub fn clear_user(&mut self, target: UserClear) -> StepOutput {
        self.user.clear(target);
        self.reload_user();
        self.output(Vec::new())
    }

    /// 导入用户层 TSV（v1，与 `export_user_tsv` 互逆）；成功合并进当前覆盖层。
    pub fn import_user_tsv(&mut self, tsv: &str) -> Result<ImportReport, String> {
        let report = self.user.import_tsv(tsv)?;
        self.reload_user();
        Ok(report)
    }

    /// 导出当前用户层为 TSV（v1）。
    pub fn export_user_tsv(&self) -> String {
        self.user.export_tsv()
    }

    /// 调试/对拍：返回当前候选流前若干项（不触发重算；无缓存流时返回 None）。
    pub fn explain(&self) -> Option<Vec<Explanation>> {
        if self.dirty || self.candidates.is_empty() {
            return None;
        }
        Some(
            self.candidates
                .iter()
                .take(16)
                .map(|sc| Explanation {
                    text: sc.cand.text.clone(),
                    score: sc.cand.score.0,
                    source: sc.cand.source,
                    span: sc.cand.span,
                })
                .collect(),
        )
    }

    // -- 内部 -------------------------------------------------------------

    fn clear_composition(&mut self) {
        self.raw.clear();
        self.cursor = 0;
        self.page_index = 0;
        self.selected = 0;
        self.candidates.clear();
        self.preedit_path = None;
        self.dirty = true;
    }

    /// 设置光标前文（用于上下文感知重排与短期文档缓存；只保留末尾 160 个字符，空串关闭）。
    pub fn set_context_text(&mut self, text: &str) {
        let n = text.chars().count();
        let tail: String = if n > 160 { text.chars().skip(n - 160).collect() } else { text.to_string() };
        if tail != self.ctx_text {
            self.ctx_text = tail;
            self.dirty = true;
        }
    }

    fn refresh(&mut self) {
        if !self.dirty {
            return;
        }
        // 把注入的当前时间同步给用户层（时间衰减）：无 now 时为 0（不衰减）。
        let now_days = self
            .context
            .now
            .as_ref()
            .map(crate::user::civil_day)
            .unwrap_or(0);
        self.user.set_now_days(now_days);
        // 候选流写回原 `self.candidates` 缓冲（先移出避免与其它字段借用冲突），复用其容量。
        let mut out = std::mem::take(&mut self.candidates);
        let preedit_path = pipeline::generate(
            &self.ws,
            &self.schema,
            &self.raw,
            &self.opts,
            Some(&self.user),
            &self.fuzzy,
            &self.context,
            &self.ctx_text,
            &mut self.scratch,
            &mut out,
        );
        self.candidates = out;
        self.preedit_path = preedit_path;
        self.dirty = false;
    }

    fn total_pages(&self) -> usize {
        let ps = self.opts.page_size as usize;
        let total = self.candidates.len();
        if total == 0 {
            1
        } else {
            (total + ps - 1) / ps
        }
    }

    /// 返回 (begin, end, total)。
    fn page_range(&mut self) -> (usize, usize, usize) {
        self.refresh();
        let ps = self.opts.page_size as usize;
        let total = self.candidates.len();
        let pages = if total == 0 {
            1
        } else {
            (total + ps - 1) / ps
        };
        if self.page_index as usize >= pages {
            self.page_index = (pages - 1) as u32;
        }
        let begin = self.page_index as usize * ps;
        let end = (begin + ps).min(total);
        (begin, end, total)
    }

    fn output(&mut self, effects: Vec<Effect>) -> StepOutput {
        self.refresh();
        if self.raw.is_empty() {
            return StepOutput {
                preedit: None,
                page: Vec::new(),
                page_info: PageInfo {
                    index: 0,
                    size: self.opts.page_size,
                    has_prev: false,
                    has_next: false,
                },
                selected: 0,
                effects,
                error: None,
            };
        }
        let (begin, end, _total) = self.page_range();
        let page: Vec<Candidate> = crate::prof::timed(crate::prof::STAGE_PAGE, || {
            self.candidates[begin..end]
                .iter()
                .map(|sc| sc.cand.clone())
                .collect()
        });
        if page.is_empty() {
            self.selected = 0;
        } else if self.selected as usize >= page.len() {
            self.selected = (page.len() - 1) as u16;
        }
        let total_pages = self.total_pages();
        let page_index = self.page_index;
        let preedit = crate::prof::timed(crate::prof::STAGE_PREEDIT, || self.build_preedit());
        StepOutput {
            preedit: Some(preedit),
            page,
            page_info: PageInfo {
                index: page_index,
                size: self.opts.page_size,
                has_prev: page_index > 0,
                has_next: (page_index as usize + 1) < total_pages,
            },
            selected: self.selected,
            effects,
            error: None,
        }
    }

    fn build_preedit(&self) -> Preedit {
        let mut segments = Vec::new();
        if let Some(path) = self.preedit_path.as_ref() {
            let mut prev = 0usize;
            // api-v0 §11：display 默认回显规范拼音；`show_raw` 打开（或全拼）时回显原始键串片段。
            let echo_raw = self.opts.show_raw || self.codec() == CodecKind::Full;
            for (i, &id) in path.ids.iter().enumerate() {
                let end = path.byte_ends[i] as usize;
                let display = if echo_raw {
                    self.raw
                        .get(prev..end)
                        .unwrap_or("")
                        .trim_start_matches('\'')
                        .to_string()
                } else {
                    pinyin::syllable_str(id).unwrap_or("").to_string()
                };
                segments.push(PreeditSegment {
                    span: Span::new(i as u32, i as u32 + 1),
                    display,
                    fixed: false,
                });
                prev = end;
            }
            if prev < self.raw.len() {
                // 尾部未切分的残余（如不完整音节或尾部单引号）合并进最后一个片段展示
                let tail = self.raw[prev..].to_string();
                if let Some(last) = segments.last_mut() {
                    last.display.push_str(&tail);
                } else {
                    segments.push(PreeditSegment {
                        span: Span::new(0, 0),
                        display: self.raw.clone(),
                        fixed: false,
                    });
                }
            }
        } else {
            segments.push(PreeditSegment {
                span: Span::new(0, 0),
                display: self.raw.clone(),
                fixed: false,
            });
        }
        Preedit {
            raw: self.raw.clone(),
            cursor: self.cursor,
            segments,
            hint: None,
        }
    }

    fn on_text(&mut self, text: &str) -> StepOutput {
        if text.is_empty() {
            return self.output(Vec::new());
        }
        // `;` 只属于微软双拼（ing 键）
        let allow_semi = self.codec() == CodecKind::DoublePinyinMs;
        // 工具触发输入态（`rmb1234` / `cc1+2` / `u4f60` / `nl20261230` 等）下，
        // 数字与表达式符号可进入组串；其它情况下仍只收字母与分隔符，其余 Beep（契约不变）。
        let pos = (self.cursor as usize).min(self.raw.len());
        let mut buf = String::with_capacity(self.raw.len() + text.len());
        buf.push_str(&self.raw[..pos]);
        for b in text.bytes() {
            let low = b.to_ascii_lowercase();
            if low.is_ascii_alphabetic() || low == b'\'' || (allow_semi && low == b';') {
                buf.push(low as char);
            } else if crate::tools::is_tool_input_byte(low) && crate::tools::tool_input_active(&buf) {
                buf.push(low as char);
            } else {
                return self.output(vec![Effect::Beep]);
            }
        }
        buf.push_str(&self.raw[pos..]);
        // 工具组串（数字/表达式符号）必须整串仍处于工具输入态：若后续字母把
        // 工具触发结构打断（如 `r3` 后再接字母），不得留下带数字的非法 raw。
        if buf.bytes().any(crate::tools::is_tool_input_byte)
            && !crate::tools::tool_input_active(&buf)
        {
            return self.output(vec![Effect::Beep]);
        }
        if buf.len() > MAX_RAW_CHARS {
            return self.output(vec![Effect::Beep]);
        }
        self.raw = buf;
        self.cursor = (pos + text.len()) as u16;
        self.page_index = 0;
        self.selected = 0;
        self.dirty = true;
        self.output(Vec::new())
    }

    fn on_backspace(&mut self) -> StepOutput {
        if self.raw.is_empty() {
            return self.output(Vec::new());
        }
        let cur = self.cursor as usize;
        if cur == 0 {
            return self.output(Vec::new());
        }
        self.raw.remove(cur - 1);
        self.cursor -= 1;
        self.page_index = 0;
        self.selected = 0;
        self.dirty = true;
        self.output(Vec::new())
    }

    fn on_delete_forward(&mut self) -> StepOutput {
        if self.raw.is_empty() {
            return self.output(Vec::new());
        }
        let cur = self.cursor as usize;
        if cur >= self.raw.len() {
            return self.output(Vec::new());
        }
        self.raw.remove(cur);
        self.page_index = 0;
        self.selected = 0;
        self.dirty = true;
        self.output(Vec::new())
    }

    fn on_page(&mut self, delta: i32) -> StepOutput {
        if self.raw.is_empty() {
            return self.output(Vec::new());
        }
        self.refresh();
        let pages = self.total_pages() as i64;
        let cur = self.page_index as i64;
        let next = (cur + delta as i64).clamp(0, pages - 1) as u32;
        if next != self.page_index {
            self.page_index = next;
            self.selected = 0;
        }
        self.output(Vec::new())
    }

    fn on_move_cursor(&mut self, delta: i32, unit: MoveUnit) -> StepOutput {
        if self.raw.is_empty() {
            return self.output(Vec::new());
        }
        let len = self.raw.len() as i32;
        match unit {
            MoveUnit::ByChar => {
                self.cursor = (self.cursor as i32 + delta).clamp(0, len) as u16;
            }
            MoveUnit::BySyllable => {
                let mut bounds: Vec<i32> = vec![0];
                if let Some(p) = pinyin::codec::segment_for(self.codec(), &self.raw, 1).first() {
                    for &e in &p.byte_ends {
                        bounds.push(e as i32);
                    }
                }
                if bounds.last().copied() != Some(len) {
                    bounds.push(len);
                }
                bounds.sort_unstable();
                bounds.dedup();
                let mut cur = self.cursor as i32;
                if delta > 0 {
                    for _ in 0..delta {
                        cur = bounds
                            .iter()
                            .copied()
                            .find(|&b| b > cur)
                            .unwrap_or(len);
                    }
                } else if delta < 0 {
                    for _ in 0..(-delta) {
                        cur = bounds
                            .iter()
                            .rev()
                            .copied()
                            .find(|&b| b < cur)
                            .unwrap_or(0);
                    }
                }
                self.cursor = cur.clamp(0, len) as u16;
            }
        }
        self.output(Vec::new())
    }

    fn select(&mut self, index: u16) -> StepOutput {
        if self.raw.is_empty() {
            return self.output(Vec::new());
        }
        let (begin, end, _total) = self.page_range();
        let page_len = end.saturating_sub(begin);
        if page_len == 0 || index as usize >= page_len {
            // Select 越界：Noop（P0 默认口径，见 api-v0 §11）
            return self.output(Vec::new());
        }
        let item = self.candidates[begin + index as usize].clone();
        let mut raw_end = (item.raw_end as usize).min(self.raw.len());
        // 剩余若是纯分隔符（尾随单引号），一并算作已消耗
        if self.raw[raw_end..].bytes().all(|b| b == b'\'') {
            raw_end = self.raw.len();
        }
        let text = item.cand.text.clone();
        // 自定义短语展示标题、上屏展开后的正文（`commit_text`）。
        let commit_text = item.commit_text.clone().unwrap_or_else(|| text.clone());
        let mut effects = vec![Effect::Commit {
            text: commit_text,
            origin: CommitOrigin::Candidate,
        }];
        let day = self
            .context
            .now
            .as_ref()
            .map(crate::user::civil_day)
            .unwrap_or(0);
        // 负反馈：选非首位时，对页内排在前面且可学习的候选各记一次“跳过”
        // （仅对用户层已有记录的词生效；所选词本次正常学习，重新选中即清零其负反馈）。
        if self.opts.learn && index > 0 {
            for i in 0..index as usize {
                let prev = self.candidates[begin + i].clone();
                if !matches!(
                    prev.cand.source,
                    CandidateSource::Dictionary
                        | CandidateSource::UserLearned
                        | CandidateSource::BuiltinPhrase
                ) {
                    continue;
                }
                let mut prev_end = (prev.raw_end as usize).min(self.raw.len());
                if self.raw[prev_end..].bytes().all(|b| b == b'\'') {
                    prev_end = self.raw.len();
                }
                let prev_ids = match &prev.canonical {
                    Some(c) => c.clone(),
                    None => pipeline::canonical_ids_for(
                        &self.raw[..prev_end],
                        prev.cand.span.end as usize,
                        self.codec(),
                    ),
                };
                if prev_ids.is_empty() {
                    continue;
                }
                let prev_text = prev.learn_text.unwrap_or_else(|| prev.cand.text.clone());
                self.user.demote(&prev_ids, &prev_text);
            }
        }
        // 只有词典/用户类来源参与学习；日期、符号、Emoji、英文等规则/词表候选不写入用户词。
        // 自定义短语（UserPhrase）是显式管理的固定条目，选择时不学习、不产生 Persist。
        let learnable = matches!(
            item.cand.source,
            CandidateSource::Dictionary
                | CandidateSource::UserLearned
                | CandidateSource::BuiltinPhrase
        );
        if self.opts.learn && raw_end > 0 && learnable {
            // 模糊命中的候选按词典侧规范读音记码（如输入 zong 命中“中”记 zhong）
            let ids = match &item.canonical {
                Some(c) => c.clone(),
                None => pipeline::canonical_ids_for(
                    &self.raw[..raw_end],
                    item.cand.span.end as usize,
                    self.codec(),
                ),
            };
            if !ids.is_empty() {
                // Emoji 附加上屏的候选仍按原词学习（避免关闭 Emoji 后用户层里带出表情文本）。
                let learn_text = item.learn_text.unwrap_or_else(|| text.clone());
                let count = self.user.record_at(&ids, &learn_text, 1, day);
                effects.push(Effect::Persist(LearnBatch::new(vec![LearnEntry {
                    text: learn_text,
                    syllables: ids,
                    weight: count,
                }])));
            }
        }
        self.raw.drain(..raw_end);
        self.cursor = self
            .cursor
            .saturating_sub(raw_end as u16)
            .min(self.raw.len() as u16);
        self.page_index = 0;
        self.selected = 0;
        self.dirty = true;
        self.output(effects)
    }
}
