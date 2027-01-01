//! 宿主内置引擎后端：把 `engine-core` 的会话事件流包装成与旧引擎适配层同形的接口。
//!
//! 口径（对应 api-v0 §2/§4/§6/§7）：
//! - 宿主按「整串拼写」驱动：`candidates(spelling)` 与上次拼写求公共前缀，增量发退格 + 追加，
//!   再取当前页映射成 `Candidates`；`flip` 走 `Event::Page`；
//! - `commit_ex` 发 `Event::Select`，取 `Effect::Commit` 文本与剩余预编辑；`Effect::Persist`
//!   追加写用户层学习日志（`<user_dir>/user.log`），启动时由快照 + 日志恢复，日志过长时压缩成快照；
//! - `punct` 查方案标点表，并按宿主旧口径只返回单个字符（成对补全与光标居中留给宿主 `sym_mid`）；
//! - 宿主选项 `ascii_mode/full_shape/ascii_punct` 只记在适配层（标点仍由宿主先处理），
//!   `traditionalization/emoji` 映射到引擎会话选项；引擎不读时钟，时间在每次查询前注入。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine_core::{
    punct as engine_punct, syllable_str, CandidateKind, CivilTime, Effect, Event, ExternalContext,
    FuzzyMask, LearnBatch, OptionChange, PunctContext, SchemaId, Session,
    SessionOptions, StepOutput, UserClear, UserOverlay, Workspace,
};

/// 一次查询的结果（候选 + 页码 + 预编辑文本）。字段口径与旧适配层一致，宿主其余代码无需改动。
#[derive(Clone, Debug, Default)]
pub struct Candidates {
    pub items: Vec<String>,
    pub page_no: i32,
    pub is_last_page: bool,
    pub highlighted: i32,
    pub preedit: String,
    /// 引擎当前生效的每页候选数（menu.page_size）
    pub page_size: i32,
}

/// 宿主方案 id → 引擎方案 id。
pub fn host_to_engine_schema(id: &str) -> Option<&'static str> {
    match id {
        "rime_ice" => Some("pinyin.full"),
        "double_pinyin" => Some("pinyin.double.ziran"),
        "double_pinyin_mspy" => Some("pinyin.double.ms"),
        "double_pinyin_flypy" => Some("pinyin.double.xiaohe"),
        _ => None,
    }
}

/// 单个模糊音代码 → 引擎模糊位（与宿主旧规则代码口径一致，含旧档位整组与对称细项）。
fn fuzzy_bits(code: &str) -> Option<u16> {
    Some(match code.trim() {
        "zh=z" | "zh-z" | "z-zh" => FuzzyMask::ZH_Z,
        "ch=c" | "ch-c" | "c-ch" => FuzzyMask::CH_C,
        "sh=s" | "sh-s" | "s-sh" => FuzzyMask::SH_S,
        "n=l" | "n-l" | "l-n" => FuzzyMask::N_L,
        "f=h" | "f-h" | "h-f" => FuzzyMask::F_H,
        "an=ang" | "an-ang" | "ang-an" => FuzzyMask::AN_ANG,
        "en=eng" | "en-eng" | "eng-en" => FuzzyMask::EN_ENG,
        "in=ing" | "in-ing" | "ing-in" => FuzzyMask::IN_ING,
        "zcs" => FuzzyMask::ZH_Z | FuzzyMask::CH_C | FuzzyMask::SH_S,
        "nl" => FuzzyMask::N_L,
        "fh" => FuzzyMask::F_H,
        "ng" => FuzzyMask::AN_ANG | FuzzyMask::EN_ENG | FuzzyMask::IN_ING,
        _ => return None,
    })
}

/// 该模糊音代码是否受支持（细项 / 对称档 / 旧档位整组）。
pub fn fuzzy_code_known(code: &str) -> bool {
    fuzzy_bits(code).is_some()
}

/// 把宿主模糊音代码列表解析成引擎位掩码；有未知项返回 Err（与引擎解析口径一致）。
pub fn parse_fuzzy_codes(codes: &[String]) -> Result<FuzzyMask, String> {
    let mut bits = 0u16;
    for c in codes {
        let t = c.trim();
        if t.is_empty() {
            continue;
        }
        match fuzzy_bits(t) {
            Some(b) => bits |= b,
            None => return Err(format!("未知模糊音：{t}")),
        }
    }
    Ok(FuzzyMask(bits))
}

fn filter_fuzzy_codes(codes: &[String]) -> Vec<String> {
    codes
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && fuzzy_code_known(s))
        .map(|s| s.to_string())
        .collect()
}

fn local_now() -> CivilTime {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    CivilTime {
        year: st.wYear as i32,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond as u8,
        weekday: st.wDayOfWeek as u8,
    }
}

fn local_tz_offset() -> i32 {
    unsafe {
        use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
        let mut tz = TIME_ZONE_INFORMATION::default();
        let _ = GetTimeZoneInformation(&mut tz);
        // Bias 是「UTC = 本地 + Bias」的分钟数
        -(tz.Bias as i32)
    }
}

/// 小写化：已全小写时零拷贝。
fn lower_cow(spelling: &str) -> std::borrow::Cow<'_, str> {
    if spelling.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Owned(spelling.to_ascii_lowercase())
    } else {
        std::borrow::Cow::Borrowed(spelling)
    }
}

fn tsv_escape(s: &str) -> String {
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

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    let r = fs::rename(&tmp, path);
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// emoji 附加表尾部的一项是否属于表情/符号：不含汉字与空白，且至少含一个
/// 非 ASCII 字符或货币符号 `$`（覆盖 ⌚ ® © ¥ ™ ◼ ⏰ € $ HK$ MOP$ 等文本默认表情与货币符号）；
/// 纯英文词（York、OK）不算，避免把「New York」「卡拉 OK」这类带空格词误拆；
/// 纯 ASCII 数字/标点串（`02:28`、`2026-12-30`、`1.5`）也不算，避免把「凌晨 02:28」
/// 这类日期/时间候选误拆成两项。
fn is_emoji_attachment_tail(t: &str) -> bool {
    if t.is_empty() {
        return false;
    }
    let mut symbol = false;
    for c in t.chars() {
        if c.is_whitespace() || crate::correct::is_han_char(c) {
            return false;
        }
        if c.is_ascii() {
            if c == '$' {
                symbol = true;
            } else if !c.is_ascii_alphanumeric() {
                return false;
            }
        } else {
            symbol = true;
        }
    }
    symbol
}

fn raw_of(out: Option<&StepOutput>) -> String {
    out.and_then(|o| o.preedit.as_ref())
        .map(|p| p.raw.clone())
        .unwrap_or_default()
}

const JOURNAL_COMPACT_LINES: usize = 2048;

/// 宿主显示页里的一项：对应引擎当前页候选下标与展示文本。
/// 引擎 emoji 选项会把词条变成「词 + 空格 + emoji」单个候选项；旧宿主界面把表情当独立候选项
/// 展示（且选择表情时只上屏表情），适配层在这里拆开并记住映射。
#[derive(Clone)]
struct PageItem {
    engine_index: u16,
    /// 展示/上屏需要覆盖引擎原文时才存（带表情的词条拆出的原词或表情）；
    /// 普通候选留空复用引擎 `Effect::Commit` 文本，避免每个候选多分配一份 String。
    text: Option<Box<str>>,
    is_emoji: bool,
}

pub struct Native {
    ws: Workspace,
    /// 宿主方案 id（rime_ice / double_pinyin / ...）
    schema_host: String,
    session: Session,
    /// 与 `session.user()` 共享同一覆盖层的句柄（用于导入导出 / 快照）
    user: UserOverlay,
    user_dir: PathBuf,
    /// 会话内当前原始键串（小写）
    last: String,
    /// 最近一次事件后的输出（`candidates` 在同拼写下复用，保持当前页与翻页状态）
    out: Option<StepOutput>,
    /// 当前显示页各项到引擎页候选的映射（下标与 `Candidates.items` 对齐）
    page_map: Vec<PageItem>,
    ascii_mode: bool,
    full_shape: bool,
    ascii_punct: bool,
    journal_lines: usize,
    /// 本地时区偏移（分钟）；每键查询只更新时钟，不再每键调 `GetTimeZoneInformation`。
    tz_offset: i32,
}

impl Native {
    /// 加载引擎数据（`data_dir` 下 manifest.bin 等）并建会话。
    /// `schema` 为宿主方案 id；`page` 1..=10；`fuzzy_codes` 为宿主模糊音代码列表；
    /// `user_dir` 存放用户层快照 `user.tsv` 与学习日志 `user.log`。
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        data_dir: &Path,
        user_dir: &Path,
        schema: &str,
        page: i32,
        fuzzy_codes: &[String],
        emoji: bool,
        learn: bool,
        traditional: bool,
    ) -> Result<Native, String> {
        let ws = Workspace::open(data_dir).map_err(|e| format!("打开引擎数据失败（{}）：{:?}", data_dir.display(), e))?;
        let engine_schema = host_to_engine_schema(schema)
            .ok_or_else(|| format!("未知输入方案：{schema}"))?;
        let sid = SchemaId::new(engine_schema);
        if ws.schema(&sid).is_err() {
            return Err(format!("引擎数据缺少方案：{engine_schema}"));
        }
        let fuzzy = parse_fuzzy_codes(&filter_fuzzy_codes(fuzzy_codes)).unwrap_or(FuzzyMask::NONE);
        let opts = SessionOptions {
            page_size: page.clamp(1, 10) as u16,
            fuzzy,
            learn,
            abbrev: true,
            // 与宿主旧行为一致：仅全拼方案启用自动纠错
            correction: schema == "rime_ice",
            traditional,
            emoji,
            // 符号由宿主按现有首页规则注入；引擎只出词典/用户/日期/英文等候选，
            // 避免精确符号码占满分页名额把字词挤到后续页。
            symbols: false,
            show_raw: false,
            nbest_full: 4,
            beam_width: 8,
        };

        let user = UserOverlay::new();
        let (loaded, journal_lines) = load_user_store(&user, user_dir);
        let session = Session::new(&ws, sid, opts, Some(user.clone()))
            .map_err(|e| format!("创建引擎会话失败：{:?}", e))?;

        let mut n = Native {
            ws,
            schema_host: schema.to_string(),
            session,
            user,
            user_dir: user_dir.to_path_buf(),
            last: String::new(),
            out: None,
            page_map: Vec::new(),
            ascii_mode: false,
            full_shape: false,
            ascii_punct: false,
            journal_lines,
            tz_offset: local_tz_offset(),
        };
        n.refresh_context();
        if loaded > 0 {
            crate::log(&format!(
                "native: 用户层已载入 {} 条（{}）",
                loaded,
                user_dir.display()
            ));
        }
        Ok(n)
    }

    pub fn refresh_context(&mut self) {
        let now = local_now();
        self.session.set_context(ExternalContext {
            now: Some(now),
            utc_offset_minutes: self.tz_offset,
        });
    }

    fn schema_id(&self) -> SchemaId {
        SchemaId::new(
            host_to_engine_schema(&self.schema_host).unwrap_or("pinyin.full"),
        )
    }

    fn absorb(&mut self, out: StepOutput) {
        self.last = raw_of(Some(&out));
        self.out = Some(out);
    }

    fn empty_candidates(&self) -> Candidates {
        Candidates {
            page_size: self.session.options().page_size as i32,
            ..Default::default()
        }
    }

    /// 把当前引擎输出页展开成宿主显示页，并记录「显示项 → 引擎候选」映射。
    /// 整页引擎候选全部展开（词 + 拆出的表情项可能多于每页候选数，旧版首页也允许表情额外占位）；
    /// 不能按页大小截断，否则带表情的候选会挤掉同页末尾字词（如 che 页的「砗」会永久翻不到）。
    /// 首页超出名额的项由宿主 `arrange_slots`/`page_items` 的溢出页接住；被拆出的表情项与原词共用引擎下标。
    fn render_page(&mut self) -> Candidates {
        let mut c = Candidates::default();
        let mut map: Vec<PageItem> = Vec::new();
        if let Some(out) = self.out.as_ref() {
            c.page_size = out.page_info.size.max(1) as i32;
            c.page_no = out.page_info.index as i32;
            c.is_last_page = !out.page_info.has_next;
            c.highlighted = out.selected as i32;
            if let Some(p) = &out.preedit {
                c.preedit = p
                    .segments
                    .iter()
                    .map(|s| s.display.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            for (ei, cand) in out.page.iter().enumerate() {
                // 普通候选：零拆分开销，仅分配一份展示文本；PageItem 不重复存文本。
                // 带表情词条（`词 emoji...`）才拆成独立项，并记录覆盖文本/是否表情。
                let text = cand.text.as_str();
                let mut split = false;
                if let Some((head, rest)) = text.split_once(' ') {
                    let tails: Vec<&str> = rest.split_whitespace().collect();
                    if !head.is_empty()
                        && !tails.is_empty()
                        && !head.contains(char::is_whitespace)
                        && !engine_core::is_emoji_text(head)
                        && tails.iter().all(|t| is_emoji_attachment_tail(t))
                    {
                        split = true;
                        let head_s = head.to_string();
                        c.items.push(head_s.clone());
                        map.push(PageItem {
                            engine_index: ei as u16,
                            text: Some(head_s.into_boxed_str()),
                            is_emoji: false,
                        });
                        for t in tails {
                            let ts = t.to_string();
                            c.items.push(ts.clone());
                            map.push(PageItem {
                                engine_index: ei as u16,
                                text: Some(ts.into_boxed_str()),
                                is_emoji: true,
                            });
                        }
                    }
                }
                if !split {
                    c.items.push(text.to_string());
                    map.push(PageItem {
                        engine_index: ei as u16,
                        text: None,
                        is_emoji: false,
                    });
                }
            }
        }
        self.page_map = map;
        c
    }

    /// 英文模式：旧引擎在 ascii_mode 下直接回显小写键串，不查词典/不触发学词。
    fn ascii_candidates(&mut self, spelling: &str) -> Candidates {
        let sp = spelling.to_ascii_lowercase();
        self.session.reset();
        self.last = sp.clone();
        self.out = None;
        self.page_map = vec![PageItem {
            engine_index: 0,
            text: None,
            is_emoji: false,
        }];
        Candidates {
            items: vec![sp.clone()],
            page_no: 0,
            is_last_page: true,
            highlighted: 0,
            preedit: sp,
            page_size: self.session.options().page_size as i32,
        }
    }

    /// 把引擎会话同步到给定拼写（增量：退格到公共前缀 + 追加）。失败时退回清空重输。
    fn sync_state(&mut self, sp: &str) {
        if sp == self.last {
            return;
        }
        let mut out: Option<StepOutput> = None;
        let common = self
            .last
            .bytes()
            .zip(sp.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let back = self.last.len() - common;
        for _ in 0..back {
            out = Some(self.session.step(Event::Backspace));
        }
        if common < sp.len() {
            let suffix: Arc<str> = Arc::from(&sp[common..]);
            out = Some(self.session.step(Event::Text(suffix)));
        }
        if raw_of(out.as_ref()) != sp {
            // 增量不同步（理论上只在超长/非法键/内部异常时发生）：清空重输一次
            self.session.reset();
            out = None;
            if !sp.is_empty() {
                let all: Arc<str> = Arc::from(sp);
                out = Some(self.session.step(Event::Text(all)));
            }
            let actual = raw_of(out.as_ref());
            if actual != sp {
                crate::log(&format!(
                    "native: 拼写同步不完全 want={:?} got={:?}",
                    sp, actual
                ));
            }
        }
        if let Some(o) = out {
            self.absorb(o);
        } else {
            self.last.clear();
            self.out = None;
        }
    }

    /// 设置光标前文（用于引擎上下文感知重排；空串关闭）。
    pub fn set_context_text(&mut self, text: &str) {
        self.session.set_context_text(text);
    }

    pub fn candidates(&mut self, spelling: &str) -> Candidates {
        self.refresh_context();
        if self.ascii_mode {
            return self.ascii_candidates(spelling);
        }
        let sp = lower_cow(spelling);
        self.sync_state(&sp);
        if self.out.is_some() {
            self.render_page()
        } else {
            self.page_map.clear();
            self.empty_candidates()
        }
    }

    pub fn flip(&mut self, forward: bool) -> Candidates {
        self.refresh_context();
        if self.ascii_mode {
            return self.ascii_candidates(&self.last.clone());
        }
        let delta = if forward { 1 } else { -1 };
        let out = self.session.step(Event::Page { delta });
        self.absorb(out);
        if self.out.is_some() {
            self.render_page()
        } else {
            self.empty_candidates()
        }
    }

    fn select_impl(&mut self, index: usize, allow_learn: bool) -> (Option<String>, Option<String>) {
        // 显示页下标 → 引擎页候选下标（拆出的表情项与词共用同一引擎候选）；
        // 映射缺失（例如未先取候选直接提交）时按原下标直接交给引擎。
        let item = match self.page_map.get(index) {
            Some(it) => it.clone(),
            None => PageItem {
                engine_index: index as u16,
                text: None,
                is_emoji: false,
            },
        };
        let engine_index = item.engine_index as usize;
        let effective_learn = allow_learn && !item.is_emoji;
        let was_learn = self.session.options().learn;
        if !effective_learn && was_learn {
            let _ = self.session.set_option(OptionChange::Learn(false));
        }
        let out = self.session.step(Event::Select {
            index: engine_index as u16,
        });
        if !effective_learn && was_learn {
            let _ = self.session.set_option(OptionChange::Learn(true));
        }
        let raw_commit = out.effects.iter().find_map(|e| match e {
            Effect::Commit { text, .. } => Some(text.clone()),
            _ => None,
        });
        let Some(mut text) = raw_commit else {
            // 越界/无候选：不改会话状态（与旧适配层失败返回一致）
            return (None, None);
        };
        if let Some(over) = &item.text {
            // 附带表情的词条：展示/上屏只取原词；拆出的表情只上屏表情本身。
            text = over.to_string();
        }
        if effective_learn {
            for e in &out.effects {
                if let Effect::Persist(batch) = e {
                    self.persist_batch(batch);
                }
            }
        }
        let rest = match &out.preedit {
            Some(p) if !p.raw.is_empty() => Some(p.raw.clone()),
            _ => None,
        };
        self.absorb(out);
        (Some(text), rest)
    }

    /// 选第 index 个候选并提交，返回 (上屏文本, 剩余拼写)。支持部分提交：剩余拼写留在会话里。
    pub fn commit_ex(&mut self, spelling: &str, index: usize) -> (Option<String>, Option<String>) {
        self.refresh_context();
        if self.ascii_mode {
            return self.ascii_commit(spelling, index);
        }
        let sp = lower_cow(spelling);
        self.sync_state(&sp);
        if self.out.is_none() {
            return (None, None);
        }
        self.render_page();
        self.select_impl(index, true)
    }

    /// 不学词的选词：临时关闭学习开关再选，恢复后返回同样的文本/剩余拼写。
    pub fn commit_quiet(&mut self, spelling: &str, index: usize) -> (Option<String>, Option<String>) {
        self.refresh_context();
        if self.ascii_mode {
            return self.ascii_commit(spelling, index);
        }
        let sp = lower_cow(spelling);
        self.sync_state(&sp);
        if self.out.is_none() {
            return (None, None);
        }
        self.render_page();
        self.select_impl(index, false)
    }

    fn ascii_commit(&mut self, spelling: &str, index: usize) -> (Option<String>, Option<String>) {
        if index != 0 {
            return (None, None);
        }
        let sp = spelling.to_ascii_lowercase();
        self.session.reset();
        self.last.clear();
        self.out = None;
        self.page_map.clear();
        (Some(sp), None)
    }

    /// 标点映射：查方案标点表；与旧引擎口径一致，只返回单个字符（配对/居中由宿主处理）。
    pub fn punct(&mut self, keysym: i32) -> Option<String> {
        let ch = char::from_u32(keysym as u32)?;
        let key = ch.to_string();
        let ctx = PunctContext {
            ascii_punct: self.ascii_punct,
            full_shape: self.full_shape,
        };
        let out = engine_punct(&self.ws, &self.schema_id(), &key, &ctx)?;
        if let Some(caret) = out.caret {
            let n = caret.max(1) as usize;
            let first: String = out.text.chars().take(n).collect();
            if !first.is_empty() {
                return Some(first);
            }
        }
        Some(out.text)
    }

    pub fn clear(&mut self) {
        self.session.reset();
        self.last.clear();
        self.out = None;
        self.page_map.clear();
    }

    pub fn page_size(&mut self) -> i32 {
        self.session.options().page_size as i32
    }

    pub fn set_option(&mut self, name: &str, on: bool) {
        match name {
            "emoji" => {
                let out = self.session.set_option(OptionChange::Emoji(on));
                self.absorb(out);
            }
            "traditionalization" => {
                let out = self.session.set_option(OptionChange::Traditional(on));
                self.absorb(out);
            }
            "simplification" => {}
            "ascii_mode" => {
                if self.ascii_mode != on {
                    self.ascii_mode = on;
                    self.clear();
                }
            }
            "full_shape" => self.full_shape = on,
            "ascii_punct" => self.ascii_punct = on,
            _ => {}
        }
    }

    pub fn get_option(&mut self, name: &str) -> bool {
        match name {
            "emoji" => self.session.options().emoji,
            "traditionalization" => self.session.options().traditional,
            "ascii_mode" => self.ascii_mode,
            "full_shape" => self.full_shape,
            "ascii_punct" => self.ascii_punct,
            "simplification" => false,
            _ => false,
        }
    }

    pub fn current_schema(&mut self) -> String {
        self.schema_host.clone()
    }

    pub fn select_schema(&mut self, id: &str) -> bool {
        let Some(engine_schema) = host_to_engine_schema(id) else {
            return false;
        };
        let sid = SchemaId::new(engine_schema);
        if self.ws.schema(&sid).is_err() {
            return false;
        }
        let mut opts = *self.session.options();
        opts.correction = id == "rime_ice";
        let Ok(session) = Session::new(&self.ws, sid, opts, Some(self.user.clone())) else {
            return false;
        };
        self.session = session;
        self.schema_host = id.to_string();
        self.last.clear();
        self.out = None;
        true
    }

    pub fn set_page_size(&mut self, n: i32, fuzzy: &[String]) -> Result<(), String> {
        let n = n.clamp(1, 10) as u16;
        let mask = parse_fuzzy_codes(&filter_fuzzy_codes(fuzzy))?;
        let _ = self.session.set_option(OptionChange::PageSize(n));
        let out = self.session.set_option(OptionChange::Fuzzy(mask));
        self.absorb(out);
        Ok(())
    }

    pub fn set_fuzzy(&mut self, codes: &[String], page: i32) -> Result<(), String> {
        let mask = parse_fuzzy_codes(codes)?;
        let page = page.clamp(1, 10) as u16;
        let _ = self.session.set_option(OptionChange::PageSize(page));
        let out = self.session.set_option(OptionChange::Fuzzy(mask));
        self.absorb(out);
        Ok(())
    }

    pub fn set_learn(&mut self, learn: bool, page: i32) -> Result<(), String> {
        let page = page.clamp(1, 10) as u16;
        let _ = self.session.set_option(OptionChange::PageSize(page));
        let out = self.session.set_option(OptionChange::Learn(learn));
        self.absorb(out);
        Ok(())
    }

    // -- 用户层持久化 -----------------------------------------------------

    fn persist_batch(&mut self, batch: &LearnBatch) {
        if batch.is_empty() {
            return;
        }
        let _ = fs::create_dir_all(&self.user_dir);
        let journal = self.user_dir.join("user.log");
        let mut s = String::new();
        for e in batch.entries() {
            let code: String = e
                .syllables
                .iter()
                .map(|&id| syllable_str(id).unwrap_or(""))
                .collect::<Vec<_>>()
                .join(" ");
            if code.is_empty() {
                continue;
            }
            s.push_str(&format!(
                "word\t{}\t{}\t{}\n",
                tsv_escape(&e.text),
                code,
                e.weight
            ));
            self.journal_lines += 1;
        }
        if s.is_empty() {
            return;
        }
        match fs::OpenOptions::new().create(true).append(true).open(&journal) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(s.as_bytes()) {
                    crate::log(&format!("native: 写学习日志失败 {}: {}", journal.display(), e));
                }
            }
            Err(e) => {
                crate::log(&format!("native: 打开学习日志失败 {}: {}", journal.display(), e));
            }
        }
        if self.journal_lines >= JOURNAL_COMPACT_LINES {
            self.save_snapshot();
        }
    }

    /// 把当前覆盖层导出为快照 `user.tsv` 并清空学习日志（启动/管理操作/日志超阈值时调用）。
    pub fn save_snapshot(&mut self) {
        let _ = fs::create_dir_all(&self.user_dir);
        let snap = self.user_dir.join("user.tsv");
        let tsv = self.user.export_tsv();
        if let Err(e) = atomic_write(&snap, tsv.as_bytes()) {
            crate::log(&format!("native: 写用户层快照失败 {}: {}", snap.display(), e));
            return;
        }
        let journal = self.user_dir.join("user.log");
        let _ = fs::write(&journal, b"");
        self.journal_lines = 0;
    }

    pub fn clear_user(&mut self, target: UserClear) -> StepOutput {
        let out = self.session.clear_user(target);
        self.absorb(out.clone());
        self.save_snapshot();
        out
    }

    pub fn user_count(&self) -> usize {
        self.user.len_entries()
    }

    /// 主词典条目数（当前方案编译产物里的词条统计）。
    pub fn main_dict_count(&self) -> u64 {
        self.ws
            .schema(&self.schema_id())
            .map(|s| s.stats().entries as u64)
            .unwrap_or(0)
    }

    /// 用户层词典名（引擎方案 id，例如 `pinyin.full`），同时用作同步快照文件名前缀。
    pub fn dict_name(&self) -> String {
        self.schema_id().as_str().to_string()
    }

    /// 用户层里已学词条（按次数降序、文本升序），`code` 为空格分隔的规范音节。
    pub fn learned_words(&self) -> Vec<(String, String, u32)> {
        let tsv = self.user.export_tsv();
        let mut out: Vec<(String, String, u32)> = Vec::new();
        for line in tsv.lines() {
            if line.starts_with('#') || line.starts_with("kind\t") {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 4 || cols[0] != "word" {
                continue;
            }
            let word = engine_core::user::tsv_unescape(cols[1]);
            let code = cols[2].to_string();
            let count: u32 = cols[3].trim().parse().unwrap_or(0);
            if count > 0 && !word.is_empty() && !code.is_empty() {
                out.push((word, code, count));
            }
        }
        out.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| a.1.cmp(&b.1))
        });
        out
    }

    /// 删除一条已学词（写删除墓碑并保存快照）。不存在返回 false。
    pub fn erase_user_word(&mut self, word: &str, code: &str) -> bool {
        let Some(ids) = engine_core::user::parse_code_syllables(code) else {
            return false;
        };
        let existed = self.user.lookup(&ids).iter().any(|r| r.text == word);
        if !existed || !self.user.erase(&ids, word) {
            return false;
        }
        let out = self.session.user_changed();
        self.absorb(out);
        self.save_snapshot();
        true
    }

    /// 合并导入宿主格式的词条：`commits > 0` 按次数取大合并，`commits <= 0` 视为删除。
    /// 返回 (新增, 更新)；有变化时才通知会话重算并保存快照。
    pub fn import_words(&mut self, items: &[(String, String, i64)]) -> (usize, usize) {
        let mut added = 0usize;
        let mut updated = 0usize;
        for (word, code, commits) in items {
            if word.is_empty() {
                continue;
            }
            let Some(ids) = engine_core::user::parse_code_syllables(code) else {
                continue;
            };
            if *commits <= 0 {
                let existed = self.user.lookup(&ids).iter().any(|r| r.text == *word);
                if existed && self.user.erase(&ids, word) {
                    updated += 1;
                }
                continue;
            }
            let cnt = *commits as u32;
            let old = self
                .user
                .lookup(&ids)
                .into_iter()
                .find(|r| r.text == *word)
                .map(|r| r.count);
            match old {
                None => {
                    self.user.merge_record(&ids, word, cnt);
                    added += 1;
                }
                Some(v) if cnt > v => {
                    self.user.merge_record(&ids, word, cnt);
                    updated += 1;
                }
                Some(_) => {}
            }
        }
        if added + updated > 0 {
            let out = self.session.user_changed();
            self.absorb(out);
            self.save_snapshot();
        }
        (added, updated)
    }

    /// 用户层同步：写本地快照 → 写本机同步快照 → 合并其他安装的快照 → 有合并时回写快照。
    pub fn sync_to(&mut self, sync_dir: &Path, installation_id: &str, dict: &str) -> Result<(), String> {
        let _ = fs::create_dir_all(sync_dir);
        self.save_snapshot();
        let own_dir = sync_dir.join(installation_id);
        let own_file = own_dir.join(format!("{}.user.tsv", dict));
        atomic_write(&own_file, self.user.export_tsv().as_bytes())
            .map_err(|e| format!("写同步快照失败：{}", e))?;
        let mut merged_any = false;
        if let Ok(rd) = fs::read_dir(sync_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if !p.is_dir() || ent.file_name().to_string_lossy() == installation_id {
                    continue;
                }
                let f = p.join(format!("{}.user.tsv", dict));
                let Ok(txt) = fs::read_to_string(&f) else {
                    continue;
                };
                if !has_content_rows(&txt) {
                    continue;
                }
                if let Ok(rep) = self.user.import_tsv(&txt) {
                    if rep.imported() > 0 {
                        merged_any = true;
                    }
                }
            }
        }
        if merged_any {
            let out = self.session.user_changed();
            self.absorb(out);
            self.save_snapshot();
            atomic_write(&own_file, self.user.export_tsv().as_bytes())
                .map_err(|e| format!("写同步快照失败：{}", e))?;
        }
        Ok(())
    }

    /// 当前候选对应的引擎候选元信息（阶段验证/诊断用）。
    #[allow(dead_code)]
    pub fn last_kinds(&self) -> Vec<CandidateKind> {
        self.out
            .as_ref()
            .map(|o| o.page.iter().map(|c| c.kind).collect())
            .unwrap_or_default()
    }
}

/// 载入用户层：先读快照 `user.tsv`，再重放学习日志 `user.log`；有日志则顺手压缩成快照。
/// 返回（合并导入行数, 当前日志行数）。
fn has_content_rows(tsv: &str) -> bool {
    tsv.lines().any(|l| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with('#') && !t.starts_with("kind\t")
    })
}

fn load_user_store(user: &UserOverlay, dir: &Path) -> (usize, usize) {
    let snap = dir.join("user.tsv");
    let journal = dir.join("user.log");
    let mut loaded = 0usize;
    if let Ok(s) = fs::read_to_string(&snap) {
        if let Ok(rep) = user.import_tsv(&s) {
            loaded += rep.imported();
        }
    }
    let mut lines = 0usize;
    let mut had_journal = false;
    if let Ok(s) = fs::read_to_string(&journal) {
        for line in s.lines() {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') {
                lines += 1;
            }
        }
        if lines > 0 {
            had_journal = true;
            if let Ok(rep) = user.import_tsv(&s) {
                loaded += rep.imported();
            }
        }
    }
    if had_journal {
        // 启动时压缩一次：快照 = 合并后的完整用户层，日志清空
        let _ = fs::create_dir_all(dir);
        if atomic_write(&snap, user.export_tsv().as_bytes()).is_ok() {
            let _ = fs::write(&journal, b"");
            lines = 0;
        }
    }
    (loaded, lines)
}

#[cfg(test)]
mod tests {
    use super::is_emoji_attachment_tail;

    #[test]
    fn emoji_attachment_tails_cover_text_symbols_but_not_english_words() {
        for t in ["😊", "⌚", "®", "©", "¥", "™", "◼", "⏰", "฿", "€", "$", "HK$", "MOP$", "1️⃣"] {
            assert!(is_emoji_attachment_tail(t), "应识别为表情/符号尾部：{t:?}");
        }
        for t in ["York", "OK", "A股", "汉", "😊汉", "", "MOP 元"] {
            assert!(!is_emoji_attachment_tail(t), "不应识别为表情/符号尾部：{t:?}");
        }
        // 时间/日期/数字候选的空格后半段（纯 ASCII 数字与标点）不能当成表情尾巴
        for t in ["02:28", "2:28", "02:28:19", "2026-12-30", "20261230", "1.5", "+1"] {
            assert!(!is_emoji_attachment_tail(t), "纯 ASCII 数字标点不应识别为表情尾部：{t:?}");
        }
    }
}
