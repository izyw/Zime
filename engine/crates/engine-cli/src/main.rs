//! 参考宿主：交互打字与批量回放（api-v0 §9）。
//!
//! ```
//! engine-cli --data <dir> [--schema pinyin.full] [--options ...] [--user <user.tsv>]   # 交互
//! engine-cli batch --data <dir> --cases <query.tsv|query.jsonl|script.zscript> --out <out.jsonl> [--max-page 8] [--user <user.tsv>]
//! ```

use std::fs::File;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use engine_core::types::{
    Candidate, CandidateKind, CandidateSource, Effect, Event, ExternalContext, FuzzyMask,
    MoveUnit, OptionChange, PunctContext, SchemaId, SessionOptions, StepOutput, WorkspaceOptions,
};
use engine_core::{Session, UserClear, UserOverlay, Workspace};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("engine-cli {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        return ExitCode::SUCCESS;
    }
    let r = if args.first().map(|s| s.as_str()) == Some("batch") {
        cmd_batch(&args[1..])
    } else {
        cmd_interactive(&args)
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("engine-cli: {e}");
            ExitCode::from(1)
        }
    }
}

fn print_usage() {
    println!(
        "engine-cli {}\n\
         交互：engine-cli --data <dir> [--schema pinyin.full] [--options key=val;...] [--user <user.tsv>]\n\
         批处理：engine-cli batch --data <dir> --cases <query.tsv|query.jsonl|script.zscript|脚本目录> --out <jsonl> [--max-page 8] [--user <user.tsv>]\n\
         （--user 载入用户层快照 user.tsv：已学词/置顶/删除/短语与宿主一致参与候选生成）\n\
         （.jsonl 每行一个查询对象；.zscript 或脚本目录按会话脚本回放并逐条断言）\n\
         交互指令：t <文本> 输入；b 退格；d 删除后一项；s <i> 选第 i 项；p <±n> 翻页；\n\
                    c 提交；esc 取消；raw 原样提交；opt key=val;... 选项热更新；q 退出。",
        env!("CARGO_PKG_VERSION")
    );
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

/// 可选 `--user <user.tsv>`：导入用户层快照（kind=word/pin/erase/phrase），
/// 让 CLI 复现宿主带入用户层后的候选流；未传时等同空用户层。

/// 打开数据工作区：支持 `--extra-data <dir>` 可重复分层与 `--allow-missing-ext` 轻量包。
fn open_workspace(args: &[String]) -> Result<Workspace, String> {
    let data = flag(args, "--data").ok_or("缺少 --data <dir>")?;
    let mut extra_dirs = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--extra-data" {
            let v = args.get(i + 1).ok_or("--extra-data 缺少目录")?;
            extra_dirs.push(PathBuf::from(v));
            i += 2;
        } else {
            i += 1;
        }
    }
    let allow_missing_ext = args.iter().any(|a| a == "--allow-missing-ext");
    Workspace::open_with(
        Path::new(data),
        WorkspaceOptions { extra_dirs, allow_missing_ext, ..WorkspaceOptions::default() },
    )
    .map_err(|e| format!("打开数据失败：{e}"))
}

fn load_user_arg(args: &[String]) -> Result<Option<UserOverlay>, String> {
    let Some(path) = flag(args, "--user") else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取用户层 {path} 失败：{e}"))?;
    let overlay = UserOverlay::new();
    overlay
        .import_tsv(&text)
        .map_err(|e| format!("导入用户层 {path} 失败：{e}"))?;
    Ok(Some(overlay))
}

// ---------------------------------------------------------------------------
// 选项解析
// ---------------------------------------------------------------------------

fn apply_option(opts: &mut SessionOptions, key: &str, val: &str) -> Result<(), String> {
    let k = key.trim();
    let v = val.trim();
    let bool_of = |s: &str| -> Result<bool, String> {
        match s {
            "1" | "true" | "on" | "yes" => Ok(true),
            "0" | "false" | "off" | "no" => Ok(false),
            other => Err(format!("非法布尔值：{other}")),
        }
    };
    match k {
        "page" | "page_size" => {
            let n: u16 = v.parse().map_err(|_| format!("非法页码数：{v}"))?;
            if !(SessionOptions::MIN_PAGE_SIZE..=SessionOptions::MAX_PAGE_SIZE).contains(&n) {
                return Err(format!("page={n} 超出 1..=10"));
            }
            opts.page_size = n;
        }
        "fuzzy" => {
            opts.fuzzy = if v.is_empty() || v == "none" || v == "0" {
                FuzzyMask::NONE
            } else {
                FuzzyMask::parse(v)?
            };
        }
        "traditional" => opts.traditional = bool_of(v)?,
        "emoji" => opts.emoji = bool_of(v)?,
        "abbrev" => opts.abbrev = bool_of(v)?,
        "correction" => opts.correction = bool_of(v)?,
        "learn" => opts.learn = bool_of(v)?,
        "show_raw" | "showraw" => opts.show_raw = bool_of(v)?,
        "nbest" | "nbest_full" => {
            let n: u8 = v.parse().map_err(|_| format!("非法 nbest 值：{v}"))?;
            if !(SessionOptions::MIN_NBEST_FULL..=SessionOptions::MAX_NBEST_FULL).contains(&n) {
                return Err(format!("nbest={n} 超出 1..=64"));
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

fn parse_options_full(spec: &str) -> Result<(SessionOptions, ExternalContext), String> {
    let mut opts = SessionOptions::default();
    let mut ctx = ExternalContext::default();
    let s = spec.trim();
    if s.is_empty() || s == "default" {
        return Ok((opts, ctx));
    }
    for part in s.split(';') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let (k, v) = p
            .split_once('=')
            .ok_or_else(|| format!("选项项缺少 '='：{p}"))?;
        if !apply_ctx_option(&mut ctx, k, v)? {
            apply_option(&mut opts, k, v)?;
        }
    }
    Ok((opts, ctx))
}

/// 上下文类选项（`now=YYYY-MM-DDTHH:MM[:SS]`、`tz=±HH:MM|Z`）；命中返回 Ok(true)。
fn apply_ctx_option(ctx: &mut ExternalContext, key: &str, val: &str) -> Result<bool, String> {
    match key.trim() {
        "now" => {
            ctx.now = Some(engine_core::date::parse_datetime(val.trim())?);
            Ok(true)
        }
        "tz" => {
            ctx.utc_offset_minutes = engine_core::date::parse_tz(val.trim())?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn change_from(key: &str, val: &str, opts: &SessionOptions) -> Result<OptionChange, String> {
    let k = key.trim();
    let v = val.trim();
    let b = |s: &str| -> Result<bool, String> {
        match s {
            "1" | "true" | "on" => Ok(true),
            "0" | "false" | "off" => Ok(false),
            other => Err(format!("非法布尔值：{other}")),
        }
    };
    Ok(match k {
        "page" | "page_size" => {
            let n: u16 = v.parse().map_err(|_| format!("非法页码数：{v}"))?;
            OptionChange::PageSize(n)
        }
        "fuzzy" => {
            let m = if v.is_empty() || v == "none" || v == "0" {
                FuzzyMask::NONE
            } else {
                FuzzyMask::parse(v)?
            };
            OptionChange::Fuzzy(m)
        }
        "traditional" => OptionChange::Traditional(b(v)?),
        "emoji" => OptionChange::Emoji(b(v)?),
        "abbrev" => OptionChange::Abbrev(b(v)?),
        "correction" => OptionChange::Correction(b(v)?),
        "learn" => OptionChange::Learn(b(v)?),
        "show_raw" | "showraw" => OptionChange::ShowRaw(b(v)?),
        "nbest" | "nbest_full" => {
            let n: u8 = v.parse().map_err(|_| format!("非法 nbest 值：{v}"))?;
            OptionChange::NbestFull(n)
        }
        "beam" | "beam_width" => {
            let w: u8 = v.parse().map_err(|_| format!("非法 beam 值：{v}"))?;
            OptionChange::BeamWidth(w)
        }
        other => {
            let _ = opts;
            return Err(format!("未知选项：{other}"));
        }
    })
}

// ---------------------------------------------------------------------------
// 交互
// ---------------------------------------------------------------------------

fn source_str(s: CandidateSource) -> &'static str {
    match s {
        CandidateSource::Dictionary => "dict",
        CandidateSource::UserPhrase => "uphrase",
        CandidateSource::UserLearned => "ulearn",
        CandidateSource::BuiltinPhrase => "phrase",
        CandidateSource::EnglishLexicon => "english",
        CandidateSource::DateRule => "date",
        CandidateSource::ToolRule => "tool",
        CandidateSource::SymbolTable => "symbol",
        CandidateSource::EmojiTable => "emoji",
        _ => "other",
    }
}

fn kind_str(k: CandidateKind) -> &'static str {
    match k {
        CandidateKind::Word => "word",
        CandidateKind::SingleChar => "single",
        CandidateKind::Phrase => "phrase",
        CandidateKind::English => "english",
        CandidateKind::Symbol => "symbol",
        CandidateKind::Emoji => "emoji",
        CandidateKind::Date => "date",
        CandidateKind::Number => "number",
        _ => "other",
    }
}

fn print_output(out: &StepOutput) {
    match &out.preedit {
        None => println!("  [idle]"),
        Some(p) => {
            let segs: Vec<String> = p
                .segments
                .iter()
                .map(|s| format!("{}({}..{})", s.display, s.span.start, s.span.end))
                .collect();
            println!(
                "  preedit={} cursor={} segments=[{}]",
                p.raw,
                p.cursor,
                segs.join(" ")
            );
        }
    }
    println!(
        "  page {} size {} prev={} next={} selected={}",
        out.page_info.index,
        out.page_info.size,
        out.page_info.has_prev,
        out.page_info.has_next,
        out.selected
    );
    for (i, c) in out.page.iter().enumerate() {
        println!(
            "  {}{} {}  [{} {} span={}..{} score={}]",
            if i == out.selected as usize { "*" } else { " " },
            i,
            c.text,
            source_str(c.source),
            kind_str(c.kind),
            c.span.start,
            c.span.end,
            c.score.0
        );
    }
    for e in &out.effects {
        match e {
            Effect::Commit { text, origin } => println!("  effect: Commit({text:?}, {origin:?})"),
            Effect::Persist(b) => {
                let items: Vec<String> = b
                    .entries()
                    .iter()
                    .map(|x| format!("{}:{:?}#{}", x.text, x.syllables, x.weight))
                    .collect();
                println!("  effect: Persist([{}])", items.join(", "));
            }
            Effect::Beep => println!("  effect: Beep"),
            _ => println!("  effect: ?"),
        }
    }
    if let Some(err) = &out.error {
        println!("  error: {err}");
    }
}

fn cmd_interactive(args: &[String]) -> Result<(), String> {
    let schema = flag(args, "--schema").unwrap_or("pinyin.full");
    let (opts, ctx) = match flag(args, "--options") {
        Some(s) => parse_options_full(s)?,
        None => (SessionOptions::default(), ExternalContext::default()),
    };
    let ws = open_workspace(args)?;
    let user = load_user_arg(args)?;
    let mut session = Session::new(&ws, SchemaId::new(schema), opts, user)
        .map_err(|e| format!("创建会话失败：{e}"))?;
    session.set_context(ctx);
    println!("{}（输入 help 查看指令）", session.schema_id());
    let stdin = std::io::stdin();
    let mut line = String::new();
    loop {
        print!("> ");
        std::io::stdout().flush().ok();
        line.clear();
        let n = stdin
            .lock()
            .read_line(&mut line)
            .map_err(|e| format!("读取输入失败：{e}"))?;
        if n == 0 {
            break;
        }
        let l = line.trim_end_matches(['\r', '\n']);
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        let (cmd, rest) = match t.split_once(' ') {
            Some((a, b)) => (a, b.trim()),
            None => (t, ""),
        };
        match cmd {
            "q" | "quit" | "exit" => break,
            "help" | "?" => println!(
                "t <文本> 输入；b 退格；d 删除后一项；s <i> 选第 i 项；p <±n> 翻页；c 提交；\n\
                 esc 取消；raw 原样提交；m <±n> c|s 移动光标；opt key=val;... 选项热更新；\n\
                 pin <i> 置顶/取消置顶第 i 项；erase <i> 删除第 i 项；phrase <code> <text> 加短语；\n\
                 clear learned|pinned|erased|phrases|all；user list|export <file>|import <file>；q 退出。"
            ),
            "t" | "type" => {
                for ch in rest.chars() {
                    let s: Arc<str> = Arc::from(ch.to_string().as_str());
                    let out = session.step(Event::Text(s));
                    print_output(&out);
                }
            }
            "b" | "backspace" => {
                let out = session.step(Event::Backspace);
                print_output(&out);
            }
            "d" | "del" => {
                let out = session.step(Event::DeleteForward);
                print_output(&out);
            }
            "s" | "select" => {
                let i: u16 = rest.parse().map_err(|_| format!("非法下标：{rest}"))?;
                let out = session.step(Event::Select { index: i });
                print_output(&out);
            }
            "p" | "page" => {
                let d: i32 = rest.parse().map_err(|_| format!("非法翻页量：{rest}"))?;
                let out = session.step(Event::Page { delta: d });
                print_output(&out);
            }
            "c" | "commit" => {
                let out = session.step(Event::Commit);
                print_output(&out);
            }
            "esc" | "cancel" => {
                let out = session.step(Event::Cancel);
                print_output(&out);
            }
            "raw" => {
                let out = session.step(Event::CommitRaw);
                print_output(&out);
            }
            "m" | "move" => {
                let mut it = rest.split_whitespace();
                let d: i32 = it
                    .next()
                    .ok_or("用法：m <±n> c|s")?
                    .parse()
                    .map_err(|_| "非法位移")?;
                let unit = match it.next().unwrap_or("c") {
                    "c" | "char" => MoveUnit::ByChar,
                    "s" | "syllable" => MoveUnit::BySyllable,
                    other => return Err(format!("未知移动单位：{other}")),
                };
                let out = session.step(Event::MoveCursor { delta: d, unit });
                print_output(&out);
            }
            "opt" => {
                for part in rest.split(';') {
                    let p = part.trim();
                    if p.is_empty() {
                        continue;
                    }
                    let (k, v) = p.split_once('=').ok_or_else(|| format!("选项项缺少 '='：{p}"))?;
                    let mut ctx = *session.context();
                    if apply_ctx_option(&mut ctx, k, v)? {
                        session.set_context(ctx);
                        let out = session.step(Event::Page { delta: 0 });
                        print_output(&out);
                    } else {
                        let ch = change_from(k, v, session.options())?;
                        let out = session.set_option(ch);
                        print_output(&out);
                    }
                }
            }
            "reset" => {
                session.reset();
                println!("  [reset]");
            }
            "pin" => {
                let i: u16 = rest.parse().map_err(|_| format!("非法下标：{rest}"))?;
                let out = session.pin_candidate(i);
                print_output(&out);
            }
            "erase" => {
                let i: u16 = rest.parse().map_err(|_| format!("非法下标：{rest}"))?;
                let out = session.erase_candidate(i);
                print_output(&out);
            }
            "phrase" => {
                let (code, text) = rest
                    .split_once(char::is_whitespace)
                    .ok_or("用法：phrase <code> <text>")?;
                match session.add_phrase(code.trim(), text.trim()) {
                    Ok(added) => {
                        println!("  短语{}（{}）", if added { "已添加" } else { "已存在" }, code.trim());
                        let out = session.step(Event::Page { delta: 0 });
                        print_output(&out);
                    }
                    Err(e) => println!("  短语添加失败：{e}"),
                }
            }
            "clear" => {
                let target = match rest {
                    "learned" | "learn" => UserClear::Learned,
                    "pinned" | "pins" => UserClear::Pinned,
                    "erased" | "erase" => UserClear::Erased,
                    "phrases" | "phrase" => UserClear::Phrases,
                    "all" => UserClear::All,
                    other => return Err(format!("未知清空目标：{other}")),
                };
                let out = session.clear_user(target);
                print_output(&out);
            }
            "user" => {
                let mut it = rest.split_whitespace();
                match it.next().unwrap_or("list") {
                    "list" => {
                        print!("{}", session.export_user_tsv());
                    }
                    "export" => {
                        let file = it.next().ok_or("用法：user export <file>")?;
                        std::fs::write(file, session.export_user_tsv())
                            .map_err(|e| format!("写 {file} 失败：{e}"))?;
                        println!("  已导出用户层 TSV 到 {file}");
                    }
                    "import" => {
                        let file = it.next().ok_or("用法：user import <file>")?;
                        let text = std::fs::read_to_string(file)
                            .map_err(|e| format!("读 {file} 失败：{e}"))?;
                        match session.import_user_tsv(&text) {
                            Ok(r) => {
                                println!(
                                    "  已导入：word {} / pin {} / erase {} / phrase {}（跳过 {}）",
                                    r.words, r.pins, r.erased, r.phrases, r.skipped
                                );
                                let out = session.step(Event::Page { delta: 0 });
                                print_output(&out);
                            }
                            Err(e) => println!("  导入失败：{e}"),
                        }
                    }
                    other => println!("未知 user 子命令：{other}（list|export|import）"),
                }
            }
            other => println!("未知指令：{other}（输入 help 查看）"),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// batch
// ---------------------------------------------------------------------------

struct QueryCase {
    id: String,
    cat: String,
    schema: String,
    options: String,
    input: String,
    expect: Vec<String>,
    require: String,
    /// 可选第 8 列（TSV 脚标 8）：上下文感知重排用的前文；其他用例为空。
    context: String,
}

fn parse_cases(path: &Path) -> Result<Vec<QueryCase>, String> {
    let file = File::open(path).map_err(|e| format!("打开 {} 失败：{e}", path.display()))?;
    let reader = std::io::BufReader::new(file);
    let mut cases = Vec::new();
    for (ln, line) in reader.lines().enumerate() {
        let line = line.map_err(|e| format!("读取用例第 {} 行失败：{e}", ln + 1))?;
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 7 {
            return Err(format!("用例第 {} 行字段不足（{} 个）", ln + 1, fields.len()));
        }
        if fields[0] == "id" {
            continue; // 表头
        }
        let expect = if fields[5].is_empty() {
            Vec::new()
        } else {
            fields[5].split('|').map(|s| s.to_string()).collect()
        };
        cases.push(QueryCase {
            id: fields[0].to_string(),
            cat: fields[1].to_string(),
            schema: fields[2].to_string(),
            options: fields[3].to_string(),
            input: fields[4].to_string(),
            expect,
            require: if fields[6].is_empty() {
                "top7".to_string()
            } else {
                fields[6].to_string()
            },
            context: fields.get(8).map(|s| s.to_string()).unwrap_or_default(),
        });
    }
    Ok(cases)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn json_str(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

/// C16 标点查询的选项：`ascii_punct=0|1`、`full_shape=0|1`（其余选项不支持）。
fn parse_punct_options(spec: &str) -> Result<(bool, bool), String> {
    let mut ascii_punct = false;
    let mut full_shape = false;
    let s = spec.trim();
    if s.is_empty() || s == "default" {
        return Ok((ascii_punct, full_shape));
    }
    let bool_of = |v: &str| -> Result<bool, String> {
        match v.trim() {
            "1" | "true" | "on" | "yes" => Ok(true),
            "0" | "false" | "off" | "no" => Ok(false),
            other => Err(format!("非法布尔值：{other}")),
        }
    };
    for part in s.split(';') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let (k, v) = p
            .split_once('=')
            .ok_or_else(|| format!("选项项缺少 '='：{p}"))?;
        match k.trim() {
            "ascii_punct" => ascii_punct = bool_of(v)?,
            "full_shape" => full_shape = bool_of(v)?,
            other => return Err(format!("C16 不支持选项 {other}")),
        }
    }
    Ok((ascii_punct, full_shape))
}

fn feed_text(session: &mut Session, text: &str) -> StepOutput {
    let mut last = StepOutput::idle();
    for ch in text.chars() {
        let s: Arc<str> = Arc::from(ch.to_string().as_str());
        last = session.step(Event::Text(s));
    }
    last
}

fn candidate_json(c: &Candidate) -> String {
    let comment = match &c.comment {
        Some(s) => json_str(s),
        None => "null".to_string(),
    };
    format!(
        "{{\"text\":{},\"comment\":{},\"source\":{},\"kind\":{},\"span\":[{},{}],\"score\":{}}}",
        json_str(&c.text),
        comment,
        json_str(source_str(c.source)),
        json_str(kind_str(c.kind)),
        c.span.start,
        c.span.end,
        c.score.0
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CasesKind {
    Tsv,
    Jsonl,
    Scripts,
}

fn detect_cases_kind(path: &Path) -> Result<CasesKind, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("无法访问 {}：{e}", path.display()))?;
    if meta.is_dir() {
        return Ok(CasesKind::Scripts);
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jsonl" | "ndjson" => Ok(CasesKind::Jsonl),
        "zscript" => Ok(CasesKind::Scripts),
        "tsv" => Ok(CasesKind::Tsv),
        _ => {
            // 未知扩展名：按首个非空非注释行猜 JSON（`{`/`[`）还是 TSV
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("读 {} 失败：{e}", path.display()))?;
            let first = text
                .lines()
                .map(|l| l.trim_start_matches('\u{feff}').trim())
                .find(|l| !l.is_empty() && !l.starts_with('#'));
            match first {
                Some(l) if l.starts_with('{') || l.starts_with('[') => Ok(CasesKind::Jsonl),
                _ => Ok(CasesKind::Tsv),
            }
        }
    }
}

fn jsonl_case_from_value(v: &serde_json::Value, idx: usize) -> Result<QueryCase, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| format!("第 {} 条不是 JSON 对象", idx + 1))?;
    let get_str = |k: &str| -> Result<Option<String>, String> {
        match obj.get(k) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("第 {} 条字段 {k} 必须是字符串", idx + 1)),
        }
    };
    let id = get_str("id")?
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("q-{}", idx + 1));
    let cat = get_str("cat")?.unwrap_or_default();
    let schema = get_str("schema")?
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "pinyin.full".to_string());
    let options = get_str("options")?.unwrap_or_default();
    let input = get_str("input")?.ok_or_else(|| format!("第 {} 条缺少 input", idx + 1))?;
    let expect = match obj.get("expect") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(serde_json::Value::String(s)) => {
            if s.is_empty() {
                Vec::new()
            } else {
                s.split('|').map(|x| x.to_string()).collect()
            }
        }
        Some(serde_json::Value::Array(a)) => {
            let mut out = Vec::with_capacity(a.len());
            for it in a {
                let s = it
                    .as_str()
                    .ok_or_else(|| format!("第 {} 条 expect 元素必须是字符串", idx + 1))?;
                out.push(s.to_string());
            }
            out
        }
        Some(_) => return Err(format!("第 {} 条 expect 必须是字符串或字符串数组", idx + 1)),
    };
    let require = get_str("require")?
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "top7".to_string());
    let context = get_str("context")?.unwrap_or_default();
    Ok(QueryCase {
        id,
        cat,
        schema,
        options,
        input,
        expect,
        require,
        context,
    })
}

/// 解析 JSONL 查询用例（每行一个对象，或整个文件为一个 JSON 数组）。
/// 字段：`id`（缺省 `q-<n>`）、`cat`、`schema`（缺省 `pinyin.full`）、`options`、
/// `input`（必填）、`expect`（字符串 `a|b` 或字符串数组）、`require`（缺省 `top7`）；
/// 其它字段（如回放的 `texts`/`candidates`）忽略，可直接作为输出 JSONL 回灌。
fn parse_cases_jsonl_text(text: &str) -> Result<Vec<QueryCase>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let trimmed = text.trim_start();
    let mut cases = Vec::new();
    if trimmed.starts_with('[') {
        let arr: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("JSON 数组解析失败：{e}"))?;
        let items = arr.as_array().ok_or("顶层 JSON 不是数组")?;
        for (i, v) in items.iter().enumerate() {
            cases.push(jsonl_case_from_value(v, i)?);
        }
        return Ok(cases);
    }
    for (ln, raw) in text.lines().enumerate() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let v: serde_json::Value =
            serde_json::from_str(l).map_err(|e| format!("JSONL 第 {} 行解析失败：{e}", ln + 1))?;
        cases.push(jsonl_case_from_value(&v, cases.len())?);
    }
    Ok(cases)
}

fn parse_cases_jsonl(path: &Path) -> Result<Vec<QueryCase>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("读 {} 失败：{e}", path.display()))?;
    parse_cases_jsonl_text(&text).map_err(|e| format!("{}：{e}", path.display()))
}

fn script_report_json(
    script: &engine_testkit::script::Script,
    rep: &engine_testkit::script::ScriptReport,
) -> String {
    let err_json = match &rep.error {
        Some(e) => json_str(e),
        None => "null".to_string(),
    };
    format!(
        "{{\"kind\":\"script\",\"id\":{},\"file\":{},\"schema\":{},\"options\":{},\"user\":{},\"passed\":{},\"steps\":{},\"commit_total\":{},\"commit_ok\":{},\"error\":{}}}",
        json_str(&rep.id),
        json_str(&rep.file),
        json_str(&script.schema),
        json_str(&script.options),
        json_str(&script.user),
        rep.passed,
        rep.steps,
        rep.commit_total,
        rep.commit_ok,
        err_json
    )
}

/// `.zscript` 播放模式：按会话脚本执行并逐条断言（复用 `engine-testkit::script`），
/// 每个脚本输出一行 JSONL 结果；有失败脚本时返回错误（退出码 1）。
fn batch_scripts(ws: &Workspace, path: &Path, out_path: &str) -> Result<(), String> {
    let files: Vec<std::path::PathBuf> = if path.is_dir() {
        let mut v: Vec<std::path::PathBuf> = std::fs::read_dir(path)
            .map_err(|e| format!("读目录 {} 失败：{e}", path.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.eq_ignore_ascii_case("zscript"))
                        .unwrap_or(false)
            })
            .collect();
        v.sort();
        v
    } else {
        vec![path.to_path_buf()]
    };
    if files.is_empty() {
        return Err(format!("{} 下没有 .zscript 脚本", path.display()));
    }
    let out_file = File::create(out_path).map_err(|e| format!("创建 {out_path} 失败：{e}"))?;
    let mut w = BufWriter::new(out_file);
    let mut pass = 0usize;
    let mut fail = 0usize;
    for f in &files {
        match engine_testkit::script::parse_script(f) {
            Ok(script) => {
                let rep = engine_testkit::script::run_script(ws, &script);
                if rep.passed {
                    pass += 1;
                } else {
                    fail += 1;
                }
                writeln!(w, "{}", script_report_json(&script, &rep))
                    .map_err(|e| format!("写入输出失败：{e}"))?;
            }
            Err(e) => {
                fail += 1;
                let id = f
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("script");
                let rec = format!(
                    "{{\"kind\":\"script\",\"id\":{},\"file\":{},\"schema\":null,\"options\":null,\"user\":null,\"passed\":false,\"steps\":0,\"commit_total\":0,\"commit_ok\":0,\"error\":{}}}",
                    json_str(id),
                    json_str(&f.display().to_string()),
                    json_str(&e)
                );
                writeln!(w, "{rec}").map_err(|e| format!("写入输出失败：{e}"))?;
            }
        }
    }
    w.flush().map_err(|e| format!("刷新输出失败：{e}"))?;
    println!(
        "batch 完成：脚本 {} 个（通过 {}，失败 {}），输出 {}",
        files.len(),
        pass,
        fail,
        out_path
    );
    if fail > 0 {
        return Err(format!("{fail} 个脚本未通过"));
    }
    Ok(())
}

fn cmd_batch(args: &[String]) -> Result<(), String> {
    let cases_path = flag(args, "--cases").ok_or("batch 需要 --cases <file>")?;
    let out_path = flag(args, "--out").ok_or("batch 需要 --out <jsonl>")?;
    let max_page: u32 = flag(args, "--max-page")
        .map(|s| s.parse::<u32>().map_err(|_| format!("非法 --max-page：{s}")))
        .transpose()?
        .unwrap_or(8);
    let case_path = Path::new(cases_path);
    let kind = detect_cases_kind(case_path)?;
    let ws = open_workspace(args)?;
    if kind == CasesKind::Scripts {
        return batch_scripts(&ws, case_path, out_path);
    }
    let cases = match kind {
        CasesKind::Jsonl => parse_cases_jsonl(case_path)?,
        _ => parse_cases(case_path)?,
    };
    let out_file = File::create(out_path).map_err(|e| format!("创建 {out_path} 失败：{e}"))?;
    let user = load_user_arg(args)?;
    let mut w = BufWriter::new(out_file);
    let mut ok = 0usize;
    let mut errs = 0usize;
    for q in &cases {
        // C16 标点：不经 Session，直接调 `punct()`；`texts` 为返回文本（None 则空），
        // candidates[0].comment 记 `caret=<n>` / `caret=null`（供生成器核对 caret）。
        if q.cat == "C16" {
            let (ascii_punct, full_shape) = match parse_punct_options(&q.options) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("{}：选项错误 {}", q.id, e);
                    errs += 1;
                    continue;
                }
            };
            let pctx = PunctContext {
                ascii_punct,
                full_shape,
            };
            let out = engine_core::punct(&ws, &SchemaId::new(&q.schema), &q.input, &pctx);
            let (texts_json, cands_json) = match &out {
                Some(o) => {
                    let caret = match o.caret {
                        Some(c) => format!("caret={c}"),
                        None => "caret=null".to_string(),
                    };
                    let cand = format!(
                        "{{\"text\":{},\"comment\":{},\"source\":\"punct\",\"kind\":\"symbol\",\"span\":[0,0],\"score\":0}}",
                        json_str(&o.text),
                        json_str(&caret)
                    );
                    (format!("[{}]", json_str(&o.text)), format!("[{}]", cand))
                }
                None => ("[]".to_string(), "[]".to_string()),
            };
            let expect_json: Vec<String> = q.expect.iter().map(|s| json_str(s)).collect();
            writeln!(
                w,
                "{{\"id\":{},\"cat\":{},\"schema\":{},\"options\":{},\"input\":{},\"expect\":[{}],\"require\":{},\"texts\":{},\"candidates\":{},\"select0\":null,\"error\":null}}",
                json_str(&q.id),
                json_str(&q.cat),
                json_str(&q.schema),
                json_str(&q.options),
                json_str(&q.input),
                expect_json.join(","),
                json_str(&q.require),
                texts_json,
                cands_json,
            )
            .map_err(|e| format!("写入输出失败：{e}"))?;
            ok += 1;
            continue;
        }
        let (opts, ctx) = match parse_options_full(&q.options) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("{}：选项错误 {}", q.id, e);
                errs += 1;
                continue;
            }
        };
        let schema_id = SchemaId::new(&q.schema);
        let mut session = match Session::new(&ws, schema_id, opts, user.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{}：创建会话失败 {}", q.id, e);
                errs += 1;
                continue;
            }
        };
        session.set_context(ctx);
        if !q.context.is_empty() {
            session.set_context_text(&q.context);
        }
        let mut last = feed_text(&mut session, &q.input);
        let mut texts: Vec<String> = Vec::new();
        let mut cands: Vec<String> = Vec::new();
        let mut pages: u32 = 0;
        let collect = |out: &StepOutput, texts: &mut Vec<String>, cands: &mut Vec<String>| {
            for c in &out.page {
                texts.push(json_str(&c.text));
                cands.push(candidate_json(c));
            }
        };
        // 首页
        collect(&last, &mut texts, &mut cands);
        pages += 1;
        let mut prev_index = last.page_info.index;
        while pages < max_page && last.page_info.has_next {
            last = session.step(Event::Page { delta: 1 });
            if last.page_info.index == prev_index {
                break;
            }
            prev_index = last.page_info.index;
            collect(&last, &mut texts, &mut cands);
            pages += 1;
        }
        // 选择结果：重放输入后 Select 0（独立会话，不影响上面的流快照）
        let select_result = (|| -> Option<String> {
            let mut s2 = Session::new(&ws, SchemaId::new(&q.schema), opts, user.clone()).ok()?;
            s2.set_context(ctx);
            let mut last2 = feed_text(&mut s2, &q.input);
            let sel = last2.page.first()?;
            let _ = sel;
            last2 = s2.step(Event::Select { index: 0 });
            let mut commits = Vec::new();
            let mut persists = 0usize;
            for e in &last2.effects {
                match e {
                    Effect::Commit { text, .. } => commits.push(json_str(text)),
                    Effect::Persist(_) => persists += 1,
                    _ => {}
                }
            }
            Some(format!(
                "{{\"commits\":[{}],\"persist\":{},\"idle\":{}}}",
                commits.join(","),
                persists,
                last2.preedit.is_none()
            ))
        })()
        .unwrap_or_else(|| "null".to_string());
        let expect_json: Vec<String> = q.expect.iter().map(|s| json_str(s)).collect();
        let err_json = match &last.error {
            Some(e) => json_str(&e.to_string()),
            None => "null".to_string(),
        };
        writeln!(
            w,
            "{{\"id\":{},\"cat\":{},\"schema\":{},\"options\":{},\"input\":{},\"expect\":[{}],\"require\":{},\"texts\":[{}],\"candidates\":[{}],\"select0\":{},\"error\":{}}}",
            json_str(&q.id),
            json_str(&q.cat),
            json_str(&q.schema),
            json_str(&q.options),
            json_str(&q.input),
            expect_json.join(","),
            json_str(&q.require),
            texts.join(","),
            cands.join(","),
            select_result,
            err_json
        )
        .map_err(|e| format!("写入输出失败：{e}"))?;
        ok += 1;
    }
    w.flush().map_err(|e| format!("刷新输出失败：{e}"))?;
    println!("batch 完成：{} 例（失败 {}），输出 {}", ok, errs, out_path);
    if errs > 0 {
        return Err(format!("{} 例处理失败", errs));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_jsonl_cases_defaults_and_expect() {
        let text = "# 注释\n{\"id\":\"j1\",\"input\":\"nihao\",\"expect\":[\"你好\",\"拟好\"]}\n{\"input\":\"shijie\",\"expect\":\"世界|视界\",\"cat\":\"C1\",\"options\":\"page=5\"}\n\n";
        let cases = parse_cases_jsonl_text(text).unwrap();
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].id, "j1");
        assert_eq!(cases[0].schema, "pinyin.full");
        assert_eq!(cases[0].require, "top7");
        assert_eq!(cases[0].expect, vec!["你好", "拟好"]);
        assert_eq!(cases[1].id, "q-2");
        assert_eq!(cases[1].cat, "C1");
        assert_eq!(cases[1].options, "page=5");
        assert_eq!(cases[1].expect, vec!["世界", "视界"]);
    }

    #[test]
    fn parse_json_array_cases() {
        let text = "[{\"id\":\"a\",\"input\":\"beijing\",\"expect\":null},{\"id\":\"b\",\"input\":\"shanghai\",\"expect\":[]}]";
        let cases = parse_cases_jsonl_text(text).unwrap();
        assert_eq!(cases.len(), 2);
        assert!(cases[0].expect.is_empty());
        assert!(cases[1].expect.is_empty());
        assert_eq!(cases[1].id, "b");
    }

    #[test]
    fn parse_jsonl_errors() {
        let e = parse_cases_jsonl_text("{\"id\":\"x\"}\n")
            .err()
            .expect("缺 input 应报错");
        assert!(e.contains("缺少 input"), "{e}");
        assert!(parse_cases_jsonl_text("{\"input\":\"nihao\",\"expect\":123}").is_err());
        let e = parse_cases_jsonl_text("[1,2]")
            .err()
            .expect("数组元素非对象应报错");
        assert!(e.contains("不是 JSON 对象"), "{e}");
        assert!(parse_cases_jsonl_text("not json").is_err());
    }

    #[test]
    fn detect_kind_by_extension_and_content() {
        let dir = std::env::temp_dir().join(format!("engine-cli-kind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = |name: &str, body: &str| {
            let f = dir.join(name);
            std::fs::write(&f, body).unwrap();
            f
        };
        assert_eq!(detect_cases_kind(&dir).unwrap(), CasesKind::Scripts);
        assert_eq!(
            detect_cases_kind(&p("a.jsonl", "")).unwrap(),
            CasesKind::Jsonl
        );
        assert_eq!(
            detect_cases_kind(&p("a.ndjson", "")).unwrap(),
            CasesKind::Jsonl
        );
        assert_eq!(
            detect_cases_kind(&p("a.zscript", "")).unwrap(),
            CasesKind::Scripts
        );
        assert_eq!(detect_cases_kind(&p("a.tsv", "")).unwrap(), CasesKind::Tsv);
        assert_eq!(
            detect_cases_kind(&p("sniff_json", "# c\n\n{\"input\":\"x\"}\n")).unwrap(),
            CasesKind::Jsonl
        );
        assert_eq!(
            detect_cases_kind(&p("sniff_tsv", "# c\nid\tinput\nq1\tnihao\n")).unwrap(),
            CasesKind::Tsv
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
