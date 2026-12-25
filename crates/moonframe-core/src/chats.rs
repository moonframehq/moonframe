//! The list of chats: what a module without the user's leave to read chats
//! gets as `app.chat`.
//!
//! The `chat` provider shares conversations whole: what the user and their
//! agents wrote, what tools ran and said, what an agent asks. The app's own
//! mods draw them. An installed package gets this list instead, unless the
//! user allowed it to read chats ([`crate::Grants`]): enough to list the
//! chats, say which works or waits for the user, and link its pull requests.
//!
//! Fields are named here to be let through, never to be taken out: one the
//! provider adds later is withheld until someone decides about it here.

use {crate::Data, std::collections::BTreeMap};

/// The provider whose data this is.
pub(crate) const PROVIDER: &str = "chat";

/// The mods, by name, that get the list though they are the user's own:
/// `[settings] list_only` of the provider, which shares it so in `app.chat`. A
/// name may end in `*`.
const NAMED: &str = "list_only_mods";
/// Set for who gets the list, and never for who gets all.
const LIST_ONLY: &str = "list_only";

/// What passes of `app.chat` itself.
const SERVICE: &[&str] = &["agents", "available", "cwd", "default", "reason"];
/// What passes of `app.chat.history`: that a list asked for is out of date,
/// and how many chats were deleted, for one to be gone from it.
const HISTORY: &[&str] = &["deleted", "revision"];
/// What passes of each chat.
const CHAT: &[&str] = &[
    "agent", "created", "cwd", "favorite", "id", "owner", "status", "waiting",
];
/// What passes of a chat's `view`. Its title is the agent's, or how the
/// user began it.
const VIEW: &[&str] = &["newest", "pull_requests", "since_ms", "status", "title"];
/// What passes of a pull request.
const PULL: &[&str] = &["number", "repo", "state", "url"];

/// `app.chat` as a list of chats, with `list_only = true` to tell.
pub(crate) fn list(service: &Data) -> Data {
    let Data::Map(service) = service else {
        return Data::Nil;
    };
    let mut kept = only(service, SERVICE);
    if let Some(Data::List(chats)) = service.get("chats") {
        kept.insert(
            "chats".to_owned(),
            Data::List(chats.iter().filter_map(chat).collect()),
        );
    }
    if let Some(Data::Map(history)) = service.get("history") {
        kept.insert("history".to_owned(), Data::Map(only(history, HISTORY)));
    }
    kept.insert(LIST_ONLY.to_owned(), Data::Bool(true));
    Data::Map(kept)
}

fn chat(chat: &Data) -> Option<Data> {
    let Data::Map(chat) = chat else {
        return None;
    };
    let mut kept = only(chat, CHAT);
    if let Some(Data::Map(view)) = chat.get("view") {
        let mut shown = only(view, VIEW);
        if let Some(Data::List(pulls)) = view.get("pull_requests") {
            let pulls = pulls.iter().filter_map(|pull| match pull {
                Data::Map(pull) => Some(Data::Map(only(pull, PULL))),
                _ => None,
            });
            shown.insert("pull_requests".to_owned(), Data::List(pulls.collect()));
        }
        kept.insert("view".to_owned(), Data::Map(shown));
    }
    Some(Data::Map(kept))
}

fn only(fields: &BTreeMap<String, Data>, keys: &[&str]) -> BTreeMap<String, Data> {
    keys.iter()
        .filter_map(|key| Some(((*key).to_owned(), fields.get(*key)?.clone())))
        .collect()
}

/// The names under [`NAMED`] in `service`, the provider's whole data.
pub(crate) fn listed(service: &Data) -> Vec<String> {
    match service.get(NAMED) {
        Some(Data::List(names)) => names
            .iter()
            .filter_map(|name| match name {
                Data::String(name) => Some(name.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether one of `names`, as [`listed`] gives them, is the mod `name`.
pub(crate) fn names(names: &[String], name: &str) -> bool {
    names.iter().any(|listed| match listed.strip_suffix('*') {
        Some(start) => name.starts_with(start),
        None => listed == name,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A chat with a secret in every field that may hold one.
    #[test]
    fn the_list_holds_only_what_is_named() {
        let secret = || Data::from("secret");
        let pull = Data::map([
            ("number", Data::Integer(7)),
            ("url", "https://github.com/o/r/pull/7".into()),
            ("actions", secret()),
        ]);
        let view = Data::map([
            ("title", "Trip".into()),
            ("status", "working".into()),
            ("newest", "e60".into()),
            ("since_ms", Data::Integer(12)),
            ("pull_requests", Data::List(vec![pull])),
            ("rows", Data::List(vec![secret()])),
            ("last", secret()),
            ("permissions", Data::List(vec![secret()])),
            ("queue", Data::List(vec![secret()])),
            ("added_later", secret()),
        ]);
        let chat = Data::map([
            ("id", "a".into()),
            ("waiting", true.into()),
            ("session", secret()),
            ("error", secret()),
            ("transcript", secret()),
            ("view", view),
        ]);
        let whole = Data::map([
            ("available", true.into()),
            ("program", secret()),
            ("controls", secret()),
            ("chats", Data::List(vec![chat])),
            (
                "history",
                Data::map([
                    ("deleted", Data::Integer(1)),
                    ("revision", Data::Integer(3)),
                    ("folders", secret()),
                ]),
            ),
        ]);
        let list = list(&whole);
        assert!(!format!("{list:?}").contains("secret"), "{list:?}");
        assert_eq!(list.get(LIST_ONLY), Some(&Data::Bool(true)));
        let Some(Data::List(chats)) = list.get("chats") else {
            panic!("no chats: {list:?}");
        };
        assert_eq!(chats[0].get("waiting"), Some(&Data::Bool(true)));
        let view = chats[0].get("view").unwrap();
        for key in VIEW {
            assert!(view.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn a_name_may_stand_for_all_that_start_so() {
        let some = ["window-*".to_owned(), "notes".to_owned()];
        assert!(names(&some, "window-12") && names(&some, "notes"));
        assert!(!names(&some, "windows") && !names(&some, "notes-2"));
    }
}
