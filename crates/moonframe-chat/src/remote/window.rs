//! The window an agent on another computer writes, read from there. This
//! computer asks and picks what it keeps: only Luau files, of plain names, in
//! one folder of the user's. It runs confined, as a window someone sent does.

use {
    super::{
        scripts::{self, Place},
        shell::{Fault, Machine},
    },
    crate::{
        Chat, State, place,
        versions::files::{self, Files, MAIN},
    },
    herdr_chat_protocol::{Cursor, EntryId, EntryKind, Status, ToolKind, ToolStatus},
    std::{
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

/// The most files a window from elsewhere has, and bytes of all of them.
const MAX_FILES: usize = 64;
const MAX_ALL: u64 = 4 << 20;
/// Where they are kept, in the window's own folder here.
const FOLDER: &str = "remote";

/// How long after a look that failed the next one is, doubled each time, and
/// at most.
const FIRST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(10 * 60);

/// What a look at the window there found.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    // keep-sorted start
    Files(u64, Files),
    None,
    Same,
    // keep-sorted end
}

/// How far the window of a chat was read.
#[derive(Debug, Default)]
pub(crate) struct Pulled {
    /// What the files last read add up to there.
    sum: Option<u64>,
    /// The mark ([`mark`]) of the conversation when they were last asked for.
    asked: Option<Mark>,
    /// How far the conversation was when [`due`] last looked at it.
    looked: Option<Cursor>,
    /// Being asked for now.
    busy: bool,
    /// The last look failed: not asked for before this, and how long that
    /// wait was.
    after: Option<(Instant, Duration)>,
}

/// What makes the window worth another look: the tools that are done, and once
/// no turn runs, the last thing said.
type Mark = (usize, Option<EntryId>);

fn mark(chat: &Chat) -> Option<Mark> {
    let transcript = chat.transcript.as_ref()?;
    let wrote = |entry: &&herdr_chat_protocol::Entry| {
        matches!(&entry.kind, EntryKind::Tool(tool)
            if tool.status == ToolStatus::Completed
                && !matches!(tool.kind, ToolKind::Read | ToolKind::Search | ToolKind::Fetch))
    };
    let count = transcript.entries.iter().filter(wrote).count();
    let last = transcript.entries.last().map(|entry| entry.id);
    Some((count, last.filter(|_| transcript.status != Status::Working)))
}

/// Whether the window of `chat` may have changed since it was asked for; it
/// counts as asked for then.
pub(super) fn due(chat: &mut Chat) -> bool {
    let (cursor, now) = (chat.cursor, Instant::now());
    // Nothing was said since the last look, as in a chat at rest.
    if chat
        .host
        .as_ref()
        .is_none_or(|on| on.pulled.busy || on.pulled.looked == cursor || on.pulled.rests(now))
    {
        return false;
    }
    let mark = mark(chat);
    let Some(host) = chat.host.as_mut() else {
        return false;
    };
    host.pulled.looked = cursor;
    if mark.is_none() || host.pulled.asked == mark {
        return false;
    }
    host.pulled.asked = mark;
    host.pulled.busy = true;
    true
}

/// The folder here that holds the window of a chat whose folder there is
/// `cwd`. It is that chat's alone: others may work in a window of the same
/// name, on this or that computer.
pub(crate) fn folder(cwd: &str) -> Option<PathBuf> {
    let window = Place::of(cwd)?;
    let user = place::user(moonframe_providers::editable()?)?;
    let here = user.join("mods").join(window.window());
    Some(here.join(FOLDER).join(window.key()))
}

/// Reads the window of a chat at `there` into `into`, unless it is as `had`
/// says; what it adds up to where it changed.
pub(super) fn pull(
    machine: &Machine,
    there: &Place,
    had: Option<u64>,
    into: &Path,
) -> Result<Option<u64>, Fault> {
    let said = machine.run(&scripts::window(there, had), MAX_ALL + (64 << 10))?;
    match parse(&said).map_err(|why| Fault::Failed(why.to_owned()))? {
        Found::None | Found::Same => Ok(None),
        Found::Files(sum, found) => {
            std::fs::create_dir_all(into)
                .map_err(|error| error.to_string())
                .and_then(|()| files::write(into, &found))
                .map_err(Fault::Failed)?;
            Ok(Some(sum))
        },
    }
}

/// What the script of [`scripts::window`] said. A host may say anything, so
/// one name or size that is not a window's refuses it all.
fn parse(said: &[u8]) -> Result<Found, &'static str> {
    const ODD: &str = "its window could not be read";
    let (first, mut rest) = line(said).ok_or(ODD)?;
    match first {
        "same" => return Ok(Found::Same),
        "none" => return Ok(Found::None),
        _ => {},
    }
    let sum = first.strip_prefix("sum ").and_then(|sum| sum.parse().ok());
    let sum = sum.ok_or(ODD)?;
    let mut found = Files::new();
    let mut left = MAX_ALL;
    while !rest.is_empty() {
        let (head, after) = line(rest).ok_or(ODD)?;
        let (size, name) = head
            .strip_prefix("file ")
            .and_then(|head| head.split_once(' '))
            .ok_or(ODD)?;
        let size: u64 = size.parse().map_err(|_| ODD)?;
        left = left.checked_sub(size).ok_or("its window is too large")?;
        let size = usize::try_from(size).map_err(|_| ODD)?;
        let bytes = after.get(..size).ok_or(ODD)?;
        rest = &after[size..];
        // One of another name is left there: a window has no use for it.
        if !named(name) {
            continue;
        }
        if found.len() >= MAX_FILES {
            return Err("its window has too many files");
        }
        if std::str::from_utf8(bytes).is_err() {
            return Err("a file of its window is no text");
        }
        // Two names that differ in case alone are one file on a Mac.
        if found.keys().any(|had| had.eq_ignore_ascii_case(name)) {
            return Err("two files of its window have the same name");
        }
        found.insert(name.to_owned(), bytes.to_vec());
    }
    if !found.contains_key(MAIN) {
        return Ok(Found::None);
    }
    Ok(Found::Files(sum, found))
}

fn line(said: &[u8]) -> Option<(&str, &[u8])> {
    let end = said.iter().position(|byte| *byte == b'\n')?;
    Some((std::str::from_utf8(&said[..end]).ok()?, &said[end + 1..]))
}

/// Whether a window's file may be called `name`: `<name>.luau`, at the top or
/// in `components/`.
fn named(name: &str) -> bool {
    let name = name.strip_prefix("components/").unwrap_or(name);
    name.strip_suffix(".luau").is_some_and(|stem| {
        !stem.is_empty()
            && stem.len() <= 64
            && stem
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// Adds the window kept in `folder` to the app, confined, as the chat `id`'s;
/// its mod's name.
pub(super) fn show(id: &str, folder: &Path) -> Option<String> {
    let entries = moonframe_providers::entries()?;
    if !folder.join(MAIN).is_file() {
        return None;
    }
    entries
        .add_received(&format!("remote-{id}"), folder)
        .inspect_err(|error| tracing::warn!("chat: a window is not shown: {error}"))
        .ok()
}

/// After a pull for chat `id` ended with `result`.
pub(super) fn pulled(
    state: &mut State,
    id: &str,
    result: Result<Option<(u64, Option<String>)>, Fault>,
) {
    let Some(host) = state.chat_mut(id).and_then(|chat| chat.host.as_mut()) else {
        return;
    };
    host.pulled.busy = false;
    match result {
        Ok(found) => {
            host.pulled.after = None;
            let Some((sum, shown)) = found else {
                return;
            };
            host.pulled.sum = Some(sum);
            host.shown = shown;
            state.touch(id);
        },
        Err(fault) => {
            host.pulled.retry(Instant::now());
            if fault != Fault::Away {
                tracing::warn!("chat: a window elsewhere is not read: {fault}");
            }
        },
    }
}

impl Pulled {
    /// The chat was reached anew: its window may have changed meanwhile.
    pub(super) fn again(&mut self) {
        (self.asked, self.looked, self.after) = (None, None, None);
    }

    /// It was not read: it is asked for again after a while.
    fn retry(&mut self, now: Instant) {
        let last = self.after.map(|(_, pause)| pause * 2);
        let pause = last.unwrap_or(FIRST).min(LONGEST);
        self.again();
        self.after = Some((now + pause, pause));
    }

    fn rests(&self, now: Instant) -> bool {
        self.after.is_some_and(|(after, _)| now < after)
    }

    pub(super) fn sum(&self) -> Option<u64> {
        self.sum
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_look_that_failed_is_done_again_later_and_later() {
        let mut pulled = Pulled {
            looked: Some(Cursor::new_epoch()),
            ..Pulled::default()
        };
        let now = Instant::now();
        pulled.retry(now);
        assert!(pulled.looked.is_none());
        assert!(pulled.rests(now));
        assert!(!pulled.rests(now + FIRST));
        pulled.retry(now);
        assert!(pulled.rests(now + FIRST));
        for _ in 0..20 {
            pulled.retry(now);
        }
        assert!(!pulled.rests(now + LONGEST));
        // Reached anew, it is not waited for.
        pulled.again();
        assert!(!pulled.rests(now));
    }

    fn told(files: &[(&str, &str)]) -> Vec<u8> {
        let files = files
            .iter()
            .map(|(name, text)| format!("file {} {name}\n{text}", text.len()));
        format!("sum 7\n{}", files.collect::<String>()).into_bytes()
    }

    #[test]
    fn only_a_windows_own_files_are_kept() {
        let said = told(&[
            ("main.luau", "return {}\n"),
            ("components/row.luau", "x"),
            ("../../shell/main.luau", "bad"),
            ("components/../../a.luau", "bad"),
            ("/etc/a.luau", "bad"),
            ("components/a/b.luau", "bad"),
            (".luau", "bad"),
            ("provider.toml", "bad"),
            ("a\\b.luau", "bad"),
        ]);
        let Found::Files(7, files) = parse(&said).unwrap() else {
            panic!("files")
        };
        let names: Vec<&String> = files.keys().collect();
        assert_eq!(names, ["components/row.luau", "main.luau"]);
        assert_eq!(files["main.luau"], b"return {}\n");
    }

    #[test]
    fn what_is_no_window_is_refused_whole() {
        assert_eq!(parse(b"same\n"), Ok(Found::Same));
        assert_eq!(parse(b"none\n"), Ok(Found::None));
        assert_eq!(parse(&told(&[("a.luau", "x")])), Ok(Found::None));
        for odd in [
            &b""[..],
            b"sum x\n",
            b"sum 1\nfile 9 main.luau\nshort",
            b"sum 1\nfile -1 main.luau\n",
            b"sum 1\nfile 2 main.luau\n\xff\xfe",
        ] {
            assert!(parse(odd).is_err(), "{odd:?}");
        }
        let large = format!("sum 1\nfile {} main.luau\n", MAX_ALL + 1);
        assert_eq!(parse(large.as_bytes()), Err("its window is too large"));
        assert!(parse(&told(&[("main.luau", "x"), ("Main.luau", "y")])).is_err());
        let names: Vec<String> = (0..=MAX_FILES).map(|n| format!("m{n}.luau")).collect();
        let many: Vec<_> = names.iter().map(|name| (name.as_str(), "x")).collect();
        assert!(parse(&told(&many)).is_err());
    }
}
