//! Zime P0 注册器：注册 / 卸载探针 TIP，并把 DLL 复制到固定目录以便热替换。
//!
//! 用法：
//!   zime-ctl install [dll路径]   首次注册（写 HKLM，需管理员）+ 部署 DLL
//!   zime-ctl deploy  [dll路径]   只把新 DLL 覆盖到固定位置（日常更新用，无需管理员）
//!   zime-ctl uninstall           撤销注册
//!   zime-ctl status              查看当前注册状态
//!   zime-ctl selftest            自检：加载 DLL + 用类工厂创建 TIP 对象

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zime_reg::{
    install_layout_or_tip, is_registered, registered_dll_path, PROFILE_DESC,
};

/// 把「Zime 输入法」加进当前用户的输入法列表（幂等）。
fn add_to_user_list() -> Result<(), String> {
    install_layout_or_tip(true)?;
    println!("已把「{}」加入当前用户的输入法列表。", PROFILE_DESC);
    println!("若 Win+空格 列表里还没出现，注销重新登录一次（或重启 explorer）。");
    Ok(())
}


fn dev_dll_path() -> PathBuf {
    let local = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    local.join("Zime").join("dev").join("zime_tsf_probe.dll")
}

fn resolve_src(src_arg: Option<String>) -> Result<PathBuf, String> {
    let src: PathBuf = match src_arg {
        Some(p) => PathBuf::from(p),
        None => env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("zime_tsf_probe.dll")))
            .unwrap_or_else(|| PathBuf::from("zime_tsf_probe.dll")),
    };
    if !src.is_file() {
        return Err(format!("找不到 DLL：{}", src.display()));
    }
    Ok(src)
}

fn copy_to_dev(src: &PathBuf, dst: &PathBuf) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}: {}", parent.display(), e))?;
        // 清理上次改名遗留的旧文件（删不掉的说明还被占用，忽略）
        if let Ok(rd) = fs::read_dir(parent) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("zime_tsf_probe_old_") {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
    }
    match fs::copy(src, dst) {
        Ok(_) => Ok(()),
        Err(_) => {
            // 目标被加载中的进程占用，无法覆盖；但同一目录内可以改名。
            // 旧进程继续用旧映像，新进程加载新文件，注册表路径不用动。
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let old = dst.with_file_name(format!("zime_tsf_probe_old_{}.dll", stamp));
            if dst.exists() {
                fs::rename(dst, &old).map_err(|e| {
                    format!(
                        "旧 DLL 改名失败（{} → {}）：{}",
                        dst.display(),
                        old.display(),
                        e
                    )
                })?;
            }
            fs::copy(src, dst).map_err(|e| {
                format!(
                    "复制 DLL 失败（{} → {}）：{}",
                    src.display(),
                    dst.display(),
                    e
                )
            })?;
            println!(
                "旧 DLL 仍被占用，已改名为 {}；新 DLL 已就位（新开的程序会用新版）。",
                old.display()
            );
            Ok(())
        }
    }
}

/// 源 DLL 同目录若带 `x86\zime_tsf_probe.dll`（安装布局），同步部署到 dev\x86 供 32 位宿主加载。
fn copy_x86_to_dev(src: &Path) -> Result<(), String> {
    let x86_src = zime_reg::x86_dll_for(src);
    if !x86_src.is_file() {
        return Ok(());
    }
    let dst = zime_reg::x86_dll_for(&dev_dll_path());
    copy_to_dev(&x86_src, &dst)?;
    println!("已更新 32 位 DLL：{}", dst.display());
    Ok(())
}

fn dev_dir() -> PathBuf {
    dev_dll_path().parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

fn dev_server_path() -> PathBuf {
    dev_dir().join("zime-server.exe")
}

fn stop_server() -> Result<(), String> {
    zime_reg::stop_server();
    Ok(())
}

/// 找出现在仍加载着探针 DLL 的进程（旧 DLL 的宿主，需重开才会用新版）。
fn loaded_process_names() -> Vec<String> {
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
            if pid != 0 && pid != std::process::id() {
                if let Ok(msnap) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) {
                    let mut me = MODULEENTRY32W {
                        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
                        ..Default::default()
                    };
                    let mut mok = Module32FirstW(msnap, &mut me).is_ok();
                    while mok {
                        let name = String::from_utf16_lossy(
                            &me.szModule[..me.szModule.iter().position(|&c| c == 0).unwrap_or(me.szModule.len())],
                        );
                        if name.eq_ignore_ascii_case("zime_tsf_probe.dll") {
                            let pname = String::from_utf16_lossy(
                                &pe.szExeFile[..pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len())],
                            );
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


/// 日常更新：先停服务、换服务 exe，再换 DLL（被占用则改名回退），最后核验注册表/时间/旧宿主。
fn deploy(src_arg: Option<String>) -> Result<(), String> {
    let src = resolve_src(src_arg)?;
    let dst = dev_dll_path();
    // 1) 服务 exe（引擎/词表在这里，更新它不需要动 DLL）
    let server_src = src
        .parent()
        .map(|p| p.join("zime-server.exe"))
        .unwrap_or_else(|| PathBuf::from("zime-server.exe"));
    if server_src.is_file() {
        let _ = stop_server();
        let server_dst = dev_server_path();
        // 引擎退出时要落盘用户词库，进程可能晚几百毫秒才真正释放 exe；重试复制
        let mut copied: std::io::Result<u64> = Ok(0);
        for _ in 0..40 {
            copied = fs::copy(&server_src, &server_dst);
            if copied.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        match copied {
            Ok(_) => println!("已更新服务：{}", server_dst.display()),
            Err(e) => println!(
                "服务 exe 复制失败（{}），旧服务继续可用：{}",
                server_dst.display(),
                e
            ),
        }
    } else {
        println!("未找到 {}，跳过服务更新。", server_src.display());
    }
    // 2) TSF DLL（64 位 + 同目录 x86 子目录里的 32 位）
    copy_to_dev(&src, &dst)?;
    copy_x86_to_dev(&src)?;
    // 3) 核验
    let meta = fs::metadata(&dst).map_err(|e| format!("读取 {} 失败: {}", dst.display(), e))?;
    println!(
        "DLL：{}（{} 字节，修改时间 {:?}）",
        dst.display(),
        meta.len(),
        meta.modified().ok()
    );
    match registered_dll_path() {
        Some(p) if PathBuf::from(&p).eq(&dst) => println!("注册表 InprocServer32 已指向该文件 ✓"),
        Some(p) => println!("注意：注册表 InprocServer32 指向 {}，与部署位置不一致，请重跑 install", p),
        None => println!("注意：未读到 InprocServer32（可能尚未注册，请先 install）"),
    }
    let hosts = loaded_process_names();
    if hosts.is_empty() {
        println!("没有进程加载旧 DLL ✓");
    } else {
        println!("仍加载旧 DLL 的进程：{}", hosts.join("、"));
        println!("→ 这些程序需关掉重开才会用新版（其余程序不受影响）。");
    }
    Ok(())
}

/// 日志：打印路径与末尾若干行；clear 子命令清空。
fn logs(arg: Option<String>) -> Result<(), String> {
    let dir = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Zime")
        .join("logs");
    let files = [dir.join("probe.log"), dir.join("server.log")];
    if arg.as_deref() == Some("clear") {
        for f in &files {
            let _ = fs::remove_file(f);
        }
        println!("已清空探针/服务日志");
        return Ok(());
    }
    println!("日志目录：{}", dir.display());
    for f in &files {
        let title = f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        match fs::read_to_string(f) {
            Ok(s) => {
                let lines: Vec<&str> = s.lines().collect();
                let start = lines.len().saturating_sub(25);
                println!("--- {}（{} 行，显示最后 {} 行）---", title, lines.len(), lines.len() - start);
                for l in &lines[start..] {
                    println!("{}", l);
                }
            }
            Err(_) => println!("--- {}（无）---", title),
        }
    }
    Ok(())
}

/// 一键验收：调用同目录的 zime-sim.exe --e2e（快照/激活/用例/复原现场都在里面）。
fn e2e() -> Result<(), String> {
    let sim = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("zime-sim.exe")))
        .filter(|p| p.is_file())
        .ok_or_else(|| "找不到同目录的 zime-sim.exe（先 cargo build）".to_string())?;
    let status = std::process::Command::new(&sim)
        .arg("--e2e")
        .status()
        .map_err(|e| format!("启动 zime-sim 失败: {}", e))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("e2e 验收未通过（退出码 {:?}），详见上面输出与 zime-ctl logs", status.code()))
    }
}

fn install(src_arg: Option<String>) -> Result<(), String> {
    let src = resolve_src(src_arg)?;
    let dst = dev_dll_path();
    copy_to_dev(&src, &dst)?;
    copy_x86_to_dev(&src)?;
    zime_reg::register_tip(&dst)?;
    println!("已注册：{}", dst.display());
    println!("已加入当前用户的输入法列表。");
    println!(
        "下一步：打开记事本，按 Win+空格 切到「{}」，输入 nihao 再按空格。",
        PROFILE_DESC
    );
    Ok(())
}

fn uninstall() -> Result<(), String> {
    zime_reg::unregister_tip();
    let dll = dev_dll_path();
    let x86 = zime_reg::x86_dll_for(&dll);
    if x86.is_file() {
        let _ = fs::remove_file(&x86);
    }
    if dll.is_file() {
        if let Err(e) = fs::remove_file(&dll) {
            println!("已撤销注册；DLL 仍被占用未删除（{}）：{}", dll.display(), e);
            return Ok(());
        }
    }
    println!("已撤销注册并删除 {}", dll.display());
    Ok(())
}

fn selftest() -> Result<(), String> {
    zime_reg::selftest(&dev_dll_path())?;
    println!("selftest OK：类工厂能创建 TIP 对象，ITfTextInputProcessor 接口可用");
    Ok(())
}

fn status() {
    let dst = dev_dll_path();
    println!(
        "DLL 位置：{}（{}）",
        dst.display(),
        if dst.is_file() { "存在" } else { "不存在" }
    );
    println!(
        "注册状态：{}（{}）",
        if is_registered() { "已注册" } else { "未注册" },
        match registered_dll_path() {
            Some(p) => p,
            None => "HKLM Software\\Classes\\CLSID 无记录".to_string(),
        }
    );
    match zime_reg::registered_dll_path_x86() {
        Some(p) => println!("32 位注册：{}", p),
        None => println!("32 位注册：未登记（32 位程序不会加载 Zime）"),
    }
    println!("Profile：{} / zh-CN", PROFILE_DESC);
    let srv = dev_server_path();
    println!(
        "服务：{}（{}），管道{}",
        srv.display(),
        if srv.is_file() { "存在" } else { "不存在" },
        if zime_reg::server_running() { "已就绪" } else { "未运行（首次上屏时 DLL 会自动拉起）" }
    );
    let hosts = loaded_process_names();
    if !hosts.is_empty() {
        println!("加载着探针 DLL 的进程：{}", hosts.join("、"));
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");
    match cmd {
        "install" => install(args.get(2).cloned()),
        "deploy" => deploy(args.get(2).cloned()),
        "add-to-list" => add_to_user_list(),
        "uninstall" => uninstall(),
        "selftest" => selftest(),
        "e2e" => e2e(),
        "logs" => logs(args.get(2).cloned()),
        "stop-server" => {
            stop_server()?;
            println!("服务已停止（下次上屏会自动重启）");
            Ok(())
        }
        "status" => {
            status();
            Ok(())
        }
        _ => {
            println!("用法：zime-ctl install [dll路径] | deploy [dll路径] | add-to-list | uninstall | status | selftest | e2e | logs [clear] | stop-server");
            Ok(())
        }
    }
}

fn main() {
    // Rust 的 println! 输出 UTF-8 字节；cmd 默认代码页 936 会把中文打成乱码。
    // 临时切到 65001，退出前恢复，免得影响后面的批处理 echo。
    use windows::Win32::System::Console::{GetConsoleOutputCP, SetConsoleOutputCP};
    let old_cp = unsafe { GetConsoleOutputCP() };
    if old_cp != 0 && old_cp != 65001 {
        unsafe {
            let _ = SetConsoleOutputCP(65001);
        }
    }
    let result = run();
    if old_cp != 0 && old_cp != 65001 {
        unsafe {
            let _ = SetConsoleOutputCP(old_cp);
        }
    }
    if let Err(e) = result {
        eprintln!("错误：{}", e);
        std::process::exit(1);
    }
}
