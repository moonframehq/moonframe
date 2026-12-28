//! The replay of what is listed, and its bars.

use {
    super::{GROUPS, Kind, Line, Rows, Talk},
    moonkit_agent_talk::{Message, MessageId, Pace, Party, Replay, Transcript, UnixMillis, Words},
};

/// Plays `rows` alone: what is hidden must not slow it. With `skip`, hours
/// with nothing in them pass in a moment.
pub fn replay(talk: &Talk, rows: &Rows, skip: bool) -> Replay {
    let mut messages: Vec<Message> = said(talk, rows)
        .map(|line| Message {
            id: MessageId(String::new()),
            at: UnixMillis(line.at),
            from: Party::User,
            to: Party::User,
            kind: Kind::Message,
            words: Words::Silent,
        })
        .collect();
    // A folded row has messages later than the next row's first.
    messages.sort_by_key(|message| message.at.0);
    let transcript = Transcript {
        agents: Vec::new(),
        messages,
    };
    let mut pace = Pace::default();
    if !skip {
        pace.most = None;
    }
    Replay::new(
        &transcript,
        UnixMillis(talk.from)..=UnixMillis(talk.at),
        pace,
    )
}

/// For each of `bars` equal parts of the time, how many messages of each of
/// [`GROUPS`] are listed.
pub fn tally(talk: &Talk, rows: &Rows, bars: usize) -> Vec<Vec<usize>> {
    let mut out = vec![vec![0; GROUPS.len()]; bars];
    let long = (talk.at - talk.from).max(1) as f64;
    for line in said(talk, rows) {
        let part = (line.at - talk.from) as f64 / long;
        let bar = ((part * bars as f64) as usize).min(bars.saturating_sub(1));
        let group = GROUPS.iter().position(|group| *group == line.kind.group());
        if let (Some(bar), Some(group)) = (out.get_mut(bar), group) {
            bar[group] += 1;
        }
    }
    out
}

fn said<'a>(talk: &'a Talk, rows: &'a Rows) -> impl Iterator<Item = &'a Line> {
    let lines = rows.rows.iter().flat_map(|row| &row.lines);
    lines.map(|line| &talk.lines[*line])
}
