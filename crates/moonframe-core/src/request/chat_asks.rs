//! `app:start-chat`, `app:keep-chat` and `app:poke-chat`: what an installed package the user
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
    /// A chat's agent is woken with the package's words, as not the user's.
    Poke,
    /// A new chat that starts with the package's words, on the user's click.
    Start,
}

/// What `app:start-chat`, `app:keep-chat` or `app:poke-chat` asks for.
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
        let chat = chat_in(fields)?;
        let Some(Data::Bool(on)) = fields.get("on") else {
            return Err("needs `on`, true or false".into());
        };
        Ok(BTreeMap::from([
            ("chat".to_owned(), chat.into()),
            ("on".to_owned(), (*on).into()),
        ]))
    })
}

/// `{ chat = "<id>", text = "<words>", key? = "<id>", reply? = <msg> }`.
pub(super) fn poke(msg: &Data) -> Result<ChatAsk, Error> {
    read(ChatAskKind::Poke, msg, |fields| {
        let chat = chat_in(fields)?;
        let key = key_in(fields)?;
        let mut rest = fields.clone();
        rest.remove("chat");
        rest.remove("key");
        let mut out = BTreeMap::from([
            ("chat".to_owned(), chat.into()),
            ("text".to_owned(), words(&rest)?.into()),
        ]);
        if let Some(key) = key {
            out.insert("key".to_owned(), key.into());
        }
        Ok(out)
    })
}

/// The id of the chat `fields` name.
fn chat_in(fields: &BTreeMap<String, Data>) -> Result<&str, String> {
    let Some(Data::String(chat)) = fields.get("chat") else {
        return Err("needs `chat`, a chat's id".into());
    };
    if chat.is_empty() || chat.len() > MAX_CHAT || chat.chars().any(char::is_control) {
        return Err("`chat` is not a chat's id".into());
    }
    Ok(chat)
}

/// The optional caller correlation key in `fields`.
fn key_in(fields: &BTreeMap<String, Data>) -> Result<Option<&str>, String> {
    let Some(value) = fields.get("key") else {
        return Ok(None);
    };
    let Data::String(key) = value else {
        return Err("`key` is text".into());
    };
    if key.is_empty() || key.len() > MAX_CHAT || key.chars().any(char::is_control) {
        return Err("`key` is not a key".into());
    }
    Ok(Some(key))
}

fn read(
    kind: ChatAskKind,
    msg: &Data,
    fields: impl Fn(&BTreeMap<String, Data>) -> Result<BTreeMap<String, Data>, String>,
) -> Result<ChatAsk, Error> {
    let Data::Map(asked) = msg else {
        let request = match kind {
            ChatAskKind::Keep => "keep-chat`: takes { chat = \"<id>\", on = true }",
            ChatAskKind::Poke => "poke-chat`: takes { chat = \"<id>\", text = \"<words>\" }",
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
    fn a_poke_names_a_chat_and_says_what_can_be_seen() {
        let asked = |fields: Vec<(&'static str, Data)>| said(poke(&Data::map(fields)).unwrap());
        let one = asked(vec![("chat", "a".into()), ("text", " Done? ".into())]).unwrap();
        assert_eq!(one.get("text"), Some(&"Done?".into()));
        assert_eq!(one.get("chat"), Some(&"a".into()));
        assert_eq!(one.get("key"), None);
        let keyed = asked(vec![
            ("chat", "a".into()),
            ("text", "Done?".into()),
            ("key", "p1".into()),
        ])
        .unwrap();
        assert_eq!(keyed.get("key"), Some(&"p1".into()));
        for bad in ["".into(), "a\nb".into(), Data::Integer(1)] {
            assert!(
                asked(vec![
                    ("chat", "a".into()),
                    ("text", "a".into()),
                    ("key", bad)
                ])
                .is_err()
            );
        }
        assert!(asked(vec![("text", "Done?".into())]).is_err());
        assert!(asked(vec![("chat", "a".into())]).is_err());
        assert!(asked(vec![("chat", "a".into()), ("text", "a\u{200B}".into())]).is_err());
        // It can't say for itself who it is from.
        let by = ("by", "shell".into());
        assert!(asked(vec![("chat", "a".into()), ("text", "a".into()), by]).is_err());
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
