//! 语音胶囊（HUD）：语音会话进行中，在屏幕水平居中、底部上方的位置浮出一枚黑色胶囊，
//! 内部一族点状竖线随采集到的实时音量起伏（类似豆包输入法的语音输入提示）。
//!
//! 设计：
//! - 独立顶层窗口线程（与状态栏同构），`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE
//!   | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`：点击穿透、不抢焦点、不进任务栏 / Alt-Tab。
//! - 用 `UpdateLayeredWindow` 呈现自绘的预乘 32bpp BGRA 位图：胶囊圆角与点状竖线都走
//!   有向距离场（SDF）解析抗锯齿，任意 DPI 下边缘平滑；不依赖 GDI/GDI+ 字体。
//! - 会话生命周期由 `voice.rs` 驱动：`start()` 成功后 `show()`，`stop()` 收尾后 `hide()`；
//!   采集线程每帧把 RMS 音量交给 `set_level()`，窗口线程 16ms 定时器平滑电平并重绘波动。
//!
//! 视觉（96 DPI 设计像素）：胶囊 128×34、全圆角；19 根竖线（静音时是 3×4.2 的圆点），
//! 说话时按电平与多频正弦相位拉高（最高 22），左青右蓝紫线性渐变，胶囊底色近黑 94% 不透明。

#![allow(non_snake_case)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, MonitorFromWindow, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    GetSystemMetrics, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow, HWND_TOPMOST, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP, WM_DESTROY,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

// ---------------------------------------------------------------- 视觉常量（96 DPI 设计像素）

const DESIGN_W: f32 = 128.0;
const DESIGN_H: f32 = 34.0;
/// 胶囊底边到工作区底边的间距（扣掉任务栏后的可用区域底部）
const GAP_BOTTOM: f32 = 14.0;
const DOTS: usize = 19;
const DOT_W: f32 = 3.0;
const DOT_GAP: f32 = 2.6;
/// 静音时竖线高度（略高于宽 = 圆点）
const DOT_BASE_H: f32 = 4.2;
/// 满电平时的最大竖线高度
const DOT_MAX_H: f32 = 22.0;
const PILL_RGB: (f32, f32, f32) = (10.0, 10.0, 12.0);
const PILL_ALPHA: f32 = 0.94;
/// 渐变：左青 #36D8CE → 右蓝紫 #606CFF
const GRAD_L: (f32, f32, f32) = (54.0, 216.0, 206.0);
const GRAD_R: (f32, f32, f32) = (96.0, 108.0, 255.0);

/// 动画帧间隔（毫秒），约 60fps
const TICK_MS: u32 = 16;
const TIMER_TICK: usize = 1;
const WM_CAP_SHOW: u32 = WM_APP + 31;
const WM_CAP_HIDE: u32 = WM_APP + 32;

// ---------------------------------------------------------------- 共享状态

static HWND_VAL: AtomicIsize = AtomicIsize::new(0);
/// 语音会话是否进行中（决定胶囊显示）
static SHOWN: AtomicBool = AtomicBool::new(false);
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

/// 按 DPI 比例换算的物理窗口尺寸（像素）。
pub fn frame_size(scale: f32) -> (i32, i32) {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    (
        (DESIGN_W * s).round().max(1.0) as i32,
        (DESIGN_H * s).round().max(1.0) as i32,
    )
}

/// 采集 RMS → 显示电平 0..1：语音 RMS 约 0.016（中位）~ 0.27（响），
/// 放大 4.5 倍后开 0.65 次方，让轻声也能带出可见波动，满幅封顶 1。
pub fn level_from_rms(rms: f32) -> f32 {
    let x = (rms * 4.5).clamp(0.0, 1.0);
    x.powf(0.65)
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
    let env = 1.0 - 0.42 * c * c; // 中间高、两端稍矮
    let fi = i as f32;
    let osc = 0.5
        + 0.5
            * (0.50 * (t * 8.6 + fi * 0.62).sin()
                + 0.32 * (t * 13.7 - fi * 0.95 + 0.7).sin()
                + 0.18 * (t * 4.3 + fi * 1.31 + 1.9).sin());
    let wave = (0.20 + 0.80 * osc).clamp(0.0, 1.0);
    DOT_BASE_H + (DOT_MAX_H - DOT_BASE_H) * level.clamp(0.0, 1.0) * env * wave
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

/// 画一帧到预乘 BGRA 缓冲（长度需 ≥ w*h*4）。`level` 为 0..1 显示电平，`t` 为秒。
pub fn render_frame(buf: &mut [u8], w: usize, h: usize, scale: f32, level: f32, t: f32) {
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
    let cy = hf * 0.5;
    let pill_hw = wf * 0.5;
    let pill_hh = hf * 0.5;
    let pill_r = pill_hh;

    // 预先算每根竖线的几何与颜色（19 根，极小）
    let dot_hw = DOT_W * 0.5 * s;
    let mut geom: [(f32, f32, f32); DOTS] = [(0.0, 0.0, 0.0); DOTS]; // cx, half_h, r
    let mut col: [(f32, f32, f32); DOTS] = [(0.0, 0.0, 0.0); DOTS];
    for i in 0..DOTS {
        let hh = (dot_height(i, level, t) * s * 0.5).max(dot_hw);
        geom[i] = (dot_cx(i, wf, s), hh, dot_hw.min(hh));
        let f = i as f32 / (DOTS as f32 - 1.0).max(1.0);
        col[i] = (
            GRAD_L.0 + (GRAD_R.0 - GRAD_L.0) * f,
            GRAD_L.1 + (GRAD_R.1 - GRAD_L.1) * f,
            GRAD_L.2 + (GRAD_R.2 - GRAD_L.2) * f,
        );
    }

    for y in 0..h {
        let py = y as f32 + 0.5;
        for x in 0..w {
            let px = x as f32 + 0.5;
            // 先画胶囊底
            let pd = sd_round_rect(px, py, cx, cy, pill_hw, pill_hh, pill_r);
            let pcover = (0.5 - pd).clamp(0.0, 1.0) * PILL_ALPHA;
            let mut r = PILL_RGB.0 * pcover;
            let mut g = PILL_RGB.1 * pcover;
            let mut b = PILL_RGB.2 * pcover;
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

/// 定时器每拍：按采集电平平滑后重绘并更新。
unsafe fn tick(h: HWND) {
    WIN.with(|cell| {
        let mut b = cell.borrow_mut();
        let c = &mut *b;
        if c.w <= 0 || c.h <= 0 || c.bits.is_null() {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(c.last_tick).as_secs_f32().clamp(0.0, 0.1);
        c.last_tick = now;
        let raw = f32::from_bits(LEVEL_RMS.load(Ordering::Relaxed));
        let target = level_from_rms(raw);
        // 起音快、回落慢，波形看起来自然
        let tau = if target > c.lvl { 0.035 } else { 0.16 };
        let k = 1.0 - (-dt / tau).exp();
        c.lvl += (target - c.lvl) * k;
        let t = now.duration_since(c.t0).as_secs_f32();
        let n = (c.w as usize) * (c.h as usize) * 4;
        let buf = std::slice::from_raw_parts_mut(c.bits, n);
        render_frame(buf, c.w as usize, c.h as usize, c.scale, c.lvl, t);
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
        c.bits = std::ptr::null_mut(); // 尺寸可能变了
        if ensure_buffer(c) {
            let n = (w as usize) * (hgt as usize) * 4;
            let buf = std::slice::from_raw_parts_mut(c.bits, n);
            render_frame(buf, w as usize, hgt as usize, scale, 0.0, 0.0);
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
            hide_now(h);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_TICK => {
            if SHOWN.load(Ordering::SeqCst) {
                tick(h);
            }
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
            let h = match CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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
    LEVEL_RMS.store(0.0f32.to_bits(), Ordering::Relaxed);
    crate::log("CAPSULE hide");
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CAP_HIDE, WPARAM(0), LPARAM(0));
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

    fn frame(scale: f32, level: f32, t: f32) -> (usize, usize, Vec<u8>) {
        let (w, h) = frame_size(scale);
        let (w, h) = (w as usize, h as usize);
        let mut buf = vec![0u8; w * h * 4];
        render_frame(&mut buf, w, h, scale, level, t);
        (w, h, buf)
    }

    fn px(buf: &[u8], w: usize, x: usize, y: usize) -> (u8, u8, u8, u8) {
        let o = (y * w + x) * 4;
        (buf[o], buf[o + 1], buf[o + 2], buf[o + 3])
    }

    #[test]
    fn frame_size_scales_with_dpi() {
        assert_eq!(frame_size(1.0), (128, 34));
        assert_eq!(frame_size(1.5), (192, 51));
        assert_eq!(frame_size(2.0), (256, 68));
        assert_eq!(frame_size(0.0), (128, 34));
    }

    #[test]
    fn level_from_rms_mapping() {
        assert_eq!(level_from_rms(0.0), 0.0);
        assert_eq!(level_from_rms(-1.0), 0.0);
        let quiet = level_from_rms(0.016);
        let loud = level_from_rms(0.156);
        assert!(quiet > 0.10 && quiet < 0.35, "quiet={quiet}");
        assert!(loud > 0.60 && loud < 0.95, "loud={loud}");
        assert_eq!(level_from_rms(0.5), 1.0);
    }

    #[test]
    fn idle_frame_corner_transparent_pill_dark_and_dots_gradient() {
        let (w, h, buf) = frame(1.0, 0.0, 0.0);
        // 四角透明
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(px(&buf, w, x, y).3, 0, "corner {x},{y}");
        }
        // 胶囊上缘内部：深色不透明底
        let (b, g, r, a) = px(&buf, w, w / 2, 3);
        assert!(a > 200, "pill alpha={a}");
        assert!(r < 40 && g < 40 && b < 40, "pill rgb=({r},{g},{b})");
        // 中线一行：19 根竖线 => 19 段亮色
        let y = h / 2;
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
        let (fr, fg, fb) = first_col.unwrap();
        let (lr, lg, lb) = last_col.unwrap();
        // 左端偏青：G/B 高、R 低；右端偏蓝紫：B 高、G 次之、R 低
        assert!(fg > fr + 60 && fb > fr + 60, "left color=({fr},{fg},{fb})");
        assert!(lb > lg + 60 && lb > lr + 100, "right color=({lr},{lg},{lb})");
    }

    #[test]
    fn louder_level_makes_taller_bars() {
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
        assert_eq!((w, h), (256, 68));
        assert_eq!(px(&buf, w, 0, 0).3, 0);
        assert_eq!(px(&buf, w, w - 1, h - 1).3, 0);
        let (_, _, _, a) = px(&buf, w, w / 2, h / 2);
        assert!(a > 200);
    }

    #[test]
    fn ensure_buffer_keeps_size_and_returns_bits() {
        // 回归：ensure_buffer 里先 free() 会清掉 w/h，若不在 free 前取尺寸，
        // DIB 变成 0×0 必失败，胶囊只会“可见但空窗口”（屏幕上看不到任何像素）。
        unsafe {
            let mut c = Win::new();
            c.w = 128;
            c.h = 34;
            c.scale = 1.0;
            assert!(ensure_buffer(&mut c), "CreateDIBSection 应成功");
            assert!(!c.bits.is_null());
            assert_eq!((c.w, c.h), (128, 34));
            // 已建好时复用同一缓冲
            let p = c.bits;
            assert!(ensure_buffer(&mut c));
            assert_eq!(c.bits, p);
            c.free();
            assert!(c.bits.is_null());
        }
    }
}
