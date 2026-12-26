//! 输入法管理器：枚举系统已安装输入法、调整顺序、设定默认输入法、会话级切换。
//!
//! 数据来源（Win10/11 实测）：
//! - 顺序与清单：`HKCU\Control Panel\International\User Profile\<语言>` 下的 DWORD 值，
//!   值名是输入法标识（`0804:{CLSID}{GUID}` 为 TSF 文本服务；`0804:00000409` 为键盘布局），
//!   数据 1..n 是 Win+空格 的排列顺序；
//! - 默认输入法：`HKCU\Control Panel\International\User Profile` 的 `InputMethodOverride`
//!   （与系统「设置 → 时间和语言 → 输入 → 高级键盘设置 → 默认输入法」同一处）；
//! - 显示名：TSF 文本服务取 `HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID}\LanguageProfile\0x00000804\{GUID}`
//!   的 `Description`，退而取 CLSID 默认名；键盘布局取 `Keyboard Layouts\<KLID>` 的显示名/布局文本；
//! - 切换：注入系统自己的「Win+空格」逐项循环到目标（顺序与注册表顺序一致，对本机所有程序
//!   都生效，实测 IMM32 / WinUI 窗口均可）；`ITfInputProcessorProfileMgr::ActivateProfile`
//!   只改调用线程本地的 TSF 状态，对前台窗口不生效，不能用。
//! - 前台是 Zime 设置窗口（iced/winit 窗口）时，注入的 Win+空格会被它吞掉（实测连续注入全部
//!   无效）；所以注入前先临时把焦点让给桌面，切完再还给设置窗口（实测让位后 0.13 秒切到目标，
//!   恢复后全局激活保持）。
//! - 查询当前激活：TSF 激活状态是线程本地的，开一个全新线程调 `GetActiveProfile` 读到的
//!   才是桌面全局激活值（同一线程调过 ActivateProfile 后会被本地值污染）。

use std::cell::Cell;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN, VK_MENU, VK_SPACE,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ,
    REG_MULTI_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::TextServices::{
    ITfInputProcessorProfileMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD,
    TF_INPUTPROCESSORPROFILE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetShellWindow, GetWindowThreadProcessId,
    SendNotifyMessageW, SetForegroundWindow, ShowWindow, HWND_BROADCAST, SW_MINIMIZE, SW_RESTORE,
    WM_SETTINGCHANGE,
};

const USER_PROFILE: &str = r"Control Panel\International\User Profile";
const DEFAULT_LANG: &str = "zh-Hans-CN";

thread_local! {
    static COM_READY: Cell<bool> = const { Cell::new(false) };
}

fn ensure_com() {
    COM_READY.with(|c| {
        if !c.get() {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            c.set(true);
        }
    });
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn utf16(buf: &[u8]) -> String {
    let v: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&v)
        .trim_end_matches('\0')
        .trim()
        .to_string()
}

fn multi_sz(buf: &[u8]) -> Vec<String> {
    utf16(buf)
        .split('\0')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// 打开的注册表键，离开作用域自动关闭。
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(root: HKEY, sub: &str, write: bool) -> Option<Key> {
    let subw = w(sub);
    let mut h = HKEY::default();
    let sam = if write { KEY_READ | KEY_WRITE } else { KEY_READ };
    let err = unsafe { RegOpenKeyExW(root, PCWSTR(subw.as_ptr()), Some(0), sam, &mut h) };
    if err == ERROR_SUCCESS {
        Some(Key(h))
    } else {
        None
    }
}

fn query_raw(h: HKEY, name: Option<&str>) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let nw = name.map(w);
    let name_ptr = match &nw {
        Some(v) => PCWSTR(v.as_ptr()),
        None => PCWSTR::null(),
    };
    let mut ty = REG_VALUE_TYPE::default();
    let mut len = 0u32;
    let err = unsafe {
        RegQueryValueExW(h, name_ptr, None, Some(&mut ty), None, Some(&mut len))
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let mut buf = vec![0u8; (len as usize).max(2)];
    let err = unsafe {
        RegQueryValueExW(
            h,
            name_ptr,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    buf.truncate(len as usize);
    Some((ty, buf))
}

fn query_str(h: HKEY, name: Option<&str>) -> String {
    match query_raw(h, name) {
        Some((ty, buf)) if ty == REG_SZ || ty == REG_EXPAND_SZ => utf16(&buf),
        _ => String::new(),
    }
}

/// 解析 `@%SystemRoot%\...` 这类间接字符串；普通字符串原样返回。
fn resolve_indirect(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    if !t.starts_with('@') {
        return t.to_string();
    }
    let src = w(t);
    let mut buf = vec![0u16; 512];
    match unsafe { SHLoadIndirectString(PCWSTR(src.as_ptr()), &mut buf, None) } {
        Ok(()) => {
            let out = String::from_utf16_lossy(&buf);
            let out = out.trim_end_matches('\0').trim().to_string();
            if out.is_empty() {
                t.to_string()
            } else {
                out
            }
        }
        Err(_) => t.to_string(),
    }
}

/// 当前用户输入法列表的语言子键名（`Languages` 的第一项，如 `zh-Hans-CN`）。
fn user_lang() -> String {
    if let Some(k) = open(HKEY_CURRENT_USER, USER_PROFILE, false) {
        if let Some((ty, buf)) = query_raw(k.0, Some("Languages")) {
            if ty == REG_MULTI_SZ {
                if let Some(first) = multi_sz(&buf).into_iter().next() {
                    return first;
                }
            }
        }
    }
    DEFAULT_LANG.to_string()
}

fn lang_subkey(lang: &str) -> String {
    format!(r"{}\{}", USER_PROFILE, lang)
}

/// 输入法标识的两种形态。
#[derive(Debug, Clone, PartialEq, Eq)]
enum SpecKind {
    /// TSF 文本服务：`0804:{CLSID}{GUID}`
    Tip { clsid: GUID, guid: GUID },
    /// 键盘布局：`0804:00000409`
    Kbd { klid: u32 },
}

fn guid_from_hex(h: &str) -> Option<GUID> {
    let s: String = h.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if s.len() != 32 {
        return None;
    }
    u128::from_str_radix(&s, 16).ok().map(GUID::from_u128)
}

fn guid16(g: &GUID) -> String {
    let b = g.to_u128().to_be_bytes();
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15]
    )
}

/// 解析输入法标识 → (langid, 类型)。
fn parse_spec(spec: &str) -> Option<(u16, SpecKind)> {
    let t = spec.trim();
    let (lang_s, rest) = t.split_once(':')?;
    let lang = u16::from_str_radix(lang_s.trim(), 16).ok()?;
    if rest.starts_with('{') {
        let bytes = rest.as_bytes();
        if bytes.len() < 76 {
            return None;
        }
        // {CLSID} 38 字符 + {GUID} 38 字符
        let clsid = guid_from_hex(&rest[0..38])?;
        let guid = guid_from_hex(&rest[38..76])?;
        Some((lang, SpecKind::Tip { clsid, guid }))
    } else {
        let klid = u32::from_str_radix(rest.trim(), 16).ok()?;
        Some((lang, SpecKind::Kbd { klid }))
    }
}

/// 标识 → 显示名：TSF 取 LanguageProfile 的 Description，退而取 CLSID 默认名；
/// 键盘布局取 `Keyboard Layouts\<KLID>` 的显示名（间接字符串）或布局文本。
fn display_name(spec: &str) -> String {
    let Some((lang, kind)) = parse_spec(spec) else {
        return spec.to_string();
    };
    match kind {
        SpecKind::Tip { clsid, guid } => {
            let cs = format!("{{{}}}", guid16(&clsid));
            let gs = format!("{{{}}}", guid16(&guid));
            let ctf = format!(
                r"SOFTWARE\Microsoft\CTF\TIP\{}\LanguageProfile\0x{:08X}\{}",
                cs, lang, gs
            );
            if let Some(k) = open(HKEY_LOCAL_MACHINE, &ctf, false) {
                // `Display Description` 才是系统语言栏 / 设置里显示的名字（如「微软拼音」「微信输入法」），
                // `Description` 是安装时写死的英文资源名（Microsoft Pinyin / WeType）。优先后者存在时用它。
                let disp = resolve_indirect(&query_str(k.0, Some("Display Description")));
                if !disp.is_empty() && !disp.starts_with('@') {
                    return disp;
                }
                let d = resolve_indirect(&query_str(k.0, Some("Description")));
                if !d.is_empty() && !d.starts_with('@') {
                    return d;
                }
            }
            let cls = format!(r"SOFTWARE\Classes\CLSID\{}", cs);
            if let Some(k) = open(HKEY_LOCAL_MACHINE, &cls, false) {
                let d = resolve_indirect(&query_str(k.0, None));
                if !d.is_empty() {
                    return d;
                }
            }
            let tip = format!(r"SOFTWARE\Microsoft\CTF\TIP\{}", cs);
            if let Some(k) = open(HKEY_LOCAL_MACHINE, &tip, false) {
                let d = resolve_indirect(&query_str(k.0, Some("Description")));
                if !d.is_empty() {
                    return d;
                }
            }
            spec.to_string()
        }
        SpecKind::Kbd { klid } => {
            let sub = format!(
                r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{:08X}",
                klid
            );
            if let Some(k) = open(HKEY_LOCAL_MACHINE, &sub, false) {
                let disp = resolve_indirect(&query_str(k.0, Some("Layout Display Name")));
                if !disp.is_empty() && !disp.starts_with('@') {
                    return disp;
                }
                let txt = resolve_indirect(&query_str(k.0, Some("Layout Text")));
                if !txt.is_empty() {
                    return format!("{}（键盘布局）", txt);
                }
            }
            format!("键盘布局 {:08X}", klid)
        }
    }
}

/// 系统里安装的一个输入法条目。
#[derive(Clone)]
pub struct ImEntry {
    /// 注册表与 ActivateProfile 用的输入法标识
    pub spec: String,
    /// 界面显示名
    pub name: String,
    /// true = TSF 文本服务；false = 键盘布局
    pub tip: bool,
    /// 是否系统默认输入法（`InputMethodOverride`；未设置时首项视为默认）
    pub default: bool,
    /// 是否 Zime 输入法自身（输入法管理器里不允许删除自己）
    pub me: bool,
}

/// 枚举当前用户的输入法列表（按系统顺序）。
pub fn entries() -> Vec<ImEntry> {
    let lang = user_lang();
    let sub = lang_subkey(&lang);
    let mut list: Vec<(u32, String)> = Vec::new();
    if let Some(k) = open(HKEY_CURRENT_USER, &sub, false) {
        let mut idx = 0u32;
        loop {
            let mut name_buf = vec![0u16; 512];
            let mut name_len = name_buf.len() as u32;
            let mut ty_raw = 0u32;
            let mut data = vec![0u8; 64];
            let mut data_len = data.len() as u32;
            let err = unsafe {
                RegEnumValueW(
                    k.0,
                    idx,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut ty_raw),
                    Some(data.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if err != ERROR_SUCCESS {
                break;
            }
            idx += 1;
            if REG_VALUE_TYPE(ty_raw) != REG_DWORD || data_len < 4 {
                continue;
            }
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if name.is_empty() {
                continue;
            }
            let order = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
            list.push((order, name));
        }
    }
    list.sort_by_key(|(o, _)| *o);

    let mut override_spec = String::new();
    if let Some(k) = open(HKEY_CURRENT_USER, USER_PROFILE, false) {
        override_spec = query_str(k.0, Some("InputMethodOverride"));
    }
    let has_override = list
        .iter()
        .any(|(_, s)| s.eq_ignore_ascii_case(&override_spec))
        && !override_spec.is_empty();

    let mut out: Vec<ImEntry> = Vec::with_capacity(list.len());
    for (i, (_, spec)) in list.iter().enumerate() {
        let parsed = parse_spec(spec);
        let tip = matches!(parsed, Some((_, SpecKind::Tip { .. })));
        let me = matches!(
            parsed,
            Some((_, SpecKind::Tip { clsid, guid }))
                if clsid == zime_reg::CLSID_TIP && guid == zime_reg::GUID_PROFILE
        );
        let default = if has_override {
            spec.eq_ignore_ascii_case(&override_spec)
        } else {
            i == 0
        };
        out.push(ImEntry {
            spec: spec.clone(),
            name: display_name(spec),
            tip,
            default,
            me,
        });
    }
    out
}

/// 广播设置变更：任务栏输入指示器 / 语言栏等会重新读取输入法列表。
fn notify_users() {
    let s = w(USER_PROFILE);
    unsafe {
        let _ = SendNotifyMessageW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(s.as_ptr() as isize),
        );
    }
}

/// 用 PowerShell 调系统设置接口（`Set-WinUserLanguageList` / `Set-WinDefaultInputMethodOverride`）。
///
/// 实测（Win11 26H2）：只改 `User Profile\<语言>` 的 DWORD 序号并广播 `WM_SETTINGCHANGE`，
/// 注册表与 `Get-WinUserLanguageList` 都已是新顺序，但系统运行中的输入法切换顺序
/// （Win+空格 / 任务栏切换器）仍按旧缓存循环——它是 `TextInputFramework` 的内存状态，
/// 只有走 Windows 设置页同款的语言列表接口才会立刻刷新。所以这里在写完注册表后再调一次。
fn run_ps(script: &str) -> Result<(), String> {
    let exe = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
    let program = if std::path::Path::new(exe).exists() { exe } else { "powershell.exe" };
    let out = Command::new(program)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW：不闪黑框
        .output()
        .map_err(|e| format!("启动 PowerShell 失败（{}）", e))?;
    if out.status.success() {
        return Ok(());
    }
    let code = out
        .status
        .code()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "未知".to_string());
    Err(format!("系统接口返回失败（退出码 {}）", code))
}

/// 让系统切换顺序与传入的新顺序即时一致（与 Windows 设置改键盘顺序走同一条路）。
fn refresh_language_list(lang: &str, specs: &[String]) -> Result<(), String> {
    let list = specs
        .iter()
        .map(|s| format!("'{}'", s.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "$ErrorActionPreference='Stop'; $l=Get-WinUserLanguageList; $z=$l|Where-Object{{$_.LanguageTag -eq '{lang}'}}; if(-not $z){{exit 3}}; $z.InputMethodTips.Clear(); foreach($s in @({list})){{[void]$z.InputMethodTips.Add($s)}}; Set-WinUserLanguageList -LanguageList $l -Force",
        lang = lang.replace('\'', "''"),
        list = list,
    );
    run_ps(&script)
}

/// 按给定顺序改写系统输入法顺序。要求给出的清单与系统现有清单一致（防止把漏项写成脏数据）。
pub fn reorder(specs: &[String]) -> Result<usize, String> {
    let lang = user_lang();
    let sub = lang_subkey(&lang);
    let cur = entries();
    if cur.len() != specs.len() {
        return Err(format!(
            "输入法数量不一致（系统 {} 个，提交 {} 个）",
            cur.len(),
            specs.len()
        ));
    }
    let mut seen: Vec<String> = Vec::new();
    for s in specs {
        let key = s.to_ascii_lowercase();
        if seen.contains(&key) {
            return Err("输入法顺序里有重复项".to_string());
        }
        seen.push(key);
        if !cur.iter().any(|e| e.spec.eq_ignore_ascii_case(s)) {
            return Err(format!("系统里找不到输入法 {}", s));
        }
    }
    for (i, spec) in specs.iter().enumerate() {
        zime_reg::set_dword(HKEY_CURRENT_USER, &sub, Some(spec), (i + 1) as u32)
            .map_err(|e| format!("写入顺序失败：{}", e))?;
    }
    notify_users();
    // 再走系统接口把运行中的切换顺序缓存刷新掉（只写注册表不会立刻生效）
    refresh_language_list(&lang, specs)
        .map_err(|e| format!("顺序已写入注册表，但通知系统即时生效失败（重新登录后生效）：{}", e))?;
    Ok(specs.len())
}

/// 设定系统默认输入法（写 `InputMethodOverride`）。
pub fn set_default(spec: &str) -> Result<(), String> {
    let cur = entries();
    let found = cur
        .iter()
        .find(|e| e.spec.eq_ignore_ascii_case(spec))
        .ok_or_else(|| format!("系统里找不到输入法 {}", spec))?;
    zime_reg::set_value(
        HKEY_CURRENT_USER,
        USER_PROFILE,
        Some("InputMethodOverride"),
        &found.spec,
    )
    .map_err(|e| format!("写入默认输入法失败：{}", e))?;
    notify_users();
    // 与 Windows 设置「替代默认输入法」同路刷新，避免只改注册表后运行中的默认值缓存不更新
    let tip = found.spec.replace('\'', "''");
    run_ps(&format!(
        "Set-WinDefaultInputMethodOverride -InputTip '{}'",
        tip
    ))
    .map_err(|e| format!("默认输入法已写入注册表，但通知系统即时生效失败（重新登录后生效）：{}", e))?;
    Ok(())
}

/// 从当前用户的输入法列表里移除一款输入法（只删用户列表项，不卸载程序本身）。
///
/// - 不允许删 Zime 自身，也不允许删到一款不剩；
/// - 删掉 `HKCU\...\User Profile\<语言>` 下对应的 DWORD 值，剩余条目按原顺序重排为 1..n；
/// - 若 `InputMethodOverride` 指向被删项，一并清掉，系统默认回到列表首项（与语言设置的行为一致）；
/// - 删除前把该条目追加记到 `%LOCALAPPDATA%\Zime\im_removed.tsv`，留痕便于事后核查与手工恢复。
pub fn remove(spec: &str) -> Result<usize, String> {
    let cur = entries();
    let (pos, found) = cur
        .iter()
        .enumerate()
        .find(|(_, e)| e.spec.eq_ignore_ascii_case(spec))
        .map(|(i, e)| (i, e.clone()))
        .ok_or_else(|| format!("系统里找不到输入法 {}", spec))?;
    if found.me {
        return Err(
            "Zime 输入法自身不能在这里删除；要移除 Zime 请到 Windows 设置或卸载程序里处理"
                .to_string(),
        );
    }
    if cur.len() <= 1 {
        return Err("至少需要保留一款输入法".to_string());
    }
    let lang = user_lang();
    let sub = lang_subkey(&lang);
    let Some(k) = open(HKEY_CURRENT_USER, &sub, true) else {
        return Err("打不开用户输入法列表注册表键".to_string());
    };
    let nw = w(&found.spec);
    let err = unsafe { RegDeleteValueW(k.0, PCWSTR(nw.as_ptr())) };
    if err != ERROR_SUCCESS {
        return Err(format!("删除注册表值失败（错误码 {}）", err.0));
    }
    drop(k);
    let rest: Vec<&ImEntry> = cur
        .iter()
        .filter(|e| !e.spec.eq_ignore_ascii_case(spec))
        .collect();
    for (i, e) in rest.iter().enumerate() {
        zime_reg::set_dword(HKEY_CURRENT_USER, &sub, Some(&e.spec), (i + 1) as u32)
            .map_err(|e| format!("写入顺序失败：{}", e))?;
    }
    let mut override_spec = String::new();
    if let Some(k) = open(HKEY_CURRENT_USER, USER_PROFILE, false) {
        override_spec = query_str(k.0, Some("InputMethodOverride"));
    }
    if override_spec.eq_ignore_ascii_case(&found.spec) {
        if let Some(k) = open(HKEY_CURRENT_USER, USER_PROFILE, true) {
            let nw = w("InputMethodOverride");
            let _ = unsafe { RegDeleteValueW(k.0, PCWSTR(nw.as_ptr())) };
        }
    }
    backup_removed(&found, (pos + 1) as u32);
    notify_users();
    Ok(rest.len())
}

/// 一条「已移除输入法」备份记录（`im_removed.tsv` 一行）。
#[derive(Clone, Debug, PartialEq)]
pub struct RemovedEntry {
    /// 移除时的 UTC 时间戳字符串
    pub utc: String,
    /// 移除前在系统输入法列表里的顺序（从 1 起）
    pub order: u32,
    /// 输入法标识
    pub spec: String,
    /// 移除时的显示名
    pub name: String,
    /// 移除前是否为系统默认输入法
    pub default: bool,
}

fn removed_file() -> std::path::PathBuf {
    zime_reg::data_dir().join("im_removed.tsv")
}

/// 解析 `im_removed.tsv`（`UTC时间 \t 原顺序 \t 标识 \t 名称 \t default?`）。
fn parse_removed_tsv(s: &str) -> Vec<RemovedEntry> {
    let mut out = Vec::new();
    for line in s.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 4 {
            continue;
        }
        let spec = f[2].trim();
        if spec.is_empty() {
            continue;
        }
        let Ok(order) = f[1].trim().parse::<u32>() else { continue };
        out.push(RemovedEntry {
            utc: f[0].trim().to_string(),
            order,
            spec: spec.to_string(),
            name: f[3].trim().to_string(),
            default: f.get(4).map(|v| v.trim() == "default").unwrap_or(false),
        });
    }
    out
}

/// 读取已移除输入法的备份记录（按写入先后，旧 → 新）。
pub fn removed() -> Vec<RemovedEntry> {
    std::fs::read_to_string(removed_file())
        .map(|s| parse_removed_tsv(&s))
        .unwrap_or_default()
}

/// 把 `spec` 按原来的 1 起顺序插回现有清单（越界则放到末尾）。
fn insert_order(cur: &[String], spec: &str, order: u32) -> Vec<String> {
    if cur.iter().any(|s| s.eq_ignore_ascii_case(spec)) {
        return cur.to_vec();
    }
    let mut v: Vec<String> = cur.to_vec();
    let pos = (order.saturating_sub(1) as usize).min(v.len());
    v.insert(pos, spec.to_string());
    v
}

/// 校验输入法程序是否仍安装在本机（TSF 文本服务看 CTF\TIP，键盘布局看 Keyboard Layouts）。
fn spec_installed(spec: &str) -> bool {
    let Some((_, kind)) = parse_spec(spec) else { return false };
    match kind {
        SpecKind::Tip { clsid, .. } => open(
            HKEY_LOCAL_MACHINE,
            &format!(r"SOFTWARE\Microsoft\CTF\TIP\{{{}}}", guid16(&clsid)),
            false,
        )
        .is_some(),
        SpecKind::Kbd { klid } => open(
            HKEY_LOCAL_MACHINE,
            &format!(r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{:08X}", klid),
            false,
        )
        .is_some(),
    }
}

/// 从备份文件里删掉该标识的全部记录（恢复成功后调用）。
fn drop_removed_record(spec: &str) {
    let p = removed_file();
    let Ok(s) = std::fs::read_to_string(&p) else { return };
    let kept: Vec<&str> = s
        .lines()
        .filter(|line| {
            let mut f = line.split('\t');
            let _ = f.next();
            let _ = f.next();
            match f.next() {
                Some(sp) => !sp.trim().eq_ignore_ascii_case(spec),
                None => true,
            }
        })
        .collect();
    let mut out = kept.join("\r\n");
    if !out.is_empty() {
        out.push_str("\r\n");
    }
    let _ = std::fs::write(&p, out);
}

/// 把之前移除的输入法恢复到系统输入法列表：按备份里的原顺序插回并重排 1..n。
///
/// 要求：标识合法、程序仍安装、当前不在系统列表中（未重复）、存在移除备份记录。
/// 成功后删除对应备份记录并通知系统刷新；若刷新接口失败仍返回错误提示重新登录后生效。
pub fn restore(spec: &str) -> Result<usize, String> {
    if parse_spec(spec).is_none() {
        return Err(format!("无法识别的输入法标识 {}", spec));
    }
    let cur = entries();
    if cur.iter().any(|e| e.spec.eq_ignore_ascii_case(spec)) {
        return Err("该输入法已在系统输入法列表中，无需恢复".to_string());
    }
    if !spec_installed(spec) {
        return Err(format!("系统里找不到输入法 {}（程序可能已卸载）", spec));
    }
    let rec = removed()
        .into_iter()
        .rev()
        .find(|r| r.spec.eq_ignore_ascii_case(spec))
        .ok_or_else(|| format!("没有该输入法的移除记录：{}", spec))?;
    let base: Vec<String> = cur.iter().map(|e| e.spec.clone()).collect();
    let new_order = insert_order(&base, &rec.spec, rec.order);
    let lang = user_lang();
    let sub = lang_subkey(&lang);
    for (i, s) in new_order.iter().enumerate() {
        zime_reg::set_dword(HKEY_CURRENT_USER, &sub, Some(s), (i + 1) as u32)
            .map_err(|e| format!("写入顺序失败：{}", e))?;
    }
    // 恢复默认输入法：仅当移除前它是默认、且当前没有有效默认覆盖（系统已回落到首项）时写回
    if rec.default {
        let override_spec = match open(HKEY_CURRENT_USER, USER_PROFILE, false) {
            Some(k) => query_str(k.0, Some("InputMethodOverride")),
            None => String::new(),
        };
        if override_spec.is_empty() {
            let _ = zime_reg::set_value(
                HKEY_CURRENT_USER,
                USER_PROFILE,
                Some("InputMethodOverride"),
                &rec.spec,
            );
            let tip = rec.spec.replace('\'', "''");
            let _ = run_ps(&format!("Set-WinDefaultInputMethodOverride -InputTip '{}'", tip));
        }
    }
    drop_removed_record(&rec.spec);
    notify_users();
    refresh_language_list(&lang, &new_order)
        .map_err(|e| format!("已恢复到注册表，但通知系统即时生效失败（重新登录后生效）：{}", e))?;
    Ok(new_order.len())
}

/// 追加记录一条被移除的输入法：`UTC时间 \t 原顺序 \t 标识 \t 名称 \t default?`。
fn backup_removed(e: &ImEntry, order: u32) {
    use std::io::Write;
    let dir = zime_reg::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("im_removed.tsv");
    let line = format!(
        "{}\t{}\t{}\t{}\t{}\r\n",
        zime_reg::stamp_utc(),
        order,
        e.spec,
        e.name.replace(['\t', '\r', '\n'], " "),
        if e.default { "default" } else { "" }
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

fn mgr() -> Option<ITfInputProcessorProfileMgr> {
    ensure_com();
    unsafe {
        CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
    }
    .ok()
}

/// 当前会话激活的输入法标识（空串 = 读不到）。
///
/// TSF 激活状态是线程本地的，这里每次开新线程读，拿到的才是桌面全局激活值。
pub fn active_spec() -> String {
    std::thread::spawn(|| {
        let Some(m) = mgr() else {
            return String::new();
        };
        let mut p: TF_INPUTPROCESSORPROFILE = unsafe { std::mem::zeroed() };
        if unsafe { m.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut p) }.is_err() {
            return String::new();
        }
        spec_of_profile(&p)
    })
    .join()
    .unwrap_or_default()
}

/// TSF profile → 注册表标识。键盘布局：HKL 低 16 位是 langid、高 16 位是 KLID。
fn spec_of_profile(p: &TF_INPUTPROCESSORPROFILE) -> String {
    if p.dwProfileType == 2 {
        let h = p.hkl.0 as usize as u32;
        format!("{:04x}:{:08x}", h & 0xFFFF, h >> 16)
    } else {
        format!(
            "{:04x}:{{{}}}{{{}}}",
            p.langid,
            guid16(&p.clsid),
            guid16(&p.guidProfile)
        )
    }
}

/// 键盘布局 KLID + langid → HKL 值（如 0x0409 + 0x0804 → 0x04090804）。
#[cfg(test)]
fn kbd_hkl(lang: u16, klid: u32) -> u32 {
    ((klid & 0xFFFF) << 16) | (lang as u32 & 0xFFFF)
}

/// 一次按键输入（按下或抬起）的 INPUT 结构。
fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// 注入一次系统自己的「Win+空格」：让 Windows 切换到循环里的下一项输入法。
fn inject_win_space() {
    let seq = [
        key_input(VK_LWIN, false),
        key_input(VK_SPACE, false),
        key_input(VK_SPACE, true),
        key_input(VK_LWIN, true),
    ];
    unsafe {
        SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }
}

/// 模拟一次单按 Alt：Win11 的前台锁拦下 SetForegroundWindow 时，借它拿到切换前台的许可。
fn tap_alt() {
    let seq = [key_input(VK_MENU, false), key_input(VK_MENU, true)];
    unsafe {
        SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }
}

/// pid → 可执行文件名（不含目录）。
fn process_basename(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().unwrap_or("").to_string()
    }
}

/// 把窗口切到前台：当前进程不是前台进程时 SetForegroundWindow 会被拒，
/// 借 AttachThreadInput 附加到当前前台线程与目标线程后再切；不行再补一次 Alt 键解除前台锁。
fn bring_to_front(hwnd: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        let cur = GetCurrentThreadId();
        let fg_tid = if fg.is_invalid() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let tgt_tid = GetWindowThreadProcessId(hwnd, None);
        let a1 = fg_tid != 0 && fg_tid != cur;
        let a2 = tgt_tid != 0 && tgt_tid != cur;
        if a1 {
            let _ = AttachThreadInput(cur, fg_tid, true);
        }
        if a2 {
            let _ = AttachThreadInput(cur, tgt_tid, true);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if a1 {
            let _ = AttachThreadInput(cur, fg_tid, false);
        }
        if a2 {
            let _ = AttachThreadInput(cur, tgt_tid, false);
        }
        if GetForegroundWindow() == hwnd {
            return true;
        }
        tap_alt();
        std::thread::sleep(Duration::from_millis(40));
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        std::thread::sleep(Duration::from_millis(40));
        GetForegroundWindow() == hwnd
    }
}

/// 注入 Win+空格 期间临时让出的前台窗口，离开作用域自动恢复。
struct YieldFg {
    hwnd: HWND,
    minimized: bool,
}

impl YieldFg {
    /// 前台是 Zime 设置窗口时把焦点让给桌面壳窗口，注入完由 Drop 恢复。
    /// 别的窗口（桌面、微信、普通应用）实测都能正常收到注入的 Win+空格，不让位。
    fn take() -> Option<Self> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || !process_basename(pid).eq_ignore_ascii_case("zime-settings.exe") {
            return None;
        }
        let shell = unsafe { GetShellWindow() };
        if !shell.is_invalid() && shell != hwnd && bring_to_front(shell) {
            std::thread::sleep(Duration::from_millis(60));
            return Some(YieldFg { hwnd, minimized: false });
        }
        // 桌面壳窗口没接住前台时退一步：最小化设置窗口，注入完再恢复
        unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        }
        std::thread::sleep(Duration::from_millis(80));
        if unsafe { GetForegroundWindow() } == hwnd {
            return None;
        }
        Some(YieldFg { hwnd, minimized: true })
    }
}

impl Drop for YieldFg {
    fn drop(&mut self) {
        if self.minimized {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            std::thread::sleep(Duration::from_millis(80));
            let _ = bring_to_front(self.hwnd);
            return;
        }
        let _ = bring_to_front(self.hwnd);
    }
}

/// 切换互斥：避免热键连按 / 管道与热键同时触发时两次注入交错。
static SWITCH_LOCK: Mutex<()> = Mutex::new(());

fn key_down(vk: i32) -> bool {
    (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
}

/// 等 Ctrl/Alt/Shift/Win 全部松开。真实热键是在修饰键还按着时触发回调的，
/// 此时立刻注入的 Win+空格会带上残留修饰键，系统不认（实测被吞）。
fn wait_mods_released() {
    let deadline = Instant::now() + Duration::from_millis(1000);
    loop {
        let held = [0x10, 0x11, 0x12, 0x5B, 0x5C].iter().any(|&k| key_down(k));
        if !held || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 切换到指定输入法（对桌面全局生效）：等修饰键松开后循环注入 Win+空格，
/// 每次注入后轮询全局激活项直到发生变化，再决定是否继续；命中目标即返回。
/// 前台是 Zime 设置窗口时先让位给桌面、切完恢复（见 `YieldFg`）。
///
/// 之所以不用 `ITfInputProcessorProfileMgr::ActivateProfile`：它只改调用线程本地的 TSF
/// 状态，前台窗口（IMM32 / WinUI）实测不跟随；注入 Win+空格是系统自己的切换路径，全部程序都认。
/// 之所以不按固定 400ms 节拍回读：系统处理注入有时间抖动（实测 0.1~0.8 秒），
/// 固定节拍读到旧值会多注入、越过目标。
pub fn switch_to(spec: &str) -> Result<(), String> {
    if parse_spec(spec).is_none() {
        return Err(format!("无法识别的输入法标识 {}", spec));
    }
    let _guard = SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let all = entries();
    let idx_of = |s: &str| all.iter().position(|e| e.spec.eq_ignore_ascii_case(s));
    let target = idx_of(spec).ok_or_else(|| format!("系统里找不到输入法 {}", spec))?;
    let n = all.len();
    let mut cur = idx_of(&active_spec());
    if cur == Some(target) {
        return Ok(());
    }
    wait_mods_released();
    // 设置窗口在前台时先让出焦点（函数返回时自动恢复），否则注入的 Win+空格会被它吞掉
    let _yielded = YieldFg::take();
    let mut tries = 0usize;
    // 最多比一圈多两步：即使个别注入被吞也能补上，又不会无限绕圈
    let max_tries = n + 2;
    while cur != Some(target) && tries < max_tries {
        inject_win_space();
        tries += 1;
        // 等激活项发生变化。系统处理注入的延迟通常 0.1~0.3 秒，前一个窗口忙碌时可能更久，
        // 所以给 1.8 秒；超时仍没变才认为这次注入被吞，回到循环重发。
        let deadline = Instant::now() + Duration::from_millis(1800);
        loop {
            std::thread::sleep(Duration::from_millis(60));
            let now = idx_of(&active_spec());
            if now.is_some() && now != cur {
                cur = now;
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
        }
    }
    if cur == Some(target) {
        Ok(())
    } else {
        Err(format!(
            "切换失败：注入 {} 次后激活项仍为 {}",
            tries,
            active_spec()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::UI::Input::KeyboardAndMouse::HKL;

    #[test]
    fn parse_tip_spec() {
        let s = "0804:{8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A01}{8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A02}";
        let (lang, kind) = parse_spec(s).unwrap();
        assert_eq!(lang, 0x0804);
        match kind {
            SpecKind::Tip { clsid, guid } => {
                assert_eq!(clsid, GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a01));
                assert_eq!(guid, GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a02));
            }
            _ => panic!("应为 TIP"),
        }
    }

    #[test]
    fn parse_kbd_spec_and_hkl() {
        let (lang, kind) = parse_spec("0804:00000409").unwrap();
        assert_eq!(lang, 0x0804);
        match kind {
            SpecKind::Kbd { klid } => {
                assert_eq!(klid, 0x0409);
                assert_eq!(kbd_hkl(lang, klid), 0x04090804);
            }
            _ => panic!("应为键盘布局"),
        }
    }

    #[test]
    fn spec_roundtrip_with_profile() {
        let mut p: TF_INPUTPROCESSORPROFILE = unsafe { std::mem::zeroed() };
        p.dwProfileType = 2;
        p.hkl = HKL(0x04090804usize as *mut c_void);
        assert_eq!(spec_of_profile(&p), "0804:00000409");
        p.dwProfileType = 1;
        p.langid = 0x0804;
        p.clsid = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a01);
        p.guidProfile = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a02);
        let s = spec_of_profile(&p);
        assert_eq!(
            s,
            "0804:{8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A01}{8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A02}"
        );
        assert!(parse_spec(&s).is_some());
    }

    #[test]
    fn parse_spec_rejects_garbage() {
        assert!(parse_spec("").is_none());
        assert!(parse_spec("0804").is_none());
        assert!(parse_spec("0804:{short}").is_none());
        assert!(parse_spec("zzzz:00000409").is_none());
    }

    #[test]
    fn parse_removed_tsv_skips_bad_lines() {
        let s = "2026-12-26 01:02:03\t2\t0804:00000409\t英语（美国）\tdefault\r\n\
                 bad-line-without-tabs\n\
                 2026-12-26 01:02:04\tx\t0804:00000804\t微软拼音\t\n\
                 2026-12-26 01:02:05\t1\t0804:{AAAA}\t自定义\t\n";
        let v = parse_removed_tsv(s);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].order, 2);
        assert_eq!(v[0].spec, "0804:00000409");
        assert_eq!(v[0].name, "英语（美国）");
        assert!(v[0].default);
        assert_eq!(v[1].name, "自定义");
        assert!(!v[1].default);
    }

    #[test]
    fn insert_order_restores_original_slot() {
        let cur = vec!["a".to_string(), "c".to_string()];
        assert_eq!(insert_order(&cur, "b", 2), vec!["a", "b", "c"]);
        assert_eq!(insert_order(&cur, "b", 1), vec!["b", "a", "c"]);
        assert_eq!(insert_order(&cur, "z", 99), vec!["a", "c", "z"]);
        assert_eq!(insert_order(&cur, "z", 0), vec!["z", "a", "c"]);
        // 已在清单里的标识不会重复插入
        assert_eq!(insert_order(&cur, "a", 2), vec!["a", "c"]);
    }

    #[test]
    fn restore_rejects_bad_or_present_spec_without_side_effects() {
        assert!(restore("not-a-spec").is_err());
        // 已在系统列表里的输入法应被拒绝（不写注册表）
        if let Some(first) = entries().first() {
            let e = restore(&first.spec).unwrap_err();
            assert!(e.contains("已在系统输入法列表中"), "unexpected: {}", e);
        }
    }
}
