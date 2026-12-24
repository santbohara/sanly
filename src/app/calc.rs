//! A small expression calculator.

struct Parser<'a> {
    chars: &'a [char],
    at: usize,
    /// Operators and functions seen: a lone number is not a calculation.
    operations: u32,
    depth: u32,
}

const MAX_DEPTH: u32 = 64;

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.at += 1;
        }
        found
    }

    fn word(&mut self) -> String {
        self.peek();
        let start = self.at;
        while self
            .chars
            .get(self.at)
            .is_some_and(|c| c.is_ascii_alphabetic())
        {
            self.at += 1;
        }
        self.chars[start..self.at]
            .iter()
            .collect::<String>()
            .to_lowercase()
    }

    fn expression(&mut self) -> Option<f64> {
        let mut value = self.term()?;
        loop {
            if self.eat('+') {
                value += self.addend(value)?;
            } else if self.eat('-') || self.eat('−') {
                value -= self.addend(value)?;
            } else {
                return Some(value);
            }
            self.operations += 1;
        }
    }

    /// A term to add to `value` or take from it. A bare percentage is that
    /// share of `value`: `200 + 10%` is 220.
    fn addend(&mut self, value: f64) -> Option<f64> {
        self.peek();
        let start = self.at;
        let term = self.term()?;
        let text: String = self.chars[start..self.at].iter().collect();
        let percentage = text.trim_end().strip_suffix('%').is_some_and(|number| {
            number
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ' '))
        });
        Some(if percentage { value * term } else { term })
    }

    fn term(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        loop {
            if self.eat('*') || self.eat('×') || self.eat('x') {
                value *= self.unary()?;
            } else if self.eat('/') || self.eat('÷') {
                value /= self.unary()?;
            } else if self.eat('%') {
                value %= self.unary()?;
            } else {
                let start = self.at;
                if self.word() == "of" {
                    value *= self.unary()?;
                } else {
                    self.at = start;
                    return Some(value);
                }
            }
            self.operations += 1;
        }
    }

    fn unary(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let value = if self.eat('-') || self.eat('−') {
            -self.unary()?
        } else if self.eat('+') {
            self.unary()?
        } else {
            self.power()?
        };
        self.depth -= 1;
        Some(value)
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.postfix()?;
        if self.eat('^') {
            self.operations += 1;
            return Some(base.powf(self.unary()?));
        }
        Some(base)
    }

    fn postfix(&mut self) -> Option<f64> {
        let mut value = self.primary()?;
        loop {
            if self.eat('!') {
                if !(0.0..=170.0).contains(&value) || value.fract() != 0.0 {
                    return None;
                }
                value = (2..=value as u32).map(f64::from).product();
            } else if self.peek() == Some('%') && self.percent_here() {
                self.at += 1;
                value /= 100.0;
            } else {
                return Some(value);
            }
            self.operations += 1;
        }
    }

    /// `50%` is a percentage; in `7 % 3` the sign is a remainder.
    fn percent_here(&mut self) -> bool {
        let start = self.at;
        self.at += 1;
        let next = self.peek();
        let is_of = self.word() == "of";
        self.at = start;
        is_of
            || matches!(
                next,
                None | Some('+' | '-' | '−' | '*' | '×' | '/' | '÷' | ')' | '^')
            )
    }

    fn primary(&mut self) -> Option<f64> {
        if self.eat('(') {
            let value = self.expression()?;
            // A missing last bracket is forgiven while typing.
            if !self.eat(')') && self.peek().is_some() {
                return None;
            }
            return Some(value);
        }
        if self.eat('√') {
            self.operations += 1;
            return Some(self.unary()?.sqrt());
        }
        match self.peek()? {
            'π' => {
                self.at += 1;
                Some(std::f64::consts::PI)
            }
            c if c.is_ascii_digit() || c == '.' => self.number(),
            c if c.is_ascii_alphabetic() => {
                let name = self.word();
                match name.as_str() {
                    "pi" => return Some(std::f64::consts::PI),
                    "e" => return Some(std::f64::consts::E),
                    _ => {}
                }
                let function: fn(f64) -> f64 = match name.as_str() {
                    "sqrt" => f64::sqrt,
                    "sin" => f64::sin,
                    "cos" => f64::cos,
                    "tan" => f64::tan,
                    "asin" => f64::asin,
                    "acos" => f64::acos,
                    "atan" => f64::atan,
                    "ln" => f64::ln,
                    "log" => f64::log10,
                    "exp" => f64::exp,
                    "abs" => f64::abs,
                    "round" => f64::round,
                    "floor" => f64::floor,
                    "ceil" => f64::ceil,
                    _ => return None,
                };
                self.operations += 1;
                Some(function(self.unary()?))
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f64> {
        let mut text = String::new();
        if self.chars.get(self.at) == Some(&'0')
            && matches!(self.chars.get(self.at + 1), Some('x' | 'X'))
        {
            let digits: String = self.chars[self.at + 2..]
                .iter()
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            if !digits.is_empty() {
                self.at += 2 + digits.len();
                return u64::from_str_radix(&digits, 16).ok().map(|v| v as f64);
            }
        }
        while let Some(&c) = self.chars.get(self.at) {
            let grouping = c == ','
                && self
                    .chars
                    .get(self.at + 1)
                    .is_some_and(char::is_ascii_digit);
            if c.is_ascii_digit() || c == '.' {
                text.push(c);
            } else if !grouping {
                break;
            }
            self.at += 1;
        }
        text.parse().ok()
    }
}

/// The value of `query`, if it is a calculation.
pub fn evaluate(query: &str) -> Option<f64> {
    let chars: Vec<char> = query.trim().trim_end_matches('=').chars().collect();
    let mut parser = Parser {
        chars: &chars,
        at: 0,
        operations: 0,
        depth: 0,
    };
    let value = parser.expression()?;
    (parser.peek().is_none() && parser.operations > 0 && value.is_finite()).then_some(value)
}

/// `value` as a person would write it, without floating point noise.
pub fn format(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let size = value.abs();
    if !(1e-9..1e15).contains(&size) {
        return format!("{value:e}");
    }
    let whole_digits = size.log10().floor().max(0.0) as usize + 1;
    let decimals = 12usize
        .saturating_sub(whole_digits)
        .max(if size < 1.0 { 12 } else { 2 });
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(query: &str) -> Option<String> {
        evaluate(query).map(format)
    }

    #[test]
    fn evaluates_expressions() {
        assert_eq!(calc("2+2").as_deref(), Some("4"));
        assert_eq!(calc("0.1 + 0.2").as_deref(), Some("0.3"));
        assert_eq!(calc("sqrt(2) * 10").as_deref(), Some("14.1421356237"));
        assert_eq!(calc("2^3^2").as_deref(), Some("512"));
        assert_eq!(calc("-2^2").as_deref(), Some("-4"));
        assert_eq!(calc("50% of 200").as_deref(), Some("100"));
        assert_eq!(calc("7 % 3").as_deref(), Some("1"));
        assert_eq!(calc("200 + 10%").as_deref(), Some("220"));
        assert_eq!(calc("200 - 12.5 % + 5").as_deref(), Some("180"));
        assert_eq!(calc("200 + 10% * 2").as_deref(), Some("200.2"));
        assert_eq!(calc("200 + 10% of 50").as_deref(), Some("205"));
        assert_eq!(calc("50% × 8").as_deref(), Some("4"));
        assert_eq!(calc("1,500 x 3").as_deref(), Some("4500"));
        assert_eq!(calc("0xff + 1").as_deref(), Some("256"));
        assert_eq!(calc("5!").as_deref(), Some("120"));
        assert_eq!(calc("(1+2)*(3+4").as_deref(), Some("21"));
    }

    #[test]
    fn leaves_other_queries_alone() {
        for query in [
            "7",
            "vlc",
            "e",
            "pi",
            "2 +",
            "1/0",
            "code 2",
            "",
            "10 km to mi",
        ] {
            assert_eq!(evaluate(query), None, "{query}");
        }
        assert_eq!(evaluate(&"(".repeat(10_000)), None);
        assert_eq!(evaluate(&"-".repeat(10_000)), None);
    }
}
