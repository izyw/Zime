//! 内置小工具路由（整串触发，Rust 原生规则，不引入脚本引擎）：
//! - 数字/金额大写：`R`/`r` + 数字（rmb）
//! - 计算器：`cC`/`cc` + 表达式（calc）
//! - UUID v4：`uuid`
//! - Unicode 码位：`U` + 至少 2 位十六进制（如 `U4f60` → 你）
//! - 今日农历：`nl`（依赖注入的 `ExternalContext.now`）
//! - 公历转农历：`N` + `YYYYMMDD`（8 位数字，范围 1901-02-19 … 2101-01-28）
//! - 日历：`rl` 今日（公历+星期+农历+本月月历），`rl` + `YYYYMMDD` 指定日，
//!   `rl` + `YYYYMM` 指定月月历（`rl` 依赖注入的 `ExternalContext.now`）
//!
//! 每个工具都是纯函数（UUID 随机源除外），不读配置、不读写用户层；未命中返回空。

use crate::types::{CandidateKind, CivilTime};

/// 工具产出的单个候选（文本、可选评注、候选类）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCandidate {
    pub text: String,
    pub comment: Option<String>,
    pub kind: CandidateKind,
}

/// 整串工具路由入口；`uuid_cache` 为会话级复用槽（`(raw, uuid)`），
/// 同一输入停留期间（raw 不变）UUID 保持稳定，raw 变化后重新生成。
pub fn candidates(
    raw: &str,
    now: Option<&CivilTime>,
    uuid_cache: &mut Option<(String, String)>,
) -> Vec<ToolCandidate> {
    let Some(&first) = raw.as_bytes().first() else {
        return Vec::new();
    };
    match first {
        b'R' | b'r' => {
            let b = raw.as_bytes();
            if b.len() >= 2
                && matches!(b[0], b'r' | b'R')
                && matches!(b[1], b'l' | b'L')
            {
                calendar_candidates(raw, now)
            } else {
                crate::rmb::candidates(raw)
                    .into_iter()
                    .map(|(text, comment)| ToolCandidate {
                        text,
                        comment: Some(comment.to_string()),
                        kind: CandidateKind::Number,
                    })
                    .collect()
            }
        }
        b'c' | b'C' => crate::calc::candidates(raw)
            .into_iter()
            .map(|(text, comment)| ToolCandidate {
                text,
                comment: Some(comment.to_string()),
                kind: CandidateKind::Number,
            })
            .collect(),
        b'u' | b'U' => {
            if raw == "uuid" {
                let text = match uuid_cache {
                    Some((key, value)) if key == "uuid" => value.clone(),
                    _ => {
                        let value = uuid_v4();
                        *uuid_cache = Some((String::from("uuid"), value.clone()));
                        value
                    }
                };
                vec![ToolCandidate {
                    text,
                    comment: None,
                    kind: CandidateKind::Other,
                }]
            } else {
                unicode_candidate(raw).into_iter().collect()
            }
        }
        b'n' | b'N' => lunar_candidates(raw, now),
        _ => Vec::new(),
    }
}

/// `u`/`U` + 2..=8 位十六进制：返回码位字符（评注 `U+XXXX`）；超过 `0x10FFFF` 返回提示候选；
/// 控制字符 / 代理区 / 非法十六进制不产出。
fn unicode_candidate(raw: &str) -> Option<ToolCandidate> {
    let rest = raw.strip_prefix('u').or_else(|| raw.strip_prefix('U'))?;
    if rest.len() < 2 || rest.len() > 8 || !rest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let code = u32::from_str_radix(rest, 16).ok()?;
    if code > 0x10FFFF {
        return Some(ToolCandidate {
            text: "数值超限！".to_string(),
            comment: None,
            kind: CandidateKind::Other,
        });
    }
    let ch = char::from_u32(code)?;
    if ch.is_control() {
        return None;
    }
    Some(ToolCandidate {
        text: ch.to_string(),
        comment: Some(format!("U+{code:04X}")),
        kind: CandidateKind::Symbol,
    })
}

/// 日历类：`rl` 今日（需注入时间）、`rl` + 8 位 `YYYYMMDD` 指定日、`rl` + 6 位 `YYYYMM` 指定月。
/// 候选项为单行概览（日期+星期+农历）与整月月历文本（多行，`\n` 分行）。
fn calendar_candidates(raw: &str, now: Option<&CivilTime>) -> Vec<ToolCandidate> {
    let low = raw.to_ascii_lowercase();
    let Some(rest) = low.strip_prefix("rl") else {
        return Vec::new();
    };
    let digits_ok = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let pairs: Vec<(String, Option<String>)> = if rest.is_empty() {
        let Some(n) = now else {
            return Vec::new();
        };
        let mut v = crate::calendar::date_entries(n.year, n.month, n.day);
        v.extend(crate::calendar::month_entries(n.year, n.month));
        v
    } else if rest.len() == 8 && digits_ok(rest) {
        match (
            rest[0..4].parse::<i32>(),
            rest[4..6].parse::<u8>(),
            rest[6..8].parse::<u8>(),
        ) {
            (Ok(y), Ok(m), Ok(d)) => crate::calendar::date_entries(y, m, d),
            _ => Vec::new(),
        }
    } else if rest.len() == 6 && digits_ok(rest) {
        match (rest[0..4].parse::<i32>(), rest[4..6].parse::<u8>()) {
            (Ok(y), Ok(m)) => crate::calendar::month_entries(y, m),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    pairs
        .into_iter()
        .map(|(text, comment)| ToolCandidate {
            text,
            comment,
            kind: CandidateKind::Date,
        })
        .collect()
}

/// 农历类：`nl`（今日，需注入时间）、`nl`/`n` + 8 位 `YYYYMMDD`（公历转农历）。
fn lunar_candidates(raw: &str, now: Option<&CivilTime>) -> Vec<ToolCandidate> {
    if raw == "nl" {
        let Some(n) = now else {
            return Vec::new();
        };
        return lunar_for(n.year, n.month, n.day);
    }
    let digits = raw
        .strip_prefix("nl")
        .or_else(|| raw.strip_prefix('n'))
        .or_else(|| raw.strip_prefix('N'));
    if let Some(digits) = digits {
        if digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_digit()) {
            if let Some((_, y, m, d)) = crate::lunar::convert_yyyymmdd(digits) {
                return lunar_for(y, m, d);
            }
        }
    }
    Vec::new()
}

/// 工具输入态：当前键串是否处于「工具触发前缀」，可继续接收数字与表达式符号。
/// 由会话层（`on_text`）调用：非工具态下数字/符号仍按原规则过滤（Beep），
/// 不改变普通拼音输入与既有契约。入参为小写键串。
pub fn tool_input_active(raw: &str) -> bool {
    if raw.len() > 48 {
        return false;
    }
    // 金额：`rmb` + 数字/小数点；另保留旧式 `r`/`R` + 数字兼容（`r1234`，API 直调场景）。
    if let Some(rest) = raw.strip_prefix("rmb") {
        return rest.len() <= 24 && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    }
    if let Some(rest) = raw.strip_prefix('r') {
        if rest.len() <= 24
            && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && (rest.is_empty() || rest.as_bytes()[0].is_ascii_digit())
        {
            return true;
        }
    }
    // 计算器：`cc` + 表达式字符（字母数字与 . , + - * / ^ % ! ( )）。
    if let Some(rest) = raw.strip_prefix("cc") {
        return rest.len() <= 44
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || is_calc_symbol(b));
    }
    // 日历：`rl` 后最多 8 位日期数字（6 位年月或 8 位年月日）。
    if let Some(rest) = raw.strip_prefix("rl") {
        return rest.is_empty() || (rest.len() <= 8 && rest.bytes().all(|b| b.is_ascii_digit()));
    }
    // 农历：`nl` 后最多 8 位日期数字；兼容 `n` + 数字。
    if let Some(rest) = raw.strip_prefix("nl") {
        return rest.is_empty() || (rest.len() <= 8 && rest.bytes().all(|b| b.is_ascii_digit()));
    }
    if let Some(rest) = raw.strip_prefix('n') {
        return rest.is_empty() || (rest.len() <= 8 && rest.bytes().all(|b| b.is_ascii_digit()));
    }
    // Unicode：`u` + 最多 8 位十六进制。
    if let Some(rest) = raw.strip_prefix('u') {
        return rest.is_empty() || (rest.len() <= 8 && rest.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    false
}

/// 计算器表达式允许的符号（不含空格与等号）。
pub(crate) fn is_calc_symbol(b: u8) -> bool {
    matches!(
        b,
        b'.' | b',' | b'+' | b'-' | b'*' | b'/' | b'^' | b'%' | b'!' | b'(' | b')'
    )
}

/// 可进入工具组串的非字母字符（数字与表达式符号）。
pub fn is_tool_input_byte(b: u8) -> bool {
    b.is_ascii_digit() || is_calc_symbol(b)
}

fn lunar_for(year: i32, month: u8, day: u8) -> Vec<ToolCandidate> {
    let Some(ld) = crate::lunar::gregorian_to_lunar(year, month, day) else {
        return Vec::new();
    };
    vec![ToolCandidate {
        text: crate::lunar::format(&ld),
        comment: Some(crate::lunar::weekday_comment(year, month, day)),
        kind: CandidateKind::Date,
    }]
}

/// 生成 RFC 4122 版本 4（小写 `8-4-4-4-12`）UUID。
/// 随机源：系统时间纳秒 + 进程内单调计数器经 SplitMix64 混洗，不引入外部依赖。
fn uuid_v4() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut state = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    state ^= COUNTER
        .fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed)
        .rotate_left(17);
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let raw = z.to_le_bytes();
        chunk.copy_from_slice(&raw[..chunk.len()]);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(36);
    for (i, b) in bytes.iter().enumerate() {
        if i == 4 || i == 6 || i == 8 || i == 10 {
            out.push('-');
        }
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rmb_and_calc_route_through_tools() {
        let mut cache = None;
        let rmb = candidates("R1234", None, &mut cache);
        assert_eq!(rmb.len(), 4);
        assert_eq!(rmb[0].kind, CandidateKind::Number);
        assert_eq!(rmb[0].text, "一千二百三十四");
        assert!(rmb[0].comment.is_some());

        let calc = candidates("cc1+2*3", None, &mut cache);
        assert_eq!(calc.len(), 2);
        assert_eq!(calc[0].text, "7");
        assert_eq!(calc[1].text, "1+2*3=7");
    }

    #[test]
    fn unicode_route() {
        let mut cache = None;
        let c = candidates("U4f60", None, &mut cache);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].text, "你");
        assert_eq!(c[0].comment.as_deref(), Some("U+4F60"));
        assert_eq!(c[0].kind, CandidateKind::Symbol);
        // 至少 2 位十六进制
        assert!(candidates("U4", None, &mut cache).is_empty());
        // 越界给提示
        let over = candidates("U110000", None, &mut cache);
        assert_eq!(over.len(), 1);
        assert_eq!(over[0].text, "数值超限！");
        // 非十六进制不触发
        assert!(candidates("Uxyz", None, &mut cache).is_empty());
        // 代理区不产出
        assert!(candidates("Ud800", None, &mut cache).is_empty());
    }

    #[test]
    fn uuid_is_stable_within_same_input_and_well_formed() {
        let mut cache = None;
        let a = candidates("uuid", None, &mut cache);
        assert_eq!(a.len(), 1);
        let t = &a[0].text;
        assert_eq!(t.len(), 36);
        let parts: Vec<&str> = t.split('-').collect();
        assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), vec![8, 4, 4, 4, 12]);
        assert!(t.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
        assert!(t.bytes().all(|b| !b.is_ascii_uppercase()));
        // 版本 4、变体 10xx
        assert_eq!(t.as_bytes()[14], b'4');
        assert!(matches!(t.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        // 同一输入停留期间稳定
        let b = candidates("uuid", None, &mut cache);
        assert_eq!(b[0].text, *t);
        // 清空缓存后重新生成（新值）
        let mut cache2 = None;
        let c = candidates("uuid", None, &mut cache2);
        assert_ne!(c[0].text, *t);
    }

    #[test]
    fn calendar_route_entries_and_grid() {
        let mut cache = None;
        // 未注入时间：rl 不产出；指定日/指定月不依赖当前时间
        assert!(candidates("rl", None, &mut cache).is_empty());
        let now = CivilTime {
            year: 2026,
            month: 12,
            day: 30,
            hour: 9,
            minute: 0,
            second: 0,
            weekday: 3,
        };
        let rl = candidates("rl", Some(&now), &mut cache);
        assert_eq!(rl.len(), 5);
        assert_eq!(rl[0].text, "2026年12月30日 星期三 农历十一月廿二");
        assert_eq!(rl[0].comment.as_deref(), Some("丙午马年十一月廿二"));
        assert_eq!(rl[0].kind, CandidateKind::Date);
        assert_eq!(rl[1].text, "2026-12-30 星期三");
        assert_eq!(rl[2].text, "丙午马年十一月廿二");
        assert_eq!(rl[3].text, "2026年12月 共31天");
        assert!(rl[4].text.starts_with("2026年12月\n日　一　二　三　四　五　六\n"));
        // 大写 RL 同样命中
        assert_eq!(candidates("RL", Some(&now), &mut cache).len(), 5);
        // 指定日：rl + YYYYMMDD（不依赖注入时间）
        let d = candidates("rl20261230", None, &mut cache);
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].text, "2026年12月30日 星期三 农历十一月廿二");
        assert_eq!(d[1].text, "2026-12-30 星期三");
        // 指定月：rl + YYYYMM → 月概览 + 月历
        let m = candidates("rl202603", None, &mut cache);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].text, "2026年3月 共31天");
        assert_eq!(m[0].comment.as_deref(), Some("1日星期日 · 31日星期二"));
        assert!(m[1].text.starts_with("2026年3月\n"));
        // 非法日期/月份不产出
        assert!(candidates("rl20260230", None, &mut cache).is_empty());
        assert!(candidates("rl202613", None, &mut cache).is_empty());
        // 不占用金额规则：r123 仍走金额
        assert_eq!(candidates("r123", None, &mut cache)[0].text, "一百二十三");
    }

    #[test]
    fn lunar_route_requires_time_and_valid_range() {
        let mut cache = None;
        assert!(candidates("nl", None, &mut cache).is_empty());
        let now = CivilTime {
            year: 2026,
            month: 12,
            day: 30,
            hour: 9,
            minute: 0,
            second: 0,
            weekday: 3,
        };
        let nl = candidates("nl", Some(&now), &mut cache);
        assert_eq!(nl.len(), 1);
        assert_eq!(nl[0].text, "丙午马年十一月廿二");
        assert_eq!(nl[0].comment.as_deref(), Some("星期三"));
        assert_eq!(nl[0].kind, CandidateKind::Date);

        let n = candidates("N20261230", Some(&now), &mut cache);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].text, "丙午马年十一月廿二");
        // 不足 8 位或范围外不产出
        assert!(candidates("N2026", Some(&now), &mut cache).is_empty());
        assert!(candidates("N19000101", Some(&now), &mut cache).is_empty());
        assert!(candidates("N20260230", Some(&now), &mut cache).is_empty());
    }
}
