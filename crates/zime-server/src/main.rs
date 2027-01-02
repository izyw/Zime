//! Zime 开发服务进程（P0 提前落地的“瘦 DLL + 服务”架构中的服务端）。
//!
//! 职责：
//! - 托管引擎：自研 Rust 拼音引擎（`native.rs` 适配层），数据目录 `engine\data`；
//! - 经命名管道 `\\.\pipe\zime-server` 为 zime_tsf_probe.dll 提供 `COMMIT` 查询；
//! - 协议带版本握手（`HELLO <ver>`），新旧版本不匹配时拒绝，避免混搭。
//!
//! 为什么单独成进程：更新引擎/词库只需停掉本进程换 exe 再启动（毫秒级），
//! 不用动被 explorer/记事本占用的 TSF DLL，也不用管理员权限。

// 服务是常驻后台进程（开机自启走 HKCU Run）：必须用 GUI 子系统，否则每次启动都会弹一个黑框控制台。
// 诊断信息全部写 `%LOCALAPPDATA%\Zime\logs\server.log`，不依赖 stdout/stderr；
// 日志带内存缓冲批量落盘（主循环每 100ms 冲刷），默认 `CAND`/`FLIP` 行只打摘要，
// 设置环境变量 `ZIME_LOG_VERBOSE=1` 可恢复完整候选列表（`CANDFULL`/`FLIPFULL`）。
#![windows_subsystem = "windows"]

mod symbols;
mod symbols_v;

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};

mod bar;
mod capsule;
mod correct;
mod dict;
mod emojitext;
mod gfx;
mod hotkey;
mod im;
mod native;
mod shapes;
mod shot;
mod theme;
mod voice;
mod window;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
};
use windows::Win32::Foundation::WAIT_TIMEOUT;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentProcessId, GetPriorityClass, OpenThread,
    SetPriorityClass, WaitForSingleObject, BELOW_NORMAL_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
    NORMAL_PRIORITY_CLASS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, MessageBoxW, SetProcessDPIAware, MB_ICONINFORMATION,
    MB_OK,
};

pub const PIPE_NAME: &str = r"\\.\pipe\zime-server";
/// v5：新增 CONF / SET（方案切换、Emoji 开关，设置界面用）。
const PROTO_VERSION: u32 = 5;
/// 语音组合通道：服务端通知探针隐藏窗口「有语音命令待取」的消息号。
const WM_ZIME_VOICE: u32 = 0x8023;
/// 组合中单击 Shift：服务端通知探针「把当前拼音原串作为英文上屏并结束组合」。
const WM_ZIME_SHIFT_SURF: u32 = 0x8024;

/// 语音组合通道：探针隐藏窗口句柄（激活/获焦时由探针上报；0 = 尚无宿主）。
static VOICE_SINK: AtomicIsize = AtomicIsize::new(0);
/// 当前处于激活态的 Zime 宿主：(线程号, 进程号)。探针在 Activate / OnSetFocus / 文档焦点变化上报
/// `IMEACTIVE 1 <pid> <tid>`，Deactivate 上报 `IMEACTIVE 0 <pid> <tid>`。只有前台窗口所在进程在集合里
/// 才认为当前应用在用 Zime（WinUI/打包应用的 TSF 线程不一定等于窗口线程，所以按进程匹配而不是线程）。
static IME_THREADS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
/// 语音组合命令序号（每来一条 VOICE 自增，用来对齐 VOICEGET / VOICEACK）。
static VOICE_SEQ: AtomicU64 = AtomicU64::new(0);

/// 一条待探针执行的语音命令及其完成状态（VOICE 调用方阻塞等待 VOICEACK 唤醒）。
struct VoiceWait {
    seq: u64,
    payload: String,
    done: bool,
    ok: bool,
}

static VOICE_WAIT: Mutex<Option<VoiceWait>> = Mutex::new(None);
static VOICE_CV: Condvar = Condvar::new();
// 服务版本不再单独维护：与产品版本同源（zime_reg::VERSION），握手串形如 zime-server-1.0。

/// 用户配置：输入方案与 Emoji 候选开关。
/// 存 `%LOCALAPPDATA%\Zime\config.ini`（开发版与安装版共用同一份用户偏好）。
#[derive(Clone)]
struct Config {
    schema: String,
    emoji: bool,
    /// 以下四项对应引擎 option：ascii_mode / full_shape / ascii_punct / traditionalization。
    /// ascii 仅会话态（Shift 切换中英文不落盘）：配置文件里的 ascii= 一律忽略，启动固定中文态。
    ascii: bool,
    full: bool,
    punct: bool,
    trad: bool,
    /// 候选是否竖排（layout=vertical）
    vertical: bool,
    /// 每页候选数（3/5/7/9，引擎里是 menu/page_size）
    page: u32,
    /// 状态栏上次被拖到的屏幕坐标；负数表示还没拖过（用默认位置）
    bar_x: i32,
    bar_y: i32,
    /// 状态栏：停止输入后是否自动隐藏（默认开）与等待时长（秒，1..=3600，默认 60）
    bar_auto_hide: bool,
    bar_hide_secs: u32,
    /// 状态栏：前台为全屏应用（游戏 / 全屏视频 / 演示）时是否暂不显示（默认开）
    bar_hide_fullscreen: bool,
    /// 状态栏紧凑模式（默认开）：平时只显示图标+中/英+⋯，悬停展开全部按钮
    bar_compact: bool,
    /// 模糊音规则代码（逗号分隔，细粒度：zh-z,ch-c,...；兼容旧档位 zcs,nl,fh,ng）
    fuzzy: String,
    /// 全局快捷键：每项一个开关 + 一个键位（规范写法，见 hotkey::parse）；
    /// 下标顺序见 hotkey::ACTS：shot/trad/ascii/full/punct/bar/settings
    hot_on: [bool; hotkey::N],
    hot_key: [String; hotkey::N],
    /// 外观主题：auto（跟随系统）/ light / dark
    theme: String,
    /// 候选窗不透明度百分比（60..=100，默认 100）
    cand_opacity: u32,
    /// 候选窗是否带投影（默认 true）
    cand_shadow: bool,
    /// 状态栏显示哪些按钮（逗号分隔：ascii,full,punct,trad,shot,voice,settings；空 = 全部）
    bar_show: String,
    /// 外观自定义：候选窗字号（96 DPI 设计像素 15..=32）、字重（400/500/600/700）、
    /// 候选窗背景色与文字色（"auto" 跟随主题，或 "#RRGGBB"）
    font_px: i32,
    font_weight: u32,
    /// 中文字体（候选词 / 序号 / 提示）与拼音字体（组字串）的字体族名；
    /// 空 = 默认 Microsoft YaHei UI
    font_cn: String,
    font_py: String,
    cand_bg: String,
    cand_text: String,
    /// 强调色（选中候选的序号与批注线、输入光标、状态栏激活键）："auto" 跟随主题（朱砂），或 "#RRGGBB"
    cand_hl: String,
    /// 首选项背景色（选中候选浅底）："auto" 沿用强调色浅底，或 "#RRGGBB" 自定义
    sel_bg: String,
    /// 首选项下方红线（批注线）颜色："auto" 跟随强调色，或 "#RRGGBB" 自定义
    sel_line: String,
    /// 候选窗形态：double（双行，默认）/ single（单行紧凑，不折行）/ single_wrap（单行折行）/ panel（展开面板）
    /// 仅在候选横向排布（layout=horizontal）时生效；layout=vertical 时沿用旧式竖排
    cand_style: String,
    /// 单行形态下是否在候选前显示当前拼音（默认开）
    single_py: bool,
    /// 选中候选是否铺一层极浅的强调色底（默认开；关掉后仅靠序号、加粗与批注线区分）
    sel_fill: bool,
    /// 输入成对符号（括号、引号等）后是否把光标移到两个符号中间（默认开）
    sym_mid: bool,
    /// 自定义标点键映射：`34=「」;39=『』`（keysym 十进制=目标符号），覆盖 Rime 默认标点输出
    punct_map: String,
    /// 首启欢迎是否已看过（设置界面写入；服务端只负责原样保留）
    welcome: bool,
    /// 开机自动启动后台服务（写 HKCU\...\Run\Zime）：输入法常驻必需，恒为开启。
    /// 旧配置里的 autostart=0 读取时一律归一为 true（不再提供关闭入口）；卸载时才删项。
    autostart: bool,
    /// [voice] 云端自备识别（第 4 步）：provider 默认 none；none 时不发任何网络请求。
    /// base_url / model 为空串禁用对应项；key 以 DPAPI 密文的十六进制存盘，内存里用时解密。
    voice_provider: String,
    voice_base_url: String,
    voice_model: String,
    voice_key: String,
    /// 是否明确同意把语音音频发送到云端（默认 0：未经同意绝不发请求）
    cloud_agree: bool,
    /// 语音触发方式：`hold`（按住说话、松手结束，默认）或 `toggle`（按一下开始、再按一下结束）；
    /// 状态栏麦克风按钮与两种模式无关，固定为点击切换。
    voice_mode: String,
    /// 是否在服务启动时后台预热语音模型（默认 0：首次语音输入时懒加载，正常打字不占语音内存）
    voice_warmup: bool,
    /// 语音引擎闲置自动释放秒数（默认 300 = 5 分钟；环境变量 ZIME_VOICE_IDLE_SECS 可覆盖）
    voice_idle_secs: u64,
    /// 用户词典学习开关（默认开）：关闭时在受管 patch 里写 `translator/enable_user_dict: false`
    learn: bool,
    /// 用户词库同步目录（空 = 默认 `%LOCALAPPDATA%\Zime\sync`；可指到网盘目录做跨机同步）
    syncdir: String,
    /// 语音包下载地址（http/https 直链；空 = 用编译期默认 DEFAULT_VPACK_URL）
    vpack_url: String,
    /// 选定的流式 / 精修模型 id（空 = 自动：默认 id 优先，否则取第一个完整同类包）
    voice_stream: String,
    voice_refine: String,
    /// 在线更新清单地址（http/https；空 = 编译期默认 DEFAULT_UPDATE_URL）
    update_url: String,
    /// 输入法管理器：切换到某款输入法的全局热键，`spec=key;spec=key`（见 im.rs）
    im_hot: String,
    /// 启动后自动在后台检查新版本（默认开）：只在状态栏图标上点一个红点，不自动下载；
    /// 检查只读取更新清单，不上传任何本机信息；可在设置里关闭。
    update_auto: bool,
    /// 上下文联想（实验，默认关）：输入拼音时探针查 predict.tsv，把预测词注入/提前到候选栏。
    predict: bool,
    /// 上屏后 Backspace 回退重开候选（默认开；探针读取 config.ini 生效）
    undo_backspace: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            schema: "rime_ice".to_string(),
            emoji: false,
            ascii: false,
            full: false,
            punct: false,
            trad: false,
            vertical: false,
            page: 7,
            bar_x: -1,
            bar_y: -1,
            bar_auto_hide: true,
            bar_hide_secs: bar::HIDE_SECS_DEFAULT,
            bar_hide_fullscreen: true,
            bar_compact: true,
            fuzzy: String::new(),
            hot_on: std::array::from_fn(|i| hotkey::ACTS[i].default_on),
            hot_key: std::array::from_fn(|i| hotkey::ACTS[i].default_key.to_string()),
            theme: "light".to_string(),
            cand_opacity: theme::OPACITY_DEFAULT,
            cand_shadow: true,
            bar_show: "ascii,full,punct,trad,shot,voice,settings".to_string(),
            font_px: theme::FONT_PX_DEFAULT,
            font_weight: theme::FONT_WEIGHT_DEFAULT,
            font_cn: String::new(),
            font_py: String::new(),
            cand_bg: "auto".to_string(),
            cand_text: "auto".to_string(),
            cand_hl: "auto".to_string(),
            sel_bg: "auto".to_string(),
            sel_line: "auto".to_string(),
            cand_style: "single".to_string(),
            single_py: true,
            sel_fill: true,
            sym_mid: true,
            punct_map: "91=「」;123=〔〕".to_string(),
            welcome: false,
            autostart: true,
            voice_provider: "none".to_string(),
            voice_base_url: String::new(),
            voice_model: String::new(),
            voice_key: String::new(),
            cloud_agree: false,
            voice_mode: "hold".to_string(),
            voice_warmup: false,
            voice_idle_secs: voice::IDLE_RELEASE_DEFAULT_SECS,
            learn: true,
            syncdir: String::new(),
            vpack_url: String::new(),
            voice_stream: String::new(),
            voice_refine: String::new(),
            update_url: String::new(),
            im_hot: String::new(),
            update_auto: true,
            predict: false,
            undo_backspace: true,
        }
    }
}

fn config_path() -> std::path::PathBuf {
    data_home().join("config.ini")
}

/// 配置缓存：CAND / COMMIT / PUNCT 等热路径都会读 config.ini，但文件极少变。
/// 缓存保存 `Arc<Config>`，读调用方克隆 Arc 即可（不复制 ~30 个 String 字段）。
/// 按 (修改时间, 长度) 命中缓存，外部改动（编辑器保存）会重新读盘；save_config 写盘后清空。
static CFG_CACHE: Mutex<Option<((std::time::SystemTime, u64), Arc<Config>)>> = Mutex::new(None);
/// 最近一次配置元数据检查的单调时间（ms）；`load_config_fast` 在同一个 50ms 窗口内复用缓存，
/// 避免每键两次 `metadata` 系统调用。外部编辑最迟 50ms 后生效；设置界面自身保存会立即清空缓存。
static CFG_LAST_STAT_MS: AtomicU64 = AtomicU64::new(0);
fn mono_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}
/// 配置代次：每次磁盘配置被重新读取（含外部编辑）递增，作为排序缓存键的一部分，
/// 让 `rank_items` 命中缓存时无需再读 config.ini / 克隆整个 Config。
static CFG_GEN: AtomicU64 = AtomicU64::new(1);
fn bump_cfg_gen() {
    CFG_GEN.fetch_add(1, Ordering::SeqCst);
}

/// 精确读取配置（检查磁盘元数据；有变化就重读，返回共享快照）。
fn load_config_exact() -> Arc<Config> {
    let path = config_path();
    let meta = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok().map(|t| (t, m.len())));
    if let Some(key) = meta {
        if let Ok(g) = CFG_CACHE.lock() {
            if let Some((k, c)) = g.as_ref() {
                if *k == key {
                    return Arc::clone(c);
                }
            }
        }
    }
    let mut c = Config::default();
    if let Ok(s) = std::fs::read_to_string(&path) {
        for line in s.lines() {
            let line = line.trim();
            if let Some(v) = line.strip_prefix("schema=") {
                if !v.is_empty() {
                    c.schema = v.to_string();
                }
            } else if let Some(v) = line.strip_prefix("emoji=") {
                c.emoji = truthy(v);
            } else if let Some(_v) = line.strip_prefix("ascii=") {
                // 「英/中」是会话态，不持久化：切回/重启固定回到中文输入，忽略旧配置里的 ascii=1
                c.ascii = false;
            } else if let Some(v) = line.strip_prefix("full=") {
                c.full = truthy(v);
            } else if let Some(v) = line.strip_prefix("punct=") {
                c.punct = truthy(v);
            } else if let Some(v) = line.strip_prefix("trad=") {
                c.trad = truthy(v);
            } else if let Some(v) = line.strip_prefix("layout=") {
                c.vertical = v.trim().eq_ignore_ascii_case("vertical");
            } else if let Some(v) = line.strip_prefix("page=") {
                if let Ok(n) = v.trim().parse::<u32>() {
                    c.page = n.clamp(1, 10);
                }
            } else if let Some(v) = line.strip_prefix("barx=") {
                if let Ok(n) = v.trim().parse::<i32>() {
                    c.bar_x = n;
                }
            } else if let Some(v) = line.strip_prefix("bary=") {
                if let Ok(n) = v.trim().parse::<i32>() {
                    c.bar_y = n;
                }
            } else if let Some(v) = line.strip_prefix("bar_auto_hide=") {
                c.bar_auto_hide = truthy(v);
            } else if let Some(v) = line.strip_prefix("bar_hide_secs=") {
                if let Ok(n) = v.trim().parse::<u32>() {
                    c.bar_hide_secs = n.clamp(bar::HIDE_SECS_MIN, bar::HIDE_SECS_MAX);
                }
            } else if let Some(v) = line.strip_prefix("bar_hide_fullscreen=") {
                c.bar_hide_fullscreen = truthy(v);
            } else if let Some(v) = line.strip_prefix("bar_compact=") {
                c.bar_compact = truthy(v);
            } else if let Some(v) = line.strip_prefix("fuzzy=") {
                c.fuzzy = v.trim().to_string();
            } else if let Some((k, v)) = line.strip_prefix("hot_").and_then(|r| r.split_once('=')) {
                // hot_<id> = 开关；hot_<id>_key = 键位
                if let Some(id) = k.strip_suffix("_key") {
                    if let Some(i) = hotkey::index_of(id) {
                        if let Some(norm) = hotkey::normalize(v) {
                            c.hot_key[i] = norm;
                        }
                    }
                } else if let Some(i) = hotkey::index_of(k.trim()) {
                    c.hot_on[i] = truthy(v);
                }
            } else if let Some(v) = line.strip_prefix("theme=") {
                if let Some(m) = theme::parse_mode(v) {
                    c.theme = m.to_string();
                }
            } else if line.starts_with("theme_preset=") {
                // 旧配置里的整套主题预设已移除，忽略即可；自定义颜色仍生效
            } else if let Some(v) = line.strip_prefix("cand_opacity=") {
                if let Ok(n) = v.trim().parse::<u32>() {
                    c.cand_opacity = n.clamp(theme::OPACITY_MIN, theme::OPACITY_MAX);
                }
            } else if let Some(v) = line.strip_prefix("cand_shadow=") {
                c.cand_shadow = truthy(v);
            } else if let Some(v) = line.strip_prefix("bar_show=") {
                c.bar_show = bar::canon_show(v);
            } else if let Some(v) = line.strip_prefix("fontsize=") {
                if let Ok(n) = v.trim().parse::<i32>() {
                    c.font_px = n.clamp(theme::FONT_PX_MIN, theme::FONT_PX_MAX);
                }
            } else if let Some(v) = line.strip_prefix("fontweight=") {
                if let Ok(n) = v.trim().parse::<u32>() {
                    if theme::FONT_WEIGHTS.contains(&n) {
                        c.font_weight = n;
                    }
                }
            } else if let Some(v) = line.strip_prefix("font_cn=") {
                let t = v.trim();
                if t != "-" && !t.eq_ignore_ascii_case("default") {
                    c.font_cn = t.to_string();
                }
            } else if let Some(v) = line.strip_prefix("font_py=") {
                let t = v.trim();
                if t != "-" && !t.eq_ignore_ascii_case("default") {
                    c.font_py = t.to_string();
                }
            } else if let Some(v) = line.strip_prefix("cand_bg=") {
                c.cand_bg = canon_color(v);
            } else if let Some(v) = line.strip_prefix("cand_text=") {
                c.cand_text = canon_color(v);
            } else if let Some(v) = line.strip_prefix("cand_hl=") {
                c.cand_hl = canon_color(v);
            } else if let Some(v) = line.strip_prefix("sel_bg=") {
                c.sel_bg = canon_color(v);
            } else if let Some(v) = line.strip_prefix("sel_line=") {
                c.sel_line = canon_color(v);
            } else if let Some(v) = line.strip_prefix("cand_style=") {
                if let Some(s) = theme::parse_cand_style(v) {
                    c.cand_style = s.to_string();
                }
            } else if let Some(v) = line.strip_prefix("single_py=") {
                c.single_py = truthy(v);
            } else if let Some(v) = line.strip_prefix("sel_fill=") {
                c.sel_fill = truthy(v);
            } else if let Some(v) = line.strip_prefix("sym_mid=") {
                c.sym_mid = truthy(v);
            } else if let Some(v) = line.strip_prefix("punct_map=") {
                c.punct_map = punct_map_from_config(v);
            } else if let Some(v) = line.strip_prefix("welcome=") {
                c.welcome = truthy(v);
            } else if let Some(_v) = line.strip_prefix("autostart=") {
                // 开机自启恒开（输入法常驻必需）：旧配置里的 0 一律归一为 true
                c.autostart = true;
            } else if let Some(v) = line.strip_prefix("voice_provider=") {
                let v = v.trim();
                c.voice_provider = if v.eq_ignore_ascii_case("openai") { "openai".into() } else { "none".into() };
            } else if let Some(v) = line.strip_prefix("voice_base_url=") {
                c.voice_base_url = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("voice_model=") {
                c.voice_model = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("voice_key=") {
                c.voice_key = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("cloud_agree=") {
                c.cloud_agree = truthy(v);
            } else if let Some(v) = line.strip_prefix("voice_mode=") {
                c.voice_mode = if v.trim().eq_ignore_ascii_case("toggle") { "toggle".into() } else { "hold".into() };
            } else if let Some(v) = line.strip_prefix("voice_warmup=") {
                c.voice_warmup = truthy(v);
            } else if let Some(v) = line.strip_prefix("voice_idle_secs=") {
                c.voice_idle_secs = v.trim().parse::<u64>().unwrap_or(300).clamp(30, 86_400);
            } else if let Some(v) = line.strip_prefix("learn=") {
                c.learn = truthy(v);
            } else if let Some(v) = line.strip_prefix("syncdir=") {
                c.syncdir = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("vpack_url=") {
                c.vpack_url = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("voice_stream=") {
                c.voice_stream = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("voice_refine=") {
                c.voice_refine = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("update_url=") {
                c.update_url = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("im_hot=") {
                c.im_hot = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("update_auto=") {
                c.update_auto = truthy(v);
            } else if let Some(v) = line.strip_prefix("predict=") {
                c.predict = truthy(v);
            } else if let Some(v) = line.strip_prefix("undo_backspace=") {
                c.undo_backspace = truthy(v);
            }
        }
    }
    let arc = Arc::new(c);
    if let Some(key) = meta {
        if let Ok(mut g) = CFG_CACHE.lock() {
            *g = Some((key, Arc::clone(&arc)));
        }
    }
    bump_cfg_gen();
    arc
}

/// 配置读取（可修改调用方）：返回独立副本，语义与旧实现一致（每次检查磁盘元数据）。
fn load_config() -> Config {
    (*load_config_exact()).clone()
}

/// 热路径配置读取：50ms 内复用缓存（不重复 stat、不克隆 String 字段）。
fn load_config_fast() -> Arc<Config> {
    let now = mono_ms();
    let last = CFG_LAST_STAT_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 50 {
        if let Ok(g) = CFG_CACHE.lock() {
            if let Some((_, c)) = g.as_ref() {
                return Arc::clone(c);
            }
        }
    }
    let c = load_config_exact();
    CFG_LAST_STAT_MS.store(mono_ms(), Ordering::Relaxed);
    c
}

fn truthy(v: &str) -> bool {
    let v = v.trim();
    v == "1" || v.eq_ignore_ascii_case("true")
}

/// 颜色配置值规范化：`auto` 或 `#RRGGBB`，非法一律回落到 `auto`。
fn canon_color(v: &str) -> String {
    let t = v.trim();
    if t.eq_ignore_ascii_case("auto") {
        return "auto".to_string();
    }
    match theme::parse_color(t) {
        Some(c) => theme::format_color(c),
        None => "auto".to_string(),
    }
}

/// 候选窗最近一次有效的光标坐标（屏幕坐标）。防御：探针偶发上报 (0,0) / 越界值时
/// 不能让候选窗甩到屏幕左上角，应沿用上一次的有效位置。
static LAST_CAND_POS: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// 屏幕坐标是否落在虚拟桌面附近（过滤探针拿不到光标时的 (0,0) / 垃圾值）。
fn pos_sane(x: i32, y: i32) -> bool {
    if x == 0 && y == 0 {
        return false;
    }
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        x >= vx - 32 && x <= vx + vw + 32 && y >= vy - 32 && y <= vy + vh + 64
    }
}

fn sane_cand_pos(x: i32, y: i32) -> (i32, i32) {
    let ok = pos_sane(x, y);
    if ok {
        if let Ok(mut g) = LAST_CAND_POS.lock() {
            *g = Some((x, y));
        }
        (x, y)
    } else if let Some(p) = LAST_CAND_POS.lock().ok().and_then(|g| *g) {
        log(&format!("CAND bad pos ({},{}), reuse last ({},{})", x, y, p.0, p.1));
        p
    } else {
        // 还没拿到过任何有效坐标：让窗口层按工作区夹取到可见位置
        (x, y)
    }
}

/// 把配置里的外观自定义（字号 / 字重 / 配色 / 候选窗形态）灌进 theme。
fn apply_style(c: &Config) {
    theme::set_opacity(c.cand_opacity);
    theme::set_shadow(c.cand_shadow);
    bar::set_buttons(&c.bar_show);
    theme::set_font_px(c.font_px);
    theme::set_font_weight(c.font_weight);
    theme::set_font_cn(&c.font_cn);
    theme::set_font_py(&c.font_py);
    theme::set_cand_bg(if c.cand_bg == "auto" { None } else { theme::parse_color(&c.cand_bg) });
    theme::set_cand_text(if c.cand_text == "auto" { None } else { theme::parse_color(&c.cand_text) });
    theme::set_cand_hl(if c.cand_hl == "auto" { None } else { theme::parse_color(&c.cand_hl) });
    theme::set_sel_bg(if c.sel_bg == "auto" { None } else { theme::parse_color(&c.sel_bg) });
    theme::set_sel_line(if c.sel_line == "auto" { None } else { theme::parse_color(&c.sel_line) });
    theme::set_cand_style(&c.cand_style);
    theme::set_single_py(c.single_py);
    theme::set_sel_fill(c.sel_fill);
    // 状态栏自动隐藏：窗口还没建时只落静态量，第一次输入活动挂计时即可生效
    bar::set_auto_hide(c.bar_auto_hide, c.bar_hide_secs);
    // 全屏应用时暂不显示状态栏（默认开）
    bar::set_hide_fullscreen(c.bar_hide_fullscreen);
    bar::set_compact(c.bar_compact);
}

/// 原子写文件：先写同目录临时文件，再 rename 覆盖目标；失败时清理临时文件。
/// 用于配置与用户数据落盘，避免中途失败留下半截文件。
fn atomic_write(p: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = p.with_extension(format!("tmp.{}.{}", std::process::id(), stamp));
    let r = (|| -> std::io::Result<()> {
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, p)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

fn save_config(c: &Config) -> std::io::Result<()> {
    let p = config_path();
    let mut hots = String::new();
    for i in 0..hotkey::N {
        let id = hotkey::ACTS[i].id;
        hots.push_str(&format!(
            "hot_{}={}\nhot_{}_key={}\n",
            id, c.hot_on[i] as u8, id, c.hot_key[i]
        ));
    }
    atomic_write(
        &p,
        format!(
            "schema={}\nemoji={}\nascii={}\nfull={}\npunct={}\ntrad={}\nlayout={}\npage={}\nbarx={}\nbary={}\nbar_auto_hide={}\nbar_hide_secs={}\nbar_show={}\nbar_hide_fullscreen={}\nbar_compact={}\nfuzzy={}\n{}theme={}\ncand_opacity={}\ncand_shadow={}\nfontsize={}\nfontweight={}\nfont_cn={}\nfont_py={}\ncand_bg={}\ncand_text={}\ncand_hl={}\nsel_bg={}\nsel_line={}\ncand_style={}\nsingle_py={}\nsel_fill={}\nsym_mid={}\npunct_map={}\nwelcome={}\nautostart={}\nvoice_provider={}\nvoice_base_url={}\nvoice_model={}\nvoice_key={}\ncloud_agree={}\nvoice_mode={}\nlearn={}\nsyncdir={}\nvpack_url={}\nvoice_stream={}\nvoice_refine={}\nupdate_url={}\nim_hot={}\nupdate_auto={}\npredict={}\nundo_backspace={}\nvoice_warmup={}\nvoice_idle_secs={}\n",
            c.schema,
            c.emoji as u8,
            0u8, // ascii 是会话态，不落盘（始终写 0）
            c.full as u8,
            c.punct as u8,
            c.trad as u8,
            if c.vertical { "vertical" } else { "horizontal" },
            c.page,
            c.bar_x,
            c.bar_y,
            c.bar_auto_hide as u8,
            c.bar_hide_secs,
            c.bar_show,
            c.bar_hide_fullscreen as u8,
            c.bar_compact as u8,
            c.fuzzy,
            hots,
            c.theme,
            c.cand_opacity,
            c.cand_shadow as u8,
            c.font_px,
            c.font_weight,
            if c.font_cn.trim().is_empty() { "-" } else { c.font_cn.trim() },
            if c.font_py.trim().is_empty() { "-" } else { c.font_py.trim() },
            c.cand_bg,
            c.cand_text,
            c.cand_hl,
            c.sel_bg,
            c.sel_line,
            c.cand_style,
            c.single_py as u8,
            c.sel_fill as u8,
            c.sym_mid as u8,
            c.punct_map,
            c.welcome as u8,
            c.autostart as u8,
            c.voice_provider,
            c.voice_base_url,
            c.voice_model,
            c.voice_key,
            c.cloud_agree as u8,
            c.voice_mode,
            c.learn as u8,
            c.syncdir,
            c.vpack_url,
            c.voice_stream,
            c.voice_refine,
            c.update_url,
            c.im_hot,
            c.update_auto as u8,
            c.predict as u8,
            c.undo_backspace as u8,
            c.voice_warmup as u8,
            c.voice_idle_secs
        )
        .as_bytes(),
    )?;
    if let Ok(mut g) = CFG_CACHE.lock() {
        *g = None;
    }
    bump_rank_gen();
    Ok(())
}

// ---------------------------------------------------------------- Rime 数据目录

fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

fn data_home() -> std::path::PathBuf {
    // 与 zime-reg / 设置页共用同一口径：`ZIME_DATA_DIR` 可整体隔离测试数据
    zime_reg::data_dir()
}

/// 用户数据目录：`%LOCALAPPDATA%\Zime\user`（隐藏环境变量 `ZIME_USER_DIR` 可覆盖，供测试隔离）。
fn native_user_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("ZIME_USER_DIR") {
        if !d.is_empty() {
            return std::path::PathBuf::from(d);
        }
    }
    data_home().join("user")
}

/// 默认同步目录：`%LOCALAPPDATA%\Zime\sync`（`syncdir` 配置非空时用配置值）。
fn default_sync_dir() -> std::path::PathBuf {
    data_home().join("sync")
}

fn effective_sync_dir(cfg: &Config) -> std::path::PathBuf {
    let v = cfg.syncdir.trim();
    if v.is_empty() {
        default_sync_dir()
    } else {
        std::path::PathBuf::from(v)
    }
}

/// YAML 双引号字符串（路径里的反斜杠要转义）。
fn yaml_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn gen_install_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let x = n ^ (pid.wrapping_mul(0x9e37_79b9_7f4a_7c15)) ^ (n.rotate_left(47));
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (x & 0xffff_ffff) as u32,
        ((x >> 32) & 0xffff) as u16,
        ((x >> 48) & 0xfff) as u16,
        ((x >> 60) & 0xfff) as u16,
        ((x >> 72) & 0xffff_ffff_ffff) as u64
    )
}

/// 保证 `<user>/installation.yaml` 里有 `installation_id`，并把 `sync_dir` 对齐到当前生效目录
/// （首次从安装目录种子拷贝后，sync_dir 还指着 Program Files 下的只读路径，必须改到可写位置）。
fn ensure_installation_yaml(user: &std::path::Path, sync_dir: &std::path::Path) {
    let path = user.join("installation.yaml");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut have_id = false;
    let mut wrote_sync = false;
    for line in old.lines() {
        let t = line.trim_start();
        if t.starts_with("installation_id:") {
            let v = t.trim_start_matches("installation_id:").trim().trim_matches('"');
            if !v.is_empty() {
                have_id = true;
            }
            lines.push(line.to_string());
        } else if t.starts_with("sync_dir:") {
            lines.push(format!("sync_dir: {}", yaml_quote(&sync_dir.to_string_lossy())));
            wrote_sync = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if !have_id {
        lines.insert(0, format!("installation_id: \"{}\"", gen_install_id()));
    }
    if !wrote_sync {
        lines.push(format!("sync_dir: {}", yaml_quote(&sync_dir.to_string_lossy())));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    if text != old {
        let _ = std::fs::write(&path, text);
    }
}

/// 引擎后端（自研拼音引擎适配层，`native.rs`）。
enum Backend {
    Native(native::Native),
}

impl Backend {
    fn set_option(&mut self, name: &str, on: bool) {
        match self {
            Backend::Native(r) => r.set_option(name, on),
        }
    }
    fn get_option(&mut self, name: &str) -> bool {
        match self {
            Backend::Native(r) => r.get_option(name),
        }
    }
    fn select_schema(&mut self, id: &str) -> bool {
        match self {
            Backend::Native(r) => r.select_schema(id),
        }
    }
    fn set_context_text(&mut self, text: &str) {
        match self {
            Backend::Native(r) => r.set_context_text(text),
        }
    }
    fn candidates(&mut self, spelling: &str) -> native::Candidates {
        match self {
            Backend::Native(r) => r.candidates(spelling),
        }
    }
    fn flip(&mut self, forward: bool) -> native::Candidates {
        match self {
            Backend::Native(r) => r.flip(forward),
        }
    }
    fn commit_ex(&mut self, spelling: &str, index: usize) -> (Option<String>, Option<String>) {
        match self {
            Backend::Native(r) => r.commit_ex(spelling, index),
        }
    }
    fn commit_quiet(&mut self, spelling: &str, index: usize) -> (Option<String>, Option<String>) {
        match self {
            Backend::Native(r) => r.commit_quiet(spelling, index),
        }
    }
    fn punct(&mut self, keysym: i32) -> Option<String> {
        match self {
            Backend::Native(r) => r.punct(keysym),
        }
    }
    fn clear(&mut self) {
        match self {
            Backend::Native(r) => r.clear(),
        }
    }
    fn page_size(&mut self) -> i32 {
        match self {
            Backend::Native(r) => r.page_size(),
        }
    }
    fn set_page_size(&mut self, n: i32, fuzzy: &[String]) -> Result<(), String> {
        match self {
            Backend::Native(r) => r.set_page_size(n, fuzzy),
        }
    }
    fn set_fuzzy(&mut self, codes: &[String], page: i32) -> Result<(), String> {
        match self {
            Backend::Native(r) => r.set_fuzzy(codes, page),
        }
    }
    fn set_learn(&mut self, learn: bool, page: i32) -> Result<(), String> {
        match self {
            Backend::Native(r) => r.set_learn(learn, page),
        }
    }
}

/// 引擎全局：适配层非线程安全，服务主循环（单线程）串行访问。
struct Eng(Option<Backend>);
unsafe impl Send for Eng {}
static ENGINE: Mutex<Eng> = Mutex::new(Eng(None));

fn with_engine<R>(f: impl FnOnce(&mut Backend) -> R) -> Option<R> {
    let mut g = ENGINE.lock().ok()?;
    g.0.as_mut().map(f)
}

/// 访问引擎适配层；引擎未加载时返回 None。
fn with_native<R>(f: impl FnOnce(&mut native::Native) -> R) -> Option<R> {
    let mut g = ENGINE.lock().ok()?;
    match g.0.as_mut() {
        Some(Backend::Native(n)) => Some(f(n)),
        _ => None,
    }
}

fn native_data_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("ZIME_ENGINE_DATA") {
        if !d.is_empty() {
            return std::path::PathBuf::from(d);
        }
    }
    exe_dir().join("engine").join("data")
}

/// 宿主词频/单字表目录：随包 `engine\host`（`base.dict.yaml` + `8105.dict.yaml`），
/// 隐藏环境变量 `ZIME_HOST_DICT` 可覆盖（测试隔离）。
fn host_dict_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("ZIME_HOST_DICT") {
        if !d.is_empty() {
            return std::path::PathBuf::from(d);
        }
    }
    native_data_dir()
        .parent()
        .map(|p| p.join("host"))
        .unwrap_or_else(|| exe_dir().join("engine").join("host"))
}

/// 加载自研引擎：数据目录 `ZIME_ENGINE_DATA` 或 `exe\engine\data`，用户层 `%LOCALAPPDATA%\Zime\user`。
fn init_engine() {
    let cfg = load_config();
    let data_dir = native_data_dir();
    let user = native_user_dir();
    let fuzzy = fuzzy_list(&cfg.fuzzy);
    let t0 = std::time::Instant::now();
    match native::Native::load(
        &data_dir,
        &user,
        &cfg.schema,
        cfg.page.clamp(1, 10) as i32,
        &fuzzy,
        cfg.emoji,
        cfg.learn,
        cfg.trad,
    ) {
        Ok(mut n) => {
            let load_ms = t0.elapsed().as_millis();
            // 引擎首查预热：首次 step 要把词典页从磁盘换入（约 20ms 缺页），
            // 在服务就绪前先走一遍，避免把这份一次性成本算到用户首个 CAND 上。
            let t_warm = std::time::Instant::now();
            let _ = n.candidates("nihao");
            n.clear();
            let warm_ms = t_warm.elapsed().as_secs_f64() * 1000.0;
            let entries = n.user_count();
            let cur = n.current_schema();
            if let Ok(mut g) = ENGINE.lock() {
                g.0 = Some(Backend::Native(n));
            }
            log(&format!(
                "native: engine ready schema={} user_entries={} data={} ms={} warm_us={:.1}",
                cur,
                entries,
                data_dir.display(),
                load_ms,
                warm_ms * 1000.0
            ));
            apply_status(bar::Status {
                ascii: false,
                full: cfg.full,
                punct: cfg.punct,
                trad: cfg.trad,
            });
            bar_set(status_now());
        }
        Err(e) => log(&format!("native: 加载失败: {}", e)),
    }
}

/// 取候选：来自自研引擎；无候选时回退演示词表。
/// 返回 (候选, 来源, 页号, 是否末页)。
/// 首页最多展示的符号候选数（数字/符号/表情）
const SYMBOL_MAX: usize = 3;
/// 精确符号码（如 si→④、yinhao→“”）在首页末尾额外追加的个数；
/// 追加在字词槽位已排满之后，绝不替换任何字词候选。
const EXTRA_SYM_ON_HOME: usize = 2;

/// 首页候选槽位的来源：引擎第 i 个候选，或符号表第 i 个候选。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    Engine(usize),
    Symbol(usize),
}

/// 精确匹配的符号候选（最多 SYMBOL_MAX 个）。Emoji 开关关闭时过滤掉表情类候选项。
fn symbol_slice(spelling: &str, emoji_on: bool) -> Vec<&'static str> {
    symbols::lookup(spelling)
        .iter()
        .copied()
        .filter(|w| emoji_on || !symbols::is_emoji_text(w))
        .take(SYMBOL_MAX)
        .collect()
}

/// 候选是不是「常用汉字/词」：整串都是中日韩统一表意文字才算；
/// 表情、数字、带圈数字、全角符号、字母串等都归为符号类。
fn is_word_text(s: &str) -> bool {
    !s.is_empty() && s.chars().all(correct::is_han_char)
}

/// 输入是否纯英文字母拼写（chatgpt / aigc / biden / okr …）。
fn ascii_word_input(spelling: &str) -> bool {
    !spelling.is_empty() && spelling.bytes().all(|b| b.is_ascii_alphabetic())
}

/// 候选是不是「英文词」（全 ASCII，至少一个字母，可含空格/连字符/撇号/点/&/+）。
fn is_ascii_word(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && t.is_ascii()
        && t.chars().any(|c| c.is_ascii_alphabetic())
        && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '\'' | '.' | '&' | '+'))
}

/// 首页排布用的「词」判定：汉字词照旧；纯英文输入时（用户就是在打英文）英文候选也算词，
/// 不再按「符号」压到第 5 位之后（否则 chatgpt 的 ChatGPT 永远排第 5）。
fn is_word_candidate(s: &str, ascii_input: bool) -> bool {
    is_word_text(s) || (ascii_input && is_ascii_word(s))
}

/// 纯英文输入时，把「整词就是这段英文」的候选提到引擎候选最前（用户打英文就是要那个词）。
/// 返回（重排后的候选，每个位置对应的引擎原始下标）；非英文输入或没有命中时原样返回。
fn ordered_engine(spelling: &str, items: &[String]) -> (Vec<String>, Vec<usize>) {
    let orig: Vec<usize> = (0..items.len()).collect();
    if !ascii_word_input(spelling) || items.len() <= 1 {
        return (items.to_vec(), orig);
    }
    // 热路径早退：候选里没有英文词（最常见的汉字输入）时不做下划线/小写归一化分配。
    if !items.iter().any(|s| is_ascii_word(s)) {
        return (items.to_vec(), orig);
    }
    let key = spelling.to_ascii_lowercase();
    let mut hits: Vec<usize> = Vec::new();
    let mut rest: Vec<usize> = Vec::new();
    for (i, s) in items.iter().enumerate() {
        if is_ascii_word(s) {
            let norm: String = s
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if !norm.is_empty() && norm == key {
                hits.push(i);
                continue;
            }
        }
        rest.push(i);
    }
    if hits.is_empty() {
        return (items.to_vec(), orig);
    }
    let order: Vec<usize> = hits.into_iter().chain(rest).collect();
    if order == orig {
        return (items.to_vec(), orig);
    }
    (order.iter().map(|&i| items[i].clone()).collect(), order)
}


/// 纯英文输入但词表没有精确命中时，补上当前输入的原样大小写变体候选（小写 / 首字母大写 / 全大写）。
/// 只对「不像拼音前缀」的串生效（okr/pdf/wifi/hello/chrome…），不打断 zhongg/bu 等中文输入路径。
fn english_exact_variants(spelling: &str, items: &[String]) -> Vec<String> {
    if !ascii_word_input(spelling) || spelling.len() < 2 || correct::is_pinyin_prefix(spelling) {
        return Vec::new();
    }
    let lower = spelling.to_ascii_lowercase();
    let norm_eq = |w: &str| -> bool {
        is_ascii_word(w)
            && w.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect::<String>()
                == lower
    };
    if items.iter().any(|w| norm_eq(w)) {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut push = |w: String| {
        if !w.is_empty() && !items.iter().any(|x| x == &w) && !out.contains(&w) {
            out.push(w);
        }
    };
    push(lower.clone());
    let mut cap = String::new();
    for (i, c) in lower.chars().enumerate() {
        if i == 0 {
            cap.extend(c.to_uppercase());
        } else {
            cap.push(c);
        }
    }
    push(cap);
    push(lower.to_ascii_uppercase());
    out
}

/// 首页（第 0 页）的候选排布：先按引擎顺序把汉字/词候选放满首页（常用字词最优先），
/// 只有字词还不够填满一页时，才用引擎自带的符号/表情与符号表补充空位；
/// 符号绝不抢占字词的位置（避免「jian」首页被 ⚔️ － − ⊖ 挤掉「键 渐 简」）。
fn page_layout(engine: &[String], extra: &[&'static str], page_len: usize, ascii_input: bool) -> Vec<Slot> {
    let page_len = page_len.max(1);
    let words: Vec<usize> = engine
        .iter()
        .enumerate()
        .filter(|(_, s)| is_word_candidate(s, ascii_input))
        .map(|(i, _)| i)
        .collect();
    let mut out: Vec<Slot> = Vec::new();
    for &wi in &words {
        if out.len() >= page_len {
            break;
        }
        out.push(Slot::Engine(wi));
    }
    if out.len() >= page_len {
        return out;
    }
    // 字词不足一页：先用引擎自带的非词候选（符号/表情），再用符号表补充（去重）
    let mut seen: Vec<&str> = engine.iter().map(|x| x.as_str()).collect();
    for (i, s) in engine.iter().enumerate() {
        if out.len() >= page_len {
            break;
        }
        if is_word_candidate(s, ascii_input) {
            continue;
        }
        out.push(Slot::Engine(i));
    }
    for (si, s) in extra.iter().enumerate() {
        if out.len() >= page_len {
            break;
        }
        if seen.contains(s) {
            continue;
        }
        seen.push(s);
        out.push(Slot::Symbol(si));
    }
    out
}

/// 共享拼写串：多个状态表（LAST_SPELLING/LAST_EFF/LAST_PAGE/LAST_ITEMS/SHOWN_SYMS/VPAGE…）
/// 共用同一份拼写，写状态只加引用计数，不再在每个写入点各 `to_string()` 分配一次。
type SharedStr = Arc<str>;
static SHARED_EMPTY: std::sync::OnceLock<SharedStr> = std::sync::OnceLock::new();
/// 空的共享拼写（复用同一份 Arc，清空/未命中时不新分配）。
fn empty_shared() -> SharedStr {
    SHARED_EMPTY.get_or_init(|| Arc::from("")).clone()
}
static EMPTY_WORDS: std::sync::OnceLock<Arc<Vec<String>>> = std::sync::OnceLock::new();
/// 空的共享文本列表（复用同一份 Arc，清空/未命中时不新分配）。
fn empty_words() -> Arc<Vec<String>> {
    EMPTY_WORDS.get_or_init(|| Arc::new(Vec::new())).clone()
}
static EMPTY_SLOTS: std::sync::OnceLock<Arc<Vec<PSlot>>> = std::sync::OnceLock::new();
/// 空的共享槽位列表（复用同一份 Arc）。
fn empty_slots() -> Arc<Vec<PSlot>> {
    EMPTY_SLOTS.get_or_init(|| Arc::new(Vec::new())).clone()
}

/// 最近一次 CAND 的拼写：翻页回到首页时也要按同一规则重排候选。
/// 也用作「当前是否有组合拼写」的判据：CAND 写入，HIDE（提交/取消/失活）清空。
static LAST_SPELLING: std::sync::LazyLock<Mutex<SharedStr>> =
    std::sync::LazyLock::new(|| Mutex::new(empty_shared()));
/// 最近一次 CAND 由探针带来的上下文预测词（前文预测的 1~3 个下一词）。
/// page_items 会把这些词在候选列表中的项提到最前；与 LAST_PAGE/LAST_ITEMS 同步，COMMIT 下标才一致。
static CTX_PRED: std::sync::LazyLock<Mutex<Vec<(String, String)>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));
/// 最近一次 CAND 带来的光标前文尾部（仅当探针启用上下文功能且非敏感窗口时发送）。
static CTX_TEXT: std::sync::LazyLock<Mutex<String>> =
    std::sync::LazyLock::new(|| Mutex::new(String::new()));
/// 当前应用/拼写下探针回传的场景用户词（最近上屏词，最多 2 条）。
static SCENE_WORDS: std::sync::LazyLock<Mutex<Vec<String>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));
/// 最近一次候选窗请求的宿主 sink 窗口句柄（探针隐藏窗口；Shift 组合中上屏原文的投递目标）。
static LAST_SINK: AtomicIsize = AtomicIsize::new(0);
/// 最近一次 CAND 的（原始拼写, 实际送进引擎的拼写）：COMMIT 的拼写来自探针原文，
/// 非符号面板等直出场景下两者相等（纠错由引擎内部完成，宿主不再改写拼写）。
static LAST_EFF: std::sync::LazyLock<Mutex<(SharedStr, SharedStr)>> =
    std::sync::LazyLock::new(|| {
        let e = empty_shared();
        Mutex::new((e.clone(), e))
    });

/// 用户选词频率表（word → 累计选词次数），用于动态词频：用过的词排前、用得多的最前。
/// 来源两路：服务端每次 COMMIT 自记 `%LOCALAPPDATA%\Zime\userfreq.tsv`（追加写，读时取最大），
/// 以及 Rime 用户词库快照里各词的 commits（老用户已有记录不用从零开始）。
static USER_FREQ: Mutex<Option<Arc<HashMap<String, u32>>>> = Mutex::new(None);

fn freq_file() -> std::path::PathBuf {
    data_home().join("userfreq.tsv")
}

fn freq_map() -> Arc<HashMap<String, u32>> {
    if let Ok(g) = USER_FREQ.lock() {
        if let Some(m) = g.as_ref() {
            return m.clone();
        }
    }
    let mut m: HashMap<String, u32> = HashMap::new();
    if let Ok(s) = std::fs::read_to_string(freq_file()) {
        for line in s.lines() {
            let mut it = line.splitn(2, '\t');
            let (Some(w), Some(n)) = (it.next(), it.next()) else { continue };
            let Ok(n) = n.trim().parse::<u32>() else { continue };
            if w.is_empty() {
                continue;
            }
            let e = m.entry(w.to_string()).or_insert(0);
            if n > *e {
                *e = n;
            }
        }
    }
    // 引擎用户词库里的累计次数（跨设备同步后也并入：取两路最大值）
    if let Some(rows) = with_native(|n| n.learned_words()) {
        for (word, _code, n) in rows {
            if is_han_word(&word) {
                let en = m.entry(word).or_insert(0);
                if n > *en {
                    *en = n;
                }
            }
        }
    }
    let arc = Arc::new(m);
    if let Ok(mut g) = USER_FREQ.lock() {
        *g = Some(arc.clone());
    }
    arc
}

/// 汉字词判定：非空且全部是 CJK 统一表意文字（标点/英文/符号不计入词频）。
fn is_han_word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(correct::is_han_char)
}

/// COMMIT 成功后记一次选词频率（只记纯汉字词）；追加写到 userfreq.tsv。
/// `spelling` 为本次实际拼写：词频变化只影响该拼写的排序，因此只失效该拼写的排序缓存，
/// 不递增全局代次（否则每上屏一次都会让其他拼写的排序缓存全部作废）。
fn bump_freq(spelling: &str, word: &str) {
    if !is_han_word(word) {
        return;
    }
    // 被「不再提示」降权的词不再累计词频（也不会因为未来选别处的同名词被抬回前面）
    if suppressed_word_any(word) {
        return;
    }
    let _ = freq_map();
    let new_n = {
        let mut g = USER_FREQ.lock().unwrap_or_else(|e| e.into_inner());
        let map = Arc::make_mut(g.get_or_insert_with(Default::default));
        let e = map.entry(word.to_string()).or_insert(0);
        *e = e.saturating_add(1);
        *e
    };
    invalidate_rank_for(spelling);
    // 复用常驻追加句柄：避免每次上屏都 open/close 文件（隔离测量下单次 COMMIT 约省 0.1ms）
    if let Ok(mut g) = FREQ_FILE_HANDLE.lock() {
        if g.is_none() {
            let p = freq_file();
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
                *g = Some(f);
            }
        }
        if let Some(f) = g.as_mut() {
            use std::io::Write as _;
            let _ = writeln!(f, "{}\t{}", word, new_n);
        }
    }
}

/// userfreq.tsv 常驻追加句柄（写失败/文件被重写或删除时由 `freq_handle_reset` 丢弃）。
static FREQ_FILE_HANDLE: Mutex<Option<std::fs::File>> = Mutex::new(None);
fn freq_handle_reset() {
    if let Ok(mut g) = FREQ_FILE_HANDLE.lock() {
        *g = None;
    }
}

/// 排序缓存按拼写失效（拼写变动的事件只影响该拼写的候选顺序）。
fn invalidate_rank_for(spelling: &str) {
    if let Ok(mut g) = RANK_CACHE.lock() {
        if let Some(map) = g.as_mut() {
            map.retain(|k, _| k.0 != spelling);
        }
    }
}

// ---------------------------------------------------------------- 用户词典收录门槛（防误学）
//
// 引擎 默认「选中即学」：任何一次上屏（含按错候选、打错拼音纠错、单字、部分提交前缀、
// 组合句）都会立刻写进用户词库，久而久之错词越积越多、还会反过来顶到候选前面。
// 这里在提交路径上加一道门槛：
//   - 只考虑「完整上屏的纯汉字多字词」（2~8 字）；单字、英文/符号、表情与部分提交前缀
//     （rest 非空）不学，走引擎的安静提交 `commit_quiet`。
//   - 首次上屏即放行（旧版要同一个词上屏满 2 次才放行，自造词几乎永远学不进去），
//     让 引擎 真正收录；同时把「词典里没有的自造词」记进 Zime 自己的自造词库
//     `learned_words.tsv`，下次同一拼写直接注入首页靠前位置（不依赖 引擎 认不认识它）。
//   - 待定记录（旧版兼容）仍存 `%LOCALAPPDATA%\Zime\learn_pending.tsv`，30 天过期。

/// 新词收录门槛：同一(词, 拼写)上屏满 1 次即写入词库（旧版 2 次，自造词基本学不进去）。
const LEARN_THRESHOLD: u8 = 1;
/// 待定记录保留时长（秒）：超过后重新计数，避免很久以前的一次误选被「凑够两次」。
const LEARN_PENDING_TTL: i64 = 30 * 86400;

struct LearnGate {
    /// 已在用户词库里的词（按词；初始化自快照，运行期加上刚放行的新词）
    known: std::collections::HashSet<String>,
    /// 未满门槛的新词：(词, 实际拼写) → (已上屏次数, 最近一次时间秒)
    pending: HashMap<(String, String), (u8, i64)>,
    /// 是否已从快照 + 待定文件装载过
    loaded: bool,
}

static LEARN_GATE: Mutex<Option<LearnGate>> = Mutex::new(None);

fn learn_pending_file() -> std::path::PathBuf {
    data_home().join("learn_pending.tsv")
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl LearnGate {
    /// 首次访问时从用户词库快照装载 known、从待定文件装载 pending（顺手丢掉过期项）。
    fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if let Some(rows) = with_native(|n| n.learned_words()) {
            for (word, _code, _count) in rows {
                self.known.insert(word);
            }
        }
        let now = now_secs();
        if let Ok(s) = std::fs::read_to_string(learn_pending_file()) {
            for line in s.lines() {
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() < 3 {
                    continue;
                }
                let (word, eff) = (cols[0], cols[1]);
                let cnt: u8 = cols[2].parse().unwrap_or(0);
                let ts: i64 = cols.get(3).and_then(|v| v.parse().ok()).unwrap_or(0);
                if word.is_empty() || eff.is_empty() || cnt == 0 {
                    continue;
                }
                if now.saturating_sub(ts) > LEARN_PENDING_TTL {
                    continue;
                }
                if cnt >= LEARN_THRESHOLD {
                    self.known.insert(word.to_string());
                } else if !self.known.contains(word) {
                    self.pending.insert((word.to_string(), eff.to_string()), (cnt, ts));
                }
            }
        }
    }

    fn save_pending(&self) {
        let mut s = String::new();
        for ((word, eff), (cnt, ts)) in &self.pending {
            s.push_str(&format!("{}\t{}\t{}\t{}\n", word, eff, cnt, ts));
        }
        let p = learn_pending_file();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&p, s) {
            log(&format!("LEARN pending save fail: {}", e));
        }
    }
}

/// 这次提交能否让 引擎 学词（规划阶段，尚未提交）：返回 (是否放行, 是否需要在成功后记账)。
/// 放行时为新词第二次上屏（或已收录旧词）；记账表示这次提交成功后要更新待定/已收录状态。
fn learn_gate_plan(eff: &str, word: &str) -> (bool, bool) {
    // 只学「纯汉字多字词」（2~8 字）：单字、英文/符号/表情不学。
    // 不再要求「字数 == 音节数」：自造词常带省写/重复/超长组合，旧限制会把它们挡在门外。
    let n = word.chars().count();
    if !(2..=8).contains(&n) || !is_han_word(word) {
        return (false, false);
    }
    let mut g = LEARN_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(|| LearnGate {
        known: std::collections::HashSet::new(),
        pending: HashMap::new(),
        loaded: false,
    });
    st.ensure_loaded();
    if st.known.contains(word) {
        return (true, false);
    }
    let key = (word.to_string(), eff.to_string());
    let now = now_secs();
    let cnt = match st.pending.get(&key) {
        Some((c, ts)) if now.saturating_sub(*ts) <= LEARN_PENDING_TTL => *c,
        _ => 0,
    };
    if cnt.saturating_add(1) >= LEARN_THRESHOLD {
        (true, true)
    } else {
        (false, true)
    }
}

/// 完整提交成功后更新门槛状态：本次放行则把词记为已收录；未放行则把待定次数 +1 并落盘。
fn learn_gate_commit(eff: &str, word: &str, allowed: bool) {
    let mut g = LEARN_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = g.as_mut() else {
        return;
    };
    let key = (word.to_string(), eff.to_string());
    let now = now_secs();
    if allowed {
        st.known.insert(word.to_string());
        st.pending.remove(&key);
        // 繁体模式下上屏的词来自 引擎 的繁简转换，不是「词典未收录的自造词」：
        // 只让 引擎 自己记，不写入 Zime 自造词库，否则回到简体模式后会被注入到简体词前面
        // （例如繁体模式选过「中國」后，简体模式打 zhongguo 首位变成「中國」）。
        if !status_now().trad {
            learned_add(eff, word);
        }
        log(&format!("LEARN allow word={:?} eff={:?}", word, eff));
    } else {
        let cnt = match st.pending.get(&key) {
            Some((c, ts)) if now.saturating_sub(*ts) <= LEARN_PENDING_TTL => c.saturating_add(1),
            _ => 1,
        };
        st.pending.insert(key, (cnt.min(LEARN_THRESHOLD - 1), now));
        log(&format!(
            "LEARN pending word={:?} eff={:?} count={} (未写入词库)",
            word, eff, cnt.min(LEARN_THRESHOLD - 1)
        ));
    }
    st.save_pending();
}

/// 词库发生删除/导入/清空/同步后调用：丢弃缓存，下次提交时按最新快照重新装载。
fn learn_gate_invalidate() {
    if let Ok(mut g) = LEARN_GATE.lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- 自造词库（自动学习）
//
// 用户完整上屏的「词典未收录的纯汉字多字词」（自造词/长句），学习门槛放行时写进
// `%LOCALAPPDATA%\Zime\learned_words.tsv`（拼写<Tab>词）。候选阶段：命中的自造词直接
// 注入首页，并在排序里排在置顶 / 自定义词之后、词频与引擎顺序之前 —— 即使 引擎
// 词库没有这个词，下次输入同一拼写也能立刻在候选里看到并排前。
static LEARNED: Mutex<Option<Arc<Vec<(String, String)>>>> = Mutex::new(None);
/// 自造词库上限：超出后淘汰最早记入的（先入先出），避免长句误选无限累积。
const LEARNED_MAX: usize = 500;

fn learned_file() -> std::path::PathBuf {
    data_home().join("learned_words.tsv")
}

fn learned_list() -> Arc<Vec<(String, String)>> {
    let mut g = LEARNED.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let all = load_pairs(&learned_file());
        // 历史误选残留（拼写与词的逐字读音对不上，如 ggeiwo→给握、woxiwwang→我西望）
        // 读时直接忽略，不注入首页；词表还没就绪时先不缓存，等就绪后再过滤。
        let ready = correct::syllable_index_ready();
        let kept: Vec<(String, String)> = if ready {
            all.into_iter()
                .filter(|(sp, w)| correct::chars_match_spelling(w, sp))
                .collect()
        } else {
            all
        };
        let arc = Arc::new(kept);
        if ready {
            *g = Some(arc.clone());
        }
        return arc;
    }
    g.as_ref().cloned().unwrap_or_else(|| Arc::new(Vec::new()))
}

/// 把 `spelling → word` 记进自造词库（已存在则不动）；词典已收录的词不收。
/// 拼写与词的逐字读音对不上（打错拼音后误选、误点候选）不收，避免伪词长期置顶。
/// 返回是否新增了一条。
fn learned_add(spelling: &str, word: &str) -> bool {
    if spelling.is_empty() || word.is_empty() || correct::in_dict(word) {
        return false;
    }
    if !correct::chars_match_spelling(word, spelling) {
        log(&format!(
            "LEARNED skip 读音与拼写不符 {:?} -> {:?}",
            spelling, word
        ));
        return false;
    }
    let mut added = false;
    {
        let mut g = LEARNED.lock().unwrap_or_else(|e| e.into_inner());
        let list = Arc::make_mut(g.get_or_insert_with(|| Arc::new(Vec::new())));
        if !list.iter().any(|(s, w)| s == spelling && w == word) {
            if list.len() >= LEARNED_MAX {
                let drop = list.len() + 1 - LEARNED_MAX;
                list.drain(0..drop);
            }
            list.push((spelling.to_string(), word.to_string()));
            added = true;
        }
    }
    if added {
        if let Ok(g) = LEARNED.lock() {
            if let Some(list) = g.as_ref() {
                save_pairs(&learned_file(), list);
            }
        }
        log(&format!("LEARNED add {:?} -> {:?}", spelling, word));
        bump_rank_gen();
    }
    added
}

// ---------------------------------------------------------------- 手动置顶 / 自定义词库（候选右键菜单）

/// 手动置顶：(拼写, 词)；同一拼写下该词排最前并显示钉子。
static PINNED: Mutex<Option<Arc<Vec<(String, String)>>>> = Mutex::new(None);
/// 自定义词库：(拼写, 词)；手动加入的词常驻该拼写候选最前。
static CUSTOM: Mutex<Option<Arc<Vec<(String, String)>>>> = Mutex::new(None);
/// 最近一次查询的原始拼写（右键菜单改排序后按它刷新候选）。
static LAST_RAW: std::sync::LazyLock<Mutex<SharedStr>> =
    std::sync::LazyLock::new(|| Mutex::new(empty_shared()));
/// 最近一页注入到候选中的人工词：(拼写, 注入词列表)。COMMIT 先按它取词，避免下标错位。
static LAST_INJECTED: Mutex<(String, Vec<String>)> = Mutex::new((String::new(), Vec::new()));

fn pinned_file() -> std::path::PathBuf {
    data_home().join("pinned.tsv")
}
fn custom_file() -> std::path::PathBuf {
    data_home().join("custom_words.tsv")
}

// ---------------------------------------------------------------- 自定义短语（T6）
//
// 用户自己维护「缩写代码 → 短语」：输入完整代码（纯 ASCII 字母/数字，大小写不敏感）时，
// 短语注入首页候选最前（排在置顶词之后、自定义词之前），并带「短」来源微标。
// 存储独立于自定义词库（custom_words.tsv）：`phrases.tsv`，每行 `代码<Tab>短语`，
// 正文中的换行以 `\n` 两字符转义保存；候选窗只显示首行标题，上屏时展开完整正文与变量。
static PHRASES: Mutex<Option<Arc<Vec<(String, String)>>>> = Mutex::new(None);
const PHRASE_MAX: usize = 500;
const PHRASE_CODE_MAX: usize = 32;
const PHRASE_TEXT_MAX: usize = 1000;
const PHRASE_TITLE_MAX: usize = 24;

fn phrases_file() -> std::path::PathBuf {
    data_home().join("phrases.tsv")
}

/// 读取短语表：逐行 `代码<Tab>正文`，把 `\n` 转义还原为真实换行。
fn load_phrases(path: &std::path::Path) -> Vec<(String, String)> {
    let Ok(s) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in s.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((code, text)) = line.split_once('\t') {
            let code = code.trim().to_ascii_lowercase();
            let text = phrase_decode(text.trim());
            if !code.is_empty() && !text.is_empty() {
                out.push((code, text));
            }
        }
    }
    out
}

/// 保存短语表：真实换行编码为 `\n` 转义，保证一行一条 TSV。
fn save_phrases(path: &std::path::Path, list: &[(String, String)]) {
    let mut s = String::new();
    for (code, text) in list {
        s.push_str(&format!("{}\t{}\n", code, phrase_encode(text)));
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Err(e) = std::fs::write(path, s) {
        log(&format!("phrases save fail {:?}: {}", path, e));
    }
}

fn phrase_encode(text: &str) -> String {
    text.replace('\n', "\\n")
}

fn phrase_decode(text: &str) -> String {
    text.replace("\\n", "\n")
}

fn phrases_list() -> Arc<Vec<(String, String)>> {
    let mut g = PHRASES.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(Arc::new(load_phrases(&phrases_file())));
    }
    g.as_ref().cloned().unwrap_or_else(|| Arc::new(Vec::new()))
}

/// 规范化自定义短语代码：去空白后转小写，只允许 ASCII 字母/数字，长度 1..=32。
fn phrase_code_norm(code: &str) -> Option<String> {
    let c = code.trim().to_ascii_lowercase();
    if c.is_empty() || c.len() > PHRASE_CODE_MAX || !c.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        return None;
    }
    Some(c)
}

/// 校验并规范化短语正文：允许真实换行或 `\n` 转义（统一为真实换行），
/// 去首尾空白、非空、不超过 1000 字符，不含制表符/NUL。
fn phrase_text_norm(text: &str) -> Option<String> {
    let t = text
        .trim()
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("\\n", "\n");
    if t.is_empty() || t.chars().count() > PHRASE_TEXT_MAX || t.contains('\t') || t.contains('\0') {
        return None;
    }
    Some(t)
}

/// 候选窗只显示短语首行标题：超过 24 字截断，避免多行正文撑破候选窗。
fn phrase_title(body: &str) -> String {
    let first = body.split('\n').next().unwrap_or("").trim();
    let chars: Vec<char> = first.chars().collect();
    if chars.len() > PHRASE_TITLE_MAX {
        format!("{}…", chars[..PHRASE_TITLE_MAX].iter().collect::<String>())
    } else {
        first.to_string()
    }
}

/// 取本机日期 / 时间（24 小时制），供短语变量展开。
fn local_ymd_hm() -> (String, String) {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (
        format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
        format!("{:02}:{:02}", st.wHour, st.wMinute),
    )
}

/// 上屏时展开短语变量：`{date}`、`{time}`、`{datetime}`。
/// 不实现 `{clipboard}`：遵守隐私红线，不静默读取剪贴板内容。
fn phrase_expand(body: &str) -> String {
    if !body.contains('{') {
        return body.to_string();
    }
    let (date, time) = local_ymd_hm();
    let datetime = format!("{} {}", date, time);
    body.replace("{datetime}", &datetime)
        .replace("{date}", &date)
        .replace("{time}", &time)
}

/// 按短语代码精确反查并展开完整正文；标题撞车时也不会误展开别的短语。
fn phrase_resolve_by_code(code: &str) -> Option<String> {
    phrases_list()
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map(|(_, body)| phrase_expand(body))
}

/// 新增自定义短语；返回 `Some(true)` 新增、`Some(false)` 已存在、`None` 参数无效。
fn phrase_add(code: &str, phrase: &str) -> Option<bool> {
    let code = phrase_code_norm(code)?;
    let phrase = phrase_text_norm(phrase)?;
    {
        let mut g = PHRASES.lock().unwrap_or_else(|e| e.into_inner());
        let list = Arc::make_mut(g.get_or_insert_with(|| Arc::new(Vec::new())));
        if list.iter().any(|(c, p)| *c == code && *p == phrase) {
            return Some(false);
        }
        if list.len() >= PHRASE_MAX {
            let drop = list.len() + 1 - PHRASE_MAX;
            list.drain(0..drop);
        }
        list.push((code.clone(), phrase.clone()));
    }
    if let Ok(g) = PHRASES.lock() {
        if let Some(list) = g.as_ref() {
            save_phrases(&phrases_file(), list);
        }
    }
    // 隐私与日志体积：只记代码 / 长度 / 行数，不把完整短语正文写进日志
    log(&format!(
        "PHRASE add {:?} len={} lines={}",
        code,
        phrase.chars().count(),
        phrase.split('\n').count()
    ));
    bump_rank_gen();
    Some(true)
}

/// 删除自定义短语（按短语正文，可选限定代码）；返回删除条数。
fn phrase_del(phrase: &str, code: Option<&str>) -> usize {
    let Some(text) = phrase_text_norm(phrase) else {
        return 0;
    };
    let want_code = code.and_then(phrase_code_norm);
    let _ = phrases_list();
    let mut g = PHRASES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(list) = g.as_mut() else {
        return 0;
    };
    let list = Arc::make_mut(list);
    let before = list.len();
    list.retain(|(c, p)| {
        !((p == &text || phrase_title(p) == text) && match &want_code {
            Some(wc) => c == wc,
            None => true,
        })
    });
    let removed = before - list.len();
    if removed > 0 {
        let snapshot = list.clone();
        drop(g);
        save_phrases(&phrases_file(), &snapshot);
        bump_rank_gen();
        log(&format!(
            "PHRASE del len={} lines={} code={:?} removed={}",
            text.chars().count(),
            text.split('\n').count(),
            want_code,
            removed
        ));
    }
    removed
}

fn load_pairs(path: &std::path::Path) -> Vec<(String, String)> {
    let Ok(s) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in s.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once('\t') {
            Some((sp, w)) if !sp.trim().is_empty() && !w.trim().is_empty() => {
                out.push((sp.trim().to_string(), w.trim().to_string()))
            }
            _ => out.push((String::new(), line.to_string())),
        }
    }
    out
}

fn save_pairs(path: &std::path::Path, list: &[(String, String)]) {
    let mut s = String::new();
    for (sp, w) in list {
        if sp.is_empty() {
            s.push_str(&format!("{}\n", w));
        } else {
            s.push_str(&format!("{}\t{}\n", sp, w));
        }
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Err(e) = std::fs::write(path, s) {
        log(&format!("menu save fail {:?}: {}", path, e));
    }
}

fn pinned_list() -> Arc<Vec<(String, String)>> {
    let mut g = PINNED.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(Arc::new(load_pairs(&pinned_file())));
    }
    g.as_ref().cloned().unwrap_or_else(|| Arc::new(Vec::new()))
}

fn custom_list() -> Arc<Vec<(String, String)>> {
    let mut g = CUSTOM.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(Arc::new(load_pairs(&custom_file())));
    }
    g.as_ref().cloned().unwrap_or_else(|| Arc::new(Vec::new()))
}

fn pair_matches(sp: &str, spelling: &str) -> bool {
    sp.is_empty() || sp == spelling
}

/// 当前候选对应的实际拼写（纠错后），右键菜单与注入用。
pub(crate) fn menu_spelling() -> SharedStr {
    LAST_EFF
        .lock()
        .map(|g| if g.1.is_empty() { g.0.clone() } else { g.1.clone() })
        .unwrap_or_else(|_| empty_shared())
}

/// 该拼写下某词是否被手动置顶（候选绘制钉子用）。
pub(crate) fn is_pinned_item(spelling: &str, word: &str) -> bool {
    pinned_list().iter().any(|(sp, w)| w == word && pair_matches(sp, spelling))
}

/// 右键菜单状态：(已置顶, 已在自定义词库, 是自造词)。
pub(crate) fn menu_state(word: &str) -> (bool, bool, bool) {
    let sp = menu_spelling();
    let p = pinned_list().iter().any(|(s, w)| w == word && pair_matches(s, &sp));
    let c = custom_list().iter().any(|(s, w)| w == word && pair_matches(s, &sp));
    let l = learned_list().iter().any(|(s, w)| w == word && pair_matches(s, &sp));
    (p, c, l)
}

/// 切换置顶；返回切换后是否置顶。
pub(crate) fn menu_toggle_pin(word: &str) -> bool {
    let _ = pinned_list();
    let sp = menu_spelling();
    let now = {
        let mut g = PINNED.lock().unwrap_or_else(|e| e.into_inner());
        let list = Arc::make_mut(g.get_or_insert_with(|| Arc::new(Vec::new())));
        if let Some(pos) = list.iter().position(|(s, w)| w == word && pair_matches(s, &sp)) {
            list.remove(pos);
            false
        } else {
            list.push((sp.to_string(), word.to_string()));
            true
        }
    };
    if let Ok(g) = PINNED.lock() {
        if let Some(list) = g.as_ref() {
            save_pairs(&pinned_file(), list);
        }
    }
    log(&format!("PIN {:?} spelling={:?} -> {}", word, sp, now as u8));
    bump_rank_gen();
    now
}

/// 切换自定义词库；返回切换后是否已加入。
pub(crate) fn menu_toggle_custom(word: &str) -> bool {
    let _ = custom_list();
    let sp = menu_spelling();
    let now = {
        let mut g = CUSTOM.lock().unwrap_or_else(|e| e.into_inner());
        let list = Arc::make_mut(g.get_or_insert_with(|| Arc::new(Vec::new())));
        if let Some(pos) = list.iter().position(|(s, w)| w == word && pair_matches(s, &sp)) {
            list.remove(pos);
            false
        } else {
            list.push((sp.to_string(), word.to_string()));
            true
        }
    };
    if let Ok(g) = CUSTOM.lock() {
        if let Some(list) = g.as_ref() {
            save_pairs(&custom_file(), list);
        }
    }
    log(&format!("CUSTOM {:?} spelling={:?} -> {}", word, sp, now as u8));
    bump_rank_gen();
    now
}

// ---------------------------------------------------------------- 降权 / 不再提示（suppressed.tsv）

/// 被用户降权（「不再提示」）的词条：`spelling \t word \t unix_ts`；spelling 为空表示对所有拼写生效。
#[derive(Clone)]
struct SuppEntry {
    spelling: String,
    word: String,
    ts: u64,
}

static SUPPRESSED: Mutex<Option<Arc<Vec<SuppEntry>>>> = Mutex::new(None);

fn suppressed_file() -> std::path::PathBuf {
    data_home().join("suppressed.tsv")
}

fn load_suppressed() -> Vec<SuppEntry> {
    let Ok(s) = std::fs::read_to_string(suppressed_file()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in s.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let mut cols = t.split('\t');
        let (Some(sp), Some(w)) = (cols.next(), cols.next()) else { continue };
        if w.trim().is_empty() {
            continue;
        }
        let ts = cols.next().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
        out.push(SuppEntry {
            spelling: if sp.trim() == "-" { String::new() } else { sp.trim().to_string() },
            word: w.trim().to_string(),
            ts,
        });
    }
    out
}

fn save_suppressed(list: &[SuppEntry]) -> std::io::Result<()> {
    let path = suppressed_file();
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut s = String::new();
    for e in list {
        let sp = if e.spelling.is_empty() { "-" } else { &e.spelling };
        s.push_str(&format!("{}\t{}\t{}\n", sp, e.word, e.ts));
    }
    std::fs::write(path, s)
}

fn suppressed_list() -> Arc<Vec<SuppEntry>> {
    let mut g = SUPPRESSED.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(Arc::new(load_suppressed()));
    }
    g.as_ref().cloned().unwrap_or_else(|| Arc::new(Vec::new()))
}

fn suppressed_has(spelling: &str, word: &str) -> bool {
    suppressed_list()
        .iter()
        .any(|e| e.word == word && (e.spelling.is_empty() || e.spelling == spelling))
}

fn suppressed_word_any(word: &str) -> bool {
    suppressed_list().iter().any(|e| e.word == word)
}

/// 把 (spelling, word) 写入抑制表；已存在返回 false。
fn suppressed_add(spelling: &str, word: &str) -> bool {
    let _ = suppressed_list();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let added = {
        let mut g = SUPPRESSED.lock().unwrap_or_else(|e| e.into_inner());
        let list = Arc::make_mut(g.get_or_insert_with(|| Arc::new(Vec::new())));
        if list.iter().any(|e| {
            e.word == word && (e.spelling == spelling || e.spelling.is_empty() || spelling.is_empty())
        }) {
            false
        } else {
            list.push(SuppEntry {
                spelling: spelling.to_string(),
                word: word.to_string(),
                ts: now,
            });
            true
        }
    };
    if added {
        if let Ok(g) = SUPPRESSED.lock() {
            if let Some(list) = g.as_ref() {
                let _ = save_suppressed(list);
            }
        }
    }
    added
}

/// 从 (拼写, 词) 表里移除匹配词；返回是否有变化。
fn remove_pair_from(
    slot: &Mutex<Option<Arc<Vec<(String, String)>>>>,
    file: &std::path::Path,
    word: &str,
    spelling: &str,
) -> bool {
    let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
    let Some(list) = g.as_mut() else { return false };
    let list = Arc::make_mut(list);
    let before = list.len();
    list.retain(|(s, w)| !(w == word && pair_matches(s, spelling)));
    if list.len() == before {
        return false;
    }
    let snapshot = list.clone();
    drop(g);
    save_pairs(file, &snapshot);
    true
}

/// 右键菜单「降低该词权重 / 不再提示」：写入抑制表并把该词从置顶/自定义/自造词里移除。
fn menu_down(word: &str) -> bool {
    let sp = menu_spelling();
    let mut changed = suppressed_add(&sp, word);
    let _ = pinned_list();
    let _ = custom_list();
    let _ = learned_list();
    changed |= remove_pair_from(&PINNED, &pinned_file(), word, &sp);
    changed |= remove_pair_from(&CUSTOM, &custom_file(), word, &sp);
    changed |= remove_pair_from(&LEARNED, &learned_file(), word, &sp);
    if changed {
        bump_rank_gen();
    }
    log(&format!(
        "SUPPRESS {:?} spelling={:?} changed={}",
        word, sp, changed as u8
    ));
    changed
}

/// 右键菜单「删除这条自造词」：从 learned_words.tsv 删除该词（当前拼写）。
fn menu_delete_learned(word: &str) -> bool {
    let sp = menu_spelling();
    let _ = learned_list();
    let removed = {
        let mut g = LEARNED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(list) = g.as_mut() {
            let list = Arc::make_mut(list);
            let before = list.len();
            list.retain(|(s, w)| !(w == word && pair_matches(s, &sp)));
            before != list.len()
        } else {
            false
        }
    };
    if removed {
        if let Ok(g) = LEARNED.lock() {
            if let Some(list) = g.as_ref() {
                save_pairs(&learned_file(), list);
            }
        }
        bump_rank_gen();
    }
    log(&format!(
        "LEARNED del {:?} spelling={:?} removed={}",
        word, sp, removed as u8
    ));
    removed
}

// ---------------------------------------------------------------- ZFREQ：自造词 / 词频 / 降权管理

/// 解析 userfreq.tsv 为 (word → 最大次数)（不含 Rime 快照，便于删除/衰减直接改写文件）。
fn freq_file_entries() -> Vec<(String, u32)> {
    let mut order: Vec<String> = Vec::new();
    let mut m: HashMap<String, u32> = HashMap::new();
    if let Ok(s) = std::fs::read_to_string(freq_file()) {
        for line in s.lines() {
            let mut it = line.splitn(2, '\t');
            let (Some(w), Some(n)) = (it.next(), it.next()) else { continue };
            let Ok(n) = n.trim().parse::<u32>() else { continue };
            if w.is_empty() {
                continue;
            }
            if !m.contains_key(w) {
                order.push(w.to_string());
                m.insert(w.to_string(), n);
            } else if n > m[w] {
                m.insert(w.to_string(), n);
            }
        }
    }
    order.into_iter().map(|w| (w.clone(), m[&w])).collect()
}

fn write_freq_entries(entries: &[(String, u32)]) {
    let p = freq_file();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut s = String::new();
    for (w, n) in entries {
        s.push_str(&format!("{}\t{}\n", w, n));
    }
    if let Err(e) = atomic_write(&p, s.as_bytes()) {
        log(&format!("ZFREQ write freq fail: {}", e));
    }
    freq_handle_reset();
    if let Ok(mut g) = USER_FREQ.lock() {
        *g = None;
    }
}

fn zfreq_row_hex(sp: &str, word: &str, count: u32, source: &str, ts: u64) -> String {
    hex_encode(&format!("{}\t{}\t{}\t{}\t{}", sp, word, count, source, ts))
}

fn zfreq_list(filter: &str) -> String {
    let mut rows: Vec<(String, String, u32, &'static str, u64)> = Vec::new();
    let f_low = filter.to_lowercase();
    let hit = |sp: &str, w: &str| -> bool {
        filter.is_empty()
            || w.to_lowercase().contains(&f_low)
            || sp.to_lowercase().contains(&f_low)
    };
    for (w, n) in freq_file_entries() {
        if hit("", &w) {
            rows.push((String::new(), w, n, "userfreq", 0));
        }
    }
    for (sp, w) in learned_list().iter() {
        if hit(sp, w) {
            rows.push((sp.clone(), w.clone(), 0, "learned", 0));
        }
    }
    for (sp, w) in pinned_list().iter() {
        if hit(sp, w) {
            rows.push((sp.clone(), w.clone(), 0, "pinned", 0));
        }
    }
    for (sp, w) in custom_list().iter() {
        if hit(sp, w) {
            rows.push((sp.clone(), w.clone(), 0, "custom", 0));
        }
    }
    for (sp, w) in phrases_list().iter() {
        let title = phrase_title(w);
        if hit(sp, &title) || hit(sp, w) {
            rows.push((sp.clone(), title, 0, "phrase", 0));
        }
    }
    for e in suppressed_list().iter() {
        if hit(&e.spelling, &e.word) {
            rows.push((e.spelling.clone(), e.word.clone(), 0, "suppressed", e.ts));
        }
    }
    let mut out = format!("OK zfreq {}", rows.len());
    for (sp, w, n, src, ts) in rows {
        out.push(' ');
        out.push_str(&zfreq_row_hex(&sp, &w, n, src, ts));
    }
    out.push('\n');
    out
}

/// 从 (拼写, 词) 表里删除匹配项并写回；返回删除条数。
fn delete_pairs_where(
    slot: &Mutex<Option<Arc<Vec<(String, String)>>>>,
    file: &std::path::Path,
    word: &str,
    spelling: Option<&str>,
) -> usize {
    let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
    let Some(list) = g.as_mut() else { return 0 };
    let list = Arc::make_mut(list);
    let before = list.len();
    list.retain(|(s, w)| {
        let match_word = w == word;
        let match_sp = match spelling {
            None => true,
            Some(sp) => pair_matches(s, sp),
        };
        !(match_word && match_sp)
    });
    let removed = before - list.len();
    if removed > 0 {
        let snapshot = list.clone();
        drop(g);
        save_pairs(file, &snapshot);
    }
    removed
}

fn zfreq_del(word: &str, spelling: Option<&str>) -> usize {
    if word.is_empty() {
        return 0;
    }
    let mut removed = 0usize;
    // 词频表只有词没有拼写：按词删除全部次数
    let before = freq_file_entries();
    let kept: Vec<(String, u32)> = before.iter().filter(|(w, _)| w != word).cloned().collect();
    removed += before.len() - kept.len();
    if kept.len() != before.len() {
        write_freq_entries(&kept);
    }
    let _ = learned_list();
    let _ = pinned_list();
    let _ = custom_list();
    let _ = suppressed_list();
    let _ = phrases_list();
    removed += delete_pairs_where(&LEARNED, &learned_file(), word, spelling);
    removed += delete_pairs_where(&PINNED, &pinned_file(), word, spelling);
    removed += delete_pairs_where(&CUSTOM, &custom_file(), word, spelling);
    removed += phrase_del(word, spelling);
    // 抑制表结构不同，单独删
    {
        let mut g = SUPPRESSED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(list) = g.as_mut() {
            let list = Arc::make_mut(list);
            let before = list.len();
            list.retain(|e| {
                let match_sp = match spelling {
                    None => true,
                    Some(sp) => e.spelling.is_empty() || e.spelling == sp,
                };
                !(e.word == word && match_sp)
            });
            let n = before - list.len();
            if n > 0 {
                removed += n;
                let snapshot = list.clone();
                drop(g);
                let _ = save_suppressed(&snapshot);
            }
        }
    }
    if removed > 0 {
        bump_rank_gen();
    }
    log(&format!(
        "ZFREQ del word={:?} spelling={:?} removed={}",
        word, spelling, removed
    ));
    removed
}

fn zfreq_down(word: &str, spelling: Option<&str>) -> bool {
    if word.is_empty() {
        return false;
    }
    let sp = spelling.unwrap_or("");
    let added = suppressed_add(sp, word);
    if added {
        bump_rank_gen();
    }
    added
}

fn zfreq_clear(kind: &str) -> Option<usize> {
    let all = kind == "all";
    let mut removed = 0usize;
    if all || kind == "freq" {
        let before = freq_file_entries();
        removed += before.len();
        freq_handle_reset();
        let _ = std::fs::remove_file(freq_file());
        if let Ok(mut g) = USER_FREQ.lock() {
            *g = None;
        }
    }
    if all || kind == "learned" {
        let _ = learned_list();
        if let Ok(mut g) = LEARNED.lock() {
            if let Some(list) = g.as_mut() {
                removed += list.len();
                *list = Arc::new(Vec::new());
            }
            let _ = save_pairs(&learned_file(), &[]);
        }
    }
    if all || kind == "pinned" {
        let _ = pinned_list();
        if let Ok(mut g) = PINNED.lock() {
            if let Some(list) = g.as_mut() {
                removed += list.len();
                *list = Arc::new(Vec::new());
            }
            let _ = save_pairs(&pinned_file(), &[]);
        }
    }
    if all || kind == "custom" {
        let _ = custom_list();
        if let Ok(mut g) = CUSTOM.lock() {
            if let Some(list) = g.as_mut() {
                removed += list.len();
                *list = Arc::new(Vec::new());
            }
            let _ = save_pairs(&custom_file(), &[]);
        }
    }
    if all || kind == "phrase" {
        let _ = phrases_list();
        if let Ok(mut g) = PHRASES.lock() {
            if let Some(list) = g.as_mut() {
                removed += list.len();
                *list = Arc::new(Vec::new());
            }
            let _ = save_phrases(&phrases_file(), &[]);
        }
    }
    if all || kind == "suppressed" {
        let _ = suppressed_list();
        if let Ok(mut g) = SUPPRESSED.lock() {
            if let Some(list) = g.as_mut() {
                removed += list.len();
                *list = Arc::new(Vec::new());
            }
            let _ = save_suppressed(&[]);
        }
    }
    if !(all || matches!(kind, "freq" | "learned" | "pinned" | "custom" | "phrase" | "suppressed")) {
        return None;
    }
    if removed > 0 {
        bump_rank_gen();
    }
    log(&format!("ZFREQ clear kind={} removed={}", kind, removed));
    Some(removed)
}

/// 一次性词频衰减：所有次数减半（向下取整，归零的条目丢弃）。返回剩余条数。
fn zfreq_decay() -> usize {
    let before = freq_file_entries();
    let mut kept: Vec<(String, u32)> = Vec::new();
    for (w, n) in before {
        let v = n / 2;
        if v > 0 {
            kept.push((w, v));
        }
    }
    write_freq_entries(&kept);
    bump_rank_gen();
    log(&format!("ZFREQ decay left={}", kept.len()));
    kept.len()
}

// ---------------------------------------------------------------- 配置导入导出（T9）

/// 校验导出/导入路径：非空、绝对路径、长度合理、无 NUL。
fn cfg_io_path(path: &str) -> Option<std::path::PathBuf> {
    let t = path.trim();
    if t.is_empty() || t.len() > 1024 || t.contains('\0') {
        return None;
    }
    let p = std::path::PathBuf::from(t);
    if !p.is_absolute() {
        return None;
    }
    Some(p)
}

/// 备份包允许携带的用户数据文件白名单（不含任何日志、输入原文或密钥密文）。
const CFG_BACKUP_FILES: &[&str] = &[
    "pinned.tsv",
    "custom_words.tsv",
    "learned_words.tsv",
    "userfreq.tsv",
    "phrases.tsv",
    "suppressed.tsv",
];
const CFG_BACKUP_BEGIN: &str = "# ZIME_BACKUP_BEGIN";
const CFG_BACKUP_END: &str = "# ZIME_BACKUP_END";

/// 导出脱敏：清空 voice_key（DPAPI 密文也不导出，避免泄露与跨机误用）。
fn cfg_sanitize(text: &str) -> String {
    zime_reg::sanitize_config_text(text)
}

/// 解析备份包：返回（脱敏 config.ini 正文, [(文件名, 解码后的内容)]）。
/// 任何非法标记、非白名单文件名、坏 hex、非空 voice_key 都整包拒绝。
fn cfg_parse_backup(text: &str) -> Option<(String, Vec<(String, String)>)> {
    let mut cfg_lines = Vec::new();
    let mut data = Vec::new();
    let mut in_data = false;
    let mut saw_end = false;
    for line in text.lines() {
        let t = line.trim();
        if t == CFG_BACKUP_BEGIN {
            if in_data || saw_end {
                return None;
            }
            in_data = true;
            continue;
        }
        if t == CFG_BACKUP_END {
            if !in_data || saw_end {
                return None;
            }
            in_data = false;
            saw_end = true;
            continue;
        }
        if in_data {
            if t.is_empty() {
                continue;
            }
            let rest = t.strip_prefix("# FILE ")?;
            let (name, hex) = rest.split_once(' ')?;
            if !CFG_BACKUP_FILES.contains(&name) {
                return None;
            }
            let content = hex_decode(hex)?;
            if content.contains('\0') {
                return None;
            }
            data.push((name.to_string(), content));
        } else {
            if saw_end {
                return None;
            }
            // 严格拒绝含非空语音密钥的导入文件，防止明文 key 落盘或跨机错用密文
            if let Some(v) = t.strip_prefix("voice_key=") {
                if !v.trim().is_empty() {
                    return None;
                }
            }
            cfg_lines.push(line);
        }
    }
    if in_data {
        return None;
    }
    Some((cfg_lines.join("\n"), data))
}

/// 清空所有用户词表内存缓存（导入 / 大范围恢复后调用）。
fn clear_user_data_caches() {
    freq_handle_reset();
    if let Ok(mut g) = USER_FREQ.lock() { *g = None; }
    if let Ok(mut g) = LEARNED.lock() { *g = None; }
    if let Ok(mut g) = PINNED.lock() { *g = None; }
    if let Ok(mut g) = CUSTOM.lock() { *g = None; }
    if let Ok(mut g) = PHRASES.lock() { *g = None; }
    if let Ok(mut g) = SUPPRESSED.lock() { *g = None; }
    bump_rank_gen();
}

/// 把当前生效配置与用户词表/短语打包导出到指定绝对路径；
/// 格式 = 脱敏 config.ini 文本 + `# ZIME_BACKUP_BEGIN` / `# FILE <name> <hex>` 数据段。
/// 返回写出字节数（与 regress.py 的 `schema=` / `page=` 文本断言兼容）。
fn cfg_export(path: &str) -> Option<usize> {
    let dst = cfg_io_path(path)?;
    let _ = load_config();
    if !config_path().exists() {
        let c = load_config();
        save_config(&c).ok()?;
    }
    let raw = std::fs::read_to_string(config_path()).ok()?;
    let mut out = cfg_sanitize(&raw);
    out.push_str(CFG_BACKUP_BEGIN);
    out.push('\n');
    let home = data_home();
    for name in CFG_BACKUP_FILES {
        if let Ok(bytes) = std::fs::read(home.join(name)) {
            if !bytes.is_empty() {
                let s = String::from_utf8(bytes).ok()?;
                out.push_str(&format!("# FILE {} {}\n", name, hex_encode(&s)));
            }
        }
    }
    out.push_str(CFG_BACKUP_END);
    out.push('\n');
    atomic_write(&dst, out.as_bytes()).ok()?;
    log(&format!("CFGEXPORT {} bytes -> {:?}", out.len(), dst));
    Some(out.len())
}

/// 从备份包导入：全量校验后原子写 config.ini 与携带的用户数据文件，
/// 写前逐一备份为 `.bak`，任一步失败则回滚；本机 DPAPI voice_key 始终保留。
/// 随后按既有规则规范化配置并即时应用外观 / 状态栏 / 状态等运行期设置。
/// 返回规范化后的配置项数。
fn cfg_import(path: &str) -> Option<usize> {
    let src = cfg_io_path(path)?;
    let meta = std::fs::metadata(&src).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 2 * 1024 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(&src).ok()?;
    if text.contains('\0') {
        return None;
    }
    let (cfg_text, data) = cfg_parse_backup(&text)?;
    let cfgp = config_path();
    let home = data_home();
    // 本机原有密钥必须先取，导入与 save_config 都不得覆盖它
    let old_key = load_config().voice_key;
    let orig_cfg = std::fs::read(&cfgp).ok();

    if let Some(b) = orig_cfg.as_ref() {
        std::fs::write(cfgp.with_extension("ini.bak"), b).ok()?;
    }
    for (name, _) in &data {
        let p = home.join(name);
        if let Ok(b) = std::fs::read(&p) {
            std::fs::write(p.with_extension("tsv.bak"), b).ok()?;
        }
    }

    let mut applied: Vec<(std::path::PathBuf, Option<Vec<u8>>)> = Vec::new();
    let res = (|| -> std::io::Result<()> {
        atomic_write(&cfgp, cfg_text.as_bytes())?;
        applied.push((cfgp.clone(), orig_cfg.clone()));
        for (name, content) in &data {
            let p = home.join(name);
            let old = std::fs::read(&p).ok();
            atomic_write(&p, content.as_bytes())?;
            applied.push((p, old));
        }
        Ok(())
    })();
    if let Err(e) = res {
        for (p, old) in applied.into_iter().rev() {
            match old {
                Some(b) => { let _ = atomic_write(&p, &b); }
                None => { let _ = std::fs::remove_file(&p); }
            }
        }
        log(&format!("CFGIMPORT failed, rolled back: {}", e));
        return None;
    }

    if let Ok(mut g) = CFG_CACHE.lock() {
        *g = None;
    }
    // 按既有配置解析规则逐键校验 / 回落，再写回规范文件，并保留本机 voice_key
    let mut c = load_config();
    c.voice_key = old_key;
    save_config(&c).ok()?;
    clear_user_data_caches();

    // 运行期即时生效的部分：主题 / 外观 / 方向 / 状态栏 / 状态 / 热键 / 自启
    let _ = theme::set_mode(&c.theme);
    apply_style(&c);
    window::set_orient(if c.vertical {
        window::Orient::Vertical
    } else {
        window::Orient::Horizontal
    });
    bar::set_view(c.vertical, c.page);
    apply_status(bar::Status {
        ascii: c.ascii,
        full: c.full,
        punct: c.punct,
        trad: c.trad,
    });
    let _ = apply_hotkeys(&c);
    let _ = apply_autostart();
    // 后台自动检查更新开关：导入后立即生效（关掉时清掉状态栏红点，打开时马上重查一次）
    if c.update_auto {
        kick_update_check();
    } else {
        bar::set_update_notice(false);
    }
    window::apply_theme();
    bar::apply_theme();
    let n = cfg_text.lines().filter(|l| !l.trim().is_empty()).count();
    log(&format!("CFGIMPORT {} lines, {} data files -> {:?}", n, data.len(), src));
    Some(n)
}

/// 右键菜单操作后重算并刷新候选窗（按最近一次查询的原始拼写）。
pub(crate) fn menu_refresh() {
    let raw = LAST_RAW.lock().map(|g| g.clone()).unwrap_or_else(|_| empty_shared());
    if raw.is_empty() {
        return;
    }
    let (items, _, page, is_last) = engine_candidates(&raw);
    let sp = menu_spelling();
    window::update_items(sp, items, page, is_last);
}

/// 该拼写下应注入的人工词，分两组返回：
/// - `head`（插首页最前）：自定义短语 → 置顶词 → 自定义词（都是用户显式设置）；
///   自造词库仅在「引擎候选里没有字数 = 音节数的完整汉字词」时也进 head——长句、生造词、
///   边打边学的词组仍第一时间可见；
/// - `tail`（补到候选尾部）：引擎已有同音节完整词时（如 woxiwang 的 我希望、danzi mu 的
///   单字母），自造词库是自动学习，只作补充、不再压过真实词典词——一次同音误选（我西望）
///   不该长期盖住正常候选。
/// 已在候选里的不重复插入（排序时由 rank_items 的优先级位提到前面）。
fn inject_words(spelling: &str, items: &[String]) -> (Vec<PSlot>, Vec<PSlot>) {
    let mut head: Vec<PSlot> = Vec::new();
    let mut tail: Vec<PSlot> = Vec::new();
    let add = |slot: PSlot, head: &mut Vec<PSlot>, tail: &mut Vec<PSlot>, prefer_tail: bool| {
        let w = slot.inj_text();
        if !w.is_empty()
            && !items.is_empty()
            && !items.iter().any(|x| x == w)
            && !head.iter().any(|s| s.inj_text() == w)
            && !tail.iter().any(|s| s.inj_text() == w)
            && !suppressed_has(spelling, w)
        {
            if prefer_tail {
                tail.push(slot);
            } else {
                head.push(slot);
            }
        }
    };
    for (sp, w) in phrases_list().iter() {
        if !spelling.is_empty() && sp.eq_ignore_ascii_case(spelling) {
            add(
                PSlot::Phrase { code: sp.clone(), title: phrase_title(w) },
                &mut head,
                &mut tail,
                false,
            );
        }
    }
    for (sp, w) in pinned_list().iter() {
        if pair_matches(sp, spelling) {
            add(PSlot::Inj(w.clone()), &mut head, &mut tail, false);
        }
    }
    for (sp, w) in custom_list().iter() {
        if pair_matches(sp, spelling) {
            add(PSlot::Inj(w.clone()), &mut head, &mut tail, false);
        }
    }
    let syllables = correct::syllable_count_for_rank(spelling);
    let has_full_word = syllables >= 2
        && items
            .iter()
            .any(|x| is_han_word(x) && x.chars().count() == syllables);
    for (sp, w) in learned_list().iter() {
        if pair_matches(sp, spelling) {
            add(PSlot::Inj(w.clone()), &mut head, &mut tail, has_full_word);
        }
    }
    (head, tail)
}

/// 候选排序缓存代号：任何影响 `rank_items` 结果的数据/配置变更都 `bump_rank_gen()`
/// （词频、自造词、置顶/自定义词、词库导入/清理/同步、配置保存等）。
static RANK_GEN: AtomicU64 = AtomicU64::new(1);
fn bump_rank_gen() {
    RANK_GEN.fetch_add(1, Ordering::SeqCst);
}

/// 排序结果缓存：只存「排序后的下标序列」不存候选文本。
/// key = (拼写, 候选集合哈希, RANK_GEN, CFG_GEN)。上限 256 条，满了整体清空。
static RANK_CACHE: Mutex<Option<HashMap<(String, u64, u64, u64), Arc<Vec<usize>>>>> =
    Mutex::new(None);
const RANK_CACHE_MAX: usize = 256;

fn rank_items_hash(items: &[String]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for w in items {
        for b in w.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0x1f;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn rank_cache_key(
    spelling: &str,
    items: &[String],
    gen: u64,
    cfg_gen: u64,
) -> (String, u64, u64, u64) {
    (spelling.to_string(), rank_items_hash(items), gen, cfg_gen)
}

fn apply_rank_order(items: &[String], orig: &[usize], order: &[usize]) -> (Vec<String>, Vec<usize>) {
    (
        order.iter().map(|&i| items[i].clone()).collect(),
        order.iter().map(|&i| orig.get(i).copied().unwrap_or(i)).collect(),
    )
}

/// 按人工偏好与选词次数稳定重排：置顶 > 自定义词库 > 自造词库 > 词/字层级 > 拼音精确匹配 >
/// 使用次数降序 > 引擎原顺序。
/// 多音节拼写（如 anniu）时，恰好一字一音的完整词（按钮，字数 = 音节数）排在单字（按）与
/// 超长组合短语（「有限责任公司规范意见」不该压过「有限责任公司」）之前，选词次数只在同层级内重排。
/// 全拼方案下，引擎带进来的模糊/邻键纠错候选（拼音与当前拼写不一致，如 moshi 里的「你是」）
/// 排在精确候选之后，避免它们在别处被选过很多次后靠使用次数顶成首位。
/// `items` 与 `orig` 同步重排返回。
/// 结果按 (拼写, 候选集合, RANK_GEN, CFG_GEN) 缓存排序下标，命中时不再读配置或逐词查读音。
fn rank_items(spelling: &str, items: &[String], orig: &[usize]) -> (Vec<String>, Vec<usize>) {
    if items.len() <= 1 {
        return (items.to_vec(), orig.to_vec());
    }
    let gen = RANK_GEN.load(Ordering::SeqCst);
    let cfg_gen = CFG_GEN.load(Ordering::SeqCst);
    let cache_key = rank_cache_key(spelling, items, gen, cfg_gen);
    if let Ok(g) = RANK_CACHE.lock() {
        if let Some(map) = g.as_ref() {
            if let Some(order) = map.get(&cache_key) {
                return apply_rank_order(items, orig, order);
            }
        }
    }
    let t = std::time::Instant::now();
    let freq = freq_map();
    prof_add(38, t);
    let t = std::time::Instant::now();
    let pinned = pinned_list();
    let custom = custom_list();
    let learned = learned_list();
    let suppressed = suppressed_list();
    prof_add(39, t);
    // 只读一次配置：双拼的拼写是键位码，先解码成规范音节再参与音节计数与拼音匹配
    // （未解码会按全拼切分键串，音节数失真，词/字层级错位）；全拼/模糊口径不变。
    let t = std::time::Instant::now();
    let cfg = load_config_fast();
    let dp_paths = correct::dp_syllable_paths(&cfg.schema, spelling);
    let is_dp = !dp_paths.is_empty();
    let dp_want: Vec<String> = dp_paths.iter().map(|p| p.concat()).collect();
    let syllables = dp_paths
        .first()
        .map(|p| p.len())
        .unwrap_or_else(|| correct::syllable_count_for_rank(spelling));
    let fuzzy = correct::FuzzyFold::from_csv(&cfg.fuzzy);
    let folded_want = fuzzy.fold_spelling(spelling);
    let dp_folded: Vec<String> = if is_dp && !fuzzy.is_inert() {
        dp_want.iter().map(|s| fuzzy.fold_spelling(s)).collect()
    } else {
        Vec::new()
    };
    prof_add(40, t);
    let dp_match = |w: &str| -> Option<bool> {
        if fuzzy.is_inert() {
            correct::pinyin_matches_any(w, &dp_want)
        } else {
            let mut unknown = true;
            for fw in &dp_folded {
                match fuzzy.matches_folded(w, fw) {
                    Some(true) => return Some(true),
                    Some(false) => unknown = false,
                    None => {}
                }
            }
            if unknown {
                None
            } else {
                Some(false)
            }
        }
    };
    let pinyin_match = |w: &str| -> Option<bool> {
        if is_dp {
            return dp_match(w);
        }
        if fuzzy.is_inert() {
            correct::pinyin_matches(w, spelling)
        } else {
            fuzzy.matches_folded(w, &folded_want)
        }
    };
    let multi_syllable = syllables >= 2;
    let ascii_input = ascii_word_input(spelling);
    let ascii_key = spelling.to_ascii_lowercase();
    let exact_check = cfg.schema == "rime_ice" || is_dp;
    // 尾音补全前缀命中（全拼单音节不启用）：`zhonggu`→中国、`jintia`→今天 这类少打末字母的
    // 候选读音以拼写为真前缀，与精确匹配同层；否则引擎按新 UX 排出的补全词会被当成
    // 模糊/邻键纠错（exact=0）压到「中古」「警惕啊」之后。
    let pinyin_prefix = |w: &str| -> Option<bool> {
        if is_dp || !exact_check {
            return None;
        }
        if fuzzy.is_inert() {
            correct::pinyin_has_prefix_match(w, spelling)
        } else {
            fuzzy.has_prefix_match_folded(w, &folded_want)
        }
    };
    // 引擎原始首位（ordered_engine 之前的第 0 项）：orig 里值为 0 的那个位置。
    let raw_first = orig
        .iter()
        .position(|&o| o == 0)
        .map(|i| items[i].as_str())
        .unwrap_or("");
    // 引擎首选本身是「覆盖全部音节的词典汉字词」（women → 我们）时，重新打这个词的用户
    // 大概率要中文（英文词 women 只是与拼音重名），整词英文候选不提升。
    let raw_first_real = is_han_word(raw_first)
        && raw_first.chars().count() >= syllables
        && correct::freq(raw_first) > 0;
    // 纯英文拼写时，其余情况（chatgpt / hello / aigc / biden / deepseek）把「整词就是这段
    // 英文」的候选排到最高：这类输入用户要的就是英文词，否则多音节拼写的汉字词 tier2
    // 会把英文词 tier0 压回去（hello → 合理里、biden → 你分）。
    let eng_first = ascii_input && !raw_first_real;
    // 词/字层级：整词英文命中（仅 eng_first 时）最高；多音节拼写时，
    // 恰好一字一音的完整词其次（shurufa → 输入法、anniu → 按钮），
    // 再次是字数不等于音节的词（不足音节的按牛 / 超长的组合短语），单字最低（按）。
    // 选词次数只在同层级内生效。
    // `prefix` 为真表示该候选读音是输入拼写的真前缀（尾音补全，如 `fuwuq` 的 服务、
    // `kexuefazhangua` 的 科学发展）：与精确整词同层，由引擎原顺序决定相对先后，
    // 避免按字数与音节数机械分层把引擎排前的补全词压到后面。
    let word_tier = |w: &str, prefix: bool| -> u8 {
        if eng_first && is_ascii_word(w) {
            let norm: String = w
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if !norm.is_empty() && norm == ascii_key {
                return 3;
            }
        }
        if multi_syllable && is_han_word(w) {
            let n = w.chars().count();
            if n == syllables || prefix {
                2
            } else if n >= 2 {
                1
            } else {
                0
            }
        } else {
            0
        }
    };
    // 拼音精确匹配位：1 = 精确匹配（或模糊音下与拼写等价）或词典查不到读音（用户词/自造词，
    // 不主动压后）；0 = 引擎模糊/邻键纠错候选（拼音与拼写明确不一致）。
    // 选词次数只给「拼音匹配拼写」或「词典查不到读音（自造词/用户词）」的词加权；
    // 拼音明确不一致（邻键纠错带进来的词）不给加权，避免在别处被选过很多次后靠次数顶到精确词前面。
    // 双拼键串解码出的规范拼音与全拼同口径参与匹配（多路径 lo/luo 任一命中即算精确）；
    // 解码失败（未完成输入等）退回不校验。每个候选只查一次读音。
    let mut order: Vec<usize> = (0..items.len()).collect();
    let t = std::time::Instant::now();
    let scores: Vec<(u8, u8, u8, u8, u8, u8, u32)> = (0..items.len())
        .map(|i| {
            let w = &items[i];
            let p = pinned.iter().any(|(s, x)| x == w && pair_matches(s, spelling)) as u8;
            let c = custom.iter().any(|(s, x)| x == w && pair_matches(s, spelling)) as u8;
            let l = learned.iter().any(|(s, x)| x == w && pair_matches(s, spelling)) as u8;
            let keep = !suppressed
                .iter()
                .any(|e| e.word == *w && (e.spelling.is_empty() || e.spelling == spelling));
            let pm = if exact_check { pinyin_match(w) } else { None };
            let prefix = matches!(pm, Some(false))
                && multi_syllable
                && matches!(pinyin_prefix(w), Some(true));
            let exact = match pm {
                Some(false) if !prefix => 0,
                _ => 1,
            };
            let fw = if exact_check && (prefix || matches!(pm, Some(false))) {
                0
            } else {
                freq.get(w).copied().unwrap_or(0)
            };
            (keep as u8, p, c, l, word_tier(w, prefix), exact, fw)
        })
        .collect();
    prof_add(41, t);
    order.sort_by(|&a, &b| {
        let (ka, pa, ca, la, ta, ea, fa) = scores[a];
        let (kb, pb, cb, lb, tb, eb, fb) = scores[b];
        kb.cmp(&ka)
            .then(pb.cmp(&pa))
            .then(cb.cmp(&ca))
            .then(lb.cmp(&la))
            .then(tb.cmp(&ta))
            .then(eb.cmp(&ea))
            .then(fb.cmp(&fa))
    });
    let out = apply_rank_order(items, orig, &order);
    if let Ok(mut g) = RANK_CACHE.lock() {
        let map = g.get_or_insert_with(HashMap::new);
        if map.len() >= RANK_CACHE_MAX {
            map.clear();
        }
        map.insert(cache_key, Arc::new(order));
    }
    out
}

/// 当前页每个显示位置的真实来源：注入词 / 引擎第 i 个候选（原始下标）/ 符号表第 i 个。
/// COMMIT 按它取词，注入词插在置顶词之后也不会再下标错位。
#[derive(Clone, Debug, PartialEq, Eq)]
enum PSlot {
    Inj(String),
    /// 自定义短语：记录 code 以便 COMMIT 精确反查完整正文，避免按首行标题反查时撞车。
    Phrase { code: String, title: String },
    Engine(usize),
    Sym(usize),
    /// 长句补充候选：按音节给出的常用字（下标指向 LongState::pieces）
    Long(usize),
    /// v 键符号面板的分类项：选中后把组合拼写切到该代码（如 "vfh"），
    /// 由引擎原生输出该分类的符号候选（COMMIT 回 ENTER，不上屏）
    SymCat(String),
    /// v 键符号面板分类内的具体符号（文本直接来自内置的 symbols_v 数据）
    VStr(String),
}

impl PSlot {
    /// 注入槽位对应的显示文本（非注入槽位返回空串）。
    fn inj_text(&self) -> &str {
        match self {
            PSlot::Inj(w) | PSlot::SymCat(w) | PSlot::VStr(w) => w,
            PSlot::Phrase { title, .. } => title,
            _ => "",
        }
    }
}

/// v 键符号面板的分类表：(引擎拼写代码, 面板显示名)。
/// 键名沿用符号表 `symbols_v.yaml` 的分类代码（直接送引擎的 `v` 模式出符号候选）；
/// 顺序按常用程度排：第一页是符号/标点/箭头/数学/圆数字/电脑键盘/表情/天气/音乐。
const V_SYMBOL_CATS: &[(&str, &str)] = &[
    ("vfh", "符号"),
    ("vbd", "中文标点"),
    ("vjt", "箭头"),
    ("vsx", "数学"),
    ("vszq", "圆数字"),
    ("vdn", "电脑键盘"),
    ("vbq", "表情"),
    ("vtq", "天气"),
    ("vyy", "音乐"),
    ("vdh", "点号"),
    ("vjz", "夹注"),
    ("vfjz", "非夹注"),
    ("vhj", "行间"),
    ("vxq", "象棋"),
    ("vmj", "麻将"),
    ("vsz", "色子"),
    ("vpk", "扑克"),
    ("vlx", "两性"),
    ("vbg", "八卦"),
    ("vbgm", "八卦名"),
    ("vlssg", "六十四卦"),
    ("vlssgm", "六十四卦名"),
    ("vtxj", "太玄经"),
    ("vtt", "天体"),
    ("vxz", "星座"),
    ("vxzm", "星座名"),
    ("vxzg", "十二宫"),
    ("vxh", "星号"),
    ("vfk", "方块"),
    ("vjh", "几何"),
    ("vszh", "弧数字"),
    ("vszd", "点数字"),
    ("vzmq", "圈字母"),
    ("vzmh", "弧字母"),
    ("vfs", "分数"),
    ("vszm", "苏州码"),
    ("vlm", "罗马数字"),
    ("vlmd", "罗马大写"),
    ("vsb", "上标"),
    ("vxb", "下标"),
    ("vxl", "希腊字母"),
    ("vxld", "希腊大写"),
    ("vey", "俄语字母"),
    ("veyd", "俄语大写"),
    ("vyf", "月份"),
    ("vrq", "日期"),
    ("vyr", "曜日"),
    ("vsj", "时间"),
    ("vtg", "天干"),
    ("vdz", "地支"),
    ("vgz", "干支"),
    ("vjq", "节气"),
    ("vdw", "单位"),
    ("vhb", "货币"),
    ("vjg", "汉字结构"),
    ("vpp", "偏旁"),
    ("vkx", "部首"),
    ("vbh", "笔画"),
    ("vbdz", "竖排标点"),
    ("vbdzy", "中英标点"),
    ("vpy", "拼音"),
    ("vpyd", "拼音大写"),
    ("vzy", "注音"),
    ("vsd", "声调"),
    ("vhzq", "汉字圈"),
    ("vhzh", "汉字弧"),
    ("viro", "伊吕波"),
    ("vjm", "假名"),
    ("vhw", "韩文"),
    ("vvv", "常用表情"),
    ("vdui", "对勾"),
    ("vcuo", "叉号"),
];

/// v 键符号面板当前页（0 起）。
static V_PANEL: Mutex<usize> = Mutex::new(0);

/// 面板每页放几项：跟引擎当前候选页大小一致（候选窗一页能放几个就放几个）。
fn v_panel_ps() -> usize {
    match with_engine(|r| r.page_size()) {
        Some(v) if v > 0 => v as usize,
        _ => load_config().page.max(1) as usize,
    }
}

/// 生成 v 键符号面板第 page 页（分类名 + SymCat 槽位），并写入 LAST_PAGE/LAST_ITEMS。
/// 返回（本页分类名，槽位，实际页号，是否面板尾页）。
fn v_panel_show(page: usize) -> (Arc<Vec<String>>, Arc<Vec<PSlot>>, usize, bool) {
    let ps = v_panel_ps();
    let total = V_SYMBOL_CATS.len().div_ceil(ps).max(1);
    let page = page.min(total - 1);
    let start = page * ps;
    let end = (start + ps).min(V_SYMBOL_CATS.len());
    let mut items = Vec::with_capacity(end - start);
    let mut slots = Vec::with_capacity(end - start);
    for &(key, name) in &V_SYMBOL_CATS[start..end] {
        items.push(name.to_string());
        slots.push(PSlot::SymCat(key.to_string()));
    }
    let items = Arc::new(items);
    let slots = Arc::new(slots);
    if let Ok(mut g) = V_PANEL.lock() {
        *g = page;
    }
    if let Ok(mut g) = LAST_PAGE.lock() {
        *g = (Arc::from("v"), Arc::clone(&slots));
    }
    if let Ok(mut g) = LAST_ITEMS.lock() {
        *g = (Arc::from("v"), Arc::clone(&items));
    }
    if let Ok(mut g) = LAST_INJECTED.lock() {
        *g = (String::new(), Vec::new());
    }
    (items, slots, page, page + 1 >= total)
}

/// v 键符号面板进入某个分类后的状态：(拼写代码, 当前页)。
static V_SYM: Mutex<(String, usize)> = Mutex::new((String::new(), 0));

/// 生成分类 code 的符号列表第 page 页（数据来自内置 symbols_v），并写入 LAST_PAGE/LAST_ITEMS。
/// 返回 None 表示 code 不是已知符号分类。
fn v_sym_show(code: &str, page: usize) -> Option<(Arc<Vec<String>>, Arc<Vec<PSlot>>, usize, bool)> {
    let syms = symbols_v::lookup(code)?;
    let ps = v_panel_ps();
    let total = syms.len().div_ceil(ps).max(1);
    let page = page.min(total - 1);
    let start = page * ps;
    let end = (start + ps).min(syms.len());
    let mut items = Vec::with_capacity(end - start);
    let mut slots = Vec::with_capacity(end - start);
    for &s in &syms[start..end] {
        items.push(s.to_string());
        slots.push(PSlot::VStr(s.to_string()));
    }
    let items = Arc::new(items);
    let slots = Arc::new(slots);
    if let Ok(mut g) = V_SYM.lock() {
        *g = (code.to_string(), page);
    }
    let code_s: SharedStr = SharedStr::from(code);
    if let Ok(mut g) = LAST_PAGE.lock() {
        *g = (code_s.clone(), Arc::clone(&slots));
    }
    if let Ok(mut g) = LAST_ITEMS.lock() {
        *g = (code_s, Arc::clone(&items));
    }
    if let Ok(mut g) = LAST_INJECTED.lock() {
        *g = (String::new(), Vec::new());
    }
    Some((items, slots, page, page + 1 >= total))
}

/// 首页被符号注入/emoji 挤掉、未能显示出来的 引擎 首页候选（溢出页）。
/// 它们原本在 引擎 第 0 页里，但首页重排只显示了其中一部分；
/// 引擎 自己的下一页从第 10 项开始，被挤掉的项若不顺延就永远翻不到。
#[derive(Clone)]
struct OverflowPage {
    /// 实际引擎拼写（纠错后的），与其余状态表共享同一份句柄
    spelling: SharedStr,
    items: Vec<String>,
    /// 每个位置对应 引擎 第 0 页的原始下标（COMMIT 直接选它）
    slots: Vec<PSlot>,
    /// 引擎 第 0 页是否已是尾页（决定溢出页是否也是最后一页）
    last: bool,
}
static OVERFLOW: Mutex<Option<OverflowPage>> = Mutex::new(None);

/// 当前虚拟页状态：(拼写, 页码)。页码 -1 = 正在显示溢出页（引擎 实际停在 0 页）；
/// 0 = 首页；k≥1 = 引擎 实际第 k 页。翻页时用它判断方向与是否需要回首页/回溢出页。
static VPAGE: std::sync::LazyLock<Mutex<(SharedStr, i32)>> =
    std::sync::LazyLock::new(|| Mutex::new((empty_shared(), 0)));

/// 最近一次排好的页面（实际拼写, 每个显示位置的来源）。
/// 槽位表用 `Arc<Vec<PSlot>>` 共享：翻页/提交读取只加引用计数，不再整页克隆。
static LAST_PAGE: std::sync::LazyLock<Mutex<(SharedStr, Arc<Vec<PSlot>>)>> =
    std::sync::LazyLock::new(|| Mutex::new((empty_shared(), empty_slots())));
/// 最近一次排好的页面展示文本（实际拼写, 每个显示位置的文本）：COMMIT 在真正选词前
/// 要按它判断这次上屏的词是否允许写入用户词典（学习门槛）。
/// 文本表与候选窗共用同一份 `Arc<Vec<String>>`，写入不再整页克隆。
static LAST_ITEMS: std::sync::LazyLock<Mutex<(SharedStr, Arc<Vec<String>>)>> =
    std::sync::LazyLock::new(|| Mutex::new((empty_shared(), empty_words())));

/// 首页已注入的符号候选（拼写, 文本）：后续页从引擎候选里剔除同项，避免同一条符号翻页后又出现。
/// 文本表用 `Arc<Vec<String>>` 共享：非首页/符号追加读取只加引用计数，不克隆整表。
static SHOWN_SYMS: std::sync::LazyLock<Mutex<(SharedStr, Arc<Vec<String>>)>> =
    std::sync::LazyLock::new(|| Mutex::new((empty_shared(), empty_words())));

/// 当前拼写在本轮「更早页面」已展示过的候选文本集合（拼写, 文本）：
/// 首页（含注入符号）→ 溢出页 → 多音节补充字页，按此顺序累加。
/// 补充字页按它去重；引擎后续页（第 2 页起）也从候选中剔除这些文本，
/// 避免首页/符号/补充页与引擎后续单字页重复出现（跨页候选必须互不重复）。
/// 集合用 `Arc<Vec<String>>` 共享：翻页读取只加引用计数，不克隆整份已展示列表。
static SHOW_SEEN: std::sync::LazyLock<Mutex<(SharedStr, Arc<Vec<String>>)>> =
    std::sync::LazyLock::new(|| Mutex::new((empty_shared(), empty_words())));
/// 空的已展示集合（复用同一份 Arc，清空/未命中时不新分配）。
fn empty_seen() -> Arc<Vec<String>> {
    empty_words()
}

/// 多音节补充候选的长度阈值：拼写能切成不少于这么多音节时启用（单音节走原引擎候选）。
/// 2~3 音节的「名字 / 逐字」输入（huxiaowei、xiaowei）同样需要能逐音节选到常用字。
const LONG_MIN_SYLLABLES: usize = 2;
/// 每个音节补充多少个常用单字（按词典词频取前几名）。
/// 取 15：hu 的第 6 位是「胡」、wei 的第 13 位是「伟」——名字里常见的字也要覆盖到。
const LONG_CHARS_PER_SYL: usize = 15;

/// 多音节补充的音节序列：全部音节按序拼成一段文本 + 每个音节结束的字节偏移。
/// 取代 `Vec<String>`（每音节一次字符串分配）；访问用 `parts()`/`prefix()`/`suffix()`。
#[derive(Clone, Default)]
struct LongSyllables {
    text: String,
    ends: Vec<u32>,
}

impl LongSyllables {
    /// 由静态音节切片（双拼解码出的规范音节，来自引擎静态音节表）构建。
    fn from_static_parts(parts: &[&'static str]) -> Self {
        let total: usize = parts.iter().map(|s| s.len()).sum();
        let mut text = String::with_capacity(total);
        let mut ends = Vec::with_capacity(parts.len());
        for s in parts {
            text.push_str(s);
            ends.push(text.len() as u32);
        }
        Self { text, ends }
    }

    /// 全拼：音节是拼写本身的切片，正文直接拷贝整段拼写，只记各音节结束偏移。
    fn from_ranges(spelling: &str, ranges: &[(u32, u32)]) -> Self {
        Self {
            text: spelling.to_string(),
            ends: ranges.iter().map(|&(_, b)| b).collect(),
        }
    }

    fn len(&self) -> usize {
        self.ends.len()
    }

    /// 按序迭代各音节文本。
    fn parts(&self) -> impl Iterator<Item = &str> {
        let mut start = 0usize;
        self.ends.iter().map(move |&e| {
            let end = e as usize;
            let p = &self.text[start..end];
            start = end;
            p
        })
    }

    /// 前 `n` 个音节的拼接文本（`n` 超过长度按全长；`n = 0` 为空串）。
    fn prefix(&self, n: usize) -> &str {
        if n == 0 || self.ends.is_empty() {
            ""
        } else {
            let idx = n.min(self.ends.len()) - 1;
            &self.text[..self.ends[idx] as usize]
        }
    }

    /// 第 `from` 个音节起到末尾的拼接文本（`from >= len` 为空串）。
    fn suffix(&self, from: usize) -> &str {
        if from >= self.ends.len() {
            ""
        } else {
            let start = if from == 0 { 0 } else { self.ends[from - 1] as usize };
            &self.text[start..]
        }
    }
}

#[derive(Clone)]
struct LongPiece {
    /// 该字对应的音节下标（从 0 起）
    syl: usize,
    /// 候选字文本（`Arc<str>`：去重集合与补充字表共享同一份分配，翻页克隆零分配）
    word: Arc<str>,
}

/// 多音节补充模式的一次会话状态：首页之后先显示按音节补充的常用字页（逐字页），
/// 翻完再接着进入 引擎的后续页（第 2 页起）。
struct LongState {
    spelling: SharedStr,
    syls: LongSyllables,
    pieces: Vec<LongPiece>,
    page_size: usize,
    /// 当前停留在补充字第几页（None = 在 引擎页里）
    extra_page: Option<usize>,
    /// 引擎当前页号（在补充页时引擎已翻回首页 0）
    cur_engine_page: usize,
    /// 引擎 首页是否就是尾页（引擎只有一页：补完字后没有引擎后续页可翻）
    engine_tail_on_first: bool,
    /// 首页已提前展示的补充字数量（`pieces[0..home_taken]` 已并入首页）
    home_taken: usize,
}

static LONG_STATE: Mutex<Option<LongState>> = Mutex::new(None);

/// 轻量 FxHash 风格哈希器：宿主候选热路径里的小集合去重（长句补充字、排除集）用，
/// 比标准库默认 SipHash 快数倍；不用于对抗性输入场景（候选词均来自本地词典）。
#[derive(Default, Clone, Copy)]
struct FastHasher(u64);

impl std::hash::Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        const K: u64 = 0x517c_c1b7_2722_0a95;
        let mut h = self.0;
        for &b in bytes {
            h = (h.rotate_left(5) ^ b as u64).wrapping_mul(K);
        }
        self.0 = h;
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type FastHashSet<T> =
    std::collections::HashSet<T, std::hash::BuildHasherDefault<FastHasher>>;

/// 长句判定与补充候选生成：纯字母、能切成不少于 LONG_MIN_SYLLABLES 个音节时，
/// 按音节顺序生成每个音节的候选单字：
/// 1) 该音节词频前 LONG_CHARS_PER_SYL 个常用字；
/// 2) 首页候选词（`words`）中出现过的该音节字——词里刚看到的字必须能以单字选回
///    （否则「词里有这个字、翻页却没有这个单字」，生僻词逐字选时卡死）；
/// 3) 第二个音节起再补该音节全部字表（引擎 后续单字页只列第一个音节的单字，
///    后续音节的生僻字若不补全就永远选不到）。
/// `exclude` 为首页与溢出页已经展示过的候选文本：补充字页不再重复这些项。
/// 全拼/兼容默认入口（单测用）；生产按当前方案调 `long_pieces_for`。
#[cfg(test)]
fn long_pieces(
    spelling: &str,
    words: &[String],
    exclude: &[String],
) -> Option<(LongSyllables, Vec<LongPiece>)> {
    long_pieces_for("rime_ice", spelling, words, exclude)
}

/// 按输入方案取音节序列：双拼键串先解码为规范音节（只取首条路径，音节为静态表切片），
/// 全拼走复用的 DP 切分缓冲并直接记偏移（不逐音节分配字符串）。
fn long_syllables(schema: &str, spelling: &str) -> Option<LongSyllables> {
    if correct::double_pinyin_kind(schema).is_some() {
        let parts = correct::dp_first_syllables(schema, spelling)?;
        return Some(LongSyllables::from_static_parts(&parts));
    }
    correct::with_split_ranges(spelling, |ranges| LongSyllables::from_ranges(spelling, ranges))
}

/// 长句补充候选生成（按哪个方案解释 `spelling` 由 `schema` 决定）：
/// 双拼下不再把键位码当全拼 DP 切分（`nihk` 之类会切不动或切错），而是用解码出的规范音节。
fn long_pieces_for(
    schema: &str,
    spelling: &str,
    words: &[String],
    exclude: &[String],
) -> Option<(LongSyllables, Vec<LongPiece>)> {
    if spelling.is_empty() || !spelling.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let t_split = std::time::Instant::now();
    let syls = long_syllables(schema, spelling)?;
    prof_add(24, t_split);
    if syls.len() < LONG_MIN_SYLLABLES {
        return None;
    }
    let t_prep = std::time::Instant::now();
    let n_syls = syls.len();
    // 估算容量：每音节常用字 + 第二音节起全量字表
    let mut pieces: Vec<LongPiece> = Vec::with_capacity(n_syls * 24 + 32);
    // 去重与排除集合化：长输入时补充字可达上千个，线性 contains 是主要热点。
    // 用轻量 Fx 风格哈希器（免 SipHash 随机态）；排除集通常只有首页几项，过小改线性扫描省一次建表。
    // 共享文本用 Arc<str>：去重集合与补充字表共用同一份分配，新字只分配一次。
    let mut seen: FastHashSet<Arc<str>> =
        FastHashSet::with_capacity_and_hasher(n_syls * 24 + 32, Default::default());
    let exclude_set: Option<FastHashSet<&str>> = if exclude.len() > 8 {
        Some(exclude.iter().map(|s| s.as_str()).collect())
    } else {
        None
    };
    let mut add = |syl: usize, w: &str| {
        if w.is_empty() {
            return;
        }
        let excluded = match &exclude_set {
            Some(set) => set.contains(w),
            None => exclude.iter().any(|x| x.as_str() == w),
        };
        if excluded {
            return;
        }
        let word: Arc<str> = Arc::from(w);
        if seen.insert(Arc::clone(&word)) {
            pieces.push(LongPiece { syl, word });
        }
    };
    // 候选词按汉字拆好：扁平存储 + 每词区间，每个音节循环里复用（避免每词一次 Vec 分配）
    let mut word_chars: Vec<char> = Vec::new();
    let mut word_spans: Vec<(u32, u32)> = Vec::with_capacity(words.len());
    for w in words {
        let start = word_chars.len();
        word_chars.extend(w.chars().filter(|&c| correct::is_han_char(c)));
        word_spans.push((start as u32, word_chars.len() as u32));
    }
    let index_ready = correct::syllable_index_ready();
    prof_add(25, t_prep);
    for (i, s) in syls.parts().enumerate() {
        let t_a = std::time::Instant::now();
        for w in correct::syllable_chars_slice(s, LONG_CHARS_PER_SYL) {
            add(i, w);
        }
        prof_add(26, t_a);
        let t_b = std::time::Instant::now();
        // 候选词中出现过的字
        for &(a, b) in &word_spans {
            let chars = &word_chars[a as usize..b as usize];
            if chars.len() == n_syls {
                // 字数等于音节数的整词：第 k 个字对应第 k 个音节；
                // 字典可用时再核读音，读音不属于该音节（引擎近音/纠错候选）就不算该音节的字
                if let Some(c) = chars.get(i) {
                    let mut buf = [0u8; 4];
                    let cs = c.encode_utf8(&mut buf);
                    if !index_ready || correct::syllable_has_char(s, cs) {
                        add(i, cs);
                    }
                }
            } else {
                // 词长不齐（单字覆盖词、超长短语等）：按该字读音归到所在音节
                for c in chars {
                    let mut buf = [0u8; 4];
                    let cs = c.encode_utf8(&mut buf);
                    if correct::syllable_has_char(s, cs) {
                        add(i, cs);
                    }
                }
            }
        }
        prof_add(27, t_b);
        // 后续音节补全量字表（第一音节由 引擎 单字页覆盖）
        if i >= 1 {
            let t_c = std::time::Instant::now();
            for w in correct::syllable_chars_slice(s, usize::MAX) {
                add(i, w);
            }
            prof_add(28, t_c);
        }
    }
    let t_tail = std::time::Instant::now();
    if pieces.is_empty() {
        return None;
    }
    let out = Some((syls, pieces));
    prof_add(29, t_tail);
    out
}

/// 首页提前并入补充字（`home_taken`）之后，剩余补充字还占几页（0 = 没有补充页可翻）。
fn long_extra_total(st: &LongState) -> usize {
    let ps = st.page_size.max(1);
    st.pieces.len().saturating_sub(st.home_taken).div_ceil(ps)
}

/// 补充候选的第 page 页（从 0 起）：每页 page_size 个常用字，来源记 PSlot::Long。
/// 补充页排在首页之后（显示页号从 1 起）；返回（本页文本，本页来源，显示页号，是否整体尾页）。
/// 补充末页只有在 引擎本身只有一页（首页即尾页）时才算整体尾页。
fn long_extra_page(st: &LongState, page: usize) -> (Vec<String>, Vec<PSlot>, usize, bool) {
    let ps = st.page_size.max(1);
    let total = long_extra_total(st);
    let start = st.home_taken + page * ps;
    let end = (start + ps).min(st.pieces.len());
    let mut items = Vec::with_capacity(end.saturating_sub(start));
    let mut slots = Vec::with_capacity(end.saturating_sub(start));
    for pi in start..end {
        items.push(st.pieces[pi].word.to_string());
        slots.push(PSlot::Long(pi));
    }
    (
        items,
        slots,
        1 + page,
        page + 1 >= total && st.engine_tail_on_first,
    )
}

/// 当前拼写是否处在多音节补充模式且还有补充字页可翻（首页已并入的不算）。
/// 溢出页 / 首页的 is_last 要据此把后面还有的补充页算进去（不能提前显示成最后一页）。
fn long_active(spelling: &str) -> bool {
    LONG_STATE
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref().filter(|st| st.spelling.as_ref() == spelling).map(|st| long_extra_total(st) > 0)
        })
        .unwrap_or(false)
}

/// 当前拼写是否正停在多音节补充字页上（extra_page 为 Some）。
/// 此时 VPAGE 仍是 0（引擎 停在首页），overflow_flip 不能把这一页当成首页处理。
fn long_in_extra(spelling: &str) -> bool {
    LONG_STATE
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .map(|st| st.spelling.as_ref() == spelling && st.extra_page.is_some())
        })
        .unwrap_or(false)
}

/// 从首个引擎翻页结果出发，按 `forward` 方向找到第一个「去重后仍有候选显示」的引擎页：
/// 后续引擎页可能与首页/溢出页/补充字页内容重复，被 SHOW_SEEN 过滤后整页为空时需要继续翻页。
/// 返回（最终引擎输出、显示候选、槽位、引擎页号）；找不到（已到末尾或中间全为空）返回 None。
fn engine_nonempty_page(
    spelling: &str,
    forward: bool,
    first: native::Candidates,
) -> Option<(native::Candidates, Arc<Vec<String>>, Arc<Vec<PSlot>>, usize)> {
    let mut c = first;
    for _ in 0..256 {
        let page_no = c.page_no.max(0) as usize;
        let (items, _) = page_items(spelling, &c);
        if !items.is_empty() {
            let slots = LAST_PAGE
                .lock()
                .ok()
                .and_then(|g| if g.0.as_ref() == spelling { Some(Arc::clone(&g.1)) } else { None })
                .unwrap_or_else(empty_slots);
            return Some((c, items, slots, page_no));
        }
        if forward {
            if c.is_last_page {
                return None;
            }
        } else if page_no <= 1 {
            // 引擎第 2 页往回找到第 1 页仍为空：交给调用方回退到补充末页/首页
            return None;
        }
        let next = with_engine(|r| r.flip(forward))?;
        if next.items.is_empty() {
            return None;
        }
        let np = next.page_no.max(0) as usize;
        if np == page_no || (!forward && np == 0) {
            return None;
        }
        c = next;
    }
    None
}

/// 多音节补充翻页：翻页顺序为 首页 → 溢出页(若有) → 补充字页 0..N-1 → 引擎第 2 页起。
/// 往回翻对称（引擎第 2 页 → 补充末页 → … → 补充首页 → 溢出页/首页）。
/// 在补充页时 引擎 始终停在首页，离开补充页往引擎方向翻时才让它翻到第 1 页。
/// 返回（本页文本，本页来源，显示页号，是否尾页）；None 表示不在补充模式或该由 引擎 自己翻页。
/// 显示页号：首页 0；补充页 1..total；引擎第 p 页（p≥1）为 total+p（保持连续不重号）。
fn long_flip(spelling: &str, forward: bool) -> Option<(Arc<Vec<String>>, Arc<Vec<PSlot>>, usize, bool)> {
    let (extra, cur_page, total, tail_on_first) = {
        let g = LONG_STATE.lock().ok()?;
        let st = g.as_ref()?;
        if st.spelling.as_ref() != spelling {
            return None;
        }
        (
            st.extra_page,
            st.cur_engine_page,
            long_extra_total(st),
            st.engine_tail_on_first,
        )
    };
    if total == 0 {
        // 补充字全部已在首页显示：不再有补充页，交给引擎翻页
        return None;
    }
    let set_state = |extra_page: Option<usize>, cur_engine_page: usize, engine_tail_on_first: bool| {
        if let Ok(mut g) = LONG_STATE.lock() {
            if let Some(st) = g.as_mut() {
                if st.spelling.as_ref() == spelling {
                    st.extra_page = extra_page;
                    st.cur_engine_page = cur_engine_page;
                    st.engine_tail_on_first = engine_tail_on_first;
                }
            }
        }
    };
    let extra_result = |page: usize| -> Option<(Arc<Vec<String>>, Arc<Vec<PSlot>>, usize, bool)> {
        let g = LONG_STATE.lock().ok()?;
        let st = g.as_ref()?;
        if st.spelling.as_ref() != spelling {
            return None;
        }
        let (items, slots, page, last) = long_extra_page(st, page);
        Some((Arc::new(items), Arc::new(slots), page, last))
    };
    // 把一次 引擎 翻页结果整理成对外返回：走 page_items（非首页原样透传＋汉字分区）并取回槽位。
    let engine_page = |c: &native::Candidates, page_no: usize, tail: bool| -> Option<(Arc<Vec<String>>, Arc<Vec<PSlot>>, usize, bool)> {
        let (items, _) = page_items(spelling, c);
        let slots = LAST_PAGE
            .lock()
            .ok()
            .and_then(|g| if g.0.as_ref() == spelling { Some(Arc::clone(&g.1)) } else { None })
            .unwrap_or_else(empty_slots);
        Some((items, slots, total + page_no, tail))
    };
    match extra {
        Some(k) => {
            if forward {
                if k + 1 < total {
                    set_state(Some(k + 1), 0, tail_on_first);
                    return extra_result(k + 1);
                }
                // 补充末页再往后：进入 引擎第 2 页；引擎只有一页时原地不动（已是整体尾页）
                if tail_on_first {
                    return extra_result(k);
                }
                let c0 = with_engine(|r| r.flip(true))?;
                if c0.items.is_empty() {
                    return None;
                }
                if c0.page_no.max(0) as usize == 0 {
                    // 引擎翻不动（只有首页）：停在补充末页
                    set_state(Some(k), 0, true);
                    return extra_result(k);
                }
                // 引擎后续页可能整页都与首页/补充字页重复：跳过空页，直到有可显示内容或到引擎尾
                match engine_nonempty_page(spelling, true, c0) {
                    Some((c, items, slots, page_no)) => {
                        set_state(None, page_no, false);
                        Some((items, slots, total + page_no, c.is_last_page))
                    }
                    None => {
                        // 引擎后续页全部与前面重复：停在补充末页并标为整体尾页
                        set_state(Some(k), 0, true);
                        let (items, slots, page, _) = extra_result(k)?;
                        Some((items, slots, page, true))
                    }
                }
            } else if k > 0 {
                set_state(Some(k - 1), 0, tail_on_first);
                extra_result(k - 1)
            } else {
                // 补充首页往回：有溢出页先回溢出页，否则回首页（引擎 仍停在首页）
                let over = {
                    let g = OVERFLOW.lock().ok()?;
                    match g.as_ref() {
                        Some(o) if o.spelling.as_ref() == spelling && !o.items.is_empty() => Some(o.clone()),
                        _ => None,
                    }
                };
                if let Some(o) = over {
                    // 已离开补充页回到溢出页：extra_page 复位为 None（否则在溢出页往回翻会再次落进本分支）
                    set_state(None, 0, tail_on_first);
                    if let Ok(mut g) = VPAGE.lock() {
                        *g = (SharedStr::from(spelling), -1);
                    }
                    return Some((Arc::new(o.items), Arc::new(o.slots), 1, false));
                }
                let c = with_engine(|r| r.candidates(spelling))?;
                if c.items.is_empty() {
                    return None;
                }
                let (items, _) = page_items(spelling, &c);
                let slots = LAST_PAGE
                    .lock()
                    .ok()
                    .and_then(|g| if g.0.as_ref() == spelling { Some(Arc::clone(&g.1)) } else { None })
                    .unwrap_or_else(empty_slots);
                set_state(None, 0, c.is_last_page);
                Some((items, slots, 0, false))
            }
        }
        None => {
            if forward {
                if cur_page == 0 {
                    // 首页 → 补充字页 0（引擎 停在首页；顺带把溢出页的 vp=-1 复位为首页）
                    set_state(Some(0), 0, tail_on_first);
                    if let Ok(mut g) = VPAGE.lock() {
                        if g.0.as_ref() == spelling {
                            g.1 = 0;
                        }
                    }
                    return extra_result(0);
                }
                // 引擎第 2 页起：正常往后翻；已在尾页再往后则原地返回同一页
                let c0 = with_engine(|r| r.flip(true))?;
                if c0.items.is_empty() {
                    return None;
                }
                let p0 = c0.page_no.max(0) as usize;
                if p0 <= cur_page {
                    if p0 == cur_page && c0.is_last_page {
                        return engine_page(&c0, p0, true);
                    }
                    return None;
                }
                match engine_nonempty_page(spelling, true, c0) {
                    Some((c, items, slots, page_no)) => {
                        set_state(None, page_no, tail_on_first);
                        Some((items, slots, total + page_no, c.is_last_page))
                    }
                    // 后续页全部与前面重复：视作已到末尾（返回 None 让协议回 OK，前端按尾页处理）
                    None => None,
                }
            } else if cur_page == 0 {
                None
            } else if cur_page == 1 {
                // 引擎第 2 页往回 → 补充末页（引擎 翻回首页）
                let _ = with_engine(|r| r.flip(false));
                set_state(Some(total - 1), 0, tail_on_first);
                if let Ok(mut g) = VPAGE.lock() {
                    if g.0.as_ref() == spelling {
                        g.1 = 0;
                    }
                }
                extra_result(total - 1)
            } else {
                let c0 = with_engine(|r| r.flip(false))?;
                if c0.items.is_empty() {
                    return None;
                }
                let p0 = c0.page_no.max(0) as usize;
                if p0 == 0 {
                    // 理论上不会（cur_page==1 已单独处理）：保守回到补充末页
                    set_state(Some(total - 1), 0, tail_on_first);
                    return extra_result(total - 1);
                }
                match engine_nonempty_page(spelling, false, c0) {
                    Some((c, items, slots, page_no)) => {
                        set_state(None, page_no, tail_on_first);
                        Some((items, slots, total + page_no, c.is_last_page))
                    }
                    None => {
                        // 中间引擎页全与前面重复：直接回补充末页（补充页期间引擎必须停在首页）
                        for _ in 0..256 {
                            match with_engine(|r| r.flip(false)) {
                                Some(c) if c.page_no.max(0) as usize == 0 => break,
                                Some(_) => continue,
                                None => break,
                            }
                        }
                        set_state(Some(total - 1), 0, tail_on_first);
                        if let Ok(mut g) = VPAGE.lock() {
                            if g.0.as_ref() == spelling {
                                g.1 = 0;
                            }
                        }
                        extra_result(total - 1)
                    }
                }
            }
        }
    }
}

/// 把一页引擎候选按首页规则排列，同时给出每个显示位置对应的引擎原始下标/符号下标。
/// 返回（显示候选, 槽位, 是否含符号, 本页精确符号候选表）：首页算出的符号表随结果返回，
/// `page_items` 末尾追加符号时直接复用，不再重复读配置或查符号表。
fn arrange_slots(
    spelling: &str,
    c: &native::Candidates,
) -> (Vec<String>, Vec<PSlot>, bool, Vec<&'static str>) {
    let n = c.items.len();
    if c.page_no.max(0) != 0 {
        // 非首页：剔除首页已注入过的符号项（它们已经在首页出现过），其余候选按「汉字词在前、
        // 非汉字（表情/符号/英文词）在后」稳定分区显示——表情与字共存于同一页，既不被删掉、
        // 也不再插在字词中间占字词的位置。每个位置的来源仍是引擎原始下标，COMMIT 取自 c.items 不受影响。
        let shown = SHOWN_SYMS
            .lock()
            .map(|g| if g.0.as_ref() == spelling { Arc::clone(&g.1) } else { empty_words() })
            .unwrap_or_else(|_| empty_words());
        // 前序页（首页 / 溢出页 / 多音节补充字页）已经展示过的文本：引擎后续页不再重复显示
        let seen_all = SHOW_SEEN
            .lock()
            .map(|g| if g.0.as_ref() == spelling { g.1.clone() } else { empty_seen() })
            .unwrap_or_else(|_| empty_seen());
        let mut words: Vec<(String, PSlot)> = Vec::with_capacity(n);
        let mut others: Vec<(String, PSlot)> = Vec::with_capacity(n);
        for (i, w) in c.items.iter().enumerate() {
            if shown.iter().any(|s| s == w) || seen_all.iter().any(|s| s == w) {
                continue;
            }
            if is_word_text(w) {
                words.push((w.clone(), PSlot::Engine(i)));
            } else {
                others.push((w.clone(), PSlot::Engine(i)));
            }
        }
        let mut items = Vec::with_capacity(n);
        let mut slots = Vec::with_capacity(n);
        for (w, sl) in words.into_iter().chain(others) {
            items.push(w);
            slots.push(sl);
        }
        if let Ok(mut g) = VPAGE.lock() {
            *g = (SharedStr::from(spelling), c.page_no.max(0));
        }
        return (items, slots, false, Vec::new());
    }
    // 先读一次配置（50ms 内复用共享快照，不重复 stat/克隆），rank_items 即可纯内存命中缓存
    let t = std::time::Instant::now();
    let cfg = load_config_fast();
    prof_add(32, t);
    let t = std::time::Instant::now();
    let (eng0, orig0) = ordered_engine(spelling, &c.items);
    prof_add(33, t);
    let t = std::time::Instant::now();
    let (mut eng, orig) = rank_items(spelling, &eng0, &orig0);
    prof_add(34, t);
    let t = std::time::Instant::now();
    let extra = symbol_slice(spelling, cfg.emoji);
    prof_add(35, t);
    // 命中精确符号码时不在 page_layout 的空位补符号，统一交给 page_items 在首页末尾追加，
    // 既保证符号可见，也绝不占用字词槽位或与其他路径重复注入。
    let t = std::time::Instant::now();
    let layout = page_layout(&eng, &extra, c.page_size.max(1) as usize, ascii_word_input(spelling));
    prof_add(36, t);
    // 首页没能排进去的 引擎 首页候选（被 emoji/符号注入挤掉的尾部项）：
    // 按重排后的顺序记下来，下一翻页先显示它们，避免这些字永远翻不到。
    let mut used = vec![false; eng.len()];
    for sl in &layout {
        if let Slot::Engine(ei) = *sl {
            if let Some(u) = used.get_mut(ei) {
                *u = true;
            }
        }
    }
    let mut over_items: Vec<String> = Vec::new();
    let mut over_slots: Vec<PSlot> = Vec::new();
    for ei in 0..eng.len() {
        if !used[ei] {
            // 首页已显示的文本（含被拆成独立项的表情共用项）不再进溢出页，避免同页/跨页重复
            if eng.iter().enumerate().any(|(k, w)| used[k] && w == &eng[ei]) {
                continue;
            }
            if over_items.iter().any(|x| x == &eng[ei]) {
                continue;
            }
            over_items.push(eng[ei].clone());
            over_slots.push(PSlot::Engine(orig.get(ei).copied().unwrap_or(ei)));
        }
    }
    // 首页一次分配拼写串，溢出页、VPAGE 与 SHOWN_SYMS 共用同一份（省掉每键重复 to_string）
    let sp_home: SharedStr = SharedStr::from(spelling);
    if let Ok(mut g) = OVERFLOW.lock() {
        *g = if over_items.is_empty() {
            None
        } else {
            Some(OverflowPage {
                spelling: sp_home.clone(),
                items: over_items,
                slots: over_slots,
                last: c.is_last_page,
            })
        };
    }
    if let Ok(mut g) = VPAGE.lock() {
        *g = (sp_home.clone(), 0);
    }
    let mut items = Vec::with_capacity(layout.len());
    let mut slots = Vec::with_capacity(layout.len());
    let mut shown: Vec<String> = Vec::new();
    let mut has_sym = false;
    for sl in layout {
        match sl {
            Slot::Engine(ei) => {
                // 排序后的临时列表在本循环后不再使用：直接移动文本，少一次整页克隆
                if let Some(w) = eng.get_mut(ei) {
                    items.push(std::mem::take(w));
                    slots.push(PSlot::Engine(orig.get(ei).copied().unwrap_or(ei)));
                }
            }
            Slot::Symbol(si) => {
                if let Some(w) = extra.get(si) {
                    has_sym = true;
                    shown.push((*w).to_string());
                    items.push((*w).to_string());
                    slots.push(PSlot::Sym(si));
                }
            }
        }
    }
    if let Ok(mut g) = SHOWN_SYMS.lock() {
        *g = (sp_home, Arc::new(shown));
    }
    (items, slots, has_sym, extra)
}

/// 输入串是否匹配预测词的拼音：完整/前缀拼音（yaoq）或简拼（yq / y）。
fn pinyin_matches(spelling: &str, pinyin: &str) -> bool {
    let sp = spelling.to_ascii_lowercase();
    if sp.is_empty() {
        return false;
    }
    let compact: String = pinyin
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_lowercase();
    if compact.starts_with(&sp) {
        return true;
    }
    let initials: String = pinyin
        .split_whitespace()
        .filter_map(|s| s.chars().next())
        .collect::<String>()
        .to_ascii_lowercase();
    !initials.is_empty() && initials.starts_with(&sp)
}

/// 一页的最终显示候选：首页排序结果 + 注入的人工词（置顶/自定义词库）。
/// 注入词插在已有置顶词之后（保持「置顶 > 自定义 > 词频 > 原顺序」），其余插在页首之前的第一非置顶位置。
/// 同时记下每个位置的真实来源（LAST_PAGE）供 COMMIT 精确取词。
/// 返回（最终显示候选, 首页是否含注入的符号类候选）。
fn short_freq_table() -> &'static [u8] {
    static T: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
        std::fs::read(native_data_dir().join("short-word-freq.bin")).unwrap_or_default()
    });
    &T
}

/// 返回 (wiki, gw, lex, dom)；文件缺失/不存在返回全 0。
fn short_freq_get(w: &str) -> (u32, u32, bool, u32) {
    let d = short_freq_table();
    let key = w.as_bytes();
    if key.len() != 6 || d.len() < 20 { return (0, 0, false, 0); }
    let rec = 20usize; let n = d.len() / rec; let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if &d[mid*rec..mid*rec+6] < key { lo = mid + 1; } else { hi = mid; }
    }
    if lo < n && &d[lo*rec..lo*rec+6] == key {
        let u32at = |o: usize| u32::from_le_bytes([d[lo*rec+o], d[lo*rec+o+1], d[lo*rec+o+2], d[lo*rec+o+3]]);
        return (u32at(6), u32at(10), d[lo*rec+18] != 0, u32at(14));
    }
    (0, 0, false, 0)
}

fn is_han2(w: &str) -> bool {
    w.chars().count() == 2 && w.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// 纯重排逻辑（供单测传入假词频表）；只交换 items/slots 对应位置，保证 COMMIT 下标一致。
fn reorder_short_word_slice(
    items: &mut [String],
    slots: &mut [PSlot],
    freq: &dyn Fn(&str) -> (u32, u32, bool, u32),
) {
    if items.len() < 2 { return; }
    if items[0].is_empty() || !is_han2(&items[0]) { return; }
    let (mut wiki, gw, lex, _) = freq(&items[0]);
    let mut chosen = 0usize;
    if wiki == 0 {
        let mut best_w = 0u32;
        for i in 1..items.len().min(7) {
            if !is_han2(&items[i]) { continue; }
            let w = freq(&items[i]).0;
            if w >= 120 && w > best_w { best_w = w; chosen = i; }
        }
    }
    let _ = (gw, lex);
    let cf = freq(&items[chosen]);
    if cf.0 < 20 && cf.1 == 0 && !cf.2 {
        let mut best_d = 0u32;
        for i in 1..items.len().min(7) {
            if i == chosen || !is_han2(&items[i]) { continue; }
            let d = freq(&items[i]).3;
            if d > best_d { best_d = d; chosen = i; }
        }
    }
    if chosen != 0 && chosen < slots.len() {
        items.swap(0, chosen);
        slots.swap(0, chosen);
    }
}

/// 宿主层双字短词展示重排：只调整首页 items/slots 顺序，不改引擎候选流（保护 session/replay 契约）。
fn short_word_display_reorder(spelling: &str, items: &mut [String], slots: &mut [PSlot]) {
    if spelling.len() < 4 || !spelling.is_ascii() || items.len() < 2 { return; }
    if load_config().schema != "rime_ice" { return; }
    if items[0].is_empty() || !is_han2(&items[0]) || is_pinned_item(spelling, &items[0]) { return; }
    reorder_short_word_slice(items, slots, &|w| short_freq_get(w));
}

fn page_items(spelling: &str, c: &native::Candidates) -> (Arc<Vec<String>>, bool) {
    // 本页拼写句柄只分配一次：溢出页、LAST_PAGE 与 LAST_ITEMS 共用（省掉每键重复 to_string）
    let sp: SharedStr = SharedStr::from(spelling);
    let (mut items, mut slots, mut has_sym, extra) = arrange_slots(spelling, c);
    if c.page_no.max(0) == 0 {
        short_word_display_reorder(spelling, &mut items, &mut slots);
        let t = std::time::Instant::now();
        let (inj_head, inj_tail) = inject_words(spelling, &items);
        prof_add(37, t);
        if !inj_head.is_empty() {
            let pos = items.iter().take_while(|w| is_pinned_item(spelling, w)).count();
            for (k, slot) in inj_head.into_iter().enumerate() {
                items.insert(pos + k, slot.inj_text().to_string());
                slots.insert(pos + k, slot);
            }
        }
        // 自造词补尾（引擎已有同音完整词时）：不抢首页前排，超出本页的随溢出页顺延。
        for slot in inj_tail {
            let w = slot.inj_text().to_string();
            if w.is_empty() || items.iter().any(|x| x == &w) {
                continue;
            }
            items.push(w);
            slots.push(slot);
        }
        // 上下文联想（仅首页）：预测词 pinyin 匹配当前输入（全拼前缀/简拼）→ 注入或提前到最前。
        // 之后按 page_size 裁剪溢出，LAST_PAGE 同步带 PSlot::Inj，COMMIT 下标一致。
        let pred = CTX_PRED.lock().map(|g| g.clone()).unwrap_or_default();
        if !pred.is_empty() && !spelling.is_empty() {
            let mut chosen: Vec<String> = Vec::new();
            for (w, py) in &pred {
                if pinyin_matches(spelling, py) && !chosen.iter().any(|x| x == w) {
                    chosen.push(w.clone());
                }
            }
            if !chosen.is_empty() {
                let mut front_items: Vec<String> = Vec::with_capacity(chosen.len());
                let mut front_slots: Vec<PSlot> = Vec::with_capacity(chosen.len());
                for w in &chosen {
                    if let Some(pos) = items.iter().position(|x| x == w) {
                        let w2 = items.remove(pos);
                        let s2 = slots.remove(pos);
                        front_items.push(w2);
                        front_slots.push(s2);
                    } else {
                        front_items.push(w.clone());
                        front_slots.push(PSlot::Inj(w.clone()));
                    }
                }
                front_items.extend(items);
                front_slots.extend(slots);
                items = front_items;
                slots = front_slots;
            }
        }
        // 场景用户词（探针按当前应用+拼写回传的最近上屏词）：前置或注入首页。
        let scene = SCENE_WORDS.lock().map(|g| g.clone()).unwrap_or_default();
        if !scene.is_empty() && !spelling.is_empty() {
            let mut front_items: Vec<String> = Vec::with_capacity(scene.len());
            let mut front_slots: Vec<PSlot> = Vec::with_capacity(scene.len());
            for w in &scene {
                if front_items.iter().any(|x| x == w) { continue; }
                if let Some(pos) = items.iter().position(|x| x == w) {
                    let w2 = items.remove(pos);
                    let s2 = slots.remove(pos);
                    front_items.push(w2);
                    front_slots.push(s2);
                } else {
                    front_items.push(w.clone());
                    front_slots.push(PSlot::Inj(w.clone()));
                }
            }
            if !front_items.is_empty() {
                front_items.extend(items);
                front_slots.extend(slots);
                items = front_items;
                slots = front_slots;
            }
        }
        // 纯英文且词表未命中：补当前输入的原样大小写变体（okr→okr/Okr/OKR、hello→hello/Hello/HELLO），
        // 插在首页最前；之后与其它注入项一起按 page_size 裁剪/溢出，slots 同步保证 COMMIT 下标一致。
        if !spelling.is_empty() {
            let vars = english_exact_variants(spelling, &items);
            if !vars.is_empty() {
                let mut front_items: Vec<String> = Vec::with_capacity(vars.len() + items.len());
                let mut front_slots: Vec<PSlot> = Vec::with_capacity(vars.len() + slots.len());
                for w in vars {
                    front_slots.push(PSlot::Inj(w.clone()));
                    front_items.push(w);
                }
                front_items.extend(items);
                front_slots.extend(slots);
                items = front_items;
                slots = front_slots;
            }
        }
        // 注入词（置顶 / 自定义 / 自造词）同样占首页槽位：超出 page_size 的尾部项顺延到溢出页最前面。
        // 不能让首页多出一项——既与「每页 N 个」不符，也会让单行 N 格装不下。
        let page_len = c.page_size.max(1) as usize;
        if items.len() > page_len {
            let over_items: Vec<String> = items.drain(page_len..).collect();
            let over_slots: Vec<PSlot> = slots.drain(page_len..).collect();
            if let Ok(mut g) = OVERFLOW.lock() {
                let last = c.is_last_page;
                let push_front = |o: &mut OverflowPage, oi: Vec<String>, os: Vec<PSlot>| {
                    o.items.splice(0..0, oi);
                    o.slots.splice(0..0, os);
                    o.last = last;
                };
                match g.as_mut() {
                    Some(o) if o.spelling.as_ref() == spelling => push_front(o, over_items, over_slots),
                    _ => {
                        *g = Some(OverflowPage {
                            spelling: sp.clone(),
                            items: over_items,
                            slots: over_slots,
                            last,
                        });
                    }
                }
            }
        }
        // 精确符号码（如 si→④、yinhao→“”）额外追加在首页末尾：
        // 字词槽位已按 page_size 排满、溢出词已入溢出页，此处只在末尾追加符号，
        // 不替换任何字词，也不占用字词名额；翻页时 SHOWN_SYMS 负责去重。
        // `extra` 直接复用 arrange_slots 的查询结果，不再重读配置/重查符号表。
        if !extra.is_empty() {
            let shown = SHOWN_SYMS
                .lock()
                .ok()
                .and_then(|g| if g.0.as_ref() == spelling { Some(Arc::clone(&g.1)) } else { None })
                .unwrap_or_else(empty_words);
            let cap = c.page_size.max(1) as usize + EXTRA_SYM_ON_HOME;
            // 页面补位阶段可能已放入一两个符号，合计不超过 EXTRA_SYM_ON_HOME 个。
            // 只统计非汉字符号（符号表里也含「肆/亖」这类同时是词典词的项，
            // 它们若已作为字词出现，不应占用符号补位名额）。
            let mut added = extra
                .iter()
                .filter(|w| !is_word_text(w) && items.iter().any(|x| x.as_str() == **w))
                .count();
            // 溢出页里即将显示的候选（如被首页字词挤出的表情项）：首页末尾不再重复追加同一符号。
            // 只在锁内借用溢出页列表，不克隆整页文本。
            let over_guard = OVERFLOW.lock().ok();
            let over_items: &[String] = over_guard
                .as_ref()
                .and_then(|g| g.as_ref())
                .filter(|o| o.spelling.as_ref() == spelling)
                .map(|o| o.items.as_slice())
                .unwrap_or(&[]);
            // 本页新追加的符号先收在局部表里，最后与 SHOWN_SYMS 旧表合并写回（旧表用 Arc 共享，不原地克隆）
            let mut new_shown: Vec<String> = Vec::new();
            for (si, w) in extra.iter().enumerate() {
                if added >= EXTRA_SYM_ON_HOME || items.len() >= cap {
                    break;
                }
                if items.iter().any(|x| x == w)
                    || shown.iter().any(|x| x == w)
                    || new_shown.iter().any(|x| x == w)
                    || over_items.iter().any(|x| x == w)
                {
                    continue;
                }
                new_shown.push((*w).to_string());
                items.push((*w).to_string());
                slots.push(PSlot::Sym(si));
                added += 1;
            }
            drop(over_guard);
            if added > 0 {
                has_sym = true;
                drop(shown);
                if let Ok(mut g) = SHOWN_SYMS.lock() {
                    if g.0.as_ref() == spelling {
                        // 独占时原地扩展，不复制旧表
                        Arc::make_mut(&mut g.1).extend(new_shown);
                    } else {
                        *g = (sp.clone(), Arc::new(new_shown));
                    }
                }
            }
        }
    }
    // 翻回首页等重绘路径：把首页此前已并入的补充字补回（见 engine_candidates 的首页合并）
    if c.page_no.max(0) == 0 {
        if let Ok(g) = LONG_STATE.lock() {
            if let Some(st) = g.as_ref() {
                if st.spelling.as_ref() == spelling && st.home_taken > 0 {
                    let page_len = c.page_size.max(1) as usize;
                    for i in 0..st.home_taken {
                        if items.len() >= page_len {
                            break;
                        }
                        if let Some(p) = st.pieces.get(i) {
                            items.push(p.word.to_string());
                            slots.push(PSlot::Long(i));
                        }
                    }
                }
            }
        }
    }
    // 本页槽位表与文本表各用一份 Arc：写 LAST_PAGE/LAST_ITEMS 与返回/窗口共享，不再整页克隆
    if let Ok(mut g) = LAST_PAGE.lock() {
        *g = (sp.clone(), Arc::new(slots));
    }
    let items = Arc::new(items);
    if let Ok(mut g) = LAST_ITEMS.lock() {
        *g = (sp, Arc::clone(&items));
    }
    if let Ok(mut g) = LAST_INJECTED.lock() {
        *g = (String::new(), Vec::new());
    }
    (items, has_sym)
}

fn engine_candidates(spelling: &str) -> (Arc<Vec<String>>, &'static str, usize, bool) {
    if let Ok(mut g) = LAST_RAW.lock() {
        *g = SharedStr::from(spelling);
    }
    // 新拼写重新评估：先清掉上一轮的溢出页状态（首页重排时会按本次候选重写）
    if let Ok(mut g) = OVERFLOW.lock() {
        *g = None;
    }
    if let Ok(mut g) = VPAGE.lock() {
        *g = (empty_shared(), 0);
    }
    // 每次重新查询（新的拼写）都重置长句补充状态，稍后在首页按需重建
    if let Ok(mut g) = LONG_STATE.lock() {
        *g = None;
    }
    // 新的拼写重新累计「已展示候选」，首页算完后再写入首屏内容
    if let Ok(mut g) = SHOW_SEEN.lock() {
        *g = (empty_shared(), empty_seen());
    }
    // v 键符号面板：单独一个 v 时不问引擎要英文词，改为展示内置符号分类面板；
    // 选中分类后探针会把拼写切成 v<代码>（如 vfh），后续由引擎原生出该分类符号。
    if spelling == "v" {
        let v_str: SharedStr = Arc::from("v");
        if let Ok(mut g) = LAST_SPELLING.lock() {
            *g = v_str.clone();
        }
        if let Ok(mut g) = LAST_EFF.lock() {
            *g = (v_str.clone(), v_str.clone());
        }
        if let Ok(mut g) = SHOWN_SYMS.lock() {
            *g = (v_str, empty_words());
        }
        if let Ok(mut g) = V_SYM.lock() {
            *g = (String::new(), 0);
        }
        let (items, _slots, page, is_last) = v_panel_show(0);
        return (items, "sympanel", page, is_last);
    }
    if let Ok(mut g) = V_PANEL.lock() {
        *g = 0;
    }
    // v 键符号面板的分类内页：拼写命中符号代码（如 vfh、vyy、v1）时直接用内置符号数据分页显示，
    // 不送 引擎（引擎的 v 模式会把同拼写的拼音词/英文词混进符号里，如 vsz 首页出现"吧在"）。
    if symbols_v::lookup(spelling).is_some() {
        let vs_str: SharedStr = SharedStr::from(spelling);
        if let Ok(mut g) = LAST_SPELLING.lock() {
            *g = vs_str.clone();
        }
        if let Ok(mut g) = LAST_EFF.lock() {
            *g = (vs_str.clone(), vs_str.clone());
        }
        if let Ok(mut g) = SHOWN_SYMS.lock() {
            *g = (vs_str, empty_words());
        }
        if let Some((items, _slots, page, is_last)) = v_sym_show(spelling, 0) {
            return (items, "vsym", page, is_last);
        }
    }
    if let Ok(mut g) = V_SYM.lock() {
        *g = (String::new(), 0);
    }
    // 本次键入的拼写只在这里分配一次，后续各状态表共用同一份 Arc
    let eff: SharedStr = SharedStr::from(spelling);
    // 纠错（模糊音/邻键容错）由引擎会话内部完成，宿主只按原拼写查询
    let t_q = std::time::Instant::now();
    let ctx_now = CTX_TEXT.lock().map(|g| g.clone()).unwrap_or_default();
    let queried = with_engine(|r| {
        r.set_context_text(&ctx_now);
        r.candidates(spelling)
    });
    prof_add(7, t_q);
    if let Ok(mut g) = LAST_SPELLING.lock() {
        *g = eff.clone();
    }
    if let Ok(mut g) = LAST_EFF.lock() {
        *g = (eff.clone(), eff.clone());
    }
    if let Some(c) = queried {
        if !c.items.is_empty() {
            let page_no = c.page_no.max(0) as usize;
            let t_pi = std::time::Instant::now();
            let (mut items, layout_has_sym) = page_items(&eff, &c);
            prof_add(8, t_pi);
            // 多音节拼写（音节数 ≥ 2）：准备按音节补充的常用字候选。
            // 首页仍按原规则排列；翻页顺序为 首页 → 溢出页(若有) → 补充字页 → 引擎第 2 页起（见 long_flip）。
            let mut long_on = false;
            if page_no == 0 {
                // 首屏展示集合：首页最终显示项（含注入符号）+ 溢出页待显示的引擎首页剩余项；
                // 补充字页与引擎后续页都不得再重复它们（跨页候选互不重复）。
                let mut shown_now: Vec<String> = items.as_ref().clone();
                if let Ok(g) = OVERFLOW.lock() {
                    if let Some(o) = g.as_ref() {
                        if o.spelling.as_ref() == eff.as_ref() {
                            for w in &o.items {
                                if !shown_now.contains(w) {
                                    shown_now.push(w.clone());
                                }
                            }
                        }
                    }
                }
                let t_lp = std::time::Instant::now();
                let cfg_now = load_config_fast();
                let mut st = long_pieces_for(&cfg_now.schema, &eff, &c.items, &shown_now).map(|(syls, pieces)| {
                    // pieces 已按 exclude（即 shown_now）过滤且内部去重，直接追加；
                    // 原来逐项线性 contains 在长输入（上千补充字）下是 O(n²)。
                    shown_now.reserve(pieces.len());
                    shown_now.extend(pieces.iter().map(|p| p.word.to_string()));
                    LongState {
                        spelling: eff.clone(),
                        syls,
                        pieces,
                        page_size: c.page_size.max(1) as usize,
                        extra_page: None,
                        cur_engine_page: 0,
                        engine_tail_on_first: c.is_last_page,
                        home_taken: 0,
                    }
                });
                prof_add(9, t_lp);
                // 首页候选不足一页时（如 geiwo 只有「给我」「给」两项），把补充字的前几项直接提上首页，
                // 用 PSlot::Long 原槽位（上屏「前缀整句 + 该字」语义不变），免得多翻一页才见到常用字。
                if let Some(s) = st.as_mut() {
                    let page_len = c.page_size.max(1) as usize;
                    let free = page_len.saturating_sub(items.len());
                    let take = free.min(s.pieces.len());
                    if take > 0 {
                        let mut new_items: Vec<String> = items.as_ref().clone();
                        let mut new_slots: Vec<PSlot> = LAST_PAGE
                            .lock()
                            .ok()
                            .filter(|g| g.0.as_ref() == eff.as_ref())
                            .map(|g| (*g.1).clone())
                            .unwrap_or_default();
                        for i in 0..take {
                            new_items.push(s.pieces[i].word.to_string());
                            new_slots.push(PSlot::Long(i));
                        }
                        s.home_taken = take;
                        items = Arc::new(new_items);
                        if let Ok(mut g) = LAST_ITEMS.lock() {
                            if g.0.as_ref() == eff.as_ref() {
                                g.1 = Arc::clone(&items);
                            }
                        }
                        if let Ok(mut g) = LAST_PAGE.lock() {
                            if g.0.as_ref() == eff.as_ref() {
                                g.1 = Arc::new(new_slots);
                            }
                        }
                    }
                }
                // 首页并入后是否还有补充页可翻（没有就不算 long_on，避免误标「还有下一页」）
                long_on = st.as_ref().map_or(false, |s| long_extra_total(s) > 0);
                if let Ok(mut g) = LONG_STATE.lock() {
                    *g = st;
                }
                if let Ok(mut g) = SHOW_SEEN.lock() {
                    *g = (eff.clone(), Arc::new(shown_now));
                }
            }
            let has_sym = page_no == 0 && (items.as_slice() != c.items.as_slice() || layout_has_sym);
            return (
                items,
                if has_sym { "native+symbols" } else { "native" },
                page_no,
                // 有补充字页时首页不是尾页（后面还有补充页可翻）
                c.is_last_page && !long_on,
            );
        }
    }
    // 演示词表兜底：清掉上一轮的注入记录，避免 COMMIT 按旧表取词
    if let Ok(mut g) = LAST_INJECTED.lock() {
        *g = (String::new(), Vec::new());
    }
    // 引擎没有候选（如含数字的自定义短语代码）：仍按首页规则注入置顶/自定义/短语，
    // 其余位置用演示词表兜底；对应槽位记为 Inj（提交时直接上屏该项文本）。
    let demo = candidates(&eff);
    let mut items = demo.clone();
    let mut slots: Vec<PSlot> = demo.iter().map(|w| PSlot::Inj(w.clone())).collect();
    let (inj_head, inj_tail) = inject_words(&eff, &items);
    for (k, slot) in inj_head.into_iter().enumerate() {
        items.insert(k, slot.inj_text().to_string());
        slots.insert(k, slot);
    }
    for slot in inj_tail {
        let w = slot.inj_text().to_string();
        if w.is_empty() || items.iter().any(|x| x == &w) {
            continue;
        }
        items.push(w);
        slots.push(slot);
    }
    let items = Arc::new(items);
    if let Ok(mut g) = LAST_PAGE.lock() {
        *g = (eff.clone(), Arc::new(slots));
    }
    if let Ok(mut g) = LAST_ITEMS.lock() {
        *g = (eff, Arc::clone(&items));
    }
    (items, "demo", 0, true)
}

/// 候选窗里点了「‹ ›」：服务自己翻页并刷新窗口。返回是否翻页成功。
fn window_flip(forward: bool) -> bool {
    let dir = if forward { "1" } else { "-1" };
    let sp0 = LAST_SPELLING.lock().map(|g| g.clone()).unwrap_or_else(|_| empty_shared());
    match flip_page(&sp0, forward) {
        Some(r) => {
            log(&format!(
                "FLIP(win) {} page={} last={} n={} {:?}",
                dir, r.page, r.is_last, r.items.len(), r.items
            ));
            window::update_items(sp0, r.items, r.page, r.is_last);
            true
        }
        None => false,
    }
}

/// 一次翻页的结果（候选文本、槽位、展示页号、是否尾页）。
/// 文本表与槽位表用 `Arc` 与 LAST_PAGE/LAST_ITEMS/候选窗共享，翻页不再整页克隆。
struct FlipOut {
    items: Arc<Vec<String>>,
    slots: Arc<Vec<PSlot>>,
    page: usize,
    is_last: bool,
}

/// 首页被符号注入/emoji 挤出的候选（溢出页）翻页。
/// 返回 Some 表示这一翻由溢出页/首页接管（不调 引擎 翻页）；None 表示交给后面的长句补充/引擎 翻页。
fn overflow_flip(sp: &str, forward: bool) -> Option<FlipOut> {
    // 正停在多音节补充字页时由 long_flip 接管：此时 VPAGE 仍是 0，不能把这一页当成首页再送回溢出页
    if long_in_extra(sp) {
        return None;
    }
    let over = {
        let g = OVERFLOW.lock().ok()?;
        match g.as_ref() {
            Some(o) if o.spelling.as_ref() == sp && !o.items.is_empty() => o.clone(),
            _ => return None,
        }
    };
    let vp = {
        let g = VPAGE.lock().ok()?;
        if g.0.as_ref() != sp {
            return None;
        }
        g.1
    };
    if forward && vp == 0 {
        // 首页 → 溢出页：引擎 会话保持在首页，COMMIT 直接按首页下标选词
        if let Ok(mut g) = VPAGE.lock() {
            *g = (SharedStr::from(sp), -1);
        }
        return Some(FlipOut {
            items: Arc::new(over.items),
            slots: Arc::new(over.slots),
            page: 1,
            is_last: over.last && !long_active(sp),
        });
    }
    if !forward && vp == -1 {
        // 溢出页 → 首页：引擎 仍在首页，重新取一次首页上下文并按同规则重排
        let c = with_engine(|r| r.candidates(sp))?;
        if c.items.is_empty() {
            return None;
        }
        let (items, _) = page_items(sp, &c);
        let slots = LAST_PAGE.lock().ok().map(|g| g.1.clone()).unwrap_or_else(empty_slots);
        return Some(FlipOut {
            items,
            slots,
            page: c.page_no.max(0) as usize,
            is_last: c.is_last_page && !long_active(sp),
        });
    }
    if !forward && vp == 1 && !long_active(sp) {
        // 引擎 第 1 页 → 溢出页：先把 引擎 翻回首页，再显示溢出页
        let _ = with_engine(|r| r.flip(false));
        if let Ok(mut g) = VPAGE.lock() {
            *g = (SharedStr::from(sp), -1);
        }
        return Some(FlipOut {
            items: Arc::new(over.items),
            slots: Arc::new(over.slots),
            page: 1,
            is_last: over.last,
        });
    }
    if forward && vp == -1 && over.last {
        // 有补充字页时溢出页之后还有补充页：交给 long_flip 继续往前翻
        if long_active(sp) {
            return None;
        }
        // 溢出页已是最后一页：原地不动（is_last 让窗口/探针不再往后翻）
        return Some(FlipOut {
            items: Arc::new(over.items),
            slots: Arc::new(over.slots),
            page: 1,
            is_last: true,
        });
    }
    None
}

/// 翻页统一入口（协议 FLIP 与候选窗箭头共用）：溢出页 → 长句补充 → 引擎 翻页。
fn flip_page(sp: &str, forward: bool) -> Option<FlipOut> {
    // v 键符号面板：服务端自己翻分类页，不问 引擎
    if sp == "v" {
        let cur = V_PANEL.lock().map(|g| *g).unwrap_or(0);
        let next = if forward { cur + 1 } else { cur.saturating_sub(1) };
        let (items, slots, page, is_last) = v_panel_show(next);
        return Some(FlipOut {
            items,
            slots,
            page,
            is_last,
        });
    }
    // v 键符号面板分类内翻页：按内置符号数据翻页，不问 引擎
    if symbols_v::lookup(sp).is_some() {
        let cur = V_SYM
            .lock()
            .ok()
            .filter(|g| g.0 == sp)
            .map(|g| g.1)
            .unwrap_or(0);
        let next = if forward { cur + 1 } else { cur.saturating_sub(1) };
        if let Some((items, slots, page, is_last)) = v_sym_show(sp, next) {
            return Some(FlipOut {
                items,
                slots,
                page,
                is_last,
            });
        }
    }
    if let Some(r) = overflow_flip(sp, forward) {
        let sps: SharedStr = SharedStr::from(sp);
        if let Ok(mut g) = LAST_PAGE.lock() {
            *g = (sps.clone(), Arc::clone(&r.slots));
        }
        if let Ok(mut g) = LAST_ITEMS.lock() {
            *g = (sps, Arc::clone(&r.items));
        }
        return Some(r);
    }
    if let Some((items, slots, page, is_last)) = long_flip(sp, forward) {
        let sps: SharedStr = SharedStr::from(sp);
        if let Ok(mut g) = LAST_PAGE.lock() {
            *g = (sps.clone(), Arc::clone(&slots));
        }
        if let Ok(mut g) = LAST_ITEMS.lock() {
            *g = (sps, Arc::clone(&items));
        }
        return Some(FlipOut {
            items,
            slots,
            page,
            is_last,
        });
    }
    match with_engine(|r| r.flip(forward)) {
        Some(c0) if !c0.items.is_empty() => {
            match engine_nonempty_page(sp, forward, c0) {
                Some((c, items, slots, page_no)) => Some(FlipOut {
                    items,
                    slots,
                    page: page_no,
                    is_last: c.is_last_page,
                }),
                None => None,
            }
        }
        _ => None,
    }
}

/// 候选窗右键菜单：把「弹菜单」委托给宿主进程里的探针（前台线程）执行，本函数只发消息不阻塞。
/// 为什么不在本进程弹：Windows 菜单必须由拥有前台窗口的线程弹出才能正常收键盘（Esc 关菜单）
/// 和响应点菜单外部关闭；服务端线程弹的菜单收不到 Esc，Esc 会漏给宿主取消组合、菜单还卡在屏幕上。
/// 探针弹完菜单把选择结果发回 `CMENU <候选下标> <操作>`，由服务端执行并刷新候选窗。
/// 全程不改变前台、不让候选窗拿焦点，候选窗与 TSF 组合都不受影响。
fn cand_menu(i: usize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    let Some(word) = window::item_at(i) else { return };
    let (pinned, custom, learned) = menu_state(&word);
    let sink = LAST_SINK.load(Ordering::SeqCst);
    // bit0 已置顶 / bit1 已在自定义词库 / bit2 是自造词（决定「删除这条自造词」是否可用）
    let flags = (pinned as usize) | ((custom as usize) << 1) | ((learned as usize) << 2);
    let posted = sink != 0
        && unsafe {
            PostMessageW(
                Some(HWND(sink as *mut core::ffi::c_void)),
                window::WM_ZIME_MENU,
                WPARAM(i),
                LPARAM(flags as isize),
            )
            .is_ok()
        };
    log(&format!(
        "CMENU #{} word={:?} spelling={:?} pinned={} custom={} learned={} sink={} posted={}",
        i,
        word,
        menu_spelling(),
        pinned as u8,
        custom as u8,
        learned as u8,
        sink,
        posted as u8
    ));
}

fn wide0(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------- 输入状态开关（中/英、半/全角、标点、简/繁）

/// 四个开关的引擎 option 名，顺序与 `bar::Status` 字段一致。
const OPTIONS: [&str; 4] = [
    "ascii_mode",
    "full_shape",
    "ascii_punct",
    "traditionalization",
];

/// 读引擎当前的四个开关；引擎未就绪时退回配置文件里的值。
fn status_now() -> bar::Status {
    match with_engine(|r| {
        (
            r.get_option(OPTIONS[0]),
            r.get_option(OPTIONS[1]),
            r.get_option(OPTIONS[2]),
            r.get_option(OPTIONS[3]),
        )
    }) {
        Some((ascii, full, punct, trad)) => bar::Status {
            ascii,
            full,
            punct,
            trad,
        },
        None => {
            let c = load_config();
            bar::Status {
                ascii: c.ascii,
                full: c.full,
                punct: c.punct,
                trad: c.trad,
            }
        }
    }
}

/// 状态栏四开关的进程内缓存（0xFF = 未知）：状态只在 apply_status 处改，
/// CAND 每键无需再锁引擎读 4 次 get_option。
static BAR_ST: AtomicU8 = AtomicU8::new(0xFF);

fn store_bar(st: bar::Status) {
    BAR_ST.store(
        (st.ascii as u8) | ((st.full as u8) << 1) | ((st.punct as u8) << 2) | ((st.trad as u8) << 3),
        Ordering::Relaxed,
    );
}

fn cached_status() -> bar::Status {
    let v = BAR_ST.load(Ordering::Relaxed);
    if v != 0xFF {
        return bar::Status {
            ascii: v & 1 != 0,
            full: v & 2 != 0,
            punct: v & 4 != 0,
            trad: v & 8 != 0,
        };
    }
    let st = status_now();
    store_bar(st);
    st
}

/// 更新状态栏（写缓存 + 通知状态栏重绘）。
fn bar_set(st: bar::Status) {
    store_bar(st);
    window::set_ascii_mode(st.ascii);
    bar::update(st);
}

/// 把 `bar::Status` 写进引擎并落盘（半/全角、标点、简/繁）；「中/英」是会话态不落盘，
/// 下次启动/切回应用仍是中文输入，不会卡在英文。
fn apply_status(st: bar::Status) {
    with_engine(|r| {
        r.set_option(OPTIONS[0], st.ascii);
        r.set_option(OPTIONS[1], st.full);
        r.set_option(OPTIONS[2], st.punct);
        r.set_option(OPTIONS[3], st.trad);
    });
    store_bar(st);
    window::set_ascii_mode(st.ascii);
    let mut c = load_config();
    c.ascii = false;
    c.full = st.full;
    c.punct = st.punct;
    c.trad = st.trad;
    let _ = save_config(&c);
}

/// 状态栏命令入口（左键按钮与右键菜单同一入口）。
/// 返回新状态给状态栏刷新；None 表示这条命令不需要改状态栏外观。
fn bar_cmd(c: bar::Cmd) -> Option<bar::Status> {
    match c {
        bar::Cmd::Toggle(t) => {
            let mut st = status_now();
            match t {
                bar::Toggle::Settings => {
                    open_settings();
                    return None;
                }
                bar::Toggle::Voice => {
                    // 状态栏麦克风按钮：点击切换语音会话（开始 ↔ 提交结束），两种热键模式都可用
                    voice::toggle();
                    return None;
                }
                bar::Toggle::Shot => {
                    // 状态栏相机按钮：点击进入截图（与热键同一入口）
                    let ok = shot::open();
                    log(&format!("SHOT open from=bar ok={}", ok));
                    return None;
                }
                bar::Toggle::Ascii => st.ascii = !st.ascii,
                bar::Toggle::Full => st.full = !st.full,
                bar::Toggle::Punct => st.punct = !st.punct,
                bar::Toggle::Trad => st.trad = !st.trad,
            }
            apply_status(st);
            log(&format!(
                "STAT toggle ascii={} full={} punct={} trad={}",
                st.ascii as u8, st.full as u8, st.punct as u8, st.trad as u8
            ));
            Some(st)
        }
        bar::Cmd::Vertical(v) => {
            set_layout(v);
            None
        }
        bar::Cmd::Page(n) => {
            set_page(n as i32);
            None
        }
        bar::Cmd::Moved(x, y) => {
            let mut c = load_config();
            c.bar_x = x;
            c.bar_y = y;
            let _ = save_config(&c);
            log(&format!("BAR moved x={} y={}", x, y));
            None
        }
        bar::Cmd::About => {
            about_box();
            None
        }
        bar::Cmd::Update | bar::Cmd::Settings => {
            open_settings();
            None
        }
        bar::Cmd::Theme(mode) => {
            let r = set_theme(mode);
            let _ = r;
            None
        }
    }
}

/// 开机自启对齐：输入法常驻必需，按当前 exe 路径写入（不是开关，恒开）。
/// 服务每次启动调用一次：自启项被删或路径变了会自动补回；卸载才删项。
fn apply_autostart() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法定位程序路径: {}", e))?;
    zime_reg::set_autostart(&exe, true)
}

/// 主题模式：校验 → 生效（两扇窗立即重绘）→ 落盘。返回给协议/菜单的结果串。
fn set_theme(mode: &str) -> String {
    let Some(canon) = theme::set_mode(mode) else {
        return format!("ERR theme {}\n", mode);
    };
    let mut c = load_config();
    c.theme = canon.to_string();
    let _ = save_config(&c);
    window::apply_theme();
    bar::apply_theme();
    log(&format!(
        "SET theme={} resolved={}",
        canon,
        if theme::is_dark() { "dark" } else { "light" }
    ));
    format!("OK theme {}\n", canon)
}

/// 候选排列方向：落盘 → 立即重排 → 同步状态栏菜单勾选态。返回 "vertical"/"horizontal"。
fn set_layout(vertical: bool) -> &'static str {
    let mut c = load_config();
    c.vertical = vertical;
    let _ = save_config(&c);
    window::set_orient(if vertical {
        window::Orient::Vertical
    } else {
        window::Orient::Horizontal
    });
    window::refresh();
    bar::set_view(vertical, c.page);
    let name = if vertical { "vertical" } else { "horizontal" };
    log(&format!("SET layout={}", name));
    name
}

/// 每页候选数：改引擎（写 patch + 对齐部署产物 + 重载引擎）并落盘。
/// 返回给客户端/菜单的结果串（"OK page N" 或 "ERR page …"）。
fn set_page(n: i32) -> String {
    let n = n.clamp(1, 10);
    let codes = fuzzy_list(&load_config().fuzzy);
    let r = with_engine(|r| r.set_page_size(n, &codes));
    // 会话重建会丢开关：按配置文件重新灌一遍
    if matches!(r, Some(Ok(()))) {
        let c = load_config();
        with_engine(|r| r.set_option("emoji", c.emoji));
        apply_status(bar::Status {
            ascii: c.ascii,
            full: c.full,
            punct: c.punct,
            trad: c.trad,
        });
    }
    let mut c = load_config();
    c.page = n as u32;
    let _ = save_config(&c);
    bar::set_view(c.vertical, c.page);
    match r {
        Some(Ok(())) => {
            // 空组合时 menu.page_size 可能是 0，读不到就按请求值回显
            let live = match with_engine(|r| r.page_size()) {
                Some(v) if v > 0 => v,
                _ => n,
            };
            log(&format!("SET page={} live={}", n, live));
            format!("OK page {}", live)
        }
        Some(Err(e)) => {
            log(&format!("SET page={} failed: {}", n, e));
            format!("ERR page {}", e)
        }
        // 引擎没起来：只记配置，下次启动生效
        None => format!("OK page {}", n),
    }
}

/// "sh-s,en-eng" → 每个合法模糊音代码去重后的列表（兼容旧档位 zcs/nl/fh/ng）
fn fuzzy_list(csv: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in csv.split(',') {
        let p = part.trim();
        if native::fuzzy_code_known(p) && !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    out
}

/// 模糊音：重写当前方案的代数补丁 + 子进程部署 + 重载引擎，成功后落盘。
/// 返回给客户端的结果串（"OK fuzzy …" / "ERR fuzzy …"）。
fn set_fuzzy(csv: &str) -> String {
    let codes = fuzzy_list(csv);
    let r = with_engine(|r| r.set_fuzzy(&codes, load_config().page as i32));
    if matches!(r, Some(Ok(()))) {
        // 重载会丢开关：按配置重新灌一遍
        let c = load_config();
        with_engine(|r| r.set_option("emoji", c.emoji));
        apply_status(bar::Status {
            ascii: c.ascii,
            full: c.full,
            punct: c.punct,
            trad: c.trad,
        });
    }
    match r {
        Some(Ok(())) => {
            let mut c = load_config();
            c.fuzzy = codes.join(",");
            let _ = save_config(&c);
            log(&format!("SET fuzzy={:?}", c.fuzzy));
            format!("OK fuzzy {}", c.fuzzy)
        }
        Some(Err(e)) => {
            log(&format!("SET fuzzy={:?} failed: {}", codes, e));
            format!("ERR fuzzy {}", e)
        }
        None => {
            let mut c = load_config();
            c.fuzzy = codes.join(",");
            let _ = save_config(&c);
            format!("OK fuzzy {}", c.fuzzy)
        }
    }
}

// ---------------------------------------------------------------- 用户词库（词库二期）

/// 新引擎词库上下文：用户层 `%LOCALAPPDATA%\Zime\user`（`user.tsv` 快照 + `user.log` 学习日志），
/// 同步快照 `<sync>/<installation_id>/<engine-schema>.user.tsv`。
struct NativeDictCtx {
    cfg: Config,
    user_dir: std::path::PathBuf,
    sync_dir: std::path::PathBuf,
    dict_name: String,
    installation_id: String,
    snap_path: std::path::PathBuf,
}

fn native_dict_ctx() -> NativeDictCtx {
    let cfg = load_config();
    let sync_dir = effective_sync_dir(&cfg);
    let user_dir = native_user_dir();
    let _ = std::fs::create_dir_all(&user_dir);
    ensure_installation_yaml(&user_dir, &sync_dir);
    let dict_name = with_native(|n| n.dict_name())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            native::host_to_engine_schema(&cfg.schema)
                .unwrap_or("pinyin.full")
                .to_string()
        });
    let installation_id = dict::installation_id(&user_dir).unwrap_or_else(|| "unknown".to_string());
    let snap_path = sync_dir
        .join(&installation_id)
        .join(format!("{}.user.tsv", dict_name));
    NativeDictCtx {
        cfg,
        user_dir,
        sync_dir,
        dict_name,
        installation_id,
        snap_path,
    }
}

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn native_dict_info_line() -> String {
    let c = native_dict_ctx();
    let user_n = with_native(|n| n.user_count()).unwrap_or(0);
    let main_n = with_native(|n| n.main_dict_count()).unwrap_or(0);
    let lastlearn = dict::mtime_secs(&c.user_dir);
    let lastsync = dict::mtime_secs(&c.snap_path);
    format!(
        "OK dictinfo main={} user={} learn={} lastlearn={} lastsync={} has_snap={} path={} sync={} snap={} dict={}\n",
        main_n,
        user_n,
        c.cfg.learn as u8,
        lastlearn,
        lastsync,
        c.snap_path.is_file() as u8,
        hex_or_dash(&c.user_dir.display().to_string()),
        hex_or_dash(&c.sync_dir.display().to_string()),
        hex_or_dash(&c.snap_path.display().to_string()),
        c.dict_name
    )
}

fn native_dict_words_line(limit: usize) -> String {
    let c = native_dict_ctx();
    let rows = with_native(|n| n.learned_words()).unwrap_or_default();
    let total = rows.len();
    let cap = limit.clamp(1, 1000);
    let show = total.min(cap);
    let tick = dict::mtime_secs(&c.user_dir.join("user.tsv"));
    let mut out = format!("OK dictwords {} {}", total, show);
    for (word, code, count) in rows.iter().take(show) {
        out.push_str(&format!(
            " {}:{}:{}:{}",
            hex_encode(word),
            hex_encode(code),
            count,
            tick
        ));
    }
    out.push('\n');
    out
}

fn native_sync() -> Result<(), String> {
    let c = native_dict_ctx();
    let _ = std::fs::create_dir_all(&c.sync_dir);
    match with_native(|n| n.sync_to(&c.sync_dir, &c.installation_id, &c.dict_name)) {
        Some(r) => r,
        None => Err("引擎未加载".to_string()),
    }
}

fn native_dict_del(word: &str, code: &str) -> String {
    if !with_native(|n| n.erase_user_word(word, code)).unwrap_or(false) {
        return "ERR dictdel notfound\n".to_string();
    }
    if let Err(e) = native_sync() {
        log(&format!("DICTDEL sync failed: {}", e));
        return format!(
            "ERR dictdel {}\n",
            hex_or_dash(&format!("已标记删除但同步失败：{}", e))
        );
    }
    let left = with_native(|n| n.user_count()).unwrap_or(0);
    learn_gate_invalidate();
    if let Ok(mut g) = USER_FREQ.lock() {
        *g = None;
    }
    bump_rank_gen();
    log(&format!("DICTDEL word={:?} left={}", word, left));
    format!("OK dictdel {}\n", left)
}

fn native_dict_export(path: &str) -> String {
    let c = native_dict_ctx();
    let rows = with_native(|n| n.learned_words()).unwrap_or_default();
    let tick = now_unix_secs() as i64;
    let entries: Vec<dict::Entry> = rows
        .iter()
        .map(|(word, code, count)| dict::Entry {
            code: code.clone(),
            word: word.clone(),
            commits: *count as i64,
            dee: *count as f64,
            tick,
        })
        .collect();
    let tsv = dict::to_tsv(&c.dict_name, &entries);
    let p = std::path::Path::new(path);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(p, tsv.as_bytes()) {
        Ok(()) => {
            log(&format!(
                "DICTEXPORT n={} bytes={} path={:?}",
                entries.len(),
                tsv.len(),
                path
            ));
            format!("OK dictexport {} {}\n", entries.len(), tsv.len())
        }
        Err(e) => format!("ERR dictexport {}\n", hex_or_dash(&format!("写文件失败：{}", e))),
    }
}

fn native_dict_import(path: &str) -> String {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return format!("ERR dictimport {}\n", hex_or_dash(&format!("读不到导入文件：{}", e))),
    };
    let incoming = match dict::from_tsv(&text) {
        Ok(v) => v,
        Err(e) => return format!("ERR dictimport {}\n", hex_or_dash(&e)),
    };
    let items: Vec<(String, String, i64)> = incoming
        .iter()
        .map(|e| (e.word.clone(), e.code.clone(), e.commits))
        .collect();
    let (added, updated) = with_native(|n| n.import_words(&items)).unwrap_or((0, 0));
    if let Err(e) = native_sync() {
        log(&format!("DICTIMPORT sync failed: {}", e));
        return format!(
            "ERR dictimport {}\n",
            hex_or_dash(&format!("写入了 {} 条但同步失败：{}", added + updated, e))
        );
    }
    if let Ok(mut g) = LEARN_GATE.lock() {
        *g = None;
    }
    if let Ok(mut g) = USER_FREQ.lock() {
        *g = None;
    }
    bump_rank_gen();
    let total = with_native(|n| n.user_count()).unwrap_or(0);
    log(&format!(
        "DICTIMPORT in={} added={} updated={} total={}",
        incoming.len(),
        added,
        updated,
        total
    ));
    format!("OK dictimport {} {} {}\n", added, updated, total)
}

fn native_dict_clear() -> String {
    let c = native_dict_ctx();
    let mut removed = 0usize;
    if let Ok(rd) = std::fs::read_dir(&c.sync_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_dir() {
                continue;
            }
            let f = p.join(format!("{}.user.tsv", c.dict_name));
            if f.is_file() && std::fs::remove_file(&f).is_ok() {
                removed += 1;
            }
        }
    }
    let _ = with_native(|n| {
        let out = n.clear_user(engine_core::UserClear::Learned);
        let _ = out;
    });
    if let Err(e) = native_sync() {
        return format!(
            "ERR dictclear {}\n",
            hex_or_dash(&format!("已清空但同步失败：{}", e))
        );
    }
    let left = with_native(|n| n.user_count()).unwrap_or(0);
    learn_gate_invalidate();
    if let Ok(mut g) = USER_FREQ.lock() {
        *g = None;
    }
    bump_rank_gen();
    log(&format!("DICTCLEAR files={} left={}", removed, left));
    format!("OK dictclear {} {}\n", removed, left)
}

fn dict_info_line() -> String {
    native_dict_info_line()
}

fn dict_words_line(limit: usize) -> String {
    native_dict_words_line(limit)
}

fn dict_del(word: &str, code: &str) -> String {
    native_dict_del(word, code)
}

fn dict_export(path: &str) -> String {
    native_dict_export(path)
}

fn dict_import(path: &str) -> String {
    native_dict_import(path)
}

fn dict_clear() -> String {
    native_dict_clear()
}

/// 开关用户词典学习：受管 patch + 子进程部署 + 重载引擎；成功才落盘。
fn set_learn(on: bool) -> String {
    let cfg = load_config();
    let r = with_engine(|r| r.set_learn(on, cfg.page as i32));
    match r {
        Some(Ok(())) => {
            let mut c = load_config();
            c.learn = on;
            let _ = save_config(&c);
            let c2 = load_config();
            with_engine(|r| r.set_option("emoji", c2.emoji));
            log(&format!("SET learn={}", on as u8));
            format!("OK learn {}\n", on as u8)
        }
        Some(Err(e)) => {
            log(&format!("SET learn={} failed: {}", on as u8, e));
            format!("ERR learn {}\n", hex_or_dash(&e))
        }
        None => {
            let mut c = load_config();
            c.learn = on;
            let _ = save_config(&c);
            log(&format!("SET learn={} (no engine)", on as u8));
            format!("OK learn {}\n", on as u8)
        }
    }
}

/// 改同步目录：落盘 + 更新 installation.yaml 的 sync_dir。返回给客户端的应答串。
fn set_syncdir(dir: &str) -> String {
    let d = dir.trim().to_string();
    if !d.is_empty() && !std::path::Path::new(&d).is_absolute() {
        return "ERR syncdir absolute\n".to_string();
    }
    let mut c = load_config();
    c.syncdir = d.clone();
    let _ = save_config(&c);
    let eff = effective_sync_dir(&c);
    let user = native_user_dir();
    let _ = std::fs::create_dir_all(&user);
    let _ = std::fs::create_dir_all(&eff);
    ensure_installation_yaml(&user, &eff);
    log(&format!("SET syncdir len={}", d.len()));
    format!("OK syncdir {}\n", hex_or_dash(&eff.display().to_string()))
}

/// 解析配置里的输入法切换热键串 `spec=key;spec=key`（空串 → 空表）。
/// spec 形如 `0804:{CLSID}{GUID}` 或 `0804:00000409`，不含 `=` 与 `;`。
fn parse_im_hot(s: &str) -> Vec<(String, String)> {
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

/// 把配置里的热键开关与键位（含输入法切换热键）交给热键线程注册。返回固定动作每项是否可用。
fn apply_hotkeys(c: &Config) -> [bool; hotkey::N] {
    let im_pairs = parse_im_hot(&c.im_hot);
    let all = hotkey::apply_all(&c.hot_on, &c.hot_key, &im_pairs);
    let mut out = [true; hotkey::N];
    for i in 0..hotkey::N {
        out[i] = all.get(i).copied().unwrap_or(false);
    }
    bar::set_tips(hotkey_tips(c, &out));
    out
}

/// 状态栏 7 个按钮的悬停提示（顺序同 `bar::Btn`：中/英、全/半、标点、简/繁、截图、语音、设置）：
/// 「动作名 · 当前生效热键」；热键开关关闭 / 未配置 / 被占用时只显示动作名。
fn hotkey_tips(c: &Config, live: &[bool; hotkey::N]) -> [String; 7] {
    let rows: [(&str, &str); 7] = [
        ("中/英切换", "ascii"),
        ("全角/半角切换", "full"),
        ("中文/英文标点切换", "punct"),
        ("简体/繁体切换", "trad"),
        ("截图", "shot"),
        ("语音输入", "voice"),
        ("设置", "settings"),
    ];
    std::array::from_fn(|i| {
        let (name, id) = rows[i];
        match hotkey::index_of(id) {
            Some(k) if c.hot_on[k] && live[k] && !c.hot_key[k].is_empty() => {
                format!("{} · {}", name, hotkey_disp(&c.hot_key[k]))
            }
            _ => name.to_string(),
        }
    })
}

/// "ctrl+alt+a" → "Ctrl+Alt+A"（悬停提示里的热键写法）。
fn hotkey_disp(spec: &str) -> String {
    spec.split('+')
        .map(|p| {
            let mut ch = p.chars();
            match ch.next() {
                Some(f) => f.to_ascii_uppercase().to_string() + ch.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// `SET im_hot <hex 或 ->`：校验并注册输入法切换热键（固定动作失败不影响），
/// 全部输入法热键可用才落盘；改写前先规范化输入法标识与键位写法。
fn set_im_hot(encoded: &str) -> String {
    let raw = match dash_or_hex(encoded) {
        Some(s) => s,
        None => return "ERR im_hot badspec\n".to_string(),
    };
    let entries = im::entries();
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (spec, key) in parse_im_hot(&raw) {
        let Some(e) = entries.iter().find(|e| e.spec.eq_ignore_ascii_case(&spec)) else {
            return "ERR im_hot badspec\n".to_string();
        };
        let Some(norm) = hotkey::normalize(&key) else {
            return "ERR im_hot badspec\n".to_string();
        };
        // 同一输入法重复出现：后一条覆盖前一条
        pairs.retain(|(s, _)| !s.eq_ignore_ascii_case(&e.spec));
        if pairs.iter().any(|(_, k)| k == &norm) {
            return "ERR im_hot dupkey\n".to_string();
        }
        pairs.push((e.spec.clone(), norm));
    }
    let old = load_config();
    let mut c = old.clone();
    c.im_hot = pairs
        .iter()
        .map(|(s, k)| format!("{}={}", s, k))
        .collect::<Vec<_>>()
        .join(";");
    let all = hotkey::apply_all(&c.hot_on, &c.hot_key, &pairs);
    let im_ok = all.len() == hotkey::N + pairs.len() && all[hotkey::N..].iter().all(|b| *b);
    if im_ok {
        let _ = save_config(&c);
        log(&format!("SET im_hot n={}", pairs.len()));
        format!("OK im_hot {}\n", pairs.len())
    } else {
        let _ = apply_hotkeys(&old);
        log("SET im_hot failed: busy");
        "ERR hotkey busy\n".to_string()
    }
}

/// 全局热键回调：按下哪个动作就执行哪个（下标见 hotkey::ACTS）；
/// 下标 >= N 时是输入法切换槽位（N + j → 第 j 个输入法）。
fn hotkey_action(idx: usize) {
    if idx >= hotkey::N {
        if let Some(spec) = hotkey::im_spec(idx - hotkey::N) {
            log(&format!("HOTKEY im switch spec={}", spec));
            // 切换要注入 Win+空格并等待回读（每步约 0.4 秒），放后台线程做，不阻塞热键线程与低级键盘钩子
            let _ = std::thread::Builder::new()
                .name("zime-im-switch".into())
                .spawn(move || match im::switch_to(&spec) {
                    Ok(()) => log(&format!("HOTKEY im switch ok spec={}", spec)),
                    Err(e) => log(&format!("HOTKEY im switch fail spec={} err={}", spec, e)),
                });
        }
        return;
    }
    let id = hotkey::ACTS[idx].id;
    match id {
        "shot" => {
            let ok = shot::open();
            log(&format!("HOTKEY shot begin ok={}", ok));
        }
        "trad" | "ascii" | "full" | "punct" => {
            let mut st = status_now();
            match id {
                "ascii" => st.ascii = !st.ascii,
                "full" => st.full = !st.full,
                "punct" => st.punct = !st.punct,
                _ => st.trad = !st.trad,
            }
            apply_status(st);
            bar_set(st);
            log(&format!(
                "HOTKEY {} ascii={} full={} punct={} trad={}",
                id, st.ascii as u8, st.full as u8, st.punct as u8, st.trad as u8
            ));
        }
        "bar" => {
            let vis = bar::toggle_visible();
            log(&format!("HOTKEY bar visible={}", vis as u8));
        }
        "settings" => open_settings(),
        "voice" => {
            // 语音热键：按配置选触发方式——hold 按住说话、松手结束（阻塞热键线程直到会话结束）；
            // toggle 按一下开始、再按一下结束（非阻塞，后台线程执行，热键线程继续响应）
            if load_config().voice_mode == "toggle" {
                voice::toggle();
            } else {
                voice::on_hotkey();
            }
        }
        _ => {}
    }
}

/// 处理探针发来的 SHIFTTAP <0|1>（探针在 TSF 按键事件里识别到的 Shift 单击，
/// 1 = 当时正在组合、拼写已由探针本地原样上屏）。
/// Shift 识别已从服务端的全局 WH_KEYBOARD_LL 钩子搬到探针内部（OnTestKeyDown/
/// OnKeyDown 记按下、OnKeyUp/OnTestKeyUp 结算），服务端只切会话态，与原来
/// shift_toggle_ascii 的状态切换部分等价；探针已上屏时这里只清服务端组合痕迹。
fn shift_apply_from_probe(composing: bool) {
    let mut st = status_now();
    if composing {
        st.ascii = true;
        if let Ok(mut g) = LAST_RAW.lock() {
            *g = empty_shared();
        }
        if let Ok(mut g) = LAST_SPELLING.lock() {
            *g = empty_shared();
        }
        if let Ok(mut g) = LAST_EFF.lock() {
            *g = (empty_shared(), empty_shared());
        }
        log("SHIFT tap composing -> ascii=1 (probe surfaced spelling)");
    } else {
        st.ascii = !st.ascii;
        log(&format!("SHIFT tap ascii={}", st.ascii as u8));
    }
    apply_status(st);
    bar_set(st);
    log(&format!(
        "SHIFT status ascii={} full={} punct={} trad={}",
        st.ascii as u8, st.full as u8, st.punct as u8, st.trad as u8
    ));
}

/// `hot_<id>` → (下标, false)；`hot_<id>_key` → (下标, true)。
fn hot_key_id(k: &str) -> Option<(usize, bool)> {
    let rest = k.strip_prefix("hot_")?;
    match rest.strip_suffix("_key") {
        Some(id) => hotkey::index_of(id).map(|i| (i, true)),
        None => hotkey::index_of(rest).map(|i| (i, false)),
    }
}

/// 关于对话框（状态栏右键 → 关于 Zime）。
fn about_box() {
    use windows::core::HSTRING;
    let ver = zime_reg::display_version();
    let body = format!(
        "Zime 输入法 {}\n\
         自研 Rust 拼音引擎 + 内置词库\n\
         全拼 / 双拼（自然码·微软·小鹤）· 蓝色清爽皮肤\n\
         GPLv3 开源许可 · 纯 Rust 外壳与引擎",
        ver
    );
    let text = HSTRING::from(body);
    let title = HSTRING::from("关于 Zime");
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION);
    }
}

/// 拉起设置界面（与本进程同目录的 zime-settings.exe）。
/// 已经开着设置窗口时直接把它提到前台，避免每次点齿轮都冷启动一个新进程。
fn open_settings() {
    if focus_settings_window() {
        log("SETTINGS focus existing");
        return;
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("zime-settings.exe")));
    match exe {
        Some(p) if p.is_file() => {
            // CREATE_NO_WINDOW 双保险：设置界面已是 GUI 子系统，不该出现任何控制台窗口
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new(&p)
                .creation_flags(0x0800_0000)
                .spawn();
            log("SETTINGS open");
        }
        _ => log("SETTINGS missing zime-settings.exe"),
    }
}

/// 找到已打开的「Zime 设置」窗口并还原/置前；没有则返回 false。
fn focus_settings_window() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    let title: Vec<u16> = "Zime 设置".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(h) = FindWindowW(None, PCWSTR(title.as_ptr())) else {
            return false;
        };
        if h.0.is_null() || !IsWindowVisible(h).as_bool() {
            return false;
        }
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
        true
    }
}

/// 诊断日志：`ZIME_LOG_VERBOSE=1` 时打印完整候选列表等内容（默认只打长度与首候选）。
/// 仅用于排错；任何模式下都不得写入输入原文全文以外的隐私（语音 Key、剪贴板等）。
static LOG_VERBOSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
fn log_verbose() -> bool {
    *LOG_VERBOSE.get_or_init(|| {
        std::env::var_os("ZIME_LOG_VERBOSE")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    })
}

/// 完整候选列表诊断：默认丢弃（只保留调用方的摘要行），`ZIME_LOG_VERBOSE=1` 才格式化并落盘。
fn log_candidates(msg: impl FnOnce() -> String) {
    if log_verbose() {
        log(&msg());
    }
}

/// 日志写入缓冲：快路径（每键的 CAND/FLIP 等）只把格式化好的行追加进内存缓冲，
/// 由 `log_flush()` 批量落盘。主循环每 100ms 调一次 `log_flush()`，另在缓冲 ≥ 8KB、
/// 距上次落盘 ≥ 100ms 时也会在 `log()` 内顺带冲刷，保证测试等读日志场景最多滞后 ~100ms。
/// 超过 256KB 时关闭并删文件重建（阈值与旧实现一致）。
const LOG_FLUSH_BYTES: usize = 8 * 1024;
const LOG_FLUSH_MS: u128 = 100;
struct LogState {
    file: std::fs::File,
    len: u64,
    buf: String,
    last_flush: std::time::Instant,
}
static LOG: Mutex<Option<LogState>> = Mutex::new(None);

fn logs_dir() -> std::path::PathBuf {
    data_home().join("logs")
}

/// 打开/轮转日志文件（调用方须持有 `LOG` 锁）。
fn log_open_locked(g: &mut Option<LogState>) -> bool {
    let dir = logs_dir();
    let path = dir.join("server.log");
    if g.is_none() {
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            *g = Some(LogState {
                file: f,
                len,
                buf: String::new(),
                last_flush: std::time::Instant::now(),
            });
        } else {
            return false;
        }
    }
    if matches!(g.as_ref(), Some(s) if s.len > 256 * 1024) {
        // 先把缓冲写完再轮转，避免丢尾部诊断
        if let Some(s) = g.as_mut() {
            if !s.buf.is_empty() {
                let _ = s.file.write_all(s.buf.as_bytes());
                s.len += s.buf.len() as u64;
                s.buf.clear();
            }
        }
        *g = None;
        let _ = std::fs::remove_file(&path);
        if let Ok(f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            *g = Some(LogState {
                file: f,
                len: 0,
                buf: String::new(),
                last_flush: std::time::Instant::now(),
            });
        } else {
            return false;
        }
    }
    true
}

/// 把内存缓冲刷到磁盘（持有 `LOG` 锁；一次 `write_all` 写完整个缓冲）。
fn log_flush_locked(g: &mut Option<LogState>) -> bool {
    let Some(s) = g.as_mut() else { return true };
    if s.buf.is_empty() {
        s.last_flush = std::time::Instant::now();
        return true;
    }
    if s.file.write_all(s.buf.as_bytes()).is_ok() {
        s.len += s.buf.len() as u64;
        s.buf.clear();
        s.last_flush = std::time::Instant::now();
        true
    } else {
        false
    }
}

/// 显式冲刷日志缓冲：主循环定时、处理完请求/退出前、以及测试读取日志前可调用。
pub(crate) fn log_flush() {
    let Ok(mut g) = LOG.lock() else { return };
    if !log_open_locked(&mut g) {
        return;
    }
    let _ = log_flush_locked(&mut g);
}

pub(crate) fn log(msg: &str) {
    let Ok(mut g) = LOG.lock() else { return };
    if !log_open_locked(&mut g) {
        return;
    }
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() % 1_000_000)
        .unwrap_or(0);
    if let Some(s) = g.as_mut() {
        // 直接写进缓冲，省掉每行一次临时 String 分配
        use std::fmt::Write as _;
        let _ = writeln!(s.buf, "[{:06}][pid {}] {}", ms, unsafe { GetCurrentProcessId() }, msg);
        // 缓冲满或滞留超时：顺带落盘；否则留待主循环 100ms 定时冲刷
        if s.buf.len() >= LOG_FLUSH_BYTES || s.last_flush.elapsed().as_millis() >= LOG_FLUSH_MS {
            let _ = log_flush_locked(&mut g);
        }
    }
}

// ---------------------------------------------------------------- 可选分段计时（仅诊断）
// 默认完全关闭；设置 ZIME_PROF=1 时累计各阶段耗时并在 SHUTDOWN 时写出 logs/prof.txt，
// 用于定位宿主热路径（CAND / FLIP / COMMIT）的剩余开销，不影响协议响应内容。
const PROF_N: usize = 44;
static PROF_ONCE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
fn prof_on() -> bool {
    *PROF_ONCE.get_or_init(|| {
        std::env::var_os("ZIME_PROF")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    })
}
static PROF_NS: [AtomicU64; PROF_N] = [const { AtomicU64::new(0) }; PROF_N];
static PROF_CNT: [AtomicU64; PROF_N] = [const { AtomicU64::new(0) }; PROF_N];
/// 记一段耗时：`t` 为该阶段开始时取的时刻。
fn prof_add(i: usize, t: std::time::Instant) {
    if prof_on() {
        PROF_NS[i].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        PROF_CNT[i].fetch_add(1, Ordering::Relaxed);
    }
}
fn prof_dump() {
    if !prof_on() {
        return;
    }
    const NAMES: [&str; PROF_N] = [
        "CAND total",
        "  hex",
        "  engine_candidates",
        "  log",
        "  list_resp",
        "  win_show",
        "  bar",
        "    eng_query",
        "    page_items",
        "    long_pieces",
        "  eng_other",
        "COMMIT total",
        "  prep",
        "  (unused)",
        "  eng_commit",
        "  bump_freq",
        "  learn_gate",
        "  fullwidth",
        "  log",
        "  resp",
        "  hide",
        "FLIP total",
        "PING total",
        "hex_decode",
        "  lp_split",
        "  lp_prep",
        "  lp_loop_freq",
        "  lp_loop_words",
        "  lp_loop_full",
        "  lp_tail",
        "  slot30",
        "  slot31",
        "    as_cfg",
        "    as_ordered",
        "    as_rank",
        "    as_sym",
        "    as_layout",
        "    pi_inject",
        "    rk_freqmap",
        "    rk_lists",
        "    rk_cfg",
        "    rk_scores",
        "    slot42",
        "    slot43",
    ];
    let mut out = String::new();
    for i in 0..PROF_N {
        let cnt = PROF_CNT[i].load(Ordering::Relaxed);
        if cnt == 0 {
            continue;
        }
        let ns = PROF_NS[i].load(Ordering::Relaxed);
        out.push_str(&format!(
            "{:<20} n={:<6} avg_us={:>9.2} total_ms={:.2}\n",
            NAMES[i],
            cnt,
            ns as f64 / cnt as f64 / 1000.0,
            ns as f64 / 1e6
        ));
    }
    let p = logs_dir().join("prof.txt");
    let _ = std::fs::write(&p, out);
}

/// 引擎无候选时的演示兜底词表（与探针原先的 7 词一致）。
/// 每条是「拼音（全拼）→ 词」，单字在前、常用词在后；顺序即候选顺序依据之一。
const DICT: &[(&str, &str)] = &[
    // 单字（按声母分组，常用在前）
    ("ni", "你"), ("ni", "拟"), ("ni", "呢"), ("ni", "尼"), ("ni", "泥"), ("ni", "妮"),
    ("hao", "好"), ("hao", "号"), ("hao", "豪"), ("hao", "浩"), ("hao", "耗"),
    ("shi", "是"), ("shi", "时"), ("shi", "事"), ("shi", "市"), ("shi", "十"), ("shi", "实"), ("shi", "使"), ("shi", "始"),
    ("jie", "界"), ("jie", "解"), ("jie", "接"), ("jie", "节"), ("jie", "结"), ("jie", "姐"), ("jie", "街"),
    ("zhong", "中"), ("zhong", "重"), ("zhong", "种"), ("zhong", "钟"), ("zhong", "终"), ("zhong", "众"),
    ("wen", "文"), ("wen", "问"), ("wen", "闻"), ("wen", "稳"), ("wen", "温"),
    ("shu", "输"), ("shu", "书"), ("shu", "数"), ("shu", "树"), ("shu", "属"), ("shu", "熟"),
    ("ru", "入"), ("ru", "如"), ("ru", "乳"), ("ru", "儒"),
    ("fa", "法"), ("fa", "发"), ("fa", "罚"), ("fa", "阀"),
    ("zi", "子"), ("zi", "自"), ("zi", "字"), ("zi", "紫"), ("zi", "资"),
    ("mo", "墨"), ("mo", "莫"), ("mo", "默"), ("mo", "魔"), ("mo", "磨"),
    ("ce", "测"), ("ce", "策"), ("ce", "侧"), ("ce", "册"),
    ("shi", "试"),
    ("wo", "我"), ("men", "们"), ("ta", "他"), ("ta", "她"), ("ta", "它"),
    ("zhongguo", "中国"), ("beijing", "北京"),
    // 常用词
    ("nihao", "你好"),
    ("zime", "子墨"),
    ("shijie", "世界"),
    ("ceshi", "测试"),
    ("shuru", "输入"),
    ("shurufa", "输入法"),
    ("zhongwen", "中文"),
    ("women", "我们"),
    ("nimen", "你们"),
    ("tamen", "他们"),
    ("shijian", "时间"),
];

/// 由拼写生成候选列表（最多 9 个）：
/// 1) 整词精确命中；2) 词拼音以拼写开头（前缀补全）；3) 都没命中则原样上屏拼写本身。
pub fn candidates(spelling: &str) -> Vec<String> {
    let s = spelling.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut push = |w: &str| {
        if out.len() < 9 && !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
    };
    for (py, w) in DICT {
        if *py == s {
            push(w);
        }
    }
    for (py, w) in DICT {
        if py.len() > s.len() && py.starts_with(&s) {
            push(w);
        }
    }
    if out.is_empty() {
        out.push(s);
    }
    out
}

/// 引擎本体：把拼音串翻译成上屏文本（首个候选）。未命中词表时原样返回。
#[allow(dead_code)]
pub fn translate(spelling: &str) -> String {
    candidates(spelling)
        .into_iter()
        .next()
        .unwrap_or_else(|| spelling.to_string())
}

/// 可打印 ASCII 键码 → 字符（标点键的 keysym 就是字符码）。
fn keysym_char(ks: i32) -> Option<char> {
    if (0x20..=0x7E).contains(&ks) {
        char::from_u32(ks as u32)
    } else {
        None
    }
}

/// 自定义标点映射文本 → [(keysym, 目标符号)]。
/// 格式 `34=「」;39=『』`（keysym 为 ASCII 键码，如 34 对应 Shift+' 的 `"`）。
/// 单条非法则忽略，不影响其余条目；目标符号最长 8 码元，不含分隔符与控制字符。
fn parse_punct_map(s: &str) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    for part in s.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((k, v)) = part.split_once('=') else { continue };
        let Ok(ks) = k.trim().parse::<i32>() else { continue };
        let v = v.trim();
        if keysym_char(ks).map(|c| c.is_ascii_alphanumeric()).unwrap_or(true)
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

/// 规范化自定义标点映射：同键后者覆盖前者，按 keysym 升序输出。
fn canon_punct_map(s: &str) -> String {
    let mut v = parse_punct_map(s);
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

/// 读取配置里的 `punct_map=` 值并规范化为 `34=「」;39=『』`。
/// 正常是明文；V1.6.2 设置端曾把协议用的 hex 串直接写盘（如 `33343de3808ce3808d`），
/// 兼容解码后再规范化，避免已受影响的配置永久读成空。
fn punct_map_from_config(v: &str) -> String {
    let t = v.trim();
    let raw = if !t.is_empty()
        && !t.contains('=')
        && t.len() % 2 == 0
        && t.bytes().all(|b| b.is_ascii_hexdigit())
    {
        hex_decode(t).unwrap_or_else(|| t.to_string())
    } else {
        t.to_string()
    };
    canon_punct_map(&raw)
}

/// 查自定义标点映射：命中时返回（实际输出文本, 是否成对光标居中）。
/// 填单个左半符号（如「）时按 sym_mid 自动补成「」；填两码元成对符号（如「」）时直接居中。
fn custom_punct_text(map: &str, ks: i32, sym_mid: bool) -> Option<(String, bool)> {
    let (_, raw) = parse_punct_map(map).into_iter().find(|(k, _)| *k == ks)?;
    let out = if sym_mid && raw.chars().count() == 1 {
        symbols::pair_complete(&raw).unwrap_or(raw)
    } else {
        raw
    };
    let mid = sym_mid && symbols::is_pair(&out);
    Some((out, mid))
}

/// ASCII 可打印字符 → 全角；空格 → 全角空格（U+3000）。其余字符原样保留。
/// 特例：数字后紧跟 U+FE0F U+20E3（键帽表情，如 4️⃣）时保持半角，否则表情会碎掉。
fn to_fullwidth(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() * 3);
    for (i, &c) in chars.iter().enumerate() {
        let keycap = matches!(chars.get(i + 1), Some('\u{FE0F}')) && matches!(chars.get(i + 2), Some('\u{20E3}'));
        if keycap {
            out.push(c);
            continue;
        }
        out.push(match c {
            ' ' => '\u{3000}',
            '!'..='~' => char::from_u32(c as u32 + 0xFEE0).unwrap_or(c),
            _ => c,
        });
    }
    out
}

/// 上屏前的全角转换：自定义短语正文是用户预存的模板（含 {date}/{time} 展开结果），
/// 不应被输入态的全角开关改写；普通候选仍按全角开关把 ASCII 转全角。
fn commit_text_fullwidth(text: String, full: bool, phrase_expanded: bool) -> String {
    if full && !phrase_expanded {
        to_fullwidth(&text)
    } else {
        text
    }
}

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// 追加以小写十六进制编码的文本（避免每字节 `format!` 分配；热路径响应直接写同一缓冲）。
fn push_hex(out: &mut String, s: &str) {
    let b = s.as_bytes();
    out.reserve(b.len() * 2);
    for &x in b {
        out.push(HEX_DIGITS[(x >> 4) as usize] as char);
        out.push(HEX_DIGITS[(x & 0x0f) as usize] as char);
    }
}

fn hex_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    push_hex(&mut out, s);
    out
}

/// 把 `LIST <n> <hex...>\n` 响应写入单个预分配缓冲（热路径，避免逐项临时 String）。
fn list_response(items: &[String]) -> String {
    let mut resp = String::with_capacity(24 + items.len() * 32);
    resp.push_str("LIST ");
    resp.push_str(&items.len().to_string());
    for c in items {
        resp.push(' ');
        push_hex(&mut resp, c);
    }
    resp.push('\n');
    resp
}

fn hex_decode(h: &str) -> Option<String> {
    let bytes = h.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    String::from_utf8(out).ok()
}

/// 串行化语音组合命令：VOICE 管道请求与语音会话内部的 begin/update/commit/cancel 共用
/// VOICE_WAIT 单槽位，并发投递会互相覆盖序号，所以一次只允许一条命令在途。
static VOICE_CMD_LOCK: Mutex<()> = Mutex::new(());

/// 探针在宿主 TSF 线程里创建的 message-only 窗口类名（见 zime-tsf-probe `ensure_sink_window`）。
const PROBE_SINK_CLASS: &str = "ZimeProbeSink";

/// 解析当前焦点宿主的探针隐藏窗口（语音组合通道的投递目标）。
/// 不能只信 `VOICE_SINK` 缓存：服务重启后 / 探针上报时服务还没起 / 多线程宿主切换焦点，
/// 缓存都可能是 0 或指向别的进程（之前点状态栏麦克风常报「请先在输入框里点一下」就是这个）。
/// 缓存无效时枚举 message-only 里的 `ZimeProbeSink`，取属于前台窗口进程的那个：
/// 前台窗口所在线程 > 激活集合里的线程 > 同进程任意线程；找到后写回缓存。
pub(crate) fn voice_sink() -> isize {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetForegroundWindow, GetWindowThreadProcessId, HWND_MESSAGE,
    };
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return 0;
        }
        let mut fg_pid = 0u32;
        let fg_tid = GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        if fg_pid == 0 {
            return 0;
        }
        let cached = VOICE_SINK.load(Ordering::SeqCst);
        if cached != 0 {
            let mut p = 0u32;
            GetWindowThreadProcessId(HWND(cached as *mut core::ffi::c_void), Some(&mut p));
            if p == fg_pid {
                return cached;
            }
        }
        let cls: Vec<u16> = PROBE_SINK_CLASS
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let active: Vec<(u32, u32)> = IME_THREADS.lock().map(|g| g.clone()).unwrap_or_default();
        let mut best = 0isize;
        let mut best_score = 0u8;
        let mut prev: Option<HWND> = None;
        loop {
            let h = match FindWindowExW(
                Some(HWND_MESSAGE),
                prev,
                windows::core::PCWSTR(cls.as_ptr()),
                None,
            ) {
                Ok(h) if !h.0.is_null() => h,
                _ => break,
            };
            prev = Some(h);
            let mut pid = 0u32;
            let tid = GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == fg_pid && tid != 0 {
                let score = if tid == fg_tid {
                    3
                } else if active.iter().any(|&(t, p)| t == tid && p == pid) {
                    2
                } else {
                    1
                };
                if score > best_score {
                    best_score = score;
                    best = h.0 as isize;
                }
            }
        }
        if best != 0 {
            VOICE_SINK.store(best, Ordering::SeqCst);
            log(&format!(
                "VOICE sink resolve hwnd={} pid={} tid={} score={}",
                best, fg_pid, fg_tid, best_score
            ));
        }
        best
    }
}

/// 向当前焦点宿主投递一条语音组合命令并等探针执行完（同步，最多等 3 秒）。
/// 成功返回 `OK voice <seq>`；失败返回错误码：`nosink` / `post` / `timeout` / `voice <seq>`。
pub(crate) fn voice_send_cmd(op: &str, hex: &str) -> Result<String, String> {
    let _serial = VOICE_CMD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let sink = voice_sink();
    if sink == 0 {
        return Err("nosink".into());
    }
    let seq = VOICE_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let payload = if hex.is_empty() { op.to_string() } else { format!("{} {}", op, hex) };
    if let Ok(mut g) = VOICE_WAIT.lock() {
        *g = Some(VoiceWait { seq, payload, done: false, ok: false });
    }
    let posted = unsafe {
        windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(windows::Win32::Foundation::HWND(sink as *mut core::ffi::c_void)),
            WM_ZIME_VOICE,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        )
    };
    if posted.is_err() {
        if let Ok(mut g) = VOICE_WAIT.lock() {
            *g = None;
        }
        return Err("post".into());
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(3000);
    let mut out = Err("timeout".to_string());
    if let Ok(mut g) = VOICE_WAIT.lock() {
        loop {
            let finished = match g.as_ref() {
                Some(w) if w.seq == seq && w.done => Some(w.ok),
                _ => None,
            };
            if let Some(ok) = finished {
                out = if ok { Ok(format!("OK voice {}", seq)) } else { Err(format!("voice {}", seq)) };
                break;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let waited = VOICE_CV.wait_timeout(g, deadline - now);
            g = match waited {
                Ok((ng, _)) => ng,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        *g = None;
    }
    out
}

// ---------- 语音包与云端自备接口（第 4 步） ----------

/// 配置 → 云端参数（Key 从 DPAPI 密文解密；解密失败视为未设置，不报错到界面）。
pub(crate) fn cloud_config(c: &Config) -> zime_voice::cloud::CloudConfig {
    let key = zime_voice::cloud::from_hex(&c.voice_key)
        .and_then(|b| zime_voice::cloud::dpapi_unprotect(&b).ok())
        .unwrap_or_default();
    zime_voice::cloud::CloudConfig::new(&c.voice_provider, &c.voice_base_url, &c.voice_model, &key)
}

/// 配置里是否已保存可用的 Key（不返回明文）。
fn voice_key_set(c: &Config) -> bool {
    !cloud_config(c).api_key.trim().is_empty()
}

/// 协议里的空串占位：hex 编码的空串会塌缩成空字段，用 `-` 表示空。
fn hex_or_dash(s: &str) -> String {
    if s.is_empty() { "-".to_string() } else { hex_encode(s) }
}

fn dash_or_hex(s: &str) -> Option<String> {
    if s == "-" || s.is_empty() {
        Some(String::new())
    } else {
        hex_decode(s)
    }
}

/// 语音包下载默认地址（编译期）：GitHub Releases 上的 X-ASR 语音包（公开仓库，无需凭据）。
/// 可在 config.ini 用 `vpack_url` 覆盖（例如自建镜像）。
const DEFAULT_VPACK_URL: &str =
    "https://github.com/izyw/zime/releases/download/voicepack-2026-12-30/Zime-voicepack-streaming-2026-12-30.zip";

/// 语音包所在发布目录（文件名固定）。
const VPACK_DIR_URL: &str =
    "https://github.com/izyw/zime/releases/download/voicepack-2026-12-30/";

/// 一档可下载的离线语音包（设置页「语音」卡片的数据源）。
struct VPackTier {
    key: &'static str,
    file: &'static str,
    id: &'static str,
    kind: &'static str,
    name: &'static str,
    desc: &'static str,
    bytes: u64,
}

/// 单档：X-ASR 480ms 流式（模型 2026-06-05；2.0.5 起包内附带语音运行库与 VAD 模型
/// `runtime/`，不再随主安装包分发）。自带标点与 ITN、中英混说强；
/// 100 条同基准 CER 0.64%（补尾静音后），松手定稿约 34ms。
const VPACK_TIERS: [VPackTier; 1] = [VPackTier {
    key: "xasr",
    file: "Zime-voicepack-streaming-2026-12-30.zip",
    id: "x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05",
    kind: "streaming",
    name: "X-ASR 流式高精模型",
    desc: "480ms 边说边出字 · 中英混说带标点 · 单档取代均衡与整句精修",
    bytes: 141_060_352,
}];

/// 某档语音包的下载地址（主档沿用 `vpack_url` 配置覆盖，其余指向同目录固定文件名）。
fn tier_url(t: &VPackTier) -> String {
    if t.key == "xasr" {
        vpack_download_url()
    } else {
        format!("{}{}", VPACK_DIR_URL, t.file)
    }
}

/// `VPACKTIERS`：语音包清单与下载地址。
/// → `OK vpacktiers <n> <key> <hexurl> <hexid> <hexkind> <hexname> <hexdesc> <bytes> ...`
fn vpack_tiers_line() -> String {
    let mut s = format!("OK vpacktiers {}", VPACK_TIERS.len());
    for t in &VPACK_TIERS {
        s.push_str(&format!(
            " {} {} {} {} {} {} {}",
            t.key,
            hex_or_dash(&tier_url(t)),
            t.id,
            t.kind,
            hex_or_dash(t.name),
            hex_or_dash(t.desc),
            t.bytes
        ));
    }
    s
}

/// 日志脱敏：URL 里的 `user:pass@` 替换为 `***@`。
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

/// 语音包下载地址：config.ini 的 vpack_url 优先，其次 DEFAULT_VPACK_URL。
fn vpack_download_url() -> String {
    let c = load_config();
    let u = c.vpack_url.trim();
    if !u.is_empty() {
        return u.to_string();
    }
    DEFAULT_VPACK_URL.to_string()
}

/// 语音包下载状态（`VPACK_DL` 锁内读写）。
struct VpackDl {
    /// 0 空闲 / 1 下载中 / 2 已完成并安装 / 3 失败
    stage: u8,
    /// 已下载字节
    got: u64,
    /// 提示文本：下载中非空时是阶段提示（测速/换源），收到新字节后清空让界面显示大小；
    /// 完成/失败时是结果说明
    msg: String,
    /// 任务代号：每次发起新下载 +1；旧线程发现代号变了就停手，不再写状态/不再换源
    gen: u64,
    /// 最近一次有进展（发起 / 测速完成 / 换源 / 收到字节）的毫秒时刻
    progress_ms: u64,
}
static VPACK_DL: Mutex<VpackDl> = Mutex::new(VpackDl {
    stage: 0,
    got: 0,
    msg: String::new(),
    gen: 0,
    progress_ms: 0,
});
/// 旧下载任务超过该时长没有任何进展（测速/换源/收到字节）即视为卡死，
/// 再次点下载时由新任务接管重来，而不是永远回 `ERR busy`。
const VPACK_STALE_MS: u64 = 30_000;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 当前是否允许发起新一轮语音包下载：没有任务在跑，或旧任务已超过 `VPACK_STALE_MS` 无进展。
fn vpack_can_start(stage: u8, progress_ms: u64, now: u64) -> bool {
    stage != 1 || now.saturating_sub(progress_ms) >= VPACK_STALE_MS
}

/// 语音包候选下载源：GitHub 直链 + 常用加速镜像；用户自定义地址（config 的 vpack_url
/// 指向非本项目 GitHub Release）只测它自己，不套镜像前缀。更新清单 / 更新安装包同属
/// 本项目 Release 资产，也复用这套候选源（见 `update_check_line` / `spawn_update_download`）。
fn vpack_sources(url: &str) -> Vec<String> {
    let mut v = vec![url.to_string()];
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        if rest.starts_with("izyw/zime/releases/") {
            for base in [
                "https://gh-proxy.com/",
                "https://gh-proxy.org/",
                "https://hk.gh-proxy.com/",
                "https://ghfast.top/",
                "https://ghproxy.net/",
                "https://gh.llkk.cc/",
                "https://gitproxy.click/",
                "https://ghproxy.cfd/",
            ] {
                v.push(format!("{}{}", base, url));
            }
            // kkgithub 是域名替换型镜像（不是前缀拼接）
            v.push(format!("https://kkgithub.com/{}", rest));
        }
    }
    v
}

/// 下载前给所有候选源并行测速（每个最多读 512KB / 2.5s），按实测速度从快到慢排序；
/// 测速失败的源保留在尾部兜底。`tag` 用于日志区分（VPACK / UPDATE）。返回排序后的候选源。
fn rank_sources(tag: &str, urls: &[String]) -> Vec<String> {
    const PROBE_MAX: u64 = 512 * 1024;
    const BUDGET_MS: u32 = 2500;
    let n = urls.len();
    if n <= 1 {
        return urls.to_vec();
    }
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Result<zime_voice::cloud::ProbeResult, String>)>();
    for (i, u) in urls.iter().enumerate() {
        let u = u.clone();
        let tx = tx.clone();
        std::thread::spawn(move || {
            let r = zime_voice::cloud::http_probe(&u, PROBE_MAX, BUDGET_MS);
            let _ = tx.send((i, r));
        });
    }
    drop(tx);
    let mut ok: Vec<(usize, zime_voice::cloud::ProbeResult)> = Vec::new();
    let mut bad: Vec<usize> = Vec::new();
    for (i, r) in rx.iter().take(n) {
        match r {
            Ok(p) if p.bytes > 0 => {
                log(&format!(
                    "{} probe #{} ok bytes={} ms={} first_ms={} kbps={} proxy={} url={:?}",
                    tag,
                    i,
                    p.bytes,
                    p.ms,
                    p.first_byte_ms,
                    p.bps / 1024,
                    p.used_proxy as u8,
                    redact_url(&urls[i])
                ));
                ok.push((i, p));
            }
            Ok(p) => {
                log(&format!("{} probe #{} empty ms={} url={:?}", tag, i, p.ms, redact_url(&urls[i])));
                bad.push(i);
            }
            Err(e) => {
                log(&format!("{} probe #{} fail err={:?} url={:?}", tag, i, e, redact_url(&urls[i])));
                bad.push(i);
            }
        }
    }
    ok.sort_by(|a, b| b.1.bps.cmp(&a.1.bps));
    bad.sort_unstable();
    let mut order: Vec<usize> = ok.into_iter().map(|(i, _)| i).chain(bad).collect();
    order.dedup();
    for i in 0..n {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    order.into_iter().map(|i| urls[i].clone()).collect()
}

/// 后台线程：HTTP(S) 下载 zip → 校验并安装（`import_pack`）→ 更新 VPACK_DL。
/// 下载前对候选源并行测速，从最快的源开始；单源有停滞超时（15 秒无新字节）与总时限（4 分钟），
/// 失败/超时自动换下一个源。旧任务超过 `VPACK_STALE_MS` 无进展时新任务可接管（代号递增，
/// 旧线程发现代号不匹配即自行退出，不再写状态）。
/// 返回 false 表示已有活跃下载在跑。
fn spawn_vpack_download(url: String) -> bool {
    let my_gen;
    {
        let mut g = VPACK_DL.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        if !vpack_can_start(g.stage, g.progress_ms, now) {
            return false;
        }
        if g.stage == 1 {
            log(&format!(
                "VPACK download takeover: 旧任务 {} ms 无进展，重新开始",
                now.saturating_sub(g.progress_ms)
            ));
        }
        let gen = g.gen.wrapping_add(1);
        my_gen = gen;
        // 1=下载中；msg 非空表示阶段提示（尚未开始下字节，界面显示该文案）
        *g = VpackDl {
            stage: 1,
            got: 0,
            msg: "正在测速选择最快的下载源…".to_string(),
            gen,
            progress_ms: now,
        };
    }
    std::thread::spawn(move || {
        let tail = url.split('?').next().unwrap_or("").rsplit('/').next().unwrap_or("");
        let mut fname: String = tail
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
            .collect();
        if fname.is_empty() || !fname.to_ascii_lowercase().ends_with(".zip") {
            fname = format!("voicepack-{}.zip", std::process::id());
        }
        let stem = &fname[..fname.len() - 4];
        // 下载临时目录放在 models 根之外（同级 downloads/），以免被 list_models 当成一个模型；
        // 文件名带任务代号：接管重开时新旧线程各写各的临时文件，互不干扰。
        let dir = match zime_voice::pack::models_root().parent() {
            Some(p) => p.join("downloads"),
            None => zime_voice::pack::models_root().join("downloads"),
        };
        let _ = std::fs::create_dir_all(&dir);
        let dst = dir.join(format!("{}-g{}.zip", stem, my_gen));
        log(&format!(
            "VPACK download start gen={} url={:?} dst={:?}",
            my_gen,
            redact_url(&url),
            dst
        ));
        let candidates = vpack_sources(&url);
        let ranked = rank_sources("VPACK", &candidates);
        let total = ranked.len();
        {
            let mut g = VPACK_DL.lock().unwrap_or_else(|e| e.into_inner());
            if g.gen != my_gen {
                drop(g);
                log(&format!("VPACK download cancel gen={} (测速后)", my_gen));
                return;
            }
            g.msg = "测速完成，正在连接下载源…".to_string();
            g.progress_ms = now_ms();
        }
        let mut last_err = String::from("没有可用的下载源");
        let mut installed: Option<String> = None;
        for (rank, src) in ranked.iter().enumerate() {
            {
                let mut g = VPACK_DL.lock().unwrap_or_else(|e| e.into_inner());
                if g.gen != my_gen {
                    drop(g);
                    log(&format!("VPACK download cancel gen={} rank={}", my_gen, rank));
                    let _ = std::fs::remove_file(&dst);
                    return;
                }
                let _ = std::fs::remove_file(&dst);
                g.got = 0;
                g.msg = format!(
                    "正在从下载源 {}/{} 下载（本源停滞会自动换下一个）…",
                    rank + 1,
                    total
                );
                g.progress_ms = now_ms();
            }
            log(&format!(
                "VPACK download src gen={} rank={} url={:?}",
                my_gen,
                rank,
                redact_url(src)
            ));
            let r = zime_voice::cloud::http_get_to_file_bounded(
                src,
                &dst,
                &|got, _total| {
                    if let Ok(mut g) = VPACK_DL.lock() {
                        if g.gen == my_gen {
                            g.got = got;
                            g.progress_ms = now_ms();
                            if got > 0 {
                                // 已有字节进账：清掉阶段提示，界面转为显示「已下载 X MB」
                                g.msg.clear();
                            }
                        }
                    }
                },
                15_000,
                240_000,
            );
            match r {
                Err(e) => {
                    log(&format!(
                        "VPACK download src fail gen={} rank={} err={:?}",
                        my_gen, rank, e
                    ));
                    let _ = std::fs::remove_file(&dst);
                    last_err = e;
                }
                Ok(bytes) => {
                    log(&format!(
                        "VPACK download ok gen={} rank={} bytes={} dst={:?}",
                        my_gen, rank, bytes, dst
                    ));
                    match zime_voice::pack::import_pack(&dst) {
                        Ok(m) => {
                            let name = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
                            log(&format!(
                                "VPACK download import ok id={} kind={} bytes={}",
                                m.id, m.kind, m.bytes
                            ));
                            let _ = std::fs::remove_file(&dst);
                            installed =
                                Some(format!("{}（{}，{} 字节）", name, m.kind, m.bytes));
                            break;
                        }
                        Err(e) => {
                            log(&format!(
                                "VPACK download import err gen={} rank={} {:?}",
                                my_gen, rank, e
                            ));
                            let _ = std::fs::remove_file(&dst);
                            last_err = format!("压缩包校验/安装失败：{}", e);
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&dst);
        let (code, msg) = match installed {
            Some(m) => (2u8, m),
            None => (
                3u8,
                format!("所有下载源都失败了（共 {} 个）：{}", total, last_err),
            ),
        };
        if let Ok(mut g) = VPACK_DL.lock() {
            if g.gen == my_gen {
                *g = VpackDl {
                    stage: code,
                    got: 0,
                    msg,
                    gen: my_gen,
                    progress_ms: now_ms(),
                };
            }
        }
    });
    true
}

/// `VPACKLIST`：列出模型根目录下的语音包。
/// → `OK vpack <n> id <kind> <bytes> <ok> <hasman> <active> <hexname> <hexver> <hexlic> <hexproblems> ...`
fn vpack_list_line() -> String {
    let models = zime_voice::pack::list_models();
    let (act_stream, act_refine) = voice::active_models();
    let mut s = format!("OK vpack {}", models.len());
    for m in &models {
        let active = if act_stream.as_deref() == Some(m.id.as_str()) {
            1
        } else if act_refine.as_deref() == Some(m.id.as_str()) {
            2
        } else {
            0
        };
        let probs = m.problems.join("; ");
        s.push_str(&format!(
            " {} {} {} {} {} {} {} {} {} {}",
            m.id,
            m.kind,
            m.bytes,
            m.ok() as u8,
            m.has_manifest as u8,
            active,
            hex_or_dash(&m.name),
            hex_or_dash(&m.version),
            hex_or_dash(&m.license),
            hex_or_dash(&probs)
        ));
    }
    s
}

/// `VTESTCLOUD`：用一段 0.6s 静音走一次云端转写，验证地址 / Key / 模型连通性。
/// 需 `cloud_agree=1`（未经同意不发任何网络请求）。→ `OK vtestcloud ms=<n> text=<hex>` / `ERR cloud <hex原因>`
fn vtestcloud_line() -> String {
    let c = load_config();
    if !c.cloud_agree {
        return format!("ERR cloud {}\n", hex_encode("未勾选「同意发送音频到云端」"));
    }
    let cc = cloud_config(&c);
    use zime_voice::cloud::{AsrBackend, OpenAiCompat};
    let api = match OpenAiCompat::new(&cc) {
        Ok(a) => a,
        Err(e) => return format!("ERR cloud {}\n", hex_encode(&e)),
    };
    let samples = vec![0.0f32; 16000 * 6 / 10];
    let t0 = std::time::Instant::now();
    match api.transcribe(&samples) {
        Ok(text) => {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            log(&format!("VTESTCLOUD ok ms={:.0} endpoint={} text={:?}", ms, api.endpoint(), text));
            format!("OK vtestcloud ms={:.0} text={}\n", ms, hex_or_dash(&text))
        }
        Err(e) => {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            log(&format!("VTESTCLOUD err ms={:.0} endpoint={} err={:?}", ms, api.endpoint(), e));
            format!("ERR cloud {}\n", hex_or_dash(&e))
        }
    }
}

// ---------------------------------------------------------------- 在线更新（更新清单 + 安装包）

/// 更新清单的默认地址（编译期）：GitHub Releases 最新正式版的 `manifest.txt`（公开仓库、无需凭据）。
/// 每次发版把 `manifest.txt` 与安装包作为同一 Release 的附件上传，`latest/download/` 恒指向最新一版。
/// 可在 config.ini 用 `update_url` 覆盖（例如自建镜像或旧网盘备选）。
const DEFAULT_UPDATE_URL: &str =
    "https://github.com/izyw/zime/releases/latest/download/manifest.txt";

/// 更新清单（`key=value` 文本，UTF-8，`#` 开头为注释；`notes=` 可重复多行）。
#[derive(Debug, Clone, Default, PartialEq)]
struct UpdateManifest {
    version: String,
    /// 安装包文件名（与清单同目录）
    file: String,
    /// 可选：完整下载地址（覆盖「清单同目录 + file」）
    url: String,
    sha256: String,
    size: u64,
    notes: String,
}

fn update_manifest_url() -> String {
    let u = load_config().update_url.trim().to_string();
    if u.is_empty() {
        DEFAULT_UPDATE_URL.to_string()
    } else {
        u
    }
}

fn update_dir() -> std::path::PathBuf {
    data_home().join("update")
}

fn parse_update_manifest(text: &str) -> Result<UpdateManifest, String> {
    let mut m = UpdateManifest::default();
    let mut notes: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "version" => m.version = v.trim_start_matches(['v', 'V']).to_string(),
            "file" => m.file = v.to_string(),
            "url" => m.url = v.to_string(),
            "sha256" => m.sha256 = v.to_ascii_lowercase(),
            "size" => m.size = v.parse().map_err(|_| format!("size 不是数字：{}", v))?,
            "notes" => notes.push(v.to_string()),
            _ => {}
        }
    }
    if m.version.is_empty() || !m.version.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        return Err("清单缺少合法的 version".into());
    }
    if m.sha256.len() != 64 || !m.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("清单 sha256 非法（需 64 位十六进制）".into());
    }
    if m.size == 0 {
        return Err("清单缺少 size".into());
    }
    if m.file.is_empty() && m.url.is_empty() {
        return Err("清单缺少 file / url".into());
    }
    if !m.file.is_empty() && (m.file.contains('/') || m.file.contains('\\') || m.file.contains("..")) {
        return Err("清单 file 只能是文件名".into());
    }
    if !m.url.is_empty() && !(m.url.starts_with("http://") || m.url.starts_with("https://")) {
        return Err("清单 url 必须是 http/https".into());
    }
    m.notes = notes.join("\n");
    Ok(m)
}

/// 由清单地址推出安装包下载地址：清单给了 `url=` 就用它，否则同目录 + `file`。
fn resolve_update_download_url(manifest_url: &str, m: &UpdateManifest) -> String {
    if !m.url.is_empty() {
        return m.url.clone();
    }
    let base = manifest_url.split('?').next().unwrap_or(manifest_url);
    let dir = match base.rfind('/') {
        Some(i) => &base[..i + 1],
        None => "",
    };
    format!("{}{}", dir, m.file)
}

/// 语义化版本号比较：`a` 是否比 `b` 新（按 `.` 分段数值比较，缺段按 0）。
fn version_newer(a: &str, b: &str) -> bool {
    fn parts(s: &str) -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split('-')
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.trim().parse::<u64>().unwrap_or(0))
            .collect()
    }
    let (pa, pb) = (parts(a), parts(b));
    let n = pa.len().max(pb.len()).max(3);
    for i in 0..n {
        let (x, y) = (
            pa.get(i).copied().unwrap_or(0),
            pb.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x > y;
        }
    }
    false
}

/// 更新状态：最近一次检查结果 + 后台下载进度。
struct UpdateState {
    checked: bool,
    available: bool,
    latest: String,
    size: u64,
    sha256: String,
    dl_url: String,
    dl_file: String,
    /// 下载状态：0 空闲 / 1 下载中 / 2 已下载并通过校验 / 3 失败
    code: u8,
    got: u64,
    /// 下载中非空时是阶段提示（测速/换源）；完成/失败时是结果说明
    msg: String,
    /// 任务代号：每次发起新下载 +1；旧线程发现代号变了就停手，不再写状态/不再换源
    gen: u64,
    /// 最近一次有进展（发起 / 测速完成 / 换源 / 收到字节）的毫秒时刻
    progress_ms: u64,
}

static UPDATE: Mutex<UpdateState> = Mutex::new(UpdateState {
    checked: false,
    available: false,
    latest: String::new(),
    size: 0,
    sha256: String::new(),
    dl_url: String::new(),
    dl_file: String::new(),
    code: 0,
    got: 0,
    msg: String::new(),
    gen: 0,
    progress_ms: 0,
});

/// 后台自动检查更新的唤醒通道：设置里重新打开自动检查时立刻查一次，不必等下一轮。
static UPDATE_WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// 本轮服务生命周期里是否已发现新版本（只用于日志去重）。
static UPDATE_FOUND: AtomicBool = AtomicBool::new(false);

/// 唤醒后台检查线程立刻查一次。
fn kick_update_check() {
    if let Ok(mut g) = UPDATE_WAKE.0.lock() {
        *g = true;
        UPDATE_WAKE.1.notify_all();
    }
}

/// 解析 `OK updatecheck <0|1> latest=<ver> ...` → (是否有新版本, 最新版本号)。
fn parse_updatecheck(line: &str) -> Option<(bool, String)> {
    let rest = line.trim().strip_prefix("OK updatecheck ")?;
    let mut it = rest.split_whitespace();
    let avail = match it.next()? {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    let mut latest = String::new();
    for tok in it {
        if let Some(v) = tok.strip_prefix("latest=") {
            latest = v.to_string();
        }
    }
    Some((avail, latest))
}

/// 后台自动检查更新：启动 25 秒后查一次，之后每 6 小时查一次。
/// 只拉取更新清单（不上传本机任何信息），发现新版本只在状态栏图标上点一个红点，不自动下载。
fn spawn_update_watcher() {
    let _ = std::thread::Builder::new()
        .name("zime-update-check".into())
        .spawn(|| {
            let mut first = true;
            loop {
                let wait = if first {
                    std::time::Duration::from_secs(25)
                } else {
                    std::time::Duration::from_secs(6 * 3600)
                };
                first = false;
                if let Ok(g) = UPDATE_WAKE.0.lock() {
                    let (mut g, _) = UPDATE_WAKE
                        .1
                        .wait_timeout(g, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    let _ = std::mem::replace(&mut *g, false);
                }
                if !load_config().update_auto {
                    continue;
                }
                let line = update_check_line();
                match parse_updatecheck(&line) {
                    Some((true, latest)) => {
                        if !UPDATE_FOUND.swap(true, Ordering::SeqCst) {
                            log(&format!("UPDATE available latest={}", latest));
                        }
                        bar::set_update_notice(true);
                    }
                    Some((false, _)) => {
                        if UPDATE_FOUND.swap(false, Ordering::SeqCst) {
                            bar::set_update_notice(false);
                        }
                    }
                    None => {
                        log(&format!("UPDATE auto check failed: {}", line.trim()));
                    }
                }
            }
        });
}

/// `UPDATECHECK`：拉取更新清单，与当前版本 `zime_reg::VERSION` 比较。
/// → `OK updatecheck <0|1 有无新版本> latest=<ver> size=<n> sha256=<hex> notes=<hex>` / `ERR updatecheck <hex原因>`
fn update_check_line() -> String {
    let url = update_manifest_url();
    log(&format!("UPDATE check start url={:?}", redact_url(&url)));
    // 更新清单与安装包同在 GitHub Release：复用下载侧的多源候选（直链 + 加速镜像 + kkgithub）。
    // 与下载不同，这里不需要先测速排序：清单只有 1KB 左右，直接并发向所有源请求，谁先返回
    // 「能解析成合法清单」的内容就用谁，其余源立即不再等待——直连 github.com 不通时照样能在
    // 数秒内检查到新版本；单源每次尝试 4 秒超时、总等待上限 9 秒，不会长时间卡在「正在检查」。
    let sources = vpack_sources(&url);
    log(&format!("UPDATE check sources={}", sources.len()));
    let got = zime_voice::cloud::http_get_text_first(
        &sources,
        1024 * 1024,
        |t: &str| parse_update_manifest(t).map(|_| ()),
        4_000,
        9_000,
    );
    let (text, src_idx) = match got {
        Ok(v) => v,
        Err(e) => {
            log(&format!("UPDATE check fetch err {:?}", e));
            return format!("ERR updatecheck {}\n", hex_or_dash(&e));
        }
    };
    let m = match parse_update_manifest(&text) {
        Ok(m) => m,
        Err(e) => {
            let msg = format!("更新清单内容非法：{}", e);
            log(&format!(
                "UPDATE check parse err src={} url={:?} err={:?}",
                src_idx,
                redact_url(&sources[src_idx]),
                e
            ));
            return format!("ERR updatecheck {}\n", hex_or_dash(&msg));
        }
    };
    log(&format!(
        "UPDATE check src ok src={} url={:?}",
        src_idx,
        redact_url(&sources[src_idx])
    ));
    let cur = zime_reg::VERSION;
    let avail = version_newer(&m.version, cur);
    let dl_url = resolve_update_download_url(&url, &m);
    let file = if !m.file.is_empty() {
        m.file.clone()
    } else {
        dl_url
            .split('?')
            .next()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("Zime-update-setup.exe")
            .to_string()
    };
    let file: String = file
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    log(&format!(
        "UPDATE check ok latest={} current={} available={} size={}",
        m.version, cur, avail as u8, m.size
    ));
    if let Ok(mut g) = UPDATE.lock() {
        // 下载进行中不覆盖状态，避免把进度清零
        if g.code != 1 {
            let gen = g.gen;
            let progress_ms = g.progress_ms;
            *g = UpdateState {
                checked: true,
                available: avail,
                latest: m.version.clone(),
                size: m.size,
                sha256: m.sha256.clone(),
                dl_url,
                dl_file: file,
                code: 0,
                got: 0,
                msg: String::new(),
                gen,
                progress_ms,
            };
        }
    }
    format!(
        "OK updatecheck {} latest={} size={} sha256={} notes={}\n",
        avail as u8,
        m.version,
        m.size,
        m.sha256,
        hex_or_dash(&m.notes)
    )
}

/// `UPDATESTATUS`：`OK updatestatus <状态> <已下载字节> <总大小> <0|1 有更新> <latest|-> <hex 提示>`。
fn update_status_line() -> String {
    let g = UPDATE.lock().unwrap_or_else(|e| e.into_inner());
    format!(
        "OK updatestatus {} {} {} {} {} {}\n",
        g.code,
        g.got,
        g.size,
        g.available as u8,
        if g.latest.is_empty() { "-" } else { g.latest.as_str() },
        hex_or_dash(&g.msg)
    )
}

/// 后台线程下载更新安装包：候选源（GitHub 直链 + 加速镜像）并行测速后从最快源开始，
/// 单源停滞（15 秒无新字节）或失败自动换下一个源；校验大小与 SHA-256 通过后把临时文件
/// 改名为正式安装包并置状态为 2。旧任务超过 `VPACK_STALE_MS` 无进展时新任务可接管
/// （代号递增，旧线程发现代号不匹配即停手）。
fn spawn_update_download() -> Result<(), String> {
    let (url, file, want_sha, want_size, my_gen) = {
        let mut g = UPDATE.lock().unwrap_or_else(|e| e.into_inner());
        if !g.checked {
            return Err("还没检查更新，请先点「检查更新」".into());
        }
        if !g.available {
            return Err("当前已是最新版本".into());
        }
        let now = now_ms();
        if g.code == 1 && now.saturating_sub(g.progress_ms) < VPACK_STALE_MS {
            return Err("更新包正在下载中".into());
        }
        if g.code == 1 {
            log(&format!(
                "UPDATE download takeover: 旧任务 {} ms 无进展，重新开始",
                now.saturating_sub(g.progress_ms)
            ));
        }
        let gen = g.gen.wrapping_add(1);
        g.code = 1;
        g.got = 0;
        g.msg = "正在测速选择最快的下载源…".to_string();
        g.gen = gen;
        g.progress_ms = now;
        (g.dl_url.clone(), g.dl_file.clone(), g.sha256.clone(), g.size, gen)
    };
    std::thread::spawn(move || {
        let dir = update_dir();
        let _ = std::fs::create_dir_all(&dir);
        let final_path = dir.join(&file);
        // 临时文件名带任务代号：接管重开时新旧线程各写各的，互不干扰
        let tmp = dir.join(format!("{}-g{}.part", file, my_gen));
        let _ = std::fs::remove_file(&tmp);
        log(&format!(
            "UPDATE download start gen={} url={:?} tmp={:?}",
            my_gen,
            redact_url(&url),
            tmp
        ));
        let candidates = vpack_sources(&url);
        let ranked = rank_sources("UPDATE", &candidates);
        let total = ranked.len();
        {
            let mut g = UPDATE.lock().unwrap_or_else(|e| e.into_inner());
            if g.gen != my_gen {
                drop(g);
                log(&format!("UPDATE download cancel gen={} (测速后)", my_gen));
                return;
            }
            g.msg = "测速完成，正在连接下载源…".to_string();
            g.progress_ms = now_ms();
        }
        let mut last_err = String::from("没有可用的下载源");
        let mut done: Option<(u64, String)> = None;
        for (rank, src) in ranked.iter().enumerate() {
            {
                let mut g = UPDATE.lock().unwrap_or_else(|e| e.into_inner());
                if g.gen != my_gen {
                    drop(g);
                    log(&format!("UPDATE download cancel gen={} rank={}", my_gen, rank));
                    let _ = std::fs::remove_file(&tmp);
                    return;
                }
                let _ = std::fs::remove_file(&tmp);
                g.got = 0;
                g.msg = format!(
                    "正在从下载源 {}/{} 下载（本源停滞会自动换下一个）…",
                    rank + 1,
                    total
                );
                g.progress_ms = now_ms();
            }
            log(&format!(
                "UPDATE download src gen={} rank={} url={:?}",
                my_gen,
                rank,
                redact_url(src)
            ));
            let r = zime_voice::cloud::http_get_to_file_bounded(
                src,
                &tmp,
                &|got, _total| {
                    if let Ok(mut g) = UPDATE.lock() {
                        if g.gen == my_gen {
                            g.got = got;
                            g.progress_ms = now_ms();
                            if got > 0 {
                                // 已有字节进账：清掉阶段提示，界面转为显示「已下载 X MB」
                                g.msg.clear();
                            }
                        }
                    }
                },
                15_000,
                240_000,
            );
            // 被新任务接管后不再继续换源，删掉自己的临时文件退出
            let canceled = {
                let g = UPDATE.lock().unwrap_or_else(|e| e.into_inner());
                g.gen != my_gen
            };
            if canceled {
                let _ = std::fs::remove_file(&tmp);
                log(&format!("UPDATE download cancel gen={} rank={}", my_gen, rank));
                return;
            }
            match r {
                Err(e) => {
                    log(&format!(
                        "UPDATE download src fail gen={} rank={} err={:?}",
                        my_gen, rank, e
                    ));
                    let _ = std::fs::remove_file(&tmp);
                    last_err = e;
                }
                Ok(bytes) => {
                    log(&format!(
                        "UPDATE download ok gen={} rank={} bytes={} tmp={:?}",
                        my_gen, rank, bytes, tmp
                    ));
                    if bytes != want_size {
                        let _ = std::fs::remove_file(&tmp);
                        last_err = format!(
                            "大小不符：清单写 {} 字节，实际下载 {} 字节",
                            want_size, bytes
                        );
                        continue;
                    }
                    match zime_voice::pack::sha256_file(&tmp) {
                        Ok(h) if h.eq_ignore_ascii_case(&want_sha) => {
                            let _ = std::fs::remove_file(&final_path);
                            if let Err(e) = std::fs::rename(&tmp, &final_path) {
                                let _ = std::fs::remove_file(&tmp);
                                last_err = format!("保存安装包失败：{}", e);
                                continue;
                            }
                            done = Some((
                                bytes,
                                format!(
                                    "已下载并通过 SHA-256 校验（{:.1} MB）",
                                    bytes as f64 / 1048576.0
                                ),
                            ));
                            break;
                        }
                        Ok(h) => {
                            let _ = std::fs::remove_file(&tmp);
                            last_err = format!(
                                "SHA-256 校验失败：期望 {}…，实际 {}…",
                                &want_sha[..16.min(want_sha.len())],
                                &h[..16.min(h.len())]
                            );
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&tmp);
                            last_err = format!("计算 SHA-256 失败：{}", e);
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&tmp);
        let (code, msg) = match done {
            Some((_bytes, m)) => (2u8, m),
            None => (
                3u8,
                format!("所有下载源都失败了（共 {} 个）：{}", total, last_err),
            ),
        };
        log(&format!("UPDATE download code={} msg={:?}", code, msg));
        if let Ok(mut g) = UPDATE.lock() {
            if g.gen == my_gen {
                g.code = code;
                g.got = 0;
                g.msg = msg;
                g.progress_ms = now_ms();
            } else {
                log(&format!("UPDATE download cancel gen={} (收尾)", my_gen));
            }
        }
    });
    Ok(())
}

/// `UPDATEINSTALL`：再次核对 SHA-256 后以管理员权限启动 `setup.exe /S /UPDATE`
/// （静默覆盖安装；安装器结束后自动重新拉起新版后台服务）。
fn update_install_line() -> String {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let (code, file, sha, ver) = {
        let g = UPDATE.lock().unwrap_or_else(|e| e.into_inner());
        (g.code, g.dl_file.clone(), g.sha256.clone(), g.latest.clone())
    };
    if code != 2 {
        return format!("ERR updateinstall {}\n", hex_or_dash("更新包尚未下载完成或未通过校验"));
    }
    let path = update_dir().join(&file);
    if !path.is_file() {
        return format!("ERR updateinstall {}\n", hex_or_dash("更新安装包不存在，请重新下载"));
    }
    match zime_voice::pack::sha256_file(&path) {
        Ok(h) if h.eq_ignore_ascii_case(&sha) => {}
        _ => return format!("ERR updateinstall {}\n", hex_or_dash("更新安装包校验失败，请重新下载")),
    }
    let f = wide0(&path.to_string_lossy());
    let verb = wide0("runas");
    let args = wide0("/S /UPDATE");
    let rc = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(f.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if rc.0 as usize > 32 {
        log(&format!("UPDATE install launched ver={} file={:?}", ver, path));
        format!("OK updateinstall started {}\n", ver)
    } else {
        log(&format!("UPDATE install launch failed rc={}", rc.0 as usize));
        format!(
            "ERR updateinstall {}\n",
            hex_or_dash("无法启动更新安装程序（管理员授权被取消，或安装包无法执行）")
        )
    }
}

/// 线程是否还活着：SYNCHRONIZE 打开后等 0 毫秒，超时说明未退出。
fn thread_alive(tid: u32) -> bool {
    unsafe {
        match OpenThread(windows::Win32::System::Threading::THREAD_ACCESS_RIGHTS(0x0010_0000), false, tid) {
            Ok(h) => {
                let alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
                let _ = CloseHandle(h);
                alive
            }
            Err(_) => false,
        }
    }
}

/// 记录「前台进程是否在用 Zime」，返回状态栏当前是否可见（`OK imeactive <0|1>` 用）。
/// 激活态 false→true（切到 Zime 宿主窗口）显示状态栏并重置计时；true→false 不立即收起状态栏
/// （仍按等待时长到点隐藏；切走输入法由 `IMEACTIVE off` → `bar::hide_soon` 处理）。
/// 前台是我们自己的窗口（状态栏、候选窗、右键菜单、关于框）时不动状态。
fn ime_sync_bar() -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if !h.0.is_null() {
            let mut pid = 0u32;
            let tid = GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == GetCurrentProcessId() {
                return bar::is_ime_active();
            }
            let active = {
                let mut g = match IME_THREADS.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                g.retain(|&(t, _)| t == tid || thread_alive(t));
                g.iter().any(|&(_, p)| p == pid)
            };
            return bar::set_ime_active(active);
        }
    }
    bar::set_ime_active(false)
}

/// 前台窗口变化监视：刷新前台进程的 Zime 激活态记录、清理已退出的宿主线程，并监测鼠标左键按下。
/// - 切到别的应用：激活态只做记录，状态栏不立即收起（仍按等待时长到点隐藏）；
/// - 切到 Zime 宿主：激活态 false→true，显示状态栏并重置计时；
/// - 鼠标左键按下且前台是 Zime 宿主（点击输入处、光标进入输入框）：算一次输入活动——
///   TSF 的 OnSetFocus(doc) 只在文档焦点真正切换时上报，同一输入框内移动光标不会触发它，
///   所以用左键按下沿补齐「点击输入处即显示状态栏」。
fn ime_watcher() {
    let mut last = u32::MAX;
    let mut tick = 0u32;
    let mut lbtn_down = false;
    let me = unsafe { GetCurrentProcessId() };
    loop {
        if SHUTDOWN.load(Ordering::SeqCst) {
            return;
        }
        let h = unsafe { GetForegroundWindow() };
        let mut fg_pid = 0u32;
        let tid = if h.0.is_null() {
            0
        } else {
            unsafe { GetWindowThreadProcessId(h, Some(&mut fg_pid)) }
        };
        // 鼠标左键按下沿（25ms 轮询，普通点击的按下时长足够被捕捉）
        let down = unsafe { (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0 };
        if down && !lbtn_down && !h.0.is_null() && fg_pid != 0 && fg_pid != me {
            let host = match IME_THREADS.lock() {
                Ok(mut g) => {
                    g.retain(|&(t, _)| t == tid || thread_alive(t));
                    g.iter().any(|&(_, p)| p == fg_pid)
                }
                Err(p) => {
                    let mut g = p.into_inner();
                    g.retain(|&(t, _)| t == tid || thread_alive(t));
                    g.iter().any(|&(_, p)| p == fg_pid)
                }
            };
            if host {
                bar::note_input();
            }
        }
        lbtn_down = down;
        tick += 1;
        if tid != last || tick % 40 == 0 {
            last = tid;
            ime_sync_bar();
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// 处理一条请求，返回响应文本（含换行）。`SHUTDOWN` 额外要求退出主循环。
fn handle_line(line: &str) -> (String, bool) {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut it = line.split_whitespace();
    let cmd = it.next().unwrap_or("");
    match cmd {
        "HELLO" => match it.next().unwrap_or("").parse::<u32>() {
            Ok(v) if v == PROTO_VERSION => {
                (format!("OK {} zime-server-{}\n", PROTO_VERSION, zime_reg::display_version()), false)
            }
            _ => (format!("ERR version expect {}\n", PROTO_VERSION), false),
        },
        "PING" => {
            let t = std::time::Instant::now();
            let r = ("PONG\n".to_string(), false);
            prof_add(22, t);
            r
        }
        // HOTCHECK <hex|->：只读探测组合键占用情况（0 空闲 / 1 外部占用 / 2 本服务占用 / 3 非法）
        "HOTCHECK" => match dash_or_hex(it.next().unwrap_or("")) {
            Some(spec) => (format!("OK hotcheck {}\n", hotkey::probe(&spec)), false),
            None => ("ERR badarg\n".to_string(), false),
        },
        // STATUS：探针查询当前输入状态（中/英、全/半角、中英标点、简/繁）
        "STATUS" => {
            let st = status_now();
            (
                format!(
                    "STAT ascii={} full={} punct={} trad={}\n",
                    st.ascii as u8, st.full as u8, st.punct as u8, st.trad as u8
                ),
                false,
            )
        }
        // CMENU <候选下标> <操作>：宿主线程探针弹出的右键菜单返回的选择结果
        // （操作：1 置顶/取消置顶切换，2 加入自定义词库，3 删除出自定义词库，
        //  4 降低该词权重/不再提示，5 删除这条自造词）
        // → 执行操作并刷新候选窗 → OK cmenu <1 已执行|0 未执行>
        "CMENU" => {
            let idx: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
            let op: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut done = false;
            if let Some(word) = window::item_at(idx) {
                match op {
                    1 => {
                        menu_toggle_pin(&word);
                        done = true;
                    }
                    2 | 3 => {
                        menu_toggle_custom(&word);
                        done = true;
                    }
                    // 4 = 降低该词权重 / 不再提示；5 = 删除这条自造词
                    4 => {
                        menu_down(&word);
                        done = true;
                    }
                    5 => {
                        menu_delete_learned(&word);
                        done = true;
                    }
                    _ => {}
                }
                if done {
                    menu_refresh();
                }
            }
            log(&format!("CMENU idx={} op={} done={}", idx, op, done as u8));
            (format!("OK cmenu {}\n", done as u8), false)
        }
        // CFGEXPORT <hex 绝对路径>：导出配置 → OK cfgexport <字节数> / ERR cfgexport
        // CFGIMPORT <hex 绝对路径>：导入配置（自动备份 config.ini.bak）→ OK cfgimport <配置项数> / ERR cfgimport
        "CFGEXPORT" => {
            let Some(path) = it.next().and_then(hex_decode) else {
                return ("ERR cfgexport\n".to_string(), false);
            };
            match cfg_export(&path) {
                Some(n) => (format!("OK cfgexport {}\n", n), false),
                None => ("ERR cfgexport\n".to_string(), false),
            }
        }
        "CFGIMPORT" => {
            let Some(path) = it.next().and_then(hex_decode) else {
                return ("ERR cfgimport\n".to_string(), false);
            };
            match cfg_import(&path) {
                Some(n) => (format!("OK cfgimport {}\n", n), false),
                None => ("ERR cfgimport\n".to_string(), false),
            }
        }
        // ZPHRASE：自定义短语管理（设置「词库」页与测试用，V1.4.9 T6）
        //   ZPHRASE LIST [<hex 过滤词>]           → OK zphrase <n> <hex(code\tphrase)...>
        //   ZPHRASE ADD  <hex code> <hex phrase>  → OK zphraseadd <1 新增|0 已存在> / ERR zphrase
        //   ZPHRASE DEL  <hex phrase> [<hex code|->] → OK zphrasedel <n>
        "ZPHRASE" => {
            let sub = it.next().unwrap_or("");
            match sub {
                "LIST" => {
                    let filter = match it.next() {
                        Some(h) => match hex_decode(h) {
                            Some(v) => v,
                            None => return ("ERR badarg\n".to_string(), false),
                        },
                        None => String::new(),
                    };
                    let f_low = filter.to_lowercase();
                    let hit = |c: &str, p: &str| {
                        filter.is_empty()
                            || c.to_lowercase().contains(&f_low)
                            || p.to_lowercase().contains(&f_low)
                    };
                    let rows: Vec<String> = phrases_list()
                        .iter()
                        .filter(|(c, p)| hit(c, p))
                        .map(|(c, p)| hex_encode(&format!("{}\t{}", c, p)))
                        .collect();
                    let mut out = format!("OK zphrase {}", rows.len());
                    for r in rows {
                        out.push(' ');
                        out.push_str(&r);
                    }
                    out.push('\n');
                    (out, false)
                }
                "ADD" => {
                    let Some(code) = it.next().and_then(hex_decode) else {
                        return ("ERR badarg\n".to_string(), false);
                    };
                    let Some(phrase) = it.next().and_then(hex_decode) else {
                        return ("ERR badarg\n".to_string(), false);
                    };
                    match phrase_add(&code, &phrase) {
                        Some(added) => (format!("OK zphraseadd {}\n", added as u8), false),
                        None => ("ERR zphrase\n".to_string(), false),
                    }
                }
                "DEL" => {
                    let Some(phrase) = it.next().and_then(hex_decode) else {
                        return ("ERR badarg\n".to_string(), false);
                    };
                    let code = match it.next() {
                        Some("-") | None => None,
                        Some(h) => match hex_decode(h) {
                            Some(v) => Some(v),
                            None => return ("ERR badarg\n".to_string(), false),
                        },
                    };
                    let n = phrase_del(&phrase, code.as_deref());
                    (format!("OK zphrasedel {}\n", n), false)
                }
                _ => ("ERR badarg\n".to_string(), false),
            }
        }
        // ZFREQ：自造词 / 词频 / 降权管理（设置「词库」页与测试用）
        //   ZFREQ LIST [<hex 过滤词>]        → OK zfreq <n> <hex 行...>（行=sp\tword\tcount\tsource\tts）
        //   ZFREQ DEL  <hex 词> [<hex 拼写|->] → OK zfreqdel <n>
        //   ZFREQ DOWN <hex 词> [<hex 拼写|->] → OK zfreqdown <0|1>
        //   ZFREQ CLEAR <freq|learned|pinned|custom|phrase|suppressed|all> → OK zfreqclear <n>
        //   ZFREQ DECAY                      → OK zfreqdecay <n>（词频一次性减半，归零丢弃）
        "ZFREQ" => {
            let sub = it.next().unwrap_or("");
            match sub {
                "LIST" => {
                    let filter = match it.next() {
                        Some(h) => match hex_decode(h) {
                            Some(v) => v,
                            None => return ("ERR badarg\n".to_string(), false),
                        },
                        None => String::new(),
                    };
                    (zfreq_list(&filter), false)
                }
                "DEL" | "DOWN" => {
                    let Some(word) = it.next().and_then(hex_decode) else {
                        return ("ERR badarg\n".to_string(), false);
                    };
                    let spelling = match it.next() {
                        Some("-") | None => None,
                        Some(h) => match hex_decode(h) {
                            Some(v) => Some(v),
                            None => return ("ERR badarg\n".to_string(), false),
                        },
                    };
                    if sub == "DEL" {
                        let n = zfreq_del(&word, spelling.as_deref());
                        (format!("OK zfreqdel {}\n", n), false)
                    } else {
                        let added = zfreq_down(&word, spelling.as_deref());
                        (format!("OK zfreqdown {}\n", added as u8), false)
                    }
                }
                "CLEAR" => {
                    let kind = it.next().unwrap_or("");
                    match zfreq_clear(kind) {
                        Some(n) => (format!("OK zfreqclear {} {}\n", kind, n), false),
                        None => ("ERR badarg\n".to_string(), false),
                    }
                }
                "DECAY" => (format!("OK zfreqdecay {}\n", zfreq_decay()), false),
                _ => ("ERR badarg\n".to_string(), false),
            }
        }
        // CAND <hex拼写> <x> <y> <sink句柄> [<预编辑串中心x>]：算候选并弹出候选窗 → LIST <n> <hex1> ...
        "CAND" => {
            let t_all = std::time::Instant::now();
            let hex = it.next().unwrap_or("");
            let raw_x: i32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let raw_y: i32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let sink: isize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            // 可选尾部：`<预编辑串中心x>` 和/或 `P <hex词> <hex拼音> ...`（词/拼音成对）
            let rest: Vec<&str> = it.collect();
            let mut raw_cx: Option<i32> = None;
            let mut pred_words: Vec<(String, String)> = Vec::new();
            let mut ctx_text = String::new();
            let mut scene_words: Vec<String> = Vec::new();
            let mut preedit_cur: Option<usize> = None;
            let mut k = 0usize;
            if let Some(tok) = rest.get(k) {
                if *tok != "P" && *tok != "C" && *tok != "S" && *tok != "U" {
                    raw_cx = tok.parse().ok();
                    k += 1;
                }
            }
            let mut j = k;
            while j < rest.len() {
                match rest[j] {
                    "P" => {
                        j += 1;
                        while j + 1 < rest.len() && rest[j] != "C" {
                            let Some(w) = rest.get(j).and_then(|h| hex_decode(h)) else { j += 2; continue; };
                            let Some(py) = rest.get(j + 1).and_then(|h| hex_decode(h)) else { j += 2; continue; };
                            if !w.is_empty() && !py.is_empty() {
                                pred_words.push((w, py));
                            }
                            j += 2;
                        }
                    }
                    "C" => {
                        if let Some(ctx) = rest.get(j + 1).and_then(|h| hex_decode(h)) {
                            ctx_text = ctx;
                        }
                        j += 2;
                    }
                    "S" => {
                        j += 1;
                        while j < rest.len() && rest[j] != "P" && rest[j] != "C" && rest[j] != "S" && rest[j] != "U" {
                            if let Some(w) = hex_decode(rest[j]) {
                                if !w.is_empty() { scene_words.push(w); }
                            }
                            j += 1;
                        }
                    }
                    "U" => {
                        if let Some(v) = rest.get(j + 1).and_then(|x| x.parse::<usize>().ok()) {
                            preedit_cur = Some(v);
                        }
                        j += 2;
                    }
                    _ => j += 1,
                }
            }
            if sink != 0 {
                LAST_SINK.store(sink, Ordering::SeqCst);
            }
            let pred_n = pred_words.len();
            if let Ok(mut g) = CTX_PRED.lock() {
                *g = pred_words;
            }
            if let Ok(mut g) = CTX_TEXT.lock() {
                *g = ctx_text;
            }
            if let Ok(mut g) = SCENE_WORDS.lock() {
                *g = scene_words;
            }
            match hex_decode(hex) {
                Some(spelling) => {
                    prof_add(1, t_all);
                    window::set_preedit_cursor(preedit_cur.unwrap_or(spelling.len()));
                    let t_eng = std::time::Instant::now();
                    let (list, src, page, is_last) = engine_candidates(&spelling);
                    prof_add(2, t_eng);
                    let t_log = std::time::Instant::now();
                    log(&format!(
                        "CAND {:?} src={} n={} page={} last={} first={:?} pred={}",
                        spelling,
                        src,
                        list.len(),
                        page,
                        is_last,
                        list.first().map(|s| s.as_str()).unwrap_or(""),
                        pred_n
                    ));
                    log_candidates(|| format!("CANDFULL {:?} {:?}", spelling, list));
                    prof_add(3, t_log);
                    let (x, y) = sane_cand_pos(raw_x, raw_y);
                    // 预编辑串中心仅在与锚点同一组有效坐标时采信（单行形态对齐首选项用）
                    let py_cx = raw_cx.filter(|c| (x, y) == (raw_x, raw_y) && pos_sane(*c, raw_y));
                    let sp = menu_spelling();
                    let t_resp = std::time::Instant::now();
                    let resp = list_response(list.as_slice());
                    prof_add(4, t_resp);
                    let t_win = std::time::Instant::now();
                    window::show(sp, list, x, y, py_cx, page, is_last, sink);
                    prof_add(5, t_win);
                    let t_bar = std::time::Instant::now();
                    bar_set(cached_status());
                    bar::note_input();
                    prof_add(6, t_bar);
                    prof_add(0, t_all);
                    (resp, false)
                }
                None => ("ERR badarg\n".to_string(), false),
            }
        }
        // FLIP <+1|-1>：翻页并更新候选窗 → LIST <n> <hex1> ...
        "FLIP" => {
            let t_all = std::time::Instant::now();
            let dir = it.next().unwrap_or("1");
            let forward = !dir.starts_with('-');
            let sp = LAST_SPELLING.lock().map(|g| g.clone()).unwrap_or_else(|_| empty_shared());
            match flip_page(&sp, forward) {
                Some(r) => {
                    log(&format!(
                        "FLIP {} page={} last={} n={} first={:?}",
                        dir,
                        r.page,
                        r.is_last,
                        r.items.len(),
                        r.items.first().map(|s| s.as_str()).unwrap_or("")
                    ));
                    log_candidates(|| format!("FLIPFULL {} {:?}", dir, r.items));
                    window::update_items(sp, Arc::clone(&r.items), r.page, r.is_last);
                    bar::note_input();
                    let resp = list_response(r.items.as_slice());
                    prof_add(21, t_all);
                    (resp, false)
                }
                None => ("OK\n".to_string(), false),
            }
        }
        // CURITEMS：诊断用——返回候选窗当前显示的一页候选（不重算、不改状态）
        // → LIST <n> <hex1> ...
        "CURITEMS" => {
            let items = window::items();
            let resp = list_response(&items);
            (resp, false)
        }
        // HIDE：只收候选窗并清空组合痕迹；不隐藏状态栏（状态栏显隐由输入活动 + 自动隐藏计时驱动）
        "HIDE" => {
            with_engine(|r| r.clear());
            if let Ok(mut g) = CTX_PRED.lock() {
                g.clear();
            }
            if let Ok(mut g) = CTX_TEXT.lock() {
                g.clear();
            }
            if let Ok(mut g) = SCENE_WORDS.lock() {
                g.clear();
            }
            window::hide();
            if let Ok(mut g) = LONG_STATE.lock() {
                *g = None;
            }
            if let Ok(mut g) = SHOW_SEEN.lock() {
                *g = (empty_shared(), empty_seen());
            }
            if let Ok(mut g) = OVERFLOW.lock() {
                *g = None;
            }
            if let Ok(mut g) = VPAGE.lock() {
                *g = (empty_shared(), 0);
            }
            if let Ok(mut g) = V_PANEL.lock() {
                *g = 0;
            }
            if let Ok(mut g) = V_SYM.lock() {
                *g = (String::new(), 0);
            }
            // 组合结束（提交/取消/失活）：清掉「当前正在组合」的痕迹，避免 Shift 误判
            if let Ok(mut g) = LAST_RAW.lock() {
                *g = empty_shared();
            }
            if let Ok(mut g) = LAST_SPELLING.lock() {
                *g = empty_shared();
            }
            if let Ok(mut g) = LAST_EFF.lock() {
                *g = (empty_shared(), empty_shared());
            }
            ("OK\n".to_string(), false)
        }
        // SEL <idx>：探针用 ←/→/Tab 切换当前页的选中项（只改高亮、不重排候选窗）→ OK
        "SEL" => {
            let idx: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            window::set_selected(idx);
            bar::note_input();
            ("OK\n".to_string(), false)
        }
        // SINK <hwnd>：探针激活/获焦时上报隐藏窗口句柄（语音组合通道的投递目标）→ OK sink <hwnd>
        "SINK" => {
            let h: isize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            VOICE_SINK.store(h, Ordering::SeqCst);
            (format!("OK sink {}\n", h), false)
        }
        // IMEACTIVE <0|1> <pid> <tid> [act|doc|foc|off]：探针上报 Zime 在某宿主进程/线程的激活态
        // （Activate=1/act、文档焦点变化=1/doc、OnSetFocus=1/foc、Deactivate=0/off；旧探针不带事件类型）
        // → 更新激活宿主集合并记录前台进程是否在用 Zime；激活时状态栏出现并重置计时（点击输入框光标闪烁即出现），
        //   激活时状态栏出现并重置计时（点击输入框光标闪烁即出现），切走输入法 / 离开宿主时不立即收起
        //   （仍按等待时长到点隐藏；真正切到别的输入法由 off → bar::hide_soon 200ms 后收起）；
        //   重新激活时把会话态「英」归零
        // → OK imeactive <0|1 状态栏当前是否可见>
        "IMEACTIVE" => {
            let on = it.next().unwrap_or("1") != "0";
            let pid: u32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let tid: u32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let ev = it.next().unwrap_or("").to_string();
            let fg_pid = unsafe {
                let h = GetForegroundWindow();
                if h.0.is_null() {
                    0
                } else {
                    let mut p = 0u32;
                    GetWindowThreadProcessId(h, Some(&mut p));
                    p
                }
            };
            let pid = if pid != 0 { pid } else { fg_pid };
            let mut reentered = false;
            if let Ok(mut g) = IME_THREADS.lock() {
                if on {
                    if !g.iter().any(|&(t, _)| t == tid) {
                        g.push((tid, pid));
                        reentered = true;
                    }
                } else {
                    g.retain(|&(t, _)| t != tid);
                }
            }
            // 切回 Zime：Activate 事件（真正从别的输入法 / 停用状态重新激活），或该线程此前不在激活集合里。
            // 「中/英」是引擎会话态、不落盘；用户停在英文时切走再切回来，这里把 ascii_mode 归零并刷新状态栏，
            // 避免切回后仍显示「英」、打不出中文。单纯窗口内焦点移动（foc 且线程已在集合里）不重置。
            if on && (ev == "act" || reentered) {
                let ok = with_engine(|r| r.set_option(OPTIONS[0], false)).is_some();
                if ok {
                    let st = status_now();
                    bar_set(st);
                    log(&format!(
                        "IMEACTIVE reset ascii_mode=0 ev={} ascii={}",
                        ev,
                        st.ascii as u8
                    ));
                }
            }
            // 上报的宿主是不是当前前台窗口：后台应用（浏览器窗口失活、桌面壳的焦点刷新等）
            // 的激活 / 失活上报不能动前台的状态栏显隐与计时。
            let fg_now_pid = unsafe {
                let h = GetForegroundWindow();
                if h.0.is_null() {
                    0
                } else {
                    let mut p = 0u32;
                    GetWindowThreadProcessId(h, Some(&mut p));
                    p
                }
            };
            let from_fg = pid == fg_now_pid;
            let vis = ime_sync_bar();
            if !on && (ev == "off" || ev.is_empty()) {
                // 切到别的输入法（探针 Deactivate，且失活的就是前台宿主）：稍后收起状态栏；
                // 短延迟内若又收到输入活动会撤销，避免「失活 → 立刻重新聚焦」的瞬间抖动让状态栏闪退。
                if from_fg {
                    bar::hide_soon();
                }
            } else if on && bar::is_ime_active() && from_fg {
                // 光标进入输入处（应用获焦 OnSetFocus / 文档焦点变化 / 切回 Zime）即算输入活动：
                // 确认前台正在用 Zime 时立即显示状态栏并重置自动隐藏计时——只点击输入框、光标闪烁也出现。
                bar::note_input();
            }
            log(&format!(
                "IMEACTIVE on={} pid={} tid={} ev={} visible={} set={:?}",
                on as u8,
                pid,
                tid,
                ev,
                vis as u8,
                IME_THREADS.lock().map(|g| g.clone()).unwrap_or_default()
            ));
            (format!("OK imeactive {}\n", vis as u8), false)
        }
        // VOICE <op> [<hex>]：向当前焦点宿主投递一条语音组合命令并等它执行完（同步）
        // → OK voice <seq> / ERR nosink / ERR post / ERR timeout / ERR voice <seq>
        "VOICE" => {
            let op = it.next().unwrap_or("").to_string();
            let hex = it.next().unwrap_or("").to_string();
            if op.is_empty() {
                ("ERR badarg\n".to_string(), false)
            } else {
                match voice_send_cmd(&op, &hex) {
                    Ok(s) => (format!("{}\n", s), false),
                    Err(e) => (format!("ERR {}\n", e), false),
                }
            }
        }
        // VOICESTART：开始一次语音会话（热键之外的手动/自动化入口）→ OK voice start / ERR voice <reason>
        "VOICESTART" => match voice::start() {
            Ok(()) => ("OK voice start\n".to_string(), false),
            Err(e) => (format!("ERR voice {}\n", e), false),
        },
        // VOICESTOP [cancel]：结束语音会话；默认松手提交，cancel 丢弃草稿 → OK voice stop / ERR voice idle
        "VOICESTOP" => {
            let cancel = matches!(it.next(), Some("cancel") | Some("1"));
            match voice::stop(cancel) {
                Ok(()) => ("OK voice stop\n".to_string(), false),
                Err(e) => (format!("ERR voice {}\n", e), false),
            }
        }
        // VSTATE：语音会话状态 → OK vstate running=0|1 updates=N text=<hex> final=<hex>
        "VSTATE" => (format!("OK vstate {}\n", voice::state_line()), false),
        // VOICEGET：探针收到 WM_ZIME_VOICE 后取走待办命令 → VOICE <seq> <op> [<hex>] / NONE
        "VOICEGET" => {
            let g = match VOICE_WAIT.lock() {
                Ok(g) => g,
                Err(_) => return ("NONE\n".to_string(), false),
            };
            match g.as_ref() {
                Some(w) if !w.done => (format!("VOICE {} {}\n", w.seq, w.payload), false),
                _ => ("NONE\n".to_string(), false),
            }
        }
        // VOICEACK <seq> <0|1>：探针回报执行结果，唤醒等在 VOICE 上的调用方 → OK
        "VOICEACK" => {
            let seq: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let ok: i32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            if let Ok(mut g) = VOICE_WAIT.lock() {
                if let Some(w) = g.as_mut() {
                    if w.seq == seq {
                        w.done = true;
                        w.ok = ok != 0;
                        VOICE_CV.notify_all();
                    }
                }
            }
            ("OK\n".to_string(), false)
        }
        // ---- 输入法管理器（设置页「输入法」标签用）
        // IMLIST：系统已安装输入法（按系统顺序）
        // → OK imlist <hex 当前激活|-> <n> <hex spec>:<hex 名称>:<默认0|1>:<TIP0|1>:<Zime自身0|1> ...
        "IMLIST" => {
            let es = im::entries();
            let active = im::active_spec();
            let mut line = format!("OK imlist {} {}", hex_or_dash(&active), es.len());
            for e in &es {
                line.push_str(&format!(
                    " {}:{}:{}:{}:{}",
                    hex_or_dash(&e.spec),
                    hex_or_dash(&e.name),
                    e.default as u8,
                    e.tip as u8,
                    e.me as u8
                ));
            }
            line.push('\n');
            (line, false)
        }
        // IMREMOVE <hex spec>：从当前用户输入法列表移除一款（不卸载程序）
        // → OK imremove <剩余数量> / ERR imremove <hex原因>
        "IMREMOVE" => match dash_or_hex(it.next().unwrap_or("")) {
            Some(s) if !s.is_empty() => match im::remove(&s) {
                Ok(n) => {
                    log(&format!("IMREMOVE ok spec={} rest={}", s, n));
                    (format!("OK imremove {}\n", n), false)
                }
                Err(e) => {
                    log(&format!("IMREMOVE err spec={} err={}", s, e));
                    (format!("ERR imremove {}\n", hex_or_dash(&e)), false)
                }
            },
            _ => ("ERR imremove badarg\n".to_string(), false),
        },
        // IMORDER <hex spec> ...：按给定顺序改写系统输入法顺序 → OK imorder <n> / ERR imorder <hex原因>
        "IMORDER" => {
            let mut specs: Vec<String> = Vec::new();
            let mut bad = false;
            while let Some(tok) = it.next() {
                match dash_or_hex(tok) {
                    Some(s) if !s.is_empty() => specs.push(s),
                    _ => {
                        bad = true;
                        break;
                    }
                }
            }
            if bad {
                ("ERR imorder badarg\n".to_string(), false)
            } else {
                match im::reorder(&specs) {
                    Ok(n) => {
                        log(&format!("IMORDER ok n={}", n));
                        (format!("OK imorder {}\n", n), false)
                    }
                    Err(e) => {
                        log(&format!("IMORDER err {}", e));
                        (format!("ERR imorder {}\n", hex_or_dash(&e)), false)
                    }
                }
            }
        }
        // IMDEFAULT <hex spec>：设定系统默认输入法 → OK imdefault <hex spec> / ERR imdefault <hex原因>
        "IMDEFAULT" => match dash_or_hex(it.next().unwrap_or("")) {
            Some(s) if !s.is_empty() => match im::set_default(&s) {
                Ok(()) => {
                    log(&format!("IMDEFAULT ok spec={}", s));
                    (format!("OK imdefault {}\n", hex_or_dash(&s)), false)
                }
                Err(e) => {
                    log(&format!("IMDEFAULT err {}", e));
                    (format!("ERR imdefault {}\n", hex_or_dash(&e)), false)
                }
            },
            _ => ("ERR imdefault badarg\n".to_string(), false),
        },
        // IMSWITCH <hex spec>：立即切到指定输入法（会话级）→ OK imswitch <hex spec> / ERR imswitch <hex原因>
        "IMSWITCH" => match dash_or_hex(it.next().unwrap_or("")) {
            Some(s) if !s.is_empty() => match im::switch_to(&s) {
                Ok(()) => {
                    log(&format!("IMSWITCH ok spec={}", s));
                    (format!("OK imswitch {}\n", hex_or_dash(&s)), false)
                }
                Err(e) => {
                    log(&format!("IMSWITCH err spec={} err={}", s, e));
                    (format!("ERR imswitch {}\n", hex_or_dash(&e)), false)
                }
            },
            _ => ("ERR imswitch badarg\n".to_string(), false),
        },
        // IMREMOVED：已从系统输入法列表移除、留有备份记录的条目（设置页「恢复已移除」用）
        // → OK imremoved <n> <hex spec>:<hex 名称>:<原顺序1起>:<hex 移除时间> ...
        "IMREMOVED" => {
            let rows = im::removed();
            let mut line = format!("OK imremoved {}", rows.len());
            for r in &rows {
                line.push_str(&format!(
                    " {}:{}:{}:{}",
                    hex_or_dash(&r.spec),
                    hex_or_dash(&r.name),
                    r.order,
                    hex_or_dash(&r.utc)
                ));
            }
            line.push('\n');
            (line, false)
        }
        // IMRESTORE <hex spec>：把已移除的输入法按原顺序恢复到系统列表
        // → OK imrestore <恢复后总数> / ERR imrestore <hex原因>
        "IMRESTORE" => match dash_or_hex(it.next().unwrap_or("")) {
            Some(s) if !s.is_empty() => match im::restore(&s) {
                Ok(n) => {
                    log(&format!("IMRESTORE ok spec={} total={}", s, n));
                    (format!("OK imrestore {}\n", n), false)
                }
                Err(e) => {
                    log(&format!("IMRESTORE err spec={} err={}", s, e));
                    (format!("ERR imrestore {}\n", hex_or_dash(&e)), false)
                }
            },
            _ => ("ERR imrestore badarg\n".to_string(), false),
        },
        // VPACKLIST：已装离线语音包列表（设置页「语音」标签用）
        "VPACKLIST" => (format!("{}\n", vpack_list_line()), false),
        // VPACKTIERS：可下载语音包（单档 X-ASR 480ms 流式）的说明与下载地址
        // → OK vpacktiers <n> <key> <hexurl> <id> <kind> <hexname> <hexdesc> <bytes> ...
        "VPACKTIERS" => (format!("{}\n", vpack_tiers_line()), false),
        // VPACKDIR：模型根目录（hex）→ OK vpackdir <hex>
        "VPACKDIR" => (
            format!("OK vpackdir {}\n", hex_or_dash(&zime_voice::pack::models_root().display().to_string())),
            false,
        ),
        // VPACKIMPORT <hex zip 路径>：校验并安装离线语音包 → OK vpackimport <id> <kind> <bytes> / ERR vpack <hex原因>
        "VPACKIMPORT" => {
            let arg = it.next().unwrap_or("");
            match hex_decode(arg) {
                None => ("ERR badarg\n".to_string(), false),
                Some(path) => {
                    let t0 = std::time::Instant::now();
                    let p = std::path::PathBuf::from(&path);
                    match zime_voice::pack::import_pack(&p) {
                        Ok(m) => {
                            log(&format!(
                                "VPACK import ok id={} kind={} bytes={} ms={:.0}",
                                m.id,
                                m.kind,
                                m.bytes,
                                t0.elapsed().as_secs_f64() * 1000.0
                            ));
                            (format!("OK vpackimport {} {} {}\n", m.id, m.kind, m.bytes), false)
                        }
                        Err(e) => {
                            log(&format!(
                                "VPACK import err file={:?} ms={:.0} err={:?}",
                                path,
                                t0.elapsed().as_secs_f64() * 1000.0,
                                e
                            ));
                            (format!("ERR vpack {}\n", hex_or_dash(&e)), false)
                        }
                    }
                }
            }
        }
        // VPACKURL：语音包下载地址（config 的 vpack_url / 内置默认）→ OK vpackurl <hex url|->
        "VPACKURL" => (
            format!("OK vpackurl {}\n", hex_or_dash(vpack_download_url().trim())),
            false,
        ),
        // VPACKDOWNLOAD <hex url>：后台下载并安装离线语音包 → OK vpackdownload started / ERR busy|badarg
        "VPACKDOWNLOAD" => {
            let url = it.next().and_then(hex_decode).unwrap_or_default();
            let u = url.trim().to_string();
            if u.is_empty() {
                ("ERR badarg\n".to_string(), false)
            } else if spawn_vpack_download(u) {
                ("OK vpackdownload started\n".to_string(), false)
            } else {
                ("ERR busy\n".to_string(), false)
            }
        }
        // VPACKSTATUS：→ OK vpackstatus <0空闲|1下载中|2完成|3失败> <已下载字节> <hex 提示>
        "VPACKSTATUS" => {
            let g = VPACK_DL.lock().unwrap_or_else(|e| e.into_inner());
            let (c, got, msg) = (g.stage, g.got, g.msg.clone());
            drop(g);
            (format!("OK vpackstatus {} {} {}\n", c, got, hex_or_dash(&msg)), false)
        }
        // UPDATEURL：更新清单地址（config 的 update_url / 内置默认）→ OK updateurl <hex url|->
        "UPDATEURL" => (
            format!("OK updateurl {}\n", hex_or_dash(update_manifest_url().trim())),
            false,
        ),
        // UPDATECHECK：拉取远端更新清单（默认 GitHub Releases）并与当前版本比较
        // → OK updatecheck <0|1 有无新版本> latest=<ver> size=<n> sha256=<hex> notes=<hex> / ERR updatecheck <hex原因>
        "UPDATECHECK" => (update_check_line(), false),
        // UPDATEDOWNLOAD：后台下载并校验更新安装包 → OK updatedownload started / ERR updatedownload <hex原因>
        "UPDATEDOWNLOAD" => match spawn_update_download() {
            Ok(()) => ("OK updatedownload started\n".to_string(), false),
            Err(e) => (format!("ERR updatedownload {}\n", hex_or_dash(&e)), false),
        },
        // UPDATESTATUS：→ OK updatestatus <0空闲|1下载中|2已校验|3失败> <已下载> <总大小> <0|1 有更新> <latest|-> <hex 提示>
        "UPDATESTATUS" => (update_status_line(), false),
        // UPDATEINSTALL：以管理员权限静默安装已校验的更新包并重启服务 → OK updateinstall started <ver> / ERR updateinstall <hex原因>
        "UPDATEINSTALL" => (update_install_line(), false),
        // VTESTCLOUD：测试云端连接（0.6s 静音转写）；需 cloud_agree=1
        "VTESTCLOUD" => (vtestcloud_line(), false),
        // ---- 用户词库（词库二期）：统计 / 词条列表 / 单条删除 / 导出 / 导入 / 清空 / 立即同步
        // DICTINFO：主词库规模、用户词条数、学习开关、最近学习/同步时间与各路径
        "DICTINFO" => (dict_info_line(), false),
        // DICTWORDS [limit]：用户词条列表（按最近使用排序，默认前 200 条）
        // → OK dictwords <total> <shown> <hex词>:<hex编码>:<次数>:<tick> ...
        "DICTWORDS" => {
            let limit: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(200);
            (dict_words_line(limit), false)
        }
        // DICTDEL <hex词> <hex编码>：删除一条用户词（写负频标记 + 同步）→ OK dictdel <剩余条数>
        "DICTDEL" => {
            let w = it.next().unwrap_or("");
            let c = it.next().unwrap_or("");
            match (hex_decode(w), hex_decode(c)) {
                (Some(word), Some(code)) if !word.is_empty() && !code.is_empty() => {
                    (dict_del(&word, &code), false)
                }
                _ => ("ERR badarg\n".to_string(), false),
            }
        }
        // DICTEXPORT <hex 文件路径>：把用户词库导出成 TSV → OK dictexport <条数> <字节数>
        "DICTEXPORT" => match hex_decode(it.next().unwrap_or("")) {
            Some(p) if !p.is_empty() => (dict_export(&p), false),
            _ => ("ERR badarg\n".to_string(), false),
        },
        // DICTIMPORT <hex 文件路径>：从 TSV 导入并合并（次数大者胜、权重/时间取大）
        // → OK dictimport <新增> <更新> <总数>
        "DICTIMPORT" => match hex_decode(it.next().unwrap_or("")) {
            Some(p) if !p.is_empty() => (dict_import(&p), false),
            _ => ("ERR badarg\n".to_string(), false),
        },
        // DICTCLEAR：清空用户词库（清空学习记录与同步快照）→ OK dictclear <删除文件数> <剩余条数>
        "DICTCLEAR" => (dict_clear(), false),
        // DICTSYNC：立即同步（写出用户词库快照）→ OK dictsync <用户词条数>
        "DICTSYNC" => {
            let res = native_sync().map(|_| with_native(|n| n.user_count()).unwrap_or(0));
            match res {
                Ok(n) => {
                    learn_gate_invalidate();
                    if let Ok(mut g) = USER_FREQ.lock() {
                        *g = None;
                    }
                    bump_rank_gen();
                    log(&format!("DICTSYNC ok user={}", n));
                    (format!("OK dictsync {}\n", n), false)
                }
                Err(e) => {
                    log(&format!("DICTSYNC failed: {}", e));
                    (format!("ERR dictsync {}\n", hex_or_dash(&e)), false)
                }
            }
        }
        // CONF：读当前配置（设置界面启动时取一次）→ CONF schema=<id> emoji=<0|1>
        "CONF" => {
            let c = load_config();
            let mut hots = String::new();
            for i in 0..hotkey::N {
                let id = hotkey::ACTS[i].id;
                hots.push_str(&format!(
                    " hot_{}={} hot_{}_key={}",
                    id, c.hot_on[i] as u8, id, c.hot_key[i]
                ));
            }
            (
                format!(
                    "CONF schema={} emoji={} layout={} page={} fuzzy={} theme={} cand_opacity={} cand_shadow={} fontsize={} fontweight={} font_cn={} font_py={} cand_bg={} cand_text={} cand_hl={} sel_bg={} sel_line={} cand_style={} single_py={} sel_fill={} sym_mid={} punct_map={} bar_auto_hide={} bar_hide_secs={} bar_show={} bar_hide_fullscreen={} bar_compact={} autostart={} voice_provider={} voice_base_url={} voice_model={} voice_key_set={} cloud_agree={} voice_mode={} learn={} syncdir={}{} update_url={} update_auto={} predict={} undo_backspace={} voice_warmup={} voice_idle_secs={}\n",
                    c.schema,
                    c.emoji as u8,
                    if c.vertical { "vertical" } else { "horizontal" },
                    c.page,
                    c.fuzzy,
                    c.theme,
                    c.cand_opacity,
                    c.cand_shadow as u8,
                    c.font_px,
                    c.font_weight,
                    hex_or_dash(&c.font_cn),
                    hex_or_dash(&c.font_py),
                    c.cand_bg,
                    c.cand_text,
                    c.cand_hl,
                    c.sel_bg,
                    c.sel_line,
                    c.cand_style,
                    c.single_py as u8,
                    c.sel_fill as u8,
                    c.sym_mid as u8,
                    hex_or_dash(&c.punct_map),
                    c.bar_auto_hide as u8,
                    c.bar_hide_secs,
                    c.bar_show,
                    c.bar_hide_fullscreen as u8,
                    c.bar_compact as u8,
                    c.autostart as u8,
                    c.voice_provider,
                    hex_or_dash(&c.voice_base_url),
                    hex_or_dash(&c.voice_model),
                    voice_key_set(&c) as u8,
                    c.cloud_agree as u8,
                    c.voice_mode,
                    c.learn as u8,
                    hex_or_dash(&c.syncdir),
                    hots,
                    hex_or_dash(&c.update_url),
                    c.update_auto as u8,
                    c.predict as u8,
                    c.undo_backspace as u8,
                    c.voice_warmup as u8,
                    c.voice_idle_secs
                ),
                false,
            )
        }
        // SET <schema|emoji> <值>：改配置 → 落盘 + 立即生效
        "SET" => {
            let key = it.next().unwrap_or("");
            let val = it.next().unwrap_or("");
            match key {
                "schema" => {
                    // 只接受内置四套方案：引擎方案切换对未知 id 也会返回成功，
                    // 不拦住会把坏值写进配置，下次启动就选不到方案。
                    let known = matches!(
                        val,
                        "rime_ice" | "double_pinyin" | "double_pinyin_mspy" | "double_pinyin_flypy"
                    );
                    let ok = known && with_engine(|r| r.select_schema(val)).unwrap_or(false);
                    if ok {
                        let mut c = load_config();
                        c.schema = val.to_string();
                        let _ = save_config(&c);
                        // 选方案会重置引擎开关（emoji 等）：按配置把 emoji 与四项输入状态重新灌一遍
                        with_engine(|r| r.set_option("emoji", c.emoji));
                        apply_status(bar::Status {
                            ascii: c.ascii,
                            full: c.full,
                            punct: c.punct,
                            trad: c.trad,
                        });
                        log(&format!("SET schema={}", val));
                        (format!("OK schema {}\n", val), false)
                    } else {
                        (format!("ERR schema {}\n", val), false)
                    }
                }
                "emoji" => {
                    let on = truthy(val);
                    with_engine(|r| r.set_option("emoji", on));
                    let mut c = load_config();
                    c.emoji = on;
                    let _ = save_config(&c);
                    log(&format!("SET emoji={}", on as u8));
                    (format!("OK emoji {}\n", on as u8), false)
                }
                // 中/英、半/全角、标点、简/繁：改引擎 option 并落盘
                "ascii" | "full" | "punct" | "trad" => {
                    let on = truthy(val);
                    let mut st = status_now();
                    match key {
                        "ascii" => st.ascii = on,
                        "full" => st.full = on,
                        "punct" => st.punct = on,
                        _ => st.trad = on,
                    }
                    apply_status(st);
                    bar_set(st);
                    log(&format!("SET {}={}", key, on as u8));
                    (
                        format!(
                            "STAT ascii={} full={} punct={} trad={}\n",
                            st.ascii as u8, st.full as u8, st.punct as u8, st.trad as u8
                        ),
                        false,
                    )
                }
                // SET page <3..10>：每页候选数 → 写 patch + 对齐部署产物 + 重载引擎
                "page" => {
                    let n: i32 = val.trim().parse().unwrap_or(7);
                    (format!("{}\n", set_page(n)), false)
                }
                // SET layout <horizontal|vertical>：候选排列方向 → 落盘 + 立即重排
                "layout" => {
                    let vertical = val.eq_ignore_ascii_case("vertical");
                    let name = set_layout(vertical);
                    (format!("OK layout {}\n", name), false)
                }
                // SET fuzzy <zcs,nl,fh,ng|空>：模糊音 → 写代数补丁 + 子进程部署 + 重载引擎
                "fuzzy" => (format!("{}\n", set_fuzzy(val)), false),
                // SET hot_<id> <0|1>：某个全局热键开关 → 重新注册，成功才落盘
                // SET hot_<id>_key <规范写法>：改键 → 重新注册，成功才落盘
                k if k.starts_with("hot_") => match hot_key_id(k) {
                    None => ("ERR badarg\n".to_string(), false),
                    Some((idx, is_key)) => {
                        if is_key {
                            match hotkey::normalize(val) {
                                None => ("ERR hotkey badspec\n".to_string(), false),
                                Some(canon) => {
                                    let old = load_config();
                                    let mut c = old.clone();
                                    c.hot_key[idx] = canon.clone();
                                    let res = apply_hotkeys(&c);
                                    if res[idx] {
                                        let _ = save_config(&c);
                                        log(&format!("SET {}={}", k, canon));
                                        (format!("OK {} {}\n", k, canon), false)
                                    } else {
                                        // 注册失败（被占用）：回滚旧配置重新注册，保证原有热键不丢
                                        let _ = apply_hotkeys(&old);
                                        log(&format!("SET {}={} failed: busy", k, canon));
                                        ("ERR hotkey busy\n".to_string(), false)
                                    }
                                }
                            }
                        } else {
                            let on = truthy(val);
                            let old = load_config();
                            let mut c = old.clone();
                            c.hot_on[idx] = on;
                            let res = apply_hotkeys(&c);
                            if res[idx] {
                                let _ = save_config(&c);
                                log(&format!("SET {}={}", k, on as u8));
                                (format!("OK {} {}\n", k, on as u8), false)
                            } else {
                                let _ = apply_hotkeys(&old);
                                log(&format!("SET {}={} failed: busy", k, on as u8));
                                ("ERR hotkey busy\n".to_string(), false)
                            }
                        }
                    }
                },
                // SET im_hot <hex>：输入法切换热键（`spec=key;spec=key`）→ 注册成功才落盘
                "im_hot" => (set_im_hot(val), false),
                // SET autostart：兼容旧客户端。新设置页已不提供开关（输入法常驻必需，
                // 不再可关）；收到关闭请求也只按开启处理，并直接回 OK autostart 1。
                "autostart" => {
                    match apply_autostart() {
                        Ok(()) => {
                            let mut c = load_config();
                            c.autostart = true;
                            let _ = save_config(&c);
                            log("SET autostart=1 (forced on)");
                            ("OK autostart 1\n".to_string(), false)
                        }
                        Err(e) => {
                            log(&format!("SET autostart failed: {}", e));
                            ("ERR autostart \n".to_string(), false)
                        }
                    }
                }
                // SET update_auto <0|1>：启动后后台检查新版本（仅状态栏红点提示）→ 落盘；
                // 关闭时清掉红点，打开时立刻安排一次检查
                "update_auto" => {
                    let on = truthy(val);
                    let mut c = load_config();
                    c.update_auto = on;
                    let _ = save_config(&c);
                    if on {
                        kick_update_check();
                    } else {
                        bar::set_update_notice(false);
                    }
                    log(&format!("SET update_auto={}", on as u8));
                    (format!("OK update_auto {}\n", on as u8), false)
                }
                // SET voice_warmup <0|1>：是否启动时后台预热语音模型（默认 0，懒加载）
                "voice_warmup" => {
                    let on = truthy(val);
                    let mut c = load_config();
                    c.voice_warmup = on;
                    let _ = save_config(&c);
                    if on {
                        voice::spawn_warmup();
                    }
                    log(&format!("SET voice_warmup={}", on as u8));
                    (format!("OK voice_warmup {}\n", on as u8), false)
                }
                // SET voice_idle_secs <秒>：语音引擎闲置释放阈值（30..86400）
                "voice_idle_secs" => {
                    let Ok(v) = val.parse::<u64>() else {
                        return ("ERR voice_idle_secs\n".to_string(), false);
                    };
                    if !(30..=86_400).contains(&v) {
                        return ("ERR voice_idle_secs\n".to_string(), false);
                    }
                    let mut c = load_config();
                    c.voice_idle_secs = v;
                    let _ = save_config(&c);
                    log(&format!("SET voice_idle_secs={}", v));
                    (format!("OK voice_idle_secs {}\n", v), false)
                }
                // SET voice_provider <none|openai>：云端识别供应商（默认 none，不联网）
                "voice_provider" => {
                    let v = if val.eq_ignore_ascii_case("openai") { "openai" } else if val.eq_ignore_ascii_case("none") { "none" } else {
                        return ("ERR voice_provider\n".to_string(), false);
                    };
                    let mut c = load_config();
                    c.voice_provider = v.to_string();
                    let _ = save_config(&c);
                    log(&format!("SET voice_provider={}", v));
                    (format!("OK voice_provider {}\n", v), false)
                }
                // SET voice_base_url <hex|->：OpenAI 兼容接口地址（如 https://api.openai.com/v1），`-` 清空
                "voice_base_url" => match dash_or_hex(val) {                    None => ("ERR badarg\n".to_string(), false),
                    Some(u) => {
                        let u = u.trim().to_string();
                        if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
                            return ("ERR voice_url\n".to_string(), false);
                        }
                        let mut c = load_config();
                        c.voice_base_url = u;
                        let _ = save_config(&c);
                        log(&format!("SET voice_base_url len={}", c.voice_base_url.len()));
                        (format!("OK voice_base_url {}\n", hex_or_dash(&c.voice_base_url)), false)
                    }
                },
                // SET voice_model <hex|->：云端模型名（如 whisper-1 / gpt-4o-mini-transcribe），`-` 清空
                "voice_model" => match dash_or_hex(val) {
                    None => ("ERR badarg\n".to_string(), false),
                    Some(m) => {
                        let m = m.trim().to_string();
                        let mut c = load_config();
                        c.voice_model = m;
                        let _ = save_config(&c);
                        log(&format!("SET voice_model len={}", c.voice_model.len()));
                        (format!("OK voice_model {}\n", hex_or_dash(&c.voice_model)), false)
                    }
                },
                // SET voice_key <hex明文|->：API Key → DPAPI 加密后存盘（`-` 清除）；日志与回包永不回显
                "voice_key" => match dash_or_hex(val) {
                    None => ("ERR badarg\n".to_string(), false),
                    Some(k) => {
                        let k = k.trim().to_string();
                        let mut c = load_config();
                        if k.is_empty() {
                            c.voice_key.clear();
                        } else {
                            match zime_voice::cloud::dpapi_protect(&k) {
                                Ok(blob) => c.voice_key = zime_voice::cloud::to_hex(&blob),
                                Err(e) => {
                                    log(&format!("SET voice_key failed: {}", e));
                                    return ("ERR voice_key dpapi\n".to_string(), false);
                                }
                            }
                        }
                        let _ = save_config(&c);
                        log(&format!("SET voice_key {}", if c.voice_key.is_empty() { "cleared" } else { "set" }));
                        (format!("OK voice_key {}\n", if c.voice_key.is_empty() { "cleared" } else { "set" }), false)
                    }
                },
                // SET cloud_agree <0|1>：是否同意把语音音频发送到云端（默认 0）
                "cloud_agree" => {
                    let on = truthy(val);
                    let mut c = load_config();
                    c.cloud_agree = on;
                    let _ = save_config(&c);
                    log(&format!("SET cloud_agree={}", on as u8));
                    (format!("OK cloud_agree {}\n", on as u8), false)
                }
                // SET voice_stream <模型 id|-> / SET voice_refine <模型 id|->：
                // 选定流式 / 精修语音模型（`-` 恢复自动：默认包优先、否则第一个可用包）
                "voice_stream" | "voice_refine" => {
                    let id = val.trim();
                    let id = if id == "-" { "" } else { id };
                    let kind = if key == "voice_refine" { "refine" } else { "streaming" };
                    let mut ok = id.is_empty();
                    if !ok {
                        ok = zime_voice::pack::list_models()
                            .iter()
                            .any(|m| m.id == id && m.kind == kind && m.ok());
                    }
                    if !ok {
                        return (format!("ERR voice_model {}\n", key), false);
                    }
                    let mut c = load_config();
                    if key == "voice_refine" {
                        c.voice_refine = id.to_string();
                    } else {
                        c.voice_stream = id.to_string();
                    }
                    let _ = save_config(&c);
                    // 释放已加载引擎：下次语音会话 / 精修按新选择重新加载
                    voice::release_engines();
                    voice::spawn_warmup();
                    log(&format!("SET {}={}", key, if id.is_empty() { "auto" } else { id }));
                    (format!("OK {} {}\n", key, hex_or_dash(id)), false)
                }
                // SET voice_mode <hold|toggle>：语音热键触发方式（默认 hold 按住说话松手结束；
                // toggle 按一下开始、再按一下结束）
                "voice_mode" => {
                    let v = if val.eq_ignore_ascii_case("toggle") {
                        "toggle"
                    } else if val.eq_ignore_ascii_case("hold") {
                        "hold"
                    } else {
                        return ("ERR voice_mode\n".to_string(), false);
                    };
                    let mut c = load_config();
                    c.voice_mode = v.to_string();
                    let _ = save_config(&c);
                    log(&format!("SET voice_mode={}", v));
                    (format!("OK voice_mode {}\n", v), false)
                }
                // SET theme <auto|light|dark>：外观主题 → 立即换肤 + 落盘
                "theme" => (set_theme(val), false),
                // SET cand_opacity <60..100>：候选窗不透明度百分比 → 立即生效 + 落盘
                "cand_opacity" => match val.trim().parse::<u32>().ok().and_then(theme::set_opacity) {
                    Some(n) => {
                        let mut c = load_config();
                        c.cand_opacity = n;
                        let _ = save_config(&c);
                        window::apply_theme();
                        log(&format!("SET cand_opacity={}", n));
                        (format!("OK cand_opacity {}\n", n), false)
                    }
                    None => ("ERR cand_opacity\n".to_string(), false),
                },
                // SET cand_shadow <0|1>：候选窗投影开关 → 立即生效 + 落盘
                "cand_shadow" => {
                    let on = truthy(val);
                    theme::set_shadow(on);
                    let mut c = load_config();
                    c.cand_shadow = on;
                    let _ = save_config(&c);
                    window::apply_theme();
                    log(&format!("SET cand_shadow={}", on as u8));
                    (format!("OK cand_shadow {}\n", on as u8), false)
                }
                // SET bar_show <清单>：状态栏显示哪些按钮（逗号分隔；all = 全部）→ 立即重排 + 落盘
                "bar_show" => match bar::parse_show(val) {
                    Some(canon) => {
                        let mut c = load_config();
                        c.bar_show = canon.clone();
                        let _ = save_config(&c);
                        bar::set_buttons(&canon);
                        log(&format!("SET bar_show={}", canon));
                        (format!("OK bar_show {}\n", canon), false)
                    }
                    None => ("ERR bar_show\n".to_string(), false),
                },
                // SET predict <0|1>：上下文联想（实验）→ 落盘；探针读取 config.ini 生效
                "predict" => {
                    let on = truthy(val);
                    let mut c = load_config();
                    c.predict = on;
                    let _ = save_config(&c);
                    log(&format!("SET predict={}", on as u8));
                    (format!("OK predict {}\n", on as u8), false)
                }
                // SET undo_backspace <0|1>：上屏后 Backspace 回退开关 → 落盘；探针读取 config.ini 生效
                "undo_backspace" => {
                    let on = truthy(val);
                    let mut c = load_config();
                    c.undo_backspace = on;
                    let _ = save_config(&c);
                    log(&format!("SET undo_backspace={}", on as u8));
                    (format!("OK undo_backspace {}\n", on as u8), false)
                }
                // SET learn <0|1>：用户词典学习开关 → 受管 patch + 子进程部署 + 重载引擎
                "learn" => {
                    let on = truthy(val);
                    (set_learn(on), false)
                }
                // SET syncdir <hex 绝对路径|->：用户词库同步目录（`-` 恢复默认）→ 落盘 + 更新 installation.yaml
                "syncdir" => match dash_or_hex(val) {
                    None => ("ERR badarg\n".to_string(), false),
                    Some(d) => (set_syncdir(&d), false),
                },
                // SET update_url <hex http(s) 地址|->：在线更新清单地址（`-` 恢复内置默认）→ 落盘
                "update_url" => match dash_or_hex(val) {
                    None => ("ERR badarg\n".to_string(), false),
                    Some(u) => {
                        let u = u.trim().to_string();
                        if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
                            return ("ERR update_url\n".to_string(), false);
                        }
                        let mut c = load_config();
                        c.update_url = u;
                        let _ = save_config(&c);
                        log(&format!("SET update_url len={}", c.update_url.len()));
                        (format!("OK update_url {}\n", hex_or_dash(&c.update_url)), false)
                    }
                },
                // SET fontsize <15..32>：候选窗字号 → 立即重排重绘 + 落盘
                "fontsize" => {
                    let n: i32 = val.trim().parse().unwrap_or(0);
                    match theme::set_font_px(n) {
                        Some(px) => {
                            let mut c = load_config();
                            c.font_px = px;
                            let _ = save_config(&c);
                            window::refresh();
                            log(&format!("SET fontsize={}", px));
                            (format!("OK fontsize {}\n", px), false)
                        }
                        None => ("ERR fontsize range\n".to_string(), false),
                    }
                }
                // SET fontweight <400|500|600|700>：候选窗字重 → 立即重绘 + 落盘
                "fontweight" => {
                    let w: u32 = val.trim().parse().unwrap_or(0);
                    match theme::set_font_weight(w) {
                        Some(w) => {
                            let mut c = load_config();
                            c.font_weight = w;
                            let _ = save_config(&c);
                            window::refresh();
                            log(&format!("SET fontweight={}", w));
                            (format!("OK fontweight {}\n", w), false)
                        }
                        None => ("ERR fontweight range\n".to_string(), false),
                    }
                }
                // SET font_cn / font_py <hex 字体名 | ->：中文字体 / 拼音字体 → 立即重绘 + 落盘
                "font_cn" | "font_py" => {
                    let raw = hex_decode(val).unwrap_or_else(|| val.to_string());
                    let t = raw.trim();
                    let reset = t.is_empty() || t == "-" || t.eq_ignore_ascii_case("default");
                    let canon = if reset {
                        match theme::set_font_cn("-") {
                            Some(_) => "-".to_string(),
                            None => return ("ERR font_family\n".to_string(), false),
                        }
                    } else if key == "font_cn" {
                        match theme::set_font_cn(t) {
                            Some(n) => n,
                            None => return ("ERR font_family\n".to_string(), false),
                        }
                    } else {
                        match theme::set_font_py(t) {
                            Some(n) => n,
                            None => return ("ERR font_family\n".to_string(), false),
                        }
                    };
                    let mut c = load_config();
                    if reset {
                        if key == "font_cn" { c.font_cn.clear(); } else { c.font_py.clear(); }
                    } else if key == "font_cn" {
                        c.font_cn = canon.clone();
                    } else {
                        c.font_py = canon.clone();
                    }
                    let _ = save_config(&c);
                    window::clear_font_cache();
                    window::refresh();
                    window::apply_theme();
                    log(&format!("SET {}={}", key, if reset { "-" } else { &canon }));
                    (format!("OK {} {}\n", key, hex_or_dash(if reset { "" } else { &canon })), false)
                }
                // SET cand_bg / cand_text / cand_hl <auto|#RRGGBB>：候选窗背景色 / 文字色 / 首选字背景色
                // → 立即重绘 + 落盘
                "cand_bg" | "cand_text" | "cand_hl" | "sel_bg" | "sel_line" => {
                    let canon = if val.eq_ignore_ascii_case("auto") {
                        Some("auto".to_string())
                    } else {
                        theme::parse_color(val).map(theme::format_color)
                    };
                    match canon {
                        None => (format!("ERR {} color\n", key), false),
                        Some(canon) => {
                            let col = if canon == "auto" { None } else { theme::parse_color(&canon) };
                            match key {
                                "cand_bg" => {
                                    theme::set_cand_bg(col);
                                }
                                "cand_text" => {
                                    theme::set_cand_text(col);
                                }
                                "sel_bg" => {
                                    theme::set_sel_bg(col);
                                }
                                "sel_line" => {
                                    theme::set_sel_line(col);
                                }
                                _ => {
                                    theme::set_cand_hl(col);
                                }
                            }
                            let mut c = load_config();
                            match key {
                                "cand_bg" => c.cand_bg = canon.clone(),
                                "cand_text" => c.cand_text = canon.clone(),
                                "sel_bg" => c.sel_bg = canon.clone(),
                                "sel_line" => c.sel_line = canon.clone(),
                                _ => c.cand_hl = canon.clone(),
                            }
                            let _ = save_config(&c);
                            window::apply_theme();
                            bar::apply_theme();
                            log(&format!("SET {}={}", key, canon));
                            (format!("OK {} {}\n", key, canon), false)
                        }
                    }
                }
                // SET cand_style <double|single|single_wrap|panel>：候选窗形态
                // （双行 / 单行紧凑 / 单行折行 / 展开面板）→ 立即重排重绘 + 落盘
                "cand_style" => match theme::set_cand_style(val) {
                    Some(name) => {
                        let mut c = load_config();
                        c.cand_style = name.to_string();
                        let _ = save_config(&c);
                        window::refresh();
                        log(&format!("SET cand_style={}", name));
                        (format!("OK cand_style {}\n", name), false)
                    }
                    None => ("ERR cand_style\n".to_string(), false),
                },
                // SET single_py <0|1>：单行形态下是否在候选前显示拼音 → 立即重排重绘 + 落盘
                "single_py" => {
                    let on = truthy(val);
                    theme::set_single_py(on);
                    let mut c = load_config();
                    c.single_py = on;
                    let _ = save_config(&c);
                    window::refresh();
                    log(&format!("SET single_py={}", on as u8));
                    (format!("OK single_py {}\n", on as u8), false)
                }
                // SET sel_fill <0|1>：选中候选是否铺一层极浅的强调色底（默认开）→ 立即重绘 + 落盘
                "sel_fill" => {
                    let on = truthy(val);
                    theme::set_sel_fill(on);
                    let mut c = load_config();
                    c.sel_fill = on;
                    let _ = save_config(&c);
                    window::apply_theme();
                    log(&format!("SET sel_fill={}", on as u8));
                    (format!("OK sel_fill {}\n", on as u8), false)
                }
                // SET sym_mid <0|1>：输入成对符号（括号/引号等）后光标是否移到两符号中间 → 落盘
                "sym_mid" => {
                    let on = truthy(val);
                    let mut c = load_config();
                    c.sym_mid = on;
                    let _ = save_config(&c);
                    log(&format!("SET sym_mid={}", on as u8));
                    (format!("OK sym_mid {}\n", on as u8), false)
                }
                // SET punct_map <hex UTF-8>：自定义标点键映射（如 34=「」）→ 立即生效 + 落盘
                "punct_map" => {
                    let text = if val == "-" { Some(String::new()) } else { hex_decode(val) };
                    match text {
                        Some(raw) => {
                            let canon = canon_punct_map(&raw);
                            let mut c = load_config();
                            c.punct_map = canon.clone();
                            let _ = save_config(&c);
                            log(&format!("SET punct_map {}", canon));
                            (format!("OK punct_map {}\n", if canon.is_empty() { "-".to_string() } else { hex_encode(&canon) }), false)
                        }
                        None => ("ERR punct_map\n".to_string(), false),
                    }
                }
                // SET bar_compact <0|1>：状态栏紧凑模式（悬停展开）→ 立即重排 + 落盘
                "bar_compact" => {
                    if val != "0" && val != "1" {
                        return ("ERR bar_compact\n".to_string(), false);
                    }
                    let on = val == "1";
                    let mut c = load_config();
                    c.bar_compact = on;
                    let _ = save_config(&c);
                    bar::set_compact(on);
                    log(&format!("SET bar_compact={}", on as u8));
                    (format!("OK bar_compact {}\n", on as u8), false)
                }
                // SET bar_auto_hide <0|1>：停止输入后是否自动隐藏状态栏 → 立即重算计时 + 落盘
                "bar_auto_hide" => {
                    if val != "0" && val != "1" {
                        return ("ERR bar_auto_hide\n".to_string(), false);
                    }
                    let on = val == "1";
                    let mut c = load_config();
                    c.bar_auto_hide = on;
                    let _ = save_config(&c);
                    bar::set_auto_hide(c.bar_auto_hide, c.bar_hide_secs);
                    log(&format!("SET bar_auto_hide={}", on as u8));
                    (format!("OK bar_auto_hide {}\n", on as u8), false)
                }
                // SET bar_hide_secs <1..=3600>：停止输入多久后自动隐藏状态栏（秒）→ 立即重算计时 + 落盘
                "bar_hide_secs" => {
                    let secs = match val.parse::<u32>() {
                        Ok(n) if (bar::HIDE_SECS_MIN..=bar::HIDE_SECS_MAX).contains(&n) => n,
                        _ => return ("ERR bar_hide_secs\n".to_string(), false),
                    };
                    let mut c = load_config();
                    c.bar_hide_secs = secs;
                    let _ = save_config(&c);
                    bar::set_auto_hide(c.bar_auto_hide, c.bar_hide_secs);
                    log(&format!("SET bar_hide_secs={}", secs));
                    (format!("OK bar_hide_secs {}\n", secs), false)
                }
                // SET bar_hide_fullscreen <0|1>：前台全屏应用（游戏 / 全屏视频 / 演示）时是否暂不显示状态栏 → 立即生效 + 落盘
                "bar_hide_fullscreen" => {
                    if val != "0" && val != "1" {
                        return ("ERR bar_hide_fullscreen\n".to_string(), false);
                    }
                    let on = val == "1";
                    let mut c = load_config();
                    c.bar_hide_fullscreen = on;
                    let _ = save_config(&c);
                    bar::set_hide_fullscreen(on);
                    log(&format!("SET bar_hide_fullscreen={}", on as u8));
                    (format!("OK bar_hide_fullscreen {}\n", on as u8), false)
                }
                _ => ("ERR badarg\n".to_string(), false),
            }
        }
        // STAT：读四个输入状态开关 → STAT ascii=0 full=0 punct=0 trad=0
        "STAT" => {
            let st = status_now();
            bar_set(st);
            (
                format!(
                    "STAT ascii={} full={} punct={} trad={}\n",
                    st.ascii as u8, st.full as u8, st.punct as u8, st.trad as u8
                ),
                false,
            )
        }
        // COMMIT <hex拼写> [候选序号（0 起）]：取第 N 个候选上屏并收起候选窗
        // 回复：TEXT <hex上屏文本>，部分提交时追加 ` REM <hex剩余拼写>`（如 telangpu 选「特」→ 特 + langpu）
        "COMMIT" => {
            let t_all = std::time::Instant::now();
            let hex = it.next().unwrap_or("");
            let idx: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            match hex_decode(hex) {
                Some(spelling) => {
                    prof_add(23, t_all);
                    let t_hide = std::time::Instant::now();
                    window::hide();
                    bar::note_input();
                    prof_add(20, t_hide);
                    let t_prep = std::time::Instant::now();
                    // 自动纠错：复用最近一次 CAND 得到的（原拼写 → 实际引擎拼写）映射
                    let eff: SharedStr = LAST_EFF
                        .lock()
                        .map(|g| {
                            if g.0.as_ref() == spelling.as_str() {
                                g.1.clone()
                            } else {
                                SharedStr::from(spelling.as_str())
                            }
                        })
                        .unwrap_or_else(|_| SharedStr::from(spelling.as_str()));
                    let cfg = load_config_fast();
                    let mut src = "native";
                    // 按最近一次排好的页面（LAST_PAGE）取词：注入词直接上屏并清组合，
                    // 引擎词按原始下标 commit_ex，符号查符号表。页面缓存缺失时现场按同规则重排一次。
                    let pick = |g: &(SharedStr, Arc<Vec<PSlot>>)| -> Option<PSlot> {
                        if g.0.as_ref() == eff.as_ref() && idx < g.1.len() { g.1.get(idx).cloned() } else { None }
                    };
                    let mut slot = LAST_PAGE.lock().ok().and_then(|g| pick(&g));
                    if slot.is_none() {
                        let c = with_engine(|r| r.candidates(&eff));
                        if let Some(c) = c {
                            if !c.items.is_empty() {
                                let _ = page_items(&eff, &c);
                            }
                        }
                        slot = LAST_PAGE.lock().ok().and_then(|g| pick(&g));
                    }
                    prof_add(12, t_prep);
                    let mut text: Option<String>;
                    let mut rest: Option<String> = None;
                    let mut phrase_expanded = false;
                    // v 键符号面板选了某个分类：回复 ENTER <hex代码>，探针把组合拼写切成该代码继续出候选
                    let mut enter: Option<String> = None;
                    // 学习门槛：真正选词前按本页展示文本判断这次是否允许 引擎 学词
                    let learning_on = cfg.learn;
                    let mut gate_word = String::new();
                    let mut gate_allow = false;
                    let mut gate_track = false;
                    match slot {
                        Some(PSlot::SymCat(code)) => {
                            src = "symcat";
                            enter = Some(code);
                            text = None;
                            with_engine(|r| r.clear());
                        }
                        Some(PSlot::VStr(s)) => {
                            // v 键符号面板分类内的符号：直接上屏内置符号数据里的文本
                            src = "vsym";
                            text = Some(s);
                        }
                        Some(PSlot::Inj(w)) => {
                            src = "inject";
                            text = Some(w);
                            with_engine(|r| r.clear());
                        }
                        Some(PSlot::Phrase { code, title }) => {
                            // 按 code 精确反查正文；标题撞车或短语已删除时退回标题，绝不展开别条
                            src = "inject";
                            phrase_expanded = true;
                            text = Some(phrase_resolve_by_code(&code).unwrap_or(title));
                            with_engine(|r| r.clear());
                        }
                        Some(PSlot::Sym(si)) => {
                            src = "symbol";
                            let extra = symbol_slice(&eff, cfg.emoji);
                            text = extra.get(si).map(|s| s.to_string());
                        }
                        Some(PSlot::Long(pi)) => {
                            // 长句补充字：上屏「前缀整句 + 该字」，剩余音节留给探针继续组合
                            src = "long";
                            // 锁内只拼出本次需要的三段文本（前缀音节串、剩余音节串、逐字兜底），
                            // 不再克隆整组音节；补充字本身是 Arc<str>，克隆只增引用计数。
                            let info = LONG_STATE.lock().ok().and_then(|g| {
                                let st = g.as_ref()?;
                                let p = st.pieces.get(pi)?;
                                let prefix_sp = st.syls.prefix(p.syl).to_string();
                                let rest_s = st.syls.suffix(p.syl + 1).to_string();
                                let fallback: String = st
                                    .syls
                                    .parts()
                                    .take(p.syl)
                                    .filter_map(|s| {
                                        correct::syllable_chars(s, 1).into_iter().next()
                                    })
                                    .collect();
                                Some((prefix_sp, rest_s, fallback, Arc::clone(&p.word)))
                            });
                            match info {
                                Some((prefix_sp, rest_s, fallback, word)) => {
                                    let prefix_text = if prefix_sp.is_empty() {
                                        String::new()
                                    } else {
                                        let t = with_engine(|r| r.candidates(&prefix_sp))
                                            .and_then(|c| c.items.into_iter().next())
                                            .unwrap_or_default();
                                        if is_han_word(&t) {
                                            t
                                        } else {
                                            // 拿不到整句候选时退回「前面各音节取首字」拼接
                                            fallback
                                        }
                                    };
                                    text = Some(format!("{}{}", prefix_text, word));
                                    rest = if rest_s.is_empty() { None } else { Some(rest_s) };
                                }
                                None => {
                                    text = None;
                                }
                            }
                            with_engine(|r| r.clear());
                        }
                        Some(PSlot::Engine(oi)) => {
                            let word = LAST_ITEMS
                                .lock()
                                .ok()
                                .and_then(|g| {
                                    if g.0.as_ref() == eff.as_ref() {
                                        g.1.get(idx).cloned()
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or_default();
                            if learning_on {
                                let t_lg = std::time::Instant::now();
                                let (allow, track) = learn_gate_plan(&eff, &word);
                                gate_word = word.clone();
                                gate_allow = allow;
                                gate_track = track;
                                prof_add(16, t_lg);
                            }
                            if !learning_on || gate_allow {
                                // 学习关闭沿用旧行为；门槛放行（旧词 / 新词第二次上屏）正常提交并学词
                                let t_ec = std::time::Instant::now();
                                let (t, r2) = with_engine(|r| r.commit_ex(&eff, oi))
                                    .unwrap_or((None, None));
                                prof_add(14, t_ec);
                                text = t;
                                rest = r2;
                            } else {
                                // 门槛不放行：安静提交，不触发 引擎 的 commit 事件（不写用户词库）
                                let t_ec = std::time::Instant::now();
                                let (t, r2) = with_engine(|r| r.commit_quiet(&eff, oi))
                                    .unwrap_or((None, None));
                                prof_add(14, t_ec);
                                match (t, r2) {
                                    (Some(p), Some(r)) => {
                                        text = Some(p);
                                        rest = Some(r);
                                    }
                                    (Some(p), None) => {
                                        text = Some(p);
                                        rest = None;
                                    }
                                    _ => {
                                        // 完整上屏：组合已清空，文本就用本页展示的这个候选词
                                        text = if word.is_empty() { None } else { Some(word.clone()) };
                                        rest = None;
                                    }
                                }
                            }
                        }
                        None => {
                            text = None;
                        }
                    }
                    if let Ok(mut g) = LAST_PAGE.lock() {
                        *g = (empty_shared(), empty_slots());
                    }
                    if let Ok(mut g) = LAST_ITEMS.lock() {
                        *g = (empty_shared(), empty_words());
                    }
                    if let Ok(mut g) = LONG_STATE.lock() {
                        *g = None;
                    }
                    if let Ok(mut g) = OVERFLOW.lock() {
                        *g = None;
                    }
                    if let Ok(mut g) = VPAGE.lock() {
                        *g = (empty_shared(), 0);
                    }
                    if let Ok(mut g) = V_PANEL.lock() {
                        *g = 0;
                    }
                    if let Ok(mut g) = V_SYM.lock() {
                        *g = (String::new(), 0);
                    }
                    // 组合结束（完整上屏 / 符号上屏 / 空槽）：清掉「正在组合」的痕迹，
                    // 避免探针未发 HIDE 时下一次单击 Shift 被误判为组合中。
                    if rest.is_none() {
                        if let Ok(mut g) = LAST_RAW.lock() {
                            *g = empty_shared();
                        }
                        if let Ok(mut g) = LAST_SPELLING.lock() {
                            *g = empty_shared();
                        }
                        if let Ok(mut g) = LAST_EFF.lock() {
                            *g = (empty_shared(), empty_shared());
                        }
                    } else if let Ok(mut g) = LAST_RAW.lock() {
                        // 部分提交：组合继续，当前拼写变为剩余部分
                        *g = SharedStr::from(rest.as_deref().unwrap_or(""));
                    }
                    // v 键符号面板选了分类：不上屏，回 ENTER <hex代码>，探针把拼写换成 v<代码> 继续出候选
                    if let Some(code) = enter {
                        log(&format!(
                            "COMMIT {:?} #{} src=symcat -> ENTER {}",
                            spelling, idx, code
                        ));
                        return (format!("ENTER {}\n", hex_encode(&code)), false);
                    }
                    if text.is_none() {
                        // 回退：清掉 Rime 组合，用演示词表取候选（没有则原拼写上屏）
                        with_engine(|r| r.clear());
                        src = "demo";
                        let list = candidates(&eff);
                        text = Some(list.get(idx).cloned().unwrap_or_else(|| eff.to_string()));
                        rest = None;
                    }
                    let mut text = text.unwrap_or_else(|| eff.to_string());
                    // 动态词频：整词上屏成功记一次（部分提交、符号、演示词表、长句补充字、短语正文都不计）
                    if rest.is_none()
                        && !phrase_expanded
                        && src != "symbol"
                        && src != "vsym"
                        && src != "demo"
                        && src != "long"
                    {
                        let t_bf = std::time::Instant::now();
                        bump_freq(&eff, &text);
                        prof_add(15, t_bf);
                    }
                    // 学习门槛记账：只对完整上屏的引擎词生效（部分提交/符号/注入/演示不算）
                    if learning_on
                        && gate_track
                        && rest.is_none()
                        && src == "native"
                        && !gate_word.is_empty()
                        && text == gate_word
                    {
                        let t_lc = std::time::Instant::now();
                        learn_gate_commit(&eff, &gate_word, gate_allow);
                        prof_add(16, t_lc);
                    }
                    // 全角开关：引擎的 full_shape 只作用于标点映射，字母/数字仍是半角。
                    // 这里在上屏前把 ASCII 可打印字符统一换成全角（空格 → 全角空格）；
                    // 自定义短语正文（含展开的日期/时间）保持原样，不被全角化。
                    let t_fw = std::time::Instant::now();
                    text = commit_text_fullwidth(text, status_now().full, phrase_expanded);
                    prof_add(17, t_fw);
                    let t_log = std::time::Instant::now();
                    // 短语正文可能很长且含个人信息，日志只记长度，不落盘正文
                    let text_for_log = if phrase_expanded {
                        format!("<phrase {} chars>", text.chars().count())
                    } else {
                        format!("{:?}", text)
                    };
                    log(&format!(
                        "COMMIT {:?} (eff={:?}) #{} src={} -> {}{}",
                        spelling,
                        eff,
                        idx,
                        src,
                        text_for_log,
                        match &rest {
                            Some(r) => format!(" rest={:?}", r),
                            None => String::new(),
                        }
                    ));
                    prof_add(18, t_log);
                    let t_resp = std::time::Instant::now();
                    let mut resp = format!("TEXT {}", hex_encode(&text));
                    if let Some(r) = rest {
                        resp.push_str(" REM ");
                        resp.push_str(&hex_encode(&r));
                    }
                    resp.push('\n');
                    prof_add(19, t_resp);
                    prof_add(11, t_all);
                    (resp, false)
                }
                None => ("ERR badarg\n".to_string(), false),
            }
        }
        // PUNCT <keysym>：标点键映射 → `TEXT <hex>`（可打印 ASCII 键码必返回文本）或 `NONE`
        // 四种开关组合统一在这里定形，不把半角/英文标点的输出丢回宿主透传：
        //   全角（full=1）           → 半角键符转全角：，．？！：；＇（）等
        //   半角 + 英文标点/英文输入 → 原样半角 ASCII：,.?!:;'()
        //   半角 + 中文标点 + 中文输入 → Rime 中文标点映射：，。？！：；‘（）（失败退回 ASCII）
        "PUNCT" => {
            let ks: i32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            match keysym_char(ks) {
                None => ("ERR badarg\n".to_string(), false),
                Some(ch) => {
                    bar::note_input();
                    let st = status_now();
                    let base = ch.to_string();
                    let cfg = load_config();
                    let sym_mid = cfg.sym_mid;
                    // 自定义标点映射优先于 Rime 默认标点与全/半角开关；未配置时走原规则
                    let custom = custom_punct_text(&cfg.punct_map, ks, sym_mid);
                    let mut t = if let Some((ref out, _)) = custom {
                        out.clone()
                    } else if st.full {
                        to_fullwidth(&base)
                    } else if st.punct || st.ascii {
                        base
                    } else {
                        match with_engine(|r| r.punct(ks)).flatten() {
                            Some(t) => t,
                            None => base,
                        }
                    };
                    // 引擎标点器 的引号配对状态会跨会话残留（clear composition 不清它），
                    // 旧实现下单独连按 " / ' 交替输出 “” / ” / “” / ”。sym_mid 开启时统一按左引号
                    // 输出，开合交给探针：左引号自动补成 “”（光标居中），光标后已有闭引号则跳过。
                    // 成对补全与居中由 sym_mid 开关统一控制，不受全角/中文标点/英文模式影响
                    // （否则开了「全角」或「标点」后按括号就不补全了）。
                    if sym_mid && custom.is_none() {
                        match t.as_str() {
                            "”" => t = "“".to_string(),
                            "’" => t = "‘".to_string(),
                            _ => {}
                        }
                    }
                    // 光标居中设置开启时：按左括号 / 左引号自动补全另一半（如 （ → （）、“ → “”），
                    // 由探针在插入后把光标移到两符号中间；关闭时只输入单个符号（光标自然在后面）。
                    let out = if custom.is_some() {
                        t.clone()
                    } else if sym_mid {
                        symbols::pair_complete(&t).unwrap_or_else(|| t.clone())
                    } else {
                        t.clone()
                    };
                    let mid = custom
                        .as_ref()
                        .map(|(_, m)| *m)
                        .unwrap_or(sym_mid && out.chars().count() == 2 && out != t);
                    log(&format!(
                        "PUNCT 0x{:X} ascii={} full={} punct={} sym_mid={} custom={} mid={} -> {:?}",
                        ks, st.ascii as u8, st.full as u8, st.punct as u8,
                        sym_mid as u8, custom.is_some() as u8, mid as u8, out
                    ));
                    // FULL 1：告诉探针当前是全角模式（不做「数字后标点保持半角」的替换）
                    let full_flag = if st.full { " FULL 1" } else { "" };
                    (
                        if mid {
                            format!("TEXT {} MID 1{}\n", hex_encode(&out), full_flag)
                        } else {
                            format!("TEXT {}{}\n", hex_encode(&out), full_flag)
                        },
                        false,
                    )
                }
            }
        }
        // SHIFTTAP <0|1>：探针在 TSF 按键事件里识别到的 Shift 单击（1=当时正在组合，
        // 拼写已由探针本地原样上屏）→ 切会话态（组合时强制英文，否则翻转中/英）
        "SHIFTTAP" => {
            let composing = it.next().unwrap_or("0") != "0";
            shift_apply_from_probe(composing);
            ("OK shift\n".to_string(), false)
        }
        "SHUTDOWN" => ("BYE\n".to_string(), true),
        _ => ("ERR unknown\n".to_string(), false),
    }
}

fn write_all(h: HANDLE, mut data: &[u8]) -> bool {
    while !data.is_empty() {
        let mut n = 0u32;
        let ok = unsafe { WriteFile(h, Some(data), Some(&mut n), None) };
        if ok.is_err() || n == 0 {
            return false;
        }
        data = &data[n as usize..];
    }
    true
}

/// 并发长连接上限（每个工作线程持有一个管道实例；探针按线程保持长连接，
/// 设置界面与基准工具也会同时连接，旧版「同一时刻只服务一个连接」已不适用）。
/// 留足余量（64）：每个宿主程序的 TSF 线程各占一条连接，32 个在高负载下容易被占满
/// 从而新连接全部 ERROR_PIPE_BUSY。
const WORKERS: usize = 64;
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

/// 管道安全描述符：允许 SYSTEM / Administrators / 所有人读写，并把强制完整性标签设为低（Low）。
/// 这样即使服务由管理员安装器拉起（高完整性进程），普通权限（中完整性）或沙盒（低完整性）
/// 的探针 / 设置界面也能连接 `\\.\pipe\zime-server`，不会出现「服务活着却谁也连不上」。
fn pipe_security() -> Option<(
    windows::Win32::Security::SECURITY_ATTRIBUTES,
    windows::Win32::Security::PSECURITY_DESCRIPTOR,
)> {
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    let sddl: Vec<u16> = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;WD)S:(ML;;NW;;;LW)"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut psd = PSECURITY_DESCRIPTOR::default();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut psd,
            None,
        )
    }
    .is_err()
    {
        return None;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: psd.0,
        bInheritHandle: windows::core::BOOL(0),
    };
    Some((sa, psd))
}

/// 工作线程：持有一个管道实例，循环「等待连接 → 逐行处理 → 断开 → 再等待」。
/// 连接之间用 DisconnectNamedPipe 复用同一实例（避免旧版 CloseHandle + 重建的撞空窗）。
fn worker(name: Arc<Vec<u16>>) {
    let sec = pipe_security();
    let h = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX,
            windows::Win32::System::Pipes::PIPE_TYPE_BYTE
                | windows::Win32::System::Pipes::PIPE_READMODE_BYTE
                | windows::Win32::System::Pipes::PIPE_WAIT
                | windows::Win32::System::Pipes::PIPE_REJECT_REMOTE_CLIENTS,
            255,
            4096,
            4096,
            0,
            sec.as_ref().map(|(sa, _)| sa as *const _),
        )
    };
    // 句柄创建时安全描述符已被系统复制，本地副本可立即释放
    if let Some((_, psd)) = sec {
        unsafe {
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(
                psd.0,
            )));
        }
    }
    if h.is_invalid() {
        let e = unsafe { windows::Win32::Foundation::GetLastError() };
        log(&format!("CreateNamedPipeW failed err={}", e.0));
        return;
    }
    let mut connerr_logged = false;
    loop {
        let connected = unsafe { ConnectNamedPipe(h, None) };
        if let Err(e) = connected {
            let win = (e.code().0 as u32) & 0xFFFF;
            // 535 = ERROR_PIPE_CONNECTED：客户端在 ConnectNamedPipe 调用前就已连上，
            // 这是**成功**（直接服务这个连接），绝不能当错误断开。旧实现把它当错误
            // DisconnectNamedPipe，反复把刚连上的客户端踢掉（连上→被断→重试→再被断），
            // 表现为服务活着但探针/设置全部连不上、每次请求卡 1.5 秒拉起新进程。
            if win != 535 {
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                }
                if win != 232 && !connerr_logged {
                    connerr_logged = true;
                    log(&format!("pipe connect error win={}", win));
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            }
        }
        let mut buf = [0u8; 4096];
        let mut acc = String::new();
        let mut linebuf = String::new();
        let mut shutdown = false;
        loop {
            let mut n = 0u32;
            let ok = unsafe { ReadFile(h, Some(&mut buf[..]), Some(&mut n), None) };
            if ok.is_err() || n == 0 {
                break;
            }
            acc.push_str(&String::from_utf8_lossy(&buf[..n as usize]));
            let mut conn_broken = false;
            while let Some(pos) = acc.find('\n') {
                // 复用行缓冲，避免每条请求新建一次 String
                linebuf.clear();
                linebuf.push_str(&acc[..=pos]);
                acc.drain(..=pos);
                let (reply, quit) = handle_line(&linebuf);
                if !write_all(h, reply.as_bytes()) {
                    conn_broken = true;
                    break;
                }
                if quit {
                    shutdown = true;
                    break;
                }
            }
            if shutdown || conn_broken {
                break;
            }
        }
        unsafe {
            let _ = DisconnectNamedPipe(h);
        }
        if shutdown {
            log("shutdown requested, exiting");
            prof_dump();
            // 缓冲日志：退出走进程级 exit，必须在此显式冲刷，否则最后 ~100ms 的日志会丢
            log_flush();
            SHUTDOWN.store(true, Ordering::SeqCst);
            unsafe {
                let _ = CloseHandle(h);
            }
            // 留时间让客户端读走 BYE，再退出整个进程（其余工作线程阻塞在 ReadFile 上）
            std::thread::sleep(std::time::Duration::from_millis(30));
            std::process::exit(0);
        }
    }
}

fn main() {
    // DPI 感知：必须在创建任何窗口之前声明。候选窗/语音胶囊都是按物理像素自绘的 GDI 窗口，
    // 不声明感知时在缩放 125%/150% 的屏幕上会被系统位图拉伸发虚；优先 Per-Monitor V2，
    // 老系统回退到进程级 DPI 感知。
    unsafe {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            let _ = SetProcessDPIAware();
        }
    }
    // 子进程继承父进程的优先级类：从脚本/低优先级外壳（如某些启动器、任务计划）拉起时
    // 会变成 BelowNormal，实测 CAND P95 从 0.29ms 恶化到 1.02ms、冷启动 172→219ms。
    // 起步时若低于 Normal 就拉回 Normal；已被设为 AboveNormal/High 的保持不动。
    unsafe {
        let cur = GetPriorityClass(GetCurrentProcess());
        if cur == BELOW_NORMAL_PRIORITY_CLASS.0 || cur == IDLE_PRIORITY_CLASS.0 {
            let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
        }
    }
    // 崩溃先落盘到 %LOCALAPPDATA%\Zime\crashes\crash-*.txt，再交给默认输出
    zime_reg::install_panic_hook("zime-server");
    let args: Vec<String> = std::env::args().collect();
    // 隐藏自检：`zime-server --panic-test` 人为 panic，用来验证崩溃报告落盘
    if args.iter().any(|a| a == "--panic-test") {
        panic!("panic-test: 人为触发的崩溃自检");
    }

    // 单实例守卫：同一时刻只允许一个常驻服务。
    // Windows 允许不同进程各自创建同名管道实例；若重复拉起（自启与首次按键竞态、
    // 基准/脚本重复启动），两个服务会并存：请求被随机分流、后启动的那个热键注册失败。
    // 已有实例在跑：最多等 1.5s（旧实例正在退出时可直接接管），仍被占用就安静退出。
    if let Ok(single) = unsafe {
        CreateMutexW(None, false, windows::core::w!("Local\\zime-server-singleton"))
    } {
        if unsafe { WaitForSingleObject(single, 0) } == WAIT_TIMEOUT
            && unsafe { WaitForSingleObject(single, 1500) } == WAIT_TIMEOUT
        {
            log("another instance is running, exiting");
            std::process::exit(0);
        }
        // HANDLE 不是 RAII 类型，不显式关闭就一直持有到进程退出，由系统释放
        let _ = single;
    }
    // 宿主辅助词表（词频/读音/单字表）后台加载尽早开始，与窗口/热键/引擎加载并行：
    // 词表读 base+8105 约 17 MB，冷读要上百毫秒；晚到首 CAND 来时才建会直接卡住首个候选。
    correct::init(&host_dict_dir());
    let name = Arc::new(wide0(PIPE_NAME));
    log(&format!(
        "server starting proto={} ver={}",
        PROTO_VERSION,
        zime_reg::display_version()
    ));
    window::set_flip_hook(window_flip);
    window::set_pin_hook(is_pinned_item);
    window::set_menu_hook(cand_menu);
    {
        // 先读一次系统无障碍偏好（减少动画 / 高对比）：此前只在 WM_SETTINGCHANGE 时刷新，
        // 冷启动若没收到该消息会沿用默认值，首帧动效/配色与系统设置不一致
        let _ = theme::refresh_system();
        let c = load_config();
        // 主题要先于两扇窗创建生效：首帧就是正确底色
        theme::set_mode(&c.theme);
        apply_style(&c);
        log(&format!(
            "theme mode={} resolved={} font={}px/{} bg={} text={}",
            theme::mode(),
            if theme::is_dark() { "dark" } else { "light" },
            c.font_px,
            c.font_weight,
            c.cand_bg,
            c.cand_text
        ));
        // 自启项每次启动对齐一次：恒写入（输入法常驻必需），被删会自动补回
        let ar = apply_autostart();
        log(&format!(
            "AUTOSTART enabled=1 ok={}",
            ar.is_ok() as u8
        ));
        window::set_orient(if c.vertical {
            window::Orient::Vertical
        } else {
            window::Orient::Horizontal
        });
    }
    window::start();
    bar::set_hook(bar_cmd);
    {
        let c = load_config();
        bar::set_view(c.vertical, c.page);
        // 状态栏固定在自己记住的位置；没拖过就用默认位置
        if c.bar_x >= 0 && c.bar_y >= 0 {
            bar::set_start_pos(Some((c.bar_x, c.bar_y)));
        }
    }
    bar::start();
    capsule::start();
    let _ = std::thread::Builder::new()
        .name("zime-ime-watch".into())
        .spawn(ime_watcher);
    {
        let c = load_config();
        hotkey::start(hotkey_action);
        let _ = apply_hotkeys(&c);
    }
    init_engine();
    voice::spawn_idle_watcher();
    let vcfg = load_config();
    if vcfg.voice_warmup {
        voice::spawn_warmup();
    } else {
        log("VOICE warmup skipped: voice_warmup=0 (lazy load on first voice input)");
    }
    spawn_update_watcher();
    // 多实例并发：每个工作线程保留一个命名管道实例，可同时服务多个客户端。
    // 引擎访问由 ENGINE 互斥串行化（引擎 非线程安全），窗口状态自带锁。
    for i in 0..WORKERS {
        let n = name.clone();
        let _ = std::thread::Builder::new()
            .name(format!("zime-worker-{}", i))
            .spawn(move || worker(n));
    }
    log(&format!("pipes ready workers={}", WORKERS));
    log_flush();
    while !SHUTDOWN.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        log_flush();
    }
    log_flush();
    std::thread::sleep(std::time::Duration::from_millis(100));
    log_flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dict_hits_and_miss() {
        assert_eq!(translate("nihao"), "你好");
        assert_eq!(translate("ZhongWen"), "中文");
        assert_eq!(translate("dsass"), "dsass");
        assert_eq!(translate(""), "");
    }

    #[test]
    fn hex_roundtrip() {
        for s in ["你好", "nihao", "", "a b"] {
            assert_eq!(hex_decode(&hex_encode(s)).as_deref(), Some(s));
        }
        assert!(hex_decode("zz").is_none());
        assert!(hex_decode("abc").is_none());
    }

    #[test]
    fn parse_updatecheck_reads_flag_and_latest() {
        let ok = format!(
            "OK updatecheck 1 latest=2.0.5 size=79042877 sha256=abcd notes={}",
            hex_encode("x")
        );
        assert_eq!(parse_updatecheck(&ok), Some((true, "2.0.5".to_string())));
        assert_eq!(
            parse_updatecheck("OK updatecheck 0 latest=2.0.4 size=0 sha256=- notes=-"),
            Some((false, "2.0.4".to_string()))
        );
        assert!(parse_updatecheck("ERR updatecheck 6162").is_none());
        assert!(parse_updatecheck("OK other").is_none());
        assert!(parse_updatecheck("").is_none());
    }

    #[test]
    fn cfg_sanitize_removes_voice_key() {
        let src = "schema=luna_pinyin\nvoice_key=sk-plaintext-secret\npage=5\n";
        let out = cfg_sanitize(src);
        assert!(out.contains("schema=luna_pinyin"));
        assert!(out.contains("page=5"));
        assert!(out.contains("voice_key=\n"));
        assert!(!out.contains("sk-plaintext-secret"));
    }

    #[test]
    fn cfg_parse_backup_accepts_and_rejects() {
        let good = format!(
            "schema=luna_pinyin\nvoice_key=\npage=5\n{}\n# FILE pinned.tsv {}\n{}\n",
            CFG_BACKUP_BEGIN,
            hex_encode("nihao\t你好\n"),
            CFG_BACKUP_END
        );
        let (cfg, data) = cfg_parse_backup(&good).expect("合法备份包应通过");
        assert!(cfg.contains("page=5"));
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].0, "pinned.tsv");
        assert_eq!(data[0].1, "nihao\t你好\n");

        // 明文密钥、非白名单文件、坏 hex、未闭合标记、END 后追加内容都必须拒绝
        assert!(cfg_parse_backup(&good.replace("voice_key=", "voice_key=sk-secret")).is_none());
        assert!(cfg_parse_backup(&good.replace("pinned.tsv", "voice_key.txt")).is_none());
        assert!(cfg_parse_backup(&good.replace("# FILE pinned.tsv ", "# FILE pinned.tsv zz")).is_none());
        assert!(cfg_parse_backup(&good.replace(CFG_BACKUP_END, "")).is_none());
        assert!(cfg_parse_backup(&format!("{}\npage=6\n", good)).is_none());
        assert!(cfg_parse_backup("schema=luna_pinyin\n").is_some(), "旧格式 config.ini 仍可导入");
    }

    #[test]
    fn atomic_write_replaces_existing() {
        let dir = std::env::temp_dir().join(format!("zime_atomic_test_{}", std::process::id()));
        let p = dir.join("sample.ini");
        atomic_write(&p, b"first\n").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "first\n");
        atomic_write(&p, b"second\n").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "second\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fullwidth_ascii() {
        assert_eq!(to_fullwidth("abc123!"), "ａｂｃ１２３！");
        assert_eq!(to_fullwidth("a b"), "ａ　ｂ");
        assert_eq!(to_fullwidth("你好4️⃣"), "你好4️⃣");
        assert_eq!(to_fullwidth(""), "");
    }

    #[test]
    fn candidates_basic() {
        let c = candidates("nihao");
        assert_eq!(c[0], "你好");
        let c = candidates("ni");
        assert_eq!(c[0], "你");
        assert!(c.contains(&"你好".to_string()), "前缀补全应包含 你好: {:?}", c);
        assert!(c.contains(&"你们".to_string()), "前缀补全应包含 你们: {:?}", c);
        assert!(c.len() <= 9);
        let c = candidates("dsass");
        assert_eq!(c, vec!["dsass".to_string()]);
        assert!(candidates("").is_empty());
        let c = candidates("shuru");
        assert_eq!(c[0], "输入");
        assert!(c.contains(&"输入法".to_string()));
    }

    #[test]
    fn im_hot_parse() {
        let v = parse_im_hot("0804:{AAA}{BBB}=ctrl+alt+1; 0804:00000409=ctrl+alt+2 ;");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "0804:{AAA}{BBB}");
        assert_eq!(v[0].1, "ctrl+alt+1");
        assert_eq!(v[1].0, "0804:00000409");
        assert_eq!(v[1].1, "ctrl+alt+2");
        assert!(parse_im_hot("").is_empty());
        assert!(parse_im_hot("bad").is_empty());
        assert!(parse_im_hot("=ctrl+alt+1").is_empty());
        assert!(parse_im_hot("0804:x=").is_empty());
    }

    #[test]
    fn protocol_basics() {
        assert!(handle_line("HELLO 5").0.starts_with("OK 5 "));
        assert!(handle_line("HELLO 3").0.starts_with("ERR version expect 5"));
        assert!(handle_line("HELLO 1").0.starts_with("ERR version"));
        assert_eq!(handle_line("PING").0, "PONG\n");
        let (r, q) = handle_line(&format!("COMMIT {}", hex_encode("nihao")));
        assert_eq!(r, format!("TEXT {}\n", hex_encode("你好")));
        // 指定候选序号：ni 的第 2 个候选是「拟」
        let (r, _) = handle_line(&format!("COMMIT {} 1", hex_encode("ni")));
        let txt = hex_decode(r.strip_prefix("TEXT ").unwrap().trim()).unwrap();
        assert_eq!(txt, "拟");
        assert!(handle_line(&format!("CAND {} 0 0 0", hex_encode("ni"))).0.starts_with("LIST "));
        assert!(handle_line("CONF").0.starts_with("CONF schema="));
        assert_eq!(handle_line("HIDE").0, "OK\n");
        assert!(!q);
        let (r, q) = handle_line("SHUTDOWN");
        assert_eq!(r, "BYE\n");
        assert!(q);
        assert_eq!(handle_line("WAT").0, "ERR unknown\n");
    }

    #[test]
    fn update_manifest_parse() {
        let sha = "a".repeat(64);
        let txt = format!(
            "# 注释\nversion=1.2.6\nfile=Zime-1.2.6-setup.exe\nsha256={}\nsize=12345\nnotes=第一行\nnotes=第二行\n",
            sha.to_uppercase()
        );
        let m = parse_update_manifest(&txt).unwrap();
        assert_eq!(m.version, "1.2.6");
        assert_eq!(m.file, "Zime-1.2.6-setup.exe");
        assert_eq!(m.sha256, sha);
        assert_eq!(m.size, 12345);
        assert_eq!(m.notes, "第一行\n第二行");
        // v 前缀被剥掉
        assert_eq!(parse_update_manifest(&txt.replace("version=1.2.6", "version=v1.2.6")).unwrap().version, "1.2.6");
        // 缺字段 / 非法字段一律拒绝
        assert!(parse_update_manifest("file=a.exe\n").is_err());
        assert!(parse_update_manifest(&format!("version=1.2.6\nfile=a.exe\nsha256=123\nsize=1\n")).is_err());
        assert!(parse_update_manifest(&format!("version=1.2.6\nfile=../a.exe\nsha256={}\nsize=1\n", sha)).is_err());
        assert!(parse_update_manifest(&format!("version=1.2.6\nsha256={}\nsize=1\n", sha)).is_err());
        assert!(parse_update_manifest(&format!("version=1.2.6\nfile=a.exe\nsha256={}\nsize=x\n", sha)).is_err());
        assert!(parse_update_manifest("").is_err());
    }

    #[test]
    fn update_version_compare() {
        assert!(version_newer("1.2.6", "1.2.5"));
        assert!(version_newer("1.3", "1.2.9"));
        assert!(version_newer("2.0.0", "1.9.9"));
        assert!(version_newer("1.2.6", "1.2"));
        assert!(!version_newer("1.2.5", "1.2.5"));
        assert!(!version_newer("1.2.9", "1.3"));
        assert!(!version_newer("", "1.2.5"));
        assert!(version_newer("1.2.6-beta", "1.2.5"));
    }

    #[test]
    fn update_download_url_resolve() {
        let m = UpdateManifest {
            file: "Zime-1.2.6-setup.exe".into(),
            ..Default::default()
        };
        assert_eq!(
            resolve_update_download_url(
                "https://u:p@cloud.example/dav/Zime/update/manifest.txt",
                &m
            ),
            "https://u:p@cloud.example/dav/Zime/update/Zime-1.2.6-setup.exe"
        );
        let m2 = UpdateManifest {
            file: "x.exe".into(),
            url: "https://mirror.example/Zime/x.exe".into(),
            ..Default::default()
        };
        assert_eq!(
            resolve_update_download_url("https://u:p@cloud.example/dav/Zime/update/manifest.txt", &m2),
            "https://mirror.example/Zime/x.exe"
        );
    }

    #[test]
    fn default_sources_are_public_github_without_credentials() {
        assert!(DEFAULT_UPDATE_URL.starts_with("https://github.com/izyw/zime/releases/latest/download/"));
        assert!(DEFAULT_VPACK_URL.starts_with("https://github.com/izyw/zime/releases/download/"));
        assert!(VPACK_DIR_URL.starts_with("https://github.com/izyw/zime/releases/download/"));
        for u in [DEFAULT_UPDATE_URL, DEFAULT_VPACK_URL, VPACK_DIR_URL] {
            assert!(!u.contains('@'), "默认源不得内嵌账号密码: {}", u);
            assert!(!u.starts_with("http://"), "默认源必须是 https");
        }
    }

    #[test]
    fn update_manifest_url_gets_mirror_sources() {
        // 默认更新清单地址必须套得上镜像候选：直连 github.com 不通时「检查更新」也有备用源
        let s = vpack_sources(DEFAULT_UPDATE_URL);
        assert_eq!(s[0], DEFAULT_UPDATE_URL, "原始地址必须排第一");
        assert!(s.len() >= 10, "应含多个镜像候选，实际 {}", s.len());
        assert!(
            s.iter().skip(1).all(|u| u.ends_with("izyw/zime/releases/latest/download/manifest.txt")),
            "镜像候选应指向同一份清单：{:?}",
            s
        );
        // 自定义 update_url（非本项目地址）只用自己的，不套镜像
        let c = "https://mirror.example/Zime/manifest.txt";
        assert_eq!(vpack_sources(c), vec![c.to_string()]);
    }

    #[test]
    fn vpack_sources_adds_mirrors_only_for_project_releases() {
        let u = "https://github.com/izyw/zime/releases/download/voicepack-2026-06-05/Zime-voicepack-streaming-2026-06-05.zip";
        let s = vpack_sources(u);
        assert_eq!(s[0], u, "原始地址必须排第一");
        assert!(s.len() >= 10, "应含多个镜像候选，实际 {}", s.len());
        let rest = u.strip_prefix("https://github.com/").unwrap();
        assert!(
            s.iter().skip(1).all(|x| x.ends_with(rest) && x != u),
            "镜像候选应指向同一个 release 文件：{:?}",
            s
        );
        // 更新安装包同样是本项目 Release 资产，也必须套同一组镜像
        let upd = "https://github.com/izyw/zime/releases/download/v1.3.2/Zime-1.3.2-setup.exe";
        let su = vpack_sources(upd);
        assert_eq!(su[0], upd, "原始地址必须排第一");
        assert_eq!(su, {
            let mut expect = vec![upd.to_string()];
            for base in [
                "https://gh-proxy.com/",
                "https://gh-proxy.org/",
                "https://hk.gh-proxy.com/",
                "https://ghfast.top/",
                "https://ghproxy.net/",
                "https://gh.llkk.cc/",
                "https://gitproxy.click/",
                "https://ghproxy.cfd/",
            ] {
                expect.push(format!("{}{}", base, upd));
            }
            expect.push("https://kkgithub.com/izyw/zime/releases/download/v1.3.2/Zime-1.3.2-setup.exe".to_string());
            expect
        });
        // 自定义/非本项目地址只用自己的，不套镜像
        let c = "https://cloud.example.com/dav/voice.zip";
        assert_eq!(vpack_sources(c), vec![c.to_string()]);
        let other = "https://github.com/someone/other/releases/download/v1/x.zip";
        assert_eq!(vpack_sources(other), vec![other.to_string()]);
    }

    #[test]
    fn vpack_can_start_only_blocks_active_running_job() {
        let now = 1_000_000u64;
        assert!(vpack_can_start(0, 0, now));
        assert!(vpack_can_start(2, now, now));
        assert!(vpack_can_start(3, now, now));
        // 正在下载且 30 秒内有进展：拒绝重复发起
        assert!(!vpack_can_start(1, now - 1_000, now));
        assert!(!vpack_can_start(1, now - (VPACK_STALE_MS - 1), now));
        // 超过 30 秒无进展：旧任务视为卡死，允许新任务接管
        assert!(vpack_can_start(1, now - VPACK_STALE_MS, now));
        assert!(vpack_can_start(1, now - VPACK_STALE_MS * 3, now));
        // progress_ms 晚于 now（时钟异常）也不能误判为停滞
        assert!(!vpack_can_start(1, now + 5_000, now));
    }

    #[test]
    fn long_pieces_rejects_non_lowercase_or_empty() {
        // 只有纯小写字母串才进入多音节补充：空串、大写、空格、数字、汉字一律拒绝
        // （不依赖词典数据，避免单测环境字典未初始化时误判）
        assert!(long_pieces("", &[], &[]).is_none());
        assert!(long_pieces("Huxiaowei", &[], &[]).is_none());
        assert!(long_pieces("hu xiao", &[], &[]).is_none());
        assert!(long_pieces("hu2", &[], &[]).is_none());
        assert!(long_pieces("胡小伟", &[], &[]).is_none());
    }

    #[test]
    fn long_pieces_double_pinyin_decodes_keycodes() {
        let words = vec!["你好".to_string()];
        // 同一键串在三套双拼下都解为 ni / hao，不再按全拼 DP 误切。
        for (schema, code) in [
            ("double_pinyin", "nihk"),
            ("double_pinyin_mspy", "nihk"),
            ("double_pinyin_flypy", "nihc"),
        ] {
            let (syls, pieces) = long_pieces_for(schema, code, &words, &[])
                .unwrap_or_else(|| panic!("{schema} {code} 应可解为双音节"));
            assert_eq!(syls.parts().collect::<Vec<_>>(), vec!["ni", "hao"], "{schema}");
            assert!(
                pieces.iter().any(|p| p.word.as_ref() == "你" && p.syl == 0),
                "{schema} 你应归首音节"
            );
            assert!(
                pieces.iter().any(|p| p.word.as_ref() == "好" && p.syl == 1),
                "{schema} 好应归次音节"
            );
        }
        // 同一键串当成全拼无法切分（不产生错误的补充字页）。
        assert!(long_pieces_for("rime_ice", "nihk", &words, &[]).is_none());
        // 双拼未完成奇数键同样拒绝。
        assert!(long_pieces_for("double_pinyin", "nih", &words, &[]).is_none());
    }

    #[test]
    fn long_pieces_includes_chars_from_candidate_words() {
        // 候选词里出现过的字（「遇晗」的「晗」）必须作为单字进对应音节的补充字表，
        // 否则词里有、翻页却没有这个单字（生僻词逐字选的典型卡点）。
        let words = vec!["遇晗".to_string(), "御寒".to_string()];
        let (syls, pieces) = long_pieces("yuhan", &words, &[]).expect("yuhan 应可拆音节");
        assert_eq!(syls.parts().collect::<Vec<_>>(), vec!["yu", "han"]);
        let han = pieces.iter().find(|p| p.word.as_ref() == "晗").expect("晗应进入补充字表");
        assert_eq!(han.syl, 1, "晗属于第二音节 han");
        let yu = pieces.iter().find(|p| p.word.as_ref() == "遇").expect("遇应进入补充字表");
        assert_eq!(yu.syl, 0, "遇属于第一音节 yu");
        assert_eq!(pieces.iter().filter(|p| p.word.as_ref() == "遇").count(), 1, "重复字只留一次");
        // 三音节：字数等于音节数的整词按位置归音节
        let words3 = vec!["鞠婧祎".to_string()];
        let (syls3, pieces3) = long_pieces("jujingyi", &words3, &[]).expect("jujingyi 应可拆音节");
        // 首页/溢出页已展示过的字不得再进补充字表（跨页去重）
        let (_, pieces_ex) = long_pieces("jujingyi", &words3, &["鞠".to_string()]).expect("jujingyi 应可拆音节");
        assert!(pieces_ex.iter().all(|p| p.word.as_ref() != "鞠"), "排除集中的字不得重复进入补充页");
        assert!(pieces_ex.iter().any(|p| p.word.as_ref() == "婧"), "未排除的字仍保留");
        assert_eq!(syls3.len(), 3);
        let jing = pieces3.iter().find(|p| p.word.as_ref() == "婧").expect("婧应进入补充字表");
        assert_eq!(jing.syl, 1, "婧属于第二音节 jing");
        assert!(pieces3.iter().all(|p| p.syl < 3));
        // 词典未加载且候选词里没有可归位的汉字时返回 None（不产生空补充表）
        assert!(long_pieces("yuhan", &["与".to_string(), "遇han".to_string()], &[]).is_none());
    }

    #[test]
    fn long_extra_pages_split_and_number() {
        // 不依赖词典：手工构造 18 个补充字、每页 7 个 → 3 页（7 / 7 / 4）
        let mk = |n: usize, tail: bool| LongState {
            spelling: SharedStr::from("zzlongtest"),
            syls: LongSyllables::from_static_parts(&["zz", "long", "test"]),
            pieces: (0..n)
                .map(|i| LongPiece { syl: i / 6, word: format!("字{}", i).into() })
                .collect(),
            page_size: 7,
            extra_page: None,
            cur_engine_page: 0,
            engine_tail_on_first: tail,
            home_taken: 0,
        };
        let st = mk(18, false);
        let (i0, s0, p0, last0) = long_extra_page(&st, 0);
        assert_eq!((i0.len(), p0, last0), (7, 1, false));
        assert_eq!(i0[0], "字0");
        assert_eq!(i0[6], "字6");
        assert!(
            s0.iter().enumerate().all(|(i, sl)| matches!(sl, PSlot::Long(j) if *j == i)),
            "每个补充字应记录来源下标 PSlot::Long(原下标)"
        );
        let (i1, s1, p1, last1) = long_extra_page(&st, 1);
        assert_eq!((i1.len(), p1, last1), (7, 2, false));
        assert_eq!(i1[0], "字7");
        assert!(matches!(s1[0], PSlot::Long(7)));
        let (i2, s2, p2, last2) = long_extra_page(&st, 2);
        assert_eq!((i2.len(), p2, last2), (4, 3, false), "引擎还有后续页时补充末页不能算尾页");
        assert_eq!((i2[0].as_str(), i2[3].as_str()), ("字14", "字17"));
        assert!(matches!(s2[3], PSlot::Long(17)));
        // 引擎只有一页（首页即尾页）：只有补充末页才是整体尾页，前面两页仍不是
        let st = mk(18, true);
        assert!(!long_extra_page(&st, 0).3);
        assert!(!long_extra_page(&st, 1).3);
        let (_, _, p2, last2) = long_extra_page(&st, 2);
        assert_eq!((p2, last2), (3, true));
        // 字数正好整除页大小：不多出空页
        let st = mk(14, true);
        let (i1, _, p1, last1) = long_extra_page(&st, 1);
        assert_eq!((i1.len(), p1, last1), (7, 2, true));
        // page_size 为 0 时按 1 处理，不除零
        let st = LongState { page_size: 0, ..mk(3, true) };
        let (i0, s0, p0, last0) = long_extra_page(&st, 0);
        assert_eq!((i0, p0, last0), (vec!["字0".into()], 1, false));
        assert!(matches!(s0[0], PSlot::Long(0)));
    }

    #[test]
    fn long_extra_pages_respect_home_taken() {
        // 首页已并入前 5 个补充字后：剩余从索引 5 起算，页数按剩余量算
        let mut st = LongState {
            spelling: SharedStr::from("zzlongtest"),
            syls: LongSyllables::from_static_parts(&["zz", "long", "test"]),
            pieces: (0..18)
                .map(|i| LongPiece { syl: i / 6, word: format!("字{}", i).into() })
                .collect(),
            page_size: 7,
            extra_page: None,
            cur_engine_page: 0,
            engine_tail_on_first: false,
            home_taken: 5,
        };
        assert_eq!(long_extra_total(&st), 2);
        let (i0, s0, p0, last0) = long_extra_page(&st, 0);
        assert_eq!((i0[0].as_str(), i0.len(), p0, last0), ("字5", 7, 1, false));
        assert!(matches!(s0[0], PSlot::Long(5)));
        let (i1, _, p1, last1) = long_extra_page(&st, 1);
        assert_eq!((i1.len(), p1, last1), (6, 2, false));
        st.home_taken = 18;
        assert_eq!(long_extra_total(&st), 0);
    }

    #[test]
    fn arrange_slots_keeps_symbols_after_words_on_later_pages() {
        // 非首页：表情/英文不占汉字位置、也不丢失——汉字词保持原顺序在前，非汉字按原顺序在后，
        // 槽位仍指向引擎原始下标（COMMIT 取词不错位）
        let c = native::Candidates {
            items: vec!["😄".into(), "中国".into(), "https".into(), "你好".into(), "🇨🇳".into()],
            page_no: 1,
            is_last_page: true,
            ..Default::default()
        };
        let (items, slots, flag, _) = arrange_slots("zzlongtest", &c);
        assert_eq!(items, vec!["中国", "你好", "😄", "https", "🇨🇳"]);
        assert!(matches!(slots[0], PSlot::Engine(1)));
        assert!(matches!(slots[1], PSlot::Engine(3)));
        assert!(matches!(slots[2], PSlot::Engine(0)));
        assert!(matches!(slots[3], PSlot::Engine(2)));
        assert!(matches!(slots[4], PSlot::Engine(4)));
        assert!(!flag, "非首页分支不额外标尾页，由调用方按引擎页码判定");
    }

    #[test]
    fn exact_symbol_codes_append_without_replacing_words() {
        // 精确符号码（si→④、yinhao→“”）追加在首页末尾，不替换任何字词候选
        let words: Vec<String> = ["四", "死", "似", "寺", "伺", "饲", "肆"].iter().map(|s| s.to_string()).collect();
        let c = native::Candidates {
            items: words.clone(),
            page_no: 0,
            is_last_page: true,
            page_size: 7,
            ..Default::default()
        };
        let (items, has_sym) = page_items("si", &c);
        assert!(has_sym);
        assert_eq!(&items[..7], &words[..], "符号不得挤掉任何字词");
        assert_eq!(&items[7..], &["4️⃣", "④"]);
        let slots = LAST_PAGE.lock().unwrap().1.clone();
        assert!(matches!(slots[7], PSlot::Sym(0)));
        assert!(matches!(slots[8], PSlot::Sym(1)));

        let words2: Vec<String> = ["引号", "一号", "一号店", "音频", "银号", "引好", "音号"]
            .iter().map(|s| s.to_string()).collect();
        let c2 = native::Candidates {
            items: words2.clone(),
            page_no: 0,
            is_last_page: true,
            page_size: 7,
            ..Default::default()
        };
        let (items2, has_sym2) = page_items("yinhao", &c2);
        assert!(has_sym2);
        let mut a = items2[..7].to_vec();
        a.sort();
        let mut b = words2.clone();
        b.sort();
        assert_eq!(a, b, "符号不得挤掉任何字词");
        assert_eq!(items2[7], "“”");
        assert_eq!(items2.len(), 7 + EXTRA_SYM_ON_HOME);
    }

    #[test]
    fn apply_rank_order_keeps_items_and_orig_aligned() {
        let items = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let orig = vec![2usize, 0, 1];
        let (it, og) = apply_rank_order(&items, &orig, &[2, 0, 1]);
        assert_eq!(it, vec!["c", "a", "b"]);
        assert_eq!(og, vec![1, 2, 0]);
    }

    #[test]
    fn rank_items_hash_is_sensitive_to_content_and_gen_moves() {
        let a = vec!["你好".to_string(), "拟好".to_string()];
        let b = vec!["你好".to_string(), "泥嚎".to_string()];
        assert_ne!(rank_items_hash(&a), rank_items_hash(&b));
        assert_eq!(rank_items_hash(&a), rank_items_hash(&a.clone()));
        let g0 = RANK_GEN.load(Ordering::SeqCst);
        bump_rank_gen();
        assert!(RANK_GEN.load(Ordering::SeqCst) > g0);
    }

    #[test]
    fn phrase_norm_validation() {
        assert_eq!(phrase_code_norm(" DZ ").as_deref(), Some("dz"));
        assert_eq!(phrase_code_norm("a1b2").as_deref(), Some("a1b2"));
        assert_eq!(phrase_code_norm(""), None);
        assert_eq!(phrase_code_norm("   "), None);
        assert_eq!(phrase_code_norm("a-b"), None);
        assert_eq!(phrase_code_norm("中文"), None);
        assert_eq!(phrase_code_norm(&"a".repeat(33)), None);
        assert_eq!(phrase_code_norm(&"a".repeat(32)).map(|x| x.len()), Some(32));
        assert_eq!(phrase_text_norm(" 你好 ").as_deref(), Some("你好"));
        assert_eq!(phrase_text_norm(""), None);
        assert_eq!(phrase_text_norm("   "), None);
        assert_eq!(phrase_text_norm("a\tb"), None);
        assert_eq!(phrase_text_norm("a\0b"), None);
        assert_eq!(phrase_text_norm("a\nb").as_deref(), Some("a\nb"));
        assert_eq!(phrase_text_norm("a\\nb").as_deref(), Some("a\nb"));
        assert_eq!(phrase_text_norm("a\r\nb").as_deref(), Some("a\nb"));
        assert_eq!(phrase_text_norm(&"字".repeat(1001)), None);
        assert_eq!(phrase_text_norm(&"字".repeat(1000)).map(|x| x.chars().count()), Some(1000));
    }

    #[test]
    fn phrase_multiline_title_expand_and_roundtrip() {
        let body = "北京市海淀区\\n中关村大街 1 号\\n日期：{date} {time}";
        let norm = phrase_text_norm(body).unwrap();
        assert_eq!(norm, "北京市海淀区\n中关村大街 1 号\n日期：{date} {time}");
        assert_eq!(phrase_title(&norm), "北京市海淀区");
        assert_eq!(phrase_title(&"字".repeat(30)), format!("{}…", "字".repeat(24)));
        let expanded = phrase_expand(&norm);
        assert!(expanded.contains("北京市海淀区\n中关村大街 1 号"));
        assert!(!expanded.contains("{date}"));
        assert!(!expanded.contains("{time}"));
        assert_eq!(phrase_decode(&phrase_encode(&norm)), norm);
        assert!(!phrase_encode(&norm).contains('\n'));
        // 变量展开不触碰剪贴板，不支持 {clipboard}
        assert_eq!(phrase_expand("剪贴板={clipboard}"), "剪贴板={clipboard}");
    }

    #[test]
    fn phrase_resolve_by_code_avoids_title_collision() {
        let old = PHRASES.lock().unwrap().clone();
        *PHRASES.lock().unwrap() = Some(Arc::new(vec![
            ("addr1".into(), "常用地址\n北京".into()),
            ("addr2".into(), "常用地址\n上海".into()),
        ]));
        assert_eq!(phrase_resolve_by_code("addr2").unwrap(), "常用地址\n上海");
        assert_eq!(phrase_resolve_by_code("ADDR1").unwrap(), "常用地址\n北京");
        assert!(phrase_resolve_by_code("missing").is_none());
        *PHRASES.lock().unwrap() = old;
    }

    #[test]
    fn fullwidth_skips_expanded_phrase_body() {
        assert_eq!(
            commit_text_fullwidth("日期：2026-12-26".into(), true, true),
            "日期：2026-12-26"
        );
        assert_eq!(
            commit_text_fullwidth("日期：2026-12-26".into(), false, true),
            "日期：2026-12-26"
        );
        assert_eq!(
            commit_text_fullwidth("hello, world".into(), true, false),
            "ｈｅｌｌｏ，\u{3000}ｗｏｒｌｄ"
        );
        assert_eq!(
            commit_text_fullwidth("hello, world".into(), false, false),
            "hello, world"
        );
    }

    #[test]
    fn rank_cache_key_tracks_config_gen() {
        let items = vec!["你好".to_string()];
        let k1 = rank_cache_key("nihao", &items, 1, 1);
        assert_eq!(k1, rank_cache_key("nihao", &items, 1, 1));
        assert_ne!(k1, rank_cache_key("nihao", &items, 1, 2));
        assert_ne!(k1, rank_cache_key("nihao", &items, 2, 1));
        assert_ne!(k1, rank_cache_key("nihai", &items, 1, 1));
        assert_ne!(k1, rank_cache_key("nihao", &["你好吗".to_string()], 1, 1));
    }

    #[test]
    fn punct_map_from_config_recovers_hex() {
        // 明文配置（正常路径）
        assert_eq!(punct_map_from_config("34=「」;39=『』"), "34=「」;39=『』");
        // V1.6.2 设置端曾把协议用的 hex 串直接写盘：读回时解码恢复，不再永久失效
        assert_eq!(punct_map_from_config(&hex_encode("34=「」")), "34=「」");
        assert_eq!(punct_map_from_config(""), "");
        assert_eq!(punct_map_from_config("garbage"), "");
    }

    #[test]
    fn custom_punct_map_parses_and_resolves() {
        assert_eq!(
            canon_punct_map("39=『』;34=「」;34=【】;bad=xx;99=；"),
            "34=【】;39=『』"
        );
        // Shift+'（keysym 34）自定义为「」：成对居中
        assert_eq!(custom_punct_text("34=「」", 34, true), Some(("「」".into(), true)));
        // 只填左半「：自动补成「」并居中
        assert_eq!(custom_punct_text("34=「", 34, true), Some(("「」".into(), true)));
        // 关闭成对居中：原样输出用户设定
        assert_eq!(custom_punct_text("34=「」", 34, false), Some(("「」".into(), false)));
        assert_eq!(custom_punct_text("34=「", 34, false), Some(("「".into(), false)));
        // 非成对符号不居中
        assert_eq!(custom_punct_text("46=……", 46, true), Some(("……".into(), false)));
        // 未配置的键返回 None，走默认标点规则
        assert_eq!(custom_punct_text("34=「」", 46, true), None);
    }

    #[test]
    fn punct_map_accepts_all_keyboard_symbol_keysyms() {
        // 主键盘可打出的全部符号 keysym（ASCII 0x21..=0x7E 非字母数字）都要能解析，
        // 设置端下拉新增的按键（Shift + 数字、- = + _ | & ^ 等）不因 keysym 白名单被丢弃
        for b in 0x21u8..=0x7E {
            if b.is_ascii_alphanumeric() {
                continue;
            }
            let ks = b as i32;
            let map = format!("{}=※", ks);
            assert_eq!(
                custom_punct_text(&map, ks, false),
                Some(("※".into(), false)),
                "keysym {} 应被接受",
                ks
            );
        }
        // 字母、数字 keysym 仍拒绝（避免与普通输入冲突）
        assert_eq!(parse_punct_map("65=x;48=y"), Vec::<(i32, String)>::new());
    }
}


#[cfg(test)]
mod short_reorder_tests {
    use super::*;

    fn mk(texts: &[&str]) -> (Vec<String>, Vec<PSlot>) {
        (texts.iter().map(|s| s.to_string()).collect(), (0..texts.len()).map(PSlot::Engine).collect())
    }

    #[test]
    fn promotes_frequent_word_and_swaps_slots() {
        let (mut items, mut slots) = mk(&["选修", "选秀", "选", "玄", "宣"]);
        let freq = |w: &str| match w {
            "选修" => (0, 0, false, 0),
            "选秀" => (200, 0, false, 0),
            _ => (0, 0, false, 0),
        };
        reorder_short_word_slice(&mut items, &mut slots, &freq);
        assert_eq!(items[0], "选秀");
        assert_eq!(slots[0], PSlot::Engine(1));
        assert_eq!(items[1], "选修");
        assert_eq!(slots[1], PSlot::Engine(0));
    }

    #[test]
    fn domain_fallback_when_base_unknown() {
        let (mut items, mut slots) = mk(&["挡位", "当为", "档位", "党委"]);
        let freq = |w: &str| match w {
            "党委" => (10, 47, false, 47),
            "挡位" => (0, 0, false, 0),
            _ => (0, 0, false, 0),
        };
        reorder_short_word_slice(&mut items, &mut slots, &freq);
        assert_eq!(items[0], "党委");
        assert_eq!(slots[0], PSlot::Engine(3));
    }

    #[test]
    fn common_base_word_not_displaced() {
        let (mut items, mut slots) = mk(&["选秀", "选修"]);
        let freq = |w: &str| if w == "选秀" { (500, 0, false, 0) } else { (9999, 0, false, 0) };
        reorder_short_word_slice(&mut items, &mut slots, &freq);
        assert_eq!(items[0], "选秀");
        assert_eq!(slots[0], PSlot::Engine(0));
    }

    #[test]
    fn pinned_item_check_is_separate_from_slice_reorder() {
        // wrapper 层会在 is_pinned_item 为真时直接返回；纯 slice 只处理显式传入的候选。
        let (mut items, mut slots) = mk(&["你号", "你好"]);
        let freq = |w: &str| if w == "你号" { (0, 0, false, 0) } else { (9999, 0, false, 0) };
        reorder_short_word_slice(&mut items, &mut slots, &freq);
        assert_eq!(items[0], "你好"); // 模拟未经过 pinned 门控的极端情形
        assert_eq!(slots[0], PSlot::Engine(1));
    }
    #[test]
    fn english_exact_variants_only_for_non_pinyin_words() {
        let empty: Vec<String> = vec![];
        assert_eq!(english_exact_variants("okr", &empty), vec!["okr", "Okr", "OKR"]);
        assert_eq!(english_exact_variants("hello", &empty), vec!["hello", "Hello", "HELLO"]);
        // 拼音前缀（含半截拼音）不注入英文变体，避免打断中文输入
        assert!(english_exact_variants("zhongg", &empty).is_empty());
        assert!(english_exact_variants("bug", &empty).is_empty());
        // 已有精确英文候选（大小写不敏感）也不重复补
        let has = vec!["PDF".to_string()];
        assert!(english_exact_variants("pdf", &has).is_empty());
    }

}
