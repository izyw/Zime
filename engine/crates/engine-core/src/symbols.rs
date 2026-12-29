//! 符号 / Emoji / v 面板数据（P2，C10；api-v0 §5 §7）。
//!
//! 两种扩展产物（只读 mmap，由 `engine-compiler build` 产出并在 manifest 登记）：
//! - `symbols.bin`（tag=2，magic `ZSYM`）：精确符号码组（`si`→④…，49 组）+ v 面板分类表（264 类）；
//! - `emoji.bin`（tag=3，magic `ZEMJ`）：中文词 →「词 + 空格 + emoji」附加表（opencc `emoji.txt`）。
//!
//! 本模块不做 IO；仅解析字节切片并做纯函数查询/分页。

use crate::data::Workspace;
use crate::types::{SymbolCategory, SymbolItem};

/// `symbols.bin` 魔数与版本（小端）。
pub const SYMBOLS_MAGIC: [u8; 4] = *b"ZSYM";
pub const SYMBOLS_VERSION: u32 = 1;
/// `emoji.bin` 魔数与版本（小端）。
/// v2 布局：`ZEMJ` + u32 ver(2) + u32 条数 + 条数 × u32 记录偏移（相对文件起点，升序）
/// + 记录区（每条：u16 长词、u16 长「词 + 空格 + emoji」附加文本）；键按 UTF-8 字节序升序。
pub const EMOJI_MAGIC: [u8; 4] = *b"ZEMJ";
pub const EMOJI_VERSION: u32 = 2;
/// `emoji.bin` 头部定长部分（magic + ver + count）。
const EMOJI_HEADER_LEN: usize = 12;

/// 文本是否含表情类（Emoji）字符：覆盖 emoji 主区、杂项/装饰符号区、星形补充与变体选择符 /
/// 键帽 / ZWJ 组合符；不含箭头、几何图形等文本符号（与宿主 `symbols.rs` 判定一致）。
pub fn is_emoji_text(s: &str) -> bool {
    s.chars().any(|c| {
        let u = c as u32;
        (0x1F000..=0x1FAFF).contains(&u)
            || (0x2600..=0x27BF).contains(&u)
            || matches!(u, 0x2B50 | 0x2B55 | 0x2B06 | 0x2B07 | 0xFE0F | 0x20E3 | 0x200D)
    })
}

/// v 面板数据查询（api-v0 §7）：全部符号分类（按分类索引顺序，未入索引的键按数据顺序追加）。
pub fn symbol_categories(ws: &Workspace) -> &[SymbolCategory] {
    ws.symbol_categories()
}

/// v 面板分页纯函数：取某分类条目列表的第 `page_index` 页（页大小 `page_size`）；越界返回空切片。
pub fn symbol_page(items: &[SymbolItem], page_index: u32, page_size: u16) -> &[SymbolItem] {
    if page_size == 0 {
        return &[];
    }
    let start = (page_index as usize).saturating_mul(page_size as usize);
    if start >= items.len() {
        return &[];
    }
    let end = start.saturating_add(page_size as usize).min(items.len());
    &items[start..end]
}

/// 取某分类下全部符号文本（供候选/测试；未找到返回 None）。
pub fn symbol_category<'a>(cats: &'a [SymbolCategory], key: &str) -> Option<&'a SymbolCategory> {
    cats.iter().find(|c| c.key == key)
}

// -- 二进制解析 -------------------------------------------------------------

fn rd_u16(data: &[u8], pos: &mut usize) -> Option<u16> {
    let end = pos.checked_add(2)?;
    let b = data.get(*pos..end)?;
    *pos = end;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn rd_u32(data: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let b = data.get(*pos..end)?;
    *pos = end;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// 读 `u16` 字节长度的 UTF-8 字符串（切片借用源数据）。
fn rd_str<'a>(data: &'a [u8], pos: &mut usize) -> Option<&'a str> {
    let n = rd_u16(data, pos)? as usize;
    let end = pos.checked_add(n)?;
    let b = data.get(*pos..end)?;
    *pos = end;
    std::str::from_utf8(b).ok()
}

fn check_header(data: &[u8], magic: &[u8; 4], version: u32) -> Option<usize> {
    if data.len() < 12 || &data[0..4] != magic {
        return None;
    }
    let mut pos = 4;
    if rd_u32(data, &mut pos)? != version {
        return None;
    }
    Some(pos)
}

/// 在 `symbols.bin` 里按精确符号码查组，返回该组候选文本（表内顺序；未命中或数据无效为 None）。
pub(crate) fn lookup_group<'a>(data: &'a [u8], code: &str) -> Option<Vec<&'a str>> {
    let mut pos = check_header(data, &SYMBOLS_MAGIC, SYMBOLS_VERSION)?;
    let groups = rd_u32(data, &mut pos)? as usize;
    for _ in 0..groups {
        let c = rd_str(data, &mut pos)?;
        let n = rd_u16(data, &mut pos)? as usize;
        if c == code {
            let mut out = Vec::with_capacity(n.min(64));
            for _ in 0..n {
                out.push(rd_str(data, &mut pos)?);
            }
            return Some(out);
        }
        for _ in 0..n {
            rd_str(data, &mut pos)?;
        }
    }
    None
}

/// 解析 `symbols.bin` 的分类表（`symbol_categories()` 首次调用时懒解析）。
pub(crate) fn parse_categories(data: &[u8]) -> Option<Vec<SymbolCategory>> {
    let mut pos = check_header(data, &SYMBOLS_MAGIC, SYMBOLS_VERSION)?;
    let groups = rd_u32(data, &mut pos)? as usize;
    for _ in 0..groups {
        rd_str(data, &mut pos)?;
        let n = rd_u16(data, &mut pos)? as usize;
        for _ in 0..n {
            rd_str(data, &mut pos)?;
        }
    }
    let cat_count = rd_u32(data, &mut pos)? as usize;
    let mut cats = Vec::with_capacity(cat_count.min(4096));
    for _ in 0..cat_count {
        let key = rd_str(data, &mut pos)?.to_string();
        let title = rd_str(data, &mut pos)?.to_string();
        let item_count = rd_u16(data, &mut pos)? as usize;
        let mut items = Vec::with_capacity(item_count.min(1024));
        for _ in 0..item_count {
            let text = rd_str(data, &mut pos)?.to_string();
            items.push(SymbolItem {
                text,
                code: key.clone(),
            });
        }
        cats.push(SymbolCategory { key, title, items });
    }
    Some(cats)
}

/// 按偏移表随机读取第 `idx` 条 `emoji.bin` 记录，返回（词、附加文本）。
fn emoji_record_at<'a>(data: &'a [u8], count: usize, idx: usize) -> Option<(&'a str, &'a str)> {
    if idx >= count {
        return None;
    }
    let table_end = EMOJI_HEADER_LEN.checked_add(count.checked_mul(4)?)?;
    let off_pos = EMOJI_HEADER_LEN.checked_add(idx.checked_mul(4)?)?;
    let b = data.get(off_pos..off_pos.checked_add(4)?)?;
    let off = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    if off < table_end || off >= data.len() {
        return None;
    }
    let mut pos = off;
    let key = rd_str(data, &mut pos)?;
    let text = rd_str(data, &mut pos)?;
    Some((key, text))
}

/// 在 `emoji.bin` 中按词查「词 + 空格 + emoji」附加文本（零堆分配：直接在 mmap 字节上二分）。
/// 数据无效 / 版本不符 / 未命中均返回 None。
pub(crate) fn lookup_emoji<'a>(data: &'a [u8], key: &str) -> Option<&'a str> {
    if data.len() < EMOJI_HEADER_LEN || &data[0..4] != &EMOJI_MAGIC {
        return None;
    }
    let ver = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if ver != EMOJI_VERSION {
        return None;
    }
    let count = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let table_end = EMOJI_HEADER_LEN.checked_add(count.checked_mul(4)?)?;
    if table_end > data.len() {
        return None;
    }
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let (k, t) = emoji_record_at(data, count, mid)?;
        match k.cmp(key) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return Some(t),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_str(out: &mut Vec<u8>, s: &str) {
        let b = s.as_bytes();
        out.extend_from_slice(&(b.len() as u16).to_le_bytes());
        out.extend_from_slice(b);
    }

    fn sample_symbols() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&SYMBOLS_MAGIC);
        out.extend_from_slice(&SYMBOLS_VERSION.to_le_bytes());
        // groups
        out.extend_from_slice(&2u32.to_le_bytes());
        put_str(&mut out, "si");
        out.extend_from_slice(&2u16.to_le_bytes());
        put_str(&mut out, "④");
        put_str(&mut out, "肆");
        put_str(&mut out, "ok");
        out.extend_from_slice(&1u16.to_le_bytes());
        put_str(&mut out, "👌");
        // cats
        out.extend_from_slice(&2u32.to_le_bytes());
        put_str(&mut out, "vfh");
        put_str(&mut out, "符号");
        out.extend_from_slice(&2u16.to_le_bytes());
        put_str(&mut out, "©");
        put_str(&mut out, "®");
        put_str(&mut out, "v1");
        put_str(&mut out, "数字变体");
        out.extend_from_slice(&1u16.to_le_bytes());
        put_str(&mut out, "一");
        out
    }

    fn sample_emoji() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&EMOJI_MAGIC);
        out.extend_from_slice(&EMOJI_VERSION.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        // 键按 UTF-8 字节序：「你好」<「微笑」；偏移表指向紧随其后的记录区
        let (k1, t1) = ("你好", "你好 👋");
        let (k2, t2) = ("微笑", "微笑 😊");
        let base = 12 + 2 * 4;
        let off1 = base;
        let off2 = base + 2 + k1.len() + 2 + t1.len();
        out.extend_from_slice(&(off1 as u32).to_le_bytes());
        out.extend_from_slice(&(off2 as u32).to_le_bytes());
        put_str(&mut out, k1);
        put_str(&mut out, t1);
        put_str(&mut out, k2);
        put_str(&mut out, t2);
        out
    }

    #[test]
    fn group_lookup_and_categories() {
        let data = sample_symbols();
        assert_eq!(lookup_group(&data, "si"), Some(vec!["④", "肆"]));
        assert_eq!(lookup_group(&data, "ok"), Some(vec!["👌"]));
        assert_eq!(lookup_group(&data, "absent"), None);
        // 坏数据不 panic
        assert_eq!(lookup_group(&[], "si"), None);
        assert_eq!(lookup_group(b"ZSYM", "si"), None);
        let mut bad = data.clone();
        bad[0] = b'X';
        assert_eq!(lookup_group(&bad, "si"), None);
        // 截断在字符串中间
        assert_eq!(lookup_group(&data[..data.len() - 3], "v1").and_then(|_| None::<()>), None);

        let cats = parse_categories(&data).expect("cats");
        assert_eq!(cats.len(), 2);
        assert_eq!(cats[0].key, "vfh");
        assert_eq!(cats[0].title, "符号");
        assert_eq!(cats[0].items.len(), 2);
        assert_eq!(cats[0].items[0], SymbolItem { text: "©".into(), code: "vfh".into() });
        assert_eq!(cats[1].items[0], SymbolItem { text: "一".into(), code: "v1".into() });
        assert!(parse_categories(&bad).is_none());
    }

    #[test]
    fn emoji_lookup_and_detect() {
        let data = sample_emoji();
        assert_eq!(lookup_emoji(&data, "你好"), Some("你好 👋"));
        assert_eq!(lookup_emoji(&data, "微笑"), Some("微笑 😊"));
        assert_eq!(lookup_emoji(&data, "缺"), None);
        assert_eq!(lookup_emoji(&data, "你好吗"), None);
        assert_eq!(lookup_emoji(&sample_symbols(), "微笑"), None);
        // 版本不符 / 截断 / 偏移越界 / 条数越界：不 panic，返回 None
        let mut old = data.clone();
        old[4..8].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(lookup_emoji(&old, "微笑"), None);
        assert_eq!(lookup_emoji(&data[..data.len() - 2], "微笑"), None);
        let mut bad = data.clone();
        bad[12..16].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(lookup_emoji(&bad, "你好"), None);
        let mut huge = data.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(lookup_emoji(&huge, "微笑"), None);
        assert_eq!(lookup_emoji(&data[..4], "微笑"), None);

        // 与宿主 symbols.rs 一致的表情判定
        assert!(is_emoji_text("😊"));
        assert!(is_emoji_text("4️⃣"));
        assert!(is_emoji_text("👌"));
        assert!(is_emoji_text("🀄"));
        assert!(!is_emoji_text("④"));
        assert!(!is_emoji_text("→"));
        assert!(!is_emoji_text("©"));
        assert!(!is_emoji_text(""));
    }

    #[test]
    fn panel_paging() {
        let items: Vec<SymbolItem> = (0..5)
            .map(|i| SymbolItem { text: i.to_string(), code: "k".into() })
            .collect();
        assert_eq!(symbol_page(&items, 0, 2).len(), 2);
        assert_eq!(symbol_page(&items, 2, 2)[0].text, "4");
        assert!(symbol_page(&items, 3, 2).is_empty());
        assert!(symbol_page(&items, 0, 0).is_empty());
        assert!(symbol_page(&[], 0, 7).is_empty());
        assert_eq!(symbol_page(&items, 0, 5).len(), 5);
    }
}
