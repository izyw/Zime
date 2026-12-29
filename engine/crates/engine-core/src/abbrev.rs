//! 简拼索引（P2，C4）：`abbrev.bin`（tag=6，`ZABV` v1，小端）只读查询。
//!
//! 简拼口径：每个音节取全拼首字母组成缩写码（`zhong guo` → `zg`）；
//! `zh/ch/sh` 音节的首字母为 `z/c/s`，输入时 `zh/ch/sh` 既可以合并为一个声母缩写
//! （`zhg` → `zg` → 中国），也可以按两个音节缩写解释（`zhg` → `z+h+g`），
//! 查询端枚举两种解释分别查表。
//!
//! `abbrev.bin` 由 `engine-compiler` 在构建词典的同一次构建中产出：
//! - 头 32 字节：`magic(4)="ZABV" | version(4) | n_keys(4) | n_entries(4) | key_off(4) | entry_off(4) | str_off(4) | filter_off(4)`（v2 起末字段为键布隆过滤器偏移，文件尾追加位图，长度由 `n_keys` 推导；0 表示无过滤器）；
//! - key 记录 16 字节：`u32 str_off（文件内绝对偏移）| u16 key_len | u16 保留 | u32 entry_start | u32 n_entries`
//!   （按 key 字节序升序，查询端二分）；
//! - entry 记录 12 字节：`u32 word_id | i32 score | u32 lex_key_idx`（`lex_key_idx` 为词典
//!   `pinyin.full.lex` 的键序号，取规范音节 id 序列用于学习）；每个 key 下的条目已按
//!   `(score 降序, 词文本字节序升序, lex_key_idx 升序)` 排好序，查询端直接按顺序取；
//! - 字符串区：全部 key 字符串按记录序拼接。

use crate::data::Workspace;

pub const ABBREV_MAGIC: &[u8; 4] = b"ZABV";
pub const ABBREV_VERSION: u32 = 2;
pub const ABBREV_HEAD_LEN: usize = 32;
pub const ABBREV_KEY_REC_LEN: usize = 16;
pub const ABBREV_ENTRY_REC_LEN: usize = 12;
/// `expand_keys` 产出的候选码数量上限（防御病态输入下的组合爆炸）。
pub const EXPAND_LIMIT: usize = 64;
/// 简拼键布隆过滤器：每键 ≥4 bit（位图长度取 2 的幂、不小于 256 bit），k=4 位探测。
/// 简拼查询绝大多数未命中（实测约 7/8），先过过滤器可避免 ~19 层二分随机触达键记录页。
pub const ABBREV_FILTER_BITS_PER_KEY: u64 = 4;
pub const ABBREV_FILTER_K: u32 = 4;
pub const ABBREV_FILTER_MIN_BITS: usize = 256;

const OFF_VERSION: usize = 4;
const OFF_N_KEYS: usize = 8;
const OFF_N_ENTRIES: usize = 12;
const OFF_KEY_OFF: usize = 16;
const OFF_ENTRY_OFF: usize = 20;
const OFF_STR_OFF: usize = 24;
/// v2 新增：键布隆过滤器在文件内的偏移（u32，0 表示无过滤器）。
const OFF_FILTER_OFF: usize = 28;

/// 按键数推导布隆过滤器位图位数（2 的幂、≥ `ABBREV_FILTER_MIN_BITS`、≥ 每键 4 bit）。
/// 编译器写位与查询端探测共用同一推导，文件头只需存过滤器偏移。
pub fn abbrev_filter_bits(n_keys: usize) -> usize {
    let mut bits = ABBREV_FILTER_MIN_BITS;
    let want = (n_keys as u64).saturating_mul(ABBREV_FILTER_BITS_PER_KEY);
    while (bits as u64) < want && bits < (1usize << 40) {
        bits <<= 1;
    }
    bits
}

/// 简拼键布隆过滤器主哈希（FNV-1a 32，编译器写位、查询端探测共用）。
#[inline]
pub fn abbrev_key_hash(key: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in key.as_bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// 简拼键布隆过滤器第二哈希（独立初值，混洗后返回奇数步长）。
#[inline]
pub fn abbrev_key_step(key: &str) -> u32 {
    let mut h: u32 = 0x9e37_79b9;
    for &b in key.as_bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x85eb_ca6b);
    }
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h | 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbbrevStats {
    pub keys: usize,
    pub entries: usize,
}

/// 索引命中的一条词条（`word_id`/`lex_key_idx` 引用 `pinyin.full.lex`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AbbrevEntry {
    pub word_id: u32,
    pub score: i32,
    pub lex_key_idx: u32,
}

struct Layout {
    n_keys: usize,
    n_entries: usize,
    key_off: usize,
    entry_off: usize,
    str_off: usize,
    filter_off: usize,
    filter_len: usize,
    len: usize,
}

#[inline]
fn rd_u16(b: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    if end > b.len() {
        return None;
    }
    Some(u16::from_le_bytes([b[off], b[off + 1]]))
}

#[inline]
fn rd_u32(b: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    if end > b.len() {
        return None;
    }
    Some(u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]))
}

#[inline]
fn rd_i32(b: &[u8], off: usize) -> Option<i32> {
    rd_u32(b, off).map(|v| v as i32)
}

fn layout(data: &[u8]) -> Option<Layout> {
    if data.len() < ABBREV_HEAD_LEN || &data[0..4] != ABBREV_MAGIC {
        return None;
    }
    if rd_u32(data, OFF_VERSION)? != ABBREV_VERSION {
        return None;
    }
    let n_keys = rd_u32(data, OFF_N_KEYS)? as usize;
    let n_entries = rd_u32(data, OFF_N_ENTRIES)? as usize;
    let key_off = rd_u32(data, OFF_KEY_OFF)? as usize;
    let entry_off = rd_u32(data, OFF_ENTRY_OFF)? as usize;
    let str_off = rd_u32(data, OFF_STR_OFF)? as usize;
    let filter_off = rd_u32(data, OFF_FILTER_OFF)? as usize;
    let len = data.len();
    let key_bytes = n_keys.checked_mul(ABBREV_KEY_REC_LEN)?;
    let entry_bytes = n_entries.checked_mul(ABBREV_ENTRY_REC_LEN)?;
    if key_off < ABBREV_HEAD_LEN || entry_off < ABBREV_HEAD_LEN || str_off < ABBREV_HEAD_LEN {
        return None;
    }
    if key_off.checked_add(key_bytes)? > len {
        return None;
    }
    if entry_off.checked_add(entry_bytes)? > len {
        return None;
    }
    if str_off > len {
        return None;
    }
    // 字符串区按 key 记录顺序拼接，最后一个 key 的末尾即区尾；O(1) 校验能抓住尾部截断。
    if n_keys > 0 {
        let last = key_off + (n_keys - 1) * ABBREV_KEY_REC_LEN;
        let ks = rd_u32(data, last)? as usize;
        let kl = rd_u16(data, last + 4)? as usize;
        if ks < str_off || ks.checked_add(kl)? > len {
            return None;
        }
    }
    let filter_len = if filter_off == 0 {
        0
    } else {
        if filter_off < ABBREV_HEAD_LEN {
            return None;
        }
        let fl = abbrev_filter_bits(n_keys) / 8;
        if filter_off.checked_add(fl)? > len {
            return None;
        }
        fl
    };
    Some(Layout {
        n_keys,
        n_entries,
        key_off,
        entry_off,
        str_off,
        filter_off,
        filter_len,
        len,
    })
}

/// 读第 `i` 个 key 记录：`(key 字符串, entry_start, n_entries)`。
fn key_rec<'a>(data: &'a [u8], lay: &Layout, i: usize) -> Option<(&'a str, u32, u32)> {
    if i >= lay.n_keys {
        return None;
    }
    let rec = lay.key_off + i * ABBREV_KEY_REC_LEN;
    let str_off = rd_u32(data, rec)? as usize;
    let key_len = rd_u16(data, rec + 4)? as usize;
    let entry_start = rd_u32(data, rec + 8)?;
    let n_entries = rd_u32(data, rec + 12)?;
    if str_off < lay.str_off || str_off.checked_add(key_len)? > lay.len {
        return None;
    }
    if (entry_start as usize).checked_add(n_entries as usize)? > lay.n_entries {
        return None;
    }
    let s = std::str::from_utf8(&data[str_off..str_off + key_len]).ok()?;
    Some((s, entry_start, n_entries))
}

fn entry_rec(data: &[u8], lay: &Layout, i: usize) -> Option<AbbrevEntry> {
    if i >= lay.n_entries {
        return None;
    }
    let rec = lay.entry_off + i * ABBREV_ENTRY_REC_LEN;
    Some(AbbrevEntry {
        word_id: rd_u32(data, rec)?,
        score: rd_i32(data, rec + 4)?,
        lex_key_idx: rd_u32(data, rec + 8)?,
    })
}

/// 索引统计；坏数据或未登记时返回 `None`。
pub fn stats(data: &[u8]) -> Option<AbbrevStats> {
    let lay = layout(data)?;
    Some(AbbrevStats {
        keys: lay.n_keys,
        entries: lay.n_entries,
    })
}

/// 当前工作区的简拼索引统计（`abbrev.bin` 未登记时为 `None`）。
pub fn abbrev_stats(ws: &Workspace) -> Option<AbbrevStats> {
    ws.abbrev_data().and_then(stats)
}

/// 把输入串枚举成所有规范缩写码：`zh/ch/sh` 可合并为 `z/c/s`（声母缩写）
/// 或保留原样（两个音节的首字母缩写）；其余字符原样追加。
/// 非纯小写 ASCII 字母或空串返回空；候选数上限 `EXPAND_LIMIT`。
pub fn expand_keys(raw: &str) -> Vec<String> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() || !bytes.iter().all(|b| b.is_ascii_lowercase()) {
        return Vec::new();
    }
    let mut out: Vec<String> = vec![String::new()];
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if (c == 'z' || c == 'c' || c == 's')
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'h'
        {
            if out.len() * 2 <= EXPAND_LIMIT {
                let mut next: Vec<String> = Vec::with_capacity(out.len() * 2);
                for s in &out {
                    let mut merged = s.clone();
                    merged.push(c);
                    let mut split = s.clone();
                    split.push(c);
                    split.push('h');
                    next.push(merged);
                    next.push(split);
                }
                out = next;
            } else {
                for s in out.iter_mut() {
                    s.push(c);
                }
            }
            i += 2;
            continue;
        }
        for s in out.iter_mut() {
            s.push(c);
        }
        i += 1;
    }
    out
}

/// 简拼键布隆过滤器：可能包含该键返回 true；过滤器为空时恒 true。
#[inline]
fn filter_maybe(data: &[u8], lay: &Layout, key: &str) -> bool {
    if lay.filter_len == 0 {
        return true;
    }
    let mask = lay.filter_len * 8 - 1;
    let fb = &data[lay.filter_off..lay.filter_off + lay.filter_len];
    let step = (abbrev_key_step(key) as usize) & mask;
    let mut pos = (abbrev_key_hash(key) as usize) & mask;
    for _ in 0..ABBREV_FILTER_K {
        if fb[pos >> 3] & (1u8 << (pos & 7)) == 0 {
            return false;
        }
        pos = (pos + step) & mask;
    }
    true
}

/// 按缩写码二分查找索引，返回该码下前 `limit` 条（保持索引内顺序）。
/// 坏数据、未命中或 `key` 非小写字母时返回空。
pub(crate) fn lookup(data: &[u8], key: &str, limit: usize) -> Vec<AbbrevEntry> {
    let Some(lay) = layout(data) else {
        return Vec::new();
    };
    if key.is_empty() || limit == 0 || lay.n_keys == 0 {
        return Vec::new();
    }
    if !filter_maybe(data, &lay, key) {
        return Vec::new();
    }
    let kb = key.as_bytes();
    let mut lo = 0usize;
    let mut hi = lay.n_keys;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let Some((k, _, _)) = key_rec(data, &lay, mid) else {
            return Vec::new();
        };
        match k.as_bytes().cmp(kb) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                let Some((_, start, n)) = key_rec(data, &lay, mid) else {
                    return Vec::new();
                };
                let take = (n as usize).min(limit);
                let mut out = Vec::with_capacity(take);
                for j in 0..take {
                    match entry_rec(data, &lay, start as usize + j) {
                        Some(e) => out.push(e),
                        None => break,
                    }
                }
                return out;
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_u16(b: &mut [u8], off: usize, v: u16) {
        b[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn put_u32(b: &mut [u8], off: usize, v: u32) {
        b[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// 手工构造一份合法索引：keys 按字节序传入（每项 = (缩写码, [(word_id, score, key_idx)])）。
    fn sample(keys: &[(&str, &[(u32, i32, u32)])]) -> Vec<u8> {
        let n_keys = keys.len();
        let n_entries: usize = keys.iter().map(|(_, es)| es.len()).sum();
        let key_off = ABBREV_HEAD_LEN;
        let entry_off = key_off + n_keys * ABBREV_KEY_REC_LEN;
        let str_off = entry_off + n_entries * ABBREV_ENTRY_REC_LEN;
        let str_len: usize = keys.iter().map(|(k, _)| k.len()).sum();
        let mut buf = vec![0u8; str_off + str_len];
        buf[0..4].copy_from_slice(ABBREV_MAGIC);
        put_u32(&mut buf, OFF_VERSION, ABBREV_VERSION);
        put_u32(&mut buf, OFF_N_KEYS, n_keys as u32);
        put_u32(&mut buf, OFF_N_ENTRIES, n_entries as u32);
        put_u32(&mut buf, OFF_KEY_OFF, key_off as u32);
        put_u32(&mut buf, OFF_ENTRY_OFF, entry_off as u32);
        put_u32(&mut buf, OFF_STR_OFF, str_off as u32);
        let mut entry_cursor = 0usize;
        let mut str_cursor = str_off;
        for (i, (k, es)) in keys.iter().enumerate() {
            let rec = key_off + i * ABBREV_KEY_REC_LEN;
            buf[str_cursor..str_cursor + k.len()].copy_from_slice(k.as_bytes());
            put_u32(&mut buf, rec, str_cursor as u32);
            put_u16(&mut buf, rec + 4, k.len() as u16);
            put_u32(&mut buf, rec + 8, entry_cursor as u32);
            put_u32(&mut buf, rec + 12, es.len() as u32);
            str_cursor += k.len();
            for &(word_id, score, key_idx) in es.iter() {
                let er = entry_off + entry_cursor * ABBREV_ENTRY_REC_LEN;
                put_u32(&mut buf, er, word_id);
                put_u32(&mut buf, er + 4, score as u32);
                put_u32(&mut buf, er + 8, key_idx);
                entry_cursor += 1;
            }
        }
        buf
    }

    #[test]
    fn expand_merges_zh_ch_sh_or_keeps_split() {
        assert_eq!(expand_keys("zg"), vec!["zg".to_string()]);
        let mut zh = expand_keys("zhg");
        zh.sort();
        assert_eq!(zh, vec!["zg".to_string(), "zhg".to_string()]);
        let mut mixed = expand_keys("zsh");
        mixed.sort();
        assert_eq!(mixed, vec!["zs".to_string(), "zsh".to_string()]);
        // 两个可合并声母：4 种解释（zh 可并成 z，sh 可并成 s）
        let both = expand_keys("zhsh");
        assert_eq!(both.len(), 4);
        assert!(both.contains(&"zs".to_string()));
        assert!(both.contains(&"zsh".to_string()));
        assert!(both.contains(&"zhs".to_string()));
        assert!(both.contains(&"zhsh".to_string()));
        // 非纯小写字母或空串 → 空
        assert!(expand_keys("").is_empty());
        assert!(expand_keys("ZH").is_empty());
        assert!(expand_keys("z1").is_empty());
        assert!(expand_keys(" z").is_empty());
        // 病态输入受 EXPAND_LIMIT 限制
        let long = "zh".repeat(40);
        let out = expand_keys(&long);
        assert!(!out.is_empty() && out.len() <= EXPAND_LIMIT);
    }

    #[test]
    fn lookup_binary_search_and_order() {
        let d = sample(&[
            ("bj", &[(7, 900, 3)]),
            ("zg", &[(1, 500, 10), (2, 500, 11), (3, 100, 12)]),
        ]);
        let st = stats(&d).unwrap();
        assert_eq!(st.keys, 2);
        assert_eq!(st.entries, 4);
        let z = lookup(&d, "zg", 10);
        assert_eq!(
            z,
            vec![
                AbbrevEntry { word_id: 1, score: 500, lex_key_idx: 10 },
                AbbrevEntry { word_id: 2, score: 500, lex_key_idx: 11 },
                AbbrevEntry { word_id: 3, score: 100, lex_key_idx: 12 },
            ]
        );
        // limit 截断
        assert_eq!(lookup(&d, "zg", 2).len(), 2);
        // 命中小 key / 未命中 / 空 key / limit=0
        assert_eq!(lookup(&d, "bj", 10)[0].word_id, 7);
        assert!(lookup(&d, "zz", 10).is_empty());
        assert!(lookup(&d, "", 10).is_empty());
        assert!(lookup(&d, "zg", 0).is_empty());
    }

    #[test]
    fn bad_data_is_rejected() {
        let mut d = sample(&[("zg", &[(1, 500, 10)])]);
        // 改 magic
        let mut bad = d.clone();
        bad[0] = b'X';
        assert!(stats(&bad).is_none());
        assert!(lookup(&bad, "zg", 10).is_empty());
        // 改版本
        let mut bad = d.clone();
        put_u32(&mut bad, OFF_VERSION, 9);
        assert!(stats(&bad).is_none());
        // 截断
        d.truncate(d.len() - 1);
        assert!(stats(&d).is_none());
        // 空 / 过短
        assert!(stats(&[]).is_none());
        assert!(stats(&d[..10]).is_none());
        // str_off 越界
        let mut bad = sample(&[("zg", &[(1, 500, 10)])]);
        put_u32(&mut bad, OFF_STR_OFF, u32::MAX);
        assert!(stats(&bad).is_none());
    }

    #[test]
    fn filter_skips_absent_keys_and_hits_present() {
        let mut d = sample(&[("bj", &[(7, 900, 3)]), ("zg", &[(1, 500, 10)])]);
        // 在尾部追加 v2 键布隆过滤器并写入两个存在的键
        let bits = abbrev_filter_bits(2);
        assert_eq!(bits, ABBREV_FILTER_MIN_BITS);
        let filter_off = d.len();
        d.resize(filter_off + bits / 8, 0);
        put_u32(&mut d, OFF_FILTER_OFF, filter_off as u32);
        let mask = bits - 1;
        for key in ["bj", "zg"] {
            let step = (abbrev_key_step(key) as usize) & mask;
            let mut pos = (abbrev_key_hash(key) as usize) & mask;
            for _ in 0..ABBREV_FILTER_K {
                d[filter_off + (pos >> 3)] |= 1u8 << (pos & 7);
                pos = (pos + step) & mask;
            }
        }
        let lay = layout(&d).unwrap();
        assert_eq!(lay.filter_len, bits / 8);
        assert!(filter_maybe(&d, &lay, "bj"));
        assert!(filter_maybe(&d, &lay, "zg"));
        // 被过滤器拒绝的不存在键直接返回空；存在的键结果不受影响
        let absent = (0..100)
            .map(|i| format!("zz{i}"))
            .find(|k| !filter_maybe(&d, &lay, k))
            .expect("256-bit 4 位探测应存在过滤器未命中的键");
        assert!(lookup(&d, &absent, 10).is_empty());
        assert_eq!(lookup(&d, "zg", 10)[0].word_id, 1);
        assert!(lookup(&d, "zz", 10).is_empty());
        // 过滤器偏移越界 → 视为坏数据
        let bad_off = d.len() as u32;
        put_u32(&mut d, OFF_FILTER_OFF, bad_off);
        assert!(stats(&d).is_none());
    }
}
