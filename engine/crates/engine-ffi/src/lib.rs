//! Stable C ABI for the Zime engine.
//!
//! This crate is the only platform boundary that may use `unsafe`: engine-core
//! remains `#![deny(unsafe_code)]`. All exported functions validate pointers,
//! catch Rust panics and return UTF-8 C strings that stay valid while their
//! owning handle is alive.

#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;

use engine_core::types::{
    CandidateKind, CandidateSource, CivilTime, Effect, EngineError, Event, FuzzyMask, MoveUnit, OptionChange, SchemaId, SessionOptions, StepOutput,
};
use engine_core::{Session, Workspace};

pub const ABI_VERSION: u32 = 1;
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct ZimeEngine {
    ws: Workspace,
}

pub struct ZimeSession {
    session: Session,
}

struct FfiSegment {
    display: CString,
    start: u32,
    end: u32,
    fixed: bool,
}

struct FfiCandidate {
    text: CString,
    comment: Option<CString>,
    kind: u32,
    source: u32,
    start: u32,
    end: u32,
    score: i64,
}

struct FfiEffect {
    kind: u32,
    text: Option<CString>,
}

pub struct ZimeStep {
    error: Option<CString>,
    selected: u16,
    page_index: u32,
    page_size: u16,
    has_prev: bool,
    has_next: bool,
    preedit_raw: Option<CString>,
    preedit_cursor: u16,
    preedit_hint: Option<CString>,
    segments: Vec<FfiSegment>,
    candidates: Vec<FfiCandidate>,
    effects: Vec<FfiEffect>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ZimeSessionOptions {
    pub page_size: u16,
    pub fuzzy_mask: u16,
    pub learn: u8,
    pub abbrev: u8,
    pub correction: u8,
    pub traditional: u8,
    pub emoji: u8,
    pub symbols: u8,
    pub show_raw: u8,
    pub nbest_full: u8,
    pub beam_width: u8,
    pub reserved: [u8; 5],
}

impl From<ZimeSessionOptions> for SessionOptions {
    fn from(o: ZimeSessionOptions) -> Self {
        let mut d = SessionOptions::default();
        d.page_size = o.page_size;
        d.fuzzy = FuzzyMask::from_bits(o.fuzzy_mask);
        d.learn = o.learn != 0;
        d.abbrev = o.abbrev != 0;
        d.correction = o.correction != 0;
        d.traditional = o.traditional != 0;
        d.emoji = o.emoji != 0;
        d.symbols = o.symbols != 0;
        d.show_raw = o.show_raw != 0;
        d.nbest_full = o.nbest_full.max(1);
        d.beam_width = o.beam_width.max(2);
        d
    }
}

impl From<SessionOptions> for ZimeSessionOptions {
    fn from(o: SessionOptions) -> Self {
        ZimeSessionOptions {
            page_size: o.page_size,
            fuzzy_mask: o.fuzzy.bits(),
            learn: u8::from(o.learn),
            abbrev: u8::from(o.abbrev),
            correction: u8::from(o.correction),
            traditional: u8::from(o.traditional),
            emoji: u8::from(o.emoji),
            symbols: u8::from(o.symbols),
            show_raw: u8::from(o.show_raw),
            nbest_full: o.nbest_full,
            beam_width: o.beam_width,
            reserved: [0; 5],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ZimeCivilTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub weekday: u8,
    pub has_now: u8,
    pub reserved: [u8; 1],
    pub utc_offset_minutes: i32,
}

fn to_cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_else(|_| CString::new("").unwrap())
}

fn write_err(buf: *mut c_char, len: usize, msg: &str) {
    if buf.is_null() || len == 0 {
        return;
    }
    let bytes = msg.as_bytes();
    let n = bytes.len().min(len.saturating_sub(1));
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, n);
        *buf.add(n) = 0;
    }
}

fn ffi_ptr<T>(
    err_buf: *mut c_char,
    err_len: usize,
    f: impl FnOnce() -> Result<*mut T, String>,
) -> *mut T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => {
            write_err(err_buf, err_len, &e);
            ptr::null_mut()
        }
        Err(_) => {
            write_err(err_buf, err_len, "FFI 内部 panic");
            ptr::null_mut()
        }
    }
}

fn ffi_code(
    err_buf: *mut c_char,
    err_len: usize,
    f: impl FnOnce() -> Result<(), String>,
) -> c_int {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            write_err(err_buf, err_len, &e);
            1
        }
        Err(_) => {
            write_err(err_buf, err_len, "FFI 内部 panic");
            1
        }
    }
}

fn cstr_to_string(p: *const c_char, what: &str) -> Result<String, String> {
    if p.is_null() {
        return Err(format!("{what} 为空指针"));
    }
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .map(|s| s.to_string())
        .map_err(|_| format!("{what} 不是合法 UTF-8"))
}

fn kind_code(k: CandidateKind) -> u32 {
    match k {
        CandidateKind::Word => 0,
        CandidateKind::SingleChar => 1,
        CandidateKind::Phrase => 2,
        CandidateKind::English => 3,
        CandidateKind::Symbol => 4,
        CandidateKind::Emoji => 5,
        CandidateKind::Date => 6,
        CandidateKind::Number => 7,
        CandidateKind::Other => 8,
        _ => 8,
    }
}

fn source_code(s: CandidateSource) -> u32 {
    match s {
        CandidateSource::Dictionary => 0,
        CandidateSource::UserPhrase => 1,
        CandidateSource::UserLearned => 2,
        CandidateSource::BuiltinPhrase => 3,
        CandidateSource::EnglishLexicon => 4,
        CandidateSource::DateRule => 5,
        CandidateSource::ToolRule => 6,
        CandidateSource::SymbolTable => 7,
        CandidateSource::EmojiTable => 8,
        _ => 8,
    }
}

fn engine_error_text(e: &EngineError) -> String {
    match e {
        EngineError::CorruptIndex(s) => format!("索引损坏：{s}"),
        EngineError::Invariant(s) => format!("不变量被破坏：{s}"),
        _ => format!("{e}"),
    }
}

fn wrap_step(out: StepOutput) -> *mut ZimeStep {
    let error = out.error.as_ref().map(|e| to_cstring(&engine_error_text(e)));
    let (preedit_raw, preedit_cursor, preedit_hint, segments) = match &out.preedit {
        Some(p) => (
            Some(to_cstring(&p.raw)),
            p.cursor,
            p.hint.as_deref().map(to_cstring),
            p.segments
                .iter()
                .map(|s| FfiSegment {
                    display: to_cstring(&s.display),
                    start: s.span.start,
                    end: s.span.end,
                    fixed: s.fixed,
                })
                .collect(),
        ),
        None => (None, 0, None, Vec::new()),
    };
    let candidates = out
        .page
        .iter()
        .map(|c| FfiCandidate {
            text: to_cstring(&c.text),
            comment: c.comment.as_deref().map(to_cstring),
            kind: kind_code(c.kind),
            source: source_code(c.source),
            start: c.span.start,
            end: c.span.end,
            score: c.score.value(),
        })
        .collect();
    let effects = out
        .effects
        .iter()
        .map(|e| match e {
            Effect::Commit { text, .. } => FfiEffect {
                kind: 1,
                text: Some(to_cstring(text)),
            },
            Effect::Persist(_batch) => FfiEffect {
                kind: 2,
                text: None,
            },
            Effect::Beep => FfiEffect { kind: 3, text: None },
            _ => FfiEffect { kind: 3, text: None },
        })
        .collect();
    Box::into_raw(Box::new(ZimeStep {
        error,
        selected: out.selected,
        page_index: out.page_info.index,
        page_size: out.page_info.size,
        has_prev: out.page_info.has_prev,
        has_next: out.page_info.has_next,
        preedit_raw,
        preedit_cursor,
        preedit_hint,
        segments,
        candidates,
        effects,
    }))
}

#[no_mangle]
pub extern "C" fn zime_engine_abi_version() -> u32 {
    ABI_VERSION
}

#[no_mangle]
pub extern "C" fn zime_engine_version() -> *const c_char {
    // 一次性初始化，之后始终返回同一静态 C 字符串指针。
    static VERSION_C: std::sync::OnceLock<CString> = std::sync::OnceLock::new();
    VERSION_C
        .get_or_init(|| to_cstring(VERSION))
        .as_ptr()
}

#[no_mangle]
pub extern "C" fn zime_engine_open(
    data_dir: *const c_char,
    err_buf: *mut c_char,
    err_len: usize,
) -> *mut ZimeEngine {
    ffi_ptr(err_buf, err_len, || {
        let dir = cstr_to_string(data_dir, "data_dir")?;
        let ws = Workspace::open(std::path::Path::new(&dir))
            .map_err(|e| format!("打开数据失败：{e}"))?;
        Ok(Box::into_raw(Box::new(ZimeEngine { ws })))
    })
}

#[no_mangle]
pub extern "C" fn zime_engine_open_layered(
    data_dir: *const c_char,
    extra_dirs: *const *const c_char,
    extra_count: usize,
    allow_missing_ext: c_int,
    err_buf: *mut c_char,
    err_len: usize,
) -> *mut ZimeEngine {
    ffi_ptr(err_buf, err_len, || {
        let dir = cstr_to_string(data_dir, "data_dir")?;
        let mut extras: Vec<PathBuf> = Vec::with_capacity(extra_count);
        if extra_count > 0 {
            if extra_dirs.is_null() {
                return Err("extra_dirs 为空指针".to_string());
            }
            let slice = unsafe { std::slice::from_raw_parts(extra_dirs, extra_count) };
            for &p in slice {
                extras.push(PathBuf::from(cstr_to_string(p, "extra_dir")?));
            }
        }
        let opts = engine_core::types::WorkspaceOptions {
            extra_dirs: extras,
            allow_missing_ext: allow_missing_ext != 0,
            ..engine_core::types::WorkspaceOptions::default()
        };
        let ws = Workspace::open_with(std::path::Path::new(&dir), opts)
            .map_err(|e| format!("打开分层数据失败：{e}"))?;
        Ok(Box::into_raw(Box::new(ZimeEngine { ws })))
    })
}

#[no_mangle]
pub extern "C" fn zime_engine_free(engine: *mut ZimeEngine) {
    if !engine.is_null() {
        unsafe { drop(Box::from_raw(engine)) };
    }
}

#[no_mangle]
pub extern "C" fn zime_session_options_default() -> ZimeSessionOptions {
    SessionOptions::default().into()
}

#[no_mangle]
pub extern "C" fn zime_session_new(
    engine: *const ZimeEngine,
    schema: *const c_char,
    options: *const ZimeSessionOptions,
    err_buf: *mut c_char,
    err_len: usize,
) -> *mut ZimeSession {
    ffi_ptr(err_buf, err_len, || {
        if engine.is_null() {
            return Err("engine 为空指针".to_string());
        }
        let engine = unsafe { &*engine };
        let schema = if schema.is_null() {
            "pinyin.full".to_string()
        } else {
            cstr_to_string(schema, "schema")?
        };
        let opts = if options.is_null() {
            SessionOptions::default()
        } else {
            unsafe { *options }.into()
        };
        let session = Session::new(&engine.ws, SchemaId::new(&schema), opts, None)
            .map_err(|e| format!("创建会话失败：{e}"))?;
        Ok(Box::into_raw(Box::new(ZimeSession { session })))
    })
}

#[no_mangle]
pub extern "C" fn zime_session_free(session: *mut ZimeSession) {
    if !session.is_null() {
        unsafe { drop(Box::from_raw(session)) };
    }
}

#[no_mangle]
pub extern "C" fn zime_session_set_option(
    session: *mut ZimeSession,
    key: *const c_char,
    value: u32,
    err_buf: *mut c_char,
    err_len: usize,
) -> c_int {
    ffi_code(err_buf, err_len, || {
        if session.is_null() {
            return Err("session 为空指针".to_string());
        }
        let key = cstr_to_string(key, "key")?;
        let session = unsafe { &mut *session };
        let change = match key.as_str() {
            "page_size" | "page" => OptionChange::PageSize(value as u16),
            "fuzzy_mask" | "fuzzy" => OptionChange::Fuzzy(FuzzyMask::from_bits(value as u16)),
            "learn" => OptionChange::Learn(value != 0),
            "abbrev" => OptionChange::Abbrev(value != 0),
            "correction" => OptionChange::Correction(value != 0),
            "traditional" => OptionChange::Traditional(value != 0),
            "emoji" => OptionChange::Emoji(value != 0),
            "show_raw" => OptionChange::ShowRaw(value != 0),
            "nbest_full" => OptionChange::NbestFull(value as u8),
            "beam_width" => OptionChange::BeamWidth(value as u8),
            other => return Err(format!("未知选项：{other}")),
        };
        let _ = session.session.set_option(change);
        Ok(())
    })
}

#[no_mangle]
pub extern "C" fn zime_session_set_context_text(
    session: *mut ZimeSession,
    text: *const c_char,
) -> c_int {
    ffi_code(ptr::null_mut(), 0, || {
        if session.is_null() {
            return Err("session 为空指针".to_string());
        }
        let text = if text.is_null() {
            String::new()
        } else {
            cstr_to_string(text, "text")?
        };
        unsafe { &mut *session }.session.set_context_text(&text);
        Ok(())
    })
}

#[no_mangle]
pub extern "C" fn zime_session_set_time(
    session: *mut ZimeSession,
    t: *const ZimeCivilTime,
) -> c_int {
    ffi_code(ptr::null_mut(), 0, || {
        if session.is_null() {
            return Err("session 为空指针".to_string());
        }
        let session = unsafe { &mut *session };
        let mut ctx = *session.session.context();
        if t.is_null() {
            ctx.now = None;
        } else {
            let t = unsafe { *t };
            ctx.utc_offset_minutes = t.utc_offset_minutes;
            ctx.now = if t.has_now != 0 {
                Some(CivilTime {
                    year: t.year,
                    month: t.month,
                    day: t.day,
                    hour: t.hour,
                    minute: t.minute,
                    second: t.second,
                    weekday: t.weekday,
                })
            } else {
                None
            };
        }
        session.session.set_context(ctx);
        Ok(())
    })
}

#[no_mangle]
pub extern "C" fn zime_session_import_user_tsv(
    session: *mut ZimeSession,
    tsv: *const c_char,
    err_buf: *mut c_char,
    err_len: usize,
) -> c_int {
    ffi_code(err_buf, err_len, || {
        if session.is_null() {
            return Err("session 为空指针".to_string());
        }
        let text = cstr_to_string(tsv, "tsv")?;
        unsafe { &mut *session }
            .session
            .import_user_tsv(&text)
            .map_err(|e| format!("导入用户层失败：{e}"))?;
        Ok(())
    })
}

#[no_mangle]
pub extern "C" fn zime_session_export_user_tsv(session: *mut ZimeSession) -> *mut c_char {
    ffi_ptr(ptr::null_mut(), 0, || {
        if session.is_null() {
            return Err("session 为空指针".to_string());
        }
        let s = unsafe { &*session }.session.export_user_tsv();
        Ok(to_cstring(&s).into_raw())
    })
}

#[no_mangle]
pub extern "C" fn zime_string_free(s: *mut c_char) {
    if !s.is_null() {
        unsafe { drop(CString::from_raw(s)) };
    }
}

#[no_mangle]
pub extern "C" fn zime_session_is_composing(session: *const ZimeSession) -> c_int {
    if session.is_null() {
        return 0;
    }
    if unsafe { &*session }.session.is_composing() { 1 } else { 0 }
}

fn step_for(
    session: *mut ZimeSession,
    f: impl FnOnce(&mut Session) -> StepOutput,
) -> *mut ZimeStep {
    ffi_ptr(ptr::null_mut(), 0, || {
        if session.is_null() {
            return Err("session 为空指针".to_string());
        }
        let session = unsafe { &mut *session };
        let out = f(&mut session.session);
        Ok(wrap_step(out))
    })
}

#[no_mangle]
pub extern "C" fn zime_session_text(
    session: *mut ZimeSession,
    utf8: *const c_char,
) -> *mut ZimeStep {
    if utf8.is_null() {
        return ptr::null_mut();
    }
    let text = match cstr_to_string(utf8, "utf8") {
        Ok(v) => v,
        Err(_) => return ptr::null_mut(),
    };
    step_for(session, |s| {
        let mut last = StepOutput::idle();
        for ch in text.chars() {
            let mut buf = [0u8; 4];
            let t = ch.encode_utf8(&mut buf);
            last = s.step(Event::Text(Arc::from(t)));
        }
        last
    })
}

#[no_mangle]
pub extern "C" fn zime_session_backspace(session: *mut ZimeSession) -> *mut ZimeStep {
    step_for(session, |s| s.step(Event::Backspace))
}

#[no_mangle]
pub extern "C" fn zime_session_delete_forward(session: *mut ZimeSession) -> *mut ZimeStep {
    step_for(session, |s| s.step(Event::DeleteForward))
}

#[no_mangle]
pub extern "C" fn zime_session_select(session: *mut ZimeSession, index: u16) -> *mut ZimeStep {
    step_for(session, |s| s.step(Event::Select { index }))
}

#[no_mangle]
pub extern "C" fn zime_session_page(session: *mut ZimeSession, delta: i32) -> *mut ZimeStep {
    step_for(session, |s| s.step(Event::Page { delta }))
}

#[no_mangle]
pub extern "C" fn zime_session_move_cursor(
    session: *mut ZimeSession,
    delta: i32,
    by_syllable: c_int,
) -> *mut ZimeStep {
    step_for(session, |s| {
        let unit = if by_syllable != 0 {
            MoveUnit::BySyllable
        } else {
            MoveUnit::ByChar
        };
        s.step(Event::MoveCursor { delta, unit })
    })
}

#[no_mangle]
pub extern "C" fn zime_session_commit(session: *mut ZimeSession) -> *mut ZimeStep {
    step_for(session, |s| s.step(Event::Commit))
}

#[no_mangle]
pub extern "C" fn zime_session_cancel(session: *mut ZimeSession) -> *mut ZimeStep {
    step_for(session, |s| s.step(Event::Cancel))
}

#[no_mangle]
pub extern "C" fn zime_session_commit_raw(session: *mut ZimeSession) -> *mut ZimeStep {
    step_for(session, |s| s.step(Event::CommitRaw))
}

#[no_mangle]
pub extern "C" fn zime_step_free(step: *mut ZimeStep) {
    if !step.is_null() {
        unsafe { drop(Box::from_raw(step)) };
    }
}

fn step_ref<'a>(step: *const ZimeStep) -> Option<&'a ZimeStep> {
    if step.is_null() {
        None
    } else {
        Some(unsafe { &*step })
    }
}

#[no_mangle]
pub extern "C" fn zime_step_error(step: *const ZimeStep) -> *const c_char {
    match step_ref(step).and_then(|s| s.error.as_ref()) {
        Some(c) => c.as_ptr(),
        None => ptr::null(),
    }
}

#[no_mangle]
pub extern "C" fn zime_step_selected(step: *const ZimeStep) -> u16 {
    step_ref(step).map(|s| s.selected).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_page_index(step: *const ZimeStep) -> u32 {
    step_ref(step).map(|s| s.page_index).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_page_size(step: *const ZimeStep) -> u16 {
    step_ref(step).map(|s| s.page_size).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_page_has_prev(step: *const ZimeStep) -> c_int {
    if step_ref(step).map(|s| s.has_prev).unwrap_or(false) { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn zime_step_page_has_next(step: *const ZimeStep) -> c_int {
    if step_ref(step).map(|s| s.has_next).unwrap_or(false) { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_raw(step: *const ZimeStep) -> *const c_char {
    match step_ref(step).and_then(|s| s.preedit_raw.as_ref()) {
        Some(c) => c.as_ptr(),
        None => ptr::null(),
    }
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_cursor(step: *const ZimeStep) -> u16 {
    step_ref(step).map(|s| s.preedit_cursor).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_hint(step: *const ZimeStep) -> *const c_char {
    match step_ref(step).and_then(|s| s.preedit_hint.as_ref()) {
        Some(c) => c.as_ptr(),
        None => ptr::null(),
    }
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_segment_count(step: *const ZimeStep) -> usize {
    step_ref(step).map(|s| s.segments.len()).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_segment_display(
    step: *const ZimeStep,
    index: usize,
) -> *const c_char {
    step_ref(step)
        .and_then(|s| s.segments.get(index))
        .map(|seg| seg.display.as_ptr())
        .unwrap_or(ptr::null())
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_segment_start(step: *const ZimeStep, index: usize) -> u32 {
    step_ref(step)
        .and_then(|s| s.segments.get(index))
        .map(|seg| seg.start)
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_segment_end(step: *const ZimeStep, index: usize) -> u32 {
    step_ref(step)
        .and_then(|s| s.segments.get(index))
        .map(|seg| seg.end)
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_preedit_segment_fixed(step: *const ZimeStep, index: usize) -> c_int {
    if step_ref(step)
        .and_then(|s| s.segments.get(index))
        .map(|seg| seg.fixed)
        .unwrap_or(false)
    {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_count(step: *const ZimeStep) -> usize {
    step_ref(step).map(|s| s.candidates.len()).unwrap_or(0)
}

fn candidate_ref<'a>(step: *const ZimeStep, index: usize) -> Option<&'a FfiCandidate> {
    step_ref(step).and_then(|s| s.candidates.get(index))
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_text(
    step: *const ZimeStep,
    index: usize,
) -> *const c_char {
    candidate_ref(step, index)
        .map(|c| c.text.as_ptr())
        .unwrap_or(ptr::null())
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_comment(
    step: *const ZimeStep,
    index: usize,
) -> *const c_char {
    match candidate_ref(step, index).and_then(|c| c.comment.as_ref()) {
        Some(c) => c.as_ptr(),
        None => ptr::null(),
    }
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_kind(step: *const ZimeStep, index: usize) -> u32 {
    candidate_ref(step, index).map(|c| c.kind).unwrap_or(8)
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_source(step: *const ZimeStep, index: usize) -> u32 {
    candidate_ref(step, index).map(|c| c.source).unwrap_or(8)
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_start(step: *const ZimeStep, index: usize) -> u32 {
    candidate_ref(step, index).map(|c| c.start).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_end(step: *const ZimeStep, index: usize) -> u32 {
    candidate_ref(step, index).map(|c| c.end).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_candidate_score(step: *const ZimeStep, index: usize) -> i64 {
    candidate_ref(step, index).map(|c| c.score).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_effect_count(step: *const ZimeStep) -> usize {
    step_ref(step).map(|s| s.effects.len()).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_effect_kind(step: *const ZimeStep, index: usize) -> u32 {
    step_ref(step)
        .and_then(|s| s.effects.get(index))
        .map(|e| e.kind)
        .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn zime_step_effect_text(step: *const ZimeStep, index: usize) -> *const c_char {
    match step_ref(step).and_then(|s| s.effects.get(index)).and_then(|e| e.text.as_ref()) {
        Some(c) => c.as_ptr(),
        None => ptr::null(),
    }
}
