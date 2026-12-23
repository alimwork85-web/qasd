//! Inline calculator: the arithmetic typed into the search box (`15% * 80`,
//! `200 + 10%`, `٢٠٠ + ١٠٪`), evaluated without a dependency.
//!
//! `%` is a percentage after a value (`15% * 80` is 12) and modulo before
//! one (`50 % 7` is 1). A date or phone number is never evaluated by
//! accident: a hyphen between digits is arithmetic only with `=` in front
//! or a space on both sides (`5 - 3`), and a bare number is no calculation.

/// Deepest nesting a query may have before it is refused (keeps the parser's
/// recursion bounded on hostile input).
const MAX_DEPTH: usize = 128;

/// A parsed expression.
#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Num(f64),
    Unary(char, Box<Expr>),
    Percent(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
}

/// A token: a number, an operator, or `%` in its two meanings.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Op(char),
    /// `%` after a value: the value is a percentage (`15%`).
    Percent,
    LParen,
    RParen,
}

/// Evaluate the arithmetic in `input`, if it is arithmetic. `None` for a
/// bare number, a date or phone number, or anything that does not parse.
pub fn eval(input: &str) -> Option<f64> {
    let (text, _) = prepare(input)?;
    let toks = lex(&text)?;
    if toks.is_empty() {
        return None;
    }
    let mut p = Parser { toks, at: 0 };
    let expr = p.expr(0)?;
    if p.at != p.toks.len() {
        return None;
    }
    let value = eval_expr(&expr)?;
    value.n.is_finite().then_some(value.n)
}

/// `eval`, under its longer name.
pub fn evaluate(input: &str) -> Option<f64> {
    eval(input)
}

/// `eval`, under the usual calculator name.
pub fn calculate(input: &str) -> Option<f64> {
    eval(input)
}

/// `input`'s result as the window shows and copies it.
pub fn result(input: &str) -> Option<String> {
    eval(input).map(format_number)
}

/// Is `input` a calculation (see `eval`)?
pub fn is_calculation(input: &str) -> bool {
    eval(input).is_some()
}

/// A result as text: Western digits, no trailing zeros or exponent noise
/// (`0.1 + 0.2` is `0.3`, not `0.30000000000000004`).
pub fn format_number(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if v == 0.0 {
        return "0".into();
    }
    let abs = v.abs();
    let mut s = if abs >= 1e15 || abs < 1e-9 {
        format!("{v:.6e}")
    } else if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.10}")
    };
    if let Some((mantissa, exponent)) = s.split_once('e') {
        s = format!("{}e{exponent}", mantissa.trim_end_matches('0').trim_end_matches('.'));
    } else if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    s
}

/// The input normalized for parsing: Arabic-Indic and Persian digits as
/// ASCII, `٫` as the decimal point, `٬` dropped (thousands), `٪` as `%`.
/// A leading `=` is stripped and forces evaluation (no guard).
fn prepare(input: &str) -> Option<(String, bool)> {
    let t = input.trim();
    let (forced, t) = match t.strip_prefix('=') {
        Some(rest) => (true, rest.trim()),
        None => (false, t),
    };
    if t.is_empty() {
        return None;
    }
    let text = normalize(t);
    if text.trim().is_empty() || (!forced && (bare_number(&text) || unguarded_hyphen(&text) || slash_date(&text))) {
        return None;
    }
    Some((text, forced))
}

fn normalize(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '\u{0660}'..='\u{0669}' => out.push((b'0' + (c as u32 - 0x0660) as u8) as char),
            '\u{06F0}'..='\u{06F9}' => out.push((b'0' + (c as u32 - 0x06F0) as u8) as char),
            '\u{066B}' => out.push('.'),
            '\u{066C}' => {}
            '\u{066A}' => out.push('%'),
            '\u{00D7}' => out.push('*'),
            '\u{00F7}' => out.push('/'),
            '\u{2212}' => out.push('-'),
            // A plain comma between digits is a thousands separator.
            ',' if i > 0 && i + 1 < chars.len() && chars[i - 1].is_ascii_digit() && chars[i + 1].is_ascii_digit() => {}
            _ => out.push(c),
        }
    }
    out
}

/// A number on its own is not a calculation (the search box is for files).
fn bare_number(s: &str) -> bool {
    let t = s.trim();
    let t = t.strip_prefix(['+', '-']).unwrap_or(t).trim();
    let (mut digits, mut dots) = (false, 0);
    for c in t.chars() {
        if c.is_ascii_digit() {
            digits = true;
        } else if c == '.' {
            dots += 1;
            if dots > 1 {
                return false;
            }
        } else if !c.is_whitespace() {
            return false;
        }
    }
    digits
}

/// Does `s` hold a hyphen between digits without a space on both sides and
/// without `=` forcing it? `2026-11-16` and `555-1234` do; `5 - 3` and
/// `2*-3` (a unary minus) do not.
fn unguarded_hyphen(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    for i in 0..c.len() {
        if c[i] != '-' {
            continue;
        }
        // After an operator, a bracket or at the start it is a sign.
        let before = c[..i].iter().rev().find(|ch| !ch.is_whitespace()).copied();
        if before.is_none_or(|b| matches!(b, '+' | '-' | '*' | '/' | '%' | '^' | '(')) {
            continue;
        }
        let left = if i > 0 { c[i - 1] } else { ' ' };
        let right = c.get(i + 1).copied().unwrap_or(' ');
        let touches_digit = left.is_ascii_digit() || right.is_ascii_digit();
        if touches_digit && !(left.is_whitespace() && right.is_whitespace()) {
            return true;
        }
    }
    false
}

/// A slash-separated date (`2026/11/16`, `16/11/2026`) is left to the file
/// search too: three number groups, one of them a four-digit year.
fn slash_date(s: &str) -> bool {
    let groups: Vec<&str> = s.trim().split('/').map(str::trim).collect();
    if groups.len() != 3 || groups.iter().any(|g| g.is_empty() || !g.chars().all(|c| c.is_ascii_digit())) {
        return false;
    }
    groups.iter().any(|g| g.len() == 4) && groups.iter().all(|g| g.len() <= 4)
}

fn lex(s: &str) -> Option<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            ' ' | '\t' | '\r' | '\n' => i += 1,
            '+' | '-' | '*' | '/' | '^' => {
                out.push(Tok::Op(c[i]));
                i += 1;
            }
            '%' => {
                // Before an operand it is modulo; otherwise a percentage.
                let mut j = i + 1;
                while j < c.len() && c[j].is_whitespace() {
                    j += 1;
                }
                let modulo = c.get(j).is_some_and(|&x| x.is_ascii_digit() || x == '.' || x == '(');
                out.push(if modulo { Tok::Op('%') } else { Tok::Percent });
                i += 1;
            }
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            x if x.is_ascii_digit() || x == '.' => {
                let start = i;
                let mut dot = false;
                while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                    if c[i] == '.' {
                        if dot {
                            return None;
                        }
                        dot = true;
                    }
                    i += 1;
                }
                let text: String = c[start..i].iter().collect();
                out.push(Tok::Num(text.parse().ok()?));
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.at).copied()
    }

    fn expr(&mut self, depth: usize) -> Option<Expr> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut lhs = self.term(depth)?;
        while let Some(Tok::Op(op @ ('+' | '-'))) = self.peek() {
            self.at += 1;
            let rhs = self.term(depth)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn term(&mut self, depth: usize) -> Option<Expr> {
        let mut lhs = self.unary(depth)?;
        loop {
            match self.peek() {
                Some(Tok::Op(op @ ('*' | '/' | '%'))) => {
                    self.at += 1;
                    let rhs = self.unary(depth)?;
                    lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
                }
                Some(Tok::Percent) => {
                    self.at += 1;
                    lhs = Expr::Percent(Box::new(lhs));
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn unary(&mut self, depth: usize) -> Option<Expr> {
        if depth > MAX_DEPTH {
            return None;
        }
        if let Some(Tok::Op(op @ ('+' | '-'))) = self.peek() {
            self.at += 1;
            return Some(Expr::Unary(op, Box::new(self.unary(depth + 1)?)));
        }
        self.power(depth)
    }

    fn power(&mut self, depth: usize) -> Option<Expr> {
        let base = self.primary(depth)?;
        if self.peek() == Some(Tok::Op('^')) {
            self.at += 1;
            let exponent = self.unary(depth + 1)?;
            return Some(Expr::Bin('^', Box::new(base), Box::new(exponent)));
        }
        Some(base)
    }

    fn primary(&mut self, depth: usize) -> Option<Expr> {
        let mut expr = match self.peek()? {
            Tok::Num(v) => {
                self.at += 1;
                Expr::Num(v)
            }
            Tok::LParen => {
                self.at += 1;
                let inner = self.expr(depth + 1)?;
                if self.peek() != Some(Tok::RParen) {
                    return None;
                }
                self.at += 1;
                inner
            }
            _ => return None,
        };
        while self.peek() == Some(Tok::Percent) {
            self.at += 1;
            expr = Expr::Percent(Box::new(expr));
        }
        Some(expr)
    }
}

/// A value and whether it is a percentage (already divided by 100, but still
/// relative to the left side of `+`/`-`).
#[derive(Clone, Copy)]
struct Value {
    n: f64,
    pct: bool,
}

fn eval_expr(expr: &Expr) -> Option<Value> {
    let plain = |n: f64| Value { n, pct: false };
    Some(match expr {
        Expr::Num(v) => plain(*v),
        Expr::Unary('-', inner) => {
            let v = eval_expr(inner)?;
            Value { n: -v.n, pct: v.pct }
        }
        Expr::Unary(_, inner) => eval_expr(inner)?,
        Expr::Percent(inner) => {
            let v = eval_expr(inner)?;
            Value { n: v.n / 100.0, pct: true }
        }
        Expr::Bin(op, a, b) => {
            let (l, r) = (eval_expr(a)?, eval_expr(b)?);
            match op {
                // `200 + 10%` adds 10% of 200; `200 - 10%` takes it off.
                '+' => plain(if r.pct { l.n + l.n * r.n } else { l.n + r.n }),
                '-' => plain(if r.pct { l.n - l.n * r.n } else { l.n - r.n }),
                '*' => plain(l.n * r.n),
                '/' => plain(l.n / r.n),
                '%' => plain(l.n % r.n),
                '^' => plain(l.n.powf(r.n)),
                _ => return None,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(input: &str, want: f64) {
        let got = eval(input).unwrap_or_else(|| panic!("{input:?} did not evaluate"));
        assert!((got - want).abs() < 1e-9, "{input:?} = {got}, wanted {want}");
    }

    #[test]
    fn basic_arithmetic() {
        close("2+3", 5.0);
        close("10 - 4", 6.0);
        close("6*7", 42.0);
        close("8 / 2", 4.0);
        close("1.5 + 2.25", 3.75);
        close("=5-3", 2.0);
        close("5 - 3", 2.0);
        close("2*-3", -6.0);
        close("+7 - 2", 5.0);
    }

    #[test]
    fn precedence_and_parentheses() {
        close("2+3*4", 14.0);
        close("(2+3)*4", 20.0);
        close("10 - 2 - 3", 5.0);
        close("20/5*2", 8.0);
        close("3 + 4 * 2 / (1 - 5)^2", 3.5);
        close("((7))", 7.0);
    }

    #[test]
    fn percentages_and_modulo() {
        close("15% * 80", 12.0);
        close("200 + 10%", 220.0);
        close("200 - 10%", 180.0);
        close("200 * 10%", 20.0);
        close("200 / 10%", 2000.0);
        close("15%", 0.15);
        close("50 % 7", 1.0);
        close("50%7", 1.0);
        close("200 + 10 %", 220.0);
    }

    #[test]
    fn powers() {
        close("2^10", 1024.0);
        close("2^3^2", 512.0);
        close("9^0.5", 3.0);
        close("2^-2", 0.25);
        close("-2^2", -4.0);
        close("(1+1)^3", 8.0);
    }

    #[test]
    fn arabic_digits_and_separators() {
        close("١٢ + ٣", 15.0);
        close("٢٫٥ * ٤", 10.0);
        close("١٬٠٠٠ + ٢٥٠", 1250.0);
        close("٥٪ * ٨٠", 4.0);
        close("۱۲ + ۳", 15.0);
    }

    #[test]
    fn dates_phones_and_bare_numbers_are_not_evaluated() {
        assert_eq!(eval("2026-11-16"), None);
        assert_eq!(eval("555-1234"), None);
        assert_eq!(eval("٢٠٢٦-١١-١٦"), None);
        assert_eq!(eval("2026/11/16"), None);
        assert_eq!(eval("=2026/11/16"), Some(2026.0 / 11.0 / 16.0));
        assert_eq!(eval("=2026-11-16"), Some(1999.0));
        assert_eq!(eval("=5-3"), Some(2.0));
        assert_eq!(eval("5 - 3"), Some(2.0));
        assert_eq!(eval("42"), None);
        assert_eq!(eval("=42"), Some(42.0));
        assert_eq!(eval("-42"), None);
        assert_eq!(eval("=1٬000"), Some(1000.0));
        assert_eq!(eval("5 -3"), None);
    }

    #[test]
    fn invalid_input_is_none() {
        for s in [
            "",
            " ",
            "=",
            "2+",
            "(2",
            "()",
            "abc",
            "1/0",
            "2..3",
            "2+*3",
            "9999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999^999999999999",
        ] {
            assert_eq!(eval(s), None, "{s:?} should not evaluate");
        }
    }

    #[test]
    fn formatting() {
        assert_eq!(format_number(12.0), "12");
        assert_eq!(format_number(12.5), "12.5");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(1.0 / 3.0), "0.3333333333");
        assert_eq!(format_number(2.5e15), "2.5e15");
        assert_eq!(result("15% * 80").as_deref(), Some("12"));
        assert_eq!(result("2026-11-16"), None);
    }

    #[test]
    fn hostile_nesting_is_refused_not_a_crash() {
        let deep = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        assert_eq!(eval(&deep), None);
    }
}
