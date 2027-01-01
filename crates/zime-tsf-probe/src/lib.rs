//! Zime P0 探针：最小 TSF 文本服务。
//!
//! 验收：记事本里「按键 → 预编辑 → 空格上屏」。
//! 范围刻意压到最小：
//! - 无引擎、无候选窗、无 IPC；候选表硬编码在 `candidate()` 里；
//! - 状态放在线程局部（TSF 每线程一实例），`ZimeService` 本身是单元结构体；
//! - 所有对文档的写入都走 `ITfEditSession`，且只在 `TF_ES_SYNC | TF_ES_READWRITE` 会话内做。

#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::mem::{zeroed, ManuallyDrop};
use std::ptr;

use windows::core::{implement, Interface, Ref, Result, BSTR, BOOL, GUID, HRESULT, IUnknownImpl, PCWSTR};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_POINTER, LPARAM, S_FALSE,
    WPARAM,
};
use windows::Win32::System::Com::{CoCreateInstance, IClassFactory, IClassFactory_Impl, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_LEFT, VK_MENU, VK_NEXT, VK_OEM_MINUS,
    VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::TextServices::{
    IEnumTfDisplayAttributeInfo, IEnumTfDisplayAttributeInfo_Impl, ITfCategoryMgr, ITfComposition,
    ITfDocumentMgr,
    ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfContextComposition,
    ITfDisplayAttributeInfo, ITfDisplayAttributeInfo_Impl, ITfDisplayAttributeProvider,
    ITfDisplayAttributeProvider_Impl, ITfEditSession, ITfEditSession_Impl,
    ITfInputProcessorProfileMgr, ITfInsertAtSelection, ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, INSERT_TEXT_AT_SELECTION_FLAGS,
    ITfProperty, ITfRange, ITfTextInputProcessor, ITfTextInputProcessor_Impl, ITfThreadMgr,
    ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl, TF_AE_END, TF_ANCHOR_END, TF_ANCHOR_START, TF_ATTR_INPUT, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_CT_NONE,
    TF_DA_COLOR, TF_DA_COLOR_0, TF_DEFAULT_SELECTION, TF_DISPLAYATTRIBUTE, TF_ES_ASYNCDONTCARE, TF_ES_ASYNC,
    TF_ES_READ, TF_ES_READWRITE, TF_ES_SYNC, TF_E_READONLY, TF_E_SYNCHRONOUS, TF_IAS_QUERYONLY, TF_LS_DOT, TF_SELECTION, TF_SELECTIONSTYLE, TF_S_ASYNC, CLSID_TF_CategoryMgr,
    CLSID_TF_InputProcessorProfiles, GUID_PROP_ATTRIBUTE, GUID_TFCAT_TIP_KEYBOARD,
};

/// 探针的 TIP 类标识（COM CLSID）。
pub const CLSID_TIP: GUID = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a01);
/// 探针的输入法 Profile 标识。
pub const GUID_PROFILE: GUID = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a02);
/// 简体中文 LANGID。
pub const LANGID_ZH_CN: u16 = 0x0804;
/// 预编辑显示属性标识（自定义 GUID，通过 ITfDisplayAttributeProvider 提供给 TSF）。
pub const GUID_DISPLAY_ATTR: GUID = GUID::from_u128(0x8e8e0c4e_3b6e_4c7e_9e2b_4d5a5f1c7a03);

/// 最近一次可回退的中文词/短语上屏（仅内存、短时有效；不落盘）。
#[derive(Clone)]
struct LastCommit {
    text: String,
    spelling: String,
    at: std::time::Instant,
    context: ITfContext,
}

/// 每线程的 TSF 会话状态（TSF TIP 是单线程套间对象，按线程各一份）。
#[derive(Default)]
struct Host {
    thread_mgr: Option<ITfThreadMgr>,
    client_id: u32,
    /// 本对象作为 ITfCompositionSink 的接口指针（交给 StartComposition）。
    sink: Option<ITfCompositionSink>,
    /// 最近一次 OnKeyDown 拿到的上下文。
    context: Option<ITfContext>,
    /// 当前持有的 composition（预编辑）。
    composition: Option<ITfComposition>,
    /// 当前拼音串。
    spelling: String,
    /// 拼音串内部光标位置（字节下标，0..=spelling.len()；ASCII 拼音/撇号单字节）。
    cursor: usize,
    /// 宿主提前终止组合（如打开候选右键菜单后点到菜单外面）时，还留在文档里的原始拼音串。
    /// 记下来后，用户再点选候选仍能向服务取词，并把文档光标前这段残留拼音替换成汉字。
    orphan_spelling: String,
    /// 最近一次服务返回的候选列表（与 cached_spelling 对应）：上屏时直接取用，
    /// 省掉一次「COMMIT 拼写 序号」往返；翻页时由 flip 响应同步更新。
    cached_spelling: String,
    cached_cands: Vec<String>,
    /// 当前页选中的候选下标（0 起）：Tab/Shift+Tab 切换，空格/回车上屏；新输入、翻页、清空时归 0。
    /// 与服务端候选窗的选中态通过 `SEL <idx>` 保持同步。
    sel: usize,
    /// 语音通道：当前组合串（与拼音 `spelling` 分开记，互不误清）。
    voice_text: String,
    /// 语音通道是否处于组合态。
    in_voice: bool,
    /// 语音通道：宿主终止组合（OnCompositionTerminated）时，当时那段草稿已被宿主当作
    /// 普通文本留在文档里。记下这段前缀：之后的草稿只把新增尾部建成新组合，提交时也只插尾部。
    voice_host_prefix: String,
    /// 文档焦点事件 sink（Deactivate 时要撤销挂钩）。
    tm_sink: Option<ITfThreadMgrEventSink>,
    tm_cookie: Option<u32>,
    /// 历史上抓到的上下文（最新在前）：Word 会在同一线程里切换多个文档管理器，
    /// 最近抓到的那个可能已断开/只读，语音命令要逐个试到能真正执行编辑会话的为止。
    ctx_list: Vec<ITfContext>,
    /// 最近一次候选上屏记录：紧跟一次 Backspace 可重新打开原拼音组合（词/短语级）。
    last_commit: Option<LastCommit>,
    /// 回退重开组合时保存原文，Esc 取消时恢复，避免把原文删掉。
    reopen_original: Option<String>,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}

thread_local! {
    /// 探针自己主动结束组合（上屏/取消/部分提交）期间置真：
    /// 宿主回调 OnCompositionTerminated 属于内部正常结束，不能把已提交的拼写误记成残留拼音。
    static INTERNAL_END: Cell<bool> = Cell::new(false);
}

/// 内部结束组合的作用域守卫：构造时置位，离开作用域自动复位。
struct InternalEndGuard(bool);
impl Drop for InternalEndGuard {
    fn drop(&mut self) {
        INTERNAL_END.with(|c| c.set(self.0));
    }
}
fn mark_internal_end() -> InternalEndGuard {
    InternalEndGuard(INTERNAL_END.with(|c| c.replace(true)))
}

fn with_host<R>(f: impl FnOnce(&mut Host) -> R) -> R {
    HOST.with(|cell| f(&mut cell.borrow_mut()))
}

/// 记录一个候选上下文（去重、最新在前、最多留 10 个）。
fn push_ctx(ctx: ITfContext) {
    with_host(|host| {
        host.ctx_list.retain(|c| c.as_raw() != ctx.as_raw());
        host.ctx_list.insert(0, ctx.clone());
        host.ctx_list.truncate(10);
        host.context = Some(ctx);
    });
}

/// P0 的假引擎：硬编码几个词，其余原样上屏。
fn candidate(spelling: &str) -> Option<&'static str> {
    match spelling {
        "nihao" => Some("你好"),
        "zime" => Some("子墨"),
        "shijie" => Some("世界"),
        "ceshi" => Some("测试"),
        "shuru" => Some("输入"),
        "shurufa" => Some("输入法"),
        "zhongwen" => Some("中文"),
        _ => None,
    }
}

#[derive(Clone, Debug)]
enum Action {
    /// 预编辑串变了：新建或更新 composition。
    Update,
    /// 提交：把 composition 文本替换为给定字符串并结束组合。
    Commit(String),
    /// 提交并把光标放到末尾成对符号之间（文本末尾 2 个码元为成对符号，如「你好（）」）：
    /// 组合中按成对符号（括号/引号）时一次编辑会话完成「上屏候选词 + 补全右半 + 光标居中」。
    CommitMid(String),
    /// 部分提交：先上屏 `text`（如「特」），再用剩余拼写 `rest`（如 "langpu"）开新组合继续输入。
    CommitKeep(String, String),
    /// 不建组合、直接插入一段文本（标点映射等场景）。
    #[allow(dead_code)]
    InsertText(String),
    /// 标点直接插入：`mid` 时若插入的是两个字符的成对符号，插完把光标移到两个符号中间；
    /// `full` 为真表示当前是全角模式（此时不做「数字后标点保持半角」的替换）。
    InsertPunct { text: String, mid: bool, full: bool },
    /// 上屏后回退：把刚上屏的词/短语替换回原拼音组合并重新显示候选。
    ReopenCommit { text: String, spelling: String },
    /// 取消：清空并结束组合（回退重开时恢复原文）。
    Cancel,
    /// 语音通道：开始或改写预编辑串；已有组合时只重写稳定前缀之后的差异段。
    VoiceDraft(String),
    /// 语音通道：松手定稿（整串设为给定文本并结束组合，成为一次可撤销编辑）。
    VoiceCommit(String),
    /// 语音通道两阶段提交的第一阶段：清空组合文本（保留组合），为结束组合做准备。
    VoiceCommitWrite(String),
    /// 语音通道两阶段提交的第二阶段：结束组合，再用 ITfInsertAtSelection 真实插入定稿文本。
    /// Word 会在组合结束时回收组合范围内的文本（组合文本一律被当预编辑清掉），
    /// 所以定稿文本必须在结束组合之后以普通插入方式写入，不留在组合里。
    VoiceCommitEnd(String),
    /// 语音通道：取消。
    VoiceCancel,
    /// 诊断：读取当前文档文本、光标偏移与选区长度（只读，不写入）。
    ReadAll,
    /// 只读探测光标上下文：右邻字符 + 光标左侧一段文本（粘贴监视用，不写入）。
    ProbeCaret,
    /// 只读探针：测 16/32/64 UTF-16 码元前文读取长度与耗时（只记长度/耗时，不记文本）。
    ContextProbe,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// 诊断日志：写 `%LOCALAPPDATA%\Zime\logs\probe.log`（追加，超过 512KB 自动清空）。
/// 日志开关（抄 JoyIME 的 log.rs 思路）：环境变量 `ZIME_PROBE_LOG` 优先
/// （0/off/false 关闭），其次注册表 `HKCU\Software\Zime\LogLevel`（DWORD，0 关）；
/// 都没设时开发探针默认开启。开关按线程首次使用时读取一次。
///
/// 性能说明：旧实现每写一行都要查开关 + create_dir_all + metadata + open + append + close，
/// 一次按键 8~10 行日志要开关文件近十次，是按键延迟的主要来源之一；
/// 现在每线程保持一个追加句柄，每行一次 write。
struct LogSink {
    enabled: Option<bool>,
    file: Option<std::fs::File>,
    size: u64,
    dir: std::path::PathBuf,
}

thread_local! {
    static LOG_SINK: RefCell<LogSink> = RefCell::new(LogSink {
        enabled: None,
        file: None,
        size: 0,
        dir: std::path::PathBuf::new(),
    });
}

fn log_enabled_uncached() -> bool {
    if let Some(v) = std::env::var_os("ZIME_PROBE_LOG") {
        let s = v.to_string_lossy().to_ascii_lowercase();
        return !(s == "0" || s == "off" || s == "false");
    }
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    let sub: Vec<u16> = "Software\\Zime\0".encode_utf16().collect();
    let val: Vec<u16> = "LogLevel\0".encode_utf16().collect();
    let mut data = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    if st == windows::Win32::Foundation::ERROR_SUCCESS {
        data != 0
    } else {
        true
    }
}

thread_local! {
    /// 性能剖析开关（环境变量 ZIME_PROFILE 存在时开启）：在按键路径上追加微秒级分段耗时日志，
    /// 供 `zime-sim --bench` / 人工分析定位卡顿点；平时不产生任何额外日志。
    static PROFILE_ON: bool = std::env::var_os("ZIME_PROFILE").is_some();
}

fn prof_on() -> bool {
    PROFILE_ON.with(|b| *b)
}

fn ms_from(t: std::time::Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

thread_local! {
    /// 当前按键的起始时刻（OnKeyDown 入口），仅剖析模式写入，用于把各阶段耗时对齐到同一条时间轴。
    static KEY_T0: std::cell::Cell<Option<std::time::Instant>> = std::cell::Cell::new(None);
}

thread_local! {
    /// 前文读取探针节流（1.5s 一次，仅用于 MVP 采样）。
    static CTX_PROBE_LAST: std::cell::Cell<Option<std::time::Instant>> = std::cell::Cell::new(None);
}

thread_local! {
    /// 高置信 next-word 表（`%LOCALAPPDATA%\Zime\predict.tsv`，按需加载一次）。
    static PRED_TABLE: RefCell<Option<Rc<HashMap<String, Vec<(String, String)>>>>> = RefCell::new(None);
}

/// 相对当前按键起点的毫秒数（无起点时返回 -1）。
fn key_at() -> f64 {
    KEY_T0.with(|c| match c.get() {
        Some(t) => t.elapsed().as_secs_f64() * 1000.0,
        None => -1.0,
    })
}

fn log(msg: &str) {
    use std::io::Write;
    LOG_SINK.with(|cell| {
        let mut st = cell.borrow_mut();
        let enabled = *st.enabled.get_or_insert_with(log_enabled_uncached);
        if !enabled {
            return;
        }
        if st.file.is_none() {
            let dir = std::env::var_os("LOCALAPPDATA")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from("."))
                .join("Zime")
                .join("logs");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("probe.log");
            match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                Ok(f) => {
                    st.size = f.metadata().map(|m| m.len()).unwrap_or(0);
                    st.dir = dir;
                    st.file = Some(f);
                }
                Err(_) => return,
            }
        }
        if st.size > 512 * 1024 {
            st.file = None;
            let path = st.dir.join("probe.log");
            let _ = std::fs::remove_file(&path);
            match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                Ok(f) => {
                    st.file = Some(f);
                    st.size = 0;
                }
                Err(_) => return,
            }
        }
        if let Some(f) = st.file.as_mut() {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() % 1_000_000)
                .unwrap_or(0);
            let line = format!("[{:06}] {}\n", ms, msg);
            if f.write_all(line.as_bytes()).is_ok() {
                st.size += line.len() as u64;
            }
        }
    });
}

// ---------------------------------------------------------------------------
// 与 zime-server.exe 的 IPC（瘦 DLL + 服务：引擎/词表在服务里，更新不用换 DLL）
// ---------------------------------------------------------------------------

const PIPE_NAME: &str = r"\\.\pipe\zime-server";
/// v5：服务端新增 CONF / SET（方案切换、Emoji 开关）；探针协议号随之对齐。
const PROTO_VERSION: u32 = 5;
/// 候选窗点击候选后发给本进程隐藏窗口的消息（wParam = 候选下标，0 起）。
const WM_ZIME_CLICK: u32 = 0x8022;
/// 服务端通知本进程隐藏窗口「有语音组合命令待取」（探针收到后向服务 VOICEGET 取命令）。
const WM_ZIME_VOICE: u32 = 0x8023;
/// 组合中单击 Shift：服务端通知本进程隐藏窗口「把当前拼音原串作为英文上屏并结束组合」。
const WM_ZIME_SHIFT_SURF: u32 = 0x8024;
/// 候选窗右键菜单：服务端通知本进程隐藏窗口「在宿主前台线程弹出候选右键菜单」。
/// wParam = 候选下标，lParam 位标志：bit0 已置顶、bit1 已在自定义词库。菜单选完由探针发 `CMENU` 回服务。
const WM_ZIME_MENU: u32 = 0x8025;
thread_local! {
    /// 本线程的隐藏消息窗口句柄（0 = 尚未创建）。
    /// 必须按线程各一个：TSF 在宿主的不同线程上各建一份 TIP 实例（各自 thread_local HOST），
    /// 窗口消息只能投给拥有该线程 TSF 焦点的那个窗口，wndproc 才能读到正确的 Host。
    static SINK_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// 创建隐藏的 message-only 窗口，用来接收服务端候选窗发回的点击事件。
/// 必须在本线程（TSF 线程）创建，这样 wndproc 里读写 HOST 才是同一份线程局部状态。
fn ensure_sink_window() -> isize {
    let cur = SINK_HWND.with(|c| c.get());
    if cur != 0 {
        return cur;
    }
    unsafe {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, RegisterClassW, HWND_MESSAGE, WNDCLASSW,
        };
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => return 0,
        };
        let class: Vec<u16> = "ZimeProbeSink".encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = "ZimeProbeSink".encode_utf16().chain(std::iter::once(0)).collect();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(sink_wndproc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        match CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst.into()),
            None,
        ) {
            Ok(h) => {
                SINK_HWND.with(|c| c.set(h.0 as isize));
                log(&format!("  sink window created hwnd=0x{:X}", h.0 as isize));
                h.0 as isize
            }
            Err(e) => {
                log(&format!("  sink window FAIL 0x{:08X}", e.code().0 as u32));
                0
            }
        }
    }
}

// ------------------------- 候选右键菜单（交给宿主 UI 线程弹） -------------------------
/// 待弹出的右键菜单参数：(候选下标, 标志位 bit0 已置顶 bit1 已在自定义词库)。
static PENDING_MENU: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);
/// 给宿主 UI 线程装的一次性 WH_GETMESSAGE 钩子句柄（0 = 无）。
static MENU_HOOK_RAW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// 探针在宿主 UI 线程上的隐藏窗口收到的「开始弹菜单」消息。
const WM_ZIME_MENU_UI: u32 = 0x8051;
thread_local! {
    /// 宿主 UI 线程上的隐藏窗口句柄（0 = 尚未创建）。
    static UI_MENU_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// 服务端要求弹候选右键菜单（运行在宿主 TSF 线程）。
/// Windows 菜单必须由拥有前台窗口的线程弹出：TSF 线程通常不是宿主 UI 线程，
/// 在那里 TrackPopupMenu 会立即返回 0（菜单弹不出来）。所以给拥有前台窗口的 UI 线程
/// 装一次性 WH_GETMESSAGE 钩子，由 UI 线程创建隐藏窗口并 PostMessage 触发弹菜单。
fn dispatch_cand_menu(idx: usize, flags: usize) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, HHOOK, PostThreadMessageW, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_GETMESSAGE, WM_NULL,
    };
    let cur_tid = unsafe { GetCurrentThreadId() };
    let fg = unsafe { GetForegroundWindow() };
    let ui_tid = if fg.0.is_null() {
        0
    } else {
        unsafe { GetWindowThreadProcessId(fg, None) }
    };
    if ui_tid == 0 || ui_tid == cur_tid {
        // 前台窗口就在本线程（或没有前台窗口）：直接弹
        show_cand_menu(idx, flags);
        return;
    }
    if let Ok(mut g) = PENDING_MENU.lock() {
        *g = Some((idx, flags));
    }
    unsafe {
        let old = MENU_HOOK_RAW.swap(0, std::sync::atomic::Ordering::SeqCst);
        if old != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(old as *mut core::ffi::c_void));
        }
        match SetWindowsHookExW(WH_GETMESSAGE, Some(getmsg_menu_hook), None, ui_tid) {
            Ok(hk) => {
                MENU_HOOK_RAW.store(hk.0 as isize, std::sync::atomic::Ordering::SeqCst);
                let _ = PostThreadMessageW(ui_tid, WM_NULL, WPARAM(0), LPARAM(0));
                log(&format!(
                    "  cand menu forward ui_tid={} tsf_tid={} idx={} flags={}",
                    ui_tid, cur_tid, idx, flags
                ));
            }
            Err(e) => {
                log(&format!(
                    "  cand menu hook FAIL 0x{:08X} ui_tid={}",
                    e.code().0 as u32, ui_tid
                ));
            }
        }
    }
}

/// WH_GETMESSAGE 钩子回调（运行在宿主 UI 线程）：摘掉钩子 → 创建隐藏窗口 → PostMessage 触发弹菜单。
unsafe extern "system" fn getmsg_menu_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HHOOK, PostMessageW, UnhookWindowsHookEx};
    if code >= 0 {
        let raw = MENU_HOOK_RAW.swap(0, std::sync::atomic::Ordering::SeqCst);
        if raw != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(raw as *mut core::ffi::c_void));
            let (idx, flags) = PENDING_MENU
                .lock()
                .ok()
                .and_then(|g| *g)
                .unwrap_or((usize::MAX, 0));
            let hwnd = ensure_ui_menu_window();
            log(&format!(
                "  getmsg hook(ui thread): hwnd=0x{:X} idx={}",
                hwnd, idx
            ));
            if hwnd != 0 && idx != usize::MAX {
                let _ = PostMessageW(
                    Some(windows::Win32::Foundation::HWND(hwnd as *mut core::ffi::c_void)),
                    WM_ZIME_MENU_UI,
                    WPARAM(idx),
                    LPARAM(flags as isize),
                );
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// 在宿主 UI 线程创建（或复用）隐藏窗口，收 WM_ZIME_MENU_UI 后弹菜单。
unsafe fn ensure_ui_menu_window() -> isize {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, IsWindow, RegisterClassW, HWND_MESSAGE, WINDOW_EX_STYLE,
        WINDOW_STYLE, WNDCLASSW,
    };
    let cur = UI_MENU_HWND.with(|c| c.get());
    if cur != 0 && IsWindow(Some(HWND(cur as *mut core::ffi::c_void))).as_bool() {
        return cur;
    }
    let hinst = match windows::Win32::System::LibraryLoader::GetModuleHandleW(None) {
        Ok(h) => h,
        Err(_) => return 0,
    };
    let class: Vec<u16> = "ZimeProbeMenuUi".encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "ZimeProbeMenuUi".encode_utf16().chain(std::iter::once(0)).collect();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(menu_ui_wndproc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);
    match CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(class.as_ptr()),
        PCWSTR(title.as_ptr()),
        WINDOW_STYLE(0),
        0,
        0,
        0,
        0,
        Some(HWND_MESSAGE),
        None,
        Some(hinst.into()),
        None,
    ) {
        Ok(h) => {
            UI_MENU_HWND.with(|c| c.set(h.0 as isize));
            h.0 as isize
        }
        Err(_) => 0,
    }
}

/// 宿主 UI 线程隐藏窗口过程：收到 WM_ZIME_MENU_UI 就在本线程（前台线程）弹候选右键菜单。
unsafe extern "system" fn menu_ui_wndproc(
    h: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::DefWindowProcW;
    if msg == WM_ZIME_MENU_UI {
        let idx = wparam.0;
        let flags = lparam.0 as usize;
        log(&format!("  ui thread menu popup idx={} flags={}", idx, flags));
        show_cand_menu(idx, flags);
        return windows::Win32::Foundation::LRESULT(0);
    }
    DefWindowProcW(h, msg, wparam, lparam)
}

/// 候选右键菜单：在宿主 UI 线程（拥有前台窗口的线程）里弹出。
/// Windows 菜单要求弹出线程拥有前台窗口：在服务端线程弹，菜单收不到 Esc、点菜单外部也关不掉；
/// 这里由前台宿主 UI 线程弹，菜单键盘/鼠标行为正常，且不改变前台、不抢焦点——候选窗与 TSF 组合都不受影响。
/// 菜单选完把 `CMENU <候选下标> <操作>` 发回服务端执行（1 置顶切换 / 2 加入自定义 / 3 删除自定义 /
/// 4 降低权重不再提示 / 5 删除自造词）。
fn show_cand_menu(idx: usize, flags: usize) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetForegroundWindow,
        TrackPopupMenu, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    };
    let pinned = flags & 1 != 0;
    let custom = flags & 2 != 0;
    let learned = flags & 4 != 0;
    let w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let pin_txt = w(if pinned { "取消置顶" } else { "置顶该词" });
    let add_txt = w("加入到自定义词库");
    let del_txt = w("删除出自定义词库");
    let down_txt = w("降低该词权重 / 不再提示");
    let dellearn_txt = w("删除这条自造词");
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, 1, PCWSTR(pin_txt.as_ptr()));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            m,
            if custom { MF_STRING | MF_GRAYED } else { MF_STRING },
            2,
            PCWSTR(add_txt.as_ptr()),
        );
        let _ = AppendMenuW(
            m,
            if custom { MF_STRING } else { MF_STRING | MF_GRAYED },
            3,
            PCWSTR(del_txt.as_ptr()),
        );
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, 4, PCWSTR(down_txt.as_ptr()));
        let _ = AppendMenuW(
            m,
            if learned { MF_STRING } else { MF_STRING | MF_GRAYED },
            5,
            PCWSTR(dellearn_txt.as_ptr()),
        );
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mut owner = GetForegroundWindow();
        if owner.0.is_null() {
            owner = HWND(SINK_HWND.with(|c| c.get()) as *mut core::ffi::c_void);
        }
        log(&format!(
            "  cand menu idx={} pinned={} custom={} learned={} owner=0x{:X} at=({},{})",
            idx, pinned as u8, custom as u8, learned as u8, owner.0 as isize, pt.x, pt.y
        ));
        let id = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            Some(0),
            owner,
            None,
        );
        let _ = DestroyMenu(m);
        let op = id.0 as usize;
        log(&format!("  cand menu idx={} -> op={}", idx, op));
        if (1..=5).contains(&op) {
            let r = Conn::open()
                .ok()
                .and_then(|mut c| c.request(&format!("CMENU {} {}\n", idx, op)));
            log(&format!(
                "  CMENU {} {} resp={:?}",
                idx,
                op,
                r.map(|s| s.trim_end().to_string())
            ));
        }
    }
}

unsafe extern "system" fn sink_wndproc(
    h: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    if msg == WM_ZIME_MENU {
        dispatch_cand_menu(wparam.0, lparam.0 as usize);
        return windows::Win32::Foundation::LRESULT(0);
    }
    if msg == WM_ZIME_CLICK {
        let idx = wparam.0;
        let ctx = with_host(|host| host.context.clone());
        let empty = with_host(|host| host.spelling.is_empty() && host.orphan_spelling.is_empty());
        log(&format!(
            "  click candidate idx={} ctx={} empty={}",
            idx,
            ctx.is_some(),
            empty
        ));
        if let Some(context) = ctx {
            if !empty {
                commit_candidate(&context, idx);
            }
        }
        return windows::Win32::Foundation::LRESULT(0);
    }
    if msg == WM_ZIME_VOICE {
        handle_voice_cmd();
        return windows::Win32::Foundation::LRESULT(0);
    }
    if msg == WM_ZIME_SHIFT_SURF {
        // 组合中单击 Shift：把当前拼音原串作为英文上屏并结束组合（后续由服务端切英文模式）。
        let ctx = with_host(|h| h.context.clone());
        let sp = with_host(|h| h.spelling.clone());
        let has_comp = with_host(|h| h.composition.is_some());
        log(&format!(
            "  shift-surface: len={} ctx={} comp={}",
            sp.len(),
            ctx.is_some(),
            has_comp
        ));
        if let Some(context) = ctx {
            if !sp.is_empty() {
                request_edit(&context, Action::Commit(sp));
            } else if has_comp {
                request_edit(&context, Action::Cancel);
            }
        }
        return windows::Win32::Foundation::LRESULT(0);
    }
    if msg == WM_TIMER && wparam.0 == TIMER_PASTE {
        // 成对符号中间粘贴：轮询等粘贴内容落定后补发 →（见 handle_paste_tick）。
        handle_paste_tick();
        return windows::Win32::Foundation::LRESULT(0);
    }
    if msg == WM_TIMER && wparam.0 == TIMER_ARROW {
        // 成对符号补全后的方向键补发：等当前按键（如 Shift+9 的 '('）的修饰键松开、
        // 且宿主仍停留在补全刚完成的状态时，再发 ←/→，让宿主自己移动光标。
        let pending = PENDING_ARROW.with(|c| c.get());
        let mut keep = false;
        if pending != 0 {
            let busy = with_host(|h| !h.spelling.is_empty() || h.composition.is_some());
            let expired = ARROW_DEADLINE.with(|c| {
                c.get()
                    .map(|d| std::time::Instant::now() > d)
                    .unwrap_or(true)
            });
            if busy || expired {
                log(&format!(
                    "  arrow timer: cancel vk=0x{:02X} busy={} expired={}",
                    pending, busy, expired
                ));
                PENDING_ARROW.with(|c| c.set(0));
            } else if modifier_down() {
                keep = true;
            } else if !focused_is_host_context() {
                log("  arrow timer: focus left, cancel");
                PENDING_ARROW.with(|c| c.set(0));
            } else {
                log(&format!("  arrow timer: inject vk=0x{:02X}", pending));
                inject_arrow(pending);
                PENDING_ARROW.with(|c| c.set(0));
            }
        }
        if keep {
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::SetTimer(
                    Some(h),
                    TIMER_ARROW,
                    ARROW_TICK_MS,
                    None,
                )
            };
        } else {
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(h), TIMER_ARROW)
            };
        }
        return windows::Win32::Foundation::LRESULT(0);
    }
    windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, msg, wparam, lparam)
}

/// 合成一次方向键（0x25 = ←，0x27 = →）按下并抬起。
/// 成对符号补全后的光标移动统一走这里：Chromium 系宿主（Chrome/Edge/Electron）不采纳
/// 输入法编辑会话里的 SetSelection —— 渲染进程总把光标放回刚提交文本的末尾，
/// 只有宿主自己处理的原生方向键才能真正移动它的光标；记事本/Word 等经典控件
/// 收到方向键同样会把光标左移/右移一个字符，各宿主行为一致。
/// keybd_event 把事件排进系统输入队列，等当前按键的处理返回后再由宿主处理。
fn inject_arrow(vk: u8) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    };
    let scan = match vk {
        0x25 => 0x4B,
        0x27 => 0x4D,
        _ => 0,
    };
    unsafe {
        keybd_event(vk, scan, KEYEVENTF_EXTENDEDKEY, 0);
        keybd_event(vk, scan, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
    }
}

/// 窗口定时器消息与补发方向键的定时器参数。
const WM_TIMER: u32 = 0x0113;
const TIMER_ARROW: usize = 0x5A4D;
const ARROW_TICK_MS: u32 = 10;
/// 最多等多久（毫秒）：超时仍被修饰键卡住或前台换了就放弃补发。
const ARROW_WAIT_MAX_MS: u64 = 600;

thread_local! {
    /// 待补发的方向键（0 = 无，0x25 = ←，0x27 = →）。
    static PENDING_ARROW: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// 待补发方向键的截止时刻。
    static ARROW_DEADLINE: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
}

/// 安排补发一次方向键：不立即发（此刻 Shift 等修饰键还按着，Shift+← 会变成选字），
/// 由 TSF 线程的 WM_TIMER 每 10ms 轮询，等修饰键全部松开且状态没变再发。
fn arm_arrow(vk: u8) {
    PENDING_ARROW.with(|c| c.set(vk));
    ARROW_DEADLINE.with(|c| {
        c.set(Some(
            std::time::Instant::now() + std::time::Duration::from_millis(ARROW_WAIT_MAX_MS),
        ))
    });
    let hwnd = ensure_sink_window();
    if hwnd == 0 {
        return;
    }
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetTimer(
            Some(core::mem::transmute::<isize, windows::Win32::Foundation::HWND>(hwnd)),
            TIMER_ARROW,
            ARROW_TICK_MS,
            None,
        )
    };
}

/// 任一修饰键（Shift/Ctrl/Alt/Win）当前是否按下（异步查询，不干扰消息队列）。
fn modifier_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    for vk in [0x10i32, 0x11, 0x12, 0x5B, 0x5C] {
        if (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0 {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Shift 单击识别（TSF 内部）：替代旧的全局低级键盘钩子。
// 全局 WH_KEYBOARD_LL 钩子是键盘记录器与木马的标配形态，未签名常驻会触发卡巴斯基
// 等杀软的行为检测（PDM:Trojan.Win32.Generic）。改由探针在 TSF 按键事件里自己识别：
// 按下/松开只在本线程记时间戳，松开时判定「单击」后由 handle_shift_tap 上屏拼写并
// 通知服务端切换中/英。代价：只有 Zime 输入法激活（正聚焦文本框）时单击 Shift 才
// 切换，桌面等非文本焦点处不触发。
// ---------------------------------------------------------------------------

/// 单击 Shift（按下到松开期间没按过其它键、持续不超过该时长）切换中/英文。
const SHIFT_TAP_MAX_MS: u64 = 600;

#[derive(Default)]
struct ShiftTapProbe {
    /// bit0 = 左 Shift（或通用 VK_SHIFT 0x10），bit1 = 右 Shift
    mask: u32,
    /// 本轮 Shift 期间按过别的键 / 同时按着 Ctrl·Alt·Win（组合键，不算单击）
    used: bool,
    down_ms: u64,
}

thread_local! {
    /// 本线程（TSF 线程）的 Shift 单击判定状态机。
    static SHIFT_TAP_PROBE: RefCell<ShiftTapProbe> = RefCell::new(ShiftTapProbe::default());
}

fn is_shift_vk(vk: u32) -> bool {
    matches!(vk, 0x10 | 0xA0 | 0xA1)
}

/// Shift 按下：记下起始时刻（与修饰键同时按下则本轮作废）。TSF 可能对同一次按下
/// 先后调 OnTestKeyDown 与 OnKeyDown：重复调用只刷新时刻、保留 used 判定，幂等。
fn shift_probe_down(right: bool) {
    let bit: u32 = if right { 2 } else { 1 };
    let mods_held = unsafe {
        (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
            || (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0
            || (GetKeyState(0x5B) as u16 & 0x8000) != 0
            || (GetKeyState(0x5C) as u16 & 0x8000) != 0
    };
    let now = tick_ms();
    SHIFT_TAP_PROBE.with(|c| {
        let mut s = c.borrow_mut();
        let old = s.mask;
        s.mask |= bit;
        if old == 0 {
            s.used = mods_held;
        }
        s.down_ms = now;
    });
}

/// 非 Shift 键按下（Shift 按着时）：本轮按组合键用，不算单击。
fn shift_probe_other_key() {
    SHIFT_TAP_PROBE.with(|c| {
        let mut s = c.borrow_mut();
        if s.mask != 0 {
            s.used = true;
        }
    });
}

/// Shift 松开结算：返回 true 表示「单击 Shift」成立。
/// 松开必须配对本侧按下：锁屏/睡眠唤醒可能只收到孤立松开，只清状态、不触发。
fn shift_probe_up(right: bool) -> bool {
    let bit: u32 = if right { 2 } else { 1 };
    SHIFT_TAP_PROBE.with(|c| {
        let mut s = c.borrow_mut();
        let old = s.mask;
        s.mask &= !bit;
        if old & !bit != 0 {
            return false; // 另一个 Shift 还按着，等它松开再结算
        }
        s.mask = 0;
        let used = s.used;
        s.used = true;
        let paired = old & bit != 0;
        let dur = tick_ms().wrapping_sub(s.down_ms);
        paired && !used && dur <= SHIFT_TAP_MAX_MS
    })
}

/// 识别到 Shift 单击：组合中把当前拼音原串作为英文上屏并结束组合（与旧服务端
/// WM_ZIME_SHIFT_SURF 路径同效，只是改由探针本地完成），然后通知服务端切英文模式；
/// 无组合时只通知服务端切换中/英。日志只记长度，不记拼写原文。
fn handle_shift_tap(context: Option<ITfContext>) {
    let spelling = with_host(|h| h.spelling.clone());
    let composing = !spelling.is_empty();
    if composing {
        // 优先用本次事件的上下文；拿不到时用已缓存的最近上下文（OnTestKeyDown 已存入 Host）
        let ctx = context.or_else(|| with_host(|h| h.context.clone()));
        if let Some(ctx) = &ctx {
            request_edit(ctx, Action::Commit(spelling.clone()));
        }
    }
    log(&format!(
        "  shift-tap composing={} len={}",
        composing as u8,
        spelling.len()
    ));
    let _ = server_request(&format!("SHIFTTAP {}\n", composing as u8));
}

// ---------------------------------------------------------------------------
// 成对符号「中间」状态与粘贴监视：
// 1) sym_mid 补全插入一对符号、光标居中后记下闭符号（PairArm）；
// 2) 选词上屏（Action::Commit）后若光标右邻仍是该闭符号，补发 → 跳到右符号右侧；
// 3) 在中间按 Ctrl+V / Shift+Insert 时（OnTestKeyDown 才能看到，wants_key 会放行给宿主），
//    记下光标左侧快照并轮询，等粘贴内容落定后补发 → 跳到右符号右侧。
// ---------------------------------------------------------------------------

/// 粘贴后等待内容落定的定时器（与方向键补发定时器分开）。
const TIMER_PASTE: usize = 0x5A4E;
const PASTE_TICK_MS: u32 = 12;
/// 等宿主完成粘贴的最长时间（毫秒）：超时放弃自动跳右。
const PASTE_WAIT_MAX_MS: u64 = 1500;
/// 光标左侧快照/对比的 UTF-16 码元上限。
const PASTE_SNAP_UNITS: i32 = 16;

/// 成对符号「中间」状态：补全时插入的右半闭符号 + 上下文指针。
#[derive(Clone, Copy, Debug)]
struct PairArm {
    close: char,
    /// 补全发生时的 ITfContext 原始指针（防止切换窗口后误判）。
    ctx: isize,
}

/// 正在等待宿主完成的一次粘贴。
#[derive(Clone, Debug)]
struct PasteWatch {
    close: char,
    ctx: isize,
    /// 按下粘贴键前光标左侧一段文本（用于判断粘贴内容是否已落定）。
    left_before: String,
    deadline: std::time::Instant,
}

thread_local! {
    static PAIR_ARM: RefCell<Option<PairArm>> = const { RefCell::new(None) };
    static PASTE_WATCH: RefCell<Option<PasteWatch>> = const { RefCell::new(None) };
    /// 只读探测结果：(光标右邻字符, 光标左侧快照文本)。
    static CARET_PROBE: RefCell<(Option<char>, String)> =
        const { RefCell::new((None, String::new())) };
}

fn set_pair_arm(close: char, context: &ITfContext) {
    PAIR_ARM.with(|c| {
        *c.borrow_mut() = Some(PairArm {
            close,
            ctx: context.as_raw() as isize,
        });
    });
    log(&format!("  pair arm close={:?}", close));
}

fn clear_pair_arm() {
    PAIR_ARM.with(|c| {
        *c.borrow_mut() = None;
    });
}

/// 是否是系统粘贴手势（Ctrl+V / Shift+Insert）。这类按键按住 Ctrl/Shift 时
/// `wants_key` 返回 false、不走 OnKeyDown，只能从 `OnTestKeyDown` 看到。
fn paste_gesture(vk: u32) -> Option<&'static str> {
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000 != 0;
    let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } as u16 & 0x8000 != 0;
    let shift = unsafe { GetKeyState(0x10) } as u16 & 0x8000 != 0;
    if vk == 0x56 && ctrl && !alt {
        return Some("ctrl+v");
    }
    if vk == 0x2D && shift && !ctrl && !alt {
        return Some("shift+insert");
    }
    None
}

/// 在同步只读编辑会话里探测光标（不写文档）。返回会话是否执行成功。
fn request_edit_ro(context: &ITfContext) -> bool {
    let tid = with_host(|host| host.client_id);
    let session: ITfEditSession = EditSession {
        action: Action::ProbeCaret,
    }
    .into();
    let flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS = TF_ES_SYNC | TF_ES_READ;
    EDIT_OK.with(|c| c.set(false));
    EDIT_RAN.with(|c| c.set(false));
    match unsafe { context.RequestEditSession(tid, &session, flags) } {
        Ok(hr) => EDIT_RAN.with(|c| c.get()) && EDIT_OK.with(|c| c.get()) && hr.0 >= 0,
        Err(e) => {
            log(&format!("  RequestEditSession(ro) FAIL 0x{:08X}", e.code().0 as u32));
            false
        }
    }
}

/// MVP 探针：只读测光标前 16/32/64 单元读取（不记文本内容，仅日志长度/耗时）。
fn maybe_probe_context(context: &ITfContext) {
    if std::env::var_os("ZIME_CTX_PROBE").is_none() {
        return;
    }
    if with_host(|h| !h.spelling.is_empty() || h.composition.is_some()) {
        return;
    }
    let now = std::time::Instant::now();
    let go = CTX_PROBE_LAST.with(|c| {
        let allow = match c.get() {
            Some(t) => now.duration_since(t) >= std::time::Duration::from_millis(150),
            None => true,
        };
        if allow {
            c.set(Some(now));
        }
        allow
    });
    if !go {
        return;
    }
    let tid = with_host(|host| host.client_id);
    let session: ITfEditSession = EditSession {
        action: Action::ContextProbe,
    }
    .into();
    let flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS = TF_ES_SYNC | TF_ES_READ;
    EDIT_OK.with(|c| c.set(false));
    EDIT_RAN.with(|c| c.set(false));
    let t0 = std::time::Instant::now();
    match unsafe { context.RequestEditSession(tid, &session, flags) } {
        Ok(hr) => {
            log(&format!(
                "  ctxprobe_request hr=0x{:08X} ran={} ok={} call_ms={:.2}",
                hr.0 as u32,
                EDIT_RAN.with(|c| c.get()),
                EDIT_OK.with(|c| c.get()),
                t0.elapsed().as_secs_f64() * 1000.0
            ));
        }
        Err(e) => {
            log(&format!(
                "  ctxprobe_request FAIL 0x{:08X} call_ms={:.2}",
                e.code().0 as u32,
                t0.elapsed().as_secs_f64() * 1000.0
            ));
        }
    }
}

/// 放行粘贴键前调用：若光标正停在补全的成对符号中间，记下快照并启动轮询。
fn maybe_watch_paste(context: &ITfContext, how: &str) {
    cancel_paste_watch();
    // 组合中/有拼音时不监视（粘贴与输入法状态混杂）
    if with_host(|h| !h.spelling.is_empty() || h.composition.is_some()) {
        return;
    }
    let Some(arm) = PAIR_ARM.with(|c| *c.borrow()) else {
        return;
    };
    if context.as_raw() as isize != arm.ctx {
        return;
    }
    with_host(|h| h.context = Some(context.clone()));
    if !request_edit_ro(context) {
        log("  paste watch: probe ro failed");
        return;
    }
    let (right, left) = CARET_PROBE.with(|c| {
        let g = c.borrow();
        (g.0, g.1.clone())
    });
    if right != Some(arm.close) {
        clear_pair_arm();
        return;
    }
    let hwnd = ensure_sink_window();
    if hwnd == 0 {
        return;
    }
    PASTE_WATCH.with(|c| {
        *c.borrow_mut() = Some(PasteWatch {
            close: arm.close,
            ctx: arm.ctx,
            left_before: left,
            deadline: std::time::Instant::now()
                + std::time::Duration::from_millis(PASTE_WAIT_MAX_MS),
        });
    });
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetTimer(
            Some(core::mem::transmute::<isize, windows::Win32::Foundation::HWND>(
                hwnd,
            )),
            TIMER_PASTE,
            PASTE_TICK_MS,
            None,
        )
    };
    log(&format!("  paste watch start {} close={:?}", how, arm.close));
}

fn cancel_paste_watch() {
    let had = PASTE_WATCH.with(|c| c.borrow_mut().take()).is_some();
    if had {
        let hwnd = SINK_HWND.with(|c| c.get());
        if hwnd != 0 {
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::KillTimer(
                    Some(core::mem::transmute::<isize, windows::Win32::Foundation::HWND>(
                        hwnd,
                    )),
                    TIMER_PASTE,
                )
            };
        }
    }
}

/// 粘贴监视轮询：光标右邻仍是补全的闭符号、且左侧快照变了 → 粘贴已落定，
/// 解除配对状态并补发一次 →。
fn handle_paste_tick() {
    let Some(w) = PASTE_WATCH.with(|c| c.borrow().clone()) else {
        cancel_paste_watch();
        return;
    };
    let expired = std::time::Instant::now() > w.deadline;
    let busy = with_host(|h| !h.spelling.is_empty() || h.composition.is_some());
    if expired || busy || !focused_is_host_context() {
        log(&format!(
            "  paste watch cancel expired={} busy={} focus={}",
            expired,
            busy,
            focused_is_host_context()
        ));
        cancel_paste_watch();
        return;
    }
    let Some(ctx) = with_host(|h| h.context.clone()) else {
        cancel_paste_watch();
        return;
    };
    if ctx.as_raw() as isize != w.ctx {
        cancel_paste_watch();
        return;
    }
    if !request_edit_ro(&ctx) {
        return; // 下一 tick 再试，超时兜底
    }
    let (right, left) = CARET_PROBE.with(|c| {
        let g = c.borrow();
        (g.0, g.1.clone())
    });
    if right != Some(w.close) {
        log(&format!("  paste watch: caret left pair right={:?}", right));
        cancel_paste_watch();
        clear_pair_arm();
        return;
    }
    if left != w.left_before {
        cancel_paste_watch();
        clear_pair_arm();
        log(&format!(
            "  paste landed: jump over {:?} left={:?}",
            w.close, left
        ));
        arm_arrow(0x27);
    }
}

/// 当前 TSF 焦点是否仍是补全发生时的那个文档上下文（防止补发按键打到别的窗口）。
fn focused_is_host_context() -> bool {
    let Some(fc) = focused_context() else {
        return false;
    };
    let ours = with_host(|h| h.context.clone());
    match ours {
        Some(c) => {
            use windows::core::Interface;
            c.as_raw() == fc.as_raw()
        }
        None => false,
    }
}

/// 当前焦点文档顶层的 ITfContext（语音通道不经过按键，靠它拿到可写入的上下文）。
fn focused_context() -> Option<ITfContext> {
    let tm = with_host(|host| host.thread_mgr.clone())?;
    let dm = match unsafe { tm.GetFocus() } {
        Ok(d) => d,
        Err(e) => {
            log(&format!("  voice: GetFocus FAIL 0x{:08X}", e.code().0 as u32));
            return None;
        }
    };
    match unsafe { dm.GetTop() } {
        Ok(ctx) => Some(ctx),
        Err(e) => {
            log(&format!("  voice: GetTop FAIL 0x{:08X}", e.code().0 as u32));
            None
        }
    }
}

/// 读一段 range 的文本（不改动 range 位置），返回（文本, UTF-16 长度）。
fn read_range_text(range: &ITfRange, ec: u32) -> (String, usize) {
    let mut buf = [0u16; 1024];
    // pcch 是 in/out：入参必须是缓冲区长度，否则宿主行为不确定
    let mut cch = buf.len() as u32;
    match unsafe { range.GetText(ec, 0, &mut buf, &mut cch) } {
        Ok(()) => {
            let n = (cch as usize).min(buf.len());
            (String::from_utf16_lossy(&buf[..n]), n)
        }
        Err(e) => (format!("<GetText 0x{:08X}>", e.code().0 as u32), 0),
    }
}

/// 读光标前一个字符（不移动光标、不改文档）。
fn char_before_caret(context: &ITfContext, ec: u32) -> Option<char> {
    let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
    let mut fetched = 0u32;
    if unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched) }.is_err()
        || fetched == 0
    {
        return None;
    }
    let range = match &*sel[0].range {
        Some(r) => r.clone(),
        None => {
            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
            return None;
        }
    };
    unsafe { ManuallyDrop::drop(&mut sel[0].range) };
    if unsafe { range.Collapse(ec, TF_ANCHOR_END) }.is_err() {
        return None;
    }
    let mut shifted = 0i32;
    if unsafe { range.ShiftStart(ec, -1, &mut shifted, ptr::null()) }.is_err() || shifted == 0 {
        return None;
    }
    let (t, _) = read_range_text(&range, ec);
    t.chars().last()
}

/// 读光标后一个字符（不移动光标、不改文档）。
fn char_after_caret(context: &ITfContext, ec: u32) -> Option<char> {
    let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
    let mut fetched = 0u32;
    if unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched) }.is_err()
        || fetched == 0
    {
        return None;
    }
    let range = match &*sel[0].range {
        Some(r) => r.clone(),
        None => {
            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
            return None;
        }
    };
    unsafe { ManuallyDrop::drop(&mut sel[0].range) };
    if unsafe { range.Collapse(ec, TF_ANCHOR_END) }.is_err() {
        return None;
    }
    let mut shifted = 0i32;
    if unsafe { range.ShiftEnd(ec, 1, &mut shifted, ptr::null()) }.is_err() || shifted == 0 {
        return None;
    }
    let (t, _) = read_range_text(&range, ec);
    t.chars().next()
}

/// 右半闭符号（右括号 / 右引号）。
fn is_closing_pair(c: char) -> bool {
    matches!(
        c,
        ')' | '）' | ']' | '］' | '】' | '}' | '｝' | '>' | '〉' | '》' | '」' | '』' | '〕' | '〗'
            | '”' | '’' | '〞' | '"' | '\''
    )
}

/// 两个字符是否构成一对左右符号（如 （） () “” ""）。
fn is_pair_of(o: char, c: char) -> bool {
    matches!(
        (o, c),
        ('(', ')')
            | ('（', '）')
            | ('[', ']')
            | ('［', '］')
            | ('【', '】')
            | ('{', '}')
            | ('｛', '｝')
            | ('<', '>')
            | ('〈', '〉')
            | ('《', '》')
            | ('「', '」')
            | ('『', '』')
            | ('〔', '〕')
            | ('〖', '〗')
            | ('“', '”')
            | ('‘', '’')
            | ('〝', '〞')
            | ('"', '"')
            | ('\'', '\'')
    )
}

/// 字符串是否恰好是一个两码元的成对符号（如 `（）`、`“”`、`【】`）。
fn is_pair_str(s: &str) -> bool {
    let v: Vec<char> = s.chars().collect();
    v.len() == 2 && is_pair_of(v[0], v[1]) && s.encode_utf16().count() == 2
}

/// 上屏文本末尾若是成对符号（如「你好（）」「“”」），返回它的右半字符。
fn pair_close_of_end(s: &str) -> Option<char> {
    let mut it = s.chars().rev();
    let close = it.next()?;
    let open = it.next()?;
    if is_pair_of(open, close) {
        Some(close)
    } else {
        None
    }
}

/// 读某个 range 末尾之后紧邻的第一个字符（不移动光标、不改文档）。
fn char_after_range(range: &ITfRange, ec: u32) -> Option<char> {
    let r = unsafe { range.Clone() }.ok()?;
    if unsafe { r.Collapse(ec, TF_ANCHOR_END) }.is_err() {
        return None;
    }
    let mut shifted = 0i32;
    if unsafe { r.ShiftEnd(ec, 1, &mut shifted, ptr::null()) }.is_err() || shifted == 0 {
        return None;
    }
    let (t, _) = read_range_text(&r, ec);
    t.chars().next()
}

/// 读光标左侧一小段文本（最多 `units` 个 UTF-16 码元；不改文档、不移动光标）。
fn text_before_caret(context: &ITfContext, ec: u32, units: i32) -> String {
    let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
    let mut fetched = 0u32;
    if unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched) }.is_err()
        || fetched == 0
    {
        return String::new();
    }
    let range = match &*sel[0].range {
        Some(r) => r.clone(),
        None => {
            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
            return String::new();
        }
    };
    unsafe { ManuallyDrop::drop(&mut sel[0].range) };
    if unsafe { range.Collapse(ec, TF_ANCHOR_END) }.is_err() {
        return String::new();
    }
    let mut shifted = 0i32;
    let _ = unsafe { range.ShiftStart(ec, -units, &mut shifted, ptr::null()) };
    let (t, _) = read_range_text(&range, ec);
    t
}

/// 提交/插入完成后的 range 末尾是否仍紧邻补全时的闭符号（是则返回该闭符号）。
/// 不满足时顺手清掉配对状态（光标已离开或符号被删）。
fn pair_arm_holds_after(range: &ITfRange, ec: u32, context: &ITfContext) -> Option<char> {
    let arm = PAIR_ARM.with(|c| *c.borrow())?;
    if context.as_raw() as isize != arm.ctx {
        clear_pair_arm();
        return None;
    }
    let right = char_after_range(range, ec).or_else(|| char_after_caret(context, ec));
    if right == Some(arm.close) {
        Some(arm.close)
    } else {
        log(&format!(
            "  pair arm miss: right={:?} expect={:?}",
            right, arm.close
        ));
        clear_pair_arm();
        None
    }
}

/// 语音组合通道的命令处理（在 TSF 线程上执行）：
/// 向服务 VOICEGET 取一条待办命令（`VOICE <seq> <op> [<hex>]`）→ 同步编辑会话执行 → VOICEACK 回报。
fn handle_voice_cmd() {
    let Some(resp) = server_request("VOICEGET\n") else {
        log("  voice: server unreachable");
        return;
    };
    let line = resp.trim_end().to_string();
    if line == "NONE" || line.is_empty() {
        log("  voice: no pending cmd");
        return;
    }
    let mut parts = line.split_whitespace();
    if parts.next() != Some("VOICE") {
        log(&format!("  voice: bad cmd {:?}", line));
        return;
    }
    let seq = parts.next().unwrap_or("0").to_string();
    let op = parts.next().unwrap_or("").to_string();
    let hex = parts.next().unwrap_or("");
    let text = if hex.is_empty() {
        String::new()
    } else {
        hex_decode(hex).unwrap_or_default()
    };
    if !matches!(op.as_str(), "begin" | "update" | "commit" | "cancel" | "readall") {
        log(&format!("  voice: unknown op {}", op));
        voice_ack(&seq, false);
        return;
    }
    let make_action = || match op.as_str() {
        "begin" | "update" => Action::VoiceDraft(text.clone()),
        "commit" => Action::VoiceCommit(text.clone()),
        "cancel" => Action::VoiceCancel,
        _ => Action::ReadAll,
    };
    // 候选上下文：抓到的历史上下文（最新在前）+ 事件 sink 最近一个 + 实时焦点上下文
    let mut cands: Vec<ITfContext> = with_host(|h| h.ctx_list.clone());
    let add = |c: ITfContext, cands: &mut Vec<ITfContext>| {
        if !cands.iter().any(|x| x.as_raw() == c.as_raw()) {
            cands.push(c);
        }
    };
    if let Some(c) = with_host(|h| h.context.clone()) {
        add(c, &mut cands);
    }
    if let Some(c) = focused_context() {
        add(c, &mut cands);
    }
    if cands.is_empty() {
        log(&format!("  voice: no focused context (op={})", op));
        voice_ack(&seq, false);
        return;
    }
    log(&format!(
        "  voice cmd seq={} op={} text={:?} cands={} tid={}",
        seq,
        op,
        text,
        cands.len(),
        unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
    ));
    let mut ok = false;
    let mut chosen: Option<ITfContext> = None;
    for (i, ctx) in cands.iter().enumerate() {
        if op == "commit" {
            // 两阶段提交（与 weasel 相同的拆法）：先在写文本会话里写入定稿文本并放好光标，
            // 再在另一个写会话里结束组合。Word 在同一会话内 SetText + EndComposition 会把组合文本回滚掉。
            let (ran, res) = request_edit_voice(ctx, Action::VoiceCommitWrite(text.clone()));
            if ran {
                if res {
                    let (_ran2, res2) = request_edit_voice(ctx, Action::VoiceCommitEnd(text.clone()));
                    ok = res2;
                    log(&format!("  voice: cand[{}] commit-write ok={} end ok={}", i, res, res2));
                    if ok {
                        chosen = Some(ctx.clone());
                    }
                    // 写入已成功（无论结束组合是否成功）都不能再换候选重试，否则会重复上屏
                    break;
                }
                log(&format!("  voice: cand[{}] commit-write used ok=false", i));
                continue;
            }
            log(&format!("  voice: cand[{}] not usable (session not executed)", i));
            continue;
        }
        let (ran, res) = request_edit_voice(ctx, make_action());
        if ran {
            log(&format!("  voice: cand[{}] used ok={}", i, res));
            if res {
                ok = true;
                chosen = Some(ctx.clone());
                break;
            }
            // 会话执行了但失败（如 Word 的上下文只读/组合对象拒绝）：不写回该上下文，继续试下一个
            continue;
        }
        log(&format!("  voice: cand[{}] not usable (session not executed)", i));
    }
    if let Some(c) = chosen {
        with_host(|h| h.context = Some(c));
    }
    voice_ack(&seq, ok);
}

fn voice_ack(seq: &str, ok: bool) {
    let resp = server_request(&format!("VOICEACK {} {}\n", seq, if ok { 1 } else { 0 }));
    log(&format!(
        "  voice ack seq={} ok={} resp={:?}",
        seq,
        ok,
        resp.map(|s| s.trim_end().to_string())
    ));
}

fn hex_encode(s: &str) -> String {
    s.bytes().map(|b| format!("{:02x}", b)).collect()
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

/// 一条到服务的持久管道连接（每线程一条，见 `CONN`）。
struct Conn {
    f: std::fs::File,
    buf: Vec<u8>,
}

/// 一次握手（HELLO）等待上限（毫秒）：本地管道正常 <1ms，只防服务端卡死把调用线程拖死。
const HELLO_TIMEOUT_MS: u64 = 400;
/// 单条请求等待响应上限（毫秒）：正常本地请求几毫秒内必回；服务端异常时不再无限阻塞按键/切换。
const REQUEST_TIMEOUT_MS: u64 = 1000;

impl Conn {
    /// 打开管道并完成 HELLO 握手。错误值里保留原始 OS 错误码（231 = ERROR_PIPE_BUSY，连接槽满）；
    /// -1 = 写失败，-2 = 读超时/断开，0 = 握手被拒。
    fn open() -> std::result::Result<Conn, i32> {
        use std::io::Write;
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(PIPE_NAME)
            .map_err(|e| e.raw_os_error().unwrap_or(-1))?;
        let mut c = Conn { f, buf: Vec::new() };
        if c.f
            .write_all(format!("HELLO {}\n", PROTO_VERSION).as_bytes())
            .is_err()
        {
            return Err(-1);
        }
        let resp = c.read_line(HELLO_TIMEOUT_MS).ok_or(-2)?;
        if resp.starts_with(&format!("OK {} ", PROTO_VERSION)) {
            Ok(c)
        } else {
            log(&format!("  server handshake rejected: {:?}", resp));
            Err(0)
        }
    }

    /// 带超时读取一行（毫秒）。返回 None = 超时 / 连接断开。
    /// 用 PeekNamedPipe 轮询可读数据，避免对端卡死时同步读无限阻塞（旧实现会卡死宿主 UI 线程）。
    fn read_line(&mut self, timeout_ms: u64) -> Option<String> {
        use std::io::Read;
        use std::os::windows::io::AsRawHandle;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        loop {
            if let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=pos).collect();
                return Some(String::from_utf8_lossy(&line).into_owned());
            }
            loop {
                let mut avail = 0u32;
                let ok = unsafe {
                    windows::Win32::System::Pipes::PeekNamedPipe(
                        windows::Win32::Foundation::HANDLE(self.f.as_raw_handle()),
                        None,
                        0,
                        None,
                        Some(&mut avail),
                        None,
                    )
                };
                if ok.is_err() {
                    return None;
                }
                if avail > 0 {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let mut tmp = [0u8; 4096];
            match self.f.read(&mut tmp) {
                Ok(0) => return None,
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
    }

    fn request(&mut self, line: &str) -> Option<String> {
        use std::io::Write;
        if self.f.write_all(line.as_bytes()).is_err() {
            return None;
        }
        self.read_line(REQUEST_TIMEOUT_MS)
    }
}

thread_local! {
    /// 每线程一条持久管道连接。旧实现每个请求都要 open + HELLO + 请求 + close，
    /// 一次按键至少 1 个请求、上屏 1 个请求，多出来的握手与句柄开关都在按键延迟关键路径上。
    static CONN: RefCell<Option<Conn>> = RefCell::new(None);
}

/// 服务是否可达（握手成功即断开；激活时预热用）。
fn server_alive() -> bool {
    Conn::open().is_ok()
}

/// 上报 Zime 输入法在某宿主进程/线程的激活态：`IMEACTIVE <0|1> <pid> <tid> <ev>`（服务据此自动显隐状态栏）。
/// `ev` 是事件类型：`act` = Activate（真正重新激活，切回 Zime）、`foc` = OnSetFocus（窗口内焦点移动）、
/// `off` = Deactivate；服务端据此决定是否把会话态的「英」归零。
/// `spawn_if_down=true` 走 `server_request`（服务不在会拉起并重试）；false 只在服务可达时发一条，
/// 用于 Deactivate——服务已退出时不能因为切走输入法又把它拉起来。
fn report_ime_active(on: bool, tid: u32, spawn_if_down: bool, ev: &str) {
    let pid = unsafe { windows::Win32::System::Threading::GetCurrentProcessId() };
    let line = format!("IMEACTIVE {} {} {} {}\n", on as u8, pid, tid, ev);
    let r: Option<String> = if spawn_if_down {
        server_request(&line)
    } else {
        Conn::open().ok().and_then(|mut c| c.request(&line))
    };
    log(&format!(
        "  IMEACTIVE {} pid={} tid={} ev={} resp={:?}",
        on as u8,
        pid,
        tid,
        ev,
        r.map(|s| s.trim_end().to_string())
    ));
}

/// 拉起同目录下的 zime-server.exe（CREATE_NO_WINDOW，不弹黑框）。
fn spawn_server() {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW};
    use windows::Win32::System::Threading::{
        CreateProcessW, CREATE_NO_WINDOW, NORMAL_PRIORITY_CLASS, PROCESS_INFORMATION, STARTUPINFOW,
    };
    unsafe {
        let addr = spawn_server as *const () as *const c_void;
        let mut hm = windows::Win32::Foundation::HMODULE::default();
        if GetModuleHandleExW(
            windows::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                | windows::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(addr as *const u16),
            &mut hm,
        )
        .is_err()
        {
            return;
        }
        let mut buf = [0u16; 512];
        let n = GetModuleFileNameW(Some(hm), &mut buf) as usize;
        if n == 0 {
            return;
        }
        let mut exe = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        exe.set_file_name("zime-server.exe");
        if !exe.is_file() {
            log("  spawn_server: zime-server.exe not found");
            return;
        }
        // 注意：lpApplicationName 不能带引号（带引号会报 0x8007007B 非法文件名）；
        // 命令行（lpCommandLine）才按惯例整体加引号。
        let app: Vec<u16> = exe
            .display()
            .to_string()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut cmd: Vec<u16> = format!("\"{}\"", exe.display())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessW(
            PCWSTR(app.as_ptr()),
            Some(windows::core::PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW | NORMAL_PRIORITY_CLASS,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        );
        match r {
            Ok(()) => {
                log(&format!("  spawn_server: started pid={}", pi.dwProcessId));
                let _ = windows::Win32::Foundation::CloseHandle(pi.hProcess);
                let _ = windows::Win32::Foundation::CloseHandle(pi.hThread);
            }
            Err(e) => log(&format!("  spawn_server FAIL 0x{:08X}", e.code().0 as u32)),
        }
    }
}

/// 服务不可达时的冷却截止时刻（GetTickCount64 毫秒）：连续失败后短时间内不再等待/拉起，
/// 避免服务异常时每次按键、获焦、切换输入法都阻塞 1.5 秒（严重卡顿）。
static DOWN_UNTIL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 上次拉起服务的时间（毫秒）：限制拉起频率，避免每次失败都创建一个新进程。
static LAST_SPAWN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 上次记录不可达错误码的时间（毫秒）：日志限频。
static LAST_ERR_LOG_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn tick_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// 限频拉起服务（2 秒内最多一次）。
fn spawn_throttled() -> bool {
    let now = tick_ms();
    let last = LAST_SPAWN_MS.load(std::sync::atomic::Ordering::Relaxed);
    if now.saturating_sub(last) < 2000 {
        return false;
    }
    LAST_SPAWN_MS.store(now, std::sync::atomic::Ordering::Relaxed);
    spawn_server();
    true
}

/// 记录不可达原因（错误码）到探针日志（1.5 秒最多一条），便于现场诊断。
fn log_unreachable(code: i32, spawned: bool) {
    let now = tick_ms();
    let last = LAST_ERR_LOG_MS.load(std::sync::atomic::Ordering::Relaxed);
    if now.saturating_sub(last) >= 1500 {
        LAST_ERR_LOG_MS.store(now, std::sync::atomic::Ordering::Relaxed);
        log(&format!(
            "  server unreachable err={} spawned={}",
            code, spawned as u8
        ));
    }
}

/// 发一条请求给服务：优先复用线程局部长连接；连接断了则重连；服务不在则拉起后等待。
/// 失败后进入短暂冷却（DOWN_UNTIL_MS），冷却期内的后续请求立即失败返回，不再阻塞调用线程。
fn server_request(line: &str) -> Option<String> {
    use std::sync::atomic::Ordering;
    // 1) 已有连接直接发
    let existing = CONN.with(|cell| {
        let mut cg = cell.borrow_mut();
        if let Some(c) = cg.as_mut() {
            if let Some(resp) = c.request(line) {
                DOWN_UNTIL_MS.store(0, Ordering::Relaxed);
                return Some(resp);
            }
            // 服务重启/连接断开/读超时：丢掉旧连接，走重建流程
            *cg = None;
            log("  server connection reset");
        }
        None
    });
    if existing.is_some() {
        return existing;
    }
    // 失败冷却期内直接放弃：服务异常时避免每次请求都阻塞（最多 1.5 秒后重新尝试）
    if tick_ms() < DOWN_UNTIL_MS.load(Ordering::Relaxed) {
        return None;
    }
    // 2) 重建连接；失败则拉起服务再等它起来（最多约 1.5s）
    let mut spawned = false;
    let mut waited_ms = 0u32;
    #[allow(unused_assignments)]
    let mut last_err = 0i32;
    loop {
        match Conn::open() {
            Ok(mut c) => {
                if let Some(resp) = c.request(line) {
                    CONN.with(|cell| *cell.borrow_mut() = Some(c));
                    DOWN_UNTIL_MS.store(0, Ordering::Relaxed);
                    return Some(resp);
                }
                last_err = -2;
            }
            Err(231) => {
                // ERROR_PIPE_BUSY：连接槽暂时占满，只等待，不重复拉起服务
                waited_ms += 10;
                if waited_ms > 1000 {
                    log("  server pipe busy");
                    DOWN_UNTIL_MS.store(tick_ms() + 1000, Ordering::Relaxed);
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
            Err(code) => {
                last_err = code;
                if !spawned && spawn_throttled() {
                    spawned = true;
                }
            }
        }
        // 拉起后 4ms 粒度轮询管道就绪（原 20ms：服务 ≈100ms 起来，平均白等 10ms）
        waited_ms += 4;
        if waited_ms > 1500 {
            DOWN_UNTIL_MS.store(tick_ms() + 1500, Ordering::Relaxed);
            log_unreachable(last_err, spawned);
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
}

/// 问服务当前是否处于英文输入模式（Shift 单击 / 状态栏 / 设置界面都能改，以服务端为准）。
fn server_ascii_mode() -> bool {
    match server_request("STATUS\n") {
        Some(r) => r.split_whitespace().any(|t| t == "ascii=1"),
        None => false,
    }
}

/// 解析 `LIST <n> <hex...>` 响应为候选文本列表。
fn parse_list(resp: &str) -> Option<Vec<String>> {
    let rest = resp.trim_end().strip_prefix("LIST ")?;
    let mut it = rest.split_whitespace();
    let n: usize = it.next()?.parse().ok()?;
    let mut out = Vec::with_capacity(n);
    for tok in it.take(n) {
        out.push(hex_decode(tok)?);
    }
    Some(out)
}

/// 服务端 COMMIT 的响应：
/// - Commit(text, rest)：文本上屏（rest 非空时部分提交，剩余拼写继续组合）
/// - Enter(code)：v 键符号面板选了分类，不上屏，把当前组合拼写切到 code（如 vfh）继续出候选
enum Trans {
    Commit(String, Option<String>),
    Enter(String),
}

impl Trans {
    /// 只要上屏文本（供「先提交当前候选再跟标点」这类旧逻辑使用；Enter 时没有文本）
    fn into_text(self) -> String {
        match self {
            Trans::Commit(t, _) => t,
            Trans::Enter(_) => String::new(),
        }
    }
}

/// 问服务要上屏结果：COMMIT <hex拼写> [序号] → `TEXT <hex>[ REM <hex>]` 或 `ENTER <hex代码>`。
/// 返回（上屏文本, 剩余拼写）；部分提交（telangpu 选「特」）时剩余拼写为 Some("langpu")。
fn server_translate(spelling: &str, index: usize) -> Option<Trans> {
    let resp = server_request(&format!("COMMIT {} {}\n", hex_encode(spelling), index))?;
    if let Some(rest) = resp.trim().strip_prefix("ENTER ") {
        return Some(Trans::Enter(hex_decode(rest.trim())?));
    }
    let line = resp.strip_prefix("TEXT ")?.trim();
    let mut parts = line.split_whitespace();
    let text = hex_decode(parts.next()?)?;
    let rest = match parts.next() {
        Some("REM") => parts.next().and_then(hex_decode),
        _ => None,
    };
    Some(Trans::Commit(text, rest))
}

/// 让服务计算候选并弹出候选窗（位置为预编辑串左下角的屏幕坐标），返回候选列表。
/// 让服务算候选并把候选窗弹到预编辑串下方。
fn push_candidates(spelling: &str, x: i32, y: i32, cx: Option<i32>, pred: &[(String, String)], ctx_tail: &str, scene: &[String]) -> Option<Vec<String>> {
    let sink = ensure_sink_window();
    // 第 5 个参数是预编辑串水平中心（单行形态对齐首选项用）；量不到时省略，服务端回落旧行为
    let mut cmd = match cx {
        Some(c) => format!("CAND {} {} {} {} {}\n", hex_encode(spelling), x, y, sink, c),
        None => format!("CAND {} {} {} {}\n", hex_encode(spelling), x, y, sink),
    };
    cmd.pop(); // 去掉换行，追加拼音串光标与上下文预测词/前文
    let cur = with_host(|h| h.cursor.min(h.spelling.len()));
    cmd.push_str(&format!(" U {}", cur));
    if !pred.is_empty() {
        cmd.push_str(" P");
        for (w, py) in pred {
            cmd.push(' ');
            cmd.push_str(&hex_encode(w));
            cmd.push(' ');
            cmd.push_str(&hex_encode(py));
        }
    }
    if !ctx_tail.is_empty() {
        cmd.push_str(" C ");
        cmd.push_str(&hex_encode(ctx_tail));
    }
    if !scene.is_empty() {
        cmd.push_str(" S");
        for w in scene {
            cmd.push(' ');
            cmd.push_str(&hex_encode(w));
        }
    }
    cmd.push('\n');
    let resp = server_request(&cmd)?;
    parse_list(&resp)
}

fn zime_local_dir() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Zime")
}

/// 按应用场景记录用户上屏词：`%LOCALAPPDATA%\Zime\scene_freq.tsv`（exe\t拼写\t词）。
fn scene_record_commit(spelling: &str, word: &str) {
    if spelling.is_empty() || word.is_empty() { return; }
    if !word.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) || word.chars().count() < 2 { return; }
    if is_sensitive_focus() { return; }
    let exe = foreground_process_name();
    if exe.is_empty() { return; }
    let path = zime_local_dir().join("scene_freq.tsv");
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
    let cur = std::fs::read_to_string(&path).unwrap_or_default();
    let line = format!("{}\t{}\t{}\n", exe, spelling, word);
    if cur.len() > 512 * 1024 { return; }
    if !cur.lines().any(|l| l == line.trim_end()) {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            use std::io::Write;
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// 当前应用、当前拼写对应的最近上屏词（最多 2 条，供服务端按场景前置候选）。
fn scene_words_for(spelling: &str) -> Vec<String> {
    if spelling.is_empty() { return Vec::new(); }
    let exe = foreground_process_name();
    if exe.is_empty() || is_sensitive_focus() { return Vec::new(); }
    let cur = std::fs::read_to_string(zime_local_dir().join("scene_freq.tsv")).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for l in cur.lines().rev() {
        let mut it = l.split('\t');
        let (Some(e), Some(sp), Some(w)) = (it.next(), it.next(), it.next()) else { continue; };
        if e == exe && sp == spelling && !out.iter().any(|x| x == w) {
            out.push(w.to_string());
            if out.len() >= 2 { break; }
        }
    }
    out
}

/// 独立开关：config.ini 的 `predict=1/true/on/yes` 开启（默认关）。
fn config_bool(key: &str, default: bool) -> bool {
    let p = zime_local_dir().join("config.ini");
    let Ok(raw) = std::fs::read_to_string(p) else {
        return default;
    };
    let needle = format!("{key}=");
    for l in raw.lines() {
        if let Some(v) = l.strip_prefix(&needle) {
            let v = v.trim().to_ascii_lowercase();
            return matches!(v.as_str(), "1" | "true" | "on" | "yes");
        }
    }
    default
}

fn predict_enabled() -> bool {
    config_bool("predict", false)
}

fn rollback_enabled() -> bool {
    config_bool("undo_backspace", true)
}

fn foreground_process_name() -> String {
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return String::new();
        }
        let pid = GetWindowThreadProcessId(fg, None);
        if pid == 0 {
            return String::new();
        }
        let h = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => h,
            Err(_) => return String::new(),
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if ok {
            return String::from_utf16_lossy(&buf[..len as usize])
                .rsplit('\\')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
        }
        String::new()
    }
}

/// 用 UI Automation 查询当前焦点元素是否密码框（覆盖 Chrome/Office 等非 Win32 ES_PASSWORD 控件）。
/// 返回 None 表示 UIA 不可用/查询失败，调用方需回退到保守的窗口级跳过。
fn uia_focused_is_password() -> Option<bool> {
    unsafe {
        use windows::Win32::System::Com::CLSCTX_INPROC_SERVER;
        use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let el = uia.GetFocusedElement().ok()?;
        el.CurrentIsPassword().ok().map(|b| b.as_bool())
    }
}

/// 敏感窗口禁用：UIA 判定为密码框；UIA 不可用时浏览器整窗保守跳过；另查 Win32 ES_PASSWORD 样式。
fn is_sensitive_focus() -> bool {
    // 浏览器：UIA 默认拿不到渲染器内的密码框（默认辅助功能关闭，焦点元素只是 Pane），
    // 无法可靠区分普通框与密码框，MVP 仍然整窗跳过；UIA IsPassword 用于 Office/Win32 等宿主。
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
        let fg = GetForegroundWindow();
        if !fg.is_invalid() {
            let mut buf = [0u16; 128];
            let n = GetClassNameW(fg, &mut buf);
            if n > 0 {
                let cls = String::from_utf16_lossy(&buf[..n as usize]);
                if cls.contains("Chrome_WidgetWin") || cls.contains("Mozilla") {
                    return true;
                }
            }
        }
    }
    let exe = foreground_process_name();
    if matches!(
        exe.as_str(),
        "chrome.exe" | "msedge.exe" | "firefox.exe" | "iexplore.exe" | "brave.exe"
            | "opera.exe" | "360se.exe" | "360chrome.exe" | "qqbrowser.exe"
            | "sogouexplorer.exe" | "ucbrowser.exe"
    ) {
        return true;
    }
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetGUIThreadInfo, GetWindowLongPtrW, GetWindowThreadProcessId,
            GUITHREADINFO, GWL_STYLE,
        };
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return true;
        }
        let mut gti = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let tid = GetWindowThreadProcessId(fg, None);
        if tid != 0 && GetGUIThreadInfo(tid, &mut gti).is_ok() && !gti.hwndFocus.is_invalid() {
            let style = GetWindowLongPtrW(gti.hwndFocus, GWL_STYLE) as u64;
            if style & 0x20 != 0 {
                return true;
            }
        }
        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u64;
        if style & 0x20 != 0 {
            return true;
        }
    }
    matches!(uia_focused_is_password(), Some(true))
}

fn pred_table() -> Option<Rc<HashMap<String, Vec<(String, String)>>>> {
    PRED_TABLE.with(|cell| {
        if cell.borrow().is_none() {
            let p = zime_local_dir().join("predict.tsv");
            let mut map = HashMap::new();
            if let Ok(raw) = std::fs::read_to_string(p) {
                for line in raw.lines() {
                    let cols: Vec<&str> = line.split('\t').collect();
                    if cols.len() < 2 || cols[0].is_empty() {
                        continue;
                    }
                    let mut items: Vec<(String, String)> = Vec::new();
                    for c in &cols[1..] {
                        if let Some((w, py)) = c.split_once(':') {
                            if !w.is_empty() && !py.is_empty() {
                                items.push((w.to_string(), py.to_string()));
                            }
                        }
                    }
                    if !items.is_empty() {
                        map.insert(cols[0].to_string(), items);
                    }
                }
            }
            *cell.borrow_mut() = Some(Rc::new(map));
        }
        cell.borrow().clone()
    })
}

/// 输入拼音串时：按光标前文（排除当前预编辑串）查高置信 next-word 表，
/// 返回 1~3 个预测下一词；服务端把这些词在候选列表中提到的项排到前面。
fn context_predictions(context: &ITfContext, ec: u32) -> (Vec<(String, String)>, String) {
    if !predict_enabled() || is_sensitive_focus() {
        return (Vec::new(), String::new());
    }
    // 此刻选区/前文尾部可能仍是上一键的预编辑拼音（本键 SetText 之前读取），
    // 统一把尾部 ASCII 拼音字母与标点空白去掉，剩下才是已上屏的前文。
    let raw = text_before_caret(context, ec, 160);
    let trimmed = raw.trim_end_matches(|c: char| {
        c.is_ascii_alphabetic()
            || c == '\''
            || c.is_whitespace()
            || "，。！？；：、,.!?;:".contains(c)
    });
    if trimmed.is_empty() {
        return (Vec::new(), String::new());
    }
    // 上下文感知重排/缓存复用前文尾部（最多 160 个字符，引擎同样截断到 160）
    let tail: String = trimmed.chars().rev().take(160).collect::<Vec<_>>().into_iter().rev().collect();
    let Some(table) = pred_table() else { return (Vec::new(), tail); };
    if table.is_empty() {
        return (Vec::new(), tail);
    }
    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    let start_i = chars.len().saturating_sub(12);
    for idx in start_i..chars.len() {
        let suffix = &trimmed[chars[idx].0..];
        if let Some(v) = table.get(suffix) {
            return (v.clone(), tail);
        }
    }
    (Vec::new(), tail)
}

/// 收起候选窗。
fn hide_candidates() {
    let _ = server_request("HIDE\n");
}

/// 翻页：`-`/PageUp 上一页，`=`/PageDown 下一页（引擎会话在服务端翻页并回传新候选）。
fn flip_candidates(forward: bool) {
    let dir = if forward { "1" } else { "-1" };
    match server_request(&format!("FLIP {}\n", dir)) {
        Some(resp) => {
            log(&format!("  flip {} -> {}", dir, resp.trim()));
            // 翻页后候选列表变了：同步更新上屏缓存，数字键选词无需再问服务
            if let Some(list) = parse_list(&resp) {
                with_host(|host| {
                    host.cached_spelling = host.spelling.clone();
                    host.cached_cands = list;
                    host.sel = 0;
                });
            }
        }
        None => log(&format!("  flip {}: server unreachable", dir)),
    }
}

/// 通知服务端候选窗同步选中项（只改高亮，不重排）。
fn sync_selection(idx: usize) {
    let _ = server_request(&format!("SEL {}\n", idx));
}

/// 在当前页候选间移动选中项：`step = ±1`，两端循环（Shift+Tab/Tab）。
fn move_selection(step: i32) {
    let (idx, len) = with_host(|host| {
        let len = if host.cached_spelling == host.spelling {
            host.cached_cands.len()
        } else {
            0
        };
        if len == 0 {
            host.sel = 0;
            return (0usize, 0usize);
        }
        let cur = host.sel.min(len - 1) as i32;
        let next = (cur + step).rem_euclid(len as i32) as usize;
        host.sel = next;
        (next, len)
    });
    if len > 0 {
        log(&format!("  select {} / {}", idx + 1, len));
        sync_selection(idx);
    }
}

thread_local! {
    /// 本线程最近一次拿到的有效光标坐标（屏幕坐标）。
    /// 某些宿主在已有组合串的第二次更新里会让 GetTextExt 返回全 0；
    /// 这时宁可复用上一次的位置，也不能把候选窗甩到屏幕左上角 (0,0)。
    static LAST_CARET: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
}

/// 坐标是否落在虚拟屏幕附近（排除 (0,0) 与明显越界的垃圾值）。
fn valid_point(x: i32, y: i32) -> bool {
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

/// 取已折叠 caret 的屏幕坐标（优先问 TSF 视图，失败退回系统插入符）。
fn caret_point_of(
    context: &ITfContext,
    ec: u32,
    caret: &windows::Win32::UI::TextServices::ITfRange,
) -> (i32, i32) {
    use windows::Win32::Foundation::RECT;
    if let Ok(view) = unsafe { context.GetActiveView() } {
        let mut rc = RECT::default();
        let mut clipped = BOOL(0);
        let hr = unsafe { view.GetTextExt(ec, caret, &mut rc, &mut clipped) };
        if hr.is_ok() && valid_point(rc.left, rc.bottom) {
            return (rc.left, rc.bottom);
        }
        log(&format!(
            "  GetTextExt(caret) invalid hr=0x{:08X} rc=({},{},{},{})",
            hr.as_ref().err().map(|e| e.code().0 as u32).unwrap_or(0),
            rc.left, rc.top, rc.right, rc.bottom
        ));
    }
    caret_fallback()
}

/// 视图取不到位置时的退路：先问前台窗口所在线程的 GUI 插入符（跨线程有效），
/// 再退回线程内 `GetCaretPos`（只对本线程消息队列有效，跨线程基本拿不到值）。
fn caret_fallback() -> (i32, i32) {
    use windows::Win32::Foundation::POINT;
    unsafe {
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCaretPos, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
            GUITHREADINFO,
        };
        let fg = GetForegroundWindow();
        if !fg.is_invalid() {
            let tid = GetWindowThreadProcessId(fg, None);
            if tid != 0 {
                let mut gti = GUITHREADINFO {
                    cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                if GetGUIThreadInfo(tid, &mut gti).is_ok()
                    && !gti.hwndCaret.is_invalid()
                    && (gti.rcCaret.left != 0
                        || gti.rcCaret.top != 0
                        || gti.rcCaret.right != 0
                        || gti.rcCaret.bottom != 0)
                {
                    // rcCaret 是相对 hwndCaret 的客户区坐标
                    let mut pt = POINT { x: gti.rcCaret.left, y: gti.rcCaret.bottom };
                    let _ = ClientToScreen(gti.hwndCaret, &mut pt);
                    if valid_point(pt.x, pt.y) {
                        return (pt.x, pt.y);
                    }
                }
            }
        }
        let mut pt = POINT::default();
        let _ = GetCaretPos(&mut pt);
        let focus = windows::Win32::UI::Input::KeyboardAndMouse::GetFocus();
        if !focus.is_invalid() {
            let _ = ClientToScreen(focus, &mut pt);
        }
        (pt.x, pt.y)
    }
}

/// 把已折叠的 caret 设为当前选区（接管所有权）。
fn set_selection_at(
    context: &ITfContext,
    ec: u32,
    caret: windows::Win32::UI::TextServices::ITfRange,
) {
    let mut sel = [TF_SELECTION {
        range: ManuallyDrop::new(Some(caret)),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_END,
            fInterimChar: BOOL(0),
        },
    }];
    let hr = unsafe { context.SetSelection(ec, &sel) };
    unsafe { ManuallyDrop::drop(&mut sel[0].range) };
    if let Err(e) = hr {
        log(&format!("  SetSelection FAIL 0x{:08X}", e.code().0 as u32));
    }
}

/// 合并版「移光标到串尾 + 取候选窗坐标」：旧实现 set_caret_end 与 caret_point 各做一次
/// range.Clone + Collapse（实测两者合计 0.8ms，占整个编辑会话一半以上）；
/// 现在只克隆+折叠一次，先量位置（GetTextExt）再拿去 SetSelection。
/// 返回 `(x, y, cx)`：`(x, y)` 为预编辑串右下角（候选窗锚点），`cx` 为预编辑串水平中心
/// （单行紧凑形态下让首选项词条中心对齐到它正下方；量不到时为 None）。
fn place_caret_end(
    context: &ITfContext,
    ec: u32,
    range: &windows::Win32::UI::TextServices::ITfRange,
    cursor_units: Option<usize>,
) -> (i32, i32, Option<i32>) {
    // 先量「整段 range」的外接矩形：组合串是单行文本，末尾光标就在 (right, bottom)。
    // 关键修复：已有组合串时，折叠后的空 range 在部分宿主（记事本 TSF）里 GetTextExt
    // 会返回全 0，旧逻辑退回 getcaretpos 又因跨线程拿不到值落到 (0,0) → 候选窗贴到屏幕左上角。
    let mut pt: Option<(i32, i32)> = None;
    let mut cx: Option<i32> = None;
    let view = unsafe { context.GetActiveView() }.ok();
    if let Some(view) = &view {
        let mut rc = windows::Win32::Foundation::RECT::default();
        let mut clipped = BOOL(0);
        if unsafe { view.GetTextExt(ec, range, &mut rc, &mut clipped) }.is_ok()
            && valid_point(rc.right, rc.bottom)
        {
            pt = Some((rc.right, rc.bottom));
            if rc.left < rc.right {
                cx = Some(rc.left + (rc.right - rc.left) / 2);
            }
        }
    }
    let caret = match unsafe { range.Clone() } {
        Ok(c) => c,
        Err(e) => {
            log(&format!("  range.Clone FAIL 0x{:08X}", e.code().0 as u32));
            let p = caret_fallback();
            let p = if valid_point(p.0, p.1) {
                LAST_CARET.with(|c| c.set(Some(p)));
                p
            } else {
                LAST_CARET.with(|c| c.get()).unwrap_or(p)
            };
            return (p.0, p.1, None);
        }
    };
    match cursor_units {
        Some(u) => {
            let _ = unsafe { caret.Collapse(ec, TF_ANCHOR_START) };
            let mut shifted = 0i32;
            let _ = unsafe { caret.ShiftEnd(ec, u as i32, &mut shifted, ptr::null()) };
        }
        None => {
            let _ = unsafe { caret.Collapse(ec, TF_ANCHOR_END) };
        }
    }
    let p = match pt {
        Some(p) => p,
        None => caret_point_of(context, ec, &caret),
    };
    set_selection_at(context, ec, caret);
    let p = if valid_point(p.0, p.1) {
        LAST_CARET.with(|c| c.set(Some(p)));
        p
    } else {
        match LAST_CARET.with(|c| c.get()) {
            Some(last) => {
                log(&format!(
                    "  caret point invalid ({},{}), reuse last ({},{})",
                    p.0, p.1, last.0, last.1
                ));
                last
            }
            None => p,
        }
    };
    // 首键新组合时宿主还没排版出新串：整段 range 的 GetTextExt 量不到外接矩形
    // （cx=None、pt=None，退回 caret_point_of）。此刻「串尾插入点」已有效，用串首
    // 插入点与串尾点的水平中点补出预编辑串中心，保证首键也能让候选窗首选项居中。
    if cx.is_none() && valid_point(p.0, p.1) {
        if let Some(view) = &view {
            if let Ok(start) = unsafe { range.Clone() } {
                if unsafe { start.Collapse(ec, TF_ANCHOR_START) }.is_ok() {
                    let mut rc = windows::Win32::Foundation::RECT::default();
                    let mut clipped = BOOL(0);
                    if unsafe { view.GetTextExt(ec, &start, &mut rc, &mut clipped) }.is_ok()
                        && valid_point(rc.left, rc.bottom)
                        && rc.left <= p.0
                    {
                        cx = Some((rc.left + p.0) / 2);
                    }
                }
            }
        }
    }
    (p.0, p.1, cx)
}

macro_rules! step {
    ($expr:expr, $label:expr) => {
        match $expr {
            Ok(v) => v,
            Err(err) => {
                log(&format!("  [{}] FAIL 0x{:08X}", $label, err.code().0 as u32));
                return Err(err);
            }
        }
    };
}

/// 可回退上屏文本：2~12 个汉字（用户名/品牌/普通词），不处理标点、英文、长句。
fn rollback_text_eligible(text: &str) -> bool {
    let n = text.chars().count();
    (2..=12).contains(&n) && text.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// 可回退上屏必须有原拼音串（纯 ASCII 字母/撇号，1~32）。
fn rollback_spelling_eligible(spelling: &str) -> bool {
    let n = spelling.len();
    (1..=32).contains(&n)
        && spelling.bytes().all(|b| b.is_ascii_lowercase() || b == 0x27)
}

/// 取当前上下文里仍在 5 秒内的回退记录（上下文必须相同）。
fn valid_rollback_record(context: &ITfContext) -> Option<LastCommit> {
    with_host(|host| {
        let rec = host.last_commit.as_ref()?;
        if rec.at.elapsed() > std::time::Duration::from_secs(5)
            || rec.context.as_raw() != context.as_raw()
        {
            return None;
        }
        Some(rec.clone())
    })
}

/// 该键是否要由本 TIP 处理（OnTestKeyDown 与 OnKeyDown 用同一判据）。
/// 注意：OnTestKeyDown 返回 FALSE 时 TSF 不会调 OnKeyDown。
fn wants_key(vk: u32) -> bool {
    // 修饰键本身（Shift/Ctrl/Alt/Win 及左右变体）永不接管，一律放行给系统：
    // 组合中按住 Shift 时它的 keydown 若进 OnKeyDown，会落进兜底分支把拼写原样上屏
    // （Shift+大写字母、Shift+Tab 回选都会被破坏）。修饰状态由 GetKeyState 读，不依赖接管。
    if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return false;
    }
    let ctrl_down = unsafe { GetKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000 != 0;
    let alt_down = unsafe { GetKeyState(VK_MENU.0 as i32) } as u16 & 0x8000 != 0;
    if ctrl_down || alt_down {
        return false;
    }
    let shift_down = unsafe { GetKeyState(0x10) } as u16 & 0x8000 != 0;
    let caps_on = unsafe { GetKeyState(0x14) } as i16 & 1 != 0;
    let composing = with_host(|host| !host.spelling.is_empty());
    if (0x41..=0x5A).contains(&vk) {
        // 组合中一律由输入法接管（按住 Shift/CapsLock 时在 OnKeyDown 里先上屏组合词再放行大写字母）
        if composing {
            return true;
        }
        // 空拼写：按住 Shift 或 CapsLock 开启 → 交还宿主输出大写字母（宿主原生处理 Shift+字母）
        if shift_down || caps_on {
            return false;
        }
        // 英文输入模式（Shift 单击切换）→ 字母直通宿主
        if server_ascii_mode() {
            return false;
        }
        return true;
    }
    // 上屏后立刻按 Backspace：如有 5 秒内的词/短语上屏记录，接管做回退重开；
    // 校验失败会放行（OnKeyDown 返回 FALSE），保持普通删除。
    if !composing && vk == VK_BACK.0 as u32 && rollback_enabled() {
        if with_host(|host| {
            host.last_commit
                .as_ref()
                .map(|r| r.at.elapsed() <= std::time::Duration::from_secs(5))
                .unwrap_or(false)
        }) {
            return true;
        }
    }
    // 标点键：拼写为空时也要接管（交给引擎输出中文/全角标点），不能只放行英文符号
    if punct_vk(vk) {
        return true;
    }
    composing
}

/// 是否为需要走引擎标点映射的标点键（主键盘 OEM 标点 + 小键盘运算符）。
fn punct_vk(vk: u32) -> bool {
    // 主键盘数字键：只在按住 Shift 时接管（Shift+1..8 → ! @ # $ % ^ & *，Shift+9/0 → ( )），
    // 裸数字留给宿主或组合内数字选词。之前只特判了 Shift+9 / Shift+0，导致 ! ^ $ 等被放行成半角。
    if (0x30..=0x39).contains(&vk) {
        let shift = unsafe { GetKeyState(0x10) } as u16 & 0x8000 != 0;
        return shift;
    }
    matches!(
        vk,
        0xBA | 0xBB | 0xBC | 0xBD | 0xBE | 0xBF | 0xC0 | 0xDB | 0xDC | 0xDD | 0xDE | 0x6A | 0x6B
            | 0x6D | 0x6E | 0x6F
    )
}

/// 标点键 + Shift 状态 → ASCII 码（US 布局；引擎标点的 keysym 就是字符码）。
fn punct_keysym(vk: u32) -> Option<i32> {
    let shift = unsafe { GetKeyState(0x10) } as u16 & 0x8000 != 0;
    let (lo, hi) = match vk {
        0x31 => ('1', '!'),
        0x32 => ('2', '@'),
        0x33 => ('3', '#'),
        0x34 => ('4', '$'),
        0x35 => ('5', '%'),
        0x36 => ('6', '^'),
        0x37 => ('7', '&'),
        0x38 => ('8', '*'),
        0x39 => ('9', '('),
        0x30 => ('0', ')'),
        0xBA => (';', ':'),
        0xBB => ('=', '+'),
        0xBC => (',', '<'),
        0xBD => ('-', '_'),
        0xBE => ('.', '>'),
        0xBF => ('/', '?'),
        0xC0 => ('`', '~'),
        0xDB => ('[', '{'),
        0xDC => ('\\', '|'),
        0xDD => (']', '}'),
        0xDE => ('\'', '"'),
        0x6A => ('*', '*'),
        0x6B => ('+', '+'),
        0x6D => ('-', '-'),
        0x6E => ('.', '.'),
        0x6F => ('/', '/'),
        _ => return None,
    };
    Some(if shift { hi } else { lo } as i32)
}

// ---------------------------------------------------------------------------
// 编辑会话：唯一合法写入通道
// ---------------------------------------------------------------------------

thread_local! {
    /// 最近一次编辑会话是否真正成功（TF_ES_SYNC 的 RequestEditSession 不一定把会话里的
    /// 失败透传出来：失败时它也可能返回 S_OK，这里单独记一份给语音通道 ACK 用）。
    static EDIT_OK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// 最近一次 DoEditSession 是否真的被调用过（区分「会话没执行」与「执行了但失败」）。
    static EDIT_RAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[implement(ITfEditSession)]
struct EditSession {
    action: Action,
}

impl ITfEditSession_Impl for EditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        EDIT_RAN.with(|c| c.set(true));
        let r = do_edit(&self.action, ec);
        EDIT_OK.with(|c| c.set(r.is_ok()));
        r
    }
}

/// 把光标移到预编辑串末尾（在编辑会话里直接改选区）。
/// 不做这一步，记事本里光标会停在预编辑串开头，新字母看起来在从右往左长。
fn set_caret_end(context: &ITfContext, ec: u32, range: &windows::Win32::UI::TextServices::ITfRange) {
    // 先克隆再折叠：直接折叠 GetRange() 拿到的 range 会把组合区间本身压成空区间，
    // 导致提交后宿主里的光标落点错乱（新预编辑插到文首）。
    let caret = match unsafe { range.Clone() } {
        Ok(c) => c,
        Err(e) => {
            log(&format!("  range.Clone FAIL 0x{:08X}", e.code().0 as u32));
            return;
        }
    };
    let _ = unsafe { caret.Collapse(ec, TF_ANCHOR_END) };
    set_selection_at(context, ec, caret);
}

/// 组合被宿主提前终止、原始拼音残留在文档光标前时（orphan），在编辑会话里把这段残留拼音
/// 替换成 `text`。仅当光标前恰好是记下的那段拼音时才替换（避免误伤用户已改动的文本；
/// 校验不通过返回 None，由调用方退回普通插入）。成功返回覆盖新文本的 range。
fn replace_orphan_with(
    orphan: &str,
    context: &ITfContext,
    ec: u32,
    text: &str,
) -> Option<ITfRange> {
    let units = orphan.encode_utf16().count();
    if units == 0 {
        return None;
    }
    let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
    let mut fetched = 0u32;
    if unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched) }.is_err()
        || fetched == 0
    {
        return None;
    }
    let range = match &*sel[0].range {
        Some(r) => r.clone(),
        None => {
            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
            return None;
        }
    };
    unsafe { ManuallyDrop::drop(&mut sel[0].range) };
    // 折叠到光标处，再把起点左移残留拼音长度：覆盖的就是光标前那段原样拼音
    if unsafe { range.Collapse(ec, TF_ANCHOR_END) }.is_err() {
        return None;
    }
    let mut shifted = 0i32;
    if unsafe { range.ShiftStart(ec, -(units as i32), &mut shifted, ptr::null()) }.is_err()
        || shifted != -(units as i32)
    {
        log(&format!(
            "  orphan replace: ShiftStart got {} expect {}",
            shifted,
            -(units as i32)
        ));
        return None;
    }
    let (before, _) = read_range_text(&range, ec);
    if !before.eq_ignore_ascii_case(orphan) {
        log(&format!(
            "  orphan replace: doc text {:?} != orphan {:?}, fallback insert",
            before, orphan
        ));
        return None;
    }
    let w = wide(text);
    if let Err(e) = unsafe { range.SetText(ec, 0, &w) } {
        log(&format!(
            "  orphan replace: SetText FAIL 0x{:08X}",
            e.code().0 as u32
        ));
        return None;
    }
    set_caret_end(context, ec, &range);
    log(&format!("  orphan replace {:?} -> {:?}", before, text));
    Some(range)
}

thread_local! {
    /// 显示属性 GUID 的 TSF 分类 atom 缓存（连同分类管理器接口一起缓存）。
    /// 旧实现每次 Update 都 CoCreateInstance(CLSID_TF_CategoryMgr) + RegisterGUID，每键一次 COM 激活。
    static DISPLAY_ATOM: RefCell<Option<(ITfCategoryMgr, u32)>> = RefCell::new(None);
}

fn display_atom() -> Option<u32> {
    DISPLAY_ATOM.with(|cell| {
        let mut g = cell.borrow_mut();
        if let Some((_, a)) = g.as_ref() {
            return Some(*a);
        }
        let cat: ITfCategoryMgr =
            unsafe { CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let atom = unsafe { cat.RegisterGUID(&GUID_DISPLAY_ATTR) }.ok()?;
        *g = Some((cat, atom));
        Some(atom)
    })
}

/// 给预编辑串挂上显示属性（虚线/实线下划线）。
/// 做法：把自定义 GUID 在 TSF 分类管理器里注册成 atom，再写入 `GUID_PROP_ATTRIBUTE` 属性；
/// TSF 绘制时会回调本 TIP 的 `ITfDisplayAttributeProvider` 取具体样式。
/// 必须在 range 还没折叠前调用（Collapse 之后 range 变成空区间）。
fn apply_display_attr(context: &ITfContext, ec: u32, range: &ITfRange) {
    let Some(atom) = display_atom() else {
        log("  SetDisplayAttr FAIL (category/atom)");
        return;
    };
    let r: Result<()> = (|| {
        let prop: ITfProperty = unsafe { context.GetProperty(&GUID_PROP_ATTRIBUTE) }?;
        let mut v: VARIANT = unsafe { zeroed() };
        unsafe {
            (*v.Anonymous.Anonymous).vt = VT_I4;
            (*v.Anonymous.Anonymous).Anonymous.lVal = atom as i32;
        }
        let r = unsafe { prop.SetValue(ec, range, &v) };
        // VT_I4 不含需要释放的资源；这里显式保留内存不调用 VariantClear
        std::mem::forget(v);
        r
    })();
    match r {
        Ok(()) => log("  SetDisplayAttr ok"),
        Err(e) => log(&format!("  SetDisplayAttr FAIL 0x{:08X}", e.code().0 as u32)),
    }
}

/// 提交后清掉 range 上的显示属性，避免上屏文字残留标记。
fn clear_display_attr(context: &ITfContext, ec: u32, range: &ITfRange) {
    let r: Result<()> = (|| {
        let prop: ITfProperty = unsafe { context.GetProperty(&GUID_PROP_ATTRIBUTE) }?;
        unsafe { prop.Clear(ec, range) }
    })();
    if let Err(e) = r {
        log(&format!("  ClearDisplayAttr FAIL 0x{:08X}", e.code().0 as u32));
    }
}

// ---------------------------------------------------------------------------
// 显示属性：告诉 TSF 预编辑串怎么画
// ---------------------------------------------------------------------------

#[implement(ITfDisplayAttributeInfo)]
struct ZimeDisplayAttributeInfo;

impl ITfDisplayAttributeInfo_Impl for ZimeDisplayAttributeInfo_Impl {
    fn GetGUID(&self) -> Result<GUID> {
        Ok(GUID_DISPLAY_ATTR)
    }
    fn GetDescription(&self) -> Result<BSTR> {
        Ok(BSTR::from("Zime 预编辑"))
    }
    fn GetAttributeInfo(&self, pda: *mut TF_DISPLAYATTRIBUTE) -> Result<()> {
        log("DisplayAttributeInfo::GetAttributeInfo called");
        if prof_on() {
            log(&format!("  prof cb GetAttributeInfo at={:.2}", key_at()));
        }
        if pda.is_null() {
            return Err(E_POINTER.into());
        }
        let none = TF_DA_COLOR {
            r#type: TF_CT_NONE,
            Anonymous: TF_DA_COLOR_0 { nIndex: 0 },
        };
        let da = TF_DISPLAYATTRIBUTE {
            crText: none,
            crBk: none,
            lsStyle: TF_LS_DOT,
            fBoldLine: BOOL(0),
            crLine: none,
            bAttr: TF_ATTR_INPUT,
        };
        unsafe { *pda = da };
        Ok(())
    }
    fn SetAttributeInfo(&self, _pda: *const TF_DISPLAYATTRIBUTE) -> Result<()> {
        Ok(())
    }
    fn Reset(&self) -> Result<()> {
        Ok(())
    }
}

/// 枚举器：只有一条显示属性（下标 0），供宿主或诊断工具遍历。
#[implement(IEnumTfDisplayAttributeInfo)]
struct DisplayAttrEnum {
    index: std::cell::Cell<u32>,
}

impl IEnumTfDisplayAttributeInfo_Impl for DisplayAttrEnum_Impl {
    fn Clone(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        Ok(DisplayAttrEnum {
            index: std::cell::Cell::new(self.index.get()),
        }
        .into())
    }
    fn Next(
        &self,
        ulcount: u32,
        rginfo: *mut Option<ITfDisplayAttributeInfo>,
        pcfetched: *mut u32,
    ) -> Result<()> {
        let fetched = unsafe {
            if pcfetched.is_null() {
                return Err(E_POINTER.into());
            }
            if ulcount == 0 || self.index.get() > 0 {
                *pcfetched = 0;
                0
            } else {
                if rginfo.is_null() {
                    return Err(E_POINTER.into());
                }
                *rginfo = Some(ZimeDisplayAttributeInfo.into());
                *pcfetched = 1;
                self.index.set(1);
                1
            }
        };
        if fetched == 0 {
            // 枚举结束按 COM 惯例返回 S_FALSE
            Err(S_FALSE.into())
        } else {
            Ok(())
        }
    }
    fn Reset(&self) -> Result<()> {
        self.index.set(0);
        Ok(())
    }
    fn Skip(&self, ulcount: u32) -> Result<()> {
        if ulcount > 0 && self.index.get() == 0 {
            self.index.set(1);
            Ok(())
        } else {
            Err(S_FALSE.into())
        }
    }
}

fn do_edit(action: &Action, ec: u32) -> Result<()> {
    let (context, composition) = with_host(|host| (host.context.clone(), host.composition.clone()));
    let Some(context) = context else {
        log("  do_edit: no context");
        return Ok(());
    };
    log(&format!(
        "  do_edit ec={} action={:?} has_comp={}",
        ec,
        action,
        composition.is_some()
    ));

    match action {
        Action::ProbeCaret => {
            let right = char_after_caret(&context, ec);
            let left = text_before_caret(&context, ec, PASTE_SNAP_UNITS);
            CARET_PROBE.with(|c| {
                *c.borrow_mut() = (right, left);
            });
            Ok(())
        }
        Action::ContextProbe => {
            let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
            let mut fetched = 0u32;
            let t0 = std::time::Instant::now();
            let (sel_ok, sel_hr) = match unsafe {
                context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched)
            } {
                Ok(()) => (true, 0i64),
                Err(e) => (false, e.code().0 as i64),
            };
            let sel_ms = t0.elapsed().as_secs_f64() * 1000.0;
            if !sel_ok || fetched == 0 {
                log(&format!(
                    "  ctxprobe sel_fail ok={} fetched={} hr=0x{:08X} sel_ms={:.2}",
                    sel_ok, fetched, sel_hr as u32, sel_ms
                ));
                return Ok(());
            }
            let range = match &*sel[0].range {
                Some(r) => r.clone(),
                None => {
                    unsafe { ManuallyDrop::drop(&mut sel[0].range) };
                    log("  ctxprobe sel_range_none");
                    return Ok(());
                }
            };
            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
            let collapse_hr = match unsafe { range.Collapse(ec, TF_ANCHOR_END) } {
                Ok(()) => 0i64,
                Err(e) => e.code().0 as i64,
            };
            let mut parts = String::new();
            for (units, tag) in [(16i32, "u16"), (32, "u32"), (64, "u64")] {
                let r = match unsafe { range.Clone() } {
                    Ok(r) => r,
                    Err(_) => { parts.push_str(&format!(" {}clone_fail", tag)); continue; }
                };
                let mut shifted = 0i32;
                let t = std::time::Instant::now();
                let (shift_ok, shift_hr) = match unsafe {
                    r.ShiftStart(ec, -units, &mut shifted, ptr::null())
                } {
                    Ok(()) => (true, 0i64),
                    Err(e) => (false, e.code().0 as i64),
                };
                let mut buf = [0u16; 256];
                let mut cch = buf.len() as u32;
                let (get_ok, get_hr, n) = match unsafe { r.GetText(ec, 0, &mut buf, &mut cch) } {
                    Ok(()) => (true, 0i64, cch as usize),
                    Err(e) => (false, e.code().0 as i64, 0usize),
                };
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                parts.push_str(&format!(
                    " {}shift={}sh={} get={}gh=0x{:X} n={} ms={:.2}",
                    tag, shift_ok as u8, shifted, get_ok as u8, get_hr as u32, n, ms
                ));
                if !shift_ok || !get_ok { let _ = shift_hr; }
            }
            log(&format!(
                "  ctxprobe sel_ok=1 fetched={} collapse_hr=0x{:08X} sel_ms={:.2}{}",
                fetched, collapse_hr as u32, sel_ms, parts
            ));
            Ok(())
        }
        Action::Update => {
            let spelling = with_host(|host| host.spelling.clone());
            let (preds, ctx_tail) = context_predictions(&context, ec);
            let scene_words = scene_words_for(&spelling);
            if !preds.is_empty() {
                log(&format!("  ctxpred n={}", preds.len()));
            }
            let w = wide(&spelling);
            log(&format!("  Update len={}", w.len()));
            let prof = prof_on();
            let t_start = std::time::Instant::now();
            let t_settext: std::time::Instant;
            let t_attr: std::time::Instant;
            let t_caret: std::time::Instant;
            let t_query: std::time::Instant;

            if let Some(comp) = &composition {
                let range = step!(unsafe { comp.GetRange() }, "comp.GetRange(update)");
                step!(unsafe { range.SetText(ec, 0, &w) }, "range.SetText(update)");
                t_settext = std::time::Instant::now();
                // 先挂显示属性（此时 range 还覆盖整串），再把光标移到串尾
                apply_display_attr(&context, ec, &range);
                t_attr = std::time::Instant::now();
                // 光标移到预编辑串末尾并同时取候选窗坐标（只克隆+折叠一次）
                let cur = with_host(|h| h.cursor.min(h.spelling.len()));
                let (x, y, cx) = place_caret_end(&context, ec, &range, Some(cur));
                t_caret = std::time::Instant::now();
                show_candidates_at(&spelling, x, y, cx, &preds, &ctx_tail, &scene_words);
                t_query = std::time::Instant::now();
            } else {
                // 开始新组合：之前宿主提前终止留下的残留拼音不再作为待替换目标
                with_host(|host| host.orphan_spelling.clear());
                // 从当前选区克隆一个 range，开始组合。
                let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
                let mut fetched = 0u32;
                step!(
                    unsafe {
                        context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched)
                    },
                    "GetSelection"
                );
                log(&format!("  GetSelection fetched={}", fetched));
                if fetched == 0 {
                    return Ok(());
                }
                let range = match &*sel[0].range {
                    Some(r) => r.clone(),
                    None => {
                        unsafe { ManuallyDrop::drop(&mut sel[0].range) };
                        log("  GetSelection: range is None");
                        return Ok(());
                    }
                };
                unsafe { ManuallyDrop::drop(&mut sel[0].range) };

                let comp_ctx: ITfContextComposition =
                    step!(context.cast(), "cast ITfContextComposition");
                let sink = with_host(|host| host.sink.clone());
                let comp = step!(
                    unsafe {
                        match &sink {
                            Some(s) => comp_ctx.StartComposition(ec, &range, s),
                            None => comp_ctx.StartComposition(ec, &range, None),
                        }
                    },
                    "StartComposition"
                );
                let r = step!(unsafe { comp.GetRange() }, "comp.GetRange(new)");
                step!(unsafe { r.SetText(ec, 0, &w) }, "range.SetText(new)");
                t_settext = std::time::Instant::now();
                apply_display_attr(&context, ec, &r);
                t_attr = std::time::Instant::now();
                let cur = with_host(|h| h.cursor.min(h.spelling.len()));
                let (x, y, cx) = place_caret_end(&context, ec, &r, Some(cur));
                t_caret = std::time::Instant::now();
                show_candidates_at(&spelling, x, y, cx, &preds, &ctx_tail, &scene_words_for(&spelling));
                t_query = std::time::Instant::now();
                with_host(|host| host.composition = Some(comp));
            }
            log("  Update ok");
            if prof {
                log(&format!(
                    "  prof update start_at={:.2} settext={:.2} attr={:.2} caret={:.2} query={:.2} total={:.2} end_at={:.2}",
                    key_at() - (t_query - t_start).as_secs_f64() * 1000.0,
                    (t_settext - t_start).as_secs_f64() * 1000.0,
                    (t_attr - t_settext).as_secs_f64() * 1000.0,
                    (t_caret - t_attr).as_secs_f64() * 1000.0,
                    (t_query - t_caret).as_secs_f64() * 1000.0,
                    (t_query - t_start).as_secs_f64() * 1000.0,
                    key_at()
                ));
            }
            Ok(())
        }
        Action::InsertPunct { text, mid, full } => {
            // 数字/英文字母后紧跟标点：句号/冒号/逗号保持半角（不参与中文标点 / 全角映射）。
            // 标点器的数字分隔符虽是 ",.:"，但数字键由宿主直接输入，
            // 引擎看不到光标前字符，只能由探针按光标前是否为 ASCII 数字/字母补上这一步；
            // 英文字母后（含拼音串回车 / Shift 原样上屏后）紧跟句号同样输出英文 `.`；
            // 全角模式（full）下不做替换，保留全角形状。
            let mut out = text.clone();
            if !full {
                if let Some(prev) = char_before_caret(&context, ec) {
                    out = half_punct_after(prev, &out);
                }
            }
            // 自动补全的右半符号就在光标后面时（如已插入「（）」光标在中间，用户又按了「）」），
            // 不重复插入，直接把光标跳过这个右符号。
            let chars: Vec<char> = out.chars().collect();
            let skip_close = match chars.as_slice() {
                [c] if is_closing_pair(*c) => Some(*c),
                [o, c] if is_pair_of(*o, *c) => Some(*c),
                _ => None,
            };
            if let Some(close) = skip_close {
                if char_after_caret(&context, ec) == Some(close) {
                    log(&format!("  InsertPunct {:?} skip over {:?}", text, close));
                    // 光标跳过右半符号：补发一次原生右方向键，让宿主自己把光标右移一格
                    clear_pair_arm();
                    arm_arrow(0x27);
                    return Ok(());
                }
            }
            let w = wide(&out);
            let ias: ITfInsertAtSelection =
                step!(context.cast(), "cast ITfInsertAtSelection(punct)");
            let r = step!(
                unsafe { ias.InsertTextAtSelection(ec, INSERT_TEXT_AT_SELECTION_FLAGS(0), &w) },
                "InsertTextAtSelection(punct)"
            );
            // 成对符号（mid）这里只负责把光标放到插入文本末尾，居中由调用方在会话返回后
            // 补发一次原生左方向键完成（见 inject_arrow 注释）。
            set_caret_end(&context, ec, &r);
            if *mid && is_pair_str(&out) {
                // 记下「光标居中后停在这对符号中间」：中间输入完内容（选词/粘贴）自动跳到右符号右侧
                if let Some(close) = out.chars().nth(1) {
                    set_pair_arm(close, &context);
                }
            }
            log(&format!(
                "  InsertPunct {:?} mid={} full={} final={:?}",
                text, mid, full, out
            ));
            Ok(())
        }
        Action::InsertText(text) => {
            // 不建组合、直接插入（标点映射）：和语音定稿一样用 ITfInsertAtSelection 写入
            let w = wide(&text);
            let ias: ITfInsertAtSelection =
                step!(context.cast(), "cast ITfInsertAtSelection(ins)");
            let r = step!(
                unsafe { ias.InsertTextAtSelection(ec, INSERT_TEXT_AT_SELECTION_FLAGS(0), &w) },
                "InsertTextAtSelection(ins)"
            );
            set_caret_end(&context, ec, &r);
            log(&format!("  InsertText {:?}", text));
            Ok(())
        }
        Action::CommitKeep(text, rest) => {
            // 部分提交：把已选中的前缀写入文档并结束当前组合，再立刻用剩余拼写开一段新组合，
            // 候选窗切到剩余拼写对应的候选（引擎会话已在服务端同步为剩余拼写）。
            let orphan = with_host(|host| host.orphan_spelling.clone());
            let w = wide(text);
            log(&format!("  CommitKeep {:?} rest={:?}", text, rest));
            if let Some(comp) = &composition {
                let range = step!(unsafe { comp.GetRange() }, "comp.GetRange(keep)");
                step!(unsafe { range.SetText(ec, 0, &w) }, "range.SetText(keep)");
                clear_display_attr(&context, ec, &range);
                let _end_guard = mark_internal_end();
                step!(unsafe { comp.EndComposition(ec) }, "EndComposition(keep)");
                set_caret_end(&context, ec, &range);
            } else if replace_orphan_with(&orphan, &context, ec, text).is_none() {
                log("  CommitKeep: no composition!");
            }
            with_host(|host| {
                host.composition = None;
                host.spelling = rest.clone();
                host.cursor = rest.len();
                host.orphan_spelling.clear();
                host.cached_spelling.clear();
                host.cached_cands.clear();
                host.sel = 0;
                host.voice_text.clear();
                host.voice_host_prefix.clear();
                host.in_voice = false;
            });
            return do_edit(&Action::Update, ec);
        }
        Action::Commit(text) | Action::VoiceCommit(text) | Action::CommitMid(text) => {
            let is_plain_commit = matches!(action, Action::Commit(_));
            let is_mid_commit = matches!(action, Action::CommitMid(_));
            let commit_spelling = with_host(|host| host.spelling.clone());
            let commit_ctx = with_host(|host| host.context.clone());
            let rollback_ok = is_plain_commit
                && rollback_text_eligible(text)
                && rollback_spelling_eligible(&commit_spelling)
                && commit_ctx.is_some();
            let orphan = with_host(|host| host.orphan_spelling.clone());
            let w = wide(text);
            log(&format!("  Commit {:?}", text));
            let prof = prof_on();
            let t0 = std::time::Instant::now();
            // 先让服务收起候选窗并清掉引擎组合（上屏文本已由探针缓存/服务给出，无需再 COMMIT）
            hide_candidates();
            let t_hide = std::time::Instant::now();
            let mut t_set = t_hide;
            let mut t_clr = t_hide;
            let mut t_endc = t_hide;
            let mut after_range: Option<ITfRange> = None;
            if let Some(comp) = &composition {
                let range = step!(unsafe { comp.GetRange() }, "comp.GetRange(commit)");
                step!(unsafe { range.SetText(ec, 0, &w) }, "range.SetText(commit)");
                t_set = std::time::Instant::now();
                clear_display_attr(&context, ec, &range);
                t_clr = std::time::Instant::now();
                let _end_guard = mark_internal_end();
                step!(unsafe { comp.EndComposition(ec) }, "EndComposition");
                t_endc = std::time::Instant::now();
                // 提交完成后把光标放到刚上屏文本的末尾，下一轮预编辑才从正确位置开始。
                // CommitMid（组合中按成对符号）的「光标居中」由调用方补发原生左方向键完成。
                set_caret_end(&context, ec, &range);
                after_range = Some(range);
            } else {
                // 没有组合：可能是组合被宿主提前终止（原样拼音留在文档里）。
                // 优先把残留拼音替换成上屏文本；替换不了才退回在光标处插入。
                let replaced = if is_plain_commit || is_mid_commit {
                    replace_orphan_with(&orphan, &context, ec, text)
                } else {
                    None
                };
                if let Some(r) = replaced {
                    after_range = Some(r);
                } else {
                    log("  Commit: no composition! 退而用 InsertTextAtSelection 插入");
                    if !text.is_empty() {
                        let ias: ITfInsertAtSelection =
                            step!(context.cast(), "cast ITfInsertAtSelection(commit)");
                        let r = step!(
                            unsafe {
                                ias.InsertTextAtSelection(ec, INSERT_TEXT_AT_SELECTION_FLAGS(0), &w)
                            },
                            "InsertTextAtSelection(commit)"
                        );
                        set_caret_end(&context, ec, &r);
                        after_range = Some(r);
                    }
                }
            }
            with_host(|host| {
                host.composition = None;
                host.spelling.clear();
                host.orphan_spelling.clear();
                host.cached_spelling.clear();
                host.cached_cands.clear();
                host.sel = 0;
                host.voice_text.clear();
                host.voice_host_prefix.clear();
                host.in_voice = false;
                host.reopen_original = None;
                if rollback_ok {
                    if let Some(ctx) = commit_ctx.clone() {
                        host.last_commit = Some(LastCommit {
                            text: text.clone(),
                            spelling: commit_spelling.clone(),
                            at: std::time::Instant::now(),
                            context: ctx,
                        });
                    }
                } else if is_plain_commit {
                    host.last_commit = None;
                }
            });
            if is_plain_commit {
                // 成对符号中间输入完成（选词上屏/回车）：光标仍在右半闭符号前 → 自动右移一格，
                // 之后可直接继续输入，不必手动按 → 或点鼠标。
                if let Some(close) = after_range
                    .as_ref()
                    .and_then(|rg| pair_arm_holds_after(rg, ec, &context))
                {
                    clear_pair_arm();
                    log(&format!("  commit in pair: jump over {:?}", close));
                    arm_arrow(0x27);
                }
            } else if is_mid_commit {
                // 组合中按成对符号：一次上屏「候选词 + 成对符号」，居中后光标停在中间，
                // 记下这对符号，等中间输入完成（选词/粘贴）再自动跳到右符号右侧。
                if let Some(close) = pair_close_of_end(text) {
                    set_pair_arm(close, &context);
                }
            }
            if prof {
                let t1 = std::time::Instant::now();
                let ms = |a: std::time::Instant, b: std::time::Instant| (b - a).as_secs_f64() * 1000.0;
                log(&format!(
                    "  prof commit start_at={:.2} hide={:.2} settext={:.2} clear={:.2} endcomp={:.2} caret={:.2} total={:.2}",
                    key_at() - ms(t0, t1),
                    ms(t0, t_hide),
                    ms(t_hide, t_set),
                    ms(t_set, t_clr),
                    ms(t_clr, t_endc),
                    ms(t_endc, t1),
                    ms(t0, t1)
                ));
            }
            log("  Commit ok");
            Ok(())
        }
        Action::VoiceCommitWrite(text) => {
            // 两阶段提交第一阶段：清空组合文本、去掉显示属性（保留组合本身）。
            log(&format!("  VoiceCommitWrite {:?}", text));
            if let Some(comp) = &composition {
                let range = step!(unsafe { comp.GetRange() }, "comp.GetRange(vcommit)");
                clear_display_attr(&context, ec, &range);
                step!(unsafe { range.SetText(ec, 0, &[]) }, "range.SetText(vcommit clear)");
                let (rb, rl) = read_range_text(&range, ec);
                log(&format!("  VoiceCommitWrite cleared readback={:?} rlen={}", rb, rl));
            } else {
                log("  VoiceCommitWrite: no composition!");
            }
            Ok(())
        }
        Action::VoiceCommitEnd(text) => {
            // 两阶段提交第二阶段：结束组合 → 在插入点以普通文本方式真实插入定稿文本。
            // 这样写入的文本不属于任何组合，Word 不会在组合结束时把它回收掉。
            // 若宿主终止组合时已把一段前缀留在文档里，只插前缀之后的增量。
            let prefix = with_host(|host| host.voice_host_prefix.clone());
            let insert_text = if prefix.is_empty() {
                text
            } else {
                text.strip_prefix(prefix.as_str()).unwrap_or(text)
            };
            log(&format!(
                "  VoiceCommitEnd {:?} insert={:?} host_prefix={:?}",
                text, insert_text, prefix
            ));
            if let Some(comp) = &composition {
                let _end_guard = mark_internal_end();
                step!(unsafe { comp.EndComposition(ec) }, "EndComposition(vcommit)");
            }
            if insert_text.is_empty() {
                log("  VoiceCommitEnd: host 已落定全文，无需再插入");
            } else {
                let w = wide(insert_text);
                let ias: ITfInsertAtSelection =
                    step!(context.cast(), "cast ITfInsertAtSelection(vcommit)");
                let r = step!(
                    unsafe { ias.InsertTextAtSelection(ec, INSERT_TEXT_AT_SELECTION_FLAGS(0), &w) },
                    "InsertTextAtSelection(vcommit)"
                );
                set_caret_end(&context, ec, &r);
                let (rb, rl) = read_range_text(&r, ec);
                log(&format!("  VoiceCommitEnd inserted readback={:?} rlen={}", rb, rl));
            }
            with_host(|host| {
                host.composition = None;
                host.spelling.clear();
                host.cached_spelling.clear();
                host.cached_cands.clear();
                host.sel = 0;
                host.voice_text.clear();
                host.voice_host_prefix.clear();
                host.in_voice = false;
            });
            hide_candidates();
            Ok(())
        }
        Action::ReopenCommit { text, spelling } => {
            log(&format!("  ReopenCommit text_len={} spelling_len={}", text.encode_utf16().count(), spelling.len()));
            if composition.is_some() {
                log("  ReopenCommit: existing composition, abort");
                return Err(E_INVALIDARG.into());
            }
            let units = text.encode_utf16().count() as i32;
            if units == 0 {
                return Err(E_INVALIDARG.into());
            }
            let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
            let mut fetched = 0u32;
            step!(unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched) }, "reopen GetSelection");
            if fetched == 0 {
                return Err(E_INVALIDARG.into());
            }
            let range = match &*sel[0].range {
                Some(r) => r.clone(),
                None => {
                    unsafe { ManuallyDrop::drop(&mut sel[0].range) };
                    return Err(E_INVALIDARG.into());
                }
            };
            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
            if unsafe { range.Collapse(ec, TF_ANCHOR_END) }.is_err() {
                return Err(E_INVALIDARG.into());
            }
            let mut shifted = 0i32;
            if unsafe { range.ShiftStart(ec, -units, &mut shifted, ptr::null()) }.is_err() || shifted != -units {
                log(&format!("  ReopenCommit: ShiftStart got {} expect {}", shifted, -units));
                return Err(E_INVALIDARG.into());
            }
            let (before, _) = read_range_text(&range, ec);
            if before != *text {
                log(&format!("  ReopenCommit: doc text mismatch (len={})", before.encode_utf16().count()));
                return Err(E_INVALIDARG.into());
            }
            let comp_ctx: ITfContextComposition = context.cast()?;
            let sink = with_host(|host| host.sink.clone());
            let comp = unsafe {
                match &sink {
                    Some(s) => comp_ctx.StartComposition(ec, &range, s)?,
                    None => comp_ctx.StartComposition(ec, &range, None)?,
                }
            };
            let r = unsafe { comp.GetRange()? };
            let w = wide(spelling);
            unsafe { r.SetText(ec, 0, &w)? };
            apply_display_attr(&context, ec, &r);
            let (x, y, cx) = place_caret_end(&context, ec, &r, None);
            let (preds, ctx_tail) = context_predictions(&context, ec);
            let scene = scene_words_for(spelling);
            show_candidates_at(spelling, x, y, cx, &preds, &ctx_tail, &scene);
            with_host(|host| {
                host.composition = Some(comp);
                host.spelling = spelling.clone();
                host.cursor = spelling.len();
                host.sel = 0;
                host.orphan_spelling.clear();
                host.cached_spelling.clear();
                host.cached_cands.clear();
                host.voice_text.clear();
                host.voice_host_prefix.clear();
                host.in_voice = false;
                host.reopen_original = Some(text.clone());
                host.last_commit = None;
            });
            log("  ReopenCommit ok");
            Ok(())
        }
        Action::Cancel | Action::VoiceCancel => {
            log("  Cancel");
            let reopen_orig = with_host(|host| host.reopen_original.take());
            if let Some(comp) = &composition {
                if let Ok(range) = unsafe { comp.GetRange() } {
                    if let Some(orig) = &reopen_orig {
                        let _ = unsafe { range.SetText(ec, 0, &wide(orig)) };
                        set_caret_end(&context, ec, &range);
                    } else {
                        let _ = unsafe { range.SetText(ec, 0, &[]) };
                    }
                }
                let _end_guard = mark_internal_end();
                let _ = unsafe { comp.EndComposition(ec) };
            }
            with_host(|host| {
                host.composition = None;
                host.spelling.clear();
                host.orphan_spelling.clear();
                host.cached_spelling.clear();
                host.cached_cands.clear();
                host.sel = 0;
                host.voice_text.clear();
                host.voice_host_prefix.clear();
                host.in_voice = false;
                host.reopen_original = None;
            });
            hide_candidates();
            Ok(())
        }
        Action::VoiceDraft(text) => {
            // 语音草稿：稳定前缀锁死，只重写差异段（ITfRange::ShiftStart + SetText）。
            let t0 = std::time::Instant::now();
            // 宿主终止过组合（Chromium 系编辑器、按住修饰键时的 WinUI 记事本等会把草稿当普通
            // 文本留在文档里）：文档已有前缀 voice_host_prefix，本次只处理前缀之后的部分。
            let mut host_prefix = with_host(|host| host.voice_host_prefix.clone());
            if !host_prefix.is_empty() {
                match text.strip_prefix(host_prefix.as_str()) {
                    Some("") => {
                        with_host(|host| {
                            host.voice_text = text.clone();
                            host.in_voice = true;
                        });
                        log(&format!(
                            "  voice draft: 宿主已落定全文 {} 字，暂无可写尾部",
                            text.chars().count()
                        ));
                        return Ok(());
                    }
                    Some(_) => {}
                    None => {
                        log("  voice draft: 新文本不以宿主已落定文本为前缀，按全文另起组合");
                        with_host(|host| host.voice_host_prefix.clear());
                        host_prefix.clear();
                    }
                }
            }
            let rest_text = if host_prefix.is_empty() {
                text
            } else {
                text.strip_prefix(host_prefix.as_str()).unwrap_or(text)
            };
            let w = wide(rest_text);
            if let Some(comp) = &composition {
                let old_full = with_host(|host| host.voice_text.clone());
                let old = if host_prefix.is_empty() {
                    old_full
                } else {
                    old_full
                        .strip_prefix(host_prefix.as_str())
                        .unwrap_or(&old_full)
                        .to_string()
                };
                let oldw = wide(&old);
                let mut p = 0usize;
                while p < oldw.len() && p < w.len() && oldw[p] == w[p] {
                    p += 1;
                }
                // 不劈开 UTF-16 代理对（emoji 等）
                if p > 0 && (0xD800..0xDC00).contains(&oldw[p - 1]) {
                    p -= 1;
                }
                let range = step!(unsafe { comp.GetRange() }, "comp.GetRange(voice draft)");
                let mut shifted = 0i32;
                if p > 0 {
                    step!(
                        unsafe { range.ShiftStart(ec, p as i32, &mut shifted, ptr::null()) },
                        "range.ShiftStart"
                    );
                }
                let from = p.min(w.len());
                let tail = &w[from..];
                step!(unsafe { range.SetText(ec, 0, tail) }, "range.SetText(voice draft)");
                // 整串 range 重新取：挂显示属性 + 光标放串尾
                let full = step!(unsafe { comp.GetRange() }, "comp.GetRange(voice full)");
                apply_display_attr(&context, ec, &full);
                let (x, y, _) = place_caret_end(&context, ec, &full, None);
                let (readback, rlen) = read_range_text(&full, ec);
                log(&format!(
                    "  voice draft old={:?} new={:?} prefix={} tail={:?} shifted={} readback={:?} rlen={} caret=({},{}) dt={:.2}ms",
                    old,
                    rest_text,
                    p,
                    String::from_utf16_lossy(tail),
                    shifted,
                    readback,
                    rlen,
                    x,
                    y,
                    t0.elapsed().as_secs_f64() * 1000.0
                ));
                with_host(|host| {
                    host.voice_text = text.clone();
                    host.in_voice = true;
                });
                Ok(())
            } else {
                // 首次：从当前选区开始组合并写入整串。
                // 起始 range 三级回退：
                //   1) GetSelection（记事本 / Chrome / Typora 等常规宿主）
                //   2) ITfInsertAtSelection::InsertTextAtSelection(TF_IAS_QUERYONLY)（weasel 同款做法；
                //      Word 的 GetSelection 常回 TF_E_NOSELECTION，但 ITfInsertAtSelection 能给出插入点 range）
                //   3) 文首→文末折叠到文末（兜底；必须 Collapse 成空 range，否则整篇文档会被当组合区间误伤）
                let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
                let mut fetched = 0u32;
                let sel_res =
                    unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched) };
                let mut init_range: Option<ITfRange> = None;
                match sel_res {
                    Ok(()) if fetched > 0 => match &*sel[0].range {
                        Some(r) => {
                            let r = r.clone();
                            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
                            init_range = Some(r);
                        }
                        None => {
                            unsafe { ManuallyDrop::drop(&mut sel[0].range) };
                            log("  voice draft: selection range None");
                        }
                    },
                    Ok(()) => {
                        log("  voice draft: GetSelection 返回 0 个选区");
                    }
                    Err(e) => {
                        log(&format!(
                            "  voice draft: GetSelection FAIL 0x{:08X}",
                            e.code().0 as u32
                        ));
                    }
                }
                if init_range.is_none() {
                    match context.cast::<ITfInsertAtSelection>() {
                        Ok(ias) => match unsafe { ias.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, &[]) }
                        {
                            Ok(r) => {
                                log("  voice draft: 改用 ITfInsertAtSelection 取插入点 range");
                                init_range = Some(r);
                            }
                            Err(e) => log(&format!(
                                "  [InsertTextAtSelection(voice)] FAIL 0x{:08X}，退而在文末插入",
                                e.code().0 as u32
                            )),
                        },
                        Err(e) => log(&format!(
                            "  cast ITfInsertAtSelection FAIL 0x{:08X}，退而在文末插入",
                            e.code().0 as u32
                        )),
                    }
                }
                let range = match init_range {
                    Some(r) => r,
                    None => {
                        log("  voice draft: 退而在文末插入");
                        let ds = step!(unsafe { context.GetStart(ec) }, "GetStart(voice fallback)");
                        let de = step!(unsafe { context.GetEnd(ec) }, "GetEnd(voice fallback)");
                        step!(
                            unsafe { ds.ShiftEndToRange(ec, &de, TF_ANCHOR_END) },
                            "ShiftEndToRange(voice fallback)"
                        );
                        // 必须折叠成文末的空 range：把整篇文档当组合区间会让后续提交/取消误伤正文
                        step!(
                            unsafe { ds.Collapse(ec, TF_ANCHOR_END) },
                            "Collapse(voice fallback)"
                        );
                        ds
                    }
                };
                let comp_ctx: ITfContextComposition =
                    step!(context.cast(), "cast ITfContextComposition(voice)");
                let sink = with_host(|host| host.sink.clone());
                let comp = match unsafe {
                    match &sink {
                        Some(s) => comp_ctx.StartComposition(ec, &range, s),
                        None => comp_ctx.StartComposition(ec, &range, None),
                    }
                } {
                    Ok(c) => c,
                    Err(e) => {
                        // Word 对 GetSelection 给出的选区 range 会回 E_INVALIDARG：改用「文首→文末」折叠到末尾的 range 重试
                        log(&format!(
                            "  [StartComposition(voice)] FAIL 0x{:08X}，改用文末 range 重试",
                            e.code().0 as u32
                        ));
                        let ds = step!(unsafe { context.GetStart(ec) }, "GetStart(voice retry)");
                        let de = step!(unsafe { context.GetEnd(ec) }, "GetEnd(voice retry)");
                        step!(
                            unsafe { ds.ShiftEndToRange(ec, &de, TF_ANCHOR_END) },
                            "ShiftEndToRange(voice retry)"
                        );
                        step!(
                            unsafe { ds.Collapse(ec, TF_ANCHOR_END) },
                            "Collapse(voice retry)"
                        );
                        step!(
                            unsafe {
                                match &sink {
                                    Some(s) => comp_ctx.StartComposition(ec, &ds, s),
                                    None => comp_ctx.StartComposition(ec, &ds, None),
                                }
                            },
                            "StartComposition(voice retry)"
                        )
                    }
                };
                let r = step!(unsafe { comp.GetRange() }, "comp.GetRange(voice new)");
                step!(unsafe { r.SetText(ec, 0, &w) }, "range.SetText(voice new)");
                apply_display_attr(&context, ec, &r);
                let (x, y, _) = place_caret_end(&context, ec, &r, None);
                let (readback, rlen) = read_range_text(&r, ec);
                log(&format!(
                    "  voice begin text={:?} tail={:?} readback={:?} rlen={} caret=({},{}) dt={:.2}ms",
                    text,
                    String::from_utf16_lossy(&w),
                    readback,
                    rlen,
                    x,
                    y,
                    t0.elapsed().as_secs_f64() * 1000.0
                ));
                with_host(|host| {
                    host.composition = Some(comp);
                    host.voice_text = text.clone();
                    host.in_voice = true;
                });
                Ok(())
            }
        }
        Action::ReadAll => {
            // 只读诊断：整篇文本 + 光标偏移 + 选区长度，用于核对提交/撤销后的宿主内容。
            let (doc_text, doc_len) = match unsafe { context.GetStart(ec) } {
                Ok(ds) => match unsafe { context.GetEnd(ec) } {
                    Ok(de) => {
                        let r = ds;
                        if let Err(e) = unsafe { r.ShiftEndToRange(ec, &de, TF_ANCHOR_END) } {
                            (format!("<ShiftEndToRange 0x{:08X}>", e.code().0 as u32), 0)
                        } else {
                            read_range_text(&r, ec)
                        }
                    }
                    Err(e) => (format!("<GetEnd 0x{:08X}>", e.code().0 as u32), 0),
                },
                Err(e) => (format!("<GetStart 0x{:08X}>", e.code().0 as u32), 0),
            };
            let mut sel: [TF_SELECTION; 1] = unsafe { zeroed() };
            let mut fetched = 0u32;
            let mut caret_start = -1i32;
            let mut caret_end = -1i32;
            if unsafe { context.GetSelection(ec, TF_DEFAULT_SELECTION, &mut sel, &mut fetched) }.is_ok()
                && fetched > 0
            {
                if let Some(r) = &*sel[0].range {
                    if let Ok(ds) = unsafe { context.GetStart(ec) } {
                        // [文首, 选区起点] 与 [文首, 选区终点] 的字符数，相减即选区长度
                        let pre = ds.clone();
                        if unsafe { pre.ShiftEndToRange(ec, r, TF_ANCHOR_START) }.is_ok() {
                            let (_, n) = read_range_text(&pre, ec);
                            caret_start = n as i32;
                        }
                        let pre2 = ds.clone();
                        if unsafe { pre2.ShiftEndToRange(ec, r, TF_ANCHOR_END) }.is_ok() {
                            let (_, n) = read_range_text(&pre2, ec);
                            caret_end = n as i32;
                        }
                    }
                }
                unsafe { ManuallyDrop::drop(&mut sel[0].range) };
            }
            let sel_len = if caret_start >= 0 && caret_end >= 0 {
                caret_end - caret_start
            } else {
                -1
            };
            log(&format!(
                "  readall len={} caret={} sellen={} text={:?}",
                doc_len, caret_end, sel_len, doc_text
            ));
            Ok(())
        }
    }
}

/// 让服务算候选并把候选窗弹到预编辑串下方。
fn show_candidates_at(spelling: &str, x: i32, y: i32, cx: Option<i32>, pred: &[(String, String)], ctx_tail: &str, scene: &[String]) {
    match push_candidates(spelling, x, y, cx, pred, ctx_tail, scene) {
        Some(list) => {
            log(&format!(
                "  candidates({})= {:?} @{},{} cx={:?}",
                spelling, list, x, y, cx
            ));
            // 候选列表缓存下来：空格/数字键上屏时直接用，省掉一次 COMMIT 往返
            with_host(|host| {
                host.cached_spelling = spelling.to_string();
                host.cached_cands = list;
                host.sel = 0;
            });
        }
        None => {
            with_host(|host| {
                host.cached_spelling.clear();
                host.cached_cands.clear();
                host.sel = 0;
            });
            log("  candidates: server unreachable");
        }
    }
}

/// 向服务端要某个标点键的映射文本：`PUNCT <keysym>` 返回 `TEXT <hex> [MID 1] [FULL 1]`。
/// 返回（文本, 是否成对居中 MID, 是否全角模式 FULL）。
fn request_punct(ks: i32) -> Option<(String, bool, bool)> {
    let resp = server_request(&format!("PUNCT {}\n", ks))?;
    let rest = resp.trim().strip_prefix("TEXT ")?;
    let mut toks = rest.split_whitespace();
    let t = toks.next().and_then(hex_decode)?;
    let mut mid = false;
    let mut full = false;
    while let (Some(k), Some(v)) = (toks.next(), toks.next()) {
        match (k, v) {
            ("MID", "1") => mid = true,
            ("FULL", "1") => full = true,
            _ => {}
        }
    }
    Some((t, mid, full))
}

/// 前一个字符是 ASCII 数字/字母时，把句号统一成半角 `.`，冒号/逗号仅在数字后保持半角；
/// 只有单个字符的标点映射才替换，成对符号等原样返回。
fn half_punct_after(prev: char, out: &str) -> String {
    let digit = prev.is_ascii_digit();
    let alpha = prev.is_ascii_alphabetic();
    if !(digit || alpha) {
        return out.to_string();
    }
    let mut cs = out.chars();
    if let (Some(c), None) = (cs.next(), cs.next()) {
        let half = match c {
            '.' | '。' => Some('.'),
            ':' | '：' if digit => Some(':'),
            ',' | '，' if digit => Some(','),
            _ => None,
        };
        if let Some(h) = half {
            return h.to_string();
        }
    }
    out.to_string()
}

/// 组合中按标点：先按当前选中的候选上屏该词，再跟该标点键对应的文本。
/// 成对符号（如 `（` 补全的 `（）`、引号 `“”`）完整补全，并用一次 CommitMid
/// 把光标放到成对符号中间（与空拼写时的 InsertPunct 行为一致）。
fn compose_punct_commit(context: &ITfContext, ks: i32) -> bool {
    let Some((p, mid, full)) = request_punct(ks) else {
        return false;
    };
    if p.is_empty() {
        return false;
    }
    let sel = with_host(|host| host.sel);
    let cand = resolve_commit(context.clone(), sel).into_text();
    // 组合中按标点会先上屏当前候选再跟标点：若上屏文本以 ASCII 字母/数字结尾
    // （如中文模式直打英文词 hello 后按句号），同样按半角处理，避免得到 `hello。`。
    let p = if full {
        p
    } else if let Some(prev) = cand.chars().last() {
        half_punct_after(prev, &p)
    } else {
        p
    };
    let text = format!("{}{}", cand, p);
    let pair = mid && p.chars().count() == 2 && p.encode_utf16().count() == 2;
    if pair {
        log(&format!("  compose_punct CommitMid {}{:?}", cand, p));
        if request_edit(context, Action::CommitMid(text)) {
            // 上屏完成后再补发一次原生左方向键，把光标移到末尾成对符号中间
            arm_arrow(0x25);
            return true;
        }
        // 极少数宿主拒绝这次会话：退化为只上屏左半字（旧行为），保证文字不丢
        let left: String = p.chars().next().map(|c| c.to_string()).unwrap_or_default();
        return request_edit(context, Action::Commit(format!("{}{}", cand, left)));
    }
    request_edit(context, Action::Commit(text))
}

/// 上屏结果由服务提供（按候选序号）：COMMIT 一次往返拿到上屏文本与剩余拼写
/// （部分提交时服务同时回报剩余拼写，必须实时问服务，不能再走候选缓存）。
/// 服务不可用时退回候选缓存 / 本地硬编码词表。
fn resolve_commit(context: ITfContext, index: usize) -> Trans {
    let (s, cached) = with_host(|host| {
        host.context = Some(context);
        // 组合被宿主提前终止（右键菜单点菜单外面）时 spelling 已清空：
        // 用记下的残留拼音继续向服务取上屏文本，点选候选才不会退化成「不上屏」。
        let s = if host.spelling.is_empty() {
            host.orphan_spelling.clone()
        } else {
            host.spelling.clone()
        };
        let cached = if host.cached_spelling == s && index < host.cached_cands.len() {
            Some(host.cached_cands[index].clone())
        } else {
            None
        };
        (s, cached)
    });
    match server_translate(&s, index) {
        Some(t) => {
            match &t {
                Trans::Commit(txt, rest) => {
                    if rest.is_none() { scene_record_commit(&s, txt); }
                    log(&format!(
                        "  engine=server {:?} #{} -> {:?} rest={:?}",
                        s, index, txt, rest
                    ));
                }
                Trans::Enter(code) => log(&format!(
                    "  engine=server {:?} #{} -> ENTER {:?}",
                    s, index, code
                )),
            }
            t
        }
        None => {
            log("  engine=local fallback (server unreachable)");
            let t = cached
                .unwrap_or_else(|| candidate(&s).unwrap_or(s.as_str()).to_string());
            Trans::Commit(t, None)
        }
    }
}

/// 把 resolve_commit 的结果落地：ENTER 切拼写继续组合；部分提交保留剩余拼写；其余整词上屏。
fn apply_commit(context: &ITfContext, res: Trans) {
    match res {
        Trans::Enter(code) => {
            log(&format!("  Enter panel len={}", code.len()));
            with_host(|host| {
                host.context = Some(context.clone());
                host.spelling = code;
                host.cursor = host.spelling.len();
                host.sel = 0;
            });
            request_edit(context, Action::Update);
        }
        Trans::Commit(text, Some(r)) if !r.is_empty() => {
            request_edit(context, Action::CommitKeep(text, r));
        }
        Trans::Commit(text, _) => {
            request_edit(context, Action::Commit(text));
        }
    }
}

/// 选第 index 个候选上屏：完整提交结束组合；部分提交（有剩余拼写）则继续输入剩余拼音；
/// 符号面板选了分类则进入该分类的符号列表（不上屏）。
fn commit_candidate(context: &ITfContext, index: usize) {
    let res = resolve_commit(context.clone(), index);
    apply_commit(context, res);
}

/// 异步编辑会话时在本线程抽消息泵，直到 `DoEditSession` 跑完或超时（毫秒）。
fn pump_edit_session(max_ms: u64) {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(max_ms);
    let mut msg: MSG = unsafe { zeroed() };
    while !EDIT_RAN.with(|c| c.get()) && std::time::Instant::now() < deadline {
        let got = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) };
        if got.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        } else {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

/// 返回 (会话是否真正执行, 是否成功)。
/// phrSession 为失败码（TF_E_READONLY / TF_E_DISCONNECTED 等）时会话根本没执行 → (false, false)。
/// 常规宿主（Win11 记事本等）支持同步编辑会话：`TF_ES_SYNC` 直接在本调用内跑完 `DoEditSession`。
/// 只有 `TF_E_SYNCHRONOUS`（0x80040208：同步会话被宿主文档锁拒绝）才值得改用
/// `TF_ES_ASYNC | TF_ES_READWRITE` 强制异步重试（成功时 phrSession = `TF_S_ASYNC`，会话在宿主
/// 后续消息循环里回调，本线程抽消息泵等 `DoEditSession` 跑完，≤800ms；返回时动作已生效，
/// 调用方语义不变）。
/// 注意区分 `TF_E_READONLY`（0x80040209：文档只读，例如 Chromium 的 TSFTextStore 在文本存储为空或
/// 非编辑输入框时置只读标志）：这种重试多少次都没用（实测 SYNC / ASYNCDONTCARE / ASYNC 都回
/// 0x80040209 且 ran=false），直接记日志返回，不做泵等待。
/// `TF_ES_ASYNCDONTCARE`（0）按文档是「由 TSF 管理器决定、优先尝试同步」，同步被拒时不会自动
/// 转异步（实测同样回 0x80040209 且 ran=false），所以这里不用它做回退。
fn request_edit_ex(context: &ITfContext, action: Action) -> (bool, bool) {
    let tid = with_host(|host| host.client_id);
    EDIT_OK.with(|c| c.set(false));
    EDIT_RAN.with(|c| c.set(false));
    let session: ITfEditSession = EditSession {
        action: action.clone(),
    }
    .into();
    let flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS = TF_ES_SYNC | TF_ES_READWRITE;
    let first = unsafe { context.RequestEditSession(tid, &session, flags) };
    let mut hr = match &first {
        Ok(h) => h.0,
        Err(e) => e.code().0,
    };
    let mut failed = first.is_err();
    let mut ran = EDIT_RAN.with(|c| c.get());
    if !ran && hr == TF_E_SYNCHRONOUS.0 {
        log(&format!(
            "  sync edit session rejected 0x{:08X} (TF_E_SYNCHRONOUS), retry ASYNC",
            hr as u32
        ));
        EDIT_OK.with(|c| c.set(false));
        EDIT_RAN.with(|c| c.set(false));
        let session2: ITfEditSession = EditSession { action }.into();
        let flags2: TF_CONTEXT_EDIT_CONTEXT_FLAGS = TF_ES_ASYNC | TF_ES_READWRITE;
        match unsafe { context.RequestEditSession(tid, &session2, flags2) } {
            Ok(h) => {
                hr = h.0;
                failed = false;
                if hr == TF_S_ASYNC.0 {
                    pump_edit_session(800);
                } else {
                    log(&format!("  ASYNC request not scheduled hr=0x{:08X}", hr as u32));
                }
            }
            Err(e) => {
                hr = e.code().0;
                failed = true;
            }
        }
        ran = EDIT_RAN.with(|c| c.get());
    } else if !ran && hr == TF_E_READONLY.0 {
        log(&format!(
            "  RequestEditSession readonly 0x{:08X} (文档不可写，放弃)",
            hr as u32
        ));
        return (false, false);
    }
    let edit_ok = EDIT_OK.with(|c| c.get());
    if failed && !ran {
        log(&format!("  RequestEditSession FAIL 0x{:08X}", hr as u32));
        return (false, false);
    }
    log(&format!(
        "  RequestEditSession ok hr=0x{:08X} ran={} edit_ok={}",
        hr as u32, ran, edit_ok
    ));
    if prof_on() {
        log(&format!("  prof re_ret at={:.2}", key_at()));
    }
    (ran, ran && edit_ok && hr >= 0)
}

fn request_edit(context: &ITfContext, action: Action) -> bool {
    request_edit_ex(context, action).1
}

/// 语音通道专用的编辑会话请求：用 `TF_ES_ASYNCDONTCARE | TF_ES_READWRITE`（weasel 同款）。
/// 语音命令由窗口消息触发、不属于按键上下文：Word 对 SYNC 会话会「会话内成功、会话外丢弃」，
/// 而 ASYNCDONTCARE 让 TSF 按宿主节奏建立会话（优先同步，拿不到同步锁时退化异步）。
/// 异步时在本线程抽消息直到 DoEditSession 跑完（最多 800ms）。
fn request_edit_voice(context: &ITfContext, action: Action) -> (bool, bool) {
    let tid = with_host(|host| host.client_id);
    let session: ITfEditSession = EditSession { action }.into();
    let flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS = TF_ES_ASYNCDONTCARE | TF_ES_READWRITE;
    EDIT_OK.with(|c| c.set(false));
    EDIT_RAN.with(|c| c.set(false));
    match unsafe { context.RequestEditSession(tid, &session, flags) } {
        Ok(hr) => {
            if !EDIT_RAN.with(|c| c.get()) {
                use windows::Win32::UI::WindowsAndMessaging::{
                    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
                };
                let deadline =
                    std::time::Instant::now() + std::time::Duration::from_millis(800);
                let mut msg: MSG = unsafe { zeroed() };
                while !EDIT_RAN.with(|c| c.get()) && std::time::Instant::now() < deadline {
                    let got = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) };
                    if got.as_bool() {
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
            }
            let edit_ok = EDIT_OK.with(|c| c.get());
            let ran = EDIT_RAN.with(|c| c.get());
            let async_scheduled = hr == TF_S_ASYNC;
            log(&format!(
                "  RequestEditSession(voice) hr=0x{:08X} async={} ran={} edit_ok={}",
                hr.0 as u32, async_scheduled, ran, edit_ok
            ));
            (ran, ran && edit_ok && hr.0 >= 0)
        }
        Err(e) => {
            log(&format!(
                "  RequestEditSession(voice) FAIL 0x{:08X}",
                e.code().0 as u32
            ));
            (false, false)
        }
    }
}

// ---------------------------------------------------------------------------
// 文本服务本体
// ---------------------------------------------------------------------------

#[implement(
    ITfTextInputProcessor,
    ITfKeyEventSink,
    ITfCompositionSink,
    ITfDisplayAttributeProvider,
    ITfThreadMgrEventSink
)]
struct ZimeService;

impl ITfThreadMgrEventSink_Impl for ZimeService_Impl {
    fn OnInitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }
    fn OnUninitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }
    fn OnSetFocus(
        &self,
        pdimfocus: Ref<ITfDocumentMgr>,
        _pdimprevfocus: Ref<ITfDocumentMgr>,
    ) -> Result<()> {
        // TSF 焦点文档变了：立刻抓住顶层 ITfContext 记到本线程 Host，
        // 语音通道不经过按键也能拿到可写入的上下文。
        if let Ok(dm) = pdimfocus.ok() {
            match unsafe { dm.GetTop() } {
                Ok(ctx) => {
                    let tid_now = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
                    log(&format!(
                        "  tm sink OnSetFocus: got context tid={}",
                        tid_now
                    ));
                    push_ctx(ctx);
                    // 光标进入输入处（点击输入框、焦点切到另一个文本控件）：后台告知服务
                    // → 状态栏出现（无需等按键）；服务没起时顺带拉起。
                    std::thread::spawn(move || report_ime_active(true, tid_now, true, "doc"));
                }
                Err(e) => log(&format!(
                    "  tm sink OnSetFocus: GetTop FAIL 0x{:08X}",
                    e.code().0 as u32
                )),
            }
        } else {
            log("  tm sink OnSetFocus: dimfocus null");
        }
        Ok(())
    }
    fn OnPushContext(&self, pic: Ref<ITfContext>) -> Result<()> {
        if let Ok(c) = pic.ok() {
            push_ctx(c.clone());
        }
        Ok(())
    }
    fn OnPopContext(&self, pic: Ref<ITfContext>) -> Result<()> {
        if let Ok(c) = pic.ok() {
            push_ctx(c.clone());
        }
        Ok(())
    }
}

impl ITfDisplayAttributeProvider_Impl for ZimeService_Impl {
    fn EnumDisplayAttributeInfo(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        Ok(DisplayAttrEnum {
            index: std::cell::Cell::new(0),
        }
        .into())
    }
    fn GetDisplayAttributeInfo(&self, guid: *const GUID) -> Result<ITfDisplayAttributeInfo> {
        if guid.is_null() {
            return Err(E_POINTER.into());
        }
        if unsafe { *guid } != GUID_DISPLAY_ATTR {
            log("DisplayAttributeProvider: unknown guid");
            return Err(E_INVALIDARG.into());
        }
        log("DisplayAttributeProvider::GetDisplayAttributeInfo ok");
        if prof_on() {
            log(&format!("  prof cb GetDisplayAttributeInfo at={:.2}", key_at()));
        }
        Ok(ZimeDisplayAttributeInfo.into())
    }
}

impl ITfTextInputProcessor_Impl for ZimeService_Impl {
    fn Activate(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        log(&format!("Activate tid={}", tid));
        let tm = match ptim.ok() {
            Ok(t) => t.clone(),
            Err(e) => {
                log(&format!("Activate: thread_mgr null 0x{:08X}", e.code().0 as u32));
                return Err(e);
            }
        };
        let key_sink: ITfKeyEventSink = self.to_interface();
        let comp_sink: ITfCompositionSink = self.to_interface();
        let km: ITfKeystrokeMgr = match tm.cast() {
            Ok(k) => k,
            Err(e) => {
                log(&format!("Activate: cast ITfKeystrokeMgr FAIL 0x{:08X}", e.code().0 as u32));
                return Err(e);
            }
        };
        if let Err(e) = unsafe { km.AdviseKeyEventSink(tid, &key_sink, true) } {
            log(&format!("Activate: AdviseKeyEventSink FAIL 0x{:08X}", e.code().0 as u32));
            return Err(e);
        }
        // 文档焦点挂钩：拿当前 ITfContext（语音通道没有按键可依托）。
        // ITfThreadMgr::AdviseSink 在 ITfSource 上：先 cast 再挂钩。
        let tm_sink: ITfThreadMgrEventSink = self.to_interface();
        let adv: Result<u32> = match tm.cast::<windows::Win32::UI::TextServices::ITfSource>() {
            Ok(src) => unsafe {
                src.AdviseSink(&<ITfThreadMgrEventSink as Interface>::IID, &tm_sink)
            },
            Err(e) => Err(e),
        };
        log(&format!(
            "Activate: AdviseSink(thread mgr) ok={} cookie={:?} err=0x{:08X}",
            adv.is_ok(),
            adv.as_ref().copied().unwrap_or(0),
            adv.as_ref().err().map(|e| e.code().0 as u32).unwrap_or(0)
        ));
        with_host(|host| {
            host.tm_sink = Some(tm_sink);
            host.tm_cookie = adv.ok();
        });
        // 注意：不要在这里清 host.context。Word 的焦点事件顺序是
        // OnSetFocus(文档上下文) → OnSetFocus(null) → Activate(再次激活)，
        // 在这里清掉会把刚拿到的上下文丢掉（语音通道随后拿不到可写入的上下文）。
        with_host(|host| {
            host.thread_mgr = Some(tm);
            host.client_id = tid;
            host.sink = Some(comp_sink);
            host.composition = None;
            host.spelling.clear();
            host.orphan_spelling.clear();
            host.voice_text.clear();
            host.voice_host_prefix.clear();
            host.in_voice = false;
        });
        // 鼠标点选候选的回传窗口 + 语音命令通知窗口（在 TSF 线程创建，
        // wndproc 里直接读写同一份线程局部状态）
        let sink_h = ensure_sink_window();
        let tid_now = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        // 预热服务并上报本线程的隐藏窗口句柄（语音组合通道靠它通知宿主线程）
        std::thread::spawn(move || {
            if !server_alive() {
                spawn_server();
            }
            if sink_h != 0 {
                // 服务刚拉起 / 正重启时首次 SINK 可能拿不到响应（resp=None）：
                // 在后台线程多试几次，避免注册丢失后点麦克风报「请先在输入框里点一下」。
                let mut r = server_request(&format!("SINK {}\n", sink_h));
                for _ in 0..12 {
                    if r.as_deref().map(|s| s.contains("OK sink")).unwrap_or(false) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    r = server_request(&format!("SINK {}\n", sink_h));
                }
                log(&format!(
                    "  register sink hwnd=0x{:X} resp={:?}",
                    sink_h,
                    r.map(|s| s.trim_end().to_string())
                ));
            }
            // 告诉服务：本线程正在用 Zime → 状态栏显示
            report_ime_active(true, tid_now, true, "act");
        });
        log("Activate ok");
        Ok(())
    }

    fn Deactivate(&self) -> Result<()> {
        log("Deactivate");
        let (tm, tid) = with_host(|host| (host.thread_mgr.take(), host.client_id));
        if let Some(tm) = tm {
            if let Ok(km) = tm.cast::<ITfKeystrokeMgr>() {
                let _ = unsafe { km.UnadviseKeyEventSink(tid) };
            }
        }
        let (tm, tm_cookie) =
            with_host(|host| (host.thread_mgr.take(), host.tm_cookie.take()));
        if let (Some(tm), Some(cookie)) = (tm.as_ref(), tm_cookie) {
            if let Ok(src) = tm.cast::<windows::Win32::UI::TextServices::ITfSource>() {
                let _ = unsafe { src.UnadviseSink(cookie) };
            }
        }
        with_host(|host| host.tm_sink = None);
        with_host(|host| {
            host.sink = None;
            host.context = None;
            host.composition = None;
            host.spelling.clear();
            host.orphan_spelling.clear();
            host.cached_spelling.clear();
            host.cached_cands.clear();
            host.sel = 0;
            host.voice_text.clear();
            host.voice_host_prefix.clear();
            host.in_voice = false;
            host.last_commit = None;
            host.reopen_original = None;
        });
        hide_candidates();
        // 告诉服务：本线程已停用 Zime（切到别的输入法 / 停用 TIP）→ 状态栏隐藏
        let tid_now = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        std::thread::spawn(move || report_ime_active(false, tid_now, false, "off"));
        Ok(())
    }
}

impl ITfCompositionSink_Impl for ZimeService_Impl {
    fn OnCompositionTerminated(&self, _ecwrite: u32, _pcomposition: Ref<ITfComposition>) -> Result<()> {
        let internal = INTERNAL_END.with(|c| c.get());
        let (kept, orphan) = with_host(|host| {
            let kept = if host.in_voice && !host.voice_text.is_empty() {
                // 语音草稿被宿主终止：文本通常已作为普通文本留在文档里，记为已落定前缀，
                // 防止松手提交时再插一遍造成重复上屏。
                host.voice_host_prefix = host.voice_text.clone();
                host.voice_text.clone()
            } else {
                String::new()
            };
            // 非语音、非探针主动结束：宿主把当前组合原样提交进了文档（例如右键菜单开着时
            // 点到菜单外面，宿主收到点击后终止组合）。记下这段残留拼音，之后点选候选时替换掉。
            let orphan = if !internal && kept.is_empty() && !host.spelling.is_empty() {
                host.orphan_spelling = host.spelling.clone();
                host.spelling.clone()
            } else {
                String::new()
            };
            host.composition = None;
            host.spelling.clear();
            host.voice_text.clear();
            host.in_voice = false;
            (kept, orphan)
        });
        if !orphan.is_empty() {
            log(&format!(
                "OnCompositionTerminated: external, orphan len={}",
                orphan.len()
            ));
        } else if kept.is_empty() {
            log("OnCompositionTerminated");
        } else {
            log(&format!(
                "OnCompositionTerminated: voice draft kept in doc as prefix {:?}",
                kept
            ));
        }
        Ok(())
    }
}

impl ITfKeyEventSink_Impl for ZimeService_Impl {
    fn OnSetFocus(&self, fforeground: BOOL) -> Result<()> {
        log(&format!("OnSetFocus fg={}", fforeground.as_bool()));
        // 获焦时把本线程的隐藏窗口句柄上报服务：语音命令按当前焦点宿主投递
        let h = ensure_sink_window();
        if h != 0 {
            let r = server_request(&format!("SINK {}\n", h));
            log(&format!(
                "  OnSetFocus register sink hwnd=0x{:X} resp={:?}",
                h,
                r.map(|s| s.trim_end().to_string())
            ));
        }
        // 获焦时补报一次激活态：服务晚起 / 重启后 Activate 那一次上报可能丢失
        let tid_now = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        report_ime_active(true, tid_now, true, "foc");
        Ok(())
    }

    fn OnTestKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        // 顺手记下本线程最近一次按键所在上下文：语音通道没按键时靠它兜底
        if let Ok(c) = pic.ok() {
            with_host(|host| host.context = Some(c.clone()));
        }
        let vk = wparam.0 as u32;
        // Shift 单击识别（TSF 内部版）：Shift 本身 wants_key=false 会放行，但 TSF 仍先调
        // 本回调，借此记按下时刻；松开在 OnKeyUp/OnTestKeyUp 结算。其它键按下打断本轮。
        if is_shift_vk(vk) {
            shift_probe_down(vk == 0xA1);
        } else {
            shift_probe_other_key();
        }
        // 成对符号中间粘贴：按住 Ctrl/Shift 的组合键 wants_key 会放行给宿主、不走 OnKeyDown，
        // 在按键前记下光标快照并启动粘贴监视；其它任何按键一律取消未完成的粘贴监视。
        match paste_gesture(vk) {
            Some(how) => {
                if let Ok(c) = pic.ok() {
                    maybe_watch_paste(c, how);
                }
            }
            None => cancel_paste_watch(),
        }
        let want = wants_key(vk);
        log(&format!("OnTestKeyDown vk=0x{:02X} want={}", vk, want));
        // 关键：这里返回 FALSE，TSF 不会调 OnKeyDown。
        Ok(BOOL(want as i32))
    }

    fn OnTestKeyUp(&self, pic: Ref<ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        let vk = wparam.0 as u32;
        if is_shift_vk(vk) && shift_probe_up(vk == 0xA1) {
            let ctx: Option<ITfContext> = pic.ok().ok().cloned();
            handle_shift_tap(ctx);
        }
        Ok(BOOL(0))
    }

    fn OnKeyUp(&self, pic: Ref<ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        let vk = wparam.0 as u32;
        if is_shift_vk(vk) && shift_probe_up(vk == 0xA1) {
            let ctx: Option<ITfContext> = pic.ok().ok().cloned();
            handle_shift_tap(ctx);
        }
        Ok(BOOL(0))
    }

    fn OnPreservedKey(&self, _pic: Ref<ITfContext>, _rguid: *const GUID) -> Result<BOOL> {
        Ok(BOOL(0))
    }

    fn OnKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        let Ok(context) = pic.ok() else {
            log("OnKeyDown: pic null");
            return Ok(BOOL(0));
        };
        let vk = wparam.0 as u32;
        // Shift 单击识别（TSF 内部版）第二处落点：部分宿主（实测新记事本）不调
        // OnTestKeyDown，Shift 按下只能在这里看到；TSF 也可能两个回调都调，重复
        // shift_probe_down 幂等（只刷新时刻、不重置 used）。Shift 本身仍放行（want=false）。
        if is_shift_vk(vk) {
            shift_probe_down(vk == 0xA1);
        } else {
            shift_probe_other_key();
        }
        // 成对符号中间粘贴：Ctrl+V / Shift+Insert 会被 wants_key 放行（want=false），必须在放行前
        // 识别手势并启动粘贴监视。OnTestKeyDown 在部分宿主（实测 Win11 记事本）不被调用，只能靠这里；
        // 其它按键一律取消未完成的粘贴监视。
        match paste_gesture(vk) {
            Some(how) => maybe_watch_paste(&context, how),
            None => cancel_paste_watch(),
        }
        let want = wants_key(vk);
        log(&format!("OnKeyDown vk=0x{:02X} want={}", vk, want));
        if !want {
            return Ok(BOOL(0));
        }

        let is_letter = (0x41..=0x5A).contains(&vk);
        let spelling_now = with_host(|host| host.spelling.clone());
        if is_letter && spelling_now.is_empty() {
            maybe_probe_context(&context);
        }

        if is_letter {
            // 组合中按住 Shift 或 CapsLock 开启时按字母：先把当前组合词上屏，再把该字母交还宿主
            // （返回 FALSE 让宿主自己处理按键，大写/小写由系统按 Shift/CapsLock 决定）
            let shift_down = unsafe { GetKeyState(0x10) } as u16 & 0x8000 != 0;
            let caps_on = unsafe { GetKeyState(0x14) } as i16 & 1 != 0;
            if !spelling_now.is_empty() && (shift_down || caps_on) {
                let sel = with_host(|host| host.sel);
                let cand = resolve_commit(context.clone(), sel).into_text();
                if !cand.is_empty() {
                    request_edit(&context, Action::Commit(cand));
                } else {
                    request_edit(&context, Action::Cancel);
                }
                return Ok(BOOL(0));
            }
            if prof_on() {
                KEY_T0.with(|c| c.set(Some(std::time::Instant::now())));
            }
            let ch = (vk as u8 as char).to_ascii_lowercase();
            with_host(|host| {
                host.context = Some(context.clone());
                let pos = host.cursor.min(host.spelling.len());
                host.spelling.insert(pos, ch);
                host.cursor = pos + 1;
                host.sel = 0;
                host.last_commit = None;
            });
            let t_re = std::time::Instant::now();
            request_edit(context, Action::Update);
            if prof_on() {
                log(&format!("  prof key vk=0x{:02X} request_edit={:.2}", vk, ms_from(t_re)));
            }
            return Ok(BOOL(1));
        }

        if spelling_now.is_empty() {
            // 上屏后回退：只对刚上屏的词/短语生效，严格校验失败则放行普通 Backspace。
            if vk == VK_BACK.0 as u32 && rollback_enabled() {
                if let Some(rec) = valid_rollback_record(&context) {
                    with_host(|host| host.context = Some(context.clone()));
                    let ok = request_edit(
                        &context,
                        Action::ReopenCommit { text: rec.text.clone(), spelling: rec.spelling.clone() },
                    );
                    if ok {
                        log(&format!("  rollback reopen ok from_len={}", rec.text.encode_utf16().count()));
                        return Ok(BOOL(1));
                    }
                    log("  rollback reopen failed, fallback backspace");
                }
            }
            // 标点键：走服务端引擎标点器（中文标点 / 英文标点 / 全半角由开关决定）
            if punct_vk(vk) {
                if let Some(ks) = punct_keysym(vk) {
                    if let Some((t, mid, full)) = request_punct(ks) {
                        if !t.is_empty() {
                            log(&format!(
                                "  punct vk=0x{:02X} ks=0x{:X} mid={} full={} -> {:?}",
                                vk, ks, mid as u8, full as u8, t
                            ));
                            let ok = request_edit(
                                context,
                                Action::InsertPunct {
                                    text: t.clone(),
                                    mid,
                                    full,
                                },
                            );
                            if ok && mid && is_pair_str(&t) {
                                // 成对符号补全：补发一次原生左方向键，把光标移到两符号中间
                                arm_arrow(0x25);
                            }
                            return Ok(BOOL(1));
                        }
                    }
                }
            }
            return Ok(BOOL(0));
        }

        match vk {
            // 翻页：- / PageUp 上一页，= / PageDown 下一页
            v if v == VK_OEM_MINUS.0 as u32 || v == VK_PRIOR.0 as u32 => {
                flip_candidates(false);
                Ok(BOOL(1))
            }
            v if v == VK_OEM_PLUS.0 as u32 || v == VK_NEXT.0 as u32 => {
                flip_candidates(true);
                Ok(BOOL(1))
            }
            // 拼音串内移动光标（← / →）；候选切换仍可用 Tab / Shift+Tab
            v if v == VK_LEFT.0 as u32 => {
                let changed = with_host(|host| {
                    let c = host.cursor.min(host.spelling.len());
                    if c > 0 {
                        host.cursor = c - 1;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    request_edit(context, Action::Update);
                }
                Ok(BOOL(1))
            }
            v if v == VK_RIGHT.0 as u32 => {
                let changed = with_host(|host| {
                    let len = host.spelling.len();
                    let c = host.cursor.min(len);
                    if c < len {
                        host.cursor = c + 1;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    request_edit(context, Action::Update);
                }
                Ok(BOOL(1))
            }
            // Delete：删除拼音串光标后的字符
            v if v == 0x2E => {
                let changed = with_host(|host| {
                    let len = host.spelling.len();
                    let c = host.cursor.min(len);
                    if c < len {
                        host.spelling.remove(c);
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    request_edit(context, Action::Update);
                }
                Ok(BOOL(1))
            }
            // Tab 切到下一个候选（Shift+Tab 上一个）
            v if v == VK_TAB.0 as u32 => {
                let shift = unsafe { GetKeyState(0x10) } as u16 & 0x8000 != 0;
                move_selection(if shift { -1 } else { 1 });
                Ok(BOOL(1))
            }
            v if v == VK_BACK.0 as u32 => {
                let empty = with_host(|host| {
                    host.context = Some(context.clone());
                    let c = host.cursor.min(host.spelling.len());
                    if c > 0 {
                        host.spelling.remove(c - 1);
                        host.cursor = c - 1;
                    }
                    host.sel = 0;
                    host.spelling.is_empty()
                });
                if empty {
                    request_edit(context, Action::Cancel);
                } else {
                    request_edit(context, Action::Update);
                }
                Ok(BOOL(1))
            }
            // 撇号 '（未按 Shift）：组合中作拼音分隔符（xi'an → 西安），拼进拼写而不是当标点提交
            v if v == 0xDE && (unsafe { GetKeyState(0x10) } as u16 & 0x8000) == 0 => {
                with_host(|host| {
                    host.context = Some(context.clone());
                    let pos = host.cursor.min(host.spelling.len());
                    host.spelling.insert(pos, '\'');
                    host.cursor = pos + 1;
                    host.sel = 0;
                });
                request_edit(context, Action::Update);
                Ok(BOOL(1))
            }
            // 数字键 1-9：选对应序号的候选上屏；按住 Shift 时是标点（! @ # $ % ^ & * ( )），
            // 与组合中其它标点一样先上屏当前候选再跟标点（旧实现未判 Shift，直接选了第 1..9 项）
            v if (0x31..=0x39).contains(&v) => {
                let shift = unsafe { GetKeyState(0x10) } as u16 & 0x8000 != 0;
                if !shift {
                    let idx = (v - 0x31) as usize;
                    commit_candidate(&context, idx);
                    return Ok(BOOL(1));
                }
                if let Some(ks) = punct_keysym(v) {
                    if compose_punct_commit(&context, ks) {
                        return Ok(BOOL(1));
                    }
                }
                let text = with_host(|host| {
                    host.context = Some(context.clone());
                    host.spelling.clone()
                });
                request_edit(context, Action::Commit(text));
                Ok(BOOL(0))
            }
            v if v == VK_SPACE.0 as u32 => {
                let t_re = std::time::Instant::now();
                let sel = with_host(|host| host.sel);
                let res = resolve_commit(context.clone(), sel);
                let t_res = t_re.elapsed();
                apply_commit(&context, res);
                if prof_on() {
                    log(&format!(
                        "  prof key vk=0x20 resolve={:.2} request_edit_total={:.2}",
                        t_res.as_secs_f64() * 1000.0,
                        ms_from(t_re)
                    ));
                }
                Ok(BOOL(1))
            }
            v if v == VK_ESCAPE.0 as u32 => {
                with_host(|host| host.context = Some(context.clone()));
                request_edit(context, Action::Cancel);
                Ok(BOOL(1))
            }
            // 回车：把当前这串拼音的英文原文直接上屏（不取候选栏第一个词）
            v if v == VK_RETURN.0 as u32 => {
                let text = with_host(|host| {
                    host.context = Some(context.clone());
                    host.spelling.clone()
                });
                log(&format!("  Enter commit len={}", text.len()));
                if !text.is_empty() {
                    request_edit(context, Action::Commit(text));
                }
                Ok(BOOL(1))
            }
            _ => {
                // 组合中按标点：先按首候选上屏当前词，再跟中文/全角标点（引擎标点器）
                if punct_vk(vk) {
                    if let Some(ks) = punct_keysym(vk) {
                        if compose_punct_commit(&context, ks) {
                            return Ok(BOOL(1));
                        }
                    }
                }
                // 其他键：先把拼写原样上屏，再放行该键。
                let text = with_host(|host| {
                    host.context = Some(context.clone());
                    host.spelling.clone()
                });
                request_edit(context, Action::Commit(text));
                Ok(BOOL(0))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// COM 类工厂与 DLL 导出
// ---------------------------------------------------------------------------

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Ref<windows::core::IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        if !punkouter.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if riid.is_null() || ppvobject.is_null() {
            return Err(E_POINTER.into());
        }
        let unk: ITfTextInputProcessor = ZimeService.into();
        let hr = unsafe { unk.query(riid, ppvobject) };
        hr.ok()
    }

    fn LockServer(&self, _flock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    unsafe {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_POINTER;
        }
        *ppv = ptr::null_mut();
        if *rclsid != CLSID_TIP {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory.into();
        factory.query(riid, ppv)
    }
}

/// 返回 S_FALSE：不主动卸载（对象生命周期简单化，P0 足够）。
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

/// 给注册器用的：把「类标识 / Profile / 语言」常量导出成函数，避免两处各写一份。
#[no_mangle]
pub extern "system" fn zime_probe_ids(out: *mut GUID) {
    if out.is_null() {
        return;
    }
    unsafe {
        *out = CLSID_TIP;
        *out.add(1) = GUID_PROFILE;
    }
}

// 注册器运行时通过 CoCreateInstance 用的是常量；这里保留对未使用导入的引用检查
// （ITfInputProcessorProfileMgr / ITfCategoryMgr / CLSID_* 在 zime-ctl 中使用）。
#[allow(dead_code)]
fn _keep_imports(_: &ITfInputProcessorProfileMgr, _: &ITfCategoryMgr) {
    let _ = (CLSID_TF_InputProcessorProfiles, CLSID_TF_CategoryMgr, GUID_TFCAT_TIP_KEYBOARD);
}
