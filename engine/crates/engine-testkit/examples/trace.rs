//! 临时诊断：逐字符测一个长输入的 step 与各阶段耗时。
use std::sync::Arc;
use std::time::Instant;

use engine_core::prof;
use engine_core::types::{Event, SchemaId, SessionOptions};
use engine_core::{Session, Workspace};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = args.get(1).map(|s| s.as_str()).unwrap_or("E:/test/engine/data");
    let raw = args
        .get(2)
        .map(|s| s.clone())
        .unwrap_or_else(|| "jintiantianqihenhaowomenyiqiqugongyuanwa".to_string());
    let ws = Workspace::open(std::path::Path::new(data)).unwrap();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    // 预热
    for ch in raw.chars() {
        let _ = s.step(Event::Text(Arc::from(ch.to_string().as_str())));
    }
    s.reset();
    for (i, ch) in raw.chars().enumerate() {
        prof::reset();
        prof::set_enabled(true);
        let t = Instant::now();
        let out = s.step(Event::Text(Arc::from(ch.to_string().as_str())));
        let dt = t.elapsed().as_secs_f64() * 1000.0;
        prof::set_enabled(false);
        if i + 1 >= raw.len() - 16 || dt > 0.2 {
            let mut parts = Vec::new();
            for (name, ns, calls) in prof::snapshot() {
                if ns > 0 {
                    parts.push(format!("{name}={:.3}ms/{}", ns as f64 / 1e6, calls));
                }
            }
            println!(
                "{:>2} len={:>2} dt={:.3}ms cand={} | {}",
                i + 1,
                i + 1,
                dt,
                out.page.len() + if out.page_info.has_next { 1 } else { 0 },
                parts.join(" ")
            );
        }
    }
}
