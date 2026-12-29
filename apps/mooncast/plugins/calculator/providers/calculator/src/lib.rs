//! Sums typed in the launcher: `+ - * / ^ %`, brackets and decimals.
//! `{ sum = "2*(3+4)" }` publishes `{ sum, answer? }`, with no answer for
//! what is not a sum.

use {
    moonframe_provider::Provider,
    serde_json::{Value, json},
};

/// Longer text is not read.
const LONGEST: usize = 200;
/// Brackets and signs inside each other.
const DEEPEST: usize = 40;

pub struct Calculator;

impl Provider for Calculator {
    fn start(_: Value) -> Result<Self, String> {
        Ok(Self)
    }

    fn tick(&mut self) -> Option<Value> {
        None
    }

    fn receive(&mut self, message: Value) -> Option<Value> {
        let sum = message["sum"].as_str()?;
        Some(json!({ "sum": sum, "answer": answer(sum) }))
    }
}

/// What `sum` comes to; `None` for a lone number, which needs no answer, and
/// for anything else.
pub fn answer(sum: &str) -> Option<String> {
    if sum.len() > LONGEST || sum.trim().parse::<f64>().is_ok() {
        return None;
    }
    let mut reader = Reader {
        left: sum.chars().filter(|c| !c.is_whitespace()).collect(),
        at: 0,
        deep: 0,
    };
    let value = reader.sum()?;
    (reader.at == reader.left.len() && value.is_finite()).then(|| written(value))
}

/// Twelve significant digits, so 0.1 + 0.2 reads 0.3.
fn written(value: f64) -> String {
    let rounded: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    // Never "-0".
    format!("{}", rounded + 0.0)
}

struct Reader {
    left: Vec<char>,
    at: usize,
    deep: usize,
}

impl Reader {
    fn next_is(&mut self, any: &[char]) -> Option<char> {
        let found = *self.left.get(self.at).filter(|c| any.contains(c))?;
        self.at += 1;
        Some(found)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        while let Some(sign) = self.next_is(&['+', '-', '−']) {
            let next = self.product()?;
            value = if sign == '+' {
                value + next
            } else {
                value - next
            };
        }
        Some(value)
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.signed()?;
        while let Some(sign) = self.next_is(&['*', '×', '/', '÷']) {
            let next = self.signed()?;
            value = if matches!(sign, '*' | '×') {
                value * next
            } else {
                value / next
            };
        }
        Some(value)
    }

    /// A sign binds looser than a power: -2^2 is -4.
    fn signed(&mut self) -> Option<f64> {
        self.deep += 1;
        if self.deep > DEEPEST {
            return None;
        }
        let value = if self.next_is(&['-', '−']).is_some() {
            -self.signed()?
        } else {
            self.power()?
        };
        self.deep -= 1;
        Some(value)
    }

    fn power(&mut self) -> Option<f64> {
        let mut value = self.number()?;
        if self.next_is(&['%']).is_some() {
            value /= 100.0;
        }
        if self.next_is(&['^']).is_some() {
            value = value.powf(self.signed()?);
        }
        Some(value)
    }

    fn number(&mut self) -> Option<f64> {
        if self.next_is(&['(']).is_some() {
            let value = self.sum()?;
            self.next_is(&[')'])?;
            return Some(value);
        }
        let digits: String = self.left[self.at..]
            .iter()
            .take_while(|c| c.is_ascii_digit() || **c == '.')
            .collect();
        self.at += digits.len();
        digits.parse().ok()
    }
}

moonframe_provider::export!(Calculator);

#[cfg(test)]
mod tests {
    use super::answer;

    #[test]
    fn sums_come_out() {
        for (sum, expected) in [
            ("2+2", "4"),
            ("2 + 3 * 4", "14"),
            ("(2+3)*4", "20"),
            ("0.1+0.2", "0.3"),
            ("-2^2", "-4"),
            ("2^3^2", "512"),
            ("200*15%", "30"),
            ("7/2", "3.5"),
            ("0*-1", "0"),
        ] {
            assert_eq!(answer(sum).as_deref(), Some(expected), "{sum}");
        }
    }

    #[test]
    fn what_is_no_sum_has_no_answer() {
        let deep = "(".repeat(190);
        for sum in [
            "",
            "42",
            "safari",
            "2+",
            "1/0",
            "2 apples",
            "(2",
            deep.as_str(),
        ] {
            assert_eq!(answer(sum), None, "{sum}");
        }
    }
}
