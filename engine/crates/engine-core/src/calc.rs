//! 计算器（移植旧计算器规则，纯 Rust 求值，不引入脚本引擎）：
//! 输入 `cC` / `cc` 前缀 + 算术表达式，成功时产出「结果」与「原式=结果」两条候选。
//!
//! 支持：`+ - * / ^`、括号、一元正负、后缀 `%`（除以 100）与 `!`（阶乘）、小数与科学计数、
//! 常量 `pi` / `e`、函数 `sin cos tan asin acos atan sinh cosh tanh sqrt abs exp ln loge
//! log log10 floor ceil round fact deg rad`，以及多参 `avg var min max`（逗号分隔）。
//! `log(x)` 为自然对数，`log(base, x)` 为以 base 为底 x 的对数；`fact(n)` 与 `n!` 要求非负整数。
//! 语法错误、除零、定义域外或结果非有限时一律不产出候选。

/// 触发解析：`cC`/`cc`（大小写不敏感）后跟非空表达式（是否能求值由解析器判定）。
fn parse_trigger(raw: &str) -> Option<&str> {
    let b = raw.as_bytes();
    if b.len() < 3 || !b[..2].eq_ignore_ascii_case(b"cc") {
        return None;
    }
    let expr = raw[2..].trim();
    if expr.is_empty() {
        return None;
    }
    Some(expr)
}

struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a [u8]) -> Self {
        Parser { s, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.s.len() && self.s[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn expr(&mut self) -> Result<f64, ()> {
        let mut v = self.term()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    v += self.term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    v -= self.term()?;
                }
                _ => return Ok(v),
            }
        }
    }

    fn term(&mut self) -> Result<f64, ()> {
        let mut v = self.unary()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    v *= self.unary()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let d = self.unary()?;
                    if d == 0.0 {
                        return Err(());
                    }
                    v /= d;
                }
                _ => return Ok(v),
            }
        }
    }

    /// 一元正负在幂之下：`-2^2 = -(2^2) = -4`（与常见计算器及旧规则一致）。
    fn unary(&mut self) -> Result<f64, ()> {
        self.skip_ws();
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.unary()
            }
            Some(b'-') => {
                self.pos += 1;
                Ok(-self.unary()?)
            }
            _ => self.power(),
        }
    }

    /// 幂为右结合：`2^3^2 = 2^(3^2)`。
    fn power(&mut self) -> Result<f64, ()> {
        let base = self.postfix()?;
        self.skip_ws();
        if self.peek() == Some(b'^') {
            self.pos += 1;
            let exp = self.unary()?;
            let r = base.powf(exp);
            if !r.is_finite() {
                return Err(());
            }
            return Ok(r);
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Result<f64, ()> {
        let mut v = self.primary()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'%') => {
                    self.pos += 1;
                    v /= 100.0;
                }
                Some(b'!') => {
                    self.pos += 1;
                    v = factorial(v)?;
                }
                _ => return Ok(v),
            }
        }
    }

    fn primary(&mut self) -> Result<f64, ()> {
        self.skip_ws();
        match self.peek() {
            Some(b'(') => {
                self.pos += 1;
                let v = self.expr()?;
                self.skip_ws();
                if self.peek() != Some(b')') {
                    return Err(());
                }
                self.pos += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => self.number(),
            Some(c) if c.is_ascii_alphabetic() => self.ident(),
            _ => Err(()),
        }
    }

    fn number(&mut self) -> Result<f64, ()> {
        let start = self.pos;
        while self.pos < self.s.len()
            && (self.s[self.pos].is_ascii_digit() || self.s[self.pos] == b'.')
        {
            self.pos += 1;
        }
        if self.pos < self.s.len() && (self.s[self.pos] == b'e' || self.s[self.pos] == b'E') {
            let save = self.pos;
            self.pos += 1;
            if self.pos < self.s.len()
                && (self.s[self.pos] == b'+' || self.s[self.pos] == b'-')
            {
                self.pos += 1;
            }
            let d0 = self.pos;
            while self.pos < self.s.len() && self.s[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if self.pos == d0 {
                self.pos = save;
            }
        }
        let txt = std::str::from_utf8(&self.s[start..self.pos]).map_err(|_| ())?;
        let v: f64 = txt.parse().map_err(|_| ())?;
        if v.is_finite() {
            Ok(v)
        } else {
            Err(())
        }
    }

    fn ident(&mut self) -> Result<f64, ()> {
        let start = self.pos;
        while self.pos < self.s.len()
            && (self.s[self.pos].is_ascii_alphanumeric() || self.s[self.pos] == b'_')
        {
            self.pos += 1;
        }
        let name = std::str::from_utf8(&self.s[start..self.pos])
            .map_err(|_| ())?
            .to_ascii_lowercase();
        self.skip_ws();
        if self.peek() == Some(b'(') {
            self.pos += 1;
            let mut args: Vec<f64> = Vec::new();
            self.skip_ws();
            if self.peek() == Some(b')') {
                self.pos += 1;
            } else {
                loop {
                    args.push(self.expr()?);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b')') => {
                            self.pos += 1;
                            break;
                        }
                        _ => return Err(()),
                    }
                }
            }
            apply_func(&name, &args)
        } else {
            match name.as_str() {
                "pi" => Ok(std::f64::consts::PI),
                "e" => Ok(std::f64::consts::E),
                _ => Err(()),
            }
        }
    }
}

fn factorial(x: f64) -> Result<f64, ()> {
    if !(x >= 0.0) || x.fract() != 0.0 || x > 170.0 {
        return Err(());
    }
    let n = x as u32;
    let mut r = 1.0f64;
    for i in 2..=n {
        r *= i as f64;
    }
    if r.is_finite() {
        Ok(r)
    } else {
        Err(())
    }
}

fn apply_func(name: &str, args: &[f64]) -> Result<f64, ()> {
    let one = |f: fn(f64) -> f64| -> Result<f64, ()> {
        if args.len() != 1 {
            return Err(());
        }
        let v = f(args[0]);
        if v.is_finite() {
            Ok(v)
        } else {
            Err(())
        }
    };
    match name {
        "sin" => one(f64::sin),
        "cos" => one(f64::cos),
        "tan" => one(f64::tan),
        "asin" => one(f64::asin),
        "acos" => one(f64::acos),
        "atan" => one(f64::atan),
        "sinh" => one(f64::sinh),
        "cosh" => one(f64::cosh),
        "tanh" => one(f64::tanh),
        "sqrt" => one(f64::sqrt),
        "abs" => one(f64::abs),
        "exp" => one(f64::exp),
        "ln" | "loge" => one(f64::ln),
        "log10" => one(f64::log10),
        "floor" => one(f64::floor),
        "ceil" => one(f64::ceil),
        "round" => one(f64::round),
        "deg" => one(f64::to_degrees),
        "rad" => one(f64::to_radians),
        "log" => match args.len() {
            1 => one(f64::ln),
            2 => {
                let (base, x) = (args[0], args[1]);
                if base <= 0.0 || base == 1.0 || x <= 0.0 {
                    return Err(());
                }
                let v = x.ln() / base.ln();
                if v.is_finite() {
                    Ok(v)
                } else {
                    Err(())
                }
            }
            _ => Err(()),
        },
        "fact" => {
            if args.len() != 1 {
                return Err(());
            }
            factorial(args[0])
        }
        "avg" => {
            if args.is_empty() {
                return Err(());
            }
            let s: f64 = args.iter().sum();
            Ok(s / args.len() as f64)
        }
        "var" => {
            if args.is_empty() {
                return Err(());
            }
            let mean: f64 = args.iter().sum::<f64>() / args.len() as f64;
            let s: f64 = args.iter().map(|v| (v - mean) * (v - mean)).sum();
            Ok(s / args.len() as f64)
        }
        "min" | "max" => {
            if args.is_empty() {
                return Err(());
            }
            let mut v = args[0];
            for &a in &args[1..] {
                v = if name == "min" { v.min(a) } else { v.max(a) };
            }
            Ok(v)
        }
        _ => Err(()),
    }
}

/// 结果格式化：整数直接输出；小数保留至多 10 位并去尾零；极大/极小值用科学计数。
fn format_number(x: f64) -> Option<String> {
    if !x.is_finite() {
        return None;
    }
    if x == 0.0 {
        return Some("0".to_string());
    }
    if x.abs() >= 1e15 || x.abs() < 1e-10 {
        return Some(format!("{:e}", x));
    }
    if x.fract() == 0.0 && x.abs() < 9e15 {
        return Some(format!("{}", x as i64));
    }
    let s = format!("{:.10}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        Some("0".to_string())
    } else {
        Some(s.to_string())
    }
}

/// 产出候选文本（空评注由调用方转成 `None`）：`[结果, 原式=结果]`。
pub fn candidates(raw: &str) -> Vec<(String, &'static str)> {
    let Some(expr) = parse_trigger(raw) else {
        return Vec::new();
    };
    let mut p = Parser::new(expr.as_bytes());
    let Ok(v) = p.expr() else {
        return Vec::new();
    };
    p.skip_ws();
    if p.pos != expr.len() {
        return Vec::new();
    }
    let Some(text) = format_number(v) else {
        return Vec::new();
    };
    vec![
        (text.clone(), ""),
        (format!("{expr}={text}"), ""),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(raw: &str) -> Vec<String> {
        candidates(raw).into_iter().map(|(t, _)| t).collect()
    }

    #[test]
    fn basic_arithmetic_and_forms() {
        assert_eq!(results("cC1+2*3"), vec!["7", "1+2*3=7"]);
        assert_eq!(results("cc(1+2)*3"), vec!["9", "(1+2)*3=9"]);
        assert_eq!(results("CC10/4"), vec!["2.5", "10/4=2.5"]);
        assert_eq!(results("cc2^10"), vec!["1024", "2^10=1024"]);
        assert_eq!(results("cc2^3^2"), vec!["512", "2^3^2=512"]);
        assert_eq!(results("cc-2^2"), vec!["-4", "-2^2=-4"]);
        assert_eq!(results("cc2^-2"), vec!["0.25", "2^-2=0.25"]);
        assert_eq!(results("cc0.1+0.2"), vec!["0.3", "0.1+0.2=0.3"]);
        assert_eq!(results("cc1/3"), vec!["0.3333333333", "1/3=0.3333333333"]);
        assert_eq!(results("cc 1 + 2 "), vec!["3", "1 + 2=3"]);
    }

    #[test]
    fn percent_factorial_and_functions() {
        assert_eq!(results("cc50%*200")[0], "100");
        assert_eq!(results("cc5!")[0], "120");
        assert_eq!(results("cc3!+1")[0], "7");
        assert_eq!(results("cc(2+3)!")[0], "120");
        assert_eq!(results("ccsqrt(16)")[0], "4");
        assert_eq!(results("ccsin(0)")[0], "0");
        assert_eq!(results("ccsin(pi/2)")[0], "1");
        assert_eq!(results("cccos(0)")[0], "1");
        assert_eq!(results("ccabs(-3.5)")[0], "3.5");
        assert_eq!(results("ccln(e)")[0], "1");
        assert_eq!(results("cclog10(1000)")[0], "3");
        assert_eq!(results("cclog(2, 8)")[0], "3");
        assert_eq!(results("ccfact(5)")[0], "120");
        assert_eq!(results("ccavg(1,2,3)")[0], "2");
        assert_eq!(results("ccvar(1,2,3)")[0], "0.6666666667");
        assert_eq!(results("ccmin(3,1,2)")[0], "1");
        assert_eq!(results("ccmax(3,1,2)")[0], "3");
        assert_eq!(results("ccround(2.6)")[0], "3");
        assert_eq!(results("ccfloor(2.6)")[0], "2");
        assert_eq!(results("ccdeg(pi)")[0], "180");
        assert_eq!(results("ccrad(180)")[0], "3.1415926536");
        assert_eq!(results("cc1e3")[0], "1000");
    }

    #[test]
    fn failures_produce_nothing() {
        for raw in [
            "", "cc", "cC", "cc+", "cc1+", "cc1/0", "ccsqrt(-1)", "ccabc", "cc1a", "cc(1+2",
            "cc1+2)", "cc2**3", "ccfact(-1)", "ccfact(2.5)", "ccx!", "cc1..2", "cc1_000", "ccPI?",
            "cc1+", "cc2^", "cc()", "ccavg()", "ccmin()", "cc未知(1)",
        ] {
            assert!(candidates(raw).is_empty(), "{raw:?} 应无结果");
        }
    }

    #[test]
    fn number_formatting_edges() {
        assert_eq!(results("cc2^100")[0], "1.2676506002282294e30");
        assert_eq!(results("cc2^-40")[0], "9.094947017729282e-13");
        assert_eq!(results("cc-0.0")[0], "0");
        assert_eq!(results("cc0*5")[0], "0");
    }
}
