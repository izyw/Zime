//! 双拼编码层：音节级键位表（见 `dp_tables.rs`）+ 键串解码。
//!
//! 规范拼音层是唯一事实：`decode` 把双拼键串还原成规范音节序列（两键一音节；一码多音节
//! 时给出多条路径，如 `lo` 码同时还原 `lo` 与 `luo`），后续流水线与全拼完全一致。

use std::collections::HashMap;
use std::sync::OnceLock;

use super::dp_tables;
use super::syllables::SYLLABLES;
use super::SyllablePath;
use crate::types::CodecKind;

struct Table {
    /// 音节 id → 两键码（高字节在前）
    encode: Vec<u16>,
    /// 两键码 → 音节 id 列表（按 id 升序；通常 1 个，`lo`/`luo` 为 2 个）
    decode: HashMap<u16, Vec<u16>>,
}

fn build(codes: &[&str]) -> Table {
    debug_assert_eq!(codes.len(), SYLLABLES.len());
    let mut encode = Vec::with_capacity(codes.len());
    let mut decode: HashMap<u16, Vec<u16>> = HashMap::new();
    for (id, c) in codes.iter().enumerate() {
        let b = c.as_bytes();
        let key = ((b[0] as u16) << 8) | b[1] as u16;
        encode.push(key);
        decode.entry(key).or_default().push(id as u16);
    }
    Table { encode, decode }
}

fn table(kind: CodecKind) -> Option<&'static Table> {
    static ZIRAN: OnceLock<Table> = OnceLock::new();
    static MS: OnceLock<Table> = OnceLock::new();
    static XIAOHE: OnceLock<Table> = OnceLock::new();
    match kind {
        CodecKind::Full => None,
        CodecKind::DoublePinyinZiran => Some(ZIRAN.get_or_init(|| build(&dp_tables::ZIRAN))),
        CodecKind::DoublePinyinMs => Some(MS.get_or_init(|| build(&dp_tables::MS))),
        CodecKind::DoublePinyinXiaohe => Some(XIAOHE.get_or_init(|| build(&dp_tables::XIAOHE))),
    }
}

/// 把规范音节 id 序列编码为该双拼方案的键串（每音节两键）。全拼或越界 id 返回 None。
pub fn encode(kind: CodecKind, ids: &[u16]) -> Option<String> {
    let t = table(kind)?;
    let mut s = String::with_capacity(ids.len() * 2);
    for &id in ids {
        let key = *t.encode.get(id as usize)?;
        s.push((key >> 8) as u8 as char);
        s.push((key & 0xff) as u8 as char);
    }
    Some(s)
}

/// 双拼键串解码：每两个有效字符为一键码，`'` 为可忽略的分隔符；`;` 仅微软方案（ing 键）合法。
///
/// 无完整码对、任一码不在键位表、或字符非法时返回空（与全拼 `segment` 一致：不完整输入无路径）。
/// 结果按音节 id 序列字典序排列（一码多音节时先小 id），最多 `max_paths` 条。
pub fn decode(raw: &str, kind: CodecKind, max_paths: usize) -> Vec<SyllablePath> {
    let Some(t) = table(kind) else {
        return Vec::new();
    };
    if max_paths == 0 || raw.is_empty() {
        return Vec::new();
    }
    let mut chars: Vec<(u32, u8)> = Vec::with_capacity(raw.len());
    for (i, b) in raw.bytes().enumerate() {
        if b == b'\'' {
            continue;
        }
        if b == b';' {
            if kind != CodecKind::DoublePinyinMs {
                return Vec::new();
            }
            chars.push((i as u32, b));
            continue;
        }
        if !b.is_ascii_alphabetic() {
            return Vec::new();
        }
        chars.push((i as u32, b.to_ascii_lowercase()));
    }
    if chars.is_empty() || chars.len() % 2 != 0 {
        return Vec::new();
    }
    let n = chars.len() / 2;
    let mut options: Vec<(&[u16], u32)> = Vec::with_capacity(n);
    for k in 0..n {
        let first = chars[2 * k].1;
        let second = chars[2 * k + 1].1;
        let key = ((first as u16) << 8) | second as u16;
        let list = match t.decode.get(&key) {
            Some(list) => list,
            None => {
                // 兼容：j/q/x/y 后误按全拼敲 u（应为 ü 键）时，按方案换成各自的 ü 键再查一次
                // （自然码/小鹤 v，微软 y）。如自然码 `igxu` → cheng + xu（「程序」）。
                // 原码在表内时保持原义优先（lu/lv 等本就有独立键位，不参与替换）。
                let alt = if matches!(first, b'j' | b'q' | b'x' | b'y') && second == b'u' {
                    let u_key = if kind == CodecKind::DoublePinyinMs { b'y' } else { b'v' };
                    t.decode.get(&(((first as u16) << 8) | u_key as u16))
                } else {
                    None
                };
                match alt {
                    Some(list) => list,
                    None => return Vec::new(),
                }
            }
        };
        options.push((list.as_slice(), chars[2 * k + 1].0 + 1));
    }
    fn go(
        options: &[(&[u16], u32)],
        pos: usize,
        max_paths: usize,
        ids: &mut Vec<u16>,
        ends: &mut Vec<u32>,
        out: &mut Vec<SyllablePath>,
    ) {
        if out.len() >= max_paths {
            return;
        }
        if pos == options.len() {
            out.push(SyllablePath {
                ids: ids.clone(),
                byte_ends: ends.clone(),
            });
            return;
        }
        for &id in options[pos].0 {
            if out.len() >= max_paths {
                return;
            }
            ids.push(id);
            ends.push(options[pos].1);
            go(options, pos + 1, max_paths, ids, ends, out);
            ids.pop();
            ends.pop();
        }
    }
    let mut out = Vec::new();
    let mut ids = Vec::with_capacity(n);
    let mut ends = Vec::with_capacity(n);
    go(&options, 0, max_paths, &mut ids, &mut ends, &mut out);
    out
}

/// 按方案编码类型切分/解码原始键串（全拼 → `segment`，双拼 → `decode`）。
pub fn segment_for(kind: CodecKind, raw: &str, max_paths: usize) -> Vec<SyllablePath> {
    if kind.is_double_pinyin() {
        decode(raw, kind, max_paths)
    } else {
        super::segment(raw, max_paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pinyin::syllable_id;

    fn ids(s: &str) -> Vec<u16> {
        s.split(' ')
            .map(|p| syllable_id(p).unwrap_or_else(|| panic!("未知音节 {p}")))
            .collect()
    }

    fn seqs(paths: &[SyllablePath]) -> Vec<Vec<&'static str>> {
        paths
            .iter()
            .map(|p| {
                p.ids
                    .iter()
                    .map(|&i| crate::pinyin::syllable_str(i).unwrap())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn encode_matches_reference() {
        // 与自然码/微软/小鹤公开键位一致
        let z = CodecKind::DoublePinyinZiran;
        assert_eq!(encode(z, &ids("shuang")).unwrap(), "ud");
        assert_eq!(encode(z, &ids("zhuang")).unwrap(), "vd");
        assert_eq!(encode(z, &ids("ni hao")).unwrap(), "nihk"); // 仅拼码串，不插分隔
        let m = CodecKind::DoublePinyinMs;
        assert_eq!(encode(m, &ids("bing")).unwrap(), "b;");
        assert_eq!(encode(m, &ids("ju")).unwrap(), "jy");
        assert_eq!(encode(m, &ids("er")).unwrap(), "or");
        let x = CodecKind::DoublePinyinXiaohe;
        assert_eq!(encode(x, &ids("shuang")).unwrap(), "ul");
        assert_eq!(encode(x, &ids("bing")).unwrap(), "bk");
        assert_eq!(encode(x, &ids("lv")).unwrap(), "lv");
        assert!(encode(CodecKind::Full, &ids("ni")).is_none());
    }

    #[test]
    fn decode_basic_and_conflict() {
        let z = CodecKind::DoublePinyinZiran;
        let p = decode("vd", z, 8);
        assert_eq!(seqs(&p), vec![vec!["zhuang"]]);
        assert_eq!(p[0].byte_ends, vec![2]);
        // lo 码同时对应 lo 与 luo（按 id 序）
        let p = decode("lo", z, 8);
        assert_eq!(seqs(&p), vec![vec!["lo"], vec!["luo"]]);
        // 多音节 + 分隔符：byte_ends 仍按原始字节偏移（raw = vd'loba）
        let p = decode("vd'loba", z, 8);
        assert_eq!(
            seqs(&p),
            vec![
                vec!["zhuang", "lo", "ba"],
                vec!["zhuang", "luo", "ba"]
            ]
        );
        assert_eq!(p[0].byte_ends, vec![2, 5, 7]);
        // 奇数键 / 未知码 / 非字母
        assert!(decode("v", z, 8).is_empty());
        assert!(decode("bb", z, 8).is_empty()); // `bb` = b+ou，音节表无 `bou`
        assert!(decode("v ", z, 8).is_empty());
        assert!(decode("v1", z, 8).is_empty());
        // 分号只属于微软方案
        assert!(decode("b;", CodecKind::DoublePinyinMs, 8).len() == 1);
        assert_eq!(seqs(&decode("b;", CodecKind::DoublePinyinMs, 8)), vec![vec!["bing"]]);
        assert!(decode("b;", z, 8).is_empty());
    }

    #[test]
    fn roundtrip_all_syllables() {
        for kind in [
            CodecKind::DoublePinyinZiran,
            CodecKind::DoublePinyinMs,
            CodecKind::DoublePinyinXiaohe,
        ] {
            for sid in 0..SYLLABLES.len() as u16 {
                let code = encode(kind, &[sid]).unwrap();
                let back = decode(&code, kind, 8);
                assert!(
                    back.iter().any(|p| p.ids == vec![sid]),
                    "kind={kind:?} 音节={} 码={code} 回解失败",
                    SYLLABLES[sid as usize]
                );
            }
        }
    }

    #[test]
    fn decode_accepts_full_pinyin_u_for_umlaut_after_j_q_x_y() {
        // 三套方案：j/q/x/y 后误按全拼 u 都按本方案 ü 键回退解出正确音节
        for kind in [
            CodecKind::DoublePinyinZiran,
            CodecKind::DoublePinyinMs,
            CodecKind::DoublePinyinXiaohe,
        ] {
            for (raw, want) in [("ju", "ju"), ("qu", "qu"), ("xu", "xu"), ("yu", "yu")] {
                assert_eq!(seqs(&decode(raw, kind, 8)), vec![vec![want]], "kind={kind:?} raw={raw}");
            }
            // 多音节混合：自然码 ig = cheng，xu 回退为 xv → 程序
            if kind == CodecKind::DoublePinyinZiran {
                assert_eq!(seqs(&decode("igxu", kind, 8)), vec![vec!["cheng", "xu"]]);
            }
        }
        // 原码在表内时不被替换：lu 仍是 lu（不是 lv），lv 仍是 lv
        let z = CodecKind::DoublePinyinZiran;
        assert_eq!(seqs(&decode("lu", z, 8)), vec![vec!["lu"]]);
        assert_eq!(seqs(&decode("lv", z, 8)), vec![vec!["lv"]]);
        // 不满足条件仍返回空
        assert!(decode("bb", z, 8).is_empty());
    }

    #[test]
    fn segment_for_dispatches() {
        let z = CodecKind::DoublePinyinZiran;
        assert_eq!(seqs(&segment_for(z, "vd", 8)), vec![vec!["zhuang"]]);
        assert_eq!(seqs(&segment_for(CodecKind::Full, "zhuang", 8))[0], vec!["zhuang"]);
        assert_eq!(seqs(&segment_for(CodecKind::Full, "nihao", 8))[0], vec!["ni", "hao"]);
        assert_eq!(
            segment_for(CodecKind::Full, "nihao", 8),
            crate::pinyin::segment("nihao", 8)
        );
    }
}
