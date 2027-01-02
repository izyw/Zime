//! Zime 设置界面（iced 0.14）。
//!
//! 布局按常见软件的习惯：顶部是标题与服务状态，下面一排分类标签页
//! （常用 / 外观 / 快捷键 / 语音 / 词库 / 关于），底部「恢复默认 / 取消 / 应用 / 确定」收口——
//! 改动先暂存，应用＝保存并立即生效但留在界面；确定＝应用并退出；取消＝放弃改动并退出。

// GUI 子系统程序：双击或由服务端/安装器拉起时不会再弹出黑色控制台窗口。
// 自检（--check / --panic-test）由回归脚本用管道捕获输出，不依赖控制台。
#![windows_subsystem = "windows"]
#![allow(clippy::type_complexity)]

use std::path::{Path, PathBuf};

use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::{
    button, canvas, checkbox, column, container, pick_list, row, scrollable, text, text_input,
    toggler, Space, Stack,
};
use iced::{
    mouse, Background, Border, Color, Element, Length, Point, Rectangle, Size, Subscription, Task,
    Theme,
};

const PIPE_NAME: &str = r"\\.\pipe\zime-server";
const PROTO_VERSION: u32 = 5;

/// 顶部标签页
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Appearance,
    Shortcuts,
    InputMethods,
    Voice,
    Dict,
    Backup,
    Update,
    About,
}

/// 项目主页与官方网站（设置 → 关于 按钮及页面链接统一使用）。
const PROJECT_HOME_URL: &str = "https://github.com/izyw/Zime";
const OFFICIAL_SITE_URL: &str = "https://zime-site.github.io/";

const TABS: [(Tab, &str); 9] = [
    (Tab::General, "常用"),
    (Tab::Appearance, "外观"),
    (Tab::Shortcuts, "快捷键"),
    (Tab::InputMethods, "输入法"),
    (Tab::Voice, "语音"),
    (Tab::Dict, "词库"),
    (Tab::Backup, "备份"),
    (Tab::Update, "更新"),
    (Tab::About, "关于"),
];

/// 云端识别供应商选项（与服务端 `voice_provider` 对应；默认关闭）。
const PROVIDERS: [(&str, &str); 2] = [("none", "关闭（仅本地识别）"), ("openai", "OpenAI 兼容接口")];

const SCHEMAS: [(&str, &str, &str); 4] = [
    ("rime_ice", "全拼", "标准拼音输入，词库最全，适合大多数人"),
    ("double_pinyin", "双拼 · 自然码", "自然码键位，双拼用户最多的一种"),
    ("double_pinyin_mspy", "双拼 · 微软", "微软拼音键位，与系统输入法一致"),
    ("double_pinyin_flypy", "双拼 · 小鹤", "小鹤音形键位，节奏感强"),
];

/// 模糊音单选项（单向勾选，服务端按对称规则展开：勾 in=ing 同时管 in→ing 与 ing→in）。
struct FuzzyItem {
    code: &'static str,
    label: &'static str,
}

const FUZZY_GROUPS: [(&str, &[FuzzyItem]); 4] = [
    (
        "平舌 / 翘舌",
        &[
            FuzzyItem { code: "zh=z", label: "zh = z（知 / 资）" },
            FuzzyItem { code: "ch=c", label: "ch = c（吃 / 词）" },
            FuzzyItem { code: "sh=s", label: "sh = s（是 / 四）" },
        ],
    ),
    (
        "鼻音 / 边音",
        &[FuzzyItem { code: "n=l", label: "n = l（南 / 兰）" }],
    ),
    (
        "唇齿音 / 舌根音",
        &[FuzzyItem { code: "f=h", label: "f = h（飞 / 灰）" }],
    ),
    (
        "前鼻音 / 后鼻音",
        &[
            FuzzyItem { code: "an=ang", label: "an = ang（安 / 昂）" },
            FuzzyItem { code: "en=eng", label: "en = eng（跟 / 更）" },
            FuzzyItem { code: "in=ing", label: "in = ing（心 / 星）" },
        ],
    ),
];

/// 模糊音对称项对应的全部历史写法（旧细项 zh-z / z-zh 与旧档位 zcs 等），
/// 老配置里凡是命中其一，就按新对称项勾上（单向旧配置升级为双向）。
fn fuzzy_legacy_codes(code: &str) -> &'static [&'static str] {
    match code {
        "zh=z" => &["zh=z", "zh-z", "z-zh", "zcs"],
        "ch=c" => &["ch=c", "ch-c", "c-ch", "zcs"],
        "sh=s" => &["sh=s", "sh-s", "s-sh", "zcs"],
        "n=l" => &["n=l", "n-l", "l-n", "nl"],
        "f=h" => &["f=h", "f-h", "h-f", "fh"],
        "an=ang" => &["an=ang", "an-ang", "ang-an", "ng"],
        "en=eng" => &["en=eng", "en-eng", "eng-en", "ng"],
        "in=ing" => &["in=ing", "in-ing", "ing-in", "ng"],
        _ => &[],
    }
}

const PAGES: [u32; 8] = [3, 4, 5, 6, 7, 8, 9, 10];
const THEMES: [(&str, &str, &str); 3] = [
    ("auto", "跟随系统", "随 Windows 的浅色 / 深色设置自动切换"),
    ("light", "浅色", "白纸素笺 + 朱砂点睛，默认底色"),
    ("dark", "深色", "暖墨纸面 + 朱砂，夜间不刺眼"),
];
/// 状态栏按钮显示清单（与服务端 bar::SHOW_ITEMS 同序）：(id, 显示名)。
const BAR_SHOW_ITEMS: [(&str, &str); 7] = [
    ("ascii", "英 / 中"),
    ("full", "全 / 半角"),
    ("punct", "中 / 英标点"),
    ("trad", "简 / 繁"),
    ("shot", "截图"),
    ("voice", "语音"),
    ("settings", "设置"),
];
/// 默认配色的浅 / 深 token 表：与服务端 `theme::PRESETS[0]` 逐值一致（surface / border / line / ink / ink2 / ink3 / accent）。
/// 仅在颜色项选「自动」时作为底色，界面不再提供整套主题预设切换。
#[derive(Clone, Copy)]
struct PvTokens {
    surface: [u8; 3],
    border: [u8; 3],
    line: [u8; 3],
    ink: [u8; 3],
    ink2: [u8; 3],
    ink3: [u8; 3],
    accent: [u8; 3],
}

struct PresetDef {
    light: PvTokens,
    dark: PvTokens,
}

const DEFAULT_PV: PresetDef = PresetDef {
    light: PvTokens {
        surface: [255, 255, 255],
        border: [237, 237, 236],
        line: [234, 234, 234],
        ink: [27, 26, 24],
        ink2: [103, 100, 94],
        ink3: [120, 116, 108],
        accent: [194, 70, 44],
    },
    dark: PvTokens {
        surface: [27, 27, 25],
        border: [48, 48, 46],
        line: [50, 50, 48],
        ink: [243, 241, 236],
        ink2: [166, 162, 154],
        ink3: [142, 138, 130],
        accent: [236, 106, 76],
    },
};

/// 状态栏按钮显示清单规范化：空 / `all` → 全部按钮；未知项忽略；结果为空 → 全部；按固定顺序逗号拼接。
fn canon_bar_show(s: &str) -> String {
    let all = || {
        BAR_SHOW_ITEMS
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
            .join(",")
    };
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("all") {
        return all();
    }
    let want: Vec<&str> = t.split(',').map(|x| x.trim()).collect();
    let out: Vec<&str> = BAR_SHOW_ITEMS
        .iter()
        .filter(|(id, _)| want.iter().any(|w| w.eq_ignore_ascii_case(id)))
        .map(|(id, _)| *id)
        .collect();
    if out.is_empty() {
        all()
    } else {
        out.join(",")
    }
}

/// 实时预览的示例候选：11 项（比「每页候选数」最大档 10 多 1 项），
/// 前几项以双字词为主、穿插单字（贴近日常第一页候选的形态：双字词多时会在
/// 最大宽度处截断并出现右侧渐隐），页码 `-1-` 与翻页器「下一页」可用态始终可见。
const DEMO: [&str; 11] = [
    "你好", "拟好", "你哈", "不好", "你", "尼", "泥", "拟", "妮", "腻", "倪",
];

/// 候选窗字号档位（96 DPI 设计像素，与服务端 theme::FONT_PX_* 对应）
const FONT_SIZES: [(&str, i32); 4] = [("小", 17), ("标准", 21), ("大", 25), ("特大", 29)];
/// 候选窗字重档位（CreateFontW 的 lfWeight，与服务端 theme::FONT_WEIGHTS 对应）
const FONT_WEIGHTS: [(&str, u32); 4] = [("常规", 400), ("中黑", 500), ("半粗", 600), ("粗体", 700)];

/// 可选项的配色预设：value 为 `auto`（跟随主题）或 `#RRGGBB`。
struct ColorOpt {
    value: &'static str,
    label: &'static str,
}

/// 候选背景色预设（浅色系在前、深色系在后，方便一眼挑出想要的明暗）。
const CAND_BG_OPTS: [ColorOpt; 26] = [
    ColorOpt { value: "auto", label: "自动（跟随主题）" },
    ColorOpt { value: "#FFFFFF", label: "纯白" },
    ColorOpt { value: "#F7F5EF", label: "米白" },
    ColorOpt { value: "#FAF6EE", label: "象牙白" },
    ColorOpt { value: "#F1F4F9", label: "浅灰" },
    ColorOpt { value: "#EEF2F6", label: "雾灰" },
    ColorOpt { value: "#E8F1FF", label: "浅蓝" },
    ColorOpt { value: "#E3F2FD", label: "天蓝" },
    ColorOpt { value: "#E0F7FA", label: "冰蓝" },
    ColorOpt { value: "#E8F5E9", label: "薄荷" },
    ColorOpt { value: "#F1F8E9", label: "嫩绿" },
    ColorOpt { value: "#FFF8E1", label: "鹅黄" },
    ColorOpt { value: "#FFF3E0", label: "杏色" },
    ColorOpt { value: "#FCE4EC", label: "樱粉" },
    ColorOpt { value: "#F3E5F5", label: "淡紫" },
    ColorOpt { value: "#ECEFF1", label: "银灰" },
    ColorOpt { value: "#D9DEE5", label: "中灰" },
    ColorOpt { value: "#9AA3AE", label: "深灰蓝" },
    ColorOpt { value: "#4B5563", label: "石板灰" },
    ColorOpt { value: "#374151", label: "炭灰" },
    ColorOpt { value: "#232529", label: "深灰" },
    ColorOpt { value: "#111317", label: "墨黑" },
    ColorOpt { value: "#1E2A45", label: "藏蓝" },
    ColorOpt { value: "#101828", label: "午夜蓝" },
    ColorOpt { value: "#2B2118", label: "深咖" },
    ColorOpt { value: "#3A1D24", label: "酒红" },
];
/// 候选文字颜色预设。
const CAND_TEXT_OPTS: [ColorOpt; 16] = [
    ColorOpt { value: "auto", label: "自动（跟随主题）" },
    ColorOpt { value: "#1F2328", label: "墨黑" },
    ColorOpt { value: "#333333", label: "深炭" },
    ColorOpt { value: "#4B5563", label: "深灰" },
    ColorOpt { value: "#6B7280", label: "中灰" },
    ColorOpt { value: "#7A828F", label: "浅灰" },
    ColorOpt { value: "#9CA3AF", label: "银灰" },
    ColorOpt { value: "#475569", label: "石板灰" },
    ColorOpt { value: "#C2462C", label: "素笺朱砂" },
    ColorOpt { value: "#0F766E", label: "墨绿" },
    ColorOpt { value: "#B91C1C", label: "朱红" },
    ColorOpt { value: "#B45309", label: "琥珀棕" },
    ColorOpt { value: "#7C3AED", label: "紫罗兰" },
    ColorOpt { value: "#0E7490", label: "深青" },
    ColorOpt { value: "#E5E7EB", label: "云白" },
    ColorOpt { value: "#FFFFFF", label: "纯白" },
];
/// 强调色（输入光标、选中候选的序号与批注线、状态栏激活键）预设：默认朱砂。
const CAND_HL_OPTS: [ColorOpt; 26] = [
    ColorOpt { value: "auto", label: "默认（朱砂）" },
    ColorOpt { value: "#C2462C", label: "素笺朱砂 · 浅色" },
    ColorOpt { value: "#EC6A4C", label: "素笺朱砂 · 深色" },
    ColorOpt { value: "#1D4ED8", label: "深蓝" },
    ColorOpt { value: "#3B82F6", label: "亮蓝" },
    ColorOpt { value: "#0EA5E9", label: "天蓝" },
    ColorOpt { value: "#06B6D4", label: "青色" },
    ColorOpt { value: "#14B8A6", label: "蓝绿" },
    ColorOpt { value: "#10B981", label: "翠绿" },
    ColorOpt { value: "#22C55E", label: "草绿" },
    ColorOpt { value: "#84CC16", label: "柠绿" },
    ColorOpt { value: "#EAB308", label: "金黄" },
    ColorOpt { value: "#F59E0B", label: "琥珀" },
    ColorOpt { value: "#F97316", label: "橙色" },
    ColorOpt { value: "#EF4444", label: "珊瑚红" },
    ColorOpt { value: "#E11D48", label: "玫红" },
    ColorOpt { value: "#EC4899", label: "桃红" },
    ColorOpt { value: "#D946EF", label: "紫红" },
    ColorOpt { value: "#A855F7", label: "紫罗兰" },
    ColorOpt { value: "#8B5CF6", label: "靛紫" },
    ColorOpt { value: "#6366F1", label: "靛蓝" },
    ColorOpt { value: "#64748B", label: "石板灰" },
    ColorOpt { value: "#475569", label: "深灰蓝" },
    ColorOpt { value: "#1F2937", label: "炭灰" },
    ColorOpt { value: "#111827", label: "墨黑" },
    ColorOpt { value: "#7C2D12", label: "棕褐" },
];
const SEL_BG_OPTS: [ColorOpt; 14] = [
    ColorOpt { value: "auto", label: "自动（按强调色叠浅底）" },
    ColorOpt { value: "#FBEDE9", label: "浅朱砂" },
    ColorOpt { value: "#FDF3E7", label: "浅杏" },
    ColorOpt { value: "#FFF8E1", label: "浅鹅黄" },
    ColorOpt { value: "#E8F5E9", label: "浅薄荷" },
    ColorOpt { value: "#E3F2FD", label: "浅天蓝" },
    ColorOpt { value: "#EDE9FE", label: "浅紫" },
    ColorOpt { value: "#E0F2F1", label: "浅青" },
    ColorOpt { value: "#F1F4F9", label: "浅灰" },
    ColorOpt { value: "#FDE2E4", label: "浅粉" },
    ColorOpt { value: "#3B2A27", label: "深朱砂" },
    ColorOpt { value: "#1F2937", label: "墨夜" },
    ColorOpt { value: "#111827", label: "深墨" },
    ColorOpt { value: "#2D2A26", label: "深褐" },
];

const SEL_LINE_OPTS: [ColorOpt; 14] = [
    ColorOpt { value: "auto", label: "自动（跟随强调色）" },
    ColorOpt { value: "#C2462C", label: "素笺朱砂" },
    ColorOpt { value: "#EC6A4C", label: "朱砂 · 亮" },
    ColorOpt { value: "#EF4444", label: "正红" },
    ColorOpt { value: "#F97316", label: "橙色" },
    ColorOpt { value: "#EAB308", label: "金黄" },
    ColorOpt { value: "#10B981", label: "翠绿" },
    ColorOpt { value: "#0EA5E9", label: "天蓝" },
    ColorOpt { value: "#3B82F6", label: "亮蓝" },
    ColorOpt { value: "#6366F1", label: "靛蓝" },
    ColorOpt { value: "#9333EA", label: "紫" },
    ColorOpt { value: "#EC4899", label: "玫红" },
    ColorOpt { value: "#374151", label: "深灰" },
    ColorOpt { value: "#111827", label: "墨黑" },
];


/// 窗口图标：与 exe 资源图标同一份图（tools/make_icon.py 生成的 64×64 RGBA）。
const ICON_RGBA: &[u8] = include_bytes!("../assets/zime-64.rgba");
const ICON_SIZE: u32 = 64;

/// 可配置的全局动作（顺序与服务端 hotkey::ACTS 一致）。
struct HotAct {
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    default_on: bool,
    default_key: &'static str,
}

const HOT_N: usize = 8;
const HOT_ACTS: [HotAct; HOT_N] = [
    HotAct {
        id: "shot",
        title: "框选截图",
        desc: "框选屏幕区域，截图直接进剪贴板",
        default_on: true,
        default_key: "alt+a",
    },
    HotAct {
        id: "trad",
        title: "简 / 繁切换",
        desc: "切换繁体中文输出",
        default_on: true,
        default_key: "ctrl+shift+f",
    },
    HotAct {
        id: "ascii",
        title: "中 / 英切换",
        desc: "切换英文输入（与状态栏「中 / 英」同一开关）",
        default_on: false,
        default_key: "ctrl+alt+e",
    },
    HotAct {
        id: "full",
        title: "半角 / 全角切换",
        desc: "切换全角字符输出",
        default_on: false,
        default_key: "ctrl+alt+f",
    },
    HotAct {
        id: "punct",
        title: "中 / 英标点切换",
        desc: "切换中文标点与英文标点",
        default_on: false,
        default_key: "ctrl+alt+h",
    },
    HotAct {
        id: "bar",
        title: "显示 / 隐藏状态栏",
        desc: "临时收起右下角状态栏，再按一次恢复",
        default_on: false,
        default_key: "ctrl+alt+b",
    },
    HotAct {
        id: "settings",
        title: "打开 Zime 设置",
        desc: "随时唤出本设置窗口",
        default_on: false,
        default_key: "ctrl+alt+s",
    },
    HotAct {
        id: "voice",
        title: "语音输入",
        desc: "按下方「语音模式」触发：按住说话松手结束，或按一下开始、再按一下结束；按 Esc 取消。需先准备好语音识别模型",
        default_on: false,
        default_key: "ctrl+alt+v",
    },
];

fn hot_act_index(id: &str) -> Option<usize> {
    HOT_ACTS.iter().position(|a| a.id == id)
}

/// 可自定义的标点键（keysym 即 ASCII 键码；34 对应 Shift+' 的 `"`，39 对应 `'`）。
/// 覆盖主键盘全部能打出符号的键：字母区/数字行/标点区的符号键（含 Shift + 数字），
/// 小键盘 `* + - . /` 的 keysym 与主键盘对应键相同，不另列。按键盘排布排序。
const PUNCT_KEYS: &[(i32, &str)] = &[
    // 数字排：Shift + 1..0
    (33, "Shift + 1（!）"),
    (64, "Shift + 2（@）"),
    (35, "Shift + 3（#）"),
    (36, "Shift + 4（$）"),
    (37, "Shift + 5（%）"),
    (94, "Shift + 6（^）"),
    (38, "Shift + 7（&）"),
    (42, "Shift + 8（*）"),
    (40, "Shift + 9（(）"),
    (41, "Shift + 0（)）"),
    // 上排：` ~ - _ = +
    (96, "`（反引号）"),
    (126, "Shift + `（~ 波浪号）"),
    (45, "-（减号）"),
    (95, "Shift + -（_ 下划线）"),
    (61, "=（等号）"),
    (43, "Shift + =（+ 加号）"),
    // 中排：[ { ] } \ |
    (91, "[（左方括号）"),
    (123, "Shift + [（{ 左花括号）"),
    (93, "]（右方括号）"),
    (125, "Shift + ]（} 右花括号）"),
    (92, "\\（反斜杠）"),
    (124, "Shift + \\（| 竖线）"),
    // 下排：; : ' "
    (59, ";（分号）"),
    (58, "Shift + ;（: 冒号）"),
    (39, "'（单引号）"),
    (34, "Shift + '（\" 双引号）"),
    // 底排：, < . > / ?
    (44, ",（逗号）"),
    (60, "Shift + ,（< 小于号）"),
    (46, ".（句号）"),
    (62, "Shift + .（> 大于号）"),
    (47, "/（斜杠）"),
    (63, "Shift + /（? 问号）"),
];

/// 「自定义标点键」目标符号预设（输出符号，说明）：键盘不能直接按出的常用符号。
/// 成对（对称）符号在前，其后是单一标点、符号 / 单位与带圈数字。
const PUNCT_PRESETS: &[(&str, &str)] = &[
    // 成对（对称）符号
    ("「」", "直角引号"),
    ("『』", "双直角引号"),
    ("“”", "中文双引号"),
    ("‘’", "中文单引号"),
    ("【】", "方头括号"),
    ("〔〕", "六角括号"),
    ("〖〗", "双线方括号"),
    ("《》", "书名号"),
    ("〈〉", "单书名号"),
    ("（）", "全角圆括号"),
    ("［］", "全角方括号"),
    ("｛｝", "全角花括号"),
    // 单一标点
    ("、", "顿号"),
    ("。", "句号"),
    ("，", "逗号"),
    ("；", "分号"),
    ("：", "冒号"),
    ("？", "问号"),
    ("！", "感叹号"),
    ("……", "省略号"),
    ("——", "破折号"),
    ("·", "间隔号"),
    ("～", "全角波浪号"),
    // 常用符号 / 单位 / 编号
    ("￥", "人民币符号"),
    ("¥", "日元符号"),
    ("℃", "摄氏度"),
    ("°", "度"),
    ("±", "正负号"),
    ("×", "乘号"),
    ("÷", "除号"),
    ("≠", "不等于"),
    ("≤", "小于等于"),
    ("≥", "大于等于"),
    ("≈", "约等于"),
    ("∞", "无穷"),
    ("√", "根号"),
    ("→", "右箭头"),
    ("←", "左箭头"),
    ("↑", "上箭头"),
    ("↓", "下箭头"),
    ("★", "实心星"),
    ("☆", "空心星"),
    ("※", "参考号"),
    ("§", "分节号"),
    ("©", "版权"),
    ("®", "注册商标"),
    ("™", "商标"),
    ("♪", "音符"),
    ("①", "带圈数字 1"),
    ("②", "带圈数字 2"),
    ("③", "带圈数字 3"),
    ("④", "带圈数字 4"),
    ("⑤", "带圈数字 5"),
    ("⑥", "带圈数字 6"),
    ("⑦", "带圈数字 7"),
    ("⑧", "带圈数字 8"),
    ("⑨", "带圈数字 9"),
    ("⑩", "带圈数字 10"),
];

/// 目标符号下拉里「自定义…」选项的哨兵值（不是合法符号，只用于选项识别）。
const PUNCT_CUSTOM: &str = "__custom__";

/// 出厂自带的默认自定义标点键规则：`[` → 「」、Shift+`[`（`{`）→ 〔〕，用户可自行删除。
const DEFAULT_PUNCT_MAP: &str = "91=「」;123=〔〕";

/// 默认外观主题（浅色）。
const DEFAULT_THEME: &str = "light";
/// 默认候选窗形态（单行 · 紧凑）。
const DEFAULT_CAND_STYLE: &str = "single";
/// 默认每页候选数。
const DEFAULT_PAGE: u32 = 7;

/// 解析自定义标点映射文本（与服务端同格式 `34=「」;39=『』`）。
fn parse_punct_map_ui(s: &str) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    for part in s.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((k, v)) = part.split_once('=') else { continue };
        let Ok(ks) = k.trim().parse::<i32>() else { continue };
        let v = v.trim();
        if !PUNCT_KEYS.iter().any(|(key, _)| *key == ks)
            || v.is_empty()
            || v.chars().count() > 8
            || v.chars().any(|c| c.is_control() || matches!(c, ';' | '='))
        {
            continue;
        }
        out.push((ks, v.to_string()));
    }
    out
}

fn canon_punct_map_ui_from(v: &[(i32, String)]) -> String {
    let mut v = v.to_vec();
    v.sort_by_key(|(ks, _)| *ks);
    let mut out: Vec<(i32, String)> = Vec::new();
    for (ks, text) in v.into_iter().rev() {
        if out.last().map(|(k, _)| *k) != Some(ks) {
            out.push((ks, text));
        }
    }
    out.reverse();
    out.into_iter()
        .map(|(ks, t)| format!("{}={}", ks, t))
        .collect::<Vec<_>>()
        .join(";")
}

/// 读取配置里的 `punct_map=` 值并规范化为明文（`34=「」;39=『』`）。
/// 正常是明文；旧版设置端曾把协议用的 hex 串写盘（如 `33343de3808ce3808d`），
/// 兼容解码；非法内容按合法项过滤。
fn punct_map_from_config_ui(v: &str) -> String {
    let t = v.trim();
    let raw = if t == "-" {
        String::new()
    } else if !t.is_empty()
        && !t.contains('=')
        && t.len() % 2 == 0
        && t.bytes().all(|b| b.is_ascii_hexdigit())
    {
        unhex_or_empty(t)
    } else {
        t.to_string()
    };
    canon_punct_map_ui_from(&parse_punct_map_ui(&raw))
}

fn boot() -> (App, Task<Message>) {
    App::new()
}

fn main() -> iced::Result {
    // 崩溃先落盘到 %LOCALAPPDATA%\Zime\crashes\crash-*.txt
    zime_reg::install_panic_hook("zime-settings");
    // 隐藏自检：`zime-settings --panic-test` 人为 panic，用来验证崩溃报告落盘
    if std::env::args().any(|a| a == "--panic-test") {
        panic!("panic-test: 人为触发的崩溃自检");
    }
    if std::env::args().any(|a| a == "--check") {
        let cfg = load_config();
        let hot_key = |id: &str| {
            let act = &HOT_ACTS[hot_act_index(id).unwrap_or(0)];
            cfg.get(&format!("hot_{}_key", act.id), act.default_key)
        };
        println!(
            "配置：{} schema={} emoji={} layout={} page={} fuzzy={} hot_shot_key={} hot_trad_key={} hot_ascii_key={} hot_full_key={} hot_punct_key={} hot_bar_key={} hot_settings_key={} hot_voice_key={} theme={} fontsize={} fontweight={} cand_bg={} cand_text={} cand_hl={} sel_bg={} sel_line={} cand_style={} single_py={} sel_fill={} sym_mid={} bar_auto_hide={} bar_hide_secs={} bar_hide_fullscreen={} bar_compact={} ascii={} full={} punct={} trad={} welcome={} autostart={} voice_provider={} voice_base_url={} voice_model={} voice_key_set={} cloud_agree={} voice_mode={} learn={} syncdir={} update_url={} predict={} undo_backspace={}",
            config_path().display(),
            cfg.schema(),
            cfg.emoji() as u8,
            if cfg.vertical() { "vertical" } else { "horizontal" },
            cfg.page(),
            cfg.fuzzy().join(","),
            hot_key("shot"),
            hot_key("trad"),
            hot_key("ascii"),
            hot_key("full"),
            hot_key("punct"),
            hot_key("bar"),
            hot_key("settings"),
            hot_key("voice"),
            match cfg.get("theme", DEFAULT_THEME).as_str() { "light" => "light", "dark" => "dark", "auto" => "auto", _ => DEFAULT_THEME },
            cfg.font_px(),
            cfg.font_weight(),
            cfg.cand_bg(),
            cfg.cand_text(),
            cfg.cand_hl(),
            cfg.sel_bg(),
            cfg.sel_line(),
            cfg.cand_style(),
            cfg.single_py() as u8,
            cfg.sel_fill() as u8,
            cfg.flag("sym_mid", true) as u8,
            cfg.bar_auto_hide() as u8,
            cfg.bar_hide_secs(),
            cfg.bar_hide_fullscreen() as u8,
            cfg.flag("bar_compact", true) as u8,
            cfg.flag("ascii", false) as u8,
            cfg.flag("full", false) as u8,
            cfg.flag("punct", false) as u8,
            cfg.flag("trad", false) as u8,
            (!welcome_pending()) as u8,
            cfg.flag("autostart", true) as u8,
            cfg.get("voice_provider", "none"),
            cfg.get("voice_base_url", ""),
            cfg.get("voice_model", ""),
            (!cfg.get("voice_key", "").trim().is_empty()) as u8,
            cfg.flag("cloud_agree", false) as u8,
            match cfg.get("voice_mode", "hold").as_str() {
                "toggle" => "toggle",
                _ => "hold",
            },
            cfg.flag("learn", true) as u8,
            if cfg.get("syncdir", "").is_empty() { "-".to_string() } else { cfg.get("syncdir", "") },
            if cfg.get("update_url", "").trim().is_empty() { "-".to_string() } else { redact_url(cfg.get("update_url", "").trim()) },
            cfg.flag("predict", false) as u8,
            cfg.flag("undo_backspace", true) as u8
        );
        return Ok(());
    }
    // 窗口图标（标题栏 / 任务栏 / Alt+Tab）：与 exe 资源图标同一份图
    let standalone_dict = std::env::args().any(|a| a == "--dict");
    let icon = iced::window::icon::from_rgba(ICON_RGBA.to_vec(), ICON_SIZE, ICON_SIZE).ok();
    let (win_w, win_h, win_pos) = if standalone_dict {
        (860.0, 680.0, None)
    } else {
        saved_window_layout()
    };
    iced::application(boot, App::update, App::view)
        .title(if standalone_dict { "Zime · 我的词管理" } else { "Zime 设置" })
        // 显式指定界面字体族：不指定时 iced 用泛型 sans-serif 回退，某些全新安装的
        // Windows 上 Medium/加粗字重的数字会被回退到符号字体（预览候选序号显示成符号）。
        .default_font(ui_font(iced::font::Weight::Normal))
        .window(iced::window::Settings {
            size: (win_w, win_h).into(),
            position: match win_pos {
                Some((x, y)) => iced::window::Position::Specific(Point::new(x, y)),
                None => iced::window::Position::Default,
            },
            min_size: Some(Size::new(620.0, if standalone_dict { 460.0 } else { 540.0 })),
            icon,
            // 关闭前先问未保存改动：关窗请求交回应用自己处理
            exit_on_close_request: false,
            ..Default::default()
        })
        // 窗口底色、标题栏、勾选框等系统控件跟随草稿里的外观选择（未应用前也能即时预览）
        .theme(|app: &App| if app.dark() { Theme::Dark } else { Theme::Light })
        .subscription(App::subscription)
        .run()
}

/// 设置窗口初始尺寸（逻辑像素）：默认 700×760；1366×768 这类矮屏按可用工作区高度
/// 收窄到「工作区高 − 100」，避免底部「确定」落到屏幕外。
fn initial_window_size() -> (f32, f32) {
    let Some((_, _, work_w, work_h)) = primary_work_area_logical() else {
        return (700.0, 760.0);
    };
    let w = 700.0_f32.min(work_w - 40.0).max(620.0);
    let h = 760.0_f32.min(work_h - 100.0).max(540.0);
    (w, h)
}

/// 主显示器工作区（逻辑像素，左上角为原点）。
fn primary_work_area_logical() -> Option<(f32, f32, f32, f32)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SPI_GETWORKAREA,
    };
    let mut rc = RECT::default();
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if ok.is_err() || rc.right <= rc.left || rc.bottom <= rc.top {
        return None;
    }
    let dpi = unsafe { GetDpiForSystem() };
    let scale = if dpi >= 48 { dpi as f32 / 96.0 } else { 1.0 };
    let w = (rc.right - rc.left) as f32 / scale;
    let h = (rc.bottom - rc.top) as f32 / scale;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some((0.0, 0.0, w, h))
}

/// 设置界面自身的界面状态（窗口位置尺寸、已读更新说明版本），与 config.ini 分开存：
/// `%LOCALAPPDATA%\Zime\settings-ui.ini`，避免被服务端 `save_config` 整份重写时抹掉。
fn ui_state_path() -> PathBuf {
    config_path().with_file_name("settings-ui.ini")
}

fn ui_state_all() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if let Ok(s) = std::fs::read_to_string(ui_state_path()) {
        for line in s.lines() {
            if let Some((k, v)) = line.trim().split_once('=') {
                let k = k.trim();
                if k.is_empty() {
                    continue;
                }
                if let Some(e) = out.iter_mut().find(|(kk, _)| kk == k) {
                    e.1 = v.trim().to_string();
                } else {
                    out.push((k.to_string(), v.trim().to_string()));
                }
            }
        }
    }
    out
}

fn ui_state_get(key: &str) -> String {
    ui_state_all()
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .unwrap_or_default()
}

fn ui_state_set(key: &str, val: &str) {
    if let Some(d) = ui_state_path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mut all = ui_state_all();
    if let Some(e) = all.iter_mut().find(|(k, _)| k == key) {
        e.1 = val.to_string();
    } else {
        all.push((key.to_string(), val.to_string()));
    }
    let mut s = String::new();
    for (k, v) in &all {
        s.push_str(&format!("{}={}\n", k, v));
    }
    let _ = std::fs::write(ui_state_path(), s);
}

/// 启动时的窗口尺寸与位置（逻辑像素）：记住上次的大小与位置；若窗口中心不在
/// 主显示器工作区内（换过显示器 / 分辨率变了）则只沿用尺寸、位置回默认居中。
fn saved_window_layout() -> (f32, f32, Option<(f32, f32)>) {
    let (dw, dh) = initial_window_size();
    let getf = |k: &str| {
        ui_state_get(k)
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
    };
    let (Some(mut w), Some(mut h), Some(x), Some(y)) =
        (getf("win_w"), getf("win_h"), getf("win_x"), getf("win_y"))
    else {
        return (dw, dh, None);
    };
    if w < 620.0 || h < 540.0 {
        w = dw;
        h = dh;
    }
    let Some((wl, wt, wr, wb)) = primary_work_area_logical() else {
        return (w, h, None);
    };
    let max_w = (wr - wl).max(620.0);
    let max_h = (wb - wt).max(540.0);
    let w = w.min(max_w);
    let h = h.min(max_h);
    let cx = x + w / 2.0;
    let cy = y + h / 2.0;
    if cx >= wl && cx <= wr && cy >= wt && cy <= wb {
        let x = x.clamp(wl, (wr - w).max(wl));
        let y = y.clamp(wt, (wb - h).max(wt));
        (w, h, Some((x, y)))
    } else {
        (w, h, None)
    }
}

#[derive(Clone, PartialEq)]
struct Draft {
    schema: String,
    emoji: bool,
    vertical: bool,
    page: u32,
    /// 已勾选的模糊音细项代码
    fuzzy: Vec<String>,
    /// 全局快捷键：每项一个开关 + 键位
    hot_on: [bool; HOT_N],
    hot_key: [String; HOT_N],
    /// 外观主题：auto / light / dark
    theme: String,
    /// 候选窗不透明度（60–100）
    cand_opacity: u32,
    /// 候选窗投影开关
    cand_shadow: bool,
    /// 候选窗字号（96 DPI 设计像素）
    font_px: i32,
    /// 候选窗字重（400 / 500 / 600 / 700）
    font_weight: u32,
    /// 候选窗背景色 / 文字色 / 强调色：`auto` 或 `#RRGGBB`
    cand_bg: String,
    cand_text: String,
    cand_hl: String,
    /// 首选项背景色（选中候选浅底）：`auto` 或 `#RRGGBB`
    sel_bg: String,
    /// 首选项下方红线（批注线）颜色：`auto` 或 `#RRGGBB`
    sel_line: String,
    /// 选中候选是否铺一层浅朱砂底（默认开；关闭后仅靠序号 / 加粗 / 批注线标识选中项）
    sel_fill: bool,
    /// 候选窗形态：double（双行，默认）/ single（单行紧凑，不折行）/ single_wrap（单行折行）/ panel（展开面板）
    cand_style: String,
    /// 单行形态下是否在候选前显示拼音（旧开关，保留配置兼容；单行现在固定不显示拼音串）
    single_py: bool,
    /// 中文字体 / 拼音字体（字体族名；空串 = 默认 Microsoft YaHei UI）
    font_cn: String,
    font_py: String,
    /// 输入成对符号（括号、引号等）后是否把光标移到两个符号中间（默认开）
    sym_mid: bool,
    /// 自定义标点键映射：`34=「」;39=『』`
    punct_map: String,
    /// 状态栏：停止输入后是否自动隐藏（默认开）与等待时长（秒，1–3600，默认 60）
    bar_auto_hide: bool,
    bar_hide_secs: String,
    /// 状态栏显示哪些按钮（BAR_SHOW_ITEMS 的 id，至少一个）
    bar_show: Vec<String>,
    /// 前台为全屏应用（游戏 / 全屏视频 / 演示）时是否暂不显示状态栏（默认开）
    bar_hide_fullscreen: bool,
    /// 状态栏紧凑模式（默认开）：平时只显示图标 + 中/英 + ⋯，悬停展开全部按钮
    bar_compact: bool,
    /// [voice] 云端自备识别：provider（none/openai）、接口地址、模型名
    voice_provider: String,
    voice_base_url: String,
    voice_model: String,
    /// 新输入的 API Key（只存在内存里；留空表示不改动已保存的 Key）
    voice_key_input: String,
    /// 已保存的 Key 是否可用（只回显 0/1，不回显明文）
    voice_key_set: bool,
    /// 是否点了「清除已保存的 Key」
    voice_key_clear: bool,
    /// 是否同意把音频发送到云端（默认 false，不勾选不发任何请求）
    cloud_agree: bool,
    /// 语音触发方式：hold（按住说话、松手结束，默认）或 toggle（按一下开始、再按一下结束）
    voice_mode: String,
    /// 是否启用用户词典学习（默认 true）
    learn: bool,
    /// 用户词库同步目录（空串 = 默认 %LOCALAPPDATA%\Zime\sync）
    syncdir: String,
    /// 输入法管理器：切换到某款输入法的全局热键（输入法标识, 键位）
    im_hot: Vec<(String, String)>,
    /// 开机自启（写入当前用户启动项，默认开）
    autostart: bool,
    /// 启动后自动在后台检查更新（只拉清单、仅状态栏红点提示，默认开）
    update_auto: bool,
    /// 上下文联想（实验，默认关）
    predict: bool,
    /// 上屏后 Backspace 回退重开候选（默认开）
    undo_backspace: bool,
}

/// 「输入法」标签页：系统已安装的一款输入法（来自服务端 IMLIST）。
#[derive(Clone, PartialEq)]
struct ImRow {
    /// 输入法标识（`0804:{CLSID}{GUID}` 或 `0804:00000409`）
    spec: String,
    /// 显示名
    name: String,
    /// true = TSF 文本服务；false = 键盘布局
    tip: bool,
    /// 是否系统默认输入法
    default: bool,
    /// 是否当前会话正在使用
    active: bool,
    /// 是否 Zime 自身（不允许在这里删除）
    me: bool,
}

/// 词库概况（来自服务端 DICTINFO）。
#[derive(Clone, Default)]
struct DictInfo {
    /// 主词库词条数
    main: u64,
    /// 用户词条数（快照里次数 > 0 的条目）
    user: usize,
    /// 是否启用学习（以服务端为准）
    learn: bool,
    /// 最近学习 / 最近同步时间（Unix 秒，0 = 从未）
    lastlearn: u64,
    lastsync: u64,
    has_snap: bool,
    /// 用户目录 / 同步目录 / 快照文件路径
    path: String,
    sync: String,
    snap: String,
    /// 用户词典库名（如 pinyin.full / pinyin.double.ziran）
    dict: String,
}

/// 用户词条一行（来自服务端 DICTWORDS）。
#[derive(Clone)]
struct DictRow {
    word: String,
    code: String,
    commits: i64,
}

/// 「Zime 学习与词频」一行（来自服务端 ZFREQ LIST）。
#[derive(Clone)]
struct ZfReqRow {
    spelling: String,
    word: String,
    count: u32,
    /// 来源：userfreq / learned / pinned / custom / suppressed
    source: String,
    ts: u64,
}

impl ZfReqRow {
    fn source_label(&self) -> &'static str {
        match self.source.as_str() {
            "userfreq" => "词频",
            "learned" => "自造词",
            "pinned" => "置顶",
            "custom" => "自定义",
            "phrase" => "自定义短语",
            "suppressed" => "已降权",
            _ => "其他",
        }
    }
}

/// 已从系统输入法列表移除的一条输入法（来自服务端 IMREMOVED）。
#[derive(Clone, PartialEq)]
struct RemovedImRow {
    spec: String,
    name: String,
    /// 移除前在列表里的顺序（从 1 起）
    order: u32,
    /// 移除时间（UTC 文本，原样展示）
    utc: String,
}

/// 已安装语音包的一行（来自服务端 VPACKLIST）。
#[derive(Clone, Default)]
struct ModelRow {
    id: String,
    kind: String,
    bytes: u64,
    ok: bool,
    has_manifest: bool,
    /// 0 未启用 / 1 流式生效中 / 2 精修生效中
    active: u8,
    name: String,
    version: String,
    license: String,
    problems: String,
}

/// 可下载的一档语音包（来自服务端 VPACKTIERS）。
#[derive(Clone, Default)]
struct TierRow {
    #[allow(dead_code)]
    key: String,
    url: String,
    id: String,
    kind: String,
    name: String,
    desc: String,
    bytes: u64,
}

/// 「更新」标签页状态（来自服务端 UPDATECHECK / UPDATESTATUS / UPDATEINSTALL）。
#[derive(Clone, Default)]
struct UpdState {
    /// 正在检查更新
    checking: bool,
    /// 是否已有一次成功的检查结果
    checked: bool,
    /// 最近一次检查的时间（本地时间 `YYYY-MM-DD HH:MM`，空 = 还没查过）
    checked_at: String,
    /// 是否有新版本
    available: bool,
    /// 新版本号（如 1.2.6）
    latest: String,
    /// 更新说明（清单 notes，每行一条）
    notes: String,
    /// 安装包字节数
    size: u64,
    /// 检查失败原因（空 = 无失败）
    error: String,
    /// 下载轮询是否进行中
    dl_active: bool,
    /// 已下载字节
    dl_got: u64,
    /// 下载状态：0 未开始 / 1 下载中 / 2 已下载并通过校验 / 3 失败
    dl_code: u8,
    /// 下载结果提示（下载中非空时是阶段提示或「已下载 X MB（约 N KB/s）」）
    dl_msg: String,
    /// 下载停滞自愈：上次轮询看到的已下载字节 / 提示文本
    dl_last_got: u64,
    dl_last_msg: String,
    /// 连续无进展的轮询次数（400ms 一次，80 次≈32 秒）
    dl_idle_ticks: u32,
    /// 上一次轮询的（时刻，已下载字节），用于估算下载速度
    dl_last_tick: Option<(std::time::Instant, u64)>,
    /// 正在等待安装完成
    installing: bool,
    /// 安装阶段轮询次数（约 0.8s 一次，用于超时）
    install_ticks: u32,
    /// 安装阶段提示 / 结果
    install_note: String,
    /// 安装完成（新版本服务已上线）
    install_done: bool,
}

struct App {
    saved: Draft,
    draft: Draft,
    /// 最近一次读到的系统深浅色偏好（跟随系统时用；每秒轮询刷新）
    sys_dark: bool,
    /// 已下发给 DWM 的标题栏深浅（None = 尚未同步）
    titlebar_dark: Option<bool>,
    /// 「恢复默认」是否处于二次确认状态
    confirm_reset: bool,
    /// 正在自定义哪个颜色项（0 背景 / 1 文字 / 2 强调色；None = 没在编辑）
    color_edit: Option<u8>,
    /// 自定义颜色输入框内容
    color_edit_text: String,
    /// 自定义颜色输入格式提示
    color_edit_err: String,
    /// 自定义标点键：当前选中的 keysym、目标符号下拉选择（预设符号或 PUNCT_CUSTOM）、自定义输入
    punct_key: i32,
    punct_pick: Option<String>,
    punct_text: String,
    /// 「自定义标点键」区域是否展开（默认收起）
    punct_open: bool,
    service_ok: bool,
    /// 正在后台启动服务（点击「服务未运行 · 点击启动」后置 true，防重复点击）
    starting_service: bool,
    note: String,
    /// 正在录制哪一个热键（HOT_ACTS 下标）；None = 没在录
    recording: Option<usize>,
    /// 已启用但被其他程序占用的全局热键下标（HOTCHECK 探测结果）
    hot_busy: Vec<usize>,
    /// 快捷键页的冲突 / 改键提示（完整显示，不走底部截断）
    hot_note: String,
    /// 是否显示首启欢迎卡片（点「知道了」后写 welcome=1 并不再显示）
    show_welcome: bool,
    tab: Tab,
    /// 语音模型列表与模型根目录（语音标签页）
    models: Vec<ModelRow>,
    /// 可下载语音包（单档 X-ASR 流式）
    tiers: Vec<TierRow>,
    models_dir: String,
    /// 语音模型/语音包清单是否已取回（false = 仍在后台读取，界面显示占位提示）
    voice_loaded: bool,
    /// 正在导入语音包时的提示（None = 空闲）
    pack_busy: Option<String>,
    /// 语音包下载轮询是否进行中
    pack_dl_active: bool,
    /// 当前/上次下载的语音包地址（轮询发现任务长期无进展时用它重新发起，服务端会接管卡死的旧任务）
    pack_url: String,
    /// 轮询停滞检测：上次看到的已下载字节 / 阶段提示 / 连续无变化的次数
    pack_last_got: u64,
    pack_last_msg: String,
    pack_idle_ticks: u32,
    /// 下载速度采样：(上次轮询时刻, 当时的字节数)
    pack_last_tick: Option<(std::time::Instant, u64)>,
    /// 最近一次导入结果提示
    pack_note: String,
    /// 云端「测试连接」的结果文本（空 = 还没测过）
    cloud_test: String,
    /// 云端测试进行中
    cloud_test_busy: bool,
    /// 词库标签页：概况、用户词条列表、最近一次操作结果与进行中的操作
    dict: DictInfo,
    dict_rows: Vec<DictRow>,
    dict_total: usize,
    dict_note: String,
    dict_busy: Option<String>,
    /// 是否处于「清空用户词库」二次确认状态
    confirm_clear: bool,
    /// 「更新」标签页状态与更新源（已隐去账号密码）
    upd: UpdState,
    upd_url: String,
    /// 用户词条列表是否展开显示全部（默认只显示最近 12 条，避免越攒越长）
    dict_expand: bool,
    /// 我的词搜索框（按词或编码过滤已加载的最近词条）
    dict_query: String,
    /// 首启向导步骤（0..2）
    welcome_step: u8,
    /// 本机已安装的字体族名（去重排序；外观页「中文字体 / 拼音字体」下拉用）
    sys_fonts: Vec<String>,
    /// 输入法管理器：草稿顺序（可上下移动、切换默认）、已生效顺序、是否已取回、提示语、
    /// 正在录快捷键的输入法标识
    ims: Vec<ImRow>,
    saved_ims: Vec<ImRow>,
    ims_loaded: bool,
    im_note: String,
    im_recording: Option<String>,
    /// 输入法管理器：正在等待二次确认删除的输入法标识
    im_del_confirm: Option<String>,
    /// 输入法管理器：已移除、可恢复的输入法与待确认恢复的标识
    removed_ims: Vec<RemovedImRow>,
    im_restore_confirm: Option<String>,
    /// 「Zime 学习与词频」：列表、提示、进行中的操作、待确认清空的来源
    zfreq_rows: Vec<ZfReqRow>,
    zfreq_note: String,
    zfreq_busy: Option<String>,
    zfreq_confirm: Option<String>,
    /// 自定义短语添加表单（T6）
    phrase_code: String,
    phrase_text: String,
    /// 配置导入导出（T9）：文件路径、提示、进行中、导入二次确认
    cfg_io_path: String,
    cfg_io_note: String,
    cfg_io_busy: Option<String>,
    cfg_io_confirm: bool,
    /// 关窗 / 取消时如有未保存改动弹出的确认层
    close_confirm: bool,
    /// 升级后首次打开：是否显示本次更新说明卡片
    show_update_notes: bool,
    /// 窗口位置尺寸（逻辑像素）：最近一次事件值、去抖定时器是否在等、代次
    win_pos: Option<Point>,
    win_size: Option<Size>,
    win_timer_pending: bool,
    win_gen: u64,
    win_state_dirty: bool,
    /// 自定义短语列表与正在编辑的原条目（原样保留用于先删后加）
    phrases: Vec<(String, String)>,
    phrase_edit: Option<(String, String)>,
    /// 独立「我的词管理」窗口模式（`zime-settings --dict`）：只展示我的词 / 学习记录
    standalone_dict: bool,
    /// 独立窗口内的标签：0 我的词，1 学习记录
    dict_window_tab: u8,
}

/// 可按卡片单独恢复默认的设置卡片（只重置该卡片内的草稿字段，仍需「应用 / 确定」落盘）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardKind {
    StatusBar,
    Schema,
    Fuzzy,
    Symbols,
    AppearanceCard,
    Candidates,
    Shortcuts,
    CloudVoice,
    DictLearn,
    Startup,
    InputAssist,
}

impl CardKind {
    fn title(self) -> &'static str {
        match self {
            CardKind::StatusBar => "状态栏",
            CardKind::Schema => "输入方案",
            CardKind::Fuzzy => "模糊音",
            CardKind::Symbols => "符号输入",
            CardKind::AppearanceCard => "外观",
            CardKind::Candidates => "候选窗口",
            CardKind::Shortcuts => "全局快捷键",
            CardKind::CloudVoice => "云端识别",
            CardKind::DictLearn => "词库概况",
            CardKind::Startup => "开机自启",
            CardKind::InputAssist => "输入辅助",
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Tab(Tab),
    Schema(&'static str),
    Emoji(bool),
    Vertical(bool),
    Page(u32),
    Fuzzy(&'static str, bool),
    Theme(String),
    /// 候选窗字号 / 字重（96 DPI 设计像素 / lfWeight）
    FontPx(i32),
    FontWeight(u32),
    /// 候选窗背景色 / 文字色 / 强调色：`auto` 或 `#RRGGBB`
    CandBg(String),
    CandText(String),
    CandHl(String),
    SelBg(String),
    SelLine(String),
    OpenDictWindow,
    DictWinTab(u8),
    /// 用系统默认浏览器打开 URL（项目主页 / 官方网站）
    OpenUrl(&'static str),
    /// 选中候选是否铺浅朱砂底
    SelFill(bool),
    /// 候选窗形态（double / single / single_wrap / panel）与中/拼音字体
    CandStyle(String),
    FontCn(String),
    FontPy(String),
    SymMid(bool),
    /// 自定义标点键：展开 / 收起、选择按键、选择目标符号、输入自定义符号、添加、删除
    PunctToggle,
    PunctKey(i32),
    PunctPick(String),
    PunctText(String),
    PunctMapAdd,
    PunctMapDel(i32),
    /// 状态栏：停止输入后自动隐藏开关 / 隐藏等待时长输入（秒）
    BarAutoHide(bool),
    BarHideSecs(String),
    /// 状态栏显示哪些按钮（按钮 id）
    BarShowToggle(&'static str),
    /// 候选窗不透明度 / 候选窗投影
    CandOpacity(u32),
    CandShadow(bool),
    /// 导出诊断包（zip）并打开所在目录
    ExportDiag,
    /// 打开本机目录：config / logs / crashes / models
    OpenDir(&'static str),
    /// 打开用户词典 lexicon.tsv（不存在则写入示例模板）
    OpenLexicon,
    /// 语音标签页：云端识别字段
    Provider(String),
    VoiceUrl(String),
    VoiceModelName(String),
    VoiceKeyInput(String),
    ClearKey,
    CloudAgree(bool),
    /// 发起云端连接测试
    TestCloud,
    /// 云端测试完成（结果文本）
    CloudTested(String),
    /// 语音触发方式：hold / toggle
    VoiceMode(String),
    /// 弹出文件选择框选语音包 zip，选好后后台导入
    PickPack,
    /// 语音标签页：下载某档语音包（档位名、下载地址）
    DownloadTier(String, String),
    /// 选用已安装的某档语音模型（kind: streaming/refine，模型 id，显示名）
    SelectModel(String, String, String),
    /// 轮询语音包下载进度
    PackPoll,
    /// 导入任务完成（结果文本）
    PackImported(String),
    /// 重新读取语音包列表
    ReloadModels,
    /// 词库标签页：学习开关（走草稿，点「应用」生效）
    Learn(bool),
    /// 启动时后台拉取的服务数据已到（服务状态 / 语音包 / 词库概况 / 更新源）
    Booted(Vec<String>),
    /// 服务已就绪（必要时刚在后台拉起）：开始并行取语音数据与词库数据
    ServiceReady,
    /// 顶栏点击「服务未运行 · 点击启动」：后台拉起服务
    StartService,
    /// 手动启动服务的结果（true = 服务已在运行）
    ServiceStarted(bool),
    /// 语音模型清单先取回（PING / VPACKLIST / VPACKTIERS / VPACKDIR），不等待词库扫描
    VoiceReady(Vec<String>),
    /// 重新读取词库概况与用户词条列表
    ReloadDict,
    /// 展开 / 收起用户词条列表
    ToggleDictExpand,
    /// 删除一条用户词（词，编码）
    DictQuery(String),
    DictDelete(String, String),
    /// 弹出文件选择框导入词库 TSV
    PickImport,
    /// 弹出保存对话框导出词库 TSV
    PickExport,
    /// 清空用户词库：先二次确认再执行
    ConfirmClearDict,
    CancelClearDict,
    ClearDict,
    /// 打开用户词库数据目录
    OpenDictDir,
    /// 词库操作完成（提示文本）
    DictDone(String),
    /// 更新标签页：检查更新 / 检查结果（原始回包）/ 下载更新 / 下载进度轮询 /
    /// 安装更新 / 安装完成轮询 / 重新打开设置
    CheckUpdate,
    UpdateChecked(String),
    DownloadUpdate,
    UpdatePoll,
    InstallUpdate,
    UpdateInstallPoll,
    ReopenSettings,
    DismissWelcome,
    WelcomeNext,
    WelcomePrev,
    WelcomeSkip,
    ResetDefaults,
    /// 撤回「恢复默认」的二次确认
    CancelReset,
    /// 系统深浅色变化（跟随系统时刷新界面与标题栏）
    SysThemeChanged,
    /// 自定义颜色：进入 / 退出编辑（0 背景 / 1 文字 / 2 强调色）、输入、应用
    ColorEdit(u8),
    ColorEditInput(String),
    ColorApply,
    ColorEditCancel,
    HotToggle(usize, bool),
    HotRecord(usize),
    CancelRecord,
    KeyCaptured(Key, Modifiers),
    /// 输入法管理器：上移 / 下移 / 设为默认 / 立即切换 / 录制热键 / 清除热键 / 刷新列表 / 删除
    ImUp(usize),
    ImDown(usize),
    ImDefault(String),
    ImSwitch(String),
    /// 立即切换的结果（输入法标识, 服务回包）
    ImSwitched(String, Option<String>),
    ImRecord(String),
    ImClearHot(String),
    ReloadIms,
    /// 点击「删除」→ 进入行内二次确认；确认后从草稿移除并在应用时写入系统；取消退出确认
    ImDeleteAsk(String),
    ImDeleteCancel,
    ImDelete(String),
    /// 输入法管理器：恢复已移除的输入法（二次确认 → 调服务端恢复 → 结果）
    ImRestoreAsk(String),
    ImRestoreCancel,
    ImRestore(String),
    ImRestored(String, Option<String>),
    /// Zime 学习与词频：刷新 / 降权(不再提示) / 删除 / 衰减 / 清空(二次确认) / 完成
    ReloadZfreq,
    ZfreqDown(String, String),
    ZfreqDelete(String, String),
    ZfreqDecay,
    ZfreqClearAsk(String),
    ZfreqClearCancel,
    ZfreqClear(String),
    ZfreqDone(String),
    /// 自定义短语（T6）：缩写代码 / 短语正文输入、添加、完成提示
    PhraseCode(String),
    PhraseText(String),
    PhraseAdd,
    PhraseDone(String),
    /// 配置导入导出（T9）：文件路径选择/输入、导出、导入（二次确认）、完成
    CfgIoPath(String),
    CfgPickImport,
    CfgExport,
    CfgImportAsk,
    CfgImportCancel,
    CfgImport,
    CfgIoDone(String),
    /// 状态栏全屏避让开关
    BarHideFullscreen(bool),
    /// 状态栏紧凑模式（走草稿，点「应用」生效）
    BarCompact(bool),
    /// 开机自启开关（走草稿，点「应用」生效）
    Autostart(bool),
    /// 启动后自动在后台检查更新（走草稿，点「应用」生效）
    UpdateAuto(bool),
    Predict(bool),
    UndoBackspace(bool),
    /// 关窗 / 取消：确认保存并关闭 / 不保存直接关闭 / 返回
    CloseRequested,
    CloseConfirmSave,
    CloseConfirmDiscard,
    CloseConfirmCancel,
    /// 更新说明卡片「知道了」
    DismissUpdateNotes,
    /// 窗口移动 / 缩放事件与去抖落盘（代次）
    WindowMoved(Point),
    WindowResized(Size),
    PersistWindow(u64),
    /// 自定义短语：刷新列表 / 删除 / 进入编辑 / 取消编辑 / 插入换行
    ReloadPhrases,
    PhraseDelete(String, String),
    PhraseEdit(String, String),
    PhraseCancelEdit,
    PhraseNewline,
    /// 卡片级恢复默认
    CardReset(CardKind),
    Apply,
    Ok,
    Cancel,
}

impl Draft {
    fn load() -> Draft {
        let c = load_config();
        let raw = c.fuzzy();
        let mut fuzzy: Vec<String> = Vec::new();
        for (_, items) in FUZZY_GROUPS {
            for it in items {
                let codes = fuzzy_legacy_codes(it.code);
                if raw.iter().any(|r| codes.iter().any(|c| c == r)) {
                    fuzzy.push(it.code.to_string());
                }
            }
        }
        let hot_on = std::array::from_fn(|i| {
            let act = &HOT_ACTS[i];
            c.flag(&format!("hot_{}", act.id), act.default_on)
        });
        let hot_key = std::array::from_fn(|i| {
            let act = &HOT_ACTS[i];
            c.get(&format!("hot_{}_key", act.id), act.default_key)
        });
        Draft {
            schema: c.schema(),
            emoji: c.emoji(),
            vertical: c.vertical(),
            page: c.page(),
            fuzzy,
            hot_on,
            hot_key,
            theme: match c.get("theme", DEFAULT_THEME).as_str() {
                "auto" => "auto",
                "dark" => "dark",
                _ => DEFAULT_THEME,
            }
            .to_string(),
            cand_opacity: c.cand_opacity(),
            cand_shadow: c.cand_shadow(),
            font_px: c.font_px(),
            font_weight: c.font_weight(),
            cand_bg: c.cand_bg(),
            cand_text: c.cand_text(),
            cand_hl: c.cand_hl(),
            sel_bg: c.sel_bg(),
            sel_line: c.sel_line(),
            sel_fill: c.sel_fill(),
            cand_style: c.cand_style(),
            single_py: c.single_py(),
            font_cn: c.font_cn(),
            font_py: c.font_py(),
            sym_mid: c.flag("sym_mid", true),
            punct_map: punct_map_from_config_ui(&c.get("punct_map", DEFAULT_PUNCT_MAP)),
            bar_auto_hide: c.bar_auto_hide(),
            bar_hide_secs: c.bar_hide_secs().to_string(),
            bar_show: c.bar_show().split(',').map(|x| x.to_string()).collect(),
            bar_hide_fullscreen: c.bar_hide_fullscreen(),
            bar_compact: c.flag("bar_compact", true),
            voice_provider: match c.get("voice_provider", "none").as_str() {
                "openai" => "openai",
                _ => "none",
            }
            .to_string(),
            voice_base_url: c.get("voice_base_url", ""),
            voice_model: c.get("voice_model", ""),
            voice_key_input: String::new(),
            voice_key_set: !c.get("voice_key", "").trim().is_empty(),
            voice_key_clear: false,
            cloud_agree: c.flag("cloud_agree", false),
            voice_mode: match c.get("voice_mode", "hold").as_str() {
                "toggle" => "toggle",
                _ => "hold",
            }
            .to_string(),
            learn: c.flag("learn", true),
            syncdir: c.get("syncdir", "").trim().to_string(),
            im_hot: parse_im_hot_list(&c.get("im_hot", "")),
            autostart: true,
            update_auto: c.flag("update_auto", true),
            predict: c.flag("predict", false),
            undo_backspace: c.flag("undo_backspace", true),
        }
    }

    /// 「恢复默认」用的出厂设置（全拼、浅色外观、单行紧凑候选窗、横排 7 候选、默认标点规则、关闭模糊音、默认热键、标准字形与配色、云端识别关闭、学习开启、默认同步目录）。
    fn defaults() -> Draft {
        Draft {
            schema: "rime_ice".to_string(),
            emoji: false,
            vertical: false,
            page: DEFAULT_PAGE,
            fuzzy: Vec::new(),
            hot_on: std::array::from_fn(|i| HOT_ACTS[i].default_on),
            hot_key: std::array::from_fn(|i| HOT_ACTS[i].default_key.to_string()),
            theme: DEFAULT_THEME.to_string(),
            cand_opacity: 100,
            cand_shadow: true,
            font_px: 21,
            font_weight: 400,
            cand_bg: "auto".to_string(),
            cand_text: "auto".to_string(),
            cand_hl: "auto".to_string(),
            sel_bg: "auto".to_string(),
            sel_line: "auto".to_string(),
            sel_fill: true,
            cand_style: DEFAULT_CAND_STYLE.to_string(),
            single_py: true,
            font_cn: String::new(),
            font_py: String::new(),
            sym_mid: true,
            punct_map: DEFAULT_PUNCT_MAP.to_string(),
            bar_auto_hide: true,
            bar_hide_secs: "60".to_string(),
            bar_show: BAR_SHOW_ITEMS.iter().map(|(id, _)| id.to_string()).collect(),
            bar_hide_fullscreen: true,
            bar_compact: true,
            voice_provider: "none".to_string(),
            voice_base_url: String::new(),
            voice_model: String::new(),
            voice_key_input: String::new(),
            voice_key_set: false,
            voice_key_clear: false,
            cloud_agree: false,
            voice_mode: "hold".to_string(),
            learn: true,
            syncdir: String::new(),
            im_hot: Vec::new(),
            autostart: true,
            update_auto: true,
            predict: false,
            undo_backspace: true,
        }
    }
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let d = Draft::load();
        let standalone_dict = std::env::args().any(|a| a == "--dict");
        // 隐藏环境变量：`ZIME_SETTINGS_TAB=appearance|shortcuts|voice|dict|about` 直接打开指定标签页，
        // 给回归截图用（不靠模拟鼠标点击，用户桌面上有别的窗口在动也不受影响）。
        let tab = if standalone_dict {
            Tab::Dict
        } else {
            match std::env::var("ZIME_SETTINGS_TAB").unwrap_or_default().as_str() {
                "appearance" => Tab::Appearance,
                "shortcuts" => Tab::Shortcuts,
                "im" | "inputmethods" => Tab::InputMethods,
                "voice" => Tab::Voice,
                "dict" => Tab::Dict,
                "backup" => Tab::Backup,
                "update" => Tab::Update,
                "about" => Tab::About,
                _ => Tab::General,
            }
        };
        let app = App {
            saved: d.clone(),
            draft: d,
            sys_dark: zime_reg::system_prefers_dark(),
            titlebar_dark: None,
            confirm_reset: false,
            color_edit: None,
            color_edit_text: String::new(),
            color_edit_err: String::new(),
            punct_key: 34,
            punct_pick: None,
            punct_text: String::new(),
            punct_open: false,
            service_ok: false,
            starting_service: false,
            note: String::new(),
            recording: None,
            hot_busy: Vec::new(),
            hot_note: String::new(),
            show_welcome: if standalone_dict { false } else { welcome_pending() },
            tab,
            models: Vec::new(),
            tiers: Vec::new(),
            models_dir: String::new(),
            voice_loaded: false,
            pack_busy: None,
            pack_dl_active: false,
            pack_url: String::new(),
            pack_last_got: u64::MAX,
            pack_last_msg: String::new(),
            pack_idle_ticks: 0,
            pack_last_tick: None,
            pack_note: String::new(),
            cloud_test: String::new(),
            cloud_test_busy: false,
            dict: DictInfo::default(),
            dict_rows: Vec::new(),
            dict_total: 0,
            dict_note: String::new(),
            dict_busy: None,
            confirm_clear: false,
            dict_expand: false,
            dict_query: String::new(),
            welcome_step: 0,
            sys_fonts: list_system_fonts(),
            ims: Vec::new(),
            saved_ims: Vec::new(),
            ims_loaded: false,
            im_note: String::new(),
            im_recording: None,
            im_del_confirm: None,
            removed_ims: Vec::new(),
            im_restore_confirm: None,
            zfreq_rows: Vec::new(),
            zfreq_note: String::new(),
            zfreq_busy: None,
            zfreq_confirm: None,
            phrase_code: String::new(),
            phrase_text: String::new(),
            cfg_io_path: config_path().with_file_name("config-export.ini").to_string_lossy().to_string(),
            cfg_io_note: String::new(),
            cfg_io_busy: None,
            cfg_io_confirm: false,
            upd: UpdState::default(),
            upd_url: String::new(),
            close_confirm: false,
            show_update_notes: if standalone_dict { false } else { update_notes_pending() },
            win_pos: None,
            win_size: None,
            win_timer_pending: false,
            win_gen: 0,
            win_state_dirty: false,
            phrases: Vec::new(),
            phrase_edit: None,
            standalone_dict,
            dict_window_tab: 0,
        };
        // 窗口先出来；后台先确保服务在跑（必要时拉起同目录的 zime-server.exe），
        // 就绪后并行取语音数据与词库数据，语音页不必等词库扫描完才显示下载选项。
        (
            app,
            Task::perform(
                async { ensure_server_ready() },
                |_| Message::ServiceReady,
            ),
        )
    }

    /// 从服务端拉取词库概况与用户词条列表（词库标签页用）。
    /// 用户词库有更新（学习时间晚于上次同步）时先同步（约 150 ms）再读，保证条数和列表是最新的；
    /// 没有更新就不重复同步，避免每次打开设置都重写快照。
    fn reload_dict(&mut self) {
        if !self.service_ok {
            return;
        }
        let Some(r) = server_request("DICTINFO") else {
            return;
        };
        let mut info = parse_dictinfo(&r);
        if info.lastlearn > info.lastsync {
            let _ = server_request("DICTSYNC");
            if let Some(r2) = server_request("DICTINFO") {
                info = parse_dictinfo(&r2);
            }
        }
        self.dict = info;
        self.dict_rows.clear();
        self.dict_total = 0;
        if let Some(r) = server_request("DICTWORDS 300") {
            let (total, rows) = parse_dictwords(&r);
            self.dict_total = total;
            self.dict_rows = rows;
        }
    }

    /// 从服务端拉取语音包列表与模型根目录（语音标签页用）。
    fn reload_models(&mut self) {
        self.models.clear();
        if let Some(r) = server_request("VPACKLIST") {
            self.models = parse_vpacklist(&r);
        }
        if let Some(r) = server_request("VPACKTIERS") {
            self.tiers = parse_vpacktiers(&r);
        }
        if let Some(r) = server_request("VPACKDIR") {
            if let Some(hex) = r.trim().strip_prefix("OK vpackdir ") {
                self.models_dir = unhex_or_empty(hex);
            }
        }
        self.voice_loaded = true;
    }

    /// 从服务端拉取系统输入法列表（顺序 / 默认 / 当前激活，输入法标签页用）。
    fn reload_ims(&mut self) {
        if !self.service_ok {
            return;
        }
        let Some(r) = server_request("IMLIST") else {
            return;
        };
        if !r.trim().starts_with("OK imlist") {
            return;
        }
        let rows = parse_imlist(&r);
        self.saved_ims = rows.clone();
        self.ims = rows;
        self.removed_ims = server_request("IMREMOVED")
            .map(|m| parse_imremoved(&m))
            .unwrap_or_default();
        self.ims_loaded = true;
    }

    /// 从服务端拉取「Zime 学习与词频」列表（词频 / 自造词 / 置顶 / 自定义 / 降权）。
    fn reload_zfreq(&mut self) {
        if !self.service_ok {
            return;
        }
        let Some(r) = server_request("ZFREQ LIST") else {
            return;
        };
        self.zfreq_rows = parse_zfreqlist(&r);
    }

    /// 从服务端拉取自定义短语列表（`ZPHRASE LIST` → `(缩写代码, 正文)`）。
    fn reload_phrases(&mut self) {
        if !self.service_ok {
            return;
        }
        let Some(r) = server_request("ZPHRASE LIST") else {
            return;
        };
        self.phrases = parse_phraselist(&r);
    }

    /// 把窗口最近的位置 / 尺寸落盘到 settings-ui.ini。
    fn save_window_state(&mut self) {
        if self.win_state_dirty {
            if let Some(p) = self.win_pos {
                ui_state_set("win_x", &format!("{:.0}", p.x));
                ui_state_set("win_y", &format!("{:.0}", p.y));
            }
            if let Some(s) = self.win_size {
                if s.width >= 620.0 && s.height >= 540.0 {
                    ui_state_set("win_w", &format!("{:.0}", s.width));
                    ui_state_set("win_h", &format!("{:.0}", s.height));
                }
            }
            self.win_state_dirty = false;
        }
    }

    /// 点 X 或「取消」统一入口：有未保存改动先弹确认层，干净就直接退出。
    fn request_exit(&mut self) -> Task<Message> {
        if self.dirty() {
            self.close_confirm = true;
            self.confirm_reset = false;
            self.recording = None;
            self.im_recording = None;
            self.note.clear();
            Task::none()
        } else {
            self.save_window_state();
            std::process::exit(0);
        }
    }

    /// 单张卡片恢复默认：只改草稿里的对应字段，仍需点「应用 / 确定」才会落盘。
    fn reset_card(&mut self, card: CardKind) {
        let d = Draft::defaults();
        match card {
            CardKind::StatusBar => {
                self.draft.bar_auto_hide = d.bar_auto_hide;
                self.draft.bar_hide_secs = d.bar_hide_secs;
                self.draft.bar_show = d.bar_show;
                self.draft.bar_hide_fullscreen = d.bar_hide_fullscreen;
                self.draft.bar_compact = d.bar_compact;
            }
            CardKind::Schema => self.draft.schema = d.schema,
            CardKind::Fuzzy => self.draft.fuzzy = d.fuzzy,
            CardKind::Symbols => {
                self.draft.sym_mid = d.sym_mid;
                self.draft.punct_map = d.punct_map;
                self.punct_open = false;
            }
            CardKind::AppearanceCard => {
                self.draft.theme = d.theme;
                self.draft.cand_opacity = d.cand_opacity;
                self.draft.cand_shadow = d.cand_shadow;
                self.color_edit = None;
                self.color_edit_err.clear();
                self.sync_titlebar();
            }
            CardKind::Candidates => {
                self.draft.emoji = d.emoji;
                self.draft.vertical = d.vertical;
                self.draft.cand_style = d.cand_style;
                self.draft.page = d.page;
                self.draft.font_px = d.font_px;
                self.draft.font_weight = d.font_weight;
                self.draft.font_cn = d.font_cn;
                self.draft.font_py = d.font_py;
                self.draft.sel_fill = d.sel_fill;
                self.draft.single_py = d.single_py;
                self.draft.cand_bg = d.cand_bg;
                self.draft.cand_text = d.cand_text;
                self.draft.cand_hl = d.cand_hl;
                self.draft.sel_bg = d.sel_bg;
                self.draft.sel_line = d.sel_line;
            }
            CardKind::Shortcuts => {
                self.draft.hot_on = d.hot_on;
                self.draft.hot_key = d.hot_key;
                self.draft.im_hot = d.im_hot;
                self.draft.voice_mode = d.voice_mode;
                self.recording = None;
                self.im_recording = None;
                self.hot_busy.clear();
                self.hot_note.clear();
            }
            CardKind::CloudVoice => {
                // 只恢复非敏感项：已保存的 API Key 保持不动（要清除请用 Key 行的「清除」按钮）
                self.draft.voice_provider = d.voice_provider;
                self.draft.voice_base_url = d.voice_base_url;
                self.draft.voice_model = d.voice_model;
                self.draft.cloud_agree = d.cloud_agree;
                self.draft.voice_key_input.clear();
            }
            CardKind::DictLearn => {
                self.draft.learn = d.learn;
                self.draft.syncdir = d.syncdir;
            }
            CardKind::Startup => {
                self.draft.autostart = d.autostart;
            }
            CardKind::InputAssist => {
                self.draft.predict = d.predict;
                self.draft.undo_backspace = d.undo_backspace;
            }
        }
        self.note = format!(
            "「{}」已恢复为默认（点「应用」或「确定」生效）。",
            card.title()
        );
    }

    /// 从服务端取更新清单地址（界面展示前隐去 URL 里的账号密码）。
    fn reload_update_url(&mut self) {
        if let Some(r) = server_request("UPDATEURL") {
            if let Some(hex) = r.trim().strip_prefix("OK updateurl ") {
                self.upd_url = redact_url(&unhex_or_empty(hex));
            }
        }
    }

    /// 录制热键时监听按键；同时每秒检查一次系统深浅色（「跟随系统」时随系统换肤）。
    fn subscription(&self) -> Subscription<Message> {
        let keys = if self.recording.is_some() || self.im_recording.is_some() {
            iced::keyboard::listen().filter_map(|ev| match ev {
                iced::keyboard::Event::KeyPressed { key, modifiers, .. } => {
                    Some(Message::KeyCaptured(key, modifiers))
                }
                _ => None,
            })
        } else {
            Subscription::none()
        };
        let wins = iced::window::events().filter_map(|(_, ev)| match ev {
            iced::window::Event::CloseRequested => Some(Message::CloseRequested),
            iced::window::Event::Moved(p) => Some(Message::WindowMoved(p)),
            iced::window::Event::Resized(s) => Some(Message::WindowResized(s)),
            _ => None,
        });
        Subscription::batch([
            keys,
            iced::system::theme_changes().map(|_| Message::SysThemeChanged),
            wins,
        ])
    }

    fn probe(&mut self) {
        self.service_ok = server_request("PING").is_some();
    }

    /// 当前界面是否用深色：草稿选 dark / light 直接定；auto 看系统偏好（每秒轮询刷新）。
    fn dark(&self) -> bool {
        match self.draft.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.sys_dark,
        }
    }

    /// 让系统标题栏的深浅与当前界面主题一致（浅色 → 深色切换时通知 DWM）。
    fn sync_titlebar(&mut self) {
        let want = self.dark();
        if self.titlebar_dark == Some(want) {
            return;
        }
        if apply_titlebar_dark(want) {
            self.titlebar_dark = Some(want);
        }
    }

    fn dirty(&self) -> bool {
        self.draft != self.saved || self.ims != self.saved_ims
    }

    /// 把草稿与已生效值的差异逐项推给服务：「SET <键> <值>」，并落盘。返回是否全部成功。
    fn apply_draft(&mut self) -> bool {
        let mut cfg = load_config();
        let mut errors: Vec<String> = Vec::new();
        let mut changes: Vec<(String, String)> = Vec::new();
        let d = self.draft.clone();
        let s = self.saved.clone();
        if d.page != s.page {
            changes.push(("page".into(), d.page.to_string()));
        }
        if d.schema != s.schema {
            changes.push(("schema".into(), d.schema.clone()));
        }
        if d.emoji != s.emoji {
            changes.push(("emoji".into(), (d.emoji as u8).to_string()));
        }
        if d.vertical != s.vertical {
            changes.push(("layout".into(), if d.vertical { "vertical" } else { "horizontal" }.to_string()));
        }
        if d.fuzzy != s.fuzzy {
            changes.push(("fuzzy".into(), d.fuzzy.join(",")));
        }
        // 先改键位再改开关：勾选新热键的同时改键也能一次生效
        for i in 0..HOT_N {
            let id = HOT_ACTS[i].id;
            if d.hot_key[i] != s.hot_key[i] {
                changes.push((format!("hot_{}_key", id), d.hot_key[i].clone()));
            }
        }
        for i in 0..HOT_N {
            let id = HOT_ACTS[i].id;
            if d.hot_on[i] != s.hot_on[i] {
                changes.push((format!("hot_{}", id), (d.hot_on[i] as u8).to_string()));
            }
        }
        if d.theme != s.theme {
            changes.push(("theme".into(), d.theme.clone()));
        }
        if d.cand_opacity != s.cand_opacity {
            changes.push(("cand_opacity".into(), d.cand_opacity.to_string()));
        }
        if d.cand_shadow != s.cand_shadow {
            changes.push(("cand_shadow".into(), (d.cand_shadow as u8).to_string()));
        }
        if d.font_px != s.font_px {
            changes.push(("fontsize".into(), d.font_px.to_string()));
        }
        if d.font_weight != s.font_weight {
            changes.push(("fontweight".into(), d.font_weight.to_string()));
        }
        if d.cand_bg != s.cand_bg {
            changes.push(("cand_bg".into(), d.cand_bg.clone()));
        }
        if d.cand_text != s.cand_text {
            changes.push(("cand_text".into(), d.cand_text.clone()));
        }
        if d.cand_hl != s.cand_hl {
            changes.push(("cand_hl".into(), d.cand_hl.clone()));
        }
        if d.sel_bg != s.sel_bg {
            changes.push(("sel_bg".into(), d.sel_bg.clone()));
        }
        if d.sel_line != s.sel_line {
            changes.push(("sel_line".into(), d.sel_line.clone()));
        }
        if d.sel_fill != s.sel_fill {
            changes.push(("sel_fill".into(), (d.sel_fill as u8).to_string()));
        }
        if d.cand_style != s.cand_style {
            changes.push(("cand_style".into(), d.cand_style.clone()));
        }
        if d.single_py != s.single_py {
            changes.push(("single_py".into(), (d.single_py as u8).to_string()));
        }
        // 中文字体 / 拼音字体（协议用 hex 编码的 UTF-8；空串 = 默认，协议用 `-`）
        if d.font_cn != s.font_cn {
            changes.push(("font_cn".into(), hex_or_dash(d.font_cn.trim())));
        }
        if d.font_py != s.font_py {
            changes.push(("font_py".into(), hex_or_dash(d.font_py.trim())));
        }
        if d.sym_mid != s.sym_mid {
            changes.push(("sym_mid".into(), (d.sym_mid as u8).to_string()));
        }
        if d.punct_map != s.punct_map {
            changes.push(("punct_map".into(), hex_or_dash(&d.punct_map)));
        }
        if d.bar_auto_hide != s.bar_auto_hide {
            changes.push(("bar_auto_hide".into(), (d.bar_auto_hide as u8).to_string()));
        }
        if d.bar_hide_fullscreen != s.bar_hide_fullscreen {
            changes.push(("bar_hide_fullscreen".into(), (d.bar_hide_fullscreen as u8).to_string()));
        }
        if d.bar_compact != s.bar_compact {
            changes.push(("bar_compact".into(), (d.bar_compact as u8).to_string()));
        }
        if d.bar_show != s.bar_show {
            changes.push(("bar_show".into(), canon_bar_show(&d.bar_show.join(","))));
        }
        // 等待时长先在本地校验范围（1–3600 秒）；非法输入不进 SET 队列，只报错
        if d.bar_hide_secs.trim() != s.bar_hide_secs.trim() {
            match d.bar_hide_secs.trim().parse::<u32>() {
                Ok(n) if (1..=3600).contains(&n) => {
                    changes.push(("bar_hide_secs".into(), n.to_string()))
                }
                _ => errors.push(
                    "状态栏隐藏等待时长：请输入 1–3600 之间的整数（秒）".to_string(),
                ),
            }
        }
        // 云端识别（[voice]）：provider / base_url（hex）/ model（hex）/ key（hex 明文，服务端 DPAPI 加密存盘）/ cloud_agree
        if d.voice_provider != s.voice_provider {
            changes.push(("voice_provider".into(), d.voice_provider.clone()));
        }
        if d.voice_base_url.trim() != s.voice_base_url.trim() {
            changes.push(("voice_base_url".into(), hex_or_dash(d.voice_base_url.trim())));
        }
        if d.voice_model.trim() != s.voice_model.trim() {
            changes.push(("voice_model".into(), hex_or_dash(d.voice_model.trim())));
        }
        if !d.voice_key_input.is_empty() {
            changes.push(("voice_key".into(), hex_or_dash(d.voice_key_input.trim())));
        } else if d.voice_key_clear != s.voice_key_clear && d.voice_key_clear {
            changes.push(("voice_key".into(), "-".into()));
        }
        if d.cloud_agree != s.cloud_agree {
            changes.push(("cloud_agree".into(), (d.cloud_agree as u8).to_string()));
        }
        if d.voice_mode != s.voice_mode {
            changes.push(("voice_mode".into(), d.voice_mode.clone()));
        }
        // 用户词典学习开关（服务端会重编译方案，约 5 秒）与同步目录（空串 = 默认目录，协议用 `-`）
        if d.learn != s.learn {
            changes.push(("learn".into(), (d.learn as u8).to_string()));
        }
        if d.syncdir.trim() != s.syncdir.trim() {
            changes.push(("syncdir".into(), if d.syncdir.trim().is_empty() { "-".into() } else { hex_or_dash(d.syncdir.trim()) }));
        }
        if d.im_hot != s.im_hot {
            changes.push(("im_hot".into(), hex_or_dash(&im_hot_list_str(&d.im_hot))));
        }
        // 开机自启（写系统启动项，服务端失败会回 ERR autostart <hex 原因>）
        if d.autostart != s.autostart {
            changes.push(("autostart".into(), (d.autostart as u8).to_string()));
        }
        // 后台自动检查更新（只拉清单，仅状态栏红点提示）
        if d.update_auto != s.update_auto {
            changes.push(("update_auto".into(), (d.update_auto as u8).to_string()));
        }
        if d.predict != s.predict {
            changes.push(("predict".into(), (d.predict as u8).to_string()));
        }
        if d.undo_backspace != s.undo_backspace {
            changes.push(("undo_backspace".into(), (d.undo_backspace as u8).to_string()));
        }
        // 系统的输入法顺序 / 默认输入法 / 删除：直接写注册表（不在 config.ini 的 SET 体系里）
        // 先按已生效清单找出草稿里被移除的输入法，逐个从系统列表删掉；全部成功后才继续排顺序与默认。
        let removed: Vec<String> = self
            .saved_ims
            .iter()
            .filter(|s| !self.ims.iter().any(|r| r.spec.eq_ignore_ascii_case(&s.spec)))
            .map(|s| s.spec.clone())
            .collect();
        let mut del_ok = true;
        for sp in &removed {
            match server_request(&format!("IMREMOVE {}", hex_or_dash(sp))) {
                Some(r) if r.starts_with("OK") => {}
                Some(r) => {
                    del_ok = false;
                    errors.push(format!("删除输入法：{}", resp_reason(&r)));
                }
                None => {
                    del_ok = false;
                    errors.push("删除输入法：服务未响应".into());
                }
            }
        }
        let new_order: Vec<String> = self.ims.iter().map(|r| r.spec.clone()).collect();
        let old_order: Vec<String> = self.saved_ims.iter().map(|r| r.spec.clone()).collect();
        if del_ok && new_order != old_order && !new_order.is_empty() {
            let mut cmd = String::from("IMORDER");
            for sp in &new_order {
                cmd.push(' ');
                cmd.push_str(&hex_or_dash(sp));
            }
            match server_request(&cmd) {
                Some(r) if r.starts_with("OK") => {}
                Some(r) => errors.push(format!("输入法顺序：{}", resp_reason(&r))),
                None => errors.push("输入法顺序：服务未响应".into()),
            }
        }
        let new_def = self
            .ims
            .iter()
            .find(|r| r.default)
            .map(|r| r.spec.clone())
            .unwrap_or_default();
        let old_def = self
            .saved_ims
            .iter()
            .find(|r| r.default)
            .map(|r| r.spec.clone())
            .unwrap_or_default();
        if del_ok && !new_def.is_empty() && new_def != old_def {
            match server_request(&format!("IMDEFAULT {}", hex_or_dash(&new_def))) {
                Some(r) if r.starts_with("OK") => {}
                Some(r) => errors.push(format!("默认输入法：{}", resp_reason(&r))),
                None => errors.push("默认输入法：服务未响应".into()),
            }
        }
        let mut key_touched = false;
        for (key, val) in &changes {
            match server_request(&format!("SET {} {}", key, val)) {
                Some(r) if r.starts_with("OK") => {
                    if key == "voice_key" {
                        key_touched = true;
                    } else if key == "voice_base_url" {
                        cfg.set(key, d.voice_base_url.trim());
                    } else if key == "voice_model" {
                        cfg.set(key, d.voice_model.trim());
                    } else if key == "syncdir" {
                        cfg.set(key, d.syncdir.trim());
                    } else if key == "font_cn" {
                        cfg.set(key, if d.font_cn.trim().is_empty() { "-" } else { d.font_cn.trim() });
                    } else if key == "font_py" {
                        cfg.set(key, if d.font_py.trim().is_empty() { "-" } else { d.font_py.trim() });
                    } else if key == "im_hot" {
                        cfg.set(key, &im_hot_list_str(&d.im_hot));
                    } else if key == "punct_map" {
                        // 协议传的是 hex 串；写回设置端配置副本必须是明文，
                        // 否则随后 save_config 会把服务端刚写的明文覆盖成 hex（服务端读成空）
                        cfg.set(key, d.punct_map.trim());
                    } else {
                        cfg.set(key, val);
                    }
                }
                Some(r) => errors.push(describe_err(key, r.trim())),
                None => errors.push(format!("{}：服务未响应", label_of(key))),
            }
        }
        // Key 的密文由服务端 DPAPI 生成并写盘：以磁盘上的实际值为准回填到设置界面的配置副本，
        // 避免随后 save_config 用旧密文把新 Key 覆盖掉。
        if key_touched {
            let disk = load_config();
            cfg.set("voice_key", disk.get("voice_key", "").as_str());
        }
        self.probe();
        let ok = errors.is_empty();
        if ok {
            let _ = save_config(&cfg);
            let secs_canon = d
                .bar_hide_secs
                .trim()
                .parse::<u32>()
                .map(|n| n.to_string())
                .unwrap_or_else(|_| s.bar_hide_secs.clone());
            self.saved = self.draft.clone();
            // 应用成功后把时长文本规范化（如「060」→「60」），避免界面一直显示未保存
            self.saved.bar_hide_secs = secs_canon;
            // 已应用的草稿：Key 输入清空、按磁盘实际值刷新「已保存」标记
            self.saved.voice_key_input.clear();
            self.saved.voice_key_set = !cfg.get("voice_key", "").trim().is_empty();
            self.saved.voice_key_clear = false;
            self.draft = self.saved.clone();
            // 输入法页的草稿提示（如「已标记删除…」）在真正应用成功后清掉，避免残留误导
            self.im_note.clear();
            self.im_del_confirm = None;
            self.note = "设置已保存并生效。".to_string();
        } else {
            // 有失败项：以磁盘上的实际状态为准回填，避免界面显示未生效的值
            let real = Draft::load();
            self.saved = real.clone();
            self.draft = real;
            self.im_note.clear();
            self.im_del_confirm = None;
            self.note = format!("部分设置未生效：{}", errors.join("；"));
        }
        // 应用后刷新词库概况（学习开关 / 同步目录可能刚变过）
        self.reload_dict();
        // 刷新系统输入法列表（顺序 / 默认以系统实际值为准）
        self.reload_ims();
        ok
    }

    fn update(&mut self, msg: Message) -> Task<Message> {
        // 关窗确认层是模态的：弹出期间只响应确认层自身三个操作与系统主题变化
        if self.close_confirm
            && !matches!(
                msg,
                Message::CloseConfirmSave
                    | Message::CloseConfirmDiscard
                    | Message::CloseConfirmCancel
                    | Message::SysThemeChanged
            )
        {
            return Task::none();
        }
        // 任何非确认操作都会撤回「恢复默认」的二次确认，避免误触
        if self.confirm_reset
            && !matches!(msg, Message::ResetDefaults | Message::CancelReset | Message::SysThemeChanged)
        {
            self.confirm_reset = false;
        }
        match msg {
            Message::ServiceReady => {
                self.sync_titlebar();
                return Task::batch([
                    Task::perform(async { fetch_voice_responses() }, Message::VoiceReady),
                    Task::perform(async { fetch_boot_responses() }, Message::Booted),
                ]);
            }
            Message::StartService => {
                if self.starting_service {
                    return Task::none();
                }
                self.starting_service = true;
                self.note = "正在启动后台服务…".to_string();
                return Task::perform(async { start_server_from_ui() }, Message::ServiceStarted);
            }
            Message::ServiceStarted(ok) => {
                self.starting_service = false;
                self.service_ok = ok;
                if ok {
                    self.note = "后台服务已启动。".to_string();
                    return Task::batch([
                        Task::perform(async { fetch_voice_responses() }, Message::VoiceReady),
                        Task::perform(async { fetch_boot_responses() }, Message::Booted),
                    ]);
                }
                self.note =
                    "后台服务启动失败：请确认安装目录下有 zime-server.exe，或导出诊断包查看日志。"
                        .to_string();
            }
            Message::VoiceReady(raw) => {
                let g = |i: usize| raw.get(i).map(|s| s.as_str()).unwrap_or("");
                if g(0).trim() == "PONG" {
                    self.service_ok = true;
                }
                if g(1).trim().starts_with("OK vpack") {
                    self.models = parse_vpacklist(g(1));
                }
                if g(2).trim().starts_with("OK vpacktiers") {
                    self.tiers = parse_vpacktiers(g(2));
                }
                if let Some(hex) = g(3).trim().strip_prefix("OK vpackdir ") {
                    self.models_dir = unhex_or_empty(hex);
                }
                self.voice_loaded = true;
            }
            Message::Booted(raw) => {
                let g = |i: usize| raw.get(i).map(|s| s.as_str()).unwrap_or("");
                self.service_ok = g(0).trim() == "PONG";
                if self.service_ok {
                    self.models = parse_vpacklist(g(1));
                    self.tiers = parse_vpacktiers(g(2));
                    self.models_dir = g(3)
                        .trim()
                        .strip_prefix("OK vpackdir ")
                        .map(unhex_or_empty)
                        .unwrap_or_default();
                    // 槽位 4 首次 DICTINFO；有未同步的学习记录时槽位 5 是 DICTSYNC、槽位 6 是同步后的 DICTINFO
                    let synced = raw
                        .get(5)
                        .map(|r| r.trim().starts_with("OK"))
                        .unwrap_or(false);
                    self.dict = if synced {
                        parse_dictinfo(g(6))
                    } else {
                        parse_dictinfo(g(4))
                    };
                    let (total, rows) = parse_dictwords(g(7));
                    self.dict_total = total;
                    self.dict_rows = rows;
                    self.upd_url = g(8)
                        .trim()
                        .strip_prefix("OK updateurl ")
                        .map(|hex| redact_url(&unhex_or_empty(hex)))
                        .unwrap_or_default();
                    if self.tab == Tab::InputMethods {
                        self.reload_ims();
                    }
                    if self.tab == Tab::Dict {
                        self.reload_zfreq();
                        self.reload_phrases();
                    }
                }
            }
            Message::Tab(t) => {
                self.tab = t;
                self.recording = None;
                self.im_recording = None;
                self.im_del_confirm = None;
                self.im_restore_confirm = None;
                self.confirm_clear = false;
                self.zfreq_confirm = None;
                if t == Tab::Shortcuts {
                    self.refresh_hot_conflicts();
                }
                if t == Tab::Dict {
                    self.reload_dict();
                    self.reload_zfreq();
                    self.reload_phrases();
                }
                if t == Tab::Update {
                    self.reload_update_url();
                }
                if t == Tab::InputMethods {
                    self.reload_ims();
                }
            }
            Message::Schema(id) => self.draft.schema = id.to_string(),
            Message::Emoji(on) => self.draft.emoji = on,
            Message::Vertical(on) => self.draft.vertical = on,
            Message::Page(n) => self.draft.page = n,
            Message::Fuzzy(code, on) => {
                self.draft.fuzzy.retain(|f| f != code);
                if on {
                    self.draft.fuzzy.push(code.to_string());
                    // 勾选顺序不影响结果：按 FUZZY_GROUPS 的固定顺序整理
                    let mut ordered: Vec<String> = Vec::new();
                    for (_, items) in FUZZY_GROUPS {
                        for it in items {
                            if self.draft.fuzzy.iter().any(|f| f == it.code) {
                                ordered.push(it.code.to_string());
                            }
                        }
                    }
                    self.draft.fuzzy = ordered;
                }
            }
            Message::Theme(m) => {
                self.draft.theme = m;
                self.sync_titlebar();
            }
            Message::FontPx(px) => self.draft.font_px = px,
            Message::FontWeight(w) => self.draft.font_weight = w,
            Message::CandBg(v) => {
                self.draft.cand_bg = v;
                self.color_edit = None;
                self.color_edit_err.clear();
            }
            Message::CandText(v) => {
                self.draft.cand_text = v;
                self.color_edit = None;
                self.color_edit_err.clear();
            }
            Message::CandHl(v) => {
                self.draft.cand_hl = v;
                self.color_edit = None;
                self.color_edit_err.clear();
            }
            Message::SelBg(v) => {
                self.draft.sel_bg = v;
                self.color_edit = None;
                self.color_edit_err.clear();
            }
            Message::SelLine(v) => {
                self.draft.sel_line = v;
                self.color_edit = None;
                self.color_edit_err.clear();
            }
            Message::OpenDictWindow => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--dict").spawn();
                }
                self.note = "已打开我的词管理窗口。".to_string();
            }
            Message::DictWinTab(t) => {
                self.dict_window_tab = t;
                if t == 1 {
                    self.reload_zfreq();
                } else {
                    self.reload_dict();
                }
            }
            Message::OpenUrl(url) => {
                match zime_reg::shell_open(std::path::Path::new(url)) {
                    Ok(()) => self.note = format!("已在浏览器打开：{}", url),
                    Err(e) => self.note = format!("无法打开浏览器：{}", e),
                }
            }
            Message::SelFill(on) => self.draft.sel_fill = on,
            Message::CandStyle(v) => self.draft.cand_style = v,
            Message::FontCn(v) => self.draft.font_cn = v,
            Message::FontPy(v) => self.draft.font_py = v,
            Message::SymMid(on) => self.draft.sym_mid = on,
            Message::PunctToggle => self.punct_open = !self.punct_open,
            Message::PunctKey(ks) => self.punct_key = ks,
            Message::PunctPick(v) => {
                if v == PUNCT_CUSTOM {
                    self.punct_text.clear();
                }
                self.punct_pick = Some(v);
                self.note.clear();
            }
            Message::PunctText(v) => self.punct_text = v,
            Message::PunctMapAdd => {
                // 预设直接取选项值；「自定义…」取输入框；未选目标符号则提示
                let text: String = match self.punct_pick.as_deref() {
                    Some(v) if v == PUNCT_CUSTOM => self.punct_text.trim().to_string(),
                    Some(v) => v.to_string(),
                    None => String::new(),
                };
                if text.is_empty()
                    || text.chars().count() > 8
                    || text.chars().any(|c| c.is_control() || matches!(c, ';' | '='))
                {
                    self.note = "请选择目标符号；自定义符号限 1–8 个字符，不能含分号、等号".into();
                } else {
                    let mut map = parse_punct_map_ui(&self.draft.punct_map);
                    map.retain(|(k, _)| *k != self.punct_key);
                    map.push((self.punct_key, text));
                    self.draft.punct_map = canon_punct_map_ui_from(&map);
                    self.punct_pick = None;
                    self.punct_text.clear();
                    self.note.clear();
                }
            }
            Message::PunctMapDel(ks) => {
                let mut map = parse_punct_map_ui(&self.draft.punct_map);
                map.retain(|(k, _)| *k != ks);
                self.draft.punct_map = canon_punct_map_ui_from(&map);
            }
            Message::BarAutoHide(on) => self.draft.bar_auto_hide = on,
            Message::BarHideFullscreen(on) => self.draft.bar_hide_fullscreen = on,
            Message::BarCompact(on) => self.draft.bar_compact = on,
            Message::Autostart(on) => self.draft.autostart = on,
            Message::UpdateAuto(on) => self.draft.update_auto = on,
            Message::Predict(on) => self.draft.predict = on,
            Message::UndoBackspace(on) => self.draft.undo_backspace = on,
            Message::BarHideSecs(v) => {
                // 只收数字（最多 4 位，覆盖 1–3600）；空串允许（应用时再校验范围）
                if v.len() <= 4 && v.chars().all(|c| c.is_ascii_digit()) {
                    self.draft.bar_hide_secs = v;
                }
            }
            Message::BarShowToggle(id) => {
                // 至少保留一个按钮：最后一个已勾选的不可取消
                if self.draft.bar_show.iter().any(|x| x == id) {
                    if self.draft.bar_show.len() > 1 {
                        self.draft.bar_show.retain(|x| x != id);
                    }
                } else {
                    self.draft.bar_show.push(id.to_string());
                }
                let canon = canon_bar_show(&self.draft.bar_show.join(","));
                self.draft.bar_show = canon.split(',').map(|x| x.to_string()).collect();
            }
            Message::CandOpacity(n) => self.draft.cand_opacity = n.clamp(85, 100),
            Message::CandShadow(on) => self.draft.cand_shadow = on,
            Message::ExportDiag => match export_diag() {
                Ok(p) => {
                    if let Some(dir) = p.parent() {
                        let _ = std::process::Command::new("explorer").arg(dir).spawn();
                    }
                    self.note = "诊断包已导出并打开所在目录。".to_string();
                }
                Err(e) => self.note = format!("导出诊断包失败：{}", e),
            },
            Message::OpenDir(kind) => {
                let base = std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("Zime");
                let dir = match kind {
                    "logs" => base.join("logs"),
                    "crashes" => base.join("crashes"),
                    "voice_models" => {
                        if self.models_dir.is_empty() {
                            voice_models_dir()
                        } else {
                            PathBuf::from(&self.models_dir)
                        }
                    }
                    _ => base,
                };
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                self.note = format!("已打开目录：{}", dir.display());
            }
            Message::OpenLexicon => {
                let p = lexicon_path();
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if !p.is_file() {
                    let tpl = "# Zime 语音用户词典：每行「识别结果<TAB>想要的结果」，# 开头为注释\n# 例：沉浸\t陈静\n";
                    let _ = std::fs::write(&p, tpl);
                }
                let _ = std::process::Command::new("explorer").arg(&p).spawn();
                self.note = format!("已打开用户词典：{}", p.display());
            }
            Message::VoiceMode(v) => self.draft.voice_mode = v,
            Message::Provider(v) => self.draft.voice_provider = v,
            Message::VoiceUrl(v) => self.draft.voice_base_url = v,
            Message::VoiceModelName(v) => self.draft.voice_model = v,
            Message::VoiceKeyInput(v) => {
                self.draft.voice_key_input = v;
                if !self.draft.voice_key_input.is_empty() {
                    self.draft.voice_key_clear = false;
                }
            }
            Message::ClearKey => {
                self.draft.voice_key_input.clear();
                self.draft.voice_key_clear = true;
                self.draft.voice_key_set = false;
            }
            Message::CloudAgree(on) => self.draft.cloud_agree = on,
            Message::TestCloud => {
                if self.cloud_test_busy {
                    return Task::none();
                }
                // 先让界面上的云端配置落盘生效，再测
                if self.dirty() {
                    self.apply_draft();
                }
                if self.saved.voice_provider != "openai" || !self.saved.cloud_agree {
                    self.cloud_test = if self.saved.voice_provider != "openai" {
                        "请先把供应商选为「OpenAI 兼容接口」并点「应用」。".to_string()
                    } else {
                        "请先勾选「同意发送音频到云端」并点「应用」。".to_string()
                    };
                    return Task::none();
                }
                self.cloud_test_busy = true;
                self.cloud_test = "正在测试连接…".to_string();
                return Task::perform(
                    async move { server_request("VTESTCLOUD").unwrap_or_default() },
                    |r| Message::CloudTested(format_cloud_test(&r)),
                );
            }
            Message::CloudTested(res) => {
                self.cloud_test_busy = false;
                self.cloud_test = res;
            }
            Message::DownloadTier(name, url) => {
                if self.pack_busy.is_some() {
                    return Task::none();
                }
                if url.is_empty() {
                    self.pack_note = format!(
                        "「{}」没有下载地址：请把下载好的 zip 放到本机，再点「从本地文件安装…」。",
                        name
                    );
                    return Task::none();
                }
                let resp = server_request(&format!("VPACKDOWNLOAD {}", hex_or_dash(&url)))
                    .unwrap_or_default();
                if !resp.trim().starts_with("OK") {
                    if resp.trim() == "ERR busy" {
                        // 服务端已有下载任务在跑（例如设置窗口重开过）：接上它的进度显示，
                        // 不把 busy 当报错甩给用户；轮询发现长期无进展会自动重发接管。
                        self.pack_note.clear();
                        self.pack_busy =
                            Some(format!("已有下载任务在进行，正在接上进度（{}）…", name));
                    } else {
                        self.pack_note = format!("「{}」下载未能开始：{}", name, resp.trim());
                        return Task::none();
                    }
                } else {
                    self.pack_note.clear();
                    self.pack_busy = Some(format!("正在测速并连接下载源（{}）…", name));
                }
                self.pack_url = url;
                self.pack_last_got = u64::MAX;
                self.pack_last_msg.clear();
                self.pack_idle_ticks = 0;
                self.pack_last_tick = None;
                self.pack_dl_active = true;
                return Task::perform(
                    async {
                        std::thread::sleep(std::time::Duration::from_millis(400));
                    },
                    |_| Message::PackPoll,
                );
            }
            Message::SelectModel(kind, id, name) => {
                if self.pack_busy.is_some() {
                    return Task::none();
                }
                let keyname = if kind == "refine" { "voice_refine" } else { "voice_stream" };
                let val = if id.is_empty() { "-".to_string() } else { id.clone() };
                let resp = server_request(&format!("SET {} {}", keyname, val)).unwrap_or_default();
                if resp.trim().starts_with("OK") {
                    self.pack_note = format!("已选用「{}」，下次语音识别生效。", name);
                    self.reload_models();
                } else {
                    self.pack_note = format!("选用「{}」失败：{}", name, resp.trim());
                }
            }
            Message::PackPoll => {
                if !self.pack_dl_active {
                    return Task::none();
                }
                let r = server_request("VPACKSTATUS").unwrap_or_default();
                let t = r.trim().strip_prefix("OK vpackstatus ").unwrap_or("");
                let mut it = t.split_whitespace();
                let code: u32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let got: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let msg = it.next().map(unhex_or_empty).unwrap_or_default();
                match code {
                    1 => {
                        // 下载停滞自愈：连续约 32 秒（80 次 × 400ms）既没有新字节也没有阶段变化，
                        // 说明服务端旧任务可能卡死——重发一次下载，服务端会把无进展的旧任务顶掉。
                        if got == self.pack_last_got && msg == self.pack_last_msg {
                            self.pack_idle_ticks = self.pack_idle_ticks.saturating_add(1);
                        } else {
                            self.pack_last_got = got;
                            self.pack_last_msg = msg.clone();
                            self.pack_idle_ticks = 0;
                        }
                        if self.pack_idle_ticks >= 80 && !self.pack_url.is_empty() {
                            self.pack_idle_ticks = 0;
                            let _ = server_request(&format!(
                                "VPACKDOWNLOAD {}",
                                hex_or_dash(&self.pack_url)
                            ));
                        }
                        // 下载速度：用相邻两次轮询的字节差估算（KB/s），让用户看出确实在动
                        let now_i = std::time::Instant::now();
                        let rate = match self.pack_last_tick {
                            Some((t0, g0)) if got > g0 => {
                                let dt = now_i.duration_since(t0).as_secs_f64();
                                if dt > 0.05 { (got - g0) as f64 / dt } else { 0.0 }
                            }
                            _ => 0.0,
                        };
                        self.pack_last_tick = Some((now_i, got));
                        // 下载中的 msg 非空 = 阶段提示（例如「正在测速选择最快的下载源…」）；
                        // 为空时是已收到字节的下载阶段，显示已下载大小与实时速度
                        self.pack_busy = Some(if msg.trim().is_empty() {
                            if rate > 1024.0 {
                                format!(
                                    "正在下载语音包… {:.1} MB（约 {:.0} KB/s）",
                                    got as f64 / 1048576.0,
                                    rate / 1024.0
                                )
                            } else {
                                format!("正在下载语音包… {:.1} MB", got as f64 / 1048576.0)
                            }
                        } else {
                            msg
                        });
                        return Task::perform(
                            async {
                                std::thread::sleep(std::time::Duration::from_millis(400));
                            },
                            |_| Message::PackPoll,
                        );
                    }
                    2 => {
                        self.pack_dl_active = false;
                        self.pack_busy = None;
                        self.pack_note = format!("语音包下载并安装完成：{}。", msg);
                        self.reload_models();
                    }
                    3 => {
                        self.pack_dl_active = false;
                        self.pack_busy = None;
                        self.pack_note = format!("语音包下载失败：{}", msg);
                    }
                    _ => {
                        self.pack_dl_active = false;
                        self.pack_busy = None;
                        self.pack_note = "语音包下载状态已丢失（服务可能重启过），请重试。".to_string();
                    }
                }
            }
            Message::PickPack => {
                if self.pack_busy.is_some() {
                    return Task::none();
                }
                match pick_zip_file() {
                    Some(path) => {
                        self.pack_busy = Some(format!("正在导入并校验：{}", file_name_of(&path)));
                        self.pack_note.clear();
                        let line = format!("VPACKIMPORT {}", hex_or_dash(&path));
                        return Task::perform(
                            async move { server_request(&line).unwrap_or_default() },
                            |r| Message::PackImported(format_import_result(&r)),
                        );
                    }
                    None => {
                        self.pack_note = "未选择文件。".to_string();
                    }
                }
            }
            Message::PackImported(res) => {
                self.pack_busy = None;
                self.pack_note = res;
                self.reload_models();
            }
            Message::ReloadModels => {
                self.reload_models();
                self.pack_note = "模型列表已刷新。".to_string();
            }
            Message::Learn(on) => self.draft.learn = on,
            Message::ReloadDict => {
                self.reload_dict();
                self.dict_note = "词库信息已刷新。".to_string();
            }
            Message::ToggleDictExpand => {
                self.dict_expand = !self.dict_expand;
            }
            Message::DictQuery(q) => {
                self.dict_query = q;
            }
            Message::DictDelete(word, code) => {
                if self.dict_busy.is_some() {
                    return Task::none();
                }
                self.dict_busy = Some(format!("正在删除「{}」…", word));
                self.dict_note.clear();
                let line = format!("DICTDEL {} {}", hex_or_dash(&word), hex_or_dash(&code));
                let w = word;
                return Task::perform(
                    async move { server_request(&line).unwrap_or_default() },
                    move |r| Message::DictDone(format_dictdel_result(&w, &r)),
                );
            }
            Message::PickImport => {
                if self.dict_busy.is_some() {
                    return Task::none();
                }
                match pick_tsv_file() {
                    Some(path) => {
                        self.dict_busy = Some(format!("正在导入：{}", file_name_of(&path)));
                        self.dict_note.clear();
                        let line = format!("DICTIMPORT {}", hex_or_dash(&path));
                        let name = file_name_of(&path);
                        return Task::perform(
                            async move { server_request(&line).unwrap_or_default() },
                            move |r| Message::DictDone(format_dictimport_result(&name, &r)),
                        );
                    }
                    None => self.dict_note = "未选择导入文件。".to_string(),
                }
            }
            Message::PickExport => {
                if self.dict_busy.is_some() {
                    return Task::none();
                }
                match pick_tsv_save() {
                    Some(path) => {
                        self.dict_busy = Some(format!("正在导出到：{}", file_name_of(&path)));
                        self.dict_note.clear();
                        let line = format!("DICTEXPORT {}", hex_or_dash(&path));
                        let name = file_name_of(&path);
                        return Task::perform(
                            async move { server_request(&line).unwrap_or_default() },
                            move |r| Message::DictDone(format_dictexport_result(&name, &r)),
                        );
                    }
                    None => self.dict_note = "未选择导出位置（已取消）。".to_string(),
                }
            }
            Message::ConfirmClearDict => self.confirm_clear = true,
            Message::CancelClearDict => self.confirm_clear = false,
            Message::ClearDict => {
                if self.dict_busy.is_some() {
                    return Task::none();
                }
                self.confirm_clear = false;
                self.dict_busy = Some("正在清空用户词库…".to_string());
                self.dict_note.clear();
                return Task::perform(
                    async move { server_request("DICTCLEAR").unwrap_or_default() },
                    |r| Message::DictDone(format_dictclear_result(&r)),
                );
            }
            Message::OpenDictDir => {
                let dir = if self.dict.path.is_empty() {
                    user_dir_local()
                } else {
                    PathBuf::from(&self.dict.path)
                };
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                self.dict_note = format!("已打开目录：{}", dir.display());
            }
            Message::DictDone(text) => {
                self.dict_busy = None;
                self.dict_note = text;
                self.reload_dict();
            }
            Message::ReloadZfreq => {
                self.reload_zfreq();
                self.zfreq_note = "学习与词频列表已刷新。".to_string();
            }
            Message::ZfreqDown(word, spelling) => {
                if self.zfreq_busy.is_some() {
                    return Task::none();
                }
                self.zfreq_busy = Some(format!("正在降权「{}」…", word));
                self.zfreq_note.clear();
                let line = format!("ZFREQ DOWN {} {}", hex_or_dash(&word), hex_or_dash(&spelling));
                let w = word;
                return Task::perform(
                    async move { server_request(&line).unwrap_or_default() },
                    move |r| Message::ZfreqDone(format_zfreqdown_result(&w, &r)),
                );
            }
            Message::ZfreqDelete(word, spelling) => {
                if self.zfreq_busy.is_some() {
                    return Task::none();
                }
                self.zfreq_busy = Some(format!("正在删除「{}」…", word));
                self.zfreq_note.clear();
                let line = format!("ZFREQ DEL {} {}", hex_or_dash(&word), hex_or_dash(&spelling));
                let w = word;
                return Task::perform(
                    async move { server_request(&line).unwrap_or_default() },
                    move |r| Message::ZfreqDone(format_zfreqdel_result(&w, &r)),
                );
            }
            Message::ZfreqDecay => {
                if self.zfreq_busy.is_some() {
                    return Task::none();
                }
                self.zfreq_busy = Some("正在衰减词频（次数减半）…".to_string());
                self.zfreq_note.clear();
                return Task::perform(
                    async move { server_request("ZFREQ DECAY").unwrap_or_default() },
                    |r| Message::ZfreqDone(format_zfreqdecay_result(&r)),
                );
            }
            Message::ZfreqClearAsk(kind) => {
                self.zfreq_confirm = Some(kind);
                self.zfreq_note.clear();
            }
            Message::ZfreqClearCancel => {
                self.zfreq_confirm = None;
            }
            Message::ZfreqClear(kind) => {
                if self.zfreq_busy.is_some() {
                    return Task::none();
                }
                self.zfreq_confirm = None;
                self.zfreq_busy = Some(format!("正在清空{}…", zfreq_kind_label(&kind)));
                self.zfreq_note.clear();
                let line = format!("ZFREQ CLEAR {}", kind);
                let k = kind.clone();
                return Task::perform(
                    async move { server_request(&line).unwrap_or_default() },
                    move |r| Message::ZfreqDone(format_zfreqclear_result(&k, &r)),
                );
            }
            Message::ZfreqDone(text) => {
                self.zfreq_busy = None;
                self.zfreq_note = text;
                self.reload_zfreq();
            }
            Message::PhraseCode(v) => {
                self.phrase_code = v;
            }
            Message::PhraseText(v) => {
                self.phrase_text = v;
            }
            Message::PhraseAdd => {
                if self.zfreq_busy.is_some() {
                    return Task::none();
                }
                let code = self.phrase_code.trim().to_string();
                let phrase = self.phrase_text.trim().to_string();
                if code.is_empty() || phrase.is_empty() {
                    self.zfreq_note = "请先填写缩写代码与短语内容。".to_string();
                    return Task::none();
                }
                let editing = self.phrase_edit.clone();
                let is_edit = editing.is_some();
                self.zfreq_busy = Some(if editing.is_some() {
                    format!("正在保存自定义短语「{}」…", code)
                } else {
                    format!("正在添加自定义短语「{}」…", code)
                });
                self.zfreq_note.clear();
                let add_line = format!("ZPHRASE ADD {} {}", hex_or_dash(&code), hex_or_dash(&phrase));
                let del_line = editing
                    .as_ref()
                    .map(|(oc, op)| format!("ZPHRASE DEL {} {}", hex_or_dash(op), hex_or_dash(oc)));
                return Task::perform(
                    async move {
                        // 编辑保存 = 先删原条目（按原正文 + 原代码精确匹配）再加新条目
                        if let Some(dl) = del_line {
                            let _ = server_request(&dl);
                        }
                        server_request(&add_line).unwrap_or_default()
                    },
                    move |r| Message::PhraseDone(format_zphraseadd_result(&code, &phrase, &r, is_edit)),
                );
            }
            Message::PhraseDone(text) => {
                self.zfreq_busy = None;
                self.zfreq_note = text;
                self.reload_zfreq();
                self.reload_phrases();
                // 添加 / 保存成功时清空表单，便于连续录入；失败保留内容方便修改
                if self.zfreq_note.starts_with("已添加") || self.zfreq_note.starts_with("已保存") {
                    self.phrase_code.clear();
                    self.phrase_text.clear();
                    self.phrase_edit = None;
                }
            }
            Message::ReloadPhrases => {
                self.reload_phrases();
            }
            Message::PhraseDelete(code, phrase) => {
                if self.zfreq_busy.is_some() {
                    return Task::none();
                }
                // 正在编辑同一缩写：顺手退出编辑态，避免保存时对已删条目做无效删除
                if let Some((ec, _)) = &self.phrase_edit {
                    if ec.eq_ignore_ascii_case(&code) {
                        self.phrase_edit = None;
                        self.phrase_code.clear();
                        self.phrase_text.clear();
                    }
                }
                self.zfreq_busy = Some(format!("正在删除自定义短语「{}」…", code));
                self.zfreq_note.clear();
                let line = format!("ZPHRASE DEL {} {}", hex_or_dash(&phrase), hex_or_dash(&code));
                let c = code.clone();
                return Task::perform(
                    async move { server_request(&line).unwrap_or_default() },
                    move |r| Message::PhraseDone(format_zphrasedel_result(&c, &r)),
                );
            }
            Message::PhraseEdit(code, phrase) => {
                if self.zfreq_busy.is_some() {
                    return Task::none();
                }
                self.phrase_code = code.clone();
                // 正文里的真实换行在单行输入框里用字面 `\n` 显示（提交时服务端会还原为换行）
                self.phrase_text = phrase.replace('\n', "\\n");
                self.phrase_edit = Some((code, phrase));
                self.zfreq_note =
                    "正在编辑该短语：改好后点「保存修改」（缩写与正文都可改）。".to_string();
            }
            Message::PhraseCancelEdit => {
                self.phrase_edit = None;
                self.phrase_code.clear();
                self.phrase_text.clear();
                self.zfreq_note.clear();
            }
            Message::PhraseNewline => {
                if !self.phrase_text.ends_with("\\n") {
                    self.phrase_text.push_str("\\n");
                }
            }
            Message::CfgIoPath(v) => {
                self.cfg_io_path = v;
            }
            Message::CfgPickImport => {
                match pick_cfg_open() {
                    Some(p) => {
                        self.cfg_io_path = p;
                        self.cfg_io_note.clear();
                    }
                    None => self.cfg_io_note = "未选择配置文件。".to_string(),
                }
            }
            Message::CfgExport => {
                if self.cfg_io_busy.is_some() {
                    return Task::none();
                }
                let path = if self.cfg_io_path.trim().is_empty() {
                    match pick_cfg_save() {
                        Some(p) => {
                            self.cfg_io_path = p.clone();
                            p
                        }
                        None => {
                            self.cfg_io_note = "未选择导出位置。".to_string();
                            return Task::none();
                        }
                    }
                } else {
                    self.cfg_io_path.trim().to_string()
                };
                self.cfg_io_confirm = false;
                self.cfg_io_busy = Some(format!("正在导出配置到 {}…", path));
                self.cfg_io_note.clear();
                let line = format!("CFGEXPORT {}", hex_or_dash(&path));
                let p = path;
                return Task::perform(
                    async move { server_request(&line).unwrap_or_default() },
                    move |r| Message::CfgIoDone(format_cfgexport_result(&p, &r)),
                );
            }
            Message::CfgImportAsk => {
                if self.cfg_io_busy.is_some() {
                    return Task::none();
                }
                if self.cfg_io_path.trim().is_empty() {
                    match pick_cfg_open() {
                        Some(p) => self.cfg_io_path = p,
                        None => {
                            self.cfg_io_note = "未选择配置文件。".to_string();
                            return Task::none();
                        }
                    }
                }
                self.cfg_io_confirm = true;
                self.cfg_io_note.clear();
            }
            Message::CfgImportCancel => {
                self.cfg_io_confirm = false;
            }
            Message::CfgImport => {
                if self.cfg_io_busy.is_some() {
                    return Task::none();
                }
                self.cfg_io_confirm = false;
                let path = self.cfg_io_path.trim().to_string();
                self.cfg_io_busy = Some(format!("正在从 {} 导入配置…", path));
                self.cfg_io_note.clear();
                let line = format!("CFGIMPORT {}", hex_or_dash(&path));
                return Task::perform(
                    async move { server_request(&line).unwrap_or_default() },
                    |r| Message::CfgIoDone(format_cfgimport_result(&r)),
                );
            }
            Message::CfgIoDone(text) => {
                self.cfg_io_busy = None;
                self.cfg_io_note = text;
                // 导入成功：以磁盘实际配置回填草稿，并刷新依赖配置的分区
                if self.cfg_io_note.starts_with("已导入") {
                    let real = Draft::load();
                    self.saved = real.clone();
                    self.draft = real;
                    self.confirm_reset = false;
                    self.reload_zfreq();
                    self.reload_dict();
                    self.reload_ims();
                }
            }
            Message::CheckUpdate => {
                if self.upd.checking || self.upd.installing {
                    return Task::none();
                }
                self.upd.checking = true;
                self.upd.error.clear();
                self.upd.dl_msg.clear();
                return Task::perform(
                    async { server_request("UPDATECHECK").unwrap_or_default() },
                    Message::UpdateChecked,
                );
            }
            Message::UpdateChecked(resp) => {
                self.upd.checking = false;
                self.upd.checked_at = now_local_hm();
                match parse_updatecheck(&resp) {
                    Ok((avail, latest, size, notes)) => {
                        self.upd.checked = true;
                        self.upd.available = avail;
                        self.upd.latest = latest;
                        self.upd.size = size;
                        self.upd.notes = notes;
                        self.upd.error.clear();
                        self.upd.dl_active = false;
                        self.upd.dl_got = 0;
                        self.upd.dl_code = 0;
                        self.upd.dl_msg.clear();
                        self.upd.dl_last_got = u64::MAX;
                        self.upd.dl_last_msg.clear();
                        self.upd.dl_idle_ticks = 0;
                        self.upd.dl_last_tick = None;
                        self.upd.installing = false;
                        self.upd.install_ticks = 0;
                        self.upd.install_done = false;
                        self.upd.install_note.clear();
                    }
                    Err(e) => {
                        self.upd.checked = false;
                        self.upd.available = false;
                        self.upd.error = e;
                    }
                }
            }
            Message::DownloadUpdate => {
                if self.upd.installing {
                    return Task::none();
                }
                // 服务端已有下载任务在跑时返回「更新包正在下载中」：接上已有进度，不报错
                let resp = server_request("UPDATEDOWNLOAD").unwrap_or_default();
                let busy = !resp.trim().starts_with("OK")
                    && update_err_text(&resp).contains("正在下载");
                if !resp.trim().starts_with("OK") && !busy {
                    self.upd.dl_code = 3;
                    self.upd.dl_msg = format!("无法开始下载：{}", update_err_text(&resp));
                    return Task::none();
                }
                self.upd.dl_active = true;
                self.upd.dl_code = 1;
                self.upd.dl_got = 0;
                self.upd.dl_msg = if busy {
                    "已有下载任务在进行，正在接上进度…".to_string()
                } else {
                    "正在测速选择最快的下载源…".to_string()
                };
                self.upd.dl_last_got = u64::MAX;
                self.upd.dl_last_msg.clear();
                self.upd.dl_idle_ticks = 0;
                self.upd.dl_last_tick = None;
                return Task::perform(
                    async {
                        std::thread::sleep(std::time::Duration::from_millis(400));
                    },
                    |_| Message::UpdatePoll,
                );
            }
            Message::UpdatePoll => {
                if !self.upd.dl_active {
                    return Task::none();
                }
                let r = server_request("UPDATESTATUS").unwrap_or_default();
                let t = r.trim().strip_prefix("OK updatestatus ").unwrap_or("");
                let mut it = t.split_whitespace();
                let code: u8 = it.next().and_then(|v| v.parse().ok()).unwrap_or(u8::MAX);
                let got: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let _total: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let _avail = it.next().unwrap_or("0");
                let _latest = it.next().unwrap_or("-");
                let mut msg = unhex_or_empty(it.next().unwrap_or("-"));
                match code {
                    1 => {
                        // 下载停滞自愈：连续约 32 秒（80 次 × 400ms）既没有新字节也没有阶段变化，
                        // 说明服务端旧任务可能卡死——重发一次下载，服务端会把无进展的旧任务顶掉。
                        if got == self.upd.dl_last_got && msg == self.upd.dl_last_msg {
                            self.upd.dl_idle_ticks = self.upd.dl_idle_ticks.saturating_add(1);
                        } else {
                            self.upd.dl_last_got = got;
                            self.upd.dl_last_msg = msg.clone();
                            self.upd.dl_idle_ticks = 0;
                        }
                        if self.upd.dl_idle_ticks >= 80 {
                            self.upd.dl_idle_ticks = 0;
                            let r = server_request("UPDATEDOWNLOAD").unwrap_or_default();
                            if r.trim().starts_with("OK") {
                                self.upd.dl_got = 0;
                                self.upd.dl_last_got = u64::MAX;
                                self.upd.dl_last_msg.clear();
                                self.upd.dl_last_tick = None;
                                msg = "下载长时间没有进展，已自动重新开始（重新选择最快下载源）…".to_string();
                            }
                        }
                        let now_i = std::time::Instant::now();
                        let rate = match self.upd.dl_last_tick {
                            Some((t0, g0)) if got > g0 => {
                                let dt = now_i.duration_since(t0).as_secs_f64();
                                if dt > 0.05 { (got - g0) as f64 / dt } else { 0.0 }
                            }
                            _ => 0.0,
                        };
                        self.upd.dl_last_tick = Some((now_i, got));
                        self.upd.dl_got = got;
                        self.upd.dl_msg = if msg.trim().is_empty() {
                            if rate > 1024.0 {
                                format!(
                                    "正在下载更新包… {:.1} MB（约 {:.0} KB/s）",
                                    got as f64 / 1048576.0,
                                    rate / 1024.0
                                )
                            } else {
                                format!("正在下载更新包… {:.1} MB", got as f64 / 1048576.0)
                            }
                        } else {
                            msg
                        };
                        return Task::perform(
                            async {
                                std::thread::sleep(std::time::Duration::from_millis(400));
                            },
                            |_| Message::UpdatePoll,
                        );
                    }
                    2 => {
                        self.upd.dl_active = false;
                        self.upd.dl_code = 2;
                        self.upd.dl_got = got;
                        self.upd.dl_msg = msg;
                    }
                    3 => {
                        self.upd.dl_active = false;
                        self.upd.dl_code = 3;
                        self.upd.dl_msg = if msg.is_empty() { "下载失败".to_string() } else { msg };
                    }
                    _ => {
                        self.upd.dl_active = false;
                        self.upd.dl_code = 3;
                        self.upd.dl_msg = "下载状态丢失（服务可能重启过），请重新点「下载更新」".to_string();
                    }
                }
            }
            Message::InstallUpdate => {
                if self.upd.installing || self.upd.dl_code != 2 {
                    return Task::none();
                }
                let resp = server_request("UPDATEINSTALL").unwrap_or_default();
                if resp.trim().starts_with("OK updateinstall started") {
                    self.upd.installing = true;
                    self.upd.install_ticks = 0;
                    self.upd.install_done = false;
                    self.upd.install_note =
                        "正在启动安装程序…如弹出「用户账户控制」请点「是」。".to_string();
                    return Task::perform(
                        async {
                            std::thread::sleep(std::time::Duration::from_millis(1200));
                        },
                        |_| Message::UpdateInstallPoll,
                    );
                }
                self.upd.install_note = format!("无法开始安装：{}", update_err_text(&resp));
            }
            Message::UpdateInstallPoll => {
                if !self.upd.installing {
                    return Task::none();
                }
                self.upd.install_ticks += 1;
                // 安装过程中服务会被停掉再以新版重启；能连上且版本号已是新版即算装完
                let hello = server_request("HELLO 5").unwrap_or_default();
                if !self.upd.latest.is_empty() && hello.contains(&format!("-{}", self.upd.latest)) {
                    self.upd.installing = false;
                    self.upd.install_done = true;
                    self.upd.install_note = format!(
                        "已更新到 V{}，后台服务已重启为新版。可点「重新打开设置」查看新版界面。",
                        self.upd.latest
                    );
                    return Task::none();
                }
                if self.upd.install_ticks >= 225 {
                    self.upd.installing = false;
                    self.upd.install_note =
                        "等待安装完成超时（约 3 分钟）。请确认没有取消管理员授权，或稍后重新打开设置查看版本。".to_string();
                    return Task::none();
                }
                return Task::perform(
                    async {
                        std::thread::sleep(std::time::Duration::from_millis(800));
                    },
                    |_| Message::UpdateInstallPoll,
                );
            }
            Message::ReopenSettings => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).spawn();
                }
                std::process::exit(0);
            }
            Message::WelcomeNext => {
                if self.welcome_step < 2 {
                    self.welcome_step += 1;
                }
            }
            Message::WelcomePrev => {
                self.welcome_step = self.welcome_step.saturating_sub(1);
            }
            Message::WelcomeSkip => {
                self.show_welcome = false;
                let mut cfg = load_config();
                cfg.set("welcome", "1");
                let _ = save_config(&cfg);
                ui_state_set("seen_version", zime_reg::VERSION);
            }
            Message::DismissWelcome => {
                self.show_welcome = false;
                let mut cfg = load_config();
                cfg.set("welcome", "1");
                let _ = save_config(&cfg);
                // 首启欢迎已看：同步记下当前版本，避免下次打开又弹更新说明
                ui_state_set("seen_version", zime_reg::VERSION);
            }
            Message::DismissUpdateNotes => {
                self.show_update_notes = false;
                ui_state_set("seen_version", zime_reg::VERSION);
            }
            Message::ResetDefaults => {
                if !self.confirm_reset {
                    // 第一次点击只进入确认态：再点一次才真正重置，做别的操作会自动撤回
                    self.confirm_reset = true;
                    self.note = "再点一次「确认恢复默认」才会重置全部设置。".to_string();
                } else {
                    self.confirm_reset = false;
                    self.recording = None;
                    self.im_recording = None;
                    self.draft = Draft::defaults();
                    self.note = "已重置为默认（点「应用」生效）。".to_string();
                }
            }
            Message::CancelReset => {
                self.confirm_reset = false;
                self.note.clear();
            }
            Message::SysThemeChanged => {
                let now = zime_reg::system_prefers_dark();
                if now != self.sys_dark {
                    self.sys_dark = now;
                }
                self.sync_titlebar();
            }
            Message::ColorEdit(k) => {
                if self.color_edit == Some(k) {
                    self.color_edit = None;
                } else {
                    self.color_edit = Some(k);
                    let cur = match k {
                        0 => &self.draft.cand_bg,
                        1 => &self.draft.cand_text,
                        2 => &self.draft.cand_hl,
                        3 => &self.draft.sel_bg,
                        _ => &self.draft.sel_line,
                    };
                    self.color_edit_text = if cur.eq_ignore_ascii_case("auto") {
                        default_hex(k).to_string()
                    } else {
                        cur.clone()
                    };
                    self.color_edit_err.clear();
                }
            }
            Message::ColorEditInput(v) => {
                self.color_edit_text = v;
                self.color_edit_err.clear();
            }
            Message::ColorApply => {
                if let Some(k) = self.color_edit {
                    let raw = self.color_edit_text.trim().to_string();
                    if parse_hex_color(&raw).is_none() {
                        self.color_edit_err = "格式应为 #RRGGBB（如 #1F2328）".to_string();
                    } else {
                        let norm = format!("#{}", raw.trim_start_matches('#').to_ascii_uppercase());
                        match k {
                            0 => self.draft.cand_bg = norm,
                            1 => self.draft.cand_text = norm,
                            2 => self.draft.cand_hl = norm,
                            3 => self.draft.sel_bg = norm,
                            _ => self.draft.sel_line = norm,
                        }
                        self.color_edit = None;
                        self.color_edit_err.clear();
                    }
                }
            }
            Message::ColorEditCancel => {
                self.color_edit = None;
                self.color_edit_err.clear();
            }
            Message::HotToggle(idx, on) => {
                if idx < HOT_N {
                    self.draft.hot_on[idx] = on;
                    self.refresh_hot_conflicts();
                }
            }
            Message::HotRecord(idx) => {
                if idx < HOT_N {
                    self.im_recording = None;
                    self.recording = Some(idx);
                }
            }
            Message::CancelRecord => {
                self.recording = None;
                self.im_recording = None;
            }
            Message::KeyCaptured(key, mods) => {
                if self.recording.is_none() && self.im_recording.is_none() {
                    return Task::none();
                }
                if key == Key::Named(Named::Escape) {
                    self.recording = None;
                    self.im_recording = None;
                    return Task::none();
                }
                if let Some(spec) = key_to_spec(&key, mods) {
                    if let Some(im) = self.im_recording.clone() {
                        // 输入法切换热键：先查内部重键，再探测系统/第三方占用，冲突时放弃本次录制
                        if let Some(who) = self.im_hot_conflict(&spec, &im) {
                            self.im_note = format!("该快捷键已被「{}」占用，请换一组。", who);
                        } else if Self::hot_probe(&spec) == 1 {
                            self.im_note = format!(
                                "快捷键 {} 已被其他程序占用，请换一组。",
                                pretty_hot(&spec)
                            );
                        } else {
                            self.draft.im_hot.retain(|(s, _)| !s.eq_ignore_ascii_case(&im));
                            self.draft.im_hot.push((im, spec));
                            self.im_note =
                                "快捷键已暂存，点「应用」或「确定」后生效。".to_string();
                        }
                        self.im_recording = None;
                        return Task::none();
                    }
                    if let Some(which) = self.recording {
                        if which < HOT_N {
                            if let Some(who) = self.hot_draft_conflict(&spec, Some(which)) {
                                self.hot_note = format!(
                                    "组合 {} 已被「{}」占用，请换一组；已保留原键位。",
                                    pretty_hot(&spec),
                                    who
                                );
                            } else if Self::hot_probe(&spec) == 1 {
                                self.hot_note = format!(
                                    "组合 {} 已被其他程序占用，请换一组；已保留原键位。",
                                    pretty_hot(&spec)
                                );
                            } else {
                                self.draft.hot_key[which] = spec;
                                self.hot_note.clear();
                            }
                        }
                        self.recording = None;
                        self.refresh_hot_conflicts();
                    }
                }
            }
            Message::ImUp(i) => {
                if i > 0 && i < self.ims.len() {
                    self.ims.swap(i - 1, i);
                    self.im_note.clear();
                    self.im_del_confirm = None;
                }
            }
            Message::ImDown(i) => {
                if i + 1 < self.ims.len() {
                    self.ims.swap(i, i + 1);
                    self.im_note.clear();
                    self.im_del_confirm = None;
                }
            }
            Message::ImDefault(spec) => {
                for r in &mut self.ims {
                    r.default = r.spec.eq_ignore_ascii_case(&spec);
                }
                self.im_del_confirm = None;
                self.im_note = "已设为默认（点「应用」或「确定」后写入系统）。".to_string();
            }
            Message::ImRecord(spec) => {
                self.recording = None;
                self.im_recording = Some(spec);
                self.im_del_confirm = None;
                self.im_note.clear();
            }
            Message::ImClearHot(spec) => {
                self.draft.im_hot.retain(|(s, _)| !s.eq_ignore_ascii_case(&spec));
                self.im_recording = None;
                self.im_note = "已清除该输入法的快捷键（点「应用」或「确定」后生效）。".to_string();
            }
            Message::ImDeleteAsk(spec) => {
                self.im_recording = None;
                self.recording = None;
                let row = self
                    .ims
                    .iter()
                    .find(|r| r.spec.eq_ignore_ascii_case(&spec));
                match row {
                    Some(r) if r.me => {
                        self.im_del_confirm = None;
                        self.im_note = "Zime 输入法自身不能在这里删除。".to_string();
                    }
                    _ if self.ims.len() <= 1 => {
                        self.im_del_confirm = None;
                        self.im_note = "至少需要保留一款输入法。".to_string();
                    }
                    Some(_) => {
                        self.im_del_confirm = Some(spec);
                        self.im_note.clear();
                    }
                    None => self.im_del_confirm = None,
                }
            }
            Message::ImDeleteCancel => {
                self.im_del_confirm = None;
            }
            Message::ImDelete(spec) => {
                let before = self.ims.len();
                self.ims.retain(|r| !r.spec.eq_ignore_ascii_case(&spec));
                self.im_del_confirm = None;
                self.im_recording = None;
                if self.ims.len() < before {
                    // 同时清掉挂在它上面的切换快捷键（随「应用」一并落盘）
                    self.draft.im_hot.retain(|(s, _)| !s.eq_ignore_ascii_case(&spec));
                    self.im_note =
                        "已标记删除，点「应用」或「确定」后从系统移除。".to_string();
                }
            }
            Message::ImSwitch(spec) => {
                // 切换要注入 Win+空格并逐步回读（最长约 2 秒），放后台线程等结果，
                // 绝不阻塞 UI 线程：窗口消息循环卡住时，注入的按键会排队到请求返回后才处理。
                self.im_note = "正在切换…".to_string();
                let s = spec.clone();
                return Task::perform(
                    async move { server_request(&format!("IMSWITCH {}", hex_or_dash(&s))) },
                    move |r| Message::ImSwitched(spec.clone(), r),
                );
            }
            Message::ImSwitched(spec, resp) => match resp {
                Some(r) if r.starts_with("OK") => {
                    let name = self
                        .ims
                        .iter()
                        .find(|r| r.spec.eq_ignore_ascii_case(&spec))
                        .map(|r| r.name.clone())
                        .unwrap_or_default();
                    for r in &mut self.ims {
                        r.active = r.spec.eq_ignore_ascii_case(&spec);
                    }
                    for r in &mut self.saved_ims {
                        r.active = r.spec.eq_ignore_ascii_case(&spec);
                    }
                    self.im_note = format!("已切换到「{}」。", name);
                }
                Some(r) => self.im_note = format!("切换失败：{}", resp_reason(&r)),
                None => self.im_note = "切换失败：服务未响应".to_string(),
            },
            Message::ImRestoreAsk(spec) => {
                self.im_recording = None;
                self.recording = None;
                self.im_del_confirm = None;
                self.im_restore_confirm = Some(spec);
                self.im_note.clear();
            }
            Message::ImRestoreCancel => {
                self.im_restore_confirm = None;
            }
            Message::ImRestore(spec) => {
                self.im_restore_confirm = None;
                self.im_note = "正在恢复输入法…".to_string();
                let s = spec.clone();
                return Task::perform(
                    async move { server_request(&format!("IMRESTORE {}", hex_or_dash(&s))) },
                    move |r| Message::ImRestored(spec.clone(), r),
                );
            }
            Message::ImRestored(spec, resp) => {
                let name = self
                    .removed_ims
                    .iter()
                    .find(|r| r.spec.eq_ignore_ascii_case(&spec))
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
                match resp {
                    Some(r) if r.starts_with("OK") => {
                        self.im_note = format!(
                            "已恢复输入法「{}」到系统列表。",
                            if name.is_empty() { spec.as_str() } else { name.as_str() }
                        );
                    }
                    Some(r) => self.im_note = format!("恢复失败：{}", resp_reason(&r)),
                    None => self.im_note = "恢复失败：服务未响应".to_string(),
                }
                self.reload_ims();
            }
            Message::ReloadIms => {
                self.im_note.clear();
                self.im_del_confirm = None;
                self.im_restore_confirm = None;
                self.reload_ims();
            }
            Message::Apply => {
                self.recording = None;
                self.im_recording = None;
                let _ = self.apply_draft();
            }
            Message::Ok => {
                self.recording = None;
                self.im_recording = None;
                let _ = self.apply_draft();
                self.save_window_state();
                std::process::exit(0);
            }
            Message::Cancel => return self.request_exit(),
            Message::CloseRequested => return self.request_exit(),
            Message::CloseConfirmSave => {
                let ok = self.apply_draft();
                self.close_confirm = false;
                if ok {
                    self.save_window_state();
                    std::process::exit(0);
                }
            }
            Message::CloseConfirmDiscard => {
                self.close_confirm = false;
                self.save_window_state();
                std::process::exit(0);
            }
            Message::CloseConfirmCancel => {
                self.close_confirm = false;
            }
            Message::WindowMoved(p) => {
                if p.x.is_finite() && p.y.is_finite() {
                    self.win_pos = Some(p);
                    self.win_state_dirty = true;
                    return self.schedule_window_persist();
                }
            }
            Message::WindowResized(s) => {
                // 最小化时 Windows 会把窗口缩成 0×0 / 极小值，不当作用户调整后的尺寸
                if s.width >= 300.0 && s.height >= 300.0 {
                    self.win_size = Some(s);
                    self.win_state_dirty = true;
                    return self.schedule_window_persist();
                }
            }
            Message::PersistWindow(g) => {
                if g != self.win_gen {
                    let g2 = self.win_gen;
                    return Task::perform(
                        async {
                            std::thread::sleep(std::time::Duration::from_millis(600));
                        },
                        move |_| Message::PersistWindow(g2),
                    );
                }
                self.win_timer_pending = false;
                self.save_window_state();
            }
            Message::CardReset(card) => self.reset_card(card),
        }
        Task::none()
    }

    /// 窗口拖动 / 缩放去抖：同时只挂一个 600ms 的定时任务，等最后一次事件后落盘。
    fn schedule_window_persist(&mut self) -> Task<Message> {
        self.win_gen += 1;
        if self.win_timer_pending {
            return Task::none();
        }
        self.win_timer_pending = true;
        let g = self.win_gen;
        Task::perform(
            async {
                std::thread::sleep(std::time::Duration::from_millis(600));
            },
            move |_| Message::PersistWindow(g),
        )
    }

    fn view(&self) -> Element<'_, Message> {
        let u = Ui::of(self.dark());
        if self.standalone_dict {
            return self.view_dict_standalone(u);
        }

        // 顶栏：标题 + 副标题 + 服务状态
        // 服务未运行时状态本身是可点击按钮：点击即在后台拉起 zime-server.exe 并轮询到就绪。
        let dot = text("●").size(12).color(if self.service_ok { u.ok } else { u.warn });
        let status: Element<'_, Message> = if self.service_ok {
            row![dot, text("服务运行中").size(12).color(u.muted)]
                .spacing(4)
                .align_y(iced::Alignment::Center)
                .into()
        } else if self.starting_service {
            row![dot, text("正在启动服务…").size(12).color(u.muted)]
                .spacing(4)
                .align_y(iced::Alignment::Center)
                .into()
        } else {
            button(
                row![dot, text("服务未运行 · 点击启动").size(12).color(u.accent)]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
            )
            .padding([5, 12])
            .style(secondary_button)
            .on_press(Message::StartService)
            .into()
        };
        let header = container(
            row![
                column![
                    text("Zime 输入法").size(20).color(u.txt),
                    text(format!("{} · 全拼 / 双拼 · 纯 Rust 实现 · GPLv3", zime_reg::version_tag()))
                        .size(12)
                        .color(u.muted),
                ]
                .spacing(2),
                Space::new().width(Length::Fill),
                status,
            ]
            .align_y(iced::Alignment::Center),
        )
        .padding([16, 24])
        .width(Length::Fill);

        // 标签栏：底部留 10px 呼吸区，选中胶囊不再压在下面的分隔线上
        let mut tabs = row![].spacing(6);
        for (tab, title) in TABS {
            tabs = tabs.push(self.tab_button(tab, title));
        }
        let tabbar = container(
            row![tabs, Space::new().width(Length::Fill)]
                .align_y(iced::Alignment::Center)
                .width(Length::Fill),
        )
        .padding(iced::Padding { top: 0.0, right: 24.0, bottom: 10.0, left: 24.0 })
        .width(Length::Fill);
        let hairline = container(Space::new().height(1)).width(Length::Fill).style(move |_: &Theme| {
            container::Style {
                background: Some(Background::Color(u.border)),
                ..Default::default()
            }
        });

        // 当前标签页内容：每个标签页用独立的滚动 id，切过去时从顶部开始
        let body_id = match self.tab {
            Tab::General => "body-general",
            Tab::Appearance => "body-appearance",
            Tab::Shortcuts => "body-shortcuts",
            Tab::InputMethods => "body-im",
            Tab::Voice => "body-voice",
            Tab::Dict => "body-dict",
            Tab::Backup => "body-backup",
            Tab::Update => "body-update",
            Tab::About => "body-about",
        };
        // 外观页把「实时预览」钉在滚动区上方：滚到下面的字号 / 颜色选项时也能看到效果
        let body: Element<'_, Message> = if self.tab == Tab::Appearance {
            column![
                container(self.cand_preview(u))
                    .padding(iced::Padding { top: 0.0, right: 0.0, bottom: 12.0, left: 0.0 })
                    .width(Length::Fill),
                scrollable(column(self.tab_body(u)).spacing(14)).style(scrollable_style)
                    .id(body_id)
                    .height(Length::Fill),
            ]
            .into()
        } else {
            scrollable(column(self.tab_body(u)).spacing(14)).style(scrollable_style)
                .id(body_id)
                .height(Length::Fill)
                .into()
        };
        let content = container(body).padding([16, 24]).height(Length::Fill);

        // 页脚：左侧状态提示；右侧「恢复默认」为弱化的文字按钮，取消 / 应用 / 确定
        // 三键统一高度、圆角与字号——确定是品牌蓝主按钮，其余为同款描边次按钮（不可用时置灰）
        let dirty = self.dirty();
        // 「恢复默认」两段式确认：第一次点只变成「确认恢复默认 + 算了」，再点一次才真正重置
        let reset_ctl: Element<'_, Message> = if self.confirm_reset {
            row![
                button(text("确认恢复默认").size(13))
                    .padding([7, 12])
                    .style(danger_button)
                    .on_press(Message::ResetDefaults),
                button(text("算了").size(13))
                    .padding([7, 12])
                    .style(ghost_button)
                    .on_press(Message::CancelReset),
            ]
            .spacing(2)
            .into()
        } else {
            button(text("恢复默认").size(13))
                .padding([7, 12])
                .style(ghost_button)
                .on_press(Message::ResetDefaults)
                .into()
        };
        let footer = container(
            row![
                text(if self.note.is_empty() {
                    String::new()
                } else {
                    clip_note(&self.note, 26).to_string()
                })
                .size(12)
                .color(u.muted),
                Space::new().width(Length::Fill),
                reset_ctl,
                Space::new().width(4),
                button(text("取消").size(13))
                    .padding([7, 18])
                    .style(secondary_button)
                    .on_press(Message::Cancel),
                button(text("应用").size(13))
                    .padding([7, 18])
                    .style(secondary_button)
                    .on_press_maybe(if dirty { Some(Message::Apply) } else { None }),
                button(text("确定").size(13))
                    .padding([7, 22])
                    .style(primary_button)
                    .on_press(Message::Ok),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        )
        .padding([10, 24])
        .width(Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(u.footer_bg)),
            border: Border { color: u.footer_border, width: 1.0, radius: 0.0.into() },
            ..Default::default()
        });

        let base = container(column![header, tabbar, hairline, content, footer])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(u.bg)),
                ..Default::default()
            });
        if !self.close_confirm {
            return base.into();
        }
        // 未保存改动的关闭确认：半透明遮罩 + 居中确认卡，阻断下层交互（update 里另有模态守卫）
        let dialog = container(
            column![
                text("有未保存的改动").size(16).color(u.txt),
                text("关闭窗口前，要把刚才的改动写入配置吗？").size(13).color(u.muted),
                row![
                    Space::new().width(Length::Fill),
                    button(text("返回继续编辑").size(12))
                        .padding([6, 14])
                        .style(secondary_button)
                        .on_press(Message::CloseConfirmCancel),
                    button(text("不保存，直接关闭").size(12))
                        .padding([6, 14])
                        .style(danger_button)
                        .on_press(Message::CloseConfirmDiscard),
                    button(text("保存并关闭").size(12))
                        .padding([6, 16])
                        .style(primary_button)
                        .on_press(Message::CloseConfirmSave),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            ]
            .spacing(14)
            .width(Length::Fixed(380.0)),
        )
        .padding([20, 22])
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(u.card)),
            border: Border { color: u.border, width: 1.0, radius: 12.0.into() },
            ..Default::default()
        });
        let overlay = container(dialog)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.42))),
                ..Default::default()
            });
        Stack::new()
            .push(base)
            .push(overlay)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 一个标签按钮：选中态＝品牌蓝胶囊白字，未选中＝透明 + 悬停浅底。
    fn tab_button(&self, tab: Tab, title: &'static str) -> Element<'_, Message> {
        let active = self.tab == tab;
        button(text(title.to_string()).size(14))
            .padding([7, 18])
            .style(move |t: &Theme, status| option_style(t, status, active))
            .on_press(Message::Tab(tab))
            .into()
    }

    fn tab_body(&self, u: Ui) -> Vec<Element<'_, Message>> {
        let mut items: Vec<Element<'_, Message>> = Vec::new();
        match self.tab {
            Tab::General => {
                if self.show_welcome {
                    items.push(self.view_welcome(u));
                }
                if self.show_update_notes {
                    items.push(self.view_update_notes(u));
                }
                items.push(self.view_status_bar(u));
                items.push(self.view_schema(u));
                items.push(self.view_fuzzy(u));
                items.push(self.view_symbols(u));
                items.push(self.view_input_assist(u));
            }
            Tab::Appearance => {
                items.push(self.view_appearance(u));
                items.push(self.view_candidates(u));
            }
            Tab::Shortcuts => {
                items.push(self.view_shortcuts(u));
                items.push(self.view_keys_help(u));
            }
            Tab::InputMethods => {
                items.push(self.view_input_methods(u));
            }
            Tab::Voice => {
                items.push(self.view_voice_models(u));
                items.push(self.view_voice_cloud(u));
            }
            Tab::Dict => {
                items.push(self.view_dict_overview(u));
                items.push(self.view_dict_phrases(u));
            }
            Tab::Backup => {
                items.push(self.view_config_io(u));
                items.push(self.view_dict_backup(u));
            }
            Tab::Update => {
                items.push(self.view_update(u));
            }
            Tab::About => {
                items.push(self.view_about(u));
                items.push(self.view_diag(u));
            }
        }
        items
    }

    /// 常用标签页 · 配置导入 / 导出（T9）。
    fn view_config_io(&self, u: Ui) -> Element<'_, Message> {
        let busy = self.cfg_io_busy.is_some();
        let mut col = column![
            section_title("完整备份（设置 + 词库）", u),
            text("一键打包导出当前设置、我的词、自定义短语与学习词库（不含语音密钥与输入原文），用于整机备份或换机迁移；导入前自动备份旧文件为 .bak，失败自动回滚并保留本机语音密钥。外观、主题等立即生效；输入方案、模糊音与学习开关需重启服务后完全生效。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(8);
        col = col.push(
            row![
                text_input("例如 C:\\Users\\你\\zime-config.ini", &self.cfg_io_path)
                    .on_input(Message::CfgIoPath)
                    .padding([7, 10])
                    .size(13)
                    .style(text_input_style)
                    .width(Length::Fill),
                button(text("浏览…").size(12))
                    .padding([6, 12])
                    .style(secondary_button)
                    .on_press(Message::CfgPickImport),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
        col = col.push(
            row![
                button(text(if busy { "处理中…" } else { "导出完整备份…" }).size(12))
                    .padding([6, 14])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::CfgExport) }),
                button(text("导入完整备份…").size(12))
                    .padding([6, 14])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::CfgImportAsk) }),
            ]
            .spacing(8),
        );
        if self.cfg_io_confirm {
            col = col.push(
                row![
                    text("导入会用该文件覆盖当前配置（旧配置自动备份为 config.ini.bak），确定继续？")
                        .size(12)
                        .color(u.warn),
                    Space::new().width(Length::Fill),
                    button(text("确认导入").size(12))
                        .padding([5, 12])
                        .style(danger_button)
                        .on_press_maybe(if busy { None } else { Some(Message::CfgImport) }),
                    button(text("取消").size(12))
                        .padding([5, 12])
                        .style(secondary_button)
                        .on_press(Message::CfgImportCancel),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        if let Some(b) = &self.cfg_io_busy {
            col = col.push(text(b.clone()).size(12).color(u.warn));
        }
        if !self.cfg_io_note.is_empty() {
            col = col.push(text(self.cfg_io_note.clone()).size(12).color(u.txt));
        }
        card(col.into(), u)
    }

    /// 备份标签页 · 我的词 TSV 独立导入导出（统一收归到备份页）。
    fn view_dict_backup(&self, u: Ui) -> Element<'_, Message> {
        let busy = self.dict_busy.is_some();
        let mut col = column![
            section_title("我的词独立备份（TSV）", u),
            text("只备份或迁移「我的词」词条时使用：导出的 TSV 包含全部用户词（词 + 编码 + 次数），可导入到另一台电脑或在重装后恢复。导入按「词 + 编码」合并，重复导入不会叠加次数；如需连同设置一起迁移，请使用上方「完整备份」。")
                .size(12)
                .color(u.muted),
            row![
                button(text("导入词库 TSV…").size(12))
                    .padding([6, 14])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::PickImport) }),
                button(text("导出词库 TSV…").size(12))
                    .padding([6, 14])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::PickExport) }),
                button(text("打开词库目录").size(12))
                    .padding([6, 14])
                    .style(secondary_button)
                    .on_press(Message::OpenDictDir),
            ]
            .spacing(8),
        ]
        .spacing(8);
        if let Some(b) = &self.dict_busy {
            col = col.push(text(b.clone()).size(12).color(u.warn));
        }
        if !self.dict_note.is_empty() {
            col = col.push(text(self.dict_note.clone()).size(12).color(u.txt));
        }
        card(col.into(), u)
    }

    /// 首启三步向导：输入习惯 / 输入辅助 / 开始使用；可跳过，完成或跳过都写 welcome=1。
    fn view_welcome(&self, u: Ui) -> Element<'_, Message> {
        let step = self.welcome_step.min(2);
        let mut col = column![
            row![
                text("欢迎使用 Zime 输入法").size(16).color(u.txt),
                Space::new().width(Length::Fill),
                text(format!("步骤 {}/3", step + 1)).size(12).color(u.muted),
            ]
            .align_y(iced::Alignment::Center),
        ]
        .spacing(8);
        match step {
            0 => {
                col = col.push(text("第 1 步 · 快速了解").size(13).color(u.txt));
                for t in [
                    "按 Shift 切换中 / 英文；空格或回车选第一候选，数字键选候选，↑↓ / 滚轮 / - = 翻页，Esc 取消。",
                    "候选栏右下角显示页码（末页标「末页」）；上屏后立刻按 Backspace 可回退重开刚上屏的词。",
                    "所有词库与设置都保存在本机，不联网、不上传输入原文。",
                ] {
                    col = col.push(text(format!("• {}", t)).size(12).color(u.muted));
                }
            }
            1 => {
                col = col.push(text("第 2 步 · 输入辅助").size(13).color(u.txt));
                col = col.push(
                    checkbox(self.draft.predict)
                        .label("上下文预测与短句补全（输入拼音时把前文预测词/短语排到候选栏前面）")
                        .style(checkbox_style)
                        .on_toggle(Message::Predict),
                );
                col = col.push(
                    checkbox(self.draft.undo_backspace)
                        .label("上屏后按 Backspace 回退重开候选（词/短语级纠错）")
                        .style(checkbox_style)
                        .on_toggle(Message::UndoBackspace),
                );
                col = col.push(text("默认：上下文预测关闭、上屏回退开启；之后可在「常用 → 输入辅助」随时修改。").size(12).color(u.muted));
            }
            _ => {
                col = col.push(text("第 3 步 · 开始使用").size(13).color(u.txt));
                for t in [
                    "「备份」页可统一做设置 + 词库的完整备份/恢复，以及我的词 TSV 导入导出。",
                    "「外观」页顶部有实时候选窗预览，调字号/主题/颜色立即看到效果。",
                    "「词库」页可管理我的词、自定义短语和学习数据。",
                ] {
                    col = col.push(text(format!("• {}", t)).size(12).color(u.muted));
                }
            }
        }
        let mut nav = row![
            button(text("跳过").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press(Message::WelcomeSkip),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if step > 0 {
            nav = nav.push(
                button(text("上一步").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press(Message::WelcomePrev),
            );
        }
        nav = nav.push(Space::new().width(Length::Fill));
        if step < 2 {
            nav = nav.push(
                button(text("下一步").size(12))
                    .padding([5, 16])
                    .style(primary_button)
                    .on_press(Message::WelcomeNext),
            );
        } else {
            nav = nav.push(
                button(text("完成，开始使用").size(12))
                    .padding([5, 16])
                    .style(primary_button)
                    .on_press(Message::DismissWelcome),
            );
        }
        col = col.push(nav);
        container(col)
            .padding(16)
            .width(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(u.card)),
                border: Border { color: u.accent, width: 1.5, radius: 12.0.into() },
                ..Default::default()
            })
            .into()
    }

    /// 升级后首次打开：本次更新说明卡片（点「知道了」记下已读版本，不再重复显示）。
    fn view_update_notes(&self, u: Ui) -> Element<'_, Message> {
        let mut col = column![
            text(format!("已更新到 {} · 本次更新", zime_reg::version_tag())).size(16).color(u.txt)
        ]
        .spacing(6);
        for t in UPDATE_HIGHLIGHTS {
            col = col.push(text(format!("• {}", t)).size(12).color(u.muted));
        }
        col = col.push(row![
            Space::new().width(Length::Fill),
            button(text("知道了").size(12))
                .padding([5, 16])
                .style(primary_button)
                .on_press(Message::DismissUpdateNotes),
        ]);
        container(col)
            .padding(16)
            .width(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(u.card)),
                border: Border { color: u.accent, width: 1.5, radius: 12.0.into() },
                ..Default::default()
            })
            .into()
    }

    /// 语音标签页 · 卡片一：可下载语音包（单档 X-ASR）、已装模型列表、导入、打开目录、用户词典。
    fn view_voice_models(&self, u: Ui) -> Element<'_, Message> {
        let mut col = column![section_title("语音模型", u)].spacing(8);
        col = col.push(
            text("按住说话（默认 Ctrl+Alt+V，需先在「快捷键」里开启）使用本地离线识别：模型边说边出草稿，松手即定稿。模型体积较大、不随安装包分发，点「下载」即可安装（单档 X-ASR 流式高精模型，自带标点与中英混说）。")
                .size(12)
                .color(u.muted),
        );
        let busy = self.pack_busy.is_some();
        // 首次打开/服务刚拉起时先显示占位提示，不再是一片空白让人以为没有下载选项
        if !self.voice_loaded {
            col = col.push(text("正在读取模型列表…").size(12).color(u.muted));
        } else if self.tiers.is_empty() {
            col = col.push(
                text("暂时没有可下载的语音包（后台服务未就绪或清单为空）；可点「刷新列表」重试。")
                    .size(12)
                    .color(u.muted),
            );
        }
        // 可下载档位卡片：下载 / 选用 / 使用中
        for t in &self.tiers {
            let installed = self.models.iter().find(|m| m.id == t.id && m.ok);
            let in_use = installed.map(|m| m.active > 0).unwrap_or(false);
            let (kind_txt, kind_col) = match t.kind.as_str() {
                "streaming" => ("流式", u.accent),
                _ => ("精修", Color::from_rgb8(0x0E, 0x9F, 0x6E)),
            };
            let target = if installed.is_some() { "已安装".to_string() } else { format!("约 {}", human_bytes(t.bytes)) };
            let sub = format!("{} · {}", t.desc, target);
            let action: Element<'_, Message> = if installed.is_none() {
                button(text(format!("下载（{}）", human_bytes(t.bytes))).size(12))
                    .padding([5, 12])
                    .style(primary_button)
                    .on_press_maybe(if busy {
                        None
                    } else {
                        Some(Message::DownloadTier(t.name.clone(), t.url.clone()))
                    })
                    .into()
            } else if !in_use {
                button(text("选用").size(12))
                    .padding([5, 12])
                    .style(primary_button)
                    .on_press_maybe(if busy {
                        None
                    } else {
                        Some(Message::SelectModel(t.kind.clone(), t.id.clone(), t.name.clone()))
                    })
                    .into()
            } else {
                container(text("使用中").size(12).color(u.ok)).padding([5, 4]).into()
            };
            let line = row![
                container(text(kind_txt).size(12).color(Color::WHITE)).padding([2, 8]).style(
                    move |_: &Theme| container::Style {
                        background: Some(Background::Color(kind_col)),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    }
                ),
                column![
                    text(t.name.clone()).size(13).color(u.txt),
                    text(sub).size(12).color(u.muted)
                ]
                .spacing(2)
                .width(Length::Fill),
                action,
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center);
            let bg = u.hover;
            let bd = u.border;
            col = col.push(
                container(line)
                    .padding([8, 10])
                    .width(Length::Fill)
                    .style(move |_: &Theme| container::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                        ..Default::default()
                    }),
            );
        }
        // 已安装的其他模型（本地导入 / 旧版目录）：只做展示。
        // 上方档位卡片已经展示过的模型（id 相同且校验通过）不在这里重复出现。
        let extra: Vec<&_> = self
            .models
            .iter()
            .filter(|m| !(m.ok && self.tiers.iter().any(|t| t.id == m.id)))
            .collect();
        if !extra.is_empty() {
            col = col.push(text("已安装的其他模型").size(12).color(u.txt));
        }
        for m in extra {
            let (kind_txt, kind_col) = match m.kind.as_str() {
                "streaming" => ("流式", u.accent),
                "refine" => ("精修", Color::from_rgb8(0x0E, 0x9F, 0x6E)),
                _ => ("未知", u.muted),
            };
            let title = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
            let mut sub = format!("{} · {}", m.id, human_bytes(m.bytes));
            if !m.version.is_empty() {
                sub.push_str(&format!(" · v{}", m.version));
            }
            if !m.license.is_empty() {
                sub.push_str(&format!(" · {}", m.license));
            }
            if !m.has_manifest && m.ok {
                sub.push_str(" · 旧版目录（无清单，未做 SHA-256 校验）");
            }
            let (st_txt, st_col) = if !m.ok {
                (format!("文件不完整：{}", m.problems), u.warn)
            } else if m.active > 0 {
                ("使用中".to_string(), u.ok)
            } else if m.has_manifest {
                ("已安装".to_string(), u.muted)
            } else {
                ("可用".to_string(), u.muted)
            };
            let line = row![
                container(text(kind_txt).size(12).color(Color::WHITE)).padding([2, 8]).style(
                    move |_: &Theme| container::Style {
                        background: Some(Background::Color(kind_col)),
                        border: Border { radius: 6.0.into(), ..Default::default() },
                        ..Default::default()
                    }
                ),
                column![text(title).size(13).color(u.txt), text(sub).size(12).color(u.muted)]
                    .spacing(2)
                    .width(Length::Fill),
                text(st_txt).size(12).color(st_col),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center);
            let bg = u.hover;
            let bd = u.border;
            col = col.push(
                container(line)
                    .padding([8, 10])
                    .width(Length::Fill)
                    .style(move |_: &Theme| container::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                        ..Default::default()
                    }),
            );
        }
        let btns = row![
            button(text("从本地文件安装…").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press_maybe(if busy { None } else { Some(Message::PickPack) }),
            button(text("刷新列表").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press_maybe(if busy { None } else { Some(Message::ReloadModels) }),
        ]
        .spacing(8);
        col = col.push(btns);
        col = col.push(
            row![
                button(text("打开模型目录").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press(Message::OpenDir("voice_models")),
                button(text("打开用户词典").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press(Message::OpenLexicon),
            ]
            .spacing(8),
        );
        if let Some(b) = &self.pack_busy {
            col = col.push(text(b.clone()).size(12).color(u.warn));
        }
        if !self.pack_note.is_empty() {
            col = col.push(text(self.pack_note.clone()).size(12).color(u.txt));
        }
        let dir = if self.models_dir.is_empty() {
            voice_models_dir().display().to_string()
        } else {
            self.models_dir.clone()
        };
        col = col.push(
            text(format!("模型目录：{}", dir)).size(12).color(u.muted),
        );
        col = col.push(
            text(format!(
                "用户词典：{}（每行「识别结果 → 想要的结果」，用 Tab 分隔；改完保存即对下次识别生效）",
                lexicon_path().display()
            ))
            .size(12)
            .color(u.muted),
        );
        card(col.into(), u)
    }

    /// 语音标签页 · 卡片二：云端识别（OpenAI 兼容接口，默认关闭）。
    fn view_voice_cloud(&self, u: Ui) -> Element<'_, Message> {
        let prov_opts: Vec<Opt<String>> =
            PROVIDERS.iter().map(|&(id, label)| Opt::new(id.to_string(), label.to_string())).collect();
        // 供应商关闭（仅本地识别）时整个云端卡片只保留标题与供应商选择，其余字段全部收起。
        if self.draft.voice_provider == "none" {
            let col = column![
                card_head("云端识别（可选）", u, CardKind::CloudVoice),
                pick_field("供应商", prov_opts, &self.draft.voice_provider, Message::Provider, u),
            ]
            .spacing(9);
            return card(col.into(), u);
        }

        let key_ph = if self.draft.voice_key_clear {
            "将清除已保存的 Key（点「应用」生效）"
        } else if self.draft.voice_key_set {
            "已保存（留空则保持不变）"
        } else {
            "sk-…（经 Windows DPAPI 加密保存）"
        };
        let key_input = text_input(key_ph, &self.draft.voice_key_input)
            .on_input(Message::VoiceKeyInput)
            .secure(true)
            .padding([7, 10])
            .size(13)
            .style(text_input_style);
        let can_clear = self.draft.voice_key_set || self.draft.voice_key_clear;
        let key_row = row![
            input_field("API Key", key_input.into(), u),
            button(text("清除").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press_maybe(if can_clear { Some(Message::ClearKey) } else { None }),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);

        let testing = self.cloud_test_busy;
        let test_btn = button(text(if testing { "正在测试…" } else { "测试连接" }).size(12))
            .padding([5, 12])
            .style(primary_button)
            .on_press_maybe(if testing { None } else { Some(Message::TestCloud) });
        let test_col = if self.cloud_test.is_empty() {
            "测试连接会发送 0.6 秒静音音频到上面的接口，确认地址 / Key / 模型可用；需先勾选同意并点「应用」。"
                .to_string()
        } else {
            self.cloud_test.clone()
        };

        let col = column![
            card_head("云端识别（可选）", u, CardKind::CloudVoice),
            text("默认关闭，不会上传任何音频。可接入 OpenAI 兼容的语音转写接口（POST {接口地址}/audio/transcriptions）：松手时把整句音频发到云端识别，失败或返回空则自动回退本地精修。API Key 用 Windows DPAPI 加密后保存，界面与日志都不回显明文。")
                .size(12)
                .color(u.muted),
            pick_field("供应商", prov_opts, &self.draft.voice_provider, Message::Provider, u),
            input_field(
                "接口地址",
                text_input("https://api.openai.com/v1", &self.draft.voice_base_url)
                    .on_input(Message::VoiceUrl)
                    .padding([7, 10])
                    .size(13)
                    .style(text_input_style)
                    .into(),
                u,
            ),
            input_field(
                "模型名",
                text_input("whisper-1 / gpt-4o-mini-transcribe", &self.draft.voice_model)
                    .on_input(Message::VoiceModelName)
                    .padding([7, 10])
                    .size(13)
                    .style(text_input_style)
                    .into(),
                u,
            ),
            key_row,
            checkbox(self.draft.cloud_agree)
                .label("我同意在语音松手时把整句音频发送到上述云端接口（不勾选不会发出任何请求）")
                .style(checkbox_style)
                .on_toggle(Message::CloudAgree),
            row![test_btn].spacing(8),
            text(test_col).size(12).color(u.muted),
        ]
        .spacing(9);
        card(col.into(), u)
    }

    /// 常用标签页 · 输入辅助：上下文预测 / 上屏回退开关。
    fn view_input_assist(&self, u: Ui) -> Element<'_, Message> {
        let col = column![
            card_head("输入辅助", u, CardKind::InputAssist),
            checkbox(self.draft.predict)
                .label("上下文预测与短句补全（输入拼音时把前文预测词/短语排到候选栏前面）")
                .style(checkbox_style)
                .on_toggle(Message::Predict),
            text("仅在输入拼音串（全拼前缀或简拼如 yq）时生效，不做空输入联想；密码框、浏览器窗口不触发；只用本机词表，不联网、不记录原文。")
                .size(12)
                .color(u.muted),
            checkbox(self.draft.undo_backspace)
                .label("上屏后按 Backspace 回退重开候选（词/短语级纠错）")
                .style(checkbox_style)
                .on_toggle(Message::UndoBackspace),
            text("仅对 5 秒内、同一输入上下文、刚上屏的 2~12 个纯汉字词/短语生效；校验失败按普通 Backspace 删除；单字、标点、英文和语音上屏不触发。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(9);
        card(col.into(), u)
    }

    /// 词库标签页 · 卡片一：学习开关、规模概况与目录信息。
    fn view_dict_overview(&self, u: Ui) -> Element<'_, Message> {
        let d = &self.dict;
        let main_txt = if d.main > 0 {
            format!("{} 条", group_thousands(d.main))
        } else {
            "读取中…".to_string()
        };
        let user_txt = format!("{} 条", group_thousands(d.user as u64));
        let col = column![
            card_head("词库概况", u, CardKind::DictLearn),
            text("Zime 全部词库保存在本机，不联网、不上传。选词上屏时会记住你常用的词，下次排得更靠前。我的词与学习记录已移至独立窗口统一管理。")
                .size(12)
                .color(u.muted),
            checkbox(self.draft.learn)
                .label("启用学习（记住常用词与选词习惯）")
                .style(checkbox_style)
                .on_toggle(Message::Learn),
            text("关闭后不再记新词，已记住的词仍然生效；切换需重新编译方案，约 5 秒。")
                .size(12)
                .color(u.muted),
            info_row(u, "内置词库", main_txt),
            info_row(u, "我的词条", user_txt),
            info_row(u, "最近学习", fmt_unix_local(d.lastlearn)),
            row![
                button(text("打开我的词管理窗口…").size(12))
                    .padding([6, 14])
                    .style(primary_button)
                    .on_press(Message::OpenDictWindow),
            ],
        ]
        .spacing(9);
        card(col.into(), u)
    }

    /// 独立「我的词管理」窗口：标签切换我的词 / 学习记录，避免都堆在设置页里。
    fn view_dict_standalone(&self, u: Ui) -> Element<'_, Message> {
        let header = container(
            row![
                column![
                    text("我的词管理").size(20).color(u.txt),
                    text("自造词与学习记录 · 独立窗口").size(12).color(u.muted),
                ]
                .spacing(2),
                Space::new().width(Length::Fill),
            ]
            .align_y(iced::Alignment::Center),
        )
        .padding([16, 24])
        .width(Length::Fill);
        let mut tbtn = row![].spacing(6);
        for (i, title) in ["我的词", "学习记录"].iter().enumerate() {
            let active = self.dict_window_tab == i as u8;
            let b = button(text(*title).size(13))
                .padding([7, 16])
                .style(if active { primary_button } else { secondary_button })
                .on_press(Message::DictWinTab(i as u8));
            tbtn = tbtn.push(b);
        }
        let tabbar = container(tbtn).padding([0, 24]).width(Length::Fill);
        let hairline = container(Space::new().height(1)).width(Length::Fill).style(move |_: &Theme| {
            container::Style {
                background: Some(Background::Color(u.border)),
                ..Default::default()
            }
        });
        let intro = if self.dict_window_tab == 0 {
            "这里管理手动添加、导入的自造词；系统自动学习与词频、降权记录在「学习记录」中。"
        } else {
            "学习记录汇总自动学习、词频、自造词、置顶、自定义、短语与降权记录；可逐条降权/删除或按来源清空。"
        };
        let body: Element<'_, Message> = if self.dict_window_tab == 0 {
            self.view_dict_words(u)
        } else {
            self.view_dict_zfreq(u)
        };
        let content = container(
            column![text(intro).size(12).color(u.muted), body].spacing(12),
        )
        .padding([16, 24])
        .height(Length::Fill);
        container(column![
            header,
            tabbar,
            Space::new().height(10),
            hairline,
            scrollable(content).style(scrollable_style).id("body-dict").height(Length::Fill),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(u.bg)),
            ..Default::default()
        })
        .into()
    }

    /// 词库标签页 · 卡片二：我的词条列表与导入 / 导出 / 清空。
    fn view_dict_words(&self, u: Ui) -> Element<'_, Message> {
        let busy = self.dict_busy.is_some();
        let mut col = column![row![
            section_title("我的词", u),
            Space::new().width(Length::Fill),
            text(format!("共 {} 条", group_thousands(self.dict_total as u64))).size(12).color(u.muted),
        ]
        .align_y(iced::Alignment::Center)
        .width(Length::Fill)]
        .spacing(8);
        col = col.push(
            text_input("按词或编码搜索（仅匹配已加载的最近词条）", &self.dict_query)
                .on_input(Message::DictQuery)
                .padding([6, 10])
                .size(12)
                .style(text_input_style)
                .width(Length::Fill),
        );
        if !self.dict_query.trim().is_empty() {
            col = col.push(
                row![
                    text(format!("搜索：{}", self.dict_query.trim())).size(12).color(u.muted),
                    Space::new().width(Length::Fill),
                    button(text("清空搜索").size(12))
                        .padding([3, 10])
                        .style(secondary_button)
                        .on_press(Message::DictQuery(String::new())),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        let q = self.dict_query.trim().to_lowercase();
        let filtered: Vec<&DictRow> = self
            .dict_rows
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.word.to_lowercase().contains(&q)
                    || r.code.to_lowercase().contains(&q)
            })
            .collect();
        if filtered.is_empty() {
            col = col.push(
                text(if q.is_empty() {
                    "还没有记住的词。平时用数字键选非首候选上屏，Zime 就会记住；也可以点「导入 TSV…」批量导入。"
                } else {
                    "没有匹配的词条。只搜索已加载的最近词条；可清空搜索或展开列表后再找。"
                })
                    .size(12)
                    .color(u.muted),
            );
        }
        // 默认只显示最近 12 条，避免用户词越攒越多把页面拖长；可一键展开 / 收起
        const DICT_COLLAPSED: usize = 12;
        let shown = if self.dict_expand { filtered.len() } else { DICT_COLLAPSED.min(filtered.len()) };
        for row in &filtered[..shown] {
            let bd = u.border;
            let bg = u.hover;
            let w = row.word.clone();
            let c = row.code.clone();
            let line = row![
                text(row.word.clone()).size(13).color(u.txt),
                text(row.code.clone()).size(12).color(u.muted),
                Space::new().width(Length::Fill),
                text(format!("用过 {} 次", row.commits)).size(12).color(u.muted),
                button(text("删除").size(12))
                    .padding([3, 10])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::DictDelete(w, c)) }),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center);
            col = col.push(
                container(line)
                    .padding([6, 10])
                    .width(Length::Fill)
                    .style(move |_: &Theme| container::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                        ..Default::default()
                    }),
            );
        }
        if filtered.len() > DICT_COLLAPSED {
            col = col.push(
                row![
                    text(if self.dict_expand {
                        format!("共 {} 条，已显示前 {} 条（按最近使用排序）。", group_thousands(self.dict_total as u64), filtered.len())
                    } else {
                        format!("共 {} 条，仅显示最近 {} 条。", group_thousands(self.dict_total as u64), shown)
                    })
                    .size(12)
                    .color(u.muted),
                    Space::new().width(Length::Fill),
                    button(text(if self.dict_expand { "收起".to_string() } else { format!("展开全部（{} 条）", filtered.len()) }).size(12))
                        .padding([3, 10])
                        .style(secondary_button)
                        .on_press(Message::ToggleDictExpand),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        if self.dict_total > self.dict_rows.len() {
            col = col.push(
                text(format!(
                    "列表展示最近使用的前 {} 条；全部 {} 条可用「导出 TSV…」查看。",
                    self.dict_rows.len(),
                    group_thousands(self.dict_total as u64)
                ))
                .size(12)
                .color(u.muted),
            );
        }
        col = col.push(
            text("导入 / 导出已统一收归到「备份」页；这里用于浏览、搜索、删除与清空我的词。")
                .size(12)
                .color(u.muted),
        );
        col = col.push(
            row![
                button(text("词库目录").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press(Message::OpenDictDir),
                button(text("刷新").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ReloadDict) }),
            ]
            .spacing(8),
        );
        if self.confirm_clear {
            col = col.push(
                row![
                    text("确定清空全部用户词？清空后无法恢复（主词库不受影响）。").size(12).color(u.warn),
                    Space::new().width(Length::Fill),
                    button(text("确认清空").size(12))
                        .padding([5, 12])
                        .style(primary_button)
                        .on_press(Message::ClearDict),
                    button(text("取消").size(12))
                        .padding([5, 12])
                        .style(secondary_button)
                        .on_press(Message::CancelClearDict),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        } else {
            col = col.push(
                button(text("清空用户词库…").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ConfirmClearDict) }),
            );
        }
        if let Some(b) = &self.dict_busy {
            col = col.push(text(b.clone()).size(12).color(u.warn));
        }
        if !self.dict_note.is_empty() {
            col = col.push(text(self.dict_note.clone()).size(12).color(u.txt));
        }
        card(col.into(), u)
    }

    /// 词库标签页 · 卡片三：自定义短语（缩写代码 → 短语）。
    fn view_dict_phrases(&self, u: Ui) -> Element<'_, Message> {
        let busy = self.zfreq_busy.is_some();
        let editing = self.phrase_edit.is_some();
        let can_add = !busy
            && !self.phrase_code.trim().is_empty()
            && !self.phrase_text.trim().is_empty();
        let mut col = column![
            row![
                section_title("自定义短语", u),
                Space::new().width(Length::Fill),
                text(format!("已有 {} 条", self.phrases.len())).size(12).color(u.muted),
                button(text("刷新列表").size(11))
                    .padding([3, 8])
                    .style(ghost_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ReloadPhrases) }),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .width(Length::Fill),
            text("输入缩写代码后，短语出现在该拼写候选最前。代码最长 32 位（字母 / 数字，不区分大小写）；正文最长 1000 字；支持 {date} / {time} / {datetime}。下方列表里每条都能单独编辑或删除。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(9);

        // 已有短语列表：逐条显示代码与首行摘要，可就地编辑（替换保存）或删除
        if self.phrases.is_empty() {
            col = col.push(
                text("还没有自定义短语。在下方填好缩写代码与短语内容，点「添加短语」即可。")
                    .size(12)
                    .color(u.muted),
            );
        } else {
            for (code, phrase) in &self.phrases {
                let is_editing = self
                    .phrase_edit
                    .as_ref()
                    .map(|(c, p)| c == code && p == phrase)
                    .unwrap_or(false);
                let n_lines = phrase.split('\n').count();
                let head = phrase.split('\n').next().unwrap_or("").to_string();
                let summary = if n_lines > 1 {
                    format!("{}  ·  共 {} 行", head, n_lines)
                } else {
                    head
                };
                let bd = if is_editing { u.accent } else { u.border };
                let bg = if is_editing { u.hover } else { u.card };
                let c_edit = code.clone();
                let p_edit = phrase.clone();
                let c_del = code.clone();
                let p_del = phrase.clone();
                col = col.push(
                    container(
                        row![
                            text(code.clone()).size(13).color(u.txt).width(Length::Fixed(68.0)),
                            text(summary).size(12).color(u.muted).width(Length::Fill),
                            button(text(if is_editing { "编辑中" } else { "编辑" }).size(12))
                                .padding([3, 10])
                                .style(secondary_button)
                                .on_press_maybe(if busy {
                                    None
                                } else {
                                    Some(Message::PhraseEdit(c_edit, p_edit))
                                }),
                            button(text("删除").size(12))
                                .padding([3, 10])
                                .style(secondary_button)
                                .on_press_maybe(if busy {
                                    None
                                } else {
                                    Some(Message::PhraseDelete(c_del, p_del))
                                }),
                        ]
                        .spacing(8)
                        .align_y(iced::Alignment::Center),
                    )
                    .padding([6, 10])
                    .width(Length::Fill)
                    .style(move |_: &Theme| container::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                        ..Default::default()
                    }),
                );
            }
        }

        // 编辑 / 添加表单
        if let Some((old_code, _)) = &self.phrase_edit {
            col = col.push(
                text(format!(
                    "正在编辑「{}」：改完点「保存修改」，会替换原短语；改代码就等于改名。",
                    old_code
                ))
                .size(12)
                .color(u.accent),
            );
        }
        col = col.push(
            row![
                text_input("缩写代码（如 dz）", &self.phrase_code)
                    .on_input(Message::PhraseCode)
                    .on_submit(Message::PhraseAdd)
                    .padding([7, 10])
                    .size(13)
                    .width(Length::Fixed(180.0))
                    .style(text_input_style),
                text_input(
                    "短语内容（多行点右侧「换行」，也可输入 \\n）",
                    &self.phrase_text
                )
                .on_input(Message::PhraseText)
                .on_submit(Message::PhraseAdd)
                .padding([7, 10])
                .size(13)
                .width(Length::Fill)
                .style(text_input_style),
                button(text("换行").size(12))
                    .padding([6, 10])
                    .style(secondary_button)
                    .on_press(Message::PhraseNewline),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        );
        let mut actions = row![].spacing(6).align_y(iced::Alignment::Center);
        if editing {
            actions = actions.push(
                button(text("取消编辑").size(12))
                    .padding([6, 12])
                    .style(secondary_button)
                    .on_press(Message::PhraseCancelEdit),
            );
        }
        let main_label = if busy {
            if editing {
                "保存中…"
            } else {
                "添加中…"
            }
        } else if editing {
            "保存修改"
        } else {
            "添加短语"
        };
        actions = actions.push(
            button(text(main_label).size(12))
                .padding([6, 16])
                .style(primary_button)
                .on_press_maybe(if can_add { Some(Message::PhraseAdd) } else { None }),
        );
        col = col.push(
            row![Space::new().width(Length::Fill), actions]
                .align_y(iced::Alignment::Center)
                .width(Length::Fill),
        );
        if let Some(b) = &self.zfreq_busy {
            col = col.push(text(b.clone()).size(12).color(u.warn));
        }
        if !self.zfreq_note.is_empty() {
            col = col.push(text(self.zfreq_note.clone()).size(12).color(u.txt));
        }
        col = col.push(
            text("「换行」会在短语里插入换行：候选栏只显示首行，上屏时展开全文。")
                .size(12)
                .color(u.muted),
        );
        card(col.into(), u)
    }

    /// 词库标签页 · 卡片四：学习数据维护（降权 / 删除 / 分类清空）。
    fn view_dict_zfreq(&self, u: Ui) -> Element<'_, Message> {
        let busy = self.zfreq_busy.is_some();
        let mut n_freq = 0usize;
        let mut n_learned = 0usize;
        let mut n_pinned = 0usize;
        let mut n_custom = 0usize;
        let mut n_phrase = 0usize;
        let mut n_supp = 0usize;
        for r in &self.zfreq_rows {
            match r.source.as_str() {
                "userfreq" => n_freq += 1,
                "learned" => n_learned += 1,
                "pinned" => n_pinned += 1,
                "custom" => n_custom += 1,
                "phrase" => n_phrase += 1,
                "suppressed" => n_supp += 1,
                _ => {}
            }
        }
        let mut col = column![
            row![
                section_title("学习记录", u),
                Space::new().width(Length::Fill),
                text(format!(
                    "词频 {} · 自造词 {} · 置顶 {} · 自定义 {} · 短语 {} · 降权 {}",
                    n_freq, n_learned, n_pinned, n_custom, n_phrase, n_supp
                ))
                .size(12)
                .color(u.muted),
            ]
            .align_y(iced::Alignment::Center)
            .width(Length::Fill),
            text("这里管理 Zime 记下的词频、自造词、置顶词、自定义词、短语与降权记录；我的词列表里可专门管理手动添加/导入的词条。降权后的词排得更靠后、不再自动注入；删除会从全部记录中移除，无法恢复。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(8);
        if self.zfreq_rows.is_empty() {
            col = col.push(
                text("还没有学习记录。平时选词上屏、使用自造词或置顶/自定义词后，这里会出现对应条目。")
                    .size(12)
                    .color(u.muted),
            );
        } else {
            const ZFREQ_SHOWN: usize = 40;
            let shown = ZFREQ_SHOWN.min(self.zfreq_rows.len());
            for row in &self.zfreq_rows[..shown] {
                let bd = u.border;
                let bg = u.hover;
                let w_down = row.word.clone();
                let sp_down = row.spelling.clone();
                let w_del = row.word.clone();
                let sp_del = row.spelling.clone();
                let sp_txt = if row.spelling.is_empty() { "—".to_string() } else { row.spelling.clone() };
                let cnt_txt = if row.count > 0 { format!("{} 次", row.count) } else { "—".to_string() };
                let mut line = row![
                    text(row.word.clone()).size(13).color(u.txt),
                    text(sp_txt).size(12).color(u.muted),
                    Space::new().width(Length::Fill),
                    text(cnt_txt).size(12).color(u.muted),
                ]
                .spacing(10)
                .align_y(iced::Alignment::Center);
                if row.source == "suppressed" && row.ts > 0 {
                    line = line.push(
                        text(format!("{} 降权", fmt_unix_local(row.ts)))
                            .size(12)
                            .color(u.muted),
                    );
                }
                line = line.push(text(row.source_label()).size(12).color(u.muted));
                if row.source != "suppressed" && row.source != "phrase" {
                    line = line.push(
                        button(text("降权").size(12))
                            .padding([3, 10])
                            .style(secondary_button)
                            .on_press_maybe(if busy {
                                None
                            } else {
                                Some(Message::ZfreqDown(w_down, sp_down))
                            }),
                    );
                }
                line = line.push(
                    button(text("删除").size(12))
                        .padding([3, 10])
                        .style(secondary_button)
                        .on_press_maybe(if busy {
                            None
                        } else {
                            Some(Message::ZfreqDelete(w_del, sp_del))
                        }),
                );
                col = col.push(
                    container(line)
                        .padding([6, 10])
                        .width(Length::Fill)
                        .style(move |_: &Theme| container::Style {
                            background: Some(Background::Color(bg)),
                            border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                            ..Default::default()
                        }),
                );
            }
            if self.zfreq_rows.len() > shown {
                col = col.push(
                    text(format!(
                        "共 {} 条，仅显示前 {} 条；删除 / 降权后列表会刷新。",
                        self.zfreq_rows.len(),
                        shown
                    ))
                    .size(12)
                    .color(u.muted),
                );
            }
        }
        col = col.push(
            text("「降权」让该词排得更靠后且不再自动注入；「删除」从全部记录中移除。")
                .size(12)
                .color(u.muted),
        );
        col = col.push(text("维护").size(13).color(u.txt));
        col = col.push(
            row![
                button(text("刷新").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ReloadZfreq) }),
                button(text(if busy { "处理中…" } else { "衰减词频 ×½" }).size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqDecay) }),
            ]
            .spacing(8),
        );
        col = col.push(text("按类别清空").size(13).color(u.txt));
        col = col.push(
            row![
                button(text("清空词频").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqClearAsk("freq".into())) }),
                button(text("清空自造词").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqClearAsk("learned".into())) }),
                button(text("清空置顶").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqClearAsk("pinned".into())) }),
                button(text("清空自定义").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqClearAsk("custom".into())) }),
            ]
            .spacing(8),
        );
        col = col.push(
            row![
                button(text("清空短语").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqClearAsk("phrase".into())) }),
                button(text("清空降权").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqClearAsk("suppressed".into())) }),
                button(text("清空全部…").size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press_maybe(if busy { None } else { Some(Message::ZfreqClearAsk("all".into())) }),
            ]
            .spacing(8),
        );
        if let Some(kind) = &self.zfreq_confirm {
            col = col.push(
                row![
                    text(format!(
                        "确定清空{}？此操作不可恢复（主词库不受影响）。",
                        zfreq_kind_label(kind)
                    ))
                    .size(12)
                    .color(u.warn),
                    Space::new().width(Length::Fill),
                    button(text("确认清空").size(12))
                        .padding([5, 12])
                        .style(primary_button)
                        .on_press_maybe(if busy { None } else { Some(Message::ZfreqClear(kind.clone())) }),
                    button(text("取消").size(12))
                        .padding([5, 12])
                        .style(secondary_button)
                        .on_press(Message::ZfreqClearCancel),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        if let Some(b) = &self.zfreq_busy {
            col = col.push(text(b.clone()).size(12).color(u.warn));
        }
        if !self.zfreq_note.is_empty() {
            col = col.push(text(self.zfreq_note.clone()).size(12).color(u.txt));
        }
        card(col.into(), u)
    }

    /// 「更新」标签页：在线更新（检查更新清单 → 下载并校验 → 管理员权限静默安装并重启服务）。
    fn view_update(&self, u: Ui) -> Element<'_, Message> {
        let up = &self.upd;
        let mut col = column![section_title("在线更新", u)].spacing(8);
        col = col.push(
            text("检查更新会读取项目 GitHub Releases 上的更新清单并比较版本号；有新版本时下载安装包并做 SHA-256 校验，再以管理员权限静默覆盖安装并重启后台服务。配置、词库与语音包都会保留。")
                .size(12)
                .color(u.muted),
        );
        let auto_row = row![
            column![
                text("启动后自动检查更新").size(14).color(u.txt),
                text("后台每 6 小时读取一次更新清单，有新版本时只在状态栏图标上点一个红点，不会自动下载或安装；右键状态栏菜单即可查看。检查只读公开清单，不上传任何本机信息；关闭后仍可在此手动检查。")
                    .size(12)
                    .color(u.muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            toggler(self.draft.update_auto)
                .size(22.0)
                .on_toggle(Message::UpdateAuto)
                .style(toggler_style),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        col = col.push(auto_row);
        let latest_txt = if up.checked {
            if up.available {
                format!("V{}（可更新）", up.latest)
            } else {
                "已是最新".to_string()
            }
        } else {
            "尚未检查".to_string()
        };
        let checked_txt =
            if up.checked_at.is_empty() { "—".to_string() } else { up.checked_at.clone() };
        let ver_rows = column![
            row![
                text("当前版本").size(12).color(u.muted).width(Length::Fixed(72.0)),
                text(zime_reg::version_tag()).size(13).color(u.txt),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
            row![
                text("最新版本").size(12).color(u.muted).width(Length::Fixed(72.0)),
                text(latest_txt)
                    .size(13)
                    .color(if up.checked && up.available { u.accent } else { u.txt }),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
            row![
                text("上次检查").size(12).color(u.muted).width(Length::Fixed(72.0)),
                text(checked_txt).size(13).color(u.txt),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(4);
        let ver_line = row![
            ver_rows,
            Space::new().width(Length::Fill),
            button(text(if up.checking { "正在检查…" } else { "检查更新" }).size(12))
                .padding([5, 12])
                .style(primary_button)
                .on_press_maybe(if up.checking || up.installing {
                    None
                } else {
                    Some(Message::CheckUpdate)
                }),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        col = col.push(ver_line);

        if up.checking {
            col = col.push(text("正在读取更新清单…").size(12).color(u.warn));
        } else if !up.error.is_empty() {
            col = col.push(text(format!("检查更新失败：{}", up.error)).size(12).color(u.warn));
        } else if up.checked && !up.available {
            col = col.push(
                text(format!("已是最新版本（V{}）。", zime_reg::display_version()))
                    .size(12)
                    .color(u.ok),
            );
        } else if up.checked && up.available {
            let mut nc = column![row![
                text(format!("发现新版本 V{}", up.latest)).size(14).color(u.txt),
                Space::new().width(Length::Fill),
                text(format!("安装包 {} · SHA-256 校验", human_bytes(up.size)))
                    .size(12)
                    .color(u.muted),
            ]
            .align_y(iced::Alignment::Center)]
            .spacing(6);
            if up.notes.trim().is_empty() {
                nc = nc.push(text("（清单未附更新说明）").size(12).color(u.muted));
            } else {
                for line in up.notes.lines() {
                    if !line.trim().is_empty() {
                        nc = nc.push(text(format!("• {}", line.trim())).size(12).color(u.txt));
                    }
                }
            }
            let action: Element<'_, Message> = if up.install_done {
                button(text("重新打开设置").size(12))
                    .padding([5, 12])
                    .style(primary_button)
                    .on_press(Message::ReopenSettings)
                    .into()
            } else if up.installing {
                text("正在安装…").size(12).color(u.warn).into()
            } else if up.dl_code == 2 {
                button(text("安装更新并重启服务").size(12))
                    .padding([5, 12])
                    .style(primary_button)
                    .on_press(Message::InstallUpdate)
                    .into()
            } else if up.dl_active {
                text("下载中…").size(12).color(u.warn).into()
            } else {
                button(text(format!("下载更新（{}）", human_bytes(up.size))).size(12))
                    .padding([5, 12])
                    .style(primary_button)
                    .on_press(Message::DownloadUpdate)
                    .into()
            };
            nc = nc.push(row![action].spacing(8));
            if up.dl_active {
                if !up.dl_msg.is_empty() {
                    nc = nc.push(text(up.dl_msg.clone()).size(12).color(u.warn));
                }
            } else if up.dl_code == 2 && !up.dl_msg.is_empty() {
                nc = nc.push(text(format!("{}。", up.dl_msg)).size(12).color(u.ok));
            } else if up.dl_code == 3 {
                nc = nc.push(text(format!("下载失败：{}", up.dl_msg)).size(12).color(u.warn));
            }
            if !up.install_note.is_empty() {
                nc = nc.push(
                    text(up.install_note.clone())
                        .size(12)
                        .color(if up.install_done { u.ok } else { u.warn }),
                );
            }
            let bg = if u.card == Color::WHITE {
                Color::from_rgb8(0xFC, 0xF6, 0xF4)
            } else {
                u.hover
            };
            let bd = u.accent;
            col = col.push(
                container(nc)
                    .padding(12)
                    .width(Length::Fill)
                    .style(move |_: &Theme| container::Style {
                        background: Some(Background::Color(bg)),
                        border: Border { color: bd, width: 1.0, radius: 10.0.into() },
                        ..Default::default()
                    }),
            );
        }
        if !self.upd_url.is_empty() {
            col = col.push(text(format!("更新源：{}", self.upd_url)).size(12).color(u.muted));
        }
        col = col.push(
            text("更新包发布在项目的 GitHub Releases（公开仓库，无需账号）；检查更新与下载会联网读取清单与安装包，也可在 config.ini 用 update_url= 改成镜像地址。")
                .size(12)
                .color(u.muted),
        );
        card(col.into(), u)
    }

    /// 关于：品牌卡（图标、版本）+ 许可、组件与宿主位数。
    fn view_about(&self, u: Ui) -> Element<'_, Message> {
        let mark = container(
            text("Z").size(26).color(u.on_accent).font(ui_font(iced::font::Weight::Bold)),
        )
        .width(Length::Fixed(52.0))
        .height(Length::Fixed(52.0))
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(u.accent)),
            border: Border { radius: 12.0.into(), ..Default::default() },
            ..Default::default()
        });
        let brand = row![
            mark,
            column![
                text("Zime 输入法").size(18).color(u.txt),
                text(format!("{} · 全拼 / 双拼 · 纯 Rust 实现", zime_reg::version_tag()))
                    .size(12)
                    .color(u.muted),
            ]
            .spacing(3),
        ]
        .spacing(14)
        .align_y(iced::Alignment::Center);
        let info = column![
            text("许可：GPLv3（GNU General Public License v3.0）").size(12).color(u.muted),
            text("引擎：自研纯 Rust 拼音引擎 + 内置词库；服务端 / 探针 / 安装器 / 设置界面全部为纯 Rust 自研实现。")
                .size(12)
                .color(u.muted),
            text("仅支持 64 位宿主进程（x64）；32 位程序内由系统输入法接管。")
                .size(12)
                .color(u.muted),
            text("登录 Windows 后后台服务自动启动；版本更新在「更新」标签页里检查、下载并安装。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(6);
        let links = row![
            button(text("项目主页").size(12))
                .padding([6, 14])
                .style(secondary_button)
                .on_press(Message::OpenUrl(PROJECT_HOME_URL)),
            button(text("官方网站").size(12))
                .padding([6, 14])
                .style(secondary_button)
                .on_press(Message::OpenUrl(OFFICIAL_SITE_URL)),
        ]
        .spacing(8);
        let col = column![section_title("关于 Zime", u), brand, links, info].spacing(12);
        card(col.into(), u)
    }

    /// 诊断：导出诊断包 + 打开配置 / 日志 / 崩溃目录。
    fn view_diag(&self, u: Ui) -> Element<'_, Message> {
        let btns = row![
            button(text("导出诊断包").size(12))
                .padding([5, 12])
                .style(primary_button)
                .on_press(Message::ExportDiag),
            button(text("打开配置目录").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press(Message::OpenDir("config")),
            button(text("打开日志目录").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press(Message::OpenDir("logs")),
            button(text("打开崩溃目录").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press(Message::OpenDir("crashes")),
        ]
        .spacing(8);
        let col = column![
            section_title("诊断", u),
            btns,
            text("诊断包（zip）含脱敏后的当前配置（不含语音密钥）、一页式概览（注册态 / 服务态 / 仍加载旧版组件的宿主进程 / 最近日志摘要）、服务与探针日志尾部、崩溃记录与系统信息，排查问题时发给开发者即可。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(8);
        card(col.into(), u)
    }

    /// 开机自启说明：输入法的后台服务必须随登录启动（关掉就没有输入法了），
    /// 因此不再提供可关的开关——安装时写入启动项、服务每次启动自对齐路径、
    /// 卸载时才删除。卡片只保留状态说明，不放开关。
    fn view_startup(&self, u: Ui) -> Element<'_, Message> {
        let cur = zime_reg::autostart_command().unwrap_or_else(|| "(未设置)".to_string());
        let head = column![
            text("登录 Windows 后自动启动 Zime 服务").size(14).color(u.txt),
            text("输入法需要后台服务常驻才能工作，登录后自动启动是输入法的标准装法（与微软拼音等一致），无需手动开启。安装时已写入启动项，服务每次启动会自动刷新路径；卸载时才删除。").size(12).color(u.muted),
        ]
        .spacing(2);
        let col = column![
            card_head("开机自启", u, CardKind::Startup),
            head,
            text(format!("当前启动项：{}（被安全软件拦截或系统策略禁用时，请在卡巴斯基等安全软件中放行 Zime 安装目录）", cur))
                .size(12)
                .color(u.muted),
        ]
        .spacing(10);
        card(col.into(), u)
    }

    /// 状态栏：输入时显示、停止输入后自动隐藏的开关（胶囊滑块）与等待时长（秒）。
    fn view_status_bar(&self, u: Ui) -> Element<'_, Message> {
        let secs_in = text_input("60", &self.draft.bar_hide_secs)
            .on_input(Message::BarHideSecs)
            .padding([7, 10])
            .size(13)
            .style(text_input_style)
            .width(Length::Fixed(96.0));
        let head = row![
            column![
                text("停止输入后自动隐藏状态栏").size(14).color(u.txt),
                text("输入时立即显示；停止输入满等待时长后收起，下一次输入再出现。")
                    .size(12)
                    .color(u.muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            toggler(self.draft.bar_auto_hide)
                .size(22.0)
                .on_toggle(Message::BarAutoHide)
                .style(toggler_style),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        let secs = row![
            secs_in,
            text("秒").size(13).color(u.txt),
            text("（1–3600，默认 60）").size(12).color(u.muted),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        // 7 个复选按钮按 4 + 3 分两行通栏排布：单行宽度会撑出卡片右边界造成裁切
        let mut btn_rows: Vec<Element<'_, Message>> = Vec::new();
        for chunk in BAR_SHOW_ITEMS.chunks(4) {
            let mut r = row![].spacing(16);
            for (id, name) in chunk {
                let on = self.draft.bar_show.iter().any(|x| x == id);
                let cb = checkbox(on)
                    .label(*name)
                    .size(13)
                    .style(checkbox_style)
                    .on_toggle(move |_| Message::BarShowToggle(id));
                r = r.push(cb);
            }
            btn_rows.push(r.into());
        }
        let compact = row![
            column![
                text("紧凑模式（悬停展开）").size(14).color(u.txt),
                text("平时只显示输入法图标、中/英状态和「⋯」，鼠标悬停展开全部按钮；移出后自动收起。")
                    .size(12)
                    .color(u.muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            toggler(self.draft.bar_compact)
                .size(22.0)
                .on_toggle(Message::BarCompact)
                .style(toggler_style),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        let fullscreen = row![
            column![
                text("全屏应用时暂不显示状态栏").size(14).color(u.txt),
                text("前台是独占全屏的游戏、全屏视频或演示时自动收起，不再浮在画面上；退出全屏或下次输入时恢复。")
                    .size(12)
                    .color(u.muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            toggler(self.draft.bar_hide_fullscreen)
                .size(22.0)
                .on_toggle(Message::BarHideFullscreen)
                .style(toggler_style),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        let col = column![
            card_head("状态栏", u, CardKind::StatusBar),
            head,
            input_field("隐藏等待时长", secs.into(), u),
            compact,
            fullscreen,
            text("状态栏按钮").size(13).color(u.txt),
            column(btn_rows).spacing(6),
            text("勾选要显示的按钮（至少保留一个）；隐藏按钮不影响对应功能。自动隐藏只看是否在打字：输入时显示，停手到点收起，鼠标停在状态栏上不会收起；关闭后可用热键（默认 Ctrl+Alt+B）手动收起或呼出。全屏避让只对覆盖整个显示器的全屏窗口生效（最大化窗口不触发），默认开启。紧凑模式下按钮仍在原位置展开，拖动与自动隐藏照常工作。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(10);
        card(col.into(), u)
    }

    /// 输入方案：下拉选择（不再把全部方案平铺成一列卡片），下方显示选中方案的说明。
    fn view_schema(&self, u: Ui) -> Element<'_, Message> {
        let opts: Vec<Opt<String>> = SCHEMAS
            .iter()
            .map(|(id, title, _)| Opt::new(id.to_string(), title.to_string()))
            .collect();
        // Message::Schema 需要 &'static str：从常量表反查回静态 id
        let on = |id: String| -> Message {
            let sid = SCHEMAS
                .iter()
                .find(|(sid, _, _)| *sid == id)
                .map(|(sid, _, _)| *sid)
                .unwrap_or(SCHEMAS[0].0);
            Message::Schema(sid)
        };
        let desc = SCHEMAS
            .iter()
            .find(|(id, _, _)| *id == self.draft.schema)
            .map(|(_, _, d)| *d)
            .unwrap_or("");
        let col = column![
            card_head("输入方案", u, CardKind::Schema),
            pick_field("输入方案", opts, &self.draft.schema, on, u),
            text(format!("{}。切换方案后词库与编码随之变化，重启服务后完全生效。", desc))
                .size(12)
                .color(u.muted),
        ]
        .spacing(10);
        card(col.into(), u)
    }

    /// 符号输入：成对符号光标居中、自定义标点键映射（默认收起，点击标题行展开）。
    fn view_symbols(&self, u: Ui) -> Element<'_, Message> {
        let mut col = column![
            card_head("符号输入", u, CardKind::Symbols),
            checkbox(self.draft.sym_mid)
                .label("输入括号、引号等对称符号时自动补全另一半，并把光标停在两个符号中间")
                .style(checkbox_style)
                .on_toggle(Message::SymMid),
            text("开启后按「(」自动补全「（）」并把光标停在中间，再按「)」跳过右括号；引号、书名号同理。输入数字或英文字母后按句号始终上屏英文「.」，拼音串回车原样上屏、Shift 单击上屏后同理。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(10);
        // 折叠标题行：默认收起；右侧显示已定义条数与展开 / 收起提示
        let defined = parse_punct_map_ui(&self.draft.punct_map).len();
        col = col.push(
            button(
                row![
                    text("自定义标点键").size(13).color(u.txt),
                    text(if defined > 0 { format!("已定义 {} 项", defined) } else { "按需修改标点键的输出符号".to_string() })
                        .size(12)
                        .color(u.muted),
                    Space::new().width(Length::Fill),
                    text(if self.punct_open { "收起 ▴" } else { "展开 ▾" }).size(12).color(u.accent),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([7, 10])
            .style(ghost_button)
            .on_press(Message::PunctToggle),
        );
        if self.punct_open {
            col = col.push(
                text("把某个标点键改成你自己的符号。按键列表含主键盘全部能出符号的键（Shift + 数字、标点键与小键盘运算符）；目标符号可从常用符号里选，或选「自定义…」自己输入。例如把 Shift + ' 键改为直角引号「」后，按该键直接输出「」；只填左半「会自动补成一对并让光标停在中间。自定义优先于全角、中英标点开关。")
                    .size(12)
                    .color(u.muted),
            );
            for (ks, val) in parse_punct_map_ui(&self.draft.punct_map) {
                let key_label = PUNCT_KEYS
                    .iter()
                    .find(|(k, _)| *k == ks)
                    .map(|(_, l)| *l)
                    .unwrap_or("标点键");
                col = col.push(
                    row![
                        text(format!("{}  →  {}", key_label, val)).size(13).color(u.txt),
                        Space::new().width(Length::Fill),
                        button(text("删除").size(12))
                            .padding([4, 10])
                            .style(ghost_button)
                            .on_press(Message::PunctMapDel(ks)),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            let key_opts: Vec<Opt<i32>> = PUNCT_KEYS
                .iter()
                .map(|&(k, l)| Opt::new(k, l.to_string()))
                .collect();
            let key_sel = key_opts.iter().find(|o| o.value == self.punct_key).cloned();
            // 目标符号下拉：常用符号预设 + 末尾「自定义…」
            let mut sym_opts: Vec<Opt<String>> = PUNCT_PRESETS
                .iter()
                .map(|&(sym, name)| Opt::new(sym.to_string(), format!("{}  {}", sym, name)))
                .collect();
            sym_opts.push(Opt::new(PUNCT_CUSTOM.to_string(), "自定义…".to_string()));
            let sym_sel = self
                .punct_pick
                .as_ref()
                .and_then(|v| sym_opts.iter().find(|o| &o.value == v).cloned());
            col = col.push(
                row![
                    container(pick(key_opts, key_sel, Message::PunctKey))
                        .width(Length::FillPortion(3)),
                    pick_list(sym_opts, sym_sel, |o: Opt<String>| Message::PunctPick(o.value))
                        .placeholder("选择目标符号")
                        .width(Length::Fill)
                        .padding([7, 10])
                        .text_size(13)
                        .menu_height(Length::Fixed(300.0))
                        .style(pick_style)
                        .menu_style(menu_style),
                    button(text("添加").size(12))
                        .padding([7, 12])
                        .style(primary_button)
                        .on_press(Message::PunctMapAdd),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
            if self.punct_pick.as_deref() == Some(PUNCT_CUSTOM) {
                col = col.push(
                    text_input("自定义符号（1–8 个字符，如 → 或 「）", &self.punct_text)
                        .on_input(Message::PunctText)
                        .padding([7, 10])
                        .size(13)
                        .style(text_input_style),
                );
            }
        }
        card(col.into(), u)
    }

    /// 模糊音：按类别分组，每对只勾一次（如 in = ing 同时覆盖 in→ing 与 ing→in）。
    fn view_fuzzy(&self, u: Ui) -> Element<'_, Message> {
        let full = self.draft.schema == "rime_ice";
        let mut col = column![card_head("模糊音", u, CardKind::Fuzzy)].spacing(10);
        for (group, items) in FUZZY_GROUPS {
            let mut g = column![text(group.to_string()).size(13).color(u.txt)].spacing(6);
            for pair in items.chunks(2) {
                let mut r = row![].spacing(8);
                for it in pair {
                    let on = self.draft.fuzzy.iter().any(|f| f == it.code);
                    let cb = checkbox(on).label(it.label).style(checkbox_style);
                    let el: Element<'_, Message> = if full {
                        cb.on_toggle(move |v| Message::Fuzzy(it.code, v)).into()
                    } else {
                        cb.into()
                    };
                    r = r.push(container(el).width(Length::FillPortion(1)));
                }
                if pair.len() == 1 {
                    r = r.push(Space::new().width(Length::FillPortion(1)));
                }
                g = g.push(r);
            }
            col = col.push(g);
        }
        col = col.push(
            text(if full {
                "勾选后输入不标准普通话（如把「是」打成 si）也会给出正确候选；应用时需要重编译拼音，约数秒。"
            } else {
                "模糊音目前仅支持「全拼」方案；切回全拼后可以勾选。"
            })
            .size(12)
            .color(u.muted),
        );
        card(col.into(), u)
    }

    /// 草稿下候选窗的实际配色：直接委托纯函数 `pv_palette_of`，
    /// 推导规则与服务端 `theme::cur()` / `theme::sel_bg()` 逐步一致。
    fn preview_palette(&self) -> Pv {
        let custom = |v: &str| if v.trim() == "auto" { None } else { parse_hex_color(v) };
        pv_palette_of(
            self.dark(),
            custom(&self.draft.cand_bg),
            custom(&self.draft.cand_text),
            custom(&self.draft.cand_hl),
            custom(&self.draft.sel_bg),
            custom(&self.draft.sel_line),
            self.draft.cand_opacity,
            self.draft.sel_fill,
            self.draft.font_weight,
            &self.draft.font_cn,
            &self.draft.font_py,
        )
    }

    /// 素笺实时预览：与真实候选窗所见即所得——在画布上按 `window.rs` 的同一套设计像素
    /// （圆角、内边距、行高、项间距、更多按钮、页码、面板底栏、翻页器、字号取整与字重）
    /// 绘制当前草稿的候选窗，随形态（双行 / 单行 / 展开 / 竖向）、每页数、字号、字重、字体与配色实时变化。
    fn cand_preview(&self, u: Ui) -> Element<'_, Message> {
        let sc = self.pv_scene();
        let w = sc.w;
        let h = sc.h;
        let cv: Element<'_, Message> = canvas::Canvas::new(sc)
            .width(Length::Fixed(w))
            .height(Length::Fixed(h))
            .into();
        container(
            row![
                text("实时预览").size(12).color(u.muted),
                Space::new().width(12),
                container(cv).width(Length::Fill).center_x(Length::Fill),
            ]
            .align_y(iced::Alignment::Center),
        )
        .padding([10, 16])
        .width(Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(u.card)),
            border: Border { color: u.border, width: 1.0, radius: 12.0.into() },
            ..Default::default()
        })
        .into()
    }

    /// 把草稿换算成一张预览场景：字号按 `window.rs` 的同一公式（取整 + 下限），
    /// 候选取 `DEMO` 前「每页候选数」项，形态按「竖向 > 单行/面板/双行」判定。
    fn pv_scene(&self) -> PvScene {
        let pv = self.preview_palette();
        let base = self.draft.font_px as f32;
        // 字号：与 window.rs 的 font_px_word / idx / py / page 同公式（取整 + 下限）
        let word_px = (base * 15.0 / 21.0).round().max(11.0);
        let idx_px = (base * 11.0 / 21.0).round().max(9.0);
        let py_px = (base * 13.0 / 21.0).round().max(10.0);
        let page_px = (base * 10.5 / 21.0).round().max(9.0);
        let n = (self.draft.page.max(1) as usize).min(DEMO.len());
        let items = &DEMO[..n];
        let mut sc = PvScene { pv, w: 0.0, h: 0.0, labels: Vec::new(), rects: Vec::new(), chevrons: Vec::new() };
        if self.draft.vertical {
            pv_vertical(&mut sc, items, base);
        } else {
            match self.draft.cand_style.as_str() {
                "single" => pv_single(&mut sc, items, idx_px, word_px, false),
                "single_wrap" => pv_single(&mut sc, items, idx_px, word_px, true),
                "panel" => pv_panel(&mut sc, items, idx_px, word_px, py_px, page_px),
                _ => pv_double(&mut sc, items, idx_px, word_px, py_px, page_px),
            }
        }
        sc
    }

    /// 字体下拉选项：首项「默认（Microsoft YaHei UI）」，其后是本机已安装字体；
    /// 当前已选字体始终保留，避免配置里的旧字体不在列表里而显示空白。
    fn font_options(&self, cur: &str) -> Vec<Opt<String>> {
        let mut out = vec![Opt::new(String::new(), "默认（Microsoft YaHei UI）".to_string())];
        for f in &self.sys_fonts {
            out.push(Opt::new(f.clone(), f.clone()));
        }
        if !cur.is_empty() && !out.iter().any(|o| o.value == cur) {
            out.push(Opt::new(cur.to_string(), cur.to_string()));
        }
        out
    }

    /// 候选窗口：按「形态与排列 / 字号与字体 / 配色」三组排布，
    /// 下拉框与复选行统一左缘、两列栅格对齐，顶部实时预览即时反映。
    fn view_candidates(&self, u: Ui) -> Element<'_, Message> {
        let layout_opts = vec![
            Opt::new(false, "横向排列".to_string()),
            Opt::new(true, "竖向排列".to_string()),
        ];
        let style_opts = vec![
            Opt::new("double".to_string(), "双行".to_string()),
            Opt::new("single".to_string(), "单行 · 紧凑（默认）".to_string()),
            Opt::new("single_wrap".to_string(), "单行 · 折行".to_string()),
            Opt::new("panel".to_string(), "展开面板".to_string()),
        ];
        let page_opts: Vec<Opt<u32>> = PAGES.iter().map(|&p| Opt::new(p, format!("{} 个", p))).collect();
        let size_opts: Vec<Opt<i32>> = FONT_SIZES
            .iter()
            .map(|&(name, px)| Opt::new(px, format!("{}（{} px）", name, px)))
            .collect();
        let weight_opts: Vec<Opt<u32>> = FONT_WEIGHTS
            .iter()
            .map(|&(name, w)| Opt::new(w, format!("{} · {}", name, w)))
            .collect();
        let mut col = column![
            card_head("候选窗口", u, CardKind::Candidates),
            sub_title("形态与排列", u),
        ]
        .spacing(10);

        // 形态与排列：横向时可选双行 / 单行 / 展开面板；竖向固定单列列表
        if self.draft.vertical {
            col = col.push(pick_field("候选排列", layout_opts, &self.draft.vertical, Message::Vertical, u));
            col = col.push(
                text("竖向排列固定为单列列表，不区分双行 / 单行 / 展开形态；想用这三种形态请先切回横向排列。")
                    .size(12)
                    .color(u.muted),
            );
        } else {
            col = col.push(
                row![
                    pick_field("候选窗形态", style_opts, &self.draft.cand_style, Message::CandStyle, u),
                    pick_field("候选排列", layout_opts, &self.draft.vertical, Message::Vertical, u),
                ]
                .spacing(18),
            );
            if self.draft.cand_style == "single" {
                col = col.push(
                    text("单行紧凑形态不显示拼音串：候选栏宽度随候选词变宽、不折行（输入内容仍以组字串显示在光标处）。")
                        .size(12)
                        .color(u.muted),
                );
            } else if self.draft.cand_style == "single_wrap" {
                col = col.push(
                    text("单行折行形态不显示拼音串：候选栏保持固定宽度上限，一行放不下时折到下一行（输入内容仍以组字串显示在光标处）。")
                        .size(12)
                        .color(u.muted),
                );
            }
        }
        col = col.push(input_field(
            "显示 Emoji",
            checkbox(self.draft.emoji)
                .label("显示 Emoji 候选")
                .style(checkbox_style)
                .on_toggle(Message::Emoji)
                .into(),
            u,
        ));

        // 字号与字体
        col = col.push(sub_title("字号与字体", u));
        col = col.push(
            row![
                pick_field("每页候选数", page_opts, &self.draft.page, Message::Page, u),
                pick_field("字号", size_opts, &self.draft.font_px, Message::FontPx, u),
            ]
            .spacing(18),
        );
        col = col.push(
            row![
                pick_field("字重", weight_opts, &self.draft.font_weight, Message::FontWeight, u),
                container(Space::new()).width(Length::FillPortion(1)),
            ]
            .spacing(18),
        );
        col = col.push(
            row![
                pick_field(
                    "中文字体",
                    self.font_options(&self.draft.font_cn),
                    &self.draft.font_cn,
                    Message::FontCn,
                    u,
                ),
                pick_field(
                    "拼音字体",
                    self.font_options(&self.draft.font_py),
                    &self.draft.font_py,
                    Message::FontPy,
                    u,
                ),
            ]
            .spacing(18),
        );
        col = col.push(
            text("「中文字体」用于候选词、序号与提示；「拼音字体」用于候选窗里的组字串；默认均为 Microsoft YaHei UI。上方预览会立刻按所选字体渲染，点「应用」或「确定」后候选窗才会换字体并保存生效。")
                .size(12)
                .color(u.muted),
        );

        // 配色
        col = col.push(sub_title("配色", u));
        col = col.push(input_field(
            "选中底色",
            checkbox(self.draft.sel_fill)
                .label("显示选中底色（关闭后只靠序号、加粗与下划线标识选中项；颜色仍保留）")
                .style(checkbox_style)
                .on_toggle(Message::SelFill)
                .into(),
            u,
        ));
        col = col.push(
            column![
                color_field(
                    "选中底色",
                    3,
                    &SEL_BG_OPTS,
                    &self.draft.sel_bg,
                    parse_hex_color("#FBEDE9").unwrap_or(u.paper),
                    Message::SelBg,
                    self.color_edit == Some(3),
                    u,
                ),
                color_field(
                    "选中下划线色",
                    4,
                    &SEL_LINE_OPTS,
                    &self.draft.sel_line,
                    u.accent,
                    Message::SelLine,
                    self.color_edit == Some(4),
                    u,
                ),
                color_field(
                    "候选背景色",
                    0,
                    &CAND_BG_OPTS,
                    &self.draft.cand_bg,
                    u.paper,
                    Message::CandBg,
                    self.color_edit == Some(0),
                    u,
                ),
                color_field(
                    "候选文字色",
                    1,
                    &CAND_TEXT_OPTS,
                    &self.draft.cand_text,
                    u.txt,
                    Message::CandText,
                    self.color_edit == Some(1),
                    u,
                ),
                color_field(
                    "强调色",
                    2,
                    &CAND_HL_OPTS,
                    &self.draft.cand_hl,
                    u.accent,
                    Message::CandHl,
                    self.color_edit == Some(2),
                    u,
                ),
            ]
            .spacing(8),
        );
        if let Some(k) = self.color_edit {
            col = col.push(self.color_edit_row(k, u));
        }
        col = col.push(
            text("「自动」跟随系统明暗使用素笺底色；「选中底色」和「选中下划线色」可单独指定选中项底色与红线颜色，点「自定义…」可填任意 #RRGGBB，随时可「恢复自动」。改背景色时若文字保持「自动」，会自动匹配墨色或纸白。上方预览即时反映，点「应用」或「确定」后保存生效。")
                .size(12)
                .color(u.muted),
        );
        card(col.into(), u)
    }

    /// 自定义颜色编辑行：输入 #RRGGBB、色块预览、使用 / 恢复自动 / 关闭。
    fn color_edit_row(&self, k: u8, u: Ui) -> Element<'_, Message> {
        let name = match k {
            0 => "候选背景色",
            1 => "候选文字色",
            2 => "强调色",
            3 => "选中底色",
            _ => "选中下划线色",
        };
        let preview = parse_hex_color(&self.color_edit_text).unwrap_or(Color::TRANSPARENT);
        let sw = container(Space::new().width(Length::Fixed(20.0)).height(Length::Fixed(20.0)))
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(preview)),
                border: Border { color: u.border, width: 1.0, radius: 4.0.into() },
                ..Default::default()
            });
        let auto_msg = match k {
            0 => Message::CandBg("auto".into()),
            1 => Message::CandText("auto".into()),
            2 => Message::CandHl("auto".into()),
            3 => Message::SelBg("auto".into()),
            _ => Message::SelLine("auto".into()),
        };
        let mut r = row![
            text(format!("自定义{}", name)).size(13).color(u.txt),
            text_input("#RRGGBB", &self.color_edit_text)
                .on_input(Message::ColorEditInput)
                .padding([7, 10])
                .size(13)
                .width(Length::Fixed(130.0))
                .style(text_input_style),
            sw,
            button(text("使用此颜色").size(12))
                .padding([5, 12])
                .style(primary_button)
                .on_press(Message::ColorApply),
            button(text("恢复自动").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press(auto_msg),
            button(text("关闭").size(12))
                .padding([5, 12])
                .style(ghost_button)
                .on_press(Message::ColorEditCancel),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if !self.color_edit_err.is_empty() {
            r = r.push(text(self.color_edit_err.clone()).size(12).color(u.warn));
        }
        container(r).width(Length::Fill).into()
    }

    /// 外观主题：跟随系统 / 浅色 / 深色（下拉选择，选中即预览，应用后才落盘）。
    fn view_appearance(&self, u: Ui) -> Element<'_, Message> {
        let sys_dark = self.sys_dark;
        let theme_opts: Vec<Opt<String>> = THEMES
            .iter()
            .map(|&(id, title, _)| Opt::new(id.to_string(), title.to_string()))
            .collect();
        let desc = THEMES
            .iter()
            .find(|(id, _, _)| *id == self.draft.theme)
            .map(|(_, _, d)| *d)
            .unwrap_or("");
        let opacity_opts: Vec<Opt<u32>> = (85..=100)
            .step_by(5)
            .map(|n| Opt::new(n, format!("{}%", n)))
            .collect();
        let cur_op = self.draft.cand_opacity.clamp(85, 100);
        let col = column![
            card_head("外观", u, CardKind::AppearanceCard),
            row![
                pick_field("外观主题", theme_opts, &self.draft.theme, Message::Theme, u),
                pick_field("候选窗不透明度", opacity_opts, &cur_op, Message::CandOpacity, u),
            ]
            .spacing(18),
            text(format!(
                "{}。当前系统：{}；深色同时作用于候选窗、状态栏与设置界面。不透明度（85%–100%）仅作用于候选窗，状态栏与设置界面始终不透明。",
                desc,
                if sys_dark { "深色" } else { "浅色" }
            ))
            .size(12)
            .color(u.muted),
            input_field(
                "候选窗投影",
                checkbox(self.draft.cand_shadow)
                    .label("显示窗口阴影（关闭后窗边无阴影）")
                    .style(checkbox_style)
                    .on_toggle(Message::CandShadow)
                    .into(),
                u,
            ),
            text("外观改动在上方实时预览；点「应用」或「确定」后保存生效。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(10);
        card(col.into(), u)
    }

    /// 一行热键：勾选开关 + 标题 + 当前键位 + 「改键」按钮 + 一句说明。
    fn hot_row(&self, idx: usize, u: Ui) -> Element<'_, Message> {
        let act = &HOT_ACTS[idx];
        let recording = self.recording == Some(idx);
        let busy = self.hot_busy.contains(&idx);
        let key_txt = if recording {
            "请按下新组合…".to_string()
        } else if busy {
            format!("{}（被占用）", pretty_hot(&self.draft.hot_key[idx]))
        } else {
            pretty_hot(&self.draft.hot_key[idx])
        };
        let rec_msg = if recording { Message::CancelRecord } else { Message::HotRecord(idx) };
        let enabled = self.draft.hot_on[idx];
        column![
            row![
                checkbox(enabled).label(act.title).style(checkbox_style).on_toggle(move |v| Message::HotToggle(idx, v)),
                Space::new().width(Length::Fill),
                text(key_txt).size(13).color(if recording { u.accent } else if busy { u.warn } else { u.txt }),
                button(text(if recording { "取消录制" } else { "改键" }).size(12))
                    .padding([5, 12])
                    .style(secondary_button)
                    .on_press(rec_msg),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
            text(act.desc).size(12).color(u.muted),
        ]
        .spacing(2)
        .into()
    }

    fn view_shortcuts(&self, u: Ui) -> Element<'_, Message> {
        let mut col = column![
            card_head("全局快捷键", u, CardKind::Shortcuts),
            text("勾选即启用，点「改键」后按下新的组合即可；未勾选的热键不占用任何按键。录制时会实时检测与 Zime 内部及系统/其他程序的冲突。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(10);
        if !self.hot_busy.is_empty() {
            let names: Vec<String> = self
                .hot_busy
                .iter()
                .map(|&i| format!("{}（{}）", HOT_ACTS[i].title, pretty_hot(&self.draft.hot_key[i])))
                .collect();
            col = col.push(
                text(format!(
                    "检测到 {} 组已启用快捷键被其他程序占用：{}。点对应行的「改键」换一组，或关闭该开关。",
                    names.len(),
                    names.join("、")
                ))
                .size(12)
                .color(u.warn),
            );
        }
        if !self.hot_note.is_empty() {
            col = col.push(text(self.hot_note.clone()).size(12).color(u.warn));
        }
        for i in 0..HOT_N {
            col = col.push(self.hot_row(i, u));
            if HOT_ACTS[i].id == "voice" {
                // 语音触发方式：只影响热键；状态栏麦克风按钮始终是点击开始 / 再点结束
                let opts = vec![
                    Opt::new("hold".to_string(), "按住说话，松手结束".to_string()),
                    Opt::new("toggle".to_string(), "按一下开始，再按一下结束".to_string()),
                ];
                col = col.push(pick_field(
                    "语音模式",
                    opts,
                    &self.draft.voice_mode,
                    Message::VoiceMode,
                    u,
                ));
            }
        }
        if self.recording.is_some() {
            col = col.push(
                text("请按下新的快捷键组合（需含 Ctrl / Alt / Shift / Win 之一，可加字母、数字、方向键、F1–F24 等），Esc 取消。")
                    .size(12)
                    .color(u.accent),
            );
        } else if !self.service_ok {
            col = col.push(
                text("后台服务未运行：点击右上角「服务未运行 · 点击启动」即可启动（第一次输入时也会自动拉起）。")
                    .size(12)
                    .color(u.warn),
            );
        } else {
            col = col.push(
                text("若某组键显示「被占用」，说明别的程序先注册了它；换一组或关闭开关，应用失败时会保留原键位。")
                    .size(12)
                    .color(u.muted),
            );
        }
        card(col.into(), u)
    }

    /// 服务端只读探测某组合的占用情况：0 空闲 / 1 被其他程序占用 / 2 本服务已注册 / 3 非法。
    fn hot_probe(spec: &str) -> u8 {
        match server_request(&format!("HOTCHECK {}", hex_or_dash(spec))) {
            Some(r) => r
                .trim()
                .strip_prefix("OK hotcheck ")
                .and_then(|v| v.trim().parse::<u8>().ok())
                .unwrap_or(0),
            None => 0,
        }
    }

    /// 重新探测所有已启用全局热键的外部占用情况（进入快捷键页 / 改开关时调用）。
    fn refresh_hot_conflicts(&mut self) {
        self.hot_busy.clear();
        if !self.service_ok {
            return;
        }
        for i in 0..HOT_N {
            if self.draft.hot_on[i] && Self::hot_probe(&self.draft.hot_key[i]) == 1 {
                self.hot_busy.push(i);
            }
        }
    }

    /// 草稿内部的快捷键冲突：命中另一个已启用的全局动作或输入法切换键时返回占用者。
    fn hot_draft_conflict(&self, spec: &str, for_idx: Option<usize>) -> Option<String> {
        for i in 0..HOT_N {
            if Some(i) != for_idx && self.draft.hot_on[i] && self.draft.hot_key[i] == spec {
                return Some(format!("全局快捷键「{}」", HOT_ACTS[i].title));
            }
        }
        for (s, k) in &self.draft.im_hot {
            if k == spec {
                let name = self
                    .ims
                    .iter()
                    .find(|r| r.spec.eq_ignore_ascii_case(s))
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| s.clone());
                return Some(format!("输入法「{}」的切换快捷键", name));
            }
        }
        None
    }

    /// 录制输入法切换快捷键时的冲突检查：命中另一个输入法或已启用的全局动作时返回占用者。
    fn im_hot_conflict(&self, key: &str, for_spec: &str) -> Option<String> {
        if let Some((s, _)) = self
            .draft
            .im_hot
            .iter()
            .find(|(s, k)| k == key && !s.eq_ignore_ascii_case(for_spec))
        {
            let name = self
                .ims
                .iter()
                .find(|r| r.spec.eq_ignore_ascii_case(s))
                .map(|r| r.name.clone())
                .unwrap_or_else(|| s.clone());
            return Some(format!("输入法「{}」", name));
        }
        for i in 0..HOT_N {
            if self.draft.hot_on[i] && self.draft.hot_key[i] == key {
                return Some(format!("全局快捷键「{}」", HOT_ACTS[i].title));
            }
        }
        None
    }

    /// 输入法管理器：一款输入法的卡片行。
    fn im_row(&self, idx: usize, u: Ui) -> Element<'_, Message> {
        let r = &self.ims[idx];
        let n = self.ims.len();
        let recording = self
            .im_recording
            .as_ref()
            .map(|s| s.eq_ignore_ascii_case(&r.spec))
            .unwrap_or(false);
        let hot_key = self
            .draft
            .im_hot
            .iter()
            .find(|(s, _)| s.eq_ignore_ascii_case(&r.spec))
            .map(|(_, k)| k.clone());
        let badge = container(text(format!("{}", idx + 1)).size(12).color(u.muted))
            .padding([2, 8])
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(u.hover)),
                border: Border { color: u.border, width: 1.0, radius: 6.0.into() },
                ..Default::default()
            });
        let mut top = row![badge, text(r.name.clone()).size(13).color(u.txt)]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        if r.default {
            top = top.push(im_tag("默认", u.ok));
        }
        if r.active {
            top = top.push(im_tag("使用中", u.accent));
        }
        top = top.push(text(if r.tip { "文本服务" } else { "键盘布局" }).size(12).color(u.muted));
        top = top
            .push(Space::new().width(Length::Fill))
            .push(
                button(text("上移").size(12))
                    .padding([4, 10])
                    .style(secondary_button)
                    .on_press_maybe(if idx > 0 { Some(Message::ImUp(idx)) } else { None }),
            )
            .push(
                button(text("下移").size(12))
                    .padding([4, 10])
                    .style(secondary_button)
                    .on_press_maybe(if idx + 1 < n { Some(Message::ImDown(idx)) } else { None }),
            );
        // Zime 自身与最后一项不允许删除（服务端也会拒绝）
        let can_del = !r.me && n > 1;
        top = top.push(
            button(text("删除").size(12))
                .padding([4, 10])
                .style(danger_button)
                .on_press_maybe(if can_del {
                    Some(Message::ImDeleteAsk(r.spec.clone()))
                } else {
                    None
                }),
        );

        let key_txt = if recording {
            "请按下新组合…".to_string()
        } else if let Some(k) = &hot_key {
            pretty_hot(k)
        } else {
            "未设置".to_string()
        };
        let key_col = if recording {
            u.accent
        } else if hot_key.is_some() {
            u.txt
        } else {
            u.muted
        };
        let rec_msg = if recording {
            Message::CancelRecord
        } else {
            Message::ImRecord(r.spec.clone())
        };
        let rec_label = if recording {
            "取消录制"
        } else if hot_key.is_some() {
            "改键"
        } else {
            "设置快捷键"
        };
        let mut bottom = row![
            text("切换快捷键".to_string()).size(12).color(u.muted),
            text(key_txt).size(12).color(key_col),
            button(text(rec_label).size(12))
                .padding([4, 10])
                .style(secondary_button)
                .on_press(rec_msg),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if hot_key.is_some() && !recording {
            bottom = bottom.push(
                button(text("清除").size(12))
                    .padding([4, 10])
                    .style(secondary_button)
                    .on_press(Message::ImClearHot(r.spec.clone())),
            );
        }
        bottom = bottom.push(Space::new().width(Length::Fill));
        bottom = bottom.push(
            button(text("立即切换").size(12))
                .padding([4, 10])
                .style(secondary_button)
                .on_press_maybe(if r.active {
                    None
                } else {
                    Some(Message::ImSwitch(r.spec.clone()))
                }),
        );
        if r.default {
            bottom = bottom.push(text("当前默认").size(12).color(u.ok));
        } else {
            bottom = bottom.push(
                button(text("设为默认").size(12))
                    .padding([4, 10])
                    .style(secondary_button)
                    .on_press(Message::ImDefault(r.spec.clone())),
            );
        }
        let bg = u.hover;
        let bd = u.border;
        let confirming = self
            .im_del_confirm
            .as_ref()
            .map(|s| s.eq_ignore_ascii_case(&r.spec))
            .unwrap_or(false);
        let mut inner = column![top, bottom].spacing(6);
        if confirming {
            inner = inner.push(
                row![
                    text(format!(
                        "确定从系统移除「{}」？移除后需重新安装或在 Windows 设置里重新添加才能恢复。",
                        r.name
                    ))
                    .size(12)
                    .color(u.warn),
                    Space::new().width(Length::Fill),
                    button(text("确认删除").size(12))
                        .padding([4, 10])
                        .style(danger_button)
                        .on_press(Message::ImDelete(r.spec.clone())),
                    button(text("取消").size(12))
                        .padding([4, 10])
                        .style(secondary_button)
                        .on_press(Message::ImDeleteCancel),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        container(inner)
            .padding([8, 10])
            .width(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                ..Default::default()
            })
            .into()
    }

    /// 输入法管理器标签页：系统输入法顺序、默认输入法与每款输入法的切换快捷键。
    fn view_input_methods(&self, u: Ui) -> Element<'_, Message> {
        let mut col = column![
            section_title("输入法管理器", u),
            text("下面的顺序就是 Win + 空格 的切换顺序。可调整顺序、设为默认、录制全局切换键或移除不用的输入法；除「立即切换」外，均点「应用」或「确定」后生效。")
                .size(12)
                .color(u.muted),
        ]
        .spacing(10);
        if !self.ims_loaded || self.ims.is_empty() {
            col = col.push(
                text(if self.service_ok {
                    "正在读取系统输入法列表…（若一直为空，点「刷新列表」）"
                } else {
                    "后台服务未运行，暂时读不到输入法列表；请点击右上角「服务未运行 · 点击启动」。"
                })
                .size(12)
                .color(u.muted),
            );
        } else {
            for i in 0..self.ims.len() {
                col = col.push(self.im_row(i, u));
            }
        }
        col = col.push(section_title("已移除的输入法", u));
        if self.removed_ims.is_empty() {
            col = col.push(
                text("没有被移除的输入法。删除后的输入法会记在这里，可随时恢复到系统列表。")
                    .size(12)
                    .color(u.muted),
            );
        } else {
            col = col.push(
                text("下面这些输入法曾从系统输入法列表里移除（程序未卸载）。点「恢复」会按原来的位置插回列表并刷新系统。")
                    .size(12)
                    .color(u.muted),
            );
            for r in &self.removed_ims {
                let bd = u.border;
                let bg = u.hover;
                let confirming = self
                    .im_restore_confirm
                    .as_ref()
                    .map(|s| s.eq_ignore_ascii_case(&r.spec))
                    .unwrap_or(false);
                let utc_txt = if r.utc.is_empty() {
                    String::new()
                } else {
                    format!("移除于 {}", r.utc)
                };
                let mut inner = column![row![
                    text(r.name.clone()).size(13).color(u.txt),
                    text(format!("原第 {} 位", r.order)).size(12).color(u.muted),
                    Space::new().width(Length::Fill),
                    text(utc_txt).size(12).color(u.muted),
                    button(text("恢复").size(12))
                        .padding([4, 10])
                        .style(secondary_button)
                        .on_press(Message::ImRestoreAsk(r.spec.clone())),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center)]
                .spacing(6);
                if confirming {
                    inner = inner.push(
                        row![
                            text(format!("确定把「{}」恢复到系统输入法列表？", r.name))
                                .size(12)
                                .color(u.warn),
                            Space::new().width(Length::Fill),
                            button(text("确认恢复").size(12))
                                .padding([4, 10])
                                .style(primary_button)
                                .on_press(Message::ImRestore(r.spec.clone())),
                            button(text("取消").size(12))
                                .padding([4, 10])
                                .style(secondary_button)
                                .on_press(Message::ImRestoreCancel),
                        ]
                        .spacing(8)
                        .align_y(iced::Alignment::Center),
                    );
                }
                col = col.push(
                    container(inner)
                        .padding([8, 10])
                        .width(Length::Fill)
                        .style(move |_: &Theme| container::Style {
                            background: Some(Background::Color(bg)),
                            border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                            ..Default::default()
                        }),
                );
            }
        }
        if self.im_recording.is_some() {
            col = col.push(
                text("请按下新的快捷键组合（需含 Ctrl / Alt / Shift / Win 之一，可加字母、数字、方向键、F1–F24 等），Esc 取消。")
                    .size(12)
                    .color(u.accent),
            );
        }
        if !self.im_note.is_empty() {
            col = col.push(text(self.im_note.clone()).size(12).color(u.warn));
        }
        col = col.push(
            row![button(text("刷新列表").size(12))
                .padding([5, 12])
                .style(secondary_button)
                .on_press(Message::ReloadIms)]
            .spacing(8),
        );
        col = col.push(
            text("快捷键全局生效，被占用时换一组即可；「删除」只从系统输入法列表移除，不卸载程序，且不能删 Zime 自身或最后一项。误删可在 Windows 设置 → 时间和语言 → 语言和区域重新添加。")
                .size(12)
                .color(u.muted),
        );
        card(col.into(), u)
    }

    /// 输入时的固定按键（不可改，给用户当速查表）。
    fn view_keys_help(&self, u: Ui) -> Element<'_, Message> {
        let rows: [(&str, &str); 8] = [
            ("Shift", "切换中 / 英文"),
            ("Tab / Shift+Tab", "在当前页候选间切换选中项"),
            ("← →", "在拼音串内移动光标，可插入/删除/修改拼音"),
            ("空格 / 回车", "选中的候选上屏（默认第一候选）"),
            ("数字 1–9", "选对应候选上屏"),
            ("↑ ↓ / - = / 滚轮", "上一页 / 下一页"),
            ("Esc", "取消当前输入"),
            ("Backspace", "删除拼音串光标前一个字母"),
        ];
        let mut col = column![section_title("输入时按键", u)].spacing(8);
        for (k, v) in rows {
            col = col.push(
                row![
                    text(k.to_string()).size(12).color(u.txt),
                    Space::new().width(Length::Fill),
                    text(v.to_string()).size(12).color(u.muted),
                ]
                .width(Length::Fill),
            );
        }
        card(col.into(), u)
    }
}

/// `ctrl+alt+a` → `Ctrl + Alt + A`
fn pretty_hot(spec: &str) -> String {
    spec.split('+')
        .filter(|p| !p.trim().is_empty())
        .map(|p| match p.trim() {
            "ctrl" => "Ctrl".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "win" => "Win".to_string(),
            other => other.to_ascii_uppercase(),
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// 录制：把 iced 的按键事件转成服务端认识的 `ctrl+alt+a` 写法；修饰键单独按下时返回 None。
fn key_to_spec(key: &Key, mods: Modifiers) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if mods.control() {
        parts.push("ctrl".into());
    }
    if mods.alt() {
        parts.push("alt".into());
    }
    if mods.shift() {
        parts.push("shift".into());
    }
    if mods.logo() {
        parts.push("win".into());
    }
    let k: String = match key {
        Key::Character(s) => {
            let c = s.chars().next()?;
            if !c.is_ascii_alphanumeric() {
                return None;
            }
            c.to_ascii_lowercase().to_string()
        }
        Key::Named(n) => match n {
            Named::F1 => "f1".into(),
            Named::F2 => "f2".into(),
            Named::F3 => "f3".into(),
            Named::F4 => "f4".into(),
            Named::F5 => "f5".into(),
            Named::F6 => "f6".into(),
            Named::F7 => "f7".into(),
            Named::F8 => "f8".into(),
            Named::F9 => "f9".into(),
            Named::F10 => "f10".into(),
            Named::F11 => "f11".into(),
            Named::F12 => "f12".into(),
            Named::F13 => "f13".into(),
            Named::F14 => "f14".into(),
            Named::F15 => "f15".into(),
            Named::F16 => "f16".into(),
            Named::F17 => "f17".into(),
            Named::F18 => "f18".into(),
            Named::F19 => "f19".into(),
            Named::F20 => "f20".into(),
            Named::F21 => "f21".into(),
            Named::F22 => "f22".into(),
            Named::F23 => "f23".into(),
            Named::F24 => "f24".into(),
            Named::ArrowUp => "up".into(),
            Named::ArrowDown => "down".into(),
            Named::ArrowLeft => "left".into(),
            Named::ArrowRight => "right".into(),
            Named::Space => "space".into(),
            Named::Tab => "tab".into(),
            Named::Enter => "enter".into(),
            Named::Insert => "insert".into(),
            Named::Delete => "delete".into(),
            Named::Home => "home".into(),
            Named::End => "end".into(),
            Named::PageUp => "pgup".into(),
            Named::PageDown => "pgdn".into(),
            _ => return None,
        },
        _ => return None,
    };
    if parts.is_empty() {
        return None; // 至少一个修饰键
    }
    parts.push(k);
    Some(parts.join("+"))
}

fn label_of(key: &str) -> &'static str {
    if let Some(rest) = key.strip_prefix("hot_") {
        let (id, is_key) = match rest.strip_suffix("_key") {
            Some(id) => (id, true),
            None => (rest, false),
        };
        if hot_act_index(id).is_some() {
            return match (id, is_key) {
                ("shot", false) => "截图开关",
                ("shot", true) => "截图快捷键",
                ("trad", false) => "简繁开关",
                ("trad", true) => "简繁快捷键",
                (_, false) => "快捷键开关",
                (_, true) => "快捷键",
            };
        }
    }
    match key {
        "page" => "每页候选数",
        "schema" => "输入方案",
        "emoji" => "Emoji",
        "layout" => "排列方向",
        "fuzzy" => "模糊音",
        "theme" => "外观主题",
        "cand_opacity" => "候选窗不透明度",
        "cand_shadow" => "候选窗投影",
        "fontsize" => "候选窗字号",
        "fontweight" => "候选窗字重",
        "cand_bg" => "候选背景色",
        "cand_text" => "候选文字颜色",
        "cand_hl" => "强调色",
        "sel_bg" => "选中底色",
        "sel_line" => "选中下划线色",
        "cand_style" => "候选窗形态",
        "single_py" => "单行显示拼音",
        "sel_fill" => "选中候选浅底",
        "font_cn" => "中文字体",
        "font_py" => "拼音字体",
        "sym_mid" => "对称符号后光标居中",
        "punct_map" => "自定义标点键",
        "bar_auto_hide" => "状态栏自动隐藏",
        "bar_hide_secs" => "状态栏隐藏等待时长",
        "bar_show" => "状态栏按钮",
        "ascii" => "英文输入",
        "full" => "全角字符",
        "punct" => "英文标点",
        "trad" => "繁体中文",
        "autostart" => "开机自启",
        "update_auto" => "启动后自动检查更新",
        "voice_provider" => "云端识别供应商",
        "voice_base_url" => "接口地址",
        "voice_model" => "模型名",
        "voice_key" => "API Key",
        "cloud_agree" => "同意发送音频到云端",
        "voice_mode" => "语音触发方式",
        "learn" => "用户词典学习",
        "syncdir" => "同步目录",
        "im_hot" => "输入法切换快捷键",
        _ => "设置",
    }
}

fn describe_err(key: &str, resp: &str) -> String {
    if resp.contains("hotkey busy") {
        format!("{}：已被其他程序占用，已保留原键位", label_of(key))
    } else if resp.contains("im_hot dupkey") {
        format!("{}：与另一款输入法的快捷键重复", label_of(key))
    } else if resp.contains("im_hot badspec") {
        format!("{}：组合无效或输入法不可用", label_of(key))
    } else if resp.contains("hotkey badspec") {
        format!("{}：组合无效（需至少一个修饰键）", label_of(key))
    } else if resp.starts_with("ERR theme") {
        format!("{}：取值无效（可选 auto / light / dark）", label_of(key))
    } else if resp.starts_with("ERR fontsize") {
        format!("{}：取值超出范围（15–32）", label_of(key))
    } else if resp.starts_with("ERR fontweight") {
        format!("{}：字重不受支持（400 / 500 / 600 / 700）", label_of(key))
    } else if resp.starts_with("ERR cand_style") {
        format!("{}：取值无效（可选 double / single / single_wrap / panel）", label_of(key))
    } else if resp.starts_with("ERR single_py") {
        format!("{}：取值无效（可选 0 / 1）", label_of(key))
    } else if resp.starts_with("ERR sel_fill") {
        format!("{}：取值无效（可选 0 / 1）", label_of(key))
    } else if resp.starts_with("ERR font_family") {
        format!("{}：字体名无效（不能为空、不超过 64 字符且不含控制字符）", label_of(key))
    } else if resp.starts_with("ERR sym_mid") {
        format!("{}：取值无效（可选 0 / 1）", label_of(key))
    } else if resp.starts_with("ERR punct_map") {
        format!("{}：映射内容无效", label_of(key))
    } else if resp.starts_with("ERR bar_auto_hide") {
        format!("{}：取值无效（可选 0 / 1）", label_of(key))
    } else if resp.starts_with("ERR bar_hide_secs") {
        format!("{}：请输入 1–3600 之间的整数（秒）", label_of(key))
    } else if resp.starts_with("ERR cand_opacity") {
        format!("{}：取值超出范围（85–100）", label_of(key))
    } else if resp.starts_with("ERR cand_shadow") {
        format!("{}：取值无效（可选 0 / 1）", label_of(key))
    } else if resp.starts_with("ERR bar_show") {
        format!(
            "{}：按钮清单无效（至少保留一个，可选 ascii / full / punct / trad / shot / voice / settings）",
            label_of(key)
        )
    } else if resp.starts_with("ERR cand_") {
        format!("{}：颜色写法无效（需 #RRGGBB）", label_of(key))
    } else if resp.starts_with("ERR voice_url") {
        format!("{}：需以 http:// 或 https:// 开头", label_of(key))
    } else if resp.starts_with("ERR voice_provider") {
        format!("{}：取值无效（可选 none / openai）", label_of(key))
    } else if resp.starts_with("ERR voice_key") {
        format!("{}：加密保存失败", label_of(key))
    } else if let Some(hex) = resp.strip_prefix("ERR autostart") {
        let detail = unhex_or_empty(hex.trim());
        if detail.is_empty() {
            format!("{}：写入系统启动项失败，已保留原设置", label_of(key))
        } else {
            format!("{}：写入系统启动项失败（{}），已保留原设置", label_of(key), detail)
        }
    } else if let Some(hex) = resp.strip_prefix("ERR learn") {
        let detail = unhex_or_empty(hex.trim());
        if detail.is_empty() {
            format!("{}：切换失败，已保留原设置", label_of(key))
        } else {
            format!("{}：切换失败（{}），已保留原设置", label_of(key), detail)
        }
    } else if resp.starts_with("ERR syncdir") {
        format!("{}：需要填写完整路径（例如 D:\\ZimeSync）", label_of(key))
    } else {
        format!("{}：{}", label_of(key), resp)
    }
}

/// 给「Zime 设置」窗口的标题栏设置深浅（DWM 属性 20；旧版 Win10 回退属性 19）。
/// 找不到窗口（尚未创建）时返回 false，下次轮询再试。
fn apply_titlebar_dark(dark: bool) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), windows::core::w!("Zime 设置")) }) else {
        return false;
    };
    if hwnd.0.is_null() {
        return false;
    }
    let val: i32 = if dark { 1 } else { 0 };
    let r = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(20),
            &val as *const _ as *const core::ffi::c_void,
            4,
        )
    };
    if r.is_ok() {
        return true;
    }
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(19),
            &val as *const _ as *const core::ffi::c_void,
            4,
        )
    }
    .is_ok()
}

/// 当前本地时间 `YYYY-MM-DD HH:MM`（更新页「上次检查」用）。
fn now_local_hm() -> String {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute)
}

/// 自定义颜色编辑框的初始示例值（当前为「自动」时预填）。
fn default_hex(kind: u8) -> &'static str {
    match kind {
        0 => "#FFFFFF",
        1 => "#1F2328",
        2 => "#C2462C",
        3 => "#FBEDE9",
        _ => "#C2462C",
    }
}

/// `#RRGGBB` → iced Color；非法返回 None。
fn parse_hex_color(s: &str) -> Option<Color> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()?;
    let g = u8::from_str_radix(&t[2..4], 16).ok()?;
    let b = u8::from_str_radix(&t[4..6], 16).ok()?;
    Some(Color::from_rgb8(r, g, b))
}

// ---------------------------------------------------------------- 预览度量与画布
// 以下常量与 `crates/zime-server/src/window.rs` 的 `T`（96 DPI 设计像素）逐一对应；
// 96 DPI 下真实窗的 `sc(v) == v`，预览用同一套数值排布即可与真实候选窗逐像素对齐。

/// 候选窗圆角（设计 12）
const PV_WIN_RADIUS: f32 = 12.0;
/// 双行/单行最小宽度、最大宽度、截断渐隐宽度
const PV_MIN_W: f32 = 288.0;
const PV_MAX_W: f32 = 452.0;
const PV_FADE_W: f32 = 24.0;
/// 候选项高度、项间距（非首项左内边距 / 末尾右内边距）、序号与词条间距
const PV_ITEM_H: f32 = 32.0;
/// 候选项圆角（与服务端 window.rs T::ITEM_RADIUS 一致）
const PV_ITEM_RADIUS: f32 = 8.0;
const PV_ITEM_PAD_X: f32 = 8.0;
const PV_WORD_GAP: f32 = 4.0;
/// 「更多」按钮：命中区 28×28，与内容最小间距 4
const PV_MORE: f32 = 28.0;
const PV_MORE_ML: f32 = 4.0;
// 双行：上 8 / 左 12 / 右 10 / 下 6，组字串行高 20，行距 2，候选行高 34
const PV_D_PAD_T: f32 = 8.0;
const PV_D_PAD_L: f32 = 12.0;
const PV_D_PAD_R: f32 = 10.0;
const PV_D_PAD_B: f32 = 6.0;
const PV_D_TOP_H: f32 = 20.0;
const PV_D_GAP: f32 = 2.0;
const PV_D_ROW_H: f32 = 34.0;
// 单行：上 6 / 左 12 / 右 10 / 下 6，行高 32
const PV_S_PAD_T: f32 = 6.0;
const PV_S_PAD_L: f32 = 12.0;
const PV_S_PAD_R: f32 = 10.0;
const PV_S_PAD_B: f32 = 6.0;
const PV_S_ROW_H: f32 = 32.0;
// 展开面板：固定宽 392，5 列、格间隙 2、左右内边距 8、格内边距 6，底栏高 36（与网格间距 4）
const PV_P_W: f32 = 392.0;
const PV_P_PAD_T: f32 = 8.0;
const PV_P_PAD_X: f32 = 8.0;
const PV_P_GRID_GAP: f32 = 2.0;
const PV_P_COLS: usize = 5;
const PV_P_CELL_PAD: f32 = 6.0;
const PV_P_FOOT_H: f32 = 36.0;
const PV_P_FOOT_MT: f32 = 4.0;
const PV_P_PGBTN: f32 = 24.0;
// 竖向：行高 34、内边距 4/6、列宽至少 104、翻页区高 26
const PV_V_ROW_H: f32 = 34.0;
const PV_V_PAD_X: f32 = 6.0;
const PV_V_PAD_Y: f32 = 4.0;
const PV_V_MIN_W: f32 = 104.0;
const PV_V_PAGER_H: f32 = 26.0;
/// 组字串光标：设计宽 1.2px（100% DPI 取 1 物理像素），高 12
const PV_CARET_W: f32 = 1.0;
const PV_CARET_H: f32 = 12.0;
/// 组字串示例（与「你好」对应）
const PV_SPELLING: &str = "nihao";

/// GDI 量宽：与真实候选窗 `window.rs` 的 `tw(hdc, hfont, s)` 同源——
/// 用与「外观 → 中文字体 / 拼音字体」相同的字体族、像素高（负高度）与字重创建 HFONT，
/// `GetTextExtentPoint32W` 取整数像素宽（宽字族如楷体_GB2312 全角 16px/字、加粗 17px/字，
/// 雅黑 15px/字且加粗不增量，只有实测才能与真实窗排布一致）。
/// 缓存 DC、字体句柄与字符串量宽结果，视图每帧重算的开销可忽略。
mod gdi_tw {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        CreateFontW, GetDC, GetTextExtentPoint32W, SelectObject, CLEARTYPE_QUALITY,
        CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FIXED_PITCH, HDC, HFONT,
        OUT_DEFAULT_PRECIS,
    };

    struct Ctx {
        dc: HDC,
        fonts: HashMap<(i32, u32, u8, String), HFONT>,
        widths: HashMap<(i32, u32, u8, String, String), i32>,
    }

    thread_local! {
        static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn make_font(px: i32, weight: u32, kind: u8, face: &str) -> HFONT {
        let wface = wide_nul(face);
        let (w, pitch) = if kind == 1 {
            (500, FIXED_PITCH.0 as u32)
        } else {
            (weight as i32, DEFAULT_PITCH.0 as u32)
        };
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
                CLEARTYPE_QUALITY,
                pitch,
                PCWSTR(wface.as_ptr()),
            )
        }
    }

    /// 量宽：`kind` 0 = 中文字体族（字重按 `weight`），1 = 等宽 Consolas（固定 500，FIXED_PITCH），
    /// 2 = 拼音字体族（字重按 `weight`）。空串返回 0；GDI 取不到时按 1em/字 兜底。
    pub fn width(s: &str, px: i32, weight: u32, kind: u8, face: &str) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let px = px.max(8);
        let key = (px, weight, kind, face.to_string(), s.to_string());
        CTX.with(|cell| {
            let mut b = cell.borrow_mut();
            if b.is_none() {
                let dc = unsafe { GetDC(None) };
                *b = Some(Ctx { dc, fonts: HashMap::new(), widths: HashMap::new() });
            }
            let c = b.as_mut().unwrap();
            if let Some(&w) = c.widths.get(&key) {
                return w as f32;
            }
            let fkey = (px, weight, kind, face.to_string());
            let f = match c.fonts.get(&fkey) {
                Some(&f) => f,
                None => {
                    let f = make_font(px, weight, kind, face);
                    c.fonts.insert(fkey, f);
                    f
                }
            };
            let mut size = SIZE::default();
            let wv: Vec<u16> = s.encode_utf16().collect();
            unsafe {
                let old = SelectObject(c.dc, f.into());
                let _ = GetTextExtentPoint32W(c.dc, &wv, &mut size);
                SelectObject(c.dc, old);
            }
            let cx = if size.cx > 0 { size.cx } else { (s.chars().count() as i32 * px).max(1) };
            c.widths.insert(key, cx);
            cx as f32
        })
    }
}

/// 按与服务端 `theme::cur()` / `sel_bg()` 完全相同的公式推导预览调色板：
/// - 深浅 → 默认素笺的一整套 token（surface / border / line / ink / ink2 / ink3 / accent）；
/// - 无任何自定义色时原样使用默认 token；有自定义时按 `cur()` 的顺序覆盖并重算派生色：
///   背景替换 surface、文字替换 ink（仅改背景时按背景亮度自动选墨/纸白）、强调色替换 accent，
///   再重算 ink2 = mix(surface, ink, .68)、ink3 = mix(surface, ink, .60)、line = mix(.10)，
///   描边仅在自定义背景时改为 mix(surface, ink, .08)（否则保留默认 border）；
/// - 选中浅底 = mix(surface, accent, 深色 8% / 浅色 4%)；整窗底色 alpha = 不透明度百分比。
fn pv_palette_of(
    dark: bool,
    bg_custom: Option<Color>,
    text_custom: Option<Color>,
    hl_custom: Option<Color>,
    sel_bg_custom: Option<Color>,
    sel_line_custom: Option<Color>,
    opacity: u32,
    sel_fill: bool,
    fw: u32,
    font_cn: &str,
    font_py: &str,
) -> Pv {
    let base = if dark { DEFAULT_PV.dark } else { DEFAULT_PV.light };
    let rgb = |a: [u8; 3]| Color::from_rgb8(a[0], a[1], a[2]);
    let mut surface = rgb(base.surface);
    let mut ink = rgb(base.ink);
    let mut ink2 = rgb(base.ink2);
    let mut ink3 = rgb(base.ink3);
    let mut line = rgb(base.line);
    let mut border = rgb(base.border);
    let accent = hl_custom.unwrap_or_else(|| rgb(base.accent));
    if bg_custom.is_some() || text_custom.is_some() || hl_custom.is_some() {
        if let Some(b) = bg_custom {
            surface = b;
        }
        ink = match text_custom {
            Some(c) => c,
            // 背景自定义而文字仍自动：按背景亮度选深/浅墨色（与服务端 theme::cur() 一致）
            None if bg_custom.is_some() => {
                let l = 0.299 * surface.r + 0.587 * surface.g + 0.114 * surface.b;
                if l > 0.6 {
                    Color::from_rgb8(0x1B, 0x1A, 0x18)
                } else {
                    Color::from_rgb8(0xF3, 0xF1, 0xEC)
                }
            }
            None => ink,
        };
        ink2 = mixc(surface, ink, 0.68);
        ink3 = mixc(surface, ink, 0.60);
        line = mixc(surface, ink, 0.10);
        if bg_custom.is_some() {
            border = mixc(surface, ink, 0.08);
        }
    }
    let sel_bg = sel_bg_custom.unwrap_or_else(|| mixc(surface, accent, if dark { 0.08 } else { 0.04 }));
    let sel_line = sel_line_custom.unwrap_or(accent);
    let op = (opacity.clamp(60, 100) as f32) / 100.0;
    let sel_fw = fw.saturating_add(250).min(700);
    Pv {
        bg: Color { a: surface.a * op, ..surface },
        ink,
        ink2,
        ink3,
        line,
        border,
        accent,
        sel_fill,
        sel_bg,
        sel_line,
        w: iced_weight(fw),
        sel_w: iced_weight(sel_fw),
        fw,
        sel_fw,
        f_cn: static_font_name(font_cn),
        f_py: static_font_name(font_py),
    }
}

/// 素笺预览用的调色板（与服务端 theme::cur() 同源）。
#[derive(Clone, Copy)]
struct Pv {
    bg: Color,
    ink: Color,
    ink2: Color,
    ink3: Color,
    line: Color,
    border: Color,
    accent: Color,
    /// 选中候选项的浅底开关与色值（朱砂按 4% / 深色 8% 叠在候选窗背景上，与服务端一致）
    sel_fill: bool,
    sel_bg: Color,
    sel_line: Color,
    w: iced::font::Weight,
    sel_w: iced::font::Weight,
    /// 数值字重：常规 = 草稿所选字重，选中加粗 = min(字重 + 250, 700)（与真实窗一致）。
    fw: u32,
    sel_fw: u32,
    /// 草稿里选中的中文字体族（候选词 / 序号）与拼音字体族（组字串），默认均为 Microsoft YaHei UI。
    f_cn: &'static str,
    f_py: &'static str,
}

impl Pv {
    /// 中文字体（候选词 / 序号）：与真实窗 `font_w(px, weight)` 同族。
    fn f_cn(&self, weight: iced::font::Weight) -> iced::Font {
        ui_font_with(self.f_cn, weight)
    }
    /// 拼音字体（组字串）：与真实窗 `py_font(px)` 同族，字重跟随正文设置。
    fn f_py(&self) -> iced::Font {
        ui_font_with(self.f_py, self.w)
    }
    /// 等宽字体（页码）：与真实窗 `mono(px)` 一致（Consolas 600）。
    fn f_mono(&self) -> iced::Font {
        iced::Font {
            family: iced::font::Family::Name("Consolas"),
            weight: iced::font::Weight::Semibold,
            ..Default::default()
        }
    }
    /// 中文字体量宽：`weight` 0 = 常规、500 = 序号、sel_fw = 选中加粗（GDI 实测，与真实窗同源）。
    fn w_cn(&self, s: &str, px: f32, weight: u32) -> f32 {
        gdi_tw::width(s, px.round() as i32, weight, 0, self.f_cn)
    }
    /// 拼音字体量宽（真实窗 `tw(hdc, f_py, spelling)`，字重 = 正文所选字重）。
    fn w_py(&self, s: &str, px: f32) -> f32 {
        gdi_tw::width(s, px.round() as i32, self.fw, 2, self.f_py)
    }
    /// 等宽页码量宽（真实窗 `mono(px)` = Consolas 600 FIXED_PITCH）。
    fn w_mono(&self, s: &str, px: f32) -> f32 {
        gdi_tw::width(s, px.round() as i32, 600, 1, "Consolas")
    }
    /// 候选项号宽（真实窗 `f_idx = font_w(font_idx, 500)`）。
    fn w_idx(&self, num: &str, idx_px: f32) -> f32 {
        self.w_cn(num, idx_px, 500)
    }
    /// 候选词条排布宽：常规与选中加粗两种字重量宽取大（真实窗 `ww = ww_n.max(ww_b)`）。
    fn w_word(&self, word: &str, word_px: f32) -> f32 {
        self.w_cn(word, word_px, self.fw).max(self.w_cn(word, word_px, self.sel_fw))
    }
    /// 选中批注线宽：加粗量宽（真实窗 `uw = ww_b.min(word_right - wl)`，上限由调用处给）。
    fn w_word_bold(&self, word: &str, word_px: f32) -> f32 {
        self.w_cn(word, word_px, self.sel_fw)
    }
}

/// 预览画布上的图元（坐标均为设计像素，原点在候选窗左上角）。
struct PvScene {
    pv: Pv,
    w: f32,
    h: f32,
    labels: Vec<PvLabel>,
    rects: Vec<PvRect>,
    chevrons: Vec<PvChev>,
}

/// 一段文字：左缘或右缘对齐到 `x`，垂直居中于 `y`。
/// `emb` > 0 时按该横向偏移叠画一遍（伪粗体：楷体_GB2312 这类无粗体字面在 GDI 下由系统合成粗体，
/// iced 不会合成，叠画半像素偏移才能与真实窗的选中加粗观感一致）。
struct PvLabel {
    s: String,
    x: f32,
    y: f32,
    px: f32,
    color: Color,
    font: iced::Font,
    align_x: iced::advanced::text::Alignment,
    emb: f32,
}

/// 填充矩形：`radius > 0` 画圆角，否则直角。
struct PvRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: Color,
    radius: f32,
}

/// 折角/尖角朝向：更多按钮向下折角，翻页器左右尖角。
#[derive(Clone, Copy, PartialEq)]
enum PvDir {
    Down,
    Left,
    Right,
}

/// 三折线图标（更多按钮、翻页器尖角），圆头线帽 + 圆角连接。
struct PvChev {
    cx: f32,
    cy: f32,
    w: f32,
    hh: f32,
    pen: f32,
    color: Color,
    dir: PvDir,
}

impl PvScene {
    fn label(
        &mut self,
        s: impl Into<String>,
        x: f32,
        y: f32,
        px: f32,
        color: Color,
        font: iced::Font,
        align_x: iced::advanced::text::Alignment,
    ) {
        self.labels.push(PvLabel { s: s.into(), x, y, px, color, font, align_x, emb: 0.0 });
    }
    /// 伪粗体标签：绘制时在 `x` 与 `x + emb` 各画一遍（模拟 GDI 合成粗体）。
    fn label_emb(
        &mut self,
        s: impl Into<String>,
        x: f32,
        y: f32,
        px: f32,
        color: Color,
        font: iced::Font,
        align_x: iced::advanced::text::Alignment,
        emb: f32,
    ) {
        self.labels.push(PvLabel { s: s.into(), x, y, px, color, font, align_x, emb });
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, radius: f32) {
        if w > 0.0 && h > 0.0 {
            self.rects.push(PvRect { x, y, w, h, color, radius });
        }
    }
    fn chev(&mut self, cx: f32, cy: f32, w: f32, hh: f32, pen: f32, color: Color, dir: PvDir) {
        self.chevrons.push(PvChev { cx, cy, w, hh, pen, color, dir });
    }
}

impl canvas::Program<Message> for PvScene {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        // 让内容对齐物理像素网格：布局给画布的位置可能带小数（居中留白分不出整数像素），
        // 2px 高的批注线若不校正会被抗锯齿摊成 3 行、颜色发虚。
        let ox = bounds.x.round() - bounds.x;
        let oy = bounds.y.round() - bounds.y;
        // 纸面：圆角 12 填充 + 1px 描边（颜色与真实窗 theme border 同值）
        let win = canvas::Path::rounded_rectangle(
            Point::new(ox + 0.5, oy + 0.5),
            Size::new(self.w - 1.0, self.h - 1.0),
            iced::border::Radius::from(PV_WIN_RADIUS - 0.5),
        );
        frame.fill(&win, self.pv.bg);
        frame.stroke(
            &win,
            canvas::Stroke::default().with_color(self.pv.border).with_width(1.0),
        );
        for r in &self.rects {
            if r.radius > 0.0 {
                let p = canvas::Path::rounded_rectangle(
                    Point::new(r.x + ox, r.y + oy),
                    Size::new(r.w, r.h),
                    iced::border::Radius::from(r.radius),
                );
                frame.fill(&p, r.color);
            } else {
                frame.fill_rectangle(Point::new(r.x + ox, r.y + oy), Size::new(r.w, r.h), r.color);
            }
        }
        for c in &self.chevrons {
            let (p1, p2, p3) = match c.dir {
                PvDir::Down => (
                    (c.cx - c.w + ox, c.cy - c.hh + oy),
                    (c.cx + ox, c.cy + c.hh + oy),
                    (c.cx + c.w + ox, c.cy - c.hh + oy),
                ),
                PvDir::Left => (
                    (c.cx + c.w / 2.0 + ox, c.cy - c.hh + oy),
                    (c.cx - c.w / 2.0 + ox, c.cy + oy),
                    (c.cx + c.w / 2.0 + ox, c.cy + c.hh + oy),
                ),
                PvDir::Right => (
                    (c.cx - c.w / 2.0 + ox, c.cy - c.hh + oy),
                    (c.cx + c.w / 2.0 + ox, c.cy + oy),
                    (c.cx - c.w / 2.0 + ox, c.cy + c.hh + oy),
                ),
            };
            let path = canvas::Path::new(|pb| {
                pb.move_to(Point::new(p1.0, p1.1));
                pb.line_to(Point::new(p2.0, p2.1));
                pb.line_to(Point::new(p3.0, p3.1));
            });
            frame.stroke(
                &path,
                canvas::Stroke::default()
                    .with_color(c.color)
                    .with_width(c.pen)
                    .with_line_cap(canvas::LineCap::Round)
                    .with_line_join(canvas::LineJoin::Round),
            );
        }
        for l in &self.labels {
            frame.fill_text(canvas::Text {
                content: l.s.clone(),
                position: Point::new(l.x + ox, l.y + oy),
                color: l.color,
                size: l.px.into(),
                font: l.font,
                align_x: l.align_x,
                align_y: iced::alignment::Vertical::Center,
                ..Default::default()
            });
            if l.emb > 0.0 {
                // 伪粗体：右移 1/2、2/2 个 emb 再叠画两遍（共三遍），逼近 GDI 合成粗体的笔画厚度
                for k in 1..=2 {
                    let dx = l.emb * k as f32 / 2.0;
                    frame.fill_text(canvas::Text {
                        content: l.s.clone(),
                        position: Point::new(l.x + ox + dx, l.y + oy),
                        color: l.color,
                        size: l.px.into(),
                        font: l.font,
                        align_x: l.align_x,
                        align_y: iced::alignment::Vertical::Center,
                        ..Default::default()
                    });
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

/// 界面统一字体族：Windows 自带的「微软雅黑 UI」。
/// 不指定字体族时 iced 走泛型 sans-serif 回退，在部分系统上缺省/Medium 字重会命中符号字体。
fn ui_font(weight: iced::font::Weight) -> iced::Font {
    ui_font_with("Microsoft YaHei UI", weight)
}

/// 指定字体族 + 字重的 iced 字体。
fn ui_font_with(family: &'static str, weight: iced::font::Weight) -> iced::Font {
    iced::Font { family: iced::font::Family::Name(family), weight, ..Default::default() }
}

/// 把草稿里选中的字体名（运行时 String）转成 iced 需要的 `&'static str`。
/// 按名字缓存，每个名字只泄露一次；空串 = 默认 Microsoft YaHei UI。
fn static_font_name(name: &str) -> &'static str {
    let name = name.trim();
    // 与服务端 theme::set_face 同口径：空串 / "-" / "default" 都表示默认字体族
    if name.is_empty() || name == "-" || name.eq_ignore_ascii_case("default") {
        return "Microsoft YaHei UI";
    }
    thread_local! {
        static FONT_NAMES: std::cell::RefCell<std::collections::HashMap<String, &'static str>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    FONT_NAMES.with(|cell| {
        let mut m = cell.borrow_mut();
        if let Some(s) = m.get(name) {
            return *s;
        }
        let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
        m.insert(name.to_string(), leaked);
        leaked
    })
}

/// 画一个候选项：序号（选中朱砂加粗 700，未选中三级墨 500）+ 词条（选中加粗 `sel_w`）+
/// 选中时正文下方留 3px 间距的 2px 朱砂批注线（与 `window.rs` 同一公式：
/// `y1 = 行顶 + (行高 + 正文字号) / 2 + 1 + 3`，整数除，高 2px，直角；放不下时上移贴项底）。
/// `num_left` / `word_left` 为序号与词条左缘，`top` 为所在项顶，`row_h` 为项高，`max_w` 为批注线宽度上限。
fn pv_item(
    sc: &mut PvScene,
    i: usize,
    word: &'static str,
    num_left: f32,
    word_left: f32,
    top: f32,
    row_h: f32,
    max_w: f32,
    cell: (f32, f32),
    idx_px: f32,
    word_px: f32,
) {
    let pv = sc.pv;
    let sel = i == 0;
    let cy = top + row_h / 2.0;
    if sel && pv.sel_fill {
        // 选中项浅底：圆角 8、铺满整格（与真实窗一致；关掉开关则不铺）
        sc.rect(cell.0, top, cell.1, row_h, pv.sel_bg, PV_ITEM_RADIUS);
    }
    sc.label(
        (i + 1).to_string(),
        num_left,
        cy,
        idx_px,
        if sel { pv.accent } else { pv.ink3 },
        pv.f_cn(if sel { iced::font::Weight::Bold } else { iced::font::Weight::Medium }),
        iced::advanced::text::Alignment::Left,
    );
    let pv2 = sc.pv;
    let font_w_sel = pv.f_cn(if sel { pv.sel_w } else { pv.w });
    if sel {
        // 选中加粗：iced 对无粗体字面的字体族不做合成粗体，叠画 0.6px 偏移模拟 GDI 合成粗体
        sc.label_emb(
            word,
            word_left,
            cy,
            word_px,
            pv.ink,
            font_w_sel,
            iced::advanced::text::Alignment::Left,
            0.9,
        );
    } else {
        sc.label(word, word_left, cy, word_px, pv.ink, font_w_sel, iced::advanced::text::Alignment::Left);
    }
    if sel {
        // 批注线宽 = 加粗量宽（真实窗 `uw = ww_b.min(word_right - wl)`），不随排布预留宽走
        let uw = pv2.w_word_bold(word, word_px).min(max_w).max(0.0);
        if uw > 0.0 {
            let pen = 2.0_f32;
            let mut y1 = top + ((row_h + word_px) / 2.0).floor() + 1.0 + 3.0;
            if y1 + pen > top + row_h {
                y1 = (top + row_h - pen).max(top);
            }
            let y2 = (y1 + pen).min(top + row_h);
            sc.rect(word_left, y1, uw, y2 - y1, pv2.sel_line, 0.0);
        }
    }
}

/// 双行 / 单行共用的横向流式排布（对应 `window.rs` 的 `flow` 闭包）：
/// 每项 = 左内边距（首项 0、其余 8）+ 序号宽 + 4 + 词宽 + 右内边距 8，
/// 超出 `limit_right` 时截断并返回 `(x_end, true)`。
fn pv_flow(
    sc: &mut PvScene,
    items: &[&'static str],
    x_start: f32,
    item_top: f32,
    limit_right: f32,
    idx_px: f32,
    word_px: f32,
) -> (f32, bool) {
    let mut x = x_start;
    let mut trunc = false;
    for (i, &word) in items.iter().enumerate() {
        let pad_l = if i == 0 { 0.0 } else { PV_ITEM_PAD_X };
        let pvm = sc.pv;
        let num = (i + 1).to_string();
        let nw = pvm.w_idx(&num, idx_px);
        let ww = pvm.w_word(word, word_px);
        let mut total = pad_l + nw + PV_WORD_GAP + ww + PV_ITEM_PAD_X;
        if i > 0 && x + total > limit_right {
            trunc = true;
            break;
        }
        if i == 0 && x + total > limit_right {
            // 首个候选就超宽：截到可用宽度（与真实窗一致，留出序号 + 间距 + 右内边距 + 12）
            total = (limit_right - x).max(pad_l + nw + PV_WORD_GAP + PV_ITEM_PAD_X + 12.0);
        }
        let num_left = x + pad_l;
        let word_left = num_left + nw + PV_WORD_GAP;
        let max_w = (x + total - PV_ITEM_PAD_X - word_left).max(0.0);
        pv_item(sc, i, word, num_left, word_left, item_top, PV_ITEM_H, max_w, (x, total), idx_px, word_px);
        x += total;
    }
    (x, trunc)
}

/// 截断处的右侧渐隐：24px 内由透明渐变到表面色（对应 `shapes::fade(surface, 0, 236)`）。
fn pv_fade(sc: &mut PvScene, x1: f32, y1: f32, x2: f32, y2: f32) {
    let bg = sc.pv.bg;
    let n = (x2 - x1).round().max(1.0) as i32;
    for i in 0..n {
        let t = (i as f32 + 0.5) / n as f32;
        let a = (t * 236.0 / 255.0).clamp(0.0, 1.0);
        sc.rect(x1 + i as f32, y1, 1.0, y2 - y1, Color::from_rgba(bg.r, bg.g, bg.b, a), 0.0);
    }
}

/// 「更多」按钮的向下折角：宽 3.5、半高 1.8、线宽 1.3（常态三级墨）。
fn pv_chev_down(sc: &mut PvScene, cx: f32, cy: f32, color: Color) {
    sc.chev(cx, cy, 3.5, 1.8, 1.3, color, PvDir::Down);
}

/// 双行形态：上沿左侧组字串 + 朱砂光标、右侧等宽页码 `-1-`；下一行候选流（行高 34、项高 32）
/// 与右侧 28×28 更多按钮；窗口高 8 + 20 + 2 + 34 + 6 = 70。
fn pv_double(
    sc: &mut PvScene,
    items: &[&'static str],
    idx_px: f32,
    word_px: f32,
    py_px: f32,
    page_px: f32,
) {
    let pv = sc.pv;
    let pad_t = PV_D_PAD_T;
    let pad_l = PV_D_PAD_L;
    let pad_r = PV_D_PAD_R;
    let row_top = pad_t + PV_D_TOP_H + PV_D_GAP;
    let item_top = row_top + (PV_D_ROW_H - PV_ITEM_H) / 2.0;
    let limit_right = PV_MAX_W - pad_r - PV_MORE_ML - PV_MORE;
    let (x_end, trunc) = pv_flow(sc, items, pad_l, item_top, limit_right, idx_px, word_px);
    let base_right = if trunc { limit_right } else { x_end };
    let w = (base_right + PV_MORE_ML + PV_MORE + pad_r).max(PV_MIN_W);
    let more_left = w - pad_r - PV_MORE;
    pv_chev_down(sc, more_left + PV_MORE / 2.0, row_top + PV_D_ROW_H / 2.0, pv.ink3);
    if trunc {
        let fr = limit_right.min(more_left - PV_MORE_ML);
        pv_fade(sc, (fr - PV_FADE_W).max(pad_l), item_top, fr, item_top + PV_ITEM_H);
    }
    // 组字串行：拼音 + 朱砂光标（上沿左侧），页码右对齐
    let top_cy = pad_t + PV_D_TOP_H / 2.0;
    let py_w = pv.w_py(PV_SPELLING, py_px);
    sc.label(PV_SPELLING, pad_l, top_cy, py_px, pv.ink2, pv.f_py(), iced::advanced::text::Alignment::Left);
    sc.rect(pad_l + py_w + 2.0, top_cy - PV_CARET_H / 2.0, PV_CARET_W, PV_CARET_H, pv.accent, 0.0);
    sc.label("-1-", w - pad_r - 2.0, top_cy, page_px, pv.ink3, pv.f_mono(), iced::advanced::text::Alignment::Right);
    sc.w = w;
    sc.h = row_top + PV_D_ROW_H + PV_D_PAD_B;
}

/// 单行形态：不显示拼音与页码；候选项自左排起（行高 32、项高 32）+ 右侧更多按钮；
/// 窗口高 6 + 行数×32 + 6。
/// - `wrap = false`（单行紧凑）：窗口宽度随候选内容变宽，不折行；
/// - `wrap = true`（单行折行）：宽度上限 PV_MAX_W，一行放不下折到下一行。
fn pv_single(sc: &mut PvScene, items: &[&'static str], idx_px: f32, word_px: f32, wrap: bool) {
    let pv = sc.pv;
    let pad_t = PV_S_PAD_T;
    let pad_l = PV_S_PAD_L;
    let pad_r = PV_S_PAD_R;
    let pad_b = PV_S_PAD_B;
    let row_h = PV_S_ROW_H;
    let limit_right = if wrap { PV_MAX_W - pad_r - PV_MORE_ML - PV_MORE } else { 1.0e9 };
    let mut x = pad_l;
    let mut rows: i32 = 1;
    let mut max_x = pad_l;
    for (i, &word) in items.iter().enumerate() {
        let pav = sc.pv;
        let num = (i + 1).to_string();
        let nw = pav.w_idx(&num, idx_px);
        let ww = pav.w_word(word, word_px);
        let head = x == pad_l;
        let mut pad_l_i = if head { 0.0 } else { PV_ITEM_PAD_X };
        let mut total = pad_l_i + nw + PV_WORD_GAP + ww + PV_ITEM_PAD_X;
        if !head && x + total > limit_right {
            // 本行剩余宽度放不下：另起一行（换行后的行首不留项间距，与首行对齐）
            x = pad_l;
            rows += 1;
            pad_l_i = 0.0;
            total = nw + PV_WORD_GAP + ww + PV_ITEM_PAD_X;
        }
        if x == pad_l && x + total > limit_right {
            // 行首这一项就比整行宽：截到可用宽度（与真实窗一致）
            total = (limit_right - x).max(pad_l_i + nw + PV_WORD_GAP + PV_ITEM_PAD_X + 12.0);
        }
        let top = pad_t + (rows - 1) as f32 * row_h;
        let num_left = x + pad_l_i;
        let word_left = num_left + nw + PV_WORD_GAP;
        let max_w = (x + total - PV_ITEM_PAD_X - word_left).max(0.0);
        pv_item(sc, i, word, num_left, word_left, top, PV_ITEM_H, max_w, (x, total), idx_px, word_px);
        x += total;
        max_x = max_x.max(x);
    }
    let w = (max_x + PV_MORE_ML + PV_MORE + pad_r).max(PV_MIN_W);
    let more_left = w - pad_r - PV_MORE;
    pv_chev_down(sc, more_left + PV_MORE / 2.0, pad_t + row_h / 2.0, pv.ink3);
    sc.w = w;
    sc.h = pad_t + rows as f32 * row_h + pad_b;
}

/// 展开面板：固定宽 392，5 列网格（格高 32、间隙 2、左右内边距 8、格内边距 6），
/// 底栏上沿画左右各留 8px 的 1px 分隔线；底栏左侧组字串 + 光标，右侧翻页器
/// （24×24 尖角按钮 + 等宽 `-1-`；首页时左尖角禁用，右尖角可用）。
fn pv_panel(
    sc: &mut PvScene,
    items: &[&'static str],
    idx_px: f32,
    word_px: f32,
    py_px: f32,
    page_px: f32,
) {
    let pv = sc.pv;
    let w = PV_P_W;
    let pad_t = PV_P_PAD_T;
    let pad_x = PV_P_PAD_X;
    let ggap = PV_P_GRID_GAP;
    let cp = PV_P_CELL_PAD;
    let cols = PV_P_COLS;
    let cell_h = PV_ITEM_H;
    let inner = w - pad_x * 2.0;
    let cell_w = ((inner - ggap * (cols as f32 - 1.0)) / cols as f32).floor();
    let rows = items.len().div_ceil(cols).max(1);
    for (i, &word) in items.iter().enumerate() {
        let r = i / cols;
        let c = i % cols;
        let left = pad_x + c as f32 * (cell_w + ggap);
        let right = if c + 1 == cols { w - pad_x } else { left + cell_w };
        let top = pad_t + r as f32 * (cell_h + ggap);
        let num = (i + 1).to_string();
        let nw = pv.w_idx(&num, idx_px);
        let num_left = left + cp;
        let word_left = num_left + nw + PV_WORD_GAP;
        let max_w = (right - cp - word_left).max(0.0);
        pv_item(sc, i, word, num_left, word_left, top, cell_h, max_w, (left, right - left), idx_px, word_px);
    }
    let grid_bottom = pad_t + rows as f32 * cell_h + (rows as f32 - 1.0) * ggap;
    let foot_top = grid_bottom + PV_P_FOOT_MT;
    let h = foot_top + PV_P_FOOT_H;
    sc.rect(pad_x, foot_top, w - pad_x * 2.0, 1.0, pv.line, 0.0);
    // 底栏内容垂直中心：真实窗 cy = (foot_top + 1 + h) / 2
    let cy = (foot_top + 1.0 + h) / 2.0;
    let ftx = pad_x + 4.0;
    let py_w = pv.w_py(PV_SPELLING, py_px);
    sc.label(PV_SPELLING, ftx, cy, py_px, pv.ink2, pv.f_py(), iced::advanced::text::Alignment::Left);
    sc.rect(ftx + py_w + 2.0, cy - PV_CARET_H / 2.0, PV_CARET_W, PV_CARET_H, pv.accent, 0.0);
    // 翻页器：24×24 按钮 + 4 + 页码宽 + 4 + 24×24，靠右内边距 2
    let btn = PV_P_PGBTN;
    let g4 = 4.0;
    let pw = pv.w_mono("-1-", page_px);
    let right = w - pad_x - 2.0;
    let total = btn + g4 + pw + g4 + btn;
    let x0 = right - total;
    let bcy = cy - 0.5;
    let off = mixc(pv.bg, pv.ink2, 0.35);
    sc.chev(x0 + btn / 2.0, bcy, 3.25, 3.25, 1.15, off, PvDir::Left);
    sc.chev(right - btn / 2.0, bcy, 3.25, 3.25, 1.15, pv.ink2, PvDir::Right);
    sc.label("-1-", x0 + btn + g4 + pw, cy, page_px, pv.ink3, pv.f_mono(), iced::advanced::text::Alignment::Right);
    sc.w = w;
    sc.h = h;
}

/// 竖向排列：字号取 19/21 档（序号 15/19 档），行高 max(34, 字号 + 15)、内边距 4/6、
/// 行内边距 8、列宽至少 104；多页时底部 26px 翻页区居中一对尖角（宽 4、半高 5、线宽 2；
/// 左禁用、右可用），窗口高 = 4×2 + 行高×项数 + 26。
fn pv_vertical(sc: &mut PvScene, items: &[&'static str], base: f32) {
    let pv = sc.pv;
    let word_px = (base * 19.0 / 21.0).round().max(11.0);
    let idx_px = (word_px * 15.0 / 19.0).round().max(8.0);
    let row_h = PV_V_ROW_H.max(word_px + 15.0);
    let pad_x = PV_V_PAD_X;
    let pad_y = PV_V_PAD_Y;
    let ipad = PV_ITEM_PAD_X;
    let pag_h = PV_V_PAGER_H;
    let mut col_w = PV_V_MIN_W;
    for (i, &word) in items.iter().enumerate() {
        let nw = pv.w_idx(&(i + 1).to_string(), idx_px);
        let ww = pv.w_word(word, word_px);
        col_w = col_w.max(ipad * 2.0 + nw + PV_WORD_GAP + ww);
    }
    let w = col_w + pad_x * 2.0;
    let h = pad_y * 2.0 + row_h * items.len() as f32 + pag_h;
    for (i, &word) in items.iter().enumerate() {
        let top = pad_y + row_h * i as f32;
        let num = (i + 1).to_string();
        let nw = pv.w_idx(&num, idx_px);
        let num_left = pad_x + ipad;
        let word_left = num_left + nw + PV_WORD_GAP;
        let max_w = pv.w_word(word, word_px);
        pv_item(sc, i, word, num_left, word_left, top, row_h, max_w, (pad_x, col_w), idx_px, word_px);
    }
    // 翻页器：prev 区 cx-28..cx-4、next 区 cx+4..cx+28 → 中心 cx∓16
    let cx = (w / 2.0).floor();
    let pcy = h - pag_h / 2.0;
    let off = mixc(pv.bg, pv.ink3, 0.38);
    sc.chev(cx - 16.0, pcy, 4.0, 5.0, 2.0, off, PvDir::Left);
    sc.chev(cx + 16.0, pcy, 4.0, 5.0, 2.0, pv.ink2, PvDir::Right);
    sc.w = w;
    sc.h = h;
}

/// 字重数值 → iced 字重（预览条按所选字重显示）。
fn iced_weight(w: u32) -> iced::font::Weight {
    match w {
        700.. => iced::font::Weight::Bold,
        600..700 => iced::font::Weight::Semibold,
        500 => iced::font::Weight::Medium,
        _ => iced::font::Weight::Normal,
    }
}

/// 下拉选项：value 为真实配置值，label 为显示文本（值相同即视为同一项）。
#[derive(Clone, PartialEq)]
struct Opt<T> {
    value: T,
    label: String,
}

impl<T> Opt<T> {
    fn new(value: T, label: impl Into<String>) -> Self {
        Opt { value, label: label.into() }
    }
}

impl<T> std::fmt::Display for Opt<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// 在当前选项里找出与配置值对应的那一项（用作 pick_list 的 selected）。
fn sel_of<T: Clone + PartialEq>(opts: &[Opt<T>], cur: &T) -> Option<Opt<T>> {
    opts.iter().find(|o| &o.value == cur).cloned()
}

/// 颜色预设 → 下拉选项；配置里是预设之外的自定义色时追加一项「自定义 #RRGGBB」。
fn color_opts(presets: &[ColorOpt], cur: &str) -> Vec<Opt<String>> {
    let mut v: Vec<Opt<String>> = presets
        .iter()
        .map(|p| {
            let label = if p.value == "auto" {
                p.label.to_string()
            } else {
                format!("{} · {}", p.label, p.value)
            };
            Opt::new(p.value.to_string(), label)
        })
        .collect();
    if !v.iter().any(|o| o.value.eq_ignore_ascii_case(cur)) {
        v.push(Opt::new(cur.to_string(), format!("自定义 · {}", cur)));
    }
    v
}

/// 统一风格的下拉选择框。
fn pick<'a, T, F>(opts: Vec<Opt<T>>, sel: Option<Opt<T>>, on: F) -> Element<'a, Message>
where
    T: ToString + PartialEq + Clone + 'a,
    F: Fn(T) -> Message + 'a,
{
    pick_list(opts, sel, move |o: Opt<T>| on(o.value))
        .placeholder("请选择")
        .width(Length::Fill)
        .padding([7, 10])
        .text_size(13)
        .menu_height(Length::Fixed(300.0))
        .style(pick_style)
        .menu_style(menu_style)
        .into()
}

/// 表单一行：左侧固定宽度的字段名 + 右侧下拉框；外面套 FillPortion(1)，两个一行对齐。
fn field<'a>(label: &str, control: Element<'a, Message>, u: Ui) -> Element<'a, Message> {
    container(
        row![
            container(text(label.to_string()).size(13).color(u.txt)).width(Length::Fixed(100.0)),
            control,
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    )
    .width(Length::FillPortion(1))
    .into()
}

/// 表单一行：左侧固定宽度字段名 + 右侧文本输入框（整行占满）。
fn input_field<'a>(label: &str, control: Element<'a, Message>, u: Ui) -> Element<'a, Message> {
    container(
        row![
            container(text(label.to_string()).size(13).color(u.txt)).width(Length::Fixed(100.0)),
            control,
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    )
    .width(Length::Fill)
    .into()
}

/// 颜色一项（整行）：左侧字段名，右侧「当前色块 + 预设下拉 + 自定义…」。
fn color_field<'a>(
    label: &'a str,
    kind: u8,
    presets: &[ColorOpt],
    cur: &str,
    fallback: Color,
    on: fn(String) -> Message,
    editing: bool,
    u: Ui,
) -> Element<'a, Message> {
    let opts = color_opts(presets, cur);
    let sel = sel_of(&opts, &cur.to_string());
    let swatch_col = if cur.eq_ignore_ascii_case("auto") {
        fallback
    } else {
        parse_hex_color(cur).unwrap_or(fallback)
    };
    let sw = container(Space::new().width(Length::Fixed(18.0)).height(Length::Fixed(18.0)))
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(swatch_col)),
            border: Border { color: Color::from_rgba(0.0, 0.0, 0.0, 0.22), width: 1.0, radius: 4.0.into() },
            ..Default::default()
        });
    let bstyle: fn(&Theme, iced::widget::button::Status) -> iced::widget::button::Style =
        if editing { secondary_button } else { ghost_button };
    let ctl = row![
        sw,
        pick(opts, sel, on),
        button(text(if editing { "关闭" } else { "自定义…" }).size(12))
            .padding([5, 10])
            .style(bstyle)
            .on_press(Message::ColorEdit(kind)),
    ]
    .spacing(6)
    .width(Length::Fill)
    .align_y(iced::Alignment::Center);
    input_field(label, ctl.into(), u)
}

/// 文本输入框样式：与下拉框同一套配色，聚焦时描边转品牌蓝。
fn text_input_style(t: &Theme, status: text_input::Status) -> text_input::Style {
    let u = Ui::of_theme(t);
    let (bg, border) = match status {
        text_input::Status::Focused { .. } => (u.card, u.accent),
        text_input::Status::Hovered => (u.card, u.accent),
        _ => (u.card, u.border),
    };
    text_input::Style {
        background: Background::Color(bg),
        border: Border { color: border, width: 1.0, radius: 8.0.into() },
        icon: u.muted,
        placeholder: u.muted,
        value: u.txt,
        selection: Color::from_rgba(u.accent.r, u.accent.g, u.accent.b, 0.26),
    }
}

fn human_bytes(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else if n >= 1024 {
        format!("{} KB", n / 1024)
    } else {
        format!("{} B", n)
    }
}

/// CFGEXPORT 应答 → 中文提示。
fn format_cfgexport_result(path: &str, resp: &str) -> String {
    if let Some(rest) = resp.trim().strip_prefix("OK cfgexport ") {
        let n: u64 = rest.trim().parse().unwrap_or(0);
        format!("已导出配置与用户词表/短语到 {}（{} 字节，已剔除语音密钥）。", path, n)
    } else {
        dict_fail("导出配置", "cfgexport", resp)
    }
}

/// CFGIMPORT 应答 → 中文提示。
fn format_cfgimport_result(resp: &str) -> String {
    if let Some(rest) = resp.trim().strip_prefix("OK cfgimport ") {
        let n: u64 = rest.trim().parse().unwrap_or(0);
        format!("已导入配置（共 {} 项）与用户词表/短语。外观、主题、状态栏等已即时生效；输入方案、模糊音、学习开关与同步目录将在重启服务后完全生效。旧文件已备份为 .bak，本机语音密钥保持不变。", n)
    } else {
        dict_fail("导入配置", "cfgimport", resp)
    }
}

/// 协议字段编码：UTF-8 字节转十六进制；空串用 `-` 占位。
fn hex_or_dash(s: &str) -> String {
    if s.is_empty() {
        return "-".to_string();
    }
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

/// 协议字段解码：`-` / 空 → 空串；非法十六进制 → 空串。
fn unhex_or_empty(h: &str) -> String {
    let t = h.trim();
    if t == "-" || t.is_empty() || t.len() % 2 != 0 {
        return String::new();
    }
    let mut out = Vec::with_capacity(t.len() / 2);
    for i in (0..t.len()).step_by(2) {
        match u8::from_str_radix(&t[i..i + 2], 16) {
            Ok(v) => out.push(v),
            Err(_) => return String::new(),
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 解析 config.ini 里的 `im_hot` 值：`spec=key;spec=key` → (标识, 键位) 列表。
fn parse_im_hot_list(s: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in s.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((spec, key)) = part.split_once('=') {
            let spec = spec.trim();
            let key = key.trim();
            if !spec.is_empty() && !key.is_empty() {
                out.push((spec.to_string(), key.to_string()));
            }
        }
    }
    out
}

/// (标识, 键位) 列表 → `spec=key;spec=key`。
fn im_hot_list_str(v: &[(String, String)]) -> String {
    v.iter()
        .map(|(s, k)| format!("{}={}", s, k))
        .collect::<Vec<_>>()
        .join(";")
}

/// 解析服务端 IMLIST 回包：
/// `OK imlist <hex 当前激活|-> <n> <hex spec>:<hex 名称>:<默认0|1>:<TIP0|1> ...`
fn parse_imlist(resp: &str) -> Vec<ImRow> {
    let mut it = resp.split_whitespace();
    let _ok = it.next();
    let cmd = it.next().unwrap_or("");
    if cmd != "imlist" {
        return Vec::new();
    }
    let active = it.next().map(unhex_or_empty).unwrap_or_default();
    let _n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut rows: Vec<ImRow> = Vec::new();
    for tok in it {
        let parts: Vec<&str> = tok.split(':').collect();
        if parts.len() < 4 {
            continue;
        }
        let spec = unhex_or_empty(parts[0]);
        if spec.is_empty() {
            continue;
        }
        let name = unhex_or_empty(parts[1]);
        rows.push(ImRow {
            active: !active.is_empty() && active.eq_ignore_ascii_case(&spec),
            spec,
            name,
            default: parts[2] == "1",
            tip: parts[3] == "1",
            me: parts.get(4).map(|v| *v == "1").unwrap_or(false),
        });
    }
    rows
}

/// 解析服务端 `IMREMOVED` 回包：
/// `OK imremoved <n> <hex spec>:<hex 名称>:<原顺序1起>:<hex 移除时间> ...`
fn parse_imremoved(resp: &str) -> Vec<RemovedImRow> {
    let mut rows = Vec::new();
    let t = resp.trim();
    let Some(rest) = t.strip_prefix("OK imremoved ") else {
        return rows;
    };
    let mut it = rest.split_whitespace();
    let _n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    for tok in it {
        let p: Vec<&str> = tok.split(':').collect();
        if p.len() < 4 {
            continue;
        }
        let spec = unhex_or_empty(p[0]);
        if spec.is_empty() {
            continue;
        }
        let order: u32 = p[2].parse().unwrap_or(0);
        rows.push(RemovedImRow {
            spec,
            name: unhex_or_empty(p[1]),
            order,
            utc: unhex_or_empty(p[3]),
        });
    }
    rows
}

/// 解析服务端 `ZFREQ LIST` 回包：
/// `OK zfreq <n> <hex 行...>`，行解码后为 `拼写\t词\t次数\t来源\t时间戳`。
fn parse_zfreqlist(resp: &str) -> Vec<ZfReqRow> {
    let mut rows = Vec::new();
    let t = resp.trim();
    let Some(rest) = t.strip_prefix("OK zfreq ") else {
        return rows;
    };
    let mut it = rest.split_whitespace();
    let _n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    for tok in it {
        let s = unhex_or_empty(tok);
        let f: Vec<&str> = s.splitn(5, '\t').collect();
        if f.len() < 4 {
            continue;
        }
        let word = f[1].to_string();
        if word.is_empty() {
            continue;
        }
        rows.push(ZfReqRow {
            spelling: f[0].to_string(),
            word,
            count: f[2].parse().unwrap_or(0),
            source: f[3].to_string(),
            ts: f.get(4).and_then(|v| v.parse().ok()).unwrap_or(0),
        });
    }
    rows
}

/// ZFREQ CLEAR 来源代号 → 中文名。
fn zfreq_kind_label(kind: &str) -> &'static str {
    match kind {
        "freq" => "词频表",
        "learned" => "自造词",
        "pinned" => "置顶词",
        "custom" => "自定义词",
        "phrase" => "自定义短语",
        "suppressed" => "降权/不再提示记录",
        "all" => "全部学习与词频数据",
        _ => "所选数据",
    }
}

/// 解析服务端 `ZPHRASE LIST` 回包：`OK zphrase <n> <hex(code\tphrase)...>`。
fn parse_phraselist(resp: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let t = resp.trim();
    let Some(rest) = t.strip_prefix("OK zphrase ") else {
        return rows;
    };
    let mut it = rest.split_whitespace();
    let _n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    for tok in it {
        let s = unhex_or_empty(tok);
        if let Some((code, phrase)) = s.split_once('\t') {
            let code = code.trim().to_ascii_lowercase();
            if !code.is_empty() && !phrase.is_empty() {
                rows.push((code, phrase.to_string()));
            }
        }
    }
    rows
}

/// ZPHRASE ADD 应答 → 中文提示。
fn format_zphraseadd_result(code: &str, phrase: &str, resp: &str, editing: bool) -> String {
    let t = resp.trim();
    if let Some(rest) = t.strip_prefix("OK zphraseadd ") {
        if rest.trim() == "1" {
            if editing {
                format!("已保存修改：自定义短语「{} → {}」。", code.trim().to_ascii_lowercase(), phrase)
            } else {
                format!("已添加自定义短语「{} → {}」。", code.trim().to_ascii_lowercase(), phrase)
            }
        } else if editing {
            format!(
                "保存未生效：自定义短语「{} → {}」与已有条目相同，未改动。",
                code.trim().to_ascii_lowercase(),
                phrase
            )
        } else {
            format!("自定义短语「{} → {}」已存在，无需重复添加。", code.trim().to_ascii_lowercase(), phrase)
        }
    } else if t.starts_with("ERR zphrase") {
        format!(
            "{}：缩写代码需为 1–32 位英文字母或数字，短语需为 1–1000 字，不能含制表符；换行请用「换行」按钮或输入 \\n。",
            if editing { "保存失败" } else { "添加失败" }
        )
    } else {
        dict_fail(if editing { "保存修改" } else { "添加自定义短语" }, "zphraseadd", resp)
    }
}

/// ZPHRASE DEL 应答 → 中文提示。
fn format_zphrasedel_result(code: &str, resp: &str) -> String {
    let t = resp.trim();
    if let Some(rest) = t.strip_prefix("OK zphrasedel ") {
        let n: u64 = rest.trim().parse().unwrap_or(0);
        if n > 0 {
            format!("已删除自定义短语「{}」。", code.trim().to_ascii_lowercase())
        } else {
            format!("没有找到自定义短语「{}」（可能已被删除）。", code.trim().to_ascii_lowercase())
        }
    } else {
        dict_fail("删除自定义短语", "zphrasedel", resp)
    }
}

fn format_zfreqdown_result(word: &str, resp: &str) -> String {
    if let Some(rest) = resp.trim().strip_prefix("OK zfreqdown ") {
        if rest.trim() == "1" {
            format!("已将「{}」设为不再提示并降低权重（后续候选靠后，且不再被注入）。", word)
        } else {
            format!("「{}」已在降权列表里，无需重复操作。", word)
        }
    } else {
        dict_fail(&format!("降权「{}」", word), "zfreqdown", resp)
    }
}

fn format_zfreqdel_result(word: &str, resp: &str) -> String {
    if let Some(rest) = resp.trim().strip_prefix("OK zfreqdel ") {
        let n: u64 = rest.trim().parse().unwrap_or(0);
        if n > 0 {
            format!("已删除「{}」（共移除 {} 条记录）。", word, n)
        } else {
            format!("没有找到与「{}」匹配的记录。", word)
        }
    } else {
        dict_fail(&format!("删除「{}」", word), "zfreqdel", resp)
    }
}

fn format_zfreqdecay_result(resp: &str) -> String {
    if let Some(rest) = resp.trim().strip_prefix("OK zfreqdecay ") {
        let left: u64 = rest.trim().parse().unwrap_or(0);
        format!("词频已减半（次数向下取整，归零条目已丢弃），当前剩余 {} 条词频记录。", left)
    } else {
        dict_fail("衰减词频", "zfreqdecay", resp)
    }
}

fn format_zfreqclear_result(kind: &str, resp: &str) -> String {
    if let Some(rest) = resp.trim().strip_prefix("OK zfreqclear ") {
        let mut it = rest.split_whitespace();
        let _k = it.next();
        let n: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        format!("已清空{}（共移除 {} 条记录）。", zfreq_kind_label(kind), n)
    } else {
        dict_fail(&format!("清空{}", zfreq_kind_label(kind)), "zfreqclear", resp)
    }
}

/// 从 `ERR xxx <hex原因>` 这类应答里取可读原因；解不出 hex 时原样返回。
fn resp_reason(resp: &str) -> String {
    let t = resp.trim();
    let last = t.split_whitespace().last().unwrap_or("");
    let s = unhex_or_empty(last);
    if s.is_empty() {
        t.to_string()
    } else {
        s
    }
}

/// 解析服务端 `VPACKLIST` 回包。
fn parse_vpacklist(resp: &str) -> Vec<ModelRow> {
    let t = resp.trim();
    let Some(rest) = t.strip_prefix("OK vpack ") else {
        return Vec::new();
    };
    let mut it = rest.split_whitespace();
    let n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut out = Vec::new();
    for _ in 0..n {
        let id = it.next().unwrap_or("").to_string();
        if id.is_empty() {
            break;
        }
        let kind = it.next().unwrap_or("").to_string();
        let bytes = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let ok = it.next().unwrap_or("0") == "1";
        let has_manifest = it.next().unwrap_or("0") == "1";
        let active = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let name = unhex_or_empty(it.next().unwrap_or("-"));
        let version = unhex_or_empty(it.next().unwrap_or("-"));
        let license = unhex_or_empty(it.next().unwrap_or("-"));
        let problems = unhex_or_empty(it.next().unwrap_or("-"));
        out.push(ModelRow { id, kind, bytes, ok, has_manifest, active, name, version, license, problems });
    }
    out
}

/// 解析服务端 `VPACKTIERS` 回包。
fn parse_vpacktiers(resp: &str) -> Vec<TierRow> {
    let t = resp.trim();
    let Some(rest) = t.strip_prefix("OK vpacktiers ") else {
        return Vec::new();
    };
    let mut it = rest.split_whitespace();
    let n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut out = Vec::new();
    for _ in 0..n {
        let key = it.next().unwrap_or("").to_string();
        if key.is_empty() {
            break;
        }
        let url = unhex_or_empty(it.next().unwrap_or("-"));
        let id = it.next().unwrap_or("").to_string();
        let kind = it.next().unwrap_or("").to_string();
        let name = unhex_or_empty(it.next().unwrap_or("-"));
        let desc = unhex_or_empty(it.next().unwrap_or("-"));
        let bytes = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        out.push(TierRow { key, url, id, kind, name, desc, bytes });
    }
    out
}

/// 解析服务端 `UPDATECHECK` 回包：`OK updatecheck <0|1> latest=<ver> size=<n> sha256=<hex> notes=<hex>`。
/// 返回 (是否有新版本, 最新版本号, 安装包字节数, 更新说明) 或错误文本。
fn parse_updatecheck(resp: &str) -> Result<(bool, String, u64, String), String> {
    let t = resp.trim();
    if t.is_empty() {
        return Err("服务未响应（后台服务可能未运行）".to_string());
    }
    if let Some(hex) = t.strip_prefix("ERR updatecheck ") {
        return Err(unhex_or_empty(hex));
    }
    let Some(rest) = t.strip_prefix("OK updatecheck ") else {
        return Err(format!("未知响应：{}", t));
    };
    let mut it = rest.split_whitespace();
    let avail = it.next().unwrap_or("0") == "1";
    let mut latest = String::new();
    let mut size = 0u64;
    let mut notes = String::new();
    for tok in it {
        if let Some(v) = tok.strip_prefix("latest=") {
            latest = v.to_string();
        } else if let Some(v) = tok.strip_prefix("size=") {
            size = v.parse().unwrap_or(0);
        } else if let Some(v) = tok.strip_prefix("notes=") {
            notes = unhex_or_empty(v);
        }
    }
    if latest.is_empty() {
        return Err("更新清单缺少版本号".to_string());
    }
    Ok((avail, latest, size, notes))
}

/// 协议错误文本：`ERR <cmd> <hex消息>` 解出 hex 消息；空/其它原样（去首尾空白）。
fn update_err_text(resp: &str) -> String {
    let t = resp.trim();
    if t.is_empty() {
        return "服务未响应".to_string();
    }
    if let Some(rest) = t.strip_prefix("ERR ") {
        let last = rest.split_whitespace().last().unwrap_or("");
        let msg = unhex_or_empty(last);
        if !msg.is_empty() {
            return msg;
        }
    }
    t.to_string()
}

/// 隐去 URL 里的 `user:pass@`，界面展示更新源时不泄露账号密码。
fn redact_url(url: &str) -> String {
    let Some(i) = url.find("://") else {
        return url.to_string();
    };
    let start = i + 3;
    let end = url[start..].find('/').map(|k| start + k).unwrap_or(url.len());
    match url[start..end].rfind('@') {
        Some(at) => format!("{}***@{}", &url[..start], &url[start + at + 1..]),
        None => url.to_string(),
    }
}

fn format_import_result(resp: &str) -> String {
    let t = resp.trim();
    if let Some(rest) = t.strip_prefix("OK vpackimport ") {
        let mut it = rest.split_whitespace();
        let id = it.next().unwrap_or("");
        let _kind = it.next().unwrap_or("");
        let bytes: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        format!("语音包已安装：{}（{}），列表已更新。", id, human_bytes(bytes))
    } else if let Some(hex) = t.strip_prefix("ERR vpack ") {
        format!("导入失败：{}", unhex_or_empty(hex))
    } else if t.is_empty() {
        "导入失败：服务未响应。".to_string()
    } else {
        format!("导入失败：{}", t)
    }
}

fn format_cloud_test(resp: &str) -> String {
    let t = resp.trim();
    if let Some(rest) = t.strip_prefix("OK vtestcloud ") {
        let mut it = rest.split_whitespace();
        let ms = it.next().and_then(|v| v.strip_prefix("ms=")).unwrap_or("?");
        let text = unhex_or_empty(it.next().and_then(|v| v.strip_prefix("text=")).unwrap_or("-"));
        if text.is_empty() {
            format!("连接成功（{} ms）：接口返回空文本（静音测试音频属正常）。", ms)
        } else {
            format!("连接成功（{} ms）：接口返回「{}」。", ms, text)
        }
    } else if let Some(hex) = t.strip_prefix("ERR cloud ") {
        format!("连接失败：{}", unhex_or_empty(hex))
    } else if t.is_empty() {
        "连接测试失败：服务未响应。".to_string()
    } else {
        format!("连接测试失败：{}", t)
    }
}

// ---------------------------------------------------------------------------
// 词库标签页：应答解析、结果文案与本地时间
// ---------------------------------------------------------------------------

/// 概况一行：左侧灰色字段名 + 右侧数值，整行占满。
fn info_row(u: Ui, k: &str, v: String) -> Element<'static, Message> {
    row![
        text(k.to_string()).size(12).color(u.muted),
        Space::new().width(Length::Fill),
        text(v).size(12).color(u.txt),
    ]
    .width(Length::Fill)
    .into()
}

/// 千分位：1873909 → 1,873,909
fn group_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Unix 秒 → 本地时间 `YYYY-MM-DD HH:MM`；0 返回「—」。
fn fmt_unix_local(secs: u64) -> String {
    if secs == 0 {
        return "—".to_string();
    }
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows::Win32::System::Time::FileTimeToSystemTime;
    // FILETIME 以 1601-01-01 UTC 起算、单位 100ns
    let ticks = secs.saturating_add(11_644_473_600).saturating_mul(10_000_000);
    let ft = FILETIME { dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32, dwHighDateTime: (ticks >> 32) as u32 };
    unsafe {
        let mut lft = FILETIME::default();
        if FileTimeToLocalFileTime(&ft, &mut lft).is_err() {
            return "—".to_string();
        }
        let mut st = SYSTEMTIME::default();
        if FileTimeToSystemTime(&lft, &mut st).is_err() {
            return "—".to_string();
        }
        format!("{:04}-{:02}-{:02} {:02}:{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute)
    }
}

fn local_zime_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
}

/// 用户词库目录（服务端未给值时兜底打开）：%LOCALAPPDATA%\Zime\user
fn user_dir_local() -> PathBuf {
    local_zime_dir().join("user")
}

/// 解析服务端 `DICTINFO` 回包。
fn parse_dictinfo(resp: &str) -> DictInfo {
    let mut d = DictInfo::default();
    let t = resp.trim();
    let Some(rest) = t.strip_prefix("OK dictinfo ") else {
        return d;
    };
    for tok in rest.split_whitespace() {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        match k {
            "main" => d.main = v.parse().unwrap_or(0),
            "user" => d.user = v.parse().unwrap_or(0),
            "learn" => d.learn = v == "1",
            "lastlearn" => d.lastlearn = v.parse().unwrap_or(0),
            "lastsync" => d.lastsync = v.parse().unwrap_or(0),
            "has_snap" => d.has_snap = v == "1",
            "path" => d.path = unhex_or_empty(v),
            "sync" => d.sync = unhex_or_empty(v),
            "snap" => d.snap = unhex_or_empty(v),
            "dict" => d.dict = v.to_string(),
            _ => {}
        }
    }
    d
}

/// 解析服务端 `DICTWORDS` 回包 → (总数, 条目列表)。
fn parse_dictwords(resp: &str) -> (usize, Vec<DictRow>) {
    let mut rows = Vec::new();
    let t = resp.trim();
    let Some(rest) = t.strip_prefix("OK dictwords ") else {
        return (0, rows);
    };
    let mut it = rest.split_whitespace();
    let total: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let _shown: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    for tok in it {
        let mut p = tok.split(':');
        let word = unhex_or_empty(p.next().unwrap_or(""));
        let code = unhex_or_empty(p.next().unwrap_or(""));
        let commits: i64 = p.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        if word.is_empty() {
            continue;
        }
        rows.push(DictRow { word, code, commits });
    }
    (total, rows)
}

/// 解析 `OK <head> <数字…>` 形式的回包；头部不符返回 None。
fn dict_ok_nums(resp: &str, head: &str) -> Option<Vec<u64>> {
    let rest = resp.trim().strip_prefix(head)?.trim();
    Some(rest.split_whitespace().map(|x| x.parse().unwrap_or(0)).collect())
}

/// 统一整理词库操作的失败提示：`ERR <code> <hex原因>` → 「<动作>失败：原因」。
fn dict_fail(what: &str, code: &str, resp: &str) -> String {
    let t = resp.trim();
    if t.is_empty() {
        return format!("{}失败：服务未响应。", what);
    }
    if let Some(rest) = t.strip_prefix(&format!("ERR {} ", code)) {
        let detail = unhex_or_empty(rest.trim());
        if !detail.is_empty() {
            return format!("{}失败：{}", what, detail);
        }
    }
    if t == "ERR dictdel notfound" {
        return format!("{}失败：词库里找不到这条词（可能已删除）。", what);
    }
    format!("{}失败：{}", what, t)
}

fn format_dictdel_result(word: &str, resp: &str) -> String {
    if let Some(rest) = resp.trim().strip_prefix("OK dictdel ") {
        format!("已删除「{}」，当前共有 {} 条用户词。", word, rest.trim())
    } else {
        dict_fail(&format!("删除「{}」", word), "dictdel", resp)
    }
}

fn format_dictexport_result(name: &str, resp: &str) -> String {
    if let Some(v) = dict_ok_nums(resp, "OK dictexport ") {
        let n = v.first().copied().unwrap_or(0);
        let bytes = v.get(1).copied().unwrap_or(0);
        format!("已导出 {} 条用户词到 {}（{}）。", group_thousands(n), name, human_bytes(bytes))
    } else {
        dict_fail("导出", "dictexport", resp)
    }
}

fn format_dictimport_result(name: &str, resp: &str) -> String {
    if let Some(v) = dict_ok_nums(resp, "OK dictimport ") {
        let added = v.first().copied().unwrap_or(0);
        let updated = v.get(1).copied().unwrap_or(0);
        let total = v.get(2).copied().unwrap_or(0);
        format!("已从 {} 导入：新增 {} 条，更新 {} 条，当前共 {} 条。", name, added, updated, group_thousands(total))
    } else {
        dict_fail("导入", "dictimport", resp)
    }
}

fn format_dictclear_result(resp: &str) -> String {
    if let Some(v) = dict_ok_nums(resp, "OK dictclear ") {
        let files = v.first().copied().unwrap_or(0);
        let left = v.get(1).copied().unwrap_or(0);
        format!("已清空用户词库（删除 {} 个数据文件），当前剩 {} 条；主词库不受影响。", files, left)
    } else {
        dict_fail("清空", "dictclear", resp)
    }
}

fn voice_models_dir() -> PathBuf {
    if let Ok(d) = std::env::var("ZIME_VOICE_MODELS_DIR") {
        return PathBuf::from(d);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
        .join("voice")
        .join("models")
}

fn lexicon_path() -> PathBuf {
    if let Ok(d) = std::env::var("ZIME_VOICE_LEXICON") {
        return PathBuf::from(d);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
        .join("voice")
        .join("lexicon.tsv")
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// 系统文件选择框（IFileOpenDialog）的通用实现：选单个文件 → 绝对路径；取消返回 None。
fn pick_open_file(title: &str, filter_name: &str, filter_spec: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    let wtitle = zime_reg::wide0(title);
    let wname = zime_reg::wide0(filter_name);
    let wspec = zime_reg::wide0(filter_spec);
    unsafe {
        let inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = (|| -> Option<String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let _ = dialog.SetTitle(PCWSTR(wtitle.as_ptr()));
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(wname.as_ptr()),
                pszSpec: PCWSTR(wspec.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&filters);
            dialog.Show(None).ok()?;
            let item = dialog.GetResult().ok()?;
            let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = pw.to_string().ok();
            CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
            s.filter(|p| !p.is_empty())
        })();
        if inited {
            CoUninitialize();
        }
        r
    }
}

/// 选语音包 zip。
fn pick_zip_file() -> Option<String> {
    pick_open_file("选择 Zime 语音包", "Zime 语音包 (*.zip)", "*.zip")
}

/// 选要导入的词库 TSV。
fn pick_tsv_file() -> Option<String> {
    pick_open_file("选择要导入的词库 TSV", "词库 TSV (*.tsv;*.txt)", "*.tsv;*.txt")
}

/// 系统保存对话框（IFileSaveDialog）的通用实现：选导出位置 → 绝对路径；取消返回 None。
fn pick_save_file(
    title: &str,
    filter_name: &str,
    filter_spec: &str,
    default_ext: &str,
    default_name: &str,
) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
    let wtitle = zime_reg::wide0(title);
    let wname = zime_reg::wide0(filter_name);
    let wspec = zime_reg::wide0(filter_spec);
    let wext = zime_reg::wide0(default_ext);
    let wfile = zime_reg::wide0(default_name);
    unsafe {
        let inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = (|| -> Option<String> {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let _ = dialog.SetTitle(PCWSTR(wtitle.as_ptr()));
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(wname.as_ptr()),
                pszSpec: PCWSTR(wspec.as_ptr()),
            }];
            let _ = dialog.SetFileTypes(&filters);
            let _ = dialog.SetDefaultExtension(PCWSTR(wext.as_ptr()));
            let _ = dialog.SetFileName(PCWSTR(wfile.as_ptr()));
            dialog.Show(None).ok()?;
            let item = dialog.GetResult().ok()?;
            let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = pw.to_string().ok();
            CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
            s.filter(|p| !p.is_empty())
        })();
        if inited {
            CoUninitialize();
        }
        r
    }
}

/// 选要导入的配置备份 .ini。
fn pick_cfg_open() -> Option<String> {
    pick_open_file("选择要导入的 Zime 配置文件", "Zime 配置 (*.ini;*.txt)", "*.ini;*.txt")
}

/// 选配置导出位置 .ini。
fn pick_cfg_save() -> Option<String> {
    pick_save_file(
        "导出 Zime 配置",
        "Zime 配置 (*.ini)",
        "*.ini",
        "ini",
        "Zime-配置备份.ini",
    )
}

/// 选导出词库 TSV 的位置。
fn pick_tsv_save() -> Option<String> {
    pick_save_file("导出用户词库 TSV", "词库 TSV (*.tsv)", "*.tsv", "tsv", "Zime-用户词库.tsv")
}

/// 枚举本机已安装的字体族名（GDI EnumFontFamiliesExW；去重、按名称排序）。
/// 以 `@` 开头的竖排别名与空名跳过；失败返回空表。
fn list_system_fonts() -> Vec<String> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET,
        LOGFONTW, TEXTMETRICW,
    };
    unsafe extern "system" fn cb(
        lpelfe: *const LOGFONTW,
        _lpntme: *const TEXTMETRICW,
        _fonttype: u32,
        lparam: LPARAM,
    ) -> i32 {
        if lpelfe.is_null() || lparam.0 == 0 {
            return 1;
        }
        let lf = &*lpelfe;
        let len = lf.lfFaceName.iter().position(|&c| c == 0).unwrap_or(lf.lfFaceName.len());
        let name = String::from_utf16_lossy(&lf.lfFaceName[..len]);
        if !name.is_empty() && !name.starts_with('@') {
            let v = &mut *(lparam.0 as *mut Vec<String>);
            v.push(name);
        }
        1
    }
    let mut out: Vec<String> = Vec::new();
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return out;
        }
        let mem = CreateCompatibleDC(Some(screen));
        let lf = LOGFONTW {
            lfCharSet: DEFAULT_CHARSET,
            ..Default::default()
        };
        let _ = EnumFontFamiliesExW(
            mem,
            &lf,
            Some(cb),
            LPARAM(&mut out as *mut Vec<String> as isize),
            0,
        );
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
    out.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    out.dedup();
    out
}

/// 系统目录选择框（IFileOpenDialog + FOS_PICKFOLDERS）→ 选中的目录；取消返回 None。
/// 一行下拉字段：自动从 opts 里按当前值选出 selected。
fn pick_field<'a, T, F>(label: &str, opts: Vec<Opt<T>>, cur: &T, on: F, u: Ui) -> Element<'a, Message>
where
    T: ToString + PartialEq + Clone + 'a,
    F: Fn(T) -> Message + 'a,
{
    let sel = sel_of(&opts, cur);
    field(label, pick(opts, sel, on), u)
}

/// 下拉框本体样式：白底 / 浅描边、悬停与展开时描边转品牌蓝。
fn pick_style(t: &Theme, status: pick_list::Status) -> pick_list::Style {
    let u = Ui::of_theme(t);
    let (bg, border) = match status {
        pick_list::Status::Hovered => (u.hover, u.accent),
        pick_list::Status::Opened { .. } => (u.card, u.accent),
        _ => (u.card, u.border),
    };
    pick_list::Style {
        text_color: u.txt,
        placeholder_color: u.muted,
        handle_color: u.muted,
        background: Background::Color(bg),
        border: Border { color: border, width: 1.0, radius: 8.0.into() },
    }
}

/// 下拉菜单样式：与卡片同底同描边，选中项朱砂底（文字按深浅取纸白 / 深墨）。
fn menu_style(t: &Theme) -> iced::overlay::menu::Style {
    let u = Ui::of_theme(t);
    iced::overlay::menu::Style {
        background: Background::Color(u.card),
        border: Border { color: u.border, width: 1.0, radius: 8.0.into() },
        text_color: u.txt,
        selected_text_color: u.on_accent,
        selected_background: Background::Color(u.accent),
        shadow: iced::Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if u.card == Color::WHITE { 0.14 } else { 0.5 }),
            offset: iced::Vector::new(0.0, 3.0),
            blur_radius: 10.0,
        },
    }
}

/// 素笺 SuJian 朱砂强调色（浅色用 #C2462C，深色自动换 #EC6A4C，见 Ui::accent）。
const ACCENT: Color = Color::from_rgb8(0xC2, 0x46, 0x2C);
const ACCENT_ON_DARK: Color = Color::from_rgb8(0xEC, 0x6A, 0x4C);
const TXT: Color = Color::from_rgb8(0x1B, 0x1A, 0x18);
const MUTED: Color = Color::from_rgb8(0x6B, 0x66, 0x5E);
const OK: Color = Color::from_rgb(0.13, 0.62, 0.33);
const WARN: Color = Color::from_rgb(0.85, 0.55, 0.12);

/// 设置界面的整套配色（浅 / 深两套）：与素笺 SuJian 的 theme token 同源——
/// 纸白 / 暖墨底、中性边框与分档悬停；强调色只有一处朱砂（浅 #C2462C / 深 #EC6A4C）。
#[derive(Clone, Copy)]
struct Ui {
    bg: Color,
    card: Color,
    border: Color,
    txt: Color,
    muted: Color,
    hover: Color,
    pressed: Color,
    footer_bg: Color,
    footer_border: Color,
    ok: Color,
    warn: Color,
    /// 朱砂强调色（浅色 / 深色各一档）
    accent: Color,
    /// 压在朱砂强调色上的文字色：浅色朱砂配纸白，深色亮朱砂配深墨（保证对比度）
    on_accent: Color,
    /// 素笺预览用的纸面色（候选窗表面）
    paper: Color,
}

impl Ui {
    fn of(dark: bool) -> Ui {
        if dark {
            Ui {
                bg: Color::from_rgb8(0x1B, 0x1B, 0x19),
                card: Color::from_rgb8(0x23, 0x23, 0x21),
                border: Color::from_rgb8(0x33, 0x33, 0x2F),
                txt: Color::from_rgb8(0xF3, 0xF1, 0xEC),
                muted: Color::from_rgb8(0x9B, 0x97, 0x8D),
                hover: Color::from_rgb8(0x2C, 0x2C, 0x29),
                pressed: Color::from_rgb8(0x38, 0x38, 0x35),
                footer_bg: Color::from_rgb8(0x1F, 0x1F, 0x1D),
                footer_border: Color::from_rgb8(0x33, 0x33, 0x2F),
                ok: Color::from_rgb8(0x5C, 0xC9, 0x94),
                warn: Color::from_rgb8(0xE3, 0xA4, 0x4F),
                accent: ACCENT_ON_DARK,
                on_accent: TXT,
                paper: Color::from_rgb8(0x1B, 0x1B, 0x19),
            }
        } else {
            Ui {
                bg: Color::from_rgb8(0xFA, 0xF9, 0xF7),
                card: Color::WHITE,
                border: Color::from_rgb8(0xE7, 0xE5, 0xE0),
                txt: TXT,
                muted: MUTED,
                hover: Color::from_rgb8(0xF1, 0xEF, 0xEA),
                pressed: Color::from_rgb8(0xE8, 0xE5, 0xDF),
                footer_bg: Color::from_rgb8(0xF4, 0xF2, 0xEE),
                footer_border: Color::from_rgb8(0xE7, 0xE5, 0xE0),
                ok: OK,
                warn: WARN,
                accent: ACCENT,
                on_accent: Color::WHITE,
                paper: Color::WHITE,
            }
        }
    }

    fn of_theme(t: &Theme) -> Ui {
        Ui::of(*t == Theme::Dark)
    }
}

fn section_title(s: &str, u: Ui) -> Element<'static, Message> {
    text(s.to_string()).size(15).color(u.txt).into()
}

/// 卡片内的小节标题：左侧一枚朱砂竖条 + 标题，用来给同一卡片内的选项分组。
fn sub_title(s: &str, u: Ui) -> Element<'static, Message> {
    row![
        container(Space::new().width(Length::Fixed(3.0)).height(Length::Fixed(12.0))).style(
            move |_: &Theme| container::Style {
                background: Some(Background::Color(u.accent)),
                border: Border { radius: 2.0.into(), ..Default::default() },
                ..Default::default()
            }
        ),
        text(s.to_string()).size(13).color(u.txt),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center)
    .into()
}

/// 卡片标题行：标题 + 右侧弱化的「恢复默认」文字按钮（只重置本卡片草稿，点「应用 / 确定」才落盘）。
fn card_head(title: &'static str, u: Ui, card: CardKind) -> Element<'static, Message> {
    row![
        section_title(title, u),
        Space::new().width(Length::Fill),
        button(text("恢复默认").size(11))
            .padding([3, 8])
            .style(ghost_button)
            .on_press(Message::CardReset(card)),
    ]
    .align_y(iced::Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// 输入法状态小标签（默认 / 使用中）：彩色圆角底 + 白字。
fn im_tag(label: &str, color: Color) -> Element<'static, Message> {
    container(text(label.to_string()).size(10).color(Color::WHITE))
        .padding([1, 6])
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(color)),
            border: Border { radius: 5.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

fn option_style(t: &Theme, status: button::Status, selected: bool) -> button::Style {
    let u = Ui::of_theme(t);
    if selected {
        return button::Style {
            background: Some(Background::Color(u.accent)),
            text_color: u.on_accent,
            border: Border { color: u.accent, width: 1.0, radius: 10.0.into() },
            ..Default::default()
        };
    }
    let bg = match status {
        button::Status::Hovered => u.hover,
        button::Status::Pressed => u.pressed,
        _ => u.card,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: u.txt,
        border: Border { color: u.border, width: 1.0, radius: 10.0.into() },
        ..Default::default()
    }
}

/// 两色线性混色（a → b，t ∈ [0, 1]）。
fn mixc(a: Color, b: Color, t: f32) -> Color {
    Color::from_rgb(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
    )
}

/// 主按钮（确定 / 知道了 / 导出诊断包 / 检查更新）：朱砂底、按深浅取纸白或深墨字，8px 圆角。
fn primary_button(t: &Theme, status: button::Status) -> button::Style {
    let u = Ui::of_theme(t);
    let (bg, fg) = match status {
        button::Status::Hovered => (mixc(u.accent, Color::BLACK, 0.10), u.on_accent),
        button::Status::Pressed => (mixc(u.accent, Color::BLACK, 0.22), u.on_accent),
        button::Status::Disabled => (mixc(u.accent, u.bg, 0.55), mixc(u.on_accent, u.bg, 0.45)),
        _ => (u.accent, u.on_accent),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 8.0.into() },
        ..Default::default()
    }
}

/// 次按钮（取消 / 应用 / 改键 / 打开目录）：与主按钮同高同圆角，描边 + 文字；
/// 悬停时描边转朱砂，不可用时置灰——和「确定」是同一套视觉语言。
fn secondary_button(t: &Theme, status: button::Status) -> button::Style {
    let u = Ui::of_theme(t);
    let (bg, border, txt) = match status {
        button::Status::Hovered => (u.hover, u.accent, u.txt),
        button::Status::Pressed => (u.pressed, u.accent, u.txt),
        button::Status::Disabled => (Color::TRANSPARENT, u.border, u.muted),
        _ => (u.card, u.border, u.txt),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: txt,
        border: Border { color: border, width: 1.0, radius: 8.0.into() },
        ..Default::default()
    }
}

/// 警示按钮（删除输入法）：与次按钮同形，悬停/按下时描边与文字转为警示色。
fn danger_button(t: &Theme, status: button::Status) -> button::Style {
    let u = Ui::of_theme(t);
    let (bg, border, txt) = match status {
        button::Status::Hovered => (u.hover, u.warn, u.warn),
        button::Status::Pressed => (u.pressed, u.warn, u.warn),
        button::Status::Disabled => (Color::TRANSPARENT, u.border, u.muted),
        _ => (u.card, u.border, u.txt),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: txt,
        border: Border { color: border, width: 1.0, radius: 8.0.into() },
        ..Default::default()
    }
}

/// 弱化文字按钮（恢复默认）：无底无框，悬停才出现浅底，不与右侧操作按钮抢注意力。
fn ghost_button(t: &Theme, status: button::Status) -> button::Style {
    let u = Ui::of_theme(t);
    let (bg, txt) = match status {
        button::Status::Hovered => (Some(Background::Color(u.hover)), u.txt),
        button::Status::Pressed => (Some(Background::Color(u.pressed)), u.txt),
        button::Status::Disabled => (None, u.muted),
        _ => (None, u.muted),
    };
    button::Style {
        background: bg,
        text_color: txt,
        border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 8.0.into() },
        ..Default::default()
    }
}

/// 勾选框样式：选中朱砂底 + 纸白 / 深墨勾；未选白底描边、悬停描边转朱砂；禁用置灰。
fn checkbox_style(t: &Theme, status: checkbox::Status) -> checkbox::Style {
    let u = Ui::of_theme(t);
    let (checked, hovered, disabled) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true, false),
        checkbox::Status::Disabled { is_checked } => (is_checked, false, true),
    };
    let (bg, border, icon) = if disabled {
        if checked {
            (mixc(u.accent, u.bg, 0.5), mixc(u.accent, u.bg, 0.5), mixc(u.on_accent, u.bg, 0.45))
        } else {
            (mixc(u.card, u.bg, 0.5), u.border, u.muted)
        }
    } else if checked {
        (u.accent, u.accent, u.on_accent)
    } else if hovered {
        (u.card, u.accent, u.on_accent)
    } else {
        (u.card, mixc(u.border, u.txt, 0.42), u.on_accent)
    };
    checkbox::Style {
        background: Background::Color(bg),
        icon_color: icon,
        border: Border { color: border, width: 1.0, radius: 4.0.into() },
        text_color: Some(if disabled { u.muted } else { u.txt }),
    }
}

/// 胶囊滑块开关样式：开启＝朱砂轨道 + 纸白圆钮，关闭＝暖灰轨道 + 纸白圆钮；
/// 悬停轨道微亮 / 加深，禁用置灰；圆角交给 toggler 按高度自算（标准胶囊）。
fn toggler_style(t: &Theme, status: toggler::Status) -> toggler::Style {
    let u = Ui::of_theme(t);
    let dark = *t == Theme::Dark;
    let (on, hovered, disabled) = match status {
        toggler::Status::Active { is_toggled } => (is_toggled, false, false),
        toggler::Status::Hovered { is_toggled } => (is_toggled, true, false),
        toggler::Status::Disabled { is_toggled } => (is_toggled, false, true),
    };
    let knob = if dark { Color::from_rgb8(0xF7, 0xF5, 0xF0) } else { Color::WHITE };
    let off_base = mixc(u.card, u.txt, 0.26);
    let (track, knob) = if disabled {
        (
            if on { mixc(u.accent, u.bg, 0.5) } else { mixc(off_base, u.bg, 0.5) },
            mixc(knob, u.bg, 0.45),
        )
    } else if on {
        let a = if hovered {
            mixc(u.accent, Color::WHITE, if dark { 0.10 } else { 0.08 })
        } else {
            u.accent
        };
        (a, knob)
    } else if hovered {
        (mixc(off_base, u.txt, 0.18), knob)
    } else {
        (off_base, knob)
    };
    toggler::Style {
        background: Background::Color(track),
        background_border_width: 0.0,
        background_border_color: Color::TRANSPARENT,
        foreground: Background::Color(knob),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: None,
        border_radius: None,
        padding_ratio: 0.14,
    }
}

/// 滚动条样式：细圆角滑块、轨道透明；浅色暖灰、深色暖炭，悬停 / 拖动加深。
fn scrollable_style(t: &Theme, status: scrollable::Status) -> scrollable::Style {
    let u = Ui::of_theme(t);
    let dark = *t == Theme::Dark;
    let base =
        if dark { Color::from_rgb8(0x3A, 0x3A, 0x36) } else { Color::from_rgb8(0xD8, 0xD4, 0xCC) };
    let hover =
        if dark { Color::from_rgb8(0x4E, 0x4C, 0x46) } else { Color::from_rgb8(0xC4, 0xBF, 0xB5) };
    let drag =
        if dark { Color::from_rgb8(0x6A, 0x67, 0x5E) } else { Color::from_rgb8(0xAD, 0xA6, 0x9A) };
    let rail = |c: Color| scrollable::Rail {
        background: None,
        border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 3.0.into() },
        scroller: scrollable::Scroller {
            background: Background::Color(c),
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 3.0.into() },
        },
    };
    let (mut v, mut h) = (rail(base), rail(base));
    match status {
        scrollable::Status::Active { .. } => {}
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            is_horizontal_scrollbar_hovered,
            ..
        } => {
            if is_vertical_scrollbar_hovered {
                v = rail(hover);
            }
            if is_horizontal_scrollbar_hovered {
                h = rail(hover);
            }
        }
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged,
            is_horizontal_scrollbar_dragged,
            ..
        } => {
            if is_vertical_scrollbar_dragged {
                v = rail(drag);
            }
            if is_horizontal_scrollbar_dragged {
                h = rail(drag);
            }
        }
    }
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: v,
        horizontal_rail: h,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(if dark {
                Color::from_rgba8(0x2C, 0x2C, 0x29, 0.92)
            } else {
                Color::from_rgba8(0xFF, 0xFF, 0xFF, 0.92)
            }),
            border: Border { color: u.border, width: 1.0, radius: 12.0.into() },
            shadow: iced::Shadow {
                color: Color::from_rgba8(0, 0, 0, 0.18),
                offset: iced::Vector::new(0.0, 2.0),
                blur_radius: 6.0,
            },
            icon: u.muted,
        },
    }
}

fn card(content: Element<'_, Message>, u: Ui) -> Element<'_, Message> {
    container(content)
        .padding(16)
        .width(Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(u.card)),
            border: Border { color: u.border, width: 1.0, radius: 12.0.into() },
            ..Default::default()
        })
        .into()
}

// ---------------------------------------------------------------------------
// 配置 / 管道
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Config {
    entries: Vec<(String, String)>,
}

impl Config {
    fn get(&self, k: &str, def: &str) -> String {
        self.entries.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone()).unwrap_or_else(|| def.to_string())
    }
    fn set(&mut self, k: &str, v: &str) {
        if let Some(e) = self.entries.iter_mut().find(|(kk, _)| kk == k) {
            e.1 = v.to_string();
        } else {
            self.entries.push((k.to_string(), v.to_string()));
        }
    }
    fn flag(&self, k: &str, def: bool) -> bool {
        self.get(k, if def { "1" } else { "0" }).trim() == "1"
    }
    fn schema(&self) -> String {
        self.get("schema", "rime_ice")
    }
    fn emoji(&self) -> bool {
        self.flag("emoji", false)
    }
    fn vertical(&self) -> bool {
        self.get("layout", "horizontal") == "vertical"
    }
    fn page(&self) -> u32 {
        self.get("page", &DEFAULT_PAGE.to_string()).parse().ok().filter(|n| (1..=10).contains(n)).unwrap_or(DEFAULT_PAGE)
    }
    fn fuzzy(&self) -> Vec<String> {
        let s = self.get("fuzzy", "");
        s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
    }
    fn font_px(&self) -> i32 {
        self.get("fontsize", "21").parse().ok().filter(|n| (15..=32).contains(n)).unwrap_or(21)
    }
    fn font_weight(&self) -> u32 {
        let w: u32 = self.get("fontweight", "400").parse().unwrap_or(400);
        if [400, 500, 600, 700].contains(&w) { w } else { 400 }
    }
    fn cand_bg(&self) -> String {
        canon_color(&self.get("cand_bg", "auto"))
    }
    fn cand_text(&self) -> String {
        canon_color(&self.get("cand_text", "auto"))
    }
    fn cand_hl(&self) -> String {
        canon_color(&self.get("cand_hl", "auto"))
    }
    fn sel_bg(&self) -> String {
        canon_color(&self.get("sel_bg", "auto"))
    }
    fn sel_line(&self) -> String {
        canon_color(&self.get("sel_line", "auto"))
    }
    fn sel_fill(&self) -> bool {
        self.flag("sel_fill", true)
    }
    /// 停止输入后是否自动隐藏状态栏（默认开；缺键按旧行为不用管，这里给新默认）
    fn bar_auto_hide(&self) -> bool {
        self.flag("bar_auto_hide", true)
    }
    /// 停止输入多久后自动隐藏状态栏（秒，1–3600，默认 60）
    fn bar_hide_secs(&self) -> u32 {
        self.get("bar_hide_secs", "60")
            .trim()
            .parse()
            .ok()
            .filter(|n| (1..=3600).contains(n))
            .unwrap_or(60)
    }
    /// 前台为全屏应用（游戏 / 全屏视频 / 演示）时是否暂不显示状态栏（默认开）
    fn bar_hide_fullscreen(&self) -> bool {
        self.flag("bar_hide_fullscreen", true)
    }
    /// 候选窗不透明度（60–100，默认 100）
    fn cand_opacity(&self) -> u32 {
        self.get("cand_opacity", "100")
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (60..=100).contains(n))
            .unwrap_or(100)
    }
    /// 候选窗投影开关（默认开）
    fn cand_shadow(&self) -> bool {
        self.flag("cand_shadow", true)
    }
    /// 状态栏按钮显示清单（规范化后的逗号串，空配置 = 全部）
    fn bar_show(&self) -> String {
        canon_bar_show(&self.get("bar_show", ""))
    }
    fn cand_style(&self) -> String {
        match self.get("cand_style", DEFAULT_CAND_STYLE).trim().to_ascii_lowercase().as_str() {
            "single" => "single",
            "single_wrap" => "single_wrap",
            "panel" => "panel",
            "double" => "double",
            _ => DEFAULT_CAND_STYLE,
        }
        .to_string()
    }
    fn single_py(&self) -> bool {
        self.flag("single_py", true)
    }
    /// 中文字体 / 拼音字体族名（空串 = 默认）
    fn font_cn(&self) -> String {
        let v = self.get("font_cn", "").trim().to_string();
        if v == "-" || v.eq_ignore_ascii_case("default") { String::new() } else { v }
    }
    fn font_py(&self) -> String {
        let v = self.get("font_py", "").trim().to_string();
        if v == "-" || v.eq_ignore_ascii_case("default") { String::new() } else { v }
    }
}

/// 颜色配置值规范化：`auto` 或 `#RRGGBB`，非法回落到 `auto`。
fn canon_color(v: &str) -> String {
    let t = v.trim();
    if t.eq_ignore_ascii_case("auto") {
        return "auto".to_string();
    }
    match parse_hex_color(t) {
        Some(c) => format!(
            "#{:02X}{:02X}{:02X}",
            (c.r * 255.0).round() as u8,
            (c.g * 255.0).round() as u8,
            (c.b * 255.0).round() as u8
        ),
        None => "auto".to_string(),
    }
}

/// 读文件尾部最多 max 字节（日志可能很大，只取最近一段）。
fn read_tail(path: &Path, max: usize) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    let start = data.len().saturating_sub(max);
    Some(data[start..].to_vec())
}

/// 读日志尾部并只保留最后 `max_lines` 行（诊断概览摘要用；截断在行中间时丢弃半行）。
fn tail_lines(path: &Path, max_bytes: usize, max_lines: usize) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    let start = data.len().saturating_sub(max_bytes);
    let mut s = String::from_utf8_lossy(&data[start..]).into_owned();
    if start > 0 && data[start - 1] != b'\n' {
        if let Some(p) = s.find('\n') {
            s = s[p + 1..].to_string();
        } else {
            s.clear();
        }
    }
    let lines: Vec<&str> = s.lines().collect();
    let from = lines.len().saturating_sub(max_lines);
    let mut out = lines[from..].join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Some(out)
}

/// 一页式诊断概览：注册态（x64 / x86 DLL）、服务态（管道与 PING）、开机自启项、
/// 仍加载探针 DLL 的宿主进程、最近日志摘要（server.log / probe.log 各最后 20 行）。
fn diag_overview(stamp: &str, logs: &Path) -> String {
    let mut s = String::new();
    s.push_str(&format!("Zime 诊断概览（生成时间 UTC: {}）\n", stamp));
    s.push_str(&format!("版本: {} ({})\n", zime_reg::version_tag(), zime_reg::VERSION));
    s.push_str(&format!(
        "注册状态: {}\n",
        if zime_reg::is_registered() { "已注册" } else { "未注册" }
    ));
    s.push_str(&format!(
        "安装目录: {}\n",
        zime_reg::installed_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "(未知)".to_string())
    ));
    for (label, p) in [
        ("x64 DLL", zime_reg::registered_dll_path()),
        ("x86 DLL", zime_reg::registered_dll_path_x86()),
    ] {
        match p {
            Some(p) => {
                let exists = Path::new(&p).is_file();
                s.push_str(&format!(
                    "  {}: {}（{}）\n",
                    label,
                    p,
                    if exists { "存在" } else { "不存在" }
                ));
            }
            None => s.push_str(&format!("  {}: (无注册记录)\n", label)),
        }
    }
    let svc = if quick_ping() {
        "运行中（管道可连接，PING 正常）"
    } else if zime_reg::server_running() {
        "运行中（管道可连接，但 PING 无响应）"
    } else {
        "未运行（管道不可连接）"
    };
    s.push_str(&format!("服务状态: {}\n", svc));
    s.push_str(&format!(
        "开机自启: {}\n",
        zime_reg::autostart_command().unwrap_or_else(|| "(未设置)".to_string())
    ));
    let hosts = zime_reg::probe_loaded_processes(0);
    if hosts.is_empty() {
        s.push_str("仍加载探针 DLL 的宿主进程: (无)\n");
    } else {
        s.push_str(&format!("仍加载探针 DLL 的宿主进程: {}\n", hosts.len()));
        for h in &hosts {
            s.push_str(&format!("  - {}\n", h));
        }
    }
    for name in ["server.log", "probe.log"] {
        s.push_str(&format!("\n=== {} 最后 20 行 ===\n", name));
        match tail_lines(&logs.join(name), 8 * 1024, 20) {
            Some(t) if !t.is_empty() => s.push_str(&t),
            _ => s.push_str("(无日志)\n"),
        }
    }
    s
}

/// 导出诊断包 zip 到 %LOCALAPPDATA%\Zime\diag\Zime-diag-<stamp>.zip：
/// config.ini（脱敏）+ overview.txt（注册/服务/宿主/日志摘要一页概览）
/// + logs/server.log、logs/probe.log 尾部 64KB + crashes/*.txt（最多 10 份）+ sysinfo.txt。
fn export_diag() -> Result<PathBuf, String> {
    use std::io::Write as _;

    let base = zime_reg::data_dir();
    let diag_dir = base.join("diag");
    std::fs::create_dir_all(&diag_dir).map_err(|e| format!("创建目录失败: {}", e))?;
    let stamp = zime_reg::stamp_utc();
    let out = diag_dir.join(format!("Zime-diag-{}.zip", stamp));
    let file = std::fs::File::create(&out).map_err(|e| format!("创建压缩包失败: {}", e))?;
    let mut zw = zip::ZipWriter::new(file);
    let opt = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let add = |zw: &mut zip::ZipWriter<std::fs::File>, name: &str, data: &[u8]| -> Result<(), String> {
        zw.start_file(name, opt).map_err(|e| e.to_string())?;
        zw.write_all(data).map_err(|e| e.to_string())?;
        Ok(())
    };

    if let Ok(b) = std::fs::read(config_path()) {
        let text = String::from_utf8_lossy(&b);
        // 与 CFGEXPORT 同一口径：诊断包里的 config.ini 恒定清空 voice_key
        add(&mut zw, "config.ini", zime_reg::sanitize_config_text(&text).as_bytes())?;
    }
    let logs = base.join("logs");
    for name in ["server.log", "probe.log"] {
        if let Some(b) = read_tail(&logs.join(name), 64 * 1024) {
            add(&mut zw, &format!("logs/{}", name), &b)?;
        }
    }
    // 崩溃记录：文件名带 UTC 时间戳，倒序取最近 10 份
    let cdir = zime_reg::crashes_dir();
    let mut crashes: Vec<PathBuf> = std::fs::read_dir(&cdir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().map(|x| x == "txt").unwrap_or(false))
                .collect()
        })
        .unwrap_or_default();
    crashes.sort();
    crashes.reverse();
    for p in crashes.into_iter().take(10) {
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if let Ok(b) = std::fs::read(&p) {
                add(&mut zw, &format!("crashes/{}", name), &b)?;
            }
        }
    }
    let envv = |k: &str| std::env::var(k).unwrap_or_else(|_| "?".to_string());
    let sys = format!(
        "Zime 诊断包\n生成时间(UTC): {}\n版本: {} ({})\nOS: {}\n架构: {}\n逻辑处理器: {}\n自启项: {}\n配置: {}\n数据目录: {}\n",
        stamp,
        zime_reg::version_tag(),
        zime_reg::VERSION,
        envv("OS"),
        envv("PROCESSOR_ARCHITECTURE"),
        envv("NUMBER_OF_PROCESSORS"),
        zime_reg::autostart_command().unwrap_or_else(|| "(无)".to_string()),
        config_path().display(),
        base.display()
    );
    add(&mut zw, "sysinfo.txt", sys.as_bytes())?;
    add(&mut zw, "overview.txt", diag_overview(&stamp, &logs).as_bytes())?;
    zw.finish().map_err(|e| format!("写入压缩包失败: {}", e))?;
    Ok(out)
}

/// 页脚状态提示最多占用的字数：超出截断加省略号，避免把右侧按钮挤出窗口。
fn clip_note(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

/// 首启欢迎是否待显示：
/// - 还没有 config.ini（全新安装）→ 显示；
/// - 配置里明确写了 `welcome=0` → 显示；
/// - 写了 `welcome=1` → 不显示；
/// - 老版本留下的配置（没有这个键）→ 不打扰。
fn welcome_pending() -> bool {
    match std::fs::read_to_string(config_path()) {
        Err(_) => true,
        Ok(s) => {
            for line in s.lines() {
                if let Some(v) = line.trim().strip_prefix("welcome=") {
                    return v.trim() != "1";
                }
            }
            false
        }
    }
}

/// 升级后首次打开设置：非首启用户（欢迎卡片不会再出现）且上次看过的版本
/// 不是当前版本时，在「常用」页顶部显示本次更新说明卡片。
fn update_notes_pending() -> bool {
    if welcome_pending() {
        return false;
    }
    ui_state_get("seen_version").trim() != zime_reg::VERSION
}

/// 本次更新的要点（「常用」页更新说明卡片列出）。
const UPDATE_HIGHLIGHTS: [&str; 6] = [
    "「更新」页新增「启动后自动检查更新」开关（默认开）：后台每 6 小时只读公开更新清单，有新版本只在状态栏图标上点一个红点，不会自动下载或安装，也不上传任何本机信息。",
    "安装包瘦身：语音运行库改随语音包分发，主安装包体积减少约 8.6 MB；语音模型与运行库都在「语音」页一次装好。",
    "「常用」页新增「开机自启」开关；写入系统启动项失败时会直接显示失败原因，原设置保持不变。",
    "更新完成时若还有程序（如 WPS、浏览器）占用旧版输入法组件，会提示关闭后重新打开，才会用上本次的新版。",
    "「关于」页导出的诊断包新增一页式概览：注册状态、服务状态、仍加载旧版组件的宿主进程与最近日志摘要。",
    "候选窗启动时预热首帧（缓冲与字体），降低首次弹出延迟；连续输入时不再被出现动效回跳打断。",
];

fn config_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
        .join("config.ini")
}

fn load_config() -> Config {
    let mut c = Config::default();
    if let Ok(s) = std::fs::read_to_string(config_path()) {
        for line in s.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                c.set(k.trim(), v.trim());
            }
        }
    }
    c
}

fn save_config(c: &Config) -> std::io::Result<()> {
    let p = config_path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut out = String::new();
    for (k, v) in &c.entries {
        out.push_str(&format!("{}={}\n", k, v));
    }
    std::fs::write(&p, out)
}

fn open_pipe() -> Option<std::fs::File> {
    for _ in 0..12 {
        if let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).open(PIPE_NAME) {
            return Some(f);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    None
}

fn pipe_batch(commands: &[&str]) -> Option<Vec<String>> {
    use std::io::{BufRead, BufReader, Write};
    let mut f = open_pipe()?;
    f.write_all(format!("HELLO {}\n", PROTO_VERSION).as_bytes()).ok()?;
    let mut reader = BufReader::new(f.try_clone().ok()?);
    let mut hello = String::new();
    reader.read_line(&mut hello).ok()?;
    if !hello.starts_with(&format!("OK {}", PROTO_VERSION)) {
        return None;
    }
    let mut out = Vec::new();
    for cmd in commands {
        f.write_all(format!("{}\n", cmd).as_bytes()).ok()?;
        let mut resp = String::new();
        reader.read_line(&mut resp).ok()?;
        if resp.is_empty() {
            return None;
        }
        out.push(resp);
    }
    Some(out)
}

fn server_request(line: &str) -> Option<String> {
    let r = pipe_batch(&[line])?.into_iter().next()?;
    if line == "PING" && r.trim() != "PONG" {
        return None;
    }
    Some(r)
}

/// 单条连接上的命名管道会话：启动时批量取数据只握手一次、开一次管道。
struct PipeConn {
    f: std::fs::File,
    r: std::io::BufReader<std::fs::File>,
}

impl PipeConn {
    fn open() -> Option<Self> {
        use std::io::BufRead;
        let mut f = open_pipe()?;
        let mut r = std::io::BufReader::new(f.try_clone().ok()?);
        {
            use std::io::Write;
            f.write_all(format!("HELLO {}\n", PROTO_VERSION).as_bytes()).ok()?;
            let mut hello = String::new();
            r.read_line(&mut hello).ok()?;
            if !hello.starts_with(&format!("OK {}", PROTO_VERSION)) {
                return None;
            }
        }
        Some(Self { f, r })
    }

    fn req(&mut self, line: &str) -> Option<String> {
        use std::io::{BufRead, Write};
        self.f.write_all(format!("{}\n", line).as_bytes()).ok()?;
        let mut resp = String::new();
        self.r.read_line(&mut resp).ok()?;
        if resp.is_empty() {
            return None;
        }
        Some(resp)
    }
}

/// 后台：确认后台服务在跑；没在跑就拉起同目录的 `zime-server.exe` 并等它就绪（最多 8 秒）。
/// 全新安装后安装器预热完会停掉服务，首次打开设置界面靠这里自动拉起。
fn ensure_server_ready() -> bool {
    if quick_ping() {
        return true;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let srv = exe.with_file_name("zime-server.exe");
    if !srv.is_file() {
        return false;
    }
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(&srv)
        .current_dir(exe.parent().unwrap_or_else(|| std::path::Path::new(".")))
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW：后台服务不弹黑窗
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    for _ in 0..80 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if quick_ping() {
            return true;
        }
    }
    false
}

/// 设置界面手动「启动服务」：先按常规拉起并等待；仍连不上说明可能有残留的无响应进程
/// （单实例互斥占位导致新进程直接退出），先结束它再拉起一次。
fn start_server_from_ui() -> bool {
    if ensure_server_ready() {
        return true;
    }
    zime_reg::stop_server();
    ensure_server_ready()
}

/// 单次轻量 PING（打开失败立即返回，不跑 open_pipe 的重试等待循环）。
fn quick_ping() -> bool {
    use std::io::{BufRead, BufReader, Write};
    let Ok(mut f) = std::fs::OpenOptions::new().read(true).write(true).open(PIPE_NAME) else {
        return false;
    };
    if f.write_all(format!("HELLO {}\nPING\n", PROTO_VERSION).as_bytes()).is_err() {
        return false;
    }
    let Ok(clone) = f.try_clone() else { return false };
    let mut r = BufReader::new(clone);
    let mut hello = String::new();
    if r.read_line(&mut hello).is_err() || !hello.starts_with(&format!("OK {}", PROTO_VERSION)) {
        return false;
    }
    let mut pong = String::new();
    r.read_line(&mut pong).map(|_| pong.trim() == "PONG").unwrap_or(false)
}

/// 语音页专用的小批量查询：只取 PING / 模型列表 / 可下载清单 / 模型目录，
/// 不跟着词库同步与词条列表一起排队，打开语音页几乎立刻有内容。
fn fetch_voice_responses() -> Vec<String> {
    let mut out: Vec<String> = vec![String::new(); 4];
    let Some(mut c) = PipeConn::open() else {
        return out;
    };
    out[0] = c.req("PING").unwrap_or_default();
    if out[0].trim() != "PONG" {
        return out;
    }
    out[1] = c.req("VPACKLIST").unwrap_or_default();
    out[2] = c.req("VPACKTIERS").unwrap_or_default();
    out[3] = c.req("VPACKDIR").unwrap_or_default();
    out
}

/// 后台线程里一次连管道取齐启动数据，按固定槽位返回（失败的位置为空串）：
/// 0 PING / 1 VPACKLIST / 2 VPACKTIERS / 3 VPACKDIR / 4 DICTINFO /
/// 5 DICTSYNC（仅需要同步时）/ 6 同步后的 DICTINFO / 7 DICTWORDS 300 / 8 UPDATEURL
fn fetch_boot_responses() -> Vec<String> {
    let mut out: Vec<String> = vec![String::new(); 9];
    let Some(mut c) = PipeConn::open() else {
        return out;
    };
    let ping = c.req("PING").unwrap_or_default();
    out[0] = ping.clone();
    if ping.trim() != "PONG" {
        return out;
    }
    out[1] = c.req("VPACKLIST").unwrap_or_default();
    out[2] = c.req("VPACKTIERS").unwrap_or_default();
    out[3] = c.req("VPACKDIR").unwrap_or_default();
    out[4] = c.req("DICTINFO").unwrap_or_default();
    let info = parse_dictinfo(&out[4]);
    if info.lastlearn > info.lastsync {
        out[5] = c.req("DICTSYNC").unwrap_or_default();
        if out[5].trim().starts_with("OK") {
            out[6] = c.req("DICTINFO").unwrap_or_default();
        }
    }
    out[7] = c.req("DICTWORDS 300").unwrap_or_default();
    out[8] = c.req("UPDATEURL").unwrap_or_default();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c3(c: Color) -> [u8; 3] {
        [
            (c.r * 255.0).round().clamp(0.0, 255.0) as u8,
            (c.g * 255.0).round().clamp(0.0, 255.0) as u8,
            (c.b * 255.0).round().clamp(0.0, 255.0) as u8,
        ]
    }

    #[test]
    fn preview_palette_matches_theme_tokens() {
        // 默认态：预览调色板逐值等于默认 token（与服务端 theme::cur() 无自定义时一致）
        for dark in [false, true] {
            let tok = if dark { DEFAULT_PV.dark } else { DEFAULT_PV.light };
            let pv = pv_palette_of(dark, None, None, None, None, None, 100, true, 400, "", "");
            assert_eq!(c3(pv.bg), tok.surface, "dark={} surface", dark);
            assert_eq!(c3(pv.border), tok.border, "dark={} border", dark);
            assert_eq!(c3(pv.line), tok.line, "dark={} line", dark);
            assert_eq!(c3(pv.ink), tok.ink, "dark={} ink", dark);
            assert_eq!(c3(pv.ink2), tok.ink2, "dark={} ink2", dark);
            assert_eq!(c3(pv.ink3), tok.ink3, "dark={} ink3", dark);
            assert_eq!(c3(pv.accent), tok.accent, "dark={} accent", dark);
                // 选中浅底：朱砂按深色 8% / 浅色 4% 叠在表面上
                let exp = mixc(
                    Color::from_rgb8(tok.surface[0], tok.surface[1], tok.surface[2]),
                    Color::from_rgb8(tok.accent[0], tok.accent[1], tok.accent[2]),
                    if dark { 0.08 } else { 0.04 },
                );
                assert_eq!(c3(pv.sel_bg), c3(exp), "dark={} sel_bg", dark);
        }
        // 自定义背景（深底）而文字自动：按亮度配纸白字，派生色 / 描边按 cur() 公式重算
        let bg = parse_hex_color("#232529").unwrap();
        let pv = pv_palette_of(false, Some(bg), None, None, None, None, 100, true, 400, "", "");
        assert_eq!(c3(pv.bg), [0x23, 0x25, 0x29]);
        assert_eq!(c3(pv.ink), [0xF3, 0xF1, 0xEC]);
        let surf = Color::from_rgb8(0x23, 0x25, 0x29);
        let ink = Color::from_rgb8(0xF3, 0xF1, 0xEC);
        assert_eq!(c3(pv.ink2), c3(mixc(surf, ink, 0.68)));
        assert_eq!(c3(pv.ink3), c3(mixc(surf, ink, 0.60)));
        assert_eq!(c3(pv.line), c3(mixc(surf, ink, 0.10)));
        assert_eq!(c3(pv.border), c3(mixc(surf, ink, 0.08)));
        // 仅自定义文字：保留默认描边与默认强调色，line 重算
        let pv = pv_palette_of(false, None, parse_hex_color("#112233"), None, None, None, 100, true, 400, "", "");
        assert_eq!(c3(pv.ink), [0x11, 0x22, 0x33]);
        assert_eq!(c3(pv.border), DEFAULT_PV.light.border);
        assert_eq!(c3(pv.accent), DEFAULT_PV.light.accent);
        assert_eq!(c3(pv.line), c3(mixc(Color::WHITE, Color::from_rgb8(0x11, 0x22, 0x33), 0.10)));
        // 自定义强调色：选中浅底跟随新强调色
        let pv = pv_palette_of(false, None, None, parse_hex_color("#146078"), None, None, 100, true, 400, "", "");
        assert_eq!(c3(pv.accent), [0x14, 0x60, 0x78]);
        assert_eq!(c3(pv.sel_bg), c3(mixc(Color::WHITE, Color::from_rgb8(0x14, 0x60, 0x78), 0.04)));
        // 不透明度：整窗底 alpha 按百分比缩放
        let pv = pv_palette_of(false, None, None, None, None, None, 60, false, 400, "", "");
        assert!((pv.bg.a - 0.6).abs() < 1e-4, "alpha={}", pv.bg.a);
        assert!(!pv.sel_fill);
    }

    #[test]
    fn custom_punct_map_ui_roundtrip() {
        let map = parse_punct_map_ui("39=『』;34=「」;34=【】;bad=xx");
        assert_eq!(canon_punct_map_ui_from(&map), "34=【】;39=『』");
        assert_eq!(parse_punct_map_ui(""), Vec::<(i32, String)>::new());
    }

    #[test]
    fn punct_map_from_config_ui_reads_plain_and_hex() {
        // 服务端落盘是明文
        assert_eq!(punct_map_from_config_ui("34=「」;39=『』"), "34=「」;39=『』");
        // 旧版设置端误写的 hex 串要兼容解码
        assert_eq!(punct_map_from_config_ui(&hex_or_dash("34=「」;39=『』")), "34=「」;39=『』");
        assert_eq!(punct_map_from_config_ui("-"), "");
        assert_eq!(punct_map_from_config_ui(""), "");
        assert_eq!(punct_map_from_config_ui("garbage"), "");
        // 单条明文（偶数 ASCII 字节数）不能因按 hex 解码而 panic / 读空
        assert_eq!(punct_map_from_config_ui("34=「」"), "34=「」");
    }

    #[test]
    fn punct_keys_cover_all_keyboard_symbols() {
        // 按键列表 = ASCII 可打印字符里除字母、数字外的全部键码（主键盘能打出的所有符号键）
        let want: Vec<i32> = (0x21u8..=0x7E)
            .filter(|b| !b.is_ascii_alphanumeric())
            .map(|b| b as i32)
            .collect();
        let mut got: Vec<i32> = PUNCT_KEYS.iter().map(|(k, _)| *k).collect();
        got.sort_unstable();
        got.dedup();
        assert_eq!(got, want);
        assert_eq!(got.len(), PUNCT_KEYS.len(), "按键 keysym 不能重复");
        for (_, label) in PUNCT_KEYS {
            assert!(!label.is_empty());
        }
    }

    #[test]
    fn punct_presets_valid_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for &(sym, name) in PUNCT_PRESETS {
            assert!(!name.is_empty());
            assert!(!sym.is_empty() && sym.chars().count() <= 8, "符号长度非法: {}", sym);
            assert!(
                !sym.chars().any(|c| c.is_control() || matches!(c, ';' | '=')),
                "符号含非法字符: {}",
                sym
            );
            assert_ne!(sym, PUNCT_CUSTOM);
            assert!(seen.insert(sym), "预设符号重复: {}", sym);
            let one = format!("34={}", sym);
            assert_eq!(
                canon_punct_map_ui_from(&parse_punct_map_ui(&one)),
                one,
                "预设应能通过解析: {}",
                sym
            );
        }
    }

    #[test]
    fn preview_constants_match_window_design() {
        // 三处渲染一致性：设置实时预览几何常量 ≈ 服务端 window.rs `T` 设计值
        assert_eq!((PV_WIN_RADIUS, PV_ITEM_RADIUS), (12.0, 8.0));
        assert_eq!((PV_MIN_W, PV_MAX_W), (288.0, 452.0));
        assert_eq!((PV_ITEM_H, PV_ITEM_PAD_X, PV_WORD_GAP), (32.0, 8.0, 4.0));
        assert_eq!((PV_MORE, PV_MORE_ML, PV_FADE_W), (28.0, 4.0, 24.0));
        assert_eq!((PV_D_PAD_T, PV_D_PAD_L, PV_D_PAD_R, PV_D_PAD_B), (8.0, 12.0, 10.0, 6.0));
        assert_eq!((PV_D_TOP_H, PV_D_GAP, PV_D_ROW_H), (20.0, 2.0, 34.0));
        assert_eq!((PV_S_PAD_T, PV_S_PAD_L, PV_S_PAD_R, PV_S_PAD_B, PV_S_ROW_H), (6.0, 12.0, 10.0, 6.0, 32.0));
        assert_eq!((PV_P_W, PV_P_PAD_T, PV_P_PAD_X, PV_P_GRID_GAP), (392.0, 8.0, 8.0, 2.0));
        assert_eq!((PV_P_COLS, PV_P_CELL_PAD, PV_P_FOOT_H, PV_P_FOOT_MT, PV_P_PGBTN), (5, 6.0, 36.0, 4.0, 24.0));
        assert_eq!((PV_V_ROW_H, PV_V_PAD_X, PV_V_PAD_Y, PV_V_MIN_W, PV_V_PAGER_H), (34.0, 6.0, 4.0, 104.0, 26.0));
    }

    #[test]
    fn group_thousands_formats() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1000), "1,000");
        assert_eq!(group_thousands(1873909), "1,873,909");
    }

    #[test]
    fn parse_dictinfo_fields() {
        let resp = format!(
            "OK dictinfo main=1873909 user=3 learn=0 lastlearn=1797389290 lastsync=1797389200 has_snap=1 path={} sync={} snap={} dict=rime_ice\n",
            hex_or_dash(r"C:\u"),
            hex_or_dash(r"S:\sync"),
            hex_or_dash(r"S:\sync\rime_ice.userdb.txt")
        );
        let d = parse_dictinfo(&resp);
        assert_eq!(d.main, 1873909);
        assert_eq!(d.user, 3);
        assert!(!d.learn);
        assert_eq!(d.lastlearn, 1797389290);
        assert_eq!(d.lastsync, 1797389200);
        assert!(d.has_snap);
        assert_eq!(d.path, r"C:\u");
        assert_eq!(d.sync, r"S:\sync");
        assert_eq!(d.snap, r"S:\sync\rime_ice.userdb.txt");
        assert_eq!(d.dict, "rime_ice");
        // 非法 / 失败回包返回默认值，不 panic
        let e = parse_dictinfo("ERR nope");
        assert_eq!((e.main, e.user, e.has_snap), (0, 0, false));
    }

    #[test]
    fn parse_dictwords_entries() {
        let resp = format!("OK dictwords 2 1 {}:{}:28:47", hex_or_dash("你好"), hex_or_dash("ni hao"));
        let (total, rows) = parse_dictwords(&resp);
        assert_eq!(total, 2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].word, "你好");
        assert_eq!(rows[0].code, "ni hao");
        assert_eq!(rows[0].commits, 28);
        let (t0, r0) = parse_dictwords("OK dictwords 0 0");
        assert_eq!((t0, r0.len()), (0, 0));
        assert_eq!(parse_dictwords("LIST 0").0, 0);
    }

    #[test]
    fn format_results() {
        let del = format_dictdel_result("你好", "OK dictdel 1");
        assert!(del.contains("1") && del.contains("你好"), "{}", del);
        assert!(format_dictdel_result("你好", "ERR dictdel notfound").contains("找不到"));
        let err = format_dictimport_result("a.tsv", &format!("ERR dictimport {}", hex_or_dash("不是 TSV")));
        assert!(err.contains("导入失败") && err.contains("不是 TSV"), "{}", err);
        let ok = format_dictimport_result("a.tsv", "OK dictimport 2 1 5");
        assert!(ok.contains("新增 2") && ok.contains("更新 1") && ok.contains("5"), "{}", ok);
        let ex = format_dictexport_result("a.tsv", "OK dictexport 12 2048");
        assert!(ex.contains("12") && ex.contains("2 KB"), "{}", ex);
        let cl = format_dictclear_result("OK dictclear 3 0");
        assert!(cl.contains("3") && cl.contains("清空"), "{}", cl);
        assert!(format_dictclear_result("").contains("服务未响应"));
    }

    #[test]
    fn unix_local_time() {
        assert_eq!(fmt_unix_local(0), "—");
        let s = fmt_unix_local(1_797_389_290);
        assert_eq!(s.len(), 16, "{}", s);
        assert!(s.starts_with("2026-12-"), "{}", s);
    }

    #[test]
    fn parse_zfreq_rows_and_results() {
        let row1 = hex_or_dash("nihao\t你好\t12\tuserfreq\t0");
        let row2 = hex_or_dash("zhongguo\t中国\t0\tsuppressed\t1797389290");
        let resp = format!("OK zfreq 2 {} {}", row1, row2);
        let rows = parse_zfreqlist(&resp);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].word, "你好");
        assert_eq!(rows[0].count, 12);
        assert_eq!(rows[0].source_label(), "词频");
        assert_eq!(rows[1].spelling, "zhongguo");
        assert_eq!(rows[1].source_label(), "已降权");
        assert_eq!(rows[1].ts, 1_797_389_290);
        assert!(parse_zfreqlist("ERR badarg").is_empty());
        assert!(format_zfreqdown_result("中国", "OK zfreqdown 1").contains("不再提示"));
        assert!(format_zfreqdown_result("中国", "OK zfreqdown 0").contains("已在降权"));
        assert!(format_zfreqdel_result("中国", "OK zfreqdel 2").contains("2"));
        assert!(format_zfreqdel_result("中国", "OK zfreqdel 0").contains("没有找到"));
        assert!(format_zfreqdecay_result("OK zfreqdecay 7").contains("7"));
        assert!(format_zfreqclear_result("learned", "OK zfreqclear learned 3").contains("自造词"));
        assert!(format_zfreqclear_result("all", &format!("ERR zfreqclear {}", hex_or_dash("坏了")))
            .contains("坏了"));
    }

    #[test]
    fn parse_removed_im_rows() {
        let tok1 = format!("{}:{}:2:{}", hex_or_dash("0804:00000409"), hex_or_dash("英语"), hex_or_dash("2026-12-26 01:02:03"));
        let resp = format!("OK imremoved 1 {}", tok1);
        let rows = parse_imremoved(&resp);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].spec, "0804:00000409");
        assert_eq!(rows[0].name, "英语");
        assert_eq!(rows[0].order, 2);
        assert_eq!(rows[0].utc, "2026-12-26 01:02:03");
        assert!(parse_imremoved("OK imremoved 0").is_empty());
        assert!(parse_imremoved("ERR x").is_empty());
    }

    #[test]
    fn export_diag_sanitizes_voice_key() {
        use std::io::Read;
        let dir = std::path::PathBuf::from(r"E:\test\scratch\zime_diag_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("ZIME_DATA_DIR", &dir);
        std::fs::write(
            dir.join("config.ini"),
            "schema=rime_ice\nvoice_key=sk-diag-secret\npage=7\n",
        )
        .unwrap();
        let zip_path = export_diag().expect("诊断包应生成成功");
        let f = std::fs::File::open(&zip_path).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let mut s = String::new();
        z.by_name("config.ini").unwrap().read_to_string(&mut s).unwrap();
        assert!(s.contains("schema=rime_ice"));
        assert!(s.contains("page=7"));
        assert!(s.contains("voice_key=\n"));
        assert!(!s.contains("sk-diag-secret"));
        // 一页式概览：注册态 / 服务态 / 宿主段齐全，且摘要只取日志尾部若干行
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("server.log"), "line-1\nline-2\nserver tail marker\n").unwrap();
        let zip_path = export_diag().expect("诊断包应生成成功");
        let f = std::fs::File::open(&zip_path).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let mut ov = String::new();
        z.by_name("overview.txt").unwrap().read_to_string(&mut ov).unwrap();
        assert!(ov.contains("注册状态: "), "{}", ov);
        assert!(ov.contains("服务状态: "), "{}", ov);
        assert!(ov.contains("仍加载探针 DLL 的宿主进程"), "{}", ov);
        assert!(ov.contains("server.log 最后 20 行"), "{}", ov);
        assert!(ov.contains("server tail marker"), "{}", ov);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_phraselist_and_results() {
        // LIST 返回内存里的真实换行文本：解出后可供列表摘要、编辑与先删后加保存复用
        let t1 = hex_or_dash("dz\t地址\n邮编");
        let t2 = hex_or_dash("RQ\t确认");
        let resp = format!("OK zphrase 2 {} {}", t1, t2);
        let rows = parse_phraselist(&resp);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], ("dz".to_string(), "地址\n邮编".to_string()));
        assert_eq!(rows[1], ("rq".to_string(), "确认".to_string()));
        assert!(parse_phraselist("OK zphrase 0").is_empty());
        assert!(parse_phraselist("ERR badarg").is_empty());
        // 空代码 / 空正文的条目跳过
        let bad = format!("OK zphrase 1 {}", hex_or_dash(" \t "));
        assert!(parse_phraselist(&bad).is_empty());
        // 删除应答文案
        let del_ok = format_zphrasedel_result("DZ", "OK zphrasedel 1");
        assert!(del_ok.contains("已删除") && del_ok.contains("dz"), "{}", del_ok);
        let del_no = format_zphrasedel_result("dz", "OK zphrasedel 0");
        assert!(del_no.contains("没有找到"), "{}", del_no);
        let del_err = format_zphrasedel_result("dz", "ERR zphrasedel x");
        assert!(del_err.contains("删除自定义短语"), "{}", del_err);
        // 添加失败提示引导用「换行」按钮或输入字面 \n
        let add_err = format_zphraseadd_result("dz", "地址", "ERR zphrase", false);
        assert!(add_err.contains("换行") && add_err.contains("\\n"), "{}", add_err);
        let add_ok = format_zphraseadd_result("DZ", "地址", "OK zphraseadd 1", false);
        assert!(add_ok.contains("已添加") && add_ok.contains("dz"), "{}", add_ok);
        let add_dup = format_zphraseadd_result("dz", "地址", "OK zphraseadd 0", false);
        assert!(add_dup.contains("已存在"), "{}", add_dup);
        // 编辑保存成功的文案应与「添加」区分，失败时提示「保存失败」
        let edit_ok = format_zphraseadd_result("DZ", "地址", "OK zphraseadd 1", true);
        assert!(edit_ok.contains("已保存修改") && edit_ok.contains("dz"), "{}", edit_ok);
        let edit_err = format_zphraseadd_result("dz", "地址", "ERR zphrase", true);
        assert!(edit_err.contains("保存失败"), "{}", edit_err);
    }
}
