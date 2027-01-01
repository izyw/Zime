//! 语音会话：热键/命令启动采集 → 流式识别 → 经探针的语音 composition 通道持续改写草稿 →
//! 松手定稿提交（Esc 取消）。
//!
//! 线程模型：
//! - 采集线程（WASAPI，10ms 帧）只把采样经 mpsc 发给解码线程，不直接做 IPC；
//! - 解码线程喂 sherpa-onnx 流式识别器，文本变化且距上次更新 ≥45ms 时发 `VOICE begin <全文>`
//!   （第一段文本，建组合）或 `VOICE update <全文>`（差异改写）；某次写入失败（宿主终止了
//!   组合等）时 `cancel` 后重新 `begin <全文>` 重建；
//! - 会话结束（停止标志 + 信道断开）后：取消 → `VOICE cancel`；否则 `finish()` 精确定稿 →
//!   空文本发 `cancel`，非空发 `VOICE commit`（失败则重建组合后再提交一次）。
//!
//! 归属校验（D-053）：投递 `begin` 前必须确认探针上报的 sink 窗口与当前前台窗口在同一线程，
//! 否则就是过期的 sink（宿主已切换），拒绝投递，避免把话写进旧宿主。

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use zime_voice::capture::{self, Source};
use zime_voice::cloud::{AsrBackend, OpenAiCompat};
use zime_voice::engine::{Engine, EngineConfig, OfflineConfig, OfflineEngine, Stream};
use zime_voice::lang;
use zime_voice::pack;
use zime_voice::text::StableTracker;
use zime_voice::vad::{Detector, VadConfig};

/// 默认模型目录名（与离线语音包 manifest 的 id 一致）。
/// 单模型架构：X-ASR 480ms 流式（自带标点、中英混说强、精度接近整句精修）取代原均衡/精修两档。
pub const DEFAULT_MODEL_ID: &str = "x-asr-480ms-streaming-zipformer-transducer-zh-en-punct-int8-2026-06-05";
/// 松手整句精修模型目录名（SenseVoice-Small int8）。单模型后仅在显式 `voice_refine` 选用时启用。
pub const DEFAULT_OFFLINE_MODEL_ID: &str = "sense-voice-zh-en-ja-ko-yue-int8-2025-09-09";
/// 草稿改写节流（毫秒）：落在方案建议的 30–60ms 区间。
const UPDATE_INTERVAL_MS: u64 = 45;

struct Worker {
    join: JoinHandle<()>,
    stop: Arc<AtomicBool>,
    reason: Arc<AtomicU8>,
}

struct Global {
    worker: Option<Worker>,
    engine: Option<Arc<Engine>>,
    offline: Option<Arc<OfflineEngine>>,
}

static G: Mutex<Global> = Mutex::new(Global { worker: None, engine: None, offline: None });
/// 精修模型加载串行化（预热线程与解码线程可能同时触发懒加载）。
static OFFLINE_LOCK: Mutex<()> = Mutex::new(());
/// 最近一次会话的草稿/最终文本与更新次数（供 VSTATE 查询与日志）。
static LAST_TEXT: Mutex<String> = Mutex::new(String::new());
static UPDATES: AtomicU32 = AtomicU32::new(0);
static FINAL_TEXT: Mutex<String> = Mutex::new(String::new());
/// 最近一次语音活动（开始/结束会话）时间：闲置超时后释放引擎（懒加载 + 闲置 5 分钟释放）。
static LAST_ACTIVE: Mutex<Option<Instant>> = Mutex::new(None);
/// 正在收尾（`stop()` 已把 worker 取出、正在 join 解码线程）：此窗口内禁止闲置释放
/// 与并发 `start()`，否则收尾中的精修/提交会与引擎释放抢跑。
static STOPPING: AtomicBool = AtomicBool::new(false);
/// 正在启动会话（首次加载流式引擎可能 3 秒）：防止连点/连按并发 `start()`。
static STARTING: AtomicBool = AtomicBool::new(false);
/// 启动过程中用户又点了一次（想结束）：启动完成后立即取消并收起反馈。
static START_CANCEL: AtomicBool = AtomicBool::new(false);
/// 流式引擎加载串行化（启动预热线程与会话线程可能同时触发懒加载）。
static ENGINE_LOCK: Mutex<()> = Mutex::new(());
/// 最近一次会话采集音频的峰值 RMS 与总帧数（诊断「麦克风没有声音」用）。
static LAST_PEAK_RMS: AtomicU32 = AtomicU32::new(0);
static LAST_FRAMES: AtomicU32 = AtomicU32::new(0);

/// `STARTING` 守卫：`start()` 任何路径返回都会复位（成功时 worker 已就位，失败时允许重试）。
struct StartGuard;
impl Drop for StartGuard {
    fn drop(&mut self) {
        STARTING.store(false, Ordering::SeqCst);
    }
}
/// 闲置释放阈值（秒），默认 5 分钟；`ZIME_VOICE_IDLE_SECS` 可覆盖（测试用）。
/// 语音模型按需加载；闲置释放后下次按键会重新加载（约 4 秒）。
pub(crate) const IDLE_RELEASE_DEFAULT_SECS: u64 = 300;

fn lock_g() -> std::sync::MutexGuard<'static, Global> {
    G.lock().unwrap_or_else(|e| e.into_inner())
}

fn touch_active() {
    if let Ok(mut g) = LAST_ACTIVE.lock() {
        *g = Some(Instant::now());
    }
}

/// 模型目录是否具备该类型模型的最小文件集：`tokens.txt` + 对应 onnx。
fn model_ready(dir: &std::path::Path, kind: &str) -> bool {
    if !dir.join("tokens.txt").is_file() {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.ends_with(".onnx") {
            return false;
        }
        if kind == "refine" {
            n.starts_with("model")
        } else {
            true
        }
    })
}

/// 读取 config.ini 里用户显式选定的语音模型 id（`voice_stream` / `voice_refine`，空 = 自动）。
fn config_selection(key: &str) -> String {
    let p = zime_reg::data_dir().join("config.ini");
    if let Ok(s) = std::fs::read_to_string(&p) {
        let prefix = format!("{}=", key);
        for line in s.lines() {
            if let Some(v) = line.trim().strip_prefix(&prefix) {
                return v.trim().to_string();
            }
        }
    }
    String::new()
}

/// 解析某类模型的实际目录：用户显式选定且就绪 > 默认 id 就绪 > 模型根下第一个完整同类包；
/// 都没有则返回默认路径（调用方报错时给出「未安装语音包」提示）。
fn resolve_model_dir(kind: &str, default_id: &str) -> std::path::PathBuf {
    let root = pack::models_root();
    // 设置页选用的模型优先（仅当类型一致且文件齐全；悬空则忽略，退回自动）
    let sel_id = config_selection(if kind == "refine" { "voice_refine" } else { "voice_stream" });
    if !sel_id.is_empty() && !sel_id.contains(['/', '\\', ':']) {
        let sel = root.join(&sel_id);
        if model_ready(&sel, kind) {
            return sel;
        }
    }
    let def = root.join(default_id);
    if model_ready(&def, kind) {
        return def;
    }
    let mut cands = pack::list_models();
    // 偏好清单完整（manifest 校验通过）的包，其次按目录名稳定排序
    cands.sort_by(|a, b| b.ok().cmp(&a.ok()).then_with(|| a.id.cmp(&b.id)));
    for m in cands {
        if m.kind == kind && model_ready(&m.dir, kind) {
            return m.dir;
        }
    }
    def
}

/// 选用的语音模型变化后释放已加载的引擎缓存（下次会话 / 精修按新选择重新加载）。
pub fn release_engines() {
    let mut g = lock_g();
    g.engine = None;
    g.offline = None;
}

/// 当前生效的 (流式模型 id, 精修模型 id)：设置页「已启用」标记用。
pub fn active_models() -> (Option<String>, Option<String>) {
    let sd = model_dir();
    let s = if model_ready(&sd, "streaming") {
        sd.file_name().map(|n| n.to_string_lossy().to_string())
    } else {
        None
    };
    let o = if refine_enabled() {
        let od = offline_model_dir();
        if model_ready(&od, "refine") {
            od.file_name().map(|n| n.to_string_lossy().to_string())
        } else {
            None
        }
    } else {
        None
    };
    (s, o)
}

fn model_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("ZIME_VOICE_MODEL_DIR") {
        return std::path::PathBuf::from(d);
    }
    resolve_model_dir("streaming", DEFAULT_MODEL_ID)
}

/// 是否启用松手整句精修：单模型（X-ASR）已自带标点与整句精度，默认关闭；
/// 只有用户在设置里显式选用精修模型（`voice_refine`）或测试环境指明离线模型目录时才走精修。
fn refine_enabled() -> bool {
    std::env::var("ZIME_VOICE_OFFLINE_MODEL_DIR").is_ok() || !config_selection("voice_refine").is_empty()
}

fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// 目录里是否具备完整的语音运行库（sherpa c-api 与 onnxruntime 同时存在）。
fn has_runtime(dir: &std::path::Path) -> bool {
    dir.join("sherpa-onnx-c-api.dll").is_file() && dir.join("onnxruntime.dll").is_file()
}

/// 语音运行库目录：`ZIME_VOICE_LIB` 指定 > exe 同目录（开发态 / 旧版安装）>
/// 已安装语音包自带（`models/<id>/runtime`，其次旧布局 `models/<id>`）。
/// 2.0.5 起运行库随语音包分发、不再打进主安装包；exe 同目录有库时优先沿用，兼容开发态与旧安装。
fn lib_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("ZIME_VOICE_LIB") {
        return std::path::PathBuf::from(d);
    }
    let exe = exe_dir();
    if has_runtime(&exe) {
        return exe;
    }
    if let Some(d) = model_runtime_dir() {
        return d;
    }
    exe
}

/// 已装语音包里的运行库目录：当前选用的流式模型优先，其余模型按清单完整度、目录名倒序找。
fn model_runtime_dir() -> Option<std::path::PathBuf> {
    let cur = model_dir();
    let cur_rt = cur.join("runtime");
    if has_runtime(&cur_rt) {
        return Some(cur_rt);
    }
    if has_runtime(&cur) {
        return Some(cur);
    }
    let mut models = pack::list_models();
    models.sort_by(|a, b| b.ok().cmp(&a.ok()).then_with(|| b.id.cmp(&a.id)));
    for m in models {
        let rt = m.dir.join("runtime");
        if has_runtime(&rt) {
            return Some(rt);
        }
        if has_runtime(&m.dir) {
            return Some(m.dir);
        }
    }
    None
}

fn capture_source() -> Source {
    match std::env::var("ZIME_VOICE_LOOPBACK").ok().as_deref() {
        Some("1") | Some("true") => Source::Loopback,
        _ => Source::Input,
    }
}

/// silero-vad 模型文件：`ZIME_VAD_DIR` 目录 > 运行库目录（exe 同目录或语音包 runtime/）>
/// 各已装语音包目录（runtime/ 与包根）；都没有则不启用 VAD（语音主链路不受影响）。
fn vad_model_file() -> Option<std::path::PathBuf> {
    let mut cands: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(d) = std::env::var("ZIME_VAD_DIR") {
        cands.push(std::path::PathBuf::from(d).join("silero_vad.onnx"));
    }
    let lib = lib_dir();
    cands.push(lib.join("silero_vad.onnx"));
    if let Some(rt) = lib.parent() {
        cands.push(rt.join("silero_vad.onnx"));
    }
    for m in pack::list_models() {
        cands.push(m.dir.join("runtime").join("silero_vad.onnx"));
        cands.push(m.dir.join("silero_vad.onnx"));
    }
    cands.into_iter().find(|p| p.is_file())
}

/// 创建 VAD 检测器；`ZIME_VOICE_VAD=0` 或模型缺失/加载失败返回 None 并记日志（语音主链路不受影响）。
fn new_vad() -> Option<Detector> {
    if matches!(std::env::var("ZIME_VOICE_VAD").ok().as_deref(), Some("0") | Some("false")) {
        return None;
    }
    let Some(model) = vad_model_file() else {
        crate::log("VOICE vad off: silero_vad.onnx not found");
        return None;
    };
    match zime_voice::ffi::Sherpa::load(&lib_dir()) {
        Ok(s) => match Detector::new(Arc::new(s), &VadConfig::silero(model)) {
            Ok(d) => Some(d),
            Err(e) => {
                crate::log(&format!("VOICE vad unavailable: {}", e));
                None
            }
        },
        Err(e) => {
            crate::log(&format!("VOICE vad unavailable: {}", e));
            None
        }
    }
}

/// 松手后送给精修/云端的音频：按 VAD 标出的语音帧范围裁掉首尾静音。
/// 保守策略——silero 的 `detected()` 约在说话开始 0.25s 后才置真，低声尾音也可能
/// 提前落假，所以前留 600ms、后留 1000ms 余量；首部静音不足 1.2s 不裁
/// （短句/紧贴热键说话原样送识别，避免吞首字），尾部静音不足 1.2s 不裁；
/// VAD 未检测到人声或裁完不足 100ms 则原样使用。返回 (样本, 日志说明)。
fn trim_by_vad(
    audio: &[f32],
    first: Option<usize>,
    last: Option<usize>,
    speech_frames: usize,
    seen: usize,
) -> (Vec<f32>, String) {
    const FRAME: usize = capture::FRAME_SAMPLES; // 160 采样 = 10ms
    const LEAD_KEEP_FRAMES: usize = 60;
    const TAIL_KEEP_FRAMES: usize = 100;
    const LEAD_MIN_TRIM_FRAMES: usize = 120;
    const TAIL_MIN_TRIM_FRAMES: usize = 120;
    let ms_of = |n: usize| n as f64 * 1000.0 / capture::TARGET_RATE as f64;
    let total_ms = ms_of(audio.len());
    let (Some(f), Some(l)) = (first, last) else {
        return (
            audio.to_vec(),
            format!(
                "VOICE vad speech_ms=0 frames={} used_ms={:.0} (no-speech, untrimmed)",
                seen, total_ms
            ),
        );
    };
    let lead_trim_f = f.saturating_sub(LEAD_KEEP_FRAMES);
    let s = if lead_trim_f >= LEAD_MIN_TRIM_FRAMES { lead_trim_f * FRAME } else { 0 };
    let e_full = ((l + 1 + TAIL_KEEP_FRAMES) * FRAME).min(audio.len());
    let tail_trim_f = (audio.len().saturating_sub(e_full)) / FRAME;
    let e = if tail_trim_f >= TAIL_MIN_TRIM_FRAMES { e_full } else { audio.len() };
    if e <= s || e - s < 1600 {
        return (
            audio.to_vec(),
            format!("VOICE vad speech_ms={} frames={} (too short, untrimmed)", speech_frames * 10, seen),
        );
    }
    let trimmed = audio[s..e].to_vec();
    let note = format!(
        "VOICE vad frames={} speech_ms={} lead_trim_ms={} tail_trim_ms={} used_ms={:.0} (of {:.0})",
        seen,
        speech_frames * 10,
        s / FRAME * 10,
        (audio.len() - e) / FRAME * 10,
        ms_of(trimmed.len()),
        total_ms
    );
    (trimmed, note)
}

fn offline_model_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("ZIME_VOICE_OFFLINE_MODEL_DIR") {
        return std::path::PathBuf::from(d);
    }
    let root = pack::models_root();
    let sel_id = config_selection("voice_refine");
    if !sel_id.is_empty() && !sel_id.contains(['/', '\\', ':']) {
        let sel = root.join(&sel_id);
        if model_ready(&sel, "refine") {
            return sel;
        }
    }
    // 没有显式选用精修模型时不再扫描已装的旧精修包（默认单模型走 X-ASR）
    root.join(DEFAULT_OFFLINE_MODEL_ID).join("__disabled__")
}

/// 用户同音替换表：`<LOCALAPPDATA>\Zime\voice\lexicon.tsv`（可用 `ZIME_VOICE_LEXICON` 覆盖）。
fn user_lexicon() -> Vec<(String, String)> {
    let p = match std::env::var("ZIME_VOICE_LEXICON") {
        Ok(v) => std::path::PathBuf::from(v),
        Err(_) => zime_reg::data_dir()
            .join("voice")
            .join("lexicon.tsv"),
    };
    lang::load_lexicon_file(&p)
}

/// 松手整句精修引擎（懒加载；模型缺失返回 Err，由调用方回退到流式定稿）。
fn ensure_offline() -> Result<Arc<OfflineEngine>, String> {
    {
        let g = lock_g();
        if let Some(e) = g.offline.clone() {
            return Ok(e);
        }
    }
    let _guard = OFFLINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = lock_g().offline.clone() {
        return Ok(e);
    }
    let dir = offline_model_dir();
    if !model_ready(&dir, "refine") {
        return Err(format!(
            "未安装精修语音包（缺少 {}）；请在 设置 → 语音 导入语音包",
            dir.display()
        ));
    }
    let mut cfg = OfflineConfig::new(dir.clone(), lib_dir());
    cfg.num_threads = 2;
    let t0 = Instant::now();
    let e = OfflineEngine::new(&cfg)?;
    crate::log(&format!(
        "VOICE offline loaded ms={:.0} sherpa={} model={}",
        t0.elapsed().as_secs_f64() * 1000.0,
        e.sherpa_version,
        dir.display()
    ));
    lock_g().offline = Some(e.clone());
    Ok(e)
}

fn ensure_engine() -> Result<Arc<Engine>, String> {
    if let Some(e) = lock_g().engine.clone() {
        return Ok(e);
    }
    let _guard = ENGINE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = lock_g().engine.clone() {
        return Ok(e);
    }
    let dir = model_dir();
    if !model_ready(&dir, "streaming") {
        return Err(format!(
            "未安装流式语音包（缺少 {}）；请在 设置 → 语音 导入语音包",
            dir.display()
        ));
    }
    let mut cfg = EngineConfig::new(dir, lib_dir());
    cfg.num_threads = 2;
    let t0 = Instant::now();
    let e = Engine::new(&cfg)?;
    crate::log(&format!(
        "VOICE engine loaded ms={:.0} sherpa={} model={}",
        t0.elapsed().as_secs_f64() * 1000.0,
        e.sherpa_version,
        cfg.model_dir.display()
    ));
    lock_g().engine = Some(e.clone());
    Ok(e)
}

/// 闲置释放引擎：懒加载 + 闲置（默认 5 分钟，见 `IDLE_RELEASE_DEFAULT_SECS` / `voice_idle_secs`）
/// 无语音活动且没有会话在跑时释放流式/精修模型；下次说话再懒加载（加载期间先采集，音频不丢）。
/// 仅当配置 `voice_warmup=1` 时服务启动后才后台预热流式引擎；默认懒加载，避免常驻打字
/// 场景为未使用的语音模型付出数百 MB 内存。
pub fn spawn_warmup() {
    std::thread::Builder::new()
        .name("zime-voice-warm".into())
        .spawn(|| {
            touch_active();
            let dir = model_dir();
            if !model_ready(&dir, "streaming") {
                crate::log("VOICE warmup skip: streaming model not installed");
                return;
            }
            let t0 = Instant::now();
            match ensure_engine() {
                Ok(_) => {
                    touch_active();
                    crate::log(&format!(
                        "VOICE warmup ready ms={:.0}",
                        t0.elapsed().as_secs_f64() * 1000.0
                    ))
                }
                Err(e) => crate::log(&format!("VOICE warmup fail: {}", e)),
            }
            if refine_enabled() {
                match ensure_offline() {
                    Ok(_) => touch_active(),
                    Err(e) => crate::log(&format!("VOICE warmup offline unavailable: {}", e)),
                }
            }
        })
        .ok();
}

pub fn spawn_idle_watcher() {
    std::thread::Builder::new()
        .name("zime-voice-idle".into())
        .spawn(move || loop {
            let limit_secs = std::env::var("ZIME_VOICE_IDLE_SECS")
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|v| *v >= 1)
                .unwrap_or_else(|| {
                    let c = crate::load_config();
                    c.voice_idle_secs.max(30)
                });
            std::thread::sleep(Duration::from_millis(if limit_secs < 30 { 500 } else { 15_000 }));
            release_if_idle(limit_secs);
        })
        .ok();
}

/// 闲置判定（纯函数，便于单测）：记录过活动时按经过时长比较；
/// 从未记录过活动（服务刚起、预热刚完成还没开过会话）不算闲置——
/// 否则启动 15 秒后的第一次巡检会把刚预热好的引擎释放掉，
/// 用户当次点麦克风就要重新加载约 4 秒，加载期说出的语音全部丢失。
fn last_active_is_idle(elapsed: Option<Duration>, limit_secs: u64) -> bool {
    match elapsed {
        Some(e) => e >= Duration::from_secs(limit_secs),
        None => false,
    }
}

fn release_if_idle(limit_secs: u64) {
    // 判定与取走放在同一把 G 锁内：`stop()` 收尾期间（STOPPING）、启动中（STARTING，
    // 正在加载引擎/建流）与 `touch_active()` 之后不会出现「刚活动过却被释放」
    // 或「启动/收尾中引擎被抽走」的竞态。
    let mut g = lock_g();
    if g.worker.is_some()
        || STARTING.load(Ordering::SeqCst)
        || STOPPING.load(Ordering::SeqCst)
        || (g.engine.is_none() && g.offline.is_none())
    {
        return;
    }
    let idle_ok = last_active_is_idle(
        LAST_ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|t| t.elapsed()),
        limit_secs,
    );
    if !idle_ok {
        return;
    }
    let dropped_engine = g.engine.take().is_some();
    let dropped_offline = g.offline.take().is_some();
    drop(g);
    if dropped_engine || dropped_offline {
        crate::log(&format!(
            "VOICE idle release engine={} offline={} after {}s",
            dropped_engine as u8, dropped_offline as u8, limit_secs
        ));
    }
}

/// 校验 sink 与前台窗口是否属于同一进程（不同 = sink 过期，宿主已切换）。
/// 注意不能比线程：WinUI 3 宿主（记事本）的 XAML 前台窗口与 TSF 文本服务线程不在同一线程，
/// 但同属一个进程；比进程号既兼容 WinUI 3，也能识别「焦点已切到别的应用」的过期 sink。
fn sink_ok(sink: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let sink_hwnd = windows::Win32::Foundation::HWND(sink as *mut core::ffi::c_void);
        let mut pid_sink = 0u32;
        let t_sink = GetWindowThreadProcessId(sink_hwnd, Some(&mut pid_sink));
        let mut pid_fg = 0u32;
        let t_fg = GetWindowThreadProcessId(fg, Some(&mut pid_fg));
        t_sink != 0 && t_fg != 0 && pid_sink != 0 && pid_sink == pid_fg
    }
}

pub fn is_running() -> bool {
    lock_g().worker.is_some()
}

/// 开始一次语音会话（非阻塞）。`sink` 取自 `VOICE_SINK`。
pub fn start() -> Result<(), String> {
    if STARTING.swap(true, Ordering::SeqCst) {
        return Err("starting".into());
    }
    let _start_guard = StartGuard;
    start_inner()
}

/// `start()` 的主体：调用方必须已持有 `STARTING`（见 `StartGuard`）。
fn start_inner() -> Result<(), String> {
    if is_running() {
        return Err("already".into());
    }
    let sink = crate::voice_sink();
    if sink == 0 {
        return Err("nosink".into());
    }
    if !sink_ok(sink) {
        crate::log(&format!("VOICE reject: sink hwnd={} 不在前台线程", sink));
        return Err("sink stale".into());
    }
    // 不在开始时建空组合：实测 Typora（Chromium 系编辑器）对空组合会立刻失效，
    // 后续 range.SetText 全部 0x80040201。改为等到第一段识别文本出现时再 `begin <全文>`
    // 一次性建组合（与第 1 步探针验证通过的路径一致），之后只做差异改写。
    //
    // 先起采集、再确保引擎就绪：首次加载流式引擎约 4 秒，期间胶囊已弹出、用户已经在说话。
    // 若等引擎加载完才开采集，这段时间的语音全部丢失，会话结束时音频 0 帧、无字提交
    // （表现就是「第一次点麦克风说不上字，关掉再点第二次才正常」）。现在采集立即开始，
    // 帧先在同进程无界队列里排队，引擎就绪后解码线程立刻补喂，一个字都不丢。
    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    let stop = Arc::new(AtomicBool::new(false));
    let reason = Arc::new(AtomicU8::new(0));
    let stop_c = stop.clone();
    let src = capture_source();
    let cap_join = std::thread::Builder::new()
        .name("zime-voice-cap".into())
        .spawn(move || {
            let r = capture::capture(src, stop_c, |f| {
                // 实时 RMS 喂给语音胶囊：每帧约 10ms，窗口线程据此驱动点状竖线起伏
                //（引擎加载期间也照常更新，用户看到波形就知道已经在收音）
                let rms = if f.is_empty() {
                    0.0
                } else {
                    (f.iter().map(|v| v * v).sum::<f32>() / f.len() as f32).sqrt()
                };
                crate::capsule::set_level(rms);
                tx.send(f.to_vec()).is_ok()
            });
            if let Err(e) = r {
                crate::log(&format!("VOICE capture error: {}", e));
            }
        })
        .map_err(|e| format!("创建采集线程失败: {}", e))?;
    let engine = match ensure_engine() {
        Ok(e) => e,
        Err(e) => {
            stop.store(true, Ordering::SeqCst);
            let _ = cap_join.join();
            return Err(e);
        }
    };
    touch_active();
    let mut g = lock_g();
    if g.worker.is_some() || STOPPING.load(Ordering::SeqCst) {
        drop(g);
        stop.store(true, Ordering::SeqCst);
        let _ = cap_join.join();
        return Err("already".into());
    }
    let stream = match engine.start() {
        Ok(s) => s,
        Err(e) => {
            drop(g);
            stop.store(true, Ordering::SeqCst);
            let _ = cap_join.join();
            return Err(e);
        }
    };
    let stop_w = stop.clone();
    let reason_w = reason.clone();
    let join = match std::thread::Builder::new()
        .name("zime-voice-dec".into())
        .spawn(move || run_decode(stream, rx, stop_w, reason_w, cap_join))
    {
        Ok(j) => j,
        Err(e) => {
            drop(g);
            stop.store(true, Ordering::SeqCst);
            return Err(format!("创建解码线程失败: {}", e));
        }
    };
    g.worker = Some(Worker { join, stop, reason });
    // 预热精修模型（约 1s，后台线程；松手时已就绪，不占会话启动时间）。
    // 单模型默认不启用精修，只有显式选用精修模型时才预热。
    if refine_enabled() && g.offline.is_none() {
        std::thread::Builder::new()
            .name("zime-voice-offwarm".into())
            .spawn(|| {
                if let Err(e) = ensure_offline() {
                    crate::log(&format!("VOICE offline unavailable: {}", e));
                }
            })
            .ok();
    }
    *LAST_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
    FINAL_TEXT.lock().unwrap_or_else(|e| e.into_inner()).clear();
    UPDATES.store(0, Ordering::SeqCst);
    crate::log(&format!(
        "VOICE start ok src={}",
        if src == Source::Loopback { "loopback" } else { "input" }
    ));
    crate::bar::set_voice(true);
    crate::capsule::show();
    Ok(())
}

/// 结束一次语音会话并等待收尾完成。`cancel=true` 丢弃草稿并清掉组合。
pub fn stop(cancel: bool) -> Result<(), String> {
    let w = {
        let mut g = lock_g();
        let w = match g.worker.take() {
            Some(w) => w,
            None => return Err("idle".into()),
        };
        // 取出 worker 到 join 完成之间：置 STOPPING 并重置活动时间，禁止闲置释放与并发 start。
        STOPPING.store(true, Ordering::SeqCst);
        touch_active();
        w
    };
    w.reason.store(if cancel { 1 } else { 0 }, Ordering::SeqCst);
    w.stop.store(true, Ordering::SeqCst);
    let _ = w.join.join();
    touch_active();
    {
        let _g = lock_g();
        STOPPING.store(false, Ordering::SeqCst);
    }
    feedback_off();
    crate::log("VOICE stopped");
    // 麦克风完全没信号（未接麦克风 / 被静音 / 系统禁止访问）：明确提示，避免「点了没反应」
    let peak = f32::from_bits(LAST_PEAK_RMS.load(Ordering::SeqCst));
    let frames = LAST_FRAMES.load(Ordering::SeqCst);
    let final_empty = FINAL_TEXT
        .lock()
        .map(|t| t.trim().is_empty())
        .unwrap_or(true);
    if !cancel && final_empty && frames >= 150 && peak < 0.002 {
        crate::log(&format!(
            "VOICE no mic signal peak_rms={:.5} frames={} -> alert",
            peak, frames
        ));
        std::thread::spawn(|| {
            alert("没有检测到麦克风声音。\n请检查系统默认麦克风是否已连接、没有被静音，并允许应用使用麦克风后重试。");
        });
    }
    Ok(())
}

/// 「按一下开始、再按一下结束」的触发入口：热键 toggle 模式与状态栏麦克风按钮共用。
/// 非阻塞——会话收尾要等精修与提交（一两百毫秒），不能卡住热键线程或状态栏窗口线程；
/// 开始后由后台线程监听 Esc（按下即取消并清掉草稿，与 hold 模式一致）。
/// 柔和胶囊气泡提示（T10 补齐；独立语音线程调用，不阻塞主循环、不抢焦点）。
/// 取代原模态 MessageBoxW：失败提示在屏幕下方以胶囊同款气泡短暂出现并自动消失。
fn alert(msg: &str) {
    crate::capsule::show_bubble(msg, 5000);
}

/// 开始/取消启动时的可见反馈：胶囊与状态栏麦克风高亮立即出现，不等引擎与麦克风就绪。
fn feedback_on() {
    crate::capsule::show();
    crate::bar::set_voice(true);
}

fn feedback_off() {
    crate::bar::set_voice(false);
    crate::capsule::hide();
}

/// 启动失败时给用户看得见的提示（不是只写日志）。
fn start_err_msg(e: &str) -> String {
    if e.contains("语音包") || e.contains("模型") {
        "还没有安装离线语音包。\n请打开 设置 → 语音 → 下载语音包，装好后再点麦克风。".to_string()
    } else if e.contains("sink") || e.contains("前台") || e.contains("nosink") {
        "请先在文本输入框里点一下、激活 Zime（看到光标/候选后再试）。".to_string()
    } else {
        format!("语音输入暂时无法开始：{}", e)
    }
}

pub fn toggle() {
    if is_running() {
        crate::log("VOICE toggle -> stop");
        let _ = std::thread::Builder::new()
            .name("zime-voice-tog".into())
            .spawn(|| {
                let _ = stop(false);
            });
        return;
    }
    // 正在启动（首次加载模型 / 预热尚未完成）：再点一次就是「我要停」，等启动返回后立即取消
    if STARTING.swap(true, Ordering::SeqCst) {
        START_CANCEL.store(true, Ordering::SeqCst);
        crate::log("VOICE toggle -> cancel pending start");
        return;
    }
    START_CANCEL.store(false, Ordering::SeqCst);
    // 点击后立刻出现胶囊与高亮，给用户明确反馈
    feedback_on();
    let _ = std::thread::Builder::new()
        .name("zime-voice-tog".into())
        .spawn(|| {
            let res = {
                let _start_guard = StartGuard;
                start_inner()
            };
            if START_CANCEL.load(Ordering::SeqCst) {
                START_CANCEL.store(false, Ordering::SeqCst);
                if res.is_ok() {
                    let _ = stop(true);
                }
                feedback_off();
                crate::log("VOICE toggle cancelled during start");
                return;
            }
            if let Err(e) = res {
                crate::log(&format!("VOICE toggle start fail: {}", e));
                if e == "already" {
                    return;
                }
                feedback_off();
                let msg = start_err_msg(&e);
                // 独立线程弹提示，不卡住语音线程
                std::thread::spawn(move || alert(&msg));
                return;
            }
            crate::log("VOICE toggle begin");
            loop {
                std::thread::sleep(Duration::from_millis(15));
                if !is_running() {
                    break;
                }
                if key_down(0x1B) {
                    let _ = stop(true);
                    crate::log("VOICE toggle cancel by esc");
                    break;
                }
            }
        });
}

/// 语音胶囊按钮点击「结束对话」：运行中＝提交当前草稿并结束本次会话；
/// 启动中＝取消本次启动（与再点一次麦克风一致）；空闲时忽略（不在空闲时起会话）。
pub fn end_from_capsule() {
    if is_running() {
        crate::log("VOICE capsule -> stop");
        let _ = std::thread::Builder::new()
            .name("zime-voice-capend".into())
            .spawn(|| {
                let _ = stop(false);
            });
        return;
    }
    if STARTING.load(Ordering::SeqCst) {
        START_CANCEL.store(true, Ordering::SeqCst);
        crate::log("VOICE capsule -> cancel pending start");
        return;
    }
    crate::log("VOICE capsule click ignored: idle");
}

/// 调试/自动化查询：`running=0|1 updates=N text=<hex> final=<hex>`。
pub fn state_line() -> String {
    let running = is_running() as u8;
    let text = LAST_TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let fin = FINAL_TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    format!(
        "running={} updates={} text={} final={}",
        running,
        UPDATES.load(Ordering::SeqCst),
        crate::hex_encode(&text),
        crate::hex_encode(&fin)
    )
}

/// 热键回调：按下开始，松开主键提交，期间按 Esc 取消。阻塞热键线程直到会话结束。
pub fn on_hotkey() {
    // 按下立即出现胶囊与状态栏高亮（不等引擎 / 麦克风初始化）
    feedback_on();
    let res = if STARTING.swap(true, Ordering::SeqCst) {
        Err("starting".to_string())
    } else {
        let _start_guard = StartGuard;
        start_inner()
    };
    if let Err(e) = res {
        crate::log(&format!("HOTKEY voice start fail: {}", e));
        if e == "starting" || e == "already" {
            return;
        }
        feedback_off();
        let msg = start_err_msg(&e);
        std::thread::spawn(move || alert(&msg));
        return;
    }
    if START_CANCEL.swap(false, Ordering::SeqCst) {
        let _ = stop(true);
        crate::log("HOTKEY voice cancel during start");
        return;
    }
    let cfg = crate::load_config();
    let idx = crate::hotkey::index_of("voice").unwrap_or(0);
    let vk = crate::hotkey::parse(&cfg.hot_key[idx]).map(|h| h.vk).unwrap_or(b'V' as u32);
    // 启动完成时主键已松开（快速点按 / 模型尚未预热完）：取消会话，不提交空草稿
    if !key_down(vk) {
        let _ = stop(true);
        crate::log("HOTKEY voice cancel: released before ready");
        return;
    }
    crate::log(&format!("HOTKEY voice begin vk=0x{:02X}", vk));
    loop {
        std::thread::sleep(Duration::from_millis(15));
        if !is_running() {
            break;
        }
        let down = key_down(vk);
        if key_down(0x1B) {
            let _ = stop(true);
            crate::log("HOTKEY voice cancel by esc");
            break;
        }
        if !down {
            let _ = stop(false);
            crate::log("HOTKEY voice stop by release");
            break;
        }
    }
}

fn key_down(vk: u32) -> bool {
    unsafe {
        (windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk as i32) as u16
            & 0x8000)
            != 0
    }
}

fn run_decode(
    mut stream: Stream,
    rx: mpsc::Receiver<Vec<f32>>,
    _stop: Arc<AtomicBool>,
    reason: Arc<AtomicU8>,
    cap_join: JoinHandle<()>,
) {
    let mut tracker = StableTracker::new();
    let mut last_sent = String::new();
    let mut pending: Option<String> = None;
    let mut last_send_at = Instant::now() - Duration::from_secs(1);
    let mut updates = 0u32;
    let mut begun = false;
    // 展示规范化（中英空格 / 缩写合并 / 大小写 / 用户词典）：X-ASR 输出「这个 P P T 我」
    // 这类带空格与逐字母的形态，草稿与定稿都走同一套语言层，屏幕上看字更自然。
    let lex = user_lexicon();
    // 保留本次会话 16k 采样，松手后送整句精修（上限 90 秒）。
    let mut audio: Vec<f32> = Vec::new();
    const MAX_AUDIO: usize = 16000 * 90;
    // silero-vad：只用于「松手后送精修/云端的音频裁掉首尾静音」与语音段统计，
    // 流式草稿仍逐帧喂入（首字延迟与草稿行为保持不变）。
    let mut vad = new_vad();
    let mut vad_first: Option<usize> = None;
    let mut vad_last: Option<usize> = None;
    let mut vad_speech_frames: usize = 0;
    let mut frames_seen: usize = 0;
    loop {
        match rx.recv_timeout(Duration::from_millis(8)) {
            Ok(frame) => {
                if audio.len() < MAX_AUDIO {
                    audio.extend_from_slice(&frame);
                }
                if let Some(d) = vad.as_mut() {
                    d.push(&frame);
                    if d.is_speech() {
                        if vad_first.is_none() {
                            vad_first = Some(frames_seen);
                        }
                        vad_last = Some(frames_seen);
                        vad_speech_frames += 1;
                    }
                    // 及时弹出已闭合的语音段，避免内部队列堆积（样本本身不用）
                    let _ = d.take_segments();
                    frames_seen += 1;
                }
                if stream.feed(&frame) {
                    let raw = stream.text();
                    let t = lang::finalize_with(&raw, &lex);
                    if !t.is_empty() && t != last_sent {
                        pending = Some(t);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if reason.load(Ordering::SeqCst) == 1 {
            break;
        }
        if let Some(t) = pending.take() {
            if last_send_at.elapsed() >= Duration::from_millis(UPDATE_INTERVAL_MS) {
                let hex = crate::hex_encode(&t);
                // 第一段文本用 begin <全文> 建组合；之后用 update 做差异改写
                let mut res = if begun {
                    crate::voice_send_cmd("update", &hex)
                } else {
                    crate::voice_send_cmd("begin", &hex)
                };
                if res.is_ok() {
                    begun = true;
                }
                if let Err(e) = &res {
                    // 宿主可能主动终止了组合（Chromium 系编辑器在 DOM 重写后会发
                    // OnCompositionTerminated，旧组合上的编辑全部失败）：清掉残留组合状态，
                    // 用全文重新 begin 一次；仍失败就放弃这一拍，等下一次文本更新。
                    let op = if begun { "update" } else { "begin" };
                    crate::log(&format!("VOICE {} failed: {} text={:?} -> rebuild", op, e, t));
                    if begun {
                        let _ = crate::voice_send_cmd("cancel", "");
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    res = crate::voice_send_cmd("begin", &hex);
                    if res.is_ok() {
                        begun = true;
                    } else if let Err(e2) = &res {
                        crate::log(&format!("VOICE rebuild failed: {} text={:?}", e2, t));
                    }
                }
                let stable = tracker.update(&t);
                updates += 1;
                UPDATES.store(updates, Ordering::SeqCst);
                *LAST_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = t.clone();
                // 实时草稿同步给语音胶囊：胶囊上方预览气泡即时显示当前识别文本
                crate::capsule::set_draft(&t);
                crate::log(&format!(
                    "VOICE update n={} stable={} chars={} text={:?}",
                    updates,
                    stable,
                    t.chars().count(),
                    t
                ));
                last_sent = t;
                last_send_at = Instant::now();
            } else {
                pending = Some(t);
            }
        }
    }
    let _ = cap_join.join();
    // 采集电平诊断：整段音频的峰值 RMS 与帧数（10ms/帧），用于判断麦克风是否真的收到声音
    let peak_rms = audio
        .chunks(capture::FRAME_SAMPLES)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len().max(1) as f32).sqrt())
        .fold(0.0f32, f32::max);
    LAST_PEAK_RMS.store(peak_rms.to_bits(), Ordering::SeqCst);
    LAST_FRAMES.store((audio.len() / capture::FRAME_SAMPLES) as u32, Ordering::SeqCst);
    crate::log(&format!(
        "VOICE audio frames={} dur_ms={:.0} peak_rms={:.5}",
        audio.len() / capture::FRAME_SAMPLES,
        audio.len() as f64 * 1000.0 / capture::TARGET_RATE as f64,
        peak_rms
    ));
    if reason.load(Ordering::SeqCst) == 1 {
        if begun {
            let _ = crate::voice_send_cmd("cancel", "");
        }
        crate::log(&format!("VOICE cancel after updates={} begun={}", updates, begun));
        *FINAL_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
        return;
    }
    let t0 = Instant::now();
    // finish() 内部已补 0.6s 尾静音把最后一个分块顶出来（否则 X-ASR 会掉句尾字）
    let streaming_text = lang::finalize_with(&stream.finish(), &lex);
    let mut final_text = streaming_text.clone();
    let mut refine_ms = -1.0f64;
    let mut cloud_ms = -1.0f64;
    // 松手后送精修/云端的音频：VAD 裁掉首尾静音（未启用 VAD 时原样使用整段采样）。
    let (refine_audio, vad_note) = match vad.as_ref() {
        Some(_) => trim_by_vad(&audio, vad_first, vad_last, vad_speech_frames, frames_seen),
        None => (audio.clone(), String::new()),
    };
    if !vad_note.is_empty() {
        crate::log(&vad_note);
    }
    // 云端自备识别（可选）：只有 provider=openai 且用户勾选 cloud_agree 才发请求；
    // 失败、空文本或未配置时一律回退到本地整句精修 / 流式定稿。
    let cfg = crate::load_config();
    if cfg.cloud_agree && cfg.voice_provider.eq_ignore_ascii_case("openai") {
        let cc = crate::cloud_config(&cfg);
        match OpenAiCompat::new(&cc) {
            Ok(api) => {
                let c0 = Instant::now();
                match api.transcribe(&refine_audio) {
                    Ok(raw) => {
                        cloud_ms = c0.elapsed().as_secs_f64() * 1000.0;
                        let refined = lang::finalize_with(&raw, &user_lexicon());
                        crate::log(&format!(
                            "VOICE cloud provider=openai ms={:.1} ok=1 raw={:?} -> {:?}",
                            cloud_ms, raw, refined
                        ));
                        if !refined.trim().is_empty() {
                            final_text = refined;
                        } else {
                            cloud_ms = -1.0;
                            crate::log("VOICE cloud empty -> fallback local");
                        }
                    }
                    Err(e) => crate::log(&format!(
                        "VOICE cloud provider=openai ms={:.1} ok=0 err={:?} -> fallback local",
                        c0.elapsed().as_secs_f64() * 1000.0,
                        e
                    )),
                }
            }
            Err(e) => crate::log(&format!("VOICE cloud skipped: {}", e)),
        }
    }
    // 松手整句精修：SenseVoice-Small（带标点与 ITN）+ 语言层（大小写/中英空格/用户词典）。
    // 单模型（X-ASR）默认不走精修；只有显式选用精修模型（refine_enabled）才跑。
    // 云端已给出结果就不再跑本地精修；模型缺失或识别为空时回退到流式定稿文本。
    if cloud_ms < 0.0 && refine_enabled() {
        match ensure_offline() {
            Ok(off) => {
                let r0 = Instant::now();
                match off.transcribe(&refine_audio) {
                    Ok(raw) => {
                        refine_ms = r0.elapsed().as_secs_f64() * 1000.0;
                        let lex = user_lexicon();
                        let refined = lang::finalize_with(&raw, &lex);
                        crate::log(&format!(
                            "VOICE refine ms={:.1} raw={:?} -> {:?} (stream={:?})",
                            refine_ms, raw, refined, streaming_text
                        ));
                        if !refined.trim().is_empty() {
                            final_text = refined;
                        }
                    }
                    Err(e) => crate::log(&format!("VOICE refine error: {}", e)),
                }
            }
            Err(e) => crate::log(&format!("VOICE refine skipped: {}", e)),
        }
    }
    let final_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if final_text.trim().is_empty() {
        if begun {
            let _ = crate::voice_send_cmd("cancel", "");
        }
        crate::log(&format!("VOICE commit skipped (empty) final_ms={:.1}", final_ms));
    } else {
        let hex = crate::hex_encode(&final_text);
        let mut res = if begun {
            crate::voice_send_cmd("commit", &hex)
        } else {
            Err("notbegun".to_string())
        };
        if res.is_err() {
            // 组合没建起来 / 中途被宿主终止：清状态、用定稿全文重建组合再提交一次
            let before = res.clone();
            if begun {
                let _ = crate::voice_send_cmd("cancel", "");
            }
            std::thread::sleep(Duration::from_millis(70));
            let rb = crate::voice_send_cmd("begin", &hex);
            if rb.is_ok() {
                std::thread::sleep(Duration::from_millis(30));
                res = crate::voice_send_cmd("commit", &hex);
            } else {
                res = rb;
            }
            crate::log(&format!(
                "VOICE commit retry after {:?} -> {:?}",
                before, res
            ));
        }
        crate::log(&format!(
            "VOICE commit res={:?} final_ms={:.1} refine_ms={:.1} cloud_ms={:.1} updates={} text={:?}",
            res, final_ms, refine_ms, cloud_ms, updates, final_text
        ));
    }
    *FINAL_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = final_text;
}

#[cfg(test)]
mod tests {
    use super::last_active_is_idle;
    use std::time::Duration;

    #[test]
    fn no_activity_record_is_not_idle() {
        // 服务刚启动 / 预热刚完成、从未有过语音活动：不能被闲置监视当成闲置而释放。
        assert!(!last_active_is_idle(None, 3));
        assert!(!last_active_is_idle(None, super::IDLE_RELEASE_DEFAULT_SECS));
    }

    #[test]
    fn idle_threshold_boundary() {
        assert!(!last_active_is_idle(Some(Duration::from_secs(1)), 3));
        assert!(last_active_is_idle(Some(Duration::from_secs(3)), 3));
        assert!(last_active_is_idle(Some(Duration::from_secs(10)), 3));
    }

    #[test]
    fn lib_dir_falls_back_to_installed_pack_runtime() {
        // 运行库随语音包分发：exe 同目录没有库时，从 models/<id>/runtime 找到可用的运行库目录
        let base = std::env::temp_dir().join(format!("zime_voice_lib_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let models = base.join("models");
        let model = models.join("pack-a");
        let rt = model.join("runtime");
        std::fs::create_dir_all(&rt).unwrap();
        std::fs::write(rt.join("sherpa-onnx-c-api.dll"), b"x").unwrap();
        std::fs::write(rt.join("onnxruntime.dll"), b"x").unwrap();
        std::fs::write(rt.join("silero_vad.onnx"), b"x").unwrap();
        std::env::set_var("ZIME_VOICE_MODELS_DIR", &models);
        std::env::remove_var("ZIME_VOICE_LIB");
        std::env::remove_var("ZIME_VOICE_MODEL_DIR");
        // 若测试进程 exe 同目录恰好带着运行库（开发机手动摆放），exe 目录优先，跳过断言
        if !super::has_runtime(&super::exe_dir()) {
            assert_eq!(super::lib_dir(), rt);
            assert_eq!(super::vad_model_file(), Some(rt.join("silero_vad.onnx")));
            // 运行库不全（缺 onnxruntime）不算可用：回退到 exe 目录
            std::fs::remove_file(rt.join("onnxruntime.dll")).unwrap();
            assert_eq!(super::lib_dir(), super::exe_dir());
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
