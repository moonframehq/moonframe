//! Repairing a chat's window that broke, with nobody asked. The shell says
//! what broke (`app/broken`) and asks an agent that can only answer; what it
//! answers is tried here, away from the window, before the window gets it.
//!
//! - `{ mend_look = chat, copy, key, error, props?, msg?, state? }` sees the
//!   error again from the window's own files and what it keeps (`state`, from
//!   `app:window-state`). Answered with `case` and `ask`, the prompt for the
//!   agent; or with `reverted = true` where the last repair broke the window,
//!   as what was there before draws: that is back, and left as it is;
//! - `{ mend_try = case, by = chat, state? }` takes the edits the agent of the chat
//!   `by` answered with (all of it: the view of a chat not shown is cut short),
//!   and draws a copy that has them and what the window keeps by now. Where the error is gone, nothing else
//!   broke, and all that the window kept is still there, the window gets them
//!   as a version of its own, which the user can undo. Answered with `mod`,
//!   `title`, `version` and `replaced`; else with `error`, and `ask` where
//!   another agent may be asked, told what became of these;
//! - `{ mend_windows = bool }` turns it off and on: `app.chat.mends`.
//!
//! The limits are kept here, where neither the agent nor a window reaches
//! them: what the window holds is not told ([`outside`]), a repair may reach
//! nothing out of the window that it did not, the same files with the same
//! error are tried once, no more than [`A_DAY`] repairs start in a day, and one
//! rewrites little ([`MOST_CUT`]).

use {
    super::{Job, Places, Versions, change, files, tell_agent},
    crate::{Shared, lock, now_ms, send_to},
    files::Files,
    herdr_chat_protocol::EntryKind,
    moonframe_core::{
        Data,
        entries::{Rehearsal, Rehearsed, rehearse},
    },
    moonframe_providers::{Handle, from_json, to_json},
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet, VecDeque, hash_map::DefaultHasher},
        fmt::Write as _,
        fs,
        hash::{Hash, Hasher},
        path::PathBuf,
        sync::{Arc, PoisonError},
        thread,
    },
};

mod outside;
pub(crate) mod preview;

pub(super) const ACTIONS: &[&str] = &["mend_look", "mend_try", "mend_windows"];

/// Repairs started in 24 hours.
const A_DAY: usize = 8;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Faults remembered as tried.
const REMEMBERED: usize = 200;
/// The most Luau sent to the agent, in bytes.
const MAX_SOURCE: usize = 120_000;
/// Answers tried for one fault.
const MOST_TRIES: u8 = 2;
/// What a repaired version is called.
const TITLE: &str = "Repaired by Simple";
/// Edits in one answer.
const MAX_EDITS: usize = 12;
/// Actions that start a turn of a chat's agent.
const STARTS: &[&str] = &["prompt", "send_now"];
/// How much of its lines a window may lose, as one in this many: taking out
/// what fails would end any error.
const MOST_CUT: usize = 10;
/// Up to where a number holds each whole one, and the digits it surely keeps.
const EXACT: f64 = 9_007_199_254_740_992.0;
const EXACT_DIGITS: usize = 15;
/// Where a copy is drawn, beside the versions.
const STAGE: &str = ".rehearsal";

#[derive(Default)]
pub(crate) struct Mends {
    off: bool,
    /// Faults seen to, the oldest first: see [`fault`].
    tried: VecDeque<String>,
    /// Files a window is left with, however they break: a repair of them was
    /// undone, or taken back. One each time, so none is ever forgotten.
    left: BTreeSet<String>,
    /// When each repair of the last day started (Unix ms).
    started: VecDeque<u64>,
    /// Those under way, the oldest first: each window of the app may have one.
    running: Vec<Case>,
    cases: u64,
    /// The chats whose window is being written: see [`Writing`].
    writing: BTreeSet<String>,
}

/// While it is there, what starts a turn of the chat waits (see `hold`), as
/// its agent would change the files being written.
pub(super) struct Writing<'a>(&'a Shared, String);

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        lock(self.0).versions.mends.writing.remove(&self.1);
    }
}

/// A window being repaired.
#[derive(Clone)]
struct Case {
    id: String,
    chat: String,
    files: Files,
    it: Rehearsal,
    ask: String,
    tries: u8,
}

/// The versions kept in `kept` (see [`Versions::restore`]), with the repairs
/// `saved` at an earlier launch.
pub(crate) fn restored(saved: &Value, kept: Option<PathBuf>, cwds: Option<&[String]>) -> Versions {
    let mut versions = Versions::restore(kept, moonframe_providers::editable(), cwds);
    versions.mends = Mends::restore(saved);
    versions
}

impl Mends {
    pub(crate) fn record(&self) -> Value {
        json!({
            "off": self.off, "tried": self.tried, "left": self.left, "started": self.started,
        })
    }

    pub(crate) fn restore(record: &Value) -> Self {
        let list = |key: &str| record[key].as_array().into_iter().flatten();
        let faults = |key| list(key).filter_map(|one| Some(one.as_str()?.to_owned()));
        Self {
            off: record["off"] == true,
            tried: faults("tried").collect(),
            left: faults("left").collect(),
            started: list("started").filter_map(Value::as_u64).collect(),
            ..Self::default()
        }
    }

    pub(super) fn writes(&self, chat: &str) -> bool {
        self.writing.contains(chat)
    }

    pub(crate) fn on(&self) -> bool {
        !self.off
    }

    /// `case` goes on, as it is now. Those nobody came back to go as others
    /// start, of which a day has few.
    fn under_way(&mut self, case: Case) {
        self.running.retain(|one| one.id != case.id);
        self.running.push(case);
        while self.running.len() > A_DAY {
            self.running.remove(0);
        }
    }

    fn seen_to(&mut self, fault: String) {
        if !self.tried.contains(&fault) {
            self.tried.push_back(fault);
        }
        while self.tried.len() > REMEMBERED {
            self.tried.pop_front();
        }
    }

    /// `app.chat.mends_full`: the day had its share of repairs.
    pub(crate) fn full(&self, now: u64) -> bool {
        let today = |at: &&u64| **at <= now && now - **at < DAY_MS;
        self.started.iter().filter(today).count() >= A_DAY
    }

    /// Whether a repair may start `now`.
    fn may_start(&mut self, now: u64) -> Result<(), String> {
        self.started.retain(|at| *at <= now && now - *at < DAY_MS);
        if self.full(now) {
            return Err("enough windows were repaired today".to_owned());
        }
        Ok(())
    }
}

/// `files` of `window`, broken by `error`; without one, however they break.
fn fault(window: &str, files: &Files, error: Option<&str>) -> String {
    let mut hasher = DefaultHasher::new();
    (window, files, error).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// One of [`ACTIONS`], sent by `from` of the mod `owner`.
pub(super) fn handle(
    shared: &Shared,
    host: &Handle,
    (from, owner): (&str, &str),
    action: &'static str,
    message: &Value,
) -> Result<Option<Value>, String> {
    if action == "mend_windows" {
        let on = message[action]
            .as_bool()
            .ok_or("`mend_windows` is true or false")?;
        let mut state = lock(shared);
        state.versions.mends.off = !on;
        state.unsaved = true;
        state.dirty = true;
        return Ok(Some(json!({})));
    }
    if lock(shared).versions.mends.off {
        return Err("windows are not repaired: it is off in Settings".to_owned());
    }
    let named = message[action].as_str().unwrap_or_default();
    let work: Box<dyn FnOnce(&Shared) -> Value + Send> = if action == "mend_look" {
        // Its agent began just now: what it leaves may break the same way.
        let state = lock(shared);
        if state
            .chat(named)
            .is_some_and(|chat| chat.owner == owner && state.versions.busy(chat))
        {
            let error = "the agent is still changing the window";
            return Ok(Some(json!({ "ok": false, "error": error, "later": true })));
        }
        drop(state);
        let job = job(shared, named, owner)?;
        let (chat, it, error) = (
            named.to_owned(),
            asked(&job, message)?,
            text(message, "error"),
        );
        Box::new(move |shared| match look(shared, &job, chat, it, &error) {
            Ok(answer) => answer,
            Err(Refused { why, again }) => json!({ "ok": false, "error": why, "later": again }),
        })
    } else {
        let mut case = lock(shared)
            .versions
            .mends
            .running
            .iter()
            .find(|case| case.id == named && case.tries < MOST_TRIES)
            .cloned()
            .ok_or("no such repair")?;
        let job = job(shared, &case.chat, owner)?;
        let answer = answer_of(shared, message["by"].as_str().unwrap_or_default(), owner)?;
        // The user may have gone on in it since it was looked at.
        if let Data::Map(state) = data(message, "state")?
            && !state.is_empty()
        {
            case.it.state = state;
        }
        case.tries += 1;
        let more = case.tries < MOST_TRIES;
        lock(shared).versions.mends.under_way(case.clone());
        Box::new(move |shared| match attempt(shared, &job, &case, &answer) {
            Ok(answer) => answer,
            Err(Refused { why, again }) => {
                // Neither the log nor the agent gets what the window holds.
                let why = outside::redacted(&why, &case.files, &case.it);
                let mut told = json!({ "ok": false, "error": why });
                if again && more {
                    told["ask"] = json!(format!(
                        "{}\nEdits tried before:\n{answer}\n\nWhat came of them:\n{why}\nThe files are as \
                         above, without them.\n",
                        case.ask
                    ));
                }
                told
            },
        })
    };
    let reply = message.get("id").cloned().unwrap_or_else(|| json!(action));
    let origin = host.origin();
    let (shared, host, from) = (Arc::clone(shared), host.clone(), from.to_owned());
    thread::Builder::new()
        .name("chat-mends".to_owned())
        .spawn(move || {
            let mut answer = work(&shared);
            if answer.get("ok").is_none() {
                answer["ok"] = json!(true);
            }
            // Nobody sees one that came to nothing: this says why.
            match answer["error"].as_str() {
                Some(error) => tracing::info!("{action}: {error}"),
                None => tracing::info!("{action}: done"),
            }
            answer["action"] = json!(action);
            answer["reply"] = reply;
            host.wake();
            send_to(&host, origin, &from, &answer);
        })
        .map_err(|error| error.to_string())?;
    Ok(None)
}

fn text(message: &Value, key: &str) -> String {
    message[key].as_str().unwrap_or_default().to_owned()
}

fn data(message: &Value, key: &str) -> Result<Data, String> {
    from_json(&message[key]).map_err(|error| error.to_string())
}

/// All that the agent of `owner`'s chat `id` said to its last prompt.
fn answer_of(shared: &Shared, id: &str, owner: &str) -> Result<String, String> {
    let state = lock(shared);
    let chat = state.chat(id).filter(|chat| chat.owner == owner);
    let entries = chat
        .and_then(|chat| chat.transcript.as_ref())
        .map(|transcript| &transcript.entries)
        .ok_or("no such chat")?;
    let since = entries
        .iter()
        .rposition(|entry| matches!(entry.kind, EntryKind::User { .. }));
    let said = entries.iter().skip(since.map_or(0, |at| at + 1));
    let said: Vec<&str> = said
        .filter_map(|entry| match &entry.kind {
            EntryKind::Agent { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    Ok(said.join("\n"))
}

/// The window of `owner`'s chat `id`, while nobody else is changing it.
fn job(shared: &Shared, id: &str, owner: &str) -> Result<Job, String> {
    let state = lock(shared);
    let chat = state
        .chat(id)
        .filter(|chat| chat.owner == owner && chat.host.is_none())
        .ok_or("no such chat")?;
    if state.versions.busy(chat) {
        return Err("the agent is still changing the window".to_owned());
    }
    state.versions.job(chat)
}

/// Whether the window of `id` may still be written: trying a repair takes a
/// while, in which its agent may have begun, or the user turned this off. No
/// turn starts until what is returned is dropped, which takes the state's lock.
fn still<'a>(shared: &'a Shared, id: &str) -> Result<Writing<'a>, String> {
    begin_write(shared, id, true)
}

pub(super) fn begin_write<'a>(
    shared: &'a Shared,
    id: &str,
    automatic: bool,
) -> Result<Writing<'a>, String> {
    let mut state = lock(shared);
    if automatic && state.versions.mends.off {
        return Err("windows are not repaired: it is off in Settings".to_owned());
    }
    // One sent is not under way until the chat's program says so.
    let sent = |pending: &crate::Pending| pending.chat == id && STARTS.contains(&pending.action);
    if state.chat(id).is_none_or(|chat| state.versions.busy(chat))
        || state.pending.values().any(sent)
    {
        return Err("the agent is changing the window again".to_owned());
    }
    if !state.versions.mends.writing.insert(id.to_owned()) {
        return Err("another repair is changing the window".to_owned());
    }
    Ok(Writing(shared, id.to_owned()))
}

/// What `message` says of the copy that broke, one of the window's own.
fn asked(job: &Job, message: &Value) -> Result<Rehearsal, String> {
    let (copy, key) = (text(message, "copy"), text(message, "key"));
    let whole = format!("{}#{copy}", job.window);
    let within = key
        .strip_prefix(&whole)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    if copy.is_empty() || !within {
        return Err("that is no part of the chat's window".to_owned());
    }
    Ok(Rehearsal {
        of: job.window.clone(),
        copy,
        props: data(message, "props")?,
        state: match data(message, "state")? {
            Data::Map(state) => state,
            _ => BTreeMap::new(),
        },
        msg: match message.get("msg") {
            None | Some(Value::Null) => None,
            Some(_) => Some((key, data(message, "msg")?)),
        },
        relaunched: false,
    })
}

/// Draws `files` as the window `it` is of, away from it.
fn try_out(places: &Places, files: &Files, it: &Rehearsal) -> Result<Rehearsed, String> {
    let stage = places.kept.join(STAGE);
    let _ = fs::remove_dir_all(&stage);
    let done = files::write(&stage.join("mods").join(&it.of), files).and_then(|()| {
        rehearse(&places.layers, &stage, it)
            .map_err(|error| format!("{}: {error}", stage.display()))
    });
    let _ = fs::remove_dir_all(&stage);
    done
}

fn look(
    shared: &Shared,
    job: &Job,
    chat: String,
    mut it: Rehearsal,
    error: &str,
) -> Result<Value, Refused> {
    let work = Arc::clone(&lock(shared).versions.work);
    let held = work.lock().unwrap_or_else(PoisonError::into_inner);
    let files = files::read(&job.folder())?.ok_or("this chat has no window yet")?;
    let whole = fault(&job.window, &files, None);
    let this = fault(&job.window, &files, Some(error));
    let repair = {
        let state = lock(shared);
        let mends = &state.versions.mends;
        if mends.left.contains(&whole) || mends.tried.contains(&this) {
            return Err("that was tried already".into());
        }
        let window = state.versions.windows.get(&job.window);
        window.and_then(|window| {
            let current = window.list.iter().find(|v| v.id == window.current)?;
            Some((current.id.clone(), current.mended.clone()?))
        })
    };
    let sees = |it: &Rehearsal| -> Result<bool, String> {
        let seen = try_out(&job.places, &files, it)?;
        Ok(seen.errors.iter().any(|seen| seen == error))
    };
    let mut fails = sees(&it)?;
    if !fails {
        // It may break only as the app starts.
        it.relaunched = true;
        fails = sees(&it)?;
    }
    // The repair is to blame only for what fails with it, and did not before.
    if fails
        && let Some((current, before)) = repair
        && job.files_of(&current).is_ok_and(|kept| kept == files)
        && let Ok(earlier) = job.files_of(&before)
        && did_better(&job.places, &earlier, &it)?
    {
        drop(held);
        return Ok(take_back(shared, job, &chat, &before)?);
    }
    let mut state = lock(shared);
    // `mends_full` may be another now, which says when to ask again.
    state.dirty = true;
    // Taking one back asks nobody, so only what follows has a limit.
    if fails {
        state.versions.mends.may_start(now_ms()).map_err(again)?;
    }
    // Whatever comes of it, once is enough.
    state.versions.mends.seen_to(this);
    state.unsaved = true;
    if !fails {
        return Err("it does not break that way on its own".into());
    }
    let ask = prompt(
        &files,
        &outside::redacted(error, &files, &it),
        it.msg.is_some(),
    )?;
    let mends = &mut state.versions.mends;
    mends.started.push_back(now_ms());
    mends.cases += 1;
    let id = format!("{:x}-{}", now_ms(), mends.cases);
    mends.under_way(Case {
        id: id.clone(),
        chat,
        files,
        it,
        ask: ask.clone(),
        tries: 0,
    });
    Ok(json!({ "case": id, "ask": ask }))
}

/// Whether the window can be `earlier` again, where `it` breaks it now: that
/// draws, and as it goes in keeps all the user did.
fn did_better(places: &Places, earlier: &Files, it: &Rehearsal) -> Result<bool, String> {
    let reloaded = Rehearsal {
        relaunched: false,
        ..it.clone()
    };
    let seen = try_out(places, earlier, &reloaded)?;
    if !seen.errors.is_empty() || lost(&it.copy, &it.state, &seen.state).is_some() {
        return Ok(false);
    }
    if let Some(after) = &seen.after
        && dropped(&seen.state, after).is_some()
    {
        return Ok(false);
    }
    Ok(!it.relaunched || try_out(places, earlier, it)?.errors.is_empty())
}

/// A repair broke the window: it is again what it was, for good.
fn take_back(shared: &Shared, job: &Job, chat: &str, before: &str) -> Result<Value, String> {
    let mut writing = None;
    let kept = change(shared, job, &super::Now::default(), |job, window, files| {
        let current = window.list.iter().find(|v| v.id == window.current);
        if current.and_then(|v| v.mended.as_deref()) != Some(before) {
            return Err("the window changed meanwhile".to_owned());
        }
        let earlier = job.files_of(before)?;
        writing = Some(still(shared, chat)?);
        files::write(&job.folder(), &earlier)?;
        before.clone_into(&mut window.current);
        Ok([files, &earlier].map(|files| fault(&job.window, files, None)))
    })?;
    let mut state = lock(shared);
    state.versions.mends.left.extend(kept);
    state.unsaved = true;
    tell_agent(
        &mut state,
        chat,
        "The app took back a repair it had made to your window, so its files are as they were \
         before it.",
    );
    Ok(json!({ "reverted": true }))
}

/// What the window keeps once it is `version` again, which has `files`. One that
/// undoes a repair changes the code alone: what the user did since stays, and
/// those files are left as they are, however they fail.
pub(super) fn state_after(
    shared: &Shared,
    (job, window): (&Job, &super::Window),
    now: &super::Now,
    (version, files): (&str, &Files),
) -> Option<Value> {
    let current = window.list.iter().find(|v| v.id == window.current);
    if current.and_then(|v| v.mended.as_deref()) != Some(version) {
        return job.state_of(version);
    }
    let mut state = lock(shared);
    let left = fault(&job.window, files, None);
    state.versions.mends.left.insert(left);
    state.unsaved = true;
    now.state.clone().or_else(|| job.state_of(version))
}

/// What the agent is asked. What the window keeps is not in it.
fn prompt(files: &Files, error: &str, on_message: bool) -> Result<String, String> {
    let mut ask = String::from("A window of the app stopped working");
    ask.push_str(if on_message {
        ", as the user did something in it.\n\n"
    } else {
        ".\n\n"
    });
    let _ = write!(ask, "The error:\n{error}\n");
    sources(ask, files)
}

fn sources(mut ask: String, files: &Files) -> Result<String, String> {
    let mut size = 0;
    for (name, bytes) in files.iter().filter(|(name, _)| is_luau(name)) {
        let source = std::str::from_utf8(bytes).map_err(|_| format!("{name} is not text"))?;
        size += source.len();
        if size > MAX_SOURCE {
            return Err("the window is too large to repair".to_owned());
        }
        let _ = write!(ask, "\n===== {name} =====\n{source}\n");
    }
    Ok(ask)
}

fn is_luau(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, end)| end == "luau")
}

/// Why an answer is not used, and whether another may be.
struct Refused {
    why: String,
    again: bool,
}

impl From<&str> for Refused {
    fn from(why: &str) -> Self {
        why.to_owned().into()
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self { why, again: false }
    }
}

fn again(why: impl Into<String>) -> Refused {
    Refused {
        why: why.into(),
        again: true,
    }
}

/// Whether `files` end what broke and leave what the user did: as the window
/// gets them, its files changing while it is drawn, and at the next launch
/// (`relaunched`), as `init` may do another thing there.
fn drawn_well(
    places: &Places,
    original: &Files,
    rehearsal: &Rehearsal,
    files: &Files,
    relaunched: bool,
) -> Result<(), Refused> {
    let it = Rehearsal {
        relaunched,
        ..rehearsal.clone()
    };
    let mut keeps = it.state.clone();
    let mut known = Vec::new();
    if relaunched {
        // What the window itself starts over at a launch, or fails at then, is
        // not the repair's doing.
        let was = try_out(places, original, &it)?;
        for (part, was) in &was.state {
            if let Some(kept) = keeps.get_mut(part) {
                *kept = still_there(kept, was);
            }
        }
        if !rehearsal.relaunched {
            known = was.errors;
        }
    }
    let when = if relaunched {
        " as the app starts"
    } else {
        ""
    };
    let done = try_out(places, files, &it)?;
    if done.errors.iter().any(|error| !known.contains(error)) {
        let errors = done.errors.join("\n");
        return Err(again(format!(
            "With those edits it still fails{when}:\n{errors}"
        )));
    }
    if let Some(lost) = lost(&it.copy, &keeps, &done.state) {
        return Err(again(format!(
            "With those edits it forgets what the user did{when}: `{lost}` of its state is gone or \
             another."
        )));
    }
    if let Some(after) = &done.after
        && let Some(field) = dropped(&done.state, after)
    {
        return Err(again(format!(
            "With those edits what the user did takes `{field}` out of its state."
        )));
    }
    Ok(())
}

fn attempt(shared: &Shared, job: &Job, case: &Case, answer: &str) -> Result<Value, Refused> {
    let files = edited(&case.files, answer).map_err(again)?;
    if let Some(name) = outside::reaches(&case.files, &files) {
        return Err(again(format!(
            "Those edits reach what the window did not: `{name}`. A repair may not."
        )));
    }
    {
        let work = Arc::clone(&lock(shared).versions.work);
        let _work = work.lock().unwrap_or_else(PoisonError::into_inner);
        drawn_well(&job.places, &case.files, &case.it, &files, false)?;
        drawn_well(&job.places, &case.files, &case.it, &files, true)?;
    }
    let now = super::Now {
        state: Some(to_json(&Data::Map(case.it.state.clone()))),
        sketch: None,
    };
    // Until the agent's next prompt says that the files are others.
    let mut writing = None;
    let replaced = change(shared, job, &now, |job, window, current| {
        if *current != case.files {
            return Err("the window changed meanwhile".to_owned());
        }
        writing = Some(still(shared, &case.chat)?);
        let replaced = window.current.clone();
        job.add(window, &files, TITLE, &super::Now::default())?;
        if let Some(version) = window.list.last_mut() {
            version.mended = Some(replaced.clone());
        }
        files::write(&job.folder(), &files)?;
        Ok(replaced)
    })?;
    let mut state = lock(shared);
    state.versions.mends.running.retain(|one| one.id != case.id);
    tell_agent(
        &mut state,
        &case.chat,
        "The app repaired an error in your window by itself, so the files in your working folder \
         are not as you last wrote them. Read them again before you change them.",
    );
    let version = state.versions.windows.get(&job.window);
    Ok(json!({
        "chat": case.chat, "mod": job.window, "title": TITLE,
        "version": version.map(|window| &window.current), "replaced": replaced,
    }))
}

/// Where what the parts of `copy` kept `before` is not all there `after`. The
/// mod's other parts are not drawn away from the window, and start as new.
fn lost(
    copy: &str,
    before: &BTreeMap<String, Data>,
    after: &BTreeMap<String, Data>,
) -> Option<String> {
    let copy = format!("#{copy}");
    let own = |part: &str| {
        part.strip_prefix(&copy)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    // A part it does not draw now keeps what it had, saved. One drawn that
    // keeps nothing is there as `Nil`.
    before
        .iter()
        .filter(|(part, _)| own(part))
        .find_map(|(part, kept)| missing(kept, after.get(part)?, ""))
        .map(|path| {
            if path.is_empty() {
                "all".into()
            } else {
                path
            }
        })
}

/// What of `before` is there `after`, with `Nil` for what is not.
fn still_there(before: &Data, after: &Data) -> Data {
    match (before, after) {
        (Data::Map(before), Data::Map(after)) => {
            let there = before.iter().map(|(key, value)| {
                let after = after.get(key).unwrap_or(&Data::Nil);
                (key.clone(), still_there(value, after))
            });
            Data::Map(there.collect())
        },
        (Data::List(before), Data::List(after)) => {
            let there = before.iter().enumerate();
            let there = there
                .map(|(index, value)| still_there(value, after.get(index).unwrap_or(&Data::Nil)));
            Data::List(there.collect())
        },
        _ if missing(before, after, "").is_none() => before.clone(),
        _ => Data::Nil,
    }
}

/// The path in `before` of a value that `after` has not: more may be there,
/// and a number may be written as text or back.
fn missing(before: &Data, after: &Data, path: &str) -> Option<String> {
    let at = |key: &str| {
        if path.is_empty() {
            key.to_owned()
        } else {
            format!("{path}.{key}")
        }
    };
    match (before, after) {
        (Data::Nil, _) => None,
        // An empty table is a list or a map alike.
        (Data::Map(before), Data::Map(_) | Data::List(_)) if before.is_empty() => None,
        (Data::List(before), Data::Map(_) | Data::List(_)) if before.is_empty() => None,
        (Data::Map(before), Data::Map(after)) => before.iter().find_map(|(key, value)| {
            missing(value, after.get(key).unwrap_or(&Data::Nil), &at(key))
        }),
        (Data::List(before), Data::List(after)) => {
            before.iter().enumerate().find_map(|(index, value)| {
                let there = after.get(index).unwrap_or(&Data::Nil);
                missing(value, there, &at(&(index + 1).to_string()))
            })
        },
        _ if before == after => None,
        // Two texts that differ are two values, whatever they count.
        (Data::String(_), Data::String(_)) => Some(path.to_owned()),
        _ => match (number(before), number(after)) {
            (Some(one), Some(other)) if one == other => None,
            _ => Some(path.to_owned()),
        },
    }
}

/// The number that `value` is, or is the text of. Not of text that says more
/// than its number does: an id such as `00123`, or one too long to be exact.
fn number(value: &Data) -> Option<f64> {
    let Data::String(text) = value else {
        return to_json(value)
            .as_f64()
            .filter(|number| number.abs() < EXACT);
    };
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, part) = digits.split_once('.').unwrap_or((digits, "0"));
    let all = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let plain = all(whole) && all(part) && (whole == "0" || !whole.starts_with('0'));
    if !plain || whole.len() + part.len() > EXACT_DIGITS {
        return None;
    }
    text.parse().ok()
}

/// A field that a part had `before` a message and has no more `after` it, or
/// `all` of it. What is in a field may go: the message may be to remove it.
fn dropped(before: &BTreeMap<String, Data>, after: &BTreeMap<String, Data>) -> Option<String> {
    before.iter().find_map(|(part, kept)| {
        let now = after.get(part)?;
        let Data::Map(kept) = kept else {
            return (*kept != Data::Nil && *now == Data::Nil).then(|| "all".to_owned());
        };
        kept.iter()
            .find(|(key, value)| {
                **value != Data::Nil && now.get(key).is_none_or(|now| *now == Data::Nil)
            })
            .map(|(key, _)| key.clone())
    })
}

/// `files` with the edits in `answer`, each
/// ```text
/// EDIT main.luau
/// <<<<<<<
/// lines there now
/// =======
/// what replaces them
/// >>>>>>>
/// ```
fn edited(files: &Files, answer: &str) -> Result<Files, String> {
    let mut files = files.clone();
    let mut lines = answer.lines();
    let mut count = 0;
    let whole = |files: &Files| -> usize {
        let sources = files.iter().filter(|(name, _)| is_luau(name));
        sources
            .map(|(_, bytes)| bytes.split(|byte| *byte == b'\n').count())
            .sum()
    };
    let before = whole(&files);
    while let Some(line) = lines.next() {
        let Some(name) = line.trim().strip_prefix("EDIT ") else {
            continue;
        };
        let name = name.trim().trim_matches('`');
        if lines.next().map(str::trim_end) != Some("<<<<<<<") {
            return Err(format!("`EDIT {name}` needs a line of <<<<<<< after it"));
        }
        let mut until = |mark: &str| -> Result<String, String> {
            let mut part = Vec::new();
            for line in lines.by_ref() {
                if line.trim_end() == mark {
                    return Ok(part.join("\n"));
                }
                part.push(line);
            }
            Err(format!("an edit of `{name}` has no line of {mark}"))
        };
        let (old, new) = (until("=======")?, until(">>>>>>>")?);
        let bytes = files
            .get(name)
            .filter(|_| is_luau(name))
            .ok_or_else(|| format!("there is no file `{name}`"))?;
        let source = String::from_utf8_lossy(bytes).into_owned();
        if old.trim().is_empty() || source.matches(&old).count() != 1 {
            return Err(format!(
                "the lines an edit of `{name}` replaces must be in it, exactly and once:\n{old}"
            ));
        }
        files.insert(name.to_owned(), source.replacen(&old, &new, 1).into_bytes());
        count += 1;
        if count > MAX_EDITS {
            return Err(format!("more than {MAX_EDITS} edits"));
        }
    }
    if count == 0 {
        return Err("there is no edit in that answer".to_owned());
    }
    if whole(&files) + before / MOST_CUT < before {
        return Err("those edits take out too much of the window: repair it instead".to_owned());
    }
    Ok(files)
}

/// The folders the app runs on, the lowest first.
pub(super) fn layers(editable: &moonframe_providers::Editable) -> Vec<PathBuf> {
    let layers = editable.layers.iter();
    layers
        .filter(|(role, _)| !role.starts_with("entry:"))
        .map(|(_, folder)| folder.clone())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
