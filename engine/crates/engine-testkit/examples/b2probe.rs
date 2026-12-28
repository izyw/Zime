//! 临时诊断：复刻 engine-bench B2 退格场景，输出最慢步分布（不启用 prof）。
use std::fs;
use std::sync::Arc;
use std::time::Instant;

use engine_core::types::{Event, SchemaId, SessionOptions};
use engine_core::{Session, Workspace};

fn main() {
    let data = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "E:/test/engine/data".to_string());
    let cases = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "docs/engine/cases/query.tsv".to_string());
    let text = fs::read_to_string(&cases).unwrap();
    let mut base: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 6 && f[1] == "C2" && f[4].len() >= 8 {
            base.push(f[4].to_string());
        }
    }
    eprintln!("C2 base count={}", base.len());
    let mut raws: Vec<String> = Vec::new();
    for start in 0..50usize {
        let mut s = String::new();
        let mut j = start;
        while s.len() < 20 {
            s.push_str(&base[j % base.len()]);
            j += 1;
        }
        if s.len() > 40 {
            s.truncate(40);
        }
        raws.push(s);
    }
    let ws = Workspace::open(std::path::Path::new(&data)).unwrap();
    let mut sess = Session::new(&ws, SchemaId::new("pinyin.full"), SessionOptions::default(), None).unwrap();
    let mut samples: Vec<(u64, usize, String, usize)> = Vec::new();
    for raw in &raws {
        sess.reset();
        let evs: Vec<Event> = raw
            .chars()
            .map(|c| Event::Text(Arc::from(c.to_string().as_str())))
            .collect();
        for ev in &evs {
            let _ = sess.step(ev.clone());
        }
        for k in 0..evs.len().min(16) {
            let remaining = evs.len() - k;
            let t = Instant::now();
            let o = sess.step(Event::Backspace);
            let dt = t.elapsed().as_nanos() as u64;
            let raw_prefix: String = raw.chars().take(remaining - 1).collect();
            samples.push((dt, remaining - 1, raw_prefix, o.page.len()));
        }
    }
    let mut sorted: Vec<u64> = samples.iter().map(|x| x.0).collect();
    sorted.sort_unstable();
    let n = sorted.len();
    let at = |p: f64| sorted[((p * n as f64).ceil() as usize).min(n) - 1] as f64 / 1e6;
    println!(
        "n={n} p50={:.4} p90={:.4} p99={:.4} max={:.4}",
        at(0.5),
        at(0.9),
        at(0.99),
        at(1.0)
    );
    samples.sort_by(|a, b| b.0.cmp(&a.0));
    for (dt, len, raw, page) in samples.iter().take(15) {
        println!(
            "{:.4}ms len={} page={} tail={} raw={}",
            *dt as f64 / 1e6,
            len,
            page,
            &raw[raw.len().saturating_sub(6)..],
            raw
        );
    }
}
