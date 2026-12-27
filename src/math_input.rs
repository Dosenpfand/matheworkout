//! Reads what students type as a number: `3,5`, `44/95`, `46 %`, `2^3`, `ln(2)`.

/// Long enough for any sensible answer, short enough to bound the recursion.
const MAX_LENGTH: usize = 200;

/// The value of the expression, or nothing when it cannot be read.
#[must_use]
pub fn evaluate(input: &str) -> Option<f64> {
    let chars: Vec<char> = without_thousands_points(input)
        .to_lowercase()
        .replace("**", "^")
        .replace('²', "^2")
        .replace('³', "^3")
        .chars()
        .map(|c| match c {
            ',' => '.',
            '−' | '–' => '-',
            '·' | '×' => '*',
            ':' | '÷' => '/',
            other => other,
        })
        .collect();
    let chars = without_spaces(&chars)?;
    if chars.len() > MAX_LENGTH {
        return None;
    }
    let mut parser = Parser { chars, at: 0 };
    let value = parser.sum()?;
    (parser.at == parser.chars.len() && value.is_finite()).then_some(value)
}

/// `2.430,50` becomes `2430,50`. A lone `2.430` stays: it may well mean 2,43.
fn without_thousands_points(input: &str) -> String {
    let is_number = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
    let mut result = String::new();
    let mut rest = input;
    while let Some(start) = rest.find(is_number) {
        let (before, from) = rest.split_at(start);
        let (number, after) = from.split_at(from.find(|c| !is_number(c)).unwrap_or(from.len()));
        let (whole, decimals) = number.split_once(',').unwrap_or((number, ""));
        let groups: Vec<&str> = whole.split('.').collect();
        let grouped = (1..=3).contains(&groups[0].len())
            && groups[1..].iter().all(|group| group.len() == 3)
            && !decimals.contains(['.', ','])
            && (groups.len() > 2 || (groups.len() == 2 && number.contains(',')));
        result += before;
        result += &if grouped {
            number.replace('.', "")
        } else {
            number.to_string()
        };
        rest = after;
    }
    result + rest
}

/// Between digits, a space may only group them: `12 680`. Nothing for `2 1/2`,
/// which would become 21/2.
fn without_spaces(chars: &[char]) -> Option<Vec<char>> {
    let mut result: Vec<char> = Vec::new();
    for word in chars.split(|c| c.is_whitespace()).filter(|w| !w.is_empty()) {
        let digits = word.iter().take_while(|c| c.is_ascii_digit()).count();
        let follows_digit = result.last().is_some_and(char::is_ascii_digit);
        if follows_digit && digits > 0 && digits != 3 {
            return None;
        }
        result.extend(word);
    }
    Some(result)
}

struct Parser {
    chars: Vec<char>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        self.at += usize::from(found);
        found
    }

    fn eat_while(&mut self, accept: impl Fn(char) -> bool) -> String {
        let start = self.at;
        while self.peek().is_some_and(&accept) {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            if self.eat('+') {
                value += self.product()?;
            } else if self.eat('-') {
                value -= self.product()?;
            } else {
                return Some(value);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.signed()?;
        loop {
            if self.eat('*') {
                value *= self.signed()?;
            } else if self.eat('/') {
                value /= self.signed()?;
            } else {
                return Some(value);
            }
        }
    }

    /// The sign binds weaker than the power: `-2^2` is -4.
    fn signed(&mut self) -> Option<f64> {
        if self.eat('-') {
            Some(-self.signed()?)
        } else if self.eat('+') {
            self.signed()
        } else {
            self.power()
        }
    }

    fn power(&mut self) -> Option<f64> {
        let mut base = self.atom()?;
        while self.eat('%') {
            base /= 100.0;
        }
        if self.eat('^') {
            Some(base.powf(self.signed()?))
        } else {
            Some(base)
        }
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let value = self.sum()?;
            return self.eat(')').then_some(value);
        }
        if self.peek()?.is_alphabetic() || self.peek() == Some('√') {
            return self.name();
        }
        let mut number = self.eat_while(|c| c.is_ascii_digit() || c == '.');
        // `2e3` is 2000; an `e` without digits after it is Euler's number.
        let sign = usize::from(matches!(self.chars.get(self.at + 1), Some('+' | '-')));
        let exponent = self.chars.get(self.at + 1 + sign);
        if self.peek() == Some('e') && exponent.is_some_and(char::is_ascii_digit) {
            number.extend(&self.chars[self.at..=self.at + sign]);
            self.at += 1 + sign;
            number += &self.eat_while(|c| c.is_ascii_digit());
        }
        number.parse().ok()
    }

    fn name(&mut self) -> Option<f64> {
        let name = if self.eat('√') {
            "sqrt".to_string()
        } else {
            self.eat_while(char::is_alphabetic)
        };
        let function: fn(f64) -> f64 = match name.as_str() {
            "pi" | "π" => return Some(std::f64::consts::PI),
            "e" => return Some(std::f64::consts::E),
            "ln" => f64::ln,
            "log" | "lg" => f64::log10,
            "sqrt" => f64::sqrt,
            "sin" => f64::sin,
            "cos" => f64::cos,
            "tan" => f64::tan,
            "arcsin" => f64::asin,
            "arccos" => f64::acos,
            "arctan" => f64::atan,
            _ => return None,
        };
        if self.peek() != Some('(') {
            return None;
        }
        Some(function(self.atom()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn superscripts() {
        assert_eq!(evaluate("10²"), Some(100.0));
        assert_eq!(evaluate("2 · 2³"), Some(16.0));
    }

    /// Values computed with `safe_math_eval` of the previous (Python) site.
    #[test]
    #[allow(clippy::approx_constant)]
    fn same_values_as_before() {
        let cases = [
            ("3,5", 3.5),
            ("3.5", 3.5),
            (".5", 0.5),
            ("5.", 5.0),
            ("50%", 0.5),
            ("46 %", 0.46),
            ("12 680", 12680.0),
            ("1 234 567,5 + 1", 1_234_568.5),
            ("3 , 5", 3.5),
            ("44/95", 0.463_157_894_736_842_1),
            ("1 / 3", 0.333_333_333_333_333_3),
            ("2^3", 8.0),
            ("2**3", 8.0),
            ("-2^2", -4.0),
            ("(-2)^2", 4.0),
            ("2^-1", 0.5),
            ("2^3^2", 512.0),
            ("-3^2*2", -18.0),
            ("0,5^0,5", 0.707_106_781_186_547_6),
            ("1-0,95^10", 0.401_263_060_761_621_3),
            ("4^(1/2)", 2.0),
            ("3*(2+4)", 18.0),
            ("-(3-5)", 2.0),
            ("--4", 4.0),
            ("2*-3", -6.0),
            ("2--3", 5.0),
            ("8/2/2", 2.0),
            ("8-2-2", 4.0),
            ("8/2*4", 16.0),
            ("1,5+2,5*2", 6.5),
            ("50%*4", 2.0),
            ("10%+5%", 0.15),
            ("-5%", -0.05),
            ("5%%", 0.0005),
            ("π", 3.141_592_653_589_793),
            ("PI/2", 1.570_796_326_794_896_6),
            ("e^2", 7.389_056_098_930_65),
            ("2,5e3", 2500.0),
            ("1E-3", 0.001),
            ("ln(e)", 1.0),
            ("ln(2)/ln(3)", 0.630_929_753_571_457_4),
            ("log(1000)", 3.0),
            ("sin(1)^2+cos(1)^2", 1.0),
            ("tan(1)", 1.557_407_724_654_902_3),
            ("arcsin(1)", 1.570_796_326_794_896_6),
            ("arccos(0,5)", 1.047_197_551_196_597_9),
            ("arctan(1)", 0.785_398_163_397_448_3),
        ];
        for (input, expected) in cases {
            let value = evaluate(input).unwrap_or(f64::NAN);
            assert!((value - expected).abs() < 1e-9, "{input}: {value}");
        }
        for input in [
            "", "abc", "2+", "(2", "2)", "1/0", "ln(0)", "ln(-1)", "1,2,3", "2pi", "sin", "()",
            "2 1/2", "1 000 00", "3 4", "10² 5", "*3", "1..2", "2(3)", "sin 1", "e e", "%", ".",
            "3;4",
        ] {
            assert_eq!(evaluate(input), None, "{input}");
        }
    }

    #[test]
    fn typographic_signs_and_roots() {
        assert_eq!(evaluate("−2·3"), Some(-6.0));
        assert_eq!(evaluate("6:4"), Some(1.5));
        assert_eq!(evaluate("√(9)+sqrt(4)"), Some(5.0));
        assert_eq!(evaluate(&"(".repeat(100_000)), None);
    }
}
