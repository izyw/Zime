//! 框选截图（全局热键触发，由热键线程调用）。
//!
//! 流程：抓一份整个虚拟桌面的 32 位位图 → 盖一层无边框全屏遮罩窗（画面冻结 + 半透明变暗）
//! → 鼠标拖出选区 → 松开左键把选区写入剪贴板（CF_DIB）并关窗；Esc / 右键取消。
//! 遮罩窗建在热键线程上，消息由 hotkey.rs 的消息循环 `DispatchMessageW` 送来。

#![allow(non_snake_case)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GlobalFree, COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
#[allow(unused_imports)]
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, GetDC, GetTextExtentPoint32W,
    InvalidateRect, ReleaseDC, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER,
    ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CAPTUREBLT,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, HBRUSH, HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, LoadCursorW, RegisterClassW,
    SetForegroundWindow, CS_HREDRAW, CS_VREDRAW, IDC_CROSS, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN,
    WNDCLASSW,
};

use crate::gfx::{argb, Gfx};

const CF_DIB: u32 = 8;
const ACCENT: (u8, u8, u8) = (236, 106, 76); // 素笺朱砂（深色强调色，压暗遮罩上更醒目）
/// 遮罩变暗度（0..255）
const DIM_ALPHA: u8 = 110;

static ACTIVE: AtomicBool = AtomicBool::new(false);

struct Overlay {
    vx: i32,
    vy: i32,
    w: i32,
    h: i32,
    /// 冻结的整屏截图（top-down 32bpp BGRA）
    shot_dc: HDC,
    shot_bmp: HBITMAP,
    bits: *const u8,
    /// 全屏半透明黑色遮罩
    dim_dc: HDC,
    dim_bmp: HBITMAP,
    start: Option<(i32, i32)>,
    cur: (i32, i32),
    dragging: bool,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 创建一张 top-down 32bpp DIB 并选进新建的兼容 DC。返回 (dc, bmp, bits)。
unsafe fn new_dib(screen: HDC, w: i32, h: i32) -> Option<(HDC, HBITMAP, *mut core::ffi::c_void)> {
    let mem = CreateCompatibleDC(Some(screen));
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
            Some((mem, bmp, bits))
        }
        Err(_) => {
            let _ = DeleteDC(mem);
            None
        }
    }
}

/// 热键按下：抓屏并弹出框选遮罩。返回是否成功进入框选。
pub fn open() -> bool {
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return false; // 已经在框选中
    }
    let ok = unsafe { open_inner() };
    if !ok {
        ACTIVE.store(false, Ordering::SeqCst);
    }
    ok
}

unsafe fn open_inner() -> bool {
    let vx = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN);
    let vy = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN);
    let w = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN);
    let vh = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN);
    if w <= 0 || vh <= 0 {
        return false;
    }
    let screen = GetDC(None);
    let Some((shot_dc, shot_bmp, bits)) = new_dib(screen, w, vh) else {
        ReleaseDC(None, screen);
        return false;
    };
    let blt_ok = BitBlt(shot_dc, 0, 0, w, vh, Some(screen), vx, vy, SRCCOPY | CAPTUREBLT).is_ok();
    ReleaseDC(None, screen);
    if !blt_ok {
        let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
        let _ = DeleteDC(shot_dc);
        return false;
    }
    // 遮罩位图：每像素 0xAARRGGBB 预乘（纯黑，颜色分量都是 0）
    let screen2 = GetDC(None);
    let Some((dim_dc, dim_bmp, dim_bits)) = new_dib(screen2, w, vh) else {
        ReleaseDC(None, screen2);
        let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
        let _ = DeleteDC(shot_dc);
        return false;
    };
    ReleaseDC(None, screen2);
    {
        let px = dim_bits as *mut u32;
        let n = w as usize * vh as usize;
        let v = (DIM_ALPHA as u32) << 24;
        for i in 0..n {
            *px.add(i) = v;
        }
    }

    crate::gfx::init();
    let hinst: HINSTANCE = match GetModuleHandleW(None) {
        Ok(m) => m.into(),
        Err(_) => {
            let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
            let _ = DeleteDC(shot_dc);
            let _ = DeleteObject(HGDIOBJ(dim_bmp.0));
            let _ = DeleteDC(dim_dc);
            return false;
        }
    };
    let class_name = wide_nul("ZimeShotOverlay");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(overlay_proc),
        hInstance: hinst,
        hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    RegisterClassW(&wc);
    let title = wide_nul("Zime 截图");
    let h = match CreateWindowExW(
        WINDOW_EX_STYLE(0x0000_0008 | 0x0000_0080), // WS_EX_TOPMOST | WS_EX_TOOLWINDOW
        PCWSTR(class_name.as_ptr()),
        PCWSTR(title.as_ptr()),
        WINDOW_STYLE(0x8000_0000 | 0x1000_0000), // WS_POPUP | WS_VISIBLE
        vx,
        vy,
        w,
        vh,
        None,
        None,
        Some(hinst),
        None,
    ) {
        Ok(h) => h,
        Err(_) => {
            // 遮罩窗建不出来：退回整屏进剪贴板，至少不丢功能
            let ok = copy_region(bits as *const u8, w, 0, 0, w, vh);
            let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
            let _ = DeleteDC(shot_dc);
            let _ = DeleteObject(HGDIOBJ(dim_bmp.0));
            let _ = DeleteDC(dim_dc);
            crate::log(&format!("SHOT overlay failed, fullscreen ok={}", ok));
            return ok;
        }
    };
    OVERLAY.with(|c| {
        *c.borrow_mut() = Some(Overlay {
            vx,
            vy,
            w,
            h: vh,
            shot_dc,
            shot_bmp,
            bits: bits as *const u8,
            dim_dc,
            dim_bmp,
            start: None,
            cur: (0, 0),
            dragging: false,
        });
    });
    let _ = SetForegroundWindow(h);
    let _ = SetFocus(Some(h));
    let _ = InvalidateRect(Some(h), None, false);
    true
}

/// 当前选区（客户端坐标，已裁剪到窗口内且按左上→右下排好）。宽高不足 2 视为没选。
fn sel_rect(ov: &Overlay) -> Option<(i32, i32, i32, i32)> {
    if !ov.dragging && ov.start.is_none() {
        return None;
    }
    let (sx, sy) = ov.start?;
    sel_bounds((sx, sy), ov.cur, ov.w, ov.h)
}

/// 两点之间的选区矩形（夹到窗口内；太小的视为无效）。
fn sel_bounds(start: (i32, i32), cur: (i32, i32), w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    let (x0, x1) = (start.0.min(cur.0).clamp(0, w), start.0.max(cur.0).clamp(0, w));
    let (y0, y1) = (start.1.min(cur.1).clamp(0, h), start.1.max(cur.1).clamp(0, h));
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return None;
    }
    Some((x0, y0, x1, y1))
}

fn rgb(c: (u8, u8, u8)) -> COLORREF {
    COLORREF(c.0 as u32 | ((c.1 as u32) << 8) | ((c.2 as u32) << 16))
}

fn paint(dc: HDC) {
    OVERLAY.with(|cell| {
        let b = cell.borrow();
        let Some(ov) = b.as_ref() else { return };
        unsafe {
            let _ = BitBlt(dc, 0, 0, ov.w, ov.h, Some(ov.shot_dc), 0, 0, SRCCOPY);
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = AlphaBlend(dc, 0, 0, ov.w, ov.h, ov.dim_dc, 0, 0, ov.w, ov.h, bf);
            let Some((x0, y0, x1, y1)) = sel_rect(ov) else { return };
            // 选区内还原成原亮度
            let _ = BitBlt(dc, x0, y0, x1 - x0, y1 - y0, Some(ov.shot_dc), x0, y0, SRCCOPY);
            // 品牌蓝描边
            if let Some(g) = Gfx::new(dc) {
                g.round_rect(
                    x0 as f32,
                    y0 as f32,
                    x1 as f32,
                    y1 as f32,
                    2.0,
                    None,
                    Some((argb(ACCENT), 2.0)),
                );
                size_chip(dc, &g, x0, y0, x1, y1, ov.w, ov.h);
            }
        }
    });
}

/// 选区右下角（放不下就放内侧左上）的小尺寸标签：`宽 × 高`。
unsafe fn size_chip(dc: HDC, g: &Gfx, x0: i32, y0: i32, x1: i32, y1: i32, win_w: i32, win_h: i32) {
    let txt = format!(" {} × {} ", x1 - x0, y1 - y0);
    let face = wide_nul("Microsoft YaHei UI");
    let f = CreateFontW(
        -13,
        0,
        0,
        0,
        600,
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
    let old = SelectObject(dc, f.into());
    let wv: Vec<u16> = txt.encode_utf16().collect();
    let mut sz = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &wv, &mut sz);
    let cw = sz.cx + 12;
    let ch = 22;
    // 优先放选区下方外侧；下方越界就放选区内侧底部
    let mut cx = x1 - cw;
    let mut cy = y1 + 6;
    if cy + ch > win_h {
        cy = y1 - ch - 6;
    }
    if cx < 0 {
        cx = 0;
    }
    if cx + cw > win_w {
        cx = win_w - cw;
    }
    if cy < 0 {
        cy = y0 + 6;
    }
    g.round_rect(
        cx as f32,
        cy as f32,
        (cx + cw) as f32,
        (cy + ch) as f32,
        5.0,
        Some(argb(ACCENT)),
        None,
    );
    let mut rc = RECT { left: cx, top: cy, right: cx + cw, bottom: cy + ch };
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, rgb((255, 255, 255)));
    let mut wbuf = wv.clone();
    DrawTextW(dc, &mut wbuf[..], &mut rc, DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX);
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(f.0));
}

unsafe extern "system" fn overlay_proc(
    h: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        // WM_ERASEBKGND：背景由 paint 整屏铺满；不处理的话系统每帧先擦成空白 → 拖动时闪烁
        0x0014 => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint(dc);
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            OVERLAY.with(|c| {
                if let Some(ov) = c.borrow_mut().as_mut() {
                    ov.start = Some((x, y));
                    ov.cur = (x, y);
                    ov.dragging = true;
                }
            });
            SetCapture(h);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            // 只重画「旧选区 ∪ 新选区」并适当外扩（描边 + 尺寸标签），不整屏重绘 → 不闪
            let dirty = OVERLAY.with(|c| {
                let mut b = c.borrow_mut();
                let ov = b.as_mut()?;
                if !ov.dragging {
                    return None;
                }
                let old = ov.cur;
                ov.cur = (x, y);
                let s = ov.start?;
                let old_r = sel_bounds(s, old, ov.w, ov.h);
                let new_r = sel_bounds(s, (x, y), ov.w, ov.h);
                Some((old_r, new_r))
            });
            if let Some((a, b)) = dirty {
                let mut l = i32::MAX;
                let mut t = i32::MAX;
                let mut r = i32::MIN;
                let mut bo = i32::MIN;
                let mut any = false;
                for (x0, y0, x1, y1) in [a, b].into_iter().flatten() {
                    l = l.min(x0);
                    t = t.min(y0);
                    r = r.max(x1);
                    bo = bo.max(y1);
                    any = true;
                }
                if any {
                    let rc = RECT {
                        left: l - 150,
                        top: t - 40,
                        right: r + 16,
                        bottom: bo + 44,
                    };
                    let _ = InvalidateRect(Some(h), Some(&rc), false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            // 取选区并清理状态，再复制、关窗（日志/剪贴板期间不持锁）
            let got = OVERLAY.with(|c| {
                let mut b = c.borrow_mut();
                let Some(ov) = b.as_mut() else { return None };
                ov.dragging = false;
                let sel = sel_rect(ov);
                ov.start = None;
                sel.map(|(x0, y0, x1, y1)| {
                    (ov.bits, ov.w, ov.vx + x0, ov.vy + y0, x0, y0, x1 - x0, y1 - y0)
                })
            });
            if let Some((bits, full_w, ax, ay, x0, y0, rw, rh)) = got {
                let ok = copy_region(bits, full_w, x0, y0, rw, rh);
                crate::log(&format!("SHOT region {}x{} at {},{} ok={}", rw, rh, ax, ay, ok));
                let _ = DestroyWindow(h);
            } else {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            crate::log("SHOT cancelled");
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == 0x1B {
                // Esc
                crate::log("SHOT cancelled");
                let _ = DestroyWindow(h);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            OVERLAY.with(|c| {
                if let Some(ov) = c.borrow_mut().take() {
                    unsafe {
                        let _ = DeleteObject(HGDIOBJ(ov.shot_bmp.0));
                        let _ = DeleteDC(ov.shot_dc);
                        let _ = DeleteObject(HGDIOBJ(ov.dim_bmp.0));
                        let _ = DeleteDC(ov.dim_dc);
                    }
                }
            });
            ACTIVE.store(false, Ordering::SeqCst);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wparam, lparam),
    }
}

/// 从整屏截图里切出 `(x0,y0)-(x0+rw,y0+rh)` 写进剪贴板（CF_DIB，32 位 top-down，alpha 补满）。
unsafe fn copy_region(
    bits: *const u8,
    full_w: i32,
    x0: i32,
    y0: i32,
    rw: i32,
    rh: i32,
) -> bool {
    if rw <= 0 || rh <= 0 || full_w <= 0 || bits.is_null() {
        return false;
    }
    let row_bytes = rw as usize * 4;
    let mut buf = vec![0u8; row_bytes * rh as usize];
    for row in 0..rh {
        let src = ((y0 + row) * full_w + x0) as usize * 4;
        let dst = row as usize * row_bytes;
        std::ptr::copy_nonoverlapping(bits.add(src), buf.as_mut_ptr().add(dst), row_bytes);
    }
    let mut i = 3;
    while i < buf.len() {
        buf[i] = 0xFF; // BitBlt 来的 alpha 是 0，不补满会被部分接收方当全透明
        i += 4;
    }
    let hdr = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: rw,
        biHeight: -rh,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    put_clipboard_dib(&hdr, buf.as_ptr(), buf.len())
}

/// 把 BITMAPINFOHEADER + 像素拷进一块 GMEM_MOVEABLE，交给剪贴板（CF_DIB）。
unsafe fn put_clipboard_dib(hdr: &BITMAPINFOHEADER, bits: *const u8, pixels: usize) -> bool {
    let hsz = std::mem::size_of::<BITMAPINFOHEADER>();
    let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, hsz + pixels) else {
        return false;
    };
    let p = GlobalLock(hmem) as *mut u8;
    if p.is_null() {
        let _ = GlobalFree(Some(hmem));
        return false;
    }
    std::ptr::copy_nonoverlapping(hdr as *const BITMAPINFOHEADER as *const u8, p, hsz);
    std::ptr::copy_nonoverlapping(bits, p.add(hsz), pixels);
    let _ = GlobalUnlock(hmem);
    // 剪贴板可能被别的程序短暂占用：重试
    let mut opened = false;
    for _ in 0..60 {
        if OpenClipboard(None).is_ok() {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    if !opened {
        crate::log("SHOT clipboard fail: OpenClipboard timeout");
        let _ = GlobalFree(Some(hmem));
        return false;
    }
    let mut ok = false;
    if EmptyClipboard().is_ok() {
        // 成功后所有权归系统，不能再 GlobalFree
        ok = SetClipboardData(CF_DIB, Some(HANDLE(hmem.0))).is_ok();
        if ok {
            // 立刻回读确认真的能取到（而不是只看 API 返回成功）
            let seen = windows::Win32::System::DataExchange::GetClipboardData(CF_DIB)
                .map(|h| !h.0.is_null())
                .unwrap_or(false);
            if !seen {
                crate::log("SHOT clipboard fail: GetClipboardData verify failed");
                ok = false;
            }
        } else {
            crate::log("SHOT clipboard fail: SetClipboardData failed");
        }
    } else {
        crate::log("SHOT clipboard fail: EmptyClipboard failed");
    }
    let _ = CloseClipboard();
    if !ok {
        let _ = GlobalFree(Some(hmem));
    }
    ok
}

// 让未使用的导入不报警（保留给后续标注工具）
#[allow(dead_code)]
fn _keep(_: HBRUSH, _: HFONT) {}
