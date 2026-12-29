//! 英文词表与中英混输表（`english.bin`，扩展 tag=4，magic `ZENG` v1）的只读查询。
//!
//! 二进制布局（小端）：
//! ```text
//! [4] "ZENG" | u32 version | u32 n_eng | u32 eng_rec_off | u32 eng_str_off | u32 n_sections
//! sections[n_sections] × 16 B: u8 codec_tag | [u8;3] 保留 | u32 n | u32 rec_off | u32 str_off
//! 记录区（英文主表在前，随后按 sections 顺序；每条 16 B）：
//!   u32 key_off | u32 text_off | u32 weight | u16 key_len | u16 text_len
//! 字符串区：各节字符串（key、text 按记录顺序连续存放）
//! ```
//! `key_off`/`text_off` 是文件内绝对字节偏移。每节记录按
//! `(key 字节序升序, weight 降序, text 字节序升序)` 排序；查询直接用二分与顺序扫描
//! 读 mmap 数据：零解析、零常驻索引、无分配（除返回结果本身）。
//!
//! 口径（api-v0 §7）：
//! - 英文主表（全方案共用）：`raw`（已小写）与 `key` 精确相等给精确候选（同 key 多文本按
//!   权重降序）；前缀补全只在无拼音切分时启用（`ok`→`okay` 等），由调用方控制上限；
//! - 中英混输表按 `CodecKind::tag()` 分节（0=全拼 1=自然码 2=微软 3=小鹤），整串精确匹配。

use crate::data::{rd_u16, rd_u32};

pub const ENGLISH_MAGIC: &[u8; 4] = b"ZENG";
pub const ENGLISH_VERSION: u32 = 1;
/// 头部固定长度：magic(4) + version(4) + n_eng(4) + eng_rec_off(4) + eng_str_off(4) + n_sections(4)。
pub(crate) const HEAD_LEN: usize = 24;
/// 每个混输 section 的头部长度：codec_tag(1) + 保留(3) + n(4) + rec_off(4) + str_off(4)。
pub(crate) const SEC_LEN: usize = 16;
/// 每条记录固定长度：key_off(4) + text_off(4) + weight(4) + key_len(2) + text_len(2)。
pub(crate) const REC_LEN: usize = 16;

struct Sec {
    n: usize,
    rec: usize,
}

struct Layout {
    n_eng: usize,
    eng_rec: usize,
    n_sec: usize,
}

fn layout(data: &[u8]) -> Option<Layout> {
    if data.len() < HEAD_LEN || &data[0..4] != ENGLISH_MAGIC {
        return None;
    }
    if rd_u32(data, 4)? != ENGLISH_VERSION {
        return None;
    }
    let n_eng = rd_u32(data, 8)? as usize;
    let eng_rec = rd_u32(data, 12)? as usize;
    let _eng_str = rd_u32(data, 16)?;
    let n_sec = rd_u32(data, 20)? as usize;
    if n_sec > 16 {
        return None;
    }
    let sec_bytes = n_sec.checked_mul(SEC_LEN)?;
    if HEAD_LEN.checked_add(sec_bytes)? > data.len() {
        return None;
    }
    if eng_rec
        .checked_add(n_eng.checked_mul(REC_LEN)?)?
        > data.len()
    {
        return None;
    }
    for i in 0..n_sec {
        let base = HEAD_LEN + i * SEC_LEN;
        let _tag = *data.get(base)?;
        let n = rd_u32(data, base + 4)? as usize;
        let rec = rd_u32(data, base + 8)? as usize;
        let _str = rd_u32(data, base + 12)?;
        if rec.checked_add(n.checked_mul(REC_LEN)?)? > data.len() {
            return None;
        }
    }
    Some(Layout {
        n_eng,
        eng_rec,
        n_sec,
    })
}

/// 在若干小 section 头（≤16）里按 tag 查节信息；不建临时 Vec（每步两次查询零分配）。
fn find_sec(data: &[u8], lay: &Layout, tag: u8) -> Option<Sec> {
    for i in 0..lay.n_sec {
        let base = HEAD_LEN + i * SEC_LEN;
        if *data.get(base)? == tag {
            let n = rd_u32(data, base + 4)? as usize;
            let rec = rd_u32(data, base + 8)? as usize;
            return Some(Sec { n, rec });
        }
    }
    None
}

/// 读第 `i` 条记录：`(key, text, weight)`；越界或非 UTF-8 返回 None（不 panic）。
fn rec_at<'a>(data: &'a [u8], rec_off: usize, i: usize) -> Option<(&'a str, &'a str, u32)> {
    let base = rec_off.checked_add(i.checked_mul(REC_LEN)?)?;
    let key_off = rd_u32(data, base)? as usize;
    let text_off = rd_u32(data, base + 4)? as usize;
    let weight = rd_u32(data, base + 8)?;
    let key_len = rd_u16(data, base + 12)? as usize;
    let text_len = rd_u16(data, base + 14)? as usize;
    let key = data.get(key_off..key_off.checked_add(key_len)?)?;
    let text = data.get(text_off..text_off.checked_add(text_len)?)?;
    Some((
        std::str::from_utf8(key).ok()?,
        std::str::from_utf8(text).ok()?,
        weight,
    ))
}

/// 二分：第一处 `key >= raw` 的记录下标。
fn lower_bound(data: &[u8], rec_off: usize, n: usize, raw: &str) -> usize {
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let k = rec_at(data, rec_off, mid).map(|(k, _, _)| k).unwrap_or("");
        if k < raw {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// 在某节里取与 `raw` 精确相等的全部文本（按存储顺序：权重降序、文本字节序）。
fn exact_texts<'a>(data: &'a [u8], rec: usize, n: usize, raw: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = lower_bound(data, rec, n, raw);
    while i < n {
        match rec_at(data, rec, i) {
            Some((k, t, _)) if k == raw => {
                out.push(t);
                i += 1;
            }
            _ => break,
        }
    }
    out
}

/// 英文主表精确命中（同 key 多文本按权重降序、文本字节序）。
pub(crate) fn lookup_exact<'a>(data: &'a [u8], raw: &str) -> Vec<&'a str> {
    let Some(lay) = layout(data) else {
        return Vec::new();
    };
    exact_texts(data, lay.eng_rec, lay.n_eng, raw)
}

/// 中英混输表整串精确命中（`codec_tag` 选节；无该节返回空）。
pub(crate) fn lookup_mix<'a>(data: &'a [u8], codec_tag: u8, raw: &str) -> Vec<&'a str> {
    let Some(lay) = layout(data) else {
        return Vec::new();
    };
    let Some(sec) = find_sec(data, &lay, codec_tag) else {
        return Vec::new();
    };
    exact_texts(data, sec.rec, sec.n, raw)
}

/// 英文主表前缀补全：`key` 以 `raw` 开头且更长；按（key 长度升序、权重降序、key 字节序、
/// 文本字节序）取前 `limit` 条，返回 `(key, text, weight)`。
pub(crate) fn lookup_prefix<'a>(
    data: &'a [u8],
    raw: &str,
    limit: usize,
) -> Vec<(&'a str, &'a str, u32)> {
    let Some(lay) = layout(data) else {
        return Vec::new();
    };
    if limit == 0 || raw.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(&'a str, &'a str, u32)> = Vec::new();
    let mut i = lower_bound(data, lay.eng_rec, lay.n_eng, raw);
    while i < lay.n_eng {
        let Some((k, t, w)) = rec_at(data, lay.eng_rec, i) else {
            break;
        };
        if !k.starts_with(raw) {
            break;
        }
        if k.len() > raw.len() {
            found.push((k, t, w));
        }
        i += 1;
    }
    found.sort_by(|a, b| {
        a.0.len()
            .cmp(&b.0.len())
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.as_bytes().cmp(b.0.as_bytes()))
            .then_with(|| a.1.as_bytes().cmp(b.1.as_bytes()))
    });
    found.truncate(limit);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 按格式手工构造一段样例数据（与 engine-compiler 的编码结果同布局）。
    fn sample(eng: &[(&str, &str, u32)], mix: &[(u8, &[(&str, &str)])]) -> Vec<u8> {
        let head_len = HEAD_LEN + mix.len() * SEC_LEN;
        let mut rec_offs = Vec::new();
        let mut cur = head_len;
        rec_offs.push(cur);
        cur += eng.len() * REC_LEN;
        for (_, es) in mix {
            rec_offs.push(cur);
            cur += es.len() * REC_LEN;
        }
        let mut str_offs = Vec::new();
        let mut scur = cur;
        str_offs.push(scur);
        scur += eng.iter().map(|(k, t, _)| k.len() + t.len()).sum::<usize>();
        for (_, es) in mix {
            str_offs.push(scur);
            scur += es.iter().map(|(k, t)| k.len() + t.len()).sum::<usize>();
        }
        let mut out = vec![0u8; scur];
        out[0..4].copy_from_slice(ENGLISH_MAGIC);
        out[4..8].copy_from_slice(&ENGLISH_VERSION.to_le_bytes());
        out[8..12].copy_from_slice(&(eng.len() as u32).to_le_bytes());
        out[12..16].copy_from_slice(&(rec_offs[0] as u32).to_le_bytes());
        out[16..20].copy_from_slice(&(str_offs[0] as u32).to_le_bytes());
        out[20..24].copy_from_slice(&(mix.len() as u32).to_le_bytes());
        for (i, (tag, es)) in mix.iter().enumerate() {
            let b = HEAD_LEN + i * SEC_LEN;
            out[b] = *tag;
            out[b + 4..b + 8].copy_from_slice(&(es.len() as u32).to_le_bytes());
            out[b + 8..b + 12].copy_from_slice(&(rec_offs[i + 1] as u32).to_le_bytes());
            out[b + 12..b + 16].copy_from_slice(&(str_offs[i + 1] as u32).to_le_bytes());
        }
        let mut kcur = str_offs[0] as u32;
        for (i, (k, t, w)) in eng.iter().enumerate() {
            let b = rec_offs[0] + i * REC_LEN;
            let ko = kcur;
            out[ko as usize..ko as usize + k.len()].copy_from_slice(k.as_bytes());
            kcur += k.len() as u32;
            let to = kcur;
            out[to as usize..to as usize + t.len()].copy_from_slice(t.as_bytes());
            kcur += t.len() as u32;
            out[b..b + 4].copy_from_slice(&ko.to_le_bytes());
            out[b + 4..b + 8].copy_from_slice(&to.to_le_bytes());
            out[b + 8..b + 12].copy_from_slice(&w.to_le_bytes());
            out[b + 12..b + 14].copy_from_slice(&(k.len() as u16).to_le_bytes());
            out[b + 14..b + 16].copy_from_slice(&(t.len() as u16).to_le_bytes());
        }
        for (si, (_, es)) in mix.iter().enumerate() {
            let mut kcur = str_offs[si + 1] as u32;
            for (i, (k, t)) in es.iter().enumerate() {
                let b = rec_offs[si + 1] + i * REC_LEN;
                let ko = kcur;
                out[ko as usize..ko as usize + k.len()].copy_from_slice(k.as_bytes());
                kcur += k.len() as u32;
                let to = kcur;
                out[to as usize..to as usize + t.len()].copy_from_slice(t.as_bytes());
                kcur += t.len() as u32;
                out[b..b + 4].copy_from_slice(&ko.to_le_bytes());
                out[b + 4..b + 8].copy_from_slice(&to.to_le_bytes());
                out[b + 12..b + 14].copy_from_slice(&(k.len() as u16).to_le_bytes());
                out[b + 14..b + 16].copy_from_slice(&(t.len() as u16).to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn exact_prefix_and_mix_queries() {
        let data = sample(
            &[
                // 记录必须按 (key 升序, 权重降序, text 升序) 排列，与编译器产出一致。
                ("iphone", "iPhone", 999),
                ("iphone", "iPhone 18 Pro", 3),
                ("ok", "OK", 1),
                ("ok", "ok", 1),
                ("okay", "okay", 1),
                ("okx", "OKX", 1),
            ],
            &[
                (0, &[("okma", "OK吗"), ("okma", "OK嘛"), ("xguang", "X光")]),
                (3, &[("xgl", "X光")]),
            ],
        );
        assert_eq!(lookup_exact(&data, "ok"), vec!["OK", "ok"]);
        assert_eq!(lookup_exact(&data, "iphone"), vec!["iPhone", "iPhone 18 Pro"]);
        assert!(lookup_exact(&data, "nope").is_empty());
        // 前缀：短 key 优先（okx 长 3 先于 okay 长 4），其次权重降序，再按 key 字节序
        let pre = lookup_prefix(&data, "ok", 10);
        assert_eq!(
            pre.iter().map(|(k, _, _)| *k).collect::<Vec<_>>(),
            vec!["okx", "okay"]
        );
        assert!(lookup_prefix(&data, "ok", 1).len() == 1);
        assert!(lookup_prefix(&data, "o", 10).len() == 4);
        assert!(lookup_prefix(&data, "", 10).is_empty());
        // 混输按 codec 分节
        assert_eq!(lookup_mix(&data, 0, "xguang"), vec!["X光"]);
        assert_eq!(lookup_mix(&data, 0, "okma"), vec!["OK吗", "OK嘛"]);
        assert_eq!(lookup_mix(&data, 3, "xgl"), vec!["X光"]);
        assert!(lookup_mix(&data, 3, "xguang").is_empty());
        assert!(lookup_mix(&data, 2, "xgd").is_empty());
        // 坏数据（magic/长度/版本）一律空结果，不 panic
        assert!(lookup_exact(b"XXXX", "ok").is_empty());
        let mut bad = data.clone();
        bad[4] = 9;
        assert!(lookup_exact(&bad, "ok").is_empty());
        let cut = &data[..HEAD_LEN + 4];
        assert!(lookup_exact(cut, "ok").is_empty());
        assert!(lookup_prefix(&data, "ok", 0).is_empty());
    }
}
