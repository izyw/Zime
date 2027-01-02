//! 候选窗（Weasel 式：由服务进程自己画，探针 DLL 只上报拼写与光标位置）。
//!
//! 视觉规范「素笺 SuJian」默认皮肤（96 DPI 基准，运行时按窗口 DPI 等比缩放）：
//! - 纸白表面 + 1px 外描边 + 圆角 12；墨色字；唯一朱砂强调色只出现在四处：
//!   输入光标、选中候选的序号与 2px 批注线、组字串下划线（应用内）、状态栏激活键；
//! - 选中候选：极浅朱砂底（`sel_fill` 开关，默认开；高对比模式不铺）+ 序号变朱砂 +
//!   正文加粗 + 正文下方 2px 朱砂批注线；
//! - 候选项四态：悬停（墨 5% 底）、按下（墨 9% 底）、选中（浅底 + 朱砂序号 + 加粗 + 批注线）、
//!   焦点（键盘焦点落在选中项时 2px 朱砂外环，offset 3）；
//! - 组字串行：拼音按音节以撇号分隔（13px 次级墨），超宽时尾部截断并渐隐，1.2×12 闪烁朱砂光标
//!   （系统关闭动画时不闪）；页码等宽小字靠右，最后一页标「末页」；
//! - 更多按钮 28×28（向下折角，点击翻到下一页候选；末页时灰化禁用）。
//!
//! 四种候选窗形态（设置界面可选，`theme::cand_style()`）：
//! - 双行 `double`（默认）：上行组字串 + 页码，下行候选 + 更多按钮，高 70；
//! - 单行紧凑 `single`：一行候选（高 44），不显示拼音串；窗口宽度随候选词变宽，不折行；
//! - 单行折行 `single_wrap`：一行候选（高 44），不显示拼音串；宽度上限 MAX_W，放不下折到下一行；
//! - 展开面板 `panel`：多列网格（列数随字号自适应，空态同）、底栏组字串 + 翻页器 `‹ 1 / 3 ›`。
//! 竖向列表（`layout=vertical`）继续保留：一项一行，底部尖角翻页。
//!
//! 无障碍与 DPI：跟随系统「减少动画」跳过出现动画 / 翻页淡入淡出并让光标常亮；
//! 高对比模式改用 `GetSysColor` 系统配色且不铺选中底；进程按 Per-Monitor V2 感知，
//! 按光标所在屏幕的 DPI 缩放，`WM_DPICHANGED` 时重建布局。

#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateRoundRectRgn,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetMonitorInfoW,
    GetTextExtentPoint32W, InvalidateRect, MonitorFromPoint, Polygon, ReleaseDC, SelectObject, SetBkMode,
    SetTextColor, SetWindowRgn, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO,
    BITMAPINFOHEADER, BLENDFUNCTION, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, FIXED_PITCH, HBRUSH, HBITMAP, HDC, HFONT, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetTimer, SetWindowPos, ShowWindow,
    TranslateMessage, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW,
    MA_NOACTIVATE, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CAPTURECHANGED,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_RBUTTONUP, WM_SETFOCUS, WM_TIMER, WNDCLASSW,
};

use crate::gfx::{argb, init as gfx_init, round_window, set_border_color, Gfx};
use crate::shapes::{self, Key as SKey};
use crate::theme;

/// 鼠标离开窗口（windows-rs 把它放在 UI::Controls 模块，直接写字面量免得为它开 feature）。
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
/// WM_ERASEBKGND：整窗由 paint 自己铺底，不需要系统擦背景（返回 1 表示已处理）
const WM_ERASEBKGND_MSG: u32 = 0x0014;
const WM_APP_REFRESH: u32 = WM_APP + 1;
/// 光标闪烁定时器 id
const TIMER_CARET: usize = 1;
/// 出现动效定时器 id
const TIMER_SHOW: usize = 2;
/// 翻页内容淡入 / 隐藏淡出定时器 id
const TIMER_FADE: usize = 3;
/// 翻页内容淡入时长（ms）：从 FADE_FROM 透明度渐亮到满不透明
const FADE_MS: u32 = 80;
/// 淡入起始透明度（不给到 0，避免整窗闪空一帧）
const FADE_FROM: u8 = 92;
/// 隐藏淡出时长（ms）
const HIDE_MS: u32 = 80;
/// 候选窗出现动效：120ms 上移 4px + 淡入（#appear）
const SHOW_MS: u32 = 120;
const SHOW_RISE: i32 = 4;
/// 无候选时的占位提示（候选区一行 13px ink-3 小字）
const EMPTY_HINT: &str = "无候选，回车可上屏拼音";
/// 与探针约定的"点了某个候选"消息（wParam = 候选下标，0 起）。
pub const WM_ZIME_CLICK: u32 = 0x8022;
/// 与探针约定的"弹出候选右键菜单"消息（wParam = 候选下标，lParam = 位标志：bit0 已置顶、bit1 已在自定义词库）。
pub const WM_ZIME_MENU: u32 = 0x8025;

/// 排列方向。
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Orient {
    #[default]
    Horizontal,
    Vertical,
}

static ORIENT: AtomicU8 = AtomicU8::new(0);

/// 切换排列方向；返回是否真的变了。
pub fn set_orient(o: Orient) -> bool {
    let v = match o {
        Orient::Horizontal => 0u8,
        Orient::Vertical => 1u8,
    };
    ORIENT.swap(v, Ordering::AcqRel) != v
}

fn orient() -> Orient {
    if ORIENT.load(Ordering::Acquire) == 1 {
        Orient::Vertical
    } else {
        Orient::Horizontal
    }
}

/// 候选窗形态（布局分支）。
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Kind {
    #[default]
    Double,
    /// 单行紧凑：宽度随内容变宽，不折行（仅屏幕工作区宽为物理兜底上限）
    Single,
    /// 单行折行：宽度上限 MAX_W，放不下折到下一行
    SingleWrap,
    Panel,
    Vertical,
}

fn cur_kind() -> Kind {
    if orient() == Orient::Vertical {
        return Kind::Vertical;
    }
    match theme::cand_style() {
        "single" => Kind::Single,
        "single_wrap" => Kind::SingleWrap,
        "panel" => Kind::Panel,
        _ => Kind::Double,
    }
}

/// 96 DPI 下的设计度量。所有像素值经 `sc()` 按窗口 DPI 等比放大。
struct T;
impl T {
    /// 圆角（候选窗 / 面板 12；仅老系统退回区域裁剪时也用它）
    const WIN_RADIUS: i32 = 12;
    // —— 通用 ——
    const MIN_W: i32 = 288;
    const MAX_W: i32 = 452;
    const ITEM_H: i32 = 32;
    const ITEM_PAD_X: i32 = 8;
    const ITEM_RADIUS: i32 = 8;
    const WORD_GAP: i32 = 4;
    const PIN_W: i32 = 13;
    const PIN_GAP: i32 = 3;
    // —— 双行 ——
    const D_PAD_T: i32 = 8;
    const D_PAD_L: i32 = 12;
    const D_PAD_R: i32 = 10;
    const D_PAD_B: i32 = 6;
    const D_TOP_H: i32 = 20;
    const D_GAP: i32 = 2;
    const D_ROW_H: i32 = 34;
    // —— 更多按钮 ——
    const MORE: i32 = 28;
    const MORE_ML: i32 = 4;
    const MORE_RADIUS: i32 = 8;
    // —— 单行 ——
    const S_PAD_T: i32 = 6;
    const S_PAD_L: i32 = 12;
    const S_PAD_R: i32 = 10;
    const S_PAD_B: i32 = 6;
    const S_ROW_H: i32 = 32;
    const S_DIV_W: i32 = 1;
    const S_DIV_H: i32 = 14;
    const S_DIV_ML: i32 = 9;
    const S_DIV_MR: i32 = 10;
    // —— 展开面板 ——
    const P_W: i32 = 392;
    const P_PAD_T: i32 = 8;
    const P_PAD_X: i32 = 8;
    const P_GRID_GAP: i32 = 2;
    const P_COLS: usize = 5;
    const P_CELL_PAD: i32 = 6;
    const P_FOOT_H: i32 = 36;
    const P_FOOT_MT: i32 = 4;
    const P_PGBTN: i32 = 24;
    const P_PGBTN_RADIUS: i32 = 8;
    // —— 多行候选（含换行文本，如日历月历）：每行行距 + 独占一行的块高度按行数撑开 ——
    const MLINE_STEP: i32 = 28;
    // —— 竖向（兼容保留）——
    const V_ROW_H: i32 = 34;
    const V_PAD_X: i32 = 6;
    const V_PAD_Y: i32 = 4;
    const V_MIN_W: i32 = 104;
    const V_PAGER_H: i32 = 26;
    // —— 尖角 ——
    const CHEV_W: i32 = 4;
    const CHEV_H: i32 = 10;
    const CHEV_PEN: i32 = 2;
}

// 配色统一来自 theme token（素笺：纸白/墨夜 + 朱砂；见 theme.rs）

static STATE: Mutex<Option<State>> = Mutex::new(None);
static HWND_VAL: AtomicIsize = AtomicIsize::new(0);
/// 已投递但尚未被窗口线程处理的刷新消息（合并重复投递：窗口线程忙时只保留一条）。
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);
/// 请求窗口线程按 STATE 刷新一次；已有未处理的刷新消息时不再重复投递。
fn post_refresh() {
    if REFRESH_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(h) = hwnd() else {
        REFRESH_PENDING.store(false, Ordering::SeqCst);
        return;
    };
    let ok = unsafe { PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0)) }.is_ok();
    if !ok {
        REFRESH_PENDING.store(false, Ordering::SeqCst);
    }
}
/// 点击翻页指示时的回调（由 main 注入，内部访问引擎并刷新窗口）。
static FLIP_HOOK: Mutex<Option<fn(bool) -> bool>> = Mutex::new(None);
/// 查询候选项是否手动置顶（由 main 注入；参数：实际拼写、候选词）。用于绘制钉子与预留宽度。
static PIN_HOOK: Mutex<Option<fn(&str, &str) -> bool>> = Mutex::new(None);
/// 候选右键菜单回调（由 main 注入；参数：候选下标）。右键命中某一项时调用。
static MENU_HOOK: Mutex<Option<fn(usize)>> = Mutex::new(None);
fn pinned_item(spelling: &str, word: &str) -> bool {
    if spelling.is_empty() {
        return false;
    }
    let hook = PIN_HOOK.lock().ok().and_then(|g| *g);
    hook.map(|f| f(spelling, word)).unwrap_or(false)
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Hit {
    #[default]
    None,
    Item(usize),
    PagerPrev,
    PagerNext,
    /// 更多按钮（双行/单行：向下折角，点击翻到下一页）
    More,
}

/// 候选窗组字串内的光标位置（原始拼写字节下标；usize::MAX = 串尾）。
static PREEDIT_CURSOR: AtomicUsize = AtomicUsize::new(usize::MAX);
pub fn set_preedit_cursor(pos: usize) {
    PREEDIT_CURSOR.store(pos, Ordering::Relaxed);
}
fn preedit_cursor(spelling_len: usize) -> usize {
    let v = PREEDIT_CURSOR.load(Ordering::Relaxed);
    if v == usize::MAX { spelling_len } else { v.min(spelling_len) }
}

/// 一次布局的产物：每项矩形 / 文本子矩形 + 窗口尺寸 + 按钮热区。
#[derive(Clone, Default)]
struct Layout {
    kind: Kind,
    /// 生成本布局时的候选总数。双行/单行模式一行放不下会截断（rects 只含实际显示的项，
    /// 其余收进「更多」），所以 rects.len() 可能小于 items.len()，不能拿两者是否相等
    /// 判断布局是否过期——过期与否只看 items_len 和 kind。
    items_len: usize,
    /// 候选热区（悬停/按下底、焦点环都以它为准）
    rects: Vec<RECT>,
    /// 每项是否置顶（绘制钉子并加宽该项）
    pinned: Vec<bool>,
    /// 序号 / 正文的绘制矩形
    num_rects: Vec<RECT>,
    word_rects: Vec<RECT>,
    /// 正文选中（加粗）后的实际宽度（选中批注线的宽度）
    word_w: Vec<i32>,
    /// 置顶钉子中心 x（0 = 无钉子）
    pin_cx: Vec<i32>,
    w: i32,
    h: i32,
    prev: RECT,
    next: RECT,
    more: RECT,
    /// 面板底栏（含顶部分隔线，分隔线在 foot.top）
    foot: RECT,
    /// 候选溢出时的右侧 24px 渐隐区
    fade: RECT,
    /// 无候选提示态：在 hint_rect 画 EMPTY_HINT（13px ink-3）
    empty: bool,
    hint_rect: RECT,
    font_hint: i32,
    py_rect: RECT,
    py_caret: RECT,
    /// 英文态 + 系统高对比：左上角显示 `EN` 角标（不依赖颜色区分中英）
    en_badge: bool,
    en_rect: RECT,
    /// 组字串超宽被截断：在 py_rect 右端叠一层渐隐蒙版
    py_fade: bool,
    page_rect: RECT,
    div: RECT,
    py_draw: bool,
    page_draw: bool,
    pager: bool,
    /// 生成本布局时的缩放（×1000）：缩放变化后布局需重算
    scale_q: i32,
    /// 生成本布局时的预编辑光标（原始拼写字节）
    cur: usize,
    /// 多行候选项（正文含 `\n`）的行距（物理像素，已按缩放）
    line_h: i32,
    font_word: i32,
    font_idx: i32,
    font_py: i32,
    font_page: i32,
}

#[derive(Clone, Default)]
struct State {
    visible: bool,
    /// 当前候选对应的实际拼写（纠错后），随候选一起传入
    spelling: Arc<str>,
    items: Arc<Vec<String>>,
    selected: usize,
    page: usize,
    is_last: bool,
    x: i32,
    y: i32,
    /// 预编辑拼音串的水平中心（屏幕物理像素；探针量不到时为 None）。
    /// 单行形态（紧凑 / 折行）下用它把首选项词条中心对齐到拼音串正下方。
    cx: Option<i32>,
    sink: isize,
    layout: Arc<Layout>,
    hover: Hit,
    pressed: Hit,
    /// 窗口是否持有键盘焦点（焦点态：选中项外圈 2px 朱砂环）
    focused: bool,
    /// 下一次刷新时做一次内容淡入（翻页后由 update_items 置位，refresh_window 消费）
    fade_in: bool,
}

#[derive(Default)]
struct WinGeo {
    shown: bool,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rgn_w: i32,
    rgn_h: i32,
}

thread_local! {
    static WIN_GEO: RefCell<WinGeo> = RefCell::new(WinGeo::default());
    /// Win11 DWM 是否接管了圆角（true = 不需要也不应该再设窗口区域）
    static DWM_ROUND: Cell<bool> = const { Cell::new(false) };
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    /// 光标闪烁相位（true = 显示）
    static CARET: Cell<bool> = const { Cell::new(true) };
    /// 最近一次绘制时的光标矩形（空 = 无光标）：闪烁定时器只失效这一小块
    static CARET_RC: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
    /// 出现动效上一帧的位移（dy 未变时不再调用 SetWindowPos）
    static ANIM_DY: Cell<i32> = const { Cell::new(-999) };
    static TIMER_ON: Cell<bool> = const { Cell::new(false) };
    /// 出现动效起点（None = 未在动画中）
    static ANIM_T0: RefCell<Option<std::time::Instant>> = RefCell::new(None);
    /// 内容淡入 / 隐藏淡出起点（None = 未在动画中）
    static FADE_T0: RefCell<Option<std::time::Instant>> = RefCell::new(None);
    /// 当前淡入淡出动画是否为「隐藏淡出」（false = 内容淡入）
    static FADE_OUT: Cell<bool> = const { Cell::new(false) };
    /// (像素高, 字重, 种类, 字体名, 句柄)：字号、字重、字体名按组合缓存。
    /// 种类：0 = 中文字体（候选词/序号/提示），1 = 等宽（页码），2 = 拼音字体（组字串）。
    static FONTS: RefCell<Vec<(i32, u32, u8, String, HFONT)>> = const { RefCell::new(Vec::new()) };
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

fn hwnd() -> Option<HWND> {
    let v = HWND_VAL.load(Ordering::Acquire);
    if v == 0 {
        None
    } else {
        Some(HWND(v as *mut core::ffi::c_void))
    }
}

/// 把可见的候选窗重新压回置顶层最上面。
/// 候选窗与状态栏同为置顶窗，后调用 `SetWindowPos(HWND_TOPMOST)` 者会跑到另一个上面；
/// 状态栏每次显示/拖动都会置顶自己（见 `bar::show_bar` / `bar::move_window`），
/// 所以在这些操作之后调用本函数，保证候选窗始终压在状态栏之上、不被状态栏遮住候选字。
pub fn raise_topmost() {
    let visible = STATE
        .lock()
        .map(|g| g.as_ref().map(|s| s.visible).unwrap_or(false))
        .unwrap_or(false);
    if !visible {
        return;
    }
    if let Some(h) = hwnd() {
        unsafe {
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
}

/// 按比例把 a 混向 b（t=0 → a，t=1 → b）。
fn mixc(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

// ---------------------------------------------------------------- 字号派生

/// 基准字号（默认 21）→ 素笺设计字号：正文 15、序号 11、拼音 13、页码 10.5。
fn font_px_word() -> i32 {
    ((theme::font_px() as f64 * 15.0 / 21.0).round() as i32).max(11)
}
fn font_px_idx() -> i32 {
    ((theme::font_px() as f64 * 11.0 / 21.0).round() as i32).max(9)
}
fn font_px_py() -> i32 {
    ((theme::font_px() as f64 * 13.0 / 21.0).round() as i32).max(10)
}
fn font_px_page() -> i32 {
    ((theme::font_px() as f64 * 10.5 / 21.0).round() as i32).max(9)
}
/// 选中项正文加粗（设计 650；用户已选粗体时封顶 700）。
fn sel_weight() -> u32 {
    (theme::font_weight() + 250).min(700)
}

// ---------------------------------------------------------------- 字体 / 画刷

fn make_font(px: i32, weight: u32, kind: u8, face_name: &str) -> HFONT {
    let face = wide_nul(face_name);
    let (w, pitch) = if kind == 1 { (500, FIXED_PITCH.0 as u32) } else { (weight as i32, DEFAULT_PITCH.0 as u32) };
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            w,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            // 灰度抗锯齿：与设置界面候选栏预览（iced 灰度 AA）同一观感，去掉 ClearType 子像素的彩边毛刺
            ANTIALIASED_QUALITY,
            pitch,
            PCWSTR(face.as_ptr()),
        )
    }
}

fn font_cached(px: i32, weight: u32, kind: u8, face_name: &str) -> HFONT {
    let px = px.max(8);
    FONTS.with(|cell| {
        if let Some((_, _, _, _, f)) = cell
            .borrow()
            .iter()
            .find(|(h, w, k, n, _)| *h == px && *w == weight && *k == kind && n == face_name)
        {
            return *f;
        }
        let f = make_font(px, weight, kind, face_name);
        cell.borrow_mut().push((px, weight, kind, face_name.to_string(), f));
        f
    })
}

/// 中文字体（候选词 / 序号 / 提示）：按「外观 → 中文字体」设置。
fn font_w(px: i32, weight: u32) -> HFONT {
    font_cached(px, weight, 0, &theme::font_cn())
}

fn font(px: i32) -> HFONT {
    font_w(px, theme::font_weight())
}

/// 拼音字体（组字串）：按「外观 → 拼音字体」设置。
fn py_font(px: i32) -> HFONT {
    font_cached(px, theme::font_weight(), 2, &theme::font_py())
}

/// 等宽字体（页码 / 翻页器数字，设计用等宽字体 + 表格数字）。
fn mono(px: i32) -> HFONT {
    font_cached(px, 600, 1, "Consolas")
}

/// 字体设置变化后调用：丢弃已缓存的字体句柄，下次绘制按新字体重建。
pub fn clear_font_cache() {
    FONTS.with(|c| c.borrow_mut().clear());
}

fn bg_brush() -> HBRUSH {
    // 缓存键混入主题代次：浅↔深切换后重新建刷子，不复用旧底色
    let key = ((scale() * 100.0).round() as isize, theme::gen());
    BG.with(|cell| {
        let mut c = cell.borrow_mut();
        if let Some((k, b)) = c.as_ref() {
            if *k == key {
                return *b;
            }
        }
        if let Some((_, old)) = c.take() {
            unsafe {
                let _ = DeleteObject(old.into());
            }
        }
        let b = unsafe { CreateSolidBrush(rgb(theme::cur().surface)) };
        *c = Some((key, b));
        b
    })
}

/// 当前缩放量化值（×1000）：用于判断已算好的布局是否属于当前缩放。
fn scale_q() -> i32 {
    (scale() * 1000.0).round() as i32
}

/// 英文态标志（由主循环在状态变化时通过 `set_ascii_mode` 同步）。
/// 英文态下候选窗的预编辑串与光标改用中性墨灰（ink3），不占用朱砂强调色；
/// 系统高对比模式下再于组字串前加 `EN` 文字角标，避免只靠颜色区分中英。
static ASCII_ON: AtomicU8 = AtomicU8::new(0);

fn ascii_on() -> bool {
    ASCII_ON.load(Ordering::Relaxed) != 0
}

fn en_badge_on() -> bool {
    ascii_on() && theme::high_contrast()
}

/// 主循环状态变化时调用：英文态切换后刷新已显示的候选窗（颜色/角标/布局）。
pub fn set_ascii_mode(on: bool) {
    let prev = ASCII_ON.swap(on as u8, Ordering::Relaxed);
    if (prev != 0) != on {
        refresh();
    }
}

/// 布局是否已过期（候选数 / 形态 / 缩放 / 英文态角标变化，或从未算过）。
fn layout_stale(st: &State) -> bool {
    st.layout.items_len != st.items.len()
        || st.layout.w == 0
        || st.layout.kind != cur_kind()
        || st.layout.scale_q != scale_q()
        || st.layout.en_badge != en_badge_on()
        || st.layout.cur != preedit_cursor(st.spelling.len())
}

/// 更新缩放比例；变化时让字体与圆角区域缓存失效。
fn set_scale(s: f64) -> bool {
    if s <= 0.0 {
        return false;
    }
    let changed = (s - scale()).abs() > 0.001;
    if changed {
        SCALE.with(|c| c.set(s));
        FONTS.with(|c| c.borrow_mut().clear());
        WIN_GEO.with(|g| {
            let mut b = g.borrow_mut();
            b.rgn_w = 0;
            b.rgn_h = 0;
        });
    }
    changed
}

/// 读取窗口 DPI；比例变化时让字体与圆角区域缓存失效。
fn sync_dpi(h: HWND) -> bool {
    let dpi = unsafe { GetDpiForWindow(h) };
    let s = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
    set_scale(s)
}

/// 点 (x, y) 所在显示器的缩放比例（有效 DPI / 96）。
fn screen_scale(x: i32, y: i32) -> Option<f64> {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if !mon.0.is_null() {
            let (mut dx, mut dy) = (0u32, 0u32);
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
                return Some(dx as f64 / 96.0);
            }
        }
    }
    None
}

/// 先把缩放对齐到候选窗落点所在屏幕的 DPI：多屏不同缩放时，窗口隐藏期间
/// GetDpiForWindow 返回的还是它上一次所在屏幕的 DPI，直接量布局会按错屏幕的缩放算。
fn sync_dpi_at(x: i32, y: i32) -> bool {
    match screen_scale(x, y) {
        Some(s) => set_scale(s),
        None => false,
    }
}

/// 组字串显示文本：按音节插入撇号（如 huxiaowei → hu'xiao'wei）；切不动就原样显示。
fn spelling_display(spelling: &str) -> String {
    match crate::correct::split_syllables(spelling) {
        Some(syls) if syls.len() > 1 => syls.join("'"),
        _ => spelling.to_string(),
    }
}

/// 原始拼写字节偏移 cur 之前的显示串（含已插入的音节分隔撇号），用于给候选窗拼音光标定位。
fn spelling_display_prefix(spelling: &str, cur: usize) -> String {
    let disp = spelling_display(spelling);
    let mut out = String::new();
    let mut raw = 0usize;
    for ch in disp.chars() {
        if ch == '\'' {
            if cur > raw {
                out.push(ch);
            }
            continue;
        }
        if raw >= cur {
            break;
        }
        out.push(ch);
        raw += ch.len_utf8();
    }
    out
}

/// 展开面板的（列数, 宽度）：默认 5 列 392；按当前字号算「一格至少容下
/// 两位序号 + 两字词 + 左右内边距」的宽度，不够时先加宽（上限 MAX_W），仍不够再降到 4 列，
/// 保证 29px 大字号时两字词也不会被截成省略号。
fn panel_cols_w() -> (usize, i32) {
    let word = sc(font_px_word());
    let idx = sc(font_px_idx());
    let cp = sc(T::P_CELL_PAD);
    let gap = sc(T::WORD_GAP);
    let ggap = sc(T::P_GRID_GAP);
    let inner_lr = sc(T::P_PAD_X) * 2;
    let idx_w = (idx as f64 * 0.62 * 2.0).ceil() as i32;
    let need = cp * 2 + idx_w + gap + word * 2;
    let mut cols = T::P_COLS;
    let want = need * cols as i32 + (cols as i32 - 1) * ggap + inner_lr;
    let w = sc(T::P_W).max(want.min(sc(T::MAX_W)));
    while cols > 3 {
        let cell = (w - inner_lr - (cols as i32 - 1) * ggap) / cols as i32;
        if cell >= need {
            break;
        }
        cols -= 1;
    }
    (cols, w)
}

// ---------------------------------------------------------------- 度量

fn text_width(hdc: HDC, s: &str) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe {
        let _ = GetTextExtentPoint32W(hdc, &w, &mut size);
    }
    size.cx
}

/// 用 GDI 量宽（不改调用方 DC 的当前字体）。
fn text_width_gdi(hdc: HDC, f: HFONT, s: &str) -> i32 {
    if s.is_empty() {
        return 0;
    }
    unsafe {
        let old = SelectObject(hdc, f.into());
        let w = text_width(hdc, s);
        SelectObject(hdc, old);
        w
    }
}

/// 从字体句柄反查 DirectWrite 绘制/量宽参数：(字号 px, 字重, 字体族名)。
/// 等宽（kind=1）统一 Consolas + 500（与 make_font 里 GDI 的 w=500 对应 Regular）。
fn font_dw_meta(f: HFONT) -> Option<(i32, u32, String)> {
    FONTS.with(|cell| {
        cell.borrow()
            .iter()
            .find(|(_, _, _, _, h)| h.0 == f.0)
            .map(|(px, w, k, name, _)| {
                if *k == 1 {
                    (*px, 500, "Consolas".to_string())
                } else {
                    (*px, *w, name.clone())
                }
            })
    })
}

/// 用指定字体量宽（不改调用方 DC 的当前字体）。
/// 统一走 DirectWrite 与绘制同一套排版；DirectWrite 不可用时退回 GDI 量宽。
fn tw(hdc: HDC, f: HFONT, s: &str) -> i32 {
    if s.is_empty() {
        return 0;
    }
    if s.contains('\n') {
        // 多行文本（日历月历等）：宽度取最长行，避免整串按单行量成超宽。
        // 逐行走 GDI 量宽：与多行逐行 GDI 绘制同一套度量（DirectWrite 排全角数字按半角宽，列会错位）
        return s.split('\n').map(|ln| text_width_gdi(hdc, f, ln)).max().unwrap_or(0);
    }
    if let Some((px, weight, face)) = font_dw_meta(f) {
        let w = crate::emojitext::measure_face(s, px, weight, &face);
        if w > 0 {
            return w;
        }
    }
    unsafe {
        let old = SelectObject(hdc, f.into());
        let w = text_width(hdc, s);
        SelectObject(hdc, old);
        w
    }
}

/// 候选项宽度：与 `tw` 同源（`f` 已含选中加粗字重，`tw` 按字体句柄反查字号/字重/字体族）。
fn item_width(hdc: HDC, s: &str, px: i32, f: HFONT, weight: u32) -> i32 {
    let _ = (px, weight);
    tw(hdc, f, s)
}

/// 光标条宽度（1.2px 设计，至少 1 物理像素）。
fn caret_w() -> i32 {
    ((1.2 * scale()).round() as i32).max(1)
}

/// 页码文字：始终显示成 `-当前页-`（如 `-1-`），比单独一个数字更明确是页码；
/// 已到最后一页（后面没有更多候选）时附加「末页」标记，配合灰化的「更多」按钮给出反馈。
fn page_text(page: usize, is_last: bool) -> String {
    if is_last {
        format!("-{}- 末页", page + 1)
    } else {
        format!("-{}-", page + 1)
    }
}

// ---------------------------------------------------------------- 布局

/// 首选项词条（序号右侧的文字）的水平中心（窗内坐标，以选中加粗宽度计）；
/// 取不到（空态/异常布局）时返回 `None`。
fn first_word_center(l: &Layout) -> Option<i32> {
    match (l.word_rects.first(), l.word_w.first()) {
        (Some(wr), Some(ww)) if *ww > 0 => Some(wr.left + *ww / 2),
        _ => None,
    }
}

/// 让窗内拼音串的中心线对准首选项词条中心时的拼音串左缘（窗内坐标），
/// 不越过 `min_left`（左内边距，或 EN 徽标之后的起点）。拼音串比「2×锚点到左缘」
/// 还长时自然退回左对齐，交给调用方按既有规则截断渐隐。
fn py_center_left(anchor: Option<i32>, py_w: i32, min_left: i32) -> i32 {
    anchor
        .map(|a| a - py_w / 2)
        .unwrap_or(min_left)
        .max(min_left)
}

/// 单行形态（紧凑 / 折行）把首选项词条中心对准预编辑拼音串中心 `cx` 时的窗口左缘；
/// 量不到 `cx` 或词条中心时退回贴光标右下角 `sx`（旧行为）。双行/面板/竖排在窗内
/// 画各自的拼音串，不走这里。
fn single_want_x(kind: Kind, cx: Option<i32>, layout: &Layout, sx: i32) -> i32 {
    if !matches!(kind, Kind::Single | Kind::SingleWrap) {
        return sx;
    }
    let local = match (cx, first_word_center(layout)) {
        (Some(_), Some(c)) => Some(c),
        (Some(_), None) if layout.hint_rect.right > layout.hint_rect.left => {
            Some((layout.hint_rect.left + layout.hint_rect.right) / 2)
        }
        _ => None,
    };
    match (cx, local) {
        (Some(c), Some(lc)) => c - lc,
        _ => sx,
    }
}

fn compute_layout(
    hdc: HDC,
    items: &[String],
    spelling: &str,
    page: usize,
    is_last: bool,
    anchor_x: i32,
    anchor_y: i32,
) -> Layout {
    let mut l = Layout::default();
    l.items_len = items.len();
    l.scale_q = scale_q();
    l.cur = preedit_cursor(spelling.len());
    l.en_badge = en_badge_on();
    // 组字串按音节加撇号显示；下面所有量宽与绘制都用这份文本
    let disp = spelling_display(spelling);
    // 屏幕工作区可用宽：单行紧凑形态不受 MAX_W 限制，宽度随候选内容变宽，仅以它作物理兜底
    let screen_w = {
        let (wl, _, wr, _) = work_area(anchor_x, anchor_y);
        (wr - wl - sc(8)).max(sc(T::MIN_W))
    };
    // 候选窗最大宽度受锚点（光标所在显示器）可用工作区宽钳制：小屏/分屏下不撑出屏幕
    let max_w = sc(T::MAX_W).min(screen_w);
    // 无候选态：仍弹出候选窗，候选区画「无候选，回车可上屏拼音」（13px ink-3），
    // 不弹错误、不报错；拼音串与光标照常显示（形态跟随当前 cand_style）。
    if items.is_empty() {
        let kind = cur_kind();
        l.kind = kind;
        l.empty = true;
        let px_hint = sc(13);
        l.font_hint = px_hint;
        l.font_py = sc(font_px_py());
        let f_hint = font(px_hint);
        let f_py = py_font(l.font_py);
        let hw = tw(hdc, f_hint, EMPTY_HINT);
        let cw = caret_w();
        let ch = sc(12);
        let item_h = sc(T::ITEM_H);
        // 单行紧凑/折行形态不显示拼音串；双行/面板照常显示。
        l.py_draw = !spelling.is_empty() && !matches!(kind, Kind::Single | Kind::SingleWrap);
        let py_w = if l.py_draw { tw(hdc, f_py, &disp) } else { 0 };

        match kind {
            Kind::Double => {
                let pad_t = sc(T::D_PAD_T);
                let pad_l = sc(T::D_PAD_L);
                let pad_r = sc(T::D_PAD_R);
                let pad_b = sc(T::D_PAD_B);
                let top_h = sc(T::D_TOP_H);
                let vgap = sc(T::D_GAP);
                let row_h = sc(T::D_ROW_H);
                let row_top = pad_t + top_h + vgap;
                let hint_top = row_top + (row_h - item_h) / 2;
                l.hint_rect = RECT {
                    left: pad_l + sc(4),
                    top: hint_top,
                    right: pad_l + sc(4) + hw + sc(8),
                    bottom: hint_top + item_h,
                };
                l.w = (pad_l + sc(4) + hw + sc(8) + pad_r).max(sc(T::MIN_W));
                l.h = row_top + row_h + pad_b;
                // 拼音串很长时把窗口加宽到能容下（上限 max_w），仍放不下就截断、尾部渐隐
                let en = l.en_badge && l.py_draw;
                let en_w = sc(18);
                let en_gap = sc(8);
                let py_left = if en { pad_l + en_w + en_gap } else { pad_l };
                if en {
                    l.en_rect = RECT {
                        left: pad_l,
                        top: pad_t,
                        right: pad_l + en_w,
                        bottom: pad_t + top_h,
                    };
                }
                let want = py_left + py_w + sc(2);
                if l.py_draw {
                    l.w = l.w.max((want + cw + pad_r).min(max_w));
                }
                let py_limit = l.w - pad_r;
                let (py_right, caret_left) = if l.py_draw && want > py_limit {
                    l.py_fade = true;
                    (py_limit, (py_limit - cw).max(py_left))
                } else {
                    (want, want)
                };
                l.py_rect = RECT {
                    left: py_left,
                    top: pad_t,
                    right: py_right,
                    bottom: pad_t + top_h,
                };
                l.py_caret = RECT {
                    left: caret_left,
                    top: pad_t + (top_h - ch) / 2,
                    right: caret_left + cw,
                    bottom: pad_t + (top_h - ch) / 2 + ch,
                };
            }
            Kind::Single | Kind::SingleWrap => {
                let pad_t = sc(T::S_PAD_T);
                let pad_l = sc(T::S_PAD_L);
                let pad_r = sc(T::S_PAD_R);
                let pad_b = sc(T::S_PAD_B);
                let row_h = sc(T::S_ROW_H);
                let mut x = pad_l;
                if l.py_draw {
                    l.py_rect = RECT {
                        left: pad_l,
                        top: pad_t,
                        right: pad_l + py_w + sc(2),
                        bottom: pad_t + row_h,
                    };
                    l.py_caret = RECT {
                        left: pad_l + py_w + sc(2),
                        top: pad_t + (row_h - ch) / 2,
                        right: pad_l + py_w + sc(2) + cw,
                        bottom: pad_t + (row_h - ch) / 2 + ch,
                    };
                    let div_l = pad_l + py_w + sc(T::S_DIV_ML);
                    let dh = sc(T::S_DIV_H);
                    let dw = sc(T::S_DIV_W).max(1);
                    l.div = RECT {
                        left: div_l,
                        top: pad_t + (row_h - dh) / 2,
                        right: div_l + dw,
                        bottom: pad_t + (row_h - dh) / 2 + dh,
                    };
                    x = div_l + dw + sc(T::S_DIV_MR);
                }
                let hint_top = pad_t + (row_h - item_h) / 2;
                l.hint_rect = RECT {
                    left: x + sc(4),
                    top: hint_top,
                    right: x + sc(4) + hw + sc(8),
                    bottom: hint_top + item_h,
                };
                l.w = (x + sc(4) + hw + sc(8) + pad_r).max(sc(T::MIN_W));
                l.h = pad_t + row_h + pad_b;
            }
            Kind::Panel => {
                let pad_t = sc(T::P_PAD_T);
                let pad_x = sc(T::P_PAD_X);
                let cp = sc(T::P_CELL_PAD);
                let (_, w) = panel_cols_w();
                let grid_bottom = pad_t + item_h;
                let foot_top = grid_bottom + sc(T::P_FOOT_MT);
                let foot_h = sc(T::P_FOOT_H);
                let h = foot_top + foot_h;
                l.foot = RECT {
                    left: pad_x,
                    top: foot_top,
                    right: w - pad_x,
                    bottom: h,
                };
                l.hint_rect = RECT {
                    left: pad_x + cp + sc(4),
                    top: pad_t,
                    right: w - pad_x - cp,
                    bottom: pad_t + item_h,
                };
                let cy = (foot_top + 1 + h) / 2;
                let ftx = pad_x + sc(4);
                let en = l.en_badge && l.py_draw;
                let en_w = sc(18);
                let en_gap = sc(8);
                let py_left = if en { ftx + en_w + en_gap } else { ftx };
                if en {
                    l.en_rect = RECT {
                        left: ftx,
                        top: foot_top + 1,
                        right: ftx + en_w,
                        bottom: h,
                    };
                }
                let want = py_left + py_w + sc(2);
                let py_limit = w - pad_x - sc(4);
                let (py_right, caret_left) = if l.py_draw && want > py_limit {
                    l.py_fade = true;
                    (py_limit, (py_limit - cw).max(py_left))
                } else {
                    (want, want)
                };
                l.py_rect = RECT {
                    left: py_left,
                    top: foot_top + 1,
                    right: py_right,
                    bottom: h,
                };
                l.py_caret = RECT {
                    left: caret_left,
                    top: cy - ch / 2,
                    right: caret_left + cw,
                    bottom: cy - ch / 2 + ch,
                };
                l.w = w;
                l.h = h;
            }
            Kind::Vertical => {
                let pad_x = sc(T::V_PAD_X);
                let pad_y = sc(T::V_PAD_Y);
                let row_h = sc(T::V_ROW_H);
                l.py_draw = false;
                l.hint_rect = RECT {
                    left: pad_x + sc(4),
                    top: pad_y,
                    right: pad_x + sc(4) + hw + sc(8),
                    bottom: pad_y + row_h,
                };
                l.w = (pad_x + sc(4) + hw + sc(8) + pad_x).max(sc(T::V_MIN_W) + pad_x * 2);
                l.h = pad_y * 2 + row_h;
            }
        }
        return l;
    }
    let kind = cur_kind();
    l.kind = kind;
    let pins: Vec<bool> = items.iter().map(|it| pinned_item(spelling, it)).collect();
    l.pinned = pins.clone();
    let fs = theme::font_px();
    let bold_w = sel_weight();

    let gap = sc(T::WORD_GAP);
    let pin_w = sc(T::PIN_W);
    let pin_gap = sc(T::PIN_GAP);
    let pad_item = sc(T::ITEM_PAD_X);
    let item_h = sc(T::ITEM_H);
    let cw = caret_w();
    let ch = sc(12);
    let pager = page > 0 || !is_last;
    l.pager = pager;

    // 候选项（双行/单行共用）：水平流式排布，一行装满就换行继续排——本页所有候选项
    // 都排进 rects 显示出来，不再按最大宽度截断隐藏（被截断的项点「更多」直接翻页
    // 跳过，用户永远看不到、也选不到）。只有行首单个候选本身就比整行宽时，才把它裁
    // 到可用宽度、文字用省略号收尾。
    // 每项按「常规 + 选中加粗」两种字重量宽取较大者预留下来：选中状态不重算布局
    // （只切换高亮），预留不够会把加粗后的拉丁字母/符号裁成省略号（如 DeepSeek → DeepSe…）。
    // 多行候选项（正文含 `\n`，如日历月历）：独占一行，块高按行数撑开；其余候选仍单行
    // 横向流式排布，布局不变。多行块之后的项强制另起一行。
    // 返回（各行中最右端的 x，最后一行底部 y）。
    let line_h = sc(T::MLINE_STEP);
    l.line_h = line_h;
    let flow = |l: &mut Layout,
                x_start: i32,
                row_top0: i32,
                limit_right: i32,
                row_step: i32,
                f_idx: HFONT,
                f_word: HFONT,
                f_bold: HFONT|
     -> (i32, i32) {
        let mut x = x_start;
        let mut row_top = row_top0;
        let mut row_h = row_step;
        let mut max_x = x_start;
        let mut force_break = false;
        for (i, it) in items.iter().enumerate() {
            let lines = if it.contains('\n') {
                it.matches('\n').count() + 1
            } else {
                0
            };
            let multi = lines > 1;
            if force_break || (multi && x != x_start) {
                row_top += row_h;
                row_h = row_step;
                x = x_start;
                force_break = false;
            }
            let extra = if pins[i] { pin_w + pin_gap } else { 0 };
            let nw = tw(hdc, f_idx, &(i + 1).to_string());
            let ww_n = item_width(hdc, it, l.font_word, f_word, theme::font_weight());
            let ww_b = item_width(hdc, it, l.font_word, f_bold, bold_w);
            let ww = ww_n.max(ww_b);
            let head = x == x_start;
            let mut pad_l_i = if head { 0 } else { pad_item };
            let mut total = pad_l_i + nw + gap + extra + ww + pad_item;
            if !multi && !head && x + total > limit_right {
                // 本行剩余宽度放不下：另起一行（换行后的行首不留项间距，与首行对齐）
                row_top += row_h;
                row_h = row_step;
                x = x_start;
                pad_l_i = 0;
                total = nw + gap + extra + ww + pad_item;
            }
            if !multi && x == x_start && x + total > limit_right {
                // 行首这一项就比整行宽：截到可用宽度，文字用省略号收尾
                total = (limit_right - x).max(pad_l_i + nw + gap + pad_item + sc(12));
            }
            let top = if multi {
                row_top
            } else {
                row_top + (row_step - item_h) / 2
            };
            let height = if multi { lines as i32 * line_h } else { item_h };
            let r = RECT {
                left: x,
                top,
                right: x + total,
                bottom: top + height,
            };
            let num = RECT {
                left: x + pad_l_i,
                top,
                right: x + pad_l_i + nw,
                bottom: top + item_h,
            };
            let wl = x + pad_l_i + nw + gap + extra;
            let word_right = (x + total - pad_item).max(wl);
            let word = RECT {
                left: wl,
                top,
                right: word_right,
                bottom: top + height,
            };
            let uw = (ww_b.min(word_right - wl)).max(0);
            l.rects.push(r);
            l.num_rects.push(num);
            l.word_rects.push(word);
            l.word_w.push(uw);
            l.pin_cx.push(if pins[i] {
                x + pad_l_i + nw + gap + pin_w / 2
            } else {
                0
            });
            if multi {
                row_h = height.max(row_h);
                force_break = true;
            }
            x += total;
            max_x = max_x.max(x);
        }
        (max_x, row_top + row_h)
    };

    match kind {
        Kind::Double => {
            l.font_word = sc(font_px_word());
            l.font_idx = sc(font_px_idx());
            l.font_py = sc(font_px_py());
            l.font_page = sc(font_px_page());
            let f_idx = font_w(l.font_idx, 500);
            let f_word = font(l.font_word);
            let f_bold = font_w(l.font_word, bold_w);
            let f_py = py_font(l.font_py);
            let f_page = mono(l.font_page);

            let pad_t = sc(T::D_PAD_T);
            let pad_l = sc(T::D_PAD_L);
            let pad_r = sc(T::D_PAD_R);
            let pad_b = sc(T::D_PAD_B);
            let top_h = sc(T::D_TOP_H);
            let vgap = sc(T::D_GAP);
            let row_h = sc(T::D_ROW_H);
            let more_w = sc(T::MORE);
            let more_ml = sc(T::MORE_ML);
            let row_top = pad_t + top_h + vgap;
            let limit_right = max_w - pad_r - more_ml - more_w;

            // 一行放不下就换行：rows 行把整页候选全部排出来（不再截断隐藏）；多行候选独占一行
            let (x_end, rows_end) = flow(&mut l, pad_l, row_top, limit_right, row_h, f_idx, f_word, f_bold);
            let mut w = x_end + more_ml + more_w + pad_r;
            w = w.max(sc(T::MIN_W));

            // 组字串 / 页码：先量宽——拼音串比候选还长时把窗口加宽到能容下（上限 max_w）
            l.py_draw = !spelling.is_empty();
            let py_w = if l.py_draw { tw(hdc, f_py, &disp) } else { 0 };
            let pt = page_text(page, is_last);
            let pw = tw(hdc, f_page, &pt);
            let en = l.en_badge && l.py_draw;
            let en_w = sc(18);
            let en_gap = sc(8);
            // 拼音串中心线对准首选项词条中心（与单栏同一约定）；左侧不越过内边距 / EN 徽标
            let py_min_left = if en { pad_l + en_w + en_gap } else { pad_l };
            let py_left = py_center_left(first_word_center(&l), py_w, py_min_left);
            if en {
                l.en_rect = RECT {
                    left: pad_l,
                    top: pad_t,
                    right: pad_l + en_w,
                    bottom: pad_t + top_h,
                };
            }
            let py_need = py_left + py_w + sc(2) + cw + sc(8) + pw + sc(2) + pad_r;
            w = w.max(py_need.min(max_w));

            let more_left = w - pad_r - more_w;
            let more_top = row_top + (row_h - more_w) / 2;
            l.more = RECT {
                left: more_left,
                top: more_top,
                right: more_left + more_w,
                bottom: more_top + more_w,
            };

            // 页码（等宽，靠右；仅多页时出现）
            l.page_draw = pager;
            let pr = w - pad_r - sc(2);
            l.page_rect = RECT {
                left: pr - pw,
                top: pad_t,
                right: pr,
                bottom: pad_t + top_h,
            };

            // 组字串（拼音 + 朱砂光标）：放不下时截断并在尾部渐隐，避免与页码重叠
            let py_limit = if pager { l.page_rect.left - sc(6) } else { w - pad_r };
            let want = py_left + py_w + sc(2);
            let (py_right, end_caret) = if l.py_draw && want > py_limit {
                l.py_fade = true;
                (py_limit, (py_limit - cw).max(py_left))
            } else {
                (want, want)
            };
            let cur_w = if l.py_draw { tw(hdc, f_py, &spelling_display_prefix(spelling, l.cur)) } else { 0 };
            let caret_left = if l.py_draw {
                if l.py_fade && l.cur >= spelling.len() { end_caret }
                else { (py_left + cur_w).min((py_right - cw).max(py_left)) }
            } else { end_caret };
            l.py_rect = RECT {
                left: py_left,
                top: pad_t,
                right: py_right,
                bottom: pad_t + top_h,
            };
            l.py_caret = RECT {
                left: caret_left,
                top: pad_t + (top_h - ch) / 2,
                right: caret_left + cw,
                bottom: pad_t + (top_h - ch) / 2 + ch,
            };

            l.w = w;
            l.h = rows_end + pad_b;
        }
        Kind::Single | Kind::SingleWrap => {
            l.font_word = sc(font_px_word());
            l.font_idx = sc(font_px_idx());
            l.font_py = sc(font_px_py());
            l.font_page = sc(font_px_page());
            let f_idx = font_w(l.font_idx, 500);
            let f_word = font(l.font_word);
            let f_bold = font_w(l.font_word, bold_w);

            let pad_t = sc(T::S_PAD_T);
            let pad_l = sc(T::S_PAD_L);
            let pad_r = sc(T::S_PAD_R);
            let pad_b = sc(T::S_PAD_B);
            let row_h = sc(T::S_ROW_H);
            let more_w = sc(T::MORE);
            let more_ml = sc(T::MORE_ML);
            // 单行紧凑：窗口随候选内容变宽，只有整行超出屏幕工作区才折行兜底；
            // 单行折行：沿用 MAX_W 宽度上限，放不下就折到下一行。
            let limit_right = match kind {
                Kind::Single => screen_w - pad_r - more_ml - more_w,
                _ => max_w - pad_r - more_ml - more_w,
            };
            let row_top = pad_t;

            // 单行紧凑/折行形态不显示拼音串：候选直接从左侧排起。
            l.py_draw = false;
            let x = pad_l;

            let (x_end, rows_end) = flow(&mut l, x, row_top, limit_right, row_h, f_idx, f_word, f_bold);
            let mut w = x_end + more_ml + more_w + pad_r;
            w = w.max(sc(T::MIN_W));
            let more_left = w - pad_r - more_w;
            let more_top = row_top + (row_h - more_w) / 2;
            l.more = RECT {
                left: more_left,
                top: more_top,
                right: more_left + more_w,
                bottom: more_top + more_w,
            };
            l.w = w;
            l.h = rows_end + pad_b;
        }
        Kind::Panel => {
            l.font_word = sc(font_px_word());
            l.font_idx = sc(font_px_idx());
            l.font_py = sc(font_px_py());
            l.font_page = sc(font_px_page());
            let f_idx = font_w(l.font_idx, 500);
            let f_bold = font_w(l.font_word, bold_w);
            let f_py = py_font(l.font_py);
            let f_page = mono(l.font_page);

            let pad_t = sc(T::P_PAD_T);
            let pad_x = sc(T::P_PAD_X);
            let ggap = sc(T::P_GRID_GAP);
            // 列数与宽度随字号自适应：大字号时加宽/降列，两字词不被截断
            let (cols, w) = panel_cols_w();
            let inner = w - pad_x * 2;
            let cell_w = (inner - ggap * (cols as i32 - 1)) / cols as i32;
            let cell_h = item_h;
            let cp = sc(T::P_CELL_PAD);
            let rows = (items.len() + cols - 1) / cols;

            for i in 0..items.len() {
                let r = i / cols;
                let c = i % cols;
                let left = pad_x + c as i32 * (cell_w + ggap);
                let right = if c == cols - 1 {
                    w - pad_x
                } else {
                    left + cell_w
                };
                let top = pad_t + r as i32 * (cell_h + ggap);
                let rect = RECT {
                    left,
                    top,
                    right,
                    bottom: top + cell_h,
                };
                let nw = tw(hdc, f_idx, &(i + 1).to_string());
                let num = RECT {
                    left: left + cp,
                    top,
                    right: left + cp + nw,
                    bottom: top + cell_h,
                };
                let wl = left + cp + nw + gap;
                let word = RECT {
                    left: wl,
                    top,
                    right: right - cp,
                    bottom: top + cell_h,
                };
                let ww_b = item_width(hdc, &items[i], l.font_word, f_bold, bold_w);
                let uw = (ww_b.min(word.right - wl)).max(0);
                l.rects.push(rect);
                l.num_rects.push(num);
                l.word_rects.push(word);
                l.word_w.push(uw);
                l.pin_cx.push(0);
            }
            // 面板网格里不画置顶钉子（只影响排序与宽度计算，面板宽度固定）
            l.pinned = vec![false; items.len()];

            let grid_bottom =
                pad_t + rows as i32 * cell_h + (rows as i32 - 1).max(0) * ggap;
            let foot_top = grid_bottom + sc(T::P_FOOT_MT);
            let foot_h = sc(T::P_FOOT_H);
            let h = foot_top + foot_h;
            l.foot = RECT {
                left: pad_x,
                top: foot_top,
                right: w - pad_x,
                bottom: h,
            };

            // 底栏：组字串（左）+ 翻页器（右，始终显示）
            let cy = (foot_top + 1 + h) / 2;
            let ftx = pad_x + sc(4);
            l.py_draw = !spelling.is_empty();
            let py_w = if l.py_draw { tw(hdc, f_py, &disp) } else { 0 };
            let py_top = foot_top + 1;
            let en = l.en_badge && l.py_draw;
            let en_w = sc(18);
            let en_gap = sc(8);
            // 底栏拼音串中心线对准首选项词条中心（与单栏/双行同一约定）
            let py_min_left = if en { ftx + en_w + en_gap } else { ftx };
            let py_left = py_center_left(first_word_center(&l), py_w, py_min_left);
            if en {
                l.en_rect = RECT {
                    left: ftx,
                    top: py_top,
                    right: ftx + en_w,
                    bottom: h,
                };
            }

            l.pager = true;
            l.page_draw = true;
            let pt = page_text(page, is_last);
            let pw = tw(hdc, f_page, &pt);
            let btn = sc(T::P_PGBTN);
            let g4 = sc(4);
            let right = w - pad_x - sc(2);
            let total = btn + g4 + pw + g4 + btn;
            let x0 = right - total;
            let btop = cy - btn / 2;

            // 组字串放不下时截断并在尾部渐隐，不压到右侧翻页器
            let py_limit = x0 - sc(6);
            let want = py_left + py_w + sc(2);
            let (py_right, end_caret) = if l.py_draw && want > py_limit {
                l.py_fade = true;
                (py_limit, (py_limit - cw).max(py_left))
            } else {
                (want, want)
            };
            let cur_w = if l.py_draw { tw(hdc, f_py, &spelling_display_prefix(spelling, l.cur)) } else { 0 };
            let caret_left = if l.py_draw {
                if l.py_fade && l.cur >= spelling.len() { end_caret }
                else { (py_left + cur_w).min((py_right - cw).max(py_left)) }
            } else { end_caret };
            l.py_rect = RECT {
                left: py_left,
                top: py_top,
                right: py_right,
                bottom: h,
            };
            l.py_caret = RECT {
                left: caret_left,
                top: cy - ch / 2,
                right: caret_left + cw,
                bottom: cy - ch / 2 + ch,
            };
            l.prev = RECT {
                left: x0,
                top: btop,
                right: x0 + btn,
                bottom: btop + btn,
            };
            l.next = RECT {
                left: right - btn,
                top: btop,
                right,
                bottom: btop + btn,
            };
            l.page_rect = RECT {
                left: x0 + btn + g4,
                top: py_top,
                right: x0 + btn + g4 + pw,
                bottom: h,
            };

            l.w = w;
            l.h = h;
        }
        Kind::Vertical => {
            let word_px = ((fs as f64 * 19.0 / 21.0).round() as i32).max(11);
            let idx_px = ((word_px as f64 * 15.0 / 19.0).round() as i32).max(8);
            l.font_word = sc(word_px);
            l.font_idx = sc(idx_px);
            l.font_py = sc(font_px_py());
            l.font_page = sc(11);
            let f_idx = font_w(l.font_idx, 500);
            let f_word = font(l.font_word);
            let f_bold = font_w(l.font_word, bold_w);

            let row_h = sc(T::V_ROW_H.max(word_px + 15));
            let pad_x = sc(T::V_PAD_X);
            let pad_y = sc(T::V_PAD_Y);
            let ipad = pad_item;
            let pag_h = if pager { sc(T::V_PAGER_H) } else { 0 };

            let mut col_w = sc(T::V_MIN_W);
            for (i, it) in items.iter().enumerate() {
                let extra = if pins[i] { pin_w + pin_gap } else { 0 };
                let nw = tw(hdc, f_idx, &(i + 1).to_string());
                let ww_n = item_width(hdc, it, l.font_word, f_word, theme::font_weight());
                let ww_b = item_width(hdc, it, l.font_word, f_bold, bold_w);
                let ww = ww_n.max(ww_b);
                col_w = col_w.max(ipad * 2 + nw + gap + extra + ww);
            }
            let w = col_w + pad_x * 2;
            let h = pad_y * 2 + row_h * items.len() as i32 + pag_h;
            for i in 0..items.len() {
                let top = pad_y + row_h * i as i32;
                let r = RECT {
                    left: pad_x,
                    top,
                    right: pad_x + col_w,
                    bottom: top + row_h,
                };
                let extra = if pins[i] { pin_w + pin_gap } else { 0 };
                let nw = tw(hdc, f_idx, &(i + 1).to_string());
                let ww_n = item_width(hdc, &items[i], l.font_word, f_word, theme::font_weight());
                let ww_b = item_width(hdc, &items[i], l.font_word, f_bold, bold_w);
                let ww = ww_n.max(ww_b);
                let wl = r.left + ipad + nw + gap + extra;
                let num = RECT {
                    left: r.left + ipad,
                    top,
                    right: r.left + ipad + nw,
                    bottom: top + row_h,
                };
                let word = RECT {
                    left: wl,
                    top,
                    right: wl + ww,
                    bottom: top + row_h,
                };
                l.rects.push(r);
                l.num_rects.push(num);
                l.word_rects.push(word);
                l.word_w.push(ww_b);
                l.pin_cx.push(if pins[i] {
                    r.left + ipad + nw + gap + pin_w / 2
                } else {
                    0
                });
            }
            l.w = w;
            l.h = h;
            let cx = w / 2;
            let zone = sc(28);
            l.prev = RECT {
                left: cx - zone,
                top: h - pag_h,
                right: cx - sc(4),
                bottom: h,
            };
            l.next = RECT {
                left: cx + sc(4),
                top: h - pag_h,
                right: cx + zone,
                bottom: h,
            };
        }
    }
    l
}

fn measure(st: &State) -> Layout {
    let Some(h) = hwnd() else {
        return Layout::default();
    };
    // 缩放由调用方保证（refresh_window 用目标屏 DPI 对齐，其余路径窗口已在目标屏）：
    // 这里不能调 sync_dpi(h)——窗口尚未移到目标屏时会用旧屏 DPI 覆盖刚对齐的缩放
    unsafe {
        let dc = GetDC(Some(h));
        let l = compute_layout(dc, &st.items, &st.spelling, st.page, st.is_last, st.x, st.y);
        ReleaseDC(Some(h), dc);
        l
    }
}

// ---------------------------------------------------------------- 命中测试

fn rect_contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn hit_test(st: &State, x: i32, y: i32) -> Hit {
    let l = &st.layout;
    // rects 只含实际显示的项（一行放不下时截断收进「更多」），不能要求它与 items 等长
    if st.items.is_empty() || l.rects.is_empty() || l.items_len != st.items.len() {
        return Hit::None;
    }
    match l.kind {
        Kind::Panel => {
            // 翻页按钮：不可用时不算命中（不出现悬停底）
            if st.page > 0 && rect_contains(&l.prev, x, y) {
                return Hit::PagerPrev;
            }
            if !st.is_last && rect_contains(&l.next, x, y) {
                return Hit::PagerNext;
            }
        }
        Kind::Vertical => {
            if l.pager {
                if rect_contains(&l.prev, x, y) {
                    return Hit::PagerPrev;
                }
                if rect_contains(&l.next, x, y) {
                    return Hit::PagerNext;
                }
            }
        }
        _ => {
            // 已在最后一页：更多按钮禁用（不出现悬停底/按下态，绘制也为灰化）
            if !st.is_last && rect_contains(&l.more, x, y) {
                return Hit::More;
            }
        }
    }
    for (i, r) in l.rects.iter().enumerate() {
        if rect_contains(r, x, y) {
            return Hit::Item(i);
        }
    }
    Hit::None
}

// ---------------------------------------------------------------- 绘制

/// 纯色矩形填充（GDI）：光标竖线、选中批注线这类 1~2px 高的直条用 GDI 直接填，
/// 避免每帧为它付一次 GDI+ 路径调用（首次 ≈0.85ms、其余 ≈0.3ms）。
fn fill_rect_color(dc: HDC, r: &RECT, c: (u8, u8, u8)) {
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    unsafe {
        let br = CreateSolidBrush(rgb(c));
        FillRect(dc, r, br);
        let _ = DeleteObject(br.into());
    }
}

/// 候选窗单行文字绘制：统一走 DirectWrite 灰度抗锯齿（与 emoji/设置界面同一套字形光栅化），
/// `bg=Some(底色)` 时按（文本/字号/字重/字体/颜色/底色/对齐）缓存位图；DirectWrite 失败退回 GDI。
fn draw_gdi(
    dc: HDC,
    s: &str,
    rc: RECT,
    f: HFONT,
    fg: (u8, u8, u8),
    align: DRAW_TEXT_FORMAT,
    bg: Option<(u8, u8, u8)>,
) {
    if s.is_empty() {
        return;
    }
    let dw_align = if align == DT_CENTER {
        crate::emojitext::ALIGN_CENTER
    } else if align == DT_RIGHT {
        crate::emojitext::ALIGN_RIGHT
    } else {
        crate::emojitext::ALIGN_LEFT
    };
    if let Some((px, weight, face)) = font_dw_meta(f) {
        if crate::emojitext::draw_text(dc, s, rc, px, weight, &face, fg, dw_align, bg) {
            return;
        }
    }
    let mut r = rc;
    let mut w: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let old = SelectObject(dc, f.into());
        SetTextColor(dc, rgb(fg));
        DrawTextW(
            dc,
            &mut w[..],
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | align,
        );
        SelectObject(dc, old);
    }
}

/// 纯 GDI 单行绘制（多行候选逐行用）：不走 DirectWrite。
/// DirectWrite 排版把全角数字按半角宽排，月历网格会错列；GDI 下全角数字与汉字等宽（量宽同源）。
fn draw_gdi_line(dc: HDC, s: &str, rc: RECT, f: HFONT, fg: (u8, u8, u8)) {
    if s.is_empty() {
        return;
    }
    let mut r = rc;
    let mut w: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let old = SelectObject(dc, f.into());
        SetTextColor(dc, rgb(fg));
        DrawTextW(
            dc,
            &mut w[..],
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX,
        );
        SelectObject(dc, old);
    }
}

/// 候选项正文：全部文字走 DirectWrite 灰度 AA（`face` 取字体句柄对应的字体族），失败退回 GDI。
/// `bg` 为该项底色（有悬停/按下底色时传 None）：同底色下结果走位图缓存。
fn draw_word(
    dc: HDC,
    item: &str,
    rc: RECT,
    f: HFONT,
    px: i32,
    weight: u32,
    fg: (u8, u8, u8),
    bg: Option<(u8, u8, u8)>,
    line_h: i32,
) {
    let _ = (px, weight);
    let mut item = item;
    if item.is_empty() {
        return;
    }
    if item.contains('\n') {
        let n = item.matches('\n').count() + 1;
        let avail_h = (rc.bottom - rc.top).max(0);
        if line_h > 0 && avail_h >= n as i32 * line_h {
            // 多行候选块（日历月历等）：逐行 GDI 单行排版绘制，行高固定；
            // 不走 DirectWrite（它按半角宽排全角数字，月历会错列）
            let mut y = rc.top;
            for ln in item.split('\n') {
                let lr = RECT {
                    left: rc.left,
                    top: y,
                    right: rc.right,
                    bottom: y + line_h,
                };
                draw_gdi_line(dc, ln, lr, f, fg);
                y += line_h;
            }
            return;
        }
        // 固定格子形态（面板/竖排）放不下多行：只画首行，沿用单行截断
        item = item.split('\n').next().unwrap_or("");
        if item.is_empty() {
            return;
        }
    }
    if let Some((fpx, fw, face)) = font_dw_meta(f) {
        if crate::emojitext::draw_text(
            dc,
            item,
            rc,
            fpx,
            fw,
            &face,
            fg,
            crate::emojitext::ALIGN_LEFT,
            bg,
        ) {
            return;
        }
    }
    let mut r = rc;
    let mut w: Vec<u16> = item.encode_utf16().collect();
    unsafe {
        let old = SelectObject(dc, f.into());
        SetTextColor(dc, rgb(fg));
        DrawTextW(
            dc,
            &mut w[..],
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, old);
    }
}

// —— 小图形位图缓存（shapes.rs）：候选窗每帧要画的小图形（悬停底、焦点环、折角、图钉）
// 首帧用 GDI+ 渲染进 DIB 缓存，之后每帧一次 BitBlt，热路径不再有任何 GDI+ 调用 ——

const SK_ROUND_FILL: u8 = 1;
const SK_ROUND_STROKE: u8 = 2;
const SK_CHEV: u8 = 3;
const SK_PIN: u8 = 4;

/// 浮点几何参数按 1/16 像素量化入缓存键
fn q16(v: f32) -> i32 {
    (v * 16.0).round() as i32
}

/// 圆角纯色底（悬停/按下/按钮底）：底色是窗口表面色，圆角外像素与表面色一致。
fn round_fill(dc: HDC, r: RECT, radius: i32, color: (u8, u8, u8), bg: (u8, u8, u8)) {
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if w <= 0 || h <= 0 {
        return;
    }
    let key = SKey::new(SK_ROUND_FILL, &[radius], color, bg);
    shapes::shape(dc, r.left, r.top, w, h, key, |g| {
        g.round_rect(0.0, 0.0, w as f32, h as f32, radius as f32, Some(argb(color)), None);
    });
}

/// 圆角描边（焦点环）：`pen_q` = 线宽×4；位图四周留 2px，避免抗锯齿边缘被裁。
fn round_stroke(dc: HDC, r: RECT, radius: i32, pen_q: i32, color: (u8, u8, u8), bg: (u8, u8, u8)) {
    let pad = 2;
    let w0 = r.right - r.left;
    let h0 = r.bottom - r.top;
    if w0 <= 0 || h0 <= 0 {
        return;
    }
    let (w, h) = (w0 + pad * 2, h0 + pad * 2);
    let key = SKey::new(SK_ROUND_STROKE, &[radius, pen_q], color, bg);
    shapes::shape(dc, r.left - pad, r.top - pad, w, h, key, |g| {
        g.round_rect(
            pad as f32,
            pad as f32,
            (pad + w0) as f32,
            (pad + h0) as f32,
            radius as f32,
            None,
            Some((argb(color), pen_q as f32 / 4.0)),
        );
    });
}

/// 折角/尖角图标（`dir` = -1 左尖角、+1 右尖角、0 向下折角）；(cx, cy) 为尖角中心，
/// 半像素偏移入缓存键以保持与直接 GDI+ 绘制相同的子像素位置。
fn chevron_bitmap(
    dc: HDC,
    cx: f32,
    cy: f32,
    dir: i32,
    w: f32,
    hh: f32,
    pen: f32,
    color: (u8, u8, u8),
    bg: (u8, u8, u8),
) {
    let span_x = if dir == 0 { 2.0 * w } else { w };
    let bw = (span_x + pen).ceil() as i32 + 3;
    let bh = (2.0 * hh + pen).ceil() as i32 + 3;
    let x0 = (cx - bw as f32 / 2.0).floor() as i32;
    let y0 = (cy - bh as f32 / 2.0).floor() as i32;
    let fx = ((cx - x0 as f32) * 2.0).round() as i32;
    let fy = ((cy - y0 as f32) * 2.0).round() as i32;
    let key = SKey::new(SK_CHEV, &[dir, fx, fy, q16(w), q16(hh), q16(pen)], color, bg);
    shapes::shape(dc, x0, y0, bw, bh, key, |g| {
        let rcx = fx as f32 / 2.0;
        let rcy = fy as f32 / 2.0;
        let pts: [(f32, f32); 3] = if dir == 0 {
            [(rcx - w, rcy - hh), (rcx, rcy + hh), (rcx + w, rcy - hh)]
        } else {
            let tip = rcx + dir as f32 * w / 2.0;
            let back = rcx - dir as f32 * w / 2.0;
            [(back, rcy - hh), (tip, rcy), (back, rcy + hh)]
        };
        g.polyline(&pts, false, None, Some((argb(color), pen.max(1.0))));
    });
}

/// 向下折角（「更多」按钮图标）。
fn chevron_down_bitmap(dc: HDC, cx: f32, cy: f32, color: (u8, u8, u8), bg: (u8, u8, u8)) {
    let s = scale() as f32;
    let hw = 3.5 * s;
    let hh = 1.8 * s;
    let pen = (1.3 * s).max(1.0);
    chevron_bitmap(dc, cx, cy, 0, hw, hh, pen, color, bg);
}

/// 图钉图标（置顶标记）：横帽 + 上宽下窄钉身 + 竖直尖针。`cx` 为水平中心，`cy` 为垂直中心。
/// 置顶小钉：11×12 的细线图钉（线宽 1.15，无实心块），中性墨色——
/// 朱砂只留给输入光标、组字下划线、选中候选的序号/批注线、状态栏激活键，钉子不抢色。
/// 造型：扁圆角钉帽（描边）+ 收窄的钉身（描边）+ 细针尖，居中放在序号与词之间。
fn draw_pin_gfx(g: &Gfx, x: f32, y: f32, color: (u8, u8, u8), s: f32) {
    let c = argb(color);
    let pen = (1.15 * s).max(1.0);
    // 钉帽：扁圆角胶囊（描边，高 3.2、宽 9）
    g.round_rect(
        x - 4.5 * s,
        y - 5.9 * s,
        x + 4.5 * s,
        y - 2.7 * s,
        1.5 * s,
        None,
        Some((c, pen)),
    );
    // 钉身：上宽下窄的梯形（描边，上沿接在钉帽下沿）
    g.polyline(
        &[
            (x - 2.5 * s, y - 2.7 * s),
            (x - 1.1 * s, y + 2.5 * s),
            (x + 1.1 * s, y + 2.5 * s),
            (x + 2.5 * s, y - 2.7 * s),
        ],
        false,
        None,
        Some((c, pen)),
    );
    // 针尖：短竖线
    g.line(x, y + 2.5 * s, x, y + 5.9 * s, c, pen);
}

/// 整枚图钉画进一张小位图缓存（中心 (cx, cy) 为整数像素）。
fn pin_bitmap(dc: HDC, cx: i32, cy: i32, color: (u8, u8, u8), s: f32, bg: (u8, u8, u8)) {
    let pen = (1.15 * s).max(1.0);
    let hw = 4.5 * s + pen / 2.0 + 1.5;
    let hh = 5.9 * s + pen / 2.0 + 1.5;
    let bw = (hw * 2.0).ceil() as i32;
    let bh = (hh * 2.0).ceil() as i32;
    let x0 = cx - bw / 2;
    let y0 = cy - bh / 2;
    let key = SKey::new(SK_PIN, &[q16(s)], color, bg);
    shapes::shape(dc, x0, y0, bw, bh, key, |g| {
        draw_pin_gfx(g, (cx - x0) as f32, (cy - y0) as f32, color, s);
    });
}

/// 展开面板底栏的翻页按钮：24×24、圆角 8；禁用时整枚淡化（35%），无悬停底。
fn draw_pgbtn(
    dc: HDC,
    t: theme::Tokens,
    r: RECT,
    enabled: bool,
    hover: bool,
    press: bool,
    right: bool,
) {
    let s = scale() as f32;
    let rad = sc(T::P_PGBTN_RADIUS);
    let bg = if !enabled {
        None
    } else if press {
        Some(t.press)
    } else if hover {
        Some(t.hover)
    } else {
        None
    };
    if let Some(c) = bg {
        round_fill(dc, r, rad, c, t.surface);
    }
    let under = bg.unwrap_or(t.surface);
    let col = if !enabled {
        mixc(t.surface, t.ink2, 0.35)
    } else if hover || press {
        t.ink
    } else {
        t.ink2
    };
    let cx = (r.left + r.right) as f32 / 2.0;
    let cy = (r.top + r.bottom) as f32 / 2.0;
    chevron_bitmap(
        dc,
        cx,
        cy,
        if right { 1 } else { -1 },
        3.25 * s,
        3.25 * s,
        (1.15 * s).max(1.0),
        col,
        under,
    );
}

/// 候选窗绘制剖析开关：环境变量 ZIME_PROFILE 存在时，每帧把各段耗时写进 server.log
/// （`WINP refresh ...` / `WINP paint ...`）。默认关闭，一次 OnceLock 读取。
fn prof_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ZIME_PROFILE").is_some())
}

/// 离屏后缓冲：整帧先画进这块 32 位 DIB，最后一次 BitBlt 贴到窗口 DC。
/// 之前直接画窗口 DC：每键重绘要十几毫秒，期间系统会把「铺好底、还没画完字」的中间态
/// 合成出去，看起来就是候选窗每按一键闪一下。
struct BackBuf {
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    /// DIB 像素起点（top-down，32 位 BGRX；每帧渲染完把 alpha 字节刷成 255）
    bits: *mut u32,
    cap_w: i32,
    cap_h: i32,
}

impl Drop for BackBuf {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.mem, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem);
        }
    }
}

thread_local! {
    static BACK: RefCell<Option<BackBuf>> = const { RefCell::new(None) };
    /// 最近一次上屏的几何（x, y, w, h）：动画帧、悬停/光标重绘按它重放
    static VIEW: Cell<(i32, i32, i32, i32)> = const { Cell::new((0, 0, 0, 0)) };
    /// 当前整窗不透明度（0..255，已经过用户不透明度换算）
    static CUR_ALPHA: Cell<u8> = const { Cell::new(255) };
    /// 候选窗指向小三角：(是否在光标上方 → 三角画在窗底朝下, 三角中心 x（窗内坐标）)
    static ARROW_INFO: RefCell<Option<(bool, i32)>> = const { RefCell::new(None) };
}

/// 确保后缓冲至少能放下 `w×hgt`（只增不缩，避免尺寸来回变时反复建位图）。
fn ensure_back(w: i32, hgt: i32) -> bool {
    BACK.with(|c| {
        let mut b = c.borrow_mut();
        if let Some(bb) = b.as_ref() {
            if bb.cap_w >= w && bb.cap_h >= hgt {
                return true;
            }
        }
        // 先释放旧缓冲再建新：同一时刻只占一块 DIB
        *b = None;
        let (nw, nh) = (w.max(640), hgt.max(120));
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
                    *b = Some(BackBuf {
                        mem,
                        bmp,
                        old,
                        bits: bits as *mut u32,
                        cap_w: nw,
                        cap_h: nh,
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

/// 首帧预热（窗口线程启动时调用一次）：按光标所在屏的缩放预建离屏缓冲，
/// 并在窗口 DC 上把候选窗用到的几种字体与常用字串量一遍。
/// 把「首次弹窗」才发生的 DIB 创建、字体选入与 GDI 字形缓存冷启动提前到启动期，
/// 降低第一次按拼音时的首帧延迟（后续帧沿用已建好的缓冲与缓存）。
fn warmup_first_frame(h: HWND) {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        let _ = sync_dpi_at(pt.x, pt.y);
    }
    let _ = ensure_back(sc(720), sc(420));
    let dc = unsafe { GetDC(Some(h)) };
    if dc.0.is_null() {
        return;
    }
    let f_word = font(sc(font_px_word()));
    let f_sel = font_w(sc(font_px_word()), sel_weight());
    let f_idx = font(sc(font_px_idx()));
    let f_py = py_font(sc(font_px_py()));
    let f_hint = font(sc(13));
    for (f, s) in [
        (f_word, "你好"),
        (f_sel, "你好"),
        (f_idx, "1."),
        (f_py, "nihao"),
        (f_hint, "无候选，回车可上屏拼音"),
    ] {
        unsafe {
            let old = SelectObject(dc, f.into());
            let _ = text_width(dc, s);
            SelectObject(dc, old);
        }
    }
    unsafe {
        let _ = ReleaseDC(Some(h), dc);
    }
}

/// 把当前状态整帧渲染进后缓冲（此时屏幕上还是旧画面，不会露出半成品帧）。
fn render_back(w: i32, hgt: i32) -> bool {
    if w <= 0 || hgt <= 0 || !ensure_back(w, hgt) {
        return false;
    }
    BACK.with(|c| {
        if let Some(bb) = c.borrow().as_ref() {
            paint(bb.mem, w, hgt);
            true
        } else {
            false
        }
    })
}

/// 把后缓冲前 `w×hgt` 的 alpha 字节统一刷成 255：GDI 绘制不维护 alpha 通道，
/// 而 UpdateLayeredWindow 用预乘 BGRA 做整窗合成，alpha 为 0 的像素会整块透明。
fn opaque_back(w: i32, hgt: i32) {
    BACK.with(|c| {
        if let Some(bb) = c.borrow().as_ref() {
            unsafe {
                for y in 0..hgt {
                    let row = bb.bits.add((y * bb.cap_w) as usize);
                    for x in 0..w {
                        *row.add(x as usize) |= 0xFF00_0000;
                    }
                }
            }
        }
    });
}

/// 原子上屏：位置、尺寸、内容与整窗不透明度由一次 UpdateLayeredWindow 同时生效。
/// 分层窗口若改成 SetWindowPos 改几何、再往窗口 DC 画内容分两步走，DWM 会在两步之间
/// 合成出「旧内容套新尺寸」「新内容被旧宽度裁掉」之类的过渡帧——逐键打字时窗口每键
/// 都要变宽/移位/重排，这些中间帧看起来就是候选窗一闪一闪。整帧先在离屏缓冲画好，
/// 再连同几何一次提交，屏幕上只会看到「旧帧 → 新帧」的干净切换。
fn present(h: HWND, x: i32, y: i32, w: i32, hgt: i32, alpha: u8) -> bool {
    let ok = BACK.with(|c| {
        let b = c.borrow();
        let Some(bb) = b.as_ref() else { return false };
        if bb.cap_w < w || bb.cap_h < hgt {
            return false;
        }
        let dst = POINT { x, y };
        let size = SIZE { cx: w, cy: hgt };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                h,
                None,
                Some(&dst),
                Some(&size),
                Some(bb.mem),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok()
        }
    });
    if ok {
        VIEW.with(|c| c.set((x, y, w, hgt)));
        CUR_ALPHA.with(|c| c.set(alpha));
    }
    ok
}

fn paint(dc: HDC, w: i32, hgt: i32) {
    let timing = prof_on();
    let t0 = timing.then(std::time::Instant::now);
    let st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    let rc = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: hgt,
    };
    unsafe {
        let b = bg_brush();
        FillRect(dc, &rc, b);
        SetBkMode(dc, TRANSPARENT);
    }
    // 借用 st 中的布局（原先每帧 clone 整份 Layout＝10 个 Vec 的复制）
    let computed;
    let l: &Layout = if !layout_stale(&st) {
        &st.layout
    } else {
        computed = compute_layout(dc, &st.items, &st.spelling, st.page, st.is_last, st.x, st.y);
        &computed
    };
    let t_layout = t0.map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
    // 热路径不再创建 GpGraphics、不再调用 GDI+（小图形走 shapes.rs 位图缓存）
    let t_gfx = t_layout;
    let mut t_word = 0.0f64;
    let mut t_emoji = 0.0f64;
    let t = theme::cur();
    let s = scale() as f32;
    let (ww_win, wh_win) = (w.max(l.w), hgt.max(l.h));

    // 纸面外描边（1px，圆角 12）：Win11 上由 DWM 按系统圆角描边（见 round_window），
    // 这里只在老系统（无 DWM 圆角，靠 SetWindowRgn 裁剪）时自绘，避免两套圆角叠出灰弧。
    if !DWM_ROUND.with(|c| c.get()) {
        let r = RECT {
            left: 0,
            top: 0,
            right: ww_win,
            bottom: wh_win,
        };
        round_stroke(dc, r, sc(T::WIN_RADIUS), 4, t.border, t.surface);
    }

    // 指向光标的小三角（窗内留白内的实心小三角；高对比/无动画不影响）
    if let Some((above, ax)) = ARROW_INFO.with(|c| *c.borrow()) {
        let half = sc(4);
        let hgt_tri = sc(4);
        let pts = if above {
            // 候选窗在光标上方：底边朝下指向光标
            [
                POINT { x: ax, y: hgt - sc(1) },
                POINT { x: ax - half, y: hgt - sc(1) - hgt_tri },
                POINT { x: ax + half, y: hgt - sc(1) - hgt_tri },
            ]
        } else {
            // 候选窗在光标下方：顶边朝上指向光标
            [
                POINT { x: ax, y: 1 },
                POINT { x: ax - half, y: 1 + hgt_tri },
                POINT { x: ax + half, y: 1 + hgt_tri },
            ]
        };
        unsafe {
            let br = CreateSolidBrush(rgb(t.ink3));
            let old = SelectObject(dc, HGDIOBJ(br.0));
            let _ = Polygon(dc, &pts);
            let _ = SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(br.0));
        }
    }

    // 组字串 + 光标（双行上沿 / 单行行首 / 面板底栏）
    if l.py_draw {
        CARET_RC.with(|c| c.set(l.py_caret));
        let disp = spelling_display(&st.spelling);
        // 英文态：预编辑串与光标用中性墨灰（ink3），朱砂只留给中文输入与候选选中
        let ascii = ascii_on();
        let py_fg = if ascii { t.ink3 } else { t.ink2 };
        // 中文多音节：已切分完成的前半段用较浅 ink3、当前最后一节用 ink2，
        // 让用户一眼看出正在输入哪一段；超宽截断/英文态仍整串单色绘制。
        let syls = crate::correct::split_syllables(&st.spelling);
        let mut layered = false;
        if !ascii && !l.py_fade {
            if let Some(v) = syls.as_ref() {
                if v.len() > 1 {
                    let n = v.len();
                    let prefix = format!("{}'", v[..n - 1].join("'"));
                    let last = v[n - 1];
                    let f = py_font(l.font_py);
                    let wp = tw(dc, f, &prefix);
                    let r1 = RECT { left: l.py_rect.left, right: l.py_rect.left + wp, ..l.py_rect };
                    let r2 = RECT { left: l.py_rect.left + wp, right: l.py_rect.right, ..l.py_rect };
                    draw_gdi(dc, &prefix, r1, f, t.ink3, DT_LEFT, Some(t.surface));
                    draw_gdi(dc, last, r2, f, t.ink2, DT_LEFT, Some(t.surface));
                    layered = true;
                }
            }
        }
        if !layered {
            draw_gdi(dc, &disp, l.py_rect, py_font(l.font_py), py_fg, DT_LEFT, Some(t.surface));
        }
        if l.en_rect.right > l.en_rect.left {
            draw_gdi(dc, "EN", l.en_rect, mono(sc(11)), t.ink3, DT_LEFT, Some(t.surface));
        }
        if l.py_fade {
            // 超宽被截断：右端 24px 渐隐到表面色
            let fw = sc(24).min(l.py_rect.right - l.py_rect.left);
            if fw > 0 {
                let fr = RECT {
                    left: l.py_rect.right - fw,
                    top: l.py_rect.top,
                    right: l.py_rect.right,
                    bottom: l.py_rect.bottom,
                };
                shapes::fade(dc, fr, t.surface, 0, 236);
            }
        }
        if CARET.with(|c| c.get()) {
            fill_rect_color(dc, &l.py_caret, if ascii { t.ink3 } else { t.accent });
        }
    } else {
        CARET_RC.with(|c| c.set(RECT::default()));
    }
    if l.page_draw {
        let pt = page_text(st.page, st.is_last);
        draw_gdi(dc, &pt, l.page_rect, mono(l.font_page), t.ink3, DT_RIGHT, Some(t.surface));
    }
    if matches!(l.kind, Kind::Single | Kind::SingleWrap) && l.div.right > l.div.left {
        // 纯色直角细线：GDI FillRect 与 GDI+ radius=0 填充视觉一致，省一次 GDI+ 调用（约 0.3ms/帧）
        unsafe {
            let br = CreateSolidBrush(rgb(t.line));
            FillRect(dc, &l.div, br);
            let _ = DeleteObject(br.into());
        }
    }
    // 无候选态：候选区一行 13px ink-3 提示（不弹错误框）
    if l.empty && l.hint_rect.right > l.hint_rect.left {
        draw_gdi(dc, EMPTY_HINT, l.hint_rect, font(l.font_hint), t.ink3, DT_LEFT, Some(t.surface));
    }

    let t_pre = t0.map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
    // 候选项：悬停 / 按下 / 选中（朱砂序号 + 加粗 + 2px 批注线）/ 焦点（2px 朱砂外环）
    let bold_w = sel_weight();
    for (i, item) in st.items.iter().enumerate() {
        let Some(r) = l.rects.get(i).copied() else { break };
        let sel = i == st.selected;
        let is_press = st.pressed == Hit::Item(i);
        let is_hover = st.hover == Hit::Item(i);
        // 选中项浅底（sel_fill 开关；高对比模式下 theme::sel_bg() 返回 None 不铺）
        let sel_bg = if sel { theme::sel_bg() } else { None };
        if let Some(c) = sel_bg {
            round_fill(dc, r, sc(T::ITEM_RADIUS), c, t.surface);
        }
        if is_press || is_hover {
            round_fill(
                dc,
                r,
                sc(T::ITEM_RADIUS),
                if is_press { t.press } else { t.hover },
                t.surface,
            );
        }
        // 该项实际底色（悬停/按下 > 选中浅底 > 表面色）：置顶钉子与 emoji 位图缓存键都跟它一致
        let under = if is_press {
            t.press
        } else if is_hover {
            t.hover
        } else {
            sel_bg.unwrap_or(t.surface)
        };
        // 序号（未选中 500 字重；选中变朱砂并加粗 700，与设置实时预览一致）
        if let Some(nr) = l.num_rects.get(i).copied() {
            let fg = if sel { t.accent } else { t.ink3 };
            draw_gdi(
                dc,
                &(i + 1).to_string(),
                nr,
                font_w(l.font_idx, if sel { 700 } else { 500 }),
                fg,
                DT_LEFT,
                Some(under),
            );
        }
        // 置顶钉子（面板网格内不画）
        let pinned = l.pinned.get(i).copied().unwrap_or(false);
        if pinned && l.kind != Kind::Panel {
            let pcx = l.pin_cx.get(i).copied().unwrap_or(0);
            let pcy = (r.top + r.bottom) / 2;
            pin_bitmap(dc, pcx, pcy, if sel { t.ink2 } else { t.ink3 }, s, under);
        }
        // 正文
        if let Some(wr) = l.word_rects.get(i).copied() {
            let f = if sel {
                font_w(l.font_word, bold_w)
            } else {
                font(l.font_word)
            };
            let weight = if sel { bold_w } else { theme::font_weight() };
            let item_bg = if is_press || is_hover { None } else { Some(under) };
            if timing {
                let tw = std::time::Instant::now();
                draw_word(dc, item, wr, f, l.font_word, weight, t.ink, item_bg, l.line_h);
                let dt = tw.elapsed().as_secs_f64() * 1000.0;
                if crate::emojitext::needs(item) {
                    t_emoji += dt;
                } else {
                    t_word += dt;
                }
            } else {
                draw_word(dc, item, wr, f, l.font_word, weight, t.ink, item_bg, l.line_h);
            }
            // 选中批注线：位于正文视觉下沿下方（留 3px 呼吸间距，不贴字），2px 直条（GDI 填充）。
            // 位置随字号走：行垂直中心 + 字号一半 + 1 + 3；放不下时上移贴着项底，保证 2px 完整。
            // 多行候选块（月历）不画批注线（占满整块底部会失真，选中由浅底/加粗/朱砂序号表达）。
            if sel && !item.contains('\n') {
                let uw = l.word_w.get(i).copied().unwrap_or(0);
                if uw > 0 {
                    let rh = r.bottom - r.top;
                    let pen = sc(2).max(1);
                    let mut y1 = r.top + (rh + l.font_word) / 2 + 1 + sc(3);
                    if y1 + pen > r.bottom {
                        y1 = (r.bottom - pen).max(r.top);
                    }
                    let y2 = (y1 + pen).min(r.bottom);
                    let ur = RECT {
                        left: wr.left,
                        top: y1,
                        right: wr.left + uw,
                        bottom: y2,
                    };
                    fill_rect_color(dc, &ur, theme::sel_line().unwrap_or(t.accent));
                }
            }
            // 焦点环：窗口持有键盘焦点时的选中项（outline 2px accent, offset 1 → 外扩 3）
            if st.focused && sel {
                let o = sc(3);
                let pen_q = (((2.0 * s).max(1.0)) * 4.0).round() as i32;
                let rr = RECT {
                    left: r.left - o,
                    top: r.top - o,
                    right: r.right + o,
                    bottom: r.bottom + o,
                };
                round_stroke(dc, rr, sc(T::ITEM_RADIUS) + o, pen_q, t.accent, t.surface);
            }
        }
    }

    let t_loop = t0.map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
    // 溢出渐隐（超出最大宽度时最后 24px 淡出到表面色）
    if l.fade.right > l.fade.left {
        // 预乘 alpha 位图 + AlphaBlend（按宽高缓存），热路径不再走 GDI+ 渐变
        shapes::fade(dc, l.fade, t.surface, 0, 236);
    }

    match l.kind {
        Kind::Double | Kind::Single | Kind::SingleWrap => {
            // 更多按钮：向下折角（已在最后一页时禁用灰化，无悬停/按下态）
            let r = l.more;
            if r.right > r.left {
                let can_more = !st.is_last;
                let hov = can_more && st.hover == Hit::More;
                let pr = can_more && st.pressed == Hit::More;
                let under = if pr {
                    t.press
                } else if hov {
                    t.hover
                } else {
                    t.surface
                };
                if hov || pr {
                    round_fill(dc, r, sc(T::MORE_RADIUS), under, t.surface);
                }
                let col = if !can_more {
                    // 禁用态：与面板翻页按钮的禁用淡化同一量级
                    mixc(t.surface, t.ink2, 0.35)
                } else if hov || pr {
                    t.ink
                } else {
                    t.ink3
                };
                chevron_down_bitmap(
                    dc,
                    (r.left + r.right) as f32 / 2.0,
                    (r.top + r.bottom) as f32 / 2.0,
                    col,
                    under,
                );
            }
        }
        Kind::Panel => {
            // 底栏上沿分隔线（1px，纯色直角，GDI 填充）
            if l.foot.right > l.foot.left {
                let sr = RECT {
                    left: l.foot.left,
                    top: l.foot.top,
                    right: l.foot.right,
                    bottom: l.foot.top + 1,
                };
                fill_rect_color(dc, &sr, t.line);
            }
            // 无候选态不画翻页器
            if l.pager {
                let can_prev = st.page > 0;
                let can_next = !st.is_last;
                draw_pgbtn(
                    dc,
                    t,
                    l.prev,
                    can_prev,
                    st.hover == Hit::PagerPrev,
                    st.pressed == Hit::PagerPrev,
                    false,
                );
                draw_pgbtn(
                    dc,
                    t,
                    l.next,
                    can_next,
                    st.hover == Hit::PagerNext,
                    st.pressed == Hit::PagerNext,
                    true,
                );
            }
        }
        Kind::Vertical => {
            if l.pager {
                let can_prev = st.page > 0;
                let can_next = !st.is_last;
                let off = mixc(t.surface, t.ink3, 0.38);
                let prev_hov = can_prev && st.hover == Hit::PagerPrev;
                let next_hov = can_next && st.hover == Hit::PagerNext;
                if prev_hov {
                    round_fill(dc, l.prev, sc(8), t.hover, t.surface);
                }
                if next_hov {
                    round_fill(dc, l.next, sc(8), t.hover, t.surface);
                }
                let pc = ((l.prev.left + l.prev.right) / 2, (l.prev.top + l.prev.bottom) / 2);
                let nc = ((l.next.left + l.next.right) / 2, (l.next.top + l.next.bottom) / 2);
                let cw = sc(T::CHEV_W) as f32;
                let chh = sc(T::CHEV_H) as f32 / 2.0;
                let cpen = sc(T::CHEV_PEN).max(1) as f32;
                chevron_bitmap(
                    dc,
                    pc.0 as f32,
                    pc.1 as f32,
                    -1,
                    cw,
                    chh,
                    cpen,
                    if can_prev { t.ink2 } else { off },
                    if prev_hov { t.hover } else { t.surface },
                );
                chevron_bitmap(
                    dc,
                    nc.0 as f32,
                    nc.1 as f32,
                    1,
                    cw,
                    chh,
                    cpen,
                    if can_next { t.ink2 } else { off },
                    if next_hov { t.hover } else { t.surface },
                );
            }
        }
    }
    if let Some(t0) = t0 {
        let (gdi_first, gdi_rest, gdi_n) = crate::gfx::prof_take();
        let (sk_hit, sk_miss) = shapes::prof_take();
        let (emo_hit, emo_miss) = crate::emojitext::prof_totals();
        crate::log(&format!(
            "WINP paint total={:.3} layout={:.3} gfx={:.3} pre={:.3} loop={:.3} word={:.3} emoji={:.3} gdi1={:.3} gdir={:.3} gdi_n={} sk_hit={} sk_miss={} emo_hit={} emo_miss={}",
            t0.elapsed().as_secs_f64() * 1000.0,
            t_layout,
            t_gfx - t_layout,
            t_pre,
            t_loop - t_pre,
            t_word,
            t_emoji,
            gdi_first,
            gdi_rest,
            gdi_n,
            sk_hit,
            sk_miss,
            emo_hit,
            emo_miss
        ));
    }
}

// ---------------------------------------------------------------- 刷新窗口

fn start_caret_timer(h: HWND) {
    // 系统关了界面动画（或高对比）时不做光标闪烁：保持常亮，不启定时器
    if theme::reduced_motion() {
        if TIMER_ON.with(|c| c.get()) {
            unsafe {
                let _ = KillTimer(Some(h), TIMER_CARET);
            }
            TIMER_ON.with(|c| c.set(false));
        }
        CARET.with(|c| c.set(true));
        return;
    }
    if !TIMER_ON.with(|c| c.get()) {
        unsafe {
            SetTimer(Some(h), TIMER_CARET, 530, None);
        }
        TIMER_ON.with(|c| c.set(true));
    }
}

fn stop_caret_timer(h: HWND) {
    if TIMER_ON.with(|c| c.get()) {
        unsafe {
            let _ = KillTimer(Some(h), TIMER_CARET);
        }
        TIMER_ON.with(|c| c.set(false));
    }
}

/// 出现动效：120ms 内自下（+4px）上移到位并淡入（ease-out）。
fn start_show_anim(h: HWND) {
    // 出现动画接管整窗透明度：先收掉可能还在跑的内容淡入 / 隐藏淡出
    FADE_OUT.with(|c| c.set(false));
    if FADE_T0.with(|c| c.borrow_mut().take()).is_some() {
        unsafe {
            let _ = KillTimer(Some(h), TIMER_FADE);
        }
    }
    ANIM_T0.with(|c| *c.borrow_mut() = Some(std::time::Instant::now()));
    ANIM_DY.with(|c| c.set(-999));
    // 定时器必须建成功，否则首帧透明度 0 后再无消息推动动画，窗口会一直停在透明；
    // 建不起来时放弃动画，直接把整窗恢复满不透明。
    let timer_ok = unsafe { SetTimer(Some(h), TIMER_SHOW, 15, None) } != 0;
    if !timer_ok {
        ANIM_T0.with(|c| *c.borrow_mut() = None);
        ANIM_DY.with(|c| c.set(-999));
        let (x, y, w, hgt) = VIEW.with(|c| c.get());
        if w > 0 && hgt > 0 {
            let _ = present(h, x, y, w, hgt, theme::with_opacity(255));
        }
        return;
    }
    tick_show_anim(h);
}

fn tick_show_anim(h: HWND) {
    let Some(t0) = ANIM_T0.with(|c| *c.borrow()) else {
        // 定时器已结束后的陈旧消息：只要不在淡入/淡出中，就把不透明度拉回满值兜底
        if FADE_T0.with(|c| c.borrow().is_none()) && !FADE_OUT.with(|c| c.get()) {
            let (x, y, w, hgt) = VIEW.with(|c| c.get());
            if w > 0 && hgt > 0 {
                let _ = present(h, x, y, w, hgt, theme::with_opacity(255));
            }
        }
        return;
    };
    let elapsed = t0.elapsed().as_millis() as u32;
    let t = (elapsed as f32 / SHOW_MS as f32).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t) * (1.0 - t);
    let (base_x, base_y, w, hgt) = WIN_GEO.with(|c| {
        let c = c.borrow();
        (c.x, c.y, c.w, c.h)
    });
    let rise = (SHOW_RISE as f64 * scale()).round() as i32;
    let dy = ((1.0 - ease) * rise as f32).round() as i32;
    let alpha = theme::with_opacity((ease * 255.0).round().clamp(0.0, 255.0) as u8);
    if w > 0 && hgt > 0 {
        let _ = present(h, base_x, base_y + dy, w, hgt, alpha);
    }
    if t >= 1.0 {
        ANIM_T0.with(|c| *c.borrow_mut() = None);
        unsafe {
            let _ = KillTimer(Some(h), TIMER_SHOW);
        }
        // 显式写回满不透明：不依赖最后一帧计算值，避免任何取整/配置边界导致停在半透明
        if w > 0 && hgt > 0 {
            let _ = present(h, base_x, base_y, w, hgt, theme::with_opacity(255));
        }
    }
}

fn stop_show_anim(h: HWND) {
    ANIM_T0.with(|c| *c.borrow_mut() = None);
    unsafe {
        let _ = KillTimer(Some(h), TIMER_SHOW);
    }
    let (x, y, w, hgt) = VIEW.with(|c| c.get());
    if w > 0 && hgt > 0 {
        let _ = present(h, x, y, w, hgt, theme::with_opacity(255));
    }
}

/// 翻页内容淡入：80ms 内从 FADE_FROM 透明度渐亮到满不透明（受「减弱动态效果」约束）。
fn start_fade_in(h: HWND) {
    if theme::reduced_motion() || ANIM_T0.with(|c| c.borrow().is_some()) {
        return;
    }
    FADE_OUT.with(|c| c.set(false));
    FADE_T0.with(|c| *c.borrow_mut() = Some(std::time::Instant::now()));
    unsafe {
        SetTimer(Some(h), TIMER_FADE, 15, None);
    }
    tick_fade(h);
}

/// 隐藏淡出：80ms 内把整窗透明度压到 0，结束后才真正 ShowWindow(SW_HIDE)。
/// 返回 false 表示系统关了动画，调用方应直接隐藏。
fn start_hide_fade(h: HWND) -> bool {
    if theme::reduced_motion() {
        return false;
    }
    FADE_OUT.with(|c| c.set(true));
    FADE_T0.with(|c| *c.borrow_mut() = Some(std::time::Instant::now()));
    unsafe {
        SetTimer(Some(h), TIMER_FADE, 15, None);
    }
    tick_fade(h);
    true
}

fn tick_fade(h: HWND) {
    let Some(t0) = FADE_T0.with(|c| *c.borrow()) else { return };
    let out = FADE_OUT.with(|c| c.get());
    let ms = if out { HIDE_MS } else { FADE_MS };
    let t = (t0.elapsed().as_millis() as f32 / ms as f32).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t) * (1.0 - t);
    let alpha = theme::with_opacity(if out {
        ((1.0 - ease) * 255.0).round().clamp(0.0, 255.0) as u8
    } else {
        (FADE_FROM as f32 + (255.0 - FADE_FROM as f32) * ease)
            .round()
            .clamp(0.0, 255.0) as u8
    });
    let (x, y, w, hgt) = VIEW.with(|c| c.get());
    if w > 0 && hgt > 0 {
        let _ = present(h, x, y, w, hgt, alpha);
    }
    if t >= 1.0 {
        FADE_T0.with(|c| *c.borrow_mut() = None);
        unsafe {
            let _ = KillTimer(Some(h), TIMER_FADE);
        }
        if out {
            // 淡出完毕：真正隐藏窗口
            FADE_OUT.with(|c| c.set(false));
            WIN_GEO.with(|g| g.borrow_mut().shown = false);
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

fn refresh_window() {
    let Some(h) = hwnd() else { return };
    let timing = prof_on();
    let t0 = timing.then(std::time::Instant::now);
    let mut t_measure = 0.0f64;
    let mut st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    if !st.visible {
        stop_caret_timer(h);
        if FADE_OUT.with(|c| c.get()) {
            return; // 隐藏淡出进行中：交给 TIMER_FADE 收尾
        }
        stop_show_anim(h);
        let was_shown = WIN_GEO.with(|g| g.borrow().shown);
        if was_shown {
            if start_hide_fade(h) {
                return;
            }
            WIN_GEO.with(|g| g.borrow_mut().shown = false);
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        return;
    }
    // 刚从隐藏态被重新叫出来：取消可能还在跑的隐藏淡出（满不透明由下面统一上屏恢复）
    if FADE_OUT.with(|c| c.replace(false)) {
        FADE_T0.with(|c| *c.borrow_mut() = None);
        unsafe {
            let _ = KillTimer(Some(h), TIMER_FADE);
        }
    }
    // 内容淡入标记（翻页后由 update_items 置位）：本帧消费掉
    let want_fade = STATE
        .lock()
        .ok()
        .and_then(|mut g| g.as_mut().map(|s| std::mem::replace(&mut s.fade_in, false)))
        .unwrap_or(false);
    // 多屏不同缩放：先把缩放对齐到候选窗落点所在屏幕（隐藏期间 GetDpiForWindow
    // 还是上一块屏的 DPI），再量布局；否则量出来的尺寸按错屏幕的缩放算
    let (mut ax, mut ay) = (st.x, st.y);
    if ax == 0 && ay == 0 {
        WIN_GEO.with(|cell| {
            let c = cell.borrow();
            if c.shown {
                ax = c.x;
                ay = c.y;
            }
        });
    }
    sync_dpi_at(ax, ay);
    if layout_stale(&st) {
        let tm = std::time::Instant::now();
        let l = Arc::new(measure(&st));
        t_measure = tm.elapsed().as_secs_f64() * 1000.0;
        if let Ok(mut g) = STATE.lock() {
            if let Some(s) = g.as_mut() {
                if Arc::ptr_eq(&s.items, &st.items) || s.items == st.items {
                    s.layout = Arc::clone(&l);
                }
            }
        }
        st.layout = l;
    }
    let (w, hgt) = (st.layout.w, st.layout.h);
    if w <= 0 || hgt <= 0 {
        return;
    }
    start_caret_timer(h);
    unsafe {
        // 以光标所在的显示器为准（多屏时不再只看主屏）：限定在该显示器的可用工作区
        // （扣掉任务栏），放不下就贴边 / 翻到光标上方。
        // 双保险：若服务误传了 (0,0)，前面已沿用窗口上一次的位置，绝不贴屏幕左上角。
        let (sx, sy) = (ax, ay);
        let wa = work_area(sx, sy);
        // 单行形态（紧凑 / 折行）：把首选项词条（划红线的候选字/词）的水平中心对准
        // 预编辑拼音串中心，正落在拼音串下方，减少极速输入时的眼动（双行/面板在窗内
        // 把拼音串画到首选项中心线上，见 py_center_left）。拿不到拼音串中心或首选项
        // 宽度时退回旧行为（左上角贴光标右下角）。
        let want_x = single_want_x(st.layout.kind, st.cx, &st.layout, sx);
        let (x, y) = clamp_candidate_pos(want_x, sy, w, hgt, sc(28), wa);
        let (fresh, need_rgn) = WIN_GEO.with(|cell| {
            let c = cell.borrow();
            (!c.shown, c.rgn_w != w || c.rgn_h != hgt)
        });
        // 系统关了界面动画（reduced_motion）时不做出现动效：直接满不透明显示
        let animate = !theme::reduced_motion();
        // 出现动效（自下上移淡入）还没跑完就继续输入：窗口已显示，新一帧按新几何整帧上屏前
        // 先收掉旧动效，否则后续定时器帧会拿新布局按旧动画基准再位移一次，连打时看起来一跳。
        if !fresh && ANIM_T0.with(|c| c.borrow().is_some()) {
            ANIM_T0.with(|c| *c.borrow_mut() = None);
            let _ = KillTimer(Some(h), TIMER_SHOW);
        }
        // 指向光标的小三角：候选窗在光标下方（y≈sy）时画顶部朝上；翻到光标上方时画底部朝下。
        // 位置取光标/组字串中心并夹在圆角内侧，只画在窗内预留的上下留白里，不改变窗口几何与热区。
        let above = y < sy - 1;
        let target_sx = if matches!(st.layout.kind, Kind::Single | Kind::SingleWrap) {
            st.cx.unwrap_or(st.x)
        } else {
            st.x
        };
        let half = sc(4);
        let ax = (target_sx - x).clamp(sc(T::WIN_RADIUS) + half, (w - sc(T::WIN_RADIUS) - half).max(sc(T::WIN_RADIUS) + half));
        ARROW_INFO.with(|c| *c.borrow_mut() = Some((above, ax)));
        // 1) 整帧离屏渲染：这一步最耗时（文字/图形），期间屏幕上仍是旧画面
        if render_back(w, hgt) {
            opaque_back(w, hgt);
        }
        // 2) 记录本帧几何：出现动效按它做上移，后续动画帧也按它重放
        WIN_GEO.with(|cell| {
            let mut c = cell.borrow_mut();
            c.shown = true;
            c.x = x;
            c.y = y;
            c.w = w;
            c.h = hgt;
            c.rgn_w = w;
            c.rgn_h = hgt;
        });
        // 老系统兜底：区域裁剪（CreateRoundRectRgn 的后两个参数是椭圆直径，要 2×半径才对得上绘制的圆角）
        if need_rgn && !DWM_ROUND.with(|c| c.get()) {
            let d = sc(T::WIN_RADIUS) * 2 + 1;
            let rgn = CreateRoundRectRgn(0, 0, w + 1, hgt + 1, d, d);
            let _ = SetWindowRgn(h, Some(rgn), true);
        }
        // 3) 原子上屏：位置、尺寸、内容、整窗不透明度一次提交，不存在两步之间的中间帧
        let alpha0 = if fresh && animate { 0 } else { theme::with_opacity(255) };
        if !present(h, x, y, w, hgt, alpha0) {
            crate::log("WINP present failed");
        }
        if fresh {
            // 出现：先置顶再显示（带动效时此刻 alpha=0，不会闪出旧内容）
            raise_topmost();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        // 布局/位置随 DPI 或边界钳制变化后，把实际屏幕矩形写回 STATE（右键菜单/测试定位用）
        if let Ok(mut g) = STATE.lock() {
            if let Some(s) = g.as_mut() {
                s.x = x;
                s.y = y;
            }
        }
        if fresh {
            if animate {
                start_show_anim(h);
            }
        } else if want_fade {
            // 翻页 / 内容更新：同位置淡入，不再走出现动效（不位移）
            start_fade_in(h);
        }
        // 不透明度兜底：没有任何透明度动画在跑时，确保整窗处于满不透明
        // （覆盖系统关闭动画、定时器未送达、动画标记异常丢失等异常分支）。
        if ANIM_T0.with(|c| c.borrow().is_none())
            && FADE_T0.with(|c| c.borrow().is_none())
            && !FADE_OUT.with(|c| c.get())
        {
            let full = theme::with_opacity(255);
            if CUR_ALPHA.with(|c| c.get()) != full {
                let _ = present(h, x, y, w, hgt, full);
            }
        }
    }
    if let Some(t0) = t0 {
        crate::log(&format!(
            "WINP refresh total={:.3} measure={:.3} w={}",
            t0.elapsed().as_secs_f64() * 1000.0,
            t_measure,
            w
        ));
    }
}

/// 把候选窗左上角夹进光标所在显示器的工作区（多屏混合 DPI 下的纯函数，坐标为物理像素）。
/// 右下放不下时优先贴右边、再把 y 翻到光标上方；最后兜底保证不越过工作区上/下界。
fn clamp_candidate_pos(
    sx: i32,
    sy: i32,
    w: i32,
    hgt: i32,
    pad: i32,
    (wl, wt, wr, wb): (i32, i32, i32, i32),
) -> (i32, i32) {
    let mut x = sx;
    if x + w > wr {
        x = wr - w - 4;
    }
    if x < wl {
        x = wl;
    }
    let mut y = sy;
    if y + hgt > wb {
        y -= hgt + pad;
    }
    if y < wt {
        y = wt;
    }
    if y + hgt > wb {
        y = wb - hgt;
    }
    (x, y)
}

/// 点 (x, y) 所在显示器的可用工作区（左、上、右、下）。取不到就退回主屏。
fn work_area(x: i32, y: i32) -> (i32, i32, i32, i32) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let r = mi.rcWork;
            return (r.left, r.top, r.right, r.bottom);
        }
        (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    }
}

// ---------------------------------------------------------------- 窗口过程

fn set_focused(on: bool) {
    let changed = if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            let c = s.focused != on;
            s.focused = on;
            c
        } else {
            false
        }
    } else {
        false
    };
    if changed {
        if let Some(h) = hwnd() {
            let _ = unsafe { InvalidateRect(Some(h), None, false) };
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_REFRESH => {
            REFRESH_PENDING.store(false, Ordering::SeqCst);
            refresh_window();
            LRESULT(0)
        }
        // WS_THICKFRAME 只是为了拿到 DWM 的圆角 + 投影；客户区仍铺满整窗、不响应改大小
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
        // WM_SETTINGCHANGE：auto 模式下系统切深浅色时立即换肤；同时重读「减弱动态效果」
        // 与「高对比」系统开关（变化时 bump 主题代次，底色刷与配色一起刷新）
        0x001A => {
            let mut changed = theme::refresh_auto();
            if theme::refresh_system() {
                changed = true;
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        // WM_DPICHANGED：窗口被移到缩放不同的显示器（Per-Monitor V2 下系统自动发）
        0x02E0 => {
            sync_dpi(h);
            if let Ok(mut g) = STATE.lock() {
                if let Some(s) = g.as_mut() {
                    s.layout = Arc::default();
                }
            }
            // 系统已按建议矩形改过窗口位置/尺寸：清位置缓存强制 refresh_window 重新摆放
            WIN_GEO.with(|c| c.borrow_mut().x = i32::MIN);
            refresh_window();
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_SHOW {
                tick_show_anim(h);
            } else if wparam.0 == TIMER_FADE {
                tick_fade(h);
            } else if wparam.0 == TIMER_CARET {
                CARET.with(|c| c.set(!c.get()));
                // 只失效光标所在的小矩形（外扩 4px 覆盖反锯齿），不再每 530ms 触发整窗重绘
                let rc = CARET_RC.with(|c| c.get());
                if rc.right > rc.left && rc.bottom > rc.top {
                    let r = RECT {
                        left: rc.left - 4,
                        top: rc.top - 4,
                        right: rc.right + 4,
                        bottom: rc.bottom + 4,
                    };
                    let _ = InvalidateRect(Some(h), Some(&r), false);
                } else {
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETFOCUS => {
            set_focused(true);
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            set_focused(false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if !TRACKING.with(|c| c.get()) {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    TRACKING.with(|c| c.set(true));
                }
            }
            let changed = {
                let mut g = match STATE.lock() {
                    Ok(g) => g,
                    Err(_) => return LRESULT(0),
                };
                let Some(s) = g.as_mut() else {
                    return LRESULT(0);
                };
                if s.visible && !s.items.is_empty() {
                    // 布局还没算过（刚 show，刷新消息尚未处理）：这里补算一次，命中才准
                    if layout_stale(s) {
                        let l = measure(s);
                        s.layout = Arc::new(l);
                    }
                    let hit = hit_test(s, x, y);
                    let mut changed = hit != s.hover;
                    s.hover = hit;
                    // 按住后拖出目标区：取消按下态
                    if s.pressed != Hit::None && s.pressed != hit {
                        s.pressed = Hit::None;
                        changed = true;
                    }
                    changed
                } else {
                    false
                }
            };
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        // 鼠标滚轮翻页：向下（delta<0）下一页，向上上一页。与点击尖角走同一个回调。
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            if delta != 0 {
                let forward = delta < 0;
                let hook = FLIP_HOOK.lock().ok().and_then(|g| *g);
                if let Some(f) = hook {
                    let _ = f(forward);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            TRACKING.with(|c| c.set(false));
            let changed = if let Ok(mut g) = STATE.lock() {
                if let Some(s) = g.as_mut() {
                    let was = s.hover != Hit::None || s.pressed != Hit::None;
                    s.hover = Hit::None;
                    s.pressed = Hit::None;
                    was
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        // 按下：记录按下态（候选项/更多/翻页按钮出现 9% 墨色底）
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
            if !st.visible || st.items.is_empty() {
                return LRESULT(0);
            }
            let mut probe = st.clone();
            if layout_stale(&probe) {
                probe.layout = Arc::new(measure(&probe));
            }
            let hit = hit_test(&probe, x, y);
            if hit != Hit::None {
                if let Ok(mut g) = STATE.lock() {
                    if let Some(s) = g.as_mut() {
                        s.pressed = hit;
                        s.hover = hit;
                    }
                }
                let _ = InvalidateRect(Some(h), None, false);
                let _ = SetCapture(h);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let changed = if let Ok(mut g) = STATE.lock() {
                if let Some(s) = g.as_mut() {
                    let was = s.pressed != Hit::None;
                    s.pressed = Hit::None;
                    was
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
            // 收掉按下态
            if let Ok(mut g) = STATE.lock() {
                if let Some(s) = g.as_mut() {
                    s.pressed = Hit::None;
                }
            }
            if st.items.is_empty() || !st.visible {
                return LRESULT(0);
            }
            let mut probe = st.clone();
            if layout_stale(&probe) {
                probe.layout = Arc::new(measure(&probe));
            }
            match hit_test(&probe, x, y) {
                // 1) 点翻页指示：直接让服务翻页（不经过探针）
                hit @ (Hit::PagerPrev | Hit::PagerNext) => {
                    let forward = hit == Hit::PagerNext;
                    let hook = FLIP_HOOK.lock().ok().and_then(|g| *g);
                    if let Some(f) = hook {
                        let _ = f(forward);
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
                // 2) 点「更多」：翻到下一页（已是最后一页则无动作）
                Hit::More => {
                    if !st.is_last {
                        let hook = FLIP_HOOK.lock().ok().and_then(|g| *g);
                        if let Some(f) = hook {
                            let _ = f(true);
                        }
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
                // 3) 点候选项：通知探针提交，同时先把窗口收起
                Hit::Item(i) => {
                    let sink = st.sink;
                    if let Ok(mut g) = STATE.lock() {
                        if let Some(s) = g.as_mut() {
                            s.selected = i;
                            s.visible = false;
                            s.hover = Hit::None;
                            s.pressed = Hit::None;
                        }
                    }
                    // 立刻在本线程把窗收起：探针收到 WM_ZIME_CLICK 后会走 Commit，
                    // 而 Commit 里的 HIDE 到达时 visible 已是 false，`hide()` 会跳过刷新，
                    // 窗口就会一直留在屏幕上（点击上屏后候选栏不消失）。
                    refresh_window();
                    if sink != 0 {
                        let _ = PostMessageW(
                            Some(HWND(sink as *mut core::ffi::c_void)),
                            WM_ZIME_CLICK,
                            WPARAM(i),
                            LPARAM(0),
                        );
                    }
                }
                Hit::None => {
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
            LRESULT(0)
        }
        // 右键候选：交给 main 弹菜单（置顶 / 自定义词库），不收起候选窗
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
            if st.visible && !st.items.is_empty() {
                let mut probe = st.clone();
                if layout_stale(&probe) {
                    probe.layout = Arc::new(measure(&probe));
                }
                if let Hit::Item(i) = hit_test(&probe, x, y) {
                    // 不持 STATE 锁调 hook（菜单会重入消息循环，操作后刷新候选）
                    let hook = MENU_HOOK.lock().ok().and_then(|g| *g);
                    if let Some(f) = hook {
                        f(i);
                    }
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND_MSG => LRESULT(1), // 内容由整帧合成上屏，不交给系统擦背景
        WM_PAINT => {
            // 悬停/光标闪烁/换肤等引起的重绘：整帧重新渲染后原子上屏（几何不变，只换内容）
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            sync_dpi(h);
            let _ = EndPaint(h, &ps);
            let (x, y, w, hgt) = VIEW.with(|c| c.get());
            if w > 0 && hgt > 0 && render_back(w, hgt) {
                opaque_back(w, hgt);
                let alpha = CUR_ALPHA.with(|c| c.get());
                let _ = present(h, x, y, w, hgt, alpha);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------- 对外接口

/// 主题/配色切换后请求重绘（bg_brush 缓存键含主题代次，会自动重建底色刷）。
pub fn apply_theme() {
    if let Some(h) = hwnd() {
        if DWM_ROUND.with(|c| c.get()) {
            set_border_color(h, theme::cur().border);
        }
        crate::gfx::set_window_shadow(h, theme::shadow());
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

pub fn set_flip_hook(f: fn(bool) -> bool) {
    if let Ok(mut g) = FLIP_HOOK.lock() {
        *g = Some(f);
    }
}

/// 注入置顶查询：绘制候选项时用（返回该拼写下此词是否手动置顶）。
pub fn set_pin_hook(f: fn(&str, &str) -> bool) {
    if let Ok(mut g) = PIN_HOOK.lock() {
        *g = Some(f);
    }
}

/// 注入候选右键菜单回调（参数：候选下标）。
pub fn set_menu_hook(f: fn(usize)) {
    if let Ok(mut g) = MENU_HOOK.lock() {
        *g = Some(f);
    }
}

/// 当前显示的候选窗里第 i 项的文字（右键菜单用）。
pub fn item_at(i: usize) -> Option<String> {
    STATE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|s| s.items.get(i).cloned()))
}

/// 当前候选窗里正在显示的一页候选（按显示顺序；不重算、不改状态，诊断/验收用）。
pub fn items() -> Vec<String> {
    STATE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.items.to_vec()))
        .unwrap_or_default()
}

/// 服务器启动时调用：起窗口线程（隐藏），之后通过 `show` / `hide` 控制。
pub fn start() {
    let _ = std::thread::Builder::new()
        .name("zime-cand-win".into())
        .spawn(|| unsafe {
        // 系统动画/高对比偏好要在建窗、首次显示之前读一次：此前只在 WM_SETTINGCHANGE
        // 时刷新，进程冷启动后若没收到该消息会沿用默认值，首帧动画路径可能与系统设置不符。
        let _ = theme::refresh_system();
        gfx_init();
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name = wide_nul("ZimeCandidateWindow");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let title = wide_nul("Zime");
        let h = match CreateWindowExW(
            WINDOW_EX_STYLE(0x0000_0008 | 0x0800_0000 | 0x0008_0000), // WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED（出现淡入）
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(0x8000_0000 | 0x0004_0000), // WS_POPUP | WS_THICKFRAME（为了 DWM 圆角与投影）
            0,
            0,
            100,
            70,
            None,
            None,
            Some(hinst),
            None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        };
        HWND_VAL.store(h.0 as isize, Ordering::Release);
        DWM_ROUND.with(|c| c.set(round_window(h, Some(theme::cur().border))));
        crate::gfx::set_window_shadow(h, theme::shadow());
        // 把首次 emoji 绘制的 DWrite/D2D/字体回退冷启动挪到启动期（此前实测首段 emop
        // 峰值 38ms、候选窗整帧 P99 被拉到 26ms）；窗口创建后拿它自己的 DC 一起预热。
        let wdc = GetDC(Some(h));
        crate::emojitext::warmup(Some(wdc));
        let _ = ReleaseDC(Some(h), wdc);
        warmup_first_frame(h);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        PostQuitMessage(0);
    });
}

/// 显示候选窗。`spelling` 为实际拼写（置顶查询用），`x,y` 是预编辑文本右下角（左下方）的
/// 屏幕坐标，`cx` 是预编辑文本水平中心（单行形态对齐首选项用）。
pub fn show(
    spelling: Arc<str>,
    items: Arc<Vec<String>>,
    x: i32,
    y: i32,
    cx: Option<i32>,
    page: usize,
    is_last: bool,
    sink: isize,
) {
    if let Ok(mut g) = STATE.lock() {
        *g = Some(State {
            visible: true,
            spelling,
            items,
            selected: 0,
            page,
            is_last,
            x,
            y,
            cx,
            sink,
            layout: Arc::default(),
            hover: Hit::None,
            pressed: Hit::None,
            focused: false,
            fade_in: false,
        });
    }
    CARET.with(|c| c.set(true));
    post_refresh();
}

/// 更新候选内容与页信息（翻页/右键菜单刷新时用），保持当前位置与可见状态。
pub fn update_items(spelling: Arc<str>, items: Arc<Vec<String>>, page: usize, is_last: bool) {
    let changed = if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            let c = s.items.as_slice() != items.as_slice() || &*s.spelling != &*spelling;
            // 翻页（页号变了且窗口已在显示）：下一帧做一次内容淡入，给翻页一个可见反馈
            if s.visible && s.page != page {
                s.fade_in = true;
            }
            s.spelling = spelling;
            s.items = items;
            s.selected = 0;
            s.visible = true;
            s.page = page;
            s.is_last = is_last;
            s.hover = Hit::None;
            s.pressed = Hit::None;
            // 页信息会改变分页指示/多按钮位置，一律重算布局
            s.layout = Arc::default();
            c
        } else {
            false
        }
    } else {
        false
    };
    let _ = changed;
    CARET.with(|c| c.set(true));
    post_refresh();
}

/// 同步键盘选中项（探针 ←/→ 移动选中时通过 `SEL` 命令调用）：只改高亮，不重置布局。
pub fn set_selected(idx: usize) {
    let changed = if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            let i = idx.min(s.items.len().saturating_sub(1));
            let c = s.selected != i;
            s.selected = i;
            c
        } else {
            false
        }
    } else {
        false
    };
    if changed {
        if let Some(h) = hwnd() {
            let _ = unsafe { InvalidateRect(Some(h), None, false) };
        }
    }
}

/// 排列方向 / 形态等外观变化后调用：重算布局并重画。
pub fn refresh() {
    if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            s.layout = Arc::default();
        }
    }
    post_refresh();
}

/// 隐藏候选窗（提交 / 取消 / 失活时调用）。本来就没显示时不再发刷新消息。
pub fn hide() {
    let was_visible = if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            let was = s.visible;
            s.visible = false;
            s.hover = Hit::None;
            s.pressed = Hit::None;
            was
        } else {
            false
        }
    } else {
        false
    };
    if !was_visible {
        return;
    }
    post_refresh();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `theme::cand_style` 是进程级全局状态：改它的布局测试必须串行，避免互相踩。
    static THEME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }

    /// 布局的 rects 可能少于 items（如无候选/异常态）：命中测试不能要求两者等长，
    /// 仍要命中实际有热区的可见项；items 数量变了（布局过期）时则不命中。
    #[test]
    fn hit_test_partial_rects_still_hits_visible_and_rejects_stale_layout() {
        let mut st = State::default();
        st.visible = true;
        st.items = (1..=9).map(|i| i.to_string()).collect::<Vec<_>>().into();
        {
            let l = Arc::make_mut(&mut st.layout);
            l.kind = Kind::Double;
            l.items_len = 9;
            l.rects = (0..7).map(|i| r(i * 50, 0, i * 50 + 48, 30)).collect();
        }
        assert_eq!(hit_test(&st, 10, 10), Hit::Item(0));
        assert_eq!(hit_test(&st, 305, 15), Hit::Item(6));
        // 没有热区的项不命中
        assert_eq!(hit_test(&st, 400, 10), Hit::None);
        // 布局与当前 items 数量不再对应（过期）时不命中
        st.items = {
            let mut v = st.items.to_vec();
            v.push("x".into());
            v.into()
        };
        assert_eq!(hit_test(&st, 10, 10), Hit::None);
    }

    /// 单行紧凑（single）不折行：候选再多也排一行，窗口宽度随内容变宽（可超过 MAX_W）；
    /// 单行折行（single_wrap）沿用 MAX_W 上限，放不下时折到第二行。
    #[test]
    fn single_compact_widens_without_wrap_and_single_wrap_wraps() {
        let _guard = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 两页双字候选共 11 项，总宽必然超过 MAX_W（452）
        let items: Vec<String> = [
            "唯一", "为宜", "位移", "卫衣", "尾翼", "偎依", "委以", "唯以", "维以", "藩篱", "唯意",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let one_row_h = sc(T::S_PAD_T) + sc(T::S_ROW_H) + sc(T::S_PAD_B);
        unsafe {
            let dc = GetDC(None);
            assert!(!dc.0.is_null(), "取屏幕 DC 失败");
            theme::set_cand_style("single");
            let compact = compute_layout(dc, &items, "weiyi", 0, false, 100, 100);
            theme::set_cand_style("single_wrap");
            let wrap = compute_layout(dc, &items, "weiyi", 0, false, 100, 100);
            theme::set_cand_style("double");
            ReleaseDC(None, dc);
            // 紧凑：一整行（高 44），宽度随候选内容变宽并超过旧上限 MAX_W
            assert_eq!(compact.h, one_row_h, "单行紧凑不应折行");
            assert_eq!(compact.rects.len(), items.len(), "紧凑模式应显示全部候选");
            assert!(
                compact.w > sc(T::MAX_W),
                "单行紧凑宽度应随候选变宽：w={} 旧上限={}",
                compact.w,
                sc(T::MAX_W)
            );
            // 折行：拆成多行，宽度不超过 MAX_W
            assert!(wrap.h > one_row_h, "单行折行应折到第二行：h={} 单行={}", wrap.h, one_row_h);
            assert_eq!(wrap.rects.len(), items.len(), "折行模式应显示全部候选");
            assert!(
                wrap.w <= sc(T::MAX_W),
                "单行折行宽度不应超过 MAX_W：w={} 上限={}",
                wrap.w,
                sc(T::MAX_W)
            );
        }
    }

        #[test]
        fn clamp_candidate_pos_handles_multi_monitor_and_flip() {
            // 主屏下方贴边：翻转到光标上方
            let primary = (0, 0, 1920, 1040);
            assert_eq!(clamp_candidate_pos(1800, 1030, 300, 120, 28, primary), (1616, 882));
            // 左侧副屏负坐标、工作区更高（125% 缩放）：按副屏工作区夹取
            let left = (-1920, 0, 0, 1350);
            assert_eq!(clamp_candidate_pos(-100, 1300, 300, 120, 28, left), (-304, 1152));
            // 光标落在大屏右下：仍不越出该屏工作区
            let right = (1920, 0, 5760, 2160);
            let (x, y) = clamp_candidate_pos(5700, 2140, 300, 120, 28, right);
            assert!(x + 300 <= right.2 && y + 120 <= right.3);
            // 上方副屏（负 y 坐标）贴着下沿：翻到光标上方后不得越过上界
            let top = (-1920, -1080, 0, 0);
            assert_eq!(clamp_candidate_pos(-200, -10, 300, 120, 28, top), (-304, -158));
            // 窗口比工作区还宽：先夹左边界，不把窗口甩到工作区外
            assert_eq!(clamp_candidate_pos(10, 10, 300, 120, 28, (0, 0, 200, 200)), (0, 10));
        }

    /// 防回归：拼音串与第一候选词中心线垂直对齐（用户定义，不得回归）。
    /// - 双行 / 面板：窗内拼音串矩形的水平中心 == 首选项词条中心（±1px 整数取整）；
    /// - 单栏紧凑 / 折行：窗口左缘 + 首选项词条中心 == 预编辑串中心 `cx`；
    /// - 拿不到 `cx` 时只退回贴光标（旧行为），不能把窗口甩到别处。
    #[test]
    fn preedit_center_aligns_with_first_word() {
        let _guard = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let items: Vec<String> = ["你好", "拟好", "你", "尼", "泥", "逆", "拟"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        unsafe {
            let dc = GetDC(None);
            assert!(!dc.0.is_null(), "取屏幕 DC 失败");
            for (style, kind) in [("double", Kind::Double), ("panel", Kind::Panel)] {
                theme::set_cand_style(style);
                let l = compute_layout(dc, &items, "nihao", 0, false, 100, 100);
                assert_eq!(l.kind, kind, "{style} 形态判定");
                assert!(l.py_draw, "{style} 应绘制拼音串");
                let anchor = first_word_center(&l).expect("首选项词条中心");
                let py_center = (l.py_rect.left + l.py_rect.right) / 2;
                assert!(
                    (py_center - anchor).abs() <= 1,
                    "{style}: 拼音串中心 {py_center} 未对齐首选项词条中心 {anchor}"
                );
            }
            for style in ["single", "single_wrap"] {
                theme::set_cand_style(style);
                let l = compute_layout(dc, &items, "nihao", 0, false, 100, 100);
                let anchor = first_word_center(&l).expect("首选项词条中心");
                let cx = 640;
                let x = single_want_x(l.kind, Some(cx), &l, 700);
                assert_eq!(x + anchor, cx, "{style}: 首选项中心未落在拼音串中心下方");
                assert_eq!(single_want_x(l.kind, None, &l, 700), 700);
                assert!(!l.py_draw, "{style} 窗内不应绘制拼音串");
            }
            theme::set_cand_style("double");
            ReleaseDC(None, dc);
        }
    }

    /// 多行候选项（日历月历含 `\n`）：独占一行、按行数撑高；其余候选单行布局不变；
    /// 面板固定格子不撑高（绘制层降级只画首行）。
    #[test]
    fn multi_line_candidate_gets_own_row_block() {
        let _guard = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cal = "2026年12月\n日 一 二 三 四 五 六\n       1  2  3  4  5\n 6  7  8  9 10 11 12\n13 14 15 16 17 18 19\n20 21 22 23 24 25 26\n27 28 29 30 31";
        let items: Vec<String> = vec![
            "丙午马年十一月廿二".to_string(),
            "2026年12月30日 星期三 农历十一月廿二".to_string(),
            "2026-12-30 星期三".to_string(),
            cal.to_string(),
            "2026年12月 共31天".to_string(),
        ];
        let cal_lines = cal.matches('\n').count() + 1;
        unsafe {
            let dc = GetDC(None);
            assert!(!dc.0.is_null(), "取屏幕 DC 失败");
            for (style, kind) in [
                ("single", Kind::Single),
                ("double", Kind::Double),
                ("single_wrap", Kind::SingleWrap),
            ] {
                theme::set_cand_style(style);
                let l = compute_layout(dc, &items, "rl", 0, true, 100, 100);
                assert_eq!(l.kind, kind, "{style} 形态判定");
                assert!(l.line_h > 0, "{style} 行距未设置");
                assert_eq!(l.rects.len(), items.len(), "{style} 每项都应有热区");
                let item_h = sc(T::ITEM_H);
                for i in 0..3 {
                    let h = l.rects[i].bottom - l.rects[i].top;
                    assert_eq!(h, item_h, "{style} 第{}项应为单行高", i + 1);
                }
                let cal_r = l.rects[3];
                let cal_h = cal_r.bottom - cal_r.top;
                assert_eq!(cal_h, cal_lines as i32 * l.line_h, "{style} 月历块高应按行数撑开");
                assert_eq!(cal_r.left, l.rects[0].left, "{style} 月历块应独占一行（行首对齐）");
                assert!(
                    cal_r.top >= l.rects[2].bottom,
                    "{style} 月历块不得与上一项重叠"
                );
                assert_eq!(
                    l.word_rects[3].bottom - l.word_rects[3].top,
                    cal_h,
                    "{style} 月历正文矩形应覆盖整块"
                );
                assert_eq!(l.rects[4].left, l.rects[0].left, "{style} 月历后的项应另起一行");
                assert!(l.rects[4].top >= cal_r.bottom, "{style} 月历后的项应在块下方");
                assert!(l.h >= cal_r.bottom, "{style} 窗高应容纳月历块");
            }
            theme::set_cand_style("panel");
            let l = compute_layout(dc, &items, "rl", 0, true, 100, 100);
            assert_eq!(
                l.rects[3].bottom - l.rects[3].top,
                sc(T::ITEM_H),
                "panel 格子固定高度（多行降级首行绘制）"
            );
            theme::set_cand_style("double");
            ReleaseDC(None, dc);
        }
    }
}
