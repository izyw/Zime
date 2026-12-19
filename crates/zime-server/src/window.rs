//! 候选窗（Weasel 式：由服务进程自己画，探针 DLL 只上报拼写与光标位置）。
//!
//! 视觉规范「素笺 SuJian」默认皮肤（96 DPI 基准，运行时按窗口 DPI 等比缩放）：
//! - 纸白表面 + 1px 外描边 + 圆角 12；墨色字；唯一朱砂强调色只出现在四处：
//!   输入光标、选中候选的序号与 2px 批注线、组字串下划线（应用内）、状态栏激活键；
//! - 选中候选**不铺色块**：序号变朱砂、正文加粗、正文下方 2px 朱砂批注线；
//! - 候选项四态：悬停（墨 5% 底）、按下（墨 9% 底）、选中（朱砂序号+加粗+批注线）、
//!   焦点（键盘焦点落在选中项时 2px 朱砂外环，offset 3）；
//! - 组字串行：拼音 13px 次级墨 + 1.2×12 闪烁朱砂光标；页码等宽小字靠右；
//! - 更多按钮 28×28（向下折角，点击翻到下一页候选）。
//!
//! 三种候选窗形态（设置界面可选，`theme::cand_style()`）：
//! - 双行 `double`（默认）：上行组字串 + 页码，下行候选 + 更多按钮，高 70；
//! - 单行 `single`：一行候选（高 44），行首可折叠组字串小字 + 1×14 分隔线（`single_py` 开关）；
//! - 展开面板 `panel`：宽 392、5 列网格、底栏组字串 + 翻页器 `‹ 1 / 3 ›`。
//! 竖向列表（`layout=vertical`）继续保留：一项一行，底部尖角翻页。

#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetDC, GetMonitorInfoW, GetTextExtentPoint32W, InvalidateRect, MonitorFromPoint,
    ReleaseDC, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DRAW_TEXT_FORMAT, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FIXED_PITCH, HBRUSH, HDC, HFONT, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes,
    SetTimer, SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST,
    IDC_ARROW, LWA_ALPHA, MA_NOACTIVATE, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CAPTURECHANGED,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_RBUTTONUP, WM_SETFOCUS, WM_TIMER, WNDCLASSW,
};

use crate::gfx::{argb, init as gfx_init, round_window, set_border_color, Gfx};
use crate::shapes::{self, Key as SKey};
use crate::theme;

/// 鼠标离开窗口（windows-rs 把它放在 UI::Controls 模块，直接写字面量免得为它开 feature）。
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_APP_REFRESH: u32 = WM_APP + 1;
/// 光标闪烁定时器 id
const TIMER_CARET: usize = 1;
/// 出现动效定时器 id
const TIMER_SHOW: usize = 2;
/// 候选窗出现动效：120ms 上移 4px + 淡入（#appear）
const SHOW_MS: u32 = 120;
const SHOW_RISE: i32 = 4;
/// 无候选时的占位提示（候选区一行 13px ink-3 小字）
const EMPTY_HINT: &str = "无候选，回车可上屏拼音";
/// 与探针约定的"点了某个候选"消息（wParam = 候选下标，0 起）。
pub const WM_ZIME_CLICK: u32 = 0x8022;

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
    Single,
    Panel,
    Vertical,
}

fn cur_kind() -> Kind {
    if orient() == Orient::Vertical {
        return Kind::Vertical;
    }
    match theme::cand_style() {
        "single" => Kind::Single,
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
    const FADE_W: i32 = 24;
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
    page_rect: RECT,
    div: RECT,
    py_draw: bool,
    page_draw: bool,
    pager: bool,
    font_word: i32,
    font_idx: i32,
    font_py: i32,
    font_page: i32,
}

#[derive(Clone, Default)]
struct State {
    visible: bool,
    /// 当前候选对应的实际拼写（纠错后），随候选一起传入
    spelling: String,
    items: Vec<String>,
    selected: usize,
    page: usize,
    is_last: bool,
    x: i32,
    y: i32,
    sink: isize,
    layout: Layout,
    hover: Hit,
    pressed: Hit,
    /// 窗口是否持有键盘焦点（焦点态：选中项外圈 2px 朱砂环）
    focused: bool,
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
    /// (像素高, 字重, 等宽?, 句柄)：字号与字重只有几档，按组合缓存。
    static FONTS: RefCell<Vec<(i32, u32, u8, HFONT)>> = const { RefCell::new(Vec::new()) };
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

fn font_w(px: i32, weight: u32) -> HFONT {
    let px = px.max(8);
    FONTS.with(|cell| {
        if let Some((_, _, _, f)) = cell
            .borrow()
            .iter()
            .find(|(h, w, m, _)| *h == px && *w == weight && *m == 0)
        {
            return *f;
        }
        let face = wide_nul("Microsoft YaHei UI");
        let f = unsafe {
            CreateFontW(
                -px,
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
                // ClearType 子像素渲染：灰度抗锯齿在小字号汉字上会发虚
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32,
                PCWSTR(face.as_ptr()),
            )
        };
        cell.borrow_mut().push((px, weight, 0, f));
        f
    })
}

fn font(px: i32) -> HFONT {
    font_w(px, theme::font_weight())
}

/// 等宽字体（页码 / 翻页器数字，设计用等宽字体 + 表格数字）。
fn mono(px: i32) -> HFONT {
    let px = px.max(8);
    FONTS.with(|cell| {
        if let Some((_, _, _, f)) = cell
            .borrow()
            .iter()
            .find(|(h, w, m, _)| *h == px && *w == 600 && *m == 1)
        {
            return *f;
        }
        let face = wide_nul("Consolas");
        let f = unsafe {
            CreateFontW(
                -px,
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
                CLEARTYPE_QUALITY,
                FIXED_PITCH.0 as u32,
                PCWSTR(face.as_ptr()),
            )
        };
        cell.borrow_mut().push((px, 600, 1, f));
        f
    })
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

/// 读取窗口 DPI；比例变化时让字体与圆角区域缓存失效。
fn sync_dpi(h: HWND) -> bool {
    let dpi = unsafe { GetDpiForWindow(h) };
    let s = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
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

// ---------------------------------------------------------------- 度量

fn text_width(hdc: HDC, s: &str) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe {
        let _ = GetTextExtentPoint32W(hdc, &w, &mut size);
    }
    size.cx
}

/// 用指定字体量宽（不改调用方 DC 的当前字体）。
fn tw(hdc: HDC, f: HFONT, s: &str) -> i32 {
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

/// 候选项宽度：含 emoji/复杂符号时用 DirectWrite 量宽（与彩色绘制一致），否则走 GDI。
/// `weight` 必须与绘制时使用的字重一致（选中项加粗，拉丁字母加粗后更宽，量窄了会被省略号截断）。
fn item_width(hdc: HDC, s: &str, px: i32, f: HFONT, weight: u32) -> i32 {
    if crate::emojitext::needs(s) {
        let w = crate::emojitext::measure(s, px, weight);
        if w > 0 {
            return w;
        }
    }
    tw(hdc, f, s)
}

/// 光标条宽度（1.2px 设计，至少 1 物理像素）。
fn caret_w() -> i32 {
    ((1.2 * scale()).round() as i32).max(1)
}

/// 页码文字：始终显示成 `-当前页-`（如 `-1-`），比单独一个数字更明确是页码。
fn page_text(page: usize, _is_last: bool) -> String {
    format!("-{}-", page + 1)
}

// ---------------------------------------------------------------- 布局

fn compute_layout(
    hdc: HDC,
    items: &[String],
    spelling: &str,
    page: usize,
    is_last: bool,
) -> Layout {
    let mut l = Layout::default();
    l.items_len = items.len();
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
        let f_py = font(l.font_py);
        let hw = tw(hdc, f_hint, EMPTY_HINT);
        let cw = caret_w();
        let ch = sc(12);
        let item_h = sc(T::ITEM_H);
        l.py_draw = !spelling.is_empty();
        let py_w = if l.py_draw { tw(hdc, f_py, spelling) } else { 0 };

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
                l.py_rect = RECT {
                    left: pad_l,
                    top: pad_t,
                    right: pad_l + py_w + sc(2),
                    bottom: pad_t + top_h,
                };
                l.py_caret = RECT {
                    left: pad_l + py_w + sc(2),
                    top: pad_t + (top_h - ch) / 2,
                    right: pad_l + py_w + sc(2) + cw,
                    bottom: pad_t + (top_h - ch) / 2 + ch,
                };
            }
            Kind::Single => {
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
                let w = sc(T::P_W);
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
                l.py_rect = RECT {
                    left: ftx,
                    top: foot_top + 1,
                    right: ftx + py_w + sc(2),
                    bottom: h,
                };
                l.py_caret = RECT {
                    left: ftx + py_w + sc(2),
                    top: cy - ch / 2,
                    right: ftx + py_w + sc(2) + cw,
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

    // 候选项（双行/单行共用）：水平流式排布，超出最大宽度则截断并做右侧渐隐。
    // 每项按「常规 + 选中加粗」两种字重量宽取较大者预留下来：选中状态不重算布局
    // （只切换高亮），预留不够会把加粗后的拉丁字母/符号裁成省略号（如 DeepSeek → DeepSe…）。
    let flow = |l: &mut Layout,
                x_start: i32,
                item_top: i32,
                limit_right: i32,
                f_idx: HFONT,
                f_word: HFONT,
                f_bold: HFONT| {
        let mut x = x_start;
        let mut trunc = false;
        for (i, it) in items.iter().enumerate() {
            let pad_l_i = if i == 0 { 0 } else { pad_item };
            let extra = if pins[i] { pin_w + pin_gap } else { 0 };
            let nw = tw(hdc, f_idx, &(i + 1).to_string());
            let ww_n = item_width(hdc, it, l.font_word, f_word, theme::font_weight());
            let ww_b = item_width(hdc, it, l.font_word, f_bold, bold_w);
            let ww = ww_n.max(ww_b);
            let mut total = pad_l_i + nw + gap + extra + ww + pad_item;
            if i > 0 && x + total > limit_right {
                trunc = true;
                break;
            }
            if i == 0 && x + total > limit_right {
                // 第一个候选就超宽：截到可用宽度，文字用省略号收尾
                total = (limit_right - x).max(pad_l_i + nw + gap + pad_item + sc(12));
            }
            let r = RECT {
                left: x,
                top: item_top,
                right: x + total,
                bottom: item_top + item_h,
            };
            let num = RECT {
                left: x + pad_l_i,
                top: item_top,
                right: x + pad_l_i + nw,
                bottom: item_top + item_h,
            };
            let wl = x + pad_l_i + nw + gap + extra;
            let word_right = (x + total - pad_item).max(wl);
            let word = RECT {
                left: wl,
                top: item_top,
                right: word_right,
                bottom: item_top + item_h,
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
            x += total;
        }
        (x, trunc)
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
            let f_py = font(l.font_py);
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
            let item_top = row_top + (row_h - item_h) / 2;
            let max_w = sc(T::MAX_W);
            let limit_right = max_w - pad_r - more_ml - more_w;

            let (x_end, trunc) = flow(&mut l, pad_l, item_top, limit_right, f_idx, f_word, f_bold);
            let base_right = if trunc { limit_right } else { x_end };
            let mut w = base_right + more_ml + more_w + pad_r;
            w = w.max(sc(T::MIN_W));
            let more_left = w - pad_r - more_w;
            let more_top = row_top + (row_h - more_w) / 2;
            l.more = RECT {
                left: more_left,
                top: more_top,
                right: more_left + more_w,
                bottom: more_top + more_w,
            };
            if trunc {
                let fr = limit_right.min(more_left - more_ml);
                l.fade = RECT {
                    left: (fr - sc(T::FADE_W)).max(pad_l),
                    top: item_top,
                    right: fr,
                    bottom: item_top + item_h,
                };
            }

            // 组字串行：拼音 + 朱砂光标
            l.py_draw = !spelling.is_empty();
            let py_w = if l.py_draw { tw(hdc, f_py, spelling) } else { 0 };
            l.py_rect = RECT {
                left: pad_l,
                top: pad_t,
                right: pad_l + py_w + sc(2),
                bottom: pad_t + top_h,
            };
            l.py_caret = RECT {
                left: pad_l + py_w + sc(2),
                top: pad_t + (top_h - ch) / 2,
                right: pad_l + py_w + sc(2) + cw,
                bottom: pad_t + (top_h - ch) / 2 + ch,
            };

            // 页码（等宽，靠右；仅多页时出现）
            l.page_draw = pager;
            let pt = page_text(page, is_last);
            let pw = tw(hdc, f_page, &pt);
            let pr = w - pad_r - sc(2);
            l.page_rect = RECT {
                left: pr - pw,
                top: pad_t,
                right: pr,
                bottom: pad_t + top_h,
            };

            l.w = w;
            l.h = row_top + row_h + pad_b;
        }
        Kind::Single => {
            l.font_word = sc(font_px_word());
            l.font_idx = sc(font_px_idx());
            l.font_py = sc(font_px_py());
            l.font_page = sc(font_px_page());
            let f_idx = font_w(l.font_idx, 500);
            let f_word = font(l.font_word);
            let f_bold = font_w(l.font_word, bold_w);
            let f_py = font(l.font_py);

            let pad_t = sc(T::S_PAD_T);
            let pad_l = sc(T::S_PAD_L);
            let pad_r = sc(T::S_PAD_R);
            let pad_b = sc(T::S_PAD_B);
            let row_h = sc(T::S_ROW_H);
            let more_w = sc(T::MORE);
            let more_ml = sc(T::MORE_ML);
            let max_w = sc(T::MAX_W);
            let limit_right = max_w - pad_r - more_ml - more_w;
            let row_top = pad_t;

            let mut x = pad_l;
            // 行首折叠拼音（可开关）+ 1×14 分隔线
            l.py_draw = theme::single_py() && !spelling.is_empty();
            if l.py_draw {
                let py_w = tw(hdc, f_py, spelling);
                l.py_rect = RECT {
                    left: pad_l,
                    top: row_top,
                    right: pad_l + py_w + sc(2),
                    bottom: row_top + row_h,
                };
                l.py_caret = RECT {
                    left: pad_l + py_w + sc(2),
                    top: row_top + (row_h - ch) / 2,
                    right: pad_l + py_w + sc(2) + cw,
                    bottom: row_top + (row_h - ch) / 2 + ch,
                };
                let div_l = pad_l + py_w + sc(T::S_DIV_ML);
                let dh = sc(T::S_DIV_H);
                let dw = sc(T::S_DIV_W).max(1);
                l.div = RECT {
                    left: div_l,
                    top: row_top + (row_h - dh) / 2,
                    right: div_l + dw,
                    bottom: row_top + (row_h - dh) / 2 + dh,
                };
                x = div_l + dw + sc(T::S_DIV_MR);
            }

            let (x_end, trunc) = flow(&mut l, x, row_top, limit_right, f_idx, f_word, f_bold);
            let base_right = if trunc { limit_right } else { x_end };
            let mut w = base_right + more_ml + more_w + pad_r;
            w = w.max(sc(T::MIN_W));
            let more_left = w - pad_r - more_w;
            let more_top = row_top + (row_h - more_w) / 2;
            l.more = RECT {
                left: more_left,
                top: more_top,
                right: more_left + more_w,
                bottom: more_top + more_w,
            };
            if trunc {
                let fr = limit_right.min(more_left - more_ml);
                l.fade = RECT {
                    left: (fr - sc(T::FADE_W)).max(x),
                    top: row_top,
                    right: fr,
                    bottom: row_top + item_h,
                };
            }
            l.w = w;
            l.h = row_top + row_h + pad_b;
        }
        Kind::Panel => {
            l.font_word = sc(font_px_word());
            l.font_idx = sc(font_px_idx());
            l.font_py = sc(font_px_py());
            l.font_page = sc(font_px_page());
            let f_idx = font_w(l.font_idx, 500);
            let f_bold = font_w(l.font_word, bold_w);
            let f_py = font(l.font_py);
            let f_page = mono(l.font_page);

            let pad_t = sc(T::P_PAD_T);
            let pad_x = sc(T::P_PAD_X);
            let ggap = sc(T::P_GRID_GAP);
            let cols = T::P_COLS;
            let w = sc(T::P_W);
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
            let py_w = if l.py_draw { tw(hdc, f_py, spelling) } else { 0 };
            let py_top = foot_top + 1;
            l.py_rect = RECT {
                left: ftx,
                top: py_top,
                right: ftx + py_w + sc(2),
                bottom: h,
            };
            l.py_caret = RECT {
                left: ftx + py_w + sc(2),
                top: cy - ch / 2,
                right: ftx + py_w + sc(2) + cw,
                bottom: cy - ch / 2 + ch,
            };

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
    sync_dpi(h);
    unsafe {
        let dc = GetDC(Some(h));
        let l = compute_layout(dc, &st.items, &st.spelling, st.page, st.is_last);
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
            if rect_contains(&l.more, x, y) {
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

fn draw_gdi(dc: HDC, s: &str, rc: RECT, f: HFONT, fg: (u8, u8, u8), align: DRAW_TEXT_FORMAT) {
    let mut r = rc;
    let mut w: Vec<u16> = s.encode_utf16().collect();
    if w.is_empty() {
        return;
    }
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

/// 候选项正文：Emoji / 复杂符号走 DirectWrite 彩色文本，失败退回 GDI。
/// `bg` 为该项底色（有悬停/按下底色时传 None）：同底色下 emoji 结果走位图缓存。
fn draw_word(
    dc: HDC,
    item: &str,
    rc: RECT,
    f: HFONT,
    px: i32,
    weight: u32,
    fg: (u8, u8, u8),
    bg: Option<(u8, u8, u8)>,
) {
    let mut r = rc;
    let mut w: Vec<u16> = item.encode_utf16().collect();
    if w.is_empty() {
        return;
    }
    unsafe {
        let old = SelectObject(dc, f.into());
        SetTextColor(dc, rgb(fg));
        let colored = crate::emojitext::needs(item)
            && crate::emojitext::draw_bg(dc, item, r, px, weight, fg, bg);
        if !colored {
            DrawTextW(
                dc,
                &mut w[..],
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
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

fn paint(h: HWND, dc: HDC) {
    let timing = prof_on();
    let t0 = timing.then(std::time::Instant::now);
    let st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    let mut rc = RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut rc);
        let b = bg_brush();
        FillRect(dc, &rc, b);
        SetBkMode(dc, TRANSPARENT);
    }
    // 借用 st 中的布局（原先每帧 clone 整份 Layout＝10 个 Vec 的复制）
    let computed;
    let l: &Layout = if st.layout.items_len == st.items.len()
        && st.layout.w > 0
        && st.layout.kind == cur_kind()
    {
        &st.layout
    } else {
        computed = compute_layout(dc, &st.items, &st.spelling, st.page, st.is_last);
        &computed
    };
    let t_layout = t0.map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
    // 热路径不再创建 GpGraphics、不再调用 GDI+（小图形走 shapes.rs 位图缓存）
    let t_gfx = t_layout;
    let mut t_word = 0.0f64;
    let mut t_emoji = 0.0f64;
    let t = theme::cur();
    let s = scale() as f32;
    let (ww_win, wh_win) = (rc.right.max(l.w), rc.bottom.max(l.h));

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

    // 组字串 + 光标（双行上沿 / 单行行首 / 面板底栏）
    if l.py_draw {
        CARET_RC.with(|c| c.set(l.py_caret));
        draw_gdi(dc, &st.spelling, l.py_rect, font(l.font_py), t.ink2, DT_LEFT);
        if CARET.with(|c| c.get()) {
            fill_rect_color(dc, &l.py_caret, t.accent);
        }
    } else {
        CARET_RC.with(|c| c.set(RECT::default()));
    }
    if l.page_draw {
        let pt = page_text(st.page, st.is_last);
        draw_gdi(dc, &pt, l.page_rect, mono(l.font_page), t.ink3, DT_RIGHT);
    }
    if l.kind == Kind::Single && l.div.right > l.div.left {
        // 纯色直角细线：GDI FillRect 与 GDI+ radius=0 填充视觉一致，省一次 GDI+ 调用（约 0.3ms/帧）
        unsafe {
            let br = CreateSolidBrush(rgb(t.line));
            FillRect(dc, &l.div, br);
            let _ = DeleteObject(br.into());
        }
    }
    // 无候选态：候选区一行 13px ink-3 提示（不弹错误框）
    if l.empty && l.hint_rect.right > l.hint_rect.left {
        draw_gdi(dc, EMPTY_HINT, l.hint_rect, font(l.font_hint), t.ink3, DT_LEFT);
    }

    let t_pre = t0.map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
    // 候选项：悬停 / 按下 / 选中（朱砂序号 + 加粗 + 2px 批注线）/ 焦点（2px 朱砂外环）
    let bold_w = sel_weight();
    for (i, item) in st.items.iter().enumerate() {
        let Some(r) = l.rects.get(i).copied() else { break };
        let sel = i == st.selected;
        let is_press = st.pressed == Hit::Item(i);
        let is_hover = st.hover == Hit::Item(i);
        if is_press || is_hover {
            round_fill(
                dc,
                r,
                sc(T::ITEM_RADIUS),
                if is_press { t.press } else { t.hover },
                t.surface,
            );
        }
        // 序号（固定 500 字重；选中变朱砂）
        if let Some(nr) = l.num_rects.get(i).copied() {
            let fg = if sel { t.accent } else { t.ink3 };
            draw_gdi(dc, &(i + 1).to_string(), nr, font_w(l.font_idx, 500), fg, DT_LEFT);
        }
        // 置顶钉子（面板网格内不画）
        let pinned = l.pinned.get(i).copied().unwrap_or(false);
        if pinned && l.kind != Kind::Panel {
            let pcx = l.pin_cx.get(i).copied().unwrap_or(0);
            let pcy = (r.top + r.bottom) / 2;
            let under = if is_press {
                t.press
            } else if is_hover {
                t.hover
            } else {
                t.surface
            };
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
            let item_bg = if is_press || is_hover {
                None
            } else {
                Some(t.surface)
            };
            if timing {
                let tw = std::time::Instant::now();
                draw_word(dc, item, wr, f, l.font_word, weight, t.ink, item_bg);
                let dt = tw.elapsed().as_secs_f64() * 1000.0;
                if crate::emojitext::needs(item) {
                    t_emoji += dt;
                } else {
                    t_word += dt;
                }
            } else {
                draw_word(dc, item, wr, f, l.font_word, weight, t.ink, item_bg);
            }
            // 选中批注线：正文下方 2px 直条（GDI 填充，省一次 GDI+ 调用）
            if sel {
                let uw = l.word_w.get(i).copied().unwrap_or(0);
                if uw > 0 {
                    let y1 = r.bottom - sc(5);
                    let y2 = y1 + sc(2).max(1);
                    let ur = RECT {
                        left: wr.left,
                        top: y1,
                        right: wr.left + uw,
                        bottom: y2,
                    };
                    fill_rect_color(dc, &ur, t.accent);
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
        Kind::Double | Kind::Single => {
            // 更多按钮：向下折角
            let r = l.more;
            if r.right > r.left {
                let hov = st.hover == Hit::More;
                let pr = st.pressed == Hit::More;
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
                let col = if hov || pr { t.ink } else { t.ink3 };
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
    ANIM_T0.with(|c| *c.borrow_mut() = Some(std::time::Instant::now()));
    ANIM_DY.with(|c| c.set(-999));
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        SetTimer(Some(h), TIMER_SHOW, 15, None);
    }
    tick_show_anim(h);
}

fn tick_show_anim(h: HWND) {
    let Some(t0) = ANIM_T0.with(|c| *c.borrow()) else { return };
    let elapsed = t0.elapsed().as_millis() as u32;
    let t = (elapsed as f32 / SHOW_MS as f32).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t) * (1.0 - t);
    let (base_x, base_y) = WIN_GEO.with(|c| {
        let c = c.borrow();
        (c.x, c.y)
    });
    let rise = (SHOW_RISE as f64 * scale()).round() as i32;
    let dy = ((1.0 - ease) * rise as f32).round() as i32;
    let alpha = (ease * 255.0).round().clamp(0.0, 255.0) as u8;
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
        // 位移没变时只改透明度，省掉 SetWindowPos（原本每 15ms 一次位置重设）
        if ANIM_DY.with(|c| c.replace(dy)) != dy {
            let _ = SetWindowPos(
                h,
                Some(HWND_TOPMOST),
                base_x,
                base_y + dy,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
    }
    if t >= 1.0 {
        ANIM_T0.with(|c| *c.borrow_mut() = None);
        unsafe {
            let _ = KillTimer(Some(h), TIMER_SHOW);
        }
    }
}

fn stop_show_anim(h: HWND) {
    ANIM_T0.with(|c| *c.borrow_mut() = None);
    unsafe {
        let _ = KillTimer(Some(h), TIMER_SHOW);
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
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
        stop_show_anim(h);
        let was_shown = WIN_GEO.with(|g| g.borrow().shown);
        if was_shown {
            WIN_GEO.with(|g| g.borrow_mut().shown = false);
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        return;
    }
    sync_dpi(h);
    if st.layout.items_len != st.items.len()
        || st.layout.w == 0
        || st.layout.kind != cur_kind()
    {
        let tm = std::time::Instant::now();
        let l = measure(&st);
        t_measure = tm.elapsed().as_secs_f64() * 1000.0;
        if let Ok(mut g) = STATE.lock() {
            if let Some(s) = g.as_mut() {
                if s.items == st.items {
                    s.layout = l.clone();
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
        // 双保险：若服务误传了 (0,0)，沿用窗口上一次的位置，绝不贴屏幕左上角。
        let (mut sx, mut sy) = (st.x, st.y);
        if sx == 0 && sy == 0 {
            WIN_GEO.with(|cell| {
                let c = cell.borrow();
                if c.shown {
                    sx = c.x;
                    sy = c.y;
                }
            });
        }
        let (wl, wt, wr, wb) = work_area(sx, sy);
        let mut x = sx;
        if x + w > wr {
            x = wr - w - 4;
        }
        if x < wl {
            x = wl;
        }
        let mut y = sy;
        if y + hgt > wb {
            y -= hgt + sc(28);
        }
        if y < wt {
            y = wt;
        }
        if y + hgt > wb {
            y = wb - hgt;
        }
        let (fresh, need_pos, need_rgn) = WIN_GEO.with(|cell| {
            let c = cell.borrow();
            (
                !c.shown,
                !c.shown || c.x != x || c.y != y || c.w != w || c.h != hgt,
                c.rgn_w != w || c.rgn_h != hgt,
            )
        });
        // 从隐藏到显示：先把整窗透明度归零，避免首帧以满不透明闪一下（随后由动效淡入）
        if fresh {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        }
        if need_pos {
            let _ = SetWindowPos(
                h,
                Some(HWND_TOPMOST),
                x,
                y,
                w,
                hgt,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        // 布局/位置随 DPI 或边界钳制变化后，把实际屏幕矩形写回 STATE（右键菜单/测试定位用）
        if let Ok(mut g) = STATE.lock() {
            if let Some(s) = g.as_mut() {
                s.x = x;
                s.y = y;
            }
        }
        // 老系统兜底：区域裁剪（CreateRoundRectRgn 的后两个参数是椭圆直径，要 2×半径才对得上绘制的圆角）
        if need_rgn && !DWM_ROUND.with(|c| c.get()) {
            let d = sc(T::WIN_RADIUS) * 2 + 1;
            let rgn = CreateRoundRectRgn(0, 0, w + 1, hgt + 1, d, d);
            let _ = SetWindowRgn(h, Some(rgn), true);
        }
        let _ = InvalidateRect(Some(h), None, true);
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
        if fresh {
            start_show_anim(h);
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
        // WM_SETTINGCHANGE：auto 模式下系统切深浅色时立即换肤
        0x001A => {
            if theme::refresh_auto() {
                let _ = InvalidateRect(Some(h), None, true);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_SHOW {
                tick_show_anim(h);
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
                    if s.layout.items_len != s.items.len()
                        || s.layout.w == 0
                        || s.layout.kind != cur_kind()
                    {
                        let l = measure(s);
                        s.layout = l;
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
            if probe.layout.items_len != probe.items.len()
                || probe.layout.w == 0
                || probe.layout.kind != cur_kind()
            {
                probe.layout = measure(&probe);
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
            if probe.layout.items_len != probe.items.len()
                || probe.layout.w == 0
                || probe.layout.kind != cur_kind()
            {
                probe.layout = measure(&probe);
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
                if probe.layout.items_len != probe.items.len() {
                    probe.layout = measure(&probe);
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
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            sync_dpi(h);
            paint(h, dc);
            let _ = EndPaint(h, &ps);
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
        let _ = unsafe { InvalidateRect(Some(h), None, true) };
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

/// 候选窗句柄（右键菜单作为 owner / 前台窗口用）。
pub fn cand_hwnd() -> Option<isize> {
    let v = HWND_VAL.load(Ordering::Acquire);
    if v == 0 { None } else { Some(v) }
}

/// 服务器启动时调用：起窗口线程（隐藏），之后通过 `show` / `hide` 控制。
pub fn start() {
    let _ = std::thread::Builder::new()
        .name("zime-cand-win".into())
        .spawn(|| unsafe {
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
        // 把首次 emoji 绘制的 DWrite/D2D/字体回退冷启动挪到启动期（此前实测首段 emop
        // 峰值 38ms、候选窗整帧 P99 被拉到 26ms）；窗口创建后拿它自己的 DC 一起预热。
        let wdc = GetDC(Some(h));
        crate::emojitext::warmup(Some(wdc));
        let _ = ReleaseDC(Some(h), wdc);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        PostQuitMessage(0);
    });
}

/// 显示候选窗。`spelling` 为实际拼写（置顶查询用），`x,y` 是预编辑文本左下角的屏幕坐标。
pub fn show(
    spelling: String,
    items: Vec<String>,
    x: i32,
    y: i32,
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
            sink,
            layout: Layout::default(),
            hover: Hit::None,
            pressed: Hit::None,
            focused: false,
        });
    }
    CARET.with(|c| c.set(true));
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

/// 更新候选内容与页信息（翻页/右键菜单刷新时用），保持当前位置与可见状态。
pub fn update_items(spelling: String, items: Vec<String>, page: usize, is_last: bool) {
    let changed = if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            let c = s.items != items || s.spelling != spelling;
            s.spelling = spelling;
            s.items = items;
            s.selected = 0;
            s.visible = true;
            s.page = page;
            s.is_last = is_last;
            s.hover = Hit::None;
            s.pressed = Hit::None;
            // 页信息会改变分页指示/多按钮位置，一律重算布局
            s.layout = Layout::default();
            c
        } else {
            false
        }
    } else {
        false
    };
    let _ = changed;
    CARET.with(|c| c.set(true));
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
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
            s.layout = Layout::default();
        }
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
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
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }

    /// 一行放不下时布局会截断：rects 只含实际显示的项（少于 items），
    /// 命中测试必须仍能命中可见项——旧判据要求 rects.len() == items.len()，
    /// 截断后 hover/点击全部失效。
    #[test]
    fn hit_test_truncated_row_still_hits_visible_item() {
        let mut st = State::default();
        st.visible = true;
        st.items = (1..=9).map(|i| i.to_string()).collect();
        st.layout.kind = Kind::Double;
        st.layout.items_len = 9;
        st.layout.rects = (0..7).map(|i| r(i * 50, 0, i * 50 + 48, 30)).collect();
        assert_eq!(hit_test(&st, 10, 10), Hit::Item(0));
        assert_eq!(hit_test(&st, 305, 15), Hit::Item(6));
        // 被截断的第 8、9 项没有热区，不命中
        assert_eq!(hit_test(&st, 400, 10), Hit::None);
        // 布局与当前 items 数量不再对应（过期）时不命中
        st.items.push("x".into());
        assert_eq!(hit_test(&st, 10, 10), Hit::None);
    }
}
