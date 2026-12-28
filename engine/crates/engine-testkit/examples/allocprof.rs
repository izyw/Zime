//! 临时诊断：统计长输入单步的堆分配次数与字节数。
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use engine_core::types::{Event, SchemaId, SessionOptions};
use engine_core::{Session, Workspace};

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(l.size(), Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(n, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Counting = Counting;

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
    // 预热到 raw 长度
    for ch in raw.chars() {
        let _ = s.step(Event::Text(Arc::from(ch.to_string().as_str())));
    }
    // 对最后一个字符（整串长度）重放：reset 后逐字输入，只统计最后一个字符 step
    let mut total_a = 0usize;
    let mut total_b = 0usize;
    for _ in 0..20 {
        s.reset();
        let chars: Vec<char> = raw.chars().collect();
        for (i, c) in chars.iter().enumerate() {
            if i + 1 == chars.len() {
                ALLOCS.store(0, Ordering::Relaxed);
                BYTES.store(0, Ordering::Relaxed);
            }
            let _ = s.step(Event::Text(Arc::from(c.to_string().as_str())));
            if i + 1 == chars.len() {
                total_a += ALLOCS.load(Ordering::Relaxed);
                total_b += BYTES.load(Ordering::Relaxed);
            }
        }
    }
    println!(
        "full-step allocs={} bytes={} (avg over 20)",
        total_a / 20,
        total_b / 20
    );
    // 退格一步（从全长退到 len-1）
    let mut ba = 0usize;
    let mut bb = 0usize;
    for _ in 0..20 {
        s.reset();
        for c in raw.chars() {
            let _ = s.step(Event::Text(Arc::from(c.to_string().as_str())));
        }
        ALLOCS.store(0, Ordering::Relaxed);
        BYTES.store(0, Ordering::Relaxed);
        let _ = s.step(Event::Backspace);
        ba += ALLOCS.load(Ordering::Relaxed);
        bb += BYTES.load(Ordering::Relaxed);
    }
    println!(
        "backspace-step allocs={} bytes={} (avg over 20)",
        ba / 20,
        bb / 20
    );
}
