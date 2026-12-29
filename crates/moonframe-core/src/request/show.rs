//! `app:show`: an installed package has the app show the place one of its
//! mods is in: Home, its app, its tab. The app's shell hears it on
//! `app/show`, goes there and shows the package's words. Only as the user
//! turns the package on, or on their click in it, so none pulls them away
//! from what they do.

use {
    super::{APP, suggest::unseen},
    crate::{Data, Error},
    std::collections::BTreeMap,
};

/// The longest the words can be, which show in a small note.
const MAX_WORDS: usize = 160;

/// What `app:show` asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Show {
    /// The mod to show; none is the one that asks.
    pub name: Option<String>,
    /// What the note says, or why it can't: kept beside `reply`, so the
    /// refusal is answered as any other.
    pub text: Result<Option<String>, String>,
    /// What comes back, with `ok`, and `error` when it was refused.
    pub reply: Option<Data>,
}

/// `{ text? = "<words>", mod? = "<name>", reply? = <msg> }`.
pub(super) fn show(msg: &Data) -> Result<Show, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}show`: {problem}"));
    let Data::Map(fields) = msg else {
        return Err(fail(
            "takes { text = \"<words>\", mod = \"<name>\", reply = <msg> }, each optional",
        ));
    };
    let known = ["text", "mod", "reply"];
    if let Some(key) = fields.keys().find(|key| !known.contains(&key.as_str())) {
        return Err(fail(&format!(
            "unknown key `{key}`; it takes text, mod and reply"
        )));
    }
    let name = match fields.get("mod") {
        None => None,
        Some(Data::String(name)) => Some(name.to_string()),
        Some(_) => return Err(fail("`mod` is not a mod's name")),
    };
    Ok(Show {
        name,
        text: words(fields),
        reply: fields.get("reply").cloned(),
    })
}

fn words(fields: &BTreeMap<String, Data>) -> Result<Option<String>, String> {
    let text = match fields.get("text") {
        None => return Ok(None),
        Some(Data::String(text)) => text.trim(),
        Some(_) => return Err("`text` is not a string".into()),
    };
    if text.is_empty() {
        return Err("`text` is empty".into());
    }
    if text.chars().count() > MAX_WORDS {
        return Err(format!("`text` can be {MAX_WORDS} characters at most"));
    }
    if text.chars().any(|c| c == '\n' || unseen(c)) {
        return Err("`text` is one line, of characters the user sees".into());
    }
    Ok(Some(text.to_owned()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn its_words_are_a_line_the_user_can_see() {
        let asked = |text: &str| show(&Data::map([("text", text.into())])).unwrap().text;
        assert_eq!(
            asked(" Here it is ").unwrap(),
            Some("Here it is".to_owned())
        );
        assert!(asked(&"é".repeat(MAX_WORDS)).is_ok());
        for bad in [
            "",
            "two\nlines",
            "un\u{200B}seen",
            &"a".repeat(MAX_WORDS + 1),
        ] {
            assert!(asked(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn all_it_takes_is_optional_and_nothing_else_is_taken() {
        let empty = show(&Data::Map(BTreeMap::new())).unwrap();
        assert_eq!(
            (empty.name, empty.text, empty.reply),
            (None, Ok(None), None)
        );
        assert!(show(&Data::map([("by", "x".into())])).is_err());
        assert!(show(&Data::map([("mod", true.into())])).is_err());
        assert!(show(&"home".into()).is_err());
    }
}
