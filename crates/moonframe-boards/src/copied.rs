//! A board as it is now, for a copy of a chat the user sends: the person who
//! gets it has none of the sender's boards. It goes in what `diagram-board`
//! had saved in the window, as `sent = { board, items }`, and that component
//! draws it from there, theirs to change.
//!
//! `items` is one text, as what a window saves holds only so many values: a
//! line for each item in order, `kind`, `id`, then `name=value` for each
//! field, with tabs between. A value starts with `s`, `n` or `b` (text, number
//! or yes and no); `%`, tabs and line ends in it are `%25`, `%09`, `%0A`, `%0D`.

use {
    crate::{access::Access, desk::Desk},
    serde_json::{Value, json},
    std::{
        fmt::Write as _,
        sync::{Arc, Mutex, PoisonError, Weak},
    },
};

/// The component whose state names the board it shows.
const SHOWS: &str = "diagram-board#";
/// The most bytes of saved state a copy holds, as JSON (`copy.rs` of
/// `moonframe-chat`), with some left for what its sender's clean-up adds.
const MOST: usize = (1 << 20) - (16 << 10);

/// The boards of this app, once they are open.
static OPEN: Mutex<Option<(Weak<Desk>, Weak<Access>)>> = Mutex::new(None);

pub(crate) fn opened(desk: &Arc<Desk>, access: &Arc<Access>) {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    *open = Some((Arc::downgrade(desk), Arc::downgrade(access)));
}

/// Adds to `state`, what the chat's `window` saved, the boards it shows.
/// Answers with what had to stay behind. Never on the window's thread.
pub fn fill(window: &str, state: &mut Value) -> Vec<String> {
    let open = OPEN.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let open = open.and_then(|(desk, access)| Some((desk.upgrade()?, access.upgrade()?)));
    fill_from(
        open.as_ref().map(|(desk, access)| (&**desk, &**access)),
        window,
        state,
    )
}

pub(crate) fn fill_from(
    open: Option<(&Desk, &Access)>,
    window: &str,
    state: &mut Value,
) -> Vec<String> {
    let mut left_out = Vec::new();
    // As it is written, quotes and line ends escaped.
    let mut room = MOST.saturating_sub(state.to_string().len());
    for (part, kept) in state.as_object_mut().into_iter().flatten() {
        let shows = part.rsplit('/').next().unwrap_or(part);
        let Some(board) = kept["board"].as_str().map(str::to_owned) else {
            continue;
        };
        if !shows.starts_with(SHOWS) {
            continue;
        }
        // The state may name a board this chat was never let into.
        let sent = open.and_then(|(desk, access)| {
            let allowed = Access::allowed(desk, &access.chat(window), &board).ok()?;
            let read = json!({ "ask": "read", "board": board });
            let read = allowed.then(|| desk.done(&read).ok()).flatten()?;
            let sent = json!({ "board": board, "items": text(&read["items"]) });
            room = room.checked_sub(sent.to_string().len() + r#","sent":"#.len())?;
            Some(sent)
        });
        match sent {
            Some(sent) => kept["sent"] = sent,
            None => left_out.push(format!("the diagram {board}")),
        }
    }
    left_out
}

fn text(items: &Value) -> String {
    let mut items: Vec<&Value> = items.as_array().into_iter().flatten().collect();
    items.sort_by_key(|item| (item["order"].as_str(), item["id"].as_str()));
    let mut out = String::new();
    for item in items {
        let word = |name: &str| escaped(item[name].as_str().unwrap_or_default());
        let _ = write!(out, "{}\t{}", word("kind"), word("id"));
        for (name, value) in item["fields"].as_object().into_iter().flatten() {
            let value = match value {
                Value::String(text) => format!("s{}", escaped(text)),
                Value::Number(number) => format!("n{number}"),
                Value::Bool(yes) => format!("b{yes}"),
                _ => continue,
            };
            let _ = write!(out, "\t{}={value}", escaped(name));
        }
        out.push('\n');
    }
    out
}

fn escaped(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\t', "%09")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
}
