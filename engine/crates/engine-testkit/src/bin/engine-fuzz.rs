//! 确定性随机事件序列 fuzz（acceptance.md §6）。
//!
//! `engine-fuzz --data <dir> --schema pinyin.full --steps 100000 --seed 1 [--out fuzz.json]`

use std::path::Path;
use std::process::ExitCode;

use engine_core::types::SessionOptions;
use engine_core::Workspace;
use engine_testkit::fuzz::run_fuzz;

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "engine-fuzz --data <dir> [--schema pinyin.full] [--steps 100000] [--seed 1] [--out <json>]"
        );
        return ExitCode::SUCCESS;
    }
    let Some(data) = flag(&args, "--data") else {
        eprintln!("engine-fuzz: 缺少 --data <dir>");
        return ExitCode::from(2);
    };
    let schema = flag(&args, "--schema").unwrap_or("pinyin.full");
    let steps: u64 = match flag(&args, "--steps").unwrap_or("100000").parse() {
        Ok(n) if n > 0 => n,
        _ => {
            eprintln!("engine-fuzz: --steps 非法");
            return ExitCode::from(2);
        }
    };
    let seed: u64 = match flag(&args, "--seed").unwrap_or("1").parse() {
        Ok(n) => n,
        Err(_) => {
            eprintln!("engine-fuzz: --seed 非法");
            return ExitCode::from(2);
        }
    };
    let ws = match Workspace::open(Path::new(data)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("engine-fuzz: 打开数据失败：{e}");
            return ExitCode::from(2);
        }
    };
    let report = match run_fuzz(&ws, schema, SessionOptions::default(), steps, seed) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("engine-fuzz: {e}");
            return ExitCode::from(2);
        }
    };
    let mut counts = serde_json::Map::new();
    for (k, v) in &report.counts {
        counts.insert(k.clone(), serde_json::Value::from(*v));
    }
    let json = serde_json::json!({
        "schema": "zime-engine-fuzz-v1",
        "tool": format!("engine-fuzz {}", env!("CARGO_PKG_VERSION")),
        "workspace_schema": schema,
        "seed": report.seed,
        "steps": report.steps,
        "events": report.events,
        "counts": counts,
        "panics": report.panics,
        "invariant_failures": report.invariant_failures,
        "unexpected_errors": report.unexpected_errors,
        "commit_steps": report.commit_steps,
        "commit_chars": report.commit_chars,
        "ok": report.ok(),
    });
    if let Some(out) = flag(&args, "--out") {
        if let Some(parent) = Path::new(out).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(out, serde_json::to_string_pretty(&json).unwrap_or_default()) {
            eprintln!("engine-fuzz: 写 {out} 失败：{e}");
            return ExitCode::from(2);
        }
    }
    if report.ok() {
        println!(
            "engine-fuzz 完成：{} 步（{} 事件），seed={}，提交 {} 步/{} 字，无不变量破坏",
            report.steps, report.events, seed, report.commit_steps, report.commit_chars
        );
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "engine-fuzz 失败：panics={} invariant_failures={} unexpected_errors={}",
            report.panics,
            report.invariant_failures.len(),
            report.unexpected_errors.len()
        );
        for f in report.invariant_failures.iter().take(10) {
            eprintln!("  invariant: {f}");
        }
        for f in report.unexpected_errors.iter().take(10) {
            eprintln!("  error: {f}");
        }
        ExitCode::from(1)
    }
}
