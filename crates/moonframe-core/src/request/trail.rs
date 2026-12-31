//! The way back and forward through an app's screens. `app:stop`: a mod says
//! which of its screens the user is on, with what it takes to show it again.
//! `app:go`: the mod that draws the buttons asks for another stop.
//! `app:return`: the shell gives a mod back what it said of one.

use {
    super::{APP, suggest::unseen},
    crate::{Data, Error, IconName},
    std::collections::BTreeMap,
};

/// The longest a stop's title can be, which shows on one line of a menu.
const MAX_TITLE: usize = 120;
/// The most a mod may keep in a stop: its text, and a little for each value.
const MAX_DATA: usize = 4096;

/// What a mod or the shell asks of the trail.
#[derive(Clone, Debug, PartialEq)]
pub enum Trail {
    /// The user is on this screen of the mod's.
    Stop {
        title: String,
        icon: Option<IconName>,
        /// What shows it again, as the mod wrote it: only it gets it back.
        data: Option<Data>,
    },
    /// Another stop, for the shell to show.
    Go(TrailGo),
    /// What the mod, component or instance `to` said of a stop, back to it.
    Return { to: String, data: Option<Data> },
}

/// Which stop `app:go` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailGo {
    /// The one before.
    Back,
    /// The one after.
    Forward,
    /// The one with this number.
    To(i64),
}

fn fields<'a>(
    what: &str,
    msg: &'a Data,
    known: &[&str],
) -> Result<&'a BTreeMap<String, Data>, Error> {
    let Data::Map(fields) = msg else {
        return Err(fail(
            what,
            &format!("takes a table with {}", known.join(", ")),
        ));
    };
    match fields.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(fail(
            what,
            &format!("unknown key `{key}`; it takes {}", known.join(", ")),
        )),
        None => Ok(fields),
    }
}

fn fail(what: &str, problem: &str) -> Error {
    Error::new(format!("`{APP}{what}`: {problem}"))
}

/// `{ title = "<words>", icon? = "<name>", data? = <anything> }`.
pub(super) fn stop(msg: &Data) -> Result<Trail, Error> {
    let fail = |problem: &str| fail("stop", problem);
    let fields = fields("stop", msg, &["title", "icon", "data"])?;
    let Some(Data::String(title)) = fields.get("title") else {
        return Err(fail("`title` says what the screen is called"));
    };
    let title = one_line(title);
    if title.is_empty() {
        return Err(fail("`title` is empty"));
    }
    let icon = match fields.get("icon") {
        None => None,
        Some(Data::String(name)) => {
            Some(IconName::new(name).ok_or_else(|| fail(&format!("no icon is named `{name}`")))?)
        },
        Some(_) => return Err(fail("`icon` is not an icon's name")),
    };
    let data = fields.get("data").cloned();
    if data.as_ref().is_some_and(|data| size(data) > MAX_DATA) {
        return Err(fail(&format!(
            "`data` can be {MAX_DATA} bytes at most; keep an id in it, not what the screen shows"
        )));
    }
    Ok(Trail::Stop { title, icon, data })
}

/// `title` as a menu's line shows it. It is often the user's own, of a note
/// or a mail, so what doesn't fit goes rather than the stop. Empty when
/// nothing of it shows.
fn one_line(title: &str) -> String {
    /// They join letters, as Persian and emoji need, but show nothing alone.
    const JOINERS: [char; 2] = ['\u{200C}', '\u{200D}'];
    let shown = |c: &char| c.is_whitespace() || JOINERS.contains(c) || !unseen(*c);
    let line: String = title.chars().filter(shown).collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().all(|c| c == ' ' || JOINERS.contains(&c)) {
        return String::new();
    }
    line.chars().take(MAX_TITLE).collect()
}

/// About how many bytes `data` takes.
fn size(data: &Data) -> usize {
    const EACH: usize = 8;
    EACH + match data {
        Data::String(text) => text.len(),
        Data::List(items) => items.iter().map(size).sum(),
        Data::Map(fields) => (fields.iter())
            .map(|(key, value)| key.len() + size(value))
            .sum(),
        _ => 0,
    }
}

/// `{ by = -1 }`, `{ by = 1 }` or `{ n = <a stop's number> }`.
pub(super) fn go(msg: &Data) -> Result<Trail, Error> {
    let fields = fields("go", msg, &["by", "n"])?;
    let whole = |key: &str| fields.get(key).and_then(Data::as_i64);
    match (whole("by"), whole("n")) {
        (Some(-1), None) => Ok(Trail::Go(TrailGo::Back)),
        (Some(1), None) => Ok(Trail::Go(TrailGo::Forward)),
        (None, Some(n)) => Ok(Trail::Go(TrailGo::To(n))),
        _ => Err(fail(
            "go",
            "takes { by = -1 }, { by = 1 } or { n = <a stop's number> }",
        )),
    }
}

/// `{ to = "<who sent the stop>", data? = <what it said> }`.
pub(super) fn back(msg: &Data) -> Result<Trail, Error> {
    let fields = fields("return", msg, &["to", "data"])?;
    let Some(Data::String(to)) = fields.get("to") else {
        return Err(fail("return", "`to` says who sent the stop"));
    };
    Ok(Trail::Return {
        to: to.clone(),
        data: fields.get("data").cloned(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn titled(title: &str) -> Result<Trail, Error> {
        stop(&Data::map([("title", title.into())]))
    }

    #[test]
    fn a_stop_has_a_title_the_user_can_read_and_little_data() {
        let Trail::Stop { title, .. } = titled(&"é".repeat(MAX_TITLE + 5)).unwrap() else {
            panic!("expected a stop");
        };
        assert_eq!(title.chars().count(), MAX_TITLE);
        for bad in ["", "  ", "\n", "\u{200B}", "\u{200D} \u{200D}"] {
            assert!(titled(bad).is_err(), "{bad:?}");
        }
        let with = |key: &'static str, value: Data| {
            stop(&Data::map([("title", "Groceries".into()), (key, value)]))
        };
        assert!(with("icon", "star".into()).is_ok());
        assert!(with("icon", "no-such-icon".into()).is_err());
        assert!(with("data", "a".repeat(MAX_DATA - 8).as_str().into()).is_ok());
        assert!(with("data", "a".repeat(MAX_DATA).as_str().into()).is_err());
        assert!(with("by", "another".into()).is_err());
        assert!(stop(&"Groceries".into()).is_err());
    }

    #[test]
    fn a_title_of_the_users_own_is_made_to_fit() {
        for (title, shown) in [
            ("two\nlines", "two lines"),
            (" tab\tbed ", "tab bed"),
            ("un\u{200B}seen \u{202E}back", "unseen back"),
            ("👩\u{200D}💻 work", "👩\u{200D}💻 work"),
            ("می\u{200C}خواهم", "می\u{200C}خواهم"),
        ] {
            let Trail::Stop { title, .. } = titled(title).unwrap() else {
                panic!("expected a stop");
            };
            assert_eq!(title, shown);
        }
    }

    #[test]
    fn it_goes_one_stop_or_to_a_named_one() {
        let ask = |key: &'static str, value: i64| go(&Data::map([(key, Data::Integer(value))]));
        assert_eq!(ask("by", -1).unwrap(), Trail::Go(TrailGo::Back));
        assert_eq!(ask("by", 1).unwrap(), Trail::Go(TrailGo::Forward));
        assert_eq!(ask("n", 7).unwrap(), Trail::Go(TrailGo::To(7)));
        assert!(ask("by", 2).is_err());
        assert!(
            go(&Data::map([
                ("by", Data::Integer(1)),
                ("n", Data::Integer(2))
            ]))
            .is_err()
        );
    }
}
