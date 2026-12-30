//! What a mod says to the agents of the user's chats: `app:answer`, to a
//! call of a tool of its own (`agents.tools`), and `app:brief`, what the
//! agent of each new chat is told before the user's first message.

use {
    super::{APP, suggest::unseen},
    crate::{Data, Error},
    std::collections::BTreeMap,
};

/// Most bytes of an answer.
const MAX_ANSWER: usize = 32 * 1024;
/// Most characters one mod tells new chats: each pays for them.
pub const MAX_BRIEF: usize = 4000;

/// What `app:answer` says.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolAnswer {
    /// The call, as `update` was given it.
    pub call: String,
    /// What the agent reads: the tool's answer, or why there is none.
    pub told: Result<String, String>,
    /// A picture `app:page` took for the mod, which the agent sees too.
    pub picture: Option<String>,
}

impl ToolAnswer {
    /// Keep complete lines of a page snapshot, including its data warning.
    /// A partial element could give an agent a misleading name or value.
    pub fn page_text(mut text: String) -> String {
        const OMITTED: &str = "\n[Page truncated: more elements or text omitted.]";
        if text.len() <= MAX_ANSWER {
            return text;
        }
        let end = text.floor_char_boundary(MAX_ANSWER - OMITTED.len());
        text.truncate(text[..end].rfind('\n').unwrap_or(end));
        text.push_str(OMITTED);
        text
    }
}

/// `{ call = msg.call, text = "<answer>", picture = "<path>" }`, or `error`
/// alone.
pub(super) fn answer(msg: &Data) -> Result<ToolAnswer, Error> {
    let shape = || {
        Error::new(format!(
            "`{APP}answer`: takes {{ call = msg.call, text = \"<answer>\" }}, or `error` for `text`, and `picture` beside `text`"
        ))
    };
    let fields = only(msg, &["call", "text", "error", "picture"]).ok_or_else(shape)?;
    let Some(Data::String(call)) = fields.get("call") else {
        return Err(shape());
    };
    let told = match (fields.get("text"), fields.get("error")) {
        // Answered all the same, or the agent would wait for nothing.
        (Some(Data::String(text)), None) if text.len() > MAX_ANSWER => Err(format!(
            "the answer is longer than {MAX_ANSWER} bytes: ask for less"
        )),
        (Some(Data::String(text)), None) => Ok(text.clone()),
        (None, Some(Data::String(error))) => Err(error.chars().take(1000).collect()),
        _ => return Err(shape()),
    };
    let picture = match fields.get("picture") {
        None | Some(Data::Nil) => None,
        // One beside a text that was too long goes with it.
        Some(Data::String(picture)) if fields.contains_key("text") => {
            told.is_ok().then(|| picture.clone())
        },
        Some(_) => return Err(shape()),
    };
    Ok(ToolAnswer {
        call: call.clone(),
        told,
        picture,
    })
}

/// What `app:brief` tells the agent of each new chat.
#[derive(Clone, Debug, PartialEq)]
pub struct Brief {
    /// Instructions appended before the user's first prompt.
    pub text: String,
    /// Only for chats that write a window beside them (never worktree or quiet chats).
    pub window: bool,
}

/// `{ text = "<words>", window? = true }`; `{}` takes them back.
pub(super) fn brief(msg: &Data) -> Result<Option<Brief>, Error> {
    let fail = |problem: String| Error::new(format!("`{APP}brief`: {problem}"));
    let fields = only(msg, &["text", "window"])
        .ok_or_else(|| fail("takes { text = \"<words>\", window? = true }".to_owned()))?;
    let window = match fields.get("window") {
        None | Some(Data::Nil) => false,
        Some(Data::Bool(window)) => *window,
        Some(_) => return Err(fail("`window` is not a boolean".to_owned())),
    };
    let text = match fields.get("text") {
        None | Some(Data::Nil) => return Ok(None),
        Some(Data::String(text)) => text.trim(),
        Some(_) => return Err(fail("`text` is not a string".to_owned())),
    };
    if text.chars().count() > MAX_BRIEF {
        return Err(fail(format!(
            "`text` can be {MAX_BRIEF} characters at most"
        )));
    }
    if let Some(c) = text.chars().find(|c| *c != '\t' && unseen(*c)) {
        return Err(fail(format!(
            "`text` holds {}, which nobody would see",
            c.escape_unicode()
        )));
    }
    Ok((!text.is_empty()).then(|| Brief {
        text: text.to_owned(),
        window,
    }))
}

/// The fields of `msg`, if it has no other than `keys`.
fn only(msg: &Data, keys: &[&str]) -> Option<BTreeMap<String, Data>> {
    match msg {
        Data::Map(fields) => fields
            .keys()
            .all(|key| keys.contains(&key.as_str()))
            .then(|| fields.clone()),
        // `{}` in Luau.
        Data::List(list) if list.is_empty() => Some(BTreeMap::new()),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_dense_page_fits_in_a_tool_answer() {
        let exact = "x".repeat(MAX_ANSWER);
        assert_eq!(ToolAnswer::page_text(exact.clone()), exact);
        let text = ToolAnswer::page_text(format!("Page data\n{}", "[s1e2] 表示\n".repeat(5000)));
        assert!(text.starts_with("Page data\n"));
        assert!(text.ends_with("表示\n[Page truncated: more elements or text omitted.]"));
        let msg = Data::map([("call", "c1".into()), ("text", text.clone().into())]);
        assert_eq!(answer(&msg).unwrap().told, Ok(text));
    }

    #[test]
    fn an_answer_is_text_or_an_error() {
        let read =
            |key: &str, text: &str| answer(&Data::map([("call", "c1".into()), (key, text.into())]));
        assert_eq!(read("text", "Tea.").unwrap().told, Ok("Tea.".to_owned()));
        assert_eq!(
            read("error", "None.").unwrap().told,
            Err("None.".to_owned())
        );
        assert!(
            read("text", &"a".repeat(MAX_ANSWER + 1))
                .unwrap()
                .told
                .is_err()
        );
        assert!(read("say", "x").is_err());
        let seen = |key: &str| {
            answer(&Data::map([
                ("call", "c1".into()),
                (key, "x".into()),
                ("picture", "/p.png".into()),
            ]))
        };
        assert_eq!(seen("text").unwrap().picture.as_deref(), Some("/p.png"));
        assert!(seen("error").is_err());
        let long = answer(&Data::map([
            ("call", "c1".into()),
            ("text", "a".repeat(MAX_ANSWER + 1).into()),
            ("picture", "/p.png".into()),
        ]))
        .unwrap();
        assert!(long.told.is_err() && long.picture.is_none());
        assert!(answer(&Data::map([("text", "x".into())])).is_err());
    }

    #[test]
    fn a_brief_is_short_and_can_be_seen() {
        let read = |text: &str| brief(&Data::map([("text", text.into())]));
        assert_eq!(
            read(" Likes tea.\n").unwrap(),
            Some(Brief {
                text: "Likes tea.".to_owned(),
                window: false,
            })
        );
        assert_eq!(
            brief(&Data::map([
                ("text", "Use map.".into()),
                ("window", true.into())
            ]))
            .unwrap(),
            Some(Brief {
                text: "Use map.".to_owned(),
                window: true,
            })
        );
        assert!(brief(&Data::map([("text", "x".into()), ("window", "yes".into())])).is_err());
        assert_eq!(read("  ").unwrap(), None);
        assert_eq!(brief(&Data::Map(BTreeMap::new())).unwrap(), None);
        assert!(read(&"a".repeat(MAX_BRIEF + 1)).is_err());
        assert!(read("send\u{200B} it").is_err());
        assert!(brief(&"hi".into()).is_err());
    }
}
