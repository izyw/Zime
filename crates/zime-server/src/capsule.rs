//! 语音胶囊（HUD / 按钮）：语音会话进行中，在屏幕水平居中、底部上方的位置浮出一枚胶囊，
//! 内部一族点状竖线随采集到的实时音量起伏（类似豆包输入法的语音输入提示）。
//! 悬停胶囊时在其上方浮出「结束对话」提示，点击胶囊即结束本次语音输入（提交当前草稿）。
//!
//! 设计：
//! - 独立顶层窗口线程（与状态栏同构），`WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
//!   | WS_EX_TOPMOST`：不抢焦点、不进任务栏 / Alt-Tab；分层窗口按 alpha 命中，胶囊周围透明区
//!   鼠标自动穿透到下层窗口，只有胶囊（以及悬停时的提示气泡）接收鼠标。
//! - 用 `UpdateLayeredWindow` 呈现自绘的预乘 32bpp BGRA 位图：胶囊圆角与点状竖线都走
//!   有向距离场（SDF）解析抗锯齿，任意 DPI 下边缘平滑；提示文字用 GDI 灰阶抗锯齿渲染到
//!   蒙版后按 alpha 合成进同一张预乘位图（不走 ClearType，避免彩边）。
//! - 会话生命周期由 `voice.rs` 驱动：`start()` 成功后 `show()`，`stop()` 收尾后 `hide()`；
//!   采集线程每帧把 RMS 音量交给 `set_level()`，窗口线程 16ms 定时器平滑电平并重绘波动，
//!   同时按光标位置更新悬停态（透明区收不到 WM_MOUSEMOVE 也不会漏掉离开）。
//! - 点击胶囊调用 `voice::end_from_capsule()`：运行中提交结束，启动中取消本次启动。
//!
//! 视觉（96 DPI 设计像素）：胶囊 128×34、全圆角；19 根竖线（静音时是 3×4.2 的圆点），
//! 说话时按电平与多频正弦相位拉高（最高 22）。配色跟随当前主题（见 `palette()`）：
//! 波形取强调色（默认朱砂）由提亮到原色的线性渐变；胶囊底色浅色主题为墨色、深色主题为
//! 墨夜表面色（94% 不透明，高对比为 100%）；悬停提示气泡用表面色 + 外描边 + 主文字色。
//! 窗口总高 64 = 提示气泡 24 + 间隔 6 + 胶囊 34；气泡 76×24 居中显示在胶囊上方。

#![allow(non_snake_case)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GetDC,
    GetMonitorInfoW, GetTextExtentPoint32W, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY,
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, HBITMAP, HDC, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetForegroundWindow,
    GetMessageW, GetSystemMetrics, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetCursor, SetTimer, SetWindowPos, ShowWindow,
    TranslateMessage, UpdateLayeredWindow, HWND_TOPMOST, IDC_HAND, MA_NOACTIVATE, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP, WM_DESTROY,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_SETCURSOR, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::theme;

// ---------------------------------------------------------------- 视觉常量（96 DPI 设计像素）

const DESIGN_W: f32 = 128.0;
/// 胶囊本体高度（设计像素）
const DESIGN_H: f32 = 34.0;
/// 分层窗口宽度：居中容纳最长 360 设计像素的语音实时预览气泡
const FRAME_W: f32 = 420.0;
/// 悬停提示文字与气泡（设计像素）：气泡 76×24、圆角 10（柔和气泡），居中浮在窗口顶部
const TIP_TEXT: &str = "结束对话";
const TIP_W: f32 = 76.0;
const TIP_H: f32 = 24.0;
const TIP_GAP: f32 = 6.0;
const TIP_RADIUS: f32 = 10.0;
const TIP_FONT: f32 = 12.5;
/// 语音实时预览草稿气泡（T10）：最大宽 360、最小宽 112、高 30、全圆角，显示流式草稿文本
const PREV_W: f32 = 360.0;
const PREV_MIN_W: f32 = 112.0;
const PREV_H: f32 = 30.0;
const PREV_GAP: f32 = 6.0;
const PREV_RADIUS: f32 = 15.0;
const PREV_FONT: f32 = 13.0;
/// 语音失败柔和提示气泡（T10 补齐）：独立显示，不依赖会话胶囊是否可见，数秒后自动消失
const BUBBLE_W: f32 = 360.0;
const BUBBLE_H: f32 = 56.0;
const BUBBLE_RADIUS: f32 = 10.0;
const BUBBLE_FONT: f32 = 12.5;
/// 窗口总设计高度：提示气泡 + 间隔 + 预览气泡 + 间隔 + 胶囊（胶囊贴窗口底边，底边位置与旧版一致）
const TOTAL_H: f32 = TIP_H + TIP_GAP + PREV_H + PREV_GAP + DESIGN_H;
/// 胶囊底边到工作区底边的间距（扣掉任务栏后的可用区域底部）
const GAP_BOTTOM: f32 = 14.0;
const DOTS: usize = 19;
const DOT_W: f32 = 3.0;
const DOT_GAP: f32 = 2.6;
/// 静音时竖线高度（略高于宽 = 圆点）
const DOT_BASE_H: f32 = 4.2;
/// 满电平时的最大竖线高度
const DOT_MAX_H: f32 = 22.0;
/// 气泡（提示 / 预览）不透明度上限（高对比模式下改为 1.0）：T10 柔和气泡从 0.98 降到 0.94
const TIP_BG_A: f32 = 0.94;

/// 胶囊调色板：全部从当前主题（`theme::cur()` / `theme::is_dark()` / 高对比）派生，
/// 不再写死近黑底与白色描边——浅色主题是墨色胶囊（纸上落墨），
/// 深色主题是墨夜表面胶囊，波形用强调色（默认朱砂）渐变，气泡用表面色 + 描边 + 墨字。
struct Palette {
    /// 胶囊底色
    pill: (f32, f32, f32),
    /// 悬停（可点击）时的胶囊底色
    pill_hover: (f32, f32, f32),
    pill_alpha: f32,
    /// 波形渐变两端：左（强调色向白提亮）/ 右（强调色原色）
    grad_l: (f32, f32, f32),
    grad_r: (f32, f32, f32),
    /// 悬停提示气泡：表面底、描边、文字
    tip_bg: (f32, f32, f32),
    tip_bg_a: f32,
    /// 描边强度（柔和气泡：非高对比下 0.6，高对比 1.0）
    ring_a: f32,
    tip_border: (f32, f32, f32),
    tip_text: (f32, f32, f32),
}

fn f3(c: (u8, u8, u8)) -> (f32, f32, f32) {
    (c.0 as f32, c.1 as f32, c.2 as f32)
}

fn mix8(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// 由主题 token 推导胶囊调色板（纯函数，可单测任意预设 / 深浅 / 高对比组合）。
/// 胶囊画在独立分层窗口上，不直接读全局主题，保证与候选窗 / 状态栏同一套 `theme::cur()` 值：
/// - 提示与预览气泡：表面底（非高对比 94% 柔和半透明）+ 向表面提亮一半的描边 + 墨字；
/// - 波形：强调色原色 → 向白提亮 18% 的渐变；
/// - 胶囊底：浅色主题落墨（`ink`），深色主题用表面（`surface`），悬停都向表面 / hover 提亮。
fn palette_from(t: theme::Tokens, dark: bool, hc: bool) -> Palette {
    let (pill, pill_hover) = if dark {
        (t.surface, t.hover)
    } else {
        // 浅色主题：墨色胶囊 + 悬停向纸白提亮 14%
        (t.ink, mix8(t.ink, t.surface, 0.14))
    };
    Palette {
        pill: f3(pill),
        pill_hover: f3(pill_hover),
        pill_alpha: if hc { 1.0 } else { 0.94 },
        grad_l: f3(mix8(t.accent, (255, 255, 255), 0.18)),
        grad_r: f3(t.accent),
        tip_bg: f3(t.surface),
        tip_bg_a: if hc { 1.0 } else { TIP_BG_A },
        ring_a: if hc { 1.0 } else { 0.6 },
        // 柔和气泡：描边向气泡底色提亮一半，边缘不再生硬
        tip_border: f3(mix8(t.border, t.surface, 0.5)),
        tip_text: f3(t.ink),
    }
}

fn palette() -> Palette {
    palette_from(theme::cur(), theme::is_dark(), theme::high_contrast())
}

/// 动画帧间隔（毫秒），约 60fps
const TICK_MS: u32 = 16;
const TIMER_TICK: usize = 1;
const WM_CAP_SHOW: u32 = WM_APP + 31;
const WM_CAP_HIDE: u32 = WM_APP + 32;
const WM_CAP_BUBBLE: u32 = WM_APP + 33;

// ---------------------------------------------------------------- 共享状态

static HWND_VAL: AtomicIsize = AtomicIsize::new(0);
/// 语音会话是否进行中（决定胶囊显示）
static SHOWN: AtomicBool = AtomicBool::new(false);
/// 语音实时预览草稿文本（T10）：由 voice.rs 节流更新，窗口线程据此绘制预览气泡
static DRAFT_TEXT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
/// 语音失败柔和提示气泡：(文本, 到期时刻)；与 SHOWN 会话态独立，胶囊隐藏时也可单独显示。
static BUBBLE: std::sync::Mutex<Option<(String, Instant)>> = std::sync::Mutex::new(None);
/// 最近一帧采集音频的 RMS（f32 bits，0 表示静音）
static LEVEL_RMS: AtomicU32 = AtomicU32::new(0);

fn hwnd() -> Option<HWND> {
    let v = HWND_VAL.load(Ordering::Acquire);
    if v == 0 {
        None
    } else {
        Some(HWND(v as *mut core::ffi::c_void))
    }
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------- 渲染（纯函数，可单测）

/// 按 DPI 比例换算的物理窗口尺寸（像素）：宽 128、高 64（含上方提示气泡区）。
pub fn frame_size(scale: f32) -> (i32, i32) {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    (
        (FRAME_W * s).round().max(1.0) as i32,
        (TOTAL_H * s).round().max(1.0) as i32,
    )
}

/// 提示文字蒙版（灰阶 alpha，0..255）：GDI 按物理像素渲染一次，之后每帧只做合成。
struct TipMask {
    w: usize,
    h: usize,
    a: Vec<u8>,
}

/// 用 GDI 把 `TIP_TEXT` 居中画到 mw×mh 的黑底 32bpp DIB，取亮度作为 alpha 蒙版。
/// 关闭 ClearType（ANTIALIASED_QUALITY），避免在深色底上出现彩色镶边。
unsafe fn build_tip_mask(scale: f32) -> Option<TipMask> {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let mw = (TIP_W * s).round().max(1.0) as i32;
    let mh = (TIP_H * s).round().max(1.0) as i32;
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    ReleaseDC(None, screen);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: mw,
            biHeight: -mh, // 负高度 = top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        return None;
    };
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        return None;
    }
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    std::ptr::write_bytes(bits as *mut u8, 0, (mw as usize) * (mh as usize) * 4);
    let face = wide_nul("Microsoft YaHei UI");
    let fpx = ((TIP_FONT * s).round() as i32).max(9);
    let font = CreateFontW(
        -fpx,
        0,
        0,
        0,
        500,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY,
        DEFAULT_PITCH.0 as u32,
        PCWSTR(face.as_ptr()),
    );
    let old_f = SelectObject(mem, HGDIOBJ(font.0));
    SetBkMode(mem, TRANSPARENT);
    SetTextColor(mem, COLORREF(0x00FF_FFFF));
    let mut wv: Vec<u16> = TIP_TEXT.encode_utf16().collect();
    let mut rc = RECT { left: 0, top: 0, right: mw, bottom: mh };
    DrawTextW(
        mem,
        &mut wv[..],
        &mut rc,
        DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
    );
    let mut a = vec![0u8; (mw as usize) * (mh as usize)];
    let src = std::slice::from_raw_parts(bits as *const u8, a.len() * 4);
    for (i, px) in src.chunks_exact(4).enumerate() {
        // 白字黑底，alpha 取 BGR 最大值（灰阶覆盖度）
        a[i] = px[0].max(px[1]).max(px[2]);
    }
    SelectObject(mem, old_f);
    let _ = DeleteObject(HGDIOBJ(font.0));
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    Some(TipMask { w: mw as usize, h: mh as usize, a })
}

/// 语音实时预览气泡蒙版（T10）：按草稿文本量宽（112..=360 设计像素）并左对齐单行绘制，
/// 超长用省略号收尾；返回与 `TipMask` 同构的灰阶 alpha 蒙版。
unsafe fn build_preview_mask(text: &str, scale: f32) -> Option<TipMask> {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    if text.trim().is_empty() {
        return None;
    }
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    ReleaseDC(None, screen);
    let face = wide_nul("Microsoft YaHei UI");
    let fpx = ((PREV_FONT * s).round() as i32).max(9);
    let font = CreateFontW(
        -fpx,
        0,
        0,
        0,
        500,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY,
        DEFAULT_PITCH.0 as u32,
        PCWSTR(face.as_ptr()),
    );
    let old_f = SelectObject(mem, HGDIOBJ(font.0));
    let wv: Vec<u16> = text.encode_utf16().collect();
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(mem, &wv, &mut sz);
    let pad = (12.0 * s).round() as i32;
    let max_px = (PREV_W * s).round().max(1.0) as i32;
    let bh = (PREV_H * s).round().max(1.0) as i32;
    let bw = (sz.cx + pad * 2)
        .max((PREV_MIN_W * s).round() as i32)
        .min(max_px)
        .max(1);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh, // 负高度 = top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        SelectObject(mem, old_f);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteDC(mem);
        return None;
    };
    if bits.is_null() {
        SelectObject(mem, old_f);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        return None;
    }
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    std::ptr::write_bytes(bits as *mut u8, 0, (bw as usize) * (bh as usize) * 4);
    SetBkMode(mem, TRANSPARENT);
    SetTextColor(mem, COLORREF(0x00FF_FFFF));
    let mut wv_draw = wv.clone();
    let mut rc = RECT { left: pad, top: 0, right: bw - pad, bottom: bh };
    DrawTextW(
        mem,
        &mut wv_draw[..],
        &mut rc,
        DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    let mut a = vec![0u8; (bw as usize) * (bh as usize)];
    let src = std::slice::from_raw_parts(bits as *const u8, a.len() * 4);
    for (i, px) in src.chunks_exact(4).enumerate() {
        a[i] = px[0].max(px[1]).max(px[2]);
    }
    SelectObject(mem, old_f);
    let _ = DeleteObject(HGDIOBJ(font.0));
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    Some(TipMask { w: bw as usize, h: bh as usize, a })
}

/// 语音失败柔和提示气泡蒙版（T10 补齐）：固定宽 360 × 高 56 设计像素，
/// 自动换行最多容纳 160 字，超长截断；与 `TipMask` 同构的灰阶 alpha 蒙版。
unsafe fn build_bubble_mask(text: &str, scale: f32) -> Option<TipMask> {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let clean: String = text.chars().filter(|&c| c != '\r').take(160).collect();
    if clean.trim().is_empty() {
        return None;
    }
    let bw = (BUBBLE_W * s).round().max(1.0) as i32;
    let bh = (BUBBLE_H * s).round().max(1.0) as i32;
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    ReleaseDC(None, screen);
    let face = wide_nul("Microsoft YaHei UI");
    let fpx = ((BUBBLE_FONT * s).round() as i32).max(9);
    let font = CreateFontW(
        -fpx, 0, 0, 0, 500, 0, 0, 0,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY, DEFAULT_PITCH.0 as u32, PCWSTR(face.as_ptr()),
    );
    let old_f = SelectObject(mem, HGDIOBJ(font.0));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        SelectObject(mem, old_f);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteDC(mem);
        return None;
    };
    if bits.is_null() {
        SelectObject(mem, old_f);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        return None;
    }
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    std::ptr::write_bytes(bits as *mut u8, 0, (bw as usize) * (bh as usize) * 4);
    SetBkMode(mem, TRANSPARENT);
    SetTextColor(mem, COLORREF(0x00FF_FFFF));
    let mut wv: Vec<u16> = clean.encode_utf16().collect();
    let pad = (12.0 * s).round() as i32;
    let mut rc = RECT { left: pad, top: 0, right: bw - pad, bottom: bh };
    DrawTextW(mem, &mut wv[..], &mut rc, DT_WORDBREAK | DT_VCENTER | DT_LEFT | DT_NOPREFIX);
    let mut a = vec![0u8; (bw as usize) * (bh as usize)];
    let src = std::slice::from_raw_parts(bits as *const u8, a.len() * 4);
    for (i, px) in src.chunks_exact(4).enumerate() {
        a[i] = px[0].max(px[1]).max(px[2]);
    }
    SelectObject(mem, old_f);
    let _ = DeleteObject(HGDIOBJ(font.0));
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    Some(TipMask { w: bw as usize, h: bh as usize, a })
}

/// 通用气泡合成：把灰阶文字蒙版所在圆角气泡合成到预乘 BGRA 缓冲的指定纵向位置。
fn composite_bubble(
    buf: &mut [u8],
    w: usize,
    h: usize,
    scale: f32,
    mask: &TipMask,
    pal: &Palette,
    top_design: f32,
    radius_design: f32,
    bg_a: f32,
    ring_a: f32,
) {
    if buf.len() < w * h * 4 || mask.w == 0 || mask.h == 0 {
        return;
    }
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let mw = mask.w.min(w);
    let mh = mask.h.min(h);
    if mw == 0 || mh == 0 {
        return;
    }
    let bx = (w - mw) / 2;
    let by = (top_design * s).round().max(0.0) as usize;
    if by >= h {
        return;
    }
    let mh = mh.min(h - by);
    let bw = mw as f32;
    let bh = mh as f32;
    let cx = bw * 0.5;
    let cy = bh * 0.5;
    let r = (radius_design * s).min(bh * 0.5).max(0.0);
    let ring_w = s.max(1.0);
    for my in 0..mh {
        let py = my as f32 + 0.5;
        for mx in 0..mw {
            let px = mx as f32 + 0.5;
            let d = sd_round_rect(px, py, cx, cy, bw * 0.5, bh * 0.5, r);
            let fill_cov = (0.5 - d).clamp(0.0, 1.0) * bg_a;
            // 1px 描边：柔和气泡按 ring_a 减淡（高对比下保持实线）
            let ring = (1.0 - (d.abs() / ring_w)).clamp(0.0, 1.0) * ring_a;
            let ta = mask.a[my * mask.w + mx] as f32 / 255.0;
            if fill_cov <= 0.0 && ring <= 0.0 && ta <= 0.0 {
                continue;
            }
            let off = ((by + my) * w + (bx + mx)) * 4;
            // 以预乘 alpha 的 over 合成逐层叠加：气泡底 → 描边 → 文字
            let mut pr = buf[off + 2] as f32 / 255.0;
            let mut pg = buf[off + 1] as f32 / 255.0;
            let mut pb = buf[off] as f32 / 255.0;
            let mut pa = buf[off + 3] as f32 / 255.0;
            let layers: [(f32, f32, f32, f32); 3] = [
                (pal.tip_bg.0 / 255.0, pal.tip_bg.1 / 255.0, pal.tip_bg.2 / 255.0, fill_cov),
                (pal.tip_border.0 / 255.0, pal.tip_border.1 / 255.0, pal.tip_border.2 / 255.0, ring),
                (pal.tip_text.0 / 255.0, pal.tip_text.1 / 255.0, pal.tip_text.2 / 255.0, ta),
            ];
            for (lr, lg, lb, la) in layers {
                if la <= 0.0 {
                    continue;
                }
                let inv = 1.0 - la;
                pr = lr * la + pr * inv;
                pg = lg * la + pg * inv;
                pb = lb * la + pb * inv;
                pa = la + pa * inv;
            }
            buf[off] = (pb * 255.0).round().clamp(0.0, 255.0) as u8;
            buf[off + 1] = (pg * 255.0).round().clamp(0.0, 255.0) as u8;
            buf[off + 2] = (pr * 255.0).round().clamp(0.0, 255.0) as u8;
            buf[off + 3] = (pa * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// 把悬停提示（气泡 + 文字）合成到预乘 BGRA 缓冲的顶部区域（y=0）。
fn composite_tip(buf: &mut [u8], w: usize, h: usize, scale: f32, mask: &TipMask, pal: &Palette) {
    composite_bubble(buf, w, h, scale, mask, pal, 0.0, TIP_RADIUS, pal.tip_bg_a, pal.ring_a);
}

/// 把语音实时预览草稿气泡合成到胶囊上方（提示区之下）的预览区域。
fn composite_preview(buf: &mut [u8], w: usize, h: usize, scale: f32, mask: &TipMask, pal: &Palette) {
    composite_bubble(
        buf,
        w,
        h,
        scale,
        mask,
        pal,
        TIP_H + TIP_GAP,
        PREV_RADIUS,
        pal.tip_bg_a,
        pal.ring_a,
    );
}

/// 采集 RMS → 显示电平 0..1：语音 RMS 约 0.016（中位）~ 0.27（响）。
/// 只要能听清（RMS ≥ 0.012 左右）电平就接近满幅，让轻声也呈现大幅波动；满幅封顶 1。
pub fn level_from_rms(rms: f32) -> f32 {
    let x = (rms * 32.0).clamp(0.0, 1.0);
    x.sqrt()
}

/// 第 i 根竖线的水平中心（物理像素）。
fn dot_cx(i: usize, w: f32, scale: f32) -> f32 {
    let pitch = (DOT_W + DOT_GAP) * scale;
    let total = (DOTS as f32 * DOT_W + (DOTS as f32 - 1.0) * DOT_GAP) * scale;
    w * 0.5 - total * 0.5 + DOT_W * scale * 0.5 + i as f32 * pitch
}

/// 第 i 根竖线在当前电平 / 时间下的高度（逻辑像素）。
fn dot_height(i: usize, level: f32, t: f32) -> f32 {
    let n = DOTS as f32;
    let c = (i as f32 - (n - 1.0) * 0.5) / ((n - 1.0) * 0.5); // -1（左）.. 1（右）
    // 中间高、两端略矮；衰减调小，避免两端竖线几乎看不出波动
    let env = 1.0 - 0.18 * c * c;
    let fi = i as f32;
    let osc = 0.5
        + 0.5
            * (0.55 * (t * 9.4 + fi * 0.75).sin()
                + 0.30 * (t * 15.1 - fi * 1.05 + 0.7).sin()
                + 0.15 * (t * 4.7 + fi * 1.45 + 1.9).sin());
    // 波谷抬高到 0.42：任何时刻都有明显高低起伏
    let wave = (0.42 + 0.58 * osc).clamp(0.0, 1.0);
    // 开方压缩：中低电平（轻声）也尽量贴近满幅波动
    let amp = level.clamp(0.0, 1.0).sqrt();
    DOT_BASE_H + (DOT_MAX_H - DOT_BASE_H) * amp * env * wave
}

/// 圆角矩形有向距离场（负 = 内部）。
#[inline]
fn sd_round_rect(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let r = r.min(hw).min(hh).max(0.0);
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    let ax = qx.max(0.0);
    let ay = qy.max(0.0);
    (ax * ax + ay * ay).sqrt() + qx.max(qy).min(0.0) - r
}

/// 画一帧到预乘 BGRA 缓冲（长度需 ≥ w*h*4）。`level` 为 0..1 显示电平，`t` 为秒，
/// `hover` 为真时胶囊底提亮（悬停可点击态）；胶囊画在窗口底部 34 设计像素内，
/// 上方留给提示气泡（由 `composite_tip` 叠加）。配色取当前主题的调色板。
pub fn render_frame(buf: &mut [u8], w: usize, h: usize, scale: f32, level: f32, t: f32, hover: bool) {
    render_frame_with(buf, w, h, scale, level, t, hover, &palette());
}

fn render_frame_with(
    buf: &mut [u8],
    w: usize,
    h: usize,
    scale: f32,
    level: f32,
    t: f32,
    hover: bool,
    pal: &Palette,
) {
    let need = w * h * 4;
    if buf.len() < need {
        return;
    }
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    for b in &mut buf[..need] {
        *b = 0;
    }
    let wf = w as f32;
    let hf = h as f32;
    let cx = wf * 0.5;
    let pill_h = DESIGN_H * s;
    let pill_top = hf - pill_h;
    let cy = pill_top + pill_h * 0.5;
    let pill_hw = (DESIGN_W * s) * 0.5;
    let pill_hh = pill_h * 0.5;
    let pill_r = pill_hh;
    let pill_rgb = if hover { pal.pill_hover } else { pal.pill };

    // 预先算每根竖线的几何与颜色（19 根，极小）
    let dot_hw = DOT_W * 0.5 * s;
    let mut geom: [(f32, f32, f32); DOTS] = [(0.0, 0.0, 0.0); DOTS]; // cx, half_h, r
    let mut col: [(f32, f32, f32); DOTS] = [(0.0, 0.0, 0.0); DOTS];
    for i in 0..DOTS {
        let hh = (dot_height(i, level, t) * s * 0.5).max(dot_hw);
        geom[i] = (dot_cx(i, wf, s), hh, dot_hw.min(hh));
        let f = i as f32 / (DOTS as f32 - 1.0).max(1.0);
        col[i] = (
            pal.grad_l.0 + (pal.grad_r.0 - pal.grad_l.0) * f,
            pal.grad_l.1 + (pal.grad_r.1 - pal.grad_l.1) * f,
            pal.grad_l.2 + (pal.grad_r.2 - pal.grad_l.2) * f,
        );
    }

    // 胶囊上方区域保持全透明（分层窗口按 alpha 命中，透明处鼠标穿透）
    let y0 = (pill_top.floor() as isize - 1).max(0) as usize;
    for y in y0..h {
        let py = y as f32 + 0.5;
        for x in 0..w {
            let px = x as f32 + 0.5;
            // 先画胶囊底
            let pd = sd_round_rect(px, py, cx, cy, pill_hw, pill_hh, pill_r);
            let pcover = (0.5 - pd).clamp(0.0, 1.0) * pal.pill_alpha;
            let mut r = pill_rgb.0 * pcover;
            let mut g = pill_rgb.1 * pcover;
            let mut b = pill_rgb.2 * pcover;
            let mut a = pcover;
            if pcover > 0.0 || pd < 1.0 {
                // 再叠点状竖线（从左到右渐变，带抗锯齿）
                for i in 0..DOTS {
                    let (dcx, dhh, dr) = geom[i];
                    if (px - dcx).abs() > dot_hw + 1.5 || (py - cy).abs() > dhh + 1.5 {
                        continue;
                    }
                    let d = sd_round_rect(px, py, dcx, cy, dot_hw, dhh, dr);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let inv = 1.0 - cov;
                    r = col[i].0 * cov + r * inv;
                    g = col[i].1 * cov + g * inv;
                    b = col[i].2 * cov + b * inv;
                    a = cov + a * inv;
                }
            }
            let off = (y * w + x) * 4;
            buf[off] = b.round().clamp(0.0, 255.0) as u8;
            buf[off + 1] = g.round().clamp(0.0, 255.0) as u8;
            buf[off + 2] = r.round().clamp(0.0, 255.0) as u8;
            buf[off + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

// ---------------------------------------------------------------- 窗口线程内状态

struct Win {
    mem_dc: Option<HDC>,
    bmp: Option<HBITMAP>,
    bits: *mut u8,
    w: i32,
    h: i32,
    scale: f32,
    x: i32,
    y: i32,
    /// 平滑后的显示电平
    lvl: f32,
    t0: Instant,
    last_tick: Instant,
    /// 光标是否在胶囊上（悬停显示「结束对话」）
    hovered: bool,
    /// 左键在胶囊上按下、尚未松开
    pressed: bool,
    /// 提示文字蒙版（按 DPI 懒生成）
    tip: Option<TipMask>,
    /// 语音实时预览蒙版与对应草稿（T10）
    draft_mask: Option<TipMask>,
    draft_text: String,
    draft_scale: f32,
    /// 语音失败柔和提示气泡蒙版与文本（T10 补齐）
    bubble_mask: Option<TipMask>,
    bubble_text: String,
    bubble_scale: f32,
}

impl Win {
    fn new() -> Self {
        Win {
            mem_dc: None,
            bmp: None,
            bits: std::ptr::null_mut(),
            w: 0,
            h: 0,
            scale: 1.0,
            x: 0,
            y: 0,
            lvl: 0.0,
            t0: Instant::now(),
            last_tick: Instant::now(),
            hovered: false,
            pressed: false,
            tip: None,
            draft_mask: None,
            draft_text: String::new(),
            draft_scale: 0.0,
            bubble_mask: None,
            bubble_text: String::new(),
            bubble_scale: 0.0,
        }
    }

    unsafe fn free(&mut self) {
        if let Some(dc) = self.mem_dc.take() {
            let _ = DeleteDC(dc);
        }
        if let Some(bmp) = self.bmp.take() {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        self.bits = std::ptr::null_mut();
        self.w = 0;
        self.h = 0;
    }
}

thread_local! {
    static WIN: RefCell<Win> = RefCell::new(Win::new());
}

fn dpi_scale(h: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(h) };
    if dpi > 0 {
        dpi as f32 / 96.0
    } else {
        1.0
    }
}

/// 前台窗口所在显示器的可用工作区（扣掉任务栏）。
fn fg_work_area() -> RECT {
    unsafe {
        let fg = GetForegroundWindow();
        let mon = if fg.0.is_null() {
            MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
        } else {
            MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
        };
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        }
    }
}

/// 底部居中几何：返回 (x, y, w, h)。
fn place_rect(rc: &RECT, scale: f32) -> (i32, i32, i32, i32) {
    let (w, h) = frame_size(scale);
    let gap = (GAP_BOTTOM * scale).round() as i32;
    let x = rc.left + ((rc.right - rc.left) - w) / 2;
    let y = rc.bottom - h - gap;
    (x, y, w, h)
}

/// 按当前 (x,y,w,h,scale) 重建/复用 DIB 缓冲。成功后 `Win` 内 bits 指向 w*h*4 字节。
unsafe fn ensure_buffer(c: &mut Win) -> bool {
    if !c.bits.is_null() && c.mem_dc.is_some() && c.bmp.is_some() {
        return true;
    }
    // free() 会清掉 w/h，先取出本次要建的尺寸（否则 DIB 宽高为 0，CreateDIBSection 必失败）
    let (w, h) = (c.w, c.h);
    c.free();
    if w <= 0 || h <= 0 {
        return false;
    }
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    ReleaseDC(None, screen);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // 负高度 = top-down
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
            SelectObject(mem, HGDIOBJ(bmp.0));
            c.mem_dc = Some(mem);
            c.bmp = Some(bmp);
            c.bits = bits as *mut u8;
            c.w = w;
            c.h = h;
            true
        }
        Err(_) => {
            let _ = DeleteDC(mem);
            false
        }
    }
}

/// 把当前缓冲通过 UpdateLayeredWindow 呈现到 (x,y,w,h)。
unsafe fn present(h: HWND, c: &Win) {
    let Some(mem) = c.mem_dc else { return };
    let dst = POINT { x: c.x, y: c.y };
    let size = SIZE { cx: c.w, cy: c.h };
    let src = POINT { x: 0, y: 0 };
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let r = UpdateLayeredWindow(
        h,
        None,
        Some(&dst),
        Some(&size),
        Some(mem),
        Some(&src),
        COLORREF(0),
        Some(&bf),
        ULW_ALPHA,
    );
    if let Err(e) = r {
        // 仅在首次失败时记一条（tick 每 16ms 一次，不能刷日志）
        static LOGGED: AtomicBool = AtomicBool::new(false);
        if !LOGGED.swap(true, Ordering::Relaxed) {
            crate::log(&format!("CAPSULE ulw fail: {}", e));
        }
    }
}

/// 光标是否落在胶囊圆角矩形内（物理像素，相对窗口左上角）。
fn point_in_pill(px: f32, py: f32, w: f32, h: f32, scale: f32) -> bool {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let pill_h = DESIGN_H * s;
    if pill_h <= 0.0 || w <= 0.0 || h <= 0.0 {
        return false;
    }
    let cy = h - pill_h * 0.5;
    sd_round_rect(px, py, w * 0.5, cy, (DESIGN_W * s) * 0.5, pill_h * 0.5, pill_h * 0.5) <= 0.5
}

/// 光标是否落在悬停提示气泡内（物理像素，相对窗口左上角）。
fn point_in_tip(px: f32, py: f32, w: f32, h: f32, scale: f32) -> bool {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let bw = TIP_W * s;
    let bh = (TIP_H * s).min(h);
    if bw <= 0.0 || bh <= 0.0 || w <= 0.0 {
        return false;
    }
    sd_round_rect(px, py, w * 0.5, bh * 0.5, bw * 0.5, bh * 0.5, (TIP_RADIUS * s).min(bh * 0.5)) <= 0.5
}

/// 当前光标相对胶囊窗口左上角的物理坐标以及窗口几何 (lx, ly, w, h, scale)。
unsafe fn cursor_geom() -> Option<(f32, f32, i32, i32, f32)> {
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_err() {
        return None;
    }
    WIN.with(|cell| {
        let c = cell.borrow();
        if c.w <= 0 || c.h <= 0 {
            return None;
        }
        Some(((pt.x - c.x) as f32, (pt.y - c.y) as f32, c.w, c.h, c.scale))
    })
}

unsafe fn cursor_in_pill() -> bool {
    match cursor_geom() {
        Some((lx, ly, w, h, sc)) => point_in_pill(lx, ly, w as f32, h as f32, sc),
        None => false,
    }
}

/// 定时器每拍：按采集电平平滑后重绘并更新；同时按光标位置刷新悬停态
/// （胶囊上方是 alpha=0 的透明区，指针移到那里后本窗口收不到 WM_MOUSEMOVE，
/// 所以悬停不能只靠鼠标消息维护）。
/// 仅显示失败气泡时，若气泡文本与缩放未变且已渲染过，则这一拍无需全缓冲重绘。
/// 胶囊会话激活时始终返回 false（波形/悬停/草稿需要逐帧更新）。
fn bubble_frame_unchanged(
    session: bool,
    text: &str,
    scale: f32,
    cur_text: &str,
    cur_scale: f32,
    has_mask: bool,
) -> bool {
    !session
        && has_mask
        && text == cur_text
        && (scale - cur_scale).abs() <= 0.01
}

unsafe fn tick(h: HWND) {
    let now = Instant::now();
    let (bubble_text, bubble_active) = match BUBBLE.lock().map(|g| g.clone()).unwrap_or_default() {
        Some((text, until)) if now < until => (text, true),
        _ => {
            if let Ok(mut g) = BUBBLE.lock() {
                *g = None;
            }
            (String::new(), false)
        }
    };
    let session = SHOWN.load(Ordering::SeqCst);
    if !session && !bubble_active {
        hide_now(h);
        return;
    }
    let mut cp = POINT::default();
    let has_cp = GetCursorPos(&mut cp).is_ok();
    WIN.with(|cell| {
        let mut b = cell.borrow_mut();
        let c = &mut *b;
        if c.w <= 0 || c.h <= 0 || c.bits.is_null() {
            return;
        }
        if bubble_frame_unchanged(
            session,
            &bubble_text,
            c.scale,
            &c.bubble_text,
            c.bubble_scale,
            c.bubble_mask.is_some(),
        ) {
            return;
        }
        if has_cp && session {
            let lx = (cp.x - c.x) as f32;
            let ly = (cp.y - c.y) as f32;
            let wf = c.w as f32;
            let hf = c.h as f32;
            let sc = c.scale;
            let s_eff = if sc.is_finite() && sc > 0.0 { sc } else { 1.0 };
            let pill_top = hf - DESIGN_H * s_eff;
            let in_pill = point_in_pill(lx, ly, wf, hf, sc);
            // 已在悬停时，光标沿窗口内移到上方提示气泡（含 6px 间隔）也保持悬停，避免气泡闪退
            let in_window = lx >= 0.0 && ly >= 0.0 && lx < wf && ly < hf;
            let keep = c.hovered
                && ((in_window && ly < pill_top) || point_in_tip(lx, ly, wf, hf, sc));
            c.hovered = in_pill || keep;
        }
        let dt = now.duration_since(c.last_tick).as_secs_f32().clamp(0.0, 0.1);
        c.last_tick = now;
        let raw = f32::from_bits(LEVEL_RMS.load(Ordering::Relaxed));
        let target = level_from_rms(raw);
        // 起音快、回落慢，波形看起来自然
        let tau = if target > c.lvl { 0.035 } else { 0.16 };
        let k = 1.0 - (-dt / tau).exp();
        c.lvl += (target - c.lvl) * k;
        let t = now.duration_since(c.t0).as_secs_f32();
        // 语音实时预览（T10）：草稿文本变化或 DPI 变化时重建预览气泡蒙版
        let cur = DRAFT_TEXT.lock().map(|g| g.clone()).unwrap_or_default();
        if cur != c.draft_text || (c.draft_scale - c.scale).abs() > 0.01 {
            c.draft_text = cur;
            c.draft_scale = c.scale;
            c.draft_mask = if c.draft_text.trim().is_empty() {
                None
            } else {
                build_preview_mask(&c.draft_text, c.scale)
            };
        }
        let n = (c.w as usize) * (c.h as usize) * 4;
        let buf = std::slice::from_raw_parts_mut(c.bits, n);
        let pal = palette();
        if session {
            render_frame(buf, c.w as usize, c.h as usize, c.scale, c.lvl, t, c.hovered);
            if c.hovered {
                if c.tip.is_none() {
                    c.tip = build_tip_mask(c.scale);
                }
                if let Some(ref m) = c.tip {
                    composite_tip(buf, c.w as usize, c.h as usize, c.scale, m, &pal);
                }
            }
            if let Some(ref m) = c.draft_mask {
                composite_preview(buf, c.w as usize, c.h as usize, c.scale, m, &pal);
            }
        } else {
            // 会话未激活时只有失败提示气泡，其余区域全透明
            c.hovered = false;
            buf.fill(0);
        }
        if bubble_active {
            if bubble_text != c.bubble_text || (c.bubble_scale - c.scale).abs() > 0.01 {
                c.bubble_text = bubble_text;
                c.bubble_scale = c.scale;
                c.bubble_mask = build_bubble_mask(&c.bubble_text, c.scale);
            }
            if let Some(ref m) = c.bubble_mask {
                composite_bubble(
                    buf,
                    c.w as usize,
                    c.h as usize,
                    c.scale,
                    m,
                    &pal,
                    0.0,
                    BUBBLE_RADIUS,
                    pal.tip_bg_a,
                    pal.ring_a,
                );
            }
        } else {
            c.bubble_mask = None;
            c.bubble_text.clear();
        }
        present(h, c);
    });
}

/// 显示胶囊：定位到前台屏幕下方居中、建缓冲并呈现首帧，开 16ms 定时器。
unsafe fn show_now(h: HWND) {
    let rc = fg_work_area();
    let mut scale = dpi_scale(h);
    let (mut x, mut y, mut w, mut hgt) = place_rect(&rc, scale);
    let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, hgt, SWP_NOACTIVATE);
    // 跨屏后窗口归属新显示器，重新读取 DPI 并校正尺寸/位置
    let s2 = dpi_scale(h);
    if (s2 - scale).abs() > 0.01 {
        scale = s2;
        let (x2, y2, w2, h2) = place_rect(&rc, scale);
        x = x2;
        y = y2;
        w = w2;
        hgt = h2;
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, hgt, SWP_NOACTIVATE);
    }
    WIN.with(|cell| {
        let mut b = cell.borrow_mut();
        let c = &mut *b;
        c.w = w;
        c.h = hgt;
        c.scale = scale;
        c.x = x;
        c.y = y;
        c.lvl = 0.0;
        c.hovered = false;
        c.pressed = false;
        c.tip = None;
        c.draft_mask = None;
        c.draft_text.clear();
        c.draft_scale = 0.0;
        c.bubble_mask = None;
        c.bubble_text.clear();
        c.bubble_scale = 0.0;
        c.bits = std::ptr::null_mut(); // 尺寸可能变了
        let session = SHOWN.load(Ordering::SeqCst);
        if ensure_buffer(c) {
            let n = (w as usize) * (hgt as usize) * 4;
            let buf = std::slice::from_raw_parts_mut(c.bits, n);
            if session {
                render_frame(buf, w as usize, hgt as usize, scale, 0.0, 0.0, false);
            } else {
                // 仅显示失败气泡时首帧不画胶囊本体，避免闪现
                buf.fill(0);
            }
            c.t0 = Instant::now();
            c.last_tick = c.t0;
            present(h, c);
        }
    });
    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    SetTimer(Some(h), TIMER_TICK, TICK_MS, None);
}

unsafe fn hide_now(h: HWND) {
    let _ = KillTimer(Some(h), TIMER_TICK);
    let _ = ShowWindow(h, SW_HIDE);
    WIN.with(|cell| {
        let mut b = cell.borrow_mut();
        b.lvl = 0.0;
        b.hovered = false;
        b.pressed = false;
    });
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CAP_SHOW => {
            if SHOWN.load(Ordering::SeqCst) {
                show_now(h);
            }
            LRESULT(0)
        }
        WM_CAP_HIDE => {
            let bubble_alive = BUBBLE
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|(_, until)| Instant::now() < *until))
                .unwrap_or(false);
            if !bubble_alive {
                hide_now(h);
            }
            LRESULT(0)
        }
        WM_CAP_BUBBLE => {
            if !SHOWN.load(Ordering::SeqCst) {
                show_now(h);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_TICK => {
            let bubble_alive = BUBBLE
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|(_, until)| Instant::now() < *until))
                .unwrap_or(false);
            if SHOWN.load(Ordering::SeqCst) || bubble_alive {
                tick(h);
            }
            LRESULT(0)
        }
        // 点击不抢焦点（顶层无激活弹窗）：事件仍正常送到本窗口
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            if cursor_in_pill() {
                if let Ok(hc) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(Some(hc));
                }
                LRESULT(1)
            } else {
                DefWindowProcW(h, msg, wparam, lparam)
            }
        }
        WM_LBUTTONDOWN => {
            if cursor_in_pill() {
                WIN.with(|cell| cell.borrow_mut().pressed = true);
                let _ = SetCapture(h);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (was, inside) = match cursor_geom() {
                Some((lx, ly, w, hgt, sc)) => {
                    let inside = point_in_pill(lx, ly, w as f32, hgt as f32, sc);
                    let was = WIN.with(|cell| {
                        let mut c = cell.borrow_mut();
                        let p = c.pressed;
                        c.pressed = false;
                        p
                    });
                    (was, inside)
                }
                None => (false, false),
            };
            if was {
                let _ = ReleaseCapture();
                // 只在胶囊上按下并松开才算点击；按下后拖出胶囊取消
                if inside && SHOWN.load(Ordering::SeqCst) {
                    crate::log("CAPSULE click -> end voice");
                    crate::voice::end_from_capsule();
                }
            }
            LRESULT(0)
        }
        // 捕获被系统收走（切换窗口等）：清掉按下态，不误触发结束
        0x0215 => {
            WIN.with(|cell| cell.borrow_mut().pressed = false);
            LRESULT(0)
        }
        // 忽略系统对跨屏 DPICHANGED 的建议矩形：位置/尺寸由 show_now 自己算
        0x02E0 => LRESULT(0),
        WM_DESTROY => {
            WIN.with(|cell| {
                let mut b = cell.borrow_mut();
                b.free();
            });
            HWND_VAL.store(0, Ordering::Release);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------- 对外接口（voice.rs 调用）

/// 启动胶囊窗口线程（服务启动时调一次，初始隐藏）。
pub fn start() {
    std::thread::Builder::new()
        .name("zime-voice-capsule".into())
        .spawn(|| unsafe {
            let Ok(m) = GetModuleHandleW(None) else { return };
            let hinst: HINSTANCE = m.into();
            let class_name = wide_nul("ZimeVoiceCapsule");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let title = wide_nul("Zime 语音胶囊");
            // 不再加 WS_EX_TRANSPARENT：胶囊要能接鼠标；分层窗口按 alpha 命中，
            // 胶囊周围（含上方提示区）alpha=0 的像素仍自动穿透到下层窗口。
            let h = match CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinst),
                None,
            ) {
                Ok(h) => h,
                Err(_) => return,
            };
            HWND_VAL.store(h.0 as isize, Ordering::Release);
            if SHOWN.load(Ordering::SeqCst) {
                show_now(h);
            }
            let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            PostQuitMessage(0);
        })
        .ok();
}

/// 语音会话开始：在屏幕下方居中出现胶囊（幂等）。
pub fn show() {
    if SHOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    set_draft("");
    crate::log("CAPSULE show");
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CAP_SHOW, WPARAM(0), LPARAM(0));
        }
    }
}

/// 语音会话结束（提交或取消）：隐藏胶囊并清零电平（幂等）。
pub fn hide() {
    if !SHOWN.swap(false, Ordering::SeqCst) {
        return;
    }
    set_draft("");
    LEVEL_RMS.store(0.0f32.to_bits(), Ordering::Relaxed);
    crate::log("CAPSULE hide");
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CAP_HIDE, WPARAM(0), LPARAM(0));
        }
    }
}

/// 更新语音实时预览草稿文本（空串 = 隐藏预览气泡）。
pub fn set_draft(text: &str) {
    if let Ok(mut g) = DRAFT_TEXT.lock() {
        if g.as_str() != text {
            *g = text.to_string();
        }
    }
}

/// 显示语音失败/提示柔和气泡：复用胶囊分层窗口的顶部透明区，不抢焦点，
/// `duration_ms` 后自动消失；即使胶囊会话未激活也可单独显示，用于替代模态 MessageBoxW。
pub fn show_bubble(msg: &str, duration_ms: u64) {
    let clean: String = msg.chars().filter(|&c| c != '\r').take(160).collect();
    if clean.trim().is_empty() {
        return;
    }
    let until = Instant::now() + Duration::from_millis(duration_ms.clamp(1000, 15000));
    if let Ok(mut g) = BUBBLE.lock() {
        *g = Some((clean, until));
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CAP_BUBBLE, WPARAM(0), LPARAM(0));
        }
    }
}

/// 采集线程喂入一帧音频的 RMS（约每 10ms 一次；静音帧传 0 或很小值）。
pub fn set_level(rms: f32) {
    let v = if rms.is_finite() && rms > 0.0 { rms } else { 0.0 };
    LEVEL_RMS.store(v.to_bits(), Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_hover(scale: f32, level: f32, t: f32, hover: bool) -> (usize, usize, Vec<u8>) {
        let (w, h) = frame_size(scale);
        let (w, h) = (w as usize, h as usize);
        let mut buf = vec![0u8; w * h * 4];
        render_frame(&mut buf, w, h, scale, level, t, hover);
        (w, h, buf)
    }

    fn frame(scale: f32, level: f32, t: f32) -> (usize, usize, Vec<u8>) {
        frame_hover(scale, level, t, false)
    }

    fn px(buf: &[u8], w: usize, x: usize, y: usize) -> (u8, u8, u8, u8) {
        let o = (y * w + x) * 4;
        (buf[o], buf[o + 1], buf[o + 2], buf[o + 3])
    }

    #[test]
    fn frame_size_scales_with_dpi() {
        assert_eq!(frame_size(1.0), (420, 100));
        assert_eq!(frame_size(1.5), (630, 150));
        assert_eq!(frame_size(2.0), (840, 200));
        assert_eq!(frame_size(0.0), (420, 100));
    }

    #[test]
    fn level_from_rms_mapping() {
        assert_eq!(level_from_rms(0.0), 0.0);
        assert_eq!(level_from_rms(-1.0), 0.0);
        let quiet = level_from_rms(0.016);
        let loud = level_from_rms(0.156);
        // 轻声（中位 RMS 0.016）也要接近满幅
        assert!(quiet > 0.65 && quiet < 0.85, "quiet={quiet}");
        assert!(loud > 0.90 && loud <= 1.0, "loud={loud}");
        assert_eq!(level_from_rms(0.5), 1.0);
    }

    #[test]
    fn idle_frame_corner_transparent_pill_dark_and_dots_gradient() {
        let (w, h, buf) = frame(1.0, 0.0, 0.0);
        // 四角透明
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(px(&buf, w, x, y).3, 0, "corner {x},{y}");
        }
        // 窗口上方提示区（未悬停）全透明：不挡下层窗口的鼠标点击（分层窗口按 alpha 命中）
        let (_, _, _, a_top) = px(&buf, w, w / 2, 3);
        assert_eq!(a_top, 0, "tip area must be transparent");
        let (_, _, _, a_gap) = px(&buf, w, w / 2, 20);
        assert_eq!(a_gap, 0, "gap above pill must be transparent");
        // 胶囊上缘内部（胶囊贴窗口底边）：深色不透明底
        let pill_top = h - DESIGN_H as usize;
        let (b, g, r, a) = px(&buf, w, w / 2, pill_top + 3);
        assert!(a > 200, "pill alpha={a}");
        if !theme::high_contrast() {
            // 浅色主题墨色胶囊 / 深色主题墨夜胶囊：都很暗
            assert!(r < 40 && g < 40 && b < 40, "pill rgb=({r},{g},{b})");
        }
        // 胶囊中线一行：19 根竖线 => 19 段亮色
        let y = pill_top + DESIGN_H as usize / 2;
        let mut runs = 0;
        let mut in_run = false;
        let mut first_col: Option<(u8, u8, u8)> = None;
        let mut last_col: Option<(u8, u8, u8)> = None;
        for x in 0..w {
            let (b, g, r, _) = px(&buf, w, x, y);
            let bright = (r as i32 + g as i32 + b as i32) > 220;
            if bright {
                if first_col.is_none() {
                    first_col = Some((r, g, b));
                }
                last_col = Some((r, g, b));
                if !in_run {
                    runs += 1;
                    in_run = true;
                }
            } else {
                in_run = false;
            }
        }
        assert_eq!(runs, DOTS, "runs={runs}");
        // 波形用主题强调色渐变：左端是提亮后的强调色、右端是强调色原色
        let pal = palette();
        let near = |c: (u8, u8, u8), e: (f32, f32, f32)| {
            (c.0 as f32 - e.0).abs() <= 56.0
                && (c.1 as f32 - e.1).abs() <= 56.0
                && (c.2 as f32 - e.2).abs() <= 56.0
        };
        let (fr, fg, fb) = first_col.unwrap();
        let (lr, lg, lb) = last_col.unwrap();
        assert!(near((fr, fg, fb), pal.grad_l), "left=({fr},{fg},{fb}) expect {:?}", pal.grad_l);
        assert!(near((lr, lg, lb), pal.grad_r), "right=({lr},{lg},{lb}) expect {:?}", pal.grad_r);
    }

    #[test]
    fn louder_level_makes_taller_bars() {
        if theme::high_contrast() {
            return; // 高对比下胶囊底为系统窗口色，亮度阈值不再适用
        }
        let (w, h, idle) = frame(1.0, 0.0, 0.37);
        let (_, _, loud) = frame(1.0, 1.0, 0.37);
        let bright_count = |buf: &[u8]| -> usize {
            let mut n = 0;
            for y in 0..h {
                for x in 0..w {
                    let (b, g, r, _) = px(buf, w, x, y);
                    if (r as i32 + g as i32 + b as i32) > 220 {
                        n += 1;
                    }
                }
            }
            n
        };
        let ci = bright_count(&idle);
        let cl = bright_count(&loud);
        assert!(ci > 0, "idle has dots");
        assert!(cl > ci * 2, "idle={ci} loud={cl}");
        // 静音时竖线只在中间行附近（总亮像素 ≤ 19 * 3 * 5）
        assert!(ci <= DOTS * 3 * 5, "idle pixels={ci}");
        // 轻声（中位 RMS 0.016）也应大幅波动：亮像素明显高于静音、接近满电平
        let (_, _, mid) = frame(1.0, level_from_rms(0.016), 0.37);
        let cm = bright_count(&mid);
        assert!(cm > ci * 2, "idle={ci} quiet={cm}");
        assert!(cm > cl / 2, "quiet={cm} loud={cl}");
    }

    #[test]
    fn waveform_fluctuates_over_time() {
        let (_, _, a) = frame(1.0, 1.0, 0.20);
        let (_, _, b) = frame(1.0, 1.0, 0.45);
        let diff = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        assert!(diff > 200, "diff={diff}");
        // 静音时不随时间变化（静止圆点）
        let (_, _, i1) = frame(1.0, 0.0, 0.20);
        let (_, _, i2) = frame(1.0, 0.0, 0.45);
        assert_eq!(i1, i2);
    }

    #[test]
    fn hi_dpi_frame_stays_inside_bounds() {
        let (w, h, buf) = frame(2.0, 1.0, 0.3);
        assert_eq!((w, h), (840, 200));
        assert_eq!(px(&buf, w, 0, 0).3, 0);
        assert_eq!(px(&buf, w, w - 1, h - 1).3, 0);
        // 2x 下胶囊高 68、贴底：中线在 h-34
        let (_, _, _, a) = px(&buf, w, w / 2, h - 34);
        assert!(a > 200);
    }

    #[test]
    fn hover_brightens_pill_base() {
        let (w, h, idle) = frame_hover(1.0, 0.0, 0.0, false);
        let (_, _, hov) = frame_hover(1.0, 0.0, 0.0, true);
        let y = h - DESIGN_H as usize + 3;
        let (b0, g0, r0, a0) = px(&idle, w, w / 2, y);
        let (b1, g1, r1, a1) = px(&hov, w, w / 2, y);
        assert!(a0 > 200 && a1 > 200, "a0={a0} a1={a1}");
        assert!(r1 > r0 + 8 && g1 > g0 + 8 && b1 > b0 + 8, "idle=({r0},{g0},{b0}) hover=({r1},{g1},{b1})");
        // 悬停帧的绘制本身仍不画提示：上方区域保持透明，气泡由 composite_tip 叠加
        assert_eq!(px(&hov, w, w / 2, 3).3, 0);
    }

    #[test]
    fn pill_and_tip_hit_testing() {
        let (w, h) = (420.0f32, 100.0f32);
        // 胶囊中线中心命中（胶囊贴窗口底边 34 高：top=66，center=83）
        assert!(point_in_pill(210.0, 83.0, w, h, 1.0));
        // 上方提示区、四角、胶囊下方窗口外都不命中
        assert!(!point_in_pill(210.0, 10.0, w, h, 1.0));
        assert!(!point_in_pill(1.0, 99.0, w, h, 1.0));
        assert!(!point_in_pill(210.0, 101.0, w, h, 1.0));
        // 提示气泡：顶部居中 76×24（x=172..248）
        assert!(point_in_tip(210.0, 12.0, w, h, 1.0));
        assert!(point_in_tip(178.0, 12.0, w, h, 1.0));
        assert!(!point_in_tip(150.0, 12.0, w, h, 1.0));
        assert!(!point_in_tip(210.0, 45.0, w, h, 1.0));
        // 2x 物理坐标：窗口 840×200，胶囊 top=132、center=166
        assert!(point_in_pill(420.0, 166.0, 840.0, 200.0, 2.0));
        assert!(!point_in_pill(420.0, 40.0, 840.0, 200.0, 2.0));
    }

    #[test]
    fn composite_tip_draws_bubble_with_text() {
        let (w, h, mut buf) = frame(1.0, 0.0, 0.0);
        let (w, h) = (w as usize, h as usize);
        // 合成前上方全透明
        assert_eq!(px(&buf, w, w / 2, 12).3, 0);
        // 合成人工蒙版：仅中心一个亮像素，避免依赖系统字体
        let (mw, mh) = ((TIP_W as usize), (TIP_H as usize));
        let mut a = vec![0u8; mw * mh];
        a[(mh / 2) * mw + mw / 2] = 255;
        let mask = TipMask { w: mw, h: mh, a };
        let pal = palette();
        composite_tip(&mut buf, w, h, 1.0, &mask, &pal);
        let bx = (w - mw) / 2;
        let near = |c: (u8, u8, u8), e: (f32, f32, f32)| {
            (c.0 as f32 - e.0).abs() <= 24.0
                && (c.1 as f32 - e.1).abs() <= 24.0
                && (c.2 as f32 - e.2).abs() <= 24.0
        };
        // 中心：蒙版亮像素 → 文字色（浅色主题墨字 / 深色主题纸白字）
        let (b, g, r, al) = px(&buf, w, w / 2, mh / 2);
        assert!(al > 240, "text alpha={al}");
        assert!(near((r, g, b), pal.tip_text), "text rgb=({r},{g},{b}) expect {:?}", pal.tip_text);
        // 气泡内偏离文字的左侧：表面底、98% 不透明
        let (b2, g2, r2, al2) = px(&buf, w, bx + 4, mh / 2);
        assert!(al2 > 225, "bubble fill alpha={al2}");
        assert!(near((r2, g2, b2), pal.tip_bg), "bubble rgb=({r2},{g2},{b2}) expect {:?}", pal.tip_bg);
        // 圆角外（气泡左上角像素）透明
        assert_eq!(px(&buf, w, bx, 0).3, 0);
        // 胶囊区域不受影响
        let y = h - DESIGN_H as usize + 3;
        assert!(px(&buf, w, w / 2, y).3 > 200);
    }

    #[test]
    fn build_tip_mask_has_text_coverage() {
        unsafe {
            let m = build_tip_mask(1.0).expect("GDI 蒙版应生成");
            assert_eq!((m.w, m.h), (TIP_W as usize, TIP_H as usize));
            let lit = m.a.iter().filter(|&&v| v > 40).count();
            assert!(lit > 20, "提示文字应有可见笔画，lit={lit}");
            let m2 = build_tip_mask(2.5).expect("GDI 蒙版应生成");
            assert_eq!((m2.w, m2.h), ((TIP_W * 2.5) as usize, (TIP_H * 2.5) as usize));
        }
    }

    /// T10：实时预览草稿气泡——按文本量宽、位于胶囊上方；空草稿不生成；文字像素可见；
    /// 柔和气泡半透明（非高对比下中心透明度 < 255）。
    #[test]
    fn preview_bubble_shows_draft_text_and_stays_soft() {
        unsafe {
            assert!(build_preview_mask("   ", 1.0).is_none());
            let short = build_preview_mask("你好", 1.0).expect("短草稿蒙版应生成");
            let long = build_preview_mask(
                "这是一段很长的语音实时预览草稿文本用来测试气泡会自动变宽并在超过最大宽度后以省略号收尾显示",
                1.0,
            )
            .expect("长草稿蒙版应生成");
            assert_eq!(short.h, PREV_H as usize);
            assert_eq!(short.w, PREV_MIN_W as usize);
            assert!(long.w <= PREV_W as usize && long.w > short.w, "long={} short={}", long.w, short.w);
            assert!(long.a.iter().filter(|&&v| v > 40).count() > 100, "长文本应有可见笔画");
            let (w, h, mut buf) = frame(1.0, 0.0, 0.0);
            let (w, h) = (w as usize, h as usize);
            let pal = palette();
            composite_preview(&mut buf, w, h, 1.0, &long, &pal);
            let top = (TIP_H + TIP_GAP) as usize;
            // 预览气泡内（偏离文字的左内边距）：表面底，柔和半透明
            let (b, g, r, a) = px(&buf, w, (w - long.w) / 2 + 4, top + (PREV_H as usize) / 2);
            assert!(a > 220 && a < 255, "柔和气泡 alpha={a}");
            assert!((r as i32 - pal.tip_bg.0 as i32).abs() < 24, "rgb=({r},{g},{b})");
            // 预览区上方间隔与气泡圆角外透明
            assert_eq!(px(&buf, w, w / 2, 27).3, 0, "提示区与预览区间隔应透明");
            // 胶囊不受影响
            assert!(px(&buf, w, w / 2, h - 20).3 > 200);
            // 草稿更新写入共享状态
            set_draft("实时预览");
            assert_eq!(DRAFT_TEXT.lock().map(|g| g.clone()).unwrap_or_default(), "实时预览");
            set_draft("");
            assert!(DRAFT_TEXT.lock().map(|g| g.is_empty()).unwrap_or(false));
        }
    }

    /// T14 三处渲染一致性：胶囊全部颜色来自当前主题 token（四套预设 × 浅 / 深），
    /// 柔和气泡参数固定（非高对比 94% 底、60% 描边；高对比回到不透明）。
    #[test]
    fn palette_derives_from_theme_tokens_for_all_presets() {
        for p in theme::PRESETS.iter() {
            for (dark, tok) in [(false, p.light), (true, p.dark)] {
                let pal = palette_from(tok, dark, false);
                assert_eq!(pal.tip_bg, f3(tok.surface), "{} dark={dark} tip_bg", p.id);
                assert_eq!(pal.tip_text, f3(tok.ink), "{} dark={dark} tip_text", p.id);
                assert_eq!(pal.grad_r, f3(tok.accent), "{} dark={dark} grad_r", p.id);
                assert_eq!(pal.grad_l, f3(mix8(tok.accent, (255, 255, 255), 0.18)));
                assert_eq!(pal.pill, f3(if dark { tok.surface } else { tok.ink }));
                assert_eq!(
                    pal.pill_hover,
                    f3(if dark { tok.hover } else { mix8(tok.ink, tok.surface, 0.14) })
                );
                assert_eq!(pal.tip_border, f3(mix8(tok.border, tok.surface, 0.5)));
                assert_eq!(pal.tip_bg_a, TIP_BG_A);
                assert_eq!(pal.pill_alpha, 0.94);
                assert_eq!(pal.ring_a, 0.6);
                let hc = palette_from(tok, dark, true);
                assert_eq!(hc.tip_bg_a, 1.0);
                assert_eq!(hc.ring_a, 1.0);
                assert_eq!(hc.pill_alpha, 1.0);
            }
        }
        // 柔和气泡参数：半透明上限 0.94；提示气泡圆角 10、预览气泡半高 15（胶囊形）
        assert_eq!(TIP_BG_A, 0.94);
        assert_eq!((TIP_RADIUS, PREV_RADIUS), (10.0, 15.0));
        assert_eq!((TIP_H, TIP_GAP, PREV_H, PREV_GAP, DESIGN_H), (24.0, 6.0, 30.0, 6.0, 34.0));
        assert_eq!(TOTAL_H, 100.0);
    }

    #[test]
    fn ensure_buffer_keeps_size_and_returns_bits() {
        // 回归：ensure_buffer 里先 free() 会清掉 w/h，若不在 free 前取尺寸，
        // DIB 变成 0×0 必失败，胶囊只会“可见但空窗口”（屏幕上看不到任何像素）。
        unsafe {
            let mut c = Win::new();
            c.w = 128;
            c.h = 64;
            c.scale = 1.0;
            assert!(ensure_buffer(&mut c), "CreateDIBSection 应成功");
            assert!(!c.bits.is_null());
            assert_eq!((c.w, c.h), (128, 64));
            // 已建好时复用同一缓冲
            let p = c.bits;
            assert!(ensure_buffer(&mut c));
            assert_eq!(c.bits, p);
            c.free();
            assert!(c.bits.is_null());
        }
    }

    /// T10 补齐：语音失败柔和气泡可在胶囊隐藏时单独显示，文字可见、胶囊区域透明、限时自动消失。
    #[test]
    fn soft_failure_bubble_renders_without_pill() {
        unsafe {
            let (w, h) = (FRAME_W as usize, TOTAL_H as usize);
            let mut buf = vec![0u8; w * h * 4];
            let pal = palette();
            let mask = build_bubble_mask("还没有安装离线语音包。\n请打开 设置 → 语音 → 下载语音包。", 1.0)
                .expect("多行气泡蒙版应生成成功");
            assert_eq!((mask.w, mask.h), (BUBBLE_W as usize, BUBBLE_H as usize));
            assert!(mask.a.iter().any(|&a| a > 64), "气泡文字应可见");
            composite_bubble(&mut buf, w, h, 1.0, &mask, &pal, 0.0, BUBBLE_RADIUS, pal.tip_bg_a, pal.ring_a);
            let bx = (w - mask.w) / 2;
            assert!(px(&buf, w, bx + 14, 18).3 > 200, "气泡应有柔和底色");
            assert_eq!(px(&buf, w, w / 2, h - 20).3, 0, "胶囊未激活时下半部应全透明");
            assert!(build_bubble_mask("   ", 1.0).is_none());
        }
        show_bubble("没有检测到麦克风声音。", 5000);
        let (msg, until) = BUBBLE.lock().unwrap_or_else(|e| e.into_inner()).clone().expect("气泡状态应写入");
        assert_eq!(msg, "没有检测到麦克风声音。");
        assert!(until > Instant::now());
        if let Ok(mut g) = BUBBLE.lock() {
            *g = None;
        }
    }

    #[test]
    fn bubble_only_skips_redraw_when_unchanged() {
        assert!(bubble_frame_unchanged(false, "麦克风不可用", 1.0, "麦克风不可用", 1.0, true));
        // 文本或 DPI 变化、尚未渲染过时需要重绘
        assert!(!bubble_frame_unchanged(false, "新提示", 1.0, "旧提示", 1.0, true));
        assert!(!bubble_frame_unchanged(false, "麦克风不可用", 1.5, "麦克风不可用", 1.0, true));
        assert!(!bubble_frame_unchanged(false, "麦克风不可用", 1.0, "麦克风不可用", 1.0, false));
        // 会话激活时始终逐帧绘制波形/悬停/草稿
        assert!(!bubble_frame_unchanged(true, "麦克风不可用", 1.0, "麦克风不可用", 1.0, true));
    }
}
