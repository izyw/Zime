//! 彩色 Emoji / 复杂符号文本绘制（DirectWrite 排版 + Direct2D DC 渲染目标）。
//!
//! 为什么不用 GDI：`DrawTextW` 对非 BMP 表情（U+1F000+）、变体选择符（FE0F）、
//! ZWJ 序列与键帽序列（20E3）无法做字体回退与彩色字形合成，候选栏里会显示成乱码/方框。
//! 这里只在候选项确实含 emoji/符号序列时切换到 DirectWrite 彩色文本路径，
//! 其余中文候选仍走原来的 GDI 路径，字形与基线完全不变。

#![allow(non_snake_case)]

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, ID2D1DCRenderTarget,
    ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;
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
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
    static FORMATS: RefCell<Vec<(i32, u32, bool, IDWriteTextFormat)>> = const { RefCell::new(Vec::new()) };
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
            *g = Some(Ctx { dw, d2d, rt: None });
        }
        f(g.as_mut().unwrap())
    })
}

fn format(px: i32, weight: u32, center: bool) -> Option<IDWriteTextFormat> {
    let px = px.max(8);
    if let Some((_, _, _, f)) = FORMATS.with(|c| {
        c.borrow()
            .iter()
            .find(|(p, w, c, _)| *p == px && *w == weight && *c == center)
            .cloned()
    }) {
        return Some(f);
    }
    let face: Vec<u16> = "Microsoft YaHei UI".encode_utf16().chain(std::iter::once(0)).collect();
    let locale: Vec<u16> = "zh-cn".encode_utf16().chain(std::iter::once(0)).collect();
    let f = with_ctx(|ctx| unsafe {
        ctx.dw
            .CreateTextFormat(
                PCWSTR(face.as_ptr()),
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
                let _ = f.SetTextAlignment(if center {
                    DWRITE_TEXT_ALIGNMENT_CENTER
                } else {
                    DWRITE_TEXT_ALIGNMENT_LEADING
                });
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                f
            })
    })?;
    FORMATS.with(|c| c.borrow_mut().push((px, weight, center, f.clone())));
    Some(f)
}

fn layout(
    text: &str,
    px: i32,
    weight: u32,
    max_w: f32,
    max_h: f32,
    center: bool,
) -> Option<IDWriteTextLayout> {
    let fmt = format(px, weight, center)?;
    let w: Vec<u16> = text.encode_utf16().collect();
    with_ctx(|ctx| unsafe { ctx.dw.CreateTextLayout(&w, &fmt, max_w, max_h).ok() })
}

/// 量宽（与绘制同一套 DirectWrite 排版，保证布局宽度足够）。
pub fn measure(text: &str, px: i32, weight: u32) -> i32 {
    let Some(l) = layout(text, px, weight, 4096.0, (px as f32) * 2.5 + 8.0, false) else {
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

/// 在 `rc` 内绘制文本（垂直居中、左对齐）；成功返回 true。
pub fn draw(dc: HDC, text: &str, rc: RECT, px: i32, weight: u32, color: (u8, u8, u8)) -> bool {
    draw_impl(dc, text, rc, px, weight, color, false)
}

/// 在 `rc` 内水平 + 垂直居中绘制文本（状态栏按钮字形用）；成功返回 true。
pub fn draw_center(dc: HDC, text: &str, rc: RECT, px: i32, weight: u32, color: (u8, u8, u8)) -> bool {
    draw_impl(dc, text, rc, px, weight, color, true)
}

fn draw_impl(
    dc: HDC,
    text: &str,
    rc: RECT,
    px: i32,
    weight: u32,
    color: (u8, u8, u8),
    center: bool,
) -> bool {
    let bw = (rc.right - rc.left).max(1) as f32;
    let bh = (rc.bottom - rc.top).max(1) as f32;
    // 居中时排版宽就取控件宽（多 8px 会把字形带偏 4px）；左对齐时多留 8px 防裁边
    let max_w = if center { bw } else { bw + 8.0 };
    let Some(l) = layout(text, px, weight, max_w, bh, center) else {
        log_once("emojitext: CreateTextLayout FAIL");
        return false;
    };
    let col = D2D1_COLOR_F {
        r: color.0 as f32 / 255.0,
        g: color.1 as f32 / 255.0,
        b: color.2 as f32 / 255.0,
        a: 1.0,
    };
    let ok = with_ctx(|ctx| unsafe {
        if ctx.rt.is_none() {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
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
        if rt.BindDC(dc, &rc).is_err() {
            return None;
        }
        let brush = rt.CreateSolidColorBrush(&col, None).ok()?;
        rt.BeginDraw();
        // BindDC 后渲染目标原点就是 rc 左上角，文本在 layout 内从 (0,0) 起排。
        rt.DrawTextLayout(
            Vector2::new(0.0, 0.0),
            &l,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        match rt.EndDraw(None, None) {
            Ok(()) => Some(()),
            Err(e) => {
                log_once(&format!("emojitext: EndDraw FAIL 0x{:08X}", e.code().0 as u32));
                None
            }
        }
    });
    ok.is_some()
}
