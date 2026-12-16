//! Zime 语音识别底座（纯 Rust 外壳 + sherpa-onnx 运行库动态加载）：
//! - `ffi`：sherpa-onnx C API 动态绑定
//! - `engine`：流式识别器封装（喂采样 → 草稿文本 → 松手定稿）
//! - `resample`：下混 / 16k 重采样 / 10ms 切帧 / WAV 读取
//! - `capture`：WASAPI 采集（麦克风 / 播放回环）
//! - `vad`：silero-vad 断句与静音剔除
//! - `text`：稳定前缀防闪烁、CER 归一化与错误率
//! - `lang`：语言层（展示规范化、用户同音替换表）
//! - `pack`：离线语音包（manifest 解析、SHA-256、导入与安装）
//! - `cloud`：云端自备接口（DPAPI、WinHTTP、OpenAI 兼容适配器）

pub mod capture;
pub mod cloud;
pub mod engine;
pub mod ffi;
pub mod lang;
pub mod pack;
pub mod resample;
pub mod text;
pub mod vad;
