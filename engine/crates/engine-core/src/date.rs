//! 日期/时间触发词（P2，C12）：提供常见日期/时间格式的候选输出。
//!
//! 触发词（整串输入完全相等）：`rq` / `sj` / `xq` / `dt` / `ts` / `rqzh` / `rqen`。
//! 引擎不读时钟：时间由 `ExternalContext.now` 注入；未注入时不产出日期候选。
//! 时区由 `ExternalContext.utc_offset_minutes` 注入（默认 +08:00），仅影响 `dt` 的后缀与
//! `ts` 的 Unix 秒换算，其余格式按本地时间直接格式化。

use crate::types::CivilTime;

/// 支持的触发词（整串匹配）。
pub const TRIGGERS: &[&str] = &["rq", "sj", "xq", "dt", "ts", "rqzh", "rqen"];

/// `raw` 是否是日期/时间触发词。
pub fn is_trigger(raw: &str) -> bool {
    TRIGGERS.contains(&raw)
}

/// 按触发词生成候选文本（顺序与 lua `yield_cand` 调用顺序一致）。
/// 非触发词返回 None；日期候选只依赖 `now` 与 `utc_offset_minutes`，纯函数。
pub fn candidates(raw: &str, now: &CivilTime, utc_offset_minutes: i32) -> Option<Vec<String>> {
    let y = now.year;
    let mo = now.month;
    let d = now.day;
    let h = now.hour;
    let mi = now.minute;
    let s = now.second;
    match raw {
        "rq" => {
            let wkc = ["日", "一", "二", "三", "四", "五", "六"][(now.weekday % 7) as usize];
            Some(vec![
                format!("{y:04}-{mo:02}-{d:02}"),
                format!("{y:04}/{mo:02}/{d:02}"),
                format!("{y:04}.{mo:02}.{d:02}"),
                format!("{y:04}{mo:02}{d:02}"),
                chinese_date(y, mo, d),
                format!("{} 星期{wkc}", chinese_date(y, mo, d)),
            ])
        }
        "sj" => {
            // 时段：5..11 早上 / 11..13 中午 / 13..18 下午 / 18..24 晚上 / 其余凌晨
            let period = match h {
                5..=10 => "早上",
                11..=12 => "中午",
                13..=17 => "下午",
                18..=23 => "晚上",
                _ => "凌晨",
            };
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            let ampm = if h < 12 { "AM" } else { "PM" };
            Some(vec![
                format!("{h:02}:{mi:02}"),
                format!("{h:02}:{mi:02}:{s:02}"),
                format!("{period} {h12:02}:{mi:02}"),
                format!("{h12:02}:{mi:02} {ampm}"),
                format!("{period} {h12}:{mi:02}"),
                format!("{h12}:{mi:02} {ampm}"),
            ])
        }
        "xq" => {
            let c = ["日", "一", "二", "三", "四", "五", "六"][(now.weekday % 7) as usize];
            Some(vec![
                format!("星期{c}"),
                format!("礼拜{c}"),
                format!("周{c}"),
            ])
        }
        "dt" => {
            let tz = if utc_offset_minutes == 0 {
                "Z".to_string()
            } else {
                let sign = if utc_offset_minutes > 0 { '+' } else { '-' };
                let abs = utc_offset_minutes.abs();
                format!("{sign}{:02}:{:02}", abs / 60, abs % 60)
            };
            Some(vec![
                format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}{tz}"),
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"),
                format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}"),
            ])
        }
        "ts" => {
            let epoch = days_from_civil(y as i64, mo as i64, d as i64) * 86400
                + h as i64 * 3600
                + mi as i64 * 60
                + s as i64
                - utc_offset_minutes as i64 * 60;
            Some(vec![epoch.to_string()])
        }
        "rqzh" => {
            let year0 = year_digits(y, true);
            let yearz = year_digits(y, false);
            let month = chinese_number(mo as u32);
            let day = chinese_number(d as u32);
            Some(vec![
                format!("{year0}年{month}月{day}日"),
                format!("{yearz}年{month}月{day}日"),
                chinese_date(y, mo, d),
            ])
        }
        "rqen" => {
            const MONTHS: [&str; 12] = [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ];
            let name = MONTHS[(mo as usize).clamp(1, 12) - 1];
            Some(vec![
                format!("{d} {name} {y}"),
                format!("{name} {d}, {y}"),
            ])
        }
        _ => None,
    }
}

/// lua `os.date('%Y年%m月%d日'):gsub('年0','年'):gsub('月0','月')`：年/月去前导零，日保留两位。
fn chinese_date(y: i32, mo: u8, d: u8) -> String {
    format!("{y:04}年{mo:02}月{d:02}日")
        .replace("年0", "年")
        .replace("月0", "月")
}

/// 逐位数字转中文：0 → 〇（`alt_zero=true`）或 零；其余 一..九。
fn year_digits(y: i32, alt_zero: bool) -> String {
    const NAMES: [char; 10] = [
        '零', '一', '二', '三', '四', '五', '六', '七', '八', '九',
    ];
    format!("{y:04}")
        .chars()
        .map(|c| match c.to_digit(10) {
            Some(0) => {
                if alt_zero {
                    '〇'
                } else {
                    '零'
                }
            }
            Some(d) => NAMES[d as usize],
            None => c,
        })
        .collect()
}

/// 阿拉伯数字转中文（移植 `convert_ar_num_to_zh.lua` 的 `convert_arab_to_chinese`）。
/// 月/日只用到 1..31，但按原算法支持到 9 位整数（与 lua 的 units 表一致）。
pub fn chinese_number(n: u32) -> String {
    const NAMES: [&str; 10] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    const UNITS: [&str; 16] = [
        "", "十", "百", "千", "万", "十", "百", "千", "亿", "十", "百", "千", "兆", "十", "百",
        "千",
    ];
    if n < 10 {
        return NAMES[n as usize].to_string();
    }
    if n < 20 {
        let d = n % 10;
        return if d == 0 {
            "十".to_string()
        } else {
            format!("十{}", NAMES[d as usize])
        };
    }
    let s = n.to_string();
    let len = s.len();
    let digits: Vec<usize> = s.bytes().map(|b| (b - b'0') as usize).collect();
    let mut out = String::new();
    let mut pre_zero = false;
    for (idx, &digit) in digits.iter().enumerate() {
        // lua: curr_unit = units[len - index + 1]（index 1 起）→ 0 起下标 = len - idx - 1
        let unit = UNITS[len - idx - 1];
        if digit == 0 {
            if !pre_zero {
                out.push('零');
            }
            pre_zero = true;
        } else {
            out.push_str(NAMES[digit]);
            out.push_str(unit);
            pre_zero = false;
        }
    }
    let trimmed = out.trim_end_matches('零');
    trimmed.to_string()
}

/// 公历日期 → 1970-01-01 起的天数（Howard Hinnant 算法；支持任意年份）。
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let mp = (m + 9) % 12; // [0, 11]
    let doy = (153 * mp + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146097 + doe - 719468
}

/// Sakamoto 算法：返回 0=周日 … 6=周六。
pub fn weekday(y: i32, m: u8, d: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y2 = if m < 3 { y - 1 } else { y };
    let v = y2 + y2 / 4 - y2 / 100 + y2 / 400 + T[(m.clamp(1, 12) - 1) as usize] + d as i32;
    v.rem_euclid(7) as u8
}

/// 解析 `YYYY-MM-DDTHH:MM[:SS]` 为 `CivilTime`（weekday 自动计算）。
pub fn parse_datetime(s: &str) -> Result<CivilTime, String> {
    let (date, hm) = s
        .split_once('T')
        .ok_or_else(|| format!("now 格式应为 YYYY-MM-DDTHH:MM：{s:?}"))?;
    let mut d = date.split('-');
    let y: i32 = d
        .next()
        .and_then(|x| x.parse().ok())
        .ok_or_else(|| format!("now 年份非法：{s:?}"))?;
    let mo: u8 = d
        .next()
        .and_then(|x| x.parse().ok())
        .ok_or_else(|| format!("now 月份非法：{s:?}"))?;
    let day: u8 = d
        .next()
        .and_then(|x| x.parse().ok())
        .ok_or_else(|| format!("now 日期非法：{s:?}"))?;
    if d.next().is_some() || !(1..=12).contains(&mo) || !(1..=31).contains(&day) {
        return Err(format!("now 日期非法：{s:?}"));
    }
    let mut t = hm.split(':');
    let hour: u8 = t
        .next()
        .and_then(|x| x.parse().ok())
        .filter(|h| *h < 24)
        .ok_or_else(|| format!("now 小时非法：{s:?}"))?;
    let minute: u8 = t
        .next()
        .and_then(|x| x.parse().ok())
        .filter(|m| *m < 60)
        .ok_or_else(|| format!("now 分钟非法：{s:?}"))?;
    let second: u8 = t
        .next()
        .and_then(|x| x.parse().ok())
        .filter(|x| *x < 60)
        .unwrap_or(0);
    Ok(CivilTime {
        year: y,
        month: mo,
        day,
        hour,
        minute,
        second,
        weekday: weekday(y, mo, day),
    })
}

/// 解析时区偏移：`Z` / `UTC` → 0；`±HH:MM` 或 `±HHMM` → 分钟（东区为正）。
pub fn parse_tz(s: &str) -> Result<i32, String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("z") || t.eq_ignore_ascii_case("utc") {
        return Ok(0);
    }
    let bytes = t.as_bytes();
    let sign = match bytes.first() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return Err(format!("时区格式应为 ±HH:MM 或 Z：{s:?}")),
    };
    let rest = &t[1..];
    let (hh, mm) = if let Some((a, b)) = rest.split_once(':') {
        (a, b)
    } else if rest.len() == 4 && rest.is_ascii() {
        (&rest[..2], &rest[2..])
    } else {
        return Err(format!("时区格式应为 ±HH:MM 或 Z：{s:?}"));
    };
    let h: i32 = hh
        .parse()
        .map_err(|_| format!("时区小时非法：{s:?}"))?;
    let m: i32 = mm
        .parse()
        .map_err(|_| format!("时区分钟非法：{s:?}"))?;
    if !(0..=14).contains(&h) || !(0..60).contains(&m) {
        return Err(format!("时区超出范围：{s:?}"));
    }
    Ok(sign * (h * 60 + m))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(y: i32, mo: u8, d: u8, h: u8, mi: u8, s: u8) -> CivilTime {
        CivilTime {
            year: y,
            month: mo,
            day: d,
            hour: h,
            minute: mi,
            second: s,
            weekday: weekday(y, mo, d),
        }
    }

    #[test]
    fn rq_sj_xq() {
        let now = t(2026, 3, 5, 9, 7, 4);
        assert_eq!(
            candidates("rq", &now, 480).unwrap(),
            vec![
                "2026-03-05",
                "2026/03/05",
                "2026.03.05",
                "20260305",
                "2026年3月5日",
                "2026年3月5日 星期四"
            ]
        );
        assert_eq!(
            candidates("sj", &now, 480).unwrap(),
            vec![
                "09:07",
                "09:07:04",
                "早上 09:07",
                "09:07 AM",
                "早上 9:07",
                "9:07 AM"
            ]
        );
        // 周日
        let sun = t(2026, 12, 27, 0, 0, 0);
        assert_eq!(weekday(2026, 12, 27), 0);
        assert_eq!(candidates("xq", &sun, 480).unwrap(), vec!["星期日", "礼拜日", "周日"]);
        // 下午 13:05 -> 01:05 PM
        let pm = t(2026, 12, 28, 13, 5, 9);
        assert_eq!(weekday(2026, 12, 28), 1);
        assert_eq!(
            candidates("sj", &pm, 480).unwrap(),
            vec![
                "13:05",
                "13:05:09",
                "下午 01:05",
                "01:05 PM",
                "下午 1:05",
                "1:05 PM"
            ]
        );
        assert_eq!(candidates("xq", &pm, 480).unwrap(), vec!["星期一", "礼拜一", "周一"]);
        // 中午 12:30 -> 12:30 PM；凌晨 2:00 -> 凌晨 02:00 / 02:00 AM；深夜 23:59 -> 11:59 PM
        assert_eq!(candidates("sj", &t(2026, 1, 2, 12, 30, 0), 480).unwrap()[2], "中午 12:30");
        assert_eq!(candidates("sj", &t(2026, 1, 2, 0, 30, 0), 480).unwrap()[2], "凌晨 12:30");
        assert_eq!(candidates("sj", &t(2026, 1, 2, 23, 59, 0), 480).unwrap()[2], "晚上 11:59");
        assert_eq!(candidates("sj", &t(2026, 1, 2, 18, 0, 0), 480).unwrap()[2], "晚上 06:00");
    }

    #[test]
    fn dt_ts() {
        // 2026-12-28T13:45:00 +08:00 → UTC 05:45:00；epoch = 1798436700
        let now = t(2026, 12, 28, 13, 45, 0);
        assert_eq!(
            candidates("dt", &now, 480).unwrap(),
            vec![
                "2026-12-28T13:45:00+08:00",
                "2026-12-28 13:45:00",
                "20261228134500"
            ]
        );
        assert_eq!(candidates("dt", &now, 0).unwrap()[0], "2026-12-28T13:45:00Z");
        assert_eq!(candidates("dt", &now, -300).unwrap()[0], "2026-12-28T13:45:00-05:00");
        assert_eq!(candidates("ts", &now, 480).unwrap(), vec!["1798436700"]);
        assert_eq!(candidates("ts", &now, 0).unwrap(), vec!["1798465500"]);
        // 1970-01-01T00:00:00 UTC = 0
        let epoch0 = t(1970, 1, 1, 0, 0, 0);
        assert_eq!(candidates("ts", &epoch0, 0).unwrap(), vec!["0"]);
        assert_eq!(candidates("ts", &epoch0, 480).unwrap(), vec!["-28800"]);
    }

    #[test]
    fn rqzh_rqen() {
        let now = t(2026, 12, 26, 10, 0, 0);
        assert_eq!(
            candidates("rqzh", &now, 480).unwrap(),
            vec![
                "二〇二六年十二月二十六日",
                "二零二六年十二月二十六日",
                "2026年12月26日"
            ]
        );
        let jan = t(2026, 1, 3, 10, 0, 0);
        assert_eq!(
            candidates("rqzh", &jan, 480).unwrap()[0],
            "二〇二六年一月三日"
        );
        assert_eq!(
            candidates("rqzh", &t(2024, 10, 31, 0, 0, 0), 480).unwrap()[0],
            "二〇二四年十月三十一日"
        );
        assert_eq!(
            candidates("rqen", &now, 480).unwrap(),
            vec!["26 December 2026", "December 26, 2026"]
        );
        assert_eq!(
            candidates("rqen", &jan, 480).unwrap(),
            vec!["3 January 2026", "January 3, 2026"]
        );
    }

    #[test]
    fn chinese_number_rules() {
        assert_eq!(chinese_number(0), "零");
        assert_eq!(chinese_number(1), "一");
        assert_eq!(chinese_number(9), "九");
        assert_eq!(chinese_number(10), "十");
        assert_eq!(chinese_number(11), "十一");
        assert_eq!(chinese_number(19), "十九");
        assert_eq!(chinese_number(20), "二十");
        assert_eq!(chinese_number(26), "二十六");
        assert_eq!(chinese_number(30), "三十");
        assert_eq!(chinese_number(31), "三十一");
        assert_eq!(chinese_number(100), "一百");
        assert_eq!(chinese_number(101), "一百零一");
        assert_eq!(chinese_number(110), "一百一十");
        assert_eq!(chinese_number(999), "九百九十九");
    }

    #[test]
    fn parse_and_triggers() {
        let c = parse_datetime("2026-12-28T13:45").unwrap();
        assert_eq!((c.year, c.month, c.day, c.hour, c.minute, c.second), (2026, 12, 28, 13, 45, 0));
        assert_eq!(c.weekday, 1);
        assert_eq!(parse_datetime("2026-12-28T13:45:09").unwrap().second, 9);
        assert!(parse_datetime("2026-13-01T00:00").is_err());
        assert!(parse_datetime("2026-12-28").is_err());
        assert_eq!(parse_tz("+08:00").unwrap(), 480);
        assert_eq!(parse_tz("-0530").unwrap(), -330);
        assert_eq!(parse_tz("Z").unwrap(), 0);
        assert_eq!(parse_tz("utc").unwrap(), 0);
        assert!(parse_tz("08:00").is_err());
        assert!(parse_tz("+25:00").is_err());
        for tr in TRIGGERS {
            assert!(is_trigger(tr));
        }
        assert!(!is_trigger("rqz"));
        let now = t(2026, 12, 28, 13, 45, 0);
        assert!(candidates("xqz", &now, 480).is_none());
    }
}
