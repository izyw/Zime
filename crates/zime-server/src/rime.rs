//! librime 运行时封装：动态加载 `rime.dll`（不链接导入库，GNU 工具链也能调 MSVC 版 DLL），
//! 走仍被导出的旧式 C 接口（RimeInitialize / RimeProcessKey / RimeGetContext / RimeGetCommit …）。
//!
//! 采用「拼写驱动 + 增量同步」：探针每次上报完整拼写，这里把它与上一次拼写求公共前缀，
//! 删掉多余字符再追加新字符喂给同一个 Rime 会话——既保留整句/词频学习，又不用改协议为按键流。

#![allow(non_snake_case)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type Bool = c_int;
type SessionId = usize;

const XK_BACKSPACE: c_int = 0xff08;
const XK_PAGE_UP: c_int = 0xff55;
const XK_PAGE_DOWN: c_int = 0xff56;

#[repr(C)]
struct RimeTraits {
    data_size: c_int,
    shared_data_dir: *const c_char,
    user_data_dir: *const c_char,
    distribution_name: *const c_char,
    distribution_code_name: *const c_char,
    distribution_version: *const c_char,
    app_name: *const c_char,
    modules: *const *const c_char,
    min_log_level: c_int,
    log_dir: *const c_char,
    prebuilt_data_dir: *const c_char,
    staging_dir: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RimeComposition {
    length: c_int,
    cursor_pos: c_int,
    sel_start: c_int,
    sel_end: c_int,
    preedit: *const c_char,
}

#[repr(C)]
struct RimeCandidate {
    text: *const c_char,
    comment: *const c_char,
    reserved: *const c_void,
}

#[repr(C)]
struct RimeMenu {
    page_size: c_int,
    page_no: c_int,
    is_last_page: Bool,
    highlighted_candidate_index: c_int,
    num_candidates: c_int,
    candidates: *const RimeCandidate,
    select_keys: *const c_char,
}

#[repr(C)]
struct RimeContext {
    data_size: c_int,
    composition: RimeComposition,
    menu: RimeMenu,
    commit_text_preview: *const c_char,
    select_labels: *const *const c_char,
}

#[repr(C)]
struct RimeCommit {
    data_size: c_int,
    text: *const c_char,
}


type FnInitialize = unsafe extern "system" fn(*const RimeTraits);
type FnFinalize = unsafe extern "system" fn();
type FnCreateSession = unsafe extern "system" fn() -> SessionId;
type FnDestroySession = unsafe extern "system" fn(SessionId) -> Bool;
type FnProcessKey = unsafe extern "system" fn(SessionId, c_int, c_int) -> Bool;
type FnCommitComposition = unsafe extern "system" fn(SessionId) -> Bool;
type FnClearComposition = unsafe extern "system" fn(SessionId);
type FnGetCommit = unsafe extern "system" fn(SessionId, *mut RimeCommit) -> Bool;
type FnFreeCommit = unsafe extern "system" fn(*mut RimeCommit) -> Bool;
type FnGetContext = unsafe extern "system" fn(SessionId, *mut RimeContext) -> Bool;
type FnFreeContext = unsafe extern "system" fn(*mut RimeContext) -> Bool;
type FnSelectCandidateOnPage = unsafe extern "system" fn(SessionId, usize) -> Bool;
type FnSetOption = unsafe extern "system" fn(SessionId, *const c_char, Bool);
type FnGetOption = unsafe extern "system" fn(SessionId, *const c_char) -> Bool;
type FnSelectSchema = unsafe extern "system" fn(SessionId, *const c_char) -> Bool;
type FnGetCurrentSchema = unsafe extern "system" fn(SessionId, *mut c_char, usize) -> Bool;
type FnStartMaintenance = unsafe extern "system" fn(Bool);
type FnJoinMaintenance = unsafe extern "system" fn();

struct Fns {
    initialize: FnInitialize,
    finalize: FnFinalize,
    create_session: FnCreateSession,
    destroy_session: FnDestroySession,
    process_key: FnProcessKey,
    commit_composition: FnCommitComposition,
    clear_composition: FnClearComposition,
    get_commit: FnGetCommit,
    free_commit: FnFreeCommit,
    get_context: FnGetContext,
    free_context: FnFreeContext,
    select_candidate_on_page: FnSelectCandidateOnPage,
    set_option: FnSetOption,
    get_option: FnGetOption,
    select_schema: FnSelectSchema,
    get_current_schema: FnGetCurrentSchema,
    start_maintenance: FnStartMaintenance,
    join_maintenance: FnJoinMaintenance,
}

/// 一次查询的结果（候选 + 页码 + 预编辑文本）。
#[derive(Clone, Debug, Default)]
pub struct Candidates {
    pub items: Vec<String>,
    pub page_no: i32,
    pub is_last_page: bool,
    pub highlighted: i32,
    pub preedit: String,
    /// 引擎当前生效的每页候选数（menu.page_size）
    pub page_size: i32,
}

fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn load_sym(lib: HMODULE, name: &str) -> Result<unsafe extern "system" fn() -> isize, String> {
    let cname = CString::new(name).map_err(|e| e.to_string())?;
    match unsafe { GetProcAddress(lib, PCSTR(cname.as_ptr() as *const u8)) } {
        Some(f) => Ok(f),
        None => Err(format!("symbol not found: {}", name)),
    }
}

fn ctx_data_size() -> c_int {
    (std::mem::size_of::<RimeContext>() - std::mem::size_of::<c_int>()) as c_int
}

fn empty_context() -> RimeContext {
    unsafe {
        let mut c: RimeContext = std::mem::zeroed();
        c.data_size = ctx_data_size();
        c
    }
}

/// Initialize 需要的那些 C 字符串，存起来以便重载引擎时能再拼一次 RimeTraits。
/// CString 的缓冲区在堆上，结构体搬家不会让指针失效。
struct Owned {
    shared: CString,
    user: CString,
    log: CString,
    dist: CString,
    code: CString,
    ver: CString,
    app: CString,
}

impl Owned {
    fn traits(&self) -> RimeTraits {
        RimeTraits {
            data_size: (std::mem::size_of::<RimeTraits>() - std::mem::size_of::<c_int>()) as c_int,
            shared_data_dir: self.shared.as_ptr(),
            user_data_dir: self.user.as_ptr(),
            distribution_name: self.dist.as_ptr(),
            distribution_code_name: self.code.as_ptr(),
            distribution_version: self.ver.as_ptr(),
            app_name: self.app.as_ptr(),
            modules: std::ptr::null(),
            // WARNING 级：INFO 级引擎过程日志不再产出（实测 1 能压住启动 INFO 刷屏；2 反而触发）
            min_log_level: 1,
            log_dir: self.log.as_ptr(),
            prebuilt_data_dir: std::ptr::null(),
            staging_dir: std::ptr::null(),
        }
    }
}

pub struct Rime {
    lib: HMODULE,
    fns: Fns,
    session: SessionId,
    /// Initialize 参数（重载引擎要用）
    own: Owned,
    /// 引擎当前是否已 initialize（防重复 finalize）
    up: bool,
    /// 用户数据目录（写 default.custom.yaml 用）
    user: std::path::PathBuf,
    /// 共享数据目录（随包预编译 build 在这里：user/build 尚未生成时引擎先读它）
    shared: std::path::PathBuf,
    /// 与服务会话最近一次同步的拼写（小写）
    last: String,
    /// 是否开启用户词典学习：false 时受管 patch 里写 `translator/enable_user_dict: false`
    learn: bool,
}

impl Rime {
    /// 加载 `dll_path` 指向的 librime，初始化并创建会话。
    pub fn load(
        shared: &Path,
        user: &Path,
        log_dir: &Path,
        dll_path: &Path,
        schema: &str,
        emoji: bool,
        learn: bool,
    ) -> Result<Rime, String> {
        let wide: Vec<u16> = dll_path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let lib = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("LoadLibraryW({}) 失败: {}", dll_path.display(), e))?;

        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let raw = load_sym(lib, $name)?;
                unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(raw) }
            }};
        }
        let fns = Fns {
            initialize: sym!("RimeInitialize", FnInitialize),
            finalize: sym!("RimeFinalize", FnFinalize),
            create_session: sym!("RimeCreateSession", FnCreateSession),
            destroy_session: sym!("RimeDestroySession", FnDestroySession),
            process_key: sym!("RimeProcessKey", FnProcessKey),
            commit_composition: sym!("RimeCommitComposition", FnCommitComposition),
            clear_composition: sym!("RimeClearComposition", FnClearComposition),
            get_commit: sym!("RimeGetCommit", FnGetCommit),
            free_commit: sym!("RimeFreeCommit", FnFreeCommit),
            get_context: sym!("RimeGetContext", FnGetContext),
            free_context: sym!("RimeFreeContext", FnFreeContext),
            select_candidate_on_page: sym!("RimeSelectCandidateOnCurrentPage", FnSelectCandidateOnPage),
            set_option: sym!("RimeSetOption", FnSetOption),
            get_option: sym!("RimeGetOption", FnGetOption),
            select_schema: sym!("RimeSelectSchema", FnSelectSchema),
            get_current_schema: sym!("RimeGetCurrentSchema", FnGetCurrentSchema),
            start_maintenance: sym!("RimeStartMaintenance", FnStartMaintenance),
            join_maintenance: sym!("RimeJoinMaintenanceThread", FnJoinMaintenance),
        };

        let own = Owned {
            shared: CString::new(shared.to_string_lossy().as_ref()).map_err(|e| e.to_string())?,
            user: CString::new(user.to_string_lossy().as_ref()).map_err(|e| e.to_string())?,
            log: CString::new(log_dir.to_string_lossy().as_ref()).map_err(|e| e.to_string())?,
            dist: CString::new("Zime").unwrap(),
            code: CString::new("ZimeDev").unwrap(),
            ver: CString::new(env!("CARGO_PKG_VERSION")).unwrap(),
            app: CString::new("rime.zime").unwrap(),
        };
        let traits = own.traits();
        unsafe { (fns.initialize)(&traits) };

        let session = unsafe { (fns.create_session)() };
        if session == 0 {
            return Err("RimeCreateSession 返回 0".to_string());
        }
        // 关闭 Ascii 模式（确保中文输入）
        let c_ascii = CString::new("ascii_mode").unwrap();
        unsafe { (fns.set_option)(session, c_ascii.as_ptr(), 0) };

        let mut r = Rime {
            lib,
            fns,
            session,
            own,
            up: true,
            user: user.to_path_buf(),
            shared: shared.to_path_buf(),
            last: String::new(),
            learn,
        };
        // 选方案（rime_ice / double_pinyin / double_pinyin_mspy / double_pinyin_flypy）
        if !schema.is_empty() {
            r.select_schema(schema);
        }
        // 方案切换会重置开关，emoji 必须在选方案之后再设
        r.set_option("emoji", emoji);
        r.set_option("ascii_mode", false);
        Ok(r)
    }

    /// 设一个 rime 开关（如 ascii_mode / emoji / traditionalization）。
    pub fn set_option(&mut self, name: &str, on: bool) {
        if let Ok(c) = CString::new(name) {
            unsafe { (self.fns.set_option)(self.session, c.as_ptr(), on as Bool) };
        }
    }

    /// 读一个 rime 开关的当前值（诊断用）。
    pub fn get_option(&mut self, name: &str) -> bool {
        match CString::new(name) {
            Ok(c) => unsafe { (self.fns.get_option)(self.session, c.as_ptr()) != 0 },
            Err(_) => false,
        }
    }

    /// 切换输入方案；成功返回 true。
    pub fn select_schema(&mut self, id: &str) -> bool {
        self.clear();
        let Ok(c) = CString::new(id) else {
            return false;
        };
        let ok = unsafe { (self.fns.select_schema)(self.session, c.as_ptr()) != 0 };
        self.last.clear();
        ok
    }

    /// 当前方案 id（给日志与设置界面核对用）。
    pub fn current_schema(&mut self) -> String {
        let mut buf = [0i8; 128];
        let ok = unsafe { (self.fns.get_current_schema)(self.session, buf.as_mut_ptr(), buf.len()) } != 0;
        if !ok {
            return String::new();
        }
        let bytes: Vec<u8> = buf
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn key(&mut self, keycode: c_int) -> bool {
        unsafe { (self.fns.process_key)(self.session, keycode, 0) != 0 }
    }

    /// 取走未读 commit（如有）并释放。
    fn drain_commit(&mut self) -> Option<String> {
        let mut commit = RimeCommit {
            data_size: (std::mem::size_of::<RimeCommit>() - std::mem::size_of::<c_int>()) as c_int,
            text: std::ptr::null(),
        };
        let ok = unsafe { (self.fns.get_commit)(self.session, &mut commit) } != 0;
        if !ok {
            return None;
        }
        let text = cstr(commit.text);
        unsafe {
            let _ = (self.fns.free_commit)(&mut commit);
        }
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    /// 把 Rime 会话状态同步到给定拼写（增量：退格 + 追加）。
    pub fn sync(&mut self, spelling: &str) {
        let sp = spelling.to_ascii_lowercase();
        if sp == self.last {
            return;
        }
        let common = self
            .last
            .bytes()
            .zip(sp.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let back = self.last.len() - common;
        for _ in 0..back {
            self.key(XK_BACKSPACE);
            let _ = self.drain_commit();
        }
        for b in sp.bytes().skip(common) {
            self.key(b as c_int);
            let _ = self.drain_commit();
        }
        self.last = sp;
    }

    fn read_context_raw(&mut self) -> Candidates {
        let mut ctx = empty_context();
        if unsafe { (self.fns.get_context)(self.session, &mut ctx) } == 0 {
            return Candidates::default();
        }
        let mut out = Candidates::default();
        out.preedit = cstr(ctx.composition.preedit);
        if out.preedit.is_empty() {
            out.preedit = cstr(ctx.commit_text_preview);
        }
        let menu = &ctx.menu;
        out.page_no = menu.page_no;
        out.page_size = menu.page_size;
        out.is_last_page = menu.is_last_page != 0;
        out.highlighted = menu.highlighted_candidate_index;
        if menu.num_candidates > 0 && !menu.candidates.is_null() {
            let slice = unsafe { std::slice::from_raw_parts(menu.candidates, menu.num_candidates as usize) };
            for c in slice {
                out.items.push(cstr(c.text));
            }
        }
        unsafe {
            let _ = (self.fns.free_context)(&mut ctx);
        }
        out
    }

    pub fn candidates(&mut self, spelling: &str) -> Candidates {
        self.sync(spelling);
        self.read_context_raw()
    }

    /// 翻页（不改拼写）：forward=true 下一页，否则上一页。
    pub fn flip(&mut self, forward: bool) -> Candidates {
        let _ = self.drain_commit();
        self.key(if forward { XK_PAGE_DOWN } else { XK_PAGE_UP });
        let _ = self.drain_commit();
        self.read_context_raw()
    }

    /// 选第 index 个候选并提交，返回 (上屏文本, 剩余拼写)。
    ///
    /// 两种结果：
    /// - 完整提交：选中词覆盖整串输入 → 上屏文本 + None；
    /// - 部分提交（如 `telangpu` 选「特」）：Rime 把已选前缀和剩余输入留在组合里，
    ///   预编辑显示成「特lang pu」→ 上屏「特」+ 剩余拼写「langpu」（去掉音节间空格），
    ///   不调用 CommitComposition，保留剩余组合，并把 `self.last` 同步为剩余拼写。
    ///
    pub fn commit_ex(&mut self, spelling: &str, index: usize) -> (Option<String>, Option<String>) {
        self.sync(spelling);
        // RimeSelectCandidateOnCurrentPage 选中后会直接产生 commit 或等待 CommitComposition
        let ok = unsafe { (self.fns.select_candidate_on_page)(self.session, index) } != 0;
        if !ok {
            return (None, None);
        }
        let text = self.drain_commit();
        if let Some(t) = text {
            self.last.clear();
            return (Some(t), None);
        }
        // 未直接拿到 commit：先看是不是部分提交（预编辑 = 已上屏前缀 + 剩余 ASCII 拼写）
        let c = self.read_context_raw();
        let pre = c.preedit;
        let cut = pre
            .char_indices()
            .find(|(_, ch)| ch.is_ascii_alphabetic())
            .map(|(i, _)| i);
        if let Some(i) = cut {
            let prefix = pre[..i].trim_end().to_string();
            let rest: String = pre[i..]
                .chars()
                .filter(|ch| ch.is_ascii_alphabetic())
                .map(|ch| ch.to_ascii_lowercase())
                .collect();
            if !prefix.is_empty() && !rest.is_empty() && !prefix.is_ascii() && !c.items.is_empty() {
                // librime 会把已选前缀留在待提交缓冲里，下次任何提交都会被拼到前面。
                // 这里先强制结束组合把缓冲冲掉（文本丢弃，我们自己已经拿到前缀），
                // 再把 last 清空：之后按剩余拼写重新输入一遍，状态干净、候选与 CAND 一致。
                unsafe { (self.fns.commit_composition)(self.session) };
                let flushed = self.drain_commit();
                self.last.clear();
                crate::log(&format!(
                    "RIME partial commit prefix={:?} rest={:?} flushed={:?}",
                    prefix, rest, flushed
                ));
                return (Some(prefix), Some(rest));
            }
        }
        // 不是部分提交：强制结束组合取走提交文本
        unsafe { (self.fns.commit_composition)(self.session) };
        let t2 = self.drain_commit();
        if t2.is_some() {
            self.last.clear();
        }
        (t2, None)
    }

    /// 不学词的选词：只在该学词时走 `commit_ex`；不该学时走这里。
    ///
    /// librime 1.19（及 1.18）已经没有 `private_mode` 开关，学词挂在 `Memory::OnCommit`（监听
    /// `Context::commit_notifier`）：
    /// - 选中整串候选时 librime 会直接提交并学词（记进待定事务），这里立刻补一个
    ///   空组合退格键触发 `Memory::OnUnhandledKey → DiscardSession`，回滚整笔事务，
    ///   等于没学；文本原样返回。
    /// - 部分提交（如 zhongguoren 选「中国」）选中本身不提交，按预编辑拆出前缀与剩余
    ///   拼写后走清空组合（`AbortComposition`，不触发 commit 事件），也不会把
    ///   「中国人」这类补全串学进词库；返回 `(Some("中国"), Some("ren"))`。
    pub fn commit_quiet(&mut self, spelling: &str, index: usize) -> (Option<String>, Option<String>) {
        self.sync(spelling);
        let ok = unsafe { (self.fns.select_candidate_on_page)(self.session, index) } != 0;
        if !ok {
            return (None, None);
        }
        // 选中完整覆盖整串输入的候选时 librime 会直接提交：这次提交的学词被记进用户词典
        // 的待定事务（leveldb transaction）。立刻补一个「空组合下的退格」——librime 的
        // `Memory::OnUnhandledKey` 会把它当成「撤销上一次提交」调 `DiscardSession`
        // （`AbortTransaction`，3 秒内有效），把刚写入的用户词条/词频整笔回滚。
        if let Some(t) = self.drain_commit() {
            let consumed = self.key(XK_BACKSPACE);
            let _ = self.drain_commit();
            self.last.clear();
            crate::log(&format!(
                "RIME quiet direct-commit {:?} #{:?} -> {:?} undo_bksp={}",
                spelling, index, t, consumed as u8
            ));
            return (Some(t), None);
        }
        let c = self.read_context_raw();
        let pre = c.preedit;
        let cut = pre
            .char_indices()
            .find(|(_, ch)| ch.is_ascii_alphabetic())
            .map(|(i, _)| i);
        let mut prefix = String::new();
        let mut rest = String::new();
        if let Some(i) = cut {
            prefix = pre[..i].trim_end().to_string();
            rest = pre[i..]
                .chars()
                .filter(|ch| ch.is_ascii_alphabetic())
                .map(|ch| ch.to_ascii_lowercase())
                .collect();
        }
        // 清空组合（AbortComposition，不是 Commit）→ 不触发 commit 事件 → 不学词
        self.clear();
        if !prefix.is_empty() && !rest.is_empty() && !prefix.is_ascii() {
            (Some(prefix), Some(rest))
        } else {
            (None, None)
        }
    }

    /// 兼容旧调用：只要上屏文本（默认按当前会话行为，允许学习）。
    #[allow(dead_code)]
    pub fn commit(&mut self, spelling: &str, index: usize) -> Option<String> {
        self.commit_ex(spelling, index).0
    }

    /// 标点键交给 Rime 的 punctuator 映射（按 ascii_mode / ascii_punct / full_shape 开关决定中文/英文/全半角）。
    /// `keysym` 是字符 ASCII 码（如 ',' 0x2C、'?' 0x3F）。返回应上屏的文本；None 表示 Rime 不接这个键。
    pub fn punct(&mut self, keysym: c_int) -> Option<String> {
        self.clear();
        let consumed = self.key(keysym);
        let text = self.drain_commit();
        self.last.clear();
        crate::log(&format!(
            "RIME punct keysym=0x{:X} consumed={} -> {:?}",
            keysym, consumed, text
        ));
        text
    }

    /// 取消/失活：清空组合。
    pub fn clear(&mut self) {
        unsafe { (self.fns.clear_composition)(self.session) };
        let _ = self.drain_commit();
        self.last.clear();
    }

    /// 仅供调试：当前拼写对应的预编辑/候选快照。
    #[allow(dead_code)]
    pub fn peek(&mut self) -> Candidates {
        self.read_context_raw()
    }

    /// 引擎当前生效的每页候选数（menu.page_size）。无组合时候选为空、但该字段仍有效。
    pub fn page_size(&mut self) -> i32 {
        self.read_context_raw().page_size
    }

    /// 设置每页候选数。
    ///
    /// `menu/page_size` 属于方案配置，librime 没给运行时 setter。三条路都试过：
    /// 维护线程隔次静默跳过（同进程还可能崩）、DeployConfigFile 因为版本号判定直接
    /// 返回 false。最后走「改配置 + 改部署产物 + 重载引擎」：
    /// ① 源码 patch 两个文件（`default.custom.yaml`、`<方案>.custom.yaml`），
    ///    保证以后任何一次完整部署出来的还是这个值；
    /// ② 直接对齐 `build/<方案>.schema.yaml` 里那行 `menu.page_size`——它就是部署结果，
    ///    而且是全文件唯一一处，改它比让 librime 重新部署快两个数量级；
    /// ③ 重载引擎，让内存里的 schema 对象重新读盘，再把方案与开关恢复回去。
    pub fn set_page_size(&mut self, n: i32, fuzzy: &[String]) -> Result<(), String> {
        let n = n.clamp(1, 10);
        let schema = self.current_schema();
        // 重建会丢开关，先记下来
        let opts = self.saved_options();

        // ① 源码 patch（全局 + 当前方案各一份；已有模糊音时把代数表一起带上）
        let algebra = self.algebra_with_fuzzy(&schema, fuzzy);
        self.write_page_patch(&schema, n, algebra.as_deref())?;

        // ② 放掉引擎再改产物：产物文件正被引擎读着，先松手
        self.stop();
        // 全新安装时 rime\user 是空的，还没有 build 目录（引擎先用的是随包预编译的
        // rime\shared\build）。要改每页候选数就得先把用户 build 建出来：在子进程里完整
        // 部署一次，补丁里的 page_size 会被一起编进 build；否则 read_dir(user\build)
        // 直接报「系统找不到指定的路径」。部署失败也不能把引擎丢在 stop() 状态。
        let mut step: Result<usize, String> = Ok(0);
        if !self.user.join("build").is_dir() {
            if let Err(e) = deploy_in_child(&schema) {
                step = Err(e);
            }
        }
        if step.is_ok() {
            step = self.apply_build_page_size(n);
        }

        // ③ 重载并恢复（无论 ② 成败都要把引擎拉回来）
        let back = self.restart();
        if !schema.is_empty() {
            self.select_schema(&schema);
        }
        for (name, on) in opts {
            self.set_option(name, on);
        }
        back?;
        step?;

        if self.deployed_page_size(&schema) != Some(n) {
            return Err(format!(
                "产物未生效（build 里仍是 {:?}）",
                self.deployed_page_size(&schema)
            ));
        }
        Ok(())
    }

    /// 记下会被引擎重建冲掉的六个开关。
    fn saved_options(&mut self) -> [(&'static str, bool); 6] {
        [
            ("emoji", self.get_option("emoji")),
            ("ascii_mode", self.get_option("ascii_mode")),
            ("full_shape", self.get_option("full_shape")),
            ("ascii_punct", self.get_option("ascii_punct")),
            ("traditionalization", self.get_option("traditionalization")),
            ("simplification", self.get_option("simplification")),
        ]
    }

    /// 设置模糊音：重写当前方案的 speller/algebra 补丁 → 子进程完整部署 → 重载引擎。
    ///
    /// 模糊音在 Rime 里只能通过拼写代数（speller/algebra）表达，改代数必须重新编译棱镜，
    /// 所以这一步走「`--deploy` 子进程」（新鲜进程里 RimeStartMaintenance 才可靠）。
    /// 目前仅全拼（rime_ice）方案支持；双拼的代数表是键位折叠后的规则，不能直接叠加。
    pub fn set_fuzzy(&mut self, codes: &[String], page: i32) -> Result<(), String> {
        let schema = self.current_schema();
        if schema != "rime_ice" {
            return Err("模糊音目前仅支持「全拼」方案".to_string());
        }
        let rules = fuzzy_rules(codes);
        let opts = self.saved_options();
        // 空规则＝显式清空受管块里的代数表；非空＝覆盖（None 语义是「保留旧块代数」）
        let mut all = rules.clone();
        if !all.is_empty() {
            all.extend(self.base_algebra(&schema)?);
        }
        self.write_page_patch(&schema, page.clamp(1, 10), Some(all.as_slice()))?;
        // 放掉引擎读写冲突，再在全新子进程里部署（会重写 build/ 产物）
        self.stop();
        let deploy = deploy_in_child(&schema);
        let back = self.restart();
        if !schema.is_empty() {
            self.select_schema(&schema);
        }
        for (name, on) in opts {
            self.set_option(name, on);
        }
        back?;
        deploy?;
        if !rules.is_empty() {
            let built = std::fs::read_to_string(
                self.user.join("build").join(format!("{}.schema.yaml", schema)),
            )
            .unwrap_or_default();
            if !built.contains(&rules[0]) {
                return Err("部署没有生效（产物里没有模糊规则）".to_string());
            }
        }
        Ok(())
    }

    /// 开 / 关用户词典学习：重写受管 patch（`translator/enable_user_dict: false`）→ 子进程部署 → 重载引擎。
    /// 关闭时引擎不再把新选的词写进用户词库（custom_phrase 等次要 translator 本来就不学习）。
    pub fn set_learn(&mut self, learn: bool, page: i32) -> Result<(), String> {
        if self.learn == learn {
            return Ok(());
        }
        let schema = self.current_schema();
        let opts = self.saved_options();
        let old = self.learn;
        self.learn = learn;
        // 保留受管块里的代数表（传 None）
        if let Err(e) = self.write_page_patch(&schema, page.clamp(1, 10), None) {
            self.learn = old;
            return Err(e);
        }
        self.stop();
        let deploy = deploy_in_child(&schema);
        let back = self.restart();
        if !schema.is_empty() {
            self.select_schema(&schema);
        }
        for (name, on) in opts {
            self.set_option(name, on);
        }
        if let Err(e) = back.and(deploy) {
            self.learn = old;
            return Err(e);
        }
        // 验证部署产物：关闭时 build/<方案>.schema.yaml 的 translator 段必须有 enable_user_dict: false
        let off = self.deployed_learn_off(&schema);
        if !learn && !off {
            self.learn = old;
            return Err("部署没有生效（产物里 translator 仍开启用户词典）".to_string());
        }
        if learn && off {
            self.learn = old;
            return Err("部署没有生效（产物里 translator 仍关闭用户词典）".to_string());
        }
        Ok(())
    }

    /// 从部署产物 `<用户目录>/build/<方案>.schema.yaml` 看 translator 段的 `enable_user_dict` 是否被关掉。
    /// 只认顶层 `translator:` 段（缩进 0），不会把 melt_eng / cn_en 的 enable_user_dict 数进来。
    fn deployed_learn_off(&self, schema: &str) -> bool {
        let p = self.user.join("build").join(format!("{}.schema.yaml", schema));
        let Ok(src) = std::fs::read_to_string(p) else {
            return false;
        };
        let mut in_tr = false;
        for raw in src.lines() {
            let line = raw.trim_end();
            let t = line.trim_start();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let indent = line.len() - t.len();
            if indent == 0 {
                in_tr = t.starts_with("translator:");
                continue;
            }
            if !in_tr {
                continue;
            }
            if let Some(v) = t.strip_prefix("enable_user_dict:") {
                let v = v.split('#').next().unwrap_or("").trim();
                return v.eq_ignore_ascii_case("false");
            }
        }
        false
    }

    /// 放掉引擎 → 执行 `f`（比如跑一次 `--sync` 子进程）→ 重建引擎并恢复方案与开关。
    /// 无论 `f` 成败都会把引擎拉回来；`f` 的错误原样上抛。
    pub fn with_suspended<T>(&mut self, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let schema = self.current_schema();
        let opts = self.saved_options();
        self.stop();
        let res = f();
        let back = self.restart();
        if !schema.is_empty() {
            self.select_schema(&schema);
        }
        for (name, on) in opts {
            self.set_option(name, on);
        }
        back?;
        res
    }

    /// 读共享目录 `<方案>.schema.yaml` 里 `speller.algebra` 的现有规则（不含注释）。
    fn base_algebra(&self, schema: &str) -> Result<Vec<String>, String> {
        let shared_owned = self.own.shared.to_string_lossy().into_owned();
        let shared = std::path::Path::new(shared_owned.as_str());
        let path = shared.join(format!("{}.schema.yaml", schema));
        let src = std::fs::read_to_string(&path).map_err(|e| format!("读不到 {}: {}", path.display(), e))?;
        let mut out = Vec::new();
        let mut in_speller = false;
        let mut in_alg = false;
        let mut alg_indent = 0usize;
        for raw in src.lines() {
            let line = raw.trim_end();
            let t = line.trim_start();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let indent = line.len() - t.len();
            if indent == 0 {
                in_speller = t.starts_with("speller:");
                in_alg = false;
                continue;
            }
            if !in_speller {
                continue;
            }
            if !in_alg {
                if t.starts_with("algebra:") {
                    in_alg = true;
                    alg_indent = indent;
                }
                continue;
            }
            if indent <= alg_indent {
                in_alg = false;
                continue;
            }
            if let Some(rest) = t.strip_prefix("- ") {
                let rule = rest.split('#').next().unwrap_or("").trim();
                if !rule.is_empty() {
                    out.push(rule.to_string());
                }
            }
        }
        if out.is_empty() {
            return Err(format!("{} 里没找到 speller/algebra 规则", schema));
        }
        Ok(out)
    }

    /// 模糊音 + 基础代数表；没开模糊音或读不到基础表时返回 None（表示不写 algebra 补丁）。
    fn algebra_with_fuzzy(&self, schema: &str, codes: &[String]) -> Option<Vec<String>> {
        let rules = fuzzy_rules(codes);
        if rules.is_empty() {
            return None;
        }
        let base = self.base_algebra(schema).ok()?;
        let mut all = rules;
        all.extend(base);
        Some(all)
    }

    /// 把所有 `build/<方案>.schema.yaml` 里的 `menu.page_size` 改成 n，返回改动文件数。
    /// 保留原缩进与换行风格，只动这一行的值。
    fn apply_build_page_size(&self, n: i32) -> Result<usize, String> {
        let dir = self.user.join("build");
        let rd = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
        let mut touched = 0usize;
        for ent in rd {
            let path = ent.map_err(|e| e.to_string())?.path();
            let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if !name.ends_with(".schema.yaml") {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else { continue };
            let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
            let mut out = String::with_capacity(src.len() + 8);
            let mut changed = false;
            for line in src.lines() {
                let t = line.trim_start();
                if t.starts_with("page_size:") {
                    let indent = &line[..line.len() - t.len()];
                    out.push_str(indent);
                    out.push_str(&format!("page_size: {}", n));
                    out.push_str(eol);
                    if t != format!("page_size: {}", n) {
                        changed = true;
                    }
                } else {
                    out.push_str(line);
                    out.push_str(eol);
                }
            }
            if out != src {
                std::fs::write(&path, out).map_err(|e| e.to_string())?;
                touched += 1;
            } else if changed {
                touched += 1;
            }
        }
        Ok(touched)
    }

    /// 放掉引擎（销毁会话 + finalize），失败安全：重复调用不会二次 finalize。
    fn stop(&mut self) {
        if !self.up {
            return;
        }
        unsafe {
            if self.session != 0 {
                let _ = (self.fns.destroy_session)(self.session);
                self.session = 0;
            }
            (self.fns.finalize)();
        }
        self.up = false;
    }

    /// 重载引擎：finalize → initialize → 建新会话。
    /// ms 里的 schema 对象是初始化时从 build 读的，部署换过产物就必须重来一遍。
    fn restart(&mut self) -> Result<(), String> {
        self.stop();
        let traits = self.own.traits();
        unsafe { (self.fns.initialize)(&traits) };
        self.up = true;
        self.session = unsafe { (self.fns.create_session)() };
        if self.session == 0 {
            return Err("重建会话失败".to_string());
        }
        self.last.clear();
        Ok(())
    }

    /// 从部署产物 `<用户目录>/build/<方案>.schema.yaml` 里读真正生效的每页候选数。
    /// 比对它而不是比对配置文件，是因为「写进去」与「部署生效」是两件事。
    /// 当前实际生效的部署产物里的每页候选数：优先用户 build，没有时回退随包 shared\build。
    /// 空组合时 `page_size()` 可能读到 0，启动同步以磁盘产物为准更可靠。
    pub fn effective_page_size(&self, schema: &str) -> Option<i32> {
        fn read(p: std::path::PathBuf) -> Option<i32> {
            let s = std::fs::read_to_string(p).ok()?;
            s.lines().find_map(|line| {
                let t = line.trim();
                let v = t.strip_prefix("page_size:")?;
                v.trim().parse::<i32>().ok()
            })
        }
        if schema.is_empty() {
            return None;
        }
        let name = format!("{}.schema.yaml", schema);
        read(self.user.join("build").join(&name))
            .or_else(|| read(self.shared.join("build").join(&name)))
    }

    fn deployed_page_size(&self, schema: &str) -> Option<i32> {
        let p = self.user.join("build").join(format!("{}.schema.yaml", schema));
        let s = std::fs::read_to_string(p).ok()?;
        for line in s.lines() {
            if let Some(v) = line.trim().strip_prefix("page_size:") {
                return v.trim().parse().ok();
            }
        }
        None
    }

    /// 把 `menu/page_size` 写进 patch 段：`default.custom.yaml`（全局）+ `<方案>.custom.yaml`。
    ///
    /// 两份都写是因为 rime 的部署是分级的：全局 patch 先刷新 `build/default.yaml`，
    /// 方案产物要等下一轮部署才认到；写进方案自己的 custom，方案产物一次就重建到位。
    fn write_page_patch(&self, schema: &str, n: i32, algebra: Option<&[String]>) -> Result<(), String> {
        std::fs::create_dir_all(&self.user).map_err(|e| e.to_string())?;
        // 代数表只写进方案自己的 custom，避免污染其它方案
        self.write_one_patch("default.custom.yaml", n, None)?;
        if !schema.is_empty() {
            self.write_one_patch(&format!("{}.custom.yaml", schema), n, algebra)?;
        }
        Ok(())
    }

    /// 单个 patch 文件的合并写入：只动受管块（菜单每页数 / 拼写代数表 / 用户词典学习开关）。
    /// 用户自己加的其它 patch（方案、快捷键…）原样保留，
    /// 不会因为改个候选数就把别人的配置冲掉。
    ///
    /// `algebra` 语义：`Some(非空)`＝覆盖代数表；`Some(空)`＝清空；`None`＝保留旧受管块里的代数表
    /// （改每页候选数 / 学习开关时不会把模糊音配置弄丢）。
    fn write_one_patch(&self, name: &str, n: i32, algebra: Option<&[String]>) -> Result<(), String> {
        use std::io::Write;
        let path = self.user.join(name);
        let old = std::fs::read_to_string(&path).unwrap_or_default();

        // 过滤掉旧的本项（含不同版本留下的标记/注释），其余行保持原顺序与缩进
        let mut lines: Vec<String> = Vec::new();
        let mut old_block_alg: Vec<String> = Vec::new();
        let mut in_block = false;
        let mut old_alg = false;
        let mut skip_algebra = false;
        for line in old.lines() {
            let t = line.trim();
            if t.starts_with("# >>> Zime") {
                in_block = true;
                old_alg = false;
                skip_algebra = false;
                continue;
            }
            if in_block {
                if t.starts_with("# <<< Zime") {
                    in_block = false;
                } else if t.starts_with("speller/algebra:") {
                    old_alg = true;
                } else if old_alg {
                    if let Some(r) = t.strip_prefix("- ") {
                        let r = r.trim();
                        if !r.is_empty() {
                            old_block_alg.push(r.to_string());
                        }
                    } else {
                        old_alg = false;
                    }
                }
                continue;
            }
            if skip_algebra {
                // 旧式 algebra 的列表项跟随上一行的 speller/algebra: 一起删掉
                if line.starts_with("    - ") {
                    continue;
                }
                skip_algebra = false;
            }
            if t.starts_with("menu/page_size:") || t == "# Zime: menu/page_size" {
                continue;
            }
            // rime_ice 的纠错开关由 Zime 统一维护（写进受管块），旧位置的行一并清掉
            if name == "rime_ice.custom.yaml" && t.starts_with("translator/enable_correction:") {
                continue;
            }
            // 旧版放在 patch 段里的 speller/algebra 列表（没有标记块时按缩进识别）
            if t.starts_with("speller/algebra:") && line.starts_with("  ") {
                skip_algebra = true;
                continue;
            }
            lines.push(line.to_string());
        }

        // 生成我们管理的块：菜单每页数 +（关闭学习时）用户词典开关 +（可选）拼写代数表
        let mut block: Vec<String> = Vec::new();
        block.push("  # >>> Zime（由 Zime 设置界面维护，请勿手改本块）".to_string());
        block.push(format!("  menu/page_size: {}", n));
        if !self.learn {
            block.push("  translator/enable_user_dict: false".to_string());
        }
        if name == "rime_ice.custom.yaml" {
            block.push("  translator/enable_correction: true".to_string());
        }
        let rules: Option<Vec<String>> = match algebra {
            Some(r) if !r.is_empty() => Some(r.to_vec()),
            Some(_) => None,
            None if !old_block_alg.is_empty() => Some(old_block_alg.clone()),
            None => None,
        };
        if let Some(rules) = rules {
            block.push("  speller/algebra:".to_string());
            for r in rules {
                block.push(format!("    - {}", r));
            }
        }
        block.push("  # <<< Zime".to_string());

        match lines.iter().position(|l| l.trim() == "patch:") {
            Some(i) => {
                lines.splice(i + 1..i + 1, block);
            }
            None => {
                if !lines.is_empty() {
                    lines.push(String::new());
                }
                lines.push("patch:".to_string());
                lines.extend(block);
            }
        }
        let text = format!("{}\n", lines.join("\n"));
        if text == old {
            return Ok(());
        }
        let mut f = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// 模糊音规则代码 → Rime 拼写代数派生规则。
/// 细项可单独勾选（如只认 zh→z 或只认 en→eng）；同时兼容旧档位代码
/// （zcs / nl / fh / ng），展开为对应细项，老配置不必迁移也能继续生效。
fn fuzzy_derive(code: &str) -> &'static [&'static str] {
    match code {
        // 对称档（设置界面现在只勾这一组，勾一次双向生效）
        "zh=z" => &["derive/^zh/z/", "derive/^z([^h])/zh$1/", "derive/^z$/zh/"],
        "ch=c" => &["derive/^ch/c/", "derive/^c([^h])/ch$1/", "derive/^c$/ch/"],
        "sh=s" => &["derive/^sh/s/", "derive/^s([^h])/sh$1/", "derive/^s$/sh/"],
        "n=l" => &["derive/^n/l/", "derive/^l/n/"],
        "f=h" => &["derive/^f/h/", "derive/^h/f/"],
        "an=ang" => &["derive/an$/ang/", "derive/ang$/an/"],
        "en=eng" => &["derive/en$/eng/", "derive/eng$/en/"],
        "in=ing" => &["derive/in$/ing/", "derive/ing$/in/"],
        // 旧版单向细项（保留兼容，老配置读出来仍可用）
        "zh-z" => &["derive/^zh/z/"],
        "ch-c" => &["derive/^ch/c/"],
        "sh-s" => &["derive/^sh/s/"],
        "z-zh" => &["derive/^z([^h])/zh$1/", "derive/^z$/zh/"],
        "c-ch" => &["derive/^c([^h])/ch$1/", "derive/^c$/ch/"],
        "s-sh" => &["derive/^s([^h])/sh$1/", "derive/^s$/sh/"],
        // 鼻音 / 边音、唇齿音 / 舌根音
        "n-l" => &["derive/^n/l/"],
        "l-n" => &["derive/^l/n/"],
        "f-h" => &["derive/^f/h/"],
        "h-f" => &["derive/^h/f/"],
        // 前鼻音 / 后鼻音（an-ang 同时覆盖 ian/iang、uan/uang）
        "an-ang" => &["derive/an$/ang/"],
        "ang-an" => &["derive/ang$/an/"],
        "en-eng" => &["derive/en$/eng/"],
        "eng-en" => &["derive/eng$/en/"],
        "in-ing" => &["derive/in$/ing/"],
        "ing-in" => &["derive/ing$/in/"],
        // 旧档位（整组）：保持与 V1.0 初版一致的模糊范围
        "zcs" => &[
            "derive/^zh/z/",
            "derive/^ch/c/",
            "derive/^sh/s/",
            "derive/^z([^h])/zh$1/",
            "derive/^z$/zh/",
            "derive/^c([^h])/ch$1/",
            "derive/^c$/ch/",
            "derive/^s([^h])/sh$1/",
            "derive/^s$/sh/",
        ],
        "nl" => &["derive/^n/l/", "derive/^l/n/"],
        "fh" => &["derive/^f/h/", "derive/^h/f/"],
        "ng" => &[
            "derive/an$/ang/",
            "derive/ang$/an/",
            "derive/en$/eng/",
            "derive/eng$/en/",
            "derive/in$/ing/",
            "derive/ing$/in/",
        ],
        _ => &[],
    }
}

/// 该模糊音代码是否受支持（细项或旧档位）。
pub fn fuzzy_code_known(code: &str) -> bool {
    !fuzzy_derive(code).is_empty()
}

/// 规则代码（细项或旧档位）→ 规则列表（去重、保序）。
pub fn fuzzy_rules(codes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in codes {
        for r in fuzzy_derive(c.trim()) {
            if !out.iter().any(|x| x == r) {
                out.push(r.to_string());
            }
        }
    }
    out
}

/// 老用户升级后自动补齐 rime_ice 的纠错开关并重新部署。
/// 配置文件已带开关且部署产物里已生效时什么都不做（避免每次启动都触发重部署）。
pub fn ensure_correction(user: &Path, schema: &str) {
    if schema != "rime_ice" {
        return;
    }
    let custom = user.join("rime_ice.custom.yaml");
    let old = std::fs::read_to_string(&custom).unwrap_or_default();
    let has_line = old
        .lines()
        .any(|l| l.trim().starts_with("translator/enable_correction:"));
    if !has_line {
        let mut lines: Vec<String> = old.lines().map(|s| s.to_string()).collect();
        let line = "  translator/enable_correction: true".to_string();
        match lines.iter().position(|l| l.trim() == "patch:") {
            Some(i) => {
                lines.insert(i + 1, line);
            }
            None => {
                if !lines.is_empty() {
                    lines.push(String::new());
                }
                lines.push("patch:".to_string());
                lines.push(line);
            }
        }
        let text = format!("{}\n", lines.join("\n"));
        let _ = std::fs::create_dir_all(user);
        if let Err(e) = std::fs::write(&custom, text) {
            crate::log(&format!("CORRECT patch write fail: {}", e));
            return;
        }
        crate::log("CORRECT enable_correction added to rime_ice.custom.yaml");
    }
    let built = user.join("build").join(format!("{}.schema.yaml", schema));
    let ok = std::fs::read_to_string(&built)
        .map(|s| s.lines().any(|l| l.trim() == "enable_correction: true"))
        .unwrap_or(false);
    if !ok {
        match deploy_in_child(schema) {
            Ok(()) => crate::log("CORRECT deploy rime_ice ok"),
            Err(e) => crate::log(&format!("CORRECT deploy rime_ice fail: {}", e)),
        }
    }
}

/// 在全新子进程里完整部署一次（`zime-server --deploy <方案>`）。
/// 同进程调 RimeStartMaintenance 不可靠（隔次静默跳过甚至崩），子进程里第一次调用才稳。
fn deploy_in_child(schema: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let st = std::process::Command::new(exe)
        .arg("--deploy")
        .arg(schema)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .status()
        .map_err(|e| e.to_string())?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("部署子进程失败（{:?}）", st.code()))
    }
}

/// 离线部署：在全新进程里初始化引擎 → 触发一次部署 → 退出。
///
/// 为什么必须在子进程：`RimeStartMaintenance` 在同一进程里状态很脏（第二次起
/// 静默不干活，再配合已建会话还可能崩），但在刚初始化的进程里第一次调用是可靠的。
/// 部署是重活、也只在用户改设置时发生，多起一个进程完全可以接受。
pub fn deploy_offline(
    shared: &Path,
    user: &Path,
    log_dir: &Path,
    dll_path: &Path,
    schema: &str,
) -> Result<(), String> {
    // 选方案只是为了让初始化路径和正式运行一致，部署本身与方案无关
    let r = Rime::load(shared, user, log_dir, dll_path, schema, false, true)?;
    // 传入 1（full_check = true）：全量检查。传 0 时，如果 default.custom.yaml 没变，
    // 第二次部署可能被判定为「无需重建」而跳过，<方案>.custom.yaml 里删掉的代数表不会生效。
    unsafe { (r.fns.start_maintenance)(1) };
    unsafe { (r.fns.join_maintenance)() };
    Ok(())
}

/// 在全新子进程里跑一次用户数据同步（`zime-server --sync`）。
/// 必须在子进程、且主服务先把引擎 stop 掉：userdb 是 LevelDB 独占锁，
/// 而 `RimeSyncUserData` 需要的 levers 模块只有独立进程加载 `deployer` 才带得上
/// （主服务的默认模块没有 levers，调用会报 unknown deployment task）。
pub fn sync_in_child() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let st = std::process::Command::new(exe)
        .arg("--sync")
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .status()
        .map_err(|e| e.to_string())?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("同步子进程失败（{:?}）", st.code()))
    }
}

type FnSyncUserData = unsafe extern "system" fn() -> Bool;

/// 离线同步：在刚初始化的进程里（只加载 `deployer` 模块：core + dict + levers）
/// 调 `RimeSyncUserData()`（备份配置 + 合并各同步目录的 userdb 快照 → 再把本地 userdb 备份成快照）。
/// 不建会话、不选方案，几十毫秒完成。
pub fn sync_offline(
    shared: &Path,
    user: &Path,
    log_dir: &Path,
    dll_path: &Path,
) -> Result<(), String> {
    let wide: Vec<u16> = dll_path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let lib = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
        .map_err(|e| format!("LoadLibraryW({}) 失败: {}", dll_path.display(), e))?;
    let result = (|| -> Result<(), String> {
        let initialize: FnInitialize = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, FnInitialize>(load_sym(lib, "RimeInitialize")?)
        };
        let finalize: FnFinalize = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, FnFinalize>(load_sym(lib, "RimeFinalize")?)
        };
        let sync_user_data: FnSyncUserData = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, FnSyncUserData>(load_sym(
                lib,
                "RimeSyncUserData",
            )?)
        };
        let join_maintenance: FnJoinMaintenance = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, FnJoinMaintenance>(load_sym(
                lib,
                "RimeJoinMaintenanceThread",
            )?)
        };
        let own = Owned {
            shared: CString::new(shared.to_string_lossy().as_ref()).map_err(|e| e.to_string())?,
            user: CString::new(user.to_string_lossy().as_ref()).map_err(|e| e.to_string())?,
            log: CString::new(log_dir.to_string_lossy().as_ref()).map_err(|e| e.to_string())?,
            dist: CString::new("Zime").unwrap(),
            code: CString::new("ZimeDev").unwrap(),
            ver: CString::new(env!("CARGO_PKG_VERSION")).unwrap(),
            app: CString::new("rime.zime").unwrap(),
        };
        // 模块名单：librime 的 `deployer` 预设 = core + dict + levers（levers 才注册 user_dict_sync 等任务）
        let m0 = CString::new("deployer").unwrap();
        let modules: [*const c_char; 2] = [m0.as_ptr(), std::ptr::null()];
        let mut traits = own.traits();
        traits.modules = modules.as_ptr();
        unsafe { initialize(&traits) };
        let ok = unsafe { sync_user_data() } != 0;
        unsafe { join_maintenance() };
        unsafe { finalize() };
        if ok {
            Ok(())
        } else {
            Err("RimeSyncUserData 返回 0".to_string())
        }
    })();
    unsafe {
        let _ = windows::Win32::Foundation::FreeLibrary(lib);
    }
    result
}

impl Drop for Rime {
    fn drop(&mut self) {
        self.stop();
        unsafe {
            let _ = windows::Win32::Foundation::FreeLibrary(self.lib);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_rules_fine_and_legacy() {
        assert!(fuzzy_code_known("sh-s"));
        assert!(fuzzy_code_known("zcs"));
        assert!(fuzzy_code_known("in=ing"));
        assert!(!fuzzy_code_known("xx"));
        assert_eq!(fuzzy_rules(&["sh-s".to_string()]), vec!["derive/^sh/s/".to_string()]);
        // 对称档：一次勾选 = 双向规则
        let sym = fuzzy_rules(&["in=ing".to_string()]);
        assert_eq!(sym, vec!["derive/in$/ing/".to_string(), "derive/ing$/in/".to_string()]);
        let z = fuzzy_rules(&["zh=z".to_string()]);
        assert_eq!(z.len(), 3);
        // 重复项去重
        let dup = fuzzy_rules(&["zh=z".to_string(), "zh-z".to_string()]);
        assert_eq!(dup.iter().filter(|x| *x == "derive/^zh/z/").count(), 1);
        let legacy = fuzzy_rules(&["zcs".to_string()]);
        assert_eq!(legacy.len(), 9);
        assert!(legacy.iter().any(|x| x == "derive/^zh/z/"));
        let both = fuzzy_rules(&["sh-s".to_string(), "zcs".to_string()]);
        assert_eq!(both.iter().filter(|x| *x == "derive/^sh/s/").count(), 1);
    }
}
