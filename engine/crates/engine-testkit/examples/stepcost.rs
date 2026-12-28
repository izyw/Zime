//! 临时诊断：固定长输入逐键 step 的平均耗时（不启用 prof 埋点）。
use std::sync::Arc;
use std::time::Instant;

use engine_core::types::{Event, SchemaId, SessionOptions};
use engine_core::{Session, Workspace};

fn main() {
    let data = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "E:/test/engine/data".to_string());
    let raw = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "jintiantianqihenhaowomenyiqiqugongyuanwan".to_string());
    let ws = Workspace::open(std::path::Path::new(&data)).unwrap();
    let mut s = Session::new(
        &ws,
        SchemaId::new("pinyin.full"),
        SessionOptions::default(),
        None,
    )
    .unwrap();
    let events: Vec<Event> = raw
        .chars()
        .map(|c| Event::Text(Arc::from(c.to_string().as_str())))
        .collect();
    let rounds = 300usize;
    for _ in 0..20 {
        s.reset();
        for ev in &events {
            let _ = s.step(ev.clone());
        }
    }
    let t = Instant::now();
    let mut sink = 0usize;
    for _ in 0..rounds {
        s.reset();
        for ev in &events {
            let o = s.step(ev.clone());
            sink += o.page.len();
        }
    }
    let text_ms = t.elapsed().as_secs_f64() * 1000.0 / (rounds * events.len()) as f64;
    let t = Instant::now();
    let mut bs = 0usize;
    for _ in 0..rounds {
        s.reset();
        for ev in &events {
            let _ = s.step(ev.clone());
        }
        for _ in 0..16 {
            let o = s.step(Event::Backspace);
            bs += o.page.len();
        }
    }
    let bs_ms = t.elapsed().as_secs_f64() * 1000.0 / (rounds * 16) as f64;
    let _ = (sink, bs);
    // 参考：同一时刻跑一个固定算术循环，用于粗略判断 CPU 频率状态。
    let t = Instant::now();
    let mut y: u64 = 1;
    let mut i = 0u64;
    while i < 50_000_000 {
        y = std::hint::black_box(y.wrapping_add(1));
        i += 1;
    }
    let cal_ns = t.elapsed().as_secs_f64() * 1e9 / 50_000_000.0;
    println!(
        "stepcost text={:.4}ms/step backspace={:.4}ms/step cal={:.3}ns/iter y={}",
        text_ms, bs_ms, cal_ns, y
    );
}
