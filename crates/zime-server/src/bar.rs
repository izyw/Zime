//! 输入法状态栏（浮条）——素笺 SuJian 默认皮肤。
//!
//! 视觉规范（96 DPI 基准，按 DPI 缩放）：高 36、圆角 8、内边距 3；
//! 纸面底（surface）+ 1px 外描边（border）；
//! 最左侧为输入法图标（朱砂圆角方块 + 白色 Z，与托盘/设置图标同款），热区 28×28，点击左键或右键均弹出状态栏菜单；
//! 图标与文字开关组之间 1×14 分隔线（左右各留 3）；
//! 左侧四枚文字开关 30×28（圆角 8，内边距 7，字 12.5px/500）：
//! 中/英、全/半、。，/,。、简/繁；随后 1×14 分隔线（左右各留 3）；
//! 右侧三枚 30×28 线性图标按钮（16px 线性、线宽 1.7）：相机（截图，与截图热键同入口）、
//! 麦克风（语音输入会话中 = 朱砂）与齿轮（打开设置）。
//! 文字开关配色：默认组合（中文 / 半角 / 中文符号 / 简体）用深墨（ink），
//! 仅非默认状态（英文 / 全角 / 英文符号 / 繁体）用朱砂（accent）高亮。
//! 悬停 = 墨 5% 底 + 墨色字；按下 = 墨 9% 底。
//! 汉字用 DirectWrite 居中抗锯齿绘制（失败退回 GDI），图标为 GDI+ 矢量。
//!
//! 交互：位置记在自己上次拖到的地方（默认屏幕右下、任务栏上方），始终置顶；
//! 按住拖动可移动，松手后位置落盘，下次启动回到原处；
//! 左键点按钮切开关，右键弹菜单（快捷设置 + 关于 + 最底部「设置…」）。
//! 显隐跟着「输入」走：任意输入活动（CAND / FLIP / COMMIT / SEL、点击 Zime 宿主窗口的输入处、
//! 光标进入输入框等）调用 `note_input` 立即显示（手动热键隐藏的除外）；停止输入后**仍按等待时长**
//! （默认 60 秒，可在设置-常用改）保留，到点才自动隐藏，下一次输入再出现。失焦 / 切走窗口不会
//! 立即收起；只有切到别的输入法（探针 `Deactivate`）才在 200ms 后收起（`hide_soon`，期间若又有
//! 输入活动会撤销）。
//! 层级：状态栏与候选窗都是置顶窗，后置顶者在上；状态栏每次显示/拖动后都调用
//! `window::raise_topmost()` 把候选窗重新压回最上面，保证候选字不被状态栏遮住。
//! 悬停：鼠标停在 7 个按钮上约 0.4 秒后，在状态栏下方、鼠标右侧弹出系统 tooltip
//! 显示动作名（热键已启用则附「· Ctrl+Alt+A」），移出按钮/离开状态栏/点击即收起。
//! tooltip 走系统 tooltips_class32（track 模式，位置自定），依赖进程清单激活
//! Common Controls v6（见 build.rs），v5 下 TTM_ADDTOOLW 恒失败。

#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
    DrawTextW, EndPaint, FillRect, GetDC, GetMonitorInfoW, GetTextExtentPoint32W, InvalidateRect,
    MonitorFromPoint, MonitorFromWindow, ReleaseDC, SelectObject, SetBkMode, SetTextColor, SetWindowRgn,
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, HFONT, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, TOOLTIPS_CLASSW,
    TTM_ACTIVATE, TTM_ADDTOOLW, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW,
    TTS_ALWAYSTIP, TTS_NOPREFIX, TTF_ABSOLUTE, TTF_TRACK, TTTOOLINFOW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics,
    GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    HWND_TOPMOST, IDC_ARROW, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NULL, WM_PAINT, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSW, MA_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::gfx::{argb, init as gfx_init, round_window, Gfx};
use crate::theme;

/// 鼠标离开窗口（windows-rs 把它放在 UI::Controls 下，直接写字面量免得为它开 feature）。
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_APP_REFRESH: u32 = WM_APP + 11;
/// 投递给窗口线程：有输入活动（刷新最后输入时刻、确保显示、重挂自动隐藏计时）。
const WM_APP_INPUT: u32 = WM_APP + 12;
/// 投递给窗口线程：自动隐藏设置（开关 / 等待秒数）变了，重算计时。
const WM_APP_AUTOHIDE: u32 = WM_APP + 13;
/// 投递给窗口线程：短延迟收起（探针报告切走输入法；期间若又有输入活动 / 重新激活则取消）。
const WM_APP_HIDE_SOON: u32 = WM_APP + 14;
/// 切走输入法后延迟收起的毫秒数：给「失活 → 立刻又激活 / 焦点落入另一输入框」的瞬间抖动留撤销窗口。
pub const HIDE_SOON_MS: u32 = 200;
/// 拖动判定的阈值（像素）：位移没超过它就算一次普通点击。
const DRAG_SLOP: i32 = 3;
/// 悬停多久后弹出按钮提示（毫秒）：首次进入按钮要停一下才弹，扫过状态栏时不连闪。
const TIP_DELAY_MS: u32 = 380;
/// 状态栏窗口上用于悬停提示的定时器 ID（WM_TIMER 的 wparam）。
const TIP_TIMER: usize = 1;
/// 状态栏窗口上用于自动隐藏的一次性定时器 ID（WM_TIMER 的 wparam）。
const HIDE_TIMER: usize = 2;
/// 状态栏窗口上用于「切走输入法后短延迟收起」的一次性定时器 ID。
const HIDE_SOON_TIMER: usize = 3;
/// 自动隐藏等待时长的默认值（秒）与允许范围（设置界面 zime-settings 同步这份范围）。
pub const HIDE_SECS_DEFAULT: u32 = 60;
pub const HIDE_SECS_MIN: u32 = 1;
pub const HIDE_SECS_MAX: u32 = 3600;

struct T;
impl T {
    const H: i32 = 36;
    /// 仅老系统兜底区域裁剪用；Win11 由 DWM 圆角
    const RADIUS: i32 = 8;
    const PAD: i32 = 3;
    const BTN_H: i32 = 28;
    const BTN_MIN_W: i32 = 30;
    const BTN_PADX: i32 = 7;
    const BTN_RADIUS: i32 = 8;
    const BTN_GAP: i32 = 2;
    const FONT: i32 = 13;
    const FONT_W: u32 = 500;
    const ICON: i32 = 16;
    const ICON_PEN: f32 = 1.7;
    const SEP_H: i32 = 14;
    const SEP_M: i32 = 3;
    /// 最左侧输入法图标（朱砂圆角方块 + 白色 Z）：可见方块边长与点击热区宽度
    const LOGO: i32 = 20;
    const LOGO_HIT: i32 = 28;
}

/// 品牌 Z 的多边形（归一化坐标，与 tools/make_icon.py 的 Z_POLY 一致，顺时针）。
const LOGO_Z: [(f32, f32); 10] = [
    (0.245, 0.275),
    (0.755, 0.275),
    (0.755, 0.410),
    (0.435, 0.590),
    (0.755, 0.590),
    (0.755, 0.725),
    (0.245, 0.725),
    (0.245, 0.590),
    (0.565, 0.410),
    (0.245, 0.410),
];

// 配色统一来自 theme token（素笺：纸面 + 墨 + 朱砂；见 theme.rs）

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
    /// 麦克风按钮：点击开始 / 结束语音输入（不是引擎开关，状态由 voice.rs 经 `set_voice` 同步）
    Voice,
    /// 相机按钮：点击进入截图（与截图热键同一入口，不是开关）
    Shot,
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
    /// 有新的 Zime 版本可用（后台检查发现后菜单顶部提示，点击打开设置）
    Update,
    /// 切换主题模式（auto / light / dark），main 负责落盘并通知两扇窗重绘
    Theme(&'static str),
}

/// 状态栏里的按钮种类（按视觉顺序）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    Ascii,
    Full,
    Punct,
    Trad,
    Shot,
    Voice,
    Settings,
    /// 紧凑模式收起态的「⋯」展开入口（点击/悬停展开全部按钮）
    More,
}

/// 状态栏按钮定制：位掩码决定显示哪些按钮（默认全部显示）。
/// 位值：ascii=1 full=2 punct=4 trad=8 shot=16 voice=32 settings=64。
pub const SHOW_ITEMS: [(&str, u32); 7] = [
    ("ascii", 1),
    ("full", 2),
    ("punct", 4),
    ("trad", 8),
    ("shot", 16),
    ("voice", 32),
    ("settings", 64),
];
const SHOW_ALL: u32 = 127;
static SHOW: Mutex<u32> = Mutex::new(SHOW_ALL);
/// 状态栏紧凑模式（默认开）：平时只显示图标 + 中/英 + ⋯，鼠标悬停展开全部按钮。
static COMPACT: AtomicBool = AtomicBool::new(true);
/// 当前是否已悬停展开（仅紧凑模式下有意义）。
static EXPANDED: AtomicBool = AtomicBool::new(false);

/// 设置紧凑模式（设置页/配置读取时调用）；窗口线程下一拍按新状态重排。
pub fn set_compact(on: bool) {
    let changed = COMPACT.swap(on, Ordering::SeqCst) != on;
    EXPANDED.store(false, Ordering::SeqCst);
    if changed {
        if let Some(h) = hwnd() {
            unsafe {
                let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// 解析按钮显示清单：空串 / `all` = 全部；未知记号忽略；结果至少保留一个按钮。
/// 返回按固定顺序拼好的规范写法（配置与 CONF 用同一口径）。
pub fn canon_show(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("all") {
        return SHOW_ITEMS.iter().map(|x| x.0).collect::<Vec<_>>().join(",");
    }
    let mut mask = 0u32;
    for tok in t.split(|c| c == ',' || c == ' ' || c == '+') {
        let tok = tok.trim().to_ascii_lowercase();
        if let Some((_, bit)) = SHOW_ITEMS.iter().find(|(id, _)| *id == tok) {
            mask |= *bit;
        }
    }
    if mask == 0 {
        mask = SHOW_ALL;
    }
    SHOW_ITEMS.iter().filter(|(_, b)| mask & *b != 0).map(|x| x.0).collect::<Vec<_>>().join(",")
}

/// 严格解析（协议 SET 用）：含未知记号或解析后一个按钮都没有 → None。
pub fn parse_show(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("all") {
        return Some(canon_show(t));
    }
    let mut mask = 0u32;
    for tok in t.split(',') {
        let tok = tok.trim().to_ascii_lowercase();
        let (_, bit) = SHOW_ITEMS.iter().find(|(id, _)| *id == tok)?;
        mask |= *bit;
    }
    if mask == 0 {
        return None;
    }
    Some(SHOW_ITEMS.iter().filter(|(_, b)| mask & *b != 0).map(|x| x.0).collect::<Vec<_>>().join(","))
}

fn show_mask() -> u32 {
    SHOW.lock().map(|g| *g).unwrap_or(SHOW_ALL)
}

/// 设置状态栏显示哪些按钮（规范清单见 `canon_show`）；窗口线程下一拍按新宽度重新排版。
pub fn set_buttons(s: &str) {
    let canon = canon_show(s);
    let mask = SHOW_ITEMS
        .iter()
        .filter(|(id, _)| canon.split(',').any(|x| x == *id))
        .fold(0u32, |a, (_, b)| a | *b);
    if let Ok(mut g) = SHOW.lock() {
        if *g != mask {
            *g = mask;
            if let Some(h) = hwnd() {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

fn btn_shown(b: Btn) -> bool {
    let bit = match b {
        Btn::Ascii => 1,
        Btn::Full => 2,
        Btn::Punct => 4,
        Btn::Trad => 8,
        Btn::Shot => 16,
        Btn::Voice => 32,
        Btn::Settings => 64,
        Btn::More => 0,
    };
    show_mask() & bit != 0
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Zone {
    /// 最左侧输入法图标：左键 / 右键都弹出状态栏右键菜单
    Logo,
    Btn(usize),
    #[default]
    None,
}

/// 一次布局的产物：窗口尺寸 + 每枚按钮的矩形 + 分隔线。
#[derive(Clone, Default)]
struct BarLayout {
    w: i32,
    h: i32,
    logo: RECT,
    sep_logo: RECT,
    btns: Vec<(Btn, RECT)>,
    sep: RECT,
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

/// 文字按钮是否处于非默认状态（英文 / 全角 / 英文标点 / 繁体）——决定朱砂还是深墨。
fn is_on(i: usize, st: &Status) -> bool {
    match i {
        0 => st.ascii,
        1 => st.full,
        2 => st.punct,
        _ => st.trad,
    }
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
/// Zime 当前是否处于激活态（前台应用正在用本输入法的输入上下文）；由 `set_ime_active` 更新。
/// 只用于判断「前台是否在用 Zime」：非激活→激活显示状态栏并重置计时（光标在输入处即出现）；
/// 激活→非激活不收起状态栏（仍按等待时长到点隐藏，切走输入法由 `hide_soon` 单独处理）。
static IME_ACTIVE: AtomicBool = AtomicBool::new(false);
/// 用户用「显示/隐藏状态栏」热键手动隐藏后置真：切回 Zime / 继续输入不自动恢复显示，直到再按一次热键。
static USER_HIDDEN: AtomicBool = AtomicBool::new(false);
/// 停止输入后是否自动隐藏状态栏（默认开）；由 `set_auto_hide` 更新。
static AUTO_HIDE: AtomicBool = AtomicBool::new(true);
/// 前台是全屏应用（游戏 / 全屏视频 / 演示）时是否暂不显示状态栏（默认开）；由 `set_hide_fullscreen` 更新。
static HIDE_FULLSCREEN: AtomicBool = AtomicBool::new(true);
/// 停止输入后等待多少秒自动隐藏（默认 60）；由 `set_auto_hide` 更新。
static HIDE_SECS: AtomicU64 = AtomicU64::new(HIDE_SECS_DEFAULT as u64);
/// 最近一次输入活动（或手动显示状态栏）的时刻；自动隐藏从这一刻起算。
static LAST_INPUT: Mutex<Option<Instant>> = Mutex::new(None);
/// 自动隐藏定时器是否正挂在这个窗口上（仅窗口线程改；`note_input` 快速路径读取）。
static HIDE_TIMER_ARMED: AtomicBool = AtomicBool::new(false);
/// 「切走输入法短延迟收起」定时器是否正挂着（同上）。
static HIDE_SOON_ARMED: AtomicBool = AtomicBool::new(false);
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
    /// 按下中的按钮（按下态底色）
    pressed: Zone,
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
        let b = unsafe { CreateSolidBrush(rgb(theme::cur().surface)) };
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

fn tw(hdc: HDC, f: HFONT, s: &str) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe {
        let old = SelectObject(hdc, f.into());
        let _ = GetTextExtentPoint32W(hdc, &w, &mut size);
        SelectObject(hdc, old);
    }
    size.cx
}

// ---------------------------------------------------------------- 布局

/// 文字按钮宽：取两种文案里较宽的 + 左右内边距，最小 30（宽度与状态无关，状态切换不抖）。
fn btn_width(hdc: HDC, f: HFONT, a: &str, b: &str) -> i32 {
    let w = tw(hdc, f, a).max(tw(hdc, f, b));
    (w + sc(T::BTN_PADX) * 2 + sc(2)).max(sc(T::BTN_MIN_W))
}

fn compute_bar(hdc: HDC, _st: &Status) -> BarLayout {
    let hgt = sc(T::H);
    let bh = sc(T::BTN_H);
    let btop = (hgt - bh) / 2;
    let cy = hgt / 2;
    let gap = sc(T::BTN_GAP);
    let pad = sc(T::PAD);
    let f = font(T::FONT, T::FONT_W);
    let mut x = pad;
    let mut btns: Vec<(Btn, RECT)> = Vec::with_capacity(7);

    // 最左侧：输入法图标（朱砂圆角方块 + 白色 Z），点击弹状态栏右键菜单
    let lw = sc(T::LOGO_HIT).max(sc(T::LOGO));
    let logo = RECT {
        left: x,
        top: btop,
        right: x + lw,
        bottom: btop + bh,
    };
    x += lw + gap;
    if COMPACT.load(Ordering::SeqCst) && !EXPANDED.load(Ordering::SeqCst) {
        // 紧凑收起态：图标 + 中/英 + >；只有指向 > 才展开，其余按钮展开后显示。
        let mut btns: Vec<(Btn, RECT)> = Vec::new();
        let aw = btn_width(hdc, f, "中", "英");
        btns.push((
            Btn::Ascii,
            RECT { left: x, top: btop, right: x + aw, bottom: btop + bh },
        ));
        x += aw + gap;
        let mw = sc(14);
        btns.push((
            Btn::More,
            RECT { left: x, top: btop, right: x + mw, bottom: btop + bh },
        ));
        x += mw;
        return BarLayout {
            w: (x + pad).max(pad * 2 + 1),
            h: hgt,
            logo,
            sep_logo: RECT::default(),
            btns,
            sep: RECT::default(),
        };
    }
    // 图标与文字开关组之间的分隔线
    let sl = x + sc(T::SEP_M);
    let sep_logo = RECT {
        left: sl,
        top: cy - sc(T::SEP_H) / 2,
        right: sl + 1,
        bottom: cy - sc(T::SEP_H) / 2 + sc(T::SEP_H),
    };
    x = sl + 1 + gap + sc(T::SEP_M);

    let text_btns = [
        (Btn::Ascii, btn_width(hdc, f, "中", "英")),
        (Btn::Full, btn_width(hdc, f, "全", "半")),
        (Btn::Punct, btn_width(hdc, f, "。，", ",.")),
        (Btn::Trad, btn_width(hdc, f, "繁", "简")),
    ];
    let icon_btns = [Btn::Shot, Btn::Voice, Btn::Settings];
    let has_text = text_btns.iter().any(|(b, _)| btn_shown(*b));
    let has_icon = icon_btns.iter().any(|b| btn_shown(*b));
    for (b, w) in text_btns {
        if !btn_shown(b) {
            continue;
        }
        btns.push((
            b,
            RECT {
                left: x,
                top: btop,
                right: x + w,
                bottom: btop + bh,
            },
        ));
        x += w + gap;
    }

    // 分隔线：1×14，左右各留 3（外加 flex gap 2）；某一组按钮全被隐藏时不画分隔线
    let mut sep = RECT::default();
    let sep_l = x + sc(T::SEP_M);
    let sh = sc(T::SEP_H);
    if has_text && has_icon {
        sep = RECT {
            left: sep_l,
            top: cy - sh / 2,
            right: sep_l + 1,
            bottom: cy - sh / 2 + sh,
        };
        x = sep_l + 1 + gap + sc(T::SEP_M);
    }

    let w_icon = (sc(T::ICON) + sc(T::BTN_PADX) * 2).max(sc(T::BTN_MIN_W));
    for b in icon_btns {
        if !btn_shown(b) {
            continue;
        }
        btns.push((
            b,
            RECT {
                left: x,
                top: btop,
                right: x + w_icon,
                bottom: btop + bh,
            },
        ));
        x += w_icon + gap;
    }
    // 紧凑模式展开态仍保留最右侧的 >，展开/收起时它的屏幕位置不动，像从箭头处向外拉开。
    if COMPACT.load(Ordering::SeqCst) {
        let mw = sc(14);
        btns.push((
            Btn::More,
            RECT { left: x, top: btop, right: x + mw, bottom: btop + bh },
        ));
        x += mw + gap;
    }
    BarLayout {
        w: (x - gap + pad).max(pad * 2 + 1),
        h: hgt,
        logo,
        sep_logo,
        btns,
        sep,
    }
}

fn layout_now() -> BarLayout {
    let st = status();
    match hwnd() {
        Some(h) => unsafe {
            let dc = GetDC(Some(h));
            let l = compute_bar(dc, &st);
            ReleaseDC(Some(h), dc);
            l
        },
        None => BarLayout::default(),
    }
}

fn zone_at(x: i32) -> Zone {
    let l = layout_now();
    if x >= l.logo.left && x < l.logo.right {
        return Zone::Logo;
    }
    for (i, (_, r)) in l.btns.iter().enumerate() {
        if x >= r.left && x < r.right {
            return Zone::Btn(i);
        }
    }
    Zone::None
}

// ---------------------------------------------------------------- 绘制

unsafe fn paint(h: HWND, dc: HDC) {
    let st = status();
    let mut rc = RECT::default();
    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut rc);
    let hgt = rc.bottom.max(sc(T::H));
    let (hover, pressed) = GEO.with(|g| {
        let c = g.borrow();
        (c.hover, c.pressed)
    });

    let b = bg_brush();
    FillRect(dc, &rc, b);
    SetBkMode(dc, TRANSPARENT);
    let Some(g) = Gfx::new(dc) else { return };
    let t = theme::cur();
    let l = compute_bar(dc, &st);
    let ww = rc.right.max(l.w);

    // 纸面外描边（1px，圆角 8）
    g.round_rect(
        0.5,
        0.5,
        ww as f32 - 0.5,
        hgt as f32 - 0.5,
        sc(T::RADIUS) as f32,
        None,
        Some((argb(t.border), 1.0)),
    );

    // 分隔线（某一组按钮全隐藏时不画）
    if l.sep_logo.right > l.sep_logo.left {
        g.round_rect(
            l.sep_logo.left as f32,
            l.sep_logo.top as f32,
            l.sep_logo.right as f32,
            l.sep_logo.bottom as f32,
            0.0,
            Some(argb(t.line)),
            None,
        );
    }
    if l.sep.right > l.sep.left {
        g.round_rect(
            l.sep.left as f32,
            l.sep.top as f32,
            l.sep.right as f32,
            l.sep.bottom as f32,
            0.0,
            Some(argb(t.line)),
            None,
        );
    }

    let br = sc(T::BTN_RADIUS) as f32;
    // 最左侧输入法图标：悬停 / 按下给底色反馈，图形为朱砂圆角方块 + 白色 Z
    if hover == Zone::Logo || pressed == Zone::Logo {
        g.round_rect(
            l.logo.left as f32,
            l.logo.top as f32,
            l.logo.right as f32,
            l.logo.bottom as f32,
            br,
            Some(argb(if pressed == Zone::Logo { t.press } else { t.hover })),
            None,
        );
    }
    draw_logo_box(&g, &l.logo, t.accent);
    if UPDATE_NEW.load(Ordering::SeqCst) {
        // 新版本提示：图标右上角白环 + 朱砂小圆点（与图标同色系，靠白环分隔辨识）
        let size = sc(T::LOGO) as f32;
        let cx = (l.logo.left + l.logo.right) as f32 / 2.0;
        let cy = (l.logo.top + l.logo.bottom) as f32 / 2.0;
        let (px, py) = (cx + size * 0.5 - 1.0, cy - size * 0.5 + 1.0);
        let rd = (size * 0.2).max(3.0);
        let ring = 1.5;
        g.round_rect(
            px - rd - ring,
            py - rd - ring,
            px + rd + ring,
            py + rd + ring,
            rd + ring,
            Some(argb(t.surface)),
            None,
        );
        g.round_rect(px - rd, py - rd, px + rd, py + rd, rd, Some(argb(t.accent)), None);
    }
    let fpx = sc(T::FONT);
    let von = VOICE_ON.load(Ordering::SeqCst);
    for (i, (b, r)) in l.btns.iter().enumerate() {
        let hov = hover == Zone::Btn(i);
        let pr = pressed == Zone::Btn(i);
        // 悬停 / 按下底（墨 5% / 墨 9%）
        if hov || pr {
            g.round_rect(
                r.left as f32,
                r.top as f32,
                r.right as f32,
                r.bottom as f32,
                br,
                Some(argb(if pr { t.press } else { t.hover })),
                None,
            );
        }
        let on = match b {
            Btn::Ascii => is_on(0, &st),
            Btn::Full => is_on(1, &st),
            Btn::Punct => is_on(2, &st),
            Btn::Trad => is_on(3, &st),
            Btn::Shot => false,
            Btn::Voice => von,
            Btn::Settings => false,
            Btn::More => false,
        };
        // 文字开关：默认组合（中文/半角/中文标点/简体）用深墨字，非默认状态（英文/全角/
        // 英文标点/繁体）才用朱砂红；右侧图标按钮保持「激活朱砂、悬停/按下深墨、常态次墨」
        let state_btn = matches!(b, Btn::Ascii | Btn::Full | Btn::Punct | Btn::Trad);
        let col = if on {
            t.accent
        } else if state_btn || hov || pr {
            t.ink
        } else {
            t.ink2
        };
        match b {
            Btn::Ascii | Btn::Full | Btn::Punct | Btn::Trad | Btn::More => {
                let idx = match b {
                    Btn::Ascii => 0,
                    Btn::Full => 1,
                    Btn::Punct => 2,
                    Btn::Trad => 3,
                    Btn::More => 4,
                    _ => 0,
                };
                let txt = if matches!(b, Btn::More) { ">" } else { label(idx, &st) };
                let mut tr = *r;
                // 汉字 / 标点用 DirectWrite 居中抗锯齿绘制；失败退回 GDI
                if !crate::emojitext::draw_center(dc, txt, tr, fpx, T::FONT_W, col) {
                    SetTextColor(dc, rgb(col));
                    let mut buf: Vec<u16> = txt.encode_utf16().collect();
                    let f = font(T::FONT, T::FONT_W);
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
            Btn::Shot => draw_shot_icon(&g, r, col),
            Btn::Voice => draw_mic_icon(&g, r, col),
            Btn::Settings => draw_gear_icon(&g, r, col),
        }
    }
}

/// 最左侧输入法图标：在热区中心画朱砂圆角方块 + 白色 Z（与托盘图标同形）。
fn draw_logo_box(g: &Gfx, r: &RECT, accent: (u8, u8, u8)) {
    let size = sc(T::LOGO) as f32;
    if size <= 1.0 {
        return;
    }
    let cx = (r.left + r.right) as f32 / 2.0;
    let cy = (r.top + r.bottom) as f32 / 2.0;
    let (l, t) = (cx - size / 2.0, cy - size / 2.0);
    g.round_rect(
        l,
        t,
        l + size,
        t + size,
        size * 0.235,
        Some(argb(accent)),
        None,
    );
    let pts: Vec<(f32, f32)> = LOGO_Z
        .iter()
        .map(|&(x, y)| (l + x * size, t + y * size))
        .collect();
    g.polyline(&pts, true, Some(argb((255, 255, 255))), None);
}

/// 16px 网格线性图标统一缩放：按钮中心 (cx, cy) 为原点，`u` = 图标 1px。
fn icon_unit(r: &RECT) -> (f32, f32, f32) {
    let cx = (r.left + r.right) as f32 / 2.0;
    let cy = (r.top + r.bottom) as f32 / 2.0;
    let u = sc(T::ICON) as f32 / 16.0;
    (cx, cy, u)
}

/// 麦克风图标（16px 线性，线宽 1.7）：胶囊话筒头 + U 形支架 + 竖杆底座。
fn draw_mic_icon(g: &Gfx, r: &RECT, col: (u8, u8, u8)) {
    let (cx, cy, u) = icon_unit(r);
    let c = argb(col);
    let pen = (T::ICON_PEN * u).max(1.0);
    // 话筒头：竖向圆角胶囊（实心）
    let hw = 2.2 * u;
    g.round_rect(cx - hw, cy - 6.2 * u, cx + hw, cy + 1.6 * u, hw, Some(c), None);
    // U 形支架：圆心 (cx, cy - 0.2u)、半径 5u 的下半圆（12 段折线近似，圆头描边）
    let (ux, uy, rad) = (cx, cy - 0.2 * u, 5.0 * u);
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(13);
    for i in 0..=12 {
        let th = std::f32::consts::PI * (1.0 - i as f32 / 12.0);
        pts.push((ux + rad * th.cos(), uy + rad * th.sin()));
    }
    g.polyline(&pts, false, None, Some((c, pen)));
    // 竖杆 + 底座横线
    g.polyline(&[(cx, uy + rad), (cx, cy + 6.3 * u)], false, None, Some((c, pen)));
    g.polyline(
        &[(cx - 3.2 * u, cy + 6.3 * u), (cx + 3.2 * u, cy + 6.3 * u)],
        false,
        None,
        Some((c, pen)),
    );
}

/// 相机图标（16px 线性，线宽 1.7）：圆角机身 + 顶部取景凸起 + 镜头圆环。
fn draw_shot_icon(g: &Gfx, r: &RECT, col: (u8, u8, u8)) {
    let (cx, cy, u) = icon_unit(r);
    let c = argb(col);
    let pen = (T::ICON_PEN * u).max(1.0);
    g.round_rect(
        cx - 6.4 * u,
        cy - 4.0 * u,
        cx + 6.4 * u,
        cy + 5.6 * u,
        1.8 * u,
        None,
        Some((c, pen)),
    );
    g.polyline(
        &[
            (cx - 2.6 * u, cy - 4.0 * u),
            (cx - 1.9 * u, cy - 5.9 * u),
            (cx + 1.9 * u, cy - 5.9 * u),
            (cx + 2.6 * u, cy - 4.0 * u),
        ],
        false,
        None,
        Some((c, pen)),
    );
    let lr = 2.7 * u;
    g.round_rect(
        cx - lr,
        cy + 0.8 * u - lr,
        cx + lr,
        cy + 0.8 * u + lr,
        lr,
        None,
        Some((c, pen)),
    );
}

/// 齿轮图标（16px 线性，线宽 1.7）：外环 + 8 枚齿 + 中心轴点。
fn draw_gear_icon(g: &Gfx, r: &RECT, col: (u8, u8, u8)) {
    let (cx, cy, u) = icon_unit(r);
    let c = argb(col);
    let pen = (T::ICON_PEN * u).max(1.0);
    // 外环
    let rr = 4.1 * u;
    g.round_rect(cx - rr, cy - rr, cx + rr, cy + rr, rr, None, Some((c, pen)));
    // 中心轴点
    let dr = 1.15 * u;
    g.round_rect(cx - dr, cy - dr, cx + dr, cy + dr, dr, Some(c), None);
    // 8 枚齿：从 r=4.7 到 r=6.6 的短径向线（圆头）
    for k in 0..8 {
        let th = std::f32::consts::PI * 2.0 * k as f32 / 8.0;
        let (c0, s0) = (th.cos(), th.sin());
        g.polyline(
            &[
                (cx + 4.7 * u * c0, cy + 4.7 * u * s0),
                (cx + 6.6 * u * c0, cy + 6.6 * u * s0),
            ],
            false,
            None,
            Some((c, pen)),
        );
    }
}

// ---------------------------------------------------------------- 定位

/// 默认位置：屏幕右下角、任务栏上方（离边 24px）。
/// 点 (x, y) 所在显示器的工作区（rcWork，已扣掉任务栏）；取不到退回主屏整屏。
fn work_area_at(x: i32, y: i32) -> RECT {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            return mi.rcWork;
        }
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        }
    }
}

/// 把矩形左上角夹进工作区 (l,t,r,b) 的纯函数（多屏混合 DPI 下坐标均为物理像素）。
fn clamp_to_area(
    x: i32,
    y: i32,
    w: i32,
    hgt: i32,
    (l, t, r, b): (i32, i32, i32, i32),
) -> (i32, i32) {
    (x.clamp(l, (r - w).max(l)), y.clamp(t, (b - hgt).max(t)))
}

/// 把矩形左上角夹进以 (px, py) 所在显示器的工作区（多屏时按所在屏夹取，不再只看主屏）。
fn clamp_in_work(x: i32, y: i32, w: i32, hgt: i32, px: i32, py: i32) -> (i32, i32) {
    let wa = work_area_at(px, py);
    clamp_to_area(x, y, w, hgt, (wa.left, wa.top, wa.right, wa.bottom))
}

/// 默认位置：光标所在显示器的工作区右下角、任务栏上方（与旧版主屏公式同构）。
fn default_pos(w: i32, hgt: i32) -> (i32, i32) {
    let (cx, cy) = unsafe {
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_ok() { (p.x, p.y) } else { (0, 0) }
    };
    let wa = work_area_at(cx, cy);
    ((wa.right - w - 24).max(wa.left), (wa.bottom - hgt - 56).max(wa.top))
}

/// 窗口外框是否恰好铺满整块显示器（全屏应用判定，四边各留 2px 容差）：游戏全屏、全屏视频、演示模式都会命中。
/// 注意不能用「覆盖」判定：Win10+ 普通最大化窗口的窗口矩形因不可见边框会比显示器大一圈（左右上下各 8px），
/// 用覆盖会把它误判成全屏，导致最大化窗口前状态栏永远不显示。
fn rect_fills_monitor(win: (i32, i32, i32, i32), mon: (i32, i32, i32, i32)) -> bool {
    let (l, t, r, b) = win;
    let (ml, mt, mr, mb) = mon;
    (l - ml).abs() <= 2 && (t - mt).abs() <= 2 && (r - mr).abs() <= 2 && (b - mb).abs() <= 2
}

/// 前台窗口是否为全屏应用（且开启了「全屏时暂不显示状态栏」）。
/// 状态栏 / 候选窗从不抢前台；桌面与任务栏不会铺满整块显示器，不会被误判；最大化窗口（IsZoomed）显式排除。
fn foreground_is_fullscreen() -> bool {
    if !HIDE_FULLSCREEN.load(Ordering::SeqCst) {
        return false;
    }
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || IsIconic(fg).as_bool() || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        if IsZoomed(fg).as_bool() {
            return false;
        }
        if let Some(h) = hwnd() {
            if fg == h {
                return false;
            }
        }
        let mut wr = RECT::default();
        if GetWindowRect(fg, &mut wr).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        rect_fills_monitor(
            (wr.left, wr.top, wr.right, wr.bottom),
            (mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right, mi.rcMonitor.bottom),
        )
    }
}

/// 把状态栏窗口显示出来（不抢焦点、重新压回置顶层）。
/// 状态栏每次置顶都会跑到候选窗之上（同为置顶窗，后置顶者在上），所以置顶完立即把候选窗
/// 重新提到最上面（候选窗不可见时该调用为空操作）。
fn show_bar(h: HWND) {
    GEO.with(|g| g.borrow_mut().shown = true);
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
    crate::window::raise_topmost();
}

/// 窗口线程内：记录一次输入活动——刷新最后输入时刻、确保可见（手动隐藏除外）、重挂自动隐藏定时器。
/// 任何新的输入活动都撤销挂起的「切走输入法短延迟收起」。
/// 前台是全屏应用（游戏 / 全屏视频）时暂不显示状态栏，避免压在画面上。
unsafe fn touch_input(h: HWND) {
    let _ = KillTimer(Some(h), HIDE_SOON_TIMER);
    HIDE_SOON_ARMED.store(false, Ordering::SeqCst);
    if let Ok(mut g) = LAST_INPUT.lock() {
        *g = Some(Instant::now());
    }
    if !USER_HIDDEN.load(Ordering::SeqCst) {
        if foreground_is_fullscreen() {
            if IsWindowVisible(h).as_bool() {
                tip_hide(h);
                GEO.with(|g| g.borrow_mut().shown = false);
                let _ = ShowWindow(h, SW_HIDE);
            }
        } else {
            show_bar(h);
        }
    }
    arm_hide_timer(h);
}

/// 窗口线程内：按「最后输入时刻 + 等待时长」重挂一次性自动隐藏定时器。
/// 关闭自动隐藏、被手动隐藏、或尚无输入记录时不挂；剩余时间取整到毫秒、最小 1ms。
unsafe fn arm_hide_timer(h: HWND) {
    let _ = KillTimer(Some(h), HIDE_TIMER);
    HIDE_TIMER_ARMED.store(false, Ordering::SeqCst);
    // 语音会话进行中保持显示（麦克风高亮），等会话结束再按等待时长计时
    if !AUTO_HIDE.load(Ordering::SeqCst)
        || USER_HIDDEN.load(Ordering::SeqCst)
        || VOICE_ON.load(Ordering::SeqCst)
    {
        return;
    }
    let Some(last) = LAST_INPUT.lock().ok().and_then(|g| *g) else {
        return;
    };
    let need_ms = HIDE_SECS.load(Ordering::SeqCst).saturating_mul(1000);
    let elapsed_ms = last.elapsed().as_millis().min(u64::MAX as u128) as u64;
    let remain = need_ms.saturating_sub(elapsed_ms).max(1).min(u32::MAX as u64) as u32;
    let _ = SetTimer(Some(h), HIDE_TIMER, remain, None);
    HIDE_TIMER_ARMED.store(true, Ordering::SeqCst);
}

/// 窗口线程内：自动隐藏定时器到期。鼠标正悬停 / 按下 / 拖动状态栏时先不收起（0.8 秒后再看），
/// 确实已超过等待时长才隐藏；期间有新输入会重挂计时，这里按最后输入时刻再确认一次。
unsafe fn on_hide_timer(h: HWND) {
    let _ = KillTimer(Some(h), HIDE_TIMER);
    HIDE_TIMER_ARMED.store(false, Ordering::SeqCst);
    if !AUTO_HIDE.load(Ordering::SeqCst)
        || USER_HIDDEN.load(Ordering::SeqCst)
        || VOICE_ON.load(Ordering::SeqCst)
    {
        return;
    }
    let busy = GEO.with(|g| {
        let c = g.borrow();
        c.hover != Zone::None || c.pressed != Zone::None || c.dragging
    });
    if busy {
        let _ = SetTimer(Some(h), HIDE_TIMER, 800, None);
        HIDE_TIMER_ARMED.store(true, Ordering::SeqCst);
        return;
    }
    let Some(last) = LAST_INPUT.lock().ok().and_then(|g| *g) else {
        return;
    };
    let need_ms = HIDE_SECS.load(Ordering::SeqCst).saturating_mul(1000);
    if last.elapsed().as_millis().min(u64::MAX as u128) as u64 >= need_ms {
        tip_hide(h);
        GEO.with(|g| g.borrow_mut().shown = false);
        let _ = ShowWindow(h, SW_HIDE);
    } else {
        arm_hide_timer(h);
    }
}

/// 首次定位：按记住的位置（或默认位置）摆好窗口；初始不显示——
/// 状态栏只在有输入时出现（见 `note_input`），停止输入后按等待时长自动隐藏。
fn show_initial() {
    let Some(h) = hwnd() else { return };
    let l = layout_now();
    let w = l.w.max(1);
    let hgt = l.h.max(1);
    unsafe {
        let (bx, by) = match START_POS.lock().ok().and_then(|g| *g) {
            Some((x, y)) => {
                // 记住的位置可能来自已断开 / 分辨率更大的显示器：按该位置最近的显示器工作区夹回
                clamp_in_work(x, y, w, hgt, x + w / 2, y + hgt / 2)
            }
            None => default_pos(w, hgt),
        };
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
        // 初始不显示：状态栏只在有输入时出现（note_input），停止输入后自动隐藏
        GEO.with(|g| {
            let mut c = g.borrow_mut();
            c.shown = false;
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
        // 拖动中按光标所在显示器的工作区夹取：可跨屏拖动，不越出当前屏工作区
        let mut cp = POINT::default();
        let _ = GetCursorPos(&mut cp);
        let (nx, ny) = clamp_in_work(nx, ny, w, hgt, cp.x, cp.y);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), nx, ny, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE);
        GEO.with(|g| {
            let mut c = g.borrow_mut();
            c.x = nx;
            c.y = ny;
        });
        crate::window::raise_topmost();
        (nx, ny)
    }
}

// ---------------------------------------------------------------- 窗口过程

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_REFRESH => {
            sync_dpi(h);
            // 主题 / 按钮定制变化后按新宽度重新排版：保持底边与右边缘位置不跳出工作区
            let l = layout_now();
            if l.w > 0 {
                GEO.with(|g| {
                    let mut c = g.borrow_mut();
                    let (nx, ny) = if c.shown {
                        clamp_in_work(c.x + c.w - l.w, c.y + c.h - l.h, l.w, l.h, c.x, c.y)
                    } else {
                        (c.x, c.y)
                    };
                    c.x = nx;
                    c.y = ny;
                    c.w = l.w;
                    c.h = l.h;
                    if c.shown {
                        let _ = SetWindowPos(
                            h,
                            Some(HWND_TOPMOST),
                            nx,
                            ny,
                            l.w,
                            l.h,
                            SWP_NOACTIVATE,
                        );
                    }
                });
            }
            let _ = InvalidateRect(Some(h), None, false);
            LRESULT(0)
        }
        // 有输入活动：刷新最后输入时刻、确保显示（手动隐藏除外）、重挂自动隐藏定时器
        WM_APP_INPUT => {
            touch_input(h);
            LRESULT(0)
        }
        // 自动隐藏 / 全屏避让设置变了：全屏中先收起；开着自动隐藏就按新等待时长重算，关掉就撤掉定时器
        WM_APP_AUTOHIDE => {
            if foreground_is_fullscreen()
                && IsWindowVisible(h).as_bool()
                && !USER_HIDDEN.load(Ordering::SeqCst)
            {
                tip_hide(h);
                GEO.with(|g| g.borrow_mut().shown = false);
                let _ = ShowWindow(h, SW_HIDE);
                let _ = KillTimer(Some(h), HIDE_TIMER);
                HIDE_TIMER_ARMED.store(false, Ordering::SeqCst);
            } else if AUTO_HIDE.load(Ordering::SeqCst)
                && IsWindowVisible(h).as_bool()
                && !USER_HIDDEN.load(Ordering::SeqCst)
            {
                arm_hide_timer(h);
            } else {
                let _ = KillTimer(Some(h), HIDE_TIMER);
                HIDE_TIMER_ARMED.store(false, Ordering::SeqCst);
            }
            LRESULT(0)
        }
        // 切走输入法：短延迟后收起；期间若收到新的输入活动（touch_input）会撤销
        WM_APP_HIDE_SOON => {
            let _ = KillTimer(Some(h), HIDE_SOON_TIMER);
            HIDE_SOON_ARMED.store(false, Ordering::SeqCst);
            if !USER_HIDDEN.load(Ordering::SeqCst) && IsWindowVisible(h).as_bool() {
                let _ = SetTimer(Some(h), HIDE_SOON_TIMER, HIDE_SOON_MS, None);
                HIDE_SOON_ARMED.store(true, Ordering::SeqCst);
            }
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
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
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
            if COMPACT.load(Ordering::SeqCst) && !EXPANDED.load(Ordering::SeqCst) {
                let over_more = match zone {
                    Zone::Btn(i) => layout_now()
                        .btns
                        .get(i)
                        .map(|(b, _)| matches!(b, Btn::More))
                        .unwrap_or(false),
                    _ => false,
                };
                if over_more {
                    EXPANDED.store(true, Ordering::SeqCst);
                    let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
                }
            }
            let (changed, tracking) = GEO.with(|g| {
                let mut c = g.borrow_mut();
                let mut changed = c.hover != zone;
                c.hover = zone;
                // 按住后移出原按钮：取消按下态
                if c.pressed != Zone::None && c.pressed != zone {
                    c.pressed = Zone::None;
                    changed = true;
                }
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
            tip_sync(h, x, y, zone);
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            GEO.with(|g| {
                let mut c = g.borrow_mut();
                c.tracking = false;
                c.hover = Zone::None;
                c.pressed = Zone::None;
            });
            if COMPACT.load(Ordering::SeqCst) && EXPANDED.swap(false, Ordering::SeqCst) {
                let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
            }
            tip_hide(h);
            let _ = InvalidateRect(Some(h), None, false);
            // 鼠标悬停期间到期的自动隐藏被推迟了：离开后按剩余时间（或立即）收起
            arm_hide_timer(h);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIP_TIMER {
                let _ = KillTimer(Some(h), TIP_TIMER);
                if let Some((idx, tx, ty)) = TIP_PENDING.with(|c| c.replace(None)) {
                    // 到点时鼠标仍在原按钮上且没按住才弹（移出/按下时 tip_hide 已清掉 pending）
                    let still = zone_at(tx) == Zone::Btn(idx)
                        && GEO.with(|g| g.borrow().pressed == Zone::None);
                    if still {
                        tip_show(h, idx, tx, ty);
                    }
                }
            } else if wparam.0 == HIDE_TIMER {
                on_hide_timer(h);
            } else if wparam.0 == HIDE_SOON_TIMER {
                let _ = KillTimer(Some(h), HIDE_SOON_TIMER);
                HIDE_SOON_ARMED.store(false, Ordering::SeqCst);
                // 延迟期间没有新输入活动 / 重新激活：确实切走了输入法，收起状态栏
                let _ = KillTimer(Some(h), HIDE_TIMER);
                HIDE_TIMER_ARMED.store(false, Ordering::SeqCst);
                tip_hide(h);
                GEO.with(|g| g.borrow_mut().shown = false);
                let _ = ShowWindow(h, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            tip_hide(h);
            // 正在操作状态栏本身：算一次输入活动，不因到点被收起
            touch_input(h);
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            // 按在任何地方都先记为潜在拖动；松手时没位移才算点击
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let (wx, wy) = GEO.with(|g| {
                let c = g.borrow();
                (c.x, c.y)
            });
            let zone = zone_at(x);
            GEO.with(|g| {
                let mut c = g.borrow_mut();
                c.dragging = true;
                c.moved = false;
                c.pressed = zone;
                c.drag_dx = pt.x - wx;
                c.drag_dy = pt.y - wy;
            });
            let _ = SetCapture(h);
            if zone != Zone::None {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            // 松手：先收掉拖动状态（鼠标可能已移出窗口，所以要在 ReleaseCapture 前判断）
            let was_drag = GEO.with(|g| {
                let mut c = g.borrow_mut();
                let d = (c.dragging, c.moved, c.x, c.y);
                c.dragging = false;
                c.moved = false;
                c.pressed = Zone::None;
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
            let zone = zone_at(x);
            if zone == Zone::Logo {
                // 状态栏最左侧输入法图标：左键与右键一样弹出状态栏右键菜单
                popup_menu(h, lparam);
                return LRESULT(0);
            }
            let clicked_btn = match zone {
                Zone::Btn(i) => layout_now().btns.get(i).map(|(b, _)| *b),
                _ => None,
            };
            if matches!(clicked_btn, Some(Btn::More)) {
                if COMPACT.load(Ordering::SeqCst) && !EXPANDED.load(Ordering::SeqCst) {
                    EXPANDED.store(true, Ordering::SeqCst);
                    let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
                }
                return LRESULT(0);
            }
            let which = match clicked_btn {
                Some(Btn::Ascii) => Some(Toggle::Ascii),
                Some(Btn::Full) => Some(Toggle::Full),
                Some(Btn::Punct) => Some(Toggle::Punct),
                Some(Btn::Trad) => Some(Toggle::Trad),
                Some(Btn::Shot) => Some(Toggle::Shot),
                Some(Btn::Voice) => Some(Toggle::Voice),
                Some(Btn::Settings) => Some(Toggle::Settings),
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
        // WM_SETTINGCHANGE：auto 模式下系统切深浅色时立即换肤；高对比 / 动画偏好变化也同步
        0x001A => {
            let mut changed = theme::refresh_auto();
            if theme::refresh_system() {
                changed = true;
            }
            if changed {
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

/// 注入命令回调（main 里实现：改引擎 option / 配置并落盘，返回新状态）。
pub fn set_hook(f: fn(Cmd) -> Option<Status>) {
    if let Ok(mut g) = HOOK.lock() {
        *g = Some(f);
    }
}

/// 当前记录的 Zime 激活态。
pub fn is_ime_active() -> bool {
    IME_ACTIVE.load(Ordering::SeqCst)
}

/// 状态栏当前是否可见。
pub fn is_visible() -> bool {
    match hwnd() {
        Some(h) => unsafe { IsWindowVisible(h).as_bool() },
        None => false,
    }
}

/// 记录 Zime 激活态并返回状态栏当前是否可见。
/// - 非激活 → 激活：光标进入了用 Zime 的输入处（应用获焦 / 切回本输入法 / 切到 Zime 宿主窗口），
///   立即显示状态栏并把自动隐藏计时从头算；
/// - 激活 → 非激活：**不立即收起**——离开输入状态后状态栏仍按等待时长保留，到点才隐藏
///   （真正切走输入法由探针 `Deactivate` → `hide_soon()` 单独收起）。
/// 状态没变时（如 `ime_watcher` 周期轮询）不动显隐与计时，避免拖延自动隐藏。
pub fn set_ime_active(active: bool) -> bool {
    let was = IME_ACTIVE.swap(active, Ordering::SeqCst);
    if active && !was {
        note_input();
    }
    is_visible()
}

/// 短延迟收起状态栏（切到别的输入法 / 探针 `Deactivate` 时调用）：200ms 内若又收到输入活动或
/// 重新激活（`note_input` → `touch_input`）则取消，避免「失活 → 立刻聚焦」瞬间状态栏闪退。
/// 任意线程可调用；窗口操作投递到状态栏窗口线程执行。
pub fn hide_soon() {
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_HIDE_SOON, WPARAM(0), LPARAM(0));
        }
    }
}

/// 记录一次输入活动：状态栏立即显示（手动热键隐藏的除外），并把自动隐藏计时重置为等待时长。
/// 任意线程可调用；需要窗口动作时投递到状态栏窗口线程执行。
///
/// 快速路径：状态栏已可见、未被手动隐藏、前台不是全屏应用，且自动隐藏/短延迟收起定时器
/// 状态正常时，只需刷新最后输入时刻——自动隐藏定时器到期会按 LAST_INPUT 重新判断并续期，
/// 不必每键唤醒状态栏线程重做 ShowWindow/SetWindowPos/raise_topmost。
pub fn note_input() {
    let Some(h) = hwnd() else { return };
    let needs_window_thread = unsafe {
        !IsWindowVisible(h).as_bool()
            || USER_HIDDEN.load(Ordering::SeqCst)
            || foreground_is_fullscreen()
            || HIDE_SOON_ARMED.load(Ordering::SeqCst)
            || (AUTO_HIDE.load(Ordering::SeqCst) && !HIDE_TIMER_ARMED.load(Ordering::SeqCst))
    };
    if !needs_window_thread {
        if let Ok(mut g) = LAST_INPUT.lock() {
            *g = Some(Instant::now());
        }
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(h), WM_APP_INPUT, WPARAM(0), LPARAM(0));
    }
}

/// 更新「不输入时自动隐藏」设置（on 开关，secs 等待秒数）。任意线程可调用。
pub fn set_auto_hide(on: bool, secs: u32) {
    AUTO_HIDE.store(on, Ordering::SeqCst);
    HIDE_SECS.store(secs.clamp(HIDE_SECS_MIN, HIDE_SECS_MAX) as u64, Ordering::SeqCst);
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_AUTOHIDE, WPARAM(0), LPARAM(0));
        }
    }
}

/// 更新「全屏应用时暂不显示状态栏」设置（默认开）。任意线程可调用。
pub fn set_hide_fullscreen(on: bool) {
    if HIDE_FULLSCREEN.swap(on, Ordering::SeqCst) == on {
        return;
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_AUTOHIDE, WPARAM(0), LPARAM(0));
        }
    }
}

/// 「显示/隐藏状态栏」热键：手动切换显隐；隐藏后继续输入也不自动恢复，直到再按一次热键。
/// 显示时重新按等待时长计时。返回切换后是否可见。
pub fn toggle_visible() -> bool {
    let Some(h) = hwnd() else { return false };
    unsafe {
        if IsWindowVisible(h).as_bool() {
            tip_hide(h);
            GEO.with(|g| g.borrow_mut().shown = false);
        let _ = ShowWindow(h, SW_HIDE);
            USER_HIDDEN.store(true, Ordering::SeqCst);
            let _ = KillTimer(Some(h), HIDE_TIMER);
            HIDE_TIMER_ARMED.store(false, Ordering::SeqCst);
            false
        } else {
            USER_HIDDEN.store(false, Ordering::SeqCst);
            touch_input(h);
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
    // 语音会话开始：状态栏立即出现（麦克风高亮），会话期间不自动隐藏；
    // 会话结束：算一次输入活动，刷新计时（刚输入完，等待时长从头算）。
    note_input();
}

/// 是否有新版本可用（后台检查发现后置位）：状态栏图标右上角画红点，右键菜单顶部提示。
static UPDATE_NEW: AtomicBool = AtomicBool::new(false);

/// 新版本提示开关（服务端后台检查发现新版本时打开；关掉自动检查时清除）。
pub fn set_update_notice(on: bool) {
    if UPDATE_NEW.swap(on, Ordering::SeqCst) == on {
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
const ID_UPDATE: usize = 3;
const ID_ASCII: usize = 11;
const ID_FULL: usize = 12;
const ID_PUNCT: usize = 13;
const ID_TRAD: usize = 14;
const ID_VERTICAL: usize = 21;
const ID_SHOT: usize = 22;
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
    let mut pt = POINT {
        x: (lparam.0 & 0xFFFF) as i16 as i32,
        y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    let _ = ClientToScreen(h, &mut pt);

    let st = status();
    let (vertical, page) = VIEW.lock().map(|g| *g).unwrap_or((false, 7));
    let flag = |on: bool| MF_STRING | if on { MF_CHECKED } else { MF_UNCHECKED };

    if UPDATE_NEW.load(Ordering::SeqCst) {
        let _ = AppendMenuW(m, MF_STRING, ID_UPDATE, w!("发现新版本 · 点击查看更新…"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    }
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

    // 每页候选数：子菜单里用勾选标明当前档位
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
    let _ = AppendMenuW(m, MF_STRING, ID_SHOT, w!("截图"));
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
        ID_SHOT => Some(Cmd::Toggle(Toggle::Shot)),
        ID_THEME_AUTO => Some(Cmd::Theme("auto")),
        ID_THEME_LIGHT => Some(Cmd::Theme("light")),
        ID_THEME_DARK => Some(Cmd::Theme("dark")),
        ID_ABOUT => Some(Cmd::About),
        ID_SETTINGS => Some(Cmd::Settings),
        ID_UPDATE => Some(Cmd::Update),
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

// ---------------------------------------------------------------- 按钮悬停提示

/// 7 个按钮的提示文案（下标同 `Btn`；空串 = 该按钮不提示），由 main 在热键配置变化时写入。
static TIPS: Mutex<[String; 7]> = Mutex::new([
    String::new(),
    String::new(),
    String::new(),
    String::new(),
    String::new(),
    String::new(),
    String::new(),
]);

/// tooltip 窗口句柄（0 = 未创建）。
static TIP_HWND: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    /// 当前正在提示的按钮（None = 没有提示）。
    static TIP_SHOWN: Cell<Option<usize>> = const { Cell::new(None) };
    /// 已悬停但还没到弹出时间的目标：(按钮下标, 鼠标客户区 x, y)；定时器到点后消费。
    static TIP_PENDING: Cell<Option<(usize, i32, i32)>> = const { Cell::new(None) };
    /// 最近一次传给 tooltip 的文本（UTF-16 常驻，控件可能只保存指针）。
    static TIP_BUF: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

/// 设置 7 个按钮的悬停提示文案（下标同 `Btn`；空串表示该按钮不提示）。
pub fn set_tips(tips: [String; 7]) {
    if let Ok(mut g) = TIPS.lock() {
        *g = tips;
    }
}

fn tip_tool(h: HWND, text: *mut u16) -> TTTOOLINFOW {
    TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_TRACK | TTF_ABSOLUTE,
        hwnd: h,
        uId: 1,
        lpszText: PWSTR(text),
        ..Default::default()
    }
}

/// 创建 tooltip 窗口并登记一个 track 工具（文本之后用 TTM_UPDATETIPTEXTW 更新）。
/// track 模式：何时显示、显示在哪，全由 `tip_sync` 决定（系统默认的悬停自动触发不用）。
///
/// 注意：进程清单必须激活 Common Controls v6（见 `build.rs` 与
/// `assets/zime-server.manifest`）——实测 Win11 26100 上无清单进程用的是 comctl32 v5，
/// 其 tooltip 控件 `TTM_ADDTOOLW` 恒返回 FALSE（提示永远出不来）；v6 才正常。
unsafe fn init_tooltip(h: HWND) {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_WIN95_CLASSES,
    };
    let _ = InitCommonControlsEx(&icc);
    let Ok(t) = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        TOOLTIPS_CLASSW,
        PCWSTR::null(),
        WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
        0,
        0,
        0,
        0,
        Some(h),
        None,
        None,
        None,
    ) else {
        return;
    };
    let mut buf: Vec<u16> = vec![0];
    let mut ti = tip_tool(h, buf.as_mut_ptr());
    let r = SendMessageW(
        t,
        TTM_ADDTOOLW,
        Some(WPARAM(1)),
        Some(LPARAM(&mut ti as *mut _ as isize)),
    );
    if r.0 == 0 {
        crate::log("bar tooltip: TTM_ADDTOOLW 失败，悬停提示不可用");
        let _ = DestroyWindow(t);
        return;
    }
    let _ = SendMessageW(t, TTM_ACTIVATE, Some(WPARAM(1)), Some(LPARAM(0)));
    TIP_HWND.store(t.0 as isize, Ordering::Release);
}

/// 收起提示（若正在提示或排队中）：取消待弹出、隐藏已显示。
unsafe fn tip_hide(h: HWND) {
    if TIP_PENDING.with(|c| c.replace(None)).is_some() {
        let _ = KillTimer(Some(h), TIP_TIMER);
    }
    let th = TIP_HWND.load(Ordering::Acquire);
    if th == 0 {
        return;
    }
    if TIP_SHOWN.with(|c| c.replace(None)).is_none() {
        return;
    }
    let t = HWND(th as *mut core::ffi::c_void);
    let mut ti = tip_tool(h, std::ptr::null_mut());
    let _ = SendMessageW(
        t,
        TTM_TRACKACTIVATE,
        Some(WPARAM(0)),
        Some(LPARAM(&mut ti as *mut _ as isize)),
    );
}

/// 立即显示第 `idx` 个按钮的提示：更新文案与位置（状态栏下方、鼠标右侧）并激活。
unsafe fn tip_show(h: HWND, idx: usize, x: i32, y: i32) {
    let th = TIP_HWND.load(Ordering::Acquire);
    if th == 0 {
        return;
    }
    let text = TIPS
        .lock()
        .ok()
        .and_then(|g| g.get(idx).cloned())
        .unwrap_or_default();
    if text.is_empty() {
        return;
    }
    let t = HWND(th as *mut core::ffi::c_void);
    let mut ti = TIP_BUF.with(|b| {
        let mut v = b.borrow_mut();
        *v = text.encode_utf16().chain(std::iter::once(0)).collect();
        tip_tool(h, v.as_mut_ptr())
    });
    let _ = SendMessageW(
        t,
        TTM_UPDATETIPTEXTW,
        Some(WPARAM(0)),
        Some(LPARAM(&mut ti as *mut _ as isize)),
    );
    let mut pt = POINT { x, y };
    let _ = ClientToScreen(h, &mut pt);
    let bottom = GEO.with(|g| g.borrow().y) + T::H + 6;
    let sx = pt.x + 12;
    let sy = bottom.max(pt.y + 22);
    let lp = (((sy as u32) & 0xFFFF) << 16) | ((sx as u32) & 0xFFFF);
    let _ = SendMessageW(
        t,
        TTM_TRACKPOSITION,
        Some(WPARAM(0)),
        Some(LPARAM(lp as isize)),
    );
    let _ = SendMessageW(
        t,
        TTM_TRACKACTIVATE,
        Some(WPARAM(1)),
        Some(LPARAM(&mut ti as *mut _ as isize)),
    );
    TIP_SHOWN.with(|c| c.set(Some(idx)));
}

/// 鼠标移到 `zone` 上：首次进入按钮先记下目标、等 `TIP_DELAY_MS` 定时器到点再弹
/// （快速扫过不连闪）；已有提示在显示时移到相邻按钮立即换文案；离开/按住鼠标则收起。
unsafe fn tip_sync(h: HWND, x: i32, y: i32, zone: Zone) {
    let want = match zone {
        Zone::Btn(i) if i < 7 => Some(i),
        _ => None,
    };
    let Some(idx) = want else {
        tip_hide(h);
        return;
    };
    let pressed = GEO.with(|g| g.borrow().pressed != Zone::None);
    if pressed || TIP_HWND.load(Ordering::Acquire) == 0 {
        tip_hide(h);
        return;
    }
    let shown = TIP_SHOWN.with(|c| c.get());
    if shown == Some(idx) {
        return;
    }
    if shown.is_some() {
        // 相邻按钮间移动：已有提示直接换文案与位置，不再等延迟
        tip_show(h, idx, x, y);
        return;
    }
    // 还没显示：记下目标等定时器；同一按钮上移动只刷新坐标、不重置计时
    let same = TIP_PENDING.with(|c| c.get().map(|(i, _, _)| i) == Some(idx));
    TIP_PENDING.with(|c| c.set(Some((idx, x, y))));
    if !same {
        let _ = SetTimer(Some(h), TIP_TIMER, TIP_DELAY_MS, None);
    }
}

/// 启动状态栏窗口线程（初始隐藏）。
pub fn start() {
    let _ = std::thread::Builder::new()
        .name("zime-bar".into())
        .spawn(|| unsafe {
        gfx_init();
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name = wide_nul("ZimeStatusBar");
        let wc = WNDCLASSW {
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
            230,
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
        init_tooltip(h);
        DWM_ROUND.with(|c| c.set(round_window(h, None)));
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
/// 状态未变时不触发重绘：CAND 每键都会调用这里，而状态栏一帧要画 4 个 DirectWrite
/// 文字 + 2 个 GDI+ 图标，无条件重绘会让每次按键都白白烧掉一段状态栏绘制。
pub fn update(st: Status) {
    let changed = match STATE.lock() {
        Ok(mut g) => {
            if *g == st {
                false
            } else {
                *g = st;
                true
            }
        }
        Err(_) => false,
    };
    if changed {
        if let Some(h) = hwnd() {
            unsafe {
                let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_to_area_handles_multi_monitor_and_mixed_dpi() {
        // 主屏 1920x1080（100%）
        let primary = (0, 0, 1920, 1040);
        assert_eq!(clamp_to_area(1900, 1030, 200, 40, primary), (1720, 1000));
        // 左侧副屏（负坐标，125% 缩放后的物理像素）
        let left = (-1920, 0, 0, 1350);
        assert_eq!(clamp_to_area(-120, 1340, 200, 40, left), (-200, 1310));
        assert_eq!(clamp_to_area(-100, -50, 200, 40, left), (-200, 0));
        // 右侧高 DPI 副屏（4K 物理像素）
        let right = (1920, 0, 5760, 2160);
        assert_eq!(clamp_to_area(5700, 2140, 200, 40, right), (5560, 2120));
        // 工作区比窗口还小：贴左上角，不产生负坐标
        assert_eq!(clamp_to_area(50, 50, 500, 100, (0, 0, 100, 60)), (0, 0));
    }

    #[test]
    fn rect_covers_monitor_detects_fullscreen() {
        let mon = (0, 0, 1920, 1080);
        // 恰好铺满整屏（四边对齐）
        assert!(rect_fills_monitor((0, 0, 1920, 1080), mon));
        assert!(rect_fills_monitor((-1, -1, 1921, 1081), mon));
        // 2px 容差内的轻微偏移
        assert!(rect_fills_monitor((-2, 0, 1920, 1080), mon));
        // Win10+ 最大化窗口：窗口矩形比显示器大一圈（不可见边框），不能算全屏
        assert!(!rect_fills_monitor((-8, -8, 1928, 1088), mon));
        // 留出任务栏的窗口不算全屏
        assert!(!rect_fills_monitor((0, 0, 1920, 1040), mon));
        // 窗口模式 / 半屏窗口不算
        assert!(!rect_fills_monitor((100, 100, 1200, 900), mon));
        assert!(!rect_fills_monitor((960, 0, 1920, 1080), mon));
        // 副屏（负坐标）同样按该屏整屏判定
        let left = (-1920, 0, 0, 1080);
        assert!(rect_fills_monitor((-1920, 0, 0, 1080), left));
        assert!(!rect_fills_monitor((-1920, 0, -800, 1080), left));
    }
}
