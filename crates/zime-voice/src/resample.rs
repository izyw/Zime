//! 流式线性重采样与声道下混：把设备混音格式（常见 48kHz 立体声）降到语音模型要的
//! 16kHz 单声道，并按 10ms（160 采样）切帧。

/// 线性插值重采样器（跨块保留相位，适合按 10ms 小块持续喂入）。
pub struct LinearResampler {
    step: f64,
    pos: f64,
    prev: f32,
    init: bool,
}

impl LinearResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        LinearResampler {
            step: in_rate as f64 / out_rate as f64,
            pos: 0.0,
            prev: 0.0,
            init: false,
        }
    }

    /// 处理一块输入，把输出追加到 `out`。输入为空时原样返回。
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if !self.init {
            self.prev = input[0];
            self.init = true;
        }
        // 虚拟数组 x = [prev, input[0], input[1], ...]；索引 0 对应上一块的最后一个采样。
        let n = input.len() + 1;
        let at = |i: usize| -> f32 {
            if i == 0 {
                self.prev
            } else {
                input[i - 1]
            }
        };
        let mut p = self.pos;
        // 需要 p 落在 [0, n-1] 才能插值；p == n-1 时正好取末采样并保留相位 0 进入下一块。
        while p <= (n - 1) as f64 - 1e-9 {
            let i = p.floor() as usize;
            let frac = (p - i as f64) as f32;
            let a = at(i);
            let b = if i + 1 < n { at(i + 1) } else { a };
            out.push(a + (b - a) * frac);
            p += self.step;
        }
        // 下一块里，旧 x[n-1] 变成新 x[0]（prev），所以坐标平移 n-1。
        self.pos = p - (n - 1) as f64;
        if self.pos < 0.0 {
            self.pos = 0.0;
        }
        self.prev = *input.last().unwrap();
    }
}

/// 多声道 float 帧 → 单声道（等权平均）。
pub fn downmix(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels <= 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    out.reserve(interleaved.len() / channels);
    for frame in interleaved.chunks_exact(channels) {
        let s: f32 = frame.iter().sum();
        out.push(s / channels as f32);
    }
}

/// 固定帧长切块器：把任意长度采样流切成 `frame_len` 采样一块，余数留到下次。
pub struct Framer {
    frame_len: usize,
    buf: Vec<f32>,
}

impl Framer {
    pub fn new(frame_len: usize) -> Self {
        Framer { frame_len, buf: Vec::with_capacity(frame_len * 4) }
    }

    pub fn push(&mut self, samples: &[f32], mut on_frame: impl FnMut(&[f32]) -> bool) -> bool {
        self.buf.extend_from_slice(samples);
        let mut off = 0;
        let mut go_on = true;
        while self.buf.len() - off >= self.frame_len {
            if !on_frame(&self.buf[off..off + self.frame_len]) {
                go_on = false;
                break;
            }
            off += self.frame_len;
        }
        if off > 0 {
            self.buf.drain(..off);
        }
        go_on
    }
}

/// 读取 16-bit PCM WAV（支持单声道/多声道，任意采样率）→ (f32 单声道, 采样率)。
pub fn read_wav_mono16(path: &std::path::Path) -> Result<(Vec<f32>, u32), String> {
    let data = std::fs::read(path).map_err(|e| format!("读 {} 失败: {}", path.display(), e))?;
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("不是 RIFF/WAVE 文件".into());
    }
    let mut pos = 12usize;
    let mut fmt_tag = 0u16;
    let mut channels = 1u16;
    let mut rate = 16000u32;
    let mut bits = 16u16;
    let mut pcm: Option<&[u8]> = None;
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        let body_start = pos + 8;
        let body_end = (body_start + size).min(data.len());
        if id == b"fmt " && body_end - body_start >= 16 {
            let b = &data[body_start..body_end];
            fmt_tag = u16::from_le_bytes([b[0], b[1]]);
            channels = u16::from_le_bytes([b[2], b[3]]);
            rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            bits = u16::from_le_bytes([b[14], b[15]]);
            if fmt_tag == 0xFFFE && b.len() >= 40 {
                // WAVE_FORMAT_EXTENSIBLE：子格式 GUID 前两字节即真实 tag
                fmt_tag = u16::from_le_bytes([b[24], b[25]]);
            }
        } else if id == b"data" {
            pcm = Some(&data[body_start..body_end]);
            break;
        }
        pos = body_start + size + (size & 1);
    }
    let pcm = pcm.ok_or("WAV 缺少 data 块")?;
    let ch = channels.max(1) as usize;
    let mut out = Vec::new();
    if fmt_tag == 1 && bits == 16 {
        let n = pcm.len() / 2;
        for i in 0..(n / ch) {
            let mut s = 0.0f32;
            for c in 0..ch {
                let o = (i * ch + c) * 2;
                let v = i16::from_le_bytes([pcm[o], pcm[o + 1]]) as f32 / 32768.0;
                s += v;
            }
            out.push(s / ch as f32);
        }
    } else if fmt_tag == 3 && bits == 32 {
        let n = pcm.len() / 4;
        for i in 0..(n / ch) {
            let mut s = 0.0f32;
            for c in 0..ch {
                let o = (i * ch + c) * 4;
                let v = f32::from_le_bytes([pcm[o], pcm[o + 1], pcm[o + 2], pcm[o + 3]]);
                s += v;
            }
            out.push(s / ch as f32);
        }
    } else {
        return Err(format!("不支持的 WAV 格式: tag={} bits={}", fmt_tag, bits));
    }
    if rate != 16000 {
        let mut rs = LinearResampler::new(rate, 16000);
        let mut res = Vec::new();
        rs.process(&out, &mut res);
        // 冲几块零把尾音补出来
        let pad = vec![0.0f32; rate as usize / 100];
        rs.process(&pad, &mut res);
        return Ok((res, 16000));
    }
    Ok((out, rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_preserves_duration() {
        let mut rs = LinearResampler::new(48000, 16000);
        let mut out = Vec::new();
        let inp: Vec<f32> = (0..48000).map(|i| (i as f32 / 48000.0).sin()).collect();
        for blk in inp.chunks(480) {
            rs.process(blk, &mut out);
        }
        // 约 1 秒 → 约 16000 点（允许块边界 1-2 点误差）
        assert!((out.len() as i64 - 16000).abs() <= 4, "len={}", out.len());
    }

    #[test]
    fn downmix_and_framer() {
        let mut mono = Vec::new();
        downmix(&[1.0, 3.0, 2.0, 4.0], 2, &mut mono);
        assert_eq!(mono, vec![2.0, 3.0]);
        let mut fr = Framer::new(4);
        let mut got = Vec::new();
        fr.push(&[1.0, 2.0, 3.0], |f| {
            got.push(f.to_vec());
            true
        });
        fr.push(&[4.0, 5.0], |f| {
            got.push(f.to_vec());
            true
        });
        assert_eq!(got, vec![vec![1.0, 2.0, 3.0, 4.0]]);
    }
}
