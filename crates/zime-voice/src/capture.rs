//! WASAPI 采集：共享模式、事件驱动，把设备混音格式经下混 + 线性重采样统一成
//! 16kHz 单声道，再按 10ms（160 采样）一帧回调。
//!
//! 支持两种源：
//! - `Source::Input`：默认录音设备（麦克风）；
//! - `Source::Loopback`：默认播放设备的回环（本机无真实麦克风时，用 TTS 播放 +
//!   回环即可端到端验证采集、识别与上屏链路）。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::resample::{downmix, Framer, LinearResampler};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Input,
    Loopback,
}

/// 一帧 16k 单声道采样数（10ms）。
pub const FRAME_SAMPLES: usize = 160;
pub const TARGET_RATE: u32 = 16000;

/// 设备 id 列表（只列默认端点 + 全部活动端点 id，便于排查）。
pub fn list_endpoints() -> Result<(String, String), String> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = hr;
        let r = (|| -> Result<(String, String), String> {
            let enumr: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("MMDeviceEnumerator 创建失败: {}", e))?;
            let inp: IMMDevice = enumr
                .GetDefaultAudioEndpoint(windows::Win32::Media::Audio::eCapture, eConsole)
                .map_err(|e| format!("无默认录音设备: {}", e))?;
            let out: IMMDevice = enumr
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("无默认播放设备: {}", e))?;
            let id_in = inp
                .GetId()
                .map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const c_void));
                    s
                })
                .unwrap_or_default();
            let id_out = out
                .GetId()
                .map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const c_void));
                    s
                })
                .unwrap_or_default();
            Ok((id_in, id_out))
        })();
        CoUninitialize();
        r
    }
}

/// 采集主循环（阻塞直到 `stop` 置位或 `on_frame` 返回 false）。
/// `on_frame` 每收到一帧 10ms、16kHz、单声道 float 采样就调用一次；返回 false 停止。
pub fn capture(
    source: Source,
    stop: Arc<AtomicBool>,
    mut on_frame: impl FnMut(&[f32]) -> bool,
) -> Result<(), String> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_err() {
            return Err(format!("CoInitializeEx 失败: {}", hr.message()));
        }
        let result = capture_inner(source, &stop, &mut on_frame);
        CoUninitialize();
        result
    }
}

unsafe fn capture_inner(
    source: Source,
    stop: &Arc<AtomicBool>,
    on_frame: &mut dyn FnMut(&[f32]) -> bool,
) -> Result<(), String> {
    let enumr: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|e| format!("MMDeviceEnumerator 创建失败: {}", e))?;
    let (device, loopback) = match source {
        Source::Input => (
            enumr
                .GetDefaultAudioEndpoint(windows::Win32::Media::Audio::eCapture, eConsole)
                .map_err(|e| format!("打开默认录音设备失败: {}", e))?,
            false,
        ),
        Source::Loopback => (
            enumr
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("打开默认播放设备失败: {}", e))?,
            true,
        ),
    };
    let client: IAudioClient = device
        .Activate::<IAudioClient>(CLSCTX_ALL, None)
        .map_err(|e| format!("激活 IAudioClient 失败: {}", e))?;
    let fmt_ptr: *mut WAVEFORMATEX = client
        .GetMixFormat()
        .map_err(|e| format!("GetMixFormat 失败: {}", e))?;
    let fmt = *fmt_ptr; // 复制一份（结构体是 POD，cbSize 之后的扩展数据初始化时仍用原指针）

    let event: HANDLE = CreateEventW(None, false, false, None)
        .map_err(|e| format!("CreateEventW 失败: {}", e))?;
    let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    if loopback {
        flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
    }
    // 100ms 缓冲（单位 100ns）；事件驱动下由包到达触发。
    let init = client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        flags,
        1_000_000,
        0,
        fmt_ptr,
        None,
    );
    CoTaskMemFree(Some(fmt_ptr as *const c_void));
    init.map_err(|e| format!("IAudioClient::Initialize 失败: {}", e))?;
    client
        .SetEventHandle(event)
        .map_err(|e| format!("SetEventHandle 失败: {}", e))?;
    let capture: IAudioCaptureClient = client
        .GetService()
        .map_err(|e| format!("GetService(IAudioCaptureClient) 失败: {}", e))?;
    client.Start().map_err(|e| format!("IAudioClient::Start 失败: {}", e))?;

    let channels = fmt.nChannels.max(1) as usize;
    let rate = fmt.nSamplesPerSec.max(8000);
    let bits = fmt.wBitsPerSample;
    let mut resampler = LinearResampler::new(rate, TARGET_RATE);
    let mut framer = Framer::new(FRAME_SAMPLES);
    let mut down: Vec<f32> = Vec::new();
    let mut inter: Vec<f32> = Vec::new();
    let mut resampled: Vec<f32> = Vec::new();
    let mut keep_going = true;

    'outer: while keep_going && !stop.load(Ordering::Relaxed) {
        let w = WaitForSingleObject(event, 200);
        if w == WAIT_TIMEOUT {
            continue;
        }
        loop {
            let next_packets = capture
                .GetNextPacketSize()
                .map_err(|e| format!("GetNextPacketSize 失败: {}", e))?;
            if next_packets == 0 {
                break;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames: u32 = 0;
            let mut pkt_flags: u32 = 0;
            capture
                .GetBuffer(&mut data, &mut frames, &mut pkt_flags, None, None)
                .map_err(|e| format!("GetBuffer 失败: {}", e))?;
            inter.clear();
            if frames > 0 && (pkt_flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) == 0 && !data.is_null() {
                let nsamp = frames as usize * channels;
                match bits {
                    32 => {
                        inter.resize(nsamp, 0.0);
                        let src = std::slice::from_raw_parts(data as *const f32, nsamp);
                        inter.copy_from_slice(src);
                    }
                    16 => {
                        inter.resize(nsamp, 0.0);
                        let src = std::slice::from_raw_parts(data as *const i16, nsamp);
                        for (dst, v) in inter.iter_mut().zip(src.iter()) {
                            *dst = *v as f32 / 32768.0;
                        }
                    }
                    other => {
                        let _ = capture.ReleaseBuffer(frames);
                        return Err(format!("不支持的混音位深: {} bit", other));
                    }
                }
            } else {
                inter.resize(frames as usize * channels, 0.0);
            }
            capture
                .ReleaseBuffer(frames)
                .map_err(|e| format!("ReleaseBuffer 失败: {}", e))?;

            down.clear();
            downmix(&inter, channels, &mut down);
            resampled.clear();
            resampler.process(&down, &mut resampled);
            let mut cb = |f: &[f32]| -> bool { on_frame(f) };
            keep_going = framer.push(&resampled, &mut cb);
            if !keep_going {
                break 'outer;
            }
        }
    }
    let _ = client.Stop();
    let _ = CloseHandle(event);
    Ok(())
}
