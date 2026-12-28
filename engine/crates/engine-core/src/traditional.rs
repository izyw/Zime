//! 简繁转换表（`traditional.bin`，扩展 tag=5，magic `ZTRD` v1）的只读查询。
//!
//! 来源：OpenCC `s2t` 的 `STCharacters.txt`（单字表）与 `STPhrases.txt`（短语表），每键取首选值。
//! 转换语义同 OpenCC 最长匹配：当前位置优先匹配最长短语，未命中查单字表，都不命中原样输出；
//! ASCII（英文/数字/符号）与 Emoji 等表外字符不做改动。
//!
//! 二进制布局（小端）：
//! ```text
//! [4] "ZTRD" | u32 version | u32 n_chars | u32 n_phrases | u32 n_buckets
//! u32 char_off | u32 phrase_off | u32 bucket_off | u32 str_off        （头 36 B）
//! 单字记录（每条 12 B，按码点升序）：u32 cp | u32 val_off | u16 val_len | u16 保留
//! 短语记录（每条 12 B，按 (首码点, 次码点) 桶序、桶内 key 字节序）：
//!   u32 key_off | u32 val_off | u16 key_len | u16 val_len
//! 桶表（每条 16 B，按 (c1, c2) 升序）：u32 c1 | u32 c2 | u32 start | u32 count
//! 字符串区：单字值（按单字记录序）随后短语 key/val（按短语记录序）
//! ```
//! 所有偏移均为文件内绝对字节偏移。查询直接读 mmap 切片：无解析缓存、零常驻索引。

use crate::data::{rd_u16, rd_u32, Workspace};

pub const TRADITIONAL_MAGIC: &[u8; 4] = b"ZTRD";
pub const TRADITIONAL_VERSION: u32 = 1;
/// 头部固定长度：magic(4) + version(4) + n_chars(4) + n_phrases(4) + n_buckets(4)
/// + char_off(4) + phrase_off(4) + bucket_off(4) + str_off(4)。
pub(crate) const HEAD_LEN: usize = 36;
/// 单字记录长度：cp(4) + val_off(4) + val_len(2) + 保留(2)。
pub(crate) const CHAR_REC_LEN: usize = 12;
/// 短语记录长度：key_off(4) + val_off(4) + key_len(2) + val_len(2)。
pub(crate) const PHRASE_REC_LEN: usize = 12;
/// 桶记录长度：c1(4) + c2(4) + start(4) + count(4)。
pub(crate) const BUCKET_REC_LEN: usize = 16;

/// 简繁表规模统计（`inspect` 展示与测试断言用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraditionalStats {
    pub chars: usize,
    pub phrases: usize,
    pub buckets: usize,
}

struct Layout {
    n_chars: usize,
    n_phrases: usize,
    n_buckets: usize,
    char_off: usize,
    phrase_off: usize,
    bucket_off: usize,
}

fn layout(data: &[u8]) -> Option<Layout> {
    if data.len() < HEAD_LEN || &data[0..4] != TRADITIONAL_MAGIC {
        return None;
    }
    if rd_u32(data, 4)? != TRADITIONAL_VERSION {
        return None;
    }
    let n_chars = rd_u32(data, 8)? as usize;
    let n_phrases = rd_u32(data, 12)? as usize;
    let n_buckets = rd_u32(data, 16)? as usize;
    let char_off = rd_u32(data, 20)? as usize;
    let phrase_off = rd_u32(data, 24)? as usize;
    let bucket_off = rd_u32(data, 28)? as usize;
    let str_off = rd_u32(data, 32)? as usize;
    if str_off > data.len() {
        return None;
    }
    if char_off.checked_add(n_chars.checked_mul(CHAR_REC_LEN)?)? > data.len() {
        return None;
    }
    if phrase_off.checked_add(n_phrases.checked_mul(PHRASE_REC_LEN)?)? > data.len() {
        return None;
    }
    if bucket_off.checked_add(n_buckets.checked_mul(BUCKET_REC_LEN)?)? > data.len() {
        return None;
    }
    Some(Layout {
        n_chars,
        n_phrases,
        n_buckets,
        char_off,
        phrase_off,
        bucket_off,
    })
}

fn slice_str<'a>(data: &'a [u8], off: usize, len: usize) -> Option<&'a str> {
    let end = off.checked_add(len)?;
    std::str::from_utf8(data.get(off..end)?).ok()
}

fn char_rec<'a>(data: &'a [u8], lay: &Layout, i: usize) -> Option<(u32, &'a str)> {
    let base = lay.char_off.checked_add(i.checked_mul(CHAR_REC_LEN)?)?;
    let cp = rd_u32(data, base)?;
    let off = rd_u32(data, base + 4)? as usize;
    let len = rd_u16(data, base + 8)? as usize;
    Some((cp, slice_str(data, off, len)?))
}

fn phrase_rec<'a>(data: &'a [u8], lay: &Layout, i: usize) -> Option<(&'a str, &'a str)> {
    if i >= lay.n_phrases {
        return None;
    }
    let base = lay.phrase_off.checked_add(i.checked_mul(PHRASE_REC_LEN)?)?;
    let koff = rd_u32(data, base)? as usize;
    let voff = rd_u32(data, base + 4)? as usize;
    let klen = rd_u16(data, base + 8)? as usize;
    let vlen = rd_u16(data, base + 10)? as usize;
    Some((slice_str(data, koff, klen)?, slice_str(data, voff, vlen)?))
}

fn bucket_rec(data: &[u8], lay: &Layout, i: usize) -> Option<(u32, u32, usize, usize)> {
    let base = lay.bucket_off.checked_add(i.checked_mul(BUCKET_REC_LEN)?)?;
    let c1 = rd_u32(data, base)?;
    let c2 = rd_u32(data, base + 4)?;
    let start = rd_u32(data, base + 8)? as usize;
    let count = rd_u32(data, base + 12)? as usize;
    Some((c1, c2, start, count))
}

/// 单字表查询：按码点二分（表按 cp 升序）。
fn char_val<'a>(data: &'a [u8], lay: &Layout, cp: u32) -> Option<&'a str> {
    let (mut lo, mut hi) = (0usize, lay.n_chars);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let (mcp, val) = char_rec(data, lay, mid)?;
        if mcp == cp {
            return Some(val);
        }
        if mcp < cp {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    None
}

/// 短语桶查询：按 (c1, c2) 二分，返回桶内短语记录区间 `[start, start+count)`。
fn bucket_range(
    data: &[u8],
    lay: &Layout,
    c1: u32,
    c2: u32,
) -> Option<(usize, usize)> {
    let key = (c1, c2);
    let (mut lo, mut hi) = (0usize, lay.n_buckets);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let (m1, m2, start, count) = bucket_rec(data, lay, mid)?;
        match (m1, m2).cmp(&key) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                if start.checked_add(count)? > lay.n_phrases {
                    return None;
                }
                return Some((start, count));
            }
        }
    }
    None
}

/// 可能出现在简繁表里的字符范围（CJK 各面 + 〇 U+3007）；表外字符（ASCII、标点、Emoji）直接跳过查表。
#[inline]
fn may_convert(cp: u32) -> bool {
    cp == 0x3007
        || (0x3400..=0x4DBF).contains(&cp)
        || (0x4E00..=0x9FFF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0x20000..=0x3FFFF).contains(&cp)
}

/// 把 `text` 追加转换为繁体写入 `out`（调用方负责先清空）；返回结果是否与原文不同。
/// 数据无效（magic/版本/截断）时原样输出并返回 false。
pub(crate) fn convert(data: &[u8], text: &str, out: &mut String) -> bool {
    let Some(lay) = layout(data) else {
        out.push_str(text);
        return false;
    };
    out.reserve(text.len() + 8);
    let mut i = 0usize;
    while i < text.len() {
        let rest = &text[i..];
        let c1 = match rest.chars().next() {
            Some(c) => c,
            None => break,
        };
        let cp1 = c1 as u32;
        if !may_convert(cp1) {
            out.push(c1);
            i += c1.len_utf8();
            continue;
        }
        // 短语最长匹配：先按（首字符, 次字符）定位桶，桶内找 rest 的最长前缀键。
        let mut best_val: Option<&str> = None;
        let mut best_len = 0usize;
        if let Some(c2) = rest.chars().nth(1) {
            if let Some((start, count)) = bucket_range(data, &lay, cp1, c2 as u32) {
                for k in start..start + count {
                    let Some((key, val)) = phrase_rec(data, &lay, k) else {
                        break;
                    };
                    if key.len() > best_len && rest.starts_with(key) {
                        best_len = key.len();
                        best_val = Some(val);
                    }
                }
            }
        }
        if let Some(val) = best_val {
            out.push_str(val);
            i += best_len;
            continue;
        }
        // 单字表未命中：原样输出该字符。
        match char_val(data, &lay, cp1) {
            Some(v) => out.push_str(v),
            None => out.push(c1),
        }
        i += c1.len_utf8();
    }
    out != text
}

/// 简繁表规模（`traditional.bin` 未登记或损坏时返回 None）。
pub fn stats(data: &[u8]) -> Option<TraditionalStats> {
    let lay = layout(data)?;
    Some(TraditionalStats {
        chars: lay.n_chars,
        phrases: lay.n_phrases,
        buckets: lay.n_buckets,
    })
}

/// 简繁表规模（工作区未登记 `traditional.bin` 时返回 None；`inspect` 展示用）。
pub fn traditional_stats(ws: &Workspace) -> Option<TraditionalStats> {
    stats(ws.traditional_data()?)
}

/// 按简繁表把 `text` 转成繁体（无表或无变化时返回原文拷贝）；供测试与工具使用。
pub fn to_traditional(ws: &Workspace, text: &str) -> String {
    match ws.traditional_data() {
        Some(data) => {
            let mut out = String::new();
            convert(data, text, &mut out);
            out
        }
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 按读取端布局手工构造样例（须与 engine-compiler 写出端一致）：
    /// chars 按 cp 升序；phrases 以 (c1, c2) 排序，桶内按 key 字节序。
    fn sample(chars: &[(u32, &str)], phrases: &[(&str, &str)]) -> Vec<u8> {
        let mut chars: Vec<(u32, &str)> = chars.to_vec();
        chars.sort_by_key(|c| c.0);
        let n_chars = chars.len();
        let mut phr: Vec<(&str, &str)> = phrases.to_vec();
        phr.sort_by(|a, b| {
            let ka: Vec<u32> = a.0.chars().map(|c| c as u32).collect();
            let kb: Vec<u32> = b.0.chars().map(|c| c as u32).collect();
            (ka[0], ka[1])
                .cmp(&(kb[0], kb[1]))
                .then_with(|| a.0.as_bytes().cmp(b.0.as_bytes()))
        });
        let mut buckets: Vec<(u32, u32, usize, usize)> = Vec::new();
        for (i, (k, _)) in phr.iter().enumerate() {
            let cs: Vec<u32> = k.chars().map(|c| c as u32).collect();
            let (c1, c2) = (cs[0], cs[1]);
            match buckets.last_mut() {
                Some(b) if b.0 == c1 && b.1 == c2 => b.3 += 1,
                _ => buckets.push((c1, c2, i, 1)),
            }
        }
        let char_off = HEAD_LEN;
        let phrase_off = char_off + n_chars * CHAR_REC_LEN;
        let bucket_off = phrase_off + phr.len() * PHRASE_REC_LEN;
        let str_off = bucket_off + buckets.len() * BUCKET_REC_LEN;
        let mut strs: Vec<u8> = Vec::new();
        let mut char_recs: Vec<(u32, u32, u16)> = Vec::new();
        for &(cp, v) in &chars {
            char_recs.push((cp, (str_off + strs.len()) as u32, v.len() as u16));
            strs.extend_from_slice(v.as_bytes());
        }
        let mut phr_recs: Vec<(u32, u32, u16, u16)> = Vec::new();
        for (k, v) in &phr {
            let ko = (str_off + strs.len()) as u32;
            strs.extend_from_slice(k.as_bytes());
            let vo = (str_off + strs.len()) as u32;
            strs.extend_from_slice(v.as_bytes());
            phr_recs.push((ko, vo, k.len() as u16, v.len() as u16));
        }
        let mut out = Vec::new();
        out.extend_from_slice(TRADITIONAL_MAGIC);
        out.extend_from_slice(&TRADITIONAL_VERSION.to_le_bytes());
        out.extend_from_slice(&(n_chars as u32).to_le_bytes());
        out.extend_from_slice(&(phr.len() as u32).to_le_bytes());
        out.extend_from_slice(&(buckets.len() as u32).to_le_bytes());
        out.extend_from_slice(&(char_off as u32).to_le_bytes());
        out.extend_from_slice(&(phrase_off as u32).to_le_bytes());
        out.extend_from_slice(&(bucket_off as u32).to_le_bytes());
        out.extend_from_slice(&(str_off as u32).to_le_bytes());
        for (cp, off, len) in char_recs {
            out.extend_from_slice(&cp.to_le_bytes());
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        for (ko, vo, kl, vl) in phr_recs {
            out.extend_from_slice(&ko.to_le_bytes());
            out.extend_from_slice(&vo.to_le_bytes());
            out.extend_from_slice(&kl.to_le_bytes());
            out.extend_from_slice(&vl.to_le_bytes());
        }
        for (c1, c2, start, count) in &buckets {
            out.extend_from_slice(&c1.to_le_bytes());
            out.extend_from_slice(&c2.to_le_bytes());
            out.extend_from_slice(&(*start as u32).to_le_bytes());
            out.extend_from_slice(&(*count as u32).to_le_bytes());
        }
        out.extend_from_slice(&strs);
        out
    }

    fn run(data: &[u8], text: &str) -> (bool, String) {
        let mut out = String::new();
        let changed = convert(data, text, &mut out);
        (changed, out)
    }

    #[test]
    fn longest_phrase_then_char() {
        // 单字：国→國、汉→漢、发→發、头→頭；短语：中国→中國、头发→頭髮、发→短语“头发”优先
        let d = sample(
            &[(0x56FD, "國"), (0x6C49, "漢"), (0x53D1, "發"), (0x5934, "頭")],
            &[("中国", "中國"), ("头发", "頭髮")],
        );
        assert_eq!(stats(&d), Some(TraditionalStats { chars: 4, phrases: 2, buckets: 2 }));

        // 短语最长匹配
        assert_eq!(run(&d, "中国"), (true, "中國".to_string()));
        assert_eq!(run(&d, "头发"), (true, "頭髮".to_string()));
        // 短语未命中退回单字表
        assert_eq!(run(&d, "国汉"), (true, "國漢".to_string()));
        // 短语与单字混排：头发长（短语）+ 国（单字）
        assert_eq!(run(&d, "头发国"), (true, "頭髮國".to_string()));
        // ASCII 与标点原样保留
        assert_eq!(run(&d, "Hello 中国 123!"), (true, "Hello 中國 123!".to_string()));
        // 无可转换字符：结果与原文相同
        assert_eq!(run(&d, "Hello 123!"), (false, "Hello 123!".to_string()));
        // 单字表中不存在的汉字原样输出
        assert_eq!(run(&d, "你好"), (false, "你好".to_string()));
        // 短语优先于单字（“中国”整词命中 → 中國；单独“中”回退单字表仍为“中”）
        let d2 = sample(&[(0x4E2D, "中"), (0x56FD, "國")], &[("中国", "中國")]);
        assert_eq!(run(&d2, "中国中"), (true, "中國中".to_string()));
    }

    #[test]
    fn longest_match_wins_within_same_bucket() {
        // 同一 (首字, 次字) 桶内三个不同长度的键：中国 → 中國、中国人 → 中國人、中国人民 → 中國人民
        let d = sample(
            &[(0x4E2D, "中"), (0x56FD, "國"), (0x4EBA, "人"), (0x6C11, "民")],
            &[
                ("中国", "中國"),
                ("中国人", "中國人"),
                ("中国人民", "中國人民"),
            ],
        );
        assert_eq!(run(&d, "中国人民"), (true, "中國人民".to_string()));
        assert_eq!(run(&d, "中国人"), (true, "中國人".to_string()));
        assert_eq!(run(&d, "中国"), (true, "中國".to_string()));
        // 剩余字符回退单字（中国人后面跟“民”→ 单字表）
        assert_eq!(run(&d, "中国民"), (true, "中國民".to_string()));
    }

    #[test]
    fn bad_data_falls_back_to_original() {
        let d = sample(&[(0x56FD, "國")], &[("中国", "中國")]);
        // magic 错
        let mut bad = d.clone();
        bad[0] = b'X';
        assert_eq!(run(&bad, "中国"), (false, "中国".to_string()));
        // 版本不符
        let mut bad = d.clone();
        bad[4] = 9;
        assert_eq!(run(&bad, "中国"), (false, "中国".to_string()));
        // 截断
        let bad = &d[..HEAD_LEN + 3];
        assert_eq!(run(bad, "中国"), (false, "中国".to_string()));
        // 空数据
        assert_eq!(run(&[], "中国"), (false, "中国".to_string()));
        assert!(stats(&d[..10]).is_none());
    }
}
