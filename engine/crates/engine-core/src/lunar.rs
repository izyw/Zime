//! 农历（公历 → 农历）转换：内置 1901–2100 年数据表。
//!
//! 数据编码（每年一个 `u32`，`doy | leap << 8 | month_bits << 16`）：
//! - `doy`：正月初一的公历日序（1 起）；
//! - `leap`：闰月在该农历年 13 个月序列中的显示序号（`1..=13`，0 表示无闰月）：
//!   若 `leap = L`，显示第 `L` 个月即「闰 `L-1` 月」，其后月份的标准月号顺延一；
//! - `month_bits`：第 `i` 位（0 起）为 1 表示该年显示第 `i+1` 个月为大月 30 天，否则 29 天。
//!
//! 表由 Windows .NET `ChineseLunisolarCalendar` 生成并逐年逐日校验（1901-02-19 … 2100-12-31）。
//! 输出口径对齐旧日期翻译：默认模板 `{干支年}{生肖}年{俗称农历月}{农历日}`，
//! 十二月称「腊月」，日名按 GB/T 33661（初一…初十、十一…二十、廿一…三十）。

use crate::date::{days_from_civil, weekday};

/// 支持的公历起始年份（该年正月初一为 1901-02-19）。
pub const MIN_YEAR: i32 = 1901;
/// 支持的公历结束年份。
pub const MAX_YEAR: i32 = 2100;

/// 农历年表：索引 `year - MIN_YEAR`。
const TABLE: [u32; 200] = [
    0x07520032, 0x0EA50027, 0x164A061D, 0x064B002F, 0x0A9B0023, 0x15560519, 0x056A002C, 0x0B590021, 0x17520316, 0x07520029,
    0x1B25071E, 0x0B250031, 0x0A4B0025, 0x14AB061A, 0x02AD002D, 0x056B0022, 0x0B690317, 0x0DA9002A, 0x1D920820, 0x0E920033,
    0x0D250027, 0x1A4D061C, 0x0A56002F, 0x02B60024, 0x15B50518, 0x06D4002C, 0x0EA90021, 0x1E920317, 0x0E920029, 0x0D26071E,
    0x052B0030, 0x0A570025, 0x12B6061A, 0x0B5A002D, 0x06D40023, 0x0EC90418, 0x0749002A, 0x1693081F, 0x0A930032, 0x052B0027,
    0x0A5B071B, 0x0AAD002E, 0x056A0024, 0x1B550519, 0x0BA4002C, 0x0B490021, 0x1A930316, 0x0A950029, 0x152D081D, 0x05360030,
    0x0AAD0025, 0x15AA061B, 0x05B2002D, 0x0DA50022, 0x1D4A0418, 0x0D4A002B, 0x0A95091F, 0x0A970031, 0x05560027, 0x0AB5071C,
    0x0AD5002E, 0x06D20024, 0x0EA50519, 0x0EA5002C, 0x064A0021, 0x0C970415, 0x0A9B0028, 0x155A081E, 0x056A0030, 0x0B690025,
    0x1752061B, 0x0B52002E, 0x0B250022, 0x164B0517, 0x0A4B002A, 0x14AB091F, 0x02AD0031, 0x056D0026, 0x0B69071C, 0x0DA9002F,
    0x0D920024, 0x1D250519, 0x0D25002C, 0x1A4D0B21, 0x0A560033, 0x02B60028, 0x05B5071D, 0x06D50030, 0x0EA90025, 0x1E92061B,
    0x0E92002E, 0x0D260023, 0x0A560417, 0x0A570029, 0x14D6091F, 0x035A0032, 0x06D50026, 0x16C9061C, 0x0749002F, 0x06930024,
    0x152B0518, 0x052B002B, 0x0A5B0020, 0x155A0316, 0x056A0028, 0x1B55081D, 0x0BA40031, 0x0B490026, 0x1A93061A, 0x0A95002D,
    0x052D0022, 0x0AAD0517, 0x0AB50029, 0x15AA0A1F, 0x05D20032, 0x0DA50027, 0x1D4A071C, 0x0D4A002F, 0x0C950024, 0x152E0519,
    0x0556002B, 0x0AB50020, 0x15B20316, 0x06D20029, 0x0EA5071D, 0x07250030, 0x064B0025, 0x0C97061A, 0x0CAB002C, 0x055A0022,
    0x0AD60417, 0x0B69002A, 0x17520C1F, 0x0B520032, 0x0B250027, 0x1A4B071C, 0x0A4B002E, 0x04AB0023, 0x055B0618, 0x05AD002B,
    0x0B6A0020, 0x1B520316, 0x0D920029, 0x1D25081E, 0x0D250030, 0x0A550025, 0x14AD061A, 0x04B6002D, 0x05B50021, 0x0DAA0417,
    0x0EC9002A, 0x1E920920, 0x0E920032, 0x0D260027, 0x0A56071C, 0x0A57002E, 0x04D60023, 0x06D50518, 0x0755002B, 0x07490021,
    0x0E930415, 0x06930028, 0x152B081D, 0x052B0030, 0x0A5B0024, 0x155A061A, 0x056A002D, 0x0B650022, 0x174A0517, 0x0B4A002A,
    0x1A95091F, 0x0A950032, 0x052D0026, 0x0AAD071B, 0x0AB5002E, 0x05AA0024, 0x0BA50518, 0x0DA5002B, 0x0D4A0021, 0x1C950416,
    0x0C960028, 0x194E081D, 0x05560030, 0x0AB50025, 0x15B2061A, 0x06D2002D, 0x0EA50022, 0x0E4A0518, 0x064B0029, 0x0C97091E,
    0x04AB0031, 0x055B0026, 0x0AD6071B, 0x0B6A002E, 0x07520024, 0x17250519, 0x0B25002B, 0x0A8B0020, 0x149B0315, 0x04AB0028,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LunarDate {
    /// 农历年（干支/生肖所属年）。
    pub year: i32,
    /// 标准月号 `1..=12`（闰月与同号月相同）。
    pub month: u8,
    /// 农历日 `1..=30`。
    pub day: u8,
    /// 是否闰月。
    pub leap_month: bool,
}

fn is_gregorian_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_gregorian_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// 公历 `(year, month, day)` 转农历；非法日期或超出 1901-02-19 … 2100-12-31 返回 `None`。
pub fn gregorian_to_lunar(year: i32, month: u8, day: u8) -> Option<LunarDate> {
    if !(MIN_YEAR..=MAX_YEAR).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
    {
        return None;
    }
    let doy = (days_from_civil(year as i64, month as i64, day as i64)
        - days_from_civil(year as i64, 1, 1)
        + 1) as i64;
    // 所属农历年：公历日序不早于当年正月初一则用当年，否则归上一年
    let ny_doy = (TABLE[(year - MIN_YEAR) as usize] & 0xFF) as i64;
    let ly = if doy >= ny_doy { year } else { year - 1 };
    if ly < MIN_YEAR {
        return None;
    }
    let rec = TABLE[(ly - MIN_YEAR) as usize];
    let ny = days_from_civil(ly as i64, 1, 1) + ((rec & 0xFF) as i64 - 1);
    let target = days_from_civil(year as i64, month as i64, day as i64);
    let mut diff = target - ny;
    if diff < 0 {
        return None;
    }
    let leap = ((rec >> 8) & 0xFF) as usize;
    let bits = rec >> 16;
    let months = if leap == 0 { 12 } else { 13 };
    for m in 1..=months {
        let len = if (bits >> (m - 1)) & 1 == 1 { 30 } else { 29 };
        if diff < len as i64 {
            let leap_month = leap != 0 && m == leap;
            let month_no = if leap == 0 || m < leap {
                m
            } else {
                m - 1
            };
            return Some(LunarDate {
                year: ly,
                month: month_no as u8,
                day: (diff + 1) as u8,
                leap_month,
            });
        }
        diff -= len as i64;
    }
    // 表内最后一个农历年靠后的日期（如 2100-12-31 之后）会落到这里
    None
}

const HEAVENLY_STEMS: [&str; 10] = ["甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸"];
const EARTHLY_BRANCHES: [&str; 12] = [
    "子", "丑", "寅", "卯", "辰", "巳", "午", "未", "申", "酉", "戌", "亥",
];
const ZODIAC: [&str; 12] = ["鼠", "牛", "虎", "兔", "龙", "蛇", "马", "羊", "猴", "鸡", "狗", "猪"];
const MONTH_NAMES: [&str; 12] = [
    "正月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月", "十一月",
    "腊月",
];
const DAY_DIGITS: [&str; 10] = ["一", "二", "三", "四", "五", "六", "七", "八", "九", "十"];

/// 干支年（以 1984 甲子年为基准）。
pub fn year_gz(d: &LunarDate) -> String {
    let y = d.year - 4;
    format!(
        "{}{}",
        HEAVENLY_STEMS[y.rem_euclid(10) as usize],
        EARTHLY_BRANCHES[y.rem_euclid(12) as usize]
    )
}

/// 生肖（按农历年地支）。
pub fn zodiac(d: &LunarDate) -> &'static str {
    let y = d.year - 4;
    ZODIAC[y.rem_euclid(12) as usize]
}

/// 月名：正月…十一月、腊月；闰月前加「闰」。
pub fn month_name(d: &LunarDate) -> String {
    let base = MONTH_NAMES[(d.month.clamp(1, 12) - 1) as usize];
    if d.leap_month {
        format!("闰{base}")
    } else {
        base.to_string()
    }
}

/// 日名：初一…初十、十一…十九、二十、廿一…廿九、三十。
pub fn day_name(day: u8) -> String {
    match day {
        1..=10 => format!("初{}", DAY_DIGITS[day as usize - 1]),
        11..=19 => format!("十{}", DAY_DIGITS[(day - 11) as usize]),
        20 => "二十".to_string(),
        21..=29 => format!("廿{}", DAY_DIGITS[(day - 21) as usize]),
        30 => "三十".to_string(),
        _ => String::new(),
    }
}

/// 完整农历文本：`{干支年}{生肖}年{农历月}{农历日}`，如「丙午马年十一月廿二」。
pub fn format(d: &LunarDate) -> String {
    format!("{}{}年{}{}", year_gz(d), zodiac(d), month_name(d), day_name(d.day))
}

/// 星期评注：按公历日期返回「星期日…星期六」。
pub fn weekday_comment(year: i32, month: u8, day: u8) -> String {
    const W: [&str; 7] = ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"];
    W[weekday(year, month, day) as usize].to_string()
}

/// 解析 `YYYYMMDD`（8 位数字）并转为农历；非法格式、非法日期或超出范围返回 `None`。
pub fn convert_yyyymmdd(raw: &str) -> Option<(LunarDate, i32, u8, u8)> {
    if raw.len() != 8 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i32 = raw[0..4].parse().ok()?;
    let month: u8 = raw[4..6].parse().ok()?;
    let day: u8 = raw[6..8].parse().ok()?;
    let l = gregorian_to_lunar(year, month, day)?;
    Some((l, year, month, day))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates_match_reference() {
        // 参考值来自 .NET ChineseLunisolarCalendar（逐日校验）：
        let cases: &[((i32, u8, u8), (i32, u8, u8, bool), &str)] = &[
            ((2023, 3, 22), (2023, 2, 1, true), "癸卯兔年闰二月初一"),
            ((2024, 2, 10), (2024, 1, 1, false), "甲辰龙年正月初一"),
            ((2025, 1, 29), (2025, 1, 1, false), "乙巳蛇年正月初一"),
            ((2025, 7, 25), (2025, 6, 1, true), "乙巳蛇年闰六月初一"),
            ((2026, 2, 17), (2026, 1, 1, false), "丙午马年正月初一"),
            ((2026, 12, 30), (2026, 11, 22, false), "丙午马年十一月廿二"),
            ((2100, 12, 31), (2100, 12, 1, false), "庚申猴年腊月初一"),
        ];
        for ((y, m, d), (ly, lm, ld, leap), text) in cases {
            let l = gregorian_to_lunar(*y, *m, *d).unwrap_or_else(|| panic!("{y}-{m}-{d}"));
            assert_eq!((l.year, l.month, l.day, l.leap_month), (*ly, *lm, *ld, *leap));
            assert_eq!(&format(&l), text);
        }
    }

    #[test]
    fn boundaries_and_invalid() {
        assert!(gregorian_to_lunar(1901, 2, 18).is_none());
        let first = gregorian_to_lunar(1901, 2, 19).unwrap();
        assert_eq!((first.year, first.month, first.day, first.leap_month), (1901, 1, 1, false));
        assert!(gregorian_to_lunar(2101, 1, 1).is_none());
        assert!(gregorian_to_lunar(2026, 13, 1).is_none());
        assert!(gregorian_to_lunar(2026, 2, 30).is_none());
        assert!(gregorian_to_lunar(2026, 0, 1).is_none());
        assert!(gregorian_to_lunar(2025, 2, 29).is_none());
        assert!(gregorian_to_lunar(2024, 2, 29).is_some());
        assert_eq!(day_name(10), "初十");
        assert_eq!(day_name(20), "二十");
        assert_eq!(day_name(30), "三十");
        assert!(convert_yyyymmdd("20261230").is_some());
        assert!(convert_yyyymmdd("2026123").is_none());
        assert!(convert_yyyymmdd("20261301").is_none());
        assert!(convert_yyyymmdd("20261230x").is_none());
    }

    #[test]
    fn weekday_matches_calendar() {
        // 2026-12-30 是星期三
        assert_eq!(weekday_comment(2026, 12, 30), "星期三");
        assert_eq!(weekday_comment(2024, 2, 10), "星期六");
    }
}
