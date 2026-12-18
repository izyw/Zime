//! 抗锯齿小图形位图缓存：把每帧要画的固定样式小图形（更多折角、翻页尖角、焦点环、
//! 悬停底、图钉、溢出渐隐）第一次用 GDI+ 渲染进 32 位 DIB，之后每帧只用 GDI
//! `BitBlt`（不透明底）或 `AlphaBlend`（半透明渐隐）贴图。
//!
//! 为什么：GDI+ 每次调用都要新建路径/画刷并切进 GDI 表面，实测候选窗每帧 2~3 次调用
//! 合计 ≈1.9ms（首调用 ≈0.9ms + 其余每次 ≈0.5ms），占整帧重绘的一半；而命中缓存后
//! 一次内核贴图只要几微秒，且抗锯齿边缘与几何完全由首帧那次 GDI+ 渲染决定，视觉不变。
//!
//! 缓存条目只存像素缓冲（`Vec<u32>`），真正贴图时拷进本线程唯一一块 scratch DIB 再
//! BitBlt/AlphaBlend：GDI 对象数量恒定（1 DC + 1 位图），不会随缓存条目增长，
//! 也不会让句柄/GDI 计数随打字时长上升。
//!
//! 不透明图形直接铺背景色（`key.bg`）再 GDI+ 叠画，贴图用 `SRCCOPY`，不依赖 alpha 通道；
//! 渐隐需要压在文字之上，所以用 CPU 直接写预乘 BGRA 的 alpha 位图再 `AlphaBlend`。

#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC,
    DeleteObject, FillRect, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};

use crate::gfx::Gfx;

/// 缓存上限（每条只占堆内存：折角 <1KB、渐隐 3KB、圆角底最大 ≈60KB）
const CACHE_MAX: usize = 160;
/// scratch DIB 初始尺寸（候选窗内任何单个小图形都不超过此尺寸，超出才重建）
const SCRATCH_W: i32 = 512;
const SCRATCH_H: i32 = 160;

/// 缓存键：`kind` 区分图形种类；`p` 是几何参数（整数或半像素量化后的值）；`fg` 前景色、`bg` 底色。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub kind: u8,
    pub p: [i32; 8],
    pub fg: (u8, u8, u8),
    pub bg: (u8, u8, u8),
}

impl Key {
    pub fn new(kind: u8, p: &[i32], fg: (u8, u8, u8), bg: (u8, u8, u8)) -> Key {
        let mut a = [0i32; 8];
        for (i, v) in p.iter().take(8).enumerate() {
            a[i] = *v;
        }
        Key {
            kind,
            p: a,
            fg,
            bg,
        }
    }
}

struct Entry {
    key: Key,
    w: i32,
    h: i32,
    /// top-down 像素行，宽 `w`、高 `h`；不透明图形是 BGRX，渐隐是预乘 BGRA
    px: Vec<u32>,
}

struct Scratch {
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

thread_local! {
    static CACHE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    static SCRATCH: RefCell<Option<Scratch>> = const { RefCell::new(None) };
    static HITS: Cell<u32> = const { Cell::new(0) };
    static MISSES: Cell<u32> = const { Cell::new(0) };
}

/// 取走本线程累计的（命中次数, 未命中次数），剖析用。
pub fn prof_take() -> (u32, u32) {
    (HITS.with(|c| c.replace(0)), MISSES.with(|c| c.replace(0)))
}

fn lookup(key: Key, w: i32, h: i32) -> bool {
    let hit = CACHE.with(|c| {
        let cb = c.borrow();
        let Some(e) = cb.iter().find(|e| e.w == w && e.h == h && e.key == key) else {
            return false;
        };
        SCRATCH.with(|s| {
            let sb = s.borrow();
            let Some(sc) = sb.as_ref() else { return false };
            unsafe {
                copy_rows(e.px.as_ptr(), w, sc.bits, sc.w, w, h);
            }
            true
        })
    });
    hit
}

fn ensure_scratch(w: i32, h: i32) -> bool {
    SCRATCH.with(|c| {
        let mut b = c.borrow_mut();
        if let Some(s) = b.as_ref() {
            if s.w >= w && s.h >= h {
                return true;
            }
        }
        if let Some(old) = b.take() {
            unsafe {
                let _ = SelectObject(old.mem, old.old);
                let _ = DeleteObject(HGDIOBJ(old.bmp.0));
                let _ = DeleteDC(old.mem);
            }
        }
        let (nw, nh) = (w.max(SCRATCH_W), h.max(SCRATCH_H));
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: nw,
                    biHeight: -nh, // 负高度 = top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            match CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) => {
                    let old = SelectObject(mem, HGDIOBJ(bmp.0));
                    *b = Some(Scratch {
                        mem,
                        bmp,
                        old,
                        bits: bits as *mut u32,
                        w: nw,
                        h: nh,
                    });
                    true
                }
                Err(_) => {
                    let _ = DeleteDC(mem);
                    false
                }
            }
        }
    })
}

unsafe fn copy_rows(src: *const u32, src_stride: i32, dst: *mut u32, dst_stride: i32, w: i32, h: i32) {
    for y in 0..h {
        std::ptr::copy_nonoverlapping(
            src.add((y * src_stride) as usize),
            dst.add((y * dst_stride) as usize),
            w as usize,
        );
    }
}

fn fill_bg(mem: HDC, w: i32, h: i32, bg: (u8, u8, u8)) {
    unsafe {
        let br = CreateSolidBrush(COLORREF(
            bg.0 as u32 | ((bg.1 as u32) << 8) | ((bg.2 as u32) << 16),
        ));
        let rc = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        FillRect(mem, &rc, br);
        let _ = DeleteObject(br.into());
    }
}

fn bitblt_from_scratch(dc: HDC, x: i32, y: i32, w: i32, h: i32) {
    SCRATCH.with(|s| {
        if let Some(sc) = s.borrow().as_ref() {
            unsafe {
                let _ = BitBlt(dc, x, y, w, h, Some(sc.mem), 0, 0, SRCCOPY);
            }
        }
    });
}

/// 把缓存的抗锯齿小图形贴到 `dc` 的 (x, y)。`w×h` 是位图尺寸；首次用 `render` 在铺好
/// 底色 `key.bg` 的 scratch DIB 上画一遍并收进像素缓存，之后只 memcpy + BitBlt。
pub fn shape(
    dc: HDC,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    key: Key,
    render: impl FnOnce(&Gfx),
) -> bool {
    if w <= 0 || h <= 0 {
        return false;
    }
    if !ensure_scratch(w, h) {
        return false;
    }
    if lookup(key, w, h) {
        HITS.with(|c| c.set(c.get() + 1));
        bitblt_from_scratch(dc, x, y, w, h);
        return true;
    }
    MISSES.with(|c| c.set(c.get() + 1));
    let ok = SCRATCH.with(|s| {
        let sb = s.borrow();
        let Some(sc) = sb.as_ref() else { return false };
        fill_bg(sc.mem, w, h, key.bg);
        match Gfx::new(sc.mem) {
            Some(g) => {
                render(&g);
                drop(g);
            }
            None => return false,
        }
        // 把刚渲染的像素收进堆缓冲（scratch 之后会被其它图形覆盖）
        let mut px = vec![0u32; (w * h) as usize];
        unsafe {
            copy_rows(sc.bits, sc.w, px.as_mut_ptr(), w, w, h);
        }
        unsafe {
            let _ = BitBlt(dc, x, y, w, h, Some(sc.mem), 0, 0, SRCCOPY);
        }
        CACHE.with(|c| {
            let mut v = c.borrow_mut();
            if v.len() >= CACHE_MAX {
                let n = v.len() / 2;
                v.drain(..n);
            }
            v.push(Entry { key, w, h, px });
        });
        true
    });
    ok
}

/// 半透明水平线性渐变（溢出渐隐）：从左到右 alpha `a0 → a1`，颜色 `color`。
/// 预乘 BGRA 像素在 CPU 里直接写入 scratch DIB，按 (w,h,color,a0,a1) 缓存，之后一次 AlphaBlend。
pub fn fade(dc: HDC, r: RECT, color: (u8, u8, u8), a0: u8, a1: u8) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return false;
    }
    if !ensure_scratch(w, h) {
        return false;
    }
    let key = Key::new(250, &[a0 as i32, a1 as i32], color, (0, 0, 0));
    if lookup(key, w, h) {
        HITS.with(|c| c.set(c.get() + 1));
    } else {
        MISSES.with(|c| c.set(c.get() + 1));
        let stored = SCRATCH.with(|s| {
            let sb = s.borrow();
            let Some(sc) = sb.as_ref() else { return false };
            let (cr, cg, cb) = (color.0 as u32, color.1 as u32, color.2 as u32);
            let mut px = vec![0u32; (w * h) as usize];
            for x in 0..w {
                // 与 GDI+ 线性渐变一致：按像素中心 (x+0.5)/w 采样 alpha
                let af = a0 as f32 + (a1 as f32 - a0 as f32) * ((x as f32 + 0.5) / w as f32);
                let a = af.round().clamp(0.0, 255.0) as u32;
                let v = (a << 24)
                    | (((cr * a + 127) / 255) << 16)
                    | (((cg * a + 127) / 255) << 8)
                    | ((cb * a + 127) / 255);
                for y in 0..h {
                    px[(y * w + x) as usize] = v;
                }
            }
            unsafe {
                copy_rows(px.as_ptr(), w, sc.bits, sc.w, w, h);
            }
            CACHE.with(|c| {
                let mut v = c.borrow_mut();
                if v.len() >= CACHE_MAX {
                    let n = v.len() / 2;
                    v.drain(..n);
                }
                v.push(Entry { key, w, h, px });
            });
            true
        });
        if !stored {
            return false;
        }
    }
    SCRATCH.with(|s| {
        let sb = s.borrow();
        let Some(sc) = sb.as_ref() else { return };
        unsafe {
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = AlphaBlend(dc, r.left, r.top, w, h, sc.mem, 0, 0, w, h, bf);
        }
    });
    true
}
