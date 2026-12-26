//! 自动化冒烟测试：激活「Zime 输入法」→ 起记事本 → 注入按键 → 读回记事本文本。
//! 用法：zime-sim [键序列，默认 "nihao "]
//! 输出：记事本编辑区里最终的文字（用来判断预编辑顺序、上屏结果）。
//! 另提供 `--e2e`（一键验收）与 `--bench`（实机端到端性能基准，见 bench.rs）。

mod bench;

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use windows::core::{GUID, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, TerminateProcess, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    mouse_event, SendInput, HKL, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
use windows::Win32::UI::TextServices::{ITfInputProcessorProfileMgr, CLSID_TF_InputProcessorProfiles};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumChildWindows, EnumWindows, FindWindowW, GetClassNameW,
    GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, SendMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, WM_GETTEXT,
    WM_GETTEXTLENGTH,
};

/// 候选窗（由 zime-server 进程创建）当前是否可见。
fn candidate_window_visible() -> bool {
    let cls: Vec<u16> = "ZimeCandidateWindow\0".encode_utf16().collect();
    match unsafe { FindWindowW(windows::core::PCWSTR(cls.as_ptr()), None) } {
        Ok(h) => !h.is_invalid() && unsafe { IsWindowVisible(h).as_bool() },
        Err(_) => false,
    }
}

/// 候选窗在屏幕上的矩形 (left, top, right, bottom) 与其所在显示器的 DPI 缩放（1.0 = 96 DPI）。
fn candidate_window_rect() -> Option<(i32, i32, i32, i32, f64)> {
    let cls: Vec<u16> = "ZimeCandidateWindow\0".encode_utf16().collect();
    let h = unsafe { FindWindowW(windows::core::PCWSTR(cls.as_ptr()), None) }.ok()?;
    if h.is_invalid() || !unsafe { IsWindowVisible(h).as_bool() } {
        return None;
    }
    let mut rc = windows::Win32::Foundation::RECT::default();
    unsafe { GetWindowRect(h, &mut rc) }.ok()?;
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) };
    let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
    Some((rc.left, rc.top, rc.right, rc.bottom, scale))
}

/// 当前候选窗形态：读 `%LOCALAPPDATA%\Zime\config.ini` 的 `cand_style=`（服务端 SET 后即时落盘），
/// 缺省 double。
fn cand_style_now() -> String {
    let p = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("Zime")
        .join("config.ini");
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("cand_style=")
                    .map(|v| v.trim().to_string())
            })
        })
        .unwrap_or_else(|| "double".to_string())
}

const CLSID_TIP: GUID = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a01);
const GUID_PROFILE: GUID = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a02);
const LANGID_ZH_CN: u16 = 0x0804;

#[derive(Clone)]
struct WinInfo {
    hwnd: HWND,
    class: String,
    title: String,
    pid: u32,
}

struct ListCtx {
    out: Vec<WinInfo>,
}

extern "system" fn enum_all(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut ListCtx) };
    if unsafe { IsWindowVisible(hwnd).as_bool() } {
        let mut cbuf = [0u16; 128];
        let cn = unsafe { GetClassNameW(hwnd, &mut cbuf) }.max(0) as usize;
        let class = String::from_utf16_lossy(&cbuf[..cn]);
        let mut tbuf = [0u16; 256];
        let tn = unsafe { GetWindowTextW(hwnd, &mut tbuf) }.max(0) as usize;
        let title = String::from_utf16_lossy(&tbuf[..tn]);
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        ctx.out.push(WinInfo {
            hwnd,
            class,
            title,
            pid,
        });
    }
    BOOL(1)
}

fn list_visible_windows() -> Vec<WinInfo> {
    let mut ctx = ListCtx { out: Vec::new() };
    unsafe {
        let _ = EnumWindows(
            Some(enum_all),
            LPARAM(&mut ctx as *mut ListCtx as isize),
        );
    }
    ctx.out
}

/// 记事本主窗口：类名/标题含 Notepad（Win11 新版记事本类名就是 Notepad）。
fn is_notepad(w: &WinInfo) -> bool {
    let c = w.class.to_ascii_lowercase();
    let t = w.title.to_ascii_lowercase();
    c.contains("notepad") || t.contains("notepad") || t.contains("记事本")
}

extern "system" fn enum_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
    let name = String::from_utf16_lossy(&buf[..n]);
    if name.contains("RichEdit") || name.contains("Edit") {
        let ctx = unsafe { &mut *(lparam.0 as *mut Option<HWND>) };
        *ctx = Some(hwnd);
        return BOOL(0);
    }
    BOOL(1)
}

fn find_edit_child(parent: HWND) -> Option<HWND> {
    let mut found: Option<HWND> = None;
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(enum_child),
            LPARAM(&mut found as *mut Option<HWND> as isize),
        );
    }
    found
}

fn send_vk(vk: u16) {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    unsafe {
        let n = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        if n == 0 {
            println!("SendInput 失败: {:?}", windows::core::Error::from_thread());
        }
    }
}

fn read_text(hwnd: HWND) -> String {
    let len = unsafe {
        SendMessageW(hwnd, WM_GETTEXTLENGTH, Some(WPARAM(0)), Some(LPARAM(0)))
    }
    .0 as usize;
    if len == 0 {
        return String::new();
    }
    let mut buf: Vec<u16> = vec![0; len + 1];
    unsafe {
        SendMessageW(
            hwnd,
            WM_GETTEXT,
            Some(WPARAM(len + 1)),
            Some(LPARAM(buf.as_mut_ptr() as isize)),
        );
    }
    String::from_utf16_lossy(&buf[..len])
}

/// 强抢前台：当前进程不是前台进程时 SetForegroundWindow 会被拒，借 AttachThreadInput 绕过。
fn force_foreground(hwnd: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let cur_thread = GetCurrentThreadId();
        let _ = AttachThreadInput(cur_thread, fg_thread, true);
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = AttachThreadInput(cur_thread, fg_thread, false);
        if GetForegroundWindow() == hwnd {
            return true;
        }
        // 备用：Win11 前台锁拦截 SetForegroundWindow 时，模拟一次 Alt 键拿到切换许可
        send_vk(0x12);
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        GetForegroundWindow() == hwnd
    }
}

fn kill_pid(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
}

/// 截屏存 BMP（只用 GDI，不引第三方库）。用法：zime-sim --shot 输出路径.bmp
fn screenshot(path: &str) -> std::io::Result<()> {
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let env_i = |k: &str| -> Option<i32> { std::env::var(k).ok().and_then(|v| v.parse().ok()) };
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let x0 = env_i("SHOT_X").unwrap_or(0);
        let y0 = env_i("SHOT_Y").unwrap_or(0);
        let w = env_i("SHOT_W").unwrap_or(sw) as usize;
        let h = env_i("SHOT_H").unwrap_or(sh) as usize;
        let hdc = GetDC(None);
        let memdc = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w as i32, h as i32);
        let old = SelectObject(memdc, bmp.into());
        let _ = BitBlt(memdc, 0, 0, w as i32, h as i32, Some(hdc), x0, y0, SRCCOPY);

        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: h as i32,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let row_size = ((w * 3 + 3) / 4) * 4;
        let mut buf = vec![0u8; row_size * h];
        GetDIBits(
            memdc,
            bmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(memdc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(memdc);
        ReleaseDC(None, hdc);

        // 写 BMP（24 位，bottom-up）
        let mut out: Vec<u8> = Vec::with_capacity(54 + buf.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((54 + buf.len()) as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(w as i32).to_le_bytes());
        out.extend_from_slice(&(h as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(buf.len() as u32).to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&buf);
        std::fs::write(path, &out)
    }
}

// ---------------------------------------------------------------------------
// 一键验收（--e2e）：快照原输入法 → 切探针 → 独立临时文档 → 用例断言 → 清理并复原
// ---------------------------------------------------------------------------

fn probe_log_text() -> String {
    let p = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Zime")
        .join("logs")
        .join("probe.log");
    std::fs::read(&p)
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_default()
}

/// 经命名管道查询候选窗当前显示的一页候选（`CURITEMS`），不重算、不改状态。
/// 服务日志默认只记摘要（完整候选表受 ZIME_LOG_VERBOSE 控制），所以期望值直接向服务要。
fn current_page_items() -> Vec<String> {
    use std::io::{BufRead, BufReader, Write};
    let Ok(mut f) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\zime-server")
    else {
        return Vec::new();
    };
    if f.write_all(b"CURITEMS\n").is_err() {
        return Vec::new();
    }
    let mut line = String::new();
    if BufReader::new(f).read_line(&mut line).is_err() {
        return Vec::new();
    }
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.first() != Some(&"LIST") {
        return Vec::new();
    }
    let decode = |h: &str| -> Option<String> {
        if h.len() % 2 != 0 {
            return None;
        }
        let mut bs = Vec::with_capacity(h.len() / 2);
        for i in (0..h.len()).step_by(2) {
            bs.push(u8::from_str_radix(&h[i..i + 2], 16).ok()?);
        }
        String::from_utf8(bs).ok()
    };
    parts.iter().skip(2).filter_map(|t| decode(t)).collect()
}

fn e2e_type(s: &str) {
    for ch in s.chars() {
        let vk: u16 = match ch {
            ' ' => 0x20,
            c if c.is_ascii_lowercase() => (c as u8).to_ascii_uppercase() as u16,
            c if c.is_ascii_uppercase() => c as u16,
            c if c.is_ascii_digit() => c as u16,
            _ => continue,
        };
        send_vk(vk);
        sleep(Duration::from_millis(110));
    }
}

fn e2e_ctrl_s() {
    use windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_KEYUP as UP;
    let mk = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { UP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [mk(0x11, false), mk(0x53, false), mk(0x53, true), mk(0x11, true)];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn e2e() -> i32 {
    use windows::Win32::UI::TextServices::{TF_INPUTPROCESSORPROFILE, GUID_TFCAT_TIP_KEYBOARD};
    let mgr: ITfInputProcessorProfileMgr = match unsafe {
        CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(m) => m,
        Err(e) => {
            println!("e2e: CoCreateInstance 失败：{}", e);
            return 2;
        }
    };
    // 1) 快照当前激活的输入法，测完复原
    let mut snap: TF_INPUTPROCESSORPROFILE = unsafe { std::mem::zeroed() };
    let snap_ok = unsafe { mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut snap) }.is_ok();

    // 2) 起独立临时文档（全新文件，不碰用户已开的记事本/文档）
    let tmp = std::env::temp_dir().join(format!("zime-e2e-{}.txt", std::process::id()));
    let _ = std::fs::write(&tmp, b"");
    let stem = tmp.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut child = match Command::new("notepad.exe").arg(&tmp).spawn() {
        Ok(c) => c,
        Err(e) => {
            println!("e2e: 启动 notepad 失败：{}", e);
            let _ = std::fs::remove_file(&tmp);
            return 2;
        }
    };
    let child_pid = child.id();
    let mut target: Option<WinInfo> = None;
    for _ in 0..60 {
        sleep(Duration::from_millis(150));
        if let Some(w) = list_visible_windows().into_iter().find(|w| {
            is_notepad(w) && (w.pid == child_pid || w.title.to_lowercase().contains(&stem))
        }) {
            target = Some(w);
            break;
        }
    }
    let Some(target) = target else {
        println!("e2e: 没等到临时记事本窗口");
        kill_pid(child_pid);
        let _ = std::fs::remove_file(&tmp);
        return 2;
    };
    let hwnd = target.hwnd;

    // 3) 把目标窗口置前，然后用 Win+Space 逐次切换输入法，靠“探针日志是否新增按键”判定是否切到探针。
    //    不用 ActivateProfile：本机实测它对别的进程/会话不可靠（会以为切了其实还在微信输入法）。
    let mut fg = false;
    for _ in 0..25 {
        if force_foreground(hwnd) {
            fg = true;
            break;
        }
        sleep(Duration::from_millis(100));
    }
    sleep(Duration::from_millis(300));

    let win_space = || {
        use windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_KEYUP as UP;
        let mk = |vk: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: if up { UP } else { KEYBD_EVENT_FLAGS(0) },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let inputs = [
            mk(0x5B, false), // Win down
            mk(0x20, false), // Space down
            mk(0x20, true),
            mk(0x5B, true),
        ];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        sleep(Duration::from_millis(350));
    };
    // 当前输入法是不是探针：按一下 a，看探针日志是否增长；不是则把误输入的字母清掉。
    let probe_active = || -> bool {
        let mark = probe_log_text().len();
        send_vk(0x41);
        sleep(Duration::from_millis(250));
        if probe_log_text().len() > mark {
            send_vk(0x1B); // Esc：取消探针的预编辑
            sleep(Duration::from_millis(250));
            true
        } else {
            send_vk(0x08); // 退格：清掉别的输入法/英文误输入的 a
            sleep(Duration::from_millis(120));
            send_vk(0x08);
            sleep(Duration::from_millis(120));
            false
        }
    };

    let mut presses = 0u32;
    while presses < 8 && !probe_active() {
        win_space();
        presses += 1;
    }
    if presses >= 8 {
        println!("e2e: Win+Space 切换 8 次仍未切到「Zime 输入法」（输入法列表里没有它？）");
        kill_pid(child_pid);
        let _ = std::fs::remove_file(&tmp);
        return 2;
    }
    // 再继续切一圈回到探针，量出这一台机器上 Win+Space 的循环长度，用于收尾还原。
    let mut cycle = 0u32;
    loop {
        win_space();
        cycle += 1;
        if probe_active() || cycle >= 8 {
            break;
        }
    }
    println!(
        "已通过 Win+Space 切到「Zime 输入法」（切换 {} 次；循环长度 {}）",
        presses, cycle
    );
    let _ = force_foreground(hwnd);
    sleep(Duration::from_millis(200));
    let edit = find_edit_child(hwnd).unwrap_or(hwnd);
    let text = || read_text(edit);
    let log_mark = probe_log_text().len();

    // 4) 用例
    let mut results: Vec<(String, bool, String)> = Vec::new();
    let mut check = |name: &str, got: &str, want: &str| {
        let ok = got == want;
        results.push((name.to_string(), ok, format!("得到 {:?}，期望 {:?}", got, want)));
    };

    e2e_type("nihao");
    sleep(Duration::from_millis(450));
    check("预编辑 nihao（虚线下划线）", &text(), "nihao");
    check(
        "候选栏可见（ZimeCandidateWindow）",
        if candidate_window_visible() { "可见" } else { "不可见" },
        "可见",
    );
    // 调试用：ZIME_E2E_HOLD_MS 存在时在预编辑态停留一会儿，方便外部截图/肉眼观察候选栏
    if let Ok(ms) = std::env::var("ZIME_E2E_HOLD_MS") {
        if let Ok(ms) = ms.parse::<u64>() {
            sleep(Duration::from_millis(ms));
        }
    }
    send_vk(0x20); // 空格上屏
    sleep(Duration::from_millis(500));
    check("空格上屏 → 你好", &text(), "你好");
    check(
        "提交后候选栏收起",
        if candidate_window_visible() { "可见" } else { "已收起" },
        "已收起",
    );

    e2e_type("nihao");
    sleep(Duration::from_millis(350));
    send_vk(0x20);
    sleep(Duration::from_millis(450));
    check("连续第二次上屏 → 你好你好", &text(), "你好你好");

    // 真实引擎（rime-ice）：翻页 + 数字键选词
    e2e_type("shi");
    sleep(Duration::from_millis(400));
    check("预编辑 shi", &text(), "你好你好shi");
    send_vk(0xBB); // '=' 下一页
    sleep(Duration::from_millis(350));
    let page2 = current_page_items();
    let picked = page2.get(1).cloned().unwrap_or_default();
    send_vk(0x32); // '2' 选第 2 页第 2 个
    sleep(Duration::from_millis(450));
    let base = format!("你好你好{}", picked);
    check("翻页 + 数字键选词 → 第 2 页第 2 个", &text(), &base);

    e2e_type("abc");
    sleep(Duration::from_millis(300));
    send_vk(0x1B); // Esc 取消
    sleep(Duration::from_millis(400));
    check("Esc 取消预编辑", &text(), &base);

    e2e_type("nihao");
    sleep(Duration::from_millis(300));
    send_vk(0x08); // 退格
    sleep(Duration::from_millis(350));
    let after_bs = format!("{}niha", base);
    check("退格删一个字母 → niha", &text(), &after_bs);
    send_vk(0x1B);
    sleep(Duration::from_millis(400));
    check("再按 Esc 清空", &text(), &base);

    // 鼠标点选候选：输入 nihao，点候选窗里第 1 项「1 你好」→ 直接上屏
    e2e_type("nihao");
    sleep(Duration::from_millis(450));
    let mut old_pos = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut old_pos);
    }
    let click_ok = if let Some((l, t, _r, _b, scale)) = candidate_window_rect() {
        // 候选项命中点按 96 DPI 设计度量乘 DPI 缩放：第 1 项永远在第一行，点第一行的纵向中心；
        // 纵向中心只取决于形态（`cand_style`）、与折成几行无关：
        //   单行紧凑 S_PAD_T 6 + S_ROW_H/2 16 = 22
        //   双行     D_PAD_T 8 + D_TOP_H 20 + D_GAP 2 + (D_ROW_H 34 − ITEM_H 32)/2 + ITEM_H/2 16 = 47
        //   展开面板 P_PAD_T 8 + ITEM_H/2 16 = 24
        // 不能拿窗口高度猜形态：单行紧凑放不下时同样折行（两行高 76 ≥ 56），按双行取 47
        // 会落到第二行第一项（第 7 个候选），点成「你」而不是「你好」。
        let y0 = match cand_style_now().as_str() {
            "single" | "single_wrap" => 22.0,
            "panel" => 24.0,
            _ => 47.0,
        };
        let x = l + (28.0 * scale).round() as i32;
        let y = t + (y0 * scale).round() as i32;
        unsafe {
            let _ = SetCursorPos(x, y);
        }
        sleep(Duration::from_millis(120));
        unsafe {
            mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        }
        true
    } else {
        false
    };
    sleep(Duration::from_millis(150));
    unsafe {
        let _ = SetCursorPos(old_pos.x, old_pos.y);
    }
    sleep(Duration::from_millis(350));
    let after_click = text();
    let want_click = format!("{}你好", base);
    check(
        "鼠标点击第 1 个候选 → 你好",
        &after_click,
        if click_ok { &want_click } else { "未找到候选窗" },
    );
    check(
        "点击上屏后候选栏收起",
        if candidate_window_visible() { "可见" } else { "已收起" },
        "已收起",
    );

    // 5) 日志断言（这一段是本次运行新增的内容）
    let chunk_all = probe_log_text();
    // 探针日志超过 512KB 会在写满时被轮转（删旧文件重建），此时旧偏移量失效：
    // 直接把整份新日志当成“本次新增”来断言，避免误报「日志新增 0 字节」。
    let chunk = if chunk_all.len() < log_mark {
        chunk_all.clone()
    } else {
        chunk_all.get(log_mark..).unwrap_or("").to_string()
    };
    let log_has = |pat: &str| chunk.contains(pat);
    let log_ok = log_has(r#"Update spelling="nihao""#)
        && log_has("SetDisplayAttr ok")
        && log_has("DisplayAttributeInfo::GetAttributeInfo called")
        && log_has("candidates(nihao)")
        && log_has("candidates(shi)")
        && log_has("flip 1 -> LIST")
        && log_has(r#"engine=server "nihao" #0 -> "你好""#)
        && !picked.is_empty()
        && chunk.lines().any(|l| {
            l.contains(r#"engine=server "shi" #"#) && l.contains(&format!(r#"-> "{}""#, picked))
        })
        && log_has("Commit \"你好\"")
        && log_has("click candidate idx=0")
        && !log_has("engine=local fallback")
        && !log_has("server unreachable")
        && !log_has("FAIL");
    results.push((
        "日志：显示属性回调 + 引擎走服务 + 无 FAIL".to_string(),
        log_ok,
        format!("日志新增 {} 字节", chunk.len()),
    ));

    // 6) 收尾：保存→正常关窗（不弹确认框），失败才强杀；删临时文件
    e2e_ctrl_s();
    sleep(Duration::from_millis(350));
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(hwnd),
            windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        );
    }
    let mut closed = false;
    for _ in 0..20 {
        sleep(Duration::from_millis(100));
        if !list_visible_windows().iter().any(|w| w.hwnd == hwnd) {
            closed = true;
            break;
        }
    }
    if !closed {
        if target.pid == child_pid {
            kill_pid(child_pid);
        }
    }
    let _ = child.try_wait();
    let _ = std::fs::remove_file(&tmp);

    // 7) 复原输入法
    let mut restored = false;
    if snap_ok {
        restored = unsafe {
            mgr.ActivateProfile(
                snap.dwProfileType,
                snap.langid,
                &snap.clsid,
                &snap.guidProfile,
                snap.hkl,
                0,
            )
        }
        .is_ok();
    }

    // 8) 汇总输出
    let total = results.len();
    let passed = results.iter().filter(|r| r.1).count();
    for (name, ok, detail) in &results {
        println!("[{}] {}（{}）", if *ok { "PASS" } else { "FAIL" }, name, detail);
    }
    println!("前台焦点={}；临时窗口已关闭={}；原输入法已复原={}", fg, closed, restored);
    println!("e2e 结果：{}/{} 通过", passed, total);
    if passed == total {
        0
    } else {
        1
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("--shot") {
        let path = args.get(2).cloned().unwrap_or_else(|| "shot.bmp".to_string());
        match screenshot(&path) {
            Ok(()) => println!("已保存截图: {}", path),
            Err(e) => println!("截图失败: {}", e),
        }
        return;
    }
    if args.get(1).map(|s| s.as_str()) == Some("--list") {
        for w in list_visible_windows() {
            if !w.title.is_empty() {
                let mut rc = windows::Win32::Foundation::RECT::default();
                let _ = unsafe { GetWindowRect(w.hwnd, &mut rc) };
                println!(
                    "hwnd={:?} pid={} rect=({},{} {}, {}) class={:?} title={:?}",
                    w.hwnd, w.pid, rc.left, rc.top, rc.right, rc.bottom, w.class, w.title
                );
            }
        }
        return;
    }
    if args.get(1).map(|s| s.as_str()) == Some("--read") {
        let wins: Vec<WinInfo> = list_visible_windows().into_iter().filter(is_notepad).collect();
        if wins.is_empty() {
            println!("未找到可见的记事本窗口");
            return;
        }
        for w in wins {
            let edit = find_edit_child(w.hwnd);
            let text = read_text(edit.unwrap_or(w.hwnd));
            println!(
                "记事本 pid={} title={:?} edit={:?} 文本={:?}",
                w.pid, w.title, edit, text
            );
        }
        return;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    if args.get(1).map(|s| s.as_str()) == Some("--e2e") {
        std::process::exit(e2e());
    }
    if args.get(1).map(|s| s.as_str()) == Some("--bench") {
        std::process::exit(bench::run(&args[2..]));
    }
    let mgr: ITfInputProcessorProfileMgr = unsafe {
        CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
    }
    .expect("CoCreateInstance(ITfInputProcessorProfileMgr) 失败");

    // 1 = TF_PROFILETYPE_INPUTPROCESSOR
    let mut prof: windows::Win32::UI::TextServices::TF_INPUTPROCESSORPROFILE =
        unsafe { std::mem::zeroed() };
    if let Err(e) = unsafe {
        mgr.GetProfile(
            1,
            LANGID_ZH_CN,
            &CLSID_TIP,
            &GUID_PROFILE,
            HKL(std::ptr::null_mut()),
            &mut prof,
        )
    } {
        println!("GetProfile 失败: {}", e);
        return;
    }
    let mut activated = false;
    for flags in [0u32, 0x2000_0000, 0x1000_0000] {
        match unsafe {
            mgr.ActivateProfile(
                1,
                LANGID_ZH_CN,
                &CLSID_TIP,
                &GUID_PROFILE,
                HKL(std::ptr::null_mut()),
                flags,
            )
        } {
            Ok(()) => {
                println!("已激活「Zime 输入法」(flags=0x{:08X})", flags);
                activated = true;
                break;
            }
            Err(e) => println!("ActivateProfile(flags=0x{:08X}) 失败: {}", flags, e),
        }
    }
    if !activated {
        return;
    }
    sleep(Duration::from_millis(200));

    let before: Vec<HWND> = list_visible_windows()
        .iter()
        .filter(|w| is_notepad(w))
        .map(|w| w.hwnd)
        .collect();
    println!("启动前已有记事本窗口: {}", before.len());

    let _child = Command::new("notepad.exe").spawn().expect("启动 notepad 失败");
    let mut target: Option<WinInfo> = None;
    for _ in 0..50 {
        sleep(Duration::from_millis(150));
        let now: Vec<WinInfo> = list_visible_windows()
            .into_iter()
            .filter(|w| is_notepad(w) && !before.contains(&w.hwnd))
            .collect();
        if let Some(w) = now.into_iter().next() {
            target = Some(w);
            break;
        }
    }
    let Some(target) = target else {
        println!("找不到新建的记事本窗口");
        return;
    };
    let hwnd = target.hwnd;
    println!(
        "目标窗口 hwnd={:?} class={:?} title={:?} pid={}",
        hwnd, target.class, target.title, target.pid
    );
    {
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
        }
        eprintln!("RECT {} {} {} {}", r.left, r.top, r.right - r.left, r.bottom - r.top);
    }
    sleep(Duration::from_millis(500));

    let mut ok = force_foreground(hwnd);
    sleep(Duration::from_millis(200));
    if !ok {
        ok = force_foreground(hwnd);
        sleep(Duration::from_millis(200));
    }
    let fg = unsafe { GetForegroundWindow() };
    println!(
        "置前={} 前台窗口={:?} 目标窗口={:?}",
        ok, fg, hwnd
    );
    if !ok {
        println!("无法抢到前台焦点，放弃注入（免得把键打到别的窗口）");
        kill_pid(target.pid);
        return;
    }

    let keys = std::env::args().nth(1).unwrap_or_else(|| "nihao ".to_string());
    println!("注入键序列: {:?}", keys);
    for ch in keys.chars() {
        let vk: u16 = match ch {
            ' ' => 0x20,
            c if c.is_ascii_lowercase() => (c as u8).to_ascii_uppercase() as u16,
            c if c.is_ascii_uppercase() => c as u16,
            c if c.is_ascii_digit() => c as u16,
            _ => continue,
        };
        send_vk(vk);
        sleep(Duration::from_millis(140));
    }
    sleep(Duration::from_millis(500));
    // 给外部截图留时间：ZIME_SIM_HOLD_MS=5000 时在按键后停 5 秒再读文本
    if let Ok(ms) = std::env::var("ZIME_SIM_HOLD_MS") {
        if let Ok(ms) = ms.parse::<u64>() {
            sleep(Duration::from_millis(ms));
        }
    }

    let edit = find_edit_child(hwnd);
    println!("编辑区控件: {:?}", edit);
    let text = read_text(edit.unwrap_or(hwnd));
    println!("记事本文本: {:?}", text);

    kill_pid(target.pid);
}
