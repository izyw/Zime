//! 候选窗（Weasel 式：由服务进程自己画，探针 DLL 只上报拼写与光标位置）。
//!
//! 为什么不在 TSF 里用系统候选窗：样式不可控（需求是"简洁、大气"），
//! 而且把窗口放在服务进程里，改样式只需重启服务，不用动被宿主占用的 TSF DLL。
//!
//! 视觉规范（微信输入法式浅色卡片，96 DPI 基准，运行时按窗口 DPI 等比缩放）：
//! - 纯白卡片、无描边；圆角（8）与柔和投影由 Win11 DWM 原生提供（`gfx::round_window`），
//!   四角是系统级抗锯齿的干净圆角；老系统退回 `SetWindowRgn` 裁剪（椭圆直径 = 2×半径）；
//! - 正文 21px、序号 17px，文字用 GDI 灰度抗锯齿；
//! - 选中项：品牌蓝圆角胶囊（#2C6BEA，内缩 1/4、圆角 6）+ 白色正文与序号；
//! - 未选中：深灰正文（#333）+ 灰色序号（#999）；悬停给极浅灰胶囊；
//! - 翻页尖角用 2px 圆头折线（矢量，缩放不失真），灰、禁用浅灰。
//!
//! 两种排列：
//! - 横向（默认）：一行多项，右侧尖角翻页；
//! - 竖向：一项一行，底部尖角翻页（设置界面可切换，配置项 `layout`）。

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
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DRAW_TEXT_FORMAT, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetWindowPos, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_RBUTTONUP, WNDCLASSW,
};

use crate::gfx::{argb, init as gfx_init, round_window, Gfx};
use crate::theme;

/// 鼠标离开窗口（windows-rs 把它放在 UI::Controls 模块，直接写字面量免得为它开 feature）。
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_APP_REFRESH: u32 = WM_APP + 1;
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

/// 96 DPI 下的设计度量。所有像素值经 `sc()` 按窗口 DPI 等比放大。
struct T;
impl T {
    // 横向
    const ROW_H: i32 = 40;
    /// 仅老系统退回区域裁剪时用；Win11 上由 DWM 按系统规范圆角（约 8）
    const WIN_RADIUS: i32 = 8;
    const PAD_X: i32 = 6;
    const ITEM_PAD_X: i32 = 12;
    const IDX_W: i32 = 11;
    const IDX_GAP: i32 = 4;
    const IDX_DY: i32 = 2;
    /// 置顶钉子图标宽度与其后的间隔（96 DPI）
    const PIN_W: i32 = 13;
    const PIN_GAP: i32 = 3;
    const HL_INSET_X: i32 = 1;
    const HL_INSET_Y: i32 = 4;
    const HL_RADIUS: i32 = 6;
    const ARROW_ZONE: i32 = 28;
    // 竖向
    const V_ROW_H: i32 = 34;
    const V_PAD_Y: i32 = 4;
    const V_MIN_W: i32 = 104;
    const V_PAGER_H: i32 = 26;
    // 尖角
    const CHEV_W: i32 = 4;
    const CHEV_H: i32 = 10;
    const CHEV_PEN: i32 = 2;
}

// 配色统一来自 theme token（浅色 = 微信式白卡片无描边 + 品牌蓝选中胶囊；深色见 theme.rs）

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

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Hit {
    #[default]
    None,
    Item(usize),
    PagerPrev,
    PagerNext,
}

/// 一次布局的产物：每项矩形 + 窗口尺寸 + 翻页热区。
#[derive(Clone, Default)]
struct Layout {
    rects: Vec<RECT>,
    /// 每项是否置顶（绘制钉子并加宽该项）
    pinned: Vec<bool>,
    w: i32,
    h: i32,
    prev: RECT,
    next: RECT,
    pager: bool,
    idx_dx: i32,
    text_dx: i32,
    /// 置顶项正文右移量（钉子宽 + 间隔）
    pin_shift: i32,
    inset_x: i32,
    inset_y: i32,
    font_text: i32,
    font_index: i32,
    idx_w: i32,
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
    /// (像素高, 字重, 句柄)：字号与字重只有几档，按组合缓存。
    static FONTS: RefCell<Vec<(i32, u32, HFONT)>> = const { RefCell::new(Vec::new()) };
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

// ---------------------------------------------------------------- 字体 / 画刷

fn font(px: i32) -> HFONT {
    let px = px.max(8);
    // 字重来自外观设置（400 常规 / 500 中黑 / 600 半粗 / 700 粗体）
    let weight = theme::font_weight();
    FONTS.with(|cell| {
        if let Some((_, _, f)) = cell.borrow().iter().find(|(h, w, _)| *h == px && *w == weight) {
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
                // ClearType 子像素渲染：灰度抗锯齿在 18~22px 汉字上会发虚、发灰，这是"字虚"的根源
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32,
                PCWSTR(face.as_ptr()),
            )
        };
        cell.borrow_mut().push((px, weight, f));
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
        let b = unsafe { CreateSolidBrush(rgb(theme::cur().cand_bg)) };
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

// ---------------------------------------------------------------- 布局

fn text_width(hdc: HDC, s: &str) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe {
        let _ = GetTextExtentPoint32W(hdc, &w, &mut size);
    }
    size.cx
}

/// 候选项宽度：含 emoji/复杂符号时用 DirectWrite 量宽（与彩色绘制一致），否则走 GDI。
fn item_width(hdc: HDC, s: &str, px: i32) -> i32 {
    if crate::emojitext::needs(s) {
        let w = crate::emojitext::measure(s, px, theme::font_weight());
        if w > 0 {
            return w;
        }
    }
    text_width(hdc, s)
}

fn compute_layout(
    hdc: HDC,
    items: &[String],
    spelling: &str,
    page: usize,
    is_last: bool,
) -> Layout {
    let mut l = Layout::default();
    if items.is_empty() {
        return l;
    }
    let pins: Vec<bool> = items.iter().map(|it| pinned_item(spelling, it)).collect();
    l.pinned = pins.clone();
    let pager = !(page == 0 && is_last);
    match orient() {
        Orient::Horizontal => {
            // 字号可定制（默认 21px）：行高、序号列宽、序号字号随基准字号等比放大/缩小
            let fs = theme::font_px();
            let row_h = sc(T::ROW_H.max(fs + 19));
            let pad = sc(T::PAD_X);
            let ipad = sc(T::ITEM_PAD_X);
            let idx_w = sc(((fs as f64 * 0.52).round() as i32).max(T::IDX_W));
            let gap = sc(T::IDX_GAP);
            let pin_shift = sc(T::PIN_W) + sc(T::PIN_GAP);
            let arrow = sc(T::ARROW_ZONE);
            let pager_w = if pager { arrow * 2 } else { 0 };
            let mut x = pad;
            let f = font(sc(fs));
            unsafe {
                let old = SelectObject(hdc, f.into());
                for (i, it) in items.iter().enumerate() {
                    let extra = if pins[i] { pin_shift } else { 0 };
                    let w = ipad * 2 + idx_w + gap + extra + item_width(hdc, it, sc(fs));
                    l.rects.push(RECT {
                        left: x,
                        top: 0,
                        right: x + w,
                        bottom: row_h,
                    });
                    x += w;
                }
                SelectObject(hdc, old);
            }
            l.w = x + pad + pager_w;
            l.h = row_h;
            l.prev = RECT {
                left: l.w - pager_w,
                top: 0,
                right: l.w - pager_w + arrow,
                bottom: row_h,
            };
            l.next = RECT {
                left: l.w - arrow,
                top: 0,
                right: l.w,
                bottom: row_h,
            };
            l.idx_dx = ipad;
            l.idx_w = idx_w;
            l.text_dx = ipad + idx_w + gap;
            l.pin_shift = pin_shift;
            l.inset_x = sc(T::HL_INSET_X);
            l.inset_y = sc(T::HL_INSET_Y);
            l.font_text = sc(fs);
            l.font_index = sc(((fs as f64 * 17.0 / 21.0).round() as i32).max(9));
        }
        Orient::Vertical => {
            // 竖向字号按基准字号的 19/21 折算（默认 19px），行高（34）同步放宽
            let fs = theme::font_px();
            let fs_v = ((fs as f64 * 19.0 / 21.0).round() as i32).max(11);
            let row_h = sc(T::V_ROW_H.max(fs_v + 15));
            let pad_x = sc(T::PAD_X);
            let pad_y = sc(T::V_PAD_Y);
            let ipad = sc(T::ITEM_PAD_X);
            let idx_w = sc(((fs_v as f64 * 0.55).round() as i32).max(T::IDX_W));
            let gap = sc(T::IDX_GAP);
            let pin_shift = sc(T::PIN_W) + sc(T::PIN_GAP);
            let pag_h = if pager { sc(T::V_PAGER_H) } else { 0 };
            let mut max_w = sc(T::V_MIN_W);
            let f = font(sc(fs_v));
            unsafe {
                let old = SelectObject(hdc, f.into());
                for (i, it) in items.iter().enumerate() {
                    let extra = if pins[i] { pin_shift } else { 0 };
                    max_w = max_w.max(ipad * 2 + idx_w + gap + extra + item_width(hdc, it, sc(fs_v)));
                }
                SelectObject(hdc, old);
            }
            let col_w = max_w;
            let w = col_w + pad_x * 2;
            let h = pad_y * 2 + row_h * items.len() as i32 + pag_h;
            for i in 0..items.len() {
                let top = pad_y + row_h * i as i32;
                l.rects.push(RECT {
                    left: pad_x,
                    top,
                    right: pad_x + col_w,
                    bottom: top + row_h,
                });
            }
            l.w = w;
            l.h = h;
            let cx = w / 2;
            let zone = sc(T::ARROW_ZONE);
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
            l.idx_dx = ipad;
            l.idx_w = idx_w;
            l.text_dx = ipad + idx_w + gap;
            l.pin_shift = pin_shift;
            l.inset_x = sc(T::HL_INSET_X);
            l.inset_y = sc(3);
            l.font_text = sc(fs_v);
            l.font_index = sc(((fs_v as f64 * 15.0 / 19.0).round() as i32).max(8));
        }
    }
    l.pager = pager;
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
    if st.items.is_empty() || l.rects.len() != st.items.len() {
        return Hit::None;
    }
    if l.pager {
        if rect_contains(&l.prev, x, y) {
            return Hit::PagerPrev;
        }
        if rect_contains(&l.next, x, y) {
            return Hit::PagerNext;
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

fn draw_text(dc: HDC, s: &str, rc: &mut RECT, flags: DRAW_TEXT_FORMAT) {
    let mut w: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        DrawTextW(dc, &mut w[..], rc, flags);
    }
}

/// 一枚尖角：`dir` = -1 左、+1 右，尖点在 (cx, cy)。
fn chevron(g: &Gfx, cx: i32, cy: i32, dir: i32, color: (u8, u8, u8)) {
    let w = sc(T::CHEV_W);
    let hh = sc(T::CHEV_H) / 2;
    let (cx, cy) = (cx as f32, cy as f32);
    let tip = cx + (dir * w) as f32 / 2.0;
    let back = cx - (dir * w) as f32 / 2.0;
    let pen = sc(T::CHEV_PEN).max(1) as f32;
    g.polyline(
        &[(back, cy - hh as f32), (tip, cy), (back, cy + hh as f32)],
        false,
        None,
        Some((argb(color), pen)),
    );
}

/// 图钉图标（置顶标记）：横帽 + 上宽下窄钉身 + 竖直尖针。`cx` 为水平中心，`cy` 为垂直中心。
fn draw_pin(g: &Gfx, cx: i32, cy: i32, color: (u8, u8, u8), s: f32) {
    let x = cx as f32;
    let y = cy as f32 - 7.4 * s;
    let c = argb(color);
    // 帽（横向圆角条）
    g.round_rect(x - 5.0 * s, y, x + 5.0 * s, y + 4.0 * s, 2.0 * s, Some(c), None);
    // 钉身（梯形）
    g.polyline(
        &[
            (x - 2.9 * s, y + 3.4 * s),
            (x + 2.9 * s, y + 3.4 * s),
            (x + 1.2 * s, y + 9.8 * s),
            (x - 1.2 * s, y + 9.8 * s),
        ],
        true,
        Some(c),
        None,
    );
    // 尖针
    g.line(x, y + 9.4 * s, x, y + 14.6 * s, c, 1.5 * s);
}

fn paint(h: HWND, dc: HDC) {
    let st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    let mut rc = RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut rc);
        let b = bg_brush();
        FillRect(dc, &rc, b);
        SetBkMode(dc, TRANSPARENT);
    }
    let l = if st.layout.rects.len() == st.items.len() && st.layout.w > 0 {
        st.layout.clone()
    } else {
        compute_layout(dc, &st.items, &st.spelling, st.page, st.is_last)
    };
    // 无描边：白卡片边缘 + DWM 投影就是微信输入法那种干净浮层
    let Some(g) = Gfx::new(dc) else { return };
    let t = theme::cur();

    let mx = if l.inset_x > 0 { l.inset_x } else { sc(3) };
    let my = if l.inset_y > 0 { l.inset_y } else { sc(4) };
    for (i, item) in st.items.iter().enumerate() {
        let Some(r) = l.rects.get(i).copied() else { break };
        let sel = i == st.selected;
        if sel || st.hover == Hit::Item(i) {
            g.round_rect(
                (r.left + mx) as f32,
                (r.top + my) as f32,
                (r.right - mx) as f32,
                (r.bottom - my) as f32,
                sc(T::HL_RADIUS) as f32,
                Some(argb(if sel { t.cand_hl_bg } else { t.cand_hover })),
                None,
            );
        }

        // 序号：固定列宽 + 居中，1~9 与 10+ 竖直对齐
        let idx_left = r.left + l.idx_dx;
        let idx_w = if l.idx_w > 0 { l.idx_w } else { sc(T::IDX_W) };
        let mut idx_rc = RECT {
            left: idx_left,
            top: r.top + sc(T::IDX_DY),
            right: idx_left + idx_w,
            bottom: r.bottom,
        };
        unsafe {
            let f = font(l.font_index);
            let old = SelectObject(dc, f.into());
            SetTextColor(dc, rgb(if sel { t.cand_on_index } else { t.cand_index }));
            draw_text(
                dc,
                &(i + 1).to_string(),
                &mut idx_rc,
                DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX,
            );
            SelectObject(dc, old);
        }

        // 置顶钉子：画在序号右侧、正文左侧
        let pinned = l.pinned.get(i).copied().unwrap_or(false);
        if pinned {
            let gap = sc(T::IDX_GAP);
            let pin_w = sc(T::PIN_W);
            let pcx = r.left + l.idx_dx + idx_w + gap + pin_w / 2;
            let pcy = (r.top + r.bottom) / 2;
            let pin_col = if sel { t.cand_on } else { t.cand_hl_bg };
            draw_pin(&g, pcx, pcy, pin_col, scale() as f32);
        }

        // 正文
        let txt_left = r.left + l.text_dx + if pinned { l.pin_shift } else { 0 };
        let mut t_rc = RECT {
            left: txt_left,
            top: r.top,
            right: r.right - mx - sc(2),
            bottom: r.bottom,
        };
        let fg = if sel { t.cand_on } else { t.cand_text };
        unsafe {
            let f = font(l.font_text);
            let old = SelectObject(dc, f.into());
            SetTextColor(dc, rgb(fg));
            // Emoji / 复杂符号走 DirectWrite 彩色文本；失败再退回 GDI
            let colored = crate::emojitext::needs(item)
                && crate::emojitext::draw(dc, item, t_rc, l.font_text, theme::font_weight(), fg);
            if !colored {
                draw_text(
                    dc,
                    item,
                    &mut t_rc,
                    DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX,
                );
            }
            SelectObject(dc, old);
        }
    }

    if l.pager {
        let can_prev = st.page > 0;
        let can_next = !st.is_last;
        let pc = (
            (l.prev.left + l.prev.right) / 2,
            (l.prev.top + l.prev.bottom) / 2,
        );
        let nc = (
            (l.next.left + l.next.right) / 2,
            (l.next.top + l.next.bottom) / 2,
        );
        if can_prev && st.hover == Hit::PagerPrev {
            g.round_rect(
                l.prev.left as f32,
                (l.prev.top + sc(4)) as f32,
                l.prev.right as f32,
                (l.prev.bottom - sc(4)) as f32,
                sc(6) as f32,
                Some(argb(t.cand_hover)),
                None,
            );
        }
        if can_next && st.hover == Hit::PagerNext {
            g.round_rect(
                l.next.left as f32,
                (l.next.top + sc(4)) as f32,
                l.next.right as f32,
                (l.next.bottom - sc(4)) as f32,
                sc(6) as f32,
                Some(argb(t.cand_hover)),
                None,
            );
        }
        chevron(&g, pc.0, pc.1, -1, if can_prev { t.cand_arrow } else { t.cand_arrow_off });
        chevron(&g, nc.0, nc.1, 1, if can_next { t.cand_arrow } else { t.cand_arrow_off });
    }
}

// ---------------------------------------------------------------- 刷新窗口

fn refresh_window() {
    let Some(h) = hwnd() else { return };
    let mut st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    if !st.visible || st.items.is_empty() {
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
    if st.layout.rects.len() != st.items.len() || st.layout.w == 0 {
        let l = measure(&st);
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
        let (need_pos, need_rgn) = WIN_GEO.with(|cell| {
            let c = cell.borrow();
            (
                !c.shown || c.x != x || c.y != y || c.w != w || c.h != hgt,
                c.rgn_w != w || c.rgn_h != hgt,
            )
        });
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
        let (rx, ry) = (x, y);
        if let Ok(mut g) = STATE.lock() {
            if let Some(s) = g.as_mut() {
                s.x = rx;
                s.y = ry;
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
                    if s.layout.rects.len() != s.items.len() || s.layout.w == 0 {
                        let l = measure(s);
                        s.layout = l;
                    }
                    let hit = hit_test(s, x, y);
                    let changed = hit != s.hover;
                    s.hover = hit;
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
                    // 不持 STATE 锁调 hook（hook 会锁引擎并回写窗口状态）
                    let _ = f(forward);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            TRACKING.with(|c| c.set(false));
            let changed = if let Ok(mut g) = STATE.lock() {
                if let Some(s) = g.as_mut() {
                    let was = s.hover != Hit::None;
                    s.hover = Hit::None;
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
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let st = STATE.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
            if st.items.is_empty() {
                return LRESULT(0);
            }
            let mut probe = st.clone();
            if probe.layout.rects.len() != probe.items.len() {
                probe.layout = measure(&probe);
            }
            match hit_test(&probe, x, y) {
                // 1) 点翻页指示：直接让服务翻页（不经过探针）
                hit @ (Hit::PagerPrev | Hit::PagerNext) => {
                    let forward = hit == Hit::PagerNext;
                    let hook = FLIP_HOOK.lock().ok().and_then(|g| *g);
                    if let Some(f) = hook {
                        // 注意：不要在持 STATE 锁时调 hook（hook 会锁引擎并再进窗口状态）
                        let _ = f(forward);
                    }
                }
                // 2) 点候选项：通知探针提交，同时先把窗口收起
                Hit::Item(i) => {
                    let sink = st.sink;
                    if let Ok(mut g) = STATE.lock() {
                        if let Some(s) = g.as_mut() {
                            s.selected = i;
                            s.visible = false;
                            s.hover = Hit::None;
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
                Hit::None => {}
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
                if probe.layout.rects.len() != probe.items.len() {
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

/// 注入翻页回调：点击窗内尖角时调用，返回是否真的翻了页。
/// 主题切换后请求重绘（bg_brush 缓存键含主题代次，会自动重建底色刷）。
pub fn apply_theme() {
    if let Some(h) = hwnd() {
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
    std::thread::spawn(|| unsafe {
        gfx_init();
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name = wide_nul("ZimeCandidateWindow");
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
        let title = wide_nul("Zime");
        let h = match CreateWindowExW(
            WINDOW_EX_STYLE(0x0000_0008 | 0x0800_0000), // WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(0x8000_0000 | 0x0004_0000), // WS_POPUP | WS_THICKFRAME（为了 DWM 圆角与投影）
            0,
            0,
            100,
            T::ROW_H,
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
        });
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

/// 更新候选内容与页信息（翻页/右键菜单刷新时用），保持当前位置与可见状态。
pub fn update_items(spelling: String, items: Vec<String>, page: usize, is_last: bool) {
    if let Ok(mut g) = STATE.lock() {
        if let Some(s) = g.as_mut() {
            let changed = s.items != items || s.spelling != spelling;
            s.spelling = spelling;
            s.items = items;
            s.selected = 0;
            s.visible = true;
            s.page = page;
            s.is_last = is_last;
            s.hover = Hit::None;
            if changed {
                s.layout = Layout::default();
            }
        }
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

/// 排列方向等外观变化后调用：重算布局并重画。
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
