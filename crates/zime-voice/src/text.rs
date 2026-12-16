//! 文本侧的小工具：稳定前缀判定（防闪烁）与 CER 用的归一化。

/// 稳定前缀：只把连续两次解码结果里一致的前缀当稳定文本，尾部始终允许变动。
/// 返回字符数（按 char 计，安全处理中文/代理对）；文本被改写时稳定前缀可回退。
#[derive(Default)]
pub struct StableTracker {
    prev: Vec<char>,
    stable: usize,
}

impl StableTracker {
    pub fn new() -> Self {
        Default::default()
    }

    /// 喂入一次解码文本，返回本次可锁定的稳定前缀字符数。
    pub fn update(&mut self, text: &str) -> usize {
        let cur: Vec<char> = text.chars().collect();
        let common = self
            .prev
            .iter()
            .zip(cur.iter())
            .take_while(|(a, b)| a == b)
            .count();
        self.stable = common;
        self.prev = cur;
        self.stable
    }

    pub fn locked(&self) -> usize {
        self.stable
    }

    pub fn reset(&mut self) {
        self.prev.clear();
        self.stable = 0;
    }
}

/// CER 归一化：去掉标点与空白、英文小写、全角字母数字转半角；中文数字保持原样。
pub fn normalize_for_cer(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        let c = match ch {
            '\u{3000}'..='\u{303F}' => continue, // CJK 标点
            '\u{FF01}'..='\u{FF0F}' | '\u{FF1A}'..='\u{FF20}' | '\u{FF3B}'..='\u{FF40}'
            | '\u{FF5B}'..='\u{FF65}' => continue, // 全角标点
            '!'..='/' | ':'..='@' | '['..='`' | '{'..='~' => continue, // ASCII 标点
            _ => ch,
        };
        if c.is_whitespace() {
            continue;
        }
        if c.is_ascii_uppercase() {
            out.push(c.to_ascii_lowercase());
        } else if ('０'..='９').contains(&c) {
            let d = (c as u32 - '０' as u32) as u8;
            out.push((b'0' + d) as char);
        } else if ('Ａ'..='Ｚ').contains(&c) || ('ａ'..='ｚ').contains(&c) {
            let d = (c as u32 - 'Ａ' as u32) as u8;
            out.push((b'a' + d) as char);
        } else {
            out.push(c);
        }
    }
    out
}

/// 编辑距离（按字符）。
pub fn edit_distance(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur = vec![0usize; m + 1];
    for i in 1..=n {
        cur[0] = i;
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m]
}

/// 计算 (错误字数, 参考字数, CER)。
pub fn cer(ref_text: &str, hyp_text: &str) -> (usize, usize, f64) {
    let r: Vec<char> = normalize_for_cer(ref_text).chars().collect();
    let h: Vec<char> = normalize_for_cer(hyp_text).chars().collect();
    let d = edit_distance(&r, &h);
    let n = r.len().max(1);
    (d, r.len(), d as f64 / n as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_prefix_needs_two_agreements() {
        let mut t = StableTracker::new();
        assert_eq!(t.update("今天"), 0); // 第一次出现，不算稳定
        assert_eq!(t.update("今天天"), 2); // 公共前缀 "今天" 两次一致
        assert_eq!(t.update("今天天气"), 3);
        assert_eq!(t.update("昨天天气"), 0); // 整句改写，稳定前缀回退
        assert_eq!(t.update("今天天气不错"), 0); // 首字不同：没有稳定前缀
        assert_eq!(t.update("今天天气不错"), 6);
    }

    #[test]
    fn cer_basic() {
        let (d, n, r) = cer("今天天气不错。", "今天天汽不错");
        assert_eq!(n, 6);
        assert_eq!(d, 1);
        assert!((r - 1.0 / 6.0).abs() < 1e-9);
        assert_eq!(normalize_for_cer("Hello，世界！ 123"), "hello世界123");
    }
}
