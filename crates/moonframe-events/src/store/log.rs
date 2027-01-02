//! What the page that shows every event reads ([`crate::log`]).

use {
    super::{MAX_ATTEMPTS, Store, told},
    rusqlite::{Connection, OptionalExtension, Row, ToSql, params},
    serde_json::{Value, json},
    std::collections::HashMap,
};

/// Characters of an event's data in the list.
const PREVIEW: i64 = 240;
/// Bytes of the open event's data, as it is laid out to read: a text of the
/// page, and what its Copy takes, can't be longer.
const MAX_TEXT: usize = 16 * 1024;
/// Seconds of a day.
const DAY_LONG: i64 = 24 * 60 * 60;
/// Events drawn at once, the newest: ten streams with all they keep.
const MOST_DRAWN: i64 = 10_000;
/// Streams of a flow, those with the newest events, and those who follow them:
/// as many as `ui.agent_map` draws. What it is given has a limit, so the rest
/// is counted and not sent.
const MOST_IN_FLOW: usize = 60;
const MOST_FOLLOWS: usize = 120;
/// Streams to pick from, those with the newest events. Search finds the others.
const MOST_STREAMS: i64 = 200;
/// Followers of the open event.
const MOST_FOLLOWERS: i64 = 50;
/// Words looked for; more are left out.
const MAX_WORDS: usize = 8;
/// A time as the user's clock says it.
const DAY: &str = "strftime('%Y-%m-%d', e.at, 'unixepoch', 'localtime')";
const TIME: &str = "strftime('%H:%M:%S', e.at, 'unixepoch', 'localtime')";

/// Which events are asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Query {
    /// Each word is in the event's data, its stream's name or its package.
    pub(crate) find: String,
    /// Only those of this stream.
    pub(crate) stream: Option<String>,
    /// The newest so many.
    pub(crate) limit: i64,
    /// Instead of the list, who sent to whom in the last so many days.
    pub(crate) flow: Option<i64>,
    /// The one to read whole.
    pub(crate) open: Option<(String, i64)>,
}

impl Store {
    /// The newest events `query` asks for, the streams there are and the event
    /// that is open, all as of one moment.
    pub(crate) fn log(&self, query: &Query) -> Result<Value, String> {
        let db = self.0.unchecked_transaction().map_err(told)?;
        let mut log = json!({
            "streams": streams(&db).map_err(told)?,
            "today": db
                .query_row("SELECT date('now', 'localtime')", [], |row| row.get::<_, String>(0))
                .map_err(told)?,
        });
        if let Some(days) = query.flow {
            // As text: the page hands it on to be drawn, and reads none of it.
            log["flow"] = flow(&db, query, days).map_err(told)?.to_string().into();
            return Ok(log);
        }
        let (events, more) = events(&db, query).map_err(told)?;
        log["events"] = events.into();
        log["more"] = more.into();
        if let Some((stream, seq)) = &query.open {
            log["open"] = opened(&db, stream, *seq).map_err(told)?;
        }
        Ok(log)
    }
}

/// `columns` of the newest `limit` events that `query` finds, since `since`.
fn found<T>(
    db: &Connection,
    query: &Query,
    columns: &str,
    since: i64,
    limit: i64,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let words: Vec<String> = query
        .find
        .split_whitespace()
        .take(MAX_WORDS)
        .map(pattern)
        .collect();
    let mut sql = format!(
        "SELECT {columns} FROM events e JOIN streams s ON s.name = e.stream WHERE e.at >= ?"
    );
    let mut params: Vec<&dyn ToSql> = vec![&since];
    if let Some(stream) = &query.stream {
        sql += " AND e.stream = ?";
        params.push(stream);
    }
    for word in &words {
        sql += " AND (e.stream || ' ' || s.package || ' ' || e.data) LIKE ? ESCAPE '\\'";
        params.push(word);
    }
    // The newest is the last one added, whatever the clock said then.
    sql += " ORDER BY e.rowid DESC LIMIT ?";
    params.push(&limit);
    db.prepare(&sql)?.query_map(&params[..], read)?.collect()
}

fn events(db: &Connection, query: &Query) -> rusqlite::Result<(Vec<Value>, bool)> {
    let columns =
        format!("e.stream, e.seq, s.owner, s.package, {DAY}, {TIME}, substr(e.data, 1, {PREVIEW})");
    // One more than asked for says whether there are more.
    let limit = query.limit + 1;
    let mut events = found(db, query, &columns, i64::MIN, limit, |row| {
        Ok(json!({
            "stream": row.get::<_, String>(0)?,
            "seq": row.get::<_, i64>(1)?,
            "by": row.get::<_, String>(2)?,
            "package": row.get::<_, String>(3)?,
            "day": row.get::<_, String>(4)?,
            "time": row.get::<_, String>(5)?,
            "preview": row.get::<_, String>(6)?,
        }))
    })?;
    let asked = usize::try_from(query.limit).unwrap_or_default();
    let more = events.len() > asked;
    events.truncate(asked);
    Ok((events, more))
}

/// Who published and who followed, as `ui.agent_map { show = "flow" }` reads it
/// (`moonframe_agent_map::Flow`): the events by their stream, number and
/// second, and what each follower of these streams was told.
fn flow(db: &Connection, query: &Query, days: i64) -> rusqlite::Result<Value> {
    let now: i64 = db.query_row("SELECT unixepoch()", [], |row| row.get(0))?;
    let since = now - days * DAY_LONG;
    let mut streams: Vec<Value> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    let columns = "e.stream, e.seq, e.at, s.owner, s.package";
    let mut events = found(db, query, columns, since, MOST_DRAWN + 1, |row| {
        let name: String = row.get(0)?;
        let place = match places.get(&name) {
            Some(place) => *place,
            None => {
                if streams.len() < MOST_IN_FLOW {
                    streams.push(json!({
                        "name": name,
                        "by": row.get::<_, String>(3)?,
                        "package": row.get::<_, String>(4)?,
                    }));
                }
                let place = places.len();
                places.insert(name, place);
                place
            },
        };
        Ok((place, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))
    })?;
    // Of too many the oldest are left out, and with them the time they are from.
    let most = usize::try_from(MOST_DRAWN).unwrap_or(usize::MAX);
    let cut = events.len() > most;
    events.truncate(most);
    let oldest = events.iter().map(|(.., at)| *at).min().filter(|_| cut);
    events.retain(|(stream, ..)| *stream < streams.len());
    let mut sent = 0_usize;
    let follows = db
        .prepare(
            "SELECT follower, stream, start, seen, aside FROM follows ORDER BY follower, stream",
        )?
        .query_map([], |row| {
            let stream: String = row.get(1)?;
            let Some(stream) = places.get(&stream).filter(|place| **place < streams.len()) else {
                return Ok(None);
            };
            sent += 1;
            if sent > MOST_FOLLOWS {
                return Ok(None);
            }
            let follower: String = row.get(0)?;
            // As `engine::place` writes it.
            let (name, package) = follower.split_once(" (").unwrap_or((&follower, ""));
            Ok(Some(json!({
                "stream": stream,
                "name": name,
                "package": package.trim_end_matches(')'),
                "start": row.get::<_, i64>(2)?,
                "seen": row.get::<_, i64>(3)?,
                "aside": row.get::<_, i64>(4)?,
            })))
        })?
        .filter_map(Result::transpose)
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({
        "from": oldest.unwrap_or(since),
        "at": now,
        "left_out": [places.len() - streams.len(), sent.saturating_sub(MOST_FOLLOWS)],
        "streams": streams,
        "follows": follows,
        "events": events,
    }))
}

/// `word` anywhere, with nothing in it that means something to `LIKE`.
fn pattern(word: &str) -> String {
    let mut pattern = String::from("%");
    for letter in word.chars() {
        if matches!(letter, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(letter);
    }
    pattern.push('%');
    pattern
}

fn streams(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    db.prepare(
        "SELECT s.name, s.package, s.last, s.bytes,
                (SELECT count(*) FROM events e WHERE e.stream = s.name)
         FROM (SELECT * FROM streams ORDER BY at DESC, name LIMIT ?1) s ORDER BY s.name",
    )?
    .query_map([MOST_STREAMS], |row| {
        Ok(json!({
            "name": row.get::<_, String>(0)?,
            "package": row.get::<_, String>(1)?,
            "last": row.get::<_, i64>(2)?,
            "bytes": row.get::<_, i64>(3)?,
            "kept": row.get::<_, i64>(4)?,
        }))
    })?
    .collect()
}

/// The event whole, with where each follower of its stream is; only `gone` when
/// the stream no longer keeps it.
pub(super) fn opened(db: &Connection, stream: &str, seq: i64) -> rusqlite::Result<Value> {
    let sql = format!(
        "SELECT s.owner, s.package, {DAY}, {TIME}, e.data,
                (SELECT key FROM keys k WHERE k.stream = e.stream AND k.seq = e.seq)
         FROM events e JOIN streams s ON s.name = e.stream
         WHERE e.stream = ?1 AND e.seq = ?2"
    );
    let found = db
        .query_row(&sql, params![stream, seq], |row| {
            let (text, cut) = readable(&row.get::<_, String>(4)?);
            Ok(json!({
                "stream": stream,
                "seq": seq,
                "by": row.get::<_, String>(0)?,
                "package": row.get::<_, String>(1)?,
                "day": row.get::<_, String>(2)?,
                "time": row.get::<_, String>(3)?,
                "text": text,
                "cut": cut,
                "key": row.get::<_, Option<String>>(5)?,
            }))
        })
        .optional()?;
    let Some(mut event) = found else {
        return Ok(json!({ "stream": stream, "seq": seq, "gone": true }));
    };
    let followers = db
        .prepare(
            "SELECT follower, seen, tried, attempts, aside FROM follows
             WHERE stream = ?1 ORDER BY follower LIMIT ?2",
        )?
        .query_map(params![stream, MOST_FOLLOWERS], |row| {
            let (seen, tried): (i64, i64) = (row.get(1)?, row.get(2)?);
            let trying = seen < seq && tried == seq;
            Ok(json!({
                "name": row.get::<_, String>(0)?,
                // It may have come after this event, or given up on it: its
                // place says only that nothing of it is left to hear.
                "past": seen >= seq,
                "attempts": if trying { row.get(3)? } else { 0 },
                "of": MAX_ATTEMPTS,
                "aside": row.get::<_, i64>(4)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let all: i64 = db.query_row(
        "SELECT count(*) FROM follows WHERE stream = ?1",
        [stream],
        |row| row.get(0),
    )?;
    event["others"] = json!((all - MOST_FOLLOWERS).max(0));
    event["followers"] = json!(followers);
    Ok(event)
}

/// An event's data laid out to read, and whether some was left out.
fn readable(data: &str) -> (String, bool) {
    let mut text = serde_json::from_str::<Value>(data)
        .and_then(|data| serde_json::to_string_pretty(&data))
        .unwrap_or_else(|_| data.to_owned());
    let cut = text.len() > MAX_TEXT;
    text.truncate(text.floor_char_boundary(MAX_TEXT));
    (text, cut)
}
