//! 流式识别引擎：封装 sherpa-onnx OnlineRecognizer / OnlineStream 的生命周期，
//! 向上提供「喂 16k 单声道采样 → 取当前草稿文本 → 松手定稿」的最小接口。

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ffi::*;

/// 选模型文件：按前缀找 `*.onnx`，有 int8 版优先用 int8。
fn pick_onnx(dir: &Path, prefix: &str) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut cands: Vec<PathBuf> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with(prefix) && name.ends_with(".onnx") && p.is_file() {
            cands.push(p);
        }
    }
    cands.sort();
    // 优先含 .int8. 的量化版（体积小、CPU 快）；没有就取第一个。
    cands
        .iter()
        .find(|p| p.file_name().unwrap().to_string_lossy().contains(".int8."))
        .cloned()
        .or_else(|| cands.into_iter().next())
}

#[derive(Clone, Debug)]
pub struct ModelInfo {
    pub model_dir: PathBuf,
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub tokens: PathBuf,
    pub hotwords: String,
    pub hotwords_score: f32,
    pub num_threads: i32,
    pub decoding_method: String,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub lib_dir: PathBuf,
    pub model_dir: PathBuf,
    pub num_threads: i32,
    /// `greedy_search`（默认，最快）或 `modified_beam_search`（带热词偏置时用）。
    pub decoding_method: String,
    pub hotwords: String,
    pub hotwords_score: f32,
    pub enable_endpoint: bool,
    pub debug: bool,
}

impl EngineConfig {
    pub fn new(model_dir: impl Into<PathBuf>, lib_dir: impl Into<PathBuf>) -> Self {
        EngineConfig {
            lib_dir: lib_dir.into(),
            model_dir: model_dir.into(),
            num_threads: 2,
            decoding_method: "greedy_search".into(),
            hotwords: String::new(),
            hotwords_score: 1.5,
            enable_endpoint: false,
            debug: false,
        }
    }
}

pub struct Engine {
    sherpa: Arc<Sherpa>,
    recognizer: *const OnlineRecognizer,
    hotwords: Option<CString>,
    pub info: ModelInfo,
    pub sherpa_version: String,
}

// 识别器句柄内部可变状态由 Stream 独占；跨线程只做 Send 传递（单线程串行调用）。
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    pub fn new(cfg: &EngineConfig) -> Result<Arc<Engine>, String> {
        let dir = &cfg.model_dir;
        let encoder = pick_onnx(dir, "encoder")
            .ok_or_else(|| format!("{} 里找不到 encoder*.onnx", dir.display()))?;
        let decoder = pick_onnx(dir, "decoder")
            .ok_or_else(|| format!("{} 里找不到 decoder*.onnx", dir.display()))?;
        let joiner = pick_onnx(dir, "joiner")
            .ok_or_else(|| format!("{} 里找不到 joiner*.onnx", dir.display()))?;
        let tokens = dir.join("tokens.txt");
        if !tokens.is_file() {
            return Err(format!("{} 里找不到 tokens.txt", dir.display()));
        }
        let sherpa = Arc::new(Sherpa::load(&cfg.lib_dir)?);
        let version = sherpa.version();

        let c_path = |p: &Path| CString::new(p.to_string_lossy().as_bytes()).unwrap();
        let c_encoder = c_path(&encoder);
        let c_decoder = c_path(&decoder);
        let c_joiner = c_path(&joiner);
        let c_tokens = c_path(&tokens);
        let c_provider = CString::new("cpu").unwrap();
        let c_method = CString::new(cfg.decoding_method.as_bytes()).map_err(|_| "bad decoding_method")?;
        let mut hotwords_c: Option<CString> = None;
        if !cfg.hotwords.trim().is_empty() {
            hotwords_c = Some(CString::new(cfg.hotwords.as_bytes()).map_err(|_| "热词含 NUL")?);
        }

        let mut rc = OnlineRecognizerConfig {
            feat_config: FeatureConfig { sample_rate: 16000, feature_dim: 80 },
            model_config: OnlineModelConfig {
                transducer: OnlineTransducerModelConfig {
                    encoder: c_encoder.as_ptr(),
                    decoder: c_decoder.as_ptr(),
                    joiner: c_joiner.as_ptr(),
                },
                paraformer: OnlineParaformerModelConfig {
                    encoder: std::ptr::null(),
                    decoder: std::ptr::null(),
                },
                zipformer2_ctc: OnlineZipformer2CtcModelConfig { model: std::ptr::null() },
                tokens: c_tokens.as_ptr(),
                num_threads: cfg.num_threads,
                provider: c_provider.as_ptr(),
                debug: if cfg.debug { 1 } else { 0 },
                model_type: std::ptr::null(),
                modeling_unit: std::ptr::null(),
                bpe_vocab: std::ptr::null(),
                tokens_buf: std::ptr::null(),
                tokens_buf_size: 0,
                nemo_ctc: OnlineSingleModelConfig { model: std::ptr::null() },
                t_one_ctc: OnlineSingleModelConfig { model: std::ptr::null() },
                kaldi: KaldiModelConfig { model_dir: std::ptr::null() },
            },
            decoding_method: c_method.as_ptr(),
            max_active_paths: 4,
            enable_endpoint: if cfg.enable_endpoint { 1 } else { 0 },
            rule1_min_trailing_silence: 2.4,
            rule2_min_trailing_silence: 1.2,
            rule3_min_utterance_length: 20.0,
            hotwords_file: std::ptr::null(),
            hotwords_score: cfg.hotwords_score,
            ctc_fst_decoder_config: OnlineCtcFstDecoderConfig {
                graph: std::ptr::null(),
                max_active: 0,
            },
            rule_fsts: std::ptr::null(),
            rule_fars: std::ptr::null(),
            blank_penalty: 0.0,
            hotwords_buf: match &hotwords_c {
                Some(h) => h.as_ptr(),
                None => std::ptr::null(),
            },
            hotwords_buf_size: match &hotwords_c {
                Some(h) => h.as_bytes().len() as i32,
                None => 0,
            },
            hr: HomophoneReplacerConfig {
                dict_dir: std::ptr::null(),
                lexicon: std::ptr::null(),
                rule_fsts: std::ptr::null(),
            },
        };
        let _ = &mut rc;
        let recognizer = unsafe { (sherpa.create_recognizer)(&rc) };
        if recognizer.is_null() {
            return Err("SherpaOnnxCreateOnlineRecognizer 返回空（模型文件不匹配或损坏）".into());
        }
        let info = ModelInfo {
            model_dir: dir.clone(),
            encoder,
            decoder,
            joiner,
            tokens,
            hotwords: cfg.hotwords.clone(),
            hotwords_score: cfg.hotwords_score,
            num_threads: cfg.num_threads,
            decoding_method: cfg.decoding_method.clone(),
        };
        Ok(Arc::new(Engine { sherpa, recognizer, hotwords: hotwords_c, info, sherpa_version: version }))
    }

    pub fn start(self: &Arc<Self>) -> Result<Stream, String> {
        let raw = unsafe {
            match &self.hotwords {
                Some(h) => (self.sherpa.create_stream_with_hotwords)(self.recognizer, h.as_ptr()),
                None => (self.sherpa.create_stream)(self.recognizer),
            }
        };
        if raw.is_null() {
            return Err("创建识别流失败".into());
        }
        Ok(Stream { engine: self.clone(), raw })
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.sherpa.destroy_recognizer)(self.recognizer) };
    }
}

pub struct Stream {
    engine: Arc<Engine>,
    raw: *const OnlineStream,
}

unsafe impl Send for Stream {}

impl Stream {
    /// 喂入 16k 单声道 float 采样；解码所有就绪的 chunk。返回本次是否发生过解码。
    pub fn feed(&mut self, samples: &[f32]) -> bool {
        if samples.is_empty() {
            return false;
        }
        unsafe {
            (self.engine.sherpa.accept_waveform)(self.raw, 16000, samples.as_ptr(), samples.len() as i32);
        }
        self.decode_ready()
    }

    /// 把内部已就绪的 chunk 全部解出来。
    pub fn decode_ready(&mut self) -> bool {
        let mut any = false;
        unsafe {
            while (self.engine.sherpa.is_ready)(self.engine.recognizer, self.raw) != 0 {
                (self.engine.sherpa.decode)(self.engine.recognizer, self.raw);
                any = true;
            }
        }
        any
    }

    /// 当前草稿文本。
    pub fn text(&self) -> String {
        unsafe {
            let r = (self.engine.sherpa.get_result)(self.engine.recognizer, self.raw);
            if r.is_null() {
                return String::new();
            }
            let s = cstr((*r).text);
            (self.engine.sherpa.destroy_result)(r);
            s
        }
    }

    pub fn is_endpoint(&self) -> bool {
        unsafe { (self.engine.sherpa.is_endpoint)(self.engine.recognizer, self.raw) != 0 }
    }

    /// 松手定稿：先补喂尾静音把最后一个分块顶出来，再通知输入结束并把剩余 chunk 全部解完。
    ///
    /// X-ASR 等 480ms 分块流式模型在松手瞬间最后一块还差一截静音才能解码：
    /// 直接 `stream_input_finished` 会把句尾最后一个字丢掉（实测 52 个错字里 43 个是掉尾字，
    /// 每句尾部补 0.6s 静音后 CER 3.67% → 0.64%）。费用约几十毫秒（0.6s 静音的 CPU 解码）。
    pub fn finish(&mut self) -> String {
        const TAIL_SILENCE_MS: usize = 600;
        let pad = [0.0f32; 16000 * TAIL_SILENCE_MS / 1000];
        unsafe {
            (self.engine.sherpa.accept_waveform)(self.raw, 16000, pad.as_ptr(), pad.len() as i32);
        }
        self.decode_ready();
        unsafe {
            (self.engine.sherpa.stream_input_finished)(self.raw);
            while (self.engine.sherpa.is_ready)(self.engine.recognizer, self.raw) != 0 {
                (self.engine.sherpa.decode)(self.engine.recognizer, self.raw);
            }
        }
        self.text()
    }

    pub fn reset(&mut self) {
        unsafe { (self.engine.sherpa.stream_reset)(self.engine.recognizer, self.raw) };
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe { (self.engine.sherpa.destroy_stream)(self.raw) };
    }
}

// ---------- 离线整句识别（松手精修，SenseVoice-Small 等） ----------

#[derive(Clone, Debug)]
pub struct OfflineConfig {
    pub lib_dir: PathBuf,
    pub model_dir: PathBuf,
    pub num_threads: i32,
    /// `auto` / `zh` / `en` / `ja` / `ko` / `yue`
    pub language: String,
    /// 逆文本规整（「二零二五年」→「2025年」等）
    pub use_itn: bool,
    pub debug: bool,
}

impl OfflineConfig {
    pub fn new(model_dir: impl Into<PathBuf>, lib_dir: impl Into<PathBuf>) -> Self {
        OfflineConfig {
            lib_dir: lib_dir.into(),
            model_dir: model_dir.into(),
            num_threads: 2,
            language: "auto".into(),
            use_itn: true,
            debug: false,
        }
    }
}

/// SenseVoice 离线引擎：整段音频一次送入，返回带标点/ITN 的整句文本。
pub struct OfflineEngine {
    sherpa: Arc<Sherpa>,
    recognizer: *const OfflineRecognizer,
    pub model: PathBuf,
    pub sherpa_version: String,
}

unsafe impl Send for OfflineEngine {}
unsafe impl Sync for OfflineEngine {}

impl OfflineEngine {
    pub fn new(cfg: &OfflineConfig) -> Result<Arc<OfflineEngine>, String> {
        let dir = &cfg.model_dir;
        let model = pick_onnx(dir, "model")
            .ok_or_else(|| format!("{} 里找不到 model*.onnx", dir.display()))?;
        let tokens = dir.join("tokens.txt");
        if !tokens.is_file() {
            return Err(format!("{} 里找不到 tokens.txt", dir.display()));
        }
        let sherpa = Arc::new(Sherpa::load(&cfg.lib_dir)?);
        let version = sherpa.version();

        let c_path = |p: &Path| CString::new(p.to_string_lossy().as_bytes()).unwrap();
        let c_model = c_path(&model);
        let c_tokens = c_path(&tokens);
        let c_provider = CString::new("cpu").unwrap();
        let c_lang = CString::new(cfg.language.as_bytes()).map_err(|_| "bad language")?;
        let c_method = CString::new("greedy_search").unwrap();

        let null = std::ptr::null();
        let sc = OfflineSenseVoiceModelConfig {
            model: c_model.as_ptr(),
            language: c_lang.as_ptr(),
            use_itn: if cfg.use_itn { 1 } else { 0 },
        };
        let rc = OfflineRecognizerConfig {
            feat_config: FeatureConfig { sample_rate: 16000, feature_dim: 80 },
            model_config: OfflineModelConfig {
                transducer: OfflineTransducerModelConfig { encoder: null, decoder: null, joiner: null },
                paraformer: OfflineSingleModelConfig { model: null },
                nemo_ctc: OfflineSingleModelConfig { model: null },
                whisper: OfflineWhisperModelConfig {
                    encoder: null,
                    decoder: null,
                    language: null,
                    task: null,
                    tail_paddings: 0,
                    enable_token_timestamps: 0,
                    enable_segment_timestamps: 0,
                },
                tdnn: OfflineSingleModelConfig { model: null },
                tokens: c_tokens.as_ptr(),
                num_threads: cfg.num_threads,
                debug: if cfg.debug { 1 } else { 0 },
                provider: c_provider.as_ptr(),
                model_type: null,
                modeling_unit: null,
                bpe_vocab: null,
                telespeech_ctc: null,
                sense_voice: sc,
                moonshine: OfflineMoonshineModelConfig {
                    preprocessor: null,
                    encoder: null,
                    uncached_decoder: null,
                    cached_decoder: null,
                    merged_decoder: null,
                },
                fire_red_asr: OfflinePairModelConfig { encoder: null, decoder: null },
                dolphin: OfflineSingleModelConfig { model: null },
                zipformer_ctc: OfflineSingleModelConfig { model: null },
                canary: OfflineCanaryModelConfig {
                    encoder: null,
                    decoder: null,
                    src_lang: null,
                    tgt_lang: null,
                    use_pnc: 0,
                },
                wenet_ctc: OfflineSingleModelConfig { model: null },
                omnilingual: OfflineSingleModelConfig { model: null },
                medasr: OfflineSingleModelConfig { model: null },
                funasr_nano: OfflineFunAsrNanoModelConfig {
                    encoder_adaptor: null,
                    llm: null,
                    embedding: null,
                    tokenizer: null,
                    system_prompt: null,
                    user_prompt: null,
                    max_new_tokens: 0,
                    temperature: 0.0,
                    top_p: 0.0,
                    seed: 0,
                    language: null,
                    itn: 0,
                    hotwords: null,
                },
                fire_red_asr_ctc: OfflineSingleModelConfig { model: null },
                qwen3_asr: OfflineQwen3AsrModelConfig {
                    conv_frontend: null,
                    encoder: null,
                    decoder: null,
                    tokenizer: null,
                    max_total_len: 0,
                    max_new_tokens: 0,
                    temperature: 0.0,
                    top_p: 0.0,
                    seed: 0,
                    hotwords: null,
                },
                cohere_transcribe: OfflineCohereTranscribeModelConfig {
                    encoder: null,
                    decoder: null,
                    language: null,
                    use_punct: 0,
                    use_itn: 0,
                },
                w2v_bert_ctc: OfflineSingleModelConfig { model: null },
                kaldi: KaldiModelConfig { model_dir: null },
            },
            lm_config: OfflineLmConfig { model: null, scale: 0.0 },
            decoding_method: c_method.as_ptr(),
            max_active_paths: 1,
            hotwords_file: null,
            hotwords_score: 0.0,
            rule_fsts: null,
            rule_fars: null,
            blank_penalty: 0.0,
            hr: HomophoneReplacerConfig { dict_dir: null, lexicon: null, rule_fsts: null },
            ctc_fst_decoder_config: OfflineCtcFstDecoderConfig { graph: null, max_active: 0 },
        };
        let recognizer = unsafe { (sherpa.offline_create_recognizer)(&rc) };
        if recognizer.is_null() {
            return Err("SherpaOnnxCreateOfflineRecognizer 返回空（模型文件不匹配或损坏）".into());
        }
        Ok(Arc::new(OfflineEngine { sherpa, recognizer, model, sherpa_version: version }))
    }

    /// 识别一段 16k 单声道采样，返回整句文本（失败返错误字符串）。
    pub fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        unsafe {
            let st = (self.sherpa.offline_create_stream)(self.recognizer);
            if st.is_null() {
                return Err("创建离线识别流失败".into());
            }
            (self.sherpa.offline_accept_waveform)(st, 16000, samples.as_ptr(), samples.len() as i32);
            (self.sherpa.offline_decode)(self.recognizer, st);
            let r = (self.sherpa.offline_get_result)(st);
            let text = if r.is_null() { String::new() } else { cstr((*r).text) };
            if !r.is_null() {
                (self.sherpa.offline_destroy_result)(r);
            }
            (self.sherpa.offline_destroy_stream)(st);
            Ok(text)
        }
    }
}

impl Drop for OfflineEngine {
    fn drop(&mut self) {
        unsafe { (self.sherpa.offline_destroy_recognizer)(self.recognizer) };
    }
}
