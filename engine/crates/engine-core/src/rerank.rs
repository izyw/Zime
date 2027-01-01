//! 长输入统计重排（实验特性）：可选数据文件 `rerank-char.bin`、`rerank-word.bin`、`rerank-char.json`。
//!
//! 字/词 n-gram 计数表以只读 mmap 方式打开（固定宽度记录，二分查找）；模型权重来自 JSON。
//! 数据文件不存在时本模块完全不参与，行为与旧版一致。

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use crate::data::{open_map, read_text_opt};

use memmap2::Mmap;

use crate::pipeline::ScoredCandidate;

const CMAGIC: &[u8; 8] = b"ZMRC2\0\0\0";
const WMAGIC: &[u8; 8] = b"ZMRW1\0\0\0";
const DIM: usize = 27;
const BASE_DIM: usize = 12;
const SDIM: usize = 38;
const SLOT_DIM: usize = 10;
const SMAGIC: &[u8; 8] = b"ZMSL1\0\0\0";

struct SlotModel {
    map: Mmap,
    n_words: u32,
    wi_off: usize,
    gi_off: usize,
    wd_off: usize,
    gd_off: usize,
}

struct SlotLR {
    mean: Vec<f64>,
    scale: Vec<f64>,
    coef: Vec<f64>,
    intercept: f64,
    gate_margin: f64,
    max_variants: usize,
    max_engine_score: f64,
}

/// 上下文感知重排模型（9 维：rank/score/score_gap_top/n_chars/is_single + 4 个字级上下文特征）。
struct CtxLR {
    dim: usize,
    mean: Vec<f64>,
    scale: Vec<f64>,
    coef: Vec<f64>,
    intercept: f64,
    gate_margin: f64,
    cache_bonus: f64,
    corr_min_gap: f64,
    corr_min_ctx_gain: f64,
}

pub struct RerankModel {
    map: Mmap,
    v_char: u32,
    n_bi: u32,
    n_tri: u32,
    n_char: u64,
    off_uni: usize,
    nblocks_bi: usize,
    bi_fk_off: usize,
    bi_offs_off: usize,
    bi_data_off: usize,
    nblocks_tri: usize,
    tri_fk_off: usize,
    tri_offs_off: usize,
    tri_data_off: usize,
    wmap: Mmap,
    n_words: u32,
    n_wtokens: u64,
    w_uni: Vec<u32>,
    off_wbi: usize,
    n_wbi: u32,
    off_wtri: usize,
    n_wtri: u32,
    vocab: HashMap<String, u32>,
    max_word_len: usize,
    pub threshold_syllables: u32,
    pub beam_width: u32,
    pub nbest_full: u32,
    pub beam_min_syllables: u32,
    gate_margin: f64,
    mean: Vec<f64>,
    scale: Vec<f64>,
    coef: Vec<f64>,
    intercept: f64,
    slot: Option<SlotModel>,
    slot_lr: Option<SlotLR>,
    ctx: Option<CtxLR>,
}

#[inline]
fn rd32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn rd64(buf: &[u8], off: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&buf[off..off + 8]);
    u64::from_le_bytes(b)
}

#[inline]
fn read_varint32(buf: &[u8], pos: &mut usize) -> u32 {
    let mut res = 0u32;
    let mut shift = 0u32;
    loop {
        let b = buf[*pos];
        *pos += 1;
        res |= ((b & 0x7f) as u32) << shift;
        if b < 128 {
            return res;
        }
        shift += 7;
    }
}

#[inline]
fn read_varint64(buf: &[u8], pos: &mut usize) -> u64 {
    let mut res = 0u64;
    let mut shift = 0u32;
    loop {
        let b = buf[*pos];
        *pos += 1;
        res |= ((b & 0x7f) as u64) << shift;
        if b < 128 {
            return res;
        }
        shift += 7;
    }
}


fn json_value_part<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{}\"", key);
    let i = raw.find(&pat)? + pat.len();
    let rest = &raw[i..];
    let j = rest.find(':')?;
    Some(&rest[j + 1..])
}

fn json_f64(raw: &str, key: &str) -> Option<f64> {
    let s = json_value_part(raw, key)?.trim_start();
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '+' || c == '.' || c == 'e' || c == 'E'))
        .unwrap_or(s.len());
    s[..end].parse().ok()
}

fn json_u32(raw: &str, key: &str) -> Option<u32> {
    json_f64(raw, key).map(|x| x as u32)
}

fn json_f64_array(raw: &str, key: &str) -> Option<Vec<f64>> {
    let s = json_value_part(raw, key)?.trim_start();
    let s = s.strip_prefix('[')?;
    let end = s.find(']')?;
    s[..end].split(',').map(|t| t.trim().parse::<f64>().ok()).collect()
}

impl SlotModel {
    fn word_group(&self, s: &str) -> Option<u32> {
        let sb = s.as_bytes();
        let (mut lo, mut hi) = (0usize, self.n_words as usize);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let off = rd32(&self.map, self.wi_off + mid * 8) as usize;
            let p = self.wd_off + off;
            if p + 2 > self.map.len() { return None; }
            let l = u16::from_le_bytes([self.map[p], self.map[p + 1]]) as usize;
            if p + 2 + l > self.map.len() { return None; }
            let w = &self.map[p + 2..p + 2 + l];
            match w.cmp(sb) {
                Ordering::Less => lo = mid + 1,
                Ordering::Greater => hi = mid,
                Ordering::Equal => return Some(rd32(&self.map, self.wi_off + mid * 8 + 4)),
            }
        }
        None
    }

    fn alts(&self, gid: u32) -> Vec<(String, u16, f32)> {
        let mut out = Vec::new();
        let q = match self.gi_off.checked_add(gid as usize * 4) { Some(x) => x, None => return out };
        if q + 4 > self.map.len() { return out; }
        let p = self.gd_off + rd32(&self.map, q) as usize;
        if p + 2 > self.map.len() { return out; }
        let n = u16::from_le_bytes([self.map[p], self.map[p + 1]]) as usize;
        let mut p = p + 2;
        for _ in 0..n {
            if p + 8 > self.map.len() { break; }
            let rank = u16::from_le_bytes([self.map[p], self.map[p + 1]]);
            let wt = f32::from_le_bytes([self.map[p + 2], self.map[p + 3], self.map[p + 4], self.map[p + 5]]);
            let l = u16::from_le_bytes([self.map[p + 6], self.map[p + 7]]) as usize;
            p += 8;
            if p + l > self.map.len() { break; }
            if let Ok(s) = std::str::from_utf8(&self.map[p..p + l]) {
                out.push((s.to_string(), rank, wt));
            }
            p += l;
        }
        out
    }

    fn segment(&self, text: &str) -> Vec<(String, Option<Vec<(String, u16, f32)>>)> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < text.len() {
            let rest = &text[i..];
            let mut bounds: Vec<usize> = rest.char_indices().map(|(b, _)| b).collect();
            bounds.push(rest.len());
            let maxc = bounds.len().saturating_sub(1);
            let mut hit: Option<(usize, u32)> = None;
            if maxc >= 2 {
                for l in (2..=maxc.min(6)).rev() {
                    let end = i + bounds[l];
                    if let Some(gid) = self.word_group(&text[i..end]) {
                        hit = Some((end, gid));
                        break;
                    }
                }
            }
            if let Some((end, gid)) = hit {
                let w = text[i..end].to_string();
                let mut alts = self.alts(gid);
                if !alts.iter().any(|a| a.0 == w) {
                    let rk = alts.len() as u16;
                    alts.push((w.clone(), rk, 1.0));
                }
                out.push((w, Some(alts)));
                i = end;
            } else {
                let ch = rest.chars().next().unwrap();
                let end = i + ch.len_utf8();
                out.push((text[i..end].to_string(), None));
                i = end;
            }
        }
        out
    }

    fn expand(&self, seed: &str, max_variants: usize) -> Option<Vec<(String, [f64; SLOT_DIM])>> {
        let segs = self.segment(seed);
        let nslot = segs.len();
        if nslot == 0 { return None; }
        let mut counts: Vec<usize> = Vec::with_capacity(nslot);
        let mut total: usize = 1;
        let mut has_alt = false;
        for (_, opts) in &segs {
            let c = match opts { Some(a) => a.len().max(1), None => 1 };
            if c > 1 { has_alt = true; }
            counts.push(c);
            total = total.saturating_mul(c);
        }
        if !has_alt || total == 0 || total > max_variants { return None; }
        let total_len = seed.chars().count().max(1) as f64;
        let mut out = Vec::new();
        for code in 0..total {
            let mut rem = code;
            let mut idx = vec![0usize; nslot];
            for s in 0..nslot {
                idx[s] = rem % counts[s];
                rem /= counts[s];
            }
            let mut text = String::new();
            let mut changed = 0.0f64;
            let mut rank_sum = 0.0f64;
            let mut rank_max = 0.0f64;
            let mut logw = 0.0f64;
            let mut first: Option<f64> = None;
            let mut last = 0.0f64;
            let mut pos_sum = 0.0f64;
            let mut chars_diff = 0.0f64;
            for s in 0..nslot {
                let (sw, opts) = &segs[s];
                let (aw, rk, wt): (&str, u16, f32) = match opts {
                    Some(list) if !list.is_empty() => {
                        let a = &list[idx[s].min(list.len() - 1)];
                        (a.0.as_str(), a.1, a.2)
                    }
                    _ => (sw.as_str(), 0, 1.0),
                };
                text.push_str(aw);
                if aw != sw.as_str() {
                    changed += 1.0;
                    let pos = if nslot > 1 { s as f64 / (nslot - 1) as f64 } else { 0.0 };
                    pos_sum += pos;
                    if first.is_none() { first = Some(pos); }
                    last = pos;
                    chars_diff += aw.chars().zip(sw.chars()).filter(|(a, b)| a != b).count() as f64;
                }
                rank_sum += (1.0 + rk as f64).ln();
                if (1.0 + rk as f64).ln() > rank_max { rank_max = (1.0 + rk as f64).ln(); }
                logw += (wt.max(1.0) as f64).ln();
            }
            if text == seed { continue; }
            let mut f = [0.0f64; SLOT_DIM];
            f[0] = changed;
            f[1] = changed / nslot as f64;
            if changed > 0.0 {
                f[2] = rank_sum / nslot as f64;
                f[3] = rank_max;
                f[4] = logw / nslot as f64;
                f[5] = first.unwrap_or(0.0);
                f[6] = last;
                f[7] = pos_sum / changed;
                f[8] = chars_diff / total_len;
            }
            f[9] = (total.max(1) as f64).ln();
            out.push((text, f));
        }
        Some(out)
    }
}

fn load_slot_files(bin: &Path, json: &Path) -> Option<(SlotModel, SlotLR)> {
    let map = open_map(bin)?;
    if map.len() < 64 || &map[0..8] != SMAGIC { return None; }
    let n_words = rd32(&map, 8);
    let wi_off = rd64(&map, 16) as usize;
    let gi_off = rd64(&map, 24) as usize;
    let wd_off = rd64(&map, 32) as usize;
    let gd_off = rd64(&map, 40) as usize;
    if wi_off + n_words as usize * 8 > map.len() || gi_off >= map.len() || wd_off >= map.len() || gd_off >= map.len() {
        return None;
    }
    let raw = read_text_opt(json)?;
    let mean = json_f64_array(&raw, "mean")?;
    let scale = json_f64_array(&raw, "scale")?;
    let coef = json_f64_array(&raw, "coef")?;
    if mean.len() != SDIM || scale.len() != SDIM || coef.len() != SDIM { return None; }
    let lr = SlotLR {
        mean, scale, coef,
        intercept: json_f64(&raw, "intercept")?,
        gate_margin: json_f64(&raw, "gate_margin").unwrap_or(0.75),
        max_variants: json_u32(&raw, "slot_max_variants").unwrap_or(512).max(2) as usize,
        max_engine_score: json_f64(&raw, "max_engine_score").unwrap_or(f64::INFINITY),
    };
    Some((SlotModel { map, n_words, wi_off, gi_off, wd_off, gd_off }, lr))
}

fn load_ctx_model(json: &Path) -> Option<CtxLR> {
    let raw = read_text_opt(json)?;
    let mean = json_f64_array(&raw, "mean")?;
    let scale = json_f64_array(&raw, "scale")?;
    let coef = json_f64_array(&raw, "coef")?;
    let dim = json_u32(&raw, "dim").unwrap_or(mean.len() as u32) as usize;
    if dim != 9 && dim != 17 { return None; }
    if mean.len() != dim || scale.len() != dim || coef.len() != dim { return None; }
    Some(CtxLR {
        dim, mean, scale, coef,
        intercept: json_f64(&raw, "intercept")?,
        gate_margin: json_f64(&raw, "gate_margin").unwrap_or(1.0),
        cache_bonus: json_f64(&raw, "cache_bonus").unwrap_or(0.0),
        corr_min_gap: json_f64(&raw, "corr_min_gap").unwrap_or(2000.0),
        corr_min_ctx_gain: json_f64(&raw, "corr_min_ctx_gain").unwrap_or(1.2),
    })
}

impl RerankModel {
    fn load(char_bin: &Path, char_json: &Path, word_bin: &Path) -> Option<RerankModel> {
        let map = open_map(char_bin)?;
        if map.len() < 32 || &map[0..8] != CMAGIC {
            return None;
        }
        let v_char = rd32(&map, 8);
        let n_bi = rd32(&map, 12);
        let n_tri = rd32(&map, 16);
        let block_size = rd32(&map, 20) as usize;
        let n_char = rd64(&map, 24);
        if block_size == 0 || map.len() < 80 {
            return None;
        }
        let off_uni = rd64(&map, 32) as usize;
        let bi_idx_off = rd64(&map, 40) as usize;
        let bi_data_off = rd64(&map, 48) as usize;
        let tri_idx_off = rd64(&map, 56) as usize;
        let tri_data_off = rd64(&map, 64) as usize;
        let nblocks_bi = (n_bi as usize + block_size - 1) / block_size;
        let nblocks_tri = (n_tri as usize + block_size - 1) / block_size;
        let bi_fk_off = bi_idx_off;
        let bi_offs_off = bi_fk_off + nblocks_bi * 4;
        let tri_fk_off = tri_idx_off;
        let tri_offs_off = tri_fk_off + nblocks_tri * 8;
        if off_uni + v_char as usize * 8 > map.len()
            || bi_offs_off + (nblocks_bi + 1) * 4 > map.len()
            || tri_offs_off + (nblocks_tri + 1) * 4 > map.len()
            || tri_data_off >= map.len()
        {
            return None;
        }

        let wmap = open_map(word_bin)?;
        if wmap.len() < 32 || &wmap[0..8] != WMAGIC {
            return None;
        }
        let n_words = rd32(&wmap, 8);
        let n_wbi = rd32(&wmap, 12);
        let n_wtri = rd32(&wmap, 16);
        let n_wtokens = rd64(&wmap, 24);
        let mut pos = 32usize;
        let mut vocab: HashMap<String, u32> = HashMap::with_capacity(n_words as usize);
        let mut max_word_len = 1usize;
        for id in 0..n_words {
            if pos + 2 > wmap.len() {
                return None;
            }
            let l = u16::from_le_bytes([wmap[pos], wmap[pos + 1]]) as usize;
            pos += 2;
            if pos + l > wmap.len() {
                return None;
            }
            let s = std::str::from_utf8(&wmap[pos..pos + l]).ok()?.to_string();
            pos += l;
            max_word_len = max_word_len.max(s.chars().count());
            vocab.insert(s, id);
        }
        if pos + n_words as usize * 4 > wmap.len() {
            return None;
        }
        let mut w_uni = Vec::with_capacity(n_words as usize);
        for i in 0..n_words as usize {
            w_uni.push(rd32(&wmap, pos + i * 4));
        }
        pos += n_words as usize * 4;
        let off_wbi = pos;
        let off_wtri = off_wbi + n_wbi as usize * 8;
        if wmap.len() < off_wtri + n_wtri as usize * 12 {
            return None;
        }

        let raw = read_text_opt(char_json)?;
        let mean = json_f64_array(&raw, "mean")?;
        let scale = json_f64_array(&raw, "scale")?;
        let coef = json_f64_array(&raw, "coef")?;
        if mean.len() != DIM || scale.len() != DIM || coef.len() != DIM {
            return None;
        }
        Some(RerankModel {
            map,
            v_char,
            n_bi,
            n_tri,
            n_char,
            off_uni,
            nblocks_bi,
            bi_fk_off,
            bi_offs_off,
            bi_data_off,
            nblocks_tri,
            tri_fk_off,
            tri_offs_off,
            tri_data_off,
            wmap,
            n_words,
            n_wtokens,
            w_uni,
            off_wbi,
            n_wbi,
            off_wtri,
            n_wtri,
            vocab,
            max_word_len,
            threshold_syllables: json_u32(&raw, "threshold_syllables")?,
            beam_width: json_u32(&raw, "beam_width")?,
            nbest_full: json_u32(&raw, "nbest_full")?,
            beam_min_syllables: json_u32(&raw, "beam_min_syllables").unwrap_or(0),
            gate_margin: json_f64(&raw, "gate_margin").unwrap_or(0.0),
            mean,
            scale,
            coef,
            intercept: json_f64(&raw, "intercept")?,
            slot: None,
            slot_lr: None,
            ctx: None,
        })
    }

    fn uni_count(&self, code: u32) -> u32 {
        let (mut lo, mut hi) = (0usize, self.v_char as usize);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if rd32(&self.map, self.off_uni + mid * 8) < code {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < self.v_char as usize && rd32(&self.map, self.off_uni + lo * 8) == code {
            rd32(&self.map, self.off_uni + lo * 8 + 4)
        } else {
            0
        }
    }

    fn bi_count(&self, b: u32, a: u32) -> u32 {
        let key = (b << 16) | a;
        let (mut lo, mut hi) = (0usize, self.nblocks_bi);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if rd32(&self.map, self.bi_fk_off + mid * 4) <= key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return 0;
        }
        let blk = lo - 1;
        let start = rd32(&self.map, self.bi_offs_off + blk * 4) as usize;
        let end = rd32(&self.map, self.bi_offs_off + (blk + 1) * 4) as usize;
        let mut pos = self.bi_data_off + start;
        let endp = self.bi_data_off + end;
        let mut cur = rd32(&self.map, self.bi_fk_off + blk * 4);
        let first_cnt = read_varint32(&self.map, &mut pos);
        if cur == key {
            return first_cnt;
        }
        while pos < endp {
            let d = read_varint32(&self.map, &mut pos);
            cur = cur.wrapping_add(d);
            let cnt = read_varint32(&self.map, &mut pos);
            if cur == key {
                return cnt;
            }
            if cur > key {
                return 0;
            }
        }
        0
    }

    fn tri_count(&self, c: u32, b: u32, a: u32) -> u32 {
        let key = ((c as u64) << 32) | ((b as u64) << 16) | (a as u64);
        let (mut lo, mut hi_i) = (0usize, self.nblocks_tri);
        while lo < hi_i {
            let mid = (lo + hi_i) / 2;
            if rd64(&self.map, self.tri_fk_off + mid * 8) <= key {
                lo = mid + 1;
            } else {
                hi_i = mid;
            }
        }
        if lo == 0 {
            return 0;
        }
        let blk = lo - 1;
        let start = rd32(&self.map, self.tri_offs_off + blk * 4) as usize;
        let end = rd32(&self.map, self.tri_offs_off + (blk + 1) * 4) as usize;
        let mut pos = self.tri_data_off + start;
        let endp = self.tri_data_off + end;
        let mut cur = rd64(&self.map, self.tri_fk_off + blk * 8);
        let first_cnt = read_varint32(&self.map, &mut pos);
        if cur == key {
            return first_cnt;
        }
        while pos < endp {
            let d = read_varint64(&self.map, &mut pos);
            cur = cur.wrapping_add(d);
            let cnt = read_varint32(&self.map, &mut pos);
            if cur == key {
                return cnt;
            }
            if cur > key {
                return 0;
            }
        }
        0
    }

    fn char_features(&self, text: &str) -> [f64; 6] {
        let ch: Vec<u32> = text
            .chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
            .map(|c| c as u32)
            .collect();
        let n = ch.len();
        if n == 0 {
            return [0.0; 6];
        }
        let v_den = self.n_char as f64 + 0.1 * (self.v_char as f64 + 1.0);
        let cu = |a: u32| (self.uni_count(a) as f64 + 0.1) / v_den;
        let cbi = |b: u32, a: u32| -> f64 {
            let cb = self.uni_count(b) as f64;
            if cb > 0.0 {
                (self.bi_count(b, a) as f64 + 8.0 * cu(a)) / (cb + 8.0)
            } else {
                cu(a)
            }
        };
        let ctri = |c: u32, b: u32, a: u32| -> f64 {
            let cab = self.bi_count(c, b) as f64;
            if cab > 0.0 {
                (self.tri_count(c, b, a) as f64 + 4.0 * cbi(b, a)) / (cab + 4.0)
            } else {
                cbi(b, a)
            }
        };
        let mut us = 0.0f64;
        let mut bs = 0.0f64;
        let mut ts = 0.0f64;
        for i in 0..n {
            let a = ch[i];
            let lu = cu(a).ln();
            us += lu;
            if i >= 1 {
                let b = ch[i - 1];
                let p = cbi(b, a);
                let lb = p.ln();
                bs += lb;
                if i >= 2 {
                    let c = ch[i - 2];
                    ts += ctri(c, b, a).ln();
                } else {
                    ts += lb;
                }
            } else {
                bs += lu;
                ts += lu;
            }
        }
        let nf = n as f64;
        [us, bs, bs / nf, ts, ts / nf, nf]
    }

    fn char_context_features(&self, context: &str, text: &str) -> [f64; 4] {
        let mut prev: Vec<u32> = context.chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
            .map(|c| c as u32).collect();
        if prev.len() > 2 { prev = prev[prev.len() - 2..].to_vec(); }
        let cand: Vec<u32> = text.chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
            .map(|c| c as u32).collect();
        if cand.is_empty() { return [0.0; 4]; }
        let start = prev.len();
        let mut seq = prev;
        seq.extend(cand);
        let n = seq.len();
        if start >= n { return [0.0; 4]; }
        let v_den = self.n_char as f64 + 0.1 * (self.v_char as f64 + 1.0);
        let cu = |a: u32| (self.uni_count(a) as f64 + 0.1) / v_den;
        let cbi = |b: u32, a: u32| -> f64 {
            let cb = self.uni_count(b) as f64;
            if cb > 0.0 { (self.bi_count(b, a) as f64 + 8.0 * cu(a)) / (cb + 8.0) } else { cu(a) }
        };
        let ctri = |c: u32, b: u32, a: u32| -> f64 {
            let cab = self.bi_count(c, b) as f64;
            if cab > 0.0 { (self.tri_count(c, b, a) as f64 + 4.0 * cbi(b, a)) / (cab + 4.0) } else { cbi(b, a) }
        };
        let mut tri_lp = 0.0f64; let mut bi_lp = 0.0f64; let mut uni_lp = 0.0f64; let mut first_lp = 0.0f64;
        for i in start..n {
            let a = seq[i];
            let b = if i >= 1 { Some(seq[i - 1]) } else { None };
            let cc = if i >= 2 { Some(seq[i - 2]) } else { None };
            let lpt = match (cc, b) {
                (Some(c), Some(bb)) => ctri(c, bb, a).ln(),
                (None, Some(bb)) => cbi(bb, a).ln(),
                _ => cu(a).ln(),
            };
            let lpb = match b { Some(bb) => cbi(bb, a).ln(), None => cu(a).ln() };
            let lpu = cu(a).ln();
            tri_lp += lpt; bi_lp += lpb; uni_lp += lpu;
            if i == start { first_lp = lpt; }
        }
        [tri_lp, bi_lp, tri_lp - uni_lp, first_lp]
    }

    fn word_context_features(&self, context: &str, text: &str) -> [f64; 8] {
        let ctx_clean: String = context.chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).collect();
        let ctx_ids = self.segment_ids(&ctx_clean);
        self.word_context_features_with_ids(&ctx_ids, text)
    }

    fn word_context_features_with_ids(&self, ctx_ids: &[u32], text: &str) -> [f64; 8] {
        let cand_ids = self.segment_ids(text);
        if cand_ids.is_empty() { return [0.0; 8]; }
        let vw = self.n_words as f64;
        let nw = self.n_wtokens as f64;
        let pu = |t: u32| (self.w_uni.get(t as usize).copied().unwrap_or(0) as f64 + 0.2) / (nw + 0.2 * vw);
        let w_uni_at = |t: u32| self.w_uni.get(t as usize).copied().unwrap_or(0) as f64;
        let mut lp_bi = 0.0f64; let mut lp_tri = 0.0f64; let mut lp_uni = 0.0f64;
        let mut first = 0.0f64; let mut min_lp = 0.0f64; let mut hit_any = 0.0f64;
        let n = cand_ids.len();
        for i in 0..n {
            let t = cand_ids[i];
            let p1 = if i == 0 {
                if !ctx_ids.is_empty() { ctx_ids[ctx_ids.len() - 1] } else { 3 }
            } else if i == 1 {
                cand_ids[0]
            } else { cand_ids[i - 1] };
            let p2 = if i == 0 {
                if ctx_ids.len() >= 2 { Some(ctx_ids[ctx_ids.len() - 2]) } else { None }
            } else if i == 1 {
                if !ctx_ids.is_empty() { Some(ctx_ids[ctx_ids.len() - 1]) } else { None }
            } else { Some(cand_ids[i - 2]) };
            let put = pu(t);
            let c1 = w_uni_at(p1);
            let pb = if c1 > 0.0 { (self.wbi_count(p1, t) as f64 + 20.0 * put) / (c1 + 20.0) } else { put };
            let pt = match p2 {
                Some(q) => {
                    let cab = self.wbi_count(q, p1);
                    if cab > 0 { (self.wtri_count(q, p1, t) as f64 + 10.0 * pb) / (cab as f64 + 10.0) } else { pb }
                }
                None => pb,
            };
            let lb = pb.ln(); let lt = pt.ln(); let lu = put.ln();
            lp_bi += lb; lp_tri += lt; lp_uni += lu;
            if i == 0 { first = lb; }
            if n > 1 {
                if i == 0 { min_lp = lb; } else if lb < min_lp { min_lp = lb; }
            } else { min_lp = lb; }
            if self.wbi_count(p1, t) > 0 { hit_any = 1.0; }
        }
        let lf: f64 = cand_ids.iter().map(|&t| (1.0 + w_uni_at(t)).ln()).sum();
        [lp_bi, lp_tri, lp_uni, lp_bi - lp_uni, first, min_lp, hit_any, lf]
    }

    fn wbi_count(&self, b: u32, a: u32) -> u32 {
        let key = b * self.n_words + a;
        let (mut lo, mut hi) = (0usize, self.n_wbi as usize);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if rd32(&self.wmap, self.off_wbi + mid * 8) < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < self.n_wbi as usize && rd32(&self.wmap, self.off_wbi + lo * 8) == key {
            rd32(&self.wmap, self.off_wbi + lo * 8 + 4)
        } else {
            0
        }
    }

    fn wtri_count(&self, c: u32, b: u32, a: u32) -> u32 {
        let hi_key = c * self.n_words + b;
        let (mut lo, mut hi_i) = (0usize, self.n_wtri as usize);
        while lo < hi_i {
            let mid = (lo + hi_i) / 2;
            let base = self.off_wtri + mid * 12;
            let (h, l) = (rd32(&self.wmap, base), rd32(&self.wmap, base + 4));
            if (h, l) < (hi_key, a) {
                lo = mid + 1;
            } else {
                hi_i = mid;
            }
        }
        if lo < self.n_wtri as usize {
            let base = self.off_wtri + lo * 12;
            if rd32(&self.wmap, base) == hi_key && rd32(&self.wmap, base + 4) == a {
                return rd32(&self.wmap, base + 8);
            }
        }
        0
    }

    fn segment_ids(&self, text: &str) -> Vec<u32> {
        let s: String = text.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).collect();
        if s.is_empty() {
            return vec![1];
        }
        let chars = s.chars().count();
        let mut boff: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        boff.push(s.len());
        let mut ids = Vec::new();
        let mut i = 0usize;
        while i < chars {
            let maxl = self.max_word_len.min(chars - i);
            let mut hit: Option<(u32, usize)> = None;
            for l in (1..=maxl).rev() {
                if let Some(&id) = self.vocab.get(&s[boff[i]..boff[i + l]]) {
                    hit = Some((id, l));
                    break;
                }
            }
            let (id, l) = match hit {
                Some(x) => x,
                None => (1, 1),
            };
            ids.push(id);
            i += l;
        }
        if ids.is_empty() {
            ids.push(1);
        }
        ids
    }

    fn word_features(&self, text: &str) -> [f64; 6] {
        let ids = self.segment_ids(text);
        let n = ids.len();
        if n == 0 {
            return [0.0; 6];
        }
        let vw = self.n_words as f64;
        let nw = self.n_wtokens as f64;
        let pu = |t: u32| (self.w_uni[t as usize] as f64 + 0.2) / (nw + 0.2 * vw);
        let mut us = 0.0f64;
        let mut bs = 0.0f64;
        let mut ts = 0.0f64;
        let w = |i: usize| -> u32 {
            if i == 0 {
                3
            } else {
                ids[i - 1]
            }
        };
        for i in 1..=n {
            let t = ids[i - 1];
            let p1 = w(i - 1);
            let put = pu(t);
            us += put.ln();
            let c1 = self.w_uni[p1 as usize] as f64;
            let pb = if c1 > 0.0 {
                (self.wbi_count(p1, t) as f64 + 20.0 * put) / (c1 + 20.0)
            } else {
                put
            };
            bs += pb.ln();
            if i >= 2 {
                let p2 = w(i - 2);
                let cab = self.wbi_count(p2, p1) as f64;
                let pt = if cab > 0.0 {
                    (self.wtri_count(p2, p1, t) as f64 + 10.0 * pb) / (cab + 10.0)
                } else {
                    pb
                };
                ts += pt.ln();
            } else {
                ts += pb.ln();
            }
        }
        let nf = n as f64;
        [us, bs, bs / nf, ts, ts / nf, nf]
    }

    fn base_features(&self, text: &str) -> [f64; BASE_DIM] {
        let c = self.char_features(text);
        let w = self.word_features(text);
        let mut out = [0.0f64; BASE_DIM];
        out[..6].copy_from_slice(&c);
        out[6..].copy_from_slice(&w);
        out
    }

    pub fn logit(&self, x: &[f64; DIM]) -> f64 {
        let mut s = self.intercept;
        for i in 0..DIM {
            s += ((x[i] - self.mean[i]) / self.scale[i]) * self.coef[i];
        }
        s
    }
}

pub(crate) fn apply(model: &RerankModel, out: &mut Vec<ScoredCandidate>, k: u32, raw_len: u32) {
    apply_base(model, out, k, raw_len);
    if let (Some(slot), Some(lr)) = (&model.slot, &model.slot_lr) {
        try_inject_slot(model, slot, lr, out, k, raw_len);
    }
}

fn logit38(lr: &SlotLR, x: &[f64; SDIM]) -> f64 {
    let mut s = lr.intercept;
    for i in 0..SDIM {
        s += ((x[i] - lr.mean[i]) / lr.scale[i]) * lr.coef[i];
    }
    s
}

fn try_inject_slot(
    model: &RerankModel,
    slot: &SlotModel,
    lr: &SlotLR,
    out: &mut Vec<ScoredCandidate>,
    k: u32,
    raw_len: u32,
) {
    // 取当前 top1 的完整候选作为词槽扩展种子
    let seed_i = match out.iter().position(|sc| sc.cand.span.start == 0 && sc.cand.span.end == k && sc.raw_end == raw_len) {
        Some(i) => i,
        None => return,
    };
    if out[seed_i].cand.score.0 as f64 > lr.max_engine_score {
        return;
    }
    let seed_text = out[seed_i].cand.text.clone();
    let vars = match slot.expand(&seed_text, lr.max_variants) {
        Some(v) if !v.is_empty() => v,
        _ => return,
    };
    let idx: Vec<usize> = out.iter().enumerate()
        .filter(|(_, sc)| sc.cand.span.start == 0 && sc.cand.span.end == k && sc.raw_end == raw_len)
        .map(|(i, _)| i)
        .collect();
    if idx.is_empty() { return; }
    let mut eng_base: Vec<[f64; BASE_DIM]> = Vec::with_capacity(idx.len());
    let mut eng_score: Vec<f64> = Vec::with_capacity(idx.len());
    let mut top_eng = f64::NEG_INFINITY;
    for &i in &idx {
        eng_base.push(model.base_features(&out[i].cand.text));
        let sc = out[i].cand.score.0 as f64;
        eng_score.push(sc);
        if sc > top_eng { top_eng = sc; }
    }
    let mut mx_eng = [f64::NEG_INFINITY; BASE_DIM];
    for b in &eng_base { for d in 0..BASE_DIM { if b[d] > mx_eng[d] { mx_eng[d] = b[d]; } } }
    let mut best_eng = f64::NEG_INFINITY;
    for j in 0..idx.len() {
        let b = eng_base[j];
        let mut x = [0.0f64; SDIM];
        for d in 0..BASE_DIM {
            x[d] = b[d];
            x[BASE_DIM + d] = b[d] - mx_eng[d];
        }
        x[2 * BASE_DIM] = k as f64;
        x[2 * BASE_DIM + 1] = 1.0;
        x[2 * BASE_DIM + 2] = eng_score[j];
        x[2 * BASE_DIM + 3] = eng_score[j] - top_eng;
        let l = logit38(lr, &x);
        if l > best_eng { best_eng = l; }
    }
    // 变体特征：base + 变体内相对 + 槽特征
    let mut var_texts: Vec<&str> = Vec::new();
    let mut var_base: Vec<[f64; BASE_DIM]> = Vec::new();
    let mut var_slot: Vec<[f64; SLOT_DIM]> = Vec::new();
    for (t, f) in &vars {
        if out.iter().any(|sc| sc.cand.text == *t) { continue; }
        var_texts.push(t.as_str());
        var_base.push(model.base_features(t));
        var_slot.push(*f);
    }
    if var_texts.is_empty() { return; }
    // 词槽池训练时包含 seed 候选参与池内最大值/相对特征；这里同步计入 seed（不参与变体打分）
    let mut mx_var = model.base_features(&seed_text);
    for b in &var_base { for d in 0..BASE_DIM { if b[d] > mx_var[d] { mx_var[d] = b[d]; } } }
    let mut best_var = f64::NEG_INFINITY;
    let mut best_vi = 0usize;
    for j in 0..var_texts.len() {
        let b = var_base[j];
        let mut x = [0.0f64; SDIM];
        for d in 0..BASE_DIM {
            x[d] = b[d];
            x[BASE_DIM + d] = b[d] - mx_var[d];
        }
        x[2 * BASE_DIM] = k as f64;
        x[2 * BASE_DIM + 1] = 0.0;
        for d in 0..SLOT_DIM { x[2 * BASE_DIM + 4 + d] = var_slot[j][d]; }
        let l = logit38(lr, &x);
        if l > best_var { best_var = l; best_vi = j; }
    }
    if best_var - best_eng < lr.gate_margin { return; }
    let mut sc = out[seed_i].clone();
    sc.cand.text = var_texts[best_vi].to_string();
    sc.cand.comment = None;
    sc.cand.score = out[seed_i].cand.score;
    sc.raw_end = out[seed_i].raw_end;
    sc.canonical = None;
    sc.learn_text = None;
    sc.commit_text = None;
    out.insert(0, sc);
}

/// 计算单个候选在上下文 v2 模型下的 logit（无上下文/无模型返回 0）。
pub(crate) fn context_logit_one(model: &RerankModel, ctx_text: &str, text: &str, score: f64, rank: usize, top: f64) -> f64 {
    let Some(cm) = &model.ctx else { return 0.0; };
    if !ctx_text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) { return 0.0; }
    let n_chars = text.chars().count();
    let cf = model.char_context_features(ctx_text, text);
    let mut x = [0.0f64; 17];
    x[0] = rank as f64; x[1] = score; x[2] = score - top; x[3] = n_chars as f64;
    x[4] = if n_chars == 1 { 1.0 } else { 0.0 };
    x[5..9].copy_from_slice(&cf);
    if cm.dim > 9 {
        let wf = model.word_context_features(ctx_text, text);
        x[9..17].copy_from_slice(&wf);
    }
    let mut l = cm.intercept;
    for d in 0..cm.dim { l += ((x[d] - cm.mean[d]) / cm.scale[d]) * cm.coef[d]; }
    if cm.cache_bonus > 0.0 && n_chars >= 2 && ctx_text.contains(text) { l += cm.cache_bonus; }
    l
}

pub(crate) fn correction_thresholds(model: &RerankModel) -> (f64, f64) {
    model.ctx.as_ref().map(|c| (c.corr_min_gap, c.corr_min_ctx_gain)).unwrap_or((2000.0, 1.2))
}

pub(crate) fn apply_context(
    model: &RerankModel,
    out: &mut Vec<ScoredCandidate>,
    k: u32,
    raw_len: u32,
    ctx_text: &str,
) {
    let Some(cm) = &model.ctx else { return; };
    if !ctx_text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) { return; }
    let idx: Vec<usize> = out.iter().enumerate()
        .filter(|(_, sc)| sc.cand.span.start == 0 && sc.cand.span.end == k && sc.raw_end == raw_len)
        .map(|(i, _)| i)
        .collect();
    if idx.len() < 2 { return; }
    let mut scores: Vec<f64> = Vec::with_capacity(idx.len());
    for &i in &idx { scores.push(out[i].cand.score.0 as f64); }
    let top = scores.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let ctx_ids = if cm.dim > 9 {
        let clean: String = ctx_text.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).collect();
        Some(model.segment_ids(&clean))
    } else { None };
    let mut logits: Vec<f64> = Vec::with_capacity(idx.len());
    for (rank, &oi) in idx.iter().enumerate() {
        let sc = &out[oi].cand;
        let n_chars = sc.text.chars().count();
        let cf = model.char_context_features(ctx_text, &sc.text);
        let mut x = [0.0f64; 17];
        x[0] = rank as f64; x[1] = scores[rank]; x[2] = scores[rank] - top; x[3] = n_chars as f64;
        x[4] = if n_chars == 1 { 1.0 } else { 0.0 };
        x[5..9].copy_from_slice(&cf);
        if cm.dim > 9 {
            let wf = model.word_context_features_with_ids(ctx_ids.as_deref().unwrap_or(&[]), &sc.text);
            x[9..17].copy_from_slice(&wf);
        }
        let mut l = cm.intercept;
        for d in 0..cm.dim { l += ((x[d] - cm.mean[d]) / cm.scale[d]) * cm.coef[d]; }
        // 文档/会话缓存：最近前文出现过的多字词（≥2 汉字）优先复用。
        if cm.cache_bonus > 0.0 && n_chars >= 2 && ctx_text.contains(&sc.text) {
            l += cm.cache_bonus;
        }
        logits.push(l);
    }
    let mut best = 0usize;
    for j in 1..logits.len() {
        if logits[j] > logits[best] { best = j; }
    }
    if best == 0 || logits[best] - logits[0] < cm.gate_margin { return; }
    // 重排：最佳完整候选提前到完整候选首位（其余保持原顺序）
    let mut new_idx: Vec<usize> = idx.clone();
    new_idx.remove(best);
    new_idx.insert(0, idx[best]);
    let mut rest: Vec<usize> = (0..out.len()).filter(|i| !idx.contains(i)).collect();
    let mut full_order: Vec<usize> = new_idx;
    // 非完整候选按原位置插在完整候选后（与原输出排序口径保持一致）
    full_order.append(&mut rest);
    let old = std::mem::take(out);
    let mut slots: Vec<Option<ScoredCandidate>> = old.into_iter().map(Some).collect();
    for i in full_order {
        if let Some(sc) = slots.get_mut(i).and_then(|s| s.take()) {
            out.push(sc);
        }
    }
}

fn apply_base(model: &RerankModel, out: &mut Vec<ScoredCandidate>, k: u32, raw_len: u32) {
    let mut idx: Vec<usize> = Vec::new();
    for (i, sc) in out.iter().enumerate() {
        if sc.cand.span.start == 0 && sc.cand.span.end == k && sc.raw_end == raw_len {
            idx.push(i);
        }
    }
    if idx.len() < 2 {
        return;
    }
    let mut base: Vec<[f64; BASE_DIM]> = Vec::with_capacity(idx.len());
    let mut eng: Vec<f64> = Vec::with_capacity(idx.len());
    let mut top = f64::NEG_INFINITY;
    for &i in &idx {
        base.push(model.base_features(&out[i].cand.text));
        let e = out[i].cand.score.0 as f64;
        eng.push(e);
        if e > top {
            top = e;
        }
    }
    let mut mx = [f64::NEG_INFINITY; BASE_DIM];
    for f in &base {
        for d in 0..BASE_DIM {
            if f[d] > mx[d] {
                mx[d] = f[d];
            }
        }
    }
    let mut scored: Vec<(usize, f64)> = Vec::with_capacity(idx.len());
    for (j, &i) in idx.iter().enumerate() {
        let b = base[j];
        let mut x = [0.0f64; DIM];
        x[0] = eng[j];
        x[1] = eng[j] - top;
        for d in 0..BASE_DIM {
            x[2 + d] = b[d];
            x[2 + BASE_DIM + d] = b[d] - mx[d];
        }
        x[DIM - 1] = out[i].cand.span.end as f64;
        scored.push((i, model.logit(&x)));
    }
    let orig_idx = idx[0];
    let orig_logit = scored
        .iter()
        .find(|&&(i, _)| i == orig_idx)
        .map(|x| x.1)
        .unwrap_or(f64::NEG_INFINITY);
    scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    if scored[0].0 != orig_idx && (scored[0].1 - orig_logit) < model.gate_margin {
        return;
    }
    let full_set: Vec<usize> = scored.iter().map(|x| x.0).collect();
    let mut order: Vec<usize> = full_set.clone();
    let mut is_full = vec![false; out.len()];
    for &i in &full_set {
        is_full[i] = true;
    }
    for i in 0..out.len() {
        if !is_full[i] {
            order.push(i);
        }
    }
    let mut slots: Vec<Option<ScoredCandidate>> = out.drain(..).map(Some).collect();
    let mut rebuilt: Vec<ScoredCandidate> = Vec::with_capacity(order.len());
    for i in order {
        if let Some(c) = slots[i].take() {
            rebuilt.push(c);
        }
    }
    *out = rebuilt;
}

fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// 分层加载：各文件可在任一数据层目录中（基础包优先，随后可选包）。
pub(crate) fn load_from_dirs(dirs: &[PathBuf]) -> Option<RerankModel> {
    let bin = find_in(dirs, "rerank-char.bin")?;
    let json = find_in(dirs, "rerank-char.json")?;
    let word = find_in(dirs, "rerank-word.bin")?;
    let mut model = RerankModel::load(&bin, &json, &word)?;
    if let (Some(sb), Some(sj)) = (
        find_in(dirs, "rerank-slot.bin"),
        find_in(dirs, "rerank-slot.json"),
    ) {
        if let Some((slot, lr)) = load_slot_files(&sb, &sj) {
            model.slot = Some(slot);
            model.slot_lr = Some(lr);
        }
    }
    if let Some(cj) = find_in(dirs, "ctx-rerank.json") {
        model.ctx = load_ctx_model(&cj);
    }
    Some(model)
}

