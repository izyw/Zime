//! 可选性能埋点（cargo feature `profile`，默认不编译真实计时）。
//!
//! 仅在基准工具的 `--profile` 阶段启用：通过 `timed(stage, ...)` 累计各阶段耗时；
//! 未启用时 `enabled()` 恒为 false，调用点会被编译器内联消掉，不影响验收测量。

pub const STAGE_SEGMENT: usize = 0;
pub const STAGE_TRANSLATE: usize = 1;
pub const STAGE_SORT: usize = 2;
pub const STAGE_PREEDIT: usize = 3;
pub const STAGE_PAGE: usize = 4;
pub const STAGE_LOOKUP: usize = 5;
pub const STAGE_BEAM: usize = 6;
pub const STAGE_EMIT: usize = 7;
pub const STAGE_COUNT: usize = 8;

pub const STAGE_NAMES: [&str; STAGE_COUNT] = [
    "segment", "translate", "sort", "preedit", "page", "lookup", "beam", "emit",
];

#[cfg(feature = "profile")]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    use super::STAGE_COUNT;

    static ENABLED: AtomicBool = AtomicBool::new(false);
    const ZERO: AtomicU64 = AtomicU64::new(0);
    static NS: [AtomicU64; STAGE_COUNT] = [ZERO; STAGE_COUNT];
    static CALLS: [AtomicU64; STAGE_COUNT] = [ZERO; STAGE_COUNT];

    #[inline(always)]
    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }

    pub fn set_enabled(v: bool) {
        ENABLED.store(v, Ordering::Relaxed);
    }

    pub fn reset() {
        for i in 0..STAGE_COUNT {
            NS[i].store(0, Ordering::Relaxed);
            CALLS[i].store(0, Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn add(stage: usize, ns: u64) {
        NS[stage].fetch_add(ns, Ordering::Relaxed);
        CALLS[stage].fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot() -> Vec<(String, u64, u64)> {
        (0..STAGE_COUNT)
            .map(|i| {
                (
                    super::STAGE_NAMES[i].to_string(),
                    NS[i].load(Ordering::Relaxed),
                    CALLS[i].load(Ordering::Relaxed),
                )
            })
            .collect()
    }

    #[inline(always)]
    pub fn timed<T>(stage: usize, f: impl FnOnce() -> T) -> T {
        if enabled() {
            let t = std::time::Instant::now();
            let r = f();
            add(stage, t.elapsed().as_nanos() as u64);
            r
        } else {
            f()
        }
    }
}

#[cfg(not(feature = "profile"))]
mod imp {
    #[inline(always)]
    pub fn enabled() -> bool {
        false
    }
    pub fn set_enabled(_v: bool) {}
    pub fn reset() {}
    pub fn snapshot() -> Vec<(String, u64, u64)> {
        Vec::new()
    }
    #[inline(always)]
    pub fn timed<T>(stage: usize, f: impl FnOnce() -> T) -> T {
        let _ = stage;
        f()
    }
}

pub use imp::*;
