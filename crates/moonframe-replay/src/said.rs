//! What was said in chats is not written down again. In the chats' data
//! (`app.chat`) each message's text is replaced by how much of it showed and,
//! once it is whole, a mark to find it by in the app's own history of chats.
//! A chat deleted there is gone from the replay too.

use {
    serde_json::{Value, json},
    std::collections::HashMap,
};

/// Shown for a message that is nowhere now.
const GONE: &str = "This message is no longer in your chats.";
/// The field a message's text is replaced with.
const SAID: &str = "said";

/// What finds a message's text again: all of it once it is whole, else how it
/// begins. What a window shows may leave out the end, as for a long one or one
/// with files, and an answer may never have been seen whole.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub whole: Option<String>,
    /// How many characters, and their mark.
    pub start: Option<(usize, String)>,
}

/// As many characters as tell the messages of a chat apart.
const START: usize = 40;

/// The mark of the first `count` characters of `text`, if it has them.
pub fn mark_start(text: &str, count: usize) -> Option<String> {
    let mut ends = text.char_indices().map(|(at, _)| at).chain([text.len()]);
    ends.nth(count).map(|end| mark(&text[..end]))
}

/// FNV-1a: only to find a text again among those of one chat.
pub fn mark(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Every message in the chats' data: its chat, and its row.
fn messages(chats: &mut Value, mut f: impl FnMut(&str, &str, &mut serde_json::Map<String, Value>)) {
    let Some(chats) = chats.get_mut("chats").and_then(Value::as_array_mut) else {
        return;
    };
    for chat in chats {
        let Some(id) = chat.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let rows = chat
            .pointer_mut("/view/rows")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten();
        for row in rows.filter_map(Value::as_object_mut) {
            let kind = row.get("type").and_then(Value::as_str);
            if !matches!(kind, Some("user" | "answer")) {
                continue;
            }
            if let Some(key) = row.get("key").and_then(Value::as_str).map(str::to_owned) {
                f(&id, &key, row);
            }
        }
    }
}

/// How the lines a list of chats shows are cut from messages, so that the log
/// need not hold them.
#[derive(Clone, Copy)]
pub struct Cut {
    /// `view.last`, of the last message: whether the user's, and its text.
    pub last: fn(bool, &str) -> Option<String>,
    /// `view.reply`, of the last answer.
    pub reply: fn(&str) -> Option<String>,
}

/// Stands in the log for a line cut from the messages.
const CUT: &str = "cut";

/// `view.last` and `view.reply` of a chat, as its messages have them.
fn lines(chat: &Value, cut: Cut) -> [(&'static str, Option<String>); 2] {
    let rows = chat.pointer("/view/rows").and_then(Value::as_array);
    let said = |row: &Value| {
        let user = match row.get("type")?.as_str()? {
            "user" => true,
            "answer" => false,
            _ => return None,
        };
        Some((user, row.get("text")?.as_str()?.to_owned()))
    };
    let mut said = rows.into_iter().flatten().rev().filter_map(said).peekable();
    let last = said.peek().and_then(|(user, text)| (cut.last)(*user, text));
    let reply = said
        .find(|(user, text)| !user && !text.trim().is_empty())
        .and_then(|(_, text)| (cut.reply)(&text));
    [("last", last), ("reply", reply)]
}

fn each_chat(chats: &mut Value) -> impl Iterator<Item = &mut Value> {
    chats
        .get_mut("chats")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
}

/// Takes the messages' text out of the chats' data.
pub fn take_out(chats: &mut Value, cut: Cut) {
    for chat in each_chat(chats) {
        for (field, line) in lines(chat, cut) {
            // Only one that comes out the same again.
            if let (Some(line), Some(Value::String(held))) =
                (line, chat.pointer_mut(&format!("/view/{field}")))
                && *held == line
            {
                chat["view"][field] = json!({ CUT: true });
            }
        }
    }
    messages(chats, |_, _, row| {
        let Some(Value::String(text)) = row.get("text") else {
            return;
        };
        let shown = text.chars().count();
        let whole = row.get("streaming") != Some(&Value::Bool(true));
        let mut said = json!({ SAID: shown });
        if whole {
            said["mark"] = mark(text).into();
        }
        let start = shown.min(START);
        if let Some(mark) = mark_start(text, start).filter(|_| start > 0) {
            said["start"] = json!([start, mark]);
        }
        row.insert("text".to_owned(), said);
    });
}

/// How much of each message showed when, learnt from the whole log first, so
/// that an answer can come in smoothly between two times it was looked at.
#[derive(Default)]
pub struct Said {
    /// By chat and row.
    rows: HashMap<(String, String), Shown>,
}

#[derive(Default)]
struct Shown {
    mark: Mark,
    /// How many characters, at which time.
    at: Vec<(u64, u64)>,
}

impl Said {
    /// Notes the messages of the chats' data at a time. Call it in order.
    pub fn note(&mut self, at_ms: u64, chats: &mut Value) {
        messages(chats, |chat, key, row| {
            let Some(said) = row.get("text").filter(|text| text.is_object()) else {
                return;
            };
            let shown = said.get(SAID).and_then(Value::as_u64).unwrap_or_default();
            let row = self
                .rows
                .entry((chat.to_owned(), key.to_owned()))
                .or_default();
            if let Some(mark) = said.get("mark").and_then(Value::as_str) {
                row.mark.whole = Some(mark.to_owned());
            }
            let start = |index: usize| said.pointer(&format!("/start/{index}"));
            if let (Some(count), Some(mark)) = (
                start(0).and_then(Value::as_u64),
                start(1).and_then(Value::as_str),
            ) {
                row.mark.start = Some((count as usize, mark.to_owned()));
            }
            if row.at.last().is_none_or(|(_, last)| *last != shown) {
                row.at.push((at_ms, shown));
            }
        });
    }

    /// Puts the texts back as they showed at a time, and says whether any was
    /// still coming in. `find` has the text of a chat by its mark.
    pub fn put_back<'a>(
        &self,
        at_ms: u64,
        chats: &mut Value,
        cut: Cut,
        find: impl Fn(&str, &Mark) -> Option<&'a str>,
        missing: &mut usize,
    ) -> bool {
        let mut coming = false;
        messages(chats, |chat, key, row| {
            let Some(said) = row.get("text").filter(|text| text.is_object()) else {
                return;
            };
            let held = said.get(SAID).and_then(Value::as_u64).unwrap_or_default();
            let known = self.rows.get(&(chat.to_owned(), key.to_owned()));
            let shown = known.map_or(held, |known| known.shown(at_ms, held));
            coming |= known.is_some_and(|known| known.coming(at_ms));
            let text = known
                .filter(|_| shown > 0)
                .and_then(|known| find(chat, &known.mark))
                .map(|text| text.chars().take(shown as usize).collect::<String>());
            let text = text.unwrap_or_else(|| {
                if shown == 0 {
                    return String::new();
                }
                *missing += 1;
                GONE.to_owned()
            });
            row.insert("text".to_owned(), Value::String(text));
        });
        for chat in each_chat(chats) {
            for (field, line) in lines(chat, cut) {
                let path = format!("/view/{field}");
                if let Some(held) = chat.pointer_mut(&path).filter(|held| held.is_object()) {
                    *held = line.map_or(Value::Null, Value::String);
                }
            }
        }
        coming
    }

    /// Whether more of any message is still to show.
    pub fn coming(&self, at_ms: u64) -> bool {
        self.rows.values().any(|shown| shown.coming(at_ms))
    }

    /// The chat of every message.
    pub fn chats(&self) -> impl Iterator<Item = &str> {
        self.rows.keys().map(|(chat, _)| chat.as_str())
    }
}

impl Shown {
    fn shown(&self, at_ms: u64, held: u64) -> u64 {
        let next = self.at.partition_point(|(at, _)| *at <= at_ms);
        match (
            next.checked_sub(1).map(|last| self.at[last]),
            self.at.get(next),
        ) {
            (Some((from, some)), Some((to, more))) if *more > some && *to > from => {
                some + (more - some) * (at_ms - from) / (to - from)
            },
            (Some((_, some)), _) => some,
            (None, _) => held,
        }
    }

    fn coming(&self, at_ms: u64) -> bool {
        let next = self.at.partition_point(|(at, _)| *at <= at_ms);
        next > 0 && next < self.at.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUTS: Cut = Cut {
        last: |_, text| Some(text.to_uppercase()),
        reply: |text| (!text.is_empty()).then(|| text.to_owned()),
    };

    fn chats(text: &str, streaming: bool) -> Value {
        json!({ "chats": [{ "id": "c", "view": { "last": text.to_uppercase(), "reply": text, "rows": [
            { "type": "answer", "key": "1", "text": text, "streaming": streaming },
            { "type": "notice", "key": "2", "text": "kept" },
        ] } }] })
    }

    fn text(chats: &Value) -> Option<&str> {
        chats.pointer("/chats/0/view/rows/0/text")?.as_str()
    }

    #[test]
    fn an_answer_comes_in_again_without_its_text_in_the_log() {
        let whole = "The sky is blué.";
        let mut said = Said::default();
        let mut log = Vec::new();
        for (at, end, streaming) in [(0, 2, true), (1000, 4, true), (2000, whole.len(), false)] {
            let mut value = chats(&whole[..end], streaming);
            take_out(&mut value, CUTS);
            assert!(!value.to_string().to_lowercase().contains("sky"));
            assert!(value.to_string().contains("kept"));
            said.note(at, &mut value);
            log.push(value);
        }
        let find = |chat: &str, by: &Mark| {
            (chat == "c" && by.whole.as_ref() == Some(&mark(whole))).then_some(whole)
        };
        let shown = |at, value: &Value| {
            let (mut value, mut missing) = (value.clone(), 0);
            let coming = said.put_back(at, &mut value, CUTS, find, &mut missing);
            assert_eq!(missing, 0);
            let view = &value["chats"][0]["view"];
            assert_eq!(view["reply"].as_str(), text(&value));
            assert_eq!(view["last"], json!(text(&value).map(str::to_uppercase)));
            (text(&value).unwrap_or_default().to_owned(), coming)
        };
        assert_eq!(shown(500, &log[0]), ("The".to_owned(), true));
        assert_eq!(shown(1500, &log[1]), ("The sky is".to_owned(), true));
        assert_eq!(shown(2000, &log[2]), (whole.to_owned(), false));

        let mut gone = 0;
        let mut value = log[2].clone();
        said.put_back(2000, &mut value, CUTS, |_, _| None, &mut gone);
        assert_eq!((gone, text(&value)), (1, Some(GONE)));
    }

    #[test]
    fn an_answer_never_seen_whole_is_found_by_how_it_begins() {
        let kept = "The sky is blué, and here is why.";
        let mut value = chats("The sky is blué", true);
        take_out(&mut value, CUTS);
        let mut said = Said::default();
        said.note(0, &mut value);
        let find = |_: &str, by: &Mark| {
            let (count, start) = by.start.as_ref()?;
            (by.whole.is_none() && mark_start(kept, *count).as_ref() == Some(start)).then_some(kept)
        };
        let mut missing = 0;
        said.put_back(0, &mut value, CUTS, find, &mut missing);
        assert_eq!((missing, text(&value)), (0, Some("The sky is blué")));
        assert_eq!(mark_start("ab", 3), None);
    }
}
