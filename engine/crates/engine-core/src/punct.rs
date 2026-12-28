//! 标点：方案标点表（扩展产物 tag=1 `punct.bin`）查询 + 成对符号补全（api-v0 §6）。
//!
//! 与宿主的分工：宿主可先查自己的 `punct_map`（自定义映射，含 sym_mid 开关）；本函数只处理
//! 方案标点表与全/半角规则，并按 `PunctOutput.caret` 给出成对符号内光标落点。
//!
//! 口径（与 rime `default.yaml` 的 `punctuator:` 两表一致）：
//! - `ascii_punct = true`：原样返回键字符（不查表）；
//! - `full_shape = true`：查 `full_shape` 表，未命中按全角转换（空格→U+3000，`'!'..='~'` 加 0xFEE0）；
//! - `full_shape = false`：查 `half_shape` 表，未命中返回 None（宿主退 ASCII 原样）；
//! - 表项为 `pair`（引号类）输出「左+右」且 caret=左半字符数；表项首候选是成对左半单字符
//!   （如 `[` → `「`、`(` → `（`）时补全成 `「」`/`（）` 且 caret=1；其余按首候选单字符输出。

use crate::data::{ext_tag, rd_u16, rd_u32, Workspace};
use crate::types::{PunctContext, PunctOutput, SchemaId};

const PUNCT_MAGIC: &[u8; 4] = b"ZPNC";
const PUNCT_VERSION: u32 = 1;

/// 成对符号（左，右）。
pub const PAIRS: &[(&str, &str)] = &[
    ("(", ")"),
    ("（", "）"),
    ("[", "]"),
    ("［", "］"),
    ("【", "】"),
    ("{", "}"),
    ("｛", "｝"),
    ("<", ">"),
    ("〈", "〉"),
    ("《", "》"),
    ("「", "」"),
    ("『", "』"),
    ("〔", "〕"),
    ("〖", "〗"),
    ("“", "”"),
    ("‘", "’"),
    ("〝", "〞"),
    ("\"", "\""),
    ("'", "'"),
];

/// 若 `s` 是成对符号的左半单字符，返回「左+右」与光标落点（左半字符数，通常 1）。
pub fn pair_complete(s: &str) -> Option<(String, u16)> {
    PAIRS.iter().find(|(l, _)| *l == s).map(|(l, r)| {
        let mut t = String::with_capacity(l.len() + r.len());
        t.push_str(l);
        t.push_str(r);
        (t, l.chars().count() as u16)
    })
}

/// 半角 ASCII 可打印字符转全角（空格 → U+3000；`'!'..='~'` 加 0xFEE0）；其余原样。
pub fn to_fullwidth(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' ' => out.push('\u{3000}'),
            '!'..='~' => out.push(char::from_u32(c as u32 + 0xFEE0).unwrap_or(c)),
            _ => out.push(c),
        }
    }
    out
}

fn read_str<'a>(data: &'a [u8], off: &mut usize) -> Option<&'a str> {
    let len = rd_u16(data, *off)? as usize;
    *off += 2;
    let s = std::str::from_utf8(data.get(*off..*off + len)?).ok()?;
    *off += len;
    Some(s)
}

/// 在扩展产物中查 key（`full=true` 查 full_shape 表，否则 half_shape 表）。
fn lookup<'a>(data: &'a [u8], full: bool, key: &str) -> Option<(Vec<&'a str>, bool)> {
    if data.len() < 8 || &data[0..4] != PUNCT_MAGIC || rd_u32(data, 4)? != PUNCT_VERSION {
        return None;
    }
    let mut off = 8usize;
    for table in 0..2usize {
        let count = rd_u32(data, off)? as usize;
        off += 4;
        let want = (table == 0) == full;
        for _ in 0..count {
            let k = read_str(data, &mut off)?;
            let flags = *data.get(off)?;
            off += 1;
            let cnum = *data.get(off)? as usize;
            off += 1;
            let mut cands = Vec::with_capacity(cnum);
            for _ in 0..cnum {
                cands.push(read_str(data, &mut off)?);
            }
            if want && k == key {
                return Some((cands, flags & 1 != 0));
            }
        }
    }
    None
}

/// 查当前方案标点表（api-v0 §6）：纯函数、不读时钟、不修改状态。
pub fn punct(
    ws: &Workspace,
    schema: &SchemaId,
    key: &str,
    ctx: &PunctContext,
) -> Option<PunctOutput> {
    // 方案必须存在（标点表目前为全局共享表）
    let _ = ws.schema(schema).ok()?;
    let mut chars = key.chars();
    chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if ctx.ascii_punct {
        return Some(PunctOutput {
            text: key.to_string(),
            caret: None,
        });
    }
    if let Some(data) = ws.ext_bytes(ext_tag::PUNCT) {
        if let Some((cands, is_pair)) = lookup(data, ctx.full_shape, key) {
            if let Some(first) = cands.first() {
                if is_pair && cands.len() >= 2 {
                    let left = cands[0];
                    let right = cands[1];
                    return Some(PunctOutput {
                        text: format!("{left}{right}"),
                        caret: Some(left.chars().count() as u16),
                    });
                }
                if let Some((text, caret)) = pair_complete(first) {
                    return Some(PunctOutput {
                        text,
                        caret: Some(caret),
                    });
                }
                return Some(PunctOutput {
                    text: (*first).to_string(),
                    caret: None,
                });
            }
        }
    }
    if ctx.full_shape {
        Some(PunctOutput {
            text: to_fullwidth(key),
            caret: None,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_str(v: &mut Vec<u8>, s: &str) {
        v.extend_from_slice(&(s.len() as u16).to_le_bytes());
        v.extend_from_slice(s.as_bytes());
    }

    fn entry(v: &mut Vec<u8>, key: &str, cands: &[&str], pair: bool) {
        put_str(v, key);
        v.push(if pair { 1 } else { 0 });
        v.push(cands.len() as u8);
        for c in cands {
            put_str(v, c);
        }
    }

    fn sample_table() -> Vec<u8> {
        let full: Vec<(&str, &[&str], bool)> = vec![
            (",", &["，"], false),
            ("<", &["《", "〈"], false),
            ("[", &["「", "【"], false),
            ("(", &["（"], false),
            ("'", &["‘", "’"], true),
            (" ", &["　"], false),
        ];
        let half: Vec<(&str, &[&str], bool)> = vec![
            (",", &["，"], false),
            ("{", &["「"], false),
            ("$", &["¥"], false),
        ];
        let mut v = Vec::new();
        v.extend_from_slice(PUNCT_MAGIC);
        v.extend_from_slice(&PUNCT_VERSION.to_le_bytes());
        for table in [&full, &half] {
            v.extend_from_slice(&(table.len() as u32).to_le_bytes());
            for (k, c, p) in table {
                entry(&mut v, k, c, *p);
            }
        }
        v
    }

    #[test]
    fn lookup_full_and_half() {
        let data = sample_table();
        let (c, p) = lookup(&data, true, "<").unwrap();
        assert_eq!(c, vec!["《", "〈"]);
        assert!(!p);
        let (c, p) = lookup(&data, true, "'").unwrap();
        assert_eq!(c, vec!["‘", "’"]);
        assert!(p);
        let (c, _) = lookup(&data, false, "$").unwrap();
        assert_eq!(c, vec!["¥"]);
        assert!(lookup(&data, false, "<").is_none());
    }

    #[test]
    fn pair_complete_and_fullwidth() {
        assert_eq!(pair_complete("（").unwrap(), ("（）".to_string(), 1));
        assert_eq!(pair_complete("「").unwrap(), ("「」".to_string(), 1));
        assert!(pair_complete("）").is_none());
        assert!(pair_complete("，").is_none());
        assert_eq!(to_fullwidth(" "), "\u{3000}");
        assert_eq!(to_fullwidth("a"), "ａ");
        assert_eq!(to_fullwidth("，"), "，");
    }
}
