//! 主题 token（浅色 / 深色）与主题模式解析。
//!
//! 候选窗与状态栏共用同一份 token：
//! - `light` 与此前"微信式浅色皮肤"逐值一致（白卡片 + 品牌蓝选中胶囊）；
//! - `dark` 是深灰浮层（#232529 底）+ 同一品牌蓝（#2C6BEA）作选中胶囊/开关态，
//!   正文浅灰白、序号与关闭态中灰、悬停更深一档；
//! - 模式 `auto` 跟随系统「应用使用浅色主题」（AppsUseLightTheme），
//!   系统切换时两扇窗收到 WM_SETTINGCHANGE 后调用 `refresh_auto()` 即时换肤。
//!
//! `gen()` 是"已解析深浅"的代次：每次深浅翻转 +1，窗口背景画刷缓存把它并进 key，
//! 换成深色后不会复用到旧的白刷子。

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

/// 一套完整配色（GDI 用 (r,g,b) 元组，与 gfx::argb / rgb 直接对接）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tokens {
    // —— 候选窗 ——
    pub cand_bg: (u8, u8, u8),
    pub cand_text: (u8, u8, u8),
    pub cand_index: (u8, u8, u8),
    /// 选中项正文 / 序号
    pub cand_on: (u8, u8, u8),
    pub cand_on_index: (u8, u8, u8),
    /// 选中胶囊底色（品牌蓝）
    pub cand_hl_bg: (u8, u8, u8),
    pub cand_hover: (u8, u8, u8),
    pub cand_arrow: (u8, u8, u8),
    pub cand_arrow_off: (u8, u8, u8),
    // —— 状态栏 ——
    pub bar_bg: (u8, u8, u8),
    pub bar_sep: (u8, u8, u8),
    pub bar_hover: (u8, u8, u8),
    pub bar_on: (u8, u8, u8),
    pub bar_off: (u8, u8, u8),
    pub bar_logo: (u8, u8, u8),
    pub bar_white: (u8, u8, u8),
}

/// 浅色：历史值原样保留。
pub const LIGHT: Tokens = Tokens {
    cand_bg: (255, 255, 255),
    cand_text: (51, 51, 51),
    cand_index: (153, 153, 153),
    cand_on: (255, 255, 255),
    cand_on_index: (255, 255, 255),
    cand_hl_bg: (44, 107, 234),
    cand_hover: (240, 244, 252),
    cand_arrow: (153, 153, 153),
    cand_arrow_off: (214, 216, 220),
    bar_bg: (255, 255, 255),
    bar_sep: (236, 238, 241),
    bar_hover: (240, 244, 252),
    bar_on: (44, 107, 234),
    bar_off: (140, 140, 140),
    bar_logo: (44, 107, 234),
    bar_white: (255, 255, 255),
};

/// 深色：浮层深灰底 + 同品牌蓝。
pub const DARK: Tokens = Tokens {
    cand_bg: (35, 37, 41),
    cand_text: (232, 234, 238),
    cand_index: (138, 143, 152),
    cand_on: (255, 255, 255),
    cand_on_index: (255, 255, 255),
    cand_hl_bg: (44, 107, 234),
    cand_hover: (52, 56, 64),
    cand_arrow: (150, 155, 165),
    cand_arrow_off: (78, 82, 90),
    bar_bg: (35, 37, 41),
    bar_sep: (58, 62, 70),
    bar_hover: (52, 56, 64),
    bar_on: (44, 107, 234),
    bar_off: (112, 117, 126),
    bar_logo: (44, 107, 234),
    bar_white: (255, 255, 255),
};

const M_AUTO: u8 = 0;
const M_LIGHT: u8 = 1;
const M_DARK: u8 = 2;

static MODE: AtomicU8 = AtomicU8::new(M_AUTO);
static RESOLVED_DARK: AtomicBool = AtomicBool::new(false);
static GEN: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- 外观自定义
//
// 在深/浅主题之上，允许用户单独定制候选窗的字号、字重、文字色与背景色。
// 任一改动都会推进 GEN，窗口背景刷与状态栏缓存随之失效并重绘。
// 颜色用 0xRRGGBB 存，`AUTO_COLOR` 表示"跟随主题"。

pub type Rgb = (u8, u8, u8);

const AUTO_COLOR: u32 = 0xFFFF_FFFF;
/// 候选窗字号范围（96 DPI 设计像素，窗口按 DPI 等比缩放）。
pub const FONT_PX_MIN: i32 = 15;
pub const FONT_PX_MAX: i32 = 32;
pub const FONT_PX_DEFAULT: i32 = 21;
pub const FONT_WEIGHT_DEFAULT: u32 = 400;
/// 字重只开放四档，避免出现系统字体没有对应字面的怪值。
pub const FONT_WEIGHTS: [u32; 4] = [400, 500, 600, 700];

static CAND_BG: AtomicU32 = AtomicU32::new(AUTO_COLOR);
static CAND_TEXT: AtomicU32 = AtomicU32::new(AUTO_COLOR);
/// 首选字（选中项）背景色；AUTO_COLOR = 跟随主题（品牌蓝）。
static CAND_HL: AtomicU32 = AtomicU32::new(AUTO_COLOR);
static FONT_PX: AtomicU32 = AtomicU32::new(0);
static FONT_WEIGHT: AtomicU32 = AtomicU32::new(0);

fn pack(c: Rgb) -> u32 {
    ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | (c.2 as u32)
}

fn unpack(v: u32) -> Option<Rgb> {
    if v == AUTO_COLOR {
        None
    } else {
        Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
}

/// 解析 `#RRGGBB` / `RRGGBB`（`#` 可省，大小写不敏感）。
pub fn parse_color(s: &str) -> Option<Rgb> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()?;
    let g = u8::from_str_radix(&t[2..4], 16).ok()?;
    let b = u8::from_str_radix(&t[4..6], 16).ok()?;
    Some((r, g, b))
}

/// 规范成 `#RRGGBB`。
pub fn format_color(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2)
}

fn bump() {
    GEN.fetch_add(1, Ordering::SeqCst);
}

/// 候选窗背景色：`Some` 自定义、`None` 恢复跟随主题。返回是否真的变了。
pub fn set_cand_bg(v: Option<Rgb>) -> bool {
    let nv = v.map(pack).unwrap_or(AUTO_COLOR);
    if CAND_BG.swap(nv, Ordering::SeqCst) != nv {
        bump();
        true
    } else {
        false
    }
}

/// 候选窗文字颜色：`Some` 自定义、`None` 恢复跟随主题。返回是否真的变了。
pub fn set_cand_text(v: Option<Rgb>) -> bool {
    let nv = v.map(pack).unwrap_or(AUTO_COLOR);
    if CAND_TEXT.swap(nv, Ordering::SeqCst) != nv {
        bump();
        true
    } else {
        false
    }
}

pub fn cand_bg() -> Option<Rgb> {
    unpack(CAND_BG.load(Ordering::SeqCst))
}

pub fn cand_text() -> Option<Rgb> {
    unpack(CAND_TEXT.load(Ordering::SeqCst))
}

/// 首选字背景色：`Some` 自定义、`None` 恢复跟随主题（品牌蓝）。返回是否真的变了。
pub fn set_cand_hl(v: Option<Rgb>) -> bool {
    let nv = v.map(pack).unwrap_or(AUTO_COLOR);
    if CAND_HL.swap(nv, Ordering::SeqCst) != nv {
        bump();
        true
    } else {
        false
    }
}

pub fn cand_hl() -> Option<Rgb> {
    unpack(CAND_HL.load(Ordering::SeqCst))
}

/// 设置候选窗字号（96 DPI 设计像素，15..=32）。非法返回 None 且不改状态。
pub fn set_font_px(px: i32) -> Option<i32> {
    if !(FONT_PX_MIN..=FONT_PX_MAX).contains(&px) {
        return None;
    }
    let nv = px as u32;
    if FONT_PX.swap(nv, Ordering::SeqCst) != nv {
        bump();
    }
    Some(px)
}

/// 当前生效的基准字号（96 DPI 设计像素）。
pub fn font_px() -> i32 {
    match FONT_PX.load(Ordering::SeqCst) {
        0 => FONT_PX_DEFAULT,
        v => v as i32,
    }
}

/// 设置候选窗字重（400 / 500 / 600 / 700）。非法返回 None 且不改状态。
pub fn set_font_weight(w: u32) -> Option<u32> {
    if !FONT_WEIGHTS.contains(&w) {
        return None;
    }
    if FONT_WEIGHT.swap(w, Ordering::SeqCst) != w {
        bump();
    }
    Some(w)
}

/// 当前生效的字重（CreateFontW 的 lfWeight）。
pub fn font_weight() -> u32 {
    match FONT_WEIGHT.load(Ordering::SeqCst) {
        0 => FONT_WEIGHT_DEFAULT,
        v => v,
    }
}

fn lum(c: Rgb) -> f32 {
    (0.299 * c.0 as f32 + 0.587 * c.1 as f32 + 0.114 * c.2 as f32) / 255.0
}

/// 按比例把 a 混向 b（t=0 → a，t=1 → b）。
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

/// 把配置/协议里的主题写法规范化；非法返回 None。
pub fn parse_mode(s: &str) -> Option<&'static str> {
    match s.trim().to_ascii_lowercase().as_str() {
        "auto" => Some("auto"),
        "light" => Some("light"),
        "dark" => Some("dark"),
        _ => None,
    }
}

fn code_of(canon: &str) -> u8 {
    match canon {
        "light" => M_LIGHT,
        "dark" => M_DARK,
        _ => M_AUTO,
    }
}

fn resolve(code: u8) -> bool {
    match code {
        M_LIGHT => false,
        M_DARK => true,
        _ => zime_reg::system_prefers_dark(),
    }
}

fn store(resolved_dark: bool) {
    let prev = RESOLVED_DARK.swap(resolved_dark, Ordering::SeqCst);
    if prev != resolved_dark {
        GEN.fetch_add(1, Ordering::SeqCst);
    }
}

/// 设置主题模式（auto / light / dark）。返回规范化后的模式名；非法返回 None 且不改状态。
pub fn set_mode(s: &str) -> Option<&'static str> {
    let canon = parse_mode(s)?;
    let code = code_of(canon);
    MODE.store(code, Ordering::SeqCst);
    store(resolve(code));
    Some(canon)
}

/// `auto` 模式下重新读系统偏好；深浅发生变化返回 true（并推进代次）。
pub fn refresh_auto() -> bool {
    if MODE.load(Ordering::SeqCst) != M_AUTO {
        return false;
    }
    let d = zime_reg::system_prefers_dark();
    let prev = RESOLVED_DARK.swap(d, Ordering::SeqCst);
    if prev != d {
        GEN.fetch_add(1, Ordering::SeqCst);
        true
    } else {
        false
    }
}

/// 当前模式（"auto" / "light" / "dark"）。
pub fn mode() -> &'static str {
    match MODE.load(Ordering::SeqCst) {
        M_LIGHT => "light",
        M_DARK => "dark",
        _ => "auto",
    }
}

/// 当前实际生效的是否为深色。
pub fn is_dark() -> bool {
    RESOLVED_DARK.load(Ordering::SeqCst)
}

/// 当前生效的 token 集合：在深/浅基础色上叠加用户自定义（背景色 / 文字色），
/// 并派生序号、悬停、翻页尖角的颜色，保证任意配色下层次都清楚。
pub fn cur() -> Tokens {
    let mut t = if is_dark() { DARK } else { LIGHT };
    let bg = cand_bg();
    let text = cand_text();
    let hl = cand_hl();
    if bg.is_none() && text.is_none() && hl.is_none() {
        return t;
    }
    if let Some(b) = bg {
        t.cand_bg = b;
    }
    t.cand_text = match text {
        Some(c) => c,
        // 背景自定义而文字仍自动：按背景亮度选深/浅文字
        None => {
            if lum(t.cand_bg) > 0.6 {
                (51, 51, 51)
            } else {
                (232, 234, 238)
            }
        }
    };
    t.cand_index = mix(t.cand_bg, t.cand_text, 0.42);
    t.cand_hover = mix(t.cand_bg, t.cand_text, 0.08);
    t.cand_arrow = mix(t.cand_bg, t.cand_text, 0.45);
    t.cand_arrow_off = mix(t.cand_bg, t.cand_text, 0.22);
    // 首选字（选中项）胶囊：默认品牌蓝，可自定义；白/深色文字按胶囊底色亮度自适应
    t.cand_hl_bg = hl.unwrap_or(LIGHT.cand_hl_bg);
    let on = if lum(t.cand_hl_bg) > 0.6 {
        (31, 35, 40)
    } else {
        (255, 255, 255)
    };
    t.cand_on = on;
    t.cand_on_index = on;
    t
}

/// 深浅代次：翻转一次 +1，用于窗口背景刷缓存失效。
pub fn gen() -> u64 {
    GEN.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_modes() {
        assert_eq!(parse_mode("auto"), Some("auto"));
        assert_eq!(parse_mode(" DARK "), Some("dark"));
        assert_eq!(parse_mode("Light"), Some("light"));
        assert_eq!(parse_mode("blue"), None);
        assert_eq!(parse_mode(""), None);
    }

    #[test]
    fn tokens_are_distinct_and_brand_blue_kept() {
        assert_eq!(LIGHT.cand_hl_bg, (44, 107, 234));
        assert_eq!(DARK.cand_hl_bg, LIGHT.cand_hl_bg);
        assert_eq!(DARK.bar_on, LIGHT.bar_on);
        assert_eq!(DARK.bar_logo, LIGHT.bar_logo);
        assert_ne!(LIGHT.cand_bg, DARK.cand_bg);
        assert_ne!(LIGHT.bar_bg, DARK.bar_bg);
        assert_ne!(LIGHT.cand_text, DARK.cand_text);
        // 浅色底比深色底亮
        assert!(LIGHT.cand_bg.0 > DARK.cand_bg.0);
    }

    #[test]
    fn parse_hex_colors() {
        assert_eq!(parse_color("#2C6BEA"), Some((44, 107, 234)));
        assert_eq!(parse_color("ff0000"), Some((255, 0, 0)));
        assert_eq!(format_color((44, 107, 234)), "#2C6BEA");
        assert_eq!(parse_color("#fff"), None);
        assert_eq!(parse_color("zzzzzz"), None);
    }

    #[test]
    fn overrides_apply_and_reset() {
        let _ = set_mode("light");
        assert_eq!(cur().cand_bg, LIGHT.cand_bg);
        assert!(set_cand_bg(Some((100, 10, 20))));
        assert!(!set_cand_bg(Some((100, 10, 20))));
        let t = cur();
        assert_eq!(t.cand_bg, (100, 10, 20));
        assert!(lum(t.cand_text) > 0.6); // 深底自动配浅字
        assert_ne!(t.cand_index, t.cand_text);
        assert!(set_cand_text(Some((250, 200, 10))));
        assert_eq!(cur().cand_text, (250, 200, 10));
        // 首选字背景色：自定义后选中文字色按亮度自适应
        assert!(set_cand_hl(Some((250, 230, 180))));
        let th = cur();
        assert_eq!(th.cand_hl_bg, (250, 230, 180));
        assert!(lum(th.cand_on) < 0.3);
        set_cand_hl(Some((20, 40, 80)));
        let td = cur();
        assert_eq!(td.cand_hl_bg, (20, 40, 80));
        assert_eq!(td.cand_on, (255, 255, 255));
        assert!(!set_cand_hl(Some((20, 40, 80))));
        set_cand_hl(None);
        let t0 = cur();
        assert_eq!(t0.cand_hl_bg, LIGHT.cand_hl_bg);
        assert_eq!(t0.cand_on, (255, 255, 255));
        assert!(set_cand_bg(None));
        assert!(set_cand_text(None));
        assert_eq!(cur().cand_bg, LIGHT.cand_bg);
        assert_eq!(cur().cand_text, LIGHT.cand_text);
        assert_eq!(set_font_px(10), None);
        assert_eq!(set_font_px(32), Some(32));
        assert_eq!(font_px(), 32);
        set_font_px(FONT_PX_DEFAULT);
        assert_eq!(set_font_weight(550), None);
        assert_eq!(set_font_weight(700), Some(700));
        assert_eq!(font_weight(), 700);
        set_font_weight(FONT_WEIGHT_DEFAULT);
        assert_eq!(font_weight(), 400);
    }

    #[test]
    fn set_mode_flips_gen() {
        let _ = set_mode("light");
        assert!(!is_dark());
        let g0 = gen();
        assert_eq!(set_mode("dark"), Some("dark"));
        assert!(is_dark());
        assert_ne!(gen(), g0);
        assert_eq!(set_mode("auto"), Some("auto"));
        assert_eq!(mode(), "auto");
        assert_eq!(set_mode("oops"), None);
        assert_eq!(mode(), "auto");
    }
}
