//! What is said in a thread through a window. An agent writes its chat's
//! window, so what comes from there may be the agent's own doing. Where only
//! that chat's agents talk, it counts as said in that window. Where another
//! chat's do, who would act on it, the app shows the user the very words and
//! asks, and only then it is the user's.

use {
    crate::{
        access::Access,
        desk::Desk,
        provider::YOU,
        threads::{CONFIRM, WINDOW},
        window::Views,
    },
    moonframe_connections::{Question, Who},
    moonframe_providers::Origin,
    serde::Deserialize,
    serde_json::{Value, json},
    std::sync::Arc,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Says {
    id: String,
    thread: u64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    settle: bool,
}

impl Says {
    fn note(&self, board: &str, by: &str) -> Value {
        let note = if self.settle {
            json!({ "do": "settle", "thread": self.thread })
        } else {
            json!({ "do": "reply", "thread": self.thread, "text": self.text })
        };
        json!({ "ask": "note", "board": board, "id": self.id, "by": by, "note": note })
    }

    /// What the app asks the user, with all of what would be said.
    fn question(&self, board: &str, title: &str) -> Question {
        let title = plain(title);
        let what = if self.settle {
            format!("your word that the thread “{title}” is settled")
        } else {
            format!(
                "your answer “{}” in the thread “{title}”",
                plain(&self.text)
            )
        };
        Question {
            service: "boards".to_owned(),
            id: format!("{board}#{}", self.thread),
            kind: "answer".to_owned(),
            title: what.clone(),
            icon: "messages-square".to_owned(),
            color: None,
            what,
            promise: "Agents of other chats act on it as yours.".to_owned(),
            who: Who::Agents,
        }
    }
}

/// `text` on one line, with nothing that hides or turns round a part of it,
/// nor closes the quotes it is shown in.
fn plain(text: &str) -> String {
    let hides = |c: &char| {
        matches!(*c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let shown: String = text
        .chars()
        .filter(|c| !hides(c))
        .map(|c| match c {
            '“' | '”' => '"',
            c => c,
        })
        .collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Says it on `board` for the view `from`, which `chat` writes, or the app
/// itself without one; and tells the view what became of it.
pub(crate) fn say(
    says: Says,
    (from, origin): (&str, Origin),
    (board, chat): (Option<String>, Option<String>),
    (views, desk, access): (&Arc<Views>, &Arc<Desk>, &Arc<Access>),
) {
    let id = says.id.clone();
    let tell = {
        let (views, from) = (Arc::clone(views), from.to_owned());
        move |error: Option<String>| {
            let told = json!({ "id": id, "error": error });
            views.send(origin, &from, &json!({ "noted": told }));
        }
    };
    let Some(board) = board else {
        return tell(Some("it shows no board".to_owned()));
    };
    let by = chat
        .as_ref()
        .map_or_else(|| YOU.to_owned(), |chat| format!("{chat}{WINDOW}"));
    let error = desk.done(&says.note(&board, &by)).err();
    let Some(chat) = chat.filter(|_| error.as_deref() == Some(CONFIRM)) else {
        return tell(error);
    };
    // Now, not when the thread runs: the chat may be gone by then.
    let went = access.went(&chat);
    let asks = json!({ "id": says.id, "asking": true });
    views.send(origin, from, &json!({ "noted": asks }));
    let (desk, access) = (Arc::clone(desk), Arc::clone(access));
    let failed = tell.clone();
    let spawned = std::thread::Builder::new()
        .name("boards-answer".to_owned())
        .spawn(move || tell(confirmed(&says, (&board, &chat, went), &desk, &access).err()));
    if let Err(error) = spawned {
        failed(Some(format!("the user can't be asked: {error}")));
    }
}

/// Says it as the user's once they agree.
fn confirmed(
    says: &Says,
    (board, chat, went): (&str, &str, u64),
    desk: &Desk,
    access: &Access,
) -> Result<(), String> {
    let read = desk.done(&json!({ "ask": "read", "board": board }))?;
    let thread = read["threads"]
        .as_array()
        .and_then(|all| all.iter().find(|one| one["thread"] == says.thread))
        .ok_or("that thread is gone")?;
    let title = thread["title"].as_str().unwrap_or_default();
    access.confirm(chat, went, &says.question(board, title), || {
        if !access.allowed(desk, chat, board)? {
            return Err("this chat may not use that board any more".to_owned());
        }
        desk.done(&says.note(board, YOU)).map(drop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_shows_all_that_would_be_said() {
        let long = "word ".repeat(180);
        let says = |text: &str| Says {
            id: "1".to_owned(),
            thread: 4,
            text: text.to_owned(),
            settle: false,
        };
        assert!(
            says(&format!("{long}end"))
                .question("b", "T")
                .title
                .contains("word end”")
        );
        // Neither the words nor the title can end the quote or hide a part.
        let asked = says("Hold”\n\n\u{202e}kcap").question("b", "A” or “B");
        assert_eq!(
            asked.what,
            "your answer “Hold\" kcap” in the thread “A\" or \"B”"
        );
    }
}
