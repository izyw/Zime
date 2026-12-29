//! 公历日历（`rl`）：今日/指定日的日历条目与整月月历文本。
//!
//! 只依赖调用方传入的公历日期（`ExternalContext.now` 或 `rlYYYYMMDD`/`rlYYYYMM` 数字串），
//! 不读系统时钟。月历网格按周分行（`\n` 分行），每列固定 2 个全角宽（全角数字 / 全角空格，
//! 星期行 = 全角空格 + 星期字），在比例中文字体下也能逐列对齐；宿主候选窗对含换行的候选
//! 按多行块绘制。

use crate::date::weekday;
use crate::lunar;

/// 中文星期名（0=周日 … 6=周六）。
pub fn weekday_cn(wd: u8) -> &'static str {
    const W: [&str; 7] = [
        "星期日",
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
    ];
    W[(wd % 7) as usize]
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// 公历某月天数；月份非法返回 0。
pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// 全角数字（U+FF10..U+FF19）：与全角空格同为 1 个全角宽，比例字体下仍等宽。
fn fw_digit(d: u8) -> char {
    char::from_u32(0xFF10 + (d % 10) as u32).unwrap_or('0')
}

/// 月历单元格：统一 2 个全角宽，日期数字**左对齐**到列起点（个位 = 全角数字 + 全角空格；
/// 十位 = 两个全角数字；空位 = 两个全角空格）。数字在左半、补位在右半，相邻两列之间
/// （含个位与十位相邻，如 `９　` 与 `１０`）始终隔 1 个全角空格，不会黏连。
fn grid_cell(day: Option<usize>) -> String {
    match day {
        None => "　　".to_string(),
        Some(d) if d < 10 => format!("{}　", fw_digit(d as u8)),
        Some(d) => format!("{}{}", fw_digit((d / 10) as u8), fw_digit((d % 10) as u8)),
    }
}

/// 整月月历文本（多行，全角等宽网格）：
///
/// ```text
/// 2026年12月
/// 日　一　二　三　四　五　六
/// 　　　　１　２　３　４　５
/// ６　７　８　９　１０１１１２
/// １３１４１５１６１７１８１９
/// ２０２１２２２３２４２５２６
/// ２７２８２９３０３１
/// ```
///
/// 年份非法（不在 1..=9999）或月份非法返回 `None`。
pub fn month_grid(year: i32, month: u8) -> Option<String> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let n = days_in_month(year, month) as usize;
    let lead = weekday(year, month, 1) as usize; // 1 日前的空格列数（周日开头）
    let weeks = (lead + n + 6) / 7;
    let mut out = String::new();
    out.push_str(&format!("{year}年{month}月\n"));
    // 星期行：每列 2 个全角宽（星期字 + 全角空格），与日期列（数字左对齐）一致
    out.push_str("日　一　二　三　四　五　六　".trim_end_matches('　'));
    for w in 0..weeks {
        out.push('\n');
        let mut line = String::with_capacity(32);
        for col in 0..7 {
            let pos = w * 7 + col;
            let day = if pos < lead || pos >= lead + n {
                None
            } else {
                Some(pos - lead + 1)
            };
            line.push_str(&grid_cell(day));
        }
        out.push_str(line.trim_end_matches('　'));
    }
    Some(out)
}

/// 某日的日历条目（`(候选文本, 评注)`）：
/// 1. 公历日期 + 星期 + 农历月日（农历超出 1901–2100 范围时省略农历部分）；
/// 2. ISO 日期 + 星期；
/// 3. 完整农历（干支年 + 生肖 + 月 + 日，与 `nl` 同口径）。
///
/// 非法日期返回空。
pub fn date_entries(year: i32, month: u8, day: u8) -> Vec<(String, Option<String>)> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return Vec::new();
    }
    if day == 0 || day > days_in_month(year, month) {
        return Vec::new();
    }
    let wd = weekday(year, month, day);
    let w = weekday_cn(wd);
    let lunar_part = lunar::gregorian_to_lunar(year, month, day);
    let mut out = Vec::with_capacity(3);
    match &lunar_part {
        Some(ld) => out.push((
            format!(
                "{year}年{month}月{day}日 {w} 农历{}{}",
                lunar::month_name(ld),
                lunar::day_name(ld.day)
            ),
            Some(lunar::format(ld)),
        )),
        None => out.push((format!("{year}年{month}月{day}日 {w}"), None)),
    }
    out.push((
        format!("{year:04}-{month:02}-{day:02} {w}"),
        Some(format!("{year:04}/{month:02}/{day:02}")),
    ));
    if let Some(ld) = &lunar_part {
        out.push((lunar::format(ld), Some(w.to_string())));
    }
    out
}

/// 某月的日历条目（`(候选文本, 评注)`）：月概览（天数 + 1 日/月末星期）+ 整月月历文本。
/// 月份非法返回空。
pub fn month_entries(year: i32, month: u8) -> Vec<(String, Option<String>)> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return Vec::new();
    }
    let n = days_in_month(year, month);
    let first = weekday_cn(weekday(year, month, 1));
    let last = weekday_cn(weekday(year, month, n));
    let mut out = Vec::with_capacity(2);
    out.push((
        format!("{year}年{month}月 共{n}天"),
        Some(format!("1日{first} · {n}日{last}")),
    ));
    if let Some(grid) = month_grid(year, month) {
        out.push((grid, Some(format!("{year}年{month}月 月历"))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_grid() {
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 13), 0);
        // 2026-12-01 是星期二：首周前空两列（日、一）；全角等宽网格每列 2 全角，数字左对齐
        let g = month_grid(2026, 12).unwrap();
        assert_eq!(
            g,
            "2026年12月\n日　一　二　三　四　五　六\n　　　　１　２　３　４　５\n６　７　８　９　１０１１１２\n１３１４１５１６１７１８１９\n２０２１２２２３２４２５２６\n２７２８２９３０３１"
        );
        // 每行（含星期行）不超过 7 列 × 2 全角；个位/两位相邻不会黏连（个位格带尾空格）
        let rows: Vec<&str> = g.split('\n').collect();
        assert_eq!(rows.len(), 7);
        for r in &rows[1..] {
            let w: usize = r.chars().count();
            assert!(w <= 14, "月历行宽不超过 7 列 × 2 全角：{r}");
        }
        // 2026-02 从周日开始（首周满行、无前导空格）
        let feb = month_grid(2026, 2).unwrap();
        assert!(feb.starts_with("2026年2月\n日　一　二　三　四　五　六\n１　２　３　４　５　６　７\n"));
        assert!(month_grid(2026, 0).is_none());
    }

    #[test]
    fn date_and_month_entries() {
        let e = date_entries(2026, 12, 30);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].0, "2026年12月30日 星期三 农历十一月廿二");
        assert_eq!(e[0].1.as_deref(), Some("丙午马年十一月廿二"));
        assert_eq!(e[1].0, "2026-12-30 星期三");
        assert_eq!(e[2].0, "丙午马年十一月廿二");
        assert_eq!(e[2].1.as_deref(), Some("星期三"));
        // 农历范围外：只保留公历与星期
        let old = date_entries(1900, 1, 1);
        assert_eq!(old.len(), 2);
        assert_eq!(old[0].0, "1900年1月1日 星期一");
        assert!(old[0].1.is_none());
        // 非法日期
        assert!(date_entries(2026, 2, 30).is_empty());
        assert!(date_entries(2026, 13, 1).is_empty());

        let m = month_entries(2026, 12);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].0, "2026年12月 共31天");
        assert_eq!(m[0].1.as_deref(), Some("1日星期二 · 31日星期四"));
        assert!(m[1].0.starts_with("2026年12月\n"));
        assert!(month_entries(2026, 13).is_empty());
    }
}
