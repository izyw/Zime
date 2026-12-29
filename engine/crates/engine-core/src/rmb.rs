//! 数字 / 金额大写（移植旧数字转换规则）：输入 `R`/`r` 加数字（可带小数），
//! 一次产出四条候选：〔数字小写〕〔数字大写〕〔金额小写〕〔金额大写〕。
//!
//! 规则要点：
//! - 整数按四位分节（万 / 亿），最多 12 位，超过 12 位返回「数值超限！」；
//! - 小数最多取 4 位（角分厘毫），末尾 0 去掉；无小数或小数全 0 时金额后缀「整」；
//! - 小写中文数字零写作「〇」，大写写作「零」，单位 十/百/千 与 拾/佰/仟；
//! - 小写数字开头「一十」统一简作「十」（如 `12` → 十二、`100000` → 十万）；
//!   大写金额按会计习惯保留「壹拾」开头（如 `150000` → 壹拾伍萬元）。

/// 触发解析：`rmb` + 数字（输入法常用），或旧式 `R`/`r` + 数字；
/// 至少一位整数数字；`.` 后只允许数字（可缺省）。
/// 返回 `(整数部分, 小数部分, 是否带小数点)`。
fn parse_trigger(raw: &str) -> Option<(&str, &str, bool)> {
    let rest = if let Some(rest) = raw.strip_prefix("rmb") {
        rest
    } else {
        let b = raw.as_bytes();
        if b.len() < 2 || !(b[0] == b'R' || b[0] == b'r') {
            return None;
        }
        &raw[1..]
    };
    let (int_part, dot, dec_part) = match rest.split_once('.') {
        Some((i, d)) => (i, true, d),
        None => (rest, false, ""),
    };
    if int_part.is_empty() || !int_part.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if dot && !dec_part.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((int_part, dec_part, dot))
}

/// 非重叠一次性全局替换（等价 Lua `string.gsub(from, to)`；`from` 非空普通串）。
fn replace_non_overlap(s: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find(from) {
        out.push_str(&rest[..pos]);
        out.push_str(to);
        rest = &rest[pos + from.len()..];
    }
    out.push_str(rest);
    out
}

/// 四位以内数字转中文：`num` 为纯数字串；`upper` 选大写（零壹贰…）或小写（〇一二…）。
/// 含零合并与去尾零（对齐旧 `format_num`）。
fn format_num(num: &str, upper: bool) -> String {
    let zero = if upper { "零" } else { "〇" };
    let (units, digits): ([&str; 4], [&str; 10]) = if upper {
        (
            ["", "拾", "佰", "仟"],
            ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"],
        )
    } else {
        (
            ["", "十", "百", "千"],
            ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"],
        )
    };
    if num.len() > 4 || num.bytes().all(|b| b == b'0') {
        return zero.to_string();
    }
    let bytes = num.as_bytes();
    let len = bytes.len();
    let mut result = String::new();
    for i in 1..=len {
        let d = (bytes[len - i] - b'0') as usize;
        let mut next = String::new();
        if d != 0 {
            next.push_str(digits[d]);
            next.push_str(units[i - 1]);
        } else {
            next.push_str(zero);
        }
        next.push_str(&result);
        result = next;
    }
    let double = format!("{zero}{zero}");
    result = replace_non_overlap(&result, &double, zero);
    for _ in 0..2 {
        if let Some(r) = result.strip_suffix(zero) {
            result = r.to_string();
        }
    }
    result
}

/// 数值转中文（带单位与末尾词）：
/// - `du`：大单位 `[万/億…，亿/億…]` 两档；
/// - `wf`：`[零字, 一字, 十字, 末尾词]`，末尾词为 "" / "元" / "点"。
fn number2cn_char(num: &str, upper: bool, du: [&str; 2], wf: [&str; 4]) -> String {
    let len = num.len();
    let mut result = if len < 5 {
        format_num(num, upper)
    } else if len < 9 {
        format!(
            "{}{}{}",
            format_num(&num[..len - 4], upper),
            du[0],
            format_num(&num[len - 4..], upper)
        )
    } else if len < 13 {
        format!(
            "{}{}{}{}{}",
            format_num(&num[..len - 8], upper),
            du[1],
            format_num(&num[len - 8..len - 4], upper),
            du[0],
            format_num(&num[len - 4..], upper)
        )
    } else {
        String::new()
    };
    let zero = wf[0];
    // 整数为 0（单个零字）时保留零字本身（R0 → 〇元 / 零元、R0.05 → 〇元〇五角 / 零元零伍角）；
    // 其余结果去首零、去「零万/零亿」、并双零合一、去尾零。
    if result != zero {
        if let Some(r) = result.strip_prefix(zero) {
            result = r.to_string();
        }
        result = replace_non_overlap(&result, &format!("{zero}{}", du[0]), "");
        result = replace_non_overlap(&result, &format!("{zero}{}", du[1]), "");
        let double = format!("{zero}{zero}");
        result = replace_non_overlap(&result, &double, zero);
        if let Some(r) = result.strip_suffix(zero) {
            result = r.to_string();
        }
    }
    if result.is_empty() {
        "数值超限！".to_string()
    } else {
        format!("{}{}", result, wf[3])
    }
}

/// 小数位转中文（角分厘毫，最多 4 位，去尾零；空则「整」）。
fn decimal_cn(dec: &str, upper: bool) -> String {
    const POS: [&str; 4] = ["角", "分", "厘", "毫"];
    let val: [&str; 10] = if upper {
        ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"]
    } else {
        ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"]
    };
    let head = if dec.len() > 4 { &dec[..4] } else { dec };
    let trimmed = head.trim_end_matches('0');
    if trimmed.is_empty() {
        return "整".to_string();
    }
    let mut result = String::new();
    for (pos, b) in trimmed.bytes().enumerate() {
        let v = (b - b'0') as usize;
        if v != 0 {
            result.push_str(val[v]);
            result.push_str(POS[pos]);
        } else {
            result.push_str(val[0]);
        }
    }
    let double = format!("{}{}", val[0], val[0]);
    result = replace_non_overlap(&result, &double, val[0]);
    replace_non_overlap(&result, &double, val[0])
}

/// 逐位读小数（数字小写/大写的带小数形式）。
fn digits_cn(dec: &str, upper: bool) -> String {
    let val: [&str; 10] = if upper {
        ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"]
    } else {
        ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"]
    };
    let mut result = String::new();
    for b in dec.bytes() {
        result.push_str(val[(b - b'0') as usize]);
    }
    let double = format!("{}{}", val[0], val[0]);
    for _ in 0..2 {
        result = replace_non_overlap(&result, &double, val[0]);
    }
    result
}

/// 小写数字前缀「一十」简作「十」。
fn simplify_ten(s: String) -> String {
    if let Some(rest) = s.strip_prefix("一十") {
        format!("十{rest}")
    } else {
        s
    }
}

/// 产出四条候选文本及评注（顺序：数字小写、数字大写、金额小写、金额大写）。
pub fn candidates(raw: &str) -> Vec<(String, &'static str)> {
    let Some((int_part, dec_part, has_dot)) = parse_trigger(raw) else {
        return Vec::new();
    };
    let mut out: Vec<(String, &'static str)> = Vec::with_capacity(4);
    if has_dot {
        out.push((
            format!(
                "{}{}",
                number2cn_char(int_part, false, ["万", "亿"], ["〇", "一", "十", "点"]),
                digits_cn(dec_part, false)
            ),
            "〔数字小写〕",
        ));
        out.push((
            format!(
                "{}{}",
                number2cn_char(int_part, true, ["萬", "億"], ["零", "壹", "拾", "点"]),
                digits_cn(dec_part, true)
            ),
            "〔数字大写〕",
        ));
    } else {
        out.push((
            simplify_ten(number2cn_char(
                int_part,
                false,
                ["万", "亿"],
                ["〇", "一", "十", ""],
            )),
            "〔数字小写〕",
        ));
        out.push((
            number2cn_char(int_part, true, ["萬", "億"], ["零", "壹", "拾", ""]),
            "〔数字大写〕",
        ));
    }
    out.push((
        format!(
            "{}{}",
            simplify_ten(number2cn_char(
                int_part,
                false,
                ["万", "亿"],
                ["〇", "一", "十", "元"]
            )),
            decimal_cn(dec_part, false)
        ),
        "〔金额小写〕",
    ));
    out.push((
        format!(
            "{}{}",
            number2cn_char(int_part, true, ["萬", "億"], ["零", "壹", "拾", "元"]),
            decimal_cn(dec_part, true)
        ),
        "〔金额大写〕",
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(raw: &str) -> Vec<String> {
        candidates(raw).into_iter().map(|(t, _)| t).collect()
    }

    #[test]
    fn four_candidates_for_integer() {
        assert_eq!(
            texts("R1234"),
            vec![
                "一千二百三十四",
                "壹仟贰佰叁拾肆",
                "一千二百三十四元整",
                "壹仟贰佰叁拾肆元整"
            ]
        );
        assert_eq!(
            texts("r1234"),
            vec![
                "一千二百三十四",
                "壹仟贰佰叁拾肆",
                "一千二百三十四元整",
                "壹仟贰佰叁拾肆元整"
            ]
        );
        let c = candidates("R1234");
        assert_eq!(c[0].1, "〔数字小写〕");
        assert_eq!(c[1].1, "〔数字大写〕");
        assert_eq!(c[2].1, "〔金额小写〕");
        assert_eq!(c[3].1, "〔金额大写〕");
    }

    #[test]
    fn ten_and_hundreds() {
        assert_eq!(texts("R12")[0], "十二");
        assert_eq!(texts("R12")[1], "壹拾贰");
        assert_eq!(texts("R10")[0], "十");
        assert_eq!(texts("R10")[3], "壹拾元整");
        assert_eq!(texts("R110")[0], "一百一十");
        assert_eq!(texts("R110")[1], "壹佰壹拾");
        assert_eq!(texts("R1001")[0], "一千〇一");
        assert_eq!(texts("R1001")[1], "壹仟零壹");
    }

    #[test]
    fn big_units_and_zero_merge() {
        assert_eq!(texts("R100000")[0], "十万");
        assert_eq!(texts("R100000")[1], "壹拾萬");
        assert_eq!(texts("R150000")[3], "壹拾伍萬元整");
        assert_eq!(texts("R100000001")[0], "一亿〇一");
        assert_eq!(texts("R100000001")[1], "壹億零壹");
        assert_eq!(texts("R10001")[0], "一万〇一");
        assert_eq!(texts("R1000000")[0], "一百万");
        assert_eq!(texts("R110000")[0], "十一万");
        // 12 位仍支持，13 位超限
        assert_eq!(texts("R123456789012")[0], "一千二百三十四亿五千六百七十八万九千〇一十二");
        assert!(texts("R1234567890123")[0].contains("数值超限"));
    }

    #[test]
    fn decimals_and_currency() {
        let t = texts("R1234.56");
        assert_eq!(t[0], "一千二百三十四点五六");
        assert_eq!(t[1], "壹仟贰佰叁拾肆点伍陆");
        assert_eq!(t[2], "一千二百三十四元五角六分");
        assert_eq!(t[3], "壹仟贰佰叁拾肆元伍角陆分");
        let t = texts("R0.05");
        assert_eq!(t[2], "〇元〇五分");
        assert_eq!(t[3], "零元零伍分");
        let t = texts("R10.00");
        assert_eq!(t[2], "十元整");
        assert_eq!(t[3], "壹拾元整");
        // 小数超过 4 位截到厘毫
        assert_eq!(texts("R1.23456")[3], "壹元贰角叁分肆厘伍毫");
        let t = texts("R0");
        assert_eq!(t[0], "〇");
        assert_eq!(t[1], "零");
        assert_eq!(t[2], "〇元整");
        assert_eq!(t[3], "零元整");
    }

    #[test]
    fn non_trigger_inputs_produce_nothing() {
        for raw in ["", "R", "r", "Rabc", "Ra1", "x123", "R12.3.4", "R12a", "R 12", "RR12"] {
            assert!(candidates(raw).is_empty(), "{raw:?}");
        }
    }
}
