//! 主题 token（浅色 / 深色）与形态设置。
//!
//! 默认皮肤「素笺 SuJian」：纸白表面 + 墨色字 + 唯一朱砂强调色。
//! - `light`：表面 #FFFFFF、墨 #1B1A18、次级墨 #67645E、三级墨 #78746C、朱砂 #C2462C；
//! - `dark`：表面 #1B1B19、墨 #F3F1EC、次级墨 #A6A29A、三级墨 #8E8A82、朱砂 #EC6A4C；
//! - 朱砂只出现在四处：输入光标、组字串下划线、选中候选的序号与 2px 批注线、状态栏激活键。
//!   选中候选默认铺一层极浅的朱砂底（浅色 4% / 深色 8%，`sel_fill` 可关），悬停/按下只叠一层
//!   极浅的墨色（hover 5%、press 9%）。
//! - 无障碍：系统关闭窗口动画（SPI_GETCLIENTAREAANIMATION）时 `reduced_motion()` 为真，
//!   窗口跳过出现动画 / 翻页淡入 / 光标闪烁；高对比主题（SPI_GETHIGHCONTRAST）下 `cur()`
//!   改用系统色（COLOR_WINDOW / COLOR_WINDOWTEXT / COLOR_HIGHLIGHT）。`refresh_system()`
//!   在 WM_SETTINGCHANGE 时重读，有变化就推进代次。
//! - 模式 `auto` 跟随系统「应用使用浅色主题」，系统切换时两扇窗收到 WM_SETTINGCHANGE
//!   后调用 `refresh_auto()` 即时换肤。
//!
//! 候选窗形态：`double`（双行，默认）/ `single`（单行紧凑）/ `panel`（展开面板）；
//! 单行紧凑形态不显示拼音串（`single_py` 旧开关保留存储但不再生效）。
//! 外观支持分别指定中文字体与拼音字体（`font_cn` / `font_py`，默认 Microsoft YaHei UI）。
//!
//! `gen()` 是"已解析深浅 / 覆盖色变化"的代次：每次变化 +1，窗口画刷缓存把它并进 key。

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

/// 一套完整配色（GDI 用 (r,g,b) 元组，与 gfx::argb / rgb 直接对接）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tokens {
    /// 表面：候选窗 / 状态栏 / 面板底色
    pub surface: (u8, u8, u8),
    /// 外描边（浮层 1px 边）
    pub border: (u8, u8, u8),
    /// 分隔线（候选窗顶栏下沿 / 状态栏分隔线）
    pub line: (u8, u8, u8),
    /// 悬停底色（墨 5% 叠在表面上）
    pub hover: (u8, u8, u8),
    /// 按下底色（墨 9%）
    pub press: (u8, u8, u8),
    /// 主文字（墨）
    pub ink: (u8, u8, u8),
    /// 次级文字（拼音串、页码、未激活按钮文字）
    pub ink2: (u8, u8, u8),
    /// 三级文字（序号、弱提示、禁用）
    pub ink3: (u8, u8, u8),
    /// 唯一强调色：朱砂
    pub accent: (u8, u8, u8),
}

/// 浅色：纸白。
pub const LIGHT: Tokens = Tokens {
    surface: (255, 255, 255),
    border: (237, 237, 236),
    line: (234, 234, 234),
    hover: (244, 244, 243),
    press: (234, 234, 234),
    ink: (27, 26, 24),
    ink2: (103, 100, 94),
    ink3: (120, 116, 108),
    accent: (194, 70, 44),
};

/// 深色：墨夜。
pub const DARK: Tokens = Tokens {
    surface: (27, 27, 25),
    border: (48, 48, 46),
    line: (50, 50, 48),
    hover: (43, 43, 41),
    press: (54, 54, 53),
    ink: (243, 241, 236),
    ink2: (166, 162, 154),
    ink3: (142, 138, 130),
    accent: (236, 106, 76),
};

/// 主题预设：每套各有一组浅色 / 深色 token，`paper`（素笺，默认）即上面的 LIGHT / DARK。
/// 用户可在设置→外观里整组切换；自定义色（cand_bg / cand_text / cand_hl）仍叠在预设之上。
#[derive(Clone, Copy)]
pub struct Preset {
    pub id: &'static str,
    #[allow(dead_code)]
    pub name: &'static str,
    pub light: Tokens,
    pub dark: Tokens,
}

pub const PRESETS: [Preset; 4] = [
    Preset { id: "paper", name: "素笺", light: LIGHT, dark: DARK },
    Preset {
        id: "eyecare",
        name: "护眼",
        light: Tokens {
            surface: (245, 241, 230),
            border: (226, 220, 204),
            line: (228, 222, 207),
            hover: (236, 231, 217),
            press: (226, 220, 204),
            ink: (58, 53, 44),
            ink2: (110, 102, 88),
            ink3: (126, 118, 102),
            accent: (180, 85, 45),
        },
        dark: Tokens {
            surface: (32, 31, 27),
            border: (56, 54, 46),
            line: (58, 56, 48),
            hover: (48, 46, 39),
            press: (60, 57, 49),
            ink: (238, 234, 222),
            ink2: (172, 166, 150),
            ink3: (146, 140, 126),
            accent: (232, 128, 92),
        },
    },
    Preset {
        id: "indigo",
        name: "靛青",
        light: Tokens {
            surface: (247, 248, 252),
            border: (224, 228, 240),
            line: (227, 231, 241),
            hover: (237, 240, 247),
            press: (226, 230, 242),
            ink: (30, 34, 48),
            ink2: (96, 102, 122),
            ink3: (116, 122, 140),
            accent: (63, 92, 168),
        },
        dark: Tokens {
            surface: (22, 24, 32),
            border: (44, 48, 62),
            line: (46, 50, 64),
            hover: (36, 39, 51),
            press: (47, 51, 65),
            ink: (235, 237, 245),
            ink2: (160, 166, 184),
            ink3: (136, 142, 160),
            accent: (120, 152, 232),
        },
    },
    Preset {
        id: "blossom",
        name: "绯樱",
        light: Tokens {
            surface: (252, 247, 247),
            border: (238, 226, 229),
            line: (239, 229, 231),
            hover: (245, 237, 238),
            press: (238, 226, 229),
            ink: (45, 32, 36),
            ink2: (112, 94, 100),
            ink3: (130, 112, 118),
            accent: (176, 62, 92),
        },
        dark: Tokens {
            surface: (30, 23, 26),
            border: (56, 45, 50),
            line: (58, 47, 52),
            hover: (46, 36, 40),
            press: (58, 46, 51),
            ink: (245, 236, 238),
            ink2: (180, 162, 168),
            ink3: (150, 134, 140),
            accent: (230, 120, 148),
        },
    },
];

/// 候选窗不透明度百分比范围（60..=100，默认 100 = 完全不透明）。
pub const OPACITY_MIN: u32 = 85;
pub const OPACITY_MAX: u32 = 100;
pub const OPACITY_DEFAULT: u32 = 100;

static PRESET: AtomicU8 = AtomicU8::new(0);
static OPACITY: AtomicU32 = AtomicU32::new(OPACITY_DEFAULT);
/// 候选窗投影开关（默认开；关闭时经 DWM 关掉非客户区渲染/投影）。
static SHADOW: AtomicBool = AtomicBool::new(true);

fn preset_index(id: &str) -> Option<usize> {
    PRESETS.iter().position(|p| p.id == id)
}

/// 当前主题预设（id 串）。
#[allow(dead_code)]
pub fn preset() -> &'static str {
    PRESETS[PRESET.load(Ordering::SeqCst) as usize].id
}

/// 解析并设置主题预设；非法返回 None 且不改状态。
pub fn set_preset(id: &str) -> Option<&'static str> {
    let i = preset_index(id.trim())?;
    if PRESET.swap(i as u8, Ordering::SeqCst) != i as u8 {
        bump();
    }
    Some(PRESETS[i].id)
}

/// 当前预设的浅 / 深 token 组。
#[allow(dead_code)]
pub fn preset_tokens() -> Tokens {
    let p = PRESETS[PRESET.load(Ordering::SeqCst) as usize];
    if is_dark() { p.dark } else { p.light }
}

/// 设置候选窗不透明度（85..=100）。下限 85% 保证整窗 alpha 下文字仍有足够对比度；非法返回 None 且不改状态。
pub fn set_opacity(pct: u32) -> Option<u32> {
    if !(OPACITY_MIN..=OPACITY_MAX).contains(&pct) {
        return None;
    }
    OPACITY.store(pct, Ordering::SeqCst);
    Some(pct)
}

/// 候选窗不透明度（85..=100）。
pub fn opacity() -> u32 {
    OPACITY.load(Ordering::SeqCst)
}

/// 把 0..255 的动画透明度映射到用户设置的不透明度上限。
pub fn with_opacity(alpha: u8) -> u8 {
    ((alpha as u32 * opacity()) / 100) as u8
}

/// 设置候选窗投影开关；返回是否开启。
pub fn set_shadow(on: bool) {
    SHADOW.store(on, Ordering::SeqCst);
}

/// 候选窗投影是否开启。
pub fn shadow() -> bool {
    SHADOW.load(Ordering::SeqCst)
}

const M_AUTO: u8 = 0;
const M_LIGHT: u8 = 1;
const M_DARK: u8 = 2;

static MODE: AtomicU8 = AtomicU8::new(M_AUTO);
static RESOLVED_DARK: AtomicBool = AtomicBool::new(false);
static GEN: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- 候选窗形态
//
// double（双行，默认）：上行组字串 + 光标 + 页码，下行候选 + 更多按钮；
// single（单行紧凑）：候选排一行，不显示拼音串；窗口宽度随候选内容变宽，不折行；
// single_wrap（单行折行）：候选排一行，宽度上限 452，放不下时折到下一行；
// panel （展开面板）：5 列 × 2 行大面板，底栏组字串 + 翻页器。

pub const CAND_STYLES: [&str; 4] = ["double", "single", "single_wrap", "panel"];
const STYLE_DOUBLE: u8 = 0;
const STYLE_SINGLE: u8 = 1;
const STYLE_SINGLE_WRAP: u8 = 2;
const STYLE_PANEL: u8 = 3;

static CAND_STYLE: AtomicU8 = AtomicU8::new(STYLE_DOUBLE);
static SINGLE_PY: AtomicBool = AtomicBool::new(true);

/// 解析形态写法（大小写/空白容忍）；非法返回 None。
pub fn parse_cand_style(s: &str) -> Option<&'static str> {
    let low = s.trim().to_ascii_lowercase();
    CAND_STYLES.iter().copied().find(|m| *m == low)
}

fn style_code(canon: &str) -> u8 {
    match canon {
        "single" => STYLE_SINGLE,
        "single_wrap" => STYLE_SINGLE_WRAP,
        "panel" => STYLE_PANEL,
        _ => STYLE_DOUBLE,
    }
}

/// 设置候选窗形态。返回规范化后的形态名；非法返回 None 且不改状态。
pub fn set_cand_style(s: &str) -> Option<&'static str> {
    let canon = parse_cand_style(s)?;
    let code = style_code(canon);
    if CAND_STYLE.swap(code, Ordering::SeqCst) != code {
        bump();
    }
    Some(canon)
}

/// 当前候选窗形态（"double" / "single" / "single_wrap" / "panel"），默认 "double"。
pub fn cand_style() -> &'static str {
    match CAND_STYLE.load(Ordering::SeqCst) {
        STYLE_SINGLE => "single",
        STYLE_SINGLE_WRAP => "single_wrap",
        STYLE_PANEL => "panel",
        _ => "double",
    }
}

/// 单行形态是否在行首显示折叠拼音；返回是否真的变了。
pub fn set_single_py(on: bool) -> bool {
    if SINGLE_PY.swap(on, Ordering::SeqCst) != on {
        bump();
        true
    } else {
        false
    }
}

/// 单行形态是否显示行首拼音（旧开关，保留存储与 API 供配置兼容；单行现在一律不显示拼音串）。
#[allow(dead_code)]
pub fn single_py() -> bool {
    SINGLE_PY.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------- 外观自定义
//
// 在深/浅主题之上，允许用户单独定制候选窗的字号、字重、背景色、文字色与强调色。
// 任一改动都会推进 GEN，窗口背景刷与缓存随之失效并重绘。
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
/// 强调色（朱砂位）；AUTO_COLOR = 跟随主题。
static CAND_HL: AtomicU32 = AtomicU32::new(AUTO_COLOR);
/// 选中候选是否铺一层浅朱砂底（默认开）。
static SEL_FILL: AtomicBool = AtomicBool::new(true);
/// 系统是否关闭了窗口动画（SPI_GETCLIENTAREAANIMATION）。
static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);
/// 系统是否处于高对比主题（SPI_GETHIGHCONTRAST）。
static HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);
static FONT_PX: AtomicU32 = AtomicU32::new(0);
static FONT_WEIGHT: AtomicU32 = AtomicU32::new(0);

/// 默认字族（Windows 自带，中英文通用）。
pub const FONT_FACE_DEFAULT: &str = "Microsoft YaHei UI";
/// 字族名长度上限（字符）。
pub const FONT_FACE_MAX: usize = 64;

/// 中文字体（候选词/序号/提示）与拼音字体（组字串）；None = 默认字族。
static FONT_CN: Mutex<Option<String>> = Mutex::new(None);
static FONT_PY: Mutex<Option<String>> = Mutex::new(None);

fn clean_face(s: &str) -> Option<String> {
    let t = s.trim().trim_matches('\u{feff}');
    if t.is_empty() || t.chars().count() > FONT_FACE_MAX {
        return None;
    }
    if t.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(t.to_string())
}

fn face_name(g: &Option<String>) -> String {
    g.clone().unwrap_or_else(|| FONT_FACE_DEFAULT.to_string())
}

/// 写字体设置；非法返回 None 且不改状态。返回规范化后的字体名。
fn set_face(slot: &Mutex<Option<String>>, s: &str) -> Option<String> {
    let t = s.trim();
    let reset = t.is_empty() || t == "-" || t.eq_ignore_ascii_case("default");
    let nv = if reset { None } else { Some(clean_face(t)?) };
    let mut g = slot.lock().ok()?;
    if *g != nv {
        *g = nv;
        bump();
    }
    Some(face_name(&g))
}

/// 设置中文字体（空 / `-` / `default` 恢复默认）。返回规范化后的字体名；非法返回 None。
pub fn set_font_cn(s: &str) -> Option<String> {
    set_face(&FONT_CN, s)
}

/// 当前中文字体名。
pub fn font_cn() -> String {
    FONT_CN.lock().map(|g| face_name(&g)).unwrap_or_else(|_| FONT_FACE_DEFAULT.to_string())
}

/// 设置拼音字体（空 / `-` / `default` 恢复默认）。返回规范化后的字体名；非法返回 None。
pub fn set_font_py(s: &str) -> Option<String> {
    set_face(&FONT_PY, s)
}

/// 当前拼音字体名。
pub fn font_py() -> String {
    FONT_PY.lock().map(|g| face_name(&g)).unwrap_or_else(|_| FONT_FACE_DEFAULT.to_string())
}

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

/// 强调色（选中序号/批注线、输入光标、组字下划线）：`Some` 自定义、`None` 跟随主题。返回是否真的变了。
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

/// 选中候选浅底开关；返回是否真的变了。
pub fn set_sel_fill(on: bool) -> bool {
    if SEL_FILL.swap(on, Ordering::SeqCst) != on {
        bump();
        true
    } else {
        false
    }
}

/// 当前是否给选中候选铺浅朱砂底（默认开）。
pub fn sel_fill() -> bool {
    SEL_FILL.load(Ordering::SeqCst)
}

/// 选中候选的浅底色：朱砂按浅色 4% / 深色 8% 叠在表面上。
/// 关闭浅底或系统处于高对比主题时返回 None（只靠序号、加粗与批注线标识选中项）。
pub fn sel_bg() -> Option<Rgb> {
    if !sel_fill() || high_contrast() {
        return None;
    }
    let t = cur();
    Some(mix(t.surface, t.accent, if is_dark() { 0.08 } else { 0.04 }))
}

/// 系统是否关闭了窗口动画（SPI_GETCLIENTAREAANIMATION）。读不到时按「不减少」处理。
pub fn reduced_motion() -> bool {
    REDUCED_MOTION.load(Ordering::SeqCst)
}

/// 系统是否处于高对比主题（SPI_GETHIGHCONTRAST）。
pub fn high_contrast() -> bool {
    HIGH_CONTRAST.load(Ordering::SeqCst)
}

fn read_reduced_motion() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut anim: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut anim as *mut i32 as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && anim == 0
}

fn read_high_contrast() -> bool {
    use windows::Win32::UI::Accessibility::{HIGHCONTRASTW, HCF_HIGHCONTRASTON};
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut hc = HIGHCONTRASTW {
        cbSize: core::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && (hc.dwFlags.0 & HCF_HIGHCONTRASTON.0) != 0
}

/// 重新读取系统无障碍偏好（减少动画 / 高对比）；有变化返回 true（并推进代次）。
pub fn refresh_system() -> bool {
    let rm = read_reduced_motion();
    let hc = read_high_contrast();
    let a = REDUCED_MOTION.swap(rm, Ordering::SeqCst) != rm;
    let b = HIGH_CONTRAST.swap(hc, Ordering::SeqCst) != hc;
    if a || b {
        bump();
        true
    } else {
        false
    }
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

/// 高对比主题下的 tokens：背景 / 文字 / 强调直接取系统色，辅助文字不做灰化混色。
fn hc_tokens() -> Tokens {
    use windows::Win32::Graphics::Gdi::{COLOR_HIGHLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor};
    fn sys(idx: windows::Win32::Graphics::Gdi::SYS_COLOR_INDEX) -> Rgb {
        let c = unsafe { GetSysColor(idx) };
        ((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
    }
    let surface = sys(COLOR_WINDOW);
    let ink = sys(COLOR_WINDOWTEXT);
    let accent = sys(COLOR_HIGHLIGHT);
    Tokens {
        surface,
        border: mix(surface, ink, 0.55),
        line: mix(surface, ink, 0.55),
        hover: mix(surface, ink, 0.14),
        press: mix(surface, ink, 0.24),
        ink,
        ink2: ink,
        ink3: ink,
        accent,
    }
}

/// 当前生效的 token 集合：在深/浅基础色上叠加用户自定义（背景色 / 文字色 / 强调色），
/// 派生次级墨、三级墨、悬停、按下、分隔与描边，保证任意配色下层次都清楚。
/// 高对比主题下改用系统色（不受自定义配色影响，保证可读）。
pub fn cur() -> Tokens {
    if high_contrast() {
        return hc_tokens();
    }
    let preset = PRESETS[PRESET.load(Ordering::SeqCst) as usize];
    let mut t = if is_dark() { preset.dark } else { preset.light };
    let bg = cand_bg();
    let text = cand_text();
    let accent = cand_hl();
    if bg.is_none() && text.is_none() && accent.is_none() {
        return t;
    }
    if let Some(b) = bg {
        t.surface = b;
    }
    t.ink = match text {
        Some(c) => c,
        // 背景自定义而文字仍自动：按背景亮度选深/浅墨色
        None if bg.is_some() => {
            if lum(t.surface) > 0.6 {
                (27, 26, 24)
            } else {
                (243, 241, 236)
            }
        }
        None => t.ink,
    };
    t.ink2 = mix(t.surface, t.ink, 0.68);
    t.ink3 = mix(t.surface, t.ink, 0.60);
    t.hover = mix(t.surface, t.ink, 0.05);
    t.press = mix(t.surface, t.ink, 0.09);
    t.line = mix(t.surface, t.ink, 0.10);
    t.border = match bg {
        Some(_) => mix(t.surface, t.ink, 0.08),
        None => t.border,
    };
    if let Some(a) = accent {
        t.accent = a;
    }
    t
}

/// 深浅 / 覆盖色代次：变化一次 +1，用于窗口画刷与缓存失效。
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
    fn sujian_tokens_light_and_dark() {
        // 朱砂强调：亮 #C2462C / 暗 #EC6A4C
        assert_eq!(LIGHT.accent, (194, 70, 44));
        assert_eq!(DARK.accent, (236, 106, 76));
        // 表面：纸白 / 墨夜
        assert_eq!(LIGHT.surface, (255, 255, 255));
        assert_eq!(DARK.surface, (27, 27, 25));
        assert_eq!(LIGHT.ink, (27, 26, 24));
        assert_eq!(DARK.ink, (243, 241, 236));
        assert!(lum(LIGHT.surface) > lum(LIGHT.ink));
        assert!(lum(DARK.surface) < lum(DARK.ink));
        // 同一配色内层次单调：ink > ink2 > ink3（按与表面的对比）
        let contrast = |a: Rgb, b: Rgb| (lum(a) - lum(b)).abs();
        assert!(contrast(LIGHT.ink, LIGHT.surface) > contrast(LIGHT.ink2, LIGHT.surface));
        assert!(contrast(LIGHT.ink2, LIGHT.surface) > contrast(LIGHT.ink3, LIGHT.surface));
        // 悬停 / 按下只比表面深一点点，不是色块
        assert!(contrast(LIGHT.hover, LIGHT.surface) < 0.06);
        assert!(contrast(LIGHT.press, LIGHT.surface) < 0.12);
    }

    /// T14 三处渲染一致性：四套预设的浅 / 深 token 都满足同一套层次与对比约束
    /// （表面明暗、主 / 次 / 三级墨对比递减、强调色可见、悬停 / 按下 / 线 / 描边不过重）。
    #[test]
    fn all_presets_tokens_consistent() {
        for p in PRESETS.iter() {
            for (dark, tk) in [(false, p.light), (true, p.dark)] {
                let c = |a: Rgb, b: Rgb| (lum(a) - lum(b)).abs();
                let label = format!("{} dark={} ", p.id, dark);
                if dark {
                    assert!(lum(tk.surface) < 0.20, "{}surface too light", label);
                    assert!(lum(tk.ink) > 0.80, "{}ink too dark", label);
                } else {
                    assert!(lum(tk.surface) > 0.80, "{}surface too dark", label);
                    assert!(lum(tk.ink) < 0.25, "{}ink too light", label);
                }
                assert!(c(tk.ink, tk.surface) > 0.55, "{}ink contrast", label);
                assert!(c(tk.ink, tk.surface) > c(tk.ink2, tk.surface), "{}ink>ink2", label);
                assert!(c(tk.ink2, tk.surface) > c(tk.ink3, tk.surface), "{}ink2>ink3", label);
                assert!(c(tk.accent, tk.surface) > 0.15, "{}accent contrast", label);
                assert!(c(tk.hover, tk.surface) < 0.08, "{}hover", label);
                assert!(c(tk.press, tk.surface) < 0.15, "{}press", label);
                assert!(c(tk.line, tk.surface) < 0.12, "{}line", label);
                assert!(c(tk.border, tk.surface) < 0.12, "{}border", label);
                assert!(c(tk.hover, tk.surface) < c(tk.press, tk.surface), "{}hover<press", label);
            }
        }
    }

    #[test]
    fn parse_hex_colors() {
        assert_eq!(parse_color("#C2462C"), Some((194, 70, 44)));
        assert_eq!(parse_color("ff0000"), Some((255, 0, 0)));
        assert_eq!(format_color((194, 70, 44)), "#C2462C");
        assert_eq!(parse_color("#fff"), None);
        assert_eq!(parse_color("zzzzzz"), None);
    }

    #[test]
    fn overrides_apply_and_reset() {
        let _ = set_mode("light");
        assert_eq!(cur().surface, LIGHT.surface);
        assert!(set_cand_bg(Some((100, 10, 20))));
        assert!(!set_cand_bg(Some((100, 10, 20))));
        let t = cur();
        assert_eq!(t.surface, (100, 10, 20));
        assert!(lum(t.ink) > 0.6); // 深底自动配浅字
        assert_ne!(t.ink2, t.ink);
        assert_ne!(t.ink3, t.ink);
        assert!(set_cand_text(Some((250, 200, 10))));
        assert_eq!(cur().ink, (250, 200, 10));
        // 强调色：自定义后生效，重置恢复主题朱砂
        assert!(set_cand_hl(Some((20, 120, 90))));
        assert_eq!(cur().accent, (20, 120, 90));
        assert!(!set_cand_hl(Some((20, 120, 90))));
        set_cand_hl(None);
        assert_eq!(cur().accent, LIGHT.accent);
        assert!(set_cand_bg(None));
        assert!(set_cand_text(None));
        assert_eq!(cur().surface, LIGHT.surface);
        assert_eq!(cur().ink, LIGHT.ink);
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
    fn cand_style_roundtrip() {
        assert_eq!(cand_style(), "double");
        assert_eq!(parse_cand_style(" Single "), Some("single"));
        assert_eq!(parse_cand_style("PANEL"), Some("panel"));
        assert_eq!(parse_cand_style(" SINGLE_WRAP "), Some("single_wrap"));
        assert_eq!(parse_cand_style("grid"), None);
        let g0 = gen();
        assert_eq!(set_cand_style("single"), Some("single"));
        assert_eq!(cand_style(), "single");
        assert_ne!(gen(), g0);
        assert_eq!(set_cand_style("single"), Some("single"));
        assert_eq!(set_cand_style("bogus"), None);
        assert_eq!(cand_style(), "single");
        assert_eq!(set_cand_style("panel"), Some("panel"));
        assert_eq!(cand_style(), "panel");
        assert_eq!(set_cand_style("single_wrap"), Some("single_wrap"));
        assert_eq!(cand_style(), "single_wrap");
        assert_eq!(set_cand_style("double"), Some("double"));
        // 单行拼音开关默认开
        assert!(single_py());
        assert!(set_single_py(false));
        assert!(!single_py());
        assert!(!set_single_py(false));
        assert!(set_single_py(true));
        assert!(single_py());
    }

    #[test]
    fn sel_fill_toggles_and_derives_underlay() {
        let _ = refresh_system();
        set_sel_fill(true);
        assert!(sel_fill());
        let g0 = gen();
        assert!(set_sel_fill(false));
        assert!(!sel_fill());
        assert_ne!(gen(), g0);
        assert!(!set_sel_fill(false));
        assert_eq!(sel_bg(), None);
        assert!(set_sel_fill(true));
        assert!(sel_fill());
        if !high_contrast() {
            let t = cur();
            let want = mix(t.surface, t.accent, if is_dark() { 0.08 } else { 0.04 });
            assert_eq!(sel_bg(), Some(want));
            // 浅底比表面只深一点点，不能盖过正文
            assert_ne!(want, t.surface);
        }
        let _ = reduced_motion();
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
