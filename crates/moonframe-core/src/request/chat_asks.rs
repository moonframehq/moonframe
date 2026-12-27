//! `app:start-chat` and `app:keep-chat`: what an installed package the user
//! allowed to may ask of the app's chats, beside suggesting a message
//! ([`super::suggest`]). The app's shell hears each on a topic of the app's
//! own, with the package's name, and is the one that does it.

use {
    super::{APP, suggest::words},
    crate::{Data, Error},
    std::collections::BTreeMap,
};

/// The longest name of a chat.
const MAX_CHAT: usize = 128;

/// Which of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatAskKind {
    /// Whether a chat is kept however old it is.
    Keep,
    /// A new chat that starts with the package's words, on the user's click.
    Start,
}

/// What `app:start-chat` or `app:keep-chat` asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatAsk {
    pub kind: ChatAskKind,
    /// What the shell hears, or why it can't: kept beside `reply`, so the
    /// refusal is answered as any other.
    pub fields: Result<BTreeMap<String, Data>, String>,
    /// What comes back, with `ok`, and `error` when it was refused.
    pub reply: Option<Data>,
}

/// `{ text = "<words>", reply? = <msg> }`.
pub(super) fn start(msg: &Data) -> Result<ChatAsk, Error> {
    read(ChatAskKind::Start, msg, |fields| {
        let text = words(fields)?;
        Ok(BTreeMap::from([("text".to_owned(), text.into())]))
    })
}

/// `{ chat = "<id>", on = true | false, reply? = <msg> }`.
pub(super) fn keep(msg: &Data) -> Result<ChatAsk, Error> {
    read(ChatAskKind::Keep, msg, |fields| {
        let known = ["chat", "on", "reply"];
        if let Some(key) = fields.keys().find(|key| !known.contains(&key.as_str())) {
            return Err(format!("unknown key `{key}`; it takes chat, on and reply"));
        }
        let Some(Data::String(chat)) = fields.get("chat") else {
            return Err("needs `chat`, a chat's id".into());
        };
        if chat.is_empty() || chat.len() > MAX_CHAT || chat.chars().any(char::is_control) {
            return Err("`chat` is not a chat's id".into());
        }
        let Some(Data::Bool(on)) = fields.get("on") else {
            return Err("needs `on`, true or false".into());
        };
        Ok(BTreeMap::from([
            ("chat".to_owned(), chat.as_str().into()),
            ("on".to_owned(), (*on).into()),
        ]))
    })
}

fn read(
    kind: ChatAskKind,
    msg: &Data,
    fields: impl Fn(&BTreeMap<String, Data>) -> Result<BTreeMap<String, Data>, String>,
) -> Result<ChatAsk, Error> {
    let Data::Map(asked) = msg else {
        let request = match kind {
            ChatAskKind::Keep => "keep-chat`: takes { chat = \"<id>\", on = true }",
            ChatAskKind::Start => "start-chat`: takes { text = \"<words>\" }",
        };
        return Err(Error::new(format!("`{APP}{request}, and reply = <msg>")));
    };
    Ok(ChatAsk {
        kind,
        fields: fields(asked),
        reply: asked.get("reply").cloned(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn said(ask: ChatAsk) -> Result<BTreeMap<String, Data>, String> {
        ask.fields
    }

    #[test]
    fn a_chat_starts_with_words_the_user_can_see_and_nothing_else() {
        let asked = |fields: Vec<(&'static str, Data)>| said(start(&Data::map(fields)).unwrap());
        let words = asked(vec![("text", " Look after it ".into())]).unwrap();
        assert_eq!(words.get("text"), Some(&"Look after it".into()));
        assert!(asked(vec![("text", "delete\u{200B} it".into())]).is_err());
        for key in ["agent", "cwd", "mode", "by"] {
            assert!(asked(vec![("text", "a".into()), (key, "b".into())]).is_err());
        }
        assert!(start(&"hi".into()).is_err());
    }

    #[test]
    fn a_chat_is_kept_or_not() {
        let asked =
            |chat: Data, on: Data| said(keep(&Data::map([("chat", chat), ("on", on)])).unwrap());
        assert!(asked("a".into(), true.into()).is_ok());
        assert!(asked("a".into(), false.into()).is_ok());
        for (chat, on) in [
            ("".into(), true.into()),
            ("a\nb".into(), true.into()),
            ("a".into(), "yes".into()),
            (Data::Integer(3), true.into()),
        ] {
            assert!(asked(chat, on).is_err());
        }
    }
}
