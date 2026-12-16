//! silero-vad（经 sherpa-onnx 内置 VAD 实现）：静音剔除、说话起止与长句断句。
//! 只负责「有没有人声 / 一段话何时结束」，不阻塞流式草稿的首字。

use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;

use crate::ffi::*;

#[derive(Clone, Debug)]
pub struct VadConfig {
    pub model_path: std::path::PathBuf,
    pub threshold: f32,
    pub min_silence_duration: f32,
    pub min_speech_duration: f32,
    pub max_speech_duration: f32,
    pub window_size: i32,
    pub sample_rate: i32,
    pub num_threads: i32,
}

impl VadConfig {
    pub fn silero(model_path: impl Into<std::path::PathBuf>) -> Self {
        VadConfig {
            model_path: model_path.into(),
            threshold: 0.25,
            min_silence_duration: 0.5,
            min_speech_duration: 0.25,
            max_speech_duration: 20.0,
            window_size: 512,
            sample_rate: 16000,
            num_threads: 1,
        }
    }
}

pub struct Detector {
    sherpa: Arc<Sherpa>,
    raw: *const VoiceActivityDetector,
    window: usize,
    pending: Vec<f32>,
    scratch: Vec<f32>,
}

unsafe impl Send for Detector {}

impl Detector {
    pub fn new(sherpa: Arc<Sherpa>, cfg: &VadConfig) -> Result<Detector, String> {
        let c_model = CString::new(cfg.model_path.to_string_lossy().as_bytes())
            .map_err(|_| "模型路径含 NUL")?;
        let c_provider = CString::new("cpu").unwrap();
        let vc = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: c_model.as_ptr(),
                threshold: cfg.threshold,
                min_silence_duration: cfg.min_silence_duration,
                min_speech_duration: cfg.min_speech_duration,
                window_size: cfg.window_size,
                max_speech_duration: cfg.max_speech_duration,
            },
            sample_rate: cfg.sample_rate,
            num_threads: cfg.num_threads,
            provider: c_provider.as_ptr(),
            debug: 0,
            ten_vad: TenVadModelConfig {
                model: std::ptr::null(),
                threshold: 0.0,
                min_silence_duration: 0.0,
                min_speech_duration: 0.0,
                window_size: 0,
                max_speech_duration: 0.0,
            },
        };
        let raw = unsafe { (sherpa.vad.create)(&vc, 30.0) };
        if raw.is_null() {
            return Err(format!("创建 VAD 失败（模型 {}）", cfg.model_path.display()));
        }
        Ok(Detector {
            sherpa,
            raw,
            window: cfg.window_size.max(1) as usize,
            pending: Vec::with_capacity(1024),
            scratch: Vec::new(),
        })
    }

    /// 喂 16k 单声道采样；内部按 window_size 切窗送入 silero。
    pub fn push(&mut self, samples: &[f32]) {
        self.pending.extend_from_slice(samples);
        let w = self.window;
        let mut off = 0;
        while self.pending.len() - off >= w {
            unsafe { (self.sherpa.vad.accept)(self.raw, self.pending[off..].as_ptr(), w as i32) };
            off += w;
        }
        if off > 0 {
            self.pending.drain(..off);
        }
    }

    /// 当前是否处于说话段。
    pub fn is_speech(&self) -> bool {
        unsafe { (self.sherpa.vad.detected)(self.raw) != 0 }
    }

    /// 取走已闭合的语音段（可多次调用，直到为空）。
    pub fn take_segments(&mut self) -> Vec<Vec<f32>> {
        let mut out = Vec::new();
        loop {
            let empty = unsafe { (self.sherpa.vad.empty)(self.raw) != 0 };
            if empty {
                break;
            }
            let seg = unsafe { (self.sherpa.vad.front)(self.raw) };
            if seg.is_null() {
                break;
            }
            self.scratch.clear();
            unsafe {
                let (p, n) = ((*seg).samples, (*seg).n.max(0) as usize);
                if !p.is_null() && n > 0 {
                    self.scratch.extend_from_slice(std::slice::from_raw_parts(p, n));
                }
                (self.sherpa.vad.destroy_segment)(seg);
                (self.sherpa.vad.pop)(self.raw);
            }
            out.push(self.scratch.clone());
        }
        out
    }

    /// 松手时把缓冲里的尾段强行切出来。
    pub fn flush(&mut self) -> Vec<Vec<f32>> {
        unsafe { (self.sherpa.vad.flush)(self.raw) };
        self.take_segments()
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        unsafe {
            (self.sherpa.vad.reset)(self.raw);
            (self.sherpa.vad.flush)(self.raw);
        }
        let _ = self.take_segments();
    }
}

impl Drop for Detector {
    fn drop(&mut self) {
        unsafe { (self.sherpa.vad.destroy)(self.raw) };
    }
}

/// 判断本地是否有 silero 模型（存在才启用 VAD 层）。
pub fn default_model_path() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("ZIME_VAD_DIR") {
        return Path::new(&dir).join("silero_vad.onnx");
    }
    Path::new("silero_vad.onnx").to_path_buf()
}
