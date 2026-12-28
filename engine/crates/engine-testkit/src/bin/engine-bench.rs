//! 内核性能基准（acceptance.md §8 / bench-cases.md §5）。
//!
//! 用法：
//! ```
//! engine-bench --data <dir> --cases <bench.tsv> --schema pinyin.full \
//!              --warmup 500 --iters 5000 [--profile] \
//!              --gate docs/engine/baseline/perf-v1.6.7.json --out <dir>
//! ```
//! 输出 `bench.json`（全部分位数、meta、预算判定）与 `bench.md`（人读表）。
//! 退出码：0 通过；40 预算不过；41 测量无效（样本不足 / 数据或用例错误 / debug 构建）。
//!
//! 口径（acceptance.md §4）：
//! - 单步计时覆盖 `Session::step` 全程（含当前页格式化），不含宿主渲染与 IPC；
//! - B1 短词（2–6 键）Text 步进；B2 长串（20–40 键）逐键 + 退格；
//! - B3 双拼短/长（C7 三方案各抽样 50 短词 + 20–40 键长串，按各自方案建会话）；
//! - B4 长输入下翻页 / 选中；B5 选项热更新（每页数 / 模糊 / 简繁 / Emoji）；
//! - B6 `Session::new`、冷会话首次 step、进程内 open→首候选；
//! - B7 进程 PSS（Windows 逐页 QueryWorkingSetEx；非 Windows 记为未评估）。
//! - `--profile` 另测切分阶段耗时与各操作分组统计（仅在主测量结束后运行，不影响主测量）。

use std::collections::BTreeMap;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use engine_core::pinyin;
use engine_core::types::{
    Event, FuzzyMask, OptionChange, SchemaId, SessionOptions, StepOutput,
};
use engine_core::{Session, Workspace};
use serde_json::{json, Map, Value};

const MIN_WARMUP: usize = 500;
const MIN_ITERS: usize = 5000;
const B1_MAX_INPUTS: usize = 200;
const B2_INPUT_COUNT: usize = 50;
const B3_SAMPLE: usize = 50;

// ---------------------------------------------------------------------------
// 命令行
// ---------------------------------------------------------------------------

struct Args {
    data: PathBuf,
    cases: PathBuf,
    schema: String,
    warmup: usize,
    iters: usize,
    profile: bool,
    gate: Option<PathBuf>,
    out: PathBuf,
    repeats: usize,
    allow_short: bool,
}

fn print_usage() {
    println!(
        "engine-bench {}\n\
         用法：engine-bench --data <dir> --cases <bench.tsv> --schema pinyin.full \\\n\
           --warmup 500 --iters 5000 [--profile] [--repeats N] \\\n\
           [--gate docs/engine/baseline/perf-v1.6.7.json] --out <dir>\n\
         退出码：0 通过；40 预算不过；41 测量无效（含样本不足 / debug 构建）。",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_args() -> Result<Args, String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        std::process::exit(0);
    }
    let mut data: Option<PathBuf> = None;
    let mut cases: Option<PathBuf> = None;
    let mut schema = "pinyin.full".to_string();
    let mut warmup = 500usize;
    let mut iters = 5000usize;
    let mut profile = false;
    let mut gate: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut repeats = 1usize;
    let mut allow_short = false;

    let mut i = 0usize;
    while i < raw.len() {
        let a = &raw[i];
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) => (k.to_string(), Some(v.to_string())),
            None => (a.clone(), None),
        };
        let val = |i: &mut usize| -> Result<String, String> {
            if let Some(v) = &inline {
                return Ok(v.clone());
            }
            *i += 1;
            raw.get(*i)
                .cloned()
                .ok_or_else(|| format!("{key} 缺少参数"))
        };
        match key.as_str() {
            "--data" => data = Some(PathBuf::from(val(&mut i)?)),
            "--cases" => cases = Some(PathBuf::from(val(&mut i)?)),
            "--schema" => schema = val(&mut i)?,
            "--warmup" => {
                let v = val(&mut i)?;
                warmup = v.parse().map_err(|_| format!("非法 --warmup：{v}"))?;
            }
            "--iters" => {
                let v = val(&mut i)?;
                iters = v.parse().map_err(|_| format!("非法 --iters：{v}"))?;
            }
            "--profile" => profile = true,
            "--gate" => gate = Some(PathBuf::from(val(&mut i)?)),
            "--out" => out = Some(PathBuf::from(val(&mut i)?)),
            "--repeats" => {
                let v = val(&mut i)?;
                repeats = v.parse().map_err(|_| format!("非法 --repeats：{v}"))?;
                if repeats == 0 {
                    return Err("--repeats 必须 ≥ 1".to_string());
                }
            }
            "--allow-short" => allow_short = true,
            other => return Err(format!("未知参数：{other}")),
        }
        i += 1;
    }
    Ok(Args {
        data: data.ok_or("缺少 --data <dir>")?,
        cases: cases.ok_or("缺少 --cases <bench.tsv>")?,
        schema,
        warmup,
        iters,
        profile,
        gate,
        out: out.ok_or("缺少 --out <dir>")?,
        repeats,
        allow_short,
    })
}

// ---------------------------------------------------------------------------
// 用例输入
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Case {
    cat: String,
    schema: String,
    input: String,
    /// 是否为 P0 种子语料（`DICT_CASES`，note 含该标记）。
    /// B1/B2 性能基准输入固定取种子条目，避免后续语料扩充改变性能口径。
    seed: bool,
}

fn parse_cases(path: &Path) -> Result<Vec<Case>, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("读取用例 {} 失败：{e}", path.display()))?;
    let mut out = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 5 {
            return Err(format!("用例第 {} 行字段不足（{} 个）", ln + 1, f.len()));
        }
        if f[0] == "id" {
            continue;
        }
        let input = f[4].trim();
        let cat = f[1].to_string();
        // 双拼（C7）键串允许 `;` 键（如微软 `p;` = ping）；B1/B2 只取纯字母输入。
        let valid = !input.is_empty()
            && input
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || (cat == "C7" && b == b';'));
        if !valid {
            continue;
        }
        let seed = f.get(7).map_or(false, |n| n.contains("DICT_CASES"));
        out.push(Case {
            cat,
            schema: f[2].to_string(),
            input: input.to_ascii_lowercase(),
            seed,
        });
    }
    if out.is_empty() {
        return Err(format!("用例文件 {} 中没有可用的纯字母输入", path.display()));
    }
    Ok(out)
}

fn sample_even<T: Clone>(items: &[T], k: usize) -> Vec<T> {
    if items.is_empty() || k == 0 {
        return Vec::new();
    }
    if items.len() <= k {
        return items.to_vec();
    }
    (0..k)
        .map(|i| items[i * items.len() / k].clone())
        .collect()
}

fn text_events(s: &str) -> Vec<Event> {
    s.chars()
        .map(|c| {
            let mut buf = [0u8; 4];
            let t: Arc<str> = Arc::from(c.encode_utf8(&mut buf) as &str);
            Event::Text(t)
        })
        .collect()
}

struct B3Group {
    schema: String,
    short: Vec<Vec<Event>>,
    long: Vec<Vec<Event>>,
}

struct Inputs {
    b1_strings: Vec<String>,
    b2_strings: Vec<String>,
    b1_events: Vec<Vec<Event>>,
    b2_events: Vec<Vec<Event>>,
    b3: Vec<B3Group>,
}

fn build_inputs(cases: &[Case]) -> Result<Inputs, String> {
    // B1：C1 中 2–6 键输入，确定性均匀抽样至 ≤200 条。
    // 性能基准输入固定为 P0 种子（`DICT_CASES`），语料扩充不改变 B1/B2 口径；
    // 若用例文件不含种子标记（自定义基准），逐级回退。
    let mut short: Vec<String> = cases
        .iter()
        .filter(|c| c.seed && c.cat == "C1" && (2..=6).contains(&c.input.len()))
        .map(|c| c.input.clone())
        .collect();
    if short.is_empty() {
        short = cases
            .iter()
            .filter(|c| c.cat == "C1" && (2..=6).contains(&c.input.len()))
            .map(|c| c.input.clone())
            .collect();
    }
    if short.is_empty() {
        short = cases
            .iter()
            .filter(|c| (2..=6).contains(&c.input.len()))
            .map(|c| c.input.clone())
            .collect();
    }
    if short.is_empty() {
        return Err("找不到 2–6 键的纯字母输入（B1）".to_string());
    }
    let b1_strings = sample_even(&short, B1_MAX_INPUTS);

    // B2：以 C2 种子输入为基，循环拼接出 20–40 键的长串（确定性）。
    let mut base: Vec<&str> = cases
        .iter()
        .filter(|c| c.seed && c.cat == "C2" && c.input.len() >= 8)
        .map(|c| c.input.as_str())
        .collect();
    if base.is_empty() {
        base = cases
            .iter()
            .filter(|c| c.cat == "C2" && c.input.len() >= 8)
            .map(|c| c.input.as_str())
            .collect();
    }
    if base.is_empty() {
        base = cases
            .iter()
            .filter(|c| c.input.len() >= 8)
            .map(|c| c.input.as_str())
            .collect();
    }
    if base.is_empty() {
        base.push("jintiantianqihenhao");
    }
    let mut b2_strings = Vec::with_capacity(B2_INPUT_COUNT);
    for start in 0..B2_INPUT_COUNT {
        let mut s = String::new();
        let mut j = start;
        while s.len() < 20 {
            s.push_str(base[j % base.len()]);
            j += 1;
        }
        if s.len() > 40 {
            s.truncate(40);
        }
        b2_strings.push(s);
    }
    let b1_events = b1_strings.iter().map(|s| text_events(s)).collect();
    let b2_events = b2_strings.iter().map(|s| text_events(s)).collect();

    // B3：C7 双拼三方案分别抽样。短词取该方案 2–8 键输入均匀抽样 ≤50；
    // 长串以抽样短词循环拼接出 20–40 键（与 B2 同口径）。
    let mut b3 = Vec::new();
    for schema in [
        "pinyin.double.ziran",
        "pinyin.double.ms",
        "pinyin.double.xiaohe",
    ] {
        let mut short: Vec<String> = cases
            .iter()
            .filter(|c| c.cat == "C7" && c.schema == schema && (2..=8).contains(&c.input.len()))
            .map(|c| c.input.clone())
            .collect();
        if short.is_empty() {
            continue;
        }
        let sampled = sample_even(&short, B3_SAMPLE);
        let mut long_strings = Vec::with_capacity(B3_SAMPLE);
        for start in 0..B3_SAMPLE {
            let mut s = String::new();
            let mut j = start;
            while s.len() < 20 {
                s.push_str(&sampled[j % sampled.len()]);
                j += 1;
            }
            if s.len() > 40 {
                s.truncate(40);
            }
            long_strings.push(s);
        }
        short.clear();
        b3.push(B3Group {
            schema: schema.to_string(),
            short: sampled.iter().map(|s| text_events(s)).collect(),
            long: long_strings.iter().map(|s| text_events(s)).collect(),
        });
    }
    Ok(Inputs {
        b1_strings,
        b2_strings,
        b1_events,
        b2_events,
        b3,
    })
}

// ---------------------------------------------------------------------------
// 统计与计时
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
struct Stats {
    n: usize,
    min: f64,
    p50: f64,
    p90: f64,
    p99: f64,
    max: f64,
    mean: f64,
}

fn calc_stats(ns: &[u64]) -> Stats {
    if ns.is_empty() {
        return Stats::default();
    }
    let mut v = ns.to_vec();
    v.sort_unstable();
    let n = v.len();
    let at = |p: f64| -> f64 {
        let rank = (p * n as f64).ceil() as usize;
        let idx = rank.saturating_sub(1).min(n - 1);
        v[idx] as f64 / 1_000_000.0
    };
    let sum: u128 = v.iter().map(|&x| x as u128).sum();
    Stats {
        n,
        min: v[0] as f64 / 1_000_000.0,
        p50: at(0.50),
        p90: at(0.90),
        p99: at(0.99),
        max: v[n - 1] as f64 / 1_000_000.0,
        mean: sum as f64 / n as f64 / 1_000_000.0,
    }
}

fn median_f64(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn median_stats(list: &[Stats]) -> Stats {
    if list.len() == 1 {
        return list[0];
    }
    let med = |f: fn(&Stats) -> f64| median_f64(list.iter().map(f).collect());
    let mut n = list.iter().map(|s| s.n).min().unwrap_or(0);
    if list.iter().all(|s| s.n == list[0].n) {
        n = list[0].n;
    }
    Stats {
        n,
        min: med(|s| s.min),
        p50: med(|s| s.p50),
        p90: med(|s| s.p90),
        p99: med(|s| s.p99),
        max: med(|s| s.max),
        mean: med(|s| s.mean),
    }
}

#[inline(always)]
fn timed<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let t0 = Instant::now();
    let r = f();
    (r, t0.elapsed().as_nanos() as u64)
}

#[inline]
fn touch(sink: &mut usize, out: &StepOutput) {
    *sink = sink
        .wrapping_add(out.page.len())
        .wrapping_add(out.effects.len())
        .wrapping_add(out.preedit.as_ref().map_or(0, |p| p.raw.len()))
        .wrapping_add(out.page.first().map_or(0, |c| c.text.len()));
}

// ---------------------------------------------------------------------------
// 场景：B1 / B2 / B4 / B5 / B6 / B7
// ---------------------------------------------------------------------------

fn run_b1(
    ws: &Workspace,
    schema: &SchemaId,
    opts: SessionOptions,
    inputs: &[Vec<Event>],
    target: usize,
    out: &mut Vec<u64>,
) -> Result<(), String> {
    let mut sess = Session::new(ws, schema.clone(), opts, None).map_err(|e| e.to_string())?;
    let mut sink = 0usize;
    let mut count = 0usize;
    while count < target {
        for evs in inputs {
            sess.reset();
            for ev in evs {
                let (o, dt) = timed(|| sess.step(ev.clone()));
                touch(&mut sink, &o);
                out.push(dt);
                count += 1;
                if count >= target {
                    break;
                }
            }
            if count >= target {
                break;
            }
        }
    }
    black_box(sink);
    Ok(())
}

/// B3：双拼短/长逐键 Text，按各方案（自然码/微软/小鹤）分别建会话并累计样本。
fn run_b3(
    ws: &Workspace,
    opts: SessionOptions,
    groups: &[B3Group],
    long: bool,
    target: usize,
    out: &mut Vec<u64>,
) -> Result<(), String> {
    for g in groups {
        let schema = SchemaId::new(&g.schema);
        let events = if long { &g.long } else { &g.short };
        run_b1(ws, &schema, opts, events, target, out)?;
    }
    Ok(())
}

fn run_b2(
    ws: &Workspace,
    schema: &SchemaId,
    opts: SessionOptions,
    inputs: &[Vec<Event>],
    text_target: usize,
    bs_target: usize,
    out_text: &mut Vec<u64>,
    out_bs: &mut Vec<u64>,
) -> Result<(), String> {
    let mut sess = Session::new(ws, schema.clone(), opts, None).map_err(|e| e.to_string())?;
    let mut sink = 0usize;
    let mut ct = 0usize;
    let mut cb = 0usize;
    while ct < text_target || cb < bs_target {
        for evs in inputs {
            sess.reset();
            for ev in evs {
                let (o, dt) = timed(|| sess.step(ev.clone()));
                touch(&mut sink, &o);
                if ct < text_target {
                    out_text.push(dt);
                    ct += 1;
                }
            }
            let bs_n = evs.len().min(16);
            for _ in 0..bs_n {
                if cb >= bs_target {
                    break;
                }
                let (o, dt) = timed(|| sess.step(Event::Backspace));
                touch(&mut sink, &o);
                out_bs.push(dt);
                cb += 1;
            }
            if ct >= text_target && cb >= bs_target {
                break;
            }
        }
    }
    black_box(sink);
    Ok(())
}

fn run_b4(
    ws: &Workspace,
    schema: &SchemaId,
    opts: SessionOptions,
    inputs: &[Vec<Event>],
    target: usize,
    out_page: &mut Vec<u64>,
    out_select: &mut Vec<u64>,
) -> Result<(), String> {
    let mut sess = Session::new(ws, schema.clone(), opts, None).map_err(|e| e.to_string())?;
    let mut sink = 0usize;
    let mut count = 0usize;
    while count < target {
        for evs in inputs {
            sess.reset();
            // 预置长输入（不计时；测的是长输入下的翻页/选中）。
            for ev in evs {
                let o = sess.step(ev.clone());
                touch(&mut sink, &o);
            }
            for k in 0..12 {
                let delta = if k % 2 == 0 { 1 } else { -1 };
                let (o, dt) = timed(|| sess.step(Event::Page { delta }));
                touch(&mut sink, &o);
                out_page.push(dt);
                count += 1;
                if count >= target {
                    break;
                }
            }
            if count >= target {
                break;
            }
            let (o, dt) = timed(|| sess.step(Event::Select { index: 0 }));
            touch(&mut sink, &o);
            out_select.push(dt);
            count += 1;
            if count >= target {
                break;
            }
        }
    }
    black_box(sink);
    Ok(())
}

fn run_b5(
    ws: &Workspace,
    schema: &SchemaId,
    opts: SessionOptions,
    long_events: &[Vec<Event>],
    target: usize,
    out: &mut [Vec<u64>; 4],
) -> Result<(), String> {
    let mut sess = Session::new(ws, schema.clone(), opts, None).map_err(|e| e.to_string())?;
    let mut sink = 0usize;
    for ev in &long_events[0] {
        let o = sess.step(ev.clone());
        touch(&mut sink, &o);
    }
    let fuzzy_on = FuzzyMask::from_bits(FuzzyMask::ZH_Z);
    let mut count = 0usize;
    while count < target {
        let steps: [(&'static str, usize, OptionChange); 8] = [
            ("page_size", 0, OptionChange::PageSize(9)),
            ("page_size", 0, OptionChange::PageSize(7)),
            ("fuzzy", 1, OptionChange::Fuzzy(fuzzy_on)),
            ("fuzzy", 1, OptionChange::Fuzzy(FuzzyMask::NONE)),
            ("traditional", 2, OptionChange::Traditional(true)),
            ("traditional", 2, OptionChange::Traditional(false)),
            ("emoji", 3, OptionChange::Emoji(true)),
            ("emoji", 3, OptionChange::Emoji(false)),
        ];
        for (_name, idx, ch) in steps {
            let (o, dt) = timed(|| sess.set_option(ch));
            touch(&mut sink, &o);
            out[idx].push(dt);
            count += 1;
            if count >= target {
                break;
            }
        }
    }
    black_box(sink);
    Ok(())
}

#[derive(Default)]
struct B6Out {
    new: Vec<u64>,
    first: Vec<u64>,
    open: Vec<u64>,
}

fn run_b6(
    ws: &Workspace,
    data_dir: &Path,
    schema: &SchemaId,
    opts: SessionOptions,
    sample_events: &[Vec<Event>],
    new_target: usize,
    first_target: usize,
    open_target: usize,
    out: &mut B6Out,
) -> Result<(), String> {
    let mut sink = 0usize;

    // Session::new
    for _ in 0..new_target {
        let (res, dt) = timed(|| Session::new(ws, schema.clone(), opts, None));
        let s = res.map_err(|e| e.to_string())?;
        black_box(&s);
        drop(s);
        out.new.push(dt);
    }

    // 冷会话首次 step（Session::new 不计入，单独测首次 step 的延迟）
    for i in 0..first_target {
        let s = Session::new(ws, schema.clone(), opts, None).map_err(|e| e.to_string())?;
        let ev = sample_events[i % sample_events.len()][0].clone();
        let mut sess = s;
        let (o, dt) = timed(|| sess.step(ev.clone()));
        touch(&mut sink, &o);
        drop(sess);
        out.first.push(dt);
    }

    // 进程内 open → 首候选（文件页缓存已热；不含 OS 加载器与冷页缓存）
    for i in 0..open_target {
        let ev = sample_events[i % sample_events.len()][0].clone();
        let t0 = Instant::now();
        let res = (|| -> Result<(Workspace, Session, usize), String> {
            let ws2 = Workspace::open(data_dir).map_err(|e| e.to_string())?;
            let mut s =
                Session::new(&ws2, schema.clone(), opts, None).map_err(|e| e.to_string())?;
            let o = s.step(ev.clone());
            let mut k = 0usize;
            touch(&mut k, &o);
            Ok((ws2, s, k))
        })();
        let dt = t0.elapsed().as_nanos() as u64;
        let (ws2, s, k) = res?;
        black_box((&ws2, &s, k));
        drop(s);
        drop(ws2);
        out.open.push(dt);
    }

    black_box(sink);
    Ok(())
}

struct B7Out {
    mem_after_bench: Option<ProcMem>,
    mem_user10k: Option<ProcMem>,
    user_entries: usize,
    user_step: Vec<u64>,
}

fn run_b7(
    ws: &Workspace,
    schema: &SchemaId,
    opts: SessionOptions,
    short_events: &[Vec<Event>],
    target: usize,
) -> Result<B7Out, String> {
    let mem_after_bench = mem::current();

    // 构造 1 万条用户词（码 + 文本唯一），验证 PSS 增长上界与单步延迟。
    let overlay = engine_core::UserOverlay::new();
    for i in 0..10_000u32 {
        let a = (i % 400) as u16 + 1;
        let b = (i / 400) as u16 + 1;
        let text = format!("测词{i:05}");
        overlay.record(&[a, b], &text, 1 + (i % 5));
    }
    let user_entries = overlay.len_entries();
    let mut sess = Session::new(ws, schema.clone(), opts, Some(overlay.clone()))
        .map_err(|e| e.to_string())?;
    let mem_user10k = mem::current();

    let mut sink = 0usize;
    let mut count = 0usize;
    let mut user_step = Vec::new();
    while count < target {
        for evs in short_events {
            sess.reset();
            for ev in evs {
                let (o, dt) = timed(|| sess.step(ev.clone()));
                touch(&mut sink, &o);
                user_step.push(dt);
                count += 1;
                if count >= target {
                    break;
                }
            }
            if count >= target {
                break;
            }
        }
    }
    black_box(sink);
    drop(sess);
    drop(overlay);
    Ok(B7Out {
        mem_after_bench,
        mem_user10k,
        user_entries,
        user_step,
    })
}

fn profile_stages_pass(
    ws: &Workspace,
    schema: &SchemaId,
    opts: SessionOptions,
    inputs: &[Vec<Event>],
    target: usize,
) -> Value {
    engine_core::prof::reset();
    engine_core::prof::set_enabled(true);
    let mut sess = match Session::new(ws, schema.clone(), opts, None) {
        Ok(s) => s,
        Err(e) => {
            engine_core::prof::set_enabled(false);
            return json!({"error": e.to_string()});
        }
    };
    let mut sink = 0usize;
    let mut total_ns = 0u64;
    let mut count = 0usize;
    'outer: while count < target {
        for evs in inputs {
            sess.reset();
            for ev in evs {
                let t0 = Instant::now();
                let o = sess.step(ev.clone());
                total_ns += t0.elapsed().as_nanos() as u64;
                touch(&mut sink, &o);
                count += 1;
                if count >= target {
                    break 'outer;
                }
            }
        }
    }
    engine_core::prof::set_enabled(false);
    black_box(sink);
    let snap = engine_core::prof::snapshot();
    let mut stages = Map::new();
    for (name, ns, calls) in snap {
        stages.insert(
            name,
            json!({
                "total_ms": round4(ns as f64 / 1e6),
                "calls": calls,
                "mean_ms": if calls > 0 { round4(ns as f64 / calls as f64 / 1e6) } else { 0.0 },
                "pct_of_step_total": if total_ns > 0 { round4(ns as f64 * 100.0 / total_ns as f64) } else { 0.0 }
            }),
        );
    }
    json!({
        "steps": count,
        "step_total_ms": round4(total_ns as f64 / 1e6),
        "step_mean_ms": round4(total_ns as f64 / count.max(1) as f64 / 1e6),
        "stages": Value::Object(stages),
        "note": "仅 --profile 阶段启用埋点；埋点本身（每阶段 Instant 读取与原子累加）会放大开销，比例用于定位，不代表验收数字"
    })
}

fn profile_segment(short_strings: &[String], long_strings: &[String]) -> Value {
    let target = 2000usize;
    let mut short_ns = Vec::with_capacity(target);
    let mut long_ns = Vec::with_capacity(target);
    let mut sink = 0usize;
    let mut count = 0usize;
    while count < target {
        for s in short_strings {
            let (r, dt) = timed(|| pinyin::segment(s, 8));
            sink = sink.wrapping_add(r.len());
            short_ns.push(dt);
            count += 1;
            if count >= target {
                break;
            }
        }
    }
    count = 0;
    while count < target {
        for s in long_strings {
            let (r, dt) = timed(|| pinyin::segment(s, 8));
            sink = sink.wrapping_add(r.len());
            long_ns.push(dt);
            count += 1;
            if count >= target {
                break;
            }
        }
    }
    black_box(sink);
    let a = calc_stats(&short_ns);
    let b = calc_stats(&long_ns);
    json!({
        "note": "仅切分阶段（pinyin::segment）；完整 step 分阶段埋点待性能优化阶段接入",
        "segment_short": {"n": a.n, "min_ms": a.min, "p50_ms": a.p50, "p90_ms": a.p90, "p99_ms": a.p99, "max_ms": a.max, "mean_ms": a.mean},
        "segment_long": {"n": b.n, "min_ms": b.min, "p50_ms": b.p50, "p90_ms": b.p90, "p99_ms": b.p99, "max_ms": b.max, "mean_ms": b.mean}
    })
}

// ---------------------------------------------------------------------------
// 一轮完整测量
// ---------------------------------------------------------------------------

struct SuiteResult {
    b1_text: Vec<u64>,
    b2_text: Vec<u64>,
    b2_bs: Vec<u64>,
    b3_short: Vec<u64>,
    b3_long: Vec<u64>,
    b4_page: Vec<u64>,
    b4_select: Vec<u64>,
    b5: [Vec<u64>; 4],
    b6: B6Out,
    b7_user_step: Vec<u64>,
    mem_after: Option<ProcMem>,
    mem_user10k: Option<ProcMem>,
    user_entries: usize,
    profile: Option<Value>,
}

fn run_suite(ws: &Workspace, args: &Args, schema: &SchemaId, inputs: &Inputs) -> Result<SuiteResult, String> {
    let opts = SessionOptions::default();
    let warmup = args.warmup;
    let iters = args.iters;

    // B1
    let mut junk = Vec::new();
    run_b1(ws, schema, opts, &inputs.b1_events, warmup, &mut junk)?;
    let mut b1_text = Vec::with_capacity(iters);
    run_b1(ws, schema, opts, &inputs.b1_events, iters, &mut b1_text)?;

    // B2
    let mut junk_t = Vec::new();
    let mut junk_b = Vec::new();
    run_b2(
        ws,
        schema,
        opts,
        &inputs.b2_events,
        warmup,
        warmup / 4,
        &mut junk_t,
        &mut junk_b,
    )?;
    let bs_target = (iters / 4).max(500);
    let mut b2_text = Vec::with_capacity(iters);
    let mut b2_bs = Vec::with_capacity(bs_target);
    run_b2(
        ws,
        schema,
        opts,
        &inputs.b2_events,
        iters,
        bs_target,
        &mut b2_text,
        &mut b2_bs,
    )?;

    // B4
    let mut junk_p = Vec::new();
    let mut junk_s = Vec::new();
    run_b4(
        ws,
        schema,
        opts,
        &inputs.b2_events,
        warmup,
        &mut junk_p,
        &mut junk_s,
    )?;
    let mut b4_page = Vec::with_capacity(iters);
    let mut b4_select = Vec::with_capacity(iters);
    run_b4(
        ws,
        schema,
        opts,
        &inputs.b2_events,
        iters,
        &mut b4_page,
        &mut b4_select,
    )?;

    // B5
    let mut junk5: [Vec<u64>; 4] = Default::default();
    run_b5(ws, schema, opts, &inputs.b2_events, warmup, &mut junk5)?;
    let mut b5: [Vec<u64>; 4] = Default::default();
    run_b5(ws, schema, opts, &inputs.b2_events, iters, &mut b5)?;

    // B6
    let mut junk6 = B6Out::default();
    run_b6(
        ws,
        &args.data,
        schema,
        opts,
        &inputs.b1_events,
        warmup,
        (warmup / 5).max(100),
        10,
        &mut junk6,
    )?;
    let mut b6 = B6Out::default();
    run_b6(
        ws,
        &args.data,
        schema,
        opts,
        &inputs.b1_events,
        iters,
        (iters / 10).max(100),
        100,
        &mut b6,
    )?;

    // B7
    let b7 = run_b7(
        ws,
        schema,
        opts,
        &inputs.b1_events,
        (iters / 5).max(500),
    )?;

    // B3（双拼短/长）：放在 B7 之后，并使用独立 Workspace。B7 在入口处采样
    // “基准后 PSS”，该口径沿用冻结预算所对应的全拼 B1–B6 工作负载；B3 是新增
    // 语料/双拼方案场景，其词典切页增长不污染既有内存门禁（延迟仍按 kernel_step
    // 预算判定）。独立 Workspace 在多轮 `--repeats` 下同样隔离（每轮结束即 unmap）。
    let b3_ws = Workspace::open(&args.data).map_err(|e| e.to_string())?;
    let mut junk_b3 = Vec::new();
    run_b3(&b3_ws, opts, &inputs.b3, false, warmup, &mut junk_b3)?;
    run_b3(&b3_ws, opts, &inputs.b3, true, warmup, &mut junk_b3)?;
    let b3_n = inputs.b3.len().max(1);
    let mut b3_short = Vec::with_capacity(iters * b3_n);
    let mut b3_long = Vec::with_capacity(iters * b3_n);
    run_b3(&b3_ws, opts, &inputs.b3, false, iters, &mut b3_short)?;
    run_b3(&b3_ws, opts, &inputs.b3, true, iters, &mut b3_long)?;
    drop(b3_ws);

    let profile = if args.profile {
        let mut obj = Map::new();
        obj.insert(
            "segment_standalone".to_string(),
            profile_segment(&inputs.b1_strings, &inputs.b2_strings),
        );
        obj.insert(
            "stages_short".to_string(),
            profile_stages_pass(ws, schema, opts, &inputs.b1_events, 1000),
        );
        obj.insert(
            "stages_long".to_string(),
            profile_stages_pass(ws, schema, opts, &inputs.b2_events, 300),
        );
        Some(Value::Object(obj))
    } else {
        None
    };

    Ok(SuiteResult {
        b1_text,
        b2_text,
        b2_bs,
        b3_short,
        b3_long,
        b4_page,
        b4_select,
        b5,
        b6,
        b7_user_step: b7.user_step,
        mem_after: b7.mem_after_bench,
        mem_user10k: b7.mem_user10k,
        user_entries: b7.user_entries,
        profile,
    })
}

/// 一轮测量的所有时间序列（派生序列在这里合并）。
fn series_of(r: &SuiteResult) -> BTreeMap<&'static str, Vec<u64>> {
    let mut m = BTreeMap::new();
    m.insert("b1_text_short", r.b1_text.clone());
    m.insert("b2_text_long", r.b2_text.clone());
    m.insert("b2_backspace_long", r.b2_bs.clone());
    m.insert("b3_short_text", r.b3_short.clone());
    m.insert("b3_long_text", r.b3_long.clone());
    m.insert("b4_page_long", r.b4_page.clone());
    m.insert("b4_select_long", r.b4_select.clone());
    let mut b4_all = r.b4_page.clone();
    b4_all.extend_from_slice(&r.b4_select);
    m.insert("b4_page_select_long", b4_all);
    m.insert("b5_page_size", r.b5[0].clone());
    m.insert("b5_fuzzy", r.b5[1].clone());
    m.insert("b5_traditional", r.b5[2].clone());
    m.insert("b5_emoji", r.b5[3].clone());
    let mut b5_all = Vec::new();
    for v in &r.b5 {
        b5_all.extend_from_slice(v);
    }
    m.insert("b5_all", b5_all);
    m.insert("b6_session_new", r.b6.new.clone());
    m.insert("b6_first_step", r.b6.first.clone());
    m.insert("b6_open_first_candidate", r.b6.open.clone());
    m.insert("b7_user10k_step", r.b7_user_step.clone());
    m
}

// ---------------------------------------------------------------------------
// 进程内存（PSS）：Windows 逐页 QueryWorkingSetEx，其余平台返回 None
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
struct ProcMem {
    pss_mb: f64,
    ws_mb: f64,
    private_ws_mb: f64,
    shared_ws_mb: f64,
    committed_mb: f64,
}

#[cfg(windows)]
mod mem {
    use super::ProcMem;
    use std::ffi::c_void;

    #[repr(C)]
    struct Mbi {
        base: *mut c_void,
        alloc_base: *mut c_void,
        alloc_protect: u32,
        _pad: u32,
        region_size: usize,
        state: u32,
        protect: u32,
        typ: u32,
        _pad2: u32,
    }

    #[repr(C)]
    struct SysInfo {
        arch: u16,
        res: u16,
        page_size: u32,
        min_addr: *mut c_void,
        max_addr: *mut c_void,
        mask: usize,
        num_procs: u32,
        proc_type: u32,
        gran: u32,
        level: u16,
        rev: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WsExInfo {
        va: *mut c_void,
        flags: u64,
    }

    #[link(name = "psapi")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn QueryWorkingSetEx(h: *mut c_void, pv: *mut c_void, cb: usize) -> i32;
        fn VirtualQueryEx(h: *mut c_void, addr: *const c_void, mbi: *mut Mbi, len: usize) -> usize;
        fn GetSystemInfo(si: *mut SysInfo);
        fn EmptyWorkingSet(h: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
    }

    /// 清空本进程工作集：多轮 `--repeats` 之间隔离各轮词典切页残留，
    /// 使每轮 PSS 只反映该轮工作负载（Linux/macOS 路径为空操作）。
    pub fn trim_current() {
        unsafe {
            EmptyWorkingSet(GetCurrentProcess());
        }
    }

    pub fn current() -> Option<ProcMem> {
        let pid = std::process::id();
        unsafe {
            let h = OpenProcess(0x0400 | 0x0010, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut si: SysInfo = std::mem::zeroed();
            GetSystemInfo(&mut si);
            let page = si.page_size as usize;
            if page == 0 {
                CloseHandle(h);
                return None;
            }
            let chunk = 4096usize;
            let mut buf: Vec<WsExInfo> = vec![
                WsExInfo {
                    va: std::ptr::null_mut(),
                    flags: 0
                };
                chunk
            ];
            let (mut pss, mut ws, mut priv_ws, mut shared_ws, mut committed) =
                (0u64, 0u64, 0u64, 0u64, 0u64);
            let mut addr = si.min_addr;
            let max = si.max_addr as usize;
            while (addr as usize) < max {
                let mut mbi: Mbi = std::mem::zeroed();
                let q = VirtualQueryEx(h, addr, &mut mbi, std::mem::size_of::<Mbi>());
                if q == 0 {
                    break;
                }
                let base = mbi.base as usize;
                let size = mbi.region_size;
                if size == 0 {
                    break;
                }
                if mbi.state == 0x1000 {
                    committed += size as u64;
                    let mut cur = base;
                    let end = base.saturating_add(size);
                    while cur < end {
                        let n = std::cmp::min(chunk, (end - cur) / page);
                        if n == 0 {
                            break;
                        }
                        for i in 0..n {
                            buf[i].va = (cur + i * page) as *mut c_void;
                            buf[i].flags = 0;
                        }
                        let ok = QueryWorkingSetEx(
                            h,
                            buf.as_mut_ptr() as *mut c_void,
                            n * std::mem::size_of::<WsExInfo>(),
                        );
                        if ok != 0 {
                            for i in 0..n {
                                let f = buf[i].flags;
                                if f & 1 == 0 {
                                    continue;
                                }
                                ws += page as u64;
                                let sc = ((f >> 1) & 7).max(1);
                                let is_shared = (f >> 15) & 1 != 0;
                                if is_shared {
                                    shared_ws += page as u64;
                                    pss += page as u64 / sc;
                                } else {
                                    priv_ws += page as u64;
                                    pss += page as u64;
                                }
                            }
                        }
                        cur += n * page;
                    }
                }
                addr = (base + size) as *mut c_void;
            }
            CloseHandle(h);
            let mb = |b: u64| b as f64 / 1_048_576.0;
            Some(ProcMem {
                pss_mb: mb(pss),
                ws_mb: mb(ws),
                private_ws_mb: mb(priv_ws),
                shared_ws_mb: mb(shared_ws),
                committed_mb: mb(committed),
            })
        }
    }
}

#[cfg(not(windows))]
mod mem {
    use super::ProcMem;
    pub fn current() -> Option<ProcMem> {
        None
    }
    pub fn trim_current() {}
}

// ---------------------------------------------------------------------------
// 报告与门禁
// ---------------------------------------------------------------------------

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn check_value(measured: Option<f64>, budget: f64, mult: f64, unit: &str) -> (Value, bool) {
    match measured {
        Some(m) => {
            let limit = budget * mult;
            let pass = m <= limit + 1e-9;
            let within = m <= budget + 1e-9;
            (
                json!({
                    "measured": round4(m),
                    "budget": budget,
                    "limit": round4(limit),
                    "unit": unit,
                    "within_budget": within,
                    "pass": pass
                }),
                pass,
            )
        }
        None => (
            json!({
                "measured": Value::Null,
                "budget": budget,
                "limit": round4(budget * mult),
                "unit": unit,
                "within_budget": Value::Null,
                "pass": Value::Null
            }),
            true,
        ),
    }
}

struct GateCheck {
    id: String,
    category: String,
    budget: f64,
    unit: String,
    measured: Option<f64>,
    pass: bool,
    evaluated: bool,
    note: String,
}

fn build_gate_checks(
    gate: &Value,
    stats: &BTreeMap<&'static str, Stats>,
    mem_after: Option<ProcMem>,
    mem_user: Option<ProcMem>,
) -> Result<Vec<GateCheck>, String> {
    let b = &gate["budgets"];
    let mult = gate["gate"]["budget_multiplier_fail"].as_f64().unwrap_or(1.2);
    let get_budget = |path: &[&str]| -> Result<f64, String> {
        let mut v = b;
        for p in path {
            v = &v[*p];
        }
        v.as_f64()
            .ok_or_else(|| format!("gate 文件缺少预算字段 budgets.{}", path.join(".")))
    };
    let s = |name: &str| -> Stats {
        stats.get(name).copied().unwrap_or_default()
    };
    let mut out = Vec::new();
    let mut add = |id: &str,
                   cat: &str,
                   budget: f64,
                   unit: &str,
                   measured: Option<f64>,
                   note: &str| {
        let (_, pass) = check_value(measured, budget, mult, unit);
        out.push(GateCheck {
            id: id.to_string(),
            category: cat.to_string(),
            budget,
            unit: unit.to_string(),
            measured,
            pass,
            evaluated: measured.is_some(),
            note: note.to_string(),
        });
    };

    let b1 = s("b1_text_short");
    add(
        "kernel_step.p50_ms",
        "kernel_step",
        get_budget(&["kernel_step", "p50_ms"])?,
        "ms",
        Some(b1.p50),
        "B1 短词 Text 步进 P50",
    );
    add(
        "kernel_step.p99_ms",
        "kernel_step",
        get_budget(&["kernel_step", "p99_ms"])?,
        "ms",
        Some(b1.p99),
        "B1 短词 Text 步进 P99",
    );
    let b2 = s("b2_text_long");
    add(
        "kernel_step.long_input_p99_ms",
        "kernel_step",
        get_budget(&["kernel_step", "long_input_p99_ms"])?,
        "ms",
        Some(b2.p99),
        "B2 长串逐键 Text P99",
    );
    let b3s = s("b3_short_text");
    add(
        "kernel_step.b3_short_p99_ms",
        "kernel_step",
        get_budget(&["kernel_step", "p99_ms"])?,
        "ms",
        Some(b3s.p99),
        "B3 双拼短词 Text 步进 P99（自然码/微软/小鹤各抽样 ≤50）",
    );
    let b3l = s("b3_long_text");
    add(
        "kernel_step.b3_long_input_p99_ms",
        "kernel_step",
        get_budget(&["kernel_step", "long_input_p99_ms"])?,
        "ms",
        Some(b3l.p99),
        "B3 双拼长串（20–40 键）逐键 Text P99",
    );
    let b2b = s("b2_backspace_long");
    add(
        "edit_page_select.backspace_long_p99_ms",
        "edit_page_select",
        get_budget(&["edit_page_select", "long_input_p99_ms"])?,
        "ms",
        Some(b2b.p99),
        "B2 长输入退格 P99",
    );
    let b4 = s("b4_page_select_long");
    add(
        "edit_page_select.page_select_long_p99_ms",
        "edit_page_select",
        get_budget(&["edit_page_select", "long_input_p99_ms"])?,
        "ms",
        Some(b4.p99),
        "B4 长输入翻页/选中（页/选混合）P99",
    );

    let b5_max = ["b5_page_size", "b5_fuzzy", "b5_traditional", "b5_emoji"]
        .iter()
        .map(|name| s(name).p99)
        .fold(0.0f64, f64::max);
    add(
        "option_hot_update.p99_ms",
        "option_hot_update",
        get_budget(&["option_hot_update", "p99_ms"])?,
        "ms",
        Some(b5_max),
        "B5 四类选项热更新 P99 的最大值",
    );

    let b6n = s("b6_session_new");
    add(
        "session_new.p99_ms",
        "session_new_and_schema_switch",
        get_budget(&["session_new_and_schema_switch", "p99_ms"])?,
        "ms",
        Some(b6n.p99),
        "B6 Session::new P99",
    );
    let b6f = s("b6_first_step");
    add(
        "session_first_step.p99_ms",
        "session_new_and_schema_switch",
        get_budget(&["session_new_and_schema_switch", "p99_ms"])?,
        "ms",
        Some(b6f.p99),
        "B6 冷会话首次 step P99",
    );
    let b6o = s("b6_open_first_candidate");
    add(
        "cold_start.open_first_candidate_p99_ms",
        "cold_start",
        get_budget(&["cold_start", "first_candidate_p99_ms"])?,
        "ms",
        Some(b6o.p99),
        "B6 进程内 open→首候选 P99（文件页缓存已热，不含 OS 加载器与冷页缓存）",
    );

    let pss_budget = get_budget(&["memory", "pss_max_mb"])?;
    add(
        "memory.pss_max_mb",
        "memory",
        pss_budget,
        "MB",
        mem_after.map(|m| m.pss_mb),
        "B7 基准后进程 PSS（含 mmap 词典共享页；单进程下共享页按 PSS 全额计）",
    );
    let user_budget = get_budget(&["memory", "user_entries_10k_pss_max_mb"])?;
    add(
        "memory.user_entries_10k_pss_max_mb",
        "memory",
        user_budget,
        "MB",
        mem_user.map(|m| m.pss_mb),
        "B7 用户词 1 万条时进程 PSS",
    );

    let idle_budget = get_budget(&["idle", "cpu_pct_max"])?;
    out.push(GateCheck {
        id: "idle.cpu_pct_max".to_string(),
        category: "idle".to_string(),
        budget: idle_budget,
        unit: "%".to_string(),
        measured: None,
        pass: true,
        evaluated: false,
        note: "B8（30 s 空闲）默认不在 engine-bench 中执行，由 accept.py/真机采样".to_string(),
    });

    Ok(out)
}

fn system_meta() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("os".to_string(), json!(std::env::consts::OS));
    m.insert("arch".to_string(), json!(std::env::consts::ARCH));
    m.insert(
        "os_env".to_string(),
        json!(std::env::var("OS").unwrap_or_else(|_| "unknown".to_string())),
    );
    m.insert(
        "cpu".to_string(),
        json!(std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".to_string())),
    );
    m.insert(
        "logical_cpus".to_string(),
        json!(std::env::var("NUMBER_OF_PROCESSORS").unwrap_or_else(|_| "unknown".to_string())),
    );
    m.insert(
        "build".to_string(),
        json!(if cfg!(debug_assertions) {
            "debug（无效：验收要求 release）"
        } else {
            "release（opt-level=3, lto=thin, strip=symbols）"
        }),
    );
    m
}

#[allow(clippy::too_many_arguments)]
fn write_outputs(
    args: &Args,
    stats: &BTreeMap<&'static str, Stats>,
    results: &[SuiteResult],
    checks: &[GateCheck],
    gate_value: Option<&Value>,
    gate_passed: Option<bool>,
    mult: f64,
    profile: Option<&Value>,
    b1_inputs: usize,
) -> Result<(), String> {
    let last = results.last().unwrap();

    let mut scenarios = Map::new();
    let describe = |key: &str, title: &str, desc: &str| -> Value {
        let s = stats.get(key).copied().unwrap_or_default();
        json!({
            "title": title,
            "description": desc,
            "n": s.n,
            "min_ms": round4(s.min),
            "p50_ms": round4(s.p50),
            "p90_ms": round4(s.p90),
            "p99_ms": round4(s.p99),
            "max_ms": round4(s.max),
            "mean_ms": round4(s.mean)
        })
    };
    scenarios.insert(
        "B1".to_string(),
        describe(
            "b1_text_short",
            "全拼短词逐键 Text",
            "C1 2–6 键输入，每轮重置后逐字符 step(Text)",
        ),
    );
    scenarios.insert(
        "B2_text".to_string(),
        describe(
            "b2_text_long",
            "全拼长串逐键 Text",
            "20–40 键长串，逐字符 step(Text)",
        ),
    );
    scenarios.insert(
        "B2_backspace".to_string(),
        describe(
            "b2_backspace_long",
            "长输入退格",
            "长串输入后退格 step(Backspace)",
        ),
    );
    scenarios.insert(
        "B3_short".to_string(),
        describe(
            "b3_short_text",
            "双拼短词逐键 Text",
            "C7 自然码/微软/小鹤各均匀抽样 ≤50 条 2–8 键输入，按各自方案逐字符 step(Text)",
        ),
    );
    scenarios.insert(
        "B3_long".to_string(),
        describe(
            "b3_long_text",
            "双拼长串逐键 Text",
            "以 C7 各方案抽样短词循环拼接 20–40 键，逐字符 step(Text)",
        ),
    );
    scenarios.insert(
        "B4_page".to_string(),
        describe("b4_page_long", "长输入翻页", "长串组字后 step(Page ±1)"),
    );
    scenarios.insert(
        "B4_select".to_string(),
        describe(
            "b4_select_long",
            "长输入选中",
            "长串组字后 step(Select 0)（触发提交/学习/剩余重算）",
        ),
    );
    scenarios.insert(
        "B5_page_size".to_string(),
        describe("b5_page_size", "选项热更新-每页数", "PageSize 7↔9"),
    );
    scenarios.insert(
        "B5_fuzzy".to_string(),
        describe("b5_fuzzy", "选项热更新-模糊音", "Fuzzy none↔zh-z"),
    );
    scenarios.insert(
        "B5_traditional".to_string(),
        describe(
            "b5_traditional",
            "选项热更新-简繁",
            "Traditional false↔true",
        ),
    );
    scenarios.insert(
        "B5_emoji".to_string(),
        describe("b5_emoji", "选项热更新-Emoji", "Emoji false↔true"),
    );
    scenarios.insert(
        "B6_session_new".to_string(),
        describe("b6_session_new", "会话创建", "Session::new"),
    );
    scenarios.insert(
        "B6_first_step".to_string(),
        describe(
            "b6_first_step",
            "冷会话首次 step",
            "Session::new 后首次 step(Text)",
        ),
    );
    scenarios.insert(
        "B6_open_first_candidate".to_string(),
        describe(
            "b6_open_first_candidate",
            "进程内 open→首候选",
            "Workspace::open + Session::new + 首次 step；页缓存已热",
        ),
    );
    scenarios.insert(
        "B7_user10k_step".to_string(),
        describe(
            "b7_user10k_step",
            "用户词 1 万条时短词步进",
            "加载 1 万条用户词后 B1 同口径步进",
        ),
    );

    let memory = json!({
        "entries": last.user_entries,
        "after_bench": last.mem_after.map(|m| json!({
            "pss_mb": round4(m.pss_mb),
            "ws_mb": round4(m.ws_mb),
            "private_ws_mb": round4(m.private_ws_mb),
            "shared_ws_mb": round4(m.shared_ws_mb),
            "committed_mb": round4(m.committed_mb)
        })),
        "user_entries_10k": last.mem_user10k.map(|m| json!({
            "pss_mb": round4(m.pss_mb),
            "ws_mb": round4(m.ws_mb),
            "private_ws_mb": round4(m.private_ws_mb),
            "shared_ws_mb": round4(m.shared_ws_mb),
            "committed_mb": round4(m.committed_mb)
        })),
        "note": if cfg!(windows) {
            "PSS 由 QueryWorkingSetEx 逐页统计；进程为单实例 engine-bench，词典 mmap 共享页按引用计数摊分"
        } else {
            "非 Windows 平台未采集 PSS（B7 记为未评估）"
        }
    });

    let checks_json: Vec<Value> = checks
        .iter()
        .map(|c| {
            let (mut v, _) = check_value(c.measured, c.budget, mult, &c.unit);
            if let Value::Object(ref mut o) = v {
                o.insert("id".to_string(), json!(c.id));
                o.insert("category".to_string(), json!(c.category));
                o.insert("evaluated".to_string(), json!(c.evaluated));
                o.insert("note".to_string(), json!(c.note));
                if !c.evaluated {
                    o.insert("pass".to_string(), Value::Null);
                }
            }
            v
        })
        .collect();

    let mut meta = system_meta();
    meta.insert("tool".to_string(), json!("engine-bench"));
    meta.insert("tool_version".to_string(), json!(env!("CARGO_PKG_VERSION")));
    meta.insert(
        "stamp_unix".to_string(),
        json!(SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)),
    );
    meta.insert("data".to_string(), json!(args.data.display().to_string()));
    meta.insert("cases".to_string(), json!(args.cases.display().to_string()));
    meta.insert("schema".to_string(), json!(args.schema));
    meta.insert("warmup".to_string(), json!(args.warmup));
    meta.insert("iters".to_string(), json!(args.iters));
    meta.insert("repeats".to_string(), json!(args.repeats));
    meta.insert("profile".to_string(), json!(args.profile));
    meta.insert("b1_inputs".to_string(), json!(b1_inputs));
    meta.insert(
        "b2_inputs".to_string(),
        json!(last.b2_text.len().min(B2_INPUT_COUNT)),
    );
    meta.insert("gate_file".to_string(), json!(args.gate.as_ref().map(|p| p.display().to_string())));
    meta.insert("determinism_note".to_string(), json!("机器噪声大时用 --repeats 3 取中位数"));

    let root = json!({
        "schema": "zime-engine-bench-v1",
        "meta": Value::Object(meta),
        "scenarios": Value::Object(scenarios),
        "memory": memory,
        "checks": checks_json,
        "gate": {
            "baseline_ref": args.gate.as_ref().map(|p| p.display().to_string()),
            "budget_multiplier_fail": mult,
            "passed": gate_passed,
            "failed": checks.iter().filter(|c| c.evaluated && !c.pass).map(|c| c.id.clone()).collect::<Vec<_>>(),
            "note": gate_value.and_then(|_| Some("通过条件：measured ≤ budget × budget_multiplier_fail；within_budget 表示未超过原始预算")).unwrap_or("未提供 --gate，未做预算判定")
        },
        "profile": profile.cloned().unwrap_or(Value::Null)
    });

    fs::create_dir_all(&args.out)
        .map_err(|e| format!("创建输出目录 {} 失败：{e}", args.out.display()))?;
    let json_path = args.out.join("bench.json");
    fs::write(
        &json_path,
        serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("写入 {} 失败：{e}", json_path.display()))?;

    // bench.md
    let mut md = String::new();
    md.push_str("# engine-bench 报告\n\n");
    md.push_str(&format!(
        "- 工具：engine-bench {}\n- 数据：`{}`\n- 用例：`{}`（schema={}）\n- 参数：warmup={}，iters={}，repeats={}，profile={}\n- 构建：{}\n- 环境：{} / {}，CPU {}，逻辑核 {}\n\n",
        env!("CARGO_PKG_VERSION"),
        args.data.display(),
        args.cases.display(),
        args.schema,
        args.warmup,
        args.iters,
        args.repeats,
        args.profile,
        if cfg!(debug_assertions) { "debug（无效）" } else { "release" },
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into()),
        std::env::var("NUMBER_OF_PROCESSORS").unwrap_or_else(|_| "unknown".into()),
    ));
    md.push_str("## 场景分位数（ms）\n\n");
    md.push_str("| 场景 | 说明 | n | min | P50 | P90 | P99 | max | mean |\n|---|---|---:|---:|---:|---:|---:|---:|---:|\n");
    for (key, label, desc) in [
        ("b1_text_short", "B1 短词 Text", "C1 2–6 键"),
        ("b2_text_long", "B2 长串 Text", "20–40 键逐键"),
        ("b2_backspace_long", "B2 长串退格", "长输入 Backspace"),
        ("b3_short_text", "B3 双拼短词 Text", "C7 三方案各 ≤50"),
        ("b3_long_text", "B3 双拼长串 Text", "20–40 键逐键"),
        ("b4_page_long", "B4 翻页", "长输入 Page ±1"),
        ("b4_select_long", "B4 选中", "长输入 Select 0"),
        ("b5_page_size", "B5 选项-每页数", "PageSize"),
        ("b5_fuzzy", "B5 选项-模糊音", "Fuzzy"),
        ("b5_traditional", "B5 选项-简繁", "Traditional"),
        ("b5_emoji", "B5 选项-Emoji", "Emoji"),
        ("b6_session_new", "B6 会话创建", "Session::new"),
        ("b6_first_step", "B6 首次 step", "冷会话"),
        ("b6_open_first_candidate", "B6 open→首候选", "进程内，页缓存已热"),
        ("b7_user10k_step", "B7 用户 1 万词步进", "短词 Text"),
    ] {
        let s = stats.get(key).copied().unwrap_or_default();
        md.push_str(&format!(
            "| {} | {} | {} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} | {:.4} |\n",
            label,
            desc,
            s.n,
            s.min,
            s.p50,
            s.p90,
            s.p99,
            s.max,
            s.mean
        ));
    }
    md.push_str("\n## 预算判定\n\n");
    md.push_str("通过条件：measured ≤ budget × 1.2（预算不过退出码 40）；within_budget 为 measured ≤ budget。\n\n");
    md.push_str("| 检查项 | 预算 | 1.2× 限值 | 实测 | 单位 | 预算内 | 判定 | 说明 |\n|---|---:|---:|---:|---|---|---|---|\n");
    for c in checks {
        let (v, _) = check_value(c.measured, c.budget, mult, &c.unit);
        let measured = match c.measured {
            Some(m) => format!("{:.4}", m),
            None => "-".to_string(),
        };
        let within = match v["within_budget"].as_bool() {
            Some(true) => "是",
            Some(false) => "否",
            None => "未评估",
        };
        let verdict = if !c.evaluated {
            "未评估"
        } else if c.pass {
            "通过"
        } else {
            "不通过"
        };
        md.push_str(&format!(
            "| {} | {:.4} | {:.4} | {} | {} | {} | {} | {} |\n",
            c.id,
            c.budget,
            c.budget * mult,
            measured,
            c.unit,
            within,
            verdict,
            c.note
        ));
    }
    md.push_str("\n## 内存（B7）\n\n");
    md.push_str(&format!("- 用户词条数：{}\n", last.user_entries));
    if let Some(m) = last.mem_after {
        md.push_str(&format!(
            "- 基准后：PSS {:.1} MB / WS {:.1} MB / 私有 WS {:.1} MB / 共享 WS {:.1} MB / 提交 {:.1} MB\n",
            m.pss_mb, m.ws_mb, m.private_ws_mb, m.shared_ws_mb, m.committed_mb
        ));
    }
    if let Some(m) = last.mem_user10k {
        md.push_str(&format!(
            "- 用户 1 万条时：PSS {:.1} MB / WS {:.1} MB / 私有 WS {:.1} MB\n",
            m.pss_mb, m.ws_mb, m.private_ws_mb
        ));
    }
    md.push_str("\n");
    if let Some(p) = profile {
        md.push_str("## 阶段剖析（--profile）\n\n");
        md.push_str("```json\n");
        md.push_str(&serde_json::to_string_pretty(p).unwrap_or_default());
        md.push_str("\n```\n\n");
    }
    if let Some(true) = gate_passed {
        md.push_str("**结论：通过（退出码 0）。**\n");
    } else if let Some(false) = gate_passed {
        md.push_str("**结论：预算不过（退出码 40）。**\n");
    } else {
        md.push_str("**结论：未做预算判定（退出码 0）。**\n");
    }
    let md_path = args.out.join("bench.md");
    fs::write(&md_path, md).map_err(|e| format!("写入 {} 失败：{e}", md_path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("engine-bench: {e}");
            return ExitCode::from(2);
        }
    };

    let below_min = args.warmup < MIN_WARMUP || args.iters < MIN_ITERS;
    if below_min && !args.allow_short {
        eprintln!(
            "engine-bench: 测量无效：warmup 必须 ≥{} 且 iters 必须 ≥{}（当前 warmup={} iters={}）；开发调试可加 --allow-short",
            MIN_WARMUP, MIN_ITERS, args.warmup, args.iters
        );
        return ExitCode::from(41);
    }
    if below_min {
        eprintln!(
            "engine-bench: 警告：--allow-short 下样本不足（warmup={} iters={}），结果不作验收",
            args.warmup, args.iters
        );
    }
    if cfg!(debug_assertions) && args.gate.is_some() {
        eprintln!("engine-bench: 测量无效：验收要求 release 构建，请使用 cargo build --release");
        return ExitCode::from(41);
    }

    let cases = match parse_cases(&args.cases) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("engine-bench: {e}");
            return ExitCode::from(41);
        }
    };
    let inputs = match build_inputs(&cases) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("engine-bench: {e}");
            return ExitCode::from(41);
        }
    };
    let schema = SchemaId::new(&args.schema);

    let mut results = Vec::with_capacity(args.repeats);
    for r in 0..args.repeats {
        if args.repeats > 1 {
            eprintln!("engine-bench: 第 {}/{} 轮测量…", r + 1, args.repeats);
        }
        // 多轮隔离：先清空工作集再开本轮独立 Workspace，避免上一轮残留计入本轮 PSS。
        if r > 0 {
            mem::trim_current();
        }
        // 每轮独立 Workspace：上一轮的词典切页随 unmap 释放，PSS 口径只反映本轮工作负载。
        let ws = match Workspace::open(&args.data) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("engine-bench: 打开数据失败：{e}");
                return ExitCode::from(41);
            }
        };
        if let Err(e) = Session::new(&ws, schema.clone(), SessionOptions::default(), None) {
            eprintln!("engine-bench: 创建会话失败（schema={}）：{e}", args.schema);
            return ExitCode::from(41);
        }
        match run_suite(&ws, &args, &schema, &inputs) {
            Ok(res) => results.push(res),
            Err(e) => {
                eprintln!("engine-bench: 测量失败：{e}");
                return ExitCode::from(41);
            }
        }
        drop(ws);
    }

    // 聚合：单轮直接取；多轮取各分位数的中位数（gate.determinism_samples 精神）。
    let per_repeat: Vec<BTreeMap<&'static str, Stats>> = results
        .iter()
        .map(|r| {
            series_of(r)
                .into_iter()
                .map(|(k, v)| (k, calc_stats(&v)))
                .collect()
        })
        .collect();
    let mut stats: BTreeMap<&'static str, Stats> = BTreeMap::new();
    if per_repeat.len() == 1 {
        stats = per_repeat[0].clone();
    } else {
        for key in per_repeat[0].keys().copied() {
            let list: Vec<Stats> = per_repeat
                .iter()
                .filter_map(|m| m.get(key).copied())
                .collect();
            stats.insert(key, median_stats(&list));
        }
    }

    // 样本有效性检查：主序列样本数不足视为测量无效（退出码 41）。
    let mut invalid: Vec<String> = Vec::new();
    let expect_min = |name: &str, min_n: usize| -> Option<String> {
        let n = stats.get(name).map(|s| s.n).unwrap_or(0);
        if n < min_n {
            Some(format!("{name} 样本数 {n} < 要求 {min_n}"))
        } else {
            None
        }
    };
    if !below_min {
        for (name, min_n) in [
            ("b1_text_short", args.iters),
            ("b2_text_long", args.iters),
            ("b3_short_text", args.iters),
            ("b3_long_text", args.iters),
            ("b4_page_select_long", args.iters),
            ("b5_all", args.iters),
            ("b6_session_new", args.iters),
        ] {
            if let Some(e) = expect_min(name, min_n) {
                invalid.push(e);
            }
        }
        if let Some(e) = expect_min("b2_backspace_long", (args.iters / 4).max(500)) {
            invalid.push(e);
        }
        if let Some(e) = expect_min("b6_first_step", (args.iters / 10).max(100)) {
            invalid.push(e);
        }
        if let Some(e) = expect_min("b6_open_first_candidate", 100) {
            invalid.push(e);
        }
    }
    if !invalid.is_empty() {
        eprintln!("engine-bench: 测量无效（样本不足）：{}", invalid.join("；"));
        return ExitCode::from(41);
    }

    let last = results.last().unwrap();
    let gate_value = match &args.gate {
        Some(p) => match fs::read_to_string(p)
            .map_err(|e| format!("读取 gate 文件 {} 失败：{e}", p.display()))
            .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| format!("解析 gate JSON 失败：{e}")))
        {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("engine-bench: {e}");
                return ExitCode::from(41);
            }
        },
        None => None,
    };

    let mult = gate_value
        .as_ref()
        .and_then(|g| g["gate"]["budget_multiplier_fail"].as_f64())
        .unwrap_or(1.2);

    let checks = match &gate_value {
        Some(g) if !below_min => match build_gate_checks(g, &stats, last.mem_after, last.mem_user10k) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("engine-bench: {e}");
                return ExitCode::from(41);
            }
        },
        _ => Vec::new(),
    };
    let gate_passed = if gate_value.is_some() && !below_min {
        Some(checks.iter().filter(|c| c.evaluated).all(|c| c.pass))
    } else {
        None
    };

    // 把 B1 输入条数补进报告：通过环境覆盖不了，直接重写 meta 不优雅；
    // 这里在写文件前由 write_outputs 接收 inputs 长度更直接（见下）。
    let profile = last.profile.as_ref();

    if let Err(e) = write_outputs(
        &args,
        &stats,
        &results,
        &checks,
        gate_value.as_ref(),
        gate_passed,
        mult,
        profile,
        inputs.b1_strings.len(),
    ) {
        eprintln!("engine-bench: {e}");
        return ExitCode::from(41);
    }

    println!(
        "engine-bench 完成：输出 {}/bench.json 与 bench.md；{}",
        args.out.display(),
        match gate_passed {
            Some(true) => "预算判定：通过",
            Some(false) => "预算判定：不通过",
            None => "未做预算判定",
        }
    );
    if let Some(false) = gate_passed {
        let failed: Vec<&str> = checks
            .iter()
            .filter(|c| c.evaluated && !c.pass)
            .map(|c| c.id.as_str())
            .collect();
        eprintln!("预算不过：{}", failed.join(", "));
        return ExitCode::from(40);
    }
    ExitCode::SUCCESS
}
