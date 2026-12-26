//! 抗锯齿绘制层（GDI+ 扁平 API 的极薄封装）。
//!
//! 为什么不用纯 GDI：`RoundRect` / `Polygon` 都是硬边光栅化，圆角和折线在 96 DPI 下
//! 会看到明显的阶梯锯齿——这正是"边框和选取不够平滑"的根因。GDI+ 的路径填充/描边
//! 带 8×8 超采样抗锯齿，同一套代码在 100%/125%/150% 缩放下都保持圆润。
//!
//! 文字仍走 GDI 的 `DrawTextW` + ClearType：小字号下 ClearType 比 GDI+ 的
//! `DrawString` 更锐利，两者叠用正好"图形平滑、文字清晰"。

#![allow(non_snake_case)]

use windows::Win32::Graphics::GdiPlus::{
    GdiplusStartup, GdiplusStartupInput, GdiplusStartupOutput, FillModeAlternate, GpBrush,
    GdipAddPathArc, GdipAddPathEllipse, GdipAddPathLine, GdipClosePathFigure, GdipCreateFromHDC, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath,
    GdipDeletePen, GdipDrawPath, GdipFillPath, GdipSetPixelOffsetMode, GdipSetSmoothingMode,
    GpGraphics, GpPath, PixelOffsetModeHalf, SmoothingModeAntiAlias, Status, UnitPixel,
};
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};

/// 进程内初始化 GDI+（幂等；服务启动时调一次即可）。
pub fn init() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: false.into(),
            SuppressExternalCodecs: false.into(),
        };
        let mut token: usize = 0;
        let mut out = GdiplusStartupOutput::default();
        let _ = GdiplusStartup(&mut token, &input, &mut out);
    });
}

/// ARGB 颜色（GDI+ 用 0xAARRGGBB）。
pub fn argb(c: (u8, u8, u8)) -> u32 {
    0xFF00_0000 | ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | (c.2 as u32)
}

thread_local! {
    /// 每次取走后第 1 次 round_rect/polyline 的耗时（纳秒）
    static PROF_FIRST_NS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// 第 2 次起所有 round_rect/polyline 的耗时合计（纳秒）
    static PROF_REST_NS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static PROF_N: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// 取走本线程累计的 round_rect/polyline/fade_rect 耗时（毫秒：首次 / 其余, 调用次数）并清零。
pub fn prof_take() -> (f64, f64, u32) {
    let f = PROF_FIRST_NS.with(|c| c.replace(0));
    let r = PROF_REST_NS.with(|c| c.replace(0));
    let n = PROF_N.with(|c| c.replace(0));
    (f as f64 / 1e6, r as f64 / 1e6, n)
}

struct ProfT(std::time::Instant);
impl Drop for ProfT {
    fn drop(&mut self) {
        let ns = self.0.elapsed().as_nanos() as u64;
        PROF_N.with(|c| {
            let i = c.get();
            c.set(i + 1);
            if i == 0 {
                PROF_FIRST_NS.with(|f| f.set(f.get() + ns));
            } else {
                PROF_REST_NS.with(|f| f.set(f.get() + ns));
            }
        });
    }
}

/// 一次绘制期间复用的 GDI+ 上下文（绑定到某个 HDC）。
pub struct Gfx {
    g: *mut GpGraphics,
}

impl Gfx {
    pub fn new(dc: HDC) -> Option<Gfx> {
        unsafe {
            let mut g: *mut GpGraphics = std::ptr::null_mut();
            if GdipCreateFromHDC(dc, &mut g) != Status(0) || g.is_null() {
                return None;
            }
            let _ = GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            // 半像素偏移：让 1px 线正好压在一整像素上，描边不发虚
            let _ = GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            Some(Gfx { g })
        }
    }

    /// 圆角矩形：`fill` 与 `stroke` 可分别省略。
    pub fn round_rect(
        &self,
        l: f32,
        t: f32,
        r: f32,
        b: f32,
        radius: f32,
        fill: Option<u32>,
        stroke: Option<(u32, f32)>,
    ) {
        let (w, h) = (r - l, b - t);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let _pt = ProfT(std::time::Instant::now());
        // 半径不得超过短边一半（否则 GDI+ 的弧会自交）
        let d = (radius * 2.0).min(w).min(h).max(0.0);
        let r0 = d / 2.0;
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillModeAlternate, &mut path) != Status(0) || path.is_null() {
                return;
            }
            if d <= 0.5 {
                // 直角退化成矩形路径
                let _ = GdipAddPathLine(path, l, t, r, t);
                let _ = GdipAddPathLine(path, r, t, r, b);
                let _ = GdipAddPathLine(path, r, b, l, b);
                let _ = GdipAddPathLine(path, l, b, l, t);
            } else {
                let _ = GdipAddPathArc(path, l, t, d, d, 180.0, 90.0);
                let _ = GdipAddPathArc(path, r - d, t, d, d, 270.0, 90.0);
                let _ = GdipAddPathArc(path, r - d, b - d, d, d, 0.0, 90.0);
                let _ = GdipAddPathArc(path, l, b - d, d, d, 90.0, 90.0);
            }
            let _ = GdipClosePathFigure(path);
            let _ = r0;
            if let Some(color) = fill {
                let mut brush = std::ptr::null_mut();
                if GdipCreateSolidFill(color, &mut brush) == Status(0) && !brush.is_null() {
                    let _ = GdipFillPath(self.g, brush as *mut GpBrush, path);
                    let _ = GdipDeleteBrush(brush as *mut GpBrush);
                }
            }
            if let Some((color, width)) = stroke {
                let mut pen = std::ptr::null_mut();
                if GdipCreatePen1(color, width, UnitPixel, &mut pen) == Status(0) && !pen.is_null() {
                    let _ = GdipDrawPath(self.g, pen, path);
                    let _ = GdipDeletePen(pen);
                }
            }
            let _ = GdipDeletePath(path);
        }
    }

    /// 椭圆（与矩形外切）：`fill` 与 `stroke` 可分别省略。截图标注的椭圆用。
    pub fn ellipse(
        &self,
        l: f32,
        t: f32,
        r: f32,
        b: f32,
        fill: Option<u32>,
        stroke: Option<(u32, f32)>,
    ) {
        let (w, h) = (r - l, b - t);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let _pt = ProfT(std::time::Instant::now());
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillModeAlternate, &mut path) != Status(0) || path.is_null() {
                return;
            }
            let _ = GdipAddPathEllipse(path, l, t, w, h);
            let _ = GdipClosePathFigure(path);
            self.paint_path(path, fill, stroke);
            let _ = GdipDeletePath(path);
        }
    }

    /// 折线/多边形：`closed` 决定是否闭合，`stroke` 带圆头圆角（画箭头、品牌标识）。
    pub fn polyline(
        &self,
        pts: &[(f32, f32)],
        closed: bool,
        fill: Option<u32>,
        stroke: Option<(u32, f32)>,
    ) {
        if pts.len() < 2 {
            return;
        }
        let _pt = ProfT(std::time::Instant::now());
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillModeAlternate, &mut path) != Status(0) || path.is_null() {
                return;
            }
            for w in pts.windows(2) {
                let _ = GdipAddPathLine(path, w[0].0, w[0].1, w[1].0, w[1].1);
            }
            if closed {
                let last = pts[pts.len() - 1];
                let _ = GdipAddPathLine(path, last.0, last.1, pts[0].0, pts[0].1);
                let _ = GdipClosePathFigure(path);
            }
            if let Some(color) = fill {
                let mut brush = std::ptr::null_mut();
                if GdipCreateSolidFill(color, &mut brush) == Status(0) && !brush.is_null() {
                    let _ = GdipFillPath(self.g, brush as *mut GpBrush, path);
                    let _ = GdipDeleteBrush(brush as *mut GpBrush);
                }
            }
            if let Some((color, width)) = stroke {
                let mut pen = std::ptr::null_mut();
                if GdipCreatePen1(color, width, UnitPixel, &mut pen) == Status(0) && !pen.is_null() {
                    let _ = GdipDrawPath(self.g, pen, path);
                    let _ = GdipDeletePen(pen);
                }
            }
            let _ = GdipDeletePath(path);
        }
    }

    /// 对已构造好的路径做填充 / 描边。
    unsafe fn paint_path(
        &self,
        path: *mut GpPath,
        fill: Option<u32>,
        stroke: Option<(u32, f32)>,
    ) {
        if let Some(color) = fill {
            let mut brush = std::ptr::null_mut();
            if GdipCreateSolidFill(color, &mut brush) == Status(0) && !brush.is_null() {
                let _ = GdipFillPath(self.g, brush as *mut GpBrush, path);
                let _ = GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
        if let Some((color, width)) = stroke {
            let mut pen = std::ptr::null_mut();
            if GdipCreatePen1(color, width, UnitPixel, &mut pen) == Status(0) && !pen.is_null() {
                let _ = GdipDrawPath(self.g, pen, path);
                let _ = GdipDeletePen(pen);
            }
        }
    }

    /// 一段线段（带圆头）。
    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        self.polyline(&[(x1, y1), (x2, y2)], false, None, Some((color, width)));
    }
}


/// 让 Win11 的 DWM 给窗口做原生圆角 + 柔和投影 + 主题色 1px 描边。
/// 成功后四角由系统按 alpha 抗锯齿裁出，比 `SetWindowRgn` 的硬裁剪干净得多。
/// 描边交给 DWM 画（会严格贴合系统圆角），调用方不要再自己 GDI+ 描外框，
/// 否则两条半径不一致的圆角叠在一起，四角会露出一圈「裁剪不干净」的灰色弧线。
/// 老系统（Win10 及更早）返回 false，调用方退回 `SetWindowRgn` + 自行描边。
pub fn round_window(h: HWND, border: Option<(u8, u8, u8)>) -> bool {
    unsafe {
        // DWMWA_WINDOW_CORNER_PREFERENCE(33) = DWMWCP_ROUND(2)
        let pref: i32 = 2;
        if DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(33),
            &pref as *const i32 as *const core::ffi::c_void,
            4,
        )
        .is_err()
        {
            return false;
        }
        match border {
            Some(c) => set_border_color(h, c),
            None => {
                // DWMWA_BORDER_COLOR(34) = DWMWA_COLOR_NONE(0xFFFFFFFE)：不画描边
                let none: u32 = 0xFFFF_FFFE;
                let _ = DwmSetWindowAttribute(
                    h,
                    DWMWINDOWATTRIBUTE(34),
                    &none as *const u32 as *const core::ffi::c_void,
                    4,
                );
            }
        }
        true
    }
}

/// 打开 / 关闭 DWM 给顶层窗画的投影（DWMWA_NCRENDERING_POLICY：USEWINDOWSTYLE=0 / DISABLED=1）。
/// 关闭投影后 Win11 圆角仍由 DWMWA_WINDOW_CORNER_PREFERENCE 生效，只是四周不再有柔和阴影。
pub fn set_window_shadow(h: HWND, on: bool) {
    let policy: i32 = if on { 0 } else { 1 };
    unsafe {
        // DWMWA_NCRENDERING_POLICY(2)
        let _ = DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(2),
            &policy as *const i32 as *const core::ffi::c_void,
            4,
        );
    }
}

/// 设置 DWM 绘制的 1px 窗口描边颜色（COLORREF = 0x00BBGGRR）。
pub fn set_border_color(h: HWND, border: (u8, u8, u8)) {
    let color: u32 = (border.0 as u32) | ((border.1 as u32) << 8) | ((border.2 as u32) << 16);
    unsafe {
        // DWMWA_BORDER_COLOR(34)
        let _ = DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(34),
            &color as *const u32 as *const core::ffi::c_void,
            4,
        );
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        if !self.g.is_null() {
            unsafe {
                let _ = GdipDeleteGraphics(self.g);
            }
            self.g = std::ptr::null_mut();
        }
    }
}
