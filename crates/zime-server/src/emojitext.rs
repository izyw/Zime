//! 彩色 Emoji / 复杂符号文本绘制（DirectWrite 排版 + Direct2D DC 渲染目标）。
//!
//! 为什么不用 GDI：`DrawTextW` 对非 BMP 表情（U+1F000+）、变体选择符（FE0F）、
//! ZWJ 序列与键帽序列（20E3）无法做字体回退与彩色字形合成，候选栏里会显示成乱码/方框。
//! 这里只在候选项确实含 emoji/符号序列时切换到 DirectWrite 彩色文本路径，
//! 其余中文候选仍走原来的 GDI 路径，字形与基线完全不变。

#![allow(non_snake_case)]

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, ID2D1DCRenderTarget,
    ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PIXEL_GEOMETRY_RGB,
    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteRenderingParams, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC, DeleteObject,
    FillRect, GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows_numerics::Vector2;

/// 是否需要用 DirectWrite 彩色文本路径：含非 BMP 表情、常见符号区、变体选择符 / ZWJ / 键帽。
pub fn needs(s: &str) -> bool {
    s.chars().any(|c| {
        let u = c as u32;
        u >= 0x1F000
            || (0x2190..=0x2BFF).contains(&u)
            || matches!(u, 0xFE0F | 0x200D | 0x20E3)
    })
}

struct Ctx {
    dw: IDWriteFactory,
    d2d: ID2D1Factory,
    rt: Option<ID2D1DCRenderTarget>,
    /// 类 macOS 字体平滑参数：灰度 AA + 自然对称光栅化 + 略提高 gamma/对比度，让笔画更饱满细腻。
    params: Option<IDWriteRenderingParams>,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
    static FORMATS: RefCell<Vec<(i32, u32, u8, String, IDWriteTextFormat)>> = const { RefCell::new(Vec::new()) };
    static FAIL_LOGGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn log_once(msg: &str) {
    if !FAIL_LOGGED.with(|c| c.replace(true)) {
        crate::log(msg);
    }
}

fn with_ctx<R>(f: impl FnOnce(&mut Ctx) -> Option<R>) -> Option<R> {
    CTX.with(|cell| {
        let mut g = cell.borrow_mut();
        if g.is_none() {
            let dw: IDWriteFactory =
                unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
            let d2d: ID2D1Factory = unsafe {
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            }
            .ok()?;
            let params = unsafe {
                dw.CreateCustomRenderingParams(
                    1.8,
                    0.45,
                    0.0,
                    DWRITE_PIXEL_GEOMETRY_RGB,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                )
                .ok()
            };
            *g = Some(Ctx { dw, d2d, rt: None, params });
        }
        f(g.as_mut().unwrap())
    })
}

/// 默认字体族（未指定时与系统设置默认一致）。
pub const FACE_DEFAULT: &str = "Microsoft YaHei UI";
/// 文本对齐：0 左 / 1 居中 / 2 右。
pub const ALIGN_LEFT: u8 = 0;
pub const ALIGN_CENTER: u8 = 1;
pub const ALIGN_RIGHT: u8 = 2;

fn format(px: i32, weight: u32, align: u8, face: &str) -> Option<IDWriteTextFormat> {
    let px = px.max(8);
    if let Some((_, _, _, _, f)) = FORMATS.with(|c| {
        c.borrow()
            .iter()
            .find(|(p, w, a, fa, _)| *p == px && *w == weight && *a == align && fa == face)
            .cloned()
    }) {
        return Some(f);
    }
    let face_w: Vec<u16> = face.encode_utf16().chain(std::iter::once(0)).collect();
    let locale: Vec<u16> = "zh-cn".encode_utf16().chain(std::iter::once(0)).collect();
    let f = with_ctx(|ctx| unsafe {
        ctx.dw
            .CreateTextFormat(
                PCWSTR(face_w.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT(weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                px as f32,
                PCWSTR(locale.as_ptr()),
            )
            .ok()
            .map(|f| {
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = f.SetTextAlignment(match align {
                    ALIGN_CENTER => DWRITE_TEXT_ALIGNMENT_CENTER,
                    ALIGN_RIGHT => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    _ => DWRITE_TEXT_ALIGNMENT_LEADING,
                });
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                f
            })
    })?;
    FORMATS.with(|c| c.borrow_mut().push((px, weight, align, face.to_string(), f.clone())));
    Some(f)
}

fn layout(
    text: &str,
    px: i32,
    weight: u32,
    max_w: f32,
    max_h: f32,
    align: u8,
    face: &str,
) -> Option<IDWriteTextLayout> {
    let fmt = format(px, weight, align, face)?;
    let w: Vec<u16> = text.encode_utf16().collect();
    with_ctx(|ctx| unsafe { ctx.dw.CreateTextLayout(&w, &fmt, max_w, max_h).ok() })
}

/// 量宽（与绘制同一套 DirectWrite 排版，保证布局宽度足够）。
pub fn measure(text: &str, px: i32, weight: u32) -> i32 {
    measure_face(text, px, weight, FACE_DEFAULT)
}

/// 指定字体族的量宽：候选窗按「中文字体 / 拼音字体」设置量宽，与绘制同一套排版避免错位截断。
pub fn measure_face(text: &str, px: i32, weight: u32, face: &str) -> i32 {
    let Some(l) = layout(text, px, weight, 4096.0, (px as f32) * 2.5 + 8.0, ALIGN_LEFT, face) else {
        return 0;
    };
    let mut m = DWRITE_TEXT_METRICS::default();
    let ok = with_ctx(|ctx| unsafe {
        let _ = ctx;
        l.GetMetrics(&mut m).ok()
    })
    .is_some();
    if !ok {
        return 0;
    }
    m.widthIncludingTrailingWhitespace.ceil() as i32
}

/// 本线程唯一的 scratch 内存 DC（32 位 top-down DIB）。所有缓存条目只存堆上像素
/// （`Vec<u32>`），贴图时拷进这块 DIB 再 `BitBlt`：进程里 GDI 对象数恒定为 2 个，
/// 不随缓存条目增长（旧实现每条目一对 DC+位图，删到 57 条时 GDI 对象涨了 114 个）。
struct Dib {
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

struct Cached {
    text: String,
    px: i32,
    weight: u32,
    face: String,
    align: u8,
    color: (u8, u8, u8),
    bg: (u8, u8, u8),
    w: i32,
    h: i32,
    /// top-down 像素行（BGRX，不透明底色已铺好），宽 `w`、高 `h`
    pix: Vec<u32>,
}

thread_local! {
    static CACHE: RefCell<Vec<Cached>> = const { RefCell::new(Vec::new()) };
    static SCRATCH: RefCell<Option<Dib>> = const { RefCell::new(None) };
    static HITS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static MISSES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// 累计命中/未命中（剖析用，不随单次日志清零）
    static HITS_T: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static MISSES_T: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// 本线程 emoji 位图缓存的累计（命中, 未命中）次数，剖析用。
pub fn prof_totals() -> (u32, u32) {
    (HITS_T.with(|c| c.get()), MISSES_T.with(|c| c.get()))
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
        let (nw, nh) = (w.max(384), h.max(96));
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
                    *b = Some(Dib {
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

/// 带背景色缓存绘制（垂直居中，按 `align` 对齐，字体族 `face`）；成功返回 true。
/// `bg=Some(底色)` 时把绘制结果缓存为堆上像素（首帧用 DirectWrite + Direct2D 画到
/// scratch DIB，之后同一 (文本/字号/字重/字体/颜色/尺寸/底色/对齐) 直接 `BitBlt` 贴图，
/// 省掉每帧 1.3~3ms 的 `DrawTextLayout + EndDraw`）；`bg=None`（悬停/按下等圆角底）直接实时绘制。
/// 候选窗的全部文字（候选词、序号、组字串、页码、提示）与 emoji 统一走这条 DirectWrite 灰度 AA 路径。
pub fn draw_text(
    dc: HDC,
    text: &str,
    rc: RECT,
    px: i32,
    weight: u32,
    face: &str,
    color: (u8, u8, u8),
    align: u8,
    bg: Option<(u8, u8, u8)>,
) -> bool {
    let Some(bgc) = bg else {
        return draw_impl(dc, text, rc, px, weight, color, align, face);
    };
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);
    if !ensure_scratch(w, h) {
        return draw_impl(dc, text, rc, px, weight, color, align, face);
    }
    let hit = CACHE.with(|c| {
        let v = c.borrow();
        let Some(e) = v.iter().find(|e| {
            e.px == px
                && e.weight == weight
                && e.align == align
                && e.face == face
                && e.color == color
                && e.bg == bgc
                && e.w == w
                && e.h == h
                && e.text == text
        }) else {
            return false;
        };
        SCRATCH.with(|s| {
            let sb = s.borrow();
            let Some(d) = sb.as_ref() else { return false };
            unsafe {
                copy_rows(e.pix.as_ptr(), w, d.bits, d.w, w, h);
                let _ = BitBlt(dc, rc.left, rc.top, w, h, Some(d.mem), 0, 0, SRCCOPY);
            }
            true
        })
    });
    if hit {
        HITS.with(|c| c.set(c.get() + 1));
        HITS_T.with(|c| c.set(c.get() + 1));
        return true;
    }
    MISSES.with(|c| c.set(c.get() + 1));
    MISSES_T.with(|c| c.set(c.get() + 1));
    let done = SCRATCH.with(|s| {
        let sb = s.borrow();
        let Some(d) = sb.as_ref() else { return false };
        unsafe {
            let br = CreateSolidBrush(COLORREF(
                bgc.0 as u32 | ((bgc.1 as u32) << 8) | ((bgc.2 as u32) << 16),
            ));
            let bgrc = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            FillRect(d.mem, &bgrc, br);
            let _ = DeleteObject(br.into());
        }
        let ok = draw_impl(
            d.mem,
            text,
            RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            px,
            weight,
            color,
            align,
            face,
        );
        if !ok {
            return false;
        }
        unsafe {
            let _ = BitBlt(dc, rc.left, rc.top, w, h, Some(d.mem), 0, 0, SRCCOPY);
        }
        let mut pxv = vec![0u32; (w * h) as usize];
        unsafe {
            copy_rows(d.bits, d.w, pxv.as_mut_ptr(), w, w, h);
        }
        CACHE.with(|c| {
            let mut v = c.borrow_mut();
            if v.len() >= 512 {
                let n = v.len() / 2;
                v.drain(..n);
            }
            v.push(Cached {
                text: text.to_string(),
                px,
                weight,
                face: face.to_string(),
                align,
                color,
                bg: bgc,
                w,
                h,
                pix: pxv,
            });
        });
        true
    });
    done
}

/// 旧签名（emoji 候选项路径）：默认字体族、左对齐。
pub fn draw_bg(
    dc: HDC,
    text: &str,
    rc: RECT,
    px: i32,
    weight: u32,
    color: (u8, u8, u8),
    bg: Option<(u8, u8, u8)>,
) -> bool {
    draw_text(dc, text, rc, px, weight, FACE_DEFAULT, color, ALIGN_LEFT, bg)
}

/// 进程内首次 emoji 绘制的冷启动预热：提前建立 DWrite 工厂/文本格式、D2D DC 渲染目标
/// （渲染目标固定 SOFTWARE：DEFAULT 会建硬件 D3D 设备，实测 Intel 驱动在启动时为它预留
/// 约 90 MB 私有内存与 300 MB 提交内存；软件光栅化文本外观一致且色彩字形照常支持）
/// 与 emoji 字体回退表（首次 `BindDC` + 字体加载是 80~100 ms 级），在候选窗线程进入消息
/// 循环前调一次，把这次冷启动挪出用户按键热路径；之后每进程首次出现某个表情只剩字形光栅化。
/// 失败无副作用（后续 draw 会自行初始化）。
pub fn warmup(win_dc: Option<HDC>) {
    let sample = "😀👋👌👍❤️🔟🇨🇳→✓★";
    if ensure_scratch(420, 48) {
        SCRATCH.with(|s| {
            let sb = s.borrow();
            let Some(d) = sb.as_ref() else { return };
            let rc = RECT {
                left: 0,
                top: 0,
                right: 420,
                bottom: 48,
            };
            // 候选正文常见组合：常规字重 + 选中加粗，默认字号与放大字号（面板/单行）
            for (px, weight) in [(21, 400), (21, 700), (28, 400), (28, 700)] {
                let _ = draw_impl(d.mem, sample, rc, px, weight, (30, 30, 30), ALIGN_LEFT, FACE_DEFAULT);
            }
        });
    }
    // 真实绘制走的是候选窗自己的窗口 DC（BeginPaint），与内存 DC 不是同一个：
    // 实测首次在新 DC 上 BindDC 另有 15~30ms，这里提前绑一次把它也吃掉。
    if let Some(dc) = win_dc {
        let rc = RECT {
            left: 0,
            top: 0,
            right: 420,
            bottom: 48,
        };
        let _ = draw_impl(dc, "😀👋", rc, 21, 700, (30, 30, 30), ALIGN_LEFT, FACE_DEFAULT);
    }
}

/// 在 `rc` 内水平 + 垂直居中绘制文本（状态栏按钮字形用）；成功返回 true。
pub fn draw_center(dc: HDC, text: &str, rc: RECT, px: i32, weight: u32, color: (u8, u8, u8)) -> bool {
    draw_impl(dc, text, rc, px, weight, color, ALIGN_CENTER, FACE_DEFAULT)
}

fn prof_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ZIME_PROFILE").is_some())
}

fn draw_impl(
    dc: HDC,
    text: &str,
    rc: RECT,
    px: i32,
    weight: u32,
    color: (u8, u8, u8),
    align: u8,
    face: &str,
) -> bool {
    let t_all = std::time::Instant::now();
    let bw = (rc.right - rc.left).max(1) as f32;
    let bh = (rc.bottom - rc.top).max(1) as f32;
    // 居中/右对齐时排版宽就取控件宽（多 8px 会把字形带偏）；左对齐时多留 8px 防裁边
    let max_w = if align == ALIGN_LEFT { bw + 8.0 } else { bw };
    let Some(l) = layout(text, px, weight, max_w, bh, align, face) else {
        log_once("emojitext: CreateTextLayout FAIL");
        return false;
    };
    let t_layout = t_all.elapsed().as_secs_f64() * 1000.0;
    let t_bind0 = std::time::Instant::now();
    let mut t_bind = 0.0f64;
    let mut t_brush = 0.0f64;
    let mut t_draw = 0.0f64;
    let mut t_end = 0.0f64;
    let col = D2D1_COLOR_F {
        r: color.0 as f32 / 255.0,
        g: color.1 as f32 / 255.0,
        b: color.2 as f32 / 255.0,
        a: 1.0,
    };
    let ok = with_ctx(|ctx| unsafe {
        if ctx.rt.is_none() {
            // 固定 SOFTWARE：DEFAULT 会按可用硬件建 D3D11 设备，实测 Intel 驱动为此在启动期
            // 预留约 90 MB 私有内存；软件光栅化文本外观一致且彩色字形照常支持。
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            ctx.rt = ctx.d2d.CreateDCRenderTarget(&props).ok();
        }
        let rt = ctx.rt.as_ref()?;
        // 灰度抗锯齿：避免 ClearType 在圆角胶囊/深色底上出现彩色镶边
        let _ = rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        if let Some(p) = &ctx.params {
            let _ = rt.SetTextRenderingParams(p);
        }
        if rt.BindDC(dc, &rc).is_err() {
            return None;
        }
        t_bind = t_bind0.elapsed().as_secs_f64() * 1000.0;
        let tb = std::time::Instant::now();
        let brush = rt.CreateSolidColorBrush(&col, None).ok()?;
        t_brush = tb.elapsed().as_secs_f64() * 1000.0;
        let td = std::time::Instant::now();
        rt.BeginDraw();
        // BindDC 后渲染目标原点就是 rc 左上角，文本在 layout 内从 (0,0) 起排。
        rt.DrawTextLayout(
            Vector2::new(0.0, 0.0),
            &l,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        t_draw = td.elapsed().as_secs_f64() * 1000.0;
        let te = std::time::Instant::now();
        let r = match rt.EndDraw(None, None) {
            Ok(()) => Some(()),
            Err(e) => {
                log_once(&format!("emojitext: EndDraw FAIL 0x{:08X}", e.code().0 as u32));
                None
            }
        };
        t_end = te.elapsed().as_secs_f64() * 1000.0;
        r
    });
    if prof_on() {
        let hits = HITS.with(|c| c.replace(0));
        let misses = MISSES.with(|c| c.replace(0));
        crate::log(&format!(
            "EMOP layout={:.3} bind={:.3} brush={:.3} draw={:.3} end={:.3} total={:.3} hit={} miss={}",
            t_layout,
            t_bind,
            t_brush,
            t_draw,
            t_end,
            t_all.elapsed().as_secs_f64() * 1000.0,
            hits,
            misses
        ));
    }
    ok.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 软件渲染目标回归：彩色 emoji（应有彩色像素）与中文（应有深色像素）都要能画出来；
    /// 若误改回硬件渲染目标会重新拉起 D3D 设备占用大量私有内存，故锁定此路径。
    #[test]
    fn software_render_target_draws_text_and_color_emoji() {
        assert!(ensure_scratch(420, 48), "scratch DIB 创建失败");
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            for (text, want_color) in [("\u{1F600}\u{1F44B}", true), ("你好世界", false)] {
                let ok = draw_text(
                    dc,
                    text,
                    RECT {
                        left: 0,
                        top: 0,
                        right: 300,
                        bottom: 44,
                    },
                    28,
                    400,
                    FACE_DEFAULT,
                    (30, 30, 30),
                    ALIGN_LEFT,
                    Some((255, 255, 255)),
                );
                assert!(ok, "draw_text 失败: {}", text);
                let (mut colored, mut dark) = (0usize, 0usize);
                SCRATCH.with(|s| {
                    let sb = s.borrow();
                    let d = sb.as_ref().unwrap();
                    for y in 0..44 {
                        for x in 0..300 {
                            let p = *d.bits.add((y * d.w + x) as usize);
                            let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
                            if (r as i32 - g as i32).abs() > 40
                                || (g as i32 - b as i32).abs() > 40
                                || (r as i32 - b as i32).abs() > 40
                            {
                                colored += 1;
                            }
                            if r < 200 && g < 200 && b < 200 {
                                dark += 1;
                            }
                        }
                    }
                });
                if want_color {
                    assert!(colored > 80, "{} 彩色像素过少: {}", text, colored);
                }
                assert!(dark > 80, "{} 深色像素过少: {}", text, dark);
            }
            let _ = DeleteDC(dc);
        }
    }
}
