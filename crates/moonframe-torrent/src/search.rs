//! Conditions in the search box, parsed once per list build and matched
//! against every torrent in the provider (the list is filtered there, over
//! the whole library, so the table stays virtual).
//!
//! `size:>1gb`, `ratio:<1`, `added:<7d`, `seeding:>72h`, `tag:linux`,
//! `cat:tv`, `tracker:host`, `private:yes`, `state:stalled`, a `"quoted
//! phrase"`, `-word` (any term, conditions too, is negated by a leading
//! `-`) and an info hash (40 or 64 hex digits). A word is looked for in the
//! name, case aside. A key Riptide does not know, or a value it cannot
//! read, is a word like any other: nothing typed fails.
//!
//! Without an operator a size, ratio or seeding time is a minimum and an
//! added age a maximum: `size:1gb` is at least 1 GiB, `added:7d` within the
//! week. Sizes count in 1024s (`kb`, `mb`, `gb`, `tb`); times take `s`,
//! `m`, `h`, `d`, `w`, `mo` and `y`, days for `added` and hours for
//! `seeding` when bare.

use {
    crate::{
        format,
        model::{Status, Torrent},
        sync::Maindata,
    },
    std::{cmp::Ordering, collections::HashMap},
};

/// What a key asks of a number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmp {
    Less,
    AtMost,
    More,
    AtLeast,
    Equal,
}

impl Cmp {
    fn holds(self, order: Ordering) -> bool {
        match self {
            Self::Less => order == Ordering::Less,
            Self::AtMost => order != Ordering::Greater,
            Self::More => order == Ordering::Greater,
            Self::AtLeast => order != Ordering::Less,
            Self::Equal => order == Ordering::Equal,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Test {
    /// Lowercase, looked for in the name.
    Word(String),
    Hash(String),
    Size(Cmp, i64),
    Ratio(Cmp, f64),
    /// How long ago it was added, in seconds.
    Added(Cmp, i64),
    Seeding(Cmp, i64),
    Tag(String),
    Category(String),
    Tracker(String),
    Private(bool),
    Status(Status),
    /// Lowercase, looked for in the label its row shows.
    Label(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Term {
    negated: bool,
    test: Test,
}

/// A parsed search, ready to match torrents.
pub(crate) struct Search {
    terms: Vec<Term>,
    now: i64,
    /// Each torrent's tracker hosts, lowercase: built only when a term
    /// asks for a tracker.
    hosts: HashMap<String, Vec<String>>,
}

impl Search {
    pub(crate) fn new(query: &str, data: &Maindata, now: i64) -> Self {
        let terms = parse(query);
        let mut hosts: HashMap<String, Vec<String>> = HashMap::new();
        if terms.iter().any(|t| matches!(t.test, Test::Tracker(_))) {
            for (url, hashes) in &data.trackers {
                let host = format::tracker_name(url).to_lowercase();
                for hash in hashes {
                    hosts.entry(hash.clone()).or_default().push(host.clone());
                }
            }
        }
        Self { terms, now, hosts }
    }

    /// Whether the search has nothing to test.
    pub(crate) fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub(crate) fn matches(&self, torrent: &Torrent) -> bool {
        self.terms
            .iter()
            .all(|term| self.test(&term.test, torrent) != term.negated)
    }

    fn test(&self, test: &Test, t: &Torrent) -> bool {
        match test {
            Test::Word(word) => contains(&t.name, word),
            Test::Hash(hash) => {
                t.hash.eq_ignore_ascii_case(hash)
                    || t.hash_v1.eq_ignore_ascii_case(hash)
                    || t.hash_v2.eq_ignore_ascii_case(hash)
            },
            Test::Size(cmp, bytes) => cmp.holds(t.size.cmp(bytes)),
            Test::Ratio(cmp, ratio) => cmp.holds(t.ratio.total_cmp(ratio)),
            Test::Added(cmp, age) => {
                let since = if t.added > 0 {
                    self.now - t.added
                } else {
                    i64::MAX
                };
                cmp.holds(since.cmp(age))
            },
            Test::Seeding(cmp, seconds) => cmp.holds(t.seeding_time.cmp(seconds)),
            Test::Tag(tag) => t.tags.iter().any(|own| own.eq_ignore_ascii_case(tag)),
            Test::Category(category) => t.category.eq_ignore_ascii_case(category),
            Test::Tracker(host) => {
                contains(&format::tracker_name(&t.tracker), host)
                    || self
                        .hosts
                        .get(&t.hash)
                        .is_some_and(|hosts| hosts.iter().any(|h| h.contains(host.as_str())))
            },
            Test::Private(private) => (t.private == Some(true)) == *private,
            Test::Status(status) => t.in_status(*status),
            Test::Label(label) => contains(t.look().0, label),
        }
    }
}

/// A status filter's id, one of its aliases, or a word of the row's label.
fn state(word: String) -> Test {
    let id = match word.as_str() {
        "paused" => "stopped",
        "error" | "errors" => "errored",
        "complete" | "done" => "completed",
        "uploading" => "seeding",
        other => other,
    };
    Status::parse(id).map_or(Test::Label(word), Test::Status)
}

/// `needle` (lowercase) somewhere in `hay`, case aside, without allocating
/// for ASCII names.
fn contains(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if hay.is_ascii() && needle.is_ascii() {
        let (hay, needle) = (hay.as_bytes(), needle.as_bytes());
        return hay.len() >= needle.len()
            && hay
                .windows(needle.len())
                .any(|window| window.eq_ignore_ascii_case(needle));
    }
    hay.to_lowercase().contains(needle)
}

/// Split on spaces, keeping a quoted phrase whole (`"a b"`, `-"a b"`,
/// `key:"a b"`); an unclosed quote runs to the end.
fn tokens(query: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    for c in query.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                was_quoted = true;
            },
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push((std::mem::take(&mut current), was_quoted));
                }
                was_quoted = false;
            },
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push((current, was_quoted));
    }
    out
}

fn parse(query: &str) -> Vec<Term> {
    tokens(query)
        .into_iter()
        .map(|(token, quoted)| {
            let (negated, body) = match token.strip_prefix('-') {
                Some(rest) if !rest.is_empty() => (true, rest),
                _ => (false, token.as_str()),
            };
            let test = condition(body, quoted).unwrap_or_else(|| Test::Word(body.to_lowercase()));
            Term { negated, test }
        })
        .collect()
}

/// A `key:value` condition, or an info hash; None leaves it a word.
fn condition(body: &str, quoted: bool) -> Option<Test> {
    let Some((key, value)) = body.split_once(':') else {
        let hex = body.chars().all(|c| c.is_ascii_hexdigit());
        return (!quoted && hex && matches!(body.len(), 40 | 64))
            .then(|| Test::Hash(body.to_ascii_lowercase()));
    };
    if value.is_empty() {
        return None;
    }
    let value_lower = value.to_lowercase();
    match key.to_ascii_lowercase().as_str() {
        "size" => {
            let (cmp, rest) = operator(value, Cmp::AtLeast);
            Some(Test::Size(cmp, bytes(rest)?))
        },
        "ratio" => {
            let (cmp, rest) = operator(value, Cmp::AtLeast);
            Some(Test::Ratio(cmp, rest.trim().parse().ok()?))
        },
        "added" => {
            let (cmp, rest) = operator(value, Cmp::AtMost);
            Some(Test::Added(cmp, seconds(rest, 86_400)?))
        },
        "seeding" | "seeded" => {
            let (cmp, rest) = operator(value, Cmp::AtLeast);
            Some(Test::Seeding(cmp, seconds(rest, 3_600)?))
        },
        "tag" => Some(Test::Tag(value_lower)),
        "cat" | "category" => Some(Test::Category(value_lower)),
        "tracker" => Some(Test::Tracker(value_lower)),
        "private" => match value_lower.as_str() {
            "yes" | "true" | "1" | "y" => Some(Test::Private(true)),
            "no" | "false" | "0" | "n" => Some(Test::Private(false)),
            _ => None,
        },
        "state" | "status" | "is" => Some(state(value_lower)),
        _ => None,
    }
}

fn operator(value: &str, bare: Cmp) -> (Cmp, &str) {
    for (prefix, cmp) in [
        ("<=", Cmp::AtMost),
        (">=", Cmp::AtLeast),
        ("<", Cmp::Less),
        (">", Cmp::More),
        ("=", Cmp::Equal),
    ] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return (cmp, rest);
        }
    }
    (bare, value)
}

/// A number and its unit suffix, lowercase.
fn split_unit(text: &str) -> Option<(f64, String)> {
    let text = text.trim();
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let number: f64 = text[..end].parse().ok()?;
    (number.is_finite() && number >= 0.0).then(|| (number, text[end..].trim().to_ascii_lowercase()))
}

#[allow(clippy::cast_possible_truncation)]
fn bytes(text: &str) -> Option<i64> {
    let (number, unit) = split_unit(text)?;
    let power = match unit.trim_end_matches("ib").trim_end_matches('b') {
        "" => 0,
        "k" => 1,
        "m" => 2,
        "g" => 3,
        "t" => 4,
        _ => return None,
    };
    Some((number * 1024f64.powi(power)) as i64)
}

#[allow(clippy::cast_possible_truncation)]
fn seconds(text: &str, bare: i64) -> Option<i64> {
    let (number, unit) = split_unit(text)?;
    let scale = match unit.as_str() {
        "" => bare,
        "s" | "sec" | "secs" => 1,
        "m" | "min" | "mins" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600,
        "d" | "day" | "days" => 86_400,
        "w" | "week" | "weeks" => 604_800,
        "mo" | "month" | "months" => 2_592_000,
        "y" | "year" | "years" => 31_536_000,
        _ => return None,
    };
    #[allow(clippy::cast_precision_loss)]
    Some((number * scale as f64) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent() -> Torrent {
        Torrent {
            hash: "a".repeat(40),
            name: "Debian 12.5 netinst.iso".to_owned(),
            size: 2 * 1024 * 1024 * 1024,
            ratio: 0.5,
            added: 1_000_000 - 3 * 86_400,
            seeding_time: 80 * 3_600,
            tags: vec!["Linux".to_owned()],
            category: "iso".to_owned(),
            tracker: "https://tracker.debian.org/announce".to_owned(),
            private: Some(false),
            state: "stalledUP".to_owned(),
            progress: 1.0,
            ..Torrent::default()
        }
    }

    fn hit(query: &str) -> bool {
        Search::new(query, &Maindata::default(), 1_000_000).matches(&torrent())
    }

    #[test]
    fn conditions_match_what_they_name() {
        for query in [
            "",
            "debian",
            "DEBIAN netinst",
            "\"12.5 netinst\"",
            "-ubuntu",
            "size:>1gb",
            "size:<3GiB",
            "size:2g",
            "ratio:<1",
            "added:<7d",
            "added:>2",
            "seeding:>72h",
            "seeding:3d",
            "tag:linux",
            "cat:ISO",
            "tracker:debian",
            "private:no",
            "state:stalled",
            "state:seeding",
            "-state:stopped",
            &"a".repeat(40),
        ] {
            assert!(hit(query), "{query}");
        }
        for query in [
            "ubuntu",
            "-debian",
            "\"netinst 12.5\"",
            "size:>3gb",
            "ratio:>=1",
            "added:<1d",
            "seeding:<1d",
            "tag:movies",
            "cat:tv",
            "tracker:example",
            "private:yes",
            "state:stopped",
            &"b".repeat(64),
        ] {
            assert!(!hit(query), "{query}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_a_word() {
        assert_eq!(parse("size:huge")[0].test, Test::Word("size:huge".into()));
        assert_eq!(parse("foo:bar")[0].test, Test::Word("foo:bar".into()));
        assert_eq!(parse("tag:")[0].test, Test::Word("tag:".into()));
        assert_eq!(parse("-")[0].test, Test::Word("-".into()));
        assert!(!hit("foo:bar"));
        assert_eq!(parse("\"unclosed phrase").len(), 1);
    }
}
