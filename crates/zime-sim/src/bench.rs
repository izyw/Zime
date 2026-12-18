//! 实机端到端性能基准（`zime-sim --bench`）。
//!
//! 与 `zime-bench`（协议级，直接打管道）互补：本模块通过真实的按键注入（SendInput）
//! 在临时记事本里走完整链路 TSF → 探针 → 服务 → 候选窗/文本，量的是用户能感知的延迟：
//! 1. 冷启动：服务被停掉后，第一次按键 → 候选窗出现/候选列表就绪 的耗时；
//! 2. 逐键延迟：首字母→候选窗可见、首字母→候选就绪、后续字母→候选更新、
//!    空格→记事本文本更新（上屏）、空格→候选窗收起；
//! 3. 快速连打：0/5/10/20 ms 间隔是否丢键、错序、候选是否正确；
//! 4. 长文连续输入：整句连打字母（0 ms）→ 候选就绪 → 空格上屏，以及无等待连打压力；
//! 5. 实机候选完整性：逐页翻到底，统计每页条数/总页数/去重总数；
//! 6. 实机词库强度：常用词/整句语料首候选与前 9 命中率；
//! 7. 资源占用：服务进程与记事本进程在整轮压测前后的 CPU/内存/句柄/GDI 增量。
//!
//! 用法：zime-sim --bench [--md 输出.md]
//! 环境变量：ZIME_BENCH_REPS（每句重复次数，默认 3）、ZIME_BENCH_TAG（报告头标记）。
//! 结束时与 `--e2e` 一样：保存并关闭自己打开的记事本、删临时文件、复原原输入法。

use super::*;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, RECT};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetGuiResources, GetProcessHandleCount, GetProcessTimes, GR_GDIOBJECTS,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::TextServices::{TF_INPUTPROCESSORPROFILE, GUID_TFCAT_TIP_KEYBOARD};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

const VK_ESC: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_EQUAL: u16 = 0xBB; // '=' 下一页
const T_DEFAULT: Duration = Duration::from_millis(1500);

fn ms_sleep(ms: u64) {
    sleep(Duration::from_millis(ms));
}

// ---------------------------------------------------------------------------
// 小工具：日志尾随、候选行解析、统计
// ---------------------------------------------------------------------------

fn logs_dir() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Zime")
        .join("logs")
}

struct LogTail {
    path: std::path::PathBuf,
    offset: u64,
    buf: String,
}

impl LogTail {
    fn new(path: std::path::PathBuf) -> LogTail {
        let offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        LogTail {
            path,
            offset,
            buf: String::new(),
        }
    }

    /// 读取自上次以来新增的完整行（处理日志轮转：文件变短则从头读）。
    fn poll(&mut self) -> Vec<String> {
        let len = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if len < self.offset {
            self.offset = 0;
        }
        if len > self.offset {
            if let Ok(mut f) = std::fs::File::open(&self.path) {
                if f.seek(SeekFrom::Start(self.offset)).is_ok() {
                    let mut data = Vec::with_capacity((len - self.offset) as usize);
                    if f.read_to_end(&mut data).is_ok() {
                        self.buf.push_str(&String::from_utf8_lossy(&data));
                        self.offset += data.len() as u64;
                    }
                }
            }
        }
        let mut lines = Vec::new();
        while let Some(pos) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=pos).collect();
            lines.push(line.trim_end().to_string());
        }
        lines
    }

    fn clear(&mut self) {
        let _ = self.poll();
    }
}

fn hex_decode(h: &str) -> Option<String> {
    let b = h.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks(2) {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    String::from_utf8(out).ok()
}

/// 解析探针日志行：`  candidates(nihao)= ["你好", "拟好"] @12,34`
fn parse_candidates_line(line: &str, spelling: &str) -> Option<Vec<String>> {
    let key = format!("candidates({})=", spelling);
    let pos = line.find(&key)?;
    let rest = &line[pos + key.len()..];
    let start = rest.find('[')? + 1;
    let end = rest.rfind(']')?;
    if end < start {
        return None;
    }
    let inner = &rest[start..end];
    let mut out = Vec::new();
    let mut it = inner.chars();
    loop {
        // 跳到下一个引号
        let mut c = it.next();
        while let Some(ch) = c {
            if ch == '"' {
                break;
            }
            c = it.next();
        }
        if c.is_none() {
            break;
        }
        // 读一个被转义的字符串
        let mut s = String::new();
        let mut closed = false;
        while let Some(ch) = it.next() {
            if ch == '\\' {
                if let Some(n) = it.next() {
                    s.push(n);
                }
            } else if ch == '"' {
                closed = true;
                break;
            } else {
                s.push(ch);
            }
        }
        if !closed {
            break;
        }
        out.push(s);
    }
    Some(out)
}

/// 解析探针日志行：`  flip 1 -> LIST 9 6e...`
fn parse_flip_list(line: &str) -> Option<Vec<String>> {
    let pos = line.find("flip 1 -> ")?;
    let rest = &line[pos + "flip 1 -> ".len()..];
    let rest = rest.strip_prefix("LIST ")?;
    let mut it = rest.split_whitespace();
    let n: usize = it.next()?.parse().ok()?;
    let mut out = Vec::with_capacity(n);
    for tok in it.take(n) {
        out.push(hex_decode(tok)?);
    }
    Some(out)
}

fn find_cand_hwnd() -> Option<HWND> {
    let cls: Vec<u16> = "ZimeCandidateWindow\0".encode_utf16().collect();
    let h = unsafe { FindWindowW(PCWSTR(cls.as_ptr()), None) }.ok()?;
    if h.is_invalid() {
        None
    } else {
        Some(h)
    }
}

#[derive(Clone, Copy, Default)]
struct Stats {
    n: usize,
    min: f64,
    p50: f64,
    p90: f64,
    p95: f64,
    p99: f64,
    max: f64,
    mean: f64,
}

impl Stats {
    fn of(mut v: Vec<f64>) -> Stats {
        if v.is_empty() {
            return Stats::default();
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = v.len();
        let pct = |p: f64| -> f64 { v[((n - 1) as f64 * p).round() as usize] };
        Stats {
            n,
            min: v[0],
            p50: pct(0.50),
            p90: pct(0.90),
            p95: pct(0.95),
            p99: pct(0.99),
            max: v[n - 1],
            mean: v.iter().sum::<f64>() / n as f64,
        }
    }
    fn from_durs(v: &[Duration]) -> Stats {
        Stats::of(v.iter().map(|d| d.as_secs_f64() * 1000.0).collect())
    }
    fn row(&self, label: &str) -> String {
        format!(
            "| {} | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
            label, self.n, self.min, self.p50, self.p90, self.p95, self.p99, self.max, self.mean
        )
    }
}

const STATS_HEADER: &str =
    "| 项目 | 次数 | min(ms) | P50(ms) | P90(ms) | P95(ms) | P99(ms) | max(ms) | mean(ms) |\n|---|---:|---:|---:|---:|---:|---:|---:|---:";

#[derive(Clone, Copy, Default)]
struct ProcStat {
    #[allow(dead_code)]
    pid: u32,
    ws_mb: f64,
    private_mb: f64,
    handles: u32,
    gdi: u32,
    user_ms: f64,
    kernel_ms: f64,
}

fn proc_stat(pid: u32) -> ProcStat {
    let mut st = ProcStat {
        pid,
        ..Default::default()
    };
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else {
            return st;
        };
        let mut pmc = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(h, &mut pmc, pmc.cb).is_ok() {
            st.ws_mb = pmc.WorkingSetSize as f64 / 1048576.0;
            st.private_mb = pmc.PagefileUsage as f64 / 1048576.0;
        }
        let mut hc = 0u32;
        if GetProcessHandleCount(h, &mut hc).is_ok() {
            st.handles = hc;
        }
        st.gdi = GetGuiResources(h, GR_GDIOBJECTS);
        let mut c = windows::Win32::Foundation::FILETIME::default();
        let mut e = windows::Win32::Foundation::FILETIME::default();
        let mut k = windows::Win32::Foundation::FILETIME::default();
        let mut u = windows::Win32::Foundation::FILETIME::default();
        if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok() {
            let ft = |f: windows::Win32::Foundation::FILETIME| -> f64 {
                ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10000.0
            };
            st.kernel_ms = ft(k);
            st.user_ms = ft(u);
        }
        let _ = CloseHandle(h);
    }
    st
}

fn find_pid(exe_name: &str) -> Option<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = None;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let name = String::from_utf16_lossy(
                    &pe.szExeFile[..pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len())],
                );
                if name.eq_ignore_ascii_case(exe_name) {
                    out = Some(pe.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        out
    }
}

// ---------------------------------------------------------------------------
// 测试会话（探针激活 + 临时记事本）
// ---------------------------------------------------------------------------

struct Harness {
    edit: HWND,
    tail: LogTail,
    cand: Option<HWND>,
    keys: u64,
    send_durs: Vec<Duration>,
    fails: Vec<String>,
}

impl Harness {
    fn text(&self) -> String {
        read_text(self.edit)
    }

    fn clear_tail(&mut self) {
        self.tail.clear();
    }

    fn send(&mut self, vk: u16) {
        self.keys += 1;
        let t = Instant::now();
        send_vk(vk);
        self.send_durs.push(t.elapsed());
    }

    fn send_letter(&mut self, b: u8) {
        let vk = b.to_ascii_uppercase() as u16;
        self.send(vk);
    }

    fn type_letters(&mut self, s: &str, gap_ms: u64) {
        for b in s.bytes() {
            self.send_letter(b);
            if gap_ms > 0 {
                ms_sleep(gap_ms);
            }
        }
    }

    fn fail(&mut self, msg: String) {
        if self.fails.len() < 60 {
            println!("  [FAIL] {}", msg);
        }
        self.fails.push(msg);
    }

    /// 候选窗是否可见。缓存句柄，句柄失效（服务重启）时自动重新查找。
    fn cand_visible(&mut self) -> bool {
        if let Some(h) = self.cand {
            if unsafe { IsWindowVisible(h).as_bool() } {
                return true;
            }
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(h, &mut rc) }.is_ok() {
                return false;
            }
        }
        match find_cand_hwnd() {
            Some(h) => {
                self.cand = Some(h);
                unsafe { IsWindowVisible(h).as_bool() }
            }
            None => false,
        }
    }

    fn wait_hidden(&mut self, timeout: Duration) -> bool {
        let t0 = Instant::now();
        loop {
            if !self.cand_visible() {
                return true;
            }
            if t0.elapsed() > timeout {
                return false;
            }
            std::thread::yield_now();
        }
    }

    /// 取消当前预编辑并等候选窗收起、日志游标归位。返回取消后记事本文本（应为 base）。
    fn esc_clean(&mut self) -> String {
        self.send(VK_ESC);
        if !self.wait_hidden(Duration::from_millis(600)) {
            self.fail("Esc 后候选窗未收起".to_string());
        }
        ms_sleep(20);
        self.clear_tail();
        self.text()
    }

    fn wait_cand(
        &mut self,
        prefix: &str,
        t0: Instant,
        timeout: Duration,
    ) -> Option<(Duration, Vec<String>)> {
        loop {
            for line in self.tail.poll() {
                if let Some(list) = parse_candidates_line(&line, prefix) {
                    return Some((t0.elapsed(), list));
                }
            }
            if t0.elapsed() > timeout {
                return None;
            }
            std::thread::yield_now();
        }
    }

    fn wait_text(&self, want: &str, t0: Instant, timeout: Duration) -> Option<Duration> {
        loop {
            if self.text() == want {
                return Some(t0.elapsed());
            }
            if t0.elapsed() > timeout {
                return None;
            }
            std::thread::yield_now();
        }
    }
}

enum FlipRes {
    List(Vec<String>),
    End,
    Missing,
}

fn wait_flip(h: &mut Harness, t0: Instant, timeout: Duration) -> Option<FlipRes> {
    loop {
        for line in h.tail.poll() {
            if line.contains("flip 1 -> ") {
                if line.contains("flip 1 -> OK") {
                    return Some(FlipRes::End);
                }
                if let Some(l) = parse_flip_list(&line) {
                    return Some(FlipRes::List(l));
                }
                return Some(FlipRes::Missing);
            }
        }
        if t0.elapsed() > timeout {
            return None;
        }
        std::thread::yield_now();
    }
}

fn shutdown_server() -> bool {
    use std::io::{BufRead, BufReader, Write};
    let Ok(mut f) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\zime-server")
    else {
        return false;
    };
    if f.write_all(b"SHUTDOWN\n").is_err() {
        return false;
    }
    let mut r = BufReader::new(f);
    let mut line = String::new();
    let _ = r.read_line(&mut line);
    line.starts_with("BYE")
}

fn server_ready() -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\zime-server")
        .is_ok()
}

// ---------------------------------------------------------------------------
// 语料
// ---------------------------------------------------------------------------

const PHRASES_1: &[&str] = &[
    "nihao",
    "shijie",
    "zhongguo",
    "jisuanji",
    "shurufa",
    "jintiantianqihenhao",
    "beijing",
    "xuexiao",
    "tianqi",
    "women",
    "pengyou",
    "mingtian",
];

const PHRASES_2: &[&str] = &["jintiantianqihenhao", "womenyiqiqugongyuanwan"];

const PHRASES_3: &[&str] = &[
    "nihao",
    "shijie",
    "zhongguo",
    "beijing",
    "jisuanji",
    "shurufa",
    "jintiantianqihenhao",
    "mingtianjian",
    "xiexieni",
    "duibuqi",
    "meiguanxi",
    "womenyiqiqugongyuanwan",
    "woxiangheniyiqichifan",
    "jintianshiwodeshengri",
    "xuexiao",
    "tianqi",
    "pengyou",
    "gongzuo",
    "shenghuo",
    "xuexi",
    "shijian",
    "ceshi",
    "zhishi",
    "jianjie",
];

const COMPLETE_SPELLINGS: &[&str] = &[
    "ni", "shi", "hao", "yi", "de", "wo", "nihao", "shijie", "zhongguo",
];

const DICT_CASES: &[(&str, &str)] = &[
    ("nihao", "你好"),
    ("shijie", "世界"),
    ("zhongguo", "中国"),
    ("beijing", "北京"),
    ("jisuanji", "计算机"),
    ("shurufa", "输入法"),
    ("xuexiao", "学校"),
    ("tianqi", "天气"),
    ("women", "我们"),
    ("pengyou", "朋友"),
    ("mingtian", "明天"),
    ("gongzuo", "工作"),
    ("shenghuo", "生活"),
    ("xuexi", "学习"),
    ("shijian", "时间"),
    ("ceshi", "测试"),
    ("zhishi", "知识"),
    ("jianjie", "简洁"),
    ("shiyong", "实用"),
    ("jintiantianqihenhao", "今天天气很好"),
];

// ---------------------------------------------------------------------------
// 主流程
// ---------------------------------------------------------------------------

pub fn run(args: &[String]) -> i32 {
    let mut md_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--md" {
            md_path = args.get(i + 1).cloned();
            i += 2;
        } else {
            i += 1;
        }
    }
    let reps: usize = std::env::var("ZIME_BENCH_REPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
        .max(1);
    let tag = std::env::var("ZIME_BENCH_TAG").unwrap_or_else(|_| "未标记".to_string());

    let mgr: ITfInputProcessorProfileMgr = match unsafe {
        CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(m) => m,
        Err(e) => {
            println!("bench: CoCreateInstance 失败：{}", e);
            return 2;
        }
    };
    let mut snap: TF_INPUTPROCESSORPROFILE = unsafe { std::mem::zeroed() };
    let snap_ok = unsafe { mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut snap) }.is_ok();

    let tmp = std::env::temp_dir().join(format!("zime-bench-{}.txt", std::process::id()));
    let _ = std::fs::write(&tmp, b"");
    let stem = tmp
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut child = match Command::new("notepad.exe").arg(&tmp).spawn() {
        Ok(c) => c,
        Err(e) => {
            println!("bench: 启动 notepad 失败：{}", e);
            let _ = std::fs::remove_file(&tmp);
            return 2;
        }
    };
    let child_pid = child.id();
    let mut target: Option<WinInfo> = None;
    for _ in 0..60 {
        ms_sleep(150);
        if let Some(w) = list_visible_windows().into_iter().find(|w| {
            is_notepad(w) && (w.pid == child_pid || w.title.to_lowercase().contains(&stem))
        }) {
            target = Some(w);
            break;
        }
    }
    let Some(target) = target else {
        println!("bench: 没等到临时记事本窗口");
        kill_pid(child_pid);
        let _ = std::fs::remove_file(&tmp);
        return 2;
    };
    let hwnd = target.hwnd;

    let mut fg = false;
    for _ in 0..25 {
        if force_foreground(hwnd) {
            fg = true;
            break;
        }
        ms_sleep(100);
    }
    ms_sleep(300);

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
        let inputs = [mk(0x5B, false), mk(0x20, false), mk(0x20, true), mk(0x5B, true)];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        ms_sleep(350);
    };
    let probe_active = || -> bool {
        let mark = probe_log_text().len();
        send_vk(0x41);
        ms_sleep(250);
        if probe_log_text().len() > mark {
            send_vk(0x1B);
            ms_sleep(250);
            true
        } else {
            send_vk(0x08);
            ms_sleep(120);
            send_vk(0x08);
            ms_sleep(120);
            false
        }
    };

    let mut presses = 0u32;
    while presses < 8 && !probe_active() {
        win_space();
        presses += 1;
    }
    if presses >= 8 {
        println!("bench: Win+Space 切换 8 次仍未切到「Zime 输入法」");
        kill_pid(child_pid);
        let _ = std::fs::remove_file(&tmp);
        return 2;
    }
    // 再切一圈量出循环长度（与 e2e 一致，仅作记录）
    let mut cycle = 0u32;
    loop {
        win_space();
        cycle += 1;
        if probe_active() || cycle >= 8 {
            break;
        }
    }
    let _ = force_foreground(hwnd);
    ms_sleep(200);
    let edit = find_edit_child(hwnd).unwrap_or(hwnd);

    let mut h = Harness {
        edit,
        tail: LogTail::new(logs_dir().join("probe.log")),
        cand: find_cand_hwnd(),
        keys: 0,
        send_durs: Vec::new(),
        fails: Vec::new(),
    };
    // 等候选窗创建（服务可能在切输入法后才被拉起）
    for _ in 0..100 {
        if h.cand.is_some() {
            break;
        }
        ms_sleep(20);
        h.cand = find_cand_hwnd();
    }

    let mut md = String::new();
    let now = {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        secs
    };
    let _ = now;
    let cfg_text = std::fs::read_to_string(
        std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join("Zime")
            .join("config.ini"),
    )
    .unwrap_or_default();
    let cfg_one_line = cfg_text.trim().replace('\n', " ");

    md.push_str(&format!("# Zime 实机端到端基准报告（{}）\n\n", tag));
    md.push_str(&format!(
        "- 工具：`zime-sim --bench`（SendInput 注入 + QPC 高频钟 + 候选窗可见性轮询 + 探针/服务日志毫秒戳）\n- 配置：`{}`\n- 重复次数：每句 {} 次；前台抢焦点={}；Win+Space 切到探针用了 {} 次（循环长 {}）\n\n",
        cfg_one_line.trim(),
        reps,
        fg,
        presses,
        cycle
    ));
    println!("== Zime 实机端到端基准（{}）==", tag);

    // 预热：敲一下、取消，让服务/窗口/日志进入稳态
    ms_sleep(300);
    h.send_letter(b'a');
    let _ = h.wait_cand("a", Instant::now(), T_DEFAULT);
    ms_sleep(150);
    h.esc_clean();
    ms_sleep(100);
    let base0 = h.text();

    // ---------------- 1. 冷启动 ----------------
    println!("[1/7] 冷启动：停服务后第一次按键 → 候选窗/候选就绪");
    let _server_pid_before = find_pid("zime-server.exe");
    let mut cold_vis: Option<Duration> = None;
    let mut cold_cand: Option<Duration> = None;
    let mut cold_ok = false;
    let srv_log_tail_start = LogTail::new(logs_dir().join("server.log"));
    let _ = srv_log_tail_start;
    let down = shutdown_server();
    if down {
        let t_wait = Instant::now();
        while server_ready() && t_wait.elapsed() < Duration::from_millis(2000) {
            ms_sleep(5);
        }
        ms_sleep(80);
        h.clear_tail();
        let t0 = Instant::now();
        h.send_letter(b'n');
        let mut vis: Option<Duration> = None;
        let mut got: Option<Duration> = None;
        loop {
            if vis.is_none() && h.cand_visible() {
                vis = Some(t0.elapsed());
            }
            for line in h.tail.poll() {
                if got.is_none() && parse_candidates_line(&line, "n").is_some() {
                    got = Some(t0.elapsed());
                }
            }
            if vis.is_some() && got.is_some() {
                break;
            }
            if t0.elapsed() > Duration::from_millis(8000) {
                break;
            }
            std::thread::yield_now();
        }
        cold_vis = vis;
        cold_cand = got;
        cold_ok = vis.is_some() && got.is_some();
        ms_sleep(120);
        let _ = h.esc_clean();
        ms_sleep(100);
    } else {
        h.fail("冷启动：无法向服务发 SHUTDOWN".to_string());
    }
    md.push_str("## 1. 冷启动（服务被停掉后第一次按键）\n\n");
    md.push_str("| 指标 | 耗时(ms) |\n|---|---:|\n");
    md.push_str(&format!(
        "| 第一键「n」→ 候选窗可见 | {} |\n| 第一键「n」→ 候选列表就绪（探针日志） | {} |\n| 结果 | {} |\n\n",
        cold_vis
            .map(|d| format!("{:.1}", d.as_secs_f64() * 1000.0))
            .unwrap_or_else(|| "超时".to_string()),
        cold_cand
            .map(|d| format!("{:.1}", d.as_secs_f64() * 1000.0))
            .unwrap_or_else(|| "超时".to_string()),
        if cold_ok { "PASS" } else { "FAIL" }
    ));
    if !cold_ok {
        h.fail("冷启动：第一键未在 8s 内弹出候选".to_string());
    }
    // 冷启动之后给引擎一点恢复时间
    ms_sleep(200);
    let _ = h.esc_clean();
    let base_init = h.text();
    let _ = base0;
    let _ = base_init;

    // 资源基线预热：冷启动只弹出了首屏（非 emoji 候选）。带 emoji 的候选窗
    // 首次绘制会一次性懒加载 D2D/DirectWrite 彩色字形与位图缓存（约几十个句柄），
    // 先把这几屏走一遍再取资源基线，否则这笔一次性开销会被算成「压测期间增长」。
    for sp in ["hao", "shi", "nihao"] {
        let tw = Instant::now();
        for ch in sp.bytes() {
            h.send_letter(ch);
        }
        let _ = h.wait_cand(sp, tw, T_DEFAULT);
        ms_sleep(120);
        let _ = h.esc_clean();
        ms_sleep(60);
    }

    // 资源起点（服务已重新拉起）
    let server_pid = find_pid("zime-server.exe").unwrap_or(0);
    let srv_before = proc_stat(server_pid);
    let np_pid = target.pid;
    let np_before = proc_stat(np_pid);
    let keys_before = h.keys;
    let send_before = h.send_durs.len();
    let wall_t0 = Instant::now();

    // ---------------- 2. 逐键 + 空格延迟 ----------------
    println!("[2/7] 逐键延迟（首字母→候选窗、后续键→候选更新、空格→上屏/收起）");
    let mut t_first_vis: Vec<Duration> = Vec::new();
    let mut t_first_cand: Vec<Duration> = Vec::new();
    let mut t_subseq: Vec<Duration> = Vec::new();
    let mut t_space_commit: Vec<Duration> = Vec::new();
    let mut t_space_hide: Vec<Duration> = Vec::new();
    let mut n_phrases_ok = 0usize;
    let mut n_phrases = 0usize;

    for phrase in PHRASES_1 {
        for _ in 0..reps {
            n_phrases += 1;
            let base = h.esc_clean();
            let mut cands: Vec<String> = Vec::new();
            let mut phrase_failed = false;
            for i in 0..phrase.len() {
                let prefix = &phrase[..=i];
                let t0 = Instant::now();
                h.send_letter(phrase.as_bytes()[i]);
                let mut vis: Option<Duration> = None;
                let mut got: Option<(Duration, Vec<String>)> = None;
                loop {
                    if vis.is_none() && h.cand_visible() {
                        vis = Some(t0.elapsed());
                    }
                    for line in h.tail.poll() {
                        if got.is_none() {
                            if let Some(list) = parse_candidates_line(&line, prefix) {
                                got = Some((t0.elapsed(), list));
                            }
                        }
                    }
                    if got.is_some() && (i > 0 || vis.is_some()) {
                        break;
                    }
                    if t0.elapsed() > T_DEFAULT {
                        break;
                    }
                    std::thread::yield_now();
                }
                match got {
                    Some((dt, list)) => {
                        cands = list;
                        if i == 0 {
                            t_first_cand.push(dt);
                            if let Some(v) = vis {
                                t_first_vis.push(v);
                            } else {
                                h.fail(format!("{}：首字母后候选列表已就绪但候选窗仍不可见", phrase));
                            }
                        } else {
                            t_subseq.push(dt);
                        }
                    }
                    None => {
                        h.fail(format!("{}：前缀 {:?} 超时未等到候选（{}ms）", phrase, prefix, T_DEFAULT.as_millis()));
                        phrase_failed = true;
                        break;
                    }
                }
            }
            if phrase_failed || cands.is_empty() {
                let _ = h.esc_clean();
                continue;
            }
            let expected = cands[0].clone();
            let want = format!("{}{}", base, expected);
            let t0 = Instant::now();
            h.send(VK_SPACE);
            let mut hide: Option<Duration> = None;
            let mut commit: Option<Duration> = None;
            loop {
                if hide.is_none() && !h.cand_visible() {
                    hide = Some(t0.elapsed());
                }
                if commit.is_none() && h.text() == want {
                    commit = Some(t0.elapsed());
                }
                if commit.is_some() && hide.is_some() {
                    break;
                }
                if t0.elapsed() > T_DEFAULT {
                    if hide.is_none() && !h.cand_visible() {
                        hide = Some(t0.elapsed());
                    }
                    if commit.is_none() && h.text() == want {
                        commit = Some(t0.elapsed());
                    }
                    break;
                }
                std::thread::yield_now();
            }
            match (commit, hide) {
                (Some(c), Some(hd)) => {
                    t_space_commit.push(c);
                    t_space_hide.push(hd);
                    n_phrases_ok += 1;
                }
                (c, hd) => {
                    if c.is_none() {
                        h.fail(format!(
                            "{}：空格后文本未变成期望 {:?}（实际 {:?}）",
                            phrase,
                            want,
                            h.text()
                        ));
                    }
                    if hd.is_none() {
                        h.fail(format!("{}：空格后候选窗未收起", phrase));
                    }
                    // 清理现场
                    let _ = h.esc_clean();
                }
            }
        }
    }
    md.push_str("## 2. 逐键与上屏延迟（实机端到端，单位 ms）\n\n");
    md.push_str("说明：「候选就绪」= 从 SendInput 注入按键到探针收到服务候选列表并写入探针日志；\n「候选窗可见」= 轮询到候选窗 `IsWindowVisible`；「空格→上屏」= 从注入空格到记事本文本变为期望值。\n\n");
    md.push_str(STATS_HEADER);
    md.push('\n');
    md.push_str(&Stats::from_durs(&t_first_vis).row("首字母 → 候选窗可见"));
    md.push('\n');
    md.push_str(&Stats::from_durs(&t_first_cand).row("首字母 → 候选列表就绪"));
    md.push('\n');
    md.push_str(&Stats::from_durs(&t_subseq).row("后续字母 → 候选列表更新"));
    md.push('\n');
    md.push_str(&Stats::from_durs(&t_space_commit).row("空格 → 记事本文本上屏"));
    md.push('\n');
    md.push_str(&Stats::from_durs(&t_space_hide).row("空格 → 候选窗收起"));
    md.push('\n');
    let send_from = send_before.min(h.send_durs.len());
    md.push_str(&Stats::from_durs(&h.send_durs[send_from..]).row("参考：SendInput 注入本身耗时"));
    md.push_str(&format!(
        "\n整句上屏成功：{}/{}\n\n",
        n_phrases_ok, n_phrases
    ));

    // ---------------- 3. 快速连打 ----------------
    println!("[3/7] 快速连打（0/5/10/20 ms 间隔）");
    md.push_str("## 3. 快速连打（无等待连续按键）\n\n");
    md.push_str("| 键间隔 | 组数 | 预编辑完整 | 空格上屏正确 | 整串连打耗时（首键→完整候选就绪）P50(ms) | 同左 max(ms) |\n|---|---:|---:|---:|---:|---:|\n");
    let gaps: &[u64] = &[0, 5, 10, 20];
    let mut fast_total = 0usize;
    let mut fast_ok_all = 0usize;
    for &gap in gaps {
        let mut total = 0usize;
        let mut preedit_ok = 0usize;
        let mut commit_ok = 0usize;
        let mut settle: Vec<Duration> = Vec::new();
        for phrase in PHRASES_2 {
            for _ in 0..2 {
                total += 1;
                let base = h.esc_clean();
                let t0 = Instant::now();
                for b in phrase.bytes() {
                    h.send_letter(b);
                    if gap > 0 {
                        ms_sleep(gap);
                    }
                }
                let got = h.wait_cand(phrase, t0, T_DEFAULT);
                match got {
                    Some((dt, list)) => {
                        settle.push(dt);
                        // 预编辑文本应完整等于 base + phrase（不丢键、不错序）
                        if h.text() == format!("{}{}", base, phrase) {
                            preedit_ok += 1;
                        } else {
                            h.fail(format!(
                                "快速连打 gap={}ms {}：预编辑为 {:?}，期望 {:?}",
                                gap,
                                phrase,
                                h.text(),
                                format!("{}{}", base, phrase)
                            ));
                        }
                        if let Some(first) = list.first() {
                            let want = format!("{}{}", base, first);
                            let ts = Instant::now();
                            h.send(VK_SPACE);
                            if h.wait_text(&want, ts, T_DEFAULT).is_some() {
                                commit_ok += 1;
                            } else {
                                h.fail(format!(
                                    "快速连打 gap={}ms {}：空格上屏 {:?}，期望 {:?}",
                                    gap,
                                    phrase,
                                    h.text(),
                                    want
                                ));
                            }
                        } else {
                            h.fail(format!("快速连打 gap={}ms {}：候选为空", gap, phrase));
                        }
                    }
                    None => {
                        h.fail(format!("快速连打 gap={}ms {}：超时候选", gap, phrase));
                        let _ = h.esc_clean();
                    }
                }
            }
        }
        let st = Stats::from_durs(&settle);
        md.push_str(&format!(
            "| {} ms | {} | {} | {} | {:.3} | {:.3} |\n",
            gap, total, preedit_ok, commit_ok, st.p50, st.max
        ));
        fast_total += total;
        fast_ok_all += commit_ok;
    }
    md.push('\n');

    // ---------------- 4. 长文连续输入 ----------------
    println!("[4/7] 长文连续输入（整句连打 + 无等待压力）");
    let base_long = h.esc_clean();
    let mut long_base = base_long.clone();
    let mut learned_top1: HashMap<String, String> = HashMap::new();
    let mut long_settle: Vec<Duration> = Vec::new();
    let mut long_e2e: Vec<Duration> = Vec::new();
    let mut long_failed = 0usize;
    let mut committed_chars = 0usize;
    let long_t0 = Instant::now();
    for phrase in PHRASES_3 {
        let t0 = Instant::now();
        for b in phrase.bytes() {
            h.send_letter(b);
        }
        let got = h.wait_cand(phrase, t0, T_DEFAULT);
        let Some((dt, list)) = got else {
            h.fail(format!("长文 {}：超时候选", phrase));
            long_failed += 1;
            let _ = h.esc_clean();
            long_base = h.text();
            continue;
        };
        long_settle.push(dt);
        let Some(first) = list.first().cloned() else {
            h.fail(format!("长文 {}：候选为空", phrase));
            long_failed += 1;
            let _ = h.esc_clean();
            continue;
        };
        learned_top1.insert(phrase.to_string(), first.clone());
        let want = format!("{}{}", long_base, first);
        let ts = Instant::now();
        h.send(VK_SPACE);
        match h.wait_text(&want, ts, T_DEFAULT) {
            Some(_) => {
                long_e2e.push(t0.elapsed());
                committed_chars += first.chars().count();
                long_base = want;
            }
            None => {
                h.fail(format!(
                    "长文 {}：空格上屏 {:?}，期望 {:?}",
                    phrase,
                    h.text(),
                    want
                ));
                long_failed += 1;
                let _ = h.esc_clean();
                long_base = h.text();
            }
        }
    }
    let long_wall = long_t0.elapsed();
    let long_text = h.text();
    let final_text_ok = long_text == long_base;

    // 无等待连打压力：字母与空格全部背靠背注入（不轮询日志、不等候选）
    let stress_phrases: Vec<&str> = PHRASES_3.iter().take(10).copied().collect();
    let stress_base = h.text();
    let stress_t0 = Instant::now();
    for phrase in &stress_phrases {
        for b in phrase.bytes() {
            h.send_letter(b);
        }
        h.send(VK_SPACE);
    }
    // 等文本稳定：连续 80ms 不变
    let mut stress_stable = false;
    let mut last = String::new();
    let mut last_change = Instant::now();
    while stress_t0.elapsed() < Duration::from_millis(4000) {
        let cur = h.text();
        if cur != last {
            last = cur;
            last_change = Instant::now();
        } else if last_change.elapsed() >= Duration::from_millis(80) && !last.is_empty() {
            stress_stable = true;
            break;
        }
        ms_sleep(5);
    }
    let stress_wall = stress_t0.elapsed();
    let mut expected_stress = stress_base.clone();
    for phrase in &stress_phrases {
        if let Some(t) = learned_top1.get(*phrase) {
            expected_stress.push_str(t);
        }
    }
    let stress_text = h.text();
    let stress_ok = stress_text == expected_stress && h.wait_hidden(Duration::from_millis(500));
    if !stress_ok {
        h.fail(format!(
            "无等待连打压力：文本 {:?}，期望 {:?}",
            stress_text, expected_stress
        ));
    }
    let _ = stress_base;
    let st_long_settle = Stats::from_durs(&long_settle);
    let st_long_e2e = Stats::from_durs(&long_e2e);
    md.push_str("## 4. 长文连续输入\n\n");
    md.push_str(&format!(
        "- 24 句连续输入：成功 {}/{}，上屏汉字 {}，墙钟 {:.2} s（{:.0} 字/分）\n",
        PHRASES_3.len() - long_failed,
        PHRASES_3.len(),
        committed_chars,
        long_wall.as_secs_f64(),
        committed_chars as f64 / long_wall.as_secs_f64().max(0.001) * 60.0
    ));
    md.push_str(&format!(
        "- 整句连打（0ms 间隔）耗时（首键→完整候选就绪）：P50 {:.3} ms / P95 {:.3} ms / max {:.3} ms\n",
        st_long_settle.p50, st_long_settle.p95, st_long_settle.max
    ));
    md.push_str(&format!(
        "- 每句端到端（首键→上屏完成）：P50 {:.1} ms / P95 {:.1} ms / max {:.1} ms\n",
        st_long_e2e.p50, st_long_e2e.p95, st_long_e2e.max
    ));
    md.push_str(&format!(
        "- 长文结束后文本与期望一致：{}\n",
        if final_text_ok { "是" } else { "否" }
    ));
    md.push_str(&format!(
        "- 无等待连打压力（10 句字母+空格全部背靠背，不等待）：{}（墙钟 {:.2} s，文本长度 {}，结果 {}）\n\n",
        if stress_ok && stress_stable { "PASS" } else { "FAIL" },
        stress_wall.as_secs_f64(),
        stress_text.chars().count(),
        if stress_ok { "与逐句学习结果一致" } else { "不一致或未稳定/候选窗未收起" }
    ));
    let _ = base_long;

    // ---------------- 5. 实机候选完整性 ----------------
    println!("[5/7] 实机候选完整性（真实按键 + '=' 翻页到底）");
    let _ = h.esc_clean();
    md.push_str("## 5. 实机候选完整性（真实按键逐页翻到末页）\n\n");
    md.push_str("| 拼写 | 首页候选数 | 总页数 | 去重总数 | 每页条数 | 无重复 | 单页≤9 | 首页前 5 | 结果 |\n|---|---:|---:|---:|---|---:|---:|---|---|\n");
    let mut comp_all_ok = true;
    for sp in COMPLETE_SPELLINGS {
        let _ = h.esc_clean();
        let t0 = Instant::now();
        h.type_letters(sp, 10);
        let first_page = match h.wait_cand(sp, t0, T_DEFAULT) {
            Some((_, l)) => l,
            None => {
                h.fail(format!("完整性 {}：首屏超时", sp));
                comp_all_ok = false;
                continue;
            }
        };
        let mut pages: Vec<Vec<String>> = vec![first_page];
        let mut boundary = false;
        for _ in 0..80 {
            let prev = pages.last().cloned().unwrap_or_default();
            h.clear_tail();
            let tf = Instant::now();
            h.send(VK_EQUAL);
            match wait_flip(&mut h, tf, Duration::from_millis(900)) {
                Some(FlipRes::List(l)) => {
                    if l == prev || l.is_empty() {
                        boundary = true;
                        break;
                    }
                    pages.push(l);
                }
                Some(FlipRes::End) => {
                    boundary = true;
                    break;
                }
                Some(FlipRes::Missing) => {
                    h.fail(format!("完整性 {}：翻页响应无法解析", sp));
                    break;
                }
                None => {
                    h.fail(format!("完整性 {}：翻页超时", sp));
                    break;
                }
            }
        }
        let _ = h.esc_clean();
        let mut seen: HashSet<String> = HashSet::new();
        let mut dup = false;
        let mut empty_page = false;
        let mut over9 = false;
        let mut sizes: Vec<String> = Vec::new();
        for p in &pages {
            if p.is_empty() {
                empty_page = true;
            }
            if p.len() > 9 {
                over9 = true;
            }
            sizes.push(format!("{}", p.len()));
            for it in p {
                if !seen.insert(it.clone()) {
                    dup = true;
                }
            }
        }
        let mut uniq: Vec<String> = Vec::new();
        for p in &pages {
            for it in p {
                if !uniq.contains(it) {
                    uniq.push(it.clone());
                }
            }
        }
        let first5: Vec<String> = pages[0].iter().take(5).cloned().collect();
        let ok = !dup && !empty_page && !over9 && boundary && pages.len() >= 1;
        if !ok {
            comp_all_ok = false;
            h.fail(format!(
                "完整性 {}：dup={} empty={} over9={} boundary={} pages={}",
                sp,
                dup,
                empty_page,
                over9,
                boundary,
                pages.len()
            ));
        }
        md.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            sp,
            pages[0].len(),
            pages.len(),
            seen.len(),
            sizes.join("/"),
            if dup { "否" } else { "是" },
            if over9 { "否" } else { "是" },
            first5.join(" "),
            if ok { "PASS" } else { "FAIL" }
        ));
    }
    md.push_str(&format!(
        "\n完整性总体：{}\n\n",
        if comp_all_ok { "PASS" } else { "FAIL" }
    ));

    // ---------------- 6. 实机词库强度 ----------------
    println!("[6/7] 实机词库强度（{} 条语料逐条按键 + 空格上屏）", DICT_CASES.len());
    let _ = h.esc_clean();
    let mut top1 = 0usize;
    let mut top9 = 0usize;
    let mut dict_non_top1: Vec<String> = Vec::new();
    let mut dict_miss: Vec<String> = Vec::new();
    let mut dict_tries = 0usize;
    for (py, want) in DICT_CASES {
        let base = h.esc_clean();
        let t0 = Instant::now();
        h.type_letters(py, 8);
        let Some((_, list)) = h.wait_cand(py, t0, T_DEFAULT) else {
            h.fail(format!("词库 {}：超时候选", py));
            continue;
        };
        dict_tries += 1;
        let got = list.first().cloned().unwrap_or_default();
        if got == *want {
            top1 += 1;
        } else if list.iter().any(|x| x == want) {
            top9 += 1;
            let pos = list.iter().position(|x| x == want).map(|p| p + 1).unwrap_or(0);
            dict_non_top1.push(format!("{}(第{})", want, pos));
        } else {
            dict_miss.push(format!("{} 期望「{}」得「{}」", py, want, got));
        }
        // 用空格实际提交，顺便校验上屏与词库首候选一致
        let expect_text = format!("{}{}", base, got);
        let ts = Instant::now();
        h.send(VK_SPACE);
        if h.wait_text(&expect_text, ts, T_DEFAULT).is_none() {
            h.fail(format!("词库 {}：空格上屏 {:?}，期望 {:?}", py, h.text(), expect_text));
        }
    }
    md.push_str("## 6. 实机词库强度\n\n");
    md.push_str(&format!(
        "- 样本 {} 条：首候选命中 {}/{}（{:.1}%），前 9 命中 {}/{}（{:.1}%）\n",
        dict_tries,
        top1,
        dict_tries,
        top1 as f64 / dict_tries.max(1) as f64 * 100.0,
        top1 + top9,
        dict_tries,
        (top1 + top9) as f64 / dict_tries.max(1) as f64 * 100.0
    ));
    if !dict_non_top1.is_empty() {
        md.push_str(&format!("- 前 9 内但非首候选：{}\n", dict_non_top1.join("、")));
    }
    if !dict_miss.is_empty() {
        md.push_str(&format!("- 前 9 未命中：{}\n", dict_miss.join("；")));
    }
    md.push('\n');

    // ---------------- 7. 资源占用 ----------------
    println!("[7/7] 资源占用（整轮压测前后服务/记事本进程增量）");
    ms_sleep(150);
    let srv_after = proc_stat(server_pid);
    let np_after = proc_stat(np_pid);
    let keys_done = h.keys.saturating_sub(keys_before) as f64;
    let srv_cpu = (srv_after.user_ms - srv_before.user_ms) + (srv_after.kernel_ms - srv_before.kernel_ms);
    let np_cpu = (np_after.user_ms - np_before.user_ms) + (np_after.kernel_ms - np_before.kernel_ms);
    md.push_str("## 7. 资源占用（压测期间增量）\n\n");
    md.push_str("| 进程 | 按键数 | CPU 用户态(ms) | CPU 内核态(ms) | 每 1000 键 CPU(ms) | 工作集 前→后(MB) | 句柄 前→后 | GDI 前→后 |\n|---|---:|---:|---:|---:|---|---|---|\n");
    md.push_str(&format!(
        "| zime-server.exe (pid {}) | {} | {:.0} | {:.0} | {:.0} | {:.1} → {:.1} | {} → {} | {} → {} |\n",
        server_pid,
        keys_done as u64,
        srv_after.user_ms - srv_before.user_ms,
        srv_after.kernel_ms - srv_before.kernel_ms,
        srv_cpu / (keys_done / 1000.0).max(0.001),
        srv_before.ws_mb,
        srv_after.ws_mb,
        srv_before.handles,
        srv_after.handles,
        srv_before.gdi,
        srv_after.gdi
    ));
    md.push_str(&format!(
        "| notepad.exe (pid {}) | {} | {:.0} | {:.0} | {:.0} | {:.1} → {:.1} | {} → {} | {} → {} |\n\n",
        np_pid,
        keys_done as u64,
        np_after.user_ms - np_before.user_ms,
        np_after.kernel_ms - np_before.kernel_ms,
        np_cpu / (keys_done / 1000.0).max(0.001),
        np_before.ws_mb,
        np_after.ws_mb,
        np_before.handles,
        np_after.handles,
        np_before.gdi,
        np_after.gdi
    ));
    let leak_ok = srv_after.handles <= srv_before.handles + 5
        && srv_after.gdi <= srv_before.gdi + 2
        && np_after.handles <= np_before.handles + 5;
    md.push_str(&format!(
        "- 句柄/GDI 无明显泄漏：{}\n",
        if leak_ok { "PASS" } else { "FAIL" }
    ));
    if !leak_ok {
        h.fail("资源：句柄或 GDI 增长超过阈值".to_string());
    }
    md.push_str(&format!(
        "- 按键总数（不含准备阶段）：{}；2~7 节墙钟：{:.1} s\n\n",
        keys_done as u64,
        wall_t0.elapsed().as_secs_f64()
    ));

    // ---------------- 汇总 ----------------
    md.push_str("## 8. 汇总\n\n");
    md.push_str(&format!(
        "- 逐句上屏成功：{}/{}\n- 快速连打上屏成功：{}/{}\n- 长文失败句数：{}\n- 完整性：{}\n- 词库：首候选 {:.1}%，前 9 {:.1}%\n- 失败记录数：{}\n",
        n_phrases_ok,
        n_phrases,
        fast_ok_all,
        fast_total,
        long_failed,
        if comp_all_ok { "PASS" } else { "FAIL" },
        top1 as f64 / dict_tries.max(1) as f64 * 100.0,
        (top1 + top9) as f64 / dict_tries.max(1) as f64 * 100.0,
        h.fails.len()
    ));
    if !h.fails.is_empty() {
        md.push_str("\n失败明细：\n");
        for f in h.fails.iter().take(30) {
            md.push_str(&format!("- {}\n", f));
        }
    }
    println!("== 失败记录 {} 条；按键总数 {} ==", h.fails.len(), h.keys);

    if let Some(p) = md_path {
        if let Some(dir) = std::path::Path::new(&p).parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(&p, md.as_bytes()) {
            Ok(()) => println!("报告已写入: {}", p),
            Err(e) => println!("报告写入失败 {}: {}", p, e),
        }
    }

    // ---------------- 收尾 ----------------
    e2e_ctrl_s();
    ms_sleep(350);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    let mut closed = false;
    for _ in 0..20 {
        ms_sleep(100);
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
    println!(
        "前台焦点={}；临时窗口已关闭={}；原输入法已复原={}",
        fg, closed, restored
    );
    if h.fails.is_empty() && cold_ok && stress_ok && final_text_ok {
        0
    } else {
        1
    }
}
