//! 截图（全局热键 / 状态栏按钮触发）。
//!
//! 参考微信截图：
//! - 进入即冻结整屏（压暗），鼠标悬停的顶层窗口自动预选（高亮 + 标题/尺寸），单击确认；
//!   也可以直接按住左键拖出任意区域；
//! - 选中后不消失，保持选区态：指针工具下可拖动选区、拖边/角改大小（未编辑前），
//!   选区下方（放不下则上方/内侧）弹出工具栏：指针、矩形、椭圆、箭头、画笔、马赛克、文字、
//!   撤销、旋转、保存、完成（复制并关闭）、关闭；
//! - 标注直接光栅化到选区图像（work），可撤销（20 步快照），可顺时针旋转 90°；
//! - 保存：系统另存为对话框 → GDI+ 写 PNG；完成：写剪贴板（CF_DIB + CF_DIBV5 + PNG）并关窗；Esc / 右键取消。
//!
//! 不闪烁的做法：整屏截图 → 预压暗副本 dim；每帧先在离屏 frame 位图上合成完整画面
//! （压暗底 → 还原高亮区 → 选区图 / work 图 → 边框/标签/工具栏/标注预览），
//! WM_PAINT 里只做一次 frame → 窗口 DC 的 BitBlt；不擦背景（WM_ERASEBKGND 返回 1）。
//!
//! 线程模型：每次截图起一条独立线程 `zime-shot`，遮罩窗和消息循环都在该线程，
//! `open()` 可从热键线程或状态栏线程调用（等窗口建好后返回）；保存对话框的模态循环
//! 也不会卡住状态栏 / 热键线程。ACTIVE 防重入。

#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use windows::core::{BOOL, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    GlobalFree, COLORREF, HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, GetDC, InvalidateRect, ReleaseDC, SelectObject, SetBkMode, SetTextColor, ANTIALIASED_QUALITY,
    BITMAPINFO, BITMAPINFOHEADER, BITMAPV5HEADER, BI_BITFIELDS, BI_RGB, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, HFONT,
    HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, TRANSPARENT, CAPTUREBLT,
};
use windows::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromScan0, GdipDisposeImage, GdipSaveImageToFile, GdipSaveImageToStream,
    GpBitmap, GpImage,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, GetHGlobalFromStream,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, EnumWindows, GetCursorPos, GetForegroundWindow, GetMessageW, GetParent, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW,
    SendMessageW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TranslateMessage, GWL_EXSTYLE, GWLP_WNDPROC, HWND_TOPMOST, IDC_ARROW, IDC_CROSS,
    IDC_HAND, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_SIZEALL, MSG, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_SHOW, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_RBUTTONDOWN, WM_SETFONT, WS_BORDER, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE, WNDCLASSW, WNDPROC, ES_AUTOHSCROLL, ES_LEFT,
    WINDOW_EX_STYLE, WINDOW_STYLE,
};

use crate::gfx::{argb, Gfx};
use crate::theme;

const CF_DIB: u32 = 8;
/// CF_DIBV5（带 alpha 掩码的 32 位位图）
const CF_DIBV5: u32 = 17;
/// 素笺朱砂：选区边框、标注、工具栏激活态
const ACCENT: (u8, u8, u8) = (236, 106, 76);
/// 遮罩变暗度（0..255）
const DIM_ALPHA: u8 = 110;
/// 按下后位移超过它才算「拖动」，否则算单击
const DRAG_SLOP: i32 = 4;
const WM_APP_COMMIT_TEXT: u32 = 0x8000 + 21;
const WM_APP_CANCEL_TEXT: u32 = 0x8000 + 22;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_ERASEBKGND_MSG: u32 = 0x0014;
const WM_SETCURSOR_MSG: u32 = 0x0020;
const WM_DESTROY_MSG: u32 = 0x0002;
const PNG_CLSID: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
/// top-down 32bpp ARGB（GDI+ PixelFormat32bppARGB）
const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;

static ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct RectI {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl RectI {
    fn w(&self) -> i32 {
        (self.x1 - self.x0).max(0)
    }
    fn h(&self) -> i32 {
        (self.y1 - self.y0).max(0)
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
    fn valid(&self) -> bool {
        self.w() >= 2 && self.h() >= 2
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Pointer,
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Mosaic,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TbBtn {
    Pointer,
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Mosaic,
    Text,
    Undo,
    Rotate,
    Save,
    Copy,
    Close,
}

impl TbBtn {
    fn tool(self) -> Option<Tool> {
        match self {
            TbBtn::Pointer => Some(Tool::Pointer),
            TbBtn::Rect => Some(Tool::Rect),
            TbBtn::Ellipse => Some(Tool::Ellipse),
            TbBtn::Arrow => Some(Tool::Arrow),
            TbBtn::Pen => Some(Tool::Pen),
            TbBtn::Mosaic => Some(Tool::Mosaic),
            TbBtn::Text => Some(Tool::Text),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AnnotKind {
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Mosaic,
}

impl AnnotKind {
    fn name(self) -> &'static str {
        match self {
            AnnotKind::Rect => "rect",
            AnnotKind::Ellipse => "ellipse",
            AnnotKind::Arrow => "arrow",
            AnnotKind::Pen => "pen",
            AnnotKind::Mosaic => "mosaic",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Annot {
    kind: AnnotKind,
    start: (i32, i32),
    cur: (i32, i32),
}

/// 未选中阶段的左键按下状态。
#[derive(Clone, Copy, Debug)]
enum PickDrag {
    Pending { start: (i32, i32) },
    Region { start: (i32, i32), cur: (i32, i32) },
}

/// 选中阶段的鼠标拖拽动作。
#[derive(Clone, Copy, Debug)]
enum SelDrag {
    Move { grab: (i32, i32) },
    /// edge 位掩码：1=左 2=右 4=上 8=下
    Resize { edge: u8, orig: RectI },
    NewRegion { start: (i32, i32), cur: (i32, i32) },
    Toolbar { idx: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HoverHit {
    rect: RectI,
    title: String,
}

struct Work {
    dc: HDC,
    bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    bits: *mut u8,
    w: i32,
    h: i32,
}

struct UndoSnap {
    px: Vec<u8>,
    w: i32,
    h: i32,
    sel: RectI,
}

struct TextEdit {
    hwnd: HWND,
    font: HFONT,
    /// 编辑框在遮罩窗客户区里的位置
    x: i32,
    y: i32,
}

struct Shot {
    win: HWND,
    vx: i32,
    vy: i32,
    w: i32,
    h: i32,
    scale: f32,
    /// 冻结的整屏截图（top-down 32bpp BGRA，alpha 0）
    shot_dc: HDC,
    shot_bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    shot_bits: *const u8,
    /// 预压暗的整屏（每像素 BGRA + alpha 0xFF）
    dim_dc: HDC,
    dim_bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    /// 合成帧缓冲
    frame_dc: HDC,
    frame_bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    selected: bool,
    hover: Option<HoverHit>,
    press: Option<PickDrag>,
    sel: RectI,
    work: Option<Work>,
    undo: Vec<UndoSnap>,
    tool: Tool,
    hover_btn: Option<usize>,
    pressed_btn: Option<usize>,
    drag: Option<SelDrag>,
    annot: Option<Annot>,
    pen_pts: Vec<(i32, i32)>,
    text: Option<TextEdit>,
    cursor: (i32, i32),
}

thread_local! {
    static SHOT: RefCell<Option<Shot>> = const { RefCell::new(None) };
    static TEXT_OLD: Cell<isize> = const { Cell::new(0) };
}

fn with_shot<R>(f: impl FnOnce(&mut Shot) -> R) -> Option<R> {
    SHOT.with(|c| match c.try_borrow_mut() {
        Ok(mut b) => b.as_mut().map(f),
        Err(_) => None, // 消息重入时跳过，避免 RefCell panic
    })
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn lp_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn rgb(c: (u8, u8, u8)) -> COLORREF {
    COLORREF(c.0 as u32 | ((c.1 as u32) << 8) | ((c.2 as u32) << 16))
}

fn invalidate(h: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

/// 创建一张 top-down 32bpp DIB 并选进新建的兼容 DC。返回 (dc, bmp, bits)。
unsafe fn new_dib(screen: HDC, w: i32, h: i32) -> Option<(HDC, windows::Win32::Graphics::Gdi::HBITMAP, *mut core::ffi::c_void)> {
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

// ---------------------------------------------------------------- 入口

/// 进入截图。返回是否成功进入（已经在截图中返回 false）。
pub fn open() -> bool {
    if ACTIVE.swap(true, Ordering::SeqCst) {
        return false;
    }
    let (tx, rx) = mpsc::channel::<bool>();
    let spawned = std::thread::Builder::new()
        .name("zime-shot".into())
        .spawn(move || {
            unsafe {
                if let Some(win) = create_overlay(&tx) {
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let _ = win;
                }
            }
            ACTIVE.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        ACTIVE.store(false, Ordering::SeqCst);
        return false;
    }
    rx.recv_timeout(Duration::from_millis(2500)).unwrap_or(false)
}

/// 抓屏、建遮罩窗、初始化状态；成功时通过 tx 报 true 并返回窗口句柄。
unsafe fn create_overlay(tx: &mpsc::Sender<bool>) -> Option<HWND> {
    crate::gfx::init();
    let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
    let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
    let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
    let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
    if w <= 0 || vh <= 0 {
        let _ = tx.send(false);
        return None;
    }
    let screen = GetDC(None);
    let Some((shot_dc, shot_bmp, shot_bits)) = new_dib(screen, w, vh) else {
        ReleaseDC(None, screen);
        let _ = tx.send(false);
        return None;
    };
    let blt_ok = BitBlt(shot_dc, 0, 0, w, vh, Some(screen), vx, vy, SRCCOPY | CAPTUREBLT).is_ok();
    let Some((dim_dc, dim_bmp, dim_bits)) = new_dib(screen, w, vh) else {
        ReleaseDC(None, screen);
        let _ = DeleteDC(shot_dc);
        let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
        let _ = tx.send(false);
        return None;
    };
    let Some((frame_dc, frame_bmp, _frame_bits)) = new_dib(screen, w, vh) else {
        ReleaseDC(None, screen);
        let _ = DeleteDC(shot_dc);
        let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
        let _ = DeleteDC(dim_dc);
        let _ = DeleteObject(HGDIOBJ(dim_bmp.0));
        let _ = tx.send(false);
        return None;
    };
    ReleaseDC(None, screen);
    if !blt_ok {
        let _ = DeleteDC(shot_dc);
        let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
        let _ = DeleteDC(dim_dc);
        let _ = DeleteObject(HGDIOBJ(dim_bmp.0));
        let _ = DeleteDC(frame_dc);
        let _ = DeleteObject(HGDIOBJ(frame_bmp.0));
        let _ = tx.send(false);
        return None;
    }
    // 预压暗副本：像素 × (255 - DIM_ALPHA) / 255，alpha 补 0xFF
    {
        let src = shot_bits as *const u32;
        let dst = dim_bits as *mut u32;
        let n = (w as usize) * (vh as usize);
        let k = 255u32 - DIM_ALPHA as u32;
        let f = |v: u32| (v * k + 127) / 255;
        for i in 0..n {
            let p = *src.add(i);
            let b = f(p & 0xFF);
            let g = f((p >> 8) & 0xFF);
            let r = f((p >> 16) & 0xFF);
            *dst.add(i) = 0xFF00_0000 | (r << 16) | (g << 8) | b;
        }
    }

    let hinst: HINSTANCE = match GetModuleHandleW(None) {
        Ok(m) => m.into(),
        Err(_) => {
            let _ = DeleteDC(shot_dc);
            let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
            let _ = DeleteDC(dim_dc);
            let _ = DeleteObject(HGDIOBJ(dim_bmp.0));
            let _ = DeleteDC(frame_dc);
            let _ = DeleteObject(HGDIOBJ(frame_bmp.0));
            let _ = tx.send(false);
            return None;
        }
    };
    let class_name = wide_nul("ZimeShotOverlay");
    let wc = WNDCLASSW {
        style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
        lpfnWndProc: Some(overlay_proc),
        hInstance: hinst,
        hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    RegisterClassW(&wc);
    let title = wide_nul("Zime 截图");
    let h = match CreateWindowExW(
        WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0),
        PCWSTR(class_name.as_ptr()),
        PCWSTR(title.as_ptr()),
        WINDOW_STYLE(WS_POPUP.0),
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
            let ok = copy_from_bits(shot_bits as *const u8, w, 0, 0, w, vh);
            let _ = DeleteDC(shot_dc);
            let _ = DeleteObject(HGDIOBJ(shot_bmp.0));
            let _ = DeleteDC(dim_dc);
            let _ = DeleteObject(HGDIOBJ(dim_bmp.0));
            let _ = DeleteDC(frame_dc);
            let _ = DeleteObject(HGDIOBJ(frame_bmp.0));
            crate::log(&format!("SHOT overlay failed, fullscreen ok={}", ok));
            let _ = tx.send(ok);
            return None;
        }
    };

    let scale = (GetDpiForWindow(h).max(96) as f32) / 96.0;
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let cx = (pt.x - vx).clamp(0, w - 1);
    let cy = (pt.y - vy).clamp(0, vh - 1);

    let mut st = Shot {
        win: h,
        vx,
        vy,
        w,
        h: vh,
        scale,
        shot_dc,
        shot_bmp,
        shot_bits: shot_bits as *const u8,
        dim_dc,
        dim_bmp,
        frame_dc,
        frame_bmp,
        selected: false,
        hover: None,
        press: None,
        sel: RectI::default(),
        work: None,
        undo: Vec::new(),
        tool: Tool::Pointer,
        hover_btn: None,
        pressed_btn: None,
        drag: None,
        annot: None,
        pen_pts: Vec::new(),
        text: None,
        cursor: (cx, cy),
    };
    st.hover = find_window_at(&st, cx, cy);
    SHOT.with(|c| *c.borrow_mut() = Some(st));

    let _ = ShowWindow(h, SW_SHOW);
    let _ = SetWindowPos(
        h,
        Some(HWND_TOPMOST),
        0,
        0,
        0,
        0,
        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
    );
    force_foreground(h);
    let _ = tx.send(true);
    Some(h)
}

unsafe fn force_foreground(h: HWND) {
    let fg = GetForegroundWindow();
    let tid_cur = GetCurrentThreadId();
    let tid_fg = if fg.0.is_null() {
        0
    } else {
        GetWindowThreadProcessId(fg, None)
    };
    let attached = tid_fg != 0 && tid_fg != tid_cur && AttachThreadInput(tid_cur, tid_fg, true).as_bool();
    let _ = BringWindowToTop(h);
    let _ = SetForegroundWindow(h);
    let _ = SetFocus(Some(h));
    if attached {
        let _ = AttachThreadInput(tid_cur, tid_fg, false);
    }
}

// ---------------------------------------------------------------- 悬停窗口识别

struct HoverCtx {
    px: i32,
    py: i32,
    pid: u32,
    vx: i32,
    vy: i32,
    w: i32,
    h: i32,
    hit: Option<HoverHit>,
}

unsafe extern "system" fn enum_hover_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let ctx = &mut *(lp.0 as *mut HoverCtx);
    let mut pid = 0u32;
    let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == ctx.pid {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if ex & WS_EX_TRANSPARENT.0 != 0 {
        return BOOL(1);
    }
    let mut cloaked: u32 = 0;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut core::ffi::c_void,
        4,
    )
    .is_ok()
        && cloaked != 0
    {
        return BOOL(1);
    }
    let mut r = RECT::default();
    let got = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut r as *mut RECT as *mut core::ffi::c_void,
        std::mem::size_of::<RECT>() as u32,
    )
    .is_ok();
    if !got && GetWindowRect(hwnd, &mut r).is_err() {
        return BOOL(1);
    }
    if (r.right - r.left) < 24 || (r.bottom - r.top) < 24 {
        return BOOL(1);
    }
    if ctx.px < r.left || ctx.px >= r.right || ctx.py < r.top || ctx.py >= r.bottom {
        return BOOL(1);
    }
    let l = (r.left - ctx.vx).max(0);
    let t = (r.top - ctx.vy).max(0);
    let rr = (r.right - ctx.vx).min(ctx.w);
    let bb = (r.bottom - ctx.vy).min(ctx.h);
    let rect = RectI { x0: l, y0: t, x1: rr, y1: bb };
    if rect.w() < 4 || rect.h() < 4 {
        return BOOL(1);
    }
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(hwnd, &mut buf);
    let title = if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        String::new()
    };
    ctx.hit = Some(HoverHit { rect, title });
    BOOL(0)
}

fn find_window_at(st: &Shot, x: i32, y: i32) -> Option<HoverHit> {
    unsafe {
        let mut ctx = HoverCtx {
            px: st.vx + x,
            py: st.vy + y,
            pid: std::process::id(),
            vx: st.vx,
            vy: st.vy,
            w: st.w,
            h: st.h,
            hit: None,
        };
        let _ = EnumWindows(
            Some(enum_hover_proc),
            LPARAM(&mut ctx as *mut HoverCtx as isize),
        );
        ctx.hit
    }
}

// ---------------------------------------------------------------- 布局 & 命中

struct TbLayout {
    bg: RectI,
    items: Vec<(TbBtn, RectI)>,
    seps: Vec<i32>,
}

impl TbLayout {
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.items.iter().position(|(_, r)| r.contains(x, y))
    }
}

fn tb_enabled(st: &Shot, b: TbBtn) -> bool {
    match b {
        TbBtn::Undo => !st.undo.is_empty(),
        _ => true,
    }
}

fn tb_layout(sel: RectI, w: i32, h: i32, s: f32) -> TbLayout {
    let l = |v: f32| (v * s).round() as i32;
    let pad = l(5.0).max(3);
    let bw = l(30.0).max(22);
    let gap = l(2.0).max(1);
    let bh = l(28.0).max(20);
    let sep = 1;
    let groups: [&[TbBtn]; 3] = [
        &[
            TbBtn::Pointer,
            TbBtn::Rect,
            TbBtn::Ellipse,
            TbBtn::Arrow,
            TbBtn::Pen,
            TbBtn::Mosaic,
            TbBtn::Text,
        ],
        &[TbBtn::Undo, TbBtn::Rotate],
        &[TbBtn::Save, TbBtn::Copy, TbBtn::Close],
    ];
    let mut rel: Vec<(TbBtn, i32)> = Vec::with_capacity(12);
    let mut seps_rel: Vec<i32> = Vec::new();
    let mut x = pad;
    for (gi, g) in groups.iter().enumerate() {
        if gi > 0 {
            x += gap;
            seps_rel.push(x);
            x += sep + gap;
        }
        for (bi, b) in g.iter().enumerate() {
            if bi > 0 {
                x += gap;
            }
            rel.push((*b, x));
            x += bw;
        }
    }
    let tb_w = x + pad;
    let tb_h = bh + pad * 2;
    let margin = l(8.0).max(4);
    let edge = l(4.0).max(2);
    let mut bx = sel.x0 + (sel.w() - tb_w) / 2;
    bx = bx.clamp(0, (w - tb_w).max(0));
    let mut by = sel.y1 + margin;
    if by + tb_h > h - edge {
        let above = sel.y0 - margin - tb_h;
        if above >= edge {
            by = above;
        } else {
            by = (sel.y1 - tb_h - margin).clamp(edge, (h - tb_h - edge).max(edge));
        }
    }
    by = by.clamp(0, (h - tb_h).max(0));
    let bg = RectI { x0: bx, y0: by, x1: bx + tb_w, y1: by + tb_h };
    let items: Vec<(TbBtn, RectI)> = rel
        .into_iter()
        .map(|(b, rx)| {
            (
                b,
                RectI {
                    x0: bx + rx,
                    y0: by + pad,
                    x1: bx + rx + bw,
                    y1: by + pad + bh,
                },
            )
        })
        .collect();
    let seps = seps_rel.into_iter().map(|sx| bx + sx).collect();
    TbLayout { bg, items, seps }
}

fn sel_bounds(start: (i32, i32), cur: (i32, i32), w: i32, h: i32) -> Option<RectI> {
    let x0 = start.0.min(cur.0).clamp(0, w);
    let x1 = start.0.max(cur.0).clamp(0, w);
    let y0 = start.1.min(cur.1).clamp(0, h);
    let y1 = start.1.max(cur.1).clamp(0, h);
    let r = RectI { x0, y0, x1, y1 };
    if r.w() < 2 || r.h() < 2 {
        None
    } else {
        Some(r)
    }
}

// ---------------------------------------------------------------- 绘制

unsafe fn paint(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    if let Some(true) = with_shot(|st| {
        compose(st);
        BitBlt(dc, 0, 0, st.w, st.h, Some(st.frame_dc), 0, 0, SRCCOPY).is_ok()
    }) {
        // ok
    }
    let _ = EndPaint(h, &ps);
}

/// 把完整一帧合成到 frame_dc。
fn compose(st: &Shot) {
    unsafe {
        let _ = BitBlt(st.frame_dc, 0, 0, st.w, st.h, Some(st.dim_dc), 0, 0, SRCCOPY);
    }
    // 未选中阶段：悬停窗口 / 拖框预览
    let mut pick_hl: Option<(RectI, bool)> = None;
    if !st.selected {
        match st.press {
            Some(PickDrag::Region { start, cur }) => {
                pick_hl = sel_bounds(start, cur, st.w, st.h).map(|r| (r, false));
            }
            Some(PickDrag::Pending { .. }) => {
                pick_hl = st.hover.as_ref().map(|h| (h.rect, true));
            }
            None => {
                pick_hl = st.hover.as_ref().map(|h| (h.rect, true));
            }
        }
        if let Some((r, _)) = pick_hl {
            if r.valid() {
                unsafe {
                    let _ = BitBlt(st.frame_dc, r.x0, r.y0, r.w(), r.h(), Some(st.shot_dc), r.x0, r.y0, SRCCOPY);
                }
            }
        }
    } else {
        // 选中态：先把选区还原成原图 / work 图
        let sel = st.sel;
        if sel.valid() {
            unsafe {
                if let Some(wk) = st.work.as_ref() {
                    let cw = wk.w.min(st.w - sel.x0).max(0);
                    let ch = wk.h.min(st.h - sel.y0).max(0);
                    let _ = BitBlt(st.frame_dc, sel.x0, sel.y0, cw, ch, Some(wk.dc), 0, 0, SRCCOPY);
                } else {
                    let _ = BitBlt(st.frame_dc, sel.x0, sel.y0, sel.w(), sel.h(), Some(st.shot_dc), sel.x0, sel.y0, SRCCOPY);
                }
            }
        }
        // 新框选预览：临时还原该区域
        if let Some(SelDrag::NewRegion { start, cur }) = st.drag {
            if let Some(r) = sel_bounds(start, cur, st.w, st.h) {
                unsafe {
                    let _ = BitBlt(st.frame_dc, r.x0, r.y0, r.w(), r.h(), Some(st.shot_dc), r.x0, r.y0, SRCCOPY);
                }
            }
        }
    }

    let Some(g) = Gfx::new(st.frame_dc) else { return };
    let t = theme::cur();
    let s = st.scale;
    let border_w = (2.0 * s).max(2.0);

    if !st.selected {
        if let Some((r, is_hover)) = pick_hl {
            if r.valid() {
                g.round_rect(
                    r.x0 as f32,
                    r.y0 as f32,
                    r.x1 as f32,
                    r.y1 as f32,
                    2.0,
                    None,
                    Some((argb(ACCENT), border_w)),
                );
                if is_hover {
                    if let Some(hv) = st.hover.as_ref() {
                        let txt = if hv.title.is_empty() {
                            format!("{} × {}", r.w(), r.h())
                        } else {
                            format!("{}  ·  {} × {}", truncate_title(&hv.title, 28), r.w(), r.h())
                        };
                        let (cw, ch) = chip_size(&txt, s, 600);
                        let cx = (r.x0 + l2(2.0, s)).clamp(l2(4.0, s), (st.w - cw - l2(4.0, s)).max(l2(4.0, s)));
                        let mut cy = r.y0 - ch - l2(4.0, s);
                        if cy < l2(4.0, s) {
                            cy = r.y0 + l2(4.0, s);
                        }
                        unsafe {
                            draw_chip(&g, st.frame_dc, &txt, cx, cy, s, t.surface, t.ink, 600);
                        }
                    }
                } else {
                    let txt = format!("{} × {}", r.w(), r.h());
                    let (cw, ch) = chip_size(&txt, s, 600);
                    let mut cx = r.x1 - cw;
                    let mut cy = r.y1 + l2(6.0, s);
                    if cy + ch > st.h - l2(4.0, s) {
                        cy = r.y1 - ch - l2(6.0, s);
                    }
                    if cx < l2(4.0, s) {
                        cx = l2(4.0, s);
                    }
                    if cx + cw > st.w - l2(4.0, s) {
                        cx = st.w - cw - l2(4.0, s);
                    }
                    if cy < l2(4.0, s) {
                        cy = r.y0 + l2(6.0, s);
                    }
                    unsafe {
                        draw_chip(&g, st.frame_dc, &txt, cx, cy, s, ACCENT, (255, 255, 255), 600);
                    }
                }
            }
        } else {
            let txt = "单击选择窗口  ·  拖动框选区域  ·  Esc 取消";
            let (cw, _ch) = chip_size(txt, s, 500);
            let cx = ((st.w - cw) / 2).max(l2(4.0, s));
            let cy = l2(14.0, s).max(l2(4.0, s));
            unsafe {
                draw_chip(&g, st.frame_dc, txt, cx, cy, s, t.surface, t.ink2, 500);
            }
        }
        return;
    }

    // 选中态
    let sel = st.sel;
    // 标注进行中的预览
    if let Some(an) = st.annot.as_ref() {
        draw_annot_preview(&g, an, &st.pen_pts, &sel, st.scale);
    }
    if sel.valid() {
        g.round_rect(
            sel.x0 as f32,
            sel.y0 as f32,
            sel.x1 as f32,
            sel.y1 as f32,
            2.0,
            None,
            Some((argb(ACCENT), border_w)),
        );
        // 角手柄（指针工具且未编辑锁定）
        if st.tool == Tool::Pointer && st.work.is_none() && st.drag.is_none() {
            let hs = l2(4.0, s).max(3);
            for (px, py) in [
                (sel.x0, sel.y0),
                (sel.x1, sel.y0),
                (sel.x0, sel.y1),
                (sel.x1, sel.y1),
            ] {
                g.round_rect(
                    (px - hs) as f32,
                    (py - hs) as f32,
                    (px + hs) as f32,
                    (py + hs) as f32,
                    1.5,
                    Some(argb(ACCENT)),
                    Some((argb((255, 255, 255)), 1.0)),
                );
            }
        }
        // 尺寸标签：选区左上内侧
        let txt = format!("{} × {}", sel.w(), sel.h());
        unsafe {
            draw_chip(
                &g,
                st.frame_dc,
                &txt,
                sel.x0 + l2(8.0, s),
                sel.y0 + l2(8.0, s),
                s,
                t.surface,
                t.ink,
                600,
            );
        }
    }
    // 新框选预览边框
    if let Some(SelDrag::NewRegion { start, cur }) = st.drag {
        if let Some(r) = sel_bounds(start, cur, st.w, st.h) {
            g.round_rect(
                r.x0 as f32,
                r.y0 as f32,
                r.x1 as f32,
                r.y1 as f32,
                2.0,
                None,
                Some((argb(ACCENT), border_w)),
            );
            let txt = format!("{} × {}", r.w(), r.h());
            unsafe {
                draw_chip(&g, st.frame_dc, &txt, r.x0 + l2(8.0, s), r.y0 + l2(8.0, s), s, t.surface, t.ink, 600);
            }
        }
    }
    // 工具栏
    let tb = tb_layout(sel, st.w, st.h, s);
    unsafe {
        draw_toolbar(&g, &tb, st, &t, s);
    }
}

fn l2(v: f32, s: f32) -> i32 {
    (v * s).round() as i32
}

fn truncate_title(title: &str, max_chars: usize) -> String {
    let chars: Vec<char> = title.chars().collect();
    if chars.len() <= max_chars {
        return title.to_string();
    }
    let mut out: String = chars[..max_chars.saturating_sub(1)].iter().collect();
    out.push('…');
    out
}

fn chip_size(txt: &str, s: f32, weight: u32) -> (i32, i32) {
    let fp = ((13.0 * s).round() as i32).max(11);
    let tw = crate::emojitext::measure(txt, fp, weight).max(8);
    let padx = l2(10.0, s).max(6);
    let cw = tw + padx * 2;
    let ch = l2(24.0, s).max(18);
    (cw, ch)
}

unsafe fn draw_chip(
    g: &Gfx,
    dc: HDC,
    txt: &str,
    x: i32,
    y: i32,
    s: f32,
    bg_col: (u8, u8, u8),
    fg_col: (u8, u8, u8),
    weight: u32,
) -> RectI {
    let (cw, ch) = chip_size(txt, s, weight);
    let r = RectI { x0: x, y0: y, x1: x + cw, y1: y + ch };
    g.round_rect(
        r.x0 as f32,
        r.y0 as f32,
        r.x1 as f32,
        r.y1 as f32,
        (6.0 * s).max(4.0),
        Some(argb(bg_col)),
        None,
    );
    let fp = ((13.0 * s).round() as i32).max(11);
    let tr = RECT { left: r.x0, top: r.y0, right: r.x1, bottom: r.y1 };
    if !crate::emojitext::draw_center(dc, txt, tr, fp, weight, fg_col) {
        gdi_text(dc, txt, tr, fp, weight as i32, fg_col, true);
    }
    r
}

unsafe fn gdi_text(dc: HDC, txt: &str, mut rc: RECT, px: i32, weight: i32, col: (u8, u8, u8), center: bool) {
    let face = wide_nul("Microsoft YaHei UI");
    let f = CreateFontW(
        -px,
        0,
        0,
        0,
        weight,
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
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, rgb(col));
    let mut wv: Vec<u16> = txt.encode_utf16().collect();
    let fmt = DT_SINGLELINE
        | DT_VCENTER
        | DT_NOPREFIX
        | if center { DT_CENTER } else { DT_LEFT };
    DrawTextW(dc, &mut wv[..], &mut rc, fmt);
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(f.0));
}

unsafe fn draw_toolbar(g: &Gfx, tb: &TbLayout, st: &Shot, t: &theme::Tokens, s: f32) {
    let bg = tb.bg;
    g.round_rect(
        bg.x0 as f32,
        bg.y0 as f32,
        bg.x1 as f32,
        bg.y1 as f32,
        (10.0 * s).max(6.0),
        Some(argb(t.surface)),
        Some((argb(t.border), 1.0)),
    );
    let sep_h = l2(14.0, s).max(8);
    let sy = bg.y0 + (bg.h() - sep_h) / 2;
    for sx in tb.seps.iter() {
        g.round_rect(
            *sx as f32,
            sy as f32,
            (*sx + 1) as f32,
            (sy + sep_h) as f32,
            0.0,
            Some(argb(t.line)),
            None,
        );
    }
    let br = (6.0 * s).max(4.0);
    for (i, (b, r)) in tb.items.iter().enumerate() {
        let enabled = tb_enabled(st, *b);
        let pr = st.pressed_btn == Some(i);
        let hov = st.hover_btn == Some(i) && enabled;
        let active = if *b == TbBtn::Pointer {
            st.tool == Tool::Pointer
        } else {
            b.tool().map(|tl| tl == st.tool).unwrap_or(false)
        };
        if pr || active {
            g.round_rect(
                r.x0 as f32,
                r.y0 as f32,
                r.x1 as f32,
                r.y1 as f32,
                br,
                Some(argb(if pr { t.press } else { t.hover })),
                None,
            );
        } else if hov {
            g.round_rect(
                r.x0 as f32,
                r.y0 as f32,
                r.x1 as f32,
                r.y1 as f32,
                br,
                Some(argb(t.hover)),
                None,
            );
        }
        let col = if !enabled {
            t.ink3
        } else if active {
            t.accent
        } else if hov || pr {
            t.ink
        } else {
            t.ink2
        };
        draw_tb_icon(g, *b, r, col, s);
    }
}

/// 工具栏 16px 线性图标（中心为原点，u = 1 个图标像素）。
fn draw_tb_icon(g: &Gfx, b: TbBtn, r: &RectI, col: (u8, u8, u8), s: f32) {
    let cx = (r.x0 + r.x1) as f32 / 2.0;
    let cy = (r.y0 + r.y1) as f32 / 2.0;
    let u = s;
    let c = argb(col);
    let pen = (1.7 * s).max(1.2);
    let p = |x: f32, y: f32| (cx + x * u, cy + y * u);
    match b {
        TbBtn::Pointer => {
            let pts = [
                p(-4.6, -6.2),
                p(-4.6, 5.2),
                p(-1.5, 2.2),
                p(0.9, 6.8),
                p(2.8, 5.9),
                p(0.4, 1.5),
                p(4.4, 1.3),
            ];
            g.polyline(&pts, true, Some(c), Some((c, pen.min(1.2))));
        }
        TbBtn::Rect => {
            g.round_rect(
                cx - 6.0 * u,
                cy - 5.0 * u,
                cx + 6.0 * u,
                cy + 5.0 * u,
                1.5 * u,
                None,
                Some((c, pen)),
            );
        }
        TbBtn::Ellipse => {
            g.ellipse(
                cx - 6.0 * u,
                cy - 5.0 * u,
                cx + 6.0 * u,
                cy + 5.0 * u,
                None,
                Some((c, pen)),
            );
        }
        TbBtn::Arrow => {
            let (x0, y0) = p(-5.5, 5.5);
            let (x1, y1) = p(5.5, -5.5);
            draw_arrow(g, x0, y0, x1, y1, c, pen, s);
        }
        TbBtn::Pen => {
            g.polyline(
                &[p(-5.4, 5.4), p(5.0, -5.0)],
                false,
                None,
                Some((c, pen * 1.15)),
            );
            let nib = [p(-6.0, 6.0), p(-5.4, 3.4), p(-3.4, 5.4)];
            g.polyline(&nib, true, Some(c), None);
        }
        TbBtn::Mosaic => {
            let cell = 4.0 * u;
            let ox = cx - 6.0 * u;
            let oy = cy - 6.0 * u;
            for row in 0..3 {
                for colm in 0..3 {
                    if (row + colm) % 2 == 0 {
                        let x = ox + colm as f32 * cell;
                        let y = oy + row as f32 * cell;
                        g.round_rect(x, y, x + cell - 0.6 * u, y + cell - 0.6 * u, 0.4 * u, Some(c), None);
                    }
                }
            }
        }
        TbBtn::Text => {
            g.polyline(&[p(-5.0, -4.5), p(5.0, -4.5)], false, None, Some((c, pen)));
            g.polyline(&[p(0.0, -4.5), p(0.0, 5.5)], false, None, Some((c, pen)));
            g.polyline(&[p(-2.6, 5.5), p(2.6, 5.5)], false, None, Some((c, pen)));
        }
        TbBtn::Undo => {
            arc_arrow(g, cx, cy + 0.4 * u, 4.4 * u, 100.0, -170.0, c, pen, 3.6 * u);
        }
        TbBtn::Rotate => {
            arc_arrow(g, cx, cy, 4.5 * u, -100.0, 170.0, c, pen, 3.6 * u);
        }
        TbBtn::Save => {
            g.polyline(
                &[p(-5.5, 1.6), p(-5.5, 5.4), p(5.5, 5.4), p(5.5, 1.6)],
                false,
                None,
                Some((c, pen)),
            );
            g.polyline(&[p(0.0, -5.6), p(0.0, 1.8)], false, None, Some((c, pen)));
            g.polyline(&[p(-2.8, -0.8), p(0.0, 2.0), p(2.8, -0.8)], false, None, Some((c, pen)));
        }
        TbBtn::Copy => {
            g.polyline(
                &[p(-5.2, 0.2), p(-1.6, 3.8), p(5.2, -4.2)],
                false,
                None,
                Some((c, pen * 1.25)),
            );
        }
        TbBtn::Close => {
            g.polyline(&[p(-4.6, -4.6), p(4.6, 4.6)], false, None, Some((c, pen)));
            g.polyline(&[p(4.6, -4.6), p(-4.6, 4.6)], false, None, Some((c, pen)));
        }
    }
}

fn draw_arrow(g: &Gfx, x0: f32, y0: f32, x1: f32, y1: f32, color: u32, pen: f32, s: f32) {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let head = (14.0 * s).max(8.0);
    let a = 0.48f32;
    let (ca, sa) = (a.cos(), a.sin());
    let h1 = (
        x1 - head * (ux * ca - uy * sa),
        y1 - head * (ux * sa + uy * ca),
    );
    let h2 = (
        x1 - head * (ux * ca + uy * sa),
        y1 - head * (-ux * sa + uy * ca),
    );
    g.polyline(&[(x0, y0), (x1, y1)], false, None, Some((color, pen)));
    g.polyline(&[h1, (x1, y1), h2], false, None, Some((color, pen)));
}

fn stroke_arrow_head(g: &Gfx, tip: (f32, f32), dir: (f32, f32), len: f32, color: u32, pen: f32) {
    let (dx, dy) = dir;
    let l = (dx * dx + dy * dy).sqrt();
    if l < 1e-4 {
        return;
    }
    let (ux, uy) = (dx / l, dy / l);
    let a = 0.5f32;
    let (ca, sa) = (a.cos(), a.sin());
    let b1 = (ux * ca - uy * sa, ux * sa + uy * ca);
    let b2 = (ux * ca + uy * sa, -ux * sa + uy * ca);
    let w1 = (tip.0 - len * b1.0, tip.1 - len * b1.1);
    let w2 = (tip.0 - len * b2.0, tip.1 - len * b2.1);
    g.polyline(&[w1, tip, w2], false, None, Some((color, pen)));
}

#[allow(clippy::too_many_arguments)]
fn arc_arrow(
    g: &Gfx,
    cx: f32,
    cy: f32,
    r: f32,
    a0_deg: f32,
    a1_deg: f32,
    color: u32,
    pen: f32,
    head: f32,
) {
    let n = 18;
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let a = (a0_deg + (a1_deg - a0_deg) * t).to_radians();
        pts.push((cx + r * a.cos(), cy + r * a.sin()));
    }
    g.polyline(&pts, false, None, Some((color, pen)));
    let a = a1_deg.to_radians();
    let sgn = if a1_deg >= a0_deg { 1.0f32 } else { -1.0f32 };
    let dir = (-a.sin() * sgn, a.cos() * sgn);
    let tip = (cx + r * a.cos(), cy + r * a.sin());
    stroke_arrow_head(g, tip, dir, head, color, pen);
}

fn draw_annot_preview(g: &Gfx, an: &Annot, pen_pts: &[(i32, i32)], sel: &RectI, s: f32) {
    let col = argb(ACCENT);
    let pen = (3.0 * s).max(2.0);
    let (ax, ay) = an.start;
    let (bx, by) = an.cur;
    match an.kind {
        AnnotKind::Rect => {
            let (x0, y0, x1, y1) = (ax.min(bx) as f32, ay.min(by) as f32, ax.max(bx) as f32, ay.max(by) as f32);
            if x1 - x0 >= 2.0 && y1 - y0 >= 2.0 {
                g.round_rect(x0, y0, x1, y1, 0.0, None, Some((col, pen)));
            }
        }
        AnnotKind::Ellipse => {
            let (x0, y0, x1, y1) = (ax.min(bx) as f32, ay.min(by) as f32, ax.max(bx) as f32, ay.max(by) as f32);
            if x1 - x0 >= 2.0 && y1 - y0 >= 2.0 {
                g.ellipse(x0, y0, x1, y1, None, Some((col, pen)));
            }
        }
        AnnotKind::Arrow => {
            draw_arrow(g, ax as f32, ay as f32, bx as f32, by as f32, col, pen, s);
        }
        AnnotKind::Pen => {
            if pen_pts.len() >= 2 {
                let pts: Vec<(f32, f32)> = pen_pts.iter().map(|&(x, y)| (x as f32, y as f32)).collect();
                g.polyline(&pts, false, None, Some((col, pen)));
            }
        }
        AnnotKind::Mosaic => {
            let (x0, y0, x1, y1) = (ax.min(bx), ay.min(by), ax.max(bx), ay.max(by));
            if x1 - x0 >= 2 && y1 - y0 >= 2 {
                g.round_rect(x0 as f32, y0 as f32, x1 as f32, y1 as f32, 2.0, None, Some((col, pen)));
                // 几条斜线示意「马赛克区域」
                let step = (14.0 * s).max(8.0) as i32;
                let mut d = step;
                let wdt = x1 - x0;
                let hgt = y1 - y0;
                while d < wdt + hgt {
                    let sx0 = x0 + d.min(wdt);
                    let sy0 = y0 + (d - (sx0 - x0));
                    let mut ex = sx0;
                    let mut ey = sy0;
                    let mut len = 0;
                    while len < step && ex > x0 && ey > y0 {
                        ex -= 1;
                        ey -= 1;
                        len += 1;
                    }
                    if ey >= y0 && ex <= x1 && ey <= y1 {
                        g.line(sx0 as f32, sy0 as f32, ex as f32, ey as f32, col, 1.2 * s);
                    }
                    d += step;
                }
            }
        }
    }
    let _ = sel;
}

// ---------------------------------------------------------------- 图像操作（work / 标注 / 撤销 / 旋转）

fn make_work(w: i32, h: i32) -> Option<Work> {
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        let res = new_dib(screen, w, h);
        ReleaseDC(None, screen);
        let (dc, bmp, bits) = res?;
        Some(Work { dc, bmp, bits: bits as *mut u8, w, h })
    }
}

fn drop_work(st: &mut Shot) {
    if let Some(wk) = st.work.take() {
        unsafe {
            let _ = DeleteDC(wk.dc);
            let _ = DeleteObject(HGDIOBJ(wk.bmp.0));
        }
    }
}

fn ensure_work(st: &mut Shot) -> bool {
    if st.work.is_some() {
        return true;
    }
    let sel = st.sel;
    let (w, h) = (sel.w(), sel.h());
    if w <= 0 || h <= 0 {
        return false;
    }
    let Some(wk) = make_work(w, h) else { return false };
    unsafe {
        let row_len = w as usize * 4;
        let mut row = vec![0u8; row_len];
        for y in 0..h {
            let src_off = ((sel.y0 + y) * st.w + sel.x0) as usize * 4;
            std::ptr::copy_nonoverlapping(st.shot_bits.add(src_off), row.as_mut_ptr(), row_len);
            let mut i = 3;
            while i < row_len {
                row[i] = 0xFF;
                i += 4;
            }
            std::ptr::copy_nonoverlapping(row.as_ptr(), wk.bits.add(y as usize * row_len), row_len);
        }
    }
    st.work = Some(wk);
    true
}

fn push_undo(st: &mut Shot) {
    let Some(wk) = st.work.as_ref() else { return };
    let n = (wk.w as usize) * (wk.h as usize) * 4;
    let px = unsafe { std::slice::from_raw_parts(wk.bits, n) }.to_vec();
    st.undo.push(UndoSnap { px, w: wk.w, h: wk.h, sel: st.sel });
    if st.undo.len() > 20 {
        st.undo.remove(0);
    }
}

fn replace_work(st: &mut Shot, px: &[u8], w: i32, h: i32) -> bool {
    if px.len() < (w as usize) * (h as usize) * 4 {
        return false;
    }
    if let Some(wk) = st.work.as_mut() {
        if wk.w == w && wk.h == h {
            unsafe {
                std::ptr::copy_nonoverlapping(px.as_ptr(), wk.bits, px.len());
            }
            return true;
        }
    }
    let Some(wk) = make_work(w, h) else { return false };
    unsafe {
        std::ptr::copy_nonoverlapping(px.as_ptr(), wk.bits, px.len());
    }
    if let Some(old) = st.work.replace(wk) {
        unsafe {
            let _ = DeleteDC(old.dc);
            let _ = DeleteObject(HGDIOBJ(old.bmp.0));
        }
    }
    true
}

fn undo(st: &mut Shot) {
    let Some(snap) = st.undo.pop() else { return };
    if replace_work(st, &snap.px, snap.w, snap.h) {
        st.sel = snap.sel;
        st.hover_btn = None;
        crate::log(&format!("SHOT undo remain={}", st.undo.len()));
    }
}

fn rotate_cw(st: &mut Shot) {
    if !ensure_work(st) {
        return;
    }
    push_undo(st);
    let Some(wk) = st.work.as_ref() else { return };
    let (w, h) = (wk.w, wk.h);
    let src = unsafe { std::slice::from_raw_parts(wk.bits, (w * h * 4) as usize) }.to_vec();
    let (nw, nh) = (h, w);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let si = ((y * w + x) * 4) as usize;
            let dx = h - 1 - y;
            let dy = x;
            let di = ((dy * nw + dx) * 4) as usize;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    if !replace_work(st, &dst, nw, nh) {
        return;
    }
    let sel = st.sel;
    let cx = (sel.x0 + sel.x1) / 2;
    let cy = (sel.y0 + sel.y1) / 2;
    let nx0 = (cx - nw / 2).clamp(0, (st.w - nw).max(0));
    let ny0 = (cy - nh / 2).clamp(0, (st.h - nh).max(0));
    st.sel = RectI { x0: nx0, y0: ny0, x1: nx0 + nw, y1: ny0 + nh };
    st.hover_btn = None;
    crate::log(&format!(
        "SHOT rotate {}x{} -> {}x{} at {},{}",
        sel.w(),
        sel.h(),
        nw,
        nh,
        st.vx + nx0,
        st.vy + ny0
    ));
}

fn annot_large_enough(an: &Annot, pen_pts: &[(i32, i32)], s: f32) -> bool {
    let (ax, ay) = an.start;
    let (bx, by) = an.cur;
    match an.kind {
        AnnotKind::Rect | AnnotKind::Ellipse | AnnotKind::Mosaic => {
            let m = ((4.0 * s).round() as i32).max(3);
            (bx - ax).abs() >= m && (by - ay).abs() >= m
        }
        AnnotKind::Arrow => {
            let m = ((8.0 * s).round() as i32).max(6);
            (bx - ax).abs() + (by - ay).abs() >= m
        }
        AnnotKind::Pen => pen_pts.len() >= 2,
    }
}

fn apply_annot(st: &mut Shot, an: &Annot, pen_pts: &[(i32, i32)]) -> bool {
    let Some(wk) = st.work.as_ref() else { return false };
    let sel = st.sel;
    let s = st.scale;
    let Some(g) = Gfx::new(wk.dc) else { return false };
    let col = argb(ACCENT);
    let pen = (3.0 * s).max(2.0);
    let lx = |x: i32| (x - sel.x0) as f32;
    let ly = |y: i32| (y - sel.y0) as f32;
    match an.kind {
        AnnotKind::Rect => {
            let (ax, ay) = an.start;
            let (bx, by) = an.cur;
            let (x0, y0, x1, y1) = (ax.min(bx), ay.min(by), ax.max(bx), ay.max(by));
            g.round_rect(lx(x0), ly(y0), lx(x1), ly(y1), 0.0, None, Some((col, pen)));
        }
        AnnotKind::Ellipse => {
            let (ax, ay) = an.start;
            let (bx, by) = an.cur;
            let (x0, y0, x1, y1) = (ax.min(bx), ay.min(by), ax.max(bx), ay.max(by));
            g.ellipse(lx(x0), ly(y0), lx(x1), ly(y1), None, Some((col, pen)));
        }
        AnnotKind::Arrow => {
            draw_arrow(&g, lx(an.start.0), ly(an.start.1), lx(an.cur.0), ly(an.cur.1), col, pen, s);
        }
        AnnotKind::Pen => {
            let pts: Vec<(f32, f32)> = pen_pts.iter().map(|&(x, y)| (lx(x), ly(y))).collect();
            if pts.len() >= 2 {
                g.polyline(&pts, false, None, Some((col, pen)));
            }
        }
        AnnotKind::Mosaic => {
            let block = ((10.0 * s).round() as i32).max(6);
            let r = (
                an.start.0 - sel.x0,
                an.start.1 - sel.y0,
                an.cur.0 - sel.x0,
                an.cur.1 - sel.y0,
            );
            drop(g);
            unsafe {
                mosaic_rect(wk, r, block);
            }
        }
    }
    true
}

unsafe fn mosaic_rect(wk: &Work, r: (i32, i32, i32, i32), block: i32) {
    let (ax, ay, bx, by) = r;
    let (x0, x1) = (ax.min(bx).clamp(0, wk.w), ax.max(bx).clamp(0, wk.w));
    let (y0, y1) = (ay.min(by).clamp(0, wk.h), ay.max(by).clamp(0, wk.h));
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return;
    }
    let b = block.max(4);
    let px = wk.bits;
    let mut by0 = y0;
    while by0 < y1 {
        let ey = (by0 + b).min(y1);
        let mut bx0 = x0;
        while bx0 < x1 {
            let ex = (bx0 + b).min(x1);
            let (mut sr, mut sg, mut sb, mut n) = (0u64, 0u64, 0u64, 0u64);
            for y in by0..ey {
                for x in bx0..ex {
                    let i = ((y * wk.w + x) * 4) as usize;
                    sb += *px.add(i) as u64;
                    sg += *px.add(i + 1) as u64;
                    sr += *px.add(i + 2) as u64;
                    n += 1;
                }
            }
            let (ar, ag, ab) = ((sr / n) as u8, (sg / n) as u8, (sb / n) as u8);
            for y in by0..ey {
                for x in bx0..ex {
                    let i = ((y * wk.w + x) * 4) as usize;
                    *px.add(i) = ab;
                    *px.add(i + 1) = ag;
                    *px.add(i + 2) = ar;
                    *px.add(i + 3) = 0xFF;
                }
            }
            bx0 = ex;
        }
        by0 = ey;
    }
}

// ---------------------------------------------------------------- 文字工具（子 EDIT 控件，支持中文输入法）

unsafe extern "system" fn text_subproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_KEYDOWN {
        let vk = wp.0 as u32;
        if vk == 0x0D || vk == 0x09 {
            if let Ok(p) = GetParent(h) {
                let _ = PostMessageW(Some(p), WM_APP_COMMIT_TEXT, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        if vk == 0x1B {
            if let Ok(p) = GetParent(h) {
                let _ = PostMessageW(Some(p), WM_APP_CANCEL_TEXT, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
    }
    let old = TEXT_OLD.with(|c| c.get());
    if old != 0 {
        let f: WNDPROC = std::mem::transmute(old);
        CallWindowProcW(f, h, msg, wp, lp)
    } else {
        DefWindowProcW(h, msg, wp, lp)
    }
}

unsafe fn start_text_edit(st: &mut Shot, x: i32, y: i32) {
    let s = st.scale;
    let sel = st.sel;
    if sel.w() < l2(60.0, s) || sel.h() < l2(36.0, s) {
        return;
    }
    let hinst: HINSTANCE = GetModuleHandleW(None).map(|m| m.into()).unwrap_or_default();
    let ew = l2(240.0, s).min(sel.w() - l2(8.0, s)).max(l2(80.0, s));
    let eh = l2(28.0, s).max(20);
    let pad = l2(4.0, s);
    let ex = x.clamp(sel.x0 + pad, (sel.x1 - ew - pad).max(sel.x0 + pad));
    let ey = (y - eh / 2).clamp(sel.y0 + pad, (sel.y1 - eh - pad).max(sel.y0 + pad));
    let cls = wide_nul("EDIT");
    let empty = wide_nul("");
    let h = match CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(cls.as_ptr()),
        PCWSTR(empty.as_ptr()),
        WINDOW_STYLE(
            WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32 | ES_LEFT as u32,
        ),
        ex,
        ey,
        ew,
        eh,
        Some(st.win),
        None,
        Some(hinst),
        None,
    ) {
        Ok(h) => h,
        Err(_) => return,
    };
    let face = wide_nul("Microsoft YaHei UI");
    let font = CreateFontW(
        -l2(16.0, s).max(12),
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
    let _ = SendMessageW(
        h,
        WM_SETFONT,
        Some(WPARAM(font.0 as usize)),
        Some(LPARAM(1)),
    );
    let old = SetWindowLongPtrW(h, GWLP_WNDPROC, text_subproc as *const () as usize as isize);
    TEXT_OLD.with(|c| c.set(old));
    st.text = Some(TextEdit { hwnd: h, font, x: ex, y: ey });
    let _ = SetFocus(Some(h));
}

unsafe fn commit_text(st: &mut Shot) {
    let Some(te) = st.text.take() else { return };
    let len = GetWindowTextLengthW(te.hwnd);
    let mut text = String::new();
    if len > 0 {
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(te.hwnd, &mut buf);
        if n > 0 {
            text = String::from_utf16_lossy(&buf[..n as usize]);
        }
    }
    let _ = DestroyWindow(te.hwnd);
    let _ = DeleteObject(HGDIOBJ(te.font.0));
    let _ = SetFocus(Some(st.win));
    if text.trim().is_empty() {
        return;
    }
    let sel = st.sel;
    if te.x < sel.x0 || te.y < sel.y0 || te.x >= sel.x1 || te.y >= sel.y1 {
        return;
    }
    if !ensure_work(st) {
        return;
    }
    push_undo(st);
    let s = st.scale;
    let fp = l2(16.0, s).max(12);
    let tw = crate::emojitext::measure(&text, fp, 600).max(8);
    let th = l2(26.0, s).max(18);
    if let Some(wk) = st.work.as_ref() {
        let lx = te.x - sel.x0;
        let ly = te.y - sel.y0;
        let rc = RECT {
            left: lx,
            top: ly,
            right: (lx + tw + l2(8.0, s)).min(wk.w),
            bottom: (ly + th).min(wk.h),
        };
        if rc.right > rc.left && rc.bottom > rc.top {
            let ok = crate::emojitext::draw_bg(wk.dc, &text, rc, fp, 600, ACCENT, None);
            if !ok {
                gdi_text(wk.dc, &text, rc, fp, 600, ACCENT, false);
            }
        }
    }
    crate::log(&format!("SHOT annot kind=text chars={}", text.chars().count()));
}

unsafe fn cancel_text(st: &mut Shot) {
    let Some(te) = st.text.take() else { return };
    let _ = DestroyWindow(te.hwnd);
    let _ = DeleteObject(HGDIOBJ(te.font.0));
    let _ = SetFocus(Some(st.win));
}

// ---------------------------------------------------------------- 剪贴板 / 保存

/// 从整屏像素里裁出 `(x0,y0)-(x0+rw,y0+rh)` 写剪贴板（32 位 top-down BGRA）。
///
/// 同时提供三种格式：
/// - `CF_DIB`：老应用 / 画图 / Office 等通用；
/// - `CF_DIBV5`：带 alpha 掩码的 32 位位图（BI_BITFIELDS）；
/// - 注册格式 `PNG`：Chromium 系（Electron/WorkBuddy/Chrome 等）优先读它，
///   只写 CF_DIB 时部分宿主会报「文件 image.png 处理失败」。
unsafe fn copy_from_bits(bits: *const u8, full_w: i32, x0: i32, y0: i32, rw: i32, rh: i32) -> bool {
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
        buf[i] = 0xFF;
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
    put_clipboard_formats(&hdr, &buf, rw, rh)
}

/// 用 GDI+ 把 BGRA（不透明）像素编码为 PNG 字节（写入内存流再拷出）。
unsafe fn encode_png(px: &[u8], w: i32, h: i32) -> Option<Vec<u8>> {
    if w <= 0 || h <= 0 || px.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let mut bmp: *mut GpBitmap = std::ptr::null_mut();
    let st = GdipCreateBitmapFromScan0(
        w,
        h,
        w * 4,
        PIXEL_FORMAT_32BPP_ARGB,
        Some(px.as_ptr()),
        &mut bmp,
    );
    if st.0 != 0 || bmp.is_null() {
        return None;
    }
    let mut out = None;
    if let Ok(stream) = CreateStreamOnHGlobal(HGLOBAL::default(), true) {
        let s = GdipSaveImageToStream(bmp as *mut GpImage, &stream, &PNG_CLSID, std::ptr::null());
        if s.0 == 0 {
            if let Ok(hg) = GetHGlobalFromStream(&stream) {
                let sz = GlobalSize(hg);
                let p = GlobalLock(hg) as *const u8;
                if !p.is_null() && sz > 0 {
                    out = Some(std::slice::from_raw_parts(p, sz).to_vec());
                    let _ = GlobalUnlock(hg);
                }
            }
        }
    }
    let _ = GdipDisposeImage(bmp as *mut GpImage);
    out
}

/// 拷一份字节到新分配的 GMEM_MOVEABLE 句柄（已写入内容）。
unsafe fn alloc_clip_bytes(bytes: &[u8]) -> Option<HGLOBAL> {
    let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
    let p = GlobalLock(h) as *mut u8;
    if p.is_null() {
        let _ = GlobalFree(Some(h));
        return None;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    let _ = GlobalUnlock(h);
    Some(h)
}

/// 往剪贴板写一种格式（成功后句柄归系统，失败自行释放）。
unsafe fn set_clip_format(fmt: u32, bytes: &[u8], name: &str) -> bool {
    let Some(h) = alloc_clip_bytes(bytes) else {
        crate::log(&format!("SHOT clipboard {name} alloc fail"));
        return false;
    };
    if SetClipboardData(fmt, Some(HANDLE(h.0))).is_ok() {
        true
    } else {
        let _ = GlobalFree(Some(h));
        crate::log(&format!("SHOT clipboard {name} SetClipboardData failed"));
        false
    }
}

unsafe fn put_clipboard_formats(hdr: &BITMAPINFOHEADER, bits: &[u8], w: i32, h: i32) -> bool {
    // 先准备好三份数据，剪贴板占用期间不做编码等耗操作
    let hdr_bytes =
        std::slice::from_raw_parts(hdr as *const BITMAPINFOHEADER as *const u8, std::mem::size_of::<BITMAPINFOHEADER>());
    let mut dib = Vec::with_capacity(hdr_bytes.len() + bits.len());
    dib.extend_from_slice(hdr_bytes);
    dib.extend_from_slice(bits);

    let v5 = BITMAPV5HEADER {
        bV5Size: std::mem::size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: w,
        bV5Height: -h,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: bits.len() as u32,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: 0x7352_4742, // LCS_sRGB ('sRGB')
        bV5Intent: 4,           // LCS_GM_IMAGES
        ..Default::default()
    };
    let v5_bytes = std::slice::from_raw_parts(
        &v5 as *const BITMAPV5HEADER as *const u8,
        std::mem::size_of::<BITMAPV5HEADER>(),
    );
    let mut dibv5 = Vec::with_capacity(v5_bytes.len() + bits.len());
    dibv5.extend_from_slice(v5_bytes);
    dibv5.extend_from_slice(bits);

    let png = encode_png(bits, w, h);
    let cf_png = {
        let name = wide_nul("PNG");
        RegisterClipboardFormatW(PCWSTR(name.as_ptr()))
    };

    let mut opened = false;
    for _ in 0..60 {
        if OpenClipboard(None).is_ok() {
            opened = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if !opened {
        crate::log("SHOT clipboard fail: OpenClipboard timeout");
        return false;
    }
    let mut ok = false;
    if EmptyClipboard().is_ok() {
        ok = set_clip_format(CF_DIB, &dib, "CF_DIB");
        if ok {
            // 附加格式尽力而为：失败只记日志，不让主格式（CF_DIB）回滚
            if cf_png != 0 {
                match png.as_deref() {
                    Some(bytes) => {
                        if !set_clip_format(cf_png, bytes, "PNG") {
                            crate::log("SHOT clipboard PNG unavailable");
                        }
                    }
                    None => crate::log("SHOT clipboard fail: PNG encode failed"),
                }
            }
            let _ = set_clip_format(CF_DIBV5, &dibv5, "CF_DIBV5");
            let seen = GetClipboardData(CF_DIB)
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
    ok
}

unsafe fn do_copy(h: HWND) {
    let res = with_shot(|st| {
        let sel = st.sel;
        let (rw, rh) = (sel.w(), sel.h());
        if rw <= 0 || rh <= 0 {
            return None;
        }
        let ok = if let Some(wk) = st.work.as_ref() {
            let (ww, wh, wb) = (wk.w, wk.h, wk.bits as *const u8);
            copy_from_bits(wb, ww, 0, 0, ww, wh)
        } else {
            copy_from_bits(st.shot_bits, st.w, sel.x0, sel.y0, rw, rh)
        };
        Some((ok, rw, rh, st.vx + sel.x0, st.vy + sel.y0))
    });
    let Some((ok, rw, rh, ax, ay)) = res.flatten() else { return };
    crate::log(&format!("SHOT region {}x{} at {},{} ok={}", rw, rh, ax, ay, ok));
    if ok {
        let _ = DestroyWindow(h);
    }
}

fn default_save_name() -> String {
    unsafe {
        let st = GetLocalTime();
        format!(
            "Zime截图_{:04}{:02}{:02}_{:02}{:02}{:02}.png",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        )
    }
}

unsafe fn pick_save_path(owner: HWND) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let def = wide_nul(&default_save_name());
    for (i, &c) in def.iter().enumerate() {
        if i < buf.len() - 1 {
            buf[i] = c;
        }
    }
    let filter: Vec<u16> = "PNG 图片 (*.png)\0*.png\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = wide_nul("保存截图");
    let ext = wide_nul("png");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        lpstrDefExt: PCWSTR(ext.as_ptr()),
        ..Default::default()
    };
    if GetSaveFileNameW(&mut ofn).as_bool() {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    } else {
        None
    }
}

unsafe fn write_png(px: &[u8], w: i32, h: i32, path: &str) -> bool {
    if w <= 0 || h <= 0 || px.len() < (w as usize) * (h as usize) * 4 {
        return false;
    }
    let mut bmp: *mut GpBitmap = std::ptr::null_mut();
    let st = GdipCreateBitmapFromScan0(
        w,
        h,
        w * 4,
        PIXEL_FORMAT_32BPP_ARGB,
        Some(px.as_ptr()),
        &mut bmp,
    );
    if st.0 != 0 || bmp.is_null() {
        return false;
    }
    let wide = wide_nul(path);
    let s2 = GdipSaveImageToFile(
        bmp as *mut GpImage,
        PCWSTR(wide.as_ptr()),
        &PNG_CLSID,
        std::ptr::null(),
    );
    let _ = GdipDisposeImage(bmp as *mut GpImage);
    if s2.0 != 0 {
        return false;
    }
    match std::fs::metadata(path) {
        Ok(m) => m.len() > 0,
        Err(_) => false,
    }
}

unsafe fn do_save(h: HWND) {
    let prep = with_shot(|st| {
        let sel = st.sel;
        if sel.w() <= 0 || sel.h() <= 0 {
            return None;
        }
        let (w, hh, mut px) = if let Some(wk) = st.work.as_ref() {
            let n = (wk.w as usize) * (wk.h as usize) * 4;
            (wk.w, wk.h, std::slice::from_raw_parts(wk.bits, n).to_vec())
        } else {
            let (cw, ch) = (sel.w(), sel.h());
            let mut buf = vec![0u8; (cw as usize) * (ch as usize) * 4];
            let row = cw as usize * 4;
            for y in 0..ch {
                let src = ((sel.y0 + y) * st.w + sel.x0) as usize * 4;
                let dst = (y as usize) * row;
                std::ptr::copy_nonoverlapping(
                    st.shot_bits.add(src),
                    buf.as_mut_ptr().add(dst),
                    row,
                );
            }
            (cw, ch, buf)
        };
        let mut i = 3;
        while i < px.len() {
            px[i] = 0xFF;
            i += 4;
        }
        Some((w, hh, px, st.vx + sel.x0, st.vy + sel.y0))
    });
    let Some((w, hh, px, ax, ay)) = prep.flatten() else { return };
    let Some(path) = pick_save_path(h) else {
        crate::log("SHOT save cancelled");
        force_foreground(h);
        return;
    };
    let ok = write_png(&px, w, hh, &path);
    crate::log(&format!(
        "SHOT save path={} {}x{} at {},{} ok={}",
        path, w, hh, ax, ay, ok
    ));
    if ok {
        let _ = DestroyWindow(h);
    } else {
        force_foreground(h);
        invalidate(h);
    }
}

// ---------------------------------------------------------------- 事件处理

fn enter_selected(st: &mut Shot, rect: RectI, mode: &str, title: Option<String>) {
    if !rect.valid() {
        return;
    }
    drop_work(st);
    st.selected = true;
    st.sel = rect;
    st.tool = Tool::Pointer;
    st.undo.clear();
    st.hover = None;
    st.press = None;
    st.drag = None;
    st.annot = None;
    st.pen_pts.clear();
    st.hover_btn = None;
    st.pressed_btn = None;
    let msg = match title {
        Some(t) if !t.is_empty() => format!(
            "SHOT pick window {}x{} at {},{} title={}",
            rect.w(),
            rect.h(),
            st.vx + rect.x0,
            st.vy + rect.y0,
            t
        ),
        _ => format!(
            "SHOT pick {} {}x{} at {},{}",
            mode,
            rect.w(),
            rect.h(),
            st.vx + rect.x0,
            st.vy + rect.y0
        ),
    };
    crate::log(&msg);
}

fn on_move(h: HWND, x: i32, y: i32) {
    let need = with_shot(|st| {
        let prev = st.cursor;
        st.cursor = (x, y);
        if st.text.is_some() {
            return false;
        }
        if !st.selected {
            match st.press {
                Some(PickDrag::Pending { start }) => {
                    if (x - start.0).abs().max((y - start.1).abs()) > DRAG_SLOP {
                        st.press = Some(PickDrag::Region { start, cur: (x, y) });
                        st.hover = None;
                        return true;
                    }
                    return false;
                }
                Some(PickDrag::Region { start, .. }) => {
                    if let Some(PickDrag::Region { cur, .. }) = st.press {
                        if cur != (x, y) {
                            st.press = Some(PickDrag::Region { start, cur: (x, y) });
                            return true;
                        }
                    }
                    return false;
                }
                None => {
                    if prev == (x, y) {
                        return false;
                    }
                    let hv = find_window_at(st, x, y);
                    let changed = match (&st.hover, &hv) {
                        (Some(a), Some(b)) => a.rect != b.rect || a.title != b.title,
                        (None, None) => false,
                        _ => true,
                    };
                    if changed {
                        st.hover = hv;
                        return true;
                    }
                    return false;
                }
            }
        }
        // 选中态
        if st.annot.is_some() {
            let sel = st.sel;
            let (cx, cy) = (x.clamp(sel.x0, sel.x1), y.clamp(sel.y0, sel.y1));
            if let Some(an) = st.annot.as_mut() {
                if an.cur != (cx, cy) {
                    an.cur = (cx, cy);
                    if an.kind == AnnotKind::Pen {
                        let last = st.pen_pts.last().copied().unwrap_or(an.start);
                        if (cx - last.0).abs() + (cy - last.1).abs() >= 2 {
                            st.pen_pts.push((cx, cy));
                        }
                    }
                    return true;
                }
            }
            return false;
        }
        if let Some(d) = st.drag {
            match d {
                SelDrag::Move { grab } => {
                    let (sw, sh) = (st.sel.w(), st.sel.h());
                    let nx = (x - grab.0).clamp(0, (st.w - sw).max(0));
                    let ny = (y - grab.1).clamp(0, (st.h - sh).max(0));
                    let ns = RectI { x0: nx, y0: ny, x1: nx + sw, y1: ny + sh };
                    if ns != st.sel {
                        st.sel = ns;
                        st.hover_btn = None;
                        return true;
                    }
                    return false;
                }
                SelDrag::Resize { edge, orig } => {
                    let min = l2(8.0, st.scale).max(6);
                    let mut n = orig;
                    if edge & 1 != 0 {
                        n.x0 = x.clamp(0, orig.x1 - min);
                    }
                    if edge & 2 != 0 {
                        n.x1 = x.clamp(orig.x0 + min, st.w);
                    }
                    if edge & 4 != 0 {
                        n.y0 = y.clamp(0, orig.y1 - min);
                    }
                    if edge & 8 != 0 {
                        n.y1 = y.clamp(orig.y0 + min, st.h);
                    }
                    if n != st.sel {
                        st.sel = n;
                        return true;
                    }
                    return false;
                }
                SelDrag::NewRegion { start, .. } => {
                    if let Some(SelDrag::NewRegion { cur, .. }) = st.drag {
                        if cur != (x, y) {
                            st.drag = Some(SelDrag::NewRegion { start, cur: (x, y) });
                            return true;
                        }
                    }
                    return false;
                }
                SelDrag::Toolbar { idx } => {
                    let tb = tb_layout(st.sel, st.w, st.h, st.scale);
                    let hb = tb.hit(x, y).filter(|&i| tb_enabled(st, tb.items[i].0));
                    let _ = idx;
                    if hb != st.hover_btn {
                        st.hover_btn = hb;
                        return true;
                    }
                    return false;
                }
            }
        }
        // 空闲：悬停工具栏按钮
        let tb = tb_layout(st.sel, st.w, st.h, st.scale);
        let hb = tb.hit(x, y).filter(|&i| tb_enabled(st, tb.items[i].0));
        if hb != st.hover_btn {
            st.hover_btn = hb;
            return true;
        }
        false
    });
    if need == Some(true) {
        invalidate(h);
    }
}

fn on_down(h: HWND, x: i32, y: i32) {
    let captured = with_shot(|st| {
        st.cursor = (x, y);
        if st.text.is_some() {
            unsafe {
                commit_text(st);
            }
        }
        if !st.selected {
            st.press = Some(PickDrag::Pending { start: (x, y) });
            return true;
        }
        let tb = tb_layout(st.sel, st.w, st.h, st.scale);
        if let Some(idx) = tb.hit(x, y) {
            if tb_enabled(st, tb.items[idx].0) {
                st.pressed_btn = Some(idx);
                st.drag = Some(SelDrag::Toolbar { idx });
            }
            return true;
        }
        if tb.bg.contains(x, y) {
            return false; // 工具栏空白：吞掉，不捕获
        }
        let sel = st.sel;
        if st.tool != Tool::Pointer {
            if sel.contains(x, y) {
                if st.tool == Tool::Text {
                    unsafe {
                        start_text_edit(st, x, y);
                    }
                } else {
                    let kind = match st.tool {
                        Tool::Rect => AnnotKind::Rect,
                        Tool::Ellipse => AnnotKind::Ellipse,
                        Tool::Arrow => AnnotKind::Arrow,
                        Tool::Pen => AnnotKind::Pen,
                        _ => AnnotKind::Mosaic,
                    };
                    let (cx, cy) = (x.clamp(sel.x0, sel.x1), y.clamp(sel.y0, sel.y1));
                    st.pen_pts.clear();
                    if kind == AnnotKind::Pen {
                        st.pen_pts.push((cx, cy));
                    }
                    st.annot = Some(Annot { kind, start: (cx, cy), cur: (cx, cy) });
                    return true;
                }
                return false;
            }
            if st.work.is_none() {
                st.drag = Some(SelDrag::NewRegion { start: (x, y), cur: (x, y) });
                return true;
            }
            return false;
        }
        // 指针工具
        let tol = l2(6.0, st.scale).max(4);
        let in_x = x >= sel.x0 - tol && x <= sel.x1 + tol;
        let in_y = y >= sel.y0 - tol && y <= sel.y1 + tol;
        if in_x && in_y {
            if st.work.is_none() {
                let mut edge = 0u8;
                if (x - sel.x0).abs() <= tol {
                    edge |= 1;
                }
                if (x - sel.x1).abs() <= tol {
                    edge |= 2;
                }
                if (y - sel.y0).abs() <= tol {
                    edge |= 4;
                }
                if (y - sel.y1).abs() <= tol {
                    edge |= 8;
                }
                if edge != 0 {
                    st.drag = Some(SelDrag::Resize { edge, orig: sel });
                    return true;
                }
            }
            if x >= sel.x0 && x <= sel.x1 && y >= sel.y0 && y <= sel.y1 {
                st.drag = Some(SelDrag::Move { grab: (x - sel.x0, y - sel.y0) });
                return true;
            }
        }
        if st.work.is_none() {
            st.drag = Some(SelDrag::NewRegion { start: (x, y), cur: (x, y) });
            return true;
        }
        false
    });
    if captured == Some(true) {
        unsafe {
            SetCapture(h);
        }
        invalidate(h);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    None,
    Save,
    Copy,
    Close,
}

fn on_up(h: HWND, x: i32, y: i32) {
    let act = with_shot(|st| {
        st.cursor = (x, y);
        if !st.selected {
            let Some(p) = st.press.take() else { return Act::None };
            unsafe {
                let _ = ReleaseCapture();
            }
            match p {
                PickDrag::Pending { start } => {
                    if (x - start.0).abs().max((y - start.1).abs()) <= DRAG_SLOP {
                        if let Some(hv) = st.hover.clone() {
                            enter_selected(st, hv.rect, "window", Some(hv.title));
                        }
                    }
                }
                PickDrag::Region { start, .. } => {
                    if let Some(r) = sel_bounds(start, (x, y), st.w, st.h) {
                        enter_selected(st, r, "region", None);
                    } else {
                        st.hover = find_window_at(st, x, y);
                    }
                }
            }
            return Act::None;
        }
        // 选中态：标注提交
        if st.annot.is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            let an = st.annot.take().unwrap();
            let pen_pts = std::mem::take(&mut st.pen_pts);
            if annot_large_enough(&an, &pen_pts, st.scale) {
                if ensure_work(st) {
                    push_undo(st);
                    apply_annot(st, &an, &pen_pts);
                    let (x0, y0, x1, y1) = if an.kind == AnnotKind::Pen {
                        let mut a = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
                        for &(px, py) in &pen_pts {
                            a.0 = a.0.min(px);
                            a.1 = a.1.min(py);
                            a.2 = a.2.max(px);
                            a.3 = a.3.max(py);
                        }
                        a
                    } else {
                        (
                            an.start.0.min(an.cur.0),
                            an.start.1.min(an.cur.1),
                            an.start.0.max(an.cur.0),
                            an.start.1.max(an.cur.1),
                        )
                    };
                    crate::log(&format!(
                        "SHOT annot kind={} at {},{} {}x{}",
                        an.kind.name(),
                        st.vx + x0,
                        st.vy + y0,
                        (x1 - x0).max(0),
                        (y1 - y0).max(0)
                    ));
                }
            }
            return Act::None;
        }
        if let Some(d) = st.drag.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            match d {
                SelDrag::Toolbar { idx } => {
                    let pressed = st.pressed_btn.take();
                    let tb = tb_layout(st.sel, st.w, st.h, st.scale);
                    let hit = tb.hit(x, y);
                    let same = hit == Some(idx);
                    st.hover_btn = hit.filter(|&i| tb_enabled(st, tb.items[i].0));
                    if pressed == Some(idx) && same {
                        let Some(btn) = tb.items.get(idx).map(|(b, _)| *b) else {
                            return Act::None;
                        };
                        match btn {
                            TbBtn::Undo => {
                                undo(st);
                            }
                            TbBtn::Rotate => {
                                rotate_cw(st);
                            }
                            TbBtn::Save => return Act::Save,
                            TbBtn::Copy => return Act::Copy,
                            TbBtn::Close => return Act::Close,
                            _ => {
                                if let Some(tl) = btn.tool() {
                                    if st.tool == tl {
                                        // 再点一次同一工具 → 回到指针
                                        st.tool = Tool::Pointer;
                                    } else {
                                        st.tool = tl;
                                    }
                                    st.hover_btn = None;
                                }
                            }
                        }
                    }
                }
                SelDrag::Move { .. } | SelDrag::Resize { .. } => {
                    st.hover_btn = None;
                }
                SelDrag::NewRegion { start, .. } => {
                    if let Some(r) = sel_bounds(start, (x, y), st.w, st.h) {
                        enter_selected(st, r, "region", None);
                    }
                }
            }
            return Act::None;
        }
        Act::None
    });
    match act {
        Some(Act::Save) => unsafe { do_save(h) },
        Some(Act::Copy) => unsafe { do_copy(h) },
        Some(Act::Close) => unsafe {
            crate::log("SHOT cancelled");
            let _ = DestroyWindow(h);
        },
        Some(Act::None) => invalidate(h),
        None => {}
    }
}

fn on_key(h: HWND, vk: u32) {
    unsafe {
        let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        if vk == VK_ESCAPE.0 as u32 {
            let has_text = with_shot(|st| st.text.is_some()).unwrap_or(false);
            if !has_text {
                crate::log("SHOT cancelled");
                let _ = DestroyWindow(h);
            }
        } else if ctrl && vk == 0x43 {
            do_copy(h);
        } else if ctrl && vk == 0x53 {
            do_save(h);
        } else if ctrl && vk == 0x5A {
            with_shot(|st| {
                commit_text(st);
                undo(st);
            });
            invalidate(h);
        } else if ctrl && vk == 0x41 {
            with_shot(|st| {
                commit_text(st);
            });
            invalidate(h);
        }
    }
}

fn on_cursor(h: HWND) {
    let cur = with_shot(|st| {
        let (x, y) = st.cursor;
        if !st.selected {
            return IDC_CROSS;
        }
        let tb = tb_layout(st.sel, st.w, st.h, st.scale);
        if tb.bg.contains(x, y) {
            if tb.hit(x, y).is_some() {
                return IDC_HAND;
            }
            return IDC_ARROW;
        }
        if st.tool != Tool::Pointer {
            return if st.sel.contains(x, y) { IDC_CROSS } else { IDC_ARROW };
        }
        let sel = st.sel;
        let tol = l2(6.0, st.scale).max(4);
        if st.work.is_none() {
            let l = (x - sel.x0).abs() <= tol;
            let r = (x - sel.x1).abs() <= tol;
            let t = (y - sel.y0).abs() <= tol;
            let b = (y - sel.y1).abs() <= tol;
            let in_x = x >= sel.x0 - tol && x <= sel.x1 + tol;
            let in_y = y >= sel.y0 - tol && y <= sel.y1 + tol;
            if in_x && in_y && (l || r || t || b) {
                if (l || r) && (t || b) {
                    let main = (l && t) || (r && b);
                    return if main { IDC_SIZENWSE } else { IDC_SIZENESW };
                }
                if l || r {
                    return IDC_SIZEWE;
                }
                return IDC_SIZENS;
            }
        }
        if sel.contains(x, y) {
            return IDC_SIZEALL;
        }
        IDC_ARROW
    });
    unsafe {
        let _ = h;
        let cur = cur.unwrap_or(IDC_ARROW);
        let hc = LoadCursorW(None, cur).unwrap_or_default();
        SetCursor(Some(hc));
    }
}

unsafe fn cleanup() {
    let st = SHOT.with(|c| match c.try_borrow_mut() {
        Ok(mut b) => b.take(),
        Err(_) => None,
    });
    if let Some(st) = st {
        if let Some(te) = st.text.as_ref() {
            let _ = DeleteObject(HGDIOBJ(te.font.0));
        }
        let _ = ReleaseCapture();
        let _ = DeleteDC(st.shot_dc);
        let _ = DeleteObject(HGDIOBJ(st.shot_bmp.0));
        let _ = DeleteDC(st.dim_dc);
        let _ = DeleteObject(HGDIOBJ(st.dim_bmp.0));
        let _ = DeleteDC(st.frame_dc);
        let _ = DeleteObject(HGDIOBJ(st.frame_bmp.0));
        if let Some(wk) = st.work {
            let _ = DeleteDC(wk.dc);
            let _ = DeleteObject(HGDIOBJ(wk.bmp.0));
        }
    }
    let _ = KillTimer(None, 1);
    ACTIVE.store(false, Ordering::SeqCst);
}

unsafe extern "system" fn overlay_proc(
    h: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND_MSG => LRESULT(1),
        WM_PAINT => {
            paint(h);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lparam);
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            on_move(h, x, y);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lp_xy(lparam);
            on_down(h, x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lparam);
            on_up(h, x, y);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            crate::log("SHOT cancelled");
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            on_key(h, wparam.0 as u32);
            LRESULT(0)
        }
        WM_SETCURSOR_MSG => {
            on_cursor(h);
            LRESULT(1)
        }
        WM_APP_COMMIT_TEXT => {
            with_shot(|st| commit_text(st));
            invalidate(h);
            LRESULT(0)
        }
        WM_APP_CANCEL_TEXT => {
            with_shot(|st| cancel_text(st));
            invalidate(h);
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            with_shot(|st| {
                if st.hover_btn.is_some() {
                    st.hover_btn = None;
                }
            });
            invalidate(h);
            LRESULT(0)
        }
        WM_DESTROY_MSG => {
            cleanup();
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wparam, lparam),
    }
}
