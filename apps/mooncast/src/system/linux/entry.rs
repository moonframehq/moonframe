//! Desktop entries: the files that describe an app to Linux desktops, as
//! freedesktop.org's Desktop Entry Specification has them.

use std::{collections::HashMap, fs, path::Path};

/// The keys of an app's `[Desktop Entry]`, as written.
pub(super) struct Entry(HashMap<String, String>);

impl Entry {
    /// The entry in `file`, when it is an app's.
    pub(super) fn read(file: &Path) -> Option<Self> {
        let entry = Self::parse(&fs::read_to_string(file).ok()?);
        (entry.0.get("Type").map(String::as_str) == Some("Application")).then_some(entry)
    }

    pub(super) fn parse(text: &str) -> Self {
        let keys = text
            .lines()
            .map(str::trim)
            .skip_while(|line| *line != "[Desktop Entry]")
            .skip(1)
            .take_while(|line| !line.starts_with('['))
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
            .collect();
        Self(keys)
    }

    pub(super) fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).map(|value| unescaped(value))
    }

    pub(super) fn is(&self, key: &str) -> bool {
        self.0.get(key).is_some_and(|value| value == "true")
    }

    /// `key` in the first of `languages` it has, else as it is.
    fn local(&self, key: &str, languages: &[String]) -> Option<&String> {
        languages
            .iter()
            .find_map(|language| self.0.get(&format!("{key}[{language}]")))
            .or_else(|| self.0.get(key))
    }

    pub(super) fn text(&self, key: &str, languages: &[String]) -> Option<String> {
        self.local(key, languages).map(|value| unescaped(value))
    }

    pub(super) fn list(&self, key: &str, languages: &[String]) -> Vec<String> {
        self.local(key, languages)
            .into_iter()
            .flat_map(|value| value.split(';'))
            .map(|word| unescaped(word.trim()))
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// Whether menus show it on `desktop`, `XDG_CURRENT_DESKTOP`.
    pub(super) fn shows(&self, desktop: &str) -> bool {
        let names = |key: &str| {
            self.0.get(key).map(|value| {
                value
                    .split(';')
                    .any(|name| !name.is_empty() && desktop.split(':').any(|here| here == name))
            })
        };
        let there = self.get("TryExec").is_none_or(|program| {
            if program.starts_with('/') {
                Path::new(&program).is_file()
            } else {
                crate::tools::on_path(&program).is_some()
            }
        });
        !self.is("NoDisplay")
            && !self.is("Hidden")
            && names("OnlyShowIn") != Some(false)
            && names("NotShowIn") != Some(true)
            && there
    }

    /// The words of `Exec`, to start with no files, as an app is.
    pub(super) fn command(&self, file: &Path) -> Option<Vec<String>> {
        let mut words = Vec::new();
        for word in split(&self.get("Exec")?)? {
            match word.as_str() {
                "%i" => {
                    if let Some(icon) = self.get("Icon").filter(|icon| !icon.is_empty()) {
                        words.extend(["--icon".to_owned(), icon]);
                    }
                },
                _ => words.extend(self.filled(&word, file)),
            }
        }
        (!words.is_empty()).then_some(words)
    }

    /// `word` with its field codes filled in: `None` when nothing else was in
    /// it, as `%U`, the files to open, of which there are none.
    fn filled(&self, word: &str, file: &Path) -> Option<String> {
        let (mut text, mut coded) = (String::new(), false);
        let mut letters = word.chars();
        while let Some(letter) = letters.next() {
            if letter != '%' {
                text.push(letter);
                continue;
            }
            coded = true;
            match letters.next() {
                Some('%') => text.push('%'),
                Some('c') => text.push_str(&self.get("Name").unwrap_or_default()),
                Some('k') => text.push_str(&file.to_string_lossy()),
                _ => {},
            }
        }
        (!text.is_empty() || !coded).then_some(text)
    }
}

/// `Exec` in words: `None` when a quote never ends.
fn split(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut letters = text.chars().peekable();
    loop {
        while letters.next_if(|letter| letter.is_whitespace()).is_some() {}
        if letters.peek().is_none() {
            return Some(words);
        }
        let mut word = String::new();
        while let Some(letter) = letters.next_if(|letter| !letter.is_whitespace()) {
            if letter != '"' {
                word.push(letter);
                continue;
            }
            loop {
                match letters.next()? {
                    '"' => break,
                    '\\' => word.push(letters.next()?),
                    letter => word.push(letter),
                }
            }
        }
        words.push(word);
    }
}

fn unescaped(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            text.push(letter);
            continue;
        }
        match letters.next() {
            Some('s') => text.push(' '),
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('r') => text.push('\r'),
            Some('\\') => text.push('\\'),
            Some(other) => text.extend(['\\', other]),
            None => text.push('\\'),
        }
    }
    text
}

/// What the user reads, as keys name it, best first: `fr_CA`, then `fr`.
pub(super) fn languages() -> Vec<String> {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty());
    set.map_or_else(Vec::new, |set| spelt(&set))
}

fn spelt(set: &str) -> Vec<String> {
    // `sr_RS.UTF-8@latin`: the encoding is not part of a key.
    let (place, variant) = set
        .split_once('@')
        .map_or((set, None), |(a, b)| (a, Some(b)));
    let place = place.split('.').next().unwrap_or(place);
    let language = place.split('_').next().unwrap_or(place);
    if matches!(language, "C" | "POSIX") {
        return Vec::new();
    }
    let mut all = Vec::new();
    for base in [place, language] {
        if let Some(variant) = variant {
            all.push(format!("{base}@{variant}"));
        }
        all.push(base.to_owned());
    }
    all.dedup();
    all
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn command(exec: &str) -> Option<Vec<String>> {
        let entry = Entry::parse(&format!(
            "[Desktop Entry]\nName=The App\nIcon=app\nExec={exec}\n[Desktop Action x]\nExec=no\n"
        ));
        entry.command(Path::new("/a/app.desktop"))
    }

    #[test]
    fn a_command_is_split_and_its_codes_filled() {
        assert_eq!(command("app --new %U").unwrap(), ["app", "--new"]);
        assert_eq!(command(r#""/opt/My App/run" "a \\"b\\"""#).unwrap(), [
            "/opt/My App/run",
            r#"a "b""#
        ]);
        assert_eq!(command("app %i --name=%c %% %k").unwrap(), [
            "app",
            "--icon",
            "app",
            "--name=The App",
            "%",
            "/a/app.desktop"
        ]);
        assert_eq!(command(r#"app "never ends"#), None);
        assert_eq!(command(""), None);
    }

    #[test]
    fn languages_go_from_the_closest() {
        assert_eq!(spelt("fr_CA.UTF-8"), ["fr_CA", "fr"]);
        assert_eq!(spelt("sr_RS@latin"), [
            "sr_RS@latin",
            "sr_RS",
            "sr@latin",
            "sr"
        ]);
        assert_eq!(spelt("de"), ["de"]);
        assert!(spelt("C.UTF-8").is_empty());
    }
}
