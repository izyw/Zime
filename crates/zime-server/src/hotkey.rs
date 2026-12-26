//! 全局快捷键：默认 `Alt+Ctrl+A` 框选截图、`Ctrl+Shift+F` 简繁切换；
//! 另提供中/英、全/半角、中英标点、显示/隐藏状态栏、打开设置五个可选热键（默认关闭）。
//!
//! `RegisterHotKey` 把热键消息投递到注册线程的消息队列，所以这里单独起一个线程跑
//! `GetMessageW` 循环。键位与开关由 `apply()` 从别的线程写入共享状态，再用
//! `PostThreadMessageW(WM_APP_RELOAD)` 唤醒本线程按最新配置注册/注销；调用方在
//! `apply()` 里等到本线程给出结果（注册失败 = 被别的程序占用），设置界面据此提示。
//!
//! 键位字符串统一为 `修饰键+键`（如 `ctrl+alt+a`、`ctrl+shift+f8`），
//! 修饰键顺序固定 ctrl → alt → shift → win，键为 a-z / 0-9 / f1-f24 / 少量命名键。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW,
    TranslateMessage, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN,
    WM_SYSKEYDOWN,
};

/// 单击 Shift（按下到松开期间没按过其它键、持续不超过该时长）切换中/英文。
const SHIFT_TAP_MAX_MS: u32 = 600;

/// 「单击 Shift」判定状态机（时间取 `KBDLLHOOKSTRUCT.time`，毫秒）。
/// - 松开事件必须配对本侧按下事件：锁屏 / 会话切换 / 睡眠唤醒时可能只收到一个孤立的
///   Shift 抬起（按下发生在安全桌面或休眠前被吞），此前这种孤立抬起也会进入结算，在
///   `used == false` 时被误判成单击，闲置几分钟解锁后输入法就自动切到英文。现在孤立
///   抬起只清状态、不触发。
/// - 每次按下都刷新时间戳：上一次松开丢失留下的位不会沿用旧时间。
struct ShiftTap {
    /// bit0 = 左 Shift（或通用 VK_SHIFT 0x10），bit1 = 右 Shift
    mask: u32,
    /// 本轮 Shift 期间按过别的键 / 同时按着 Ctrl·Alt·Win（组合键，不算单击）
    used: bool,
    down_ms: u32,
    /// 最近一次触发单击时松开事件的 flags（`KBDLLHOOKSTRUCT.flags`；0x10 = 注入事件，排查用）
    last_flags: u32,
}

impl ShiftTap {
    const fn new() -> Self {
        Self { mask: 0, used: false, down_ms: 0, last_flags: 0 }
    }

    /// 处理一个 Shift 按下/松开事件，返回 true 表示「单击 Shift」成立、应切换中/英文。
    fn shift_event(
        &mut self,
        right: bool,
        down: bool,
        time_ms: u32,
        flags: u32,
        mods_held: bool,
    ) -> bool {
        let bit: u32 = if right { 2 } else { 1 };
        if down {
            let old = self.mask;
            self.mask |= bit;
            if old == 0 {
                self.used = mods_held;
            }
            self.down_ms = time_ms;
            false
        } else {
            let old = self.mask;
            self.mask &= !bit;
            if old & !bit != 0 {
                return false; // 另一个 Shift 还按着，等它松开再结算
            }
            self.mask = 0;
            let used = self.used;
            self.used = true;
            let paired = old & bit != 0;
            let dur = time_ms.wrapping_sub(self.down_ms);
            if paired && !used && dur <= SHIFT_TAP_MAX_MS {
                self.last_flags = flags;
                return true;
            }
            false
        }
    }

    /// 非 Shift 键按下（Shift 按着时）：本轮按组合键用，不算单击。
    fn other_key_down(&mut self) {
        if self.mask != 0 {
            self.used = true;
        }
    }
}

static SHIFT_TAP: Mutex<ShiftTap> = Mutex::new(ShiftTap::new());
static SHIFT_TAP_FN: OnceLock<fn()> = OnceLock::new();

/// 最近一次触发 Shift 单击切换时的键盘事件 flags（`0x10` = 注入事件，`0x02` = 低完整性注入）。
pub fn last_shift_tap_flags() -> u32 {
    SHIFT_TAP.lock().map(|s| s.last_flags).unwrap_or(0)
}

/// 低级键盘钩子：只做极轻量的状态记录，识别「Shift 单击」后丢后台线程切换中/英文。
/// 钩子装在热键线程上（该线程有 GetMessageW 消息循环），收到别的键按下就把本次 Shift 标成组合键。
unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    let vk = kb.vkCode;
    let msg = wparam.0 as u32;
    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_shift = matches!(vk, 0xA0 | 0xA1 | 0x10);
    if is_shift {
        let mods_held = down
            && unsafe {
                (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0x5B) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0x5C) as u16 & 0x8000) != 0
            };
        let tap = SHIFT_TAP
            .lock()
            .map(|mut s| s.shift_event(vk == 0xA1, down, kb.time, kb.flags.0, mods_held))
            .unwrap_or(false);
        if tap {
            if let Some(f) = SHIFT_TAP_FN.get() {
                let f = *f;
                let _ = std::thread::Builder::new()
                    .name("zime-shift-tap".into())
                    .spawn(move || f());
            }
        }
    } else if down {
        if let Ok(mut s) = SHIFT_TAP.lock() {
            s.other_key_down();
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// 热键 ID 基址：第 i 个动作用 `ID_BASE + i`（HWND 为空时线程内唯一即可）。
const ID_BASE: i32 = 100;
/// 自定义消息：键位或开关变化，让热键线程重新注册。
const WM_APP_RELOAD: u32 = 0x8001;

pub const DEFAULT_SHOT: &str = "ctrl+alt+a";
pub const DEFAULT_TRAD: &str = "ctrl+shift+f";
pub const DEFAULT_ASCII: &str = "ctrl+alt+e";
pub const DEFAULT_FULL: &str = "ctrl+alt+f";
pub const DEFAULT_PUNCT: &str = "ctrl+alt+h";
pub const DEFAULT_BAR: &str = "ctrl+alt+b";
pub const DEFAULT_SETTINGS: &str = "ctrl+alt+s";
pub const DEFAULT_VOICE: &str = "ctrl+alt+v";

/// 可配置的全局动作数量（顺序与 `ACTS`、设置界面热键列表一致）。
pub const N: usize = 8;

/// 一个可配置的全局动作：`id` 用于配置键 `hot_<id>` / `hot_<id>_key` 与日志。
pub struct Act {
    pub id: &'static str,
    pub default_on: bool,
    pub default_key: &'static str,
}

pub const ACTS: [Act; N] = [
    Act { id: "shot", default_on: true, default_key: DEFAULT_SHOT },
    Act { id: "trad", default_on: true, default_key: DEFAULT_TRAD },
    Act { id: "ascii", default_on: false, default_key: DEFAULT_ASCII },
    Act { id: "full", default_on: false, default_key: DEFAULT_FULL },
    Act { id: "punct", default_on: false, default_key: DEFAULT_PUNCT },
    Act { id: "bar", default_on: false, default_key: DEFAULT_BAR },
    Act { id: "settings", default_on: false, default_key: DEFAULT_SETTINGS },
    // 语音听写：按住说话、松开提交、Esc 取消。模型与语音包尚未随安装包发布，
    // 默认关闭；用户在设置里勾选（或在配置里打开）后才占用按键。
    Act { id: "voice", default_on: false, default_key: DEFAULT_VOICE },
];

/// 动作 id → 下标。
pub fn index_of(id: &str) -> Option<usize> {
    ACTS.iter().position(|a| a.id == id)
}

/// 一条解析后的热键：修饰键位（不含 MOD_NOREPEAT）、虚拟键码、规范写法。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Hot {
    pub mods: u32,
    pub vk: u32,
    pub canonical: String,
}

fn key_of(tok: &str) -> Option<u32> {
    if tok.len() == 1 {
        let b = tok.as_bytes()[0];
        if b.is_ascii_alphabetic() {
            return Some(b.to_ascii_uppercase() as u32);
        }
        if b.is_ascii_digit() {
            return Some(b as u32);
        }
        return None;
    }
    if let Some(rest) = tok.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
        return None;
    }
    let vk = match tok {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" => 0x0D,
        "insert" => 0x2D,
        "delete" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pgup" => 0x21,
        "pgdn" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        _ => return None,
    };
    Some(vk)
}

/// 解析 `ctrl+alt+a` 这类写法。顺序任意、大小写不敏感；至少需要一个修饰键。
pub fn parse(spec: &str) -> Option<Hot> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut key: Option<String> = None;
    for raw in spec.split('+') {
        let t = raw.trim().to_ascii_lowercase();
        if t.is_empty() {
            continue;
        }
        match t.as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "win" | "windows" | "super" | "meta" => win = true,
            _ => {
                if key.is_some() {
                    return None; // 出现两个主键
                }
                key_of(&t)?;
                key = Some(t);
            }
        }
    }
    let k = key?;
    if !(ctrl || alt || shift || win) {
        return None;
    }
    let vk = key_of(&k)?;
    let mut mods = 0u32;
    let mut parts: Vec<&str> = Vec::new();
    if ctrl {
        mods |= MOD_CONTROL.0;
        parts.push("ctrl");
    }
    if alt {
        mods |= MOD_ALT.0;
        parts.push("alt");
    }
    if shift {
        mods |= MOD_SHIFT.0;
        parts.push("shift");
    }
    if win {
        mods |= MOD_WIN.0;
        parts.push("win");
    }
    parts.push(&k);
    Some(Hot { mods, vk, canonical: parts.join("+") })
}

/// 规范化写法；非法返回 None。
pub fn normalize(spec: &str) -> Option<String> {
    parse(spec).map(|h| h.canonical)
}

#[derive(Clone)]
struct Shared {
    on: [bool; N],
    spec: [String; N],
    /// 输入法切换热键（输入法标识, 键位），槽位号 = N + 下标
    im: Vec<(String, String)>,
    seq: u64,
    done_seq: u64,
    /// 长度 = N + im.len()；每槽是否可用（关掉 / 未配置视为可用）
    ok: Vec<bool>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    on: [false; N],
    spec: [const { String::new() }; N],
    im: Vec::new(),
    seq: 0,
    done_seq: 0,
    ok: Vec::new(),
});
static CVAR: Condvar = Condvar::new();
static TID: AtomicU32 = AtomicU32::new(0);
/// 探测外部热键占用时与热键线程注册循环互斥，避免同时争抢同一组合。
static PROBE_LOCK: Mutex<()> = Mutex::new(());
/// 临时探测用的热键 ID（与 ID_BASE..ID_BASE+N+im.len() 不重叠）。
const PROBE_ID: i32 = ID_BASE - 1;

fn lock_shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// 应用所有热键（含输入法切换热键），并等待注册结果。
/// `im` 为 (输入法标识, 键位) 列表，槽位在固定动作之后；
/// 返回长度 N + im.len() 的可用性数组：关掉 / 未配置视为可用，开启但被占用或写法非法为 false。
pub fn apply_all(on: &[bool; N], specs: &[String; N], im: &[(String, String)]) -> Vec<bool> {
    let total = N + im.len();
    let seq = {
        let mut s = lock_shared();
        s.on = *on;
        for i in 0..N {
            s.spec[i] = specs[i].clone();
        }
        s.im = im.to_vec();
        s.seq += 1;
        s.seq
    };
    let tid = TID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_APP_RELOAD, WPARAM(0), LPARAM(0));
        }
    }
    let mut s = lock_shared();
    let deadline = Instant::now() + Duration::from_millis(1500);
    while s.done_seq < seq {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let (g, _) = CVAR.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner());
        s = g;
    }
    if s.done_seq >= seq && s.ok.len() == total {
        s.ok.clone()
    } else {
        vec![false; total]
    }
}

/// 只读探测某组快捷键当前是否被占用，不改动任何已有热键。
/// 返回：0 = 空闲可用，1 = 被其他程序占用，2 = 已被本服务注册，3 = 写法非法。
pub fn probe(spec: &str) -> u8 {
    let Some(h) = parse(spec) else {
        return 3;
    };
    let _guard = PROBE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    {
        let s = lock_shared();
        for i in 0..N {
            if s.on[i]
                && parse(&s.spec[i])
                    .map(|x| x.canonical == h.canonical)
                    .unwrap_or(false)
            {
                return 2;
            }
        }
        for (_, key) in &s.im {
            if parse(key).map(|x| x.canonical == h.canonical).unwrap_or(false) {
                return 2;
            }
        }
    }
    unsafe {
        let r = RegisterHotKey(
            None,
            PROBE_ID,
            HOT_KEY_MODIFIERS(h.mods | MOD_NOREPEAT.0),
            h.vk,
        );
        if r.is_ok() {
            let _ = UnregisterHotKey(None, PROBE_ID);
            0
        } else {
            1
        }
    }
}

/// 第 j 个输入法切换热键当前对应的输入法标识（热键回调里按槽位查）。
pub fn im_spec(j: usize) -> Option<String> {
    let s = lock_shared();
    s.im.get(j).map(|(spec, _)| spec.clone())
}

/// 槽位日志名：固定动作取 `ACTS` 的 id，输入法切换槽按序号标注。
fn slot_label(idx: usize) -> String {
    if idx < N {
        ACTS[idx].id.to_string()
    } else {
        format!("im{}", idx - N)
    }
}

/// 启动热键线程。`on_act` 是动作回调，参数为槽位号：小于 `N` 时是 `ACTS` 里的下标，
/// 大于等于 `N` 时是输入法切换槽位（`N + j`，用 `im_spec(j)` 取对应输入法）；
/// `on_shift_tap` 是 Shift 单击回调。
pub fn start(on_act: fn(usize), on_shift_tap: fn()) {
    let _ = SHIFT_TAP_FN.set(on_shift_tap);
    let _ = std::thread::Builder::new()
        .name("zime-hotkey".into())
        .spawn(move || unsafe {
            TID.store(GetCurrentThreadId(), Ordering::SeqCst);
            // 低级键盘钩子：识别 Shift 单击切换中/英文。钩子句柄随线程存活。
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0);
            match &hook {
                Ok(h) => crate::log(&format!("HOTKEY shift-tap hook ok hhook=0x{:X}", h.0 as usize)),
                Err(e) => crate::log(&format!("HOTKEY shift-tap hook fail err={}", e)),
            }
            // 当前已注册的键位（None = 未注册）；槽位：固定动作 0..N，输入法切换 N..
            let mut reg: Vec<Option<Hot>> = Vec::new();
            let mut last_done: u64 = 0;
            loop {
                // ---- 同步：把共享状态落实为注册/注销
                let (want, seq) = {
                    let s = lock_shared();
                    let mut want: Vec<Option<Hot>> = vec![None; N + s.im.len()];
                    for i in 0..N {
                        if s.on[i] {
                            want[i] = parse(&s.spec[i]);
                        }
                    }
                    for (j, (_, key)) in s.im.iter().enumerate() {
                        want[N + j] = parse(key);
                    }
                    (want, s.seq)
                };
                if seq != last_done {
                    let _probe_guard = PROBE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    // 槽位数量变了（输入法增删）：全部注销后按新表重来
                    if want.len() != reg.len() {
                        for (i, r) in reg.iter().enumerate() {
                            if r.is_some() {
                                let _ = UnregisterHotKey(None, ID_BASE + i as i32);
                            }
                        }
                        reg = vec![None; want.len()];
                    }
                    let mut ok = vec![true; want.len()];
                    for i in 0..want.len() {
                        if want[i] == reg[i] {
                            // 两边都未注册（关闭 / 未配置）或都已按同一键位注册：可用
                            ok[i] = true;
                            continue;
                        }
                        let id = ID_BASE + i as i32;
                        if reg[i].is_some() {
                            let _ = UnregisterHotKey(None, id);
                            crate::log(&format!("HOTKEY {} unregistered", slot_label(i)));
                        }
                        reg[i] = None;
                        if let Some(h) = &want[i] {
                            let r = RegisterHotKey(
                                None,
                                id,
                                HOT_KEY_MODIFIERS(h.mods | MOD_NOREPEAT.0),
                                h.vk,
                            );
                            let registered = r.is_ok();
                            crate::log(&format!(
                                "HOTKEY {} register ok={} spec={}",
                                slot_label(i),
                                registered,
                                h.canonical
                            ));
                            if registered {
                                reg[i] = Some(h.clone());
                            }
                            ok[i] = registered;
                        }
                    }
                    last_done = seq;
                    {
                        let mut s = lock_shared();
                        s.done_seq = seq;
                        s.ok = ok;
                    }
                    CVAR.notify_all();
                }
                // ---- 等消息：窗口消息（截图遮罩窗）分发给 wndproc，其余是自己线程的消息
                let mut msg = MSG::default();
                let ret = GetMessageW(&mut msg, None, 0, 0);
                if ret.0 <= 0 {
                    break; // 收到 WM_QUIT 或出错
                }
                if !msg.hwnd.0.is_null() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    continue;
                }
                if msg.message == WM_HOTKEY {
                    let id = msg.wParam.0 as i32;
                    let idx = id - ID_BASE;
                    let total = N + lock_shared().im.len();
                    if idx >= 0 && (idx as usize) < total {
                        on_act(idx as usize);
                    }
                }
            }
        });
    // 等热键线程存好 TID：主线程紧接着 apply() 时要给它发 WM_APP_RELOAD
    for _ in 0..200 {
        if TID.load(Ordering::SeqCst) != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_defaults() {
        assert_eq!(normalize("ctrl+alt+a").as_deref(), Some("ctrl+alt+a"));
        assert_eq!(normalize("Alt+Control+A").as_deref(), Some("ctrl+alt+a"));
        assert_eq!(normalize("ctrl+shift+f").as_deref(), Some("ctrl+shift+f"));
        assert_eq!(normalize("shift+ctrl+f8").as_deref(), Some("ctrl+shift+f8"));
        assert_eq!(normalize("win+alt+space").as_deref(), Some("alt+win+space"));
        let h = parse("ctrl+alt+a").unwrap();
        assert_eq!(h.vk, b'A' as u32);
        assert_eq!(h.mods, MOD_CONTROL.0 | MOD_ALT.0);
        assert_eq!(parse("ctrl+shift+f").unwrap().vk, b'F' as u32);
    }

    #[test]
    fn parse_rejects_bad() {
        assert!(parse("a").is_none()); // 没有修饰键
        assert!(parse("ctrl").is_none()); // 没有主键
        assert!(parse("ctrl+a+b").is_none()); // 两个主键
        assert!(parse("ctrl+f0").is_none());
        assert!(parse("ctrl+f25").is_none());
        assert!(parse("ctrl+?").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn shift_tap_single_click_triggers() {
        let mut s = ShiftTap::new();
        assert!(!s.shift_event(false, true, 1000, 0, false));
        assert!(s.shift_event(false, false, 1080, 0, false));
        assert_eq!(s.last_flags, 0);
        // 右 Shift 同样算单击
        assert!(!s.shift_event(true, true, 2000, 0, false));
        assert!(s.shift_event(true, false, 2040, 0, false));
    }

    #[test]
    fn shift_tap_long_or_with_modifier_is_not_click() {
        let mut s = ShiftTap::new();
        // 按住超过 600ms
        assert!(!s.shift_event(false, true, 1000, 0, false));
        assert!(!s.shift_event(false, false, 1701, 0, false));
        // 按 Shift 时同时按着 Ctrl / Alt / Win
        assert!(!s.shift_event(false, true, 2000, 0, true));
        assert!(!s.shift_event(false, false, 2050, 0, false));
    }

    #[test]
    fn shift_tap_other_key_breaks_click() {
        let mut s = ShiftTap::new();
        assert!(!s.shift_event(false, true, 1000, 0, false));
        s.other_key_down();
        assert!(!s.shift_event(false, false, 1050, 0, false));
        // 松开后再来一次干净单击仍有效
        assert!(!s.shift_event(false, true, 3000, 0, false));
        assert!(s.shift_event(false, false, 3030, 0, false));
    }

    #[test]
    fn shift_tap_orphan_release_is_ignored() {
        // 锁屏 / 睡眠唤醒时可能只有抬起没有按下（按下发生在安全桌面或丢失）：
        // 不能误判成单击把输入法切到英文；之后正常单击仍应生效。
        let mut s = ShiftTap::new();
        assert!(!s.shift_event(false, false, 5000, 0, false));
        // 连续多次孤立抬起也不触发
        assert!(!s.shift_event(true, false, 5100, 0, false));
        assert!(!s.shift_event(false, true, 9000, 0, false));
        assert!(s.shift_event(false, false, 9040, 0, false));
    }

    #[test]
    fn shift_tap_two_shifts_settle_on_last_release() {
        let mut s = ShiftTap::new();
        assert!(!s.shift_event(false, true, 1000, 0, false));
        assert!(!s.shift_event(true, true, 1020, 0, false));
        // 右 Shift 先松开，左 Shift 还按着 → 先不结算
        assert!(!s.shift_event(true, false, 1060, 0, false));
        // 左 Shift 松开才结算（时长按最近一次按下 1020 算起）
        assert!(s.shift_event(false, false, 1100, 0, false));
    }

    #[test]
    fn shift_tap_records_injected_flag() {
        let mut s = ShiftTap::new();
        assert!(!s.shift_event(false, true, 1000, 0, false));
        // 注入的按下+抬起（flags=0x10）：照常识别为单击，但把 flags 记下来便于排查
        assert!(s.shift_event(false, false, 1030, 0x10, false));
        assert_eq!(s.last_flags, 0x10);
    }

    #[test]
    fn actions_are_distinct() {
        for i in 0..N {
            assert!(normalize(ACTS[i].default_key).is_some(), "{} 默认键位非法", ACTS[i].id);
            assert_eq!(index_of(ACTS[i].id), Some(i));
            for j in 0..i {
                assert_ne!(ACTS[i].id, ACTS[j].id);
                assert_ne!(ACTS[i].default_key, ACTS[j].default_key);
            }
        }
    }

    #[test]
    fn probe_rejects_invalid_and_does_not_steal_hotkey() {
        assert_eq!(probe(""), 3);
        assert_eq!(probe("a"), 3);
        assert_eq!(probe("ctrl+f25"), 3);
        // 探测必须无副作用：同一组合连续两次结果一致，且不占用按键
        let spec = "ctrl+alt+shift+f24";
        let a = probe(spec);
        let b = probe(spec);
        assert!(a == 0 || a == 1);
        assert_eq!(a, b);
    }
}
