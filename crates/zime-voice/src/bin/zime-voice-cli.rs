//! zime-voice-cli：语音采集/识别的离线实测与调参工具。
//!
//! 子命令：
//! - `devices`：打印默认录音/播放设备 id
//! - `decode --model DIR --lib DIR --wav FILE [--realtime] [--threads N] [--hotwords S]`
//! - `bench  --model DIR --lib DIR --list TSV --out JSON [--realtime] [--threads N]`
//! - `mic    --model DIR --lib DIR [--loopback] [--seconds N] [--threads N] [--vad FILE]`

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zime_voice::capture::{self, Source, FRAME_SAMPLES};
use zime_voice::engine::{Engine, EngineConfig, OfflineConfig, OfflineEngine};
use zime_voice::resample::read_wav_mono16;
use zime_voice::lang;
use zime_voice::text::cer;

fn args_of() -> Vec<String> {
    std::env::args().skip(1).collect()
}

fn opt(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn json_escape(s: &str) -> String {
    let mut o = String::new();
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

struct DecodeResult {
    text: String,
    audio_ms: f64,
    onset_ms: f64,
    first_ms: f64,
    first_onset_ms: f64,
    final_ms: f64,
    decode_ms: f64,
    updates: u32,
    trace: Vec<(f64, f64, String)>,
}

/// 找出语音起点：10ms 帧 RMS 首次超过 0.01 的位置（毫秒）。
fn detect_onset_ms(samples: &[f32]) -> f64 {
    for (i, fr) in samples.chunks(160).enumerate() {
        if fr.len() < 160 {
            break;
        }
        let mut e = 0.0f32;
        for v in fr {
            e += v * v;
        }
        let rms = (e / fr.len() as f32).sqrt();
        if rms > 0.01 {
            return i as f64 * 10.0;
        }
    }
    -1.0
}

fn make_engine(args: &[String]) -> Result<(Arc<Engine>, f64), String> {
    let model = opt(args, "--model").ok_or("缺少 --model")?;
    let lib = opt(args, "--lib").ok_or("缺少 --lib")?;
    let mut cfg = EngineConfig::new(model, lib);
    cfg.num_threads = opt(args, "--threads").and_then(|v| v.parse().ok()).unwrap_or(2);
    if let Some(h) = opt(args, "--hotwords") {
        cfg.hotwords = h;
        cfg.decoding_method = "modified_beam_search".into();
    }
    if let Some(s) = opt(args, "--hotword-score") {
        if let Ok(v) = s.parse() {
            cfg.hotwords_score = v;
        }
    }
    let t0 = Instant::now();
    let e = Engine::new(&cfg)?;
    Ok((e, t0.elapsed().as_secs_f64() * 1000.0))
}

/// 实时节奏喂入：每 10ms 一帧，按墙钟对齐；返回首字/定稿延迟与最终文本。
fn decode_realtime(engine: &Arc<Engine>, samples: &[f32], realtime: bool) -> Result<DecodeResult, String> {
    let mut stream = engine.start()?;
    let audio_ms = samples.len() as f64 / 16.0;
    let t0 = Instant::now();
    let mut first_ms = -1.0f64;
    let mut decode_ms = 0.0f64;
    let mut updates = 0u32;
    let mut last_text = String::new();
    let trace_on = std::env::var("ZIME_TRACE").ok().as_deref() == Some("1");
    let mut trace: Vec<(f64, f64, String)> = Vec::new();

    let frame = FRAME_SAMPLES; // 10ms @16k
    let mut idx = 0usize;
    while idx < samples.len() {
        let end = (idx + frame).min(samples.len());
        if realtime {
            let target = Duration::from_micros(idx as u64 * 1000 / 16);
            let now = t0.elapsed();
            if target > now {
                std::thread::sleep(target - now);
            }
        }
        let d0 = Instant::now();
        let decoded = stream.feed(&samples[idx..end]);
        let dcost = d0.elapsed().as_secs_f64() * 1000.0;
        decode_ms += dcost;
        if decoded {
            let t = stream.text();
            if t != last_text {
                updates += 1;
                let wall = t0.elapsed().as_secs_f64() * 1000.0;
                if !t.is_empty() && first_ms < 0.0 {
                    first_ms = wall;
                }
                if trace_on {
                    trace.push((idx as f64 / 16.0, wall, t.clone()));
                }
                last_text = t;
            }
        }
        idx = end;
    }
    let t_end = Instant::now();
    let d0 = Instant::now();
    let text = stream.finish();
    decode_ms += d0.elapsed().as_secs_f64() * 1000.0;
    let final_ms = t_end.elapsed().as_secs_f64() * 1000.0;
    if text != last_text {
        updates += 1;
    }
    if trace_on {
        for (pos, wall, t) in &trace {
            eprintln!("trace audio={:.0}ms wall={:.0}ms text={}", pos, wall, t);
        }
        eprintln!("trace decode_total={:.1}ms final={:.1}ms", decode_ms, final_ms);
    }
    let onset_ms = detect_onset_ms(samples);
    let first_onset_ms = if first_ms >= 0.0 && onset_ms >= 0.0 { first_ms - onset_ms } else { -1.0 };
    Ok(DecodeResult { text, audio_ms, onset_ms, first_ms, first_onset_ms, final_ms, decode_ms, updates, trace })
}

fn cmd_devices() {
    match capture::list_endpoints() {
        Ok((i, o)) => println!("{{\"input\":\"{}\",\"output\":\"{}\"}}", json_escape(&i), json_escape(&o)),
        Err(e) => println!("{{\"error\":\"{}\"}}", json_escape(&e)),
    }
}

fn cmd_decode(args: &[String]) {
    let wav = match opt(args, "--wav") {
        Some(w) => w,
        None => {
            println!("{{\"ok\":false,\"error\":\"缺少 --wav\"}}");
            return;
        }
    };
    let (engine, load_ms) = match make_engine(args) {
        Ok(v) => v,
        Err(e) => {
            println!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e));
            return;
        }
    };
    let (samples, _) = match read_wav_mono16(std::path::Path::new(&wav)) {
        Ok(v) => v,
        Err(e) => {
            println!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e));
            return;
        }
    };
    let rt = has(args, "--realtime");
    match decode_realtime(&engine, &samples, rt) {
        Ok(r) => {
            println!(
                "{{\"ok\":true,\"mode\":\"{}\",\"text\":\"{}\",\"audio_ms\":{:.1},\"onset_ms\":{:.1},\"first_ms\":{:.1},\"first_onset_ms\":{:.1},\"final_ms\":{:.1},\"decode_ms\":{:.1},\"updates\":{},\"model_load_ms\":{:.1},\"sherpa\":\"{}\"}}",
                if rt { "realtime" } else { "fast" },
                json_escape(&r.text),
                r.audio_ms,
                r.onset_ms,
                r.first_ms,
                r.first_onset_ms,
                r.final_ms,
                r.decode_ms,
                r.updates,
                load_ms,
                json_escape(&engine.sherpa_version)
            );
        }
        Err(e) => println!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e)),
    }
}

fn cmd_bench(args: &[String]) {
    let list = match opt(args, "--list") {
        Some(v) => v,
        None => {
            println!("缺少 --list");
            return;
        }
    };
    let out = match opt(args, "--out") {
        Some(v) => v,
        None => {
            println!("缺少 --out");
            return;
        }
    };
    let (engine, load_ms) = match make_engine(args) {
        Ok(v) => v,
        Err(e) => {
            println!("引擎加载失败: {}", e);
            return;
        }
    };
    let rt = has(args, "--realtime");
    let base = std::path::Path::new(&list).parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let content = match std::fs::read_to_string(&list) {
        Ok(c) => c,
        Err(e) => {
            println!("读列表失败: {}", e);
            return;
        }
    };
    let mut items: Vec<String> = Vec::new();
    let mut total_err = 0usize;
    let mut total_ref = 0usize;
    let mut sum_first = 0.0;
    let mut sum_first_onset = 0.0;
    let mut sum_final = 0.0;
    let mut sum_decode = 0.0;
    let mut sum_audio = 0.0;
    let mut n_first = 0usize;
    let mut n = 0usize;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 4 {
            continue;
        }
        let (id, cat, reference, wavrel) = (parts[0], parts[1], parts[2], parts[3]);
        let wav = base.join(wavrel);
        let (samples, _) = match read_wav_mono16(&wav) {
            Ok(v) => v,
            Err(e) => {
                println!("skip {}: {}", id, e);
                continue;
            }
        };
        let r = match decode_realtime(&engine, &samples, rt) {
            Ok(v) => v,
            Err(e) => {
                println!("skip {}: {}", id, e);
                continue;
            }
        };
        let (d, rn, cr) = cer(reference, &r.text);
        total_err += d;
        total_ref += rn;
        if r.first_ms >= 0.0 {
            sum_first += r.first_ms;
            sum_first_onset += r.first_onset_ms;
            n_first += 1;
        }
        sum_final += r.final_ms;
        sum_decode += r.decode_ms;
        sum_audio += r.audio_ms;
        n += 1;
        items.push(format!(
            "{{\"id\":\"{}\",\"category\":\"{}\",\"ref\":\"{}\",\"hyp\":\"{}\",\"errors\":{},\"ref_len\":{},\"cer\":{:.4},\"audio_ms\":{:.1},\"onset_ms\":{:.1},\"first_ms\":{:.1},\"first_onset_ms\":{:.1},\"final_ms\":{:.1},\"decode_ms\":{:.1},\"updates\":{}}}",
            json_escape(id),
            json_escape(cat),
            json_escape(reference),
            json_escape(&r.text),
            d,
            rn,
            cr,
            r.audio_ms,
            r.onset_ms,
            r.first_ms,
            r.first_onset_ms,
            r.final_ms,
            r.decode_ms,
            r.updates
        ));
        println!(
            "[{}] {} CER={:.2}% first={:.0}ms final={:.0}ms  {} => {}",
            n, cat, cr * 100.0, r.first_ms, r.final_ms, reference, r.text
        );
    }
    let cer_all = if total_ref > 0 { total_err as f64 / total_ref as f64 } else { 0.0 };
    let summary = format!(
        "{{\"ok\":true,\"mode\":\"{}\",\"count\":{},\"threads\":{},\"model_load_ms\":{:.1},\"total_errors\":{},\"total_ref_chars\":{},\"cer\":{:.4},\"avg_first_ms\":{:.1},\"avg_first_onset_ms\":{:.1},\"first_measured\":{},\"avg_final_ms\":{:.1},\"avg_decode_ms\":{:.1},\"avg_audio_ms\":{:.1},\"rtf\":{:.4},\"sherpa\":\"{}\"}}",
        if rt { "realtime" } else { "fast" },
        n,
        engine.info.num_threads,
        load_ms,
        total_err,
        total_ref,
        cer_all,
        if n_first > 0 { sum_first / n_first as f64 } else { -1.0 },
        if n_first > 0 { sum_first_onset / n_first as f64 } else { -1.0 },
        n_first,
        if n > 0 { sum_final / n as f64 } else { -1.0 },
        if n > 0 { sum_decode / n as f64 } else { -1.0 },
        if n > 0 { sum_audio / n as f64 } else { -1.0 },
        if sum_audio > 0.0 { sum_decode / sum_audio } else { 0.0 },
        json_escape(&engine.sherpa_version)
    );
    let doc = format!("{{\"summary\":{},\"items\":[{}]}}", summary, items.join(","));
    if let Err(e) = std::fs::write(&out, doc) {
        println!("写 {} 失败: {}", out, e);
    }
    println!("{}", summary);
}

fn make_offline(args: &[String]) -> Result<(Arc<OfflineEngine>, f64), String> {
    let model = opt(args, "--model").ok_or("缺少 --model")?;
    let lib = opt(args, "--lib").ok_or("缺少 --lib")?;
    let mut cfg = OfflineConfig::new(model, lib);
    cfg.num_threads = opt(args, "--threads").and_then(|v| v.parse().ok()).unwrap_or(2);
    if let Some(l) = opt(args, "--lang") {
        cfg.language = l;
    }
    if has(args, "--no-itn") {
        cfg.use_itn = false;
    }
    let t0 = Instant::now();
    let e = OfflineEngine::new(&cfg)?;
    Ok((e, t0.elapsed().as_secs_f64() * 1000.0))
}

/// `offline`：单条 wav 整句精修识别（带耗时）。
fn cmd_offline(args: &[String]) {
    let wav = match opt(args, "--wav") {
        Some(w) => w,
        None => {
            println!("{{\"ok\":false,\"error\":\"缺少 --wav\"}}");
            return;
        }
    };
    let (engine, load_ms) = match make_offline(args) {
        Ok(v) => v,
        Err(e) => {
            println!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e));
            return;
        }
    };
    let (samples, _) = match read_wav_mono16(std::path::Path::new(&wav)) {
        Ok(v) => v,
        Err(e) => {
            println!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e));
            return;
        }
    };
    let t0 = Instant::now();
    let mut text = engine.transcribe(&samples).unwrap_or_default();
    let decode_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if has(args, "--post") {
        text = apply_post(&text, args);
    }
    println!(
        "{{\"ok\":true,\"text\":\"{}\",\"audio_ms\":{:.1},\"decode_ms\":{:.1},\"model_load_ms\":{:.1},\"sherpa\":\"{}\"}}",
        json_escape(&text),
        samples.len() as f64 / 16.0,
        decode_ms,
        load_ms,
        json_escape(&engine.sherpa_version)
    );
}

/// `bench-offline`：整句精修基准（CER + 平均识别耗时 + RTF）。
fn cmd_bench_offline(args: &[String]) {
    let list = match opt(args, "--list") {
        Some(v) => v,
        None => {
            println!("缺少 --list");
            return;
        }
    };
    let out = match opt(args, "--out") {
        Some(v) => v,
        None => {
            println!("缺少 --out");
            return;
        }
    };
    let (engine, load_ms) = match make_offline(args) {
        Ok(v) => v,
        Err(e) => {
            println!("引擎加载失败: {}", e);
            return;
        }
    };
    let base = std::path::Path::new(&list).parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let content = match std::fs::read_to_string(&list) {
        Ok(c) => c,
        Err(e) => {
            println!("读列表失败: {}", e);
            return;
        }
    };
    let mut items: Vec<String> = Vec::new();
    let mut total_err = 0usize;
    let mut total_ref = 0usize;
    let mut sum_decode = 0.0;
    let mut sum_audio = 0.0;
    let mut n = 0usize;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 4 {
            continue;
        }
        let (id, cat, reference, wavrel) = (parts[0], parts[1], parts[2], parts[3]);
        let wav = base.join(wavrel);
        let (samples, _) = match read_wav_mono16(&wav) {
            Ok(v) => v,
            Err(e) => {
                println!("skip {}: {}", id, e);
                continue;
            }
        };
        let d0 = Instant::now();
        let text = match engine.transcribe(&samples) {
            Ok(t) => t,
            Err(e) => {
                println!("skip {}: {}", id, e);
                continue;
            }
        };
        let decode_ms = d0.elapsed().as_secs_f64() * 1000.0;
        let text = if has(args, "--post") { apply_post(&text, args) } else { text };
        let audio_ms = samples.len() as f64 / 16.0;
        let (d, rn, cr) = cer(reference, &text);
        total_err += d;
        total_ref += rn;
        sum_decode += decode_ms;
        sum_audio += audio_ms;
        n += 1;
        items.push(format!(
            "{{\"id\":\"{}\",\"category\":\"{}\",\"ref\":\"{}\",\"hyp\":\"{}\",\"errors\":{},\"ref_len\":{},\"cer\":{:.4},\"audio_ms\":{:.1},\"decode_ms\":{:.1}}}",
            json_escape(id),
            json_escape(cat),
            json_escape(reference),
            json_escape(&text),
            d,
            rn,
            cr,
            audio_ms,
            decode_ms
        ));
        println!("[{}] {} CER={:.2}% {:.0}ms  {} => {}", n, cat, cr * 100.0, decode_ms, reference, text);
    }
    let cer_all = if total_ref > 0 { total_err as f64 / total_ref as f64 } else { 0.0 };
    let summary = format!(
        "{{\"ok\":true,\"mode\":\"offline\",\"count\":{},\"threads\":{},\"language\":\"{}\",\"use_itn\":{},\"model_load_ms\":{:.1},\"total_errors\":{},\"total_ref_chars\":{},\"cer\":{:.4},\"avg_decode_ms\":{:.1},\"avg_audio_ms\":{:.1},\"rtf\":{:.4},\"sherpa\":\"{}\"}}",
        n,
        engine_model_threads(args),
        json_escape(&opt(args, "--lang").unwrap_or_else(|| "auto".into())),
        if has(args, "--no-itn") { "false" } else { "true" },
        load_ms,
        total_err,
        total_ref,
        cer_all,
        if n > 0 { sum_decode / n as f64 } else { -1.0 },
        if n > 0 { sum_audio / n as f64 } else { -1.0 },
        if sum_audio > 0.0 { sum_decode / sum_audio } else { 0.0 },
        json_escape(&engine.sherpa_version)
    );
    let doc = format!("{{\"summary\":{},\"items\":[{}]}}", summary, items.join(","));
    if let Err(e) = std::fs::write(&out, doc) {
        println!("写 {} 失败: {}", out, e);
    }
    println!("{}", summary);
}

fn apply_post(text: &str, args: &[String]) -> String {
    match opt(args, "--lexicon") {
        Some(p) => {
            let lex = lang::load_lexicon_file(std::path::Path::new(&p));
            lang::finalize_with(text, &lex)
        }
        None => lang::finalize(text),
    }
}

/// `post`：对一段文本做语言层展示规范化（调参用）。
fn cmd_post(args: &[String]) {
    let text = opt(args, "--text").unwrap_or_default();
    println!("{}", apply_post(&text, args));
}

fn engine_model_threads(args: &[String]) -> i32 {
    opt(args, "--threads").and_then(|v| v.parse().ok()).unwrap_or(2)
}

fn cmd_mic(args: &[String]) {
    let (engine, _) = match make_engine(args) {
        Ok(v) => v,
        Err(e) => {
            println!("引擎加载失败: {}", e);
            return;
        }
    };
    let seconds: u64 = opt(args, "--seconds").and_then(|v| v.parse().ok()).unwrap_or(0);
    let loopback = has(args, "--loopback");
    let mut stream = match engine.start() {
        Ok(s) => s,
        Err(e) => {
            println!("创建流失败: {}", e);
            return;
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    if seconds > 0 {
        let s2 = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(seconds));
            s2.store(true, Ordering::Relaxed);
        });
    }
    let t0 = Instant::now();
    let mut last = String::new();
    let mut final_text = String::new();
    let mut err: Option<String> = None;
    {
        let mut on_frame = |f: &[f32]| -> bool {
            if stream.feed(f) {
                let t = stream.text();
                if t != last {
                    println!("[t={:>6.0}ms] {}", t0.elapsed().as_secs_f64() * 1000.0, t);
                    last = t;
                }
            }
            true
        };
        let src = if loopback { Source::Loopback } else { Source::Input };
        match capture::capture(src, stop.clone(), &mut on_frame) {
            Ok(()) => {
                final_text = stream.finish();
            }
            Err(e) => err = Some(e),
        }
    }
    if let Some(e) = err {
        println!("采集失败: {}", e);
    } else {
        println!("FINAL: {}", final_text);
    }
}

fn main() {
    let args = args_of();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let rest = if args.len() > 1 { &args[1..] } else { &[] };
    match cmd {
        "devices" => cmd_devices(),
        "decode" => cmd_decode(rest),
        "bench" => cmd_bench(rest),
        "offline" => cmd_offline(rest),
        "bench-offline" => cmd_bench_offline(rest),
        "post" => cmd_post(rest),
        "mic" => cmd_mic(rest),
        _ => {
            println!("用法: zime-voice-cli <devices|decode|bench|offline|bench-offline|post|mic> [选项]");
        }
    }
}
