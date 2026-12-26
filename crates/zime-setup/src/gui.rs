//! 安装 / 卸载的视窗界面（纯 Rust + Win32 GDI 自绘，无额外依赖）。
//!
//! 安装流程与静默安装共用 `main.rs` 里的核心步骤（`gui_install_flow` / `gui_uninstall_flow`），
//! 本模块只负责窗口、绘制与点击；后台线程通过 `Ev` 队列报告进度。
//!
//! 视觉与「素笺」设置界面同一套语言：暖白纸底（#FAF8F4）、墨色文字、朱砂强调（#D65440），
//! 圆角卡片与主按钮；默认字体 Microsoft YaHei UI，96 DPI 设计、Per-Monitor V2 缩放。

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect,
    RoundRect, SelectObject, SetBkMode, SetTextColor, UpdateWindow, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, HBRUSH, HDC, HFONT, HGDIOBJ, PAINTSTRUCT,
    PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, LoadCursorW,
    LoadIconW, MessageBoxW, MoveWindow, PostMessageW, PostQuitMessage, RegisterClassExW,
    SendMessageW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW, ShowWindow,
    TranslateMessage, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, GWLP_USERDATA,
    IDC_ARROW, IDC_HAND, MB_ICONERROR, MB_OK, MSG, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_CLOSE, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCCREATE, WM_PAINT, WM_SETFONT, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Install,
    Uninstall,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Primary,
    Secondary,
    Browse,
}

enum Phase {
    Idle,
    Running,
    Done,
    Failed,
}

enum Ev {
    Stage(String, f32),
    Finished(Result<String, String>),
}

#[derive(Clone, Copy, Default)]
struct Rc {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rc {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

struct Fonts {
    title: HFONT,
    sub: HFONT,
    body: HFONT,
    status: HFONT,
    btn: HFONT,
    btn_bold: HFONT,
    icon: HFONT,
    edit: HFONT,
}

impl Fonts {
    unsafe fn create(dpi: i32) -> Self {
        let s = |px: i32| (px * dpi + 48) / 96;
        Self {
            title: make_font(s(22), 700),
            sub: make_font(s(12), 400),
            body: make_font(s(13), 400),
            status: make_font(s(13), 400),
            btn: make_font(s(14), 400),
            btn_bold: make_font(s(14), 700),
            icon: make_font(s(28), 700),
            edit: make_font(s(14), 400),
        }
    }
    unsafe fn destroy(&self) {
        for f in [
            self.title, self.sub, self.body, self.status, self.btn, self.btn_bold, self.icon, self.edit,
        ] {
            let _ = DeleteObject(HGDIOBJ(f.0));
        }
    }
}

struct GuiState {
    mode: Mode,
    args: Vec<String>,
    upgrading: bool,
    phase: Phase,
    progress: f32,
    status: String,
    install_dir: PathBuf,
    /// 上一次鼠标悬停 / 按下的命中区
    hover: Hit,
    pressed: Hit,
    dpi: i32,
    hwnd: HWND,
    edit_hwnd: HWND,
    edit_brush: HBRUSH,
    arrow: windows::Win32::UI::WindowsAndMessaging::HCURSOR,
    hand: windows::Win32::UI::WindowsAndMessaging::HCURSOR,
    fonts: Option<Fonts>,
    events: Arc<Mutex<Vec<Ev>>>,
    rc_primary: Rc,
    rc_secondary: Rc,
    rc_browse: Rc,
    rc_path: Rc,
    rc_status: Rc,
    rc_progress: Rc,
}

impl GuiState {
    fn new(mode: Mode, a: &[String]) -> Self {
        let upgrading = zime_reg::is_uninstall_registered() || zime_reg::is_registered();
        let dir = if let Some(d) = crate::value_of(a, "/D").or_else(|| crate::value_of(a, "--dir")) {
            let t = d.trim().trim_matches('"').to_string();
            if t.is_empty() {
                default_dir_for(mode)
            } else {
                PathBuf::from(t)
            }
        } else {
            default_dir_for(mode)
        };
        let status = match mode {
            Mode::Install => "准备就绪，点「安装」开始。".to_string(),
            Mode::Uninstall => "准备就绪，点「卸载」确认。".to_string(),
        };
        Self {
            mode,
            args: a.to_vec(),
            upgrading,
            phase: Phase::Idle,
            progress: 0.0,
            status,
            install_dir: dir,
            hover: Hit::None,
            pressed: Hit::None,
            dpi: 96,
            hwnd: HWND::default(),
            edit_hwnd: HWND::default(),
            edit_brush: HBRUSH::default(),
            arrow: Default::default(),
            hand: Default::default(),
            fonts: None,
            events: Arc::new(Mutex::new(Vec::new())),
            rc_primary: Rc::default(),
            rc_secondary: Rc::default(),
            rc_browse: Rc::default(),
            rc_path: Rc::default(),
            rc_status: Rc::default(),
            rc_progress: Rc::default(),
        }
    }
}

/// 安装模式取默认安装目录；卸载模式优先自身所在目录（安装目录里的 zime-setup.exe），
/// 否则取注册表记录的安装位置。
fn default_dir_for(mode: Mode) -> PathBuf {
    if matches!(mode, Mode::Uninstall) {
        if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(|x| x.to_path_buf())) {
            if d.join("zime_tsf_probe.dll").is_file() || d.join("zime-server.exe").is_file() {
                return d;
            }
        }
        if let Some(d) = zime_reg::installed_dir() {
            if d.is_absolute() && d.is_dir() {
                return d;
            }
        }
    }
    default_install_dir()
}

fn default_install_dir() -> PathBuf {
    // 与 main::default_dir 一致：优先 /D（调用方已处理），其次 ZIME_INSTALL_DIR，最后 ProgramFiles\Zime
    if let Ok(d) = std::env::var("ZIME_INSTALL_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    PathBuf::from(pf).join("Zime")
}

// ---------------------------------------------------------------- 颜色 / 绘制辅助

fn c(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
}
fn c_bg() -> COLORREF { c(250, 248, 244) }
fn c_white() -> COLORREF { c(255, 255, 255) }
fn c_ink() -> COLORREF { c(27, 26, 24) }
fn c_muted() -> COLORREF { c(110, 105, 97) }
fn c_border() -> COLORREF { c(224, 219, 211) }
fn c_line() -> COLORREF { c(236, 232, 225) }
// T14 三处渲染一致性：安装器强调色与素笺主题唯一强调色 #C2462C 对齐
fn c_accent() -> COLORREF { c(194, 70, 44) }
fn c_accent_hover() -> COLORREF { c(178, 64, 40) }
fn c_accent_press() -> COLORREF { c(167, 60, 38) }
fn c_accent_off() -> COLORREF { c(240, 214, 207) }
fn c_ok() -> COLORREF { c(34, 140, 88) }
fn c_red() -> COLORREF { c(196, 56, 46) }

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn make_font(px: i32, weight: i32) -> HFONT {
    let face = wide("Microsoft YaHei UI");
    CreateFontW(
        -px.max(8),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        windows::Win32::Graphics::Gdi::OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY,
        DEFAULT_PITCH.0 as u32,
        PCWSTR(face.as_ptr()),
    )
}

unsafe fn fill_round(dc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, color: COLORREF) {
    let br = CreateSolidBrush(color);
    let pen = CreatePen(PS_SOLID, 1, color);
    let ob = SelectObject(dc, HGDIOBJ(br.0));
    let op = SelectObject(dc, HGDIOBJ(pen.0));
    let _ = RoundRect(dc, x, y, x + w, y + h, r * 2, r * 2);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    let _ = DeleteObject(HGDIOBJ(br.0));
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

unsafe fn frame_round(dc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, fill: COLORREF, border: COLORREF, bw: i32) {
    let br = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, bw.max(1), border);
    let ob = SelectObject(dc, HGDIOBJ(br.0));
    let op = SelectObject(dc, HGDIOBJ(pen.0));
    let _ = RoundRect(dc, x, y, x + w, y + h, r * 2, r * 2);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    let _ = DeleteObject(HGDIOBJ(br.0));
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text(
    dc: HDC,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    font: HFONT,
    color: COLORREF,
    flags: u32,
) {
    let mut buf: Vec<u16> = text.encode_utf16().collect();
    let mut rc = RECT { left: x, top: y, right: x + w, bottom: y + h };
    let old = SelectObject(dc, HGDIOBJ(font.0));
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, color);
    DrawTextW(dc, &mut buf, &mut rc, DRAW_TEXT_FORMAT(flags));
    SelectObject(dc, old);
}

// ---------------------------------------------------------------- 入口

pub(crate) fn run(mode: Mode, a: &[String]) -> i32 {
    // 需要管理员权限（写 Program Files 与 HKLM 注册表）：以管理员身份重启自身，参数原样带上
    if !zime_reg::is_elevated() {
        let joined = crate::join_args(a);
        return match zime_reg::relaunch_elevated(&joined) {
            Ok(()) => 0,
            Err(e) => {
                msg_error("Zime 安装程序", &format!("需要管理员权限：{}", e));
                1
            }
        };
    }
    // 卸载界面：把自己复制到临时目录后再运行。直接从安装目录运行时，正在使用的 exe 会让
    // 整目录移不进回收站；而且卸载必须等清理子进程退出才能显示「卸载完成」，原进程若占着
    // 安装目录里的 exe 会阻塞清理。提权后再复制，副本直接继承管理员令牌（不再弹 UAC）。
    if matches!(mode, Mode::Uninstall) && !crate::running_from_temp() {
        if let Some(temp) = crate::copy_self_to_temp() {
            let mut cmd = std::process::Command::new(&temp);
            cmd.args(a);
            // 副本在临时目录里，默认按自身位置解析会指到 %TEMP%；把已在原位置解析好的安装目录带过去
            if crate::value_of(a, "/D").is_none() && crate::value_of(a, "--dir").is_none() {
                cmd.arg("--dir").arg(default_dir_for(mode).to_string_lossy().to_string());
            }
            if cmd.spawn().is_ok() {
                return 0;
            }
        }
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst: HINSTANCE = match GetModuleHandleW(None) {
            Ok(m) => m.into(),
            Err(_) => return 1,
        };
        let class_name = wide("ZimeSetupGui");
        let hicon = LoadIconW(Some(hinst), PCWSTR(1 as *const u16)).unwrap_or_default();
        let hcursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hIcon: hicon,
            hIconSm: hicon,
            hCursor: hcursor,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let st_ptr = Box::into_raw(Box::new(GuiState::new(mode, a)));
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let exstyle = WS_EX_APPWINDOW;
        let dpi = GetDpiForSystem().max(96) as i32;
        let s = |v: i32| (v * dpi + 48) / 96;
        let mut rc = RECT { left: 0, top: 0, right: s(CLIENT_W), bottom: s(CLIENT_H) };
        let _ = AdjustWindowRectEx(&mut rc, style, false, exstyle);
        let title = wide(match mode {
            Mode::Install => "Zime 输入法 安装",
            Mode::Uninstall => "卸载 Zime 输入法",
        });
        let hwnd = match CreateWindowExW(
            exstyle,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rc.right - rc.left,
            rc.bottom - rc.top,
            None,
            None,
            Some(hinst),
            Some(st_ptr as *const c_void),
        ) {
            Ok(h) => h,
            Err(_) => {
                drop(Box::from_raw(st_ptr));
                return 1;
            }
        };
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        msg.wParam.0 as i32
    }
}

fn msg_error(title: &str, text: &str) {
    let t = wide(text);
    let cap = wide(title);
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(t.as_ptr()),
            PCWSTR(cap.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

// 96 DPI 下的客户区设计尺寸
const CLIENT_W: i32 = 600;
const CLIENT_H: i32 = 332;
const WM_APP_EVENT: u32 = WM_APP + 1;

unsafe fn state_ptr(hwnd: HWND) -> *mut GuiState {
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut GuiState
}

fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let v = lparam.0 as u32;
    ((v & 0xFFFF) as i16 as i32, ((v >> 16) & 0xFFFF) as i16 as i32)
}

fn hit_test(st: &GuiState, x: i32, y: i32) -> Hit {
    if matches!(st.phase, Phase::Running) {
        return Hit::None;
    }
    if st.rc_primary.contains(x, y) {
        return Hit::Primary;
    }
    if st.rc_secondary.contains(x, y) {
        return Hit::Secondary;
    }
    if matches!(st.mode, Mode::Install) && st.rc_browse.contains(x, y) {
        return Hit::Browse;
    }
    Hit::None
}

// ---------------------------------------------------------------- 窗口过程

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            if !cs.lpCreateParams.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CREATE => {
            let st = &mut *state_ptr(hwnd);
            st.hwnd = hwnd;
            st.dpi = GetDpiForWindow(hwnd).max(96) as i32;
            st.fonts = Some(Fonts::create(st.dpi));
            st.arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            st.hand = LoadCursorW(None, IDC_HAND).unwrap_or_default();
            st.edit_brush = CreateSolidBrush(c_white());
            if matches!(st.mode, Mode::Install) {
                let edit = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    windows::core::w!("EDIT"),
                    windows::core::w!(""),
                    WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | 0x0001_0000 /* WS_TABSTOP */ | 0x0080 /* ES_AUTOHSCROLL */),
                    0,
                    0,
                    10,
                    10,
                    Some(hwnd),
                    Some(windows::Win32::UI::WindowsAndMessaging::HMENU(101 as *mut c_void)),
                    None,
                    None,
                )
                .unwrap_or_default();
                st.edit_hwnd = edit;
                if let Some(f) = &st.fonts {
                    SendMessageW(edit, WM_SETFONT, Some(WPARAM(f.edit.0 as usize)), Some(LPARAM(1)));
                }
                let text = wide(&st.install_dir.to_string_lossy());
                let _ = SetWindowTextW(edit, PCWSTR(text.as_ptr()));
            }
            layout(hwnd, st);
            LRESULT(0)
        }
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_APP_EVENT => {
            let st = &mut *state_ptr(hwnd);
            let evs: Vec<Ev> = {
                let mut q = st.events.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *q)
            };
            for ev in evs {
                match ev {
                    Ev::Stage(text, frac) => {
                        if matches!(st.phase, Phase::Running) {
                            st.status = text;
                            st.progress = frac.clamp(0.0, 1.0);
                        }
                    }
                    Ev::Finished(res) => match res {
                        Ok(msg) => {
                            st.phase = Phase::Done;
                            st.progress = 1.0;
                            st.status = msg;
                        }
                        Err(e) => {
                            let shown = if e.chars().count() > 80 {
                                e.chars().take(78).collect::<String>() + "…"
                            } else {
                                e.clone()
                            };
                            st.status = format!(
                                "{}：{}",
                                if matches!(st.mode, Mode::Install) { "安装失败" } else { "卸载失败" },
                                shown
                            );
                            st.phase = Phase::Failed;
                            st.progress = 0.0;
                        }
                    },
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let st = &mut *state_ptr(hwnd);
            let (x, y) = lparam_xy(lparam);
            let h = hit_test(st, x, y);
            if h != st.hover {
                st.hover = h;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            SetCursor(Some(if h != Hit::None { st.hand } else { st.arrow }));
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let st = &mut *state_ptr(hwnd);
            let (x, y) = lparam_xy(lparam);
            st.pressed = hit_test(st, x, y);
            if st.pressed != Hit::None {
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (pressed, hit) = {
                let st = &mut *state_ptr(hwnd);
                let (x, y) = lparam_xy(lparam);
                let pressed = st.pressed;
                st.pressed = Hit::None;
                (pressed, hit_test(st, x, y))
            };
            if pressed != Hit::None {
                let _ = ReleaseCapture();
            }
            if pressed != Hit::None && pressed == hit {
                match hit {
                    Hit::Primary => on_primary(hwnd),
                    Hit::Secondary => on_secondary(hwnd),
                    Hit::Browse => on_browse(hwnd),
                    Hit::None => {}
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let st = &*state_ptr(hwnd);
            let hdc = HDC(wparam.0 as *mut c_void);
            SetTextColor(hdc, c_ink());
            SetBkMode(hdc, windows::Win32::Graphics::Gdi::OPAQUE);
            windows::Win32::Graphics::Gdi::SetBkColor(hdc, c_white());
            LRESULT(st.edit_brush.0 as isize)
        }
        WM_CLOSE => {
            let st = &*state_ptr(hwnd);
            if matches!(st.phase, Phase::Running) {
                // 安装/卸载进行中不允许直接关闭窗口
                return LRESULT(0);
            }
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let st = &mut *state_ptr(hwnd);
            if let Some(f) = st.fonts.take() {
                f.destroy();
            }
            if !st.edit_brush.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(st.edit_brush.0));
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn layout(hwnd: HWND, st: &mut GuiState) {
    let dpi = st.dpi;
    let s = |v: i32| (v * dpi + 48) / 96;
    st.rc_primary = Rc { x: s(CLIENT_W - 28 - 112), y: s(254), w: s(112), h: s(40) };
    st.rc_secondary = Rc { x: s(CLIENT_W - 28 - 112 - 12 - 92), y: s(254), w: s(92), h: s(40) };
    st.rc_browse = Rc { x: s(CLIENT_W - 28 - 88), y: s(124), w: s(88), h: s(38) };
    st.rc_path = Rc { x: s(28), y: s(124), w: s(CLIENT_W - 28 - 88 - 10 - 28), h: s(38) };
    st.rc_status = Rc { x: s(28), y: s(170), w: s(CLIENT_W - 56), h: s(42) };
    st.rc_progress = Rc { x: s(28), y: s(216), w: s(CLIENT_W - 56), h: s(8) };
    if matches!(st.mode, Mode::Install) && !st.edit_hwnd.0.is_null() {
        let eh = s(22);
        let ey = st.rc_path.y + (st.rc_path.h - eh) / 2;
        unsafe {
            let _ = MoveWindow(
                st.edit_hwnd,
                st.rc_path.x + s(14),
                ey,
                (st.rc_path.w - s(28)).max(20),
                eh,
                true,
            );
        }
        let _ = hwnd;
    }
}

// ---------------------------------------------------------------- 交互

fn edit_text(edit: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(edit, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..n.min(buf.len())])
    }
}

fn on_secondary(hwnd: HWND) {
    unsafe {
        let st = &*state_ptr(hwnd);
        if matches!(st.phase, Phase::Running) {
            return;
        }
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn on_primary(hwnd: HWND) {
    unsafe {
        let st = &mut *state_ptr(hwnd);
        match &st.phase {
            Phase::Running => {}
            Phase::Done => {
                if matches!(st.mode, Mode::Install) {
                    let s = st.install_dir.join("zime-settings.exe");
                    let _ = zime_reg::shell_open(&s);
                }
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            Phase::Idle | Phase::Failed => {
                let dir = if matches!(st.mode, Mode::Install) {
                    let t = edit_text(st.edit_hwnd);
                    let t = t.trim().trim_matches('"').to_string();
                    if t.is_empty() || !std::path::Path::new(&t).is_absolute() {
                        st.phase = Phase::Idle;
                        st.status = "请输入带盘符的完整路径，例如 D:\\Zime".to_string();
                        st.progress = 0.0;
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        return;
                    }
                    PathBuf::from(t)
                } else {
                    st.install_dir.clone()
                };
                start_job(hwnd, dir);
            }
        }
    }
}

fn on_browse(hwnd: HWND) {
    unsafe {
        let st = &mut *state_ptr(hwnd);
        if matches!(st.phase, Phase::Running) || !matches!(st.mode, Mode::Install) {
            return;
        }
        let cur = edit_text(st.edit_hwnd);
        if let Some(picked) = pick_folder(hwnd, cur.trim()) {
            let text = wide(&picked);
            let _ = SetWindowTextW(st.edit_hwnd, PCWSTR(text.as_ptr()));
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn start_job(hwnd: HWND, dir: PathBuf) {
    unsafe {
        let st = &mut *state_ptr(hwnd);
        st.phase = Phase::Running;
        st.progress = 0.0;
        st.status = "正在准备…".to_string();
        st.install_dir = dir.clone();
        let mode = st.mode;
        let args = st.args.clone();
        let queue = st.events.clone();
        let hraw = hwnd.0 as isize;
        let _ = InvalidateRect(Some(hwnd), None, false);
        std::thread::spawn(move || {
            let res = {
                let mut push = |text: String, frac: f32| {
                    queue.lock().unwrap_or_else(|e| e.into_inner()).push(Ev::Stage(text, frac));
                    let _ = PostMessageW(
                        Some(HWND(hraw as *mut c_void)),
                        WM_APP_EVENT,
                        WPARAM(0),
                        LPARAM(0),
                    );
                };
                match mode {
                    Mode::Install => crate::gui_install_flow(&dir, &args, &mut push),
                    Mode::Uninstall => crate::gui_uninstall_flow(&dir, &mut push),
                }
            };
            queue.lock().unwrap_or_else(|e| e.into_inner()).push(Ev::Finished(res));
            let _ = PostMessageW(
                Some(HWND(hraw as *mut c_void)),
                WM_APP_EVENT,
                WPARAM(0),
                LPARAM(0),
            );
        });
    }
}

/// 调系统「选择文件夹」对话框（IFileOpenDialog + FOS_PICKFOLDERS）。
fn pick_folder(hwnd: HWND, current: &str) -> Option<String> {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    };
    unsafe {
        let inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| -> Option<String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dialog.GetOptions().ok()?;
            let _ = dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
            let _ = current;
            if dialog.Show(Some(hwnd)).is_err() {
                return None;
            }
            let item = dialog.GetResult().ok()?;
            let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = pw.to_string().ok()?;
            CoTaskMemFree(Some(pw.0 as *const c_void));
            Some(s)
        })();
        if inited {
            CoUninitialize();
        }
        result
    }
}

// ---------------------------------------------------------------- 绘制

fn primary_label(st: &GuiState) -> &'static str {
    match (&st.phase, &st.mode) {
        (Phase::Running, Mode::Install) => "正在安装…",
        (Phase::Running, Mode::Uninstall) => "正在卸载…",
        (Phase::Failed, _) => "重试",
        (Phase::Done, _) => "完成",
        (Phase::Idle, Mode::Install) => "安装",
        (Phase::Idle, Mode::Uninstall) => "卸载",
    }
}

fn secondary_label(st: &GuiState) -> &'static str {
    match st.phase {
        Phase::Done | Phase::Failed => "关闭",
        _ => "取消",
    }
}

unsafe fn paint(hwnd: HWND) {
    let p = state_ptr(hwnd);
    if p.is_null() {
        return;
    }
    let st = &*p;
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let (w, h) = (cr.right, cr.bottom);
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w.max(1), h.max(1));
    let oldbmp = SelectObject(mem, HGDIOBJ(bmp.0));
    let bgbr = CreateSolidBrush(c_bg());
    FillRect(mem, &cr, bgbr);
    let _ = DeleteObject(HGDIOBJ(bgbr.0));

    let dpi = st.dpi;
    let s = |v: i32| (v * dpi + 48) / 96;
    if let Some(f) = &st.fonts {
        // 图标：朱砂圆角方块 + 白色 Z
        fill_round(mem, s(28), s(26), s(46), s(46), s(12), c_accent());
        draw_text(
            mem,
            "Z",
            s(28),
            s(25),
            s(46),
            s(46),
            f.icon,
            c_white(),
            (DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX).0,
        );
        let (title, sub) = match st.mode {
            Mode::Install => (
                "Zime 输入法 安装".to_string(),
                format!("版本 {} · 全拼 / 双拼 · 纯 Rust · 开源 GPLv3", zime_reg::display_version()),
            ),
            Mode::Uninstall => (
                "卸载 Zime 输入法".to_string(),
                "全拼 / 双拼 · 纯 Rust · 开源 GPLv3".to_string(),
            ),
        };
        draw_text(
            mem,
            &title,
            s(88),
            s(22),
            s(480),
            s(32),
            f.title,
            c_ink(),
            (DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS).0,
        );
        draw_text(
            mem,
            &sub,
            s(88),
            s(56),
            s(480),
            s(18),
            f.sub,
            c_muted(),
            (DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX).0,
        );

        match st.mode {
            Mode::Install => {
                let desc = if st.upgrading {
                    "检测到已安装的 Zime：将升级安装，配置、词库与语音包都会保留。"
                } else {
                    "选择安装位置后点「安装」。配置、词库与语音包都会保留。"
                };
                draw_text(
                    mem,
                    desc,
                    s(28),
                    s(94),
                    s(544),
                    s(22),
                    f.body,
                    c_ink(),
                    (DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS).0,
                );
                let r = st.rc_path;
                let idle = !matches!(st.phase, Phase::Running);
                frame_round(
                    mem,
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    s(9),
                    c_white(),
                    if idle { c_border() } else { c_line() },
                    s(1),
                );
                // 浏览按钮
                let br = st.rc_browse;
                draw_button(
                    mem,
                    br,
                    "浏览…",
                    f.btn,
                    c_white(),
                    if st.hover == Hit::Browse && idle { c(245, 241, 235) } else { c_white() },
                    if st.pressed == Hit::Browse { c(238, 233, 226) } else { c_white() },
                    c_border(),
                    if idle { c_ink() } else { c_muted() },
                    s(8),
                    s(14),
                    (DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX).0,
                );
            }
            Mode::Uninstall => {
                draw_text(
                    mem,
                    "将停止后台服务、撤销输入法注册，并把安装目录移入回收站（可还原）。",
                    s(28),
                    s(98),
                    s(544),
                    s(22),
                    f.body,
                    c_ink(),
                    (DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS).0,
                );
                let dir_txt = format!("安装目录：{}", st.install_dir.display());
                draw_text(
                    mem,
                    &dir_txt,
                    s(28),
                    s(126),
                    s(544),
                    s(20),
                    f.sub,
                    c_muted(),
                    (DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS).0,
                );
            }
        }

        // 状态文本
        let rs = st.rc_status;
        let (st_col, st_flags) = match st.phase {
            Phase::Failed => (c_red(), (DT_LEFT | DT_WORDBREAK | DT_NOPREFIX).0),
            Phase::Done => (c_ok(), (DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS).0),
            _ => (c_ink(), (DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS).0),
        };
        let mut st_rc = RECT { left: rs.x, top: rs.y, right: rs.x + rs.w, bottom: rs.y + rs.h };
        let mut buf: Vec<u16> = st.status.encode_utf16().collect();
        let oldf = SelectObject(mem, HGDIOBJ(f.status.0));
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, st_col);
        DrawTextW(mem, &mut buf, &mut st_rc, DRAW_TEXT_FORMAT(st_flags));
        SelectObject(mem, oldf);

        // 进度条
        let rp = st.rc_progress;
        fill_round(mem, rp.x, rp.y, rp.w, rp.h, rp.h / 2, c_line());
        let frac = st.progress.clamp(0.0, 1.0);
        if frac > 0.0 {
            let fw = ((rp.w as f32 * frac).round() as i32).max(rp.h);
            let col = match st.phase {
                Phase::Failed => c_red(),
                _ => c_accent(),
            };
            fill_round(mem, rp.x, rp.y, fw.min(rp.w), rp.h, rp.h / 2, col);
        }

        // 分隔线
        fill_round(mem, s(28), s(240), s(CLIENT_W - 56), s(1), 0, c_line());

        // 按钮
        let running = matches!(st.phase, Phase::Running);
        let pr = st.rc_primary;
        let primary_bg = if running {
            c_accent_off()
        } else if st.pressed == Hit::Primary {
            c_accent_press()
        } else if st.hover == Hit::Primary {
            c_accent_hover()
        } else {
            c_accent()
        };
        fill_round(mem, pr.x, pr.y, pr.w, pr.h, s(9), primary_bg);
        draw_text(
            mem,
            primary_label(st),
            pr.x,
            pr.y - s(1),
            pr.w,
            pr.h,
            f.btn_bold,
            c_white(),
            (DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX).0,
        );
        if !running {
            let sr = st.rc_secondary;
            let sbg = if st.pressed == Hit::Secondary {
                c(236, 231, 224)
            } else if st.hover == Hit::Secondary {
                c(245, 241, 235)
            } else {
                c_white()
            };
            draw_button(
                mem,
                sr,
                secondary_label(st),
                f.btn,
                sbg,
                sbg,
                sbg,
                c_border(),
                c_ink(),
                s(9),
                s(14),
                (DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX).0,
            );
        }
    }

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, oldbmp);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

/// 画圆角按钮：底色 + 边框 + 居中文字。
#[allow(clippy::too_many_arguments)]
unsafe fn draw_button(
    dc: HDC,
    rc: Rc,
    label: &str,
    font: HFONT,
    bg: COLORREF,
    _hover: COLORREF,
    _press: COLORREF,
    border: COLORREF,
    text_col: COLORREF,
    radius: i32,
    border_w: i32,
    flags: u32,
) {
    frame_round(dc, rc.x, rc.y, rc.w, rc.h, radius, bg, border, border_w);
    draw_text(dc, label, rc.x, rc.y - 1, rc.w, rc.h, font, text_col, flags);
}
