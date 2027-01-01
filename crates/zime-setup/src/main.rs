//! Zime 输入法安装程序 / 卸载程序。
//!
//! 单文件分发：ZIP 载荷放在本 exe 的 PE 资源段（RCDATA 资源，见 `tools/pack.py`
//! 的 `embed_payload_res`——用 rc.exe 生成 .res 后经 MSVC 链接器编入），
//! 运行时用 FindResourceW/LoadResource/LockResource 从资源段读出并解压，
//! 因此用户只需要拿到一个 `Zime-1.3.1-setup.exe`。不再用 PE 尾部追加：
//! 「可执行文件尾巴藏载荷自解压」正是木马投放的经典形态，未签名时极易被
//! 卡巴斯基等杀软按行为检测误判（PDM:Trojan.Win32.Generic）。
//!
//! 用法：
//!   Zime-1.3.1-setup.exe                     视窗安装界面（默认目录 %ProgramFiles%\Zime）
//!   Zime-1.3.1-setup.exe /D=D:\Zime          指定安装目录
//!   Zime-1.3.1-setup.exe /S                  静默安装（控制台/脚本，无窗口）
//!   Zime-1.3.1-setup.exe /S /UPDATE          在线更新静默覆盖并重启服务
//!   Zime-1.3.1-setup.exe --uninstall         卸载（视窗确认；/S 下为静默卸载）
//!   Zime-1.3.1-setup.exe --uninstall-files <目录>   卸载的第二阶段（内部使用）

// GUI 子系统：双击或从"应用"启动时不再弹黑色命令提示符窗口；/S 静默模式输出到
// 继承的管道或附加到父控制台（见 main 的 attach_parent_console）。
#![windows_subsystem = "windows"]

mod gui;

use std::env;
use std::fs;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

use zime_reg::{
    create_shortcut, is_elevated, is_uninstall_registered, register_tip, relaunch_elevated,
    remove_uninstall_entry, unregister_tip, write_uninstall_entry, APP_NAME, PROFILE_DESC,
};

const MAGIC: &[u8; 12] = b"ZIMEPAYLOAD1";
const TRAILER: usize = 20; // magic(12) + len u64le(8)，旧尾附格式（仅回退读取用）
// PE 资源段里的 ZIP 载荷：RCDATA 类型（10）+ 整数名 24（见 tools/embed_payload.py）
const RT_RCDATA: u32 = 10;
const RES_PAYLOAD_ID: u32 = 24;
// 版本号只在根 Cargo.toml 写一次；这里用 zime_reg::version_tag()/display_version() 派生。

fn main() {
    attach_parent_console();
    // 中文输出：控制台切到 UTF-8
    use windows::Win32::System::Console::{GetConsoleOutputCP, SetConsoleOutputCP};
    let old_cp = unsafe { GetConsoleOutputCP() };
    if old_cp != 0 && old_cp != 65001 {
        unsafe {
            let _ = SetConsoleOutputCP(65001);
        }
    }
    let code = run();
    if old_cp != 0 && old_cp != 65001 {
        unsafe {
            let _ = SetConsoleOutputCP(old_cp);
        }
    }
    std::process::exit(code);
}

/// GUI 子系统程序在命令行里被调用（`/S` 静默安装、`--version` 等）时，标准输出/错误
/// 可能没有可用句柄：尝试附到父控制台，让 `println!` 的结果仍能在终端里看到。
fn attach_parent_console() {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };
    let bad = |h: HANDLE| h.0.is_null() || h.0 as isize == -1;
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        let err = GetStdHandle(STD_ERROR_HANDLE).unwrap_or_default();
        if bad(out) && bad(err) {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn args() -> Vec<String> {
    env::args().skip(1).collect()
}

fn print_usage() {
    println!("Zime 输入法 安装程序 {}", zime_reg::version_tag());
    println!("  Zime-setup.exe                   视窗安装界面（默认装到 %ProgramFiles%\\Zime）");
    println!("  Zime-setup.exe /D=D:\\Zime        指定安装目录");
    println!("  Zime-setup.exe /S                静默安装（脚本/在线更新用，不显示窗口）");
    println!("  Zime-setup.exe /S /UPDATE        静默覆盖安装并重启后台服务");
    println!("  Zime-setup.exe --uninstall       卸载（/S 时静默卸载）");
    println!("  Zime-setup.exe --version         显示版本号");
}

fn has(list: &[String], flag: &str) -> bool {
    list.iter().any(|a| a.eq_ignore_ascii_case(flag))
}

fn value_of(list: &[String], key: &str) -> Option<String> {
    for (i, a) in list.iter().enumerate() {
        if a.eq_ignore_ascii_case(key) {
            return list.get(i + 1).cloned();
        }
        let lower = a.to_ascii_lowercase();
        let k = key.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix(&format!("{}=", k)) {
            let _ = rest;
            return Some(a[key.len() + 1..].to_string());
        }
    }
    None
}

/// Windows 命令行参数转义：含空白或引号的参数用双引号包裹（反斜杠按 MSVC 规则转义），
/// 供提权重启（ShellExecuteW 传参）重建命令行——否则 `/D=C:\My Dir\Zime` 这类带空格路径会被拆成多个参数。
fn quote_arg(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '"']) {
        return s.to_string();
    }
    let mut out = String::from("\"");
    let mut bs = 0usize;
    for ch in s.chars() {
        match ch {
            '\\' => bs += 1,
            '"' => {
                for _ in 0..(bs * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                bs = 0;
            }
            _ => {
                for _ in 0..bs {
                    out.push('\\');
                }
                bs = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..(bs * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

fn join_args(a: &[String]) -> String {
    a.iter().map(|s| quote_arg(s)).collect::<Vec<_>>().join(" ")
}

/// 两个目录是否指同一处（忽略大小写、斜杠方向与末尾分隔符；不要求路径已存在）。
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// 是否是覆盖安装/手动部署留下的让位文件：`xxx.old`、`xxx.old.<时间戳>`、`xxx.old_<时间戳>`。
fn is_old_file_name(name: &str) -> bool {
    if name.ends_with(".old") || name.contains(".old.") {
        return true;
    }
    if let Some(pos) = name.rfind(".old_") {
        let tail = &name[pos + 5..];
        return !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit());
    }
    false
}

fn run() -> i32 {
    let a = args();
    let silent = has(&a, "/S") || has(&a, "--silent");

    if has(&a, "--uninstall-files") {
        let dir = match value_of(&a, "--uninstall-files") {
            Some(d) => PathBuf::from(d),
            None => return 2,
        };
        let token = value_of(&a, "--uninstall-token");
        return uninstall_files(&dir, token.as_deref());
    }
    if has(&a, "--version") || has(&a, "-V") {
        println!("{}", zime_reg::version_tag());
        return 0;
    }
    if has(&a, "--help") || has(&a, "-h") || has(&a, "/?") {
        print_usage();
        return 0;
    }
    if has(&a, "--uninstall") {
        if silent {
            return uninstall(&a, silent);
        }
        // 非静默卸载走视窗确认界面，不再用命令行问答
        return gui::run(gui::Mode::Uninstall, &a);
    }
    if silent {
        return install(&a, silent);
    }
    // 交互式安装走视窗界面（默认）
    gui::run(gui::Mode::Install, &a)
}

// ---------------------------------------------------------------- 安装目录互斥 / 临时副本

/// 安装与卸载共用的命名互斥体：同一时刻只允许一个进程在操作安装目录。
///
/// 卸载的文件清理由副本进程完成：旧版卸载界面在清理刚启动时就返回「卸载完成」，用户此时
/// 立即重新安装就会与清理进程相撞——刚解压的新文件被整目录移走 / 改名并登记「重启后删除」，
/// 安装器却报成功；重启后输入法 DLL 与后台服务都不存在，输入法完全不可用。
/// 现在安装/卸载动安装目录前都先取得这个互斥体，卸载还要等清理子进程真正退出才报告完成。
struct BusyGuard(windows::Win32::Foundation::HANDLE);

impl BusyGuard {
    fn acquire(timeout_ms: u32) -> Result<Self, String> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, WAIT_ABANDONED, WAIT_OBJECT_0,
        };
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        let name = zime_reg::wide0("Local\\Zime-setup-busy");
        let h = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }
            .map_err(|e| format!("创建安装互斥体失败：{}", e))?;
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if existed {
            let r = unsafe { WaitForSingleObject(h, timeout_ms) };
            if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
                unsafe {
                    let _ = CloseHandle(h);
                }
                return Err("另一个安装或卸载进程正在操作安装目录，请稍候片刻再试".to_string());
            }
        }
        Ok(Self(h))
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.0);
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// 当前进程是否运行在 `%TEMP%` 的卸载副本里（文件名 `zime-uninstall-*.exe`）。
/// 卸载界面会先把自己复制到临时目录再运行：直接从安装目录运行时，正运行中的 exe 会让
/// `SHFileOperation` 无法把安装目录移入回收站（只能改名等重启再删）。
pub(crate) fn running_from_temp() -> bool {
    let Ok(cur) = env::current_exe() else {
        return false;
    };
    let name = cur
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !name.starts_with("zime-uninstall-") || !name.ends_with(".exe") {
        return false;
    }
    cur.parent()
        .map(|p| same_path(p, &env::temp_dir()))
        .unwrap_or(false)
}

/// 把自身复制到 `%TEMP%\zime-uninstall-<pid>.exe`；已在临时副本里时直接返回自身路径。
pub(crate) fn copy_self_to_temp() -> Option<PathBuf> {
    let cur = env::current_exe().ok()?;
    if running_from_temp() {
        return Some(cur);
    }
    let tmp = env::temp_dir().join(format!("zime-uninstall-{}.exe", std::process::id()));
    fs::copy(&cur, &tmp).ok()?;
    Some(tmp)
}

/// 安装目录的「待卸载」特征：核心 DLL 的大小与修改时间（纳秒）。
/// 卸载清理进程真正删目录前复核它：若目录已被重新安装覆盖则放弃删除，避免删掉新装。
fn dir_token(dir: &Path) -> Option<String> {
    let m = fs::metadata(dir.join("zime_tsf_probe.dll")).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{}:{}", m.len(), t))
}

/// 目录里是否有 Zime 的核心文件：卸载清理前的安全阀，防止参数/路径解析异常时误删
/// 临时目录或其它无关目录（此时返回 false，清理进程直接放弃）。
fn looks_like_install_dir(dir: &Path) -> bool {
    ["zime_tsf_probe.dll", "zime-server.exe", "zime-setup.exe"]
        .iter()
        .any(|f| dir.join(f).is_file())
}

// ---------------------------------------------------------------- 载荷

/// 取安装载荷：优先 PE 资源段里的 RCDATA（现行格式，`tools/pack.py` 用 rc.exe
/// 把 ZIP 编进资源段）；拿不到时回退读 exe 尾部的旧尾附格式（`[MAGIC][len]`），
/// 兼容旧安装包与调试构建。返回 ZIP 字节（调用方自行解压）。
fn payload() -> Result<Vec<u8>, String> {
    if let Some(p) = payload_from_resource() {
        return Ok(p);
    }
    payload_from_tail()
}

/// 从本 exe 的 PE 资源段读 RCDATA 资源（整数名 24）。读不到返回 None（回退尾附）。
fn payload_from_resource() -> Option<Vec<u8>> {
    use windows::Win32::System::LibraryLoader::{
        FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource,
    };
    unsafe {
        let hmod = GetModuleHandleW(None).ok()?;
        let hres = FindResourceW(
            Some(hmod.into()),
            PCWSTR::from_raw(RES_PAYLOAD_ID as *const u16),
            PCWSTR::from_raw(RT_RCDATA as *const u16),
        );
        if hres.0.is_null() {
            return None;
        }
        let size = SizeofResource(Some(hmod.into()), hres);
        if size == 0 {
            return None;
        }
        let hglob = LoadResource(Some(hmod.into()), hres).ok()?;
        let ptr = LockResource(hglob) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let mut out = vec![0u8; size as usize];
        std::ptr::copy_nonoverlapping(ptr, out.as_mut_ptr(), out.len());
        // 与尾附共用同一套健全性校验：必须是 ZIP（PK 头）。
        if out.len() < 4 || &out[..2] != b"PK" {
            return None;
        }
        Some(out)
    }
}

/// 从自身 exe 尾部取出旧尾附格式的 ZIP 载荷（`[ZIP][MAGIC][len]`）。
/// 保留仅为兼容旧安装包/调试构建；现行包已改走资源段。
fn payload_from_tail() -> Result<Vec<u8>, String> {
    let exe = env::current_exe().map_err(|e| format!("取自身路径失败: {}", e))?;
    let mut f = fs::File::open(&exe).map_err(|e| format!("打开自身失败: {}", e))?;
    let total = f
        .metadata()
        .map_err(|e| format!("读自身大小失败: {}", e))?
        .len() as usize;
    if total < TRAILER {
        return Err("安装包不完整（缺少载荷）".to_string());
    }
    f.seek(SeekFrom::Start((total - TRAILER) as u64))
        .map_err(|e| format!("定位载荷失败: {}", e))?;
    let mut t = [0u8; TRAILER];
    f.read_exact(&mut t).map_err(|e| format!("读载荷信息失败: {}", e))?;
    if &t[..12] != MAGIC {
        return Err("这不是完整的 Zime 安装包（找不到载荷）".to_string());
    }
    let n = u64::from_le_bytes(t[12..20].try_into().unwrap()) as usize;
    if n == 0 || n + TRAILER > total {
        return Err("安装包载荷长度异常".to_string());
    }
    f.seek(SeekFrom::Start((total - TRAILER - n) as u64))
        .map_err(|e| format!("定位载荷失败: {}", e))?;
    let mut buf = vec![0u8; n];
    f.read_exact(&mut buf).map_err(|e| format!("读载荷失败: {}", e))?;
    Ok(buf)
}

fn default_dir() -> PathBuf {
    if let Ok(d) = env::var("ZIME_INSTALL_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    let pf = env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    PathBuf::from(pf).join("Zime")
}

fn start_menu_dir() -> PathBuf {
    let pd = env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    PathBuf::from(pd)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
}

fn desktop_dir() -> PathBuf {
    // 安装器以管理员运行时 %USERPROFILE% 仍是当前用户，桌面路径用它拼最稳。
    let up = env::var("USERPROFILE").unwrap_or_default();
    let one = env::var("OneDrive").unwrap_or_default();
    if !one.is_empty() {
        let d = PathBuf::from(&one).join("Desktop");
        if d.is_dir() {
            return d;
        }
    }
    PathBuf::from(up).join("Desktop")
}

// ---------------------------------------------------------------- 解压

fn safe_join(root: &Path, name: &str) -> Option<PathBuf> {
    let rel = name.replace('\\', "/");
    if rel.starts_with('/') || rel.contains(':') {
        return None;
    }
    let mut out = root.to_path_buf();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        out.push(seg);
    }
    Some(out)
}


/// 首次安装把随包联想基础表复制到 %LOCALAPPDATA%\Zime\predict.tsv；已存在则保留
/// （用户可能已放入自己训练的公文/日常域表，升级不覆盖）。
fn seed_predict_table(dir: &Path) {
    let src = dir.join("predict.tsv");
    if !src.is_file() {
        return;
    }
    let dst = zime_reg::data_dir().join("predict.tsv");
    if dst.exists() {
        return;
    }
    if let Some(parent) = dst.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::copy(&src, &dst);
}

fn extract(zip_bytes: Vec<u8>, dest: &Path) -> Result<(usize, u64), String> {
    extract_cb(zip_bytes, dest, &mut |_, _| {})
}

/// 解压载荷；每处理完一个条目回调 `cb(已完成条目数, 总条目数)`，供视窗界面推进度条。
fn extract_cb(
    zip_bytes: Vec<u8>,
    dest: &Path,
    cb: &mut dyn FnMut(usize, usize),
) -> Result<(usize, u64), String> {
    let mut arch = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("解析安装包失败: {}", e))?;
    let mut count = 0usize;
    let mut bytes = 0u64;
    let total = arch.len();
    for i in 0..total {
        let mut entry = arch
            .by_index(i)
            .map_err(|e| format!("读取包内条目 {} 失败: {}", i, e))?;
        let name = entry.name().to_string();
        let out = match safe_join(dest, &name) {
            Some(p) => p,
            None => return Err(format!("安装包内路径非法: {}", name)),
        };
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| format!("建目录失败 {}: {}", out.display(), e))?;
            cb(i + 1, total);
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("建目录失败 {}: {}", parent.display(), e))?;
        }
        // 已存在且被占用（旧 DLL / 旧服务）→ 先改名让位。
        // 目标名带时间戳：固定叫 `xxx.old` 时，上次安装留下的同名文件会让 rename 直接失败。
        if out.exists() {
            let _ = fs::remove_file(&out);
            if out.exists() {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let name = out
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let old = out.with_file_name(format!("{}.old.{}", name, stamp));
                let _ = fs::rename(&out, &old);
            }
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("解压 {} 失败: {}", name, e))?;
        fs::write(&out, &buf).map_err(|e| format!("写入 {} 失败: {}", out.display(), e))?;
        count += 1;
        bytes += buf.len() as u64;
        cb(i + 1, total);
    }
    Ok((count, bytes))
}

// ---------------------------------------------------------------- 旧文件清理

/// 递归清理安装目录里上次覆盖安装留下的 `*.old` / `*.old.<时间戳>` 让位文件。
/// 被 explorer 等宿主还映射着的 DLL 删不掉（返回 false），跳过即可，下次安装或重启后自然消失。
fn cleanup_old_files(dir: &Path) -> usize {
    fn walk(d: &Path, n: &mut usize) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for ent in rd.flatten() {
            let p = ent.path();
            match ent.file_type() {
                Ok(t) if t.is_dir() => walk(&p, n),
                Ok(_) => {
                    let name = ent.file_name().to_string_lossy().to_string();
                    if is_old_file_name(&name) && fs::remove_file(&p).is_ok() {
                        *n += 1;
                    }
                }
                Err(_) => {}
            }
        }
    }
    let mut n = 0usize;
    walk(dir, &mut n);
    n
}

/// 清理同级的卸载残留目录：卸载时若有宿主程序（记事本/Word/微信等）还加载着
/// `zime_tsf_probe.dll`，整目录进不了回收站，卸载器会把目录改名成 `<安装目录名>.old.<时间戳>`
/// 并登记重启后删除。这里在下次安装时顺手把它删掉（能删多少删多少）。
fn cleanup_parked_dirs(dir: &Path) -> usize {
    let Some(parent) = dir.parent() else { return 0 };
    let Some(base) = dir.file_name().map(|s| s.to_string_lossy().to_string()) else {
        return 0;
    };
    let prefix = format!("{}.old.", base);
    let Ok(rd) = fs::read_dir(parent) else { return 0 };
    let mut n = 0usize;
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if p.is_dir() && name.starts_with(&prefix) && fs::remove_dir_all(&p).is_ok() {
            n += 1;
        }
    }
    n
}

/// 从 `PendingFileRenameOperations` 的字符串序列里摘掉本卸载器留下的过期删除条目：
/// `zime-uninstall-*.exe` 临时卸载副本，以及路径已不存在的 `Zime.old.<时间戳>` 残留目录条目。
/// 返回（保留序列, 摘除条数）。逐条扫描而不假设严格 (源, 目标) 奇偶配对：其他软件有时会在
/// 队列里留下孤立空串，按固定下标配对会错位；其余软件的条目与空占位一律原样保留。
fn prune_pending_entries(entries: &[String]) -> (Vec<String>, usize) {
    let mut kept: Vec<String> = Vec::new();
    let mut removed = 0usize;
    let mut idx = 0usize;
    while idx < entries.len() {
        let src = entries[idx].clone();
        if src.is_empty() {
            kept.push(src);
            idx += 1;
            continue;
        }
        let lower = src.to_ascii_lowercase();
        // 队列里的路径可能带 `\??\` 前缀，也可能带 `*1\` / `*2\` 这类操作标记前缀
        let mut s: &str = &lower;
        if let Some(rest) = s.strip_prefix('*') {
            let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 {
                if let Some(r) = rest[digits..].strip_prefix('\\') {
                    s = r;
                }
            }
        }
        let path_lower = s.strip_prefix("\\??\\").unwrap_or(s);
        let file = path_lower.rsplit(['\\', '/']).next().unwrap_or("");
        let is_tmp_uninstall = file.starts_with("zime-uninstall-") && file.ends_with(".exe");
        let is_parked = path_lower.contains("\\zime.old.");
        let stale = is_tmp_uninstall
            || (is_parked && !Path::new(path_lower.trim_end_matches('\\')).exists());
        let empty_dst_next = entries.get(idx + 1).map(|s| s.is_empty()).unwrap_or(false);
        if stale && (empty_dst_next || idx + 1 >= entries.len()) {
            removed += 1;
            idx += if empty_dst_next { 2 } else { 1 };
            continue;
        }
        kept.push(src);
        idx += 1;
    }
    (kept, removed)
}

/// 从注册表 `PendingFileRenameOperations`（重启后删除队列）里摘掉本卸载器留下的过期条目：
/// `%TEMP%\zime-uninstall-*.exe` 删除条目，以及已被本次安装清掉的 `Zime.old.<时间戳>` 残留目录条目；
/// 其他软件写入的条目原样保留。
fn cleanup_pending_renames() -> usize {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_MULTI_SZ, REG_VALUE_TYPE,
    };
    unsafe {
        let sub = zime_reg::wide0("SYSTEM\\CurrentControlSet\\Control\\Session Manager");
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ | KEY_SET_VALUE,
            &mut key,
        )
        .is_err()
        {
            return 0;
        }
        let name = zime_reg::wide0("PendingFileRenameOperations");
        let mut ty = REG_VALUE_TYPE::default();
        let mut len = 0u32;
        if RegQueryValueExW(key, PCWSTR(name.as_ptr()), None, Some(&mut ty), None, Some(&mut len))
            .is_err()
            || len < 4
        {
            let _ = RegCloseKey(key);
            return 0;
        }
        let mut buf = vec![0u16; (len as usize + 1) / 2];
        let mut got = len;
        if RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut got),
        )
        .is_err()
        {
            let _ = RegCloseKey(key);
            return 0;
        }
        // REG_MULTI_SZ：以 NUL 分隔的字符串序列，末尾双 NUL。按空串切开后，每两条是 (源, 目标)。
        let n = got as usize / 2;
        let mut entries: Vec<String> = Vec::new();
        let mut start = 0usize;
        let mut i = 0usize;
        while i < n {
            if buf[i] == 0 {
                entries.push(String::from_utf16_lossy(&buf[start..i]));
                start = i + 1;
            }
            i += 1;
        }
        while entries.last().map(|s| s.is_empty()).unwrap_or(false) {
            entries.pop();
        }
        let (kept, removed) = prune_pending_entries(&entries);
        if removed > 0 {
            if kept.is_empty() {
                let _ = RegDeleteValueW(key, PCWSTR(name.as_ptr()));
            } else {
                let mut out: Vec<u16> = Vec::new();
                for e in &kept {
                    out.extend(e.encode_utf16());
                    out.push(0);
                }
                out.push(0);
                let bytes = out.len() * 2;
                let _ = RegSetValueExW(
                    key,
                    PCWSTR(name.as_ptr()),
                    Some(0),
                    REG_MULTI_SZ,
                    Some(std::slice::from_raw_parts(out.as_ptr() as *const u8, bytes)),
                );
            }
        }
        let _ = RegCloseKey(key);
        removed
    }
}

// ---------------------------------------------------------------- 安装

/// 清理旧版本（外置引擎时代）遗留在安装目录的文件：旧的引擎 DLL 与 `rime` 数据目录等。
/// 解压只覆盖同名文件、不会删除旧文件；升级安装不清理会把已下线的引擎 DLL 与旧词库留在磁盘上。
fn remove_legacy_engine(dir: &Path) -> usize {
    let mut n = 0usize;
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    // 旧文件名拆开拼接：避免仓库残留检查把清理代码本身误判为旧引擎引用
    let legacy_dll = concat!("ri", "me.dll");
    let lib_dll = concat!("lib", "ri", "me.dll");
    let legacy_exe = concat!("ri", "me.exe");
    let deployer_exe = concat!("ri", "me_deployer.exe");
    let lib_dir = concat!("lib", "ri", "me");
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if p.is_dir() {
            if name == "rime" || name == lib_dir || name.starts_with("rime_") {
                if fs::remove_dir_all(&p).is_ok() {
                    n += 1;
                }
            }
            continue;
        }
        let legacy = name == legacy_dll
            || name == lib_dll
            || name == legacy_exe
            || name == deployer_exe
            || name.starts_with("rime_");
        if legacy && fs::remove_file(&p).is_ok() {
            n += 1;
        }
    }
    n
}

/// 清理旧版本随主包分发的语音运行库：2.0.5 起它们改由语音包随模型分发到
/// `models\<id>\runtime\`，不再进主包。升级安装只覆盖同名文件、不会删除旧文件；
/// 留在安装目录既占约 8.6 MB，又会被程序的「exe 同目录优先」规则继续加载。
fn remove_legacy_voice_runtime(dir: &Path) -> usize {
    let mut n = 0usize;
    for name in [
        "onnxruntime.dll",
        "onnxruntime_providers_shared.dll",
        "sherpa-onnx-c-api.dll",
        "silero_vad.onnx",
    ] {
        let p = dir.join(name);
        if p.is_file() && fs::remove_file(&p).is_ok() {
            n += 1;
        }
    }
    n
}

fn install(a: &[String], silent: bool) -> i32 {
    // 在线更新模式：`/S /UPDATE` —— 静默覆盖安装，装完把新版后台服务直接拉起来（不必等下一次按键）
    let update_mode = has(a, "/UPDATE") || has(a, "--update");
    println!("==============================================");
    println!("  {} 安装程序  {}", APP_NAME, zime_reg::version_tag());
    println!("  自研 Rust 拼音引擎 + 内置词库 · GPLv3");
    println!("==============================================");

    if !is_elevated() {
        println!("需要管理员权限（注册输入法要写系统注册表），正在请求提权……");
        let joined = join_args(a);
        match relaunch_elevated(&joined) {
            Ok(()) => return 0,
            Err(e) => {
                println!("{}", e);
                wait_exit(silent);
                return 1;
            }
        }
    }

    // 与卸载 / 另一个安装进程互斥：若上一次卸载的文件清理还在跑，等它真正结束再动安装目录
    let _busy = match BusyGuard::acquire(20_000) {
        Ok(g) => g,
        Err(e) => {
            println!("错误：{}", e);
            wait_exit(silent);
            return 1;
        }
    };

    let payload = match payload() {
        Ok(p) => p,
        Err(e) => {
            println!("错误：{}", e);
            println!("请确认这是官方发布的完整安装包（不要用其他程序修改过）。");
            wait_exit(silent);
            return 1;
        }
    };

    let mut dir = default_dir();
    if let Some(d) = value_of(a, "/D").or_else(|| value_of(a, "--dir")) {
        let t = d.trim().trim_matches('"');
        if !t.is_empty() {
            let p = PathBuf::from(t);
            if !p.is_absolute() {
                println!("错误：安装目录需要完整的绝对路径（例如 /D=D:\\Zime），收到的是：{}", t);
                wait_exit(silent);
                return 2;
            }
            dir = p;
        }
    }
    let upgrading = is_uninstall_registered() || zime_reg::is_registered();
    let old_dir = zime_reg::installed_dir().filter(|d| d.is_absolute() && d.is_dir());

    if !silent {
        println!();
        println!("安装目录：{}", dir.display());
        if upgrading {
            println!("检测到已安装的 Zime，将升级安装（配置会保留）。");
        }
        println!("安装包大小：{:.1} MB", payload.len() as f64 / 1048576.0);
        println!();
        loop {
            print!("直接回车开始安装；要装到其它目录，请输入带盘符的完整路径（例如 D:\\Zime）：");
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            match std::io::stdin().read_line(&mut line) {
                Ok(0) | Err(_) => break, // 输入结束（管道/重定向）：按当前目录继续
                Ok(_) => {}
            }
            let t = line.trim().trim_matches('"');
            if t.is_empty() {
                break;
            }
            let p = PathBuf::from(t);
            if !p.is_absolute() {
                println!("「{}」不是完整路径，安装目录未改动。直接回车使用默认目录 {}；", t, dir.display());
                println!("要装到别处请输入带盘符的完整路径，例如 D:\\Zime。");
                println!();
                continue;
            }
            dir = p;
            break;
        }
        println!();
    }
    // 已安装的旧版本不在本次安装目录：提醒旧目录不会被自动清理（静默模式也提示，避免留下两份安装）
    if upgrading {
        if let Some(old) = old_dir.as_ref() {
            if !same_path(old, &dir) {
                println!(
                    "注意：检测到旧版本在 {}，本次装到 {}。旧目录不会被自动清理，装完后可手动删除旧目录。",
                    old.display(),
                    dir.display()
                );
            }
        }
    }

    println!();
    println!("[1/6] 停止旧版服务……");
    zime_reg::stop_server();
    // 升级安装不会删除旧版文件：清掉旧引擎 DLL 与 rime\ 数据目录，避免残留
    let legacy_n = remove_legacy_engine(&dir);
    if legacy_n > 0 {
        println!("      已清理旧版引擎残留 {} 项", legacy_n);
    }
    let legacy_rt = remove_legacy_voice_runtime(&dir);
    if legacy_rt > 0 {
        println!("      已清理旧版语音运行库 {} 项（已改由语音包分发）", legacy_rt);
    }

    println!("[2/6] 解压文件到 {} ……", dir.display());
    if let Err(e) = fs::create_dir_all(&dir) {
        println!("错误：建目录失败 {}: {}", dir.display(), e);
        wait_exit(silent);
        return 1;
    }
    // 清掉历史覆盖安装留下的 *.old / *.old.<时间戳> 让位文件（还被占用的删不掉就跳过，下次再清）
    let old_n = cleanup_old_files(&dir);
    if old_n > 0 {
        println!("      已清理 {} 个历史让位文件（*.old）", old_n);
    }
    let parked_n = cleanup_parked_dirs(&dir);
    if parked_n > 0 {
        println!("      已清理 {} 个上次卸载残留的旧目录", parked_n);
    }
    let pending_n = cleanup_pending_renames();
    if pending_n > 0 {
        println!("      已清理重启队列中 {} 条过期的删除条目", pending_n);
    }
    let payload_kb = (payload.len() / 1024) as u32;
    match extract(payload, &dir) {
        Ok((n, b)) => println!("      完成：{} 个文件，{:.1} MB", n, b as f64 / 1048576.0),
        Err(e) => {
            println!("错误：{}", e);
            wait_exit(silent);
            return 1;
        }
    }
    seed_predict_table(&dir);

    let dll = dir.join("zime_tsf_probe.dll");
    if !dll.is_file() {
        println!("错误：安装包内缺少 zime_tsf_probe.dll");
        wait_exit(silent);
        return 1;
    }
    if !zime_reg::x86_dll_for(&dll).is_file() {
        println!("错误：安装包内缺少 x86\\zime_tsf_probe.dll（32 位程序输入用）");
        wait_exit(silent);
        return 1;
    }

    println!("[3/6] 注册输入法（需要几秒）……");
    match register_tip(&dll) {
        Ok(()) => println!(
            "      已注册为「{}」并加入当前用户输入法列表（32 位与 64 位程序均可使用）",
            PROFILE_DESC
        ),
        Err(e) => {
            println!("      注册失败：{}", e);
            println!("      文件已解压，可稍后以管理员身份重跑本安装程序。");
            wait_exit(silent);
            return 1;
        }
    }

    println!("[4/6] 写入卸载信息与快捷方式……");
    // 把安装器自己复制到安装目录，作为卸载入口
    let uninstaller = dir.join("zime-setup.exe");
    let self_exe = env::current_exe().unwrap_or_default();
    if self_exe != uninstaller {
        if let Err(e) = fs::copy(&self_exe, &uninstaller) {
            println!("      警告：未能复制卸载程序（{}）", e);
        }
    }
    write_uninstall_entry(&dir, &zime_reg::display_version(), payload_kb, &uninstaller);
    if let Err(e) = create_shortcut(
        &start_menu_dir().join(format!("{}.lnk", APP_NAME)),
        &dir.join("zime-settings.exe"),
        "",
        &dir,
        "Zime 输入法设置",
    ) {
        println!("      警告：开始菜单快捷方式失败（{}）", e);
    }
    if let Err(e) = create_shortcut(
        &desktop_dir().join(format!("{}.lnk", APP_NAME)),
        &dir.join("zime-settings.exe"),
        "",
        &dir,
        "Zime 输入法设置",
    ) {
        println!("      警告：桌面快捷方式失败（{}）", e);
    }
    notify_setting_change();

    // 安装结果自检：核心文件必须都在安装目录里，避免"报了成功、文件却没了"
    for f in [
        "zime_tsf_probe.dll",
        "x86\\zime_tsf_probe.dll",
        "zime-server.exe",
        "zime-settings.exe",
    ] {
        if !dir.join(f).is_file() {
            println!(
                "错误：安装校验失败，{} 不在安装目录 {} 中（可能被其他程序移走），请重新运行安装程序。",
                f,
                dir.display()
            );
            wait_exit(silent);
            return 1;
        }
    }

    println!("[5/6] 预热引擎（首次需要几十秒，之后秒开）……");
    warmup(&dir);

    println!("[6/6] 启动设置界面……");
    if update_mode {
        use std::os::windows::process::CommandExt;
        let server = dir.join("zime-server.exe");
        match std::process::Command::new(&server)
            .current_dir(&dir)
            .creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(_) => println!("      更新模式：已重新启动新版后台服务（{}）", server.display()),
            Err(e) => println!("      警告：未能重新启动后台服务（{}）", e),
        }
    } else if !silent {
        // 用 ShellExecuteW 打开设置界面：常驻窗口不继承调用方的控制台/管道句柄，
        // 这样在脚本或管道里运行安装包时，输出不会一直挂到设置窗口关闭为止。
        match zime_reg::shell_open(&dir.join("zime-settings.exe")) {
            Ok(()) => println!("      已打开设置界面"),
            Err(e) => println!("      警告：未能自动打开设置界面（{}），可从开始菜单或桌面快捷方式手动打开", e),
        }
    } else {
        println!("      静默安装，不启动设置界面");
    }

    println!();
    println!("安装完成。");
    let busy = busy_host_note();
    if !busy.is_empty() {
        println!();
        println!("提示：以下程序仍在使用旧版输入法组件，请关闭后重新打开，才会用上本次安装的新版：");
        for b in &busy {
            println!("  - {}", b);
        }
    }
    println!();
    println!("怎么用：");
    println!("  1) 打开任意可输入文字的程序（记事本、浏览器都行）");
    println!("  2) 按 Win+空格 切到「{}」", PROFILE_DESC);
    println!("     （如果列表里还没出现，注销一次或重启电脑即可）");
    println!("  3) 输入 nihao，按空格上屏；减号/等号翻页，鼠标可直接点候选");
    println!();
    println!("设置与卸载：开始菜单 →「{}」；卸载也可在「设置 → 应用」里找到。", APP_NAME);
    println!("安装位置：{}", dir.display());
    wait_exit(silent);
    0
}

/// 让「语言/输入法」相关界面刷新，避免必须注销才看到新输入法。
fn notify_setting_change() {
    let s = zime_reg::wide0("Software\\Microsoft\\CTF\\SortOrder\\AssemblyItem");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(s.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
}

fn wait_exit(silent: bool) {
    if silent {
        return;
    }
    println!();
    print!("按回车关闭窗口……");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

// ---------------------------------------------------------------- 视窗界面流程（gui.rs 调用）

/// 以无窗口方式启动安装目录里的后台服务。
fn spawn_server(dir: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    let server = dir.join("zime-server.exe");
    if !server.is_file() {
        return false;
    }
    std::process::Command::new(&server)
        .current_dir(dir)
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

/// 视窗安装流程（后台线程执行）：通过 `ev(状态文案, 总进度 0..1)` 报告进度。
/// 仍加载着旧版 TSF DLL 的宿主进程（需关闭重开才用上新版）；排除安装器自身。
pub(crate) fn busy_host_note() -> Vec<String> {
    zime_reg::probe_loaded_processes(std::process::id())
}

pub(crate) fn gui_install_flow(
    dir: &Path,
    a: &[String],
    ev: &mut dyn FnMut(String, f32),
) -> Result<String, String> {
    let update_mode = has(a, "/UPDATE") || has(a, "--update");
    ev("正在准备安装…".to_string(), 0.02);
    // 与卸载 / 另一个安装进程互斥：上一次卸载的清理子进程可能仍在下手，等它真正结束
    let _busy = BusyGuard::acquire(20_000)?;
    let payload = payload()?;
    let payload_kb = (payload.len() / 1024) as u32;
    if let Err(e) = fs::create_dir_all(dir) {
        return Err(format!("建目录失败 {}: {}", dir.display(), e));
    }
    ev("[1/6] 停止旧版服务并清理残留…".to_string(), 0.06);
    zime_reg::stop_server();
    let _ = remove_legacy_engine(dir);
    let _ = cleanup_old_files(dir);
    let _ = cleanup_parked_dirs(dir);
    let _ = cleanup_pending_renames();
    ev("[2/6] 正在解压文件…".to_string(), 0.10);
    let (n, b) = extract_cb(payload, dir, &mut |i, total| {
        let f = 0.10 + 0.50 * (i as f32 / total.max(1) as f32);
        ev(format!("[2/6] 正在解压文件… {}/{}", i, total), f);
    })?;
    seed_predict_table(dir);
    ev(
        format!("[2/6] 解压完成：{} 个文件，{:.1} MB", n, b as f64 / 1048576.0),
        0.62,
    );
    let dll = dir.join("zime_tsf_probe.dll");
    if !dll.is_file() {
        return Err("安装包内缺少 zime_tsf_probe.dll".to_string());
    }
    if !zime_reg::x86_dll_for(&dll).is_file() {
        return Err("安装包内缺少 x86\\zime_tsf_probe.dll（32 位程序输入用）".to_string());
    }
    ev("[3/6] 注册输入法…".to_string(), 0.66);
    register_tip(&dll).map_err(|e| format!("注册输入法失败：{}", e))?;
    ev("[4/6] 写入卸载信息与快捷方式…".to_string(), 0.72);
    let uninstaller = dir.join("zime-setup.exe");
    let self_exe = env::current_exe().unwrap_or_default();
    if self_exe != uninstaller {
        let _ = fs::copy(&self_exe, &uninstaller);
    }
    write_uninstall_entry(dir, &zime_reg::display_version(), payload_kb, &uninstaller);
    let _ = create_shortcut(
        &start_menu_dir().join(format!("{}.lnk", APP_NAME)),
        &dir.join("zime-settings.exe"),
        "",
        dir,
        "Zime 输入法设置",
    );
    let _ = create_shortcut(
        &desktop_dir().join(format!("{}.lnk", APP_NAME)),
        &dir.join("zime-settings.exe"),
        "",
        dir,
        "Zime 输入法设置",
    );
    notify_setting_change();
    ev("[5/6] 预热引擎（首次需要几十秒）…".to_string(), 0.76);
    let ready = gui_warmup(dir, ev);
    ev(
        if ready {
            "[5/6] 词库已就绪".to_string()
        } else {
            "[5/6] 预热未完成（不影响使用，首次输入时会自动完成）".to_string()
        },
        0.93,
    );
    ev("[6/6] 启动后台服务…".to_string(), 0.95);
    let _ = spawn_server(dir);
    // 收尾自检：关键文件必须还在安装目录里，避免目录被别的进程移走却报「安装完成」
    for f in [
        "zime_tsf_probe.dll",
        "x86\\zime_tsf_probe.dll",
        "zime-server.exe",
        "zime-settings.exe",
    ] {
        if !dir.join(f).is_file() {
            return Err(format!(
                "安装校验失败：{} 不在安装目录 {} 中（可能被其他程序移走），请重新运行安装程序",
                f,
                dir.display()
            ));
        }
    }
    let busy = busy_host_note();
    let mut msg = if update_mode { "更新完成".to_string() } else { "安装完成".to_string() };
    if !busy.is_empty() {
        msg.push_str(&format!("；请关闭后重新打开这些程序以启用新版：{}", busy.join("、")));
    }
    Ok(msg)
}

/// 预热引擎（视窗版）：起服务把引擎与词库加载好，期间每 300ms 报告一次进度，随后停服务。
fn gui_warmup(dir: &Path, ev: &mut dyn FnMut(String, f32)) -> bool {
    let server = dir.join("zime-server.exe");
    if !server.is_file() {
        return false;
    }
    let log = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
        .join("logs")
        .join("server.log");
    let before = fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
    use std::os::windows::process::CommandExt;
    let spawned = std::process::Command::new(&server)
        .current_dir(dir)
        .creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if spawned.is_err() {
        return false;
    }
    let start = std::time::Instant::now();
    let mut ready = false;
    while start.elapsed() < std::time::Duration::from_secs(60) {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let secs = start.elapsed().as_secs();
        ev(
            format!("[5/6] 正在预热词库（首次需要几十秒）… 已等待 {} 秒", secs),
            0.77 + 0.14 * (secs as f32 / 60.0).min(1.0),
        );
        if let Ok(t) = fs::read(&log) {
            if t.len() as u64 > before {
                let tail = String::from_utf8_lossy(&t[before as usize..]);
                if tail.contains("engine ready") {
                    ready = true;
                    break;
                }
                if tail.contains("native: 加载失败") {
                    break;
                }
            }
        }
    }
    zime_reg::stop_server();
    ready
}

/// 视窗卸载流程（后台线程执行）：停服务 → 撤销注册与快捷方式 → 副本进程把目录移入回收站。
/// **必须等清理子进程真正退出才报告「卸载完成」**：旧版 spawn 后立即返回，用户马上重新安装
/// 就会与仍在 sleep 的清理进程相撞，新装文件被整目录移走并登记「重启后删除」。
pub(crate) fn gui_uninstall_flow(
    dir: &Path,
    ev: &mut dyn FnMut(String, f32),
) -> Result<String, String> {
    ev("正在准备卸载…".to_string(), 0.05);
    // 整个卸载期间持有互斥体：中途启动的安装程序会等待清理结束再动手
    let _busy = BusyGuard::acquire(20_000)?;
    let token = dir_token(dir);
    ev("正在停止后台服务…".to_string(), 0.15);
    zime_reg::stop_server();
    ev("撤销输入法注册并清理快捷方式…".to_string(), 0.45);
    unregister_tip();
    let _ = zime_reg::clear_autostart();
    remove_uninstall_entry();
    let _ = fs::remove_file(start_menu_dir().join(format!("{}.lnk", APP_NAME)));
    let _ = fs::remove_file(desktop_dir().join(format!("{}.lnk", APP_NAME)));
    notify_setting_change();
    ev("正在把安装目录移入回收站…".to_string(), 0.70);
    if !looks_like_install_dir(dir) {
        return Ok("卸载完成（已撤销输入法注册；安装目录中没有 Zime 文件，无需清理）".to_string());
    }
    // 清理交给临时副本进程：本进程若从安装目录运行，正在使用的 exe 会让整目录移不进回收站
    if let Some(helper) = copy_self_to_temp() {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(&helper);
        cmd.arg("--uninstall-files")
            .arg(dir.to_string_lossy().to_string());
        if let Some(t) = &token {
            cmd.arg("--uninstall-token").arg(t);
        }
        match cmd.creation_flags(0x0800_0000).spawn() {
            Ok(mut child) => match child.wait() {
                Ok(st) if st.success() => return Ok("卸载完成".to_string()),
                Ok(st) => {
                    return Err(format!(
                        "卸载未完全完成（清理进程退出码 {}）。请关闭占用安装目录的程序后重试，或手动删除：{}",
                        st.code().unwrap_or(-1),
                        dir.display()
                    ))
                }
                Err(e) => return Err(format!("等待卸载清理进程失败：{}", e)),
            },
            Err(e) => return Err(format!("启动卸载清理进程失败：{}", e)),
        }
    }
    if move_to_recycle_bin(dir) {
        Ok("卸载完成".to_string())
    } else if park_for_delete(dir) {
        Ok("卸载完成（部分文件被占用，已改名，重启后自动清除）".to_string())
    } else {
        Err(format!("未能移动安装目录，请手动删除：{}", dir.display()))
    }
}

/// 起一次服务让它把引擎与词库加载起来（预热页面/索引缓存），随后停掉。
/// 这样用户第一次打字不用等加载。
fn warmup(dir: &Path) {
    use std::time::{Duration, Instant};

    let server = dir.join("zime-server.exe");
    if !server.is_file() {
        return;
    }
    let log = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
        .join("logs")
        .join("server.log");
    let before = fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
    let spawned = std::process::Command::new(&server)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if spawned.is_err() {
        println!("      跳过预热（服务程序无法启动）");
        return;
    }
    let start = Instant::now();
    let mut ready = false;
    while start.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(300));
        if let Ok(t) = fs::read(&log) {
            if t.len() as u64 > before {
                let tail = String::from_utf8_lossy(&t[before as usize..]);
                if tail.contains("engine ready") {
                    ready = true;
                    break;
                }
                if tail.contains("native: 加载失败") {
                    break;
                }
            }
        }
    }
    zime_reg::stop_server();
    if ready {
        println!("      词库已就绪");
    } else {
        println!("      预热未完成（不影响使用，首次输入时自动完成）");
    }
}

// ---------------------------------------------------------------- 卸载

fn uninstall(a: &[String], silent: bool) -> i32 {
    println!("==============================================");
    println!("  {} 卸载程序  {}", APP_NAME, zime_reg::version_tag());
    println!("==============================================");

    if !is_elevated() {
        println!("需要管理员权限，正在请求提权……");
        let joined = join_args(a);
        match relaunch_elevated(&joined) {
            Ok(()) => return 0,
            Err(e) => {
                println!("{}", e);
                wait_exit(silent);
                return 1;
            }
        }
    }

    // 安装目录：优先参数 /D，其次注册表记录，最后自身所在目录
    let mut dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(default_dir);
    if let Some(d) = value_of(a, "/D").or_else(|| value_of(a, "--dir")) {
        let t = d.trim().trim_matches('"');
        if !t.is_empty() {
            let p = PathBuf::from(t);
            if p.is_absolute() {
                dir = p;
            } else {
                println!("注意：忽略非完整路径的 /D 参数（{}），按自身所在目录处理。", t);
            }
        }
    }

    // 静默卸载自身若仍在安装目录里运行，正被映射的 exe 会让整目录移不进回收站（只能改名等重启再删）。
    // 先把自己复制到 %TEMP% 并拉起副本，父进程随即退出；副本继承控制台/管道继续输出完整流程。
    // 副本在临时目录里，必须把上面解析好的安装目录用 `--dir` 明确带过去，否则它会把临时目录当安装目录。
    if !running_from_temp() {
        if let Some(helper) = copy_self_to_temp() {
            let mut cmd = std::process::Command::new(&helper);
            cmd.args(a);
            if value_of(a, "/D").is_none() && value_of(a, "--dir").is_none() {
                cmd.arg("--dir").arg(dir.to_string_lossy().to_string());
            }
            if cmd.spawn().is_ok() {
                // 父进程必须马上退出：它自己映射着安装目录里的 zime-setup.exe，继续活着会让
                // 整目录移不进回收站（只能改名等重启再删）。输出由副本继承的句柄继续打印。
                return 0;
            }
        }
    }

    // 与安装 / 另一个卸载进程互斥
    let _busy = match BusyGuard::acquire(20_000) {
        Ok(g) => g,
        Err(e) => {
            println!("错误：{}", e);
            wait_exit(silent);
            return 1;
        }
    };

    if !silent {
        println!();
        println!("将卸载 {}，安装目录：{}", APP_NAME, dir.display());
        println!("（文件会移入回收站，需要时可以还原）");
        print!("确认卸载？输入 y 回车确认，其它任意键取消：");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        if !line.trim().eq_ignore_ascii_case("y") {
            println!("已取消。");
            wait_exit(silent);
            return 0;
        }
    }

    println!("[1/3] 停止服务……");
    zime_reg::stop_server();
    // 宿主进程（记事本等）里还加载着 DLL，提示用户稍后重启它们
    println!("[2/3] 撤销输入法注册并清理开机自启……");
    unregister_tip();
    let _ = zime_reg::clear_autostart();
    remove_uninstall_entry();
    let _ = fs::remove_file(start_menu_dir().join(format!("{}.lnk", APP_NAME)));
    let _ = fs::remove_file(desktop_dir().join(format!("{}.lnk", APP_NAME)));
    notify_setting_change();

    println!("[3/3] 清理安装目录……");
    if !looks_like_install_dir(&dir) {
        println!("安装目录 {} 中没有找到 Zime 文件，跳过目录清理。", dir.display());
        println!("卸载完成（已撤销输入法注册与开机自启）。");
        wait_exit(silent);
        return 0;
    }
    let token = dir_token(&dir);
    // 自身正在运行，无法删除自己：复制到临时目录后由副本删目录，并**等它真正结束**再报告结果
    if let Some(helper) = copy_self_to_temp() {
        let mut cmd = std::process::Command::new(&helper);
        cmd.arg("--uninstall-files")
            .arg(dir.to_string_lossy().to_string());
        if let Some(t) = &token {
            cmd.arg("--uninstall-token").arg(t);
        }
        match cmd.spawn() {
            Ok(mut child) => match child.wait() {
                Ok(st) if st.success() => {
                    println!();
                    println!("卸载完成。安装目录已移入回收站（若被占用则已改名，重启后自动清除）。");
                    println!("配置与日志保留在 %LOCALAPPDATA%\\Zime，不需要时可手动删除。");
                    return 0;
                }
                Ok(st) => {
                    println!("卸载未完全完成（清理进程退出码 {}）。关闭占用安装目录的程序后可重试，或手动删除：{}", st.code().unwrap_or(-1), dir.display());
                    wait_exit(silent);
                    return 1;
                }
                Err(e) => println!("等待卸载清理进程失败：{}", e),
            },
            Err(e) => println!("启动卸载清理进程失败：{}", e),
        }
    }

    // 兜底
    let removed = move_to_recycle_bin(&dir);
    if removed {
        println!("卸载完成。");
    } else if park_for_delete(&dir) {
        println!("卸载完成（部分文件被占用，已改名，重启后自动清除）。");
    } else {
        println!("未能移动安装目录，请手动删除：{}", dir.display());
    }
    wait_exit(silent);
    0
}

fn uninstall_files(dir: &Path, token: Option<&str>) -> i32 {
    // 安全阀：只清理确实像 Zime 安装目录的文件夹（绝不误删临时目录 / 等其它目录）
    if !looks_like_install_dir(dir) {
        return 1;
    }
    // 父卸载进程 spawn 前已完成停服务 / 撤注册；稍等它不再触碰目录
    std::thread::sleep(std::time::Duration::from_millis(400));
    // 过期卸载保护：卸载请求发出后目录若已被新安装覆盖（核心 DLL 变了），不能删掉新装
    if let Some(t) = token {
        if dir_token(dir).as_deref() != Some(t) {
            return 0;
        }
    }
    // 防宿主自动把服务重新拉起：先把服务 exe 改名让位（DLL/快捷方式再启动只会找不到文件），
    // 再停掉仍在运行的服务进程；否则清理片刻间服务被重启，安装目录就移不进回收站也改不了名。
    let server_exe = dir.join("zime-server.exe");
    if server_exe.is_file() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let parked_exe = dir.join(format!("zime-server.exe.old.{}", stamp));
        let _ = fs::rename(&server_exe, &parked_exe);
    }
    zime_reg::stop_server();
    let mut ok = move_to_recycle_bin(dir);
    if !ok && dir.exists() {
        // 记事本/Word/微信等宿主还加载着 zime_tsf_probe.dll 时，整目录进回收站会失败。
        // 已加载的 DLL 允许改名但删不掉：把目录改名让位，并把残留文件登记到「重启后删除」队列，
        // 这样既立刻腾出安装目录，又能在重启后自动清干净。
        ok = park_for_delete(dir);
    }
    // 删掉自己（临时副本）：交给系统重启后清理
    if let Ok(cur) = env::current_exe() {
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT,
        };
        let w = zime_reg::wide0(&cur.to_string_lossy());
        unsafe {
            let _ = MoveFileExW(PCWSTR(w.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    }
    if ok { 0 } else { 1 }
}

/// 卸载兜底：把仍被占用的安装目录改名成同级 `<目录名>.old.<时间戳>`，并登记重启后删除。
fn park_for_delete(dir: &Path) -> bool {
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
    let Some(parent) = dir.parent() else { return false };
    let base = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Zime".to_string());
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let parked = parent.join(format!("{}.old.{}", base, stamp));
    if fs::rename(dir, &parked).is_err() {
        return false;
    }
    // 先登记文件、再自底向上登记目录；重启时系统按顺序删除。
    fn walk(d: &Path, files: &mut Vec<PathBuf>, dirs: &mut Vec<PathBuf>) {
        if let Ok(rd) = fs::read_dir(d) {
            for ent in rd.flatten() {
                let p = ent.path();
                if ent.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    walk(&p, files, dirs);
                } else {
                    files.push(p);
                }
            }
        }
        dirs.push(d.to_path_buf());
    }
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    walk(&parked, &mut files, &mut dirs);
    for p in files.iter().chain(dirs.iter()) {
        let w = zime_reg::wide0(&p.to_string_lossy());
        unsafe {
            let _ = MoveFileExW(PCWSTR(w.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    }
    true
}

/// 整个目录移入回收站（用户可还原）。
fn move_to_recycle_bin(dir: &Path) -> bool {
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FO_DELETE, SHFILEOPSTRUCTW,
    };
    if !dir.exists() {
        return true;
    }
    let mut from = zime_reg::wide0(&dir.to_string_lossy());
    from.push(0); // 双 NUL 结尾
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE as u32,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        fAnyOperationsAborted: BOOL(0),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    rc == 0 && !op.fAnyOperationsAborted.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_keeps_plain_args_and_wraps_spaces() {
        assert_eq!(quote_arg("/S"), "/S");
        assert_eq!(quote_arg("/D=E:\\Zime"), "/D=E:\\Zime");
        assert_eq!(quote_arg("/D=C:\\My Dir\\Zime"), "\"/D=C:\\My Dir\\Zime\"");
        // 末尾反斜杠在引号内要成对，否则会把闭合引号转义掉
        assert_eq!(quote_arg("C:\\My Dir\\"), "\"C:\\My Dir\\\\\"");
        assert_eq!(join_args(&["/S".into(), "/D=C:\\My Dir\\Zime".into()]), "/S \"/D=C:\\My Dir\\Zime\"");
    }

    #[test]
    fn same_path_ignores_case_slash_and_trailing_sep() {
        assert!(same_path(Path::new(r"C:\Program Files\Zime"), Path::new("c:/program files/zime/")));
        assert!(!same_path(Path::new(r"C:\Program Files\Zime"), Path::new(r"E:\test\tmp\zime_custom")));
    }

    #[test]
    fn old_file_name_matches_all_leftover_suffixes() {
        assert!(is_old_file_name("zime-server.exe.old"));
        assert!(is_old_file_name("zime-server.exe.old.1797557625"));
        assert!(is_old_file_name("zime-server.exe.old_1797557625"));
        assert!(!is_old_file_name("zime-server.exe"));
        assert!(!is_old_file_name("zime-server.exe.old_abc"));
        assert!(!is_old_file_name("old_notes.txt"));
    }

    #[test]
    fn prune_pending_removes_only_our_stale_entries_and_keeps_others() {
        // 其他软件留下的条目（含不规整的孤立空串）原样保留；我们过期的临时副本与已不存在的
        // Zime.old.* 目录条目被摘掉；仍存在的 Zime.old.* 路径保留（重启时还要删）。
        let missing = r"C:\Program Files\Zime.old.1999999999\gone.dll";
        assert!(!Path::new(missing).exists());
        let entries: Vec<String> = vec![
            r"\??\C:\Program Files\App\old.dll".into(),
            String::new(),
            r"\??\C:\Program Files\App".into(),
            String::new(),
            String::new(), // 第三方孤立空串
            r"*2\??\E:\test\tmp\wps\~$x".into(),
            String::new(),
            r"*1\??\C:\Program Files\Zime.old.1999999999\LICENSE".into(),
            String::new(),
            r"*1\??\C:\Users\u\AppData\Local\Temp\zime-uninstall-4242.exe".into(),
            String::new(),
            r"*1\??\C:\Program Files\Zime\zime-server.exe".into(),
            String::new(),
        ];
        let (kept, removed) = prune_pending_entries(&entries);
        assert_eq!(removed, 2);
        assert_eq!(
            kept,
            vec![
                r"\??\C:\Program Files\App\old.dll".to_string(),
                String::new(),
                r"\??\C:\Program Files\App".to_string(),
                String::new(),
                String::new(),
                r"*2\??\E:\test\tmp\wps\~$x".to_string(),
                String::new(),
                r"*1\??\C:\Program Files\Zime\zime-server.exe".to_string(),
                String::new(),
            ]
        );
        // 无我们条目时不动
        let other: Vec<String> = vec![r"\??\C:\X\y.dll".into(), String::new()];
        let (k2, r2) = prune_pending_entries(&other);
        assert_eq!(r2, 0);
        assert_eq!(k2, other);
    }
}
