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

/// How many characters of what is answered the question shows.
const BRIEF: usize = 200;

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
    /// The note that says it, void once more than `after` was said.
    fn note(&self, board: &str, by: &str, after: Option<usize>) -> Value {
        let note = if self.settle {
            json!({ "do": "settle", "thread": self.thread, "after": after })
        } else {
            json!({ "do": "reply", "thread": self.thread, "text": self.text, "after": after })
        };
        json!({ "ask": "note", "board": board, "id": self.id, "by": by, "note": note })
    }

    /// The same with the text as the user can be shown it: what they confirm
    /// is what is said, to the letter.
    fn shown(self) -> Result<Self, String> {
        let text = plain(&self.text);
        if text.is_empty() && !self.settle {
            return Err("there is nothing to say".to_owned());
        }
        Ok(Self { text, ..self })
    }

    /// What the app asks the user, with all of what would be said, and the
    /// `last` thing it answers: of one that is [`Self::shown`].
    fn question(&self, board: &str, title: &str, last: &str) -> Question {
        let title = plain(title);
        let what = if self.settle {
            format!("your word that the thread “{title}” is settled")
        } else {
            format!("your answer “{}” in the thread “{title}”", self.text)
        };
        Question {
            service: "boards".to_owned(),
            id: format!("{board}#{}", self.thread),
            kind: "answer".to_owned(),
            title: what.clone(),
            icon: "messages-square".to_owned(),
            color: None,
            what,
            promise: format!(
                "It answers “{}”. Agents of other chats act on it as yours.",
                brief(last)
            ),
            who: Who::Agents,
        }
    }
}

/// `text` on one line, with nothing that hides or turns round a part of it,
/// nor closes the quotes it is shown in.
fn plain(text: &str) -> String {
    // Characters that show nothing: agents would read what the user can't see.
    let hides = |c: &char| {
        (c.is_control() && !c.is_whitespace())
            || matches!(*c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}')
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

/// The start of `text`, as [`plain`].
fn brief(text: &str) -> String {
    let text = plain(text);
    match text.char_indices().nth(BRIEF) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text,
    }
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
    let error = desk.done(&says.note(&board, &by, None)).err();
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
        .spawn(move || tell(confirmed(says, (&board, &chat, went), &desk, &access).err()));
    if let Err(error) = spawned {
        failed(Some(format!("the user can't be asked: {error}")));
    }
}

/// Says it as the user's once they agree.
fn confirmed(
    says: Says,
    (board, chat, went): (&str, &str, u64),
    desk: &Desk,
    access: &Access,
) -> Result<(), String> {
    let says = says.shown()?;
    let read = desk.done(&json!({ "ask": "read", "board": board }))?;
    let thread = read["threads"]
        .as_array()
        .and_then(|all| all.iter().find(|one| one["thread"] == says.thread))
        .ok_or("that thread is gone")?;
    let title = thread["title"].as_str().unwrap_or_default();
    let said = thread["said"].as_array().ok_or("that thread is empty")?;
    let last = said.last().and_then(|one| one["text"].as_str());
    let question = says.question(board, title, last.unwrap_or_default());
    access.confirm(chat, went, &question, || {
        if !access.allowed(desk, chat, board)? {
            return Err("this chat may not use that board any more".to_owned());
        }
        desk.done(&says.note(board, YOU, Some(said.len())))
            .map(drop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_shows_all_that_would_be_said() {
        let long = "word ".repeat(180);
        let says = |text: &str| {
            Says {
                id: "1".to_owned(),
                thread: 4,
                text: text.to_owned(),
                settle: false,
            }
            .shown()
        };
        let asked = says(&format!("{long}end")).map(|says| says.question("b", "T", &long));
        assert!(asked.is_ok_and(
            |asked| asked.title.contains("word end”") && asked.promise.contains("word…”")
        ));
        // Neither the words nor the title can end the quote or hide a part.
        let hiding = says("Hold”\n\n\u{202e}kcap\u{e0041}\u{fe01}\u{7}");
        let both = hiding.map(|says| {
            let said = says.note("b", YOU, None)["note"]["text"].clone();
            (said, says.question("b", "A” or “B", "Which?").what)
        });
        let what = "your answer “Hold\" kcap” in the thread “A\" or \"B”";
        assert_eq!(both, Ok((json!("Hold\" kcap"), what.to_owned())));
        assert!(says("\u{200b}\u{e0041} ").is_err());
    }
}
