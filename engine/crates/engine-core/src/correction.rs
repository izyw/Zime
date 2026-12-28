//! 全拼自动纠错（P2，C6）：纯拼写规则，移植自宿主 `zime-server/src/correct.rs`。
//!
//! 只对「原拼写本身不是合法拼音」的明确手误做纠正，且仅在无拼音切分的全拼分支
//! 兜底启用（不压过简拼/英文/日期/符号等正常候选，也不作用于双拼键位）：
//! 1. 纯规则去冗：消掉相邻重复字母后成为合法拼音（`baiidu` → `baidu`）直接采纳；
//! 2. 换位/删字母候选：枚举相邻字母对调与删一个多余字母得到的合法拼音
//!    （`shejih` → `sheji`、`zhuangtail` → `zhuangtai`、`beijign` → `beijing`），
//!    由流水线逐个探测纠正后拼写的首候选分，取最高且达到 `CORRECTION_MIN_SCORE` 的一个。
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
pub(crate) const MAX_ALTERNATIVES: usize = 16;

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

/// 枚举非法拼写的候选纠正拼写（相邻字母对调 + 长度 ≥5 时删一个多余字母），
/// 只保留与原串不同且是合法拼音者，去重后按生成顺序最多 `MAX_ALTERNATIVES` 个。
/// 候选在复用缓冲里校验，仅合法者才分配 `String`（非法输入下每步少几十次分配）。
pub(crate) fn typo_alternatives(raw: &str) -> Vec<String> {
    let b = raw.as_bytes();
    if b.len() < 4 || !b.iter().all(|c| c.is_ascii_lowercase()) {
        return Vec::new();
    }
    if is_valid_pinyin_bytes(b) {
        return Vec::new();
    }
    let n = b.len();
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
                break;
            }
        }
    }
    out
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
