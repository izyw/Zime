//! 输入法状态栏（浮条）：品牌标识 + 中/英、半/全角、中英标点、简/繁 四个真实状态开关 + 麦克风按钮。
//!
//! 为什么放在服务进程而不是 TSF：与候选窗同源——改样式只重启服务，不动被宿主占用的 DLL；
//! 而且状态（rime option）本来就活在服务里，点一下直接在服务内改，不需要跨进程序列化。
//!
//! 视觉规范（96 DPI 基准，按 DPI 缩放）：窗高 38、圆角 8、内边距 7；
//! 左侧 24×24 品牌标识（品牌蓝圆角方块 + 白色 "Z" 折线，点击打开设置）；
//! 分隔线 1×18；右侧 4 枚 32×28 胶囊按钮（圆角 8，间隔 4）；
//! 再右侧分隔线 + 32×28 麦克风按钮（点击开始/结束语音输入，会话进行中 = 品牌蓝胶囊 + 白图标）；
//! 开启态 = 品牌蓝胶囊 + 白色字形，关闭态 = 透明底 + 中灰字形，悬停给浅底/加深胶囊；
//! 汉字字形用 DirectWrite 居中抗锯齿绘制（失败退回 GDI），标点与麦克风图标为自绘矢量。图形层走 GDI+。
//!
//! 交互：常驻浮条，不跟候选窗走——固定在自己记住的位置（默认屏幕右下、任务栏上方），
//! 始终置顶；按住拖动可移动，松手后位置落盘，下次启动回到原处；
//! 左键点按钮切开关，右键弹菜单（快捷设置 + 关于 + 最底部「设置…」）。

#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, BeginPaint, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, ANTIALIASED_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, SetWindowPos,
    IsWindowVisible, ShowWindow, TrackPopupMenu, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    HWND_TOPMOST, IDC_ARROW, SW_HIDE, SW_SHOWNOACTIVATE,
    MA_NOACTIVATE, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NULL,
    WM_PAINT, WM_RBUTTONUP, WNDCLASSW,
};

use crate::gfx::{argb, init as gfx_init, round_window, Gfx};
use crate::theme;

/// 鼠标离开窗口（windows-rs 把它放在 UI::Controls 下，直接写字面量免得为它开 feature）。
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_APP_REFRESH: u32 = WM_APP + 11;
/// 拖动判定的阈值（像素）：位移没超过它就算一次普通点击。
const DRAG_SLOP: i32 = 3;

struct T;
impl T {
    const H: i32 = 40;
    /// 仅老系统兜底区域裁剪用；Win11 由 DWM 圆角（约 8）
    const RADIUS: i32 = 12;
    const PAD: i32 = 8;
    const LOGO: i32 = 24;
    const LOGO_RADIUS: i32 = 7;
    const GAP: i32 = 8;
    const BTN_W: i32 = 34;
    const BTN_H: i32 = 30;
    /// 胶囊圆角（按钮高度一半）
    const BTN_RADIUS: i32 = 15;
    const BTN_GAP: i32 = 2;
    const FONT: i32 = 16;
    const Z_PEN: i32 = 3;
    const BTN_BLOCK: i32 = T::BTN_W * 4 + T::BTN_GAP * 3;
    /// 麦克风按钮左边界：logo + 间隔 + 四开关 + 间隔（无分隔线）
    const MIC_LEFT: i32 = T::PAD + T::LOGO + T::GAP + T::BTN_BLOCK + T::GAP;
    const W: i32 = T::MIC_LEFT + T::BTN_W + T::PAD;
}

// 配色统一来自 theme token（浅色 = 微信式白卡片无描边 + 品牌蓝；深色见 theme.rs）

/// 四个开关的当前状态（true = "中文侧 / 开启"）。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    /// ascii_mode：false=中文，true=英文
    pub ascii: bool,
    /// full_shape：false=半角，true=全角
    pub full: bool,
    /// ascii_punct：false=中文标点，true=英文标点
    pub punct: bool,
    /// traditionalization：false=简体，true=繁体
    pub trad: bool,
}

/// 可点击的区域。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    Settings,
    Ascii,
    Full,
    Punct,
    Trad,
    /// 麦克风按钮：点击开始 / 结束语音输入（不是 rime 开关，状态由 voice.rs 经 `set_voice` 同步）
    Voice,
}

/// 状态栏发出的命令：左键按钮与右键菜单都归到这里，由 main 注入的 hook 统一处理。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Toggle(Toggle),
    /// 候选是否竖排
    Vertical(bool),
    /// 每页候选数
    Page(u32),
    /// 用户把状态栏拖到了新位置（松手时上报，main 负责落盘）
    Moved(i32, i32),
    About,
    Settings,
    /// 切换主题模式（auto / light / dark），main 负责落盘并通知两扇窗重绘
    Theme(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Zone {
    Logo,
    Btn(usize),
    Mic,
    #[default]
    None,
}

/// 按钮文案（当前状态的字符）。
fn label(i: usize, st: &Status) -> &'static str {
    match i {
        0 => {
            if st.ascii {
                "英"
            } else {
                "中"
            }
        }
        1 => {
            if st.full {
                "全"
            } else {
                "半"
            }
        }
        2 => {
            if st.punct {
                ",."
            } else {
                "。，"
            }
        }
        _ => {
            if st.trad {
                "繁"
            } else {
                "简"
            }
        }
    }
}

/// 按钮是否处于"中文侧 / 开启"——决定蓝色还是灰色。
fn is_on(i: usize, st: &Status) -> bool {
    match i {
        0 => !st.ascii,
        1 => st.full,
        2 => !st.punct,
        _ => st.trad,
    }
}

/// 第 i 枚按钮的横向范围（相对窗口左边）。
fn btn_range(i: i32) -> (i32, i32) {
    let left = T::PAD + T::LOGO + T::GAP + i * (T::BTN_W + T::BTN_GAP);
    (left, left + T::BTN_W)
}

/// 麦克风按钮的横向范围（相对窗口左边）。
fn mic_range() -> (i32, i32) {
    (T::MIC_LEFT, T::MIC_LEFT + T::BTN_W)
}

// ---------------------------------------------------------------- 状态

static STATE: Mutex<Status> = Mutex::new(Status {
    ascii: false,
    full: false,
    punct: false,
    trad: false,
});
static HWND_VAL: AtomicIsize = AtomicIsize::new(0);
/// 语音会话是否进行中（决定麦克风按钮是否高亮）；由 `set_voice` 更新。
static VOICE_ON: AtomicBool = AtomicBool::new(false);
/// Zime 当前是否处于激活态（前台窗口所在线程正在用本输入法）；由 `set_ime_active` 更新。
static IME_ACTIVE: AtomicBool = AtomicBool::new(false);
/// 用户用「显示/隐藏状态栏」热键手动隐藏后置真：切回 Zime 不自动恢复显示，直到再按一次热键。
static USER_HIDDEN: AtomicBool = AtomicBool::new(false);
/// 启动时的初始位置（None = 用默认位置：右下角、任务栏上方）。
static START_POS: Mutex<Option<(i32, i32)>> = Mutex::new(None);
/// 点击回调：由 main 注入，内部改引擎 option / 配置并落盘，返回切换后的状态。
static HOOK: Mutex<Option<fn(Cmd) -> Option<Status>>> = Mutex::new(None);
/// 右键菜单要显示的视图状态：(候选竖排, 每页候选数)。由 main 在改动后同步。
static VIEW: Mutex<(bool, u32)> = Mutex::new((false, 7));

fn hwnd() -> Option<HWND> {
    let v = HWND_VAL.load(Ordering::Acquire);
    if v == 0 {
        None
    } else {
        Some(HWND(v as *mut core::ffi::c_void))
    }
}

fn status() -> Status {
    STATE.lock().map(|g| *g).unwrap_or_default()
}

// ---------------------------------------------------------------- 线程内缓存

#[derive(Default)]
struct Geo {
    shown: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rgn_w: i32,
    rgn_h: i32,
    hover: Zone,
    tracking: bool,
    /// 左键按下在拖动中
    dragging: bool,
    /// 本次按下已经产生位移（用于区分「点击」与「拖动」）
    moved: bool,
    /// 按下时光标相对窗口左上角的偏移
    drag_dx: i32,
    drag_dy: i32,
}

thread_local! {
    static GEO: RefCell<Geo> = RefCell::new(Geo::default());
    /// Win11 DWM 是否接管了圆角（true = 不再设窗口区域）
    static DWM_ROUND: Cell<bool> = const { Cell::new(false) };
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
    /// (DPI 比例 ×100, 字体句柄)
    /// (DPI 比例×100×1000 + 字号×10 + 字重档, 字体句柄)
    static FONT: RefCell<Vec<(isize, HFONT)>> = RefCell::new(Vec::new());
    /// ((DPI 比例 ×100, 主题代次), 卡片底色画刷)
    static BG: RefCell<Option<((isize, u64), HBRUSH)>> = RefCell::new(None);
}

fn scale() -> f64 {
    SCALE.with(|c| c.get())
}

fn sc(v: i32) -> i32 {
    let s = scale();
    if (s - 1.0).abs() < 0.001 {
        v
    } else {
        (v as f64 * s).round() as i32
    }
}

fn rgb(c: (u8, u8, u8)) -> COLORREF {
    COLORREF(c.0 as u32 | ((c.1 as u32) << 8) | ((c.2 as u32) << 16))
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn key() -> isize {
    (scale() * 100.0).round() as isize
}

fn font(size: i32, weight: u32) -> HFONT {
    let k = key() * 1000 + (size as isize) * 10 + (weight as isize / 100);
    FONT.with(|cell| {
        let mut c = cell.borrow_mut();
        if let Some((_, f)) = c.iter().find(|(kk, _)| *kk == k) {
            return *f;
        }
        let face = wide_nul("Microsoft YaHei UI");
        let f = unsafe {
            CreateFontW(
                -sc(size),
                0,
                0,
                0,
                weight as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                DEFAULT_PITCH.0 as u32,
                PCWSTR(face.as_ptr()),
            )
        };
        c.push((k, f));
        f
    })
}

fn bg_brush() -> HBRUSH {
    // 缓存键混入主题代次：浅↔深切换后重新建刷子，不复用旧底色
    let k = (key(), theme::gen());
    BG.with(|cell| {
        let mut c = cell.borrow_mut();
        if let Some((kk, b)) = c.as_ref() {
            if *kk == k {
                return *b;
            }
        }
        if let Some((_, old)) = c.take() {
            unsafe {
                let _ = DeleteObject(old.into());
            }
        }
        let b = unsafe { CreateSolidBrush(rgb(theme::cur().bar_bg)) };
        *c = Some((k, b));
        b
    })
}

fn sync_dpi(h: HWND) {
    let dpi = unsafe { GetDpiForWindow(h) };
    let s = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
    if (s - scale()).abs() > 0.001 {
        SCALE.with(|c| c.set(s));
        FONT.with(|c| c.borrow_mut().clear());
        GEO.with(|g| {
            let mut b = g.borrow_mut();
            b.rgn_w = 0;
            b.rgn_h = 0;
        });
    }
}

// ---------------------------------------------------------------- 绘制

fn zone_at(x: i32) -> Zone {
    let pad = sc(T::PAD);
    if x >= pad && x < pad + sc(T::LOGO) {
        return Zone::Logo;
    }
    for i in 0..4i32 {
        let (l, r) = btn_range(i);
        if x >= sc(l) && x < sc(r) {
            return Zone::Btn(i as usize);
        }
    }
    let (ml, mr) = mic_range();
    if x >= sc(ml) && x < sc(mr) {
        return Zone::Mic;
    }
    Zone::None
}

unsafe fn paint(h: HWND, dc: HDC) {
    let st = status();
    let mut rc = RECT::default();
    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut rc);
    let hgt = rc.bottom;
    let hover = GEO.with(|g| g.borrow().hover);

    let b = bg_brush();
    FillRect(dc, &rc, b);
    SetBkMode(dc, TRANSPARENT);
    let Some(g) = Gfx::new(dc) else { return };
    let t = theme::cur();

    // 品牌标识：品牌蓝圆角方块 + 白色 "Z" 折线
    let pad = sc(T::PAD);
    let logo = sc(T::LOGO);
    let lt = (hgt - logo) / 2;
    g.round_rect(
        pad as f32,
        lt as f32,
        (pad + logo) as f32,
        (lt + logo) as f32,
        sc(T::LOGO_RADIUS) as f32,
        Some(argb(t.bar_logo)),
        None,
    );
    let inset = logo * 3 / 10;
    let (x0, x1) = ((pad + inset) as f32, (pad + logo - inset) as f32);
    let (y0, y1) = ((lt + inset) as f32, (lt + logo - inset) as f32);
    g.polyline(
        &[(x0, y0), (x1, y0), (x0, y1), (x1, y1)],
        false,
        None,
        Some((argb(t.bar_white), sc(T::Z_PEN).max(1) as f32)),
    );

    // 四枚状态按钮（微信式：无分隔线、线性图标横排）：
    // 悬停 = 浅灰胶囊底；开启 = 品牌蓝字/图标；关闭 = 中性灰。不再用大色块压住字形。
    let bht = sc(T::BTN_H);
    let btop = (hgt - bht) / 2;
    let br = sc(T::BTN_RADIUS) as f32;
    let fpx = sc(T::FONT);
    for i in 0..4usize {
        let (l, r) = btn_range(i as i32);
        let (l, r) = (sc(l), sc(r));
        let on = is_on(i, &st);
        let hov = hover == Zone::Btn(i);
        let mut tr = RECT {
            left: l,
            top: btop,
            right: r,
            bottom: btop + bht,
        };
        if hov {
            g.round_rect(
                l as f32,
                btop as f32,
                r as f32,
                (btop + bht) as f32,
                br,
                Some(argb(t.bar_hover)),
                None,
            );
        }
        let col = if on { t.bar_logo } else { t.bar_off };
        if i == 2 {
            // 标点按钮用自绘图标：字体的全角「。，」只有左下角一小点，放大后仍显得又小又细
            draw_punct_icon(&g, l, btop, r, btop + bht, col, st.punct);
            continue;
        }
        let txt = label(i, &st);
        // 汉字用 DirectWrite 居中抗锯齿绘制（比 GDI 汉字更匀净）；失败退回 GDI
        if !crate::emojitext::draw_center(dc, txt, tr, fpx, 600, col) {
            SetTextColor(dc, rgb(col));
            let mut buf: Vec<u16> = txt.encode_utf16().collect();
            let f = font(T::FONT, 600);
            let old = SelectObject(dc, f.into());
            DrawTextW(
                dc,
                &mut buf[..],
                &mut tr,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
            );
            SelectObject(dc, old);
        }
    }

    // 麦克风按钮：无分隔线；悬停浅底；语音会话进行中 = 淡品牌蓝胶囊 + 品牌蓝图标
    let (ml, mr) = mic_range();
    let (mlp, mrp) = (sc(ml), sc(mr));
    let von = VOICE_ON.load(Ordering::SeqCst);
    let vhov = hover == Zone::Mic;
    let vbg = if von {
        Some(if vhov {
            mix_rgb(t.bar_logo, (255, 255, 255), 0.80)
        } else {
            mix_rgb(t.bar_logo, (255, 255, 255), 0.88)
        })
    } else if vhov {
        Some(t.bar_hover)
    } else {
        None
    };
    if let Some(f) = vbg {
        g.round_rect(
            mlp as f32,
            btop as f32,
            mrp as f32,
            (btop + bht) as f32,
            br,
            Some(argb(f)),
            None,
        );
    }
    let vcol = if von { t.bar_logo } else { t.bar_off };
    draw_mic_icon(&g, mlp, btop, mrp, btop + bht, vcol);
}

/// 麦克风图标（自绘矢量，96 DPI 下 32×28 按钮居中）：胶囊话筒头 + U 形支架 + 竖杆底座。
fn draw_mic_icon(g: &Gfx, l: i32, t: i32, r: i32, b: i32, col: (u8, u8, u8)) {
    let cx = (l + r) as f32 / 2.0;
    let cy = (t + b) as f32 / 2.0;
    // 按按钮高度等比缩放（28 为 96 DPI 设计高度）
    let u = (b - t) as f32 / 28.0;
    let c = argb(col);
    let pen = (c, (1.9 * u).max(1.0));
    // 话筒头：竖向圆角胶囊
    let hw = 2.9 * u;
    g.round_rect(cx - hw, cy - 7.6 * u, cx + hw, cy + 1.8 * u, hw, Some(c), None);
    // U 形支架：圆心 (cx, cy + 0.4u)、半径 6.6u 的下半圆（16 段折线近似，圆头描边）
    let (ux, uy, rad) = (cx, cy + 0.4 * u, 6.6 * u);
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(17);
    for i in 0..=16 {
        let th = std::f32::consts::PI * (1.0 - i as f32 / 16.0);
        pts.push((ux + rad * th.cos(), uy + rad * th.sin()));
    }
    g.polyline(&pts, false, None, Some(pen));
    // 竖杆 + 底座横线
    let ybase = uy + rad + 2.4 * u;
    g.polyline(&[(cx, uy + rad), (cx, ybase)], false, None, Some(pen));
    g.polyline(&[(cx - 4.2 * u, ybase), (cx + 4.2 * u, ybase)], false, None, Some(pen));
}

/// 颜色线性混合（t=0 → a，t=1 → b）。
fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

/// 标点按钮图标：中文标点 = 空心句号 + 带尾逗号；英文标点 = 句点 + 逗号。
/// 逗号尾巴用填充三角形收尖，比等宽线段更像真正的标点轮廓。
fn draw_punct_icon(g: &Gfx, l: i32, t: i32, r: i32, b: i32, col: (u8, u8, u8), en: bool) {
    let cx = (l + r) as f32 / 2.0;
    let cy = (t + b) as f32 / 2.0;
    let c = argb(col);
    if !en {
        // 「。」空心环（外径 7.0 / 线宽 1.9）
        let (dx, dy) = (cx - 6.0, cy + 1.8);
        g.round_rect(dx - 3.5, dy - 3.5, dx + 3.5, dy + 3.5, 3.5, None, Some((c, 1.9)));
        // 「，」实心点 + 向左下收尖的尾巴
        let (px, py) = (cx + 5.0, cy - 1.6);
        g.round_rect(px - 2.4, py - 2.4, px + 2.4, py + 2.4, 2.4, Some(c), None);
        g.polyline(
            &[
                (px - 1.0, py + 0.8),
                (px + 1.6, py + 1.4),
                (px - 0.4, py + 6.4),
            ],
            true,
            Some(c),
            None,
        );
    } else {
        // 「.」实心小圆
        let (dx, dy) = (cx - 6.2, cy + 4.8);
        g.round_rect(dx - 2.0, dy - 2.0, dx + 2.0, dy + 2.0, 2.0, Some(c), None);
        // 「,」实心点 + 向下收尖的尾巴
        let (px, py) = (cx + 4.4, cy + 1.0);
        g.round_rect(px - 2.2, py - 2.2, px + 2.2, py + 2.2, 2.2, Some(c), None);
        g.polyline(
            &[
                (px - 1.0, py + 1.4),
                (px + 1.4, py + 1.8),
                (px - 0.8, py + 6.2),
            ],
            true,
            Some(c),
            None,
        );
    }
}

// ---------------------------------------------------------------- 定位

/// 默认位置：屏幕右下角、任务栏上方（离边 24px）。
fn default_pos(w: i32, hgt: i32) -> (i32, i32) {
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        ((sw - w - 24).max(0), (sh - hgt - 56).max(0))
    }
}

/// 把状态栏窗口显示出来（不抢焦点、重新压回置顶层）。
fn show_bar(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}

/// 首次定位：按记住的位置（或默认位置）摆好窗口；默认不显示。
/// 仅当状态栏当时已处于激活态（如服务重启时探针已上报过）才立即显示。
fn show_initial() {
    let Some(h) = hwnd() else { return };
    let w = sc(T::W);
    let hgt = sc(T::H);
    let (bx, by) = match START_POS.lock().ok().and_then(|g| *g) {
        Some((x, y)) => (x, y),
        None => default_pos(w, hgt),
    };
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        // 记住的位置可能来自分辨率更大的显示器，夹回当前屏幕内
        let bx = bx.clamp(0, (sw - w).max(0));
        let by = by.clamp(0, (sh - hgt).max(0));
        if !DWM_ROUND.with(|c| c.get()) {
            let d = sc(T::RADIUS) * 2 + 1;
            let rgn = CreateRoundRectRgn(0, 0, w + 1, hgt + 1, d, d);
            let _ = SetWindowRgn(h, Some(rgn), true);
        }
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            bx,
            by,
            w,
            hgt,
            SWP_NOACTIVATE,
        );
        let active = IME_ACTIVE.load(Ordering::SeqCst) && !USER_HIDDEN.load(Ordering::SeqCst);
        if active {
            show_bar(h);
        }
        GEO.with(|g| {
            let mut c = g.borrow_mut();
            c.shown = active;
            c.x = bx;
            c.y = by;
            c.w = w;
            c.h = hgt;
            c.rgn_w = w;
            c.rgn_h = hgt;
        });
        let _ = InvalidateRect(Some(h), None, true);
    }
}

/// 拖动窗口到 (nx, ny)：夹在屏幕内、保持置顶、不抢焦点；返回夹取后的坐标。
fn move_window(nx: i32, ny: i32) -> (i32, i32) {
    let Some(h) = hwnd() else { return (nx, ny) };
    let (w, hgt) = GEO.with(|g| {
        let c = g.borrow();
        (c.w, c.h)
    });
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let nx = nx.clamp(0, (sw - w).max(0));
        let ny = ny.clamp(0, (sh - hgt).max(0));
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), nx, ny, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE);
        GEO.with(|g| {
            let mut c = g.borrow_mut();
            c.x = nx;
            c.y = ny;
        });
        (nx, ny)
    }
}

// ---------------------------------------------------------------- 窗口过程

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_REFRESH => {
            sync_dpi(h);
            let _ = InvalidateRect(Some(h), None, false);
            LRESULT(0)
        }
        // WS_THICKFRAME 只为拿 DWM 圆角与投影；客户区铺满整窗、不响应改大小
        0x0083 => {
            // WM_NCCALCSIZE
            if wparam.0 != 0 {
                LRESULT(0)
            } else {
                DefWindowProcW(h, msg, wparam, lparam)
            }
        }
        0x0084 => LRESULT(1), // WM_NCHITTEST -> HTCLIENT
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            // 拖动中：窗口跟手，超过阈值才算「真的在拖」
            let (dragging, dx, dy, moved) = GEO.with(|g| {
                let c = g.borrow();
                (c.dragging, c.drag_dx, c.drag_dy, c.moved)
            });
            if dragging {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let raw_nx = pt.x - dx;
                let raw_ny = pt.y - dy;
                let (cur_x, cur_y) = GEO.with(|g| {
                    let c = g.borrow();
                    (c.x, c.y)
                });
                if !moved && (raw_nx - cur_x).abs() + (raw_ny - cur_y).abs() < DRAG_SLOP {
                    return LRESULT(0);
                }
                if !moved {
                    GEO.with(|g| g.borrow_mut().moved = true);
                }
                move_window(raw_nx, raw_ny);
                return LRESULT(0);
            }
            let zone = zone_at(x);
            let (changed, tracking) = GEO.with(|g| {
                let mut c = g.borrow_mut();
                let changed = c.hover != zone;
                c.hover = zone;
                (changed, c.tracking)
            });
            if !tracking {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    GEO.with(|g| g.borrow_mut().tracking = true);
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            GEO.with(|g| {
                let mut c = g.borrow_mut();
                c.tracking = false;
                c.hover = Zone::None;
            });
            let _ = InvalidateRect(Some(h), None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            // 按在任何地方都先记为潜在拖动；松手时没位移才算点击
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let (wx, wy) = GEO.with(|g| {
                let c = g.borrow();
                (c.x, c.y)
            });
            GEO.with(|g| {
                let mut c = g.borrow_mut();
                c.dragging = true;
                c.moved = false;
                c.drag_dx = pt.x - wx;
                c.drag_dy = pt.y - wy;
            });
            let _ = SetCapture(h);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            // 松手：先收掉拖动状态（鼠标可能已移出窗口，所以要在 ReleaseCapture 前判断）
            let was_drag = GEO.with(|g| {
                let mut c = g.borrow_mut();
                let d = (c.dragging, c.moved, c.x, c.y);
                c.dragging = false;
                c.moved = false;
                d
            });
            if was_drag.0 {
                let _ = ReleaseCapture();
                if was_drag.1 {
                    // 拖过了：上报新坐标落盘，不当点击处理
                    let hook = HOOK.lock().ok().and_then(|g| *g);
                    if let Some(f) = hook {
                        let _ = f(Cmd::Moved(was_drag.2, was_drag.3));
                    }
                    return LRESULT(0);
                }
            }
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let which = match zone_at(x) {
                Zone::Logo => Some(Toggle::Settings),
                Zone::Btn(0) => Some(Toggle::Ascii),
                Zone::Btn(1) => Some(Toggle::Full),
                Zone::Btn(2) => Some(Toggle::Punct),
                Zone::Btn(3) => Some(Toggle::Trad),
                Zone::Mic => Some(Toggle::Voice),
                _ => None,
            };
            if let Some(t) = which {
                let hook = HOOK.lock().ok().and_then(|g| *g);
                if let Some(f) = hook {
                    if let Some(st) = f(Cmd::Toggle(t)) {
                        if let Ok(mut g) = STATE.lock() {
                            *g = st;
                        }
                    }
                }
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            popup_menu(h, lparam);
            LRESULT(0)
        }
        // WM_SETTINGCHANGE：auto 模式下系统切深浅色时立即换肤
        0x001A => {
            if theme::refresh_auto() {
                let _ = InvalidateRect(Some(h), None, true);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint(h, dc);
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------- 对外接口

/// 注入命令回调（main 里实现：改 rime option / 配置并落盘，返回新状态）。
pub fn set_hook(f: fn(Cmd) -> Option<Status>) {
    if let Ok(mut g) = HOOK.lock() {
        *g = Some(f);
    }
}

/// 主题切换后请求重绘（bg_brush 缓存键含主题代次，会自动重建底色刷）。
/// 当前记录的 Zime 激活态（供前台为自己窗口时保持显隐不变）。
pub fn is_ime_active() -> bool {
    IME_ACTIVE.load(Ordering::SeqCst)
}

/// 按 Zime 输入法激活态自动显示 / 隐藏状态栏（激活且未被手动隐藏才显示），返回设置后是否可见。
/// 激活态来自前台窗口所在线程：切到其他输入法或非输入窗口时自动隐藏，切回 Zime 自动显示。
pub fn set_ime_active(active: bool) -> bool {
    let prev = IME_ACTIVE.swap(active, Ordering::SeqCst);
    let Some(h) = hwnd() else { return false };
    unsafe {
        let visible = IsWindowVisible(h).as_bool();
        if prev == active {
            return visible;
        }
        if active {
            if USER_HIDDEN.load(Ordering::SeqCst) {
                false
            } else {
                show_bar(h);
                true
            }
        } else {
            let _ = ShowWindow(h, SW_HIDE);
            false
        }
    }
}

/// 「显示/隐藏状态栏」热键：手动切换显隐；隐藏后切回 Zime 不自动恢复，直到再按一次热键。
/// 返回切换后是否可见。
pub fn toggle_visible() -> bool {
    let Some(h) = hwnd() else { return false };
    unsafe {
        if IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_HIDE);
            USER_HIDDEN.store(true, Ordering::SeqCst);
            false
        } else {
            show_bar(h);
            USER_HIDDEN.store(false, Ordering::SeqCst);
            true
        }
    }
}

pub fn apply_theme() {
    let v = HWND_VAL.load(Ordering::Acquire);
    if v != 0 {
        let _ = unsafe { InvalidateRect(Some(HWND(v as *mut core::ffi::c_void)), None, true) };
    }
}

/// 同步右键菜单要用的视图状态（候选竖排、每页候选数）。
pub fn set_view(vertical: bool, page: u32) {
    if let Ok(mut g) = VIEW.lock() {
        *g = (vertical, page);
    }
}

/// 语音会话开始 / 结束 → 麦克风按钮高亮状态 + 重绘（voice.rs 在 start/stop 里调用）。
pub fn set_voice(on: bool) {
    if VOICE_ON.swap(on, Ordering::SeqCst) == on {
        return;
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

/// 右键菜单项 ID（与 MSDN 建议一致：从 1 开始）。
const ID_SETTINGS: usize = 1;
const ID_ABOUT: usize = 2;
const ID_ASCII: usize = 11;
const ID_FULL: usize = 12;
const ID_PUNCT: usize = 13;
const ID_TRAD: usize = 14;
const ID_VERTICAL: usize = 21;
/// 每页候选数子菜单：ID_PAGE + n
const ID_PAGE: usize = 100;
/// 外观子菜单：跟随系统 / 浅色 / 深色
const ID_THEME_AUTO: usize = 30;
const ID_THEME_LIGHT: usize = 31;
const ID_THEME_DARK: usize = 32;
/// 可选的每页候选数档位（与设置界面一致）
const PAGES: [u32; 4] = [3, 5, 7, 9];

/// 弹出右键菜单：勾选态反映当前状态，最底部是「设置…」。
unsafe fn popup_menu(h: HWND, lparam: LPARAM) {
    let Ok(m) = CreatePopupMenu() else { return };
    // 菜单坐标是屏幕坐标，lparam 给的是客户区坐标
    let mut pt = windows::Win32::Foundation::POINT {
        x: (lparam.0 & 0xFFFF) as i16 as i32,
        y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    let _ = ClientToScreen(h, &mut pt);

    let st = status();
    let (vertical, page) = VIEW.lock().map(|g| *g).unwrap_or((false, 7));
    let flag = |on: bool| MF_STRING | if on { MF_CHECKED } else { MF_UNCHECKED };

    let _ = AppendMenuW(m, flag(!st.ascii), ID_ASCII, w!("中文输入"));
    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(m, flag(st.full), ID_FULL, w!("全角字符"));
    let _ = AppendMenuW(m, flag(!st.punct), ID_PUNCT, w!("中文标点"));
    let _ = AppendMenuW(m, flag(st.trad), ID_TRAD, w!("繁体中文"));
    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(m, flag(vertical), ID_VERTICAL, w!("候选竖向排列"));

    // 外观：三选一（当前模式打勾）
    let cur_theme = theme::mode();
    if let Ok(sub) = CreatePopupMenu() {
        for (id, mode, name) in [
            (ID_THEME_AUTO, "auto", "跟随系统"),
            (ID_THEME_LIGHT, "light", "浅色"),
            (ID_THEME_DARK, "dark", "深色"),
        ] {
            let _ = AppendMenuW(sub, flag(cur_theme == mode), id, PCWSTR(wide_nul(name).as_ptr()));
        }
        let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("外观"));
    }

    // 每页候选数：子菜单里用「•」标明当前档位（原生菜单的 radio 勾需要额外分组，这里用勾选更稳）
    if let Ok(sub) = CreatePopupMenu() {
        for n in PAGES {
            let _ = AppendMenuW(
                sub,
                flag(page == n),
                ID_PAGE + n as usize,
                PCWSTR(wide_nul(&format!("{} 个", n)).as_ptr()),
            );
        }
        let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("每页候选数"));
    }

    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(m, MF_STRING, ID_ABOUT, w!("关于 Zime"));
    let _ = AppendMenuW(m, MF_STRING, ID_SETTINGS, w!("设置…"));

    // 不先 SetForegroundWindow，菜单点到外面时不会自动消失
    let _ = SetForegroundWindow(h);
    let id = TrackPopupMenu(
        m,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        Some(0),
        h,
        None,
    );
    // MSDN 的经典收尾：点菜单外部关闭后要 PostMessage(WM_NULL)，否则菜单可能残留
    let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(m);

    let id = id.0 as usize;
    let cmd = match id {
        ID_ASCII => Some(Cmd::Toggle(Toggle::Ascii)),
        ID_FULL => Some(Cmd::Toggle(Toggle::Full)),
        ID_PUNCT => Some(Cmd::Toggle(Toggle::Punct)),
        ID_TRAD => Some(Cmd::Toggle(Toggle::Trad)),
        ID_VERTICAL => Some(Cmd::Vertical(!vertical)),
        ID_THEME_AUTO => Some(Cmd::Theme("auto")),
        ID_THEME_LIGHT => Some(Cmd::Theme("light")),
        ID_THEME_DARK => Some(Cmd::Theme("dark")),
        ID_ABOUT => Some(Cmd::About),
        ID_SETTINGS => Some(Cmd::Settings),
        _ if id > ID_PAGE => Some(Cmd::Page((id - ID_PAGE) as u32)),
        _ => None,
    };
    if let Some(c) = cmd {
        let hook = HOOK.lock().ok().and_then(|g| *g);
        if let Some(f) = hook {
            if let Some(new_st) = f(c) {
                if let Ok(mut g) = STATE.lock() {
                    *g = new_st;
                }
            }
        }
        let _ = InvalidateRect(Some(h), None, false);
    }
}

/// 启动状态栏窗口线程（初始隐藏）。
pub fn start() {
    std::thread::spawn(|| unsafe {
        gfx_init();
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name = wide_nul("ZimeStatusBar");
        let wc = WNDCLASSW {
            // 不要 CS_DROPSHADOW：系统阴影是矩形，圆角窗口会在四个角（尤其右下）留下一圈
            // 灰色方块阴影。柔和阴影改由自绘解决，这里只留干净的区域裁剪。
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let title = wide_nul("Zime 状态栏");
        let h = match CreateWindowExW(
            WINDOW_EX_STYLE(0x0000_0008 | 0x0800_0000), // TOOLWINDOW | NOACTIVATE
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(0x8000_0000 | 0x0004_0000), // WS_POPUP | WS_THICKFRAME（为了 DWM 圆角与投影）
            0,
            0,
            T::W,
            T::H,
            None,
            None,
            Some(hinst),
            None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        };
        HWND_VAL.store(h.0 as isize, Ordering::Release);
        DWM_ROUND.with(|c| c.set(round_window(h)));
        show_initial();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        PostQuitMessage(0);
    });
}

/// 更新四个开关的显示状态（由 main 在 CAND / SET 之后调用）。
pub fn update(st: Status) {
    if let Ok(mut g) = STATE.lock() {
        *g = st;
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

/// 记住的上次位置；传 None 用默认位置（右下角、任务栏上方）。
/// 必须在 `start()` 之前调用。
pub fn set_start_pos(pos: Option<(i32, i32)>) {
    if let Ok(mut g) = START_POS.lock() {
        *g = pos;
    }
}
