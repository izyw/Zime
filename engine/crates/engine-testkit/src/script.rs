//! `.zscript` 会话脚本解析与执行器（docs/engine/bench-cases.md §1.2）。
//!
//! 每条脚本包含头部（`# id:` / `# schema:` / `# options:` / `# user:`）与指令序列；
//! 逐步推进 `Session`，在首个失败步输出行号、指令、期望与实际 `StepOutput` 摘要。

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine_core::types::{
    Event, ExternalContext, FuzzyMask, MoveUnit, OptionChange, SchemaId, SessionOptions, StepOutput,
};
use engine_core::{Session, UserClear, UserOverlay, Workspace};

/// 解析 `options` 字段（`default` 或分号分隔 `key=val`）。
pub fn parse_options(spec: &str) -> Result<SessionOptions, String> {
    let mut opts = SessionOptions::default();
    let s = spec.trim();
    if s.is_empty() || s == "default" {
        return Ok(opts);
    }
    for part in s.split(';') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let (k, v) = p
            .split_once('=')
            .ok_or_else(|| format!("选项项缺少 '='：{p}"))?;
        apply_option(&mut opts, k, v)?;
    }
    Ok(opts)
}

fn parse_bool(v: &str) -> Result<bool, String> {
    match v.trim() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!("非法布尔值：{other}")),
    }
}

fn parse_fuzzy(v: &str) -> Result<FuzzyMask, String> {
    let v = v.trim();
    if v.is_empty() || v == "none" || v == "0" {
        Ok(FuzzyMask::NONE)
    } else {
        FuzzyMask::parse(v)
    }
}

fn apply_option(opts: &mut SessionOptions, key: &str, val: &str) -> Result<(), String> {
    let k = key.trim();
    let v = val.trim();
    match k {
        "page" | "page_size" => {
            let n: u16 = v.parse().map_err(|_| format!("非法每页数：{v}"))?;
            if !(SessionOptions::MIN_PAGE_SIZE..=SessionOptions::MAX_PAGE_SIZE).contains(&n) {
                return Err(format!("page={n} 超出 1..=10"));
            }
            opts.page_size = n;
        }
        "fuzzy" => opts.fuzzy = parse_fuzzy(v)?,
        "traditional" => opts.traditional = parse_bool(v)?,
        "emoji" => opts.emoji = parse_bool(v)?,
        "abbrev" => opts.abbrev = parse_bool(v)?,
        "correction" => opts.correction = parse_bool(v)?,
        "learn" => opts.learn = parse_bool(v)?,
        "show_raw" | "showraw" => opts.show_raw = parse_bool(v)?,
        "nbest" | "nbest_full" => {
            let n: u8 = v.parse().map_err(|_| format!("非法 nbest 值：{v}"))?;
            if !(SessionOptions::MIN_NBEST_FULL..=SessionOptions::MAX_NBEST_FULL).contains(&n) {
                return Err(format!("nbest={n} 超出 1..=32"));
            }
            opts.nbest_full = n;
        }
        "beam" | "beam_width" => {
            let w: u8 = v.parse().map_err(|_| format!("非法 beam 值：{v}"))?;
            if !(SessionOptions::MIN_BEAM_WIDTH..=SessionOptions::MAX_BEAM_WIDTH).contains(&w) {
                return Err(format!("beam_width={w} 超出 2..=64"));
            }
            opts.beam_width = w;
        }
        other => return Err(format!("未知选项：{other}")),
    }
    Ok(())
}

/// 解析单个选项热更新项为 `OptionChange`。
pub fn parse_change(key: &str, val: &str) -> Result<OptionChange, String> {
    let k = key.trim();
    let v = val.trim();
    Ok(match k {
        "page" | "page_size" => {
            let n: u16 = v.parse().map_err(|_| format!("非法每页数：{v}"))?;
            OptionChange::PageSize(n)
        }
        "fuzzy" => OptionChange::Fuzzy(parse_fuzzy(v)?),
        "traditional" => OptionChange::Traditional(parse_bool(v)?),
        "emoji" => OptionChange::Emoji(parse_bool(v)?),
        "abbrev" => OptionChange::Abbrev(parse_bool(v)?),
        "correction" => OptionChange::Correction(parse_bool(v)?),
        "learn" => OptionChange::Learn(parse_bool(v)?),
        "show_raw" | "showraw" => OptionChange::ShowRaw(parse_bool(v)?),
        "nbest" | "nbest_full" => {
            let n: u8 = v.parse().map_err(|_| format!("非法 nbest 值：{v}"))?;
            OptionChange::NbestFull(n)
        }
        "beam" | "beam_width" => {
            let w: u8 = v.parse().map_err(|_| format!("非法 beam 值：{v}"))?;
            OptionChange::BeamWidth(w)
        }
        other => return Err(format!("未知选项：{other}")),
    })
}

/// 解析 `key=val;key=val` 形式（兼容 `OPT` 以 `;` 或空白分隔的多项）。
pub fn parse_opt_pairs(rest: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for part in rest.split(|c: char| c == ';' || c.is_whitespace()) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let (k, v) = p
            .split_once('=')
            .ok_or_else(|| format!("选项项缺少 '='：{p}"))?;
        out.push((k.trim().to_string(), v.trim().to_string()));
    }
    Ok(out)
}

#[derive(Debug, Clone)]
enum Op {
    Text(String),
    Backspace,
    DeleteForward,
    Select(u16),
    Page(i32),
    Move(i32, MoveUnit),
    Commit,
    Cancel,
    CommitRaw,
    Opt(Vec<(String, String)>),
    Ctx(String),
    AssertPage(Option<Vec<String>>),
    AssertSelected(u16),
    AssertIdle,
    AssertComposing,
    AssertPreedit(String),
    AssertCursor(u16),
    AssertEffects(String),
    ExpectCommit(String),
    /// 置顶/取消置顶当前页第 i 项（切换语义，同 `Session::pin_candidate`）。
    Pin(u16),
    /// 删除当前页第 i 项（写墓碑，同 `Session::erase_candidate`）。
    Erase(u16),
    /// 添加自定义短语 `PHRASE <code> <text>`（同 `Session::add_phrase`）。
    Phrase(String, String),
    /// 清空用户层 `CLEAR learned|pinned|erased|phrases|all`。
    Clear(UserClear),
    /// 导入用户层 TSV 文件 `IMPORT <file>`。
    Import(String),
    /// 断言当前用户层导出与给定 TSV 文件逐字节一致 `ASSERT_EXPORT <file>`。
    AssertExport(String),
}

#[derive(Debug, Clone)]
struct Line {
    no: usize,
    raw: String,
    op: Op,
}

#[derive(Clone, Debug)]
pub struct Script {
    pub path: PathBuf,
    pub id: String,
    pub schema: String,
    pub options: String,
    pub user: String,
    lines: Vec<Line>,
}

#[derive(Clone, Debug)]
pub struct ScriptReport {
    pub id: String,
    pub file: String,
    pub passed: bool,
    pub steps: usize,
    pub commit_total: usize,
    pub commit_ok: usize,
    pub error: Option<String>,
}

fn unescape_commit(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn require_rest<'a>(rest: &'a str, line: usize, cmd: &str) -> Result<&'a str, String> {
    if rest.is_empty() {
        Err(format!("第 {line} 行：{cmd} 缺少参数"))
    } else {
        Ok(rest)
    }
}

fn parse_line(no: usize, line: &str) -> Result<Option<Line>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Ok(None);
    }
    let (cmd, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((a, b)) => (a, b.trim()),
        None => (trimmed, ""),
    };
    let op = match cmd {
        "T" => Op::Text(require_rest(rest, no, cmd)?.to_string()),
        "B" => Op::Backspace,
        "DEL" => Op::DeleteForward,
        "S" => Op::Select(
            rest.parse::<u16>()
                .map_err(|_| format!("第 {no} 行：S 参数非法：{rest:?}"))?,
        ),
        "P" => Op::Page(
            rest.parse::<i32>()
                .map_err(|_| format!("第 {no} 行：P 参数非法：{rest:?}"))?,
        ),
        "M" => {
            let mut it = rest.split_whitespace();
            let d = it
                .next()
                .ok_or_else(|| format!("第 {no} 行：M 缺少位移"))?
                .parse::<i32>()
                .map_err(|_| format!("第 {no} 行：M 位移非法：{rest:?}"))?;
            let unit = match it.next().unwrap_or("c") {
                "c" | "char" => MoveUnit::ByChar,
                "s" | "syllable" => MoveUnit::BySyllable,
                other => return Err(format!("第 {no} 行：未知移动单位 {other:?}")),
            };
            Op::Move(d, unit)
        }
        "ENTER" => Op::Commit,
        "RAW" => Op::CommitRaw,
        "ESC" => Op::Cancel,
        "OPT" => {
            let pairs = parse_opt_pairs(rest).map_err(|e| format!("第 {no} 行：{e}"))?;
            if pairs.is_empty() {
                return Err(format!("第 {no} 行：OPT 缺少参数"));
            }
            Op::Opt(pairs)
        }
        "CTX" => Op::Ctx(require_rest(rest, no, cmd)?.to_string()),
        "ASSERT_PAGE" => {
            if rest == "-" {
                Op::AssertPage(None)
            } else {
                Op::AssertPage(Some(rest.split('|').map(|s| s.to_string()).collect()))
            }
        }
        "ASSERT_SELECTED" => Op::AssertSelected(
            rest.parse::<u16>()
                .map_err(|_| format!("第 {no} 行：ASSERT_SELECTED 参数非法：{rest:?}"))?,
        ),
        "ASSERT_IDLE" => Op::AssertIdle,
        "ASSERT_COMPOSING" => Op::AssertComposing,
        "ASSERT_PREEDIT" => Op::AssertPreedit(require_rest(rest, no, cmd)?.to_string()),
        "ASSERT_CURSOR" => Op::AssertCursor(
            rest.parse::<u16>()
                .map_err(|_| format!("第 {no} 行：ASSERT_CURSOR 参数非法：{rest:?}"))?,
        ),
        "ASSERT_EFFECTS" => Op::AssertEffects(require_rest(rest, no, cmd)?.to_string()),
        "EXPECT_COMMIT" => Op::ExpectCommit(rest.to_string()),
        "PIN" => Op::Pin(
            rest.parse::<u16>()
                .map_err(|_| format!("第 {no} 行：PIN 参数非法：{rest:?}"))?,
        ),
        "ERASE" => Op::Erase(
            rest.parse::<u16>()
                .map_err(|_| format!("第 {no} 行：ERASE 参数非法：{rest:?}"))?,
        ),
        "PHRASE" => {
            let rest = require_rest(rest, no, cmd)?;
            let (code, text) = rest
                .split_once(char::is_whitespace)
                .ok_or_else(|| format!("第 {no} 行：PHRASE 需要 <code> <text>"))?;
            let text = text.trim();
            if text.is_empty() {
                return Err(format!("第 {no} 行：PHRASE 缺少正文"));
            }
            Op::Phrase(code.trim().to_string(), text.to_string())
        }
        "CLEAR" => Op::Clear(match rest.trim() {
            "learned" | "learn" => UserClear::Learned,
            "pinned" | "pins" | "pin" => UserClear::Pinned,
            "erased" | "erase" => UserClear::Erased,
            "phrases" | "phrase" => UserClear::Phrases,
            "all" => UserClear::All,
            other => {
                return Err(format!(
                    "第 {no} 行：CLEAR 目标非法 {other:?}（learned|pinned|erased|phrases|all）"
                ))
            }
        }),
        "IMPORT" => Op::Import(require_rest(rest, no, cmd)?.trim().to_string()),
        "ASSERT_EXPORT" => Op::AssertExport(require_rest(rest, no, cmd)?.trim().to_string()),
        other => return Err(format!("第 {no} 行：未知指令 {other:?}")),
    };
    Ok(Some(Line {
        no,
        raw: trimmed.to_string(),
        op,
    }))
}

pub fn parse_script(path: &Path) -> Result<Script, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读 {} 失败：{e}", path.display()))?;
    let mut id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("script")
        .to_string();
    let mut schema = "pinyin.full".to_string();
    let mut options = "default".to_string();
    let mut user = "clean".to_string();
    let mut lines = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let no = idx + 1;
        let l = raw.trim_end_matches('\r');
        if let Some(rest) = l.trim_start().strip_prefix('#') {
            if let Some((k, v)) = rest.split_once(':') {
                let k = k.trim();
                let v = v.trim().to_string();
                match k {
                    "id" => id = v,
                    "schema" => schema = v,
                    "options" => options = v,
                    "user" => user = v,
                    _ => {}
                }
            }
            continue;
        }
        if let Some(line) = parse_line(no, l)? {
            lines.push(line);
        }
    }
    if lines.is_empty() {
        return Err(format!("{}：脚本没有任何指令", path.display()));
    }
    Ok(Script {
        path: path.to_path_buf(),
        id,
        schema,
        options,
        user,
        lines,
    })
}

fn resolve_aux_file(script_path: &Path, name: &str, what: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("{what}: 缺少文件名"));
    }
    let script_dir = script_path.parent().unwrap_or_else(|| Path::new("."));
    let candidates = [
        PathBuf::from(name),
        script_dir.join(name),
        script_dir.join("fixtures").join(name),
        script_dir.join("..").join("fixtures").join(name),
    ];
    candidates
        .iter()
        .find(|p| p.is_file())
        .cloned()
        .ok_or_else(|| {
            format!(
                "找不到 {what} 引用的文件 {name}（查找路径：{}）",
                candidates
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

fn read_aux_file(script_path: &Path, name: &str, what: &str) -> Result<(PathBuf, String), String> {
    let path = resolve_aux_file(script_path, name, what)?;
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("读 {} 失败：{e}", path.display()))?;
    Ok((path, text))
}

fn load_fixture(script_path: &Path, name: &str) -> Result<UserOverlay, String> {
    let (path, text) = read_aux_file(script_path, name, "user: fixture:")?;
    let overlay = UserOverlay::new();
    for (i, raw) in text.lines().enumerate() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() < 2 {
            return Err(format!("fixture {} 第 {} 行需要 ≥2 列", path.display(), i + 1));
        }
        let ids: Result<Vec<u16>, String> = cols[0]
            .split(|c: char| c == ' ' || c == '\'')
            .filter(|s| !s.is_empty())
            .map(|s| {
                engine_core::syllable_id(s)
                    .ok_or_else(|| format!("fixture {} 第 {} 行未知音节 {s:?}", path.display(), i + 1))
            })
            .collect();
        let ids = ids?;
        let text = cols[1];
        let count = cols
            .get(2)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<u32>().map_err(|_| format!("fixture {} 第 {} 行计数非法：{s}", path.display(), i + 1)))
            .transpose()?
            .unwrap_or(1);
        overlay.record(&ids, text, count);
    }
    Ok(overlay)
}

fn parse_ctx(spec: &str) -> Result<ExternalContext, String> {
    let mut ctx = ExternalContext::default();
    for part in spec.split_whitespace() {
        let (k, v) = part
            .split_once('=')
            .ok_or_else(|| format!("CTX 项缺少 '='：{part:?}"))?;
        match k {
            "now" => ctx.now = Some(engine_core::date::parse_datetime(v)?),
            "tz" => ctx.utc_offset_minutes = engine_core::date::parse_tz(v)?,
            other => return Err(format!("未知 CTX 字段：{other}")),
        }
    }
    Ok(ctx)
}

fn effect_kinds(out: &StepOutput) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    for e in &out.effects {
        let k = match e {
            engine_core::types::Effect::Commit { .. } => "commit",
            engine_core::types::Effect::Persist(_) => "persist",
            engine_core::types::Effect::Beep => "beep",
            _ => "other",
        };
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    kinds.sort_unstable();
    kinds
}

fn summarize(out: &StepOutput) -> String {
    let pre = match &out.preedit {
        None => "None".to_string(),
        Some(p) => format!(
            "raw={:?} cursor={} segs={:?}",
            p.raw,
            p.cursor,
            p.segments.iter().map(|s| &s.display).collect::<Vec<_>>()
        ),
    };
    let page: Vec<&str> = out.page.iter().map(|c| c.text.as_str()).collect();
    let effects: Vec<String> = out
        .effects
        .iter()
        .map(|e| match e {
            engine_core::types::Effect::Commit { text, .. } => format!("Commit({text:?})"),
            engine_core::types::Effect::Persist(b) => {
                let texts: Vec<&str> = b.entries().iter().map(|x| x.text.as_str()).collect();
                format!("Persist({texts:?})")
            }
            engine_core::types::Effect::Beep => "Beep".to_string(),
            _ => "?".to_string(),
        })
        .collect();
    format!(
        "preedit={pre} selected={} page=[{}] info=({},{},prev={},next={}) effects=[{}] error={:?}",
        out.selected,
        page.join("|"),
        out.page_info.index,
        out.page_info.size,
        out.page_info.has_prev,
        out.page_info.has_next,
        effects.join(","),
        out.error
    )
}

/// 在给定 Workspace 上执行一条已解析脚本。
pub fn run_script(ws: &Workspace, script: &Script) -> ScriptReport {
    let mut report = ScriptReport {
        id: script.id.clone(),
        file: script.path.display().to_string(),
        passed: false,
        steps: 0,
        commit_total: 0,
        commit_ok: 0,
        error: None,
    };
    let opts = match parse_options(&script.options) {
        Ok(o) => o,
        Err(e) => {
            report.error = Some(format!("{}：头部 options 非法：{e}", script.path.display()));
            return report;
        }
    };
    let user = if script.user.trim() == "clean" || script.user.trim().is_empty() {
        None
    } else if let Some(name) = script.user.trim().strip_prefix("fixture:") {
        match load_fixture(&script.path, name) {
            Ok(u) => Some(u),
            Err(e) => {
                report.error = Some(format!("{}：{e}", script.path.display()));
                return report;
            }
        }
    } else if let Some(name) = script.user.trim().strip_prefix("tsv:") {
        // 完整用户层 TSV（v1，与 `UserOverlay::export_tsv` 互逆）：含 word/pin/erase/phrase。
        match read_aux_file(&script.path, name, "user: tsv:") {
            Ok((_, text)) => {
                let overlay = UserOverlay::new();
                match overlay.import_tsv(&text) {
                    Ok(_) => Some(overlay),
                    Err(e) => {
                        report.error =
                            Some(format!("{}：导入用户层 TSV 失败：{e}", script.path.display()));
                        return report;
                    }
                }
            }
            Err(e) => {
                report.error = Some(format!("{}：{e}", script.path.display()));
                return report;
            }
        }
    } else {
        report.error = Some(format!(
            "{}：未知 user 头 {:?}",
            script.path.display(),
            script.user
        ));
        return report;
    };
    let mut session = match Session::new(ws, SchemaId::new(&script.schema), opts, user) {
        Ok(s) => s,
        Err(e) => {
            report.error = Some(format!("{}：创建会话失败：{e}", script.path.display()));
            return report;
        }
    };
    let mut last = StepOutput::idle();
    let mut pending: VecDeque<String> = VecDeque::new();
    macro_rules! fail {
        ($report:expr, $line_no:expr, $raw:expr, $msg:expr $(,)?) => {{
            $report.error = Some(format!(
                "{}:{}：{}
  {}
  最近输出：{}",
                script.path.display(),
                $line_no,
                $raw,
                $msg,
                summarize(&last)
            ));
            return $report;
        }};
    }
    for line in &script.lines {
        report.steps += 1;
        let mut action_ran = true;
        match &line.op {
            Op::Text(s) => {
                for ch in s.chars() {
                    let a: Arc<str> = Arc::from(ch.to_string().as_str());
                    last = session.step(Event::Text(a));
                    report.steps += 1;
                }
                report.steps -= 1;
            }
            Op::Backspace => last = session.step(Event::Backspace),
            Op::DeleteForward => last = session.step(Event::DeleteForward),
            Op::Select(i) => last = session.step(Event::Select { index: *i }),
            Op::Page(d) => last = session.step(Event::Page { delta: *d }),
            Op::Move(d, unit) => {
                last = session.step(Event::MoveCursor {
                    delta: *d,
                    unit: *unit,
                })
            }
            Op::Commit => last = session.step(Event::Commit),
            Op::Cancel => last = session.step(Event::Cancel),
            Op::CommitRaw => last = session.step(Event::CommitRaw),
            Op::Opt(pairs) => {
                for (k, v) in pairs {
                    match parse_change(k, v) {
                        Ok(ch) => last = session.set_option(ch),
                        Err(e) => {
                            fail!(report, line.no, &line.raw, format!("选项非法：{e}"));
                        }
                    }
                }
            }
            Op::Ctx(spec) => match parse_ctx(spec) {
                Ok(ctx) => {
                    session.set_context(ctx);
                    // 用零翻页让会话按新上下文重算并刷新 last（不改组字、不产生效果）
                    last = session.step(Event::Page { delta: 0 });
                }
                Err(e) => {
                    fail!(report, line.no, &line.raw, format!("CTX 非法：{e}"));
                }
            },
            Op::AssertPage(expect) => {
                action_ran = false;
                let got: Vec<String> = last.page.iter().map(|c| c.text.clone()).collect();
                let ok = match expect {
                    None => got.is_empty(),
                    Some(e) => &got == e,
                };
                if !ok {
                    let exp = match expect {
                        None => "-".to_string(),
                        Some(e) => e.join("|"),
                    };
                    fail!(report,
                        line.no,
                        &line.raw,
                        format!("期望页面 [{}]，实际 [{}]", exp, got.join("|")),
                    );
                }
            }
            Op::AssertSelected(i) => {
                action_ran = false;
                if last.selected != *i {
                    fail!(report,
                        line.no,
                        &line.raw,
                        format!("期望 selected={}，实际 {}", i, last.selected),
                    );
                }
            }
            Op::AssertIdle => {
                action_ran = false;
                if last.preedit.is_some() || session.is_composing() {
                    fail!(report,
                        line.no,
                        &line.raw,
                        "期望空闲（preedit=None 且无组字）".to_string(),
                    );
                }
            }
            Op::AssertComposing => {
                action_ran = false;
                if last.preedit.is_none() || !session.is_composing() {
                    fail!(report,
                        line.no,
                        &line.raw,
                        "期望仍在组字（preedit 非空）".to_string(),
                    );
                }
            }
            Op::AssertPreedit(expected) => {
                action_ran = false;
                let got = last.preedit.as_ref().map(|p| p.raw.clone());
                if got.as_deref() != Some(expected.as_str()) {
                    fail!(report,
                        line.no,
                        &line.raw,
                        format!("期望 preedit.raw={expected:?}，实际 {got:?}"),
                    );
                }
            }
            Op::AssertCursor(expected) => {
                action_ran = false;
                let got = last.preedit.as_ref().map(|p| p.cursor);
                if got != Some(*expected) {
                    fail!(report,
                        line.no,
                        &line.raw,
                        format!("期望 preedit.cursor={expected}，实际 {got:?}"),
                    );
                }
            }
            Op::AssertEffects(spec) => {
                action_ran = false;
                let mut expected: Vec<&'static str> = Vec::new();
                for part in spec.split('+') {
                    let s = part.trim();
                    match s {
                        "" | "none" => {}
                        "commit" => expected.push("commit"),
                        "persist" => expected.push("persist"),
                        "beep" => expected.push("beep"),
                        other => fail!(
                            report,
                            line.no,
                            &line.raw,
                            format!("未知 effects 类型：{other}"),
                        ),
                    }
                }
                expected.sort_unstable();
                expected.dedup();
                let got = effect_kinds(&last);
                if got != expected {
                    fail!(report,
                        line.no,
                        &line.raw,
                        format!("期望 effects={:?}，实际 {:?}", expected, got),
                    );
                }
            }
            Op::ExpectCommit(expected) => {
                action_ran = false;
                report.commit_total += 1;
                match pending.pop_front() {
                    None => {
                        fail!(report,
                            line.no,
                            &line.raw,
                            format!("期望 Commit({expected:?})，但最近动作没有产生 Commit 效果"),
                        );
                    }
                    Some(got) => {
                        // EXPECT_COMMIT 支持转义 \n \t \r \\（多行短语正文等）
                        let want = unescape_commit(expected);
                        if got != want {
                            fail!(report,
                                line.no,
                                &line.raw,
                                format!("期望 Commit({want:?})，实际 Commit({got:?})"),
                            );
                        }
                        report.commit_ok += 1;
                    }
                }
            }
            Op::Pin(i) => last = session.pin_candidate(*i),
            Op::Erase(i) => last = session.erase_candidate(*i),
            Op::Phrase(code, text) => match session.add_phrase(code, text) {
                Ok(_) => last = session.step(Event::Page { delta: 0 }),
                Err(e) => {
                    fail!(report, line.no, &line.raw, format!("PHRASE 添加失败：{e}"));
                }
            },
            Op::Clear(target) => last = session.clear_user(*target),
            Op::Import(name) => match read_aux_file(&script.path, name, "IMPORT") {
                Ok((_, text)) => match session.import_user_tsv(&text) {
                    Ok(_) => last = session.step(Event::Page { delta: 0 }),
                    Err(e) => {
                        fail!(report, line.no, &line.raw, format!("IMPORT 失败：{e}"));
                    }
                },
                Err(e) => {
                    fail!(report, line.no, &line.raw, e);
                }
            },
            Op::AssertExport(name) => {
                action_ran = false;
                let want = match read_aux_file(&script.path, name, "ASSERT_EXPORT") {
                    Ok((_, text)) => text,
                    Err(e) => {
                        fail!(report, line.no, &line.raw, e);
                    }
                };
                let got = session.export_user_tsv();
                if got != want {
                    fail!(
                        report,
                        line.no,
                        &line.raw,
                        format!(
                            "用户层导出与 {name} 不一致：期望 {} 字节，实际 {} 字节\n  期望前 120 字：{:?}\n  实际前 120 字：{:?}",
                            want.len(),
                            got.len(),
                            want.chars().take(120).collect::<String>(),
                            got.chars().take(120).collect::<String>(),
                        ),
                    );
                }
            }
        }
        if action_ran {
            if !pending.is_empty() {
                fail!(report,
                    line.no,
                    &line.raw,
                    format!("上一个动作还有未断言的 Commit：{pending:?}"),
                );
            }
            for e in &last.effects {
                if let engine_core::types::Effect::Commit { text, .. } = e {
                    pending.push_back(text.clone());
                }
            }
            if let Some(err) = &last.error {
                fail!(report,
                    line.no,
                    &line.raw,
                    format!("步骤返回 error：{err}"),
                );
            }
        }
    }
    if !pending.is_empty() {
        let msg = format!("脚本结束仍有未断言的 Commit：{pending:?}");
        report.error = Some(format!("{}：{msg}", script.path.display()));
        return report;
    }
    report.passed = true;
    report
}

/// 执行目录下全部 `*.zscript`（排序保证顺序稳定）。
pub fn run_script_dir(ws: &Workspace, dir: &Path) -> Result<Vec<ScriptReport>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("读目录 {} 失败：{e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("读目录 {} 项失败：{e}", dir.display()))?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("zscript") {
            paths.push(path);
        }
    }
    paths.sort();
    let mut reports = Vec::new();
    for path in paths {
        let script = parse_script(&path).map_err(|e| e)?;
        reports.push(run_script(ws, &script));
    }
    Ok(reports)
}
