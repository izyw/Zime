//! Zime 的 TSF 注册 / 反注册公共逻辑。
//!
//! 被 `zime-ctl`（开发期注册）与 `zime-setup`（安装包）共用，保证两条路径
//! 写出的注册表项、输入法列表、卸载项完全一致。

use std::path::{Path, PathBuf};
use std::ptr;

use windows::core::{BOOL, GUID, Interface, PCSTR, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, KEY_WOW64_32KEY,
    KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows::Win32::UI::TextServices::{
    ITfCategoryMgr, ITfInputProcessorProfileMgr, ITfTextInputProcessor,
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD,
};

pub const CLSID_TIP: GUID = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a01);
pub const GUID_PROFILE: GUID = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a02);
pub const LANGID_ZH_CN: u16 = 0x0804;
pub const CLSID_TIP_STR: &str = "{8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A01}";
pub const CLSID_TIP_PLAIN: &str = "8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A01";
pub const GUID_PROFILE_STR: &str = "{8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A02}";
pub const GUID_PROFILE_PLAIN: &str = "8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A02";

/// 输入法在系统语言列表里显示的名字。
pub const PROFILE_DESC: &str = "Zime 输入法";
/// 服务端命名管道（必须与 zime-server 保持一致）。
pub const SERVER_PIPE: &str = r"\\.\pipe\zime-server";
/// 卸载信息注册表位置。
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Zime";
pub const APP_NAME: &str = "Zime 输入法";
pub const PUBLISHER: &str = "Zime Project";

/// 产品版本号的唯一来源：根 `Cargo.toml` 的 `[workspace.package] version`（语义化三段，当前 1.0.0）。
/// 各 crate 用 `version.workspace = true` 继承，这里编译期取回，不在任何地方手写第二份。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 把语义化版本号转成对用户展示的写法：
/// patch 为 0 时省去 `.0`（`1.0.0` → `1.0`，`1.1.0` → `1.1`），patch 非 0 保留三段（`1.0.1` → `1.0.1`）；
/// 预发布后缀原样保留（`1.1.0-rc.1` → `1.1-rc.1`）。
pub fn display_version_of(v: &str) -> String {
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    let core = if parts.len() == 3 && parts[2] == "0" {
        format!("{}.{}", parts[0], parts[1])
    } else {
        core.to_string()
    };
    match pre {
        Some(p) => format!("{}-{}", core, p),
        None => core,
    }
}

/// 当前版本的展示串，形如 `1.0`；带 `V` 前缀的写法用 `version_tag()`。
pub fn display_version() -> String {
    display_version_of(VERSION)
}

/// 推荐在界面与安装器里直接用的写法，形如 `V1.0`。
pub fn version_tag() -> String {
    format!("V{}", display_version())
}

/// 系统「应用使用浅色主题」偏好：读 HKCU\...\Themes\Personalize\AppsUseLightTheme
/// （DWORD，0 = 深色、1 = 浅色）。读不到或出错时按浅色处理。
/// 服务端候选窗/状态栏 `theme=auto` 与设置界面的窗口配色共用这一份判定。
pub fn system_prefers_dark() -> bool {
    let key = wide0(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val = wide0("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    r == ERROR_SUCCESS && data == 0
}

/// 开机自启项：HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Zime
pub const AUTOSTART_NAME: &str = "Zime";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// 写入 / 删除当前用户的开机自启项，命令形如 `"C:\Program Files\Zime\zime-server.exe" --autostart`。
pub fn set_autostart(exe: &Path, on: bool) -> Result<(), String> {
    if on {
        let cmd = format!("\"{}\" --autostart", exe.display());
        set_value(HKEY_CURRENT_USER, RUN_KEY, Some(AUTOSTART_NAME), &cmd)
    } else {
        clear_autostart()
    }
}

/// 删除开机自启项（值或键不存在都算成功）。卸载器与 `SET autostart 0` 共用。
pub fn clear_autostart() -> Result<(), String> {
    let sub = wide0(RUN_KEY);
    let name = wide0(AUTOSTART_NAME);
    let mut hkey = HKEY::default();
    let err = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if err != ERROR_SUCCESS {
        // 连 Run 键都不存在：本来就没有自启项
        return Ok(());
    }
    let err = unsafe { RegDeleteValueW(hkey, PCWSTR(name.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if err != ERROR_SUCCESS && err.0 != 2 {
        // 2 = ERROR_FILE_NOT_FOUND
        return Err(format!("删除自启项失败: {}", err.0));
    }
    Ok(())
}

/// 读当前自启项命令（设置/诊断展示用）。
pub fn autostart_command() -> Option<String> {
    let key = wide0(RUN_KEY);
    let val = wide0(AUTOSTART_NAME);
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// 用户数据目录：`%LOCALAPPDATA%\Zime`；隐藏环境变量 `ZIME_DATA_DIR` 可整体改到隔离目录
/// （回归 / 日常测试用：config.ini、logs、userfreq、user、sync、voice 等全部跟随，
/// 不再读写真实用户目录）。
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ZIME_DATA_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
}

/// 崩溃报告目录：%LOCALAPPDATA%\Zime\crashes
pub fn crashes_dir() -> PathBuf {
    data_dir().join("crashes")
}

/// UTC 时间戳 `YYYYMMDD-HHMMSS`（不引时间库，用 Hinnant 的 civil_from_days）。
pub fn stamp_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (h, m, sec) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mth <= 2 { y + 1 } else { y };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", y, mth, d, h, m, sec)
}

/// 安装全局 panic hook：崩溃时把组件、版本、时间、位置、消息与调用栈写到
/// `%LOCALAPPDATA%\Zime\crashes\crash-<stamp>-<pid>.txt`，写失败也不影响原有输出。
pub fn install_panic_hook(component: &str) {
    let component = component.to_string();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "(非字符串 panic payload)".to_string()
        };
        let loc = match info.location() {
            Some(l) => format!("{}:{}:{}", l.file(), l.line(), l.column()),
            None => "未知".to_string(),
        };
        let stamp = stamp_utc();
        let pid = std::process::id();
        let path = crashes_dir().join(format!("crash-{}-{}.txt", stamp, pid));
        let bt = std::backtrace::Backtrace::force_capture();
        let mut s = String::new();
        s.push_str("Zime 崩溃报告\n");
        s.push_str(&format!("组件: {}\n", component));
        s.push_str(&format!("版本: {}\n", version_tag()));
        s.push_str(&format!("时间(UTC): {}\n", stamp));
        s.push_str(&format!("进程: {}\n", pid));
        s.push_str(&format!("位置: {}\n", loc));
        s.push_str(&format!("消息: {}\n", payload));
        s.push_str("\n调用栈:\n");
        s.push_str(&format!("{}\n", bt));
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&path, s);
        // 仍然走默认输出，终端/调试器里能看到
        prev(info);
    }));
}

pub fn wide0(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_raw(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// 调 input.dll 的 `InstallLayoutOrTip`：把 TIP 加入 / 移出当前用户的输入法列表（写 HKCU）。
/// 只写 HKLM + CTF 注册还不够——Win+空格 列表读的是用户语言列表，不调这一步就切不到条目。
pub fn install_layout_or_tip(install: bool) -> Result<(), String> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    let dll = wide0("input.dll");
    let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) }
        .map_err(|e| format!("加载 input.dll 失败: {}", e))?;
    let name = b"InstallLayoutOrTip\0";
    let proc = unsafe { GetProcAddress(hmod, PCSTR(name.as_ptr())) }
        .ok_or_else(|| "input.dll 里找不到 InstallLayoutOrTip".to_string())?;
    let f: unsafe extern "system" fn(PCWSTR, u32) -> BOOL = unsafe { std::mem::transmute(proc) };
    let spec = format!("0804:{{{}}}{{{}}}", CLSID_TIP_PLAIN, GUID_PROFILE_PLAIN);
    let spec_w = wide0(&spec);
    // ILOT_UNINSTALL = 0x00000001；0 = 安装并应用到当前会话
    let flags: u32 = if install { 0 } else { 0x0000_0001 };
    let ok = unsafe { f(PCWSTR(spec_w.as_ptr()), flags) };
    if ok.as_bool() {
        Ok(())
    } else {
        Err(format!("InstallLayoutOrTip({}, {}) 返回 FALSE", spec, flags))
    }
}

pub fn set_value(root: HKEY, subkey: &str, name: Option<&str>, value: &str) -> Result<(), String> {
    write_raw(root, subkey, name, REG_SZ, Some(string_bytes(value)))
}

pub fn set_dword(root: HKEY, subkey: &str, name: Option<&str>, value: u32) -> Result<(), String> {
    write_raw(root, subkey, name, REG_DWORD, Some(value.to_ne_bytes().to_vec()))
}

fn string_bytes(value: &str) -> Vec<u8> {
    let data = wide0(value);
    unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2).to_vec() }
}

fn write_raw(
    root: HKEY,
    subkey: &str,
    name: Option<&str>,
    ty: REG_VALUE_TYPE,
    data: Option<Vec<u8>>,
) -> Result<(), String> {
    write_raw_ex(root, subkey, name, ty, data, KEY_WRITE)
}

/// 带注册表视图标志的写入：`flags` 传 `KEY_WOW64_32KEY` 时落到 32 位视图（WOW6432Node）。
fn write_raw_ex(
    root: HKEY,
    subkey: &str,
    name: Option<&str>,
    ty: REG_VALUE_TYPE,
    data: Option<Vec<u8>>,
    flags: REG_SAM_FLAGS,
) -> Result<(), String> {
    let sub = wide0(subkey);
    let mut hkey = HKEY::default();
    let err = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(sub.as_ptr()),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            flags,
            None,
            &mut hkey,
            None,
        )
    };
    if err != ERROR_SUCCESS {
        return Err(format!("创建注册表键失败 {}: {}", subkey, err.0));
    }
    let name_w = name.map(wide0);
    let err = unsafe {
        RegSetValueExW(
            hkey,
            match name_w.as_ref() {
                Some(w) => PCWSTR(w.as_ptr()),
                None => PCWSTR::null(),
            },
            Some(0),
            ty,
            data.as_deref(),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if err != ERROR_SUCCESS {
        return Err(format!("写注册表值失败 {}: {}", subkey, err.0));
    }
    Ok(())
}

pub fn delete_tree(root: HKEY, subkey: &str) -> Result<(), String> {
    let sub = wide0(subkey);
    let err = unsafe { RegDeleteTreeW(root, PCWSTR(sub.as_ptr())) };
    if err != ERROR_SUCCESS && err.0 != 2 {
        // 2 = ERROR_FILE_NOT_FOUND，本来就没了
        return Err(format!("删除注册表键失败 {}: {}", subkey, err.0));
    }
    Ok(())
}

pub fn com_init() -> Result<(), String> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // 已初始化（S_FALSE / RPC_E_CHANGED_MODE）不算错
    if hr.is_err() && hr.0 != 0x80010106u32 as i32 {
        return Err(format!("CoInitializeEx 失败: 0x{:08X}", hr.0 as u32));
    }
    Ok(())
}

/// 完整注册：HKLM CLSID + CTF Profile/Category + 当前用户输入法列表。
/// 需要管理员权限（写 HKLM）。
pub fn register_tip(dll: &Path) -> Result<(), String> {
    let dll_str = dll.to_string_lossy().to_string();
    let clsid_sub = format!("Software\\Classes\\CLSID\\{}", CLSID_TIP_STR);
    set_value(HKEY_LOCAL_MACHINE, &clsid_sub, None, "Zime TSF Text Service")?;
    let inproc = format!("{}\\InprocServer32", clsid_sub);
    set_value(HKEY_LOCAL_MACHINE, &inproc, None, &dll_str)?;
    set_value(HKEY_LOCAL_MACHINE, &inproc, Some("ThreadingModel"), "Apartment")?;

    com_init()?;
    let mgr: ITfInputProcessorProfileMgr = unsafe {
        CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
    }
    .map_err(|e| format!("拿 ITfInputProcessorProfileMgr 失败: {}", e))?;
    let desc = wide_raw(PROFILE_DESC);
    unsafe {
        mgr.RegisterProfile(
            &CLSID_TIP,
            LANGID_ZH_CN,
            &GUID_PROFILE,
            &desc,
            &[],
            0,
            windows::Win32::UI::Input::KeyboardAndMouse::HKL(ptr::null_mut()),
            0,
            true,
            0,
        )
    }
    .map_err(|e| format!("RegisterProfile 失败: {}", e))?;

    let cat: ITfCategoryMgr =
        unsafe { CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("拿 ITfCategoryMgr 失败: {}", e))?;
    unsafe { cat.RegisterCategory(&CLSID_TIP, &GUID_TFCAT_TIP_KEYBOARD, &CLSID_TIP) }
        .map_err(|e| format!("RegisterCategory 失败: {}", e))?;

    write_profile_icon(dll);

    // 加入当前用户的输入法列表，否则 Win+空格 里根本没有这个条目
    install_layout_or_tip(true)?;

    // 32 位宿主（32 位 WPS / Office 等）读 32 位注册表视图里的 CLSID：
    // 同目录下带 `x86\zime_tsf_probe.dll` 就一并登记；没有则跳过（开发期 dev 目录不带 x86）。
    let x86 = x86_dll_for(dll);
    if x86.is_file() {
        register_tip_x86(&x86)?;
    }
    Ok(())
}

/// 32 位宿主 DLL 的约定位置：与 64 位 DLL 同目录的 `x86\zime_tsf_probe.dll`。
pub fn x86_dll_for(dll: &Path) -> PathBuf {
    match dll.parent() {
        Some(d) => d.join("x86").join("zime_tsf_probe.dll"),
        None => PathBuf::from("x86").join("zime_tsf_probe.dll"),
    }
}

/// 登记 32 位宿主用的 TSF 类：写 32 位注册表视图（WOW6432Node）下的 `CLSID\{…}` 与
/// `InprocServer32`，指向 x86 版 DLL。32 位进程无法加载 64 位 DLL，缺这一项时
/// 32 位程序（32 位 WPS 等）切到 Zime 也只会打出英文。
/// CTF 的 LanguageProfile 与用户输入法列表由 64 位视图的 `register_tip` 写入并由系统镜像，无需重复。
pub fn register_tip_x86(dll_x86: &Path) -> Result<(), String> {
    let dll_str = dll_x86.to_string_lossy().to_string();
    let clsid_sub = format!("Software\\Classes\\CLSID\\{}", CLSID_TIP_STR);
    let flags = KEY_WRITE | KEY_WOW64_32KEY;
    write_raw_ex(
        HKEY_LOCAL_MACHINE,
        &clsid_sub,
        None,
        REG_SZ,
        Some(string_bytes("Zime TSF Text Service")),
        flags,
    )?;
    let inproc = format!("{}\\InprocServer32", clsid_sub);
    write_raw_ex(
        HKEY_LOCAL_MACHINE,
        &inproc,
        None,
        REG_SZ,
        Some(string_bytes(&dll_str)),
        flags,
    )?;
    write_raw_ex(
        HKEY_LOCAL_MACHINE,
        &inproc,
        Some("ThreadingModel"),
        REG_SZ,
        Some(string_bytes("Apartment")),
        flags,
    )?;
    Ok(())
}

/// 删除 32 位注册表视图（WOW6432Node）下的键树。64 位进程没有 WOW64 重定向，
/// 把 `Software\…` 映射到 `Software\WOW6432Node\…` 的物理路径后交给同一个删除函数，
/// 这样默认值、子键和键本身都会一次删干净。
fn delete_tree_x86(root: HKEY, subkey: &str) -> Result<(), String> {
    let physical = if let Some(rest) = subkey.strip_prefix("Software\\Classes\\") {
        format!("Software\\Classes\\WOW6432Node\\{}", rest)
    } else if let Some(rest) = subkey.strip_prefix("Software\\") {
        format!("Software\\WOW6432Node\\{}", rest)
    } else {
        format!("Software\\WOW6432Node\\{}", subkey)
    };
    delete_tree(root, &physical)
}

/// 任务栏 / 托盘输入法指示器图标：CTF 从
/// 读卸载项里的 `InstallLocation`（已安装的目录）。未登记或读不到时返回 None。
pub fn installed_dir() -> Option<PathBuf> {
    use windows::Win32::System::Registry::RRF_RT_REG_SZ;
    let sub = format!("{}\0", UNINSTALL_KEY);
    let sub_w: Vec<u16> = sub.encode_utf16().collect();
    let val = wide0("InstallLocation");
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub_w.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if st == ERROR_SUCCESS {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        if s.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    } else {
        None
    }
}

/// 用 ShellExecuteW 打开一个独立进程（如设置界面）：不继承调用方的控制台/管道句柄，
/// 调用方捕获输出时不会被这个常驻窗口挂住；对 GUI 程序也不弹黑框。
pub fn shell_open(exe: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file = wide_path(exe);
    let verb = wide0("open");
    let rc = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if rc.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!("启动失败（返回 {}）：{}", rc.0 as usize, exe.display()))
    }
}

/// `HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID}\LanguageProfile\0x0804\{GUID}` 下的
/// `IconFile`（REG_SZ，带图标的 exe/dll 路径）与 `IconIndex`（REG_DWORD，图标序号）
/// 读取。不写这两项时，Win11 只会显示语言名（「简体」）而没有图标。
/// 图标资源嵌在 zime-settings.exe 里（build.rs 用 rc.exe 编入），按以下顺序找：
/// 1) DLL 同目录的 zime-settings.exe（安装版）；2) `%ProgramFiles%\Zime\zime-settings.exe`
/// （开发版 DLL 在 dev 目录时）；3) 都没有才退回 DLL 自身。
fn profile_icon_path(dll: &Path) -> PathBuf {
    if let Some(p) = dll.parent().map(|d| d.join("zime-settings.exe")).filter(|p| p.is_file()) {
        return p;
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let p = PathBuf::from(pf).join("Zime").join("zime-settings.exe");
        if p.is_file() {
            return p;
        }
    }
    dll.to_path_buf()
}

fn write_profile_icon(dll: &Path) {
    let icon = profile_icon_path(dll);
    let icon_str = icon.to_string_lossy().to_string();
    let key = format!(
        r"Software\Microsoft\CTF\TIP\{}\LanguageProfile\0x{:08X}\{}",
        CLSID_TIP_STR, LANGID_ZH_CN, GUID_PROFILE_STR
    );
    // 键通常已由 RegisterProfile 建好；RegCreateKeyExW 在不存在时也会补建
    let _ = set_value(HKEY_LOCAL_MACHINE, &key, Some("IconFile"), &icon_str);
    let _ = set_dword(HKEY_LOCAL_MACHINE, &key, Some("IconIndex"), 0);
}

/// 完整反注册：输入法列表 → Profile → Category → CLSID 树。
pub fn unregister_tip() {
    let _ = install_layout_or_tip(false);
    let _ = com_init();
    if let Ok(mgr) = unsafe {
        CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
    } {
        let _ = unsafe { mgr.UnregisterProfile(&CLSID_TIP, LANGID_ZH_CN, &GUID_PROFILE, 0) };
    }
    if let Ok(cat) = unsafe {
        CoCreateInstance::<_, ITfCategoryMgr>(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)
    } {
        let _ = unsafe { cat.UnregisterCategory(&CLSID_TIP, &GUID_TFCAT_TIP_KEYBOARD, &CLSID_TIP) };
    }
    let clsid_sub = format!("Software\\Classes\\CLSID\\{}", CLSID_TIP_STR);
    let _ = delete_tree(HKEY_LOCAL_MACHINE, &clsid_sub);
    let _ = delete_tree_x86(HKEY_LOCAL_MACHINE, &clsid_sub);
}

/// 读 InprocServer32 的默认值，核对注册表确实指到我们部署的文件。
pub fn registered_dll_path() -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let sub = format!("Software\\Classes\\CLSID\\{}\\InprocServer32\0", CLSID_TIP_STR);
    let sub_w: Vec<u16> = sub.encode_utf16().collect();
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub_w.as_ptr()),
            PCWSTR::null(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if st == ERROR_SUCCESS {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    } else {
        None
    }
}

/// 读 32 位注册表视图里 InprocServer32 的默认值（32 位宿主进程实际加载的 DLL）。
pub fn registered_dll_path_x86() -> Option<String> {
    use windows::Win32::System::Registry::KEY_READ;
    let sub = wide0(&format!(
        "Software\\Classes\\CLSID\\{}\\InprocServer32",
        CLSID_TIP_STR
    ));
    let mut hkey = HKEY::default();
    let err = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ | KEY_WOW64_32KEY,
            &mut hkey,
        )
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let st = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR::null(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if st == ERROR_SUCCESS {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    } else {
        None
    }
}

/// 是否已注册（CLSID 键存在）。
pub fn is_registered() -> bool {
    use windows::Win32::System::Registry::{RegOpenKeyExW, KEY_READ};
    let clsid_sub = format!("Software\\Classes\\CLSID\\{}", CLSID_TIP_STR);
    let sub = wide0(&clsid_sub);
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    } == ERROR_SUCCESS;
    if ok {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }
    ok
}

/// 写「添加或删除程序」条目，路径用安装目录里的 uninstaller exe。
pub fn write_uninstall_entry(install_dir: &Path, version: &str, size_kb: u32, uninstaller: &Path) {
    let dir = install_dir.to_string_lossy();
    let un = uninstaller.to_string_lossy();
    let _ = set_value(HKEY_LOCAL_MACHINE, UNINSTALL_KEY, Some("DisplayName"), APP_NAME);
    let _ = set_value(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_KEY,
        Some("DisplayVersion"),
        version,
    );
    let _ = set_value(HKEY_LOCAL_MACHINE, UNINSTALL_KEY, Some("Publisher"), PUBLISHER);
    let _ = set_value(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_KEY,
        Some("InstallLocation"),
        &dir,
    );
    let _ = set_value(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_KEY,
        Some("DisplayIcon"),
        &format!("{}\\zime-settings.exe", dir),
    );
    let _ = set_value(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_KEY,
        Some("UninstallString"),
        &format!("\"{}\" --uninstall", un),
    );
    let _ = set_value(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_KEY,
        Some("QuietUninstallString"),
        &format!("\"{}\" --uninstall --silent", un),
    );
    let _ = set_dword(HKEY_LOCAL_MACHINE, UNINSTALL_KEY, Some("NoModify"), 1);
    let _ = set_dword(HKEY_LOCAL_MACHINE, UNINSTALL_KEY, Some("NoRepair"), 1);
    let _ = set_dword(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_KEY,
        Some("EstimatedSize"),
        size_kb,
    );
}

pub fn remove_uninstall_entry() {
    let _ = delete_tree(HKEY_LOCAL_MACHINE, UNINSTALL_KEY);
}

pub fn is_uninstall_registered() -> bool {
    use windows::Win32::System::Registry::{RegOpenKeyExW, KEY_READ};
    let sub = wide0(UNINSTALL_KEY);
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    } == ERROR_SUCCESS;
    if ok {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }
    ok
}

/// 创建 .lnk 快捷方式（IShellLinkW + IPersistFile）。
pub fn create_shortcut(
    lnk: &Path,
    target: &Path,
    args: &str,
    workdir: &Path,
    desc: &str,
) -> Result<(), String> {
    use windows::Win32::System::Com::IPersistFile;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    if let Some(parent) = lnk.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建快捷方式目录失败: {}", e))?;
    }
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("创建 ShellLink 失败: {}", e))?;
    let t = wide_path(target);
    let w = wide_path(workdir);
    let d = wide0(desc);
    let a = wide0(args);
    unsafe {
        link.SetPath(PCWSTR(t.as_ptr()))
            .map_err(|e| format!("SetPath 失败: {}", e))?;
        link.SetWorkingDirectory(PCWSTR(w.as_ptr()))
            .map_err(|e| format!("SetWorkingDirectory 失败: {}", e))?;
        let _ = link.SetDescription(PCWSTR(d.as_ptr()));
        let _ = link.SetIconLocation(PCWSTR(t.as_ptr()), 0);
        if !args.is_empty() {
            let _ = link.SetArguments(PCWSTR(a.as_ptr()));
        }
    }
    let persist: IPersistFile = link.cast().map_err(|e| format!("IPersistFile: {}", e))?;
    let l = wide_path(lnk);
    unsafe {
        persist
            .Save(PCWSTR(l.as_ptr()), true)
            .map_err(|e| format!("保存快捷方式失败: {}", e))?;
    }
    Ok(())
}

/// 让正在运行的服务进程优雅退出（管道 SHUTDOWN；连不上就按映像名强杀）。
pub fn stop_server() {
    use std::io::{BufRead, BufReader, Write};
    let mut stopped = false;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(SERVER_PIPE)
    {
        let _ = f.write_all(b"SHUTDOWN\n");
        let mut line = String::new();
        let _ = BufReader::new(f).read_line(&mut line);
        stopped = line.starts_with("BYE");
    }
    if !stopped {
        let _ = std::process::Command::new("taskkill")
            .args(["/IM", "zime-server.exe", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    std::thread::sleep(std::time::Duration::from_millis(150));
}

pub fn server_running() -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(SERVER_PIPE)
        .is_ok()
}

/// 自检：加载 DLL 并用类工厂创建 TIP 对象，确认 COM 注册可用。
pub fn selftest(dll: &Path) -> Result<(), String> {
    use windows::Win32::System::LibraryLoader::LoadLibraryW;
    let w = wide_path(dll);
    match unsafe { LoadLibraryW(PCWSTR(w.as_ptr())) } {
        Ok(_) => println!("LoadLibrary OK: {}", dll.display()),
        Err(e) => println!("LoadLibrary 失败: {} ({})", dll.display(), e),
    }
    com_init()?;
    let unk: windows::core::IUnknown =
        unsafe { CoCreateInstance(&CLSID_TIP, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("CoCreateInstance(TIP) 失败: {}", e))?;
    let _tip: ITfTextInputProcessor = unk
        .cast()
        .map_err(|e| format!("QI ITfTextInputProcessor 失败: {}", e))?;
    Ok(())
}

/// 是否以管理员身份运行。
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = windows::Win32::Foundation::HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

/// 以管理员身份重新启动本程序（UAC 提权），并传入指定参数。
pub fn relaunch_elevated(args: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| format!("取自身路径失败: {}", e))?;
    let file = wide_path(&exe);
    let verb = wide0("runas");
    let a = wide0(args);
    let rc = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(a.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW 返回值 > 32 表示成功
    if rc.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!("请求管理员权限失败（返回 {}），可能被用户取消", rc.0 as usize))
    }
}

/// 配置文本脱敏：恒定清空 `voice_key`（DPAPI 密文或明文都不应离开本机）。
/// 供服务端 `CFGEXPORT` 与设置界面诊断包共用，避免两处口径漂移。
pub fn sanitize_config_text(text: &str) -> String {
    let mut out: String = text
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("voice_key=") {
                "voice_key="
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    out.push('\n');
    out
}

/// 列出当前加载着 TSF 探针 DLL（`zime_tsf_probe.dll`）的进程，格式 `"wps.exe(pid 2428)"`。
///
/// 覆盖安装不会踢掉已打开程序里的旧 DLL：这些宿主需要关闭重开才会用上新版。
/// `exclude_pid` 传当前进程号可排除自己（传 0 不排除）。设置界面诊断包也用它列宿主。
pub fn probe_loaded_processes(exclude_pid: u32) -> Vec<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
        MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    unsafe {
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return out,
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut pe).is_ok();
        while ok {
            let pid = pe.th32ProcessID;
            if pid != 0 && pid != exclude_pid {
                if let Ok(msnap) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) {
                    let mut me = MODULEENTRY32W {
                        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
                        ..Default::default()
                    };
                    let mut mok = Module32FirstW(msnap, &mut me).is_ok();
                    while mok {
                        let n = me.szModule.iter().position(|&c| c == 0).unwrap_or(me.szModule.len());
                        let name = String::from_utf16_lossy(&me.szModule[..n]);
                        if name.eq_ignore_ascii_case("zime_tsf_probe.dll") {
                            let pn = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                            let pname = String::from_utf16_lossy(&pe.szExeFile[..pn]);
                            out.push(format!("{}(pid {})", pname, pid));
                            break;
                        }
                        mok = Module32NextW(msnap, &mut me).is_ok();
                    }
                    let _ = CloseHandle(msnap);
                }
            }
            ok = Process32NextW(snap, &mut pe).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn sanitize_config_text_clears_voice_key() {
        let src = "schema=rime_ice\n  voice_key=sk-secret\ndata=abc\r\nvoice_key=\n";
        let out = sanitize_config_text(src);
        assert!(out.contains("schema=rime_ice"));
        assert!(out.contains("data=abc"));
        assert!(!out.contains("sk-secret"));
        assert!(!out.contains("data=abc\r"));
        assert!(out.contains("voice_key=\n"));
    }

    #[test]
    fn display_rules() {
        assert_eq!(display_version_of("1.0.0"), "1.0");
        assert_eq!(display_version_of("1.1.0"), "1.1");
        assert_eq!(display_version_of("1.0.1"), "1.0.1");
        assert_eq!(display_version_of("2.10.3"), "2.10.3");
        assert_eq!(display_version_of("1.2.0-rc.1"), "1.2-rc.1");
        assert_eq!(display_version_of("1.2.1-beta.2"), "1.2.1-beta.2");
    }

    #[test]
    fn x86_dll_lives_under_x86_subdir() {
        let dll = Path::new(r"C:\Program Files\Zime\zime_tsf_probe.dll");
        assert_eq!(
            x86_dll_for(dll),
            PathBuf::from(r"C:\Program Files\Zime\x86\zime_tsf_probe.dll")
        );
    }

    #[test]
    fn current_version_is_consistent() {
        // 版本号单真源：测试只校验展示规则与当前 Cargo 版本一致，不再写死具体版本
        assert_eq!(display_version(), display_version_of(VERSION));
        assert_eq!(version_tag(), format!("V{}", display_version()));
        // 2.0.0 起主版本号可大于 1：只校验三段数字格式与主版本非 0
        let core = VERSION.split('-').next().unwrap_or("");
        let parts: Vec<&str> = core.split('.').collect();
        assert_eq!(parts.len(), 3, "版本号应为三段：{VERSION}");
        assert!(
            parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
            "版本号各段应为数字：{VERSION}"
        );
        assert_ne!(parts[0], "0", "主版本号不应为 0：{VERSION}");
    }
}
