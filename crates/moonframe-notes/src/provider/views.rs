//! Live queries: what a mod shows, asked once with `{ watch = { id, kind,
//! ... } }` and answered again each time the vault changes what it holds,
//! as `{ view = id, data }` sent to that mod alone. Only what changed is
//! sent again, and every answer is a page, so a view of a vault of any
//! size stays small.

use {
    crate::{Error, Index, Order, digest, read_note},
    serde_json::{Value, json},
    std::path::Path,
};

/// Largest note text sent to a view; bigger notes come without their text.
const MAX_TEXT: usize = 900 * 1024;

/// Most rows a view may ask for.
const MAX_ROWS: usize = 500;

/// One mod's live query.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct View {
    pub owner: String,
    pub id: String,
    pub query: Value,
    /// A digest of what was sent last, to send only what changed.
    pub sent: Option<String>,
}

fn text(query: &Value, key: &str) -> String {
    query
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn number(query: &Value, key: &str, default: usize) -> usize {
    query
        .get(key)
        .and_then(Value::as_u64)
        .map_or(default, |value| value as usize)
}

fn limit(query: &Value, default: usize) -> usize {
    number(query, "limit", default).clamp(1, MAX_ROWS)
}

/// The data for `query` now.
pub(super) fn run(
    root: &Path,
    index: &Index,
    #[cfg(feature = "history")] history: Option<&crate::History>,
    query: &Value,
    today: &str,
) -> Result<Value, Error> {
    let kind = text(query, "kind");
    let offset = number(query, "offset", 0);
    Ok(match kind.as_str() {
        "list" => {
            let folder = text(query, "folder");
            let order = if text(query, "order") == "title" {
                Order::Title
            } else {
                Order::Modified
            };
            json!({
                "rows": index.list(&folder, order, offset, limit(query, 100))?,
                "total": index.count(&folder)?,
                "offset": offset,
            })
        },
        "search" => {
            let rows = index.search(&text(query, "q"), offset, limit(query, 50))?;
            json!({ "rows": rows, "offset": offset })
        },
        "switch" => {
            let rows: Vec<Value> = index
                .switch(&text(query, "q"), limit(query, 20))?
                .into_iter()
                .map(|(path, title, alias)| json!({ "path": path, "title": title, "alias": alias }))
                .collect();
            json!({ "rows": rows })
        },
        "note" => note(root, index, &text(query, "path"))?,
        "resolve" => {
            // Where a wikilink written in `from` leads; `path` nil when nowhere
            // yet. `target` is the note's name alone (no `#heading`), the
            // name a missing note is made with.
            let target = text(query, "target");
            let path = index.resolve_path(&target, &text(query, "from"))?;
            json!({ "target": note_name(&target), "path": path })
        },
        "context" => {
            // Everything a side panel shows of one note, in one answer.
            let path = text(query, "path");
            #[cfg(feature = "history")]
            let (entries, locks) = match history {
                Some(h) => (
                    h.log_path(&path, 30, None).unwrap_or_default(),
                    h.locks(&path).unwrap_or_default(),
                ),
                None => (Vec::new(), crate::Locks::default()),
            };
            #[cfg(not(feature = "history"))]
            let (entries, locks) = (Vec::<Value>::new(), Value::Null);
            json!({
                "path": path,
                "info": index.info(&path)?,
                "backlinks": index.backlinks(&path, 0, limit(query, 50))?,
                "mentions": index.mentions(&path, 10)?,
                "outgoing": index.outgoing(&path)?,
                "relations_out": index.relations_out(&path)?,
                "relations_in": index.relations_in(&path)?,
                "embeds_in": index.embeds_of(&path, 20)?,
                "citations": index.citations(&path)?,
                "graph": index.local_graph(&path, 12)?,
                "history": entries,
                "locks": locks,
            })
        },
        "types" => {
            let include_days = query
                .get("include_days")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            json!({ "rows": index.types(include_days)? })
        },
        "by_type" => {
            let note_type = text(query, "type");
            let order = if text(query, "order") == "title" {
                Order::Title
            } else {
                Order::Modified
            };
            json!({
                "type": note_type,
                "rows": index.list_by_type(&note_type, order, offset, limit(query, 100))?,
                "total": index.count_by_type(&note_type)?,
                "offset": offset,
            })
        },
        "relations" => {
            let path = text(query, "path");
            json!({
                "path": path,
                "out": index.relations_out(&path)?,
                "incoming": index.relations_in(&path)?,
            })
        },
        "graph" => {
            let path = text(query, "path");
            json!({ "graph": index.local_graph(&path, limit(query, 12))? })
        },
        "files" => {
            json!({ "rows": index.files(offset, limit(query, 100))?, "offset": offset })
        },
        "embed" => {
            let target = text(query, "target");
            let from = text(query, "from");
            let display = query.get("display").and_then(Value::as_str);
            json!({ "embed": crate::embed::resolve_embed_in(root, index, &target, &from, display)? })
        },
        #[cfg(feature = "history")]
        "history" => {
            let path = text(query, "path");
            let before = query.get("before").and_then(Value::as_str);
            let (rows, locks) = match history {
                Some(h) => (
                    h.log_path(&path, limit(query, 50), before)?,
                    h.locks(&path)?,
                ),
                None => (Vec::new(), crate::Locks::default()),
            };
            json!({
                "path": path,
                "rows": rows,
                "locks": locks,
            })
        },
        #[cfg(feature = "history")]
        "diff" => {
            let path = text(query, "path");
            let from = text(query, "from");
            let to = query.get("to").and_then(Value::as_str);
            let Some(h) = history else {
                return Err(Error::Invalid("vault history not initialized".to_string()));
            };
            json!({ "diff": h.diff_node(&path, &from, to)? })
        },
        "backlinks" => {
            json!({ "rows": index.backlinks(&text(query, "path"), offset, limit(query, 50))? })
        },
        "tags" => {
            json!({ "rows": index.tags()?.into_iter().take(limit(query, 100)).collect::<Vec<_>>() })
        },
        "tasks" => {
            json!({ "rows": index.tasks(query.get("done").and_then(Value::as_bool).unwrap_or(false), offset, limit(query, 100))? })
        },
        "health" => json!({
            "unresolved": index.unresolved(limit(query, 20))?,
            "orphans": index.orphans(&text(query, "folder"), limit(query, 20))?,
        }),
        "journal" => {
            // The newest daily notes, today's first even before it exists.
            let days = number(query, "days", 3).clamp(1, 31);
            let mut rows = Vec::new();
            let today_path = format!("journal/{today}.md");
            let mut paths = newest_days(index, days + 1)?;
            if !paths.contains(&today_path) {
                paths.insert(0, today_path.clone());
            }
            for path in paths.into_iter().take(days) {
                let mut day = note(root, index, &path)?;
                if let Some(object) = day.as_object_mut() {
                    object.insert("date".to_string(), json!(crate::stem(&path)));
                    object.insert("today".to_string(), json!(path == today_path));
                }
                rows.push(day);
            }
            json!({ "rows": rows, "standing": crate::journal::standing_points_in(root, index, None)? })
        },
        #[cfg(feature = "history")]
        "wiki-runs" | "wiki-run" | "lint" => {
            super::wiki::view(root, index, history, &kind, query, today)?
        },
        other => return Err(Error::Invalid(format!("no view of kind {other:?}"))),
    })
}

/// A wikilink target's note name: without its `#heading` or `#^block`.
fn note_name(target: &str) -> &str {
    target
        .split_once('#')
        .map_or(target, |(name, _)| name)
        .trim()
}

/// The paths of the `limit` newest daily notes (`journal/YYYY-MM-DD.md`),
/// newest first. Picked newest first before the limit, so a long journal
/// still shows its latest days.
fn newest_days(index: &Index, limit: usize) -> Result<Vec<String>, Error> {
    let mut statement = index.db().prepare_cached(
        "SELECT path FROM notes
         WHERE path_key GLOB 'journal/[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
         ORDER BY path_key DESC, path DESC LIMIT ?1",
    )?;
    let rows = statement.query_map([limit as i64], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A note's text and details; `exists = false` when there is no such file.
fn note(root: &Path, index: &Index, path: &str) -> Result<Value, Error> {
    match read_note(root, path) {
        Ok(text) if text.len() > MAX_TEXT => {
            Ok(json!({ "path": path, "exists": true, "too_large": true, "hash": digest(&text) }))
        },
        Ok(text) => {
            let briefing = briefing(root, path, text.len());
            Ok(json!({
                "path": path,
                "exists": true,
                "title": crate::stem(path),
                "hash": digest(&text),
                "text": text,
                "info": index.info(path)?,
                "favicons": super::enhance::favicons(&text),
                "briefing": briefing,
            }))
        },
        Err(Error::NotFound(_)) => {
            Ok(json!({ "path": path, "exists": false, "title": crate::stem(path), "text": "" }))
        },
        Err(error) => Err(error),
    }
}

/// The briefing beside the companion note `path`, for `ui.html`, its
/// `[[links]]` made `note:` links; its plain text when the two would not
/// fit in one answer with the note's `used` bytes of text.
fn briefing(root: &Path, path: &str, used: usize) -> Option<Value> {
    let html = crate::briefing::read_html(root, path)?;
    let room = MAX_TEXT.saturating_sub(used);
    Some(match fitted(html, room) {
        Some(html) => json!({ "html": html }),
        None => json!({ "too_large": true }),
    })
}

/// `html` as the note view sends it in `room` bytes: its `[[links]]`
/// linked while that still fits and `ui.html` would still draw it (each
/// link grows it), else as written, else its plain text; none when even
/// that is too large.
fn fitted(html: String, room: usize) -> Option<Value> {
    let shown = if html.len() <= room {
        let linked = crate::briefing::link_wikilinks(&html);
        if linked.len() <= room && moonframe_html::check_html_limits(&linked).is_ok() {
            linked
        } else {
            html
        }
    } else {
        let text = moonframe_html::plain_text_document(&html);
        if text.len() > room {
            return None;
        }
        text
    };
    Some(Value::String(shown))
}

/// A short digest of an answer, to tell whether it changed.
pub(super) fn fingerprint(value: &Value) -> String {
    digest(&value.to_string())[..16].to_string()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {super::*, crate::Vault};

    #[test]
    fn a_resolved_target_is_the_notes_name_alone() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("notes")).unwrap();
        std::fs::write(temp.path().join("notes/A.md"), "# A\n").unwrap();
        let index = temp.path().with_extension("index.sqlite");
        let mut vault = Vault::open_with_index(temp.path(), &index).unwrap();
        vault.scan().unwrap();
        let resolve = |target: &str| {
            run(
                vault.root(),
                vault.index(),
                #[cfg(feature = "history")]
                vault.history(),
                &json!({ "kind": "resolve", "target": target, "from": "notes/A.md" }),
                "2026-11-28",
            )
            .unwrap()
        };
        let missing = resolve("B#Heading");
        assert_eq!(missing["target"], "B");
        assert!(missing["path"].is_null(), "{missing}");
        assert_eq!(resolve(" B #^block")["target"], "B");
        let found = resolve("A#Heading");
        assert_eq!(
            (found["target"].as_str(), found["path"].as_str()),
            (Some("A"), Some("notes/A.md"))
        );
        assert_eq!(resolve("B")["target"], "B");
    }

    #[test]
    fn the_journal_shows_the_newest_days_of_a_long_journal() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("journal")).unwrap();
        for day in 1..=20 {
            let path = temp.path().join(format!("journal/2026-11-{day:02}.md"));
            std::fs::write(path, format!("day {day}\n")).unwrap();
        }
        // Not a day: never one of the journal's rows.
        std::fs::write(temp.path().join("journal/Ideas.md"), "x\n").unwrap();
        let index = temp.path().with_extension("index.sqlite");
        let mut vault = Vault::open_with_index(temp.path(), &index).unwrap();
        vault.scan().unwrap();
        let dates = |today: &str| -> Vec<String> {
            let answer = run(
                vault.root(),
                vault.index(),
                #[cfg(feature = "history")]
                vault.history(),
                &json!({ "kind": "journal", "days": 3 }),
                today,
            )
            .unwrap();
            answer["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["date"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(dates("2026-11-28"), [
            "2026-11-28",
            "2026-11-20",
            "2026-11-19"
        ]);
        assert_eq!(dates("2026-11-20"), [
            "2026-11-20",
            "2026-11-19",
            "2026-11-18"
        ]);
    }
}

/// What an agent is not told: the links a person removed (`refused`) from
/// the locks in `answer`, and the messages and past paths of history rows,
/// which name notes as they were before a person renamed or removed them.
pub(super) fn forget_refused(answer: &mut Value) {
    for rows in ["rows", "history"] {
        if let Some(rows) = answer.get_mut(rows).and_then(Value::as_array_mut) {
            for row in rows.iter_mut().filter_map(Value::as_object_mut) {
                if row.contains_key("oid") {
                    row.remove("message");
                    row.remove("path");
                }
            }
        }
    }
    if let Some(entries) = answer
        .pointer_mut("/locks/entries")
        .and_then(Value::as_object_mut)
    {
        for lock in entries.values_mut() {
            if let Some(lock) = lock.as_object_mut() {
                lock.remove("refused");
            }
        }
    }
}

#[cfg(test)]
mod forget_tests {
    use {super::forget_refused, serde_json::json};

    #[test]
    fn old_names_are_left_out_of_history_for_agents() {
        let mut answer = json!({ "rows": [{ "oid": "a", "message": "Rename notes/Old.md -> notes/New.md", "path": "notes/Old.md", "actor": "you" }] });
        forget_refused(&mut answer);
        assert_eq!(answer["rows"][0], json!({ "oid": "a", "actor": "you" }));
    }

    #[test]
    fn removed_links_are_left_out_for_agents() {
        let mut answer =
            json!({ "locks": { "entries": { "related": { "kept": ["a"], "refused": ["b"] } } } });
        forget_refused(&mut answer);
        assert_eq!(
            answer["locks"]["entries"]["related"],
            json!({ "kept": ["a"] })
        );
    }
}

#[cfg(test)]
mod briefing_tests {
    #![allow(clippy::unwrap_used)]
    use {super::fitted, serde_json::Value};

    #[test]
    fn a_briefing_is_linked_only_while_that_still_fits() {
        let html = format!("<div>{}</div>", "<p><b>[[a]]</b></p>".repeat(1000));
        let room = html.len() + 10;
        // Each link grows it, so past the room it goes as written.
        assert_eq!(
            fitted(html.clone(), room),
            Some(Value::String(html.clone()))
        );
        let linked = fitted(html.clone(), room * 10).unwrap();
        assert!(linked.as_str().unwrap().contains("href=\"note:a\""));
        // Too large for the room as HTML: its plain text, or nothing.
        let text = fitted(html.clone(), html.len() - 1).unwrap();
        assert!(!text.as_str().unwrap().contains("<b>"));
        assert_eq!(fitted(html, 3), None);
    }
}
