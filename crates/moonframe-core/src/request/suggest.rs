//! `app:suggest`: text for the user to send in the chat they are in. An
//! installed package the user allowed to asks for it, and the app's shell
//! hears it on `app/suggested`, with the package's name, which the app
//! gives. The user reads it in their message box, changes it or takes it
//! out, and is the only one who sends it.

use {
    super::APP,
    crate::{Data, Error},
    std::collections::BTreeMap,
};

/// The longest a suggestion can be: what a small chat's box still shows
/// whole, so nobody sends words they did not see.
pub const MAX_SUGGESTED: usize = 500;
/// The most lines it can have, as written.
pub const MAX_SUGGESTED_LINES: usize = 8;

/// What `app:suggest` asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// The words, or why they can't be shown: kept beside `reply`, so the
    /// refusal is answered as any other.
    pub text: Result<String, String>,
    /// What comes back, with `ok`, and `error` when it was refused.
    pub reply: Option<Data>,
}

/// `{ text = "<words>", reply? = <msg> }`.
pub(super) fn suggest(msg: &Data) -> Result<Suggestion, Error> {
    let Data::Map(fields) = msg else {
        return Err(Error::new(format!(
            "`{APP}suggest`: takes {{ text = \"<words>\", reply = <msg> }}"
        )));
    };
    Ok(Suggestion {
        text: words(fields),
        reply: fields.get("reply").cloned(),
    })
}

/// The words `fields` hold, or what is wrong with them.
fn words(fields: &BTreeMap<String, Data>) -> Result<String, String> {
    if let Some(key) = fields.keys().find(|key| *key != "text" && *key != "reply") {
        return Err(format!("unknown key `{key}`; it takes text and reply"));
    }
    let Some(Data::String(text)) = fields.get("text") else {
        return Err("needs `text`, the words to suggest".into());
    };
    let text = text.trim();
    if text.is_empty() {
        return Err("`text` is empty".into());
    }
    // Refused, not cut: the user would send half of what was meant.
    if text.chars().count() > MAX_SUGGESTED || text.lines().count() > MAX_SUGGESTED_LINES {
        return Err(format!(
            "`text` can be {MAX_SUGGESTED} characters on {MAX_SUGGESTED_LINES} lines at most, \
             so the user sees all of it"
        ));
    }
    if let Some(c) = text.chars().find(|c| unseen(*c)) {
        return Err(format!(
            "`text` holds {}, which the user would not see",
            c.escape_unicode()
        ));
    }
    Ok(text.to_owned())
}

/// Whether `c` shows as nothing, or changes how what is around it shows:
/// an agent would read what the user can't.
pub(super) fn unseen(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0D}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn asked(text: &str) -> Result<String, String> {
        suggest(&Data::map([("text", text.into())])).unwrap().text
    }

    #[test]
    fn a_suggestion_is_words_the_user_can_see() {
        assert_eq!(asked("  Review\nthis ").unwrap(), "Review\nthis");
        assert!(asked(&"é".repeat(MAX_SUGGESTED)).is_ok());
        assert!(asked("Ship it 🚀, naïve or not ❤\u{FE0F}").is_ok());
        for bad in [
            String::new(),
            " \n ".to_owned(),
            "a".repeat(MAX_SUGGESTED + 1),
            "a\n".repeat(MAX_SUGGESTED_LINES) + "a",
            "delete\u{200B} it".to_owned(),
            "flip\u{202E}ped".to_owned(),
            "tag\u{E0041}".to_owned(),
            "bell\u{7}".to_owned(),
            "tab\there".to_owned(),
        ] {
            assert!(asked(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn it_takes_nothing_else() {
        for key in ["by", "send", "context", "chat"] {
            let msg = Data::map([("text", "hi".into()), (key, "x".into())]);
            assert!(suggest(&msg).unwrap().text.is_err(), "{key}");
        }
        assert!(suggest(&"hi".into()).is_err());
    }
}
