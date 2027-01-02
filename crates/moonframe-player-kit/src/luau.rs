//! Luau as tokens, without running any: enough to find literal imports and
//! tables. The rules match `scripts/sealed_luau.py`, which plans the builds.

/// One token and the line it starts on, from 1.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: Kind,
    pub line: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Kind {
    Name(String),
    /// A plain string's value, its escapes read.
    Text(String),
    /// An interpolated string starts; its expressions follow as tokens.
    Template,
    /// An operator, a bracket or a number.
    Symbol(String),
}

impl Token {
    pub fn is(&self, symbol: &str) -> bool {
        matches!(&self.kind, Kind::Symbol(found) if found == symbol)
    }

    pub fn name(&self) -> Option<&str> {
        match &self.kind {
            Kind::Name(name) => Some(name),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// A string or comment that never ends, from this line.
#[derive(Debug, Eq, PartialEq, thiserror::Error)]
#[error("a string or comment that starts on line {0} never ends")]
pub struct Unclosed(pub usize);

/// Longest first.
const OPERATORS: &[&str] = &["...", "..", "::", "==", "~=", "<=", ">=", "->"];

pub fn tokens(source: &str) -> Result<Vec<Token>, Unclosed> {
    let mut lexer = Lexer {
        rest: source,
        line: 1,
        found: Vec::new(),
        open: Vec::new(),
    };
    while let Some(next) = lexer.rest.chars().next() {
        lexer.step(next)?;
    }
    match lexer.open.last() {
        Some((_, line)) => Err(Unclosed(*line)),
        None => Ok(lexer.found),
    }
}

struct Lexer<'a> {
    rest: &'a str,
    line: usize,
    found: Vec<Token>,
    /// The interpolations being read: the braces open in each, and its line.
    open: Vec<(usize, usize)>,
}

impl<'a> Lexer<'a> {
    fn step(&mut self, next: char) -> Result<(), Unclosed> {
        if next.is_whitespace() {
            self.take(next.len_utf8());
            return Ok(());
        }
        if self.rest.starts_with("--") {
            self.take(2);
            if self.long()?.is_none() {
                let end = self.rest.find('\n').unwrap_or(self.rest.len());
                self.take(end);
            }
            return Ok(());
        }
        let line = self.line;
        let kind = match next {
            '"' | '\'' => Kind::Text(self.quoted(next)?),
            '`' => {
                self.take(1);
                self.push(Kind::Template, line);
                return self.literal(line);
            },
            '[' => match self.long()? {
                Some(text) => Kind::Text(text.to_owned()),
                None => Kind::Symbol(self.take(1).to_owned()),
            },
            '{' | '}' => {
                self.take(1);
                if let Some((braces, from)) = self.open.last_mut() {
                    match (next, &braces) {
                        ('{', _) => *braces += 1,
                        ('}', 0) => {
                            let from = *from;
                            self.open.pop();
                            return self.literal(from);
                        },
                        _ => *braces -= 1,
                    }
                }
                Kind::Symbol(next.to_string())
            },
            'a'..='z' | 'A'..='Z' | '_' => Kind::Name(self.word().to_owned()),
            '0'..='9' => Kind::Symbol(self.word().to_owned()),
            _ => {
                let operator = OPERATORS
                    .iter()
                    .find(|operator| self.rest.starts_with(**operator));
                let size = operator.map_or(next.len_utf8(), |operator| operator.len());
                Kind::Symbol(self.take(size).to_owned())
            },
        };
        self.push(kind, line);
        Ok(())
    }

    fn push(&mut self, kind: Kind, line: usize) {
        self.found.push(Token { kind, line });
    }

    /// The next `size` bytes, which are whole characters.
    fn take(&mut self, size: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(size);
        self.line += taken.matches('\n').count();
        self.rest = rest;
        taken
    }

    fn word(&mut self) -> &'a str {
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(self.rest.len());
        self.take(end)
    }

    /// `[[…]]` or `[==[…]==]`, if one starts here.
    fn long(&mut self) -> Result<Option<&'a str>, Unclosed> {
        let Some(after) = self.rest.strip_prefix('[') else {
            return Ok(None);
        };
        let level = after.len() - after.trim_start_matches('=').len();
        if !after[level..].starts_with('[') {
            return Ok(None);
        }
        let line = self.line;
        let end = format!("]{}]", "=".repeat(level));
        self.take(level + 2);
        let size = self.rest.find(&end).ok_or(Unclosed(line))?;
        let text = self.take(size);
        self.take(end.len());
        Ok(Some(text.strip_prefix('\n').unwrap_or(text)))
    }

    fn quoted(&mut self, quote: char) -> Result<String, Unclosed> {
        let line = self.line;
        self.take(1);
        let mut text = String::new();
        loop {
            let next = self.rest.chars().next().ok_or(Unclosed(line))?;
            self.take(next.len_utf8());
            match next {
                '\\' => self.escape(&mut text).ok_or(Unclosed(line))?,
                _ if next == quote => return Ok(text),
                _ => text.push(next),
            }
        }
    }

    /// What follows a backslash; `None` at the end of the source.
    fn escape(&mut self, text: &mut String) -> Option<()> {
        let next = self.rest.chars().next()?;
        let radix = |digits: &str, radix| {
            u32::from_str_radix(digits, radix)
                .ok()
                .and_then(char::from_u32)
                .unwrap_or(char::REPLACEMENT_CHARACTER)
        };
        if next.is_ascii_digit() {
            let more = self.rest.bytes().take(3).take_while(u8::is_ascii_digit);
            let size = more.count();
            text.push(radix(self.take(size), 10));
            return Some(());
        }
        self.take(next.len_utf8());
        match next {
            'n' => text.push('\n'),
            'r' => text.push('\r'),
            't' => text.push('\t'),
            'x' if self.rest.get(..2).is_some() => text.push(radix(self.take(2), 16)),
            'u' if self.rest.starts_with('{') => {
                let end = self.rest.find('}')?;
                let digits = self.take(end + 1);
                text.push(radix(&digits[1..end], 16));
            },
            'z' => {
                let size = self.rest.len() - self.rest.trim_start().len();
                self.take(size);
            },
            _ => text.push(next),
        }
        Some(())
    }

    /// An interpolated string's own words, up to its end or an expression.
    fn literal(&mut self, from: usize) -> Result<(), Unclosed> {
        loop {
            let next = self.rest.chars().next().ok_or(Unclosed(from))?;
            self.take(next.len_utf8());
            match next {
                '`' => return Ok(()),
                '{' => {
                    self.open.push((0, from));
                    return Ok(());
                },
                '\\' => {
                    let escaped = self.rest.chars().next().ok_or(Unclosed(from))?;
                    self.take(escaped.len_utf8());
                },
                _ => {},
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        let all = tokens(source).unwrap();
        all.iter()
            .filter_map(Token::text)
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn comments_and_templates_hide_nothing_else() {
        let source = "--[==[ use \"no\" ]==] -- use 'no'\nlocal a = `use \"no\" {use \"yes\" {x = {1}}} \\{`\nuse[[too]]";
        assert_eq!(texts(source), ["yes", "too"]);
        let all = tokens(source).unwrap();
        assert_eq!(all.first().unwrap().line, 2);
        assert_eq!(all.last().unwrap().line, 3);
    }

    #[test]
    fn escapes_are_read_as_luau_reads_them() {
        assert_eq!(
            texts(
                r#""\097\x62\u{63}\"\z
              d\'é""#
            ),
            ["abc\"d'é"]
        );
    }

    #[test]
    fn what_never_ends_says_where_it_starts() {
        for source in [
            "\n\"a",
            "\n--[[ a",
            "\n`a",
            "\n`a{b",
            "\n`a{b}",
            "\n'\\",
            "\n\"\\u{6",
        ] {
            assert_eq!(tokens(source), Err(Unclosed(2)), "{source:?}");
        }
    }

    #[test]
    fn odd_bytes_never_panic() {
        for source in [
            "\"\\xé\"",
            "[=",
            "[==x",
            "\\",
            "}",
            "{`{}`}",
            "1..2",
            "a::any",
            "\"\\x4",
        ] {
            let _ = tokens(source);
        }
    }
}
