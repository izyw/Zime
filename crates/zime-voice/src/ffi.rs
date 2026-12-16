//! sherpa-onnx C API 的动态加载封装（不链接导入库；运行时从模型/库目录加载
//! `sherpa-onnx-c-api.dll` 与其依赖 `onnxruntime.dll`）。
//!
//! 结构体布局严格对照 sherpa-onnx v2.0.4 的 `c-api.h`；只声明用到的字段。

#![allow(non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::Path;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LoadLibraryW, LOAD_WITH_ALTERED_SEARCH_PATH,
};

#[repr(C)]
pub struct OnlineTransducerModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub joiner: *const c_char,
}

#[repr(C)]
pub struct OnlineParaformerModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
}

#[repr(C)]
pub struct OnlineZipformer2CtcModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OnlineSingleModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct KaldiModelConfig {
    pub model_dir: *const c_char,
}

#[repr(C)]
pub struct OnlineModelConfig {
    pub transducer: OnlineTransducerModelConfig,
    pub paraformer: OnlineParaformerModelConfig,
    pub zipformer2_ctc: OnlineZipformer2CtcModelConfig,
    pub tokens: *const c_char,
    pub num_threads: i32,
    pub provider: *const c_char,
    pub debug: i32,
    pub model_type: *const c_char,
    pub modeling_unit: *const c_char,
    pub bpe_vocab: *const c_char,
    pub tokens_buf: *const c_char,
    pub tokens_buf_size: i32,
    pub nemo_ctc: OnlineSingleModelConfig,
    pub t_one_ctc: OnlineSingleModelConfig,
    pub kaldi: KaldiModelConfig,
}

#[repr(C)]
pub struct FeatureConfig {
    pub sample_rate: i32,
    pub feature_dim: i32,
}

#[repr(C)]
pub struct OnlineCtcFstDecoderConfig {
    pub graph: *const c_char,
    pub max_active: i32,
}

#[repr(C)]
pub struct HomophoneReplacerConfig {
    pub dict_dir: *const c_char,
    pub lexicon: *const c_char,
    pub rule_fsts: *const c_char,
}

#[repr(C)]
pub struct OnlineRecognizerConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OnlineModelConfig,
    pub decoding_method: *const c_char,
    pub max_active_paths: i32,
    pub enable_endpoint: i32,
    pub rule1_min_trailing_silence: f32,
    pub rule2_min_trailing_silence: f32,
    pub rule3_min_utterance_length: f32,
    pub hotwords_file: *const c_char,
    pub hotwords_score: f32,
    pub ctc_fst_decoder_config: OnlineCtcFstDecoderConfig,
    pub rule_fsts: *const c_char,
    pub rule_fars: *const c_char,
    pub blank_penalty: f32,
    pub hotwords_buf: *const c_char,
    pub hotwords_buf_size: i32,
    pub hr: HomophoneReplacerConfig,
}

#[repr(C)]
pub struct OnlineRecognizerResult {
    pub text: *const c_char,
    pub tokens: *const c_char,
    pub tokens_arr: *const *const c_char,
    pub timestamps: *mut f32,
    pub count: i32,
    pub json: *const c_char,
}

pub enum OnlineRecognizer {}
pub enum OnlineStream {}
pub enum VoiceActivityDetector {}
pub enum SpeechSegmentRaw {}

#[repr(C)]
pub struct SileroVadModelConfig {
    pub model: *const c_char,
    pub threshold: f32,
    pub min_silence_duration: f32,
    pub min_speech_duration: f32,
    pub window_size: i32,
    pub max_speech_duration: f32,
}

#[repr(C)]
pub struct TenVadModelConfig {
    pub model: *const c_char,
    pub threshold: f32,
    pub min_silence_duration: f32,
    pub min_speech_duration: f32,
    pub window_size: i32,
    pub max_speech_duration: f32,
}

#[repr(C)]
pub struct VadModelConfig {
    pub silero_vad: SileroVadModelConfig,
    pub sample_rate: i32,
    pub num_threads: i32,
    pub provider: *const c_char,
    pub debug: i32,
    pub ten_vad: TenVadModelConfig,
}

#[repr(C)]
pub struct SpeechSegment {
    pub start: i64,
    pub samples: *mut f32,
    pub n: i32,
}

// ---------- 离线（整句）识别：SenseVoice / Whisper 等 ----------

#[repr(C)]
pub struct OfflineTransducerModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub joiner: *const c_char,
}

#[repr(C)]
pub struct OfflineSingleModelConfig {
    pub model: *const c_char,
}

#[repr(C)]
pub struct OfflineWhisperModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub language: *const c_char,
    pub task: *const c_char,
    pub tail_paddings: i32,
    pub enable_token_timestamps: i32,
    pub enable_segment_timestamps: i32,
}

#[repr(C)]
pub struct OfflineSenseVoiceModelConfig {
    pub model: *const c_char,
    pub language: *const c_char,
    pub use_itn: i32,
}

#[repr(C)]
pub struct OfflineMoonshineModelConfig {
    pub preprocessor: *const c_char,
    pub encoder: *const c_char,
    pub uncached_decoder: *const c_char,
    pub cached_decoder: *const c_char,
    pub merged_decoder: *const c_char,
}

#[repr(C)]
pub struct OfflinePairModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
}

#[repr(C)]
pub struct OfflineCanaryModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub src_lang: *const c_char,
    pub tgt_lang: *const c_char,
    pub use_pnc: i32,
}

#[repr(C)]
pub struct OfflineFunAsrNanoModelConfig {
    pub encoder_adaptor: *const c_char,
    pub llm: *const c_char,
    pub embedding: *const c_char,
    pub tokenizer: *const c_char,
    pub system_prompt: *const c_char,
    pub user_prompt: *const c_char,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub language: *const c_char,
    pub itn: i32,
    pub hotwords: *const c_char,
}

#[repr(C)]
pub struct OfflineQwen3AsrModelConfig {
    pub conv_frontend: *const c_char,
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub tokenizer: *const c_char,
    pub max_total_len: i32,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub hotwords: *const c_char,
}

#[repr(C)]
pub struct OfflineCohereTranscribeModelConfig {
    pub encoder: *const c_char,
    pub decoder: *const c_char,
    pub language: *const c_char,
    pub use_punct: i32,
    pub use_itn: i32,
}

#[repr(C)]
pub struct OfflineModelConfig {
    pub transducer: OfflineTransducerModelConfig,
    pub paraformer: OfflineSingleModelConfig,
    pub nemo_ctc: OfflineSingleModelConfig,
    pub whisper: OfflineWhisperModelConfig,
    pub tdnn: OfflineSingleModelConfig,
    pub tokens: *const c_char,
    pub num_threads: i32,
    pub debug: i32,
    pub provider: *const c_char,
    pub model_type: *const c_char,
    pub modeling_unit: *const c_char,
    pub bpe_vocab: *const c_char,
    pub telespeech_ctc: *const c_char,
    pub sense_voice: OfflineSenseVoiceModelConfig,
    pub moonshine: OfflineMoonshineModelConfig,
    pub fire_red_asr: OfflinePairModelConfig,
    pub dolphin: OfflineSingleModelConfig,
    pub zipformer_ctc: OfflineSingleModelConfig,
    pub canary: OfflineCanaryModelConfig,
    pub wenet_ctc: OfflineSingleModelConfig,
    pub omnilingual: OfflineSingleModelConfig,
    pub medasr: OfflineSingleModelConfig,
    pub funasr_nano: OfflineFunAsrNanoModelConfig,
    pub fire_red_asr_ctc: OfflineSingleModelConfig,
    pub qwen3_asr: OfflineQwen3AsrModelConfig,
    pub cohere_transcribe: OfflineCohereTranscribeModelConfig,
    pub w2v_bert_ctc: OfflineSingleModelConfig,
    pub kaldi: KaldiModelConfig,
}

#[repr(C)]
pub struct OfflineLmConfig {
    pub model: *const c_char,
    pub scale: f32,
}

#[repr(C)]
pub struct OfflineCtcFstDecoderConfig {
    pub graph: *const c_char,
    pub max_active: i32,
}

#[repr(C)]
pub struct OfflineRecognizerConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OfflineModelConfig,
    pub lm_config: OfflineLmConfig,
    pub decoding_method: *const c_char,
    pub max_active_paths: i32,
    pub hotwords_file: *const c_char,
    pub hotwords_score: f32,
    pub rule_fsts: *const c_char,
    pub rule_fars: *const c_char,
    pub blank_penalty: f32,
    pub hr: HomophoneReplacerConfig,
    pub ctc_fst_decoder_config: OfflineCtcFstDecoderConfig,
}

/// 离线结果结构体在 v2.0.4 中有更多字段；我们只读首字段 `text`。
#[repr(C)]
pub struct OfflineRecognizerResult {
    pub text: *const c_char,
}

pub enum OfflineRecognizer {}
pub enum OfflineStream {}

/// 语音活动检测（silero / ten-vad，经 sherpa-onnx 内置实现）。
pub struct Vad {
    pub create: unsafe extern "system" fn(*const VadModelConfig, f32) -> *const VoiceActivityDetector,
    pub destroy: unsafe extern "system" fn(*const VoiceActivityDetector),
    pub accept: unsafe extern "system" fn(*const VoiceActivityDetector, *const f32, i32),
    pub empty: unsafe extern "system" fn(*const VoiceActivityDetector) -> i32,
    pub detected: unsafe extern "system" fn(*const VoiceActivityDetector) -> i32,
    pub front: unsafe extern "system" fn(*const VoiceActivityDetector) -> *const SpeechSegment,
    pub destroy_segment: unsafe extern "system" fn(*const SpeechSegment),
    pub pop: unsafe extern "system" fn(*const VoiceActivityDetector),
    pub reset: unsafe extern "system" fn(*const VoiceActivityDetector),
    pub flush: unsafe extern "system" fn(*const VoiceActivityDetector),
}

/// 已加载的 sherpa-onnx 动态库及其函数表。
pub struct Sherpa {
    pub create_recognizer:
        unsafe extern "system" fn(*const OnlineRecognizerConfig) -> *const OnlineRecognizer,
    pub destroy_recognizer: unsafe extern "system" fn(*const OnlineRecognizer),
    pub create_stream: unsafe extern "system" fn(*const OnlineRecognizer) -> *const OnlineStream,
    pub create_stream_with_hotwords:
        unsafe extern "system" fn(*const OnlineRecognizer, *const c_char) -> *const OnlineStream,
    pub destroy_stream: unsafe extern "system" fn(*const OnlineStream),
    pub accept_waveform:
        unsafe extern "system" fn(*const OnlineStream, c_int, *const f32, c_int),
    pub is_ready:
        unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream) -> i32,
    pub decode: unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream),
    pub get_result: unsafe extern "system" fn(
        *const OnlineRecognizer,
        *const OnlineStream,
    ) -> *const OnlineRecognizerResult,
    pub destroy_result: unsafe extern "system" fn(*const OnlineRecognizerResult),
    pub stream_reset:
        unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream),
    pub stream_input_finished: unsafe extern "system" fn(*const OnlineStream),
    pub is_endpoint:
        unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream) -> i32,
    pub version: unsafe extern "system" fn() -> *const c_char,
    // 离线（整句）识别
    pub offline_create_recognizer: unsafe extern "system" fn(
        *const OfflineRecognizerConfig,
    ) -> *const OfflineRecognizer,
    pub offline_destroy_recognizer: unsafe extern "system" fn(*const OfflineRecognizer),
    pub offline_create_stream:
        unsafe extern "system" fn(*const OfflineRecognizer) -> *const OfflineStream,
    pub offline_destroy_stream: unsafe extern "system" fn(*const OfflineStream),
    pub offline_accept_waveform: unsafe extern "system" fn(
        *const OfflineStream,
        i32,
        *const f32,
        i32,
    ),
    pub offline_decode: unsafe extern "system" fn(
        *const OfflineRecognizer,
        *const OfflineStream,
    ),
    pub offline_get_result: unsafe extern "system" fn(
        *const OfflineStream,
    ) -> *const OfflineRecognizerResult,
    pub offline_destroy_result: unsafe extern "system" fn(*const OfflineRecognizerResult),
    pub vad: Vad,
    // 故意不实现 Drop：DLL 句柄活到进程结束（避免其它模块仍持有对象时卸载）。
    _ort: HMODULE,
    _api: HMODULE,
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect()
}

fn sym(h: HMODULE, name: &str) -> Result<unsafe extern "system" fn() -> isize, String> {
    let c = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
    unsafe { GetProcAddress(h, PCSTR(c.as_ptr() as *const u8)) }
        .ok_or_else(|| format!("GetProcAddress({}) 失败", name))
}

impl Sherpa {
    /// 从 `lib_dir` 加载 `sherpa-onnx-c-api.dll`（同目录须有 `onnxruntime.dll`）。
    pub fn load(lib_dir: &Path) -> Result<Sherpa, String> {
        let api_path = lib_dir.join("sherpa-onnx-c-api.dll");
        let ort_path = lib_dir.join("onnxruntime.dll");
        if !api_path.exists() {
            return Err(format!("找不到 {}", api_path.display()));
        }
        // 先按完整路径装入 onnxruntime.dll，c-api.dll 的依赖即由此满足。
        let ort = if ort_path.exists() {
            unsafe { LoadLibraryW(PCWSTR(wide(&ort_path).as_ptr())) }
                .map_err(|e| format!("LoadLibraryW({}) 失败: {}", ort_path.display(), e))?
        } else {
            HMODULE::default()
        };
        let api = unsafe {
            LoadLibraryExW(
                PCWSTR(wide(&api_path).as_ptr()),
                None,
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        }
        .map_err(|e| format!("LoadLibraryExW({}) 失败: {}", api_path.display(), e))?;

        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let raw = sym(api, $name)?;
                unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(raw) }
            }};
        }
        Ok(Sherpa {
            create_recognizer: sym!(
                "SherpaOnnxCreateOnlineRecognizer",
                unsafe extern "system" fn(*const OnlineRecognizerConfig) -> *const OnlineRecognizer
            ),
            destroy_recognizer: sym!(
                "SherpaOnnxDestroyOnlineRecognizer",
                unsafe extern "system" fn(*const OnlineRecognizer)
            ),
            create_stream: sym!(
                "SherpaOnnxCreateOnlineStream",
                unsafe extern "system" fn(*const OnlineRecognizer) -> *const OnlineStream
            ),
            create_stream_with_hotwords: sym!(
                "SherpaOnnxCreateOnlineStreamWithHotwords",
                unsafe extern "system" fn(*const OnlineRecognizer, *const c_char)
                    -> *const OnlineStream
            ),
            destroy_stream: sym!(
                "SherpaOnnxDestroyOnlineStream",
                unsafe extern "system" fn(*const OnlineStream)
            ),
            accept_waveform: sym!(
                "SherpaOnnxOnlineStreamAcceptWaveform",
                unsafe extern "system" fn(*const OnlineStream, c_int, *const f32, c_int)
            ),
            is_ready: sym!(
                "SherpaOnnxIsOnlineStreamReady",
                unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream) -> i32
            ),
            decode: sym!(
                "SherpaOnnxDecodeOnlineStream",
                unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream)
            ),
            get_result: sym!(
                "SherpaOnnxGetOnlineStreamResult",
                unsafe extern "system" fn(
                    *const OnlineRecognizer,
                    *const OnlineStream
                ) -> *const OnlineRecognizerResult
            ),
            destroy_result: sym!(
                "SherpaOnnxDestroyOnlineRecognizerResult",
                unsafe extern "system" fn(*const OnlineRecognizerResult)
            ),
            stream_reset: sym!(
                "SherpaOnnxOnlineStreamReset",
                unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream)
            ),
            stream_input_finished: sym!(
                "SherpaOnnxOnlineStreamInputFinished",
                unsafe extern "system" fn(*const OnlineStream)
            ),
            is_endpoint: sym!(
                "SherpaOnnxOnlineStreamIsEndpoint",
                unsafe extern "system" fn(*const OnlineRecognizer, *const OnlineStream) -> i32
            ),
            version: sym!(
                "SherpaOnnxGetVersionStr",
                unsafe extern "system" fn() -> *const c_char
            ),
            offline_create_recognizer: sym!(
                "SherpaOnnxCreateOfflineRecognizer",
                unsafe extern "system" fn(*const OfflineRecognizerConfig)
                    -> *const OfflineRecognizer
            ),
            offline_destroy_recognizer: sym!(
                "SherpaOnnxDestroyOfflineRecognizer",
                unsafe extern "system" fn(*const OfflineRecognizer)
            ),
            offline_create_stream: sym!(
                "SherpaOnnxCreateOfflineStream",
                unsafe extern "system" fn(*const OfflineRecognizer) -> *const OfflineStream
            ),
            offline_destroy_stream: sym!(
                "SherpaOnnxDestroyOfflineStream",
                unsafe extern "system" fn(*const OfflineStream)
            ),
            offline_accept_waveform: sym!(
                "SherpaOnnxAcceptWaveformOffline",
                unsafe extern "system" fn(*const OfflineStream, i32, *const f32, i32)
            ),
            offline_decode: sym!(
                "SherpaOnnxDecodeOfflineStream",
                unsafe extern "system" fn(*const OfflineRecognizer, *const OfflineStream)
            ),
            offline_get_result: sym!(
                "SherpaOnnxGetOfflineStreamResult",
                unsafe extern "system" fn(*const OfflineStream) -> *const OfflineRecognizerResult
            ),
            offline_destroy_result: sym!(
                "SherpaOnnxDestroyOfflineRecognizerResult",
                unsafe extern "system" fn(*const OfflineRecognizerResult)
            ),
            vad: Vad {
                create: sym!(
                    "SherpaOnnxCreateVoiceActivityDetector",
                    unsafe extern "system" fn(*const VadModelConfig, f32)
                        -> *const VoiceActivityDetector
                ),
                destroy: sym!(
                    "SherpaOnnxDestroyVoiceActivityDetector",
                    unsafe extern "system" fn(*const VoiceActivityDetector)
                ),
                accept: sym!(
                    "SherpaOnnxVoiceActivityDetectorAcceptWaveform",
                    unsafe extern "system" fn(*const VoiceActivityDetector, *const f32, i32)
                ),
                empty: sym!(
                    "SherpaOnnxVoiceActivityDetectorEmpty",
                    unsafe extern "system" fn(*const VoiceActivityDetector) -> i32
                ),
                detected: sym!(
                    "SherpaOnnxVoiceActivityDetectorDetected",
                    unsafe extern "system" fn(*const VoiceActivityDetector) -> i32
                ),
                front: sym!(
                    "SherpaOnnxVoiceActivityDetectorFront",
                    unsafe extern "system" fn(*const VoiceActivityDetector) -> *const SpeechSegment
                ),
                destroy_segment: sym!(
                    "SherpaOnnxDestroySpeechSegment",
                    unsafe extern "system" fn(*const SpeechSegment)
                ),
                pop: sym!(
                    "SherpaOnnxVoiceActivityDetectorPop",
                    unsafe extern "system" fn(*const VoiceActivityDetector)
                ),
                reset: sym!(
                    "SherpaOnnxVoiceActivityDetectorReset",
                    unsafe extern "system" fn(*const VoiceActivityDetector)
                ),
                flush: sym!(
                    "SherpaOnnxVoiceActivityDetectorFlush",
                    unsafe extern "system" fn(*const VoiceActivityDetector)
                ),
            },
            _ort: ort,
            _api: api,
        })
    }

    pub fn version(&self) -> String {
        unsafe {
            let p = (self.version)();
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

pub fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() }
}

#[allow(dead_code)]
pub fn null_mut() -> *mut c_void {
    std::ptr::null_mut()
}
