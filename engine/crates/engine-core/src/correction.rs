//! 全拼自动纠错（P2，C6）：纯拼写规则，移植自宿主 `zime-server/src/correct.rs`。
//!
//! 只对「原拼写本身不是合法拼音」的明确手误做纠正，且仅在无拼音切分的全拼分支
//! 兜底启用（不压过简拼/英文/日期/符号等正常候选，也不作用于双拼键位）：
//! 1. 纯规则去冗：消掉相邻重复字母后成为合法拼音（`baiidu` → `baidu`）直接采纳；
//! 2. 单步编辑候选：枚举相邻字母对调、删一个多余字母、补一个漏打字母、改一个错字母
//!    得到的合法拼音（`shejih` → `sheji`、`beijign` → `beijing`、`beijng` → `beijing`、
//!    `zhonguo` → `zhongguo`、`nohao` → `nihao`），由流水线逐个探测纠正后拼写的首候选分，
//!    取最高且达到 `CORRECTION_MIN_SCORE` 的一个。
//!
//! 原拼写本身能切成合法拼音（`jiucuo`、`caijian`、`badiu`、`faan`、`benneng` 等）时
//! 一律不纠错，避免把正确词「纠」成别的词。

use crate::pinyin;
use crate::types::Score;

/// 采纳纠正拼写所需的首候选最低分（引擎定点分，4×SCALE）。
/// 词典常见词首候选约 5.2–5.6×SCALE（百度 5.30、设计 5.63、状态 5.63、你好 5.22），
/// 单字兜底为负分、低频词多在 3×SCALE 以下；取 4×SCALE 只放行「纠正后确为常见词」的情况。
pub(crate) const CORRECTION_MIN_SCORE: i64 = 4 * Score::SCALE;
/// 每个拼写最多探测的候选纠正拼写数。
pub(crate) const MAX_ALTERNATIVES: usize = 64;
/// 补打字母的候选字母表（按拼音里最常漏打的字母优先：i/u/n/g/h/a/e/o/v）。
const INSERT_LETTERS: &[u8] = b"iunghaeov";

/// 整串是否为合法拼音（全部小写 ASCII 字母，可按音节表完全切分）。
#[cfg(test)]
fn is_valid_pinyin(s: &str) -> bool {
    is_valid_pinyin_bytes(s.as_bytes())
}

/// 字节版合法性校验：小串用 u128 位图 DP（无堆分配），超长串退回 Vec。
fn is_valid_pinyin_bytes(b: &[u8]) -> bool {
    let n = b.len();
    if n == 0 || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    if n < 128 {
        let mut dp: u128 = 1;
        for i in 0..n {
            if dp & (1u128 << i) == 0 {
                continue;
            }
            let max = (i + pinyin::MAX_SYLLABLE_LEN).min(n);
            for j in (i + 1)..=max {
                if pinyin::is_syllable_bytes(&b[i..j]) {
                    dp |= 1u128 << j;
                }
            }
        }
        return dp & (1u128 << n) != 0;
    }
    let mut dp = vec![false; n + 1];
    dp[0] = true;
    for i in 0..n {
        if !dp[i] {
            continue;
        }
        let max = (i + pinyin::MAX_SYLLABLE_LEN).min(n);
        for j in (i + 1)..=max {
            if pinyin::is_syllable_bytes(&b[i..j]) {
                dp[j] = true;
            }
        }
    }
    dp[n]
}

/// 消掉相邻重复字母后是否变成合法拼音：仅当原串本身不合法时纠正（如 `baiidu` → `baidu`）。
/// 原串合法时不动，避免把 `faan`（fa+an）、`benneng`（ben+neng）这类跨音节重复改坏。
pub(crate) fn dedupe_typo(raw: &str) -> Option<String> {
    let b = raw.as_bytes();
    if b.len() < 3 || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    if is_valid_pinyin_bytes(b) {
        return None;
    }
    let mut out = String::with_capacity(b.len());
    let mut last: Option<u8> = None;
    for &c in b {
        if Some(c) == last {
            continue;
        }
        out.push(c as char);
        last = Some(c);
    }
    if out.as_bytes() != b && is_valid_pinyin_bytes(out.as_bytes()) {
        Some(out)
    } else {
        None
    }
}

/// 枚举非法拼写的候选纠正拼写（相邻字母对调 → 删多余字母 → 补漏打字母 → 改错字母），
/// 只保留与原串不同且是合法拼音者，去重后按生成顺序最多 `MAX_ALTERNATIVES` 个。
/// 补/改字母覆盖缺字（`beijng`→`beijing`、`zhonguo`→`zhongguo`）与错字
/// （`nohao`→`nihao`）两类手误；漏打/改错字母只在长度 5–10 时启用，避免把打字中途
/// 的前缀纠正掉（`nhao`/`ihao` 应保持空页），也避免长串枚举大量合法备选拖慢刷新。
/// 候选在复用缓冲里校验，仅合法者才分配 `String`。
/// 邻键误触候选拼写：对合法拼音输入也生成单键相邻替换后的合法拼写（最多 32 个），
/// 用于输入本身有合法但低分候选时的容错候选（体验型纠错，不替代精确词）。
pub(crate) fn neighbor_alternatives(raw: &str) -> Vec<String> {
    let b = raw.as_bytes();
    if b.len() < 4 || b.len() > 16 || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return Vec::new();
    }
    fn nb(c: u8) -> &'static [u8] {
        match c {
            b'q' => b"wa", b'w' => b"qes", b'e' => b"wrd", b'r' => b"etf", b't' => b"ryg",
            b'y' => b"tuh", b'u' => b"yij", b'i' => b"uok", b'o' => b"ipl", b'p' => b"ol",
            b'a' => b"qsz", b's' => b"awdx", b'd' => b"sefc", b'f' => b"drtg", b'g' => b"ftyh",
            b'h' => b"gyuj", b'j' => b"huik", b'k' => b"jiol", b'l' => b"kop",
            b'z' => b"asx", b'x' => b"zsdc", b'c' => b"xdfv", b'v' => b"cfgb", b'b' => b"vghn",
            b'n' => b"bhjm", b'm' => b"njk", _ => b"",
        }
    }
    let mut out: Vec<String> = Vec::new();
    for i in 0..b.len() {
        for &c in nb(b[i]) {
            let mut v = b.to_vec();
            v[i] = c;
            if !is_valid_pinyin_bytes(&v) { continue; }
            let s = String::from_utf8(v).unwrap_or_default();
            if s != raw && !out.iter().any(|x| x == &s) {
                out.push(s);
                if out.len() >= 32 { return out; }
            }
        }
    }
    out
}

pub(crate) fn typo_alternatives(raw: &str) -> Vec<String> {
    let b = raw.as_bytes();
    if b.len() < 4 || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return Vec::new();
    }
    if is_valid_pinyin_bytes(b) {
        return Vec::new();
    }
    let n = b.len();
    // 超长非法串不做纠错：长串多为连续输入中的未完整切分前缀或随机串，
    // 逐候选重跑流水线开销大且纠正结果不可信（测试覆盖的最长手误为 15 键）。
    if n > 16 {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let push = |v: &[u8], out: &mut Vec<String>| {
        if v == b || v.is_empty() {
            return;
        }
        if out.iter().any(|x| x.as_bytes() == v) || !is_valid_pinyin_bytes(v) {
            return;
        }
        if out.len() < MAX_ALTERNATIVES {
            // v 只含小写 ASCII 字母：转 UTF-8 不会失败。
            out.push(String::from_utf8(v.to_vec()).unwrap_or_default());
        }
    };
    // 相邻字母对调（如 badiu → baidu；这里只对非法拼写生效，如 beijign → beijing）
    let mut v = b.to_vec();
    for i in 0..n.saturating_sub(1) {
        if b[i] == b[i + 1] {
            continue;
        }
        v.swap(i, i + 1);
        push(&v, &mut out);
        v.swap(i, i + 1);
        if out.len() >= MAX_ALTERNATIVES {
            return out;
        }
    }
    // 删一个多余字母（如 shejih → sheji、zhuangtail → zhuangtai）；长度至少 5 才启用，
    // 避免打字中途把前缀纠正掉
    if n >= 5 {
        let mut buf: Vec<u8> = Vec::with_capacity(n - 1);
        for i in 0..n {
            buf.clear();
            buf.extend_from_slice(&b[..i]);
            buf.extend_from_slice(&b[i + 1..]);
            push(&buf, &mut out);
            if out.len() >= MAX_ALTERNATIVES {
                return out;
            }
        }
    }
    // 移动一个字母（删一位后原位插到别处，两步编辑）：覆盖连续字母错序
    // （`jiasngu` → `jiangsu`）；仅在单步结果不多时补充，避免候选爆炸。
    if (5..=10).contains(&n) && out.len() < 16 {
        let mut buf: Vec<u8> = Vec::with_capacity(n);
        let mut base: Vec<u8> = Vec::with_capacity(n - 1);
        for i in 0..n {
            let moved = b[i];
            base.clear();
            base.extend_from_slice(&b[..i]);
            base.extend_from_slice(&b[i + 1..]);
            for j in 0..=base.len() {
                buf.clear();
                buf.extend_from_slice(&base[..j]);
                buf.push(moved);
                buf.extend_from_slice(&base[j..]);
                push(&buf, &mut out);
                if out.len() >= MAX_ALTERNATIVES {
                    return out;
                }
            }
        }
    }
    // 补一个漏打字母（如 beijng → beijing、zhonguo → zhongguo、zongguo → zhongguo）；
    // 长度至少 4 才启用（`nih` 这类打字中途前缀不纠）
    if (5..=10).contains(&n) {
        let mut buf: Vec<u8> = Vec::with_capacity(n + 1);
        for i in 0..=n {
            for &c in INSERT_LETTERS {
                buf.clear();
                buf.extend_from_slice(&b[..i]);
                buf.push(c);
                buf.extend_from_slice(&b[i..]);
                push(&buf, &mut out);
                if out.len() >= MAX_ALTERNATIVES {
                    return out;
                }
            }
        }
    }
    // 改一个错字母（如 nohao → nihao、nihap → nihao）；仅在仍有余量时补充
    if (5..=10).contains(&n) {
        let mut buf: Vec<u8> = b.to_vec();
        for i in 0..n {
            let orig = buf[i];
            for c in b'a'..=b'z' {
                if c == orig {
                    continue;
                }
                buf[i] = c;
                push(&buf, &mut out);
                if out.len() >= MAX_ALTERNATIVES {
                    buf[i] = orig;
                    return out;
                }
            }
            buf[i] = orig;
        }
    }
    out
}

/// 字母在 QWERTY 键盘上的坐标（行、列；列按错位排布，相邻键水平差 1）。
fn key_pos(c: u8) -> Option<(i8, i8)> {
    const ROWS: [&[u8]; 3] = [b"qwertyuiop", b"asdfghjkl", b"zxcvbnm"];
    for (r, row) in ROWS.iter().enumerate() {
        if let Some(p) = row.iter().position(|&x| x == c) {
            let x = p as i8;
            return Some((r as i8, x));
        }
    }
    None
}

fn keys_adjacent(a: u8, b: u8) -> bool {
    let (Some((ra, xa)), Some((rb, xb))) = (key_pos(a), key_pos(b)) else {
        return false;
    };
    let dr = (ra - rb).abs();
    let dx = (xa - xb).abs();
    (dr == 0 && dx == 1) || (dr == 1 && dx <= 1)
}

/// 纠正拼写相对原串的手误代价（用于多个合法纠正拼写之间择优）：
/// 单字符替换且新旧字母在键盘上不相邻时扣 1×SCALE，键盘相邻错键（`p`→`o`）不扣。
/// 这样 `nihap` 的合法纠正 `nihao`（相邻键 o）优先于 `nihai`（远键 i），
/// 即使前者首候选词频略低。
pub(crate) fn typo_penalty(raw: &str, alt: &str) -> i64 {
    let a = raw.as_bytes();
    let b = alt.as_bytes();
    if a.len() != b.len() || a.len() != raw.len() {
        return 0;
    }
    let mut diff: Option<(u8, u8)> = None;
    for i in 0..a.len() {
        if a[i] != b[i] {
            if diff.is_some() {
                return 0;
            }
            diff = Some((a[i], b[i]));
        }
    }
    match diff {
        Some((from, to)) if !keys_adjacent(from, to) => Score::SCALE,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinyin_validation() {
        // 注：`o`/`e` 本身是合法音节，所以 `shijiee`/`zhongguoo` 这类尾字母重复仍算合法拼音
        for w in [
            "baidu", "badiu", "baidiu", "xian", "zhongguo", "faan", "benneng", "shijiee",
            "zhongguoo",
        ] {
            assert!(is_valid_pinyin(w), "{} 应为合法拼音", w);
        }
        for w in ["baii", "baiidu", "baiud", "baiduu", "shejih", "BEIJING", ""] {
            assert!(!is_valid_pinyin(w), "{} 应为非法拼音", w);
        }
    }

    #[test]
    fn dedupe_only_when_invalid() {
        assert_eq!(dedupe_typo("baiidu").as_deref(), Some("baidu"));
        assert_eq!(dedupe_typo("baiduu").as_deref(), Some("baidu"));
        assert_eq!(dedupe_typo("nihhaoo").as_deref(), Some("nihao"));
        assert_eq!(dedupe_typo("zhuangtaii").as_deref(), Some("zhuangtai"));
        assert_eq!(dedupe_typo("shijiee"), None); // 合法拼音（shi+jie+e）不动
        assert_eq!(dedupe_typo("faan"), None);
        assert_eq!(dedupe_typo("benneng"), None);
        assert_eq!(dedupe_typo("baidu"), None);
        assert_eq!(dedupe_typo("bii").as_deref(), Some("bi")); // 去冗后成合法单音节
        assert_eq!(dedupe_typo("bbb"), None);
        assert_eq!(dedupe_typo("BAIIDU"), None);
    }

    #[test]
    fn alternatives_for_typos() {
        assert!(typo_alternatives("shejih").contains(&"sheji".to_string()));
        assert!(typo_alternatives("zhuangtail").contains(&"zhuangtai".to_string()));
        assert!(typo_alternatives("beijign").contains(&"beijing".to_string()));
        // 缺字：补一个漏打字母
        assert!(typo_alternatives("beijng").contains(&"beijing".to_string()));
        assert!(typo_alternatives("zhonguo").contains(&"zhongguo".to_string()));
        assert!(typo_alternatives("zhogguo").contains(&"zhongguo".to_string()));
        // 错字：改一个字母
        assert!(typo_alternatives("nohao").contains(&"nihao".to_string()));
        assert!(typo_alternatives("nihap").contains(&"nihao".to_string()));
        // 两步移动一个字母：单步无解时的兜底
        assert!(typo_alternatives("jiasngu").contains(&"jiangsu".to_string()));
        // 键盘邻键替换不降权，远键替换降 1×SCALE
        assert_eq!(typo_penalty("nihap", "nihao"), 0);
        assert_eq!(typo_penalty("nihap", "nihai"), Score::SCALE);
        // 合法拼音不生成候选（不把正确词改坏）
        assert!(typo_alternatives("baidu").is_empty());
        assert!(typo_alternatives("badiu").is_empty());
        assert!(typo_alternatives("jiucuo").is_empty());
        // 太短不启用
        assert!(typo_alternatives("nih").is_empty());
        // 无法纠成合法拼音时为空
        assert!(typo_alternatives("qwerty").is_empty());
    }
}
