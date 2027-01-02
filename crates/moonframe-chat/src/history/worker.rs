//! The thread that has the database: it keeps what is said and answers what
//! mods ask, in the order it was asked.

use {
    super::{
        Ask, Job, Loaded, Wake, claude,
        db::{Db, Fault, Record, Result, time},
        pages::{self, Now, Place},
        past::Stands,
        retention::Keep,
        save::Words,
        span::Span,
    },
    crate::{
        Chat, Phase, Shared, keep, lock, now_ms, recording,
        remote::{self, Host},
        versions, wake,
    },
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        collections::{HashSet, VecDeque},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{Receiver, RecvTimeoutError},
        },
        time::{Duration, Instant},
    },
};

/// How long nothing must happen before what deleted chats left is cleared.
const IDLE: Duration = Duration::from_secs(5);
/// How long after words were not kept they are tried again.
const RETRY: Duration = Duration::from_secs(5);
/// How often lists hear of chats from before the history as they are read.
const PACE: Duration = Duration::from_millis(500);

pub(super) struct Worker {
    pub(super) db: Db,
    pub(super) shared: Shared,
    pub(super) host: Handle,
    /// The app is closing: nothing long starts any more.
    pub(super) stop: Arc<AtomicBool>,
    /// Counts from when it started, so that no two launches share one.
    pub(super) revision: u64,
    /// Changes only after a removal commits, including retention sweeps.
    pub(super) deletions: u64,
    /// Something a list shows changed since `app.chat.history` last did.
    pub(super) changed: bool,
    pub(super) purge: bool,
    /// Words the database did not take, oldest first, tried again until it
    /// does: no chat leaves memory meanwhile.
    pub(super) unkept: Vec<Words>,
    /// The chats' records, where it did not take those.
    pub(super) unrecorded: Option<Vec<Record>>,
    /// Chats it did not delete, though it was asked to.
    pub(super) undeleted: Vec<String>,
    /// Chats deleted since launch, which what was sent before they were must
    /// not bring back.
    pub(super) deleted: HashSet<String>,
    /// Chats and their Claude sessions, still to be read.
    pub(super) unheard: Vec<(i64, String)>,
}

impl Worker {
    pub(super) fn run(mut self, jobs: &Receiver<Job>) {
        let mut waiting = VecDeque::new();
        let mut told = Instant::now();
        loop {
            waiting.extend(jobs.try_iter());
            let job = match waiting.pop_front() {
                Some(job) => job,
                None => {
                    if self.unheard.is_empty() || told.elapsed() > PACE {
                        self.tell();
                        told = Instant::now();
                    }
                    if !self.stop.load(Ordering::Relaxed)
                        && let Some((n, session)) = self.unheard.pop()
                    {
                        let heard = self.hear(n, &session);
                        self.log(heard);
                        continue;
                    }
                    let next = if self.fails() {
                        jobs.recv_timeout(RETRY)
                    } else if self.purge {
                        jobs.recv_timeout(IDLE)
                    } else {
                        jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };
                    match next {
                        Ok(job) => job,
                        Err(RecvTimeoutError::Timeout) if self.fails() => {
                            self.keep(now_ms());
                            continue;
                        },
                        Err(RecvTimeoutError::Timeout) => {
                            self.purge = false;
                            let purged = self.db.purge().and_then(|()| self.db.set("purge", 0));
                            self.log(purged);
                            continue;
                        },
                        Err(RecvTimeoutError::Disconnected) => {
                            if self.fails() {
                                self.keep(now_ms());
                            }
                            return;
                        },
                    }
                },
            };
            if !replaced(&job, &waiting) {
                self.work(job);
            }
        }
    }

    /// Logs a failure, after which the chats go on.
    fn log(&self, result: Result<()>) {
        if let Err(error) = result {
            tracing::warn!("chat: {error}");
        }
    }

    /// Whether something the chats sent is not kept yet.
    fn fails(&self) -> bool {
        self.unrecorded.is_some() || !self.unkept.is_empty() || !self.undeleted.is_empty()
    }

    /// Keeps what is still to be kept: what just came, and what the database
    /// refused before. Nothing else it does says that those are safe.
    pub(super) fn keep(&mut self, now: u64) {
        for chat in std::mem::take(&mut self.undeleted) {
            let deleted = self.forget(&chat);
            self.log(deleted);
        }
        if let Some(mut records) = self.unrecorded.take() {
            records.retain(|record| !self.deleted.contains(&record.id));
            let kept = self.db.whole(|db| {
                let mut changed = false;
                for record in &records {
                    changed |= db.record(record, now)?;
                }
                Ok(changed)
            });
            self.changed |= *kept.as_ref().unwrap_or(&false);
            if kept.is_err() {
                self.unrecorded = Some(records);
            }
            self.log(kept.map(|_| ()));
        }
        for words in std::mem::take(&mut self.unkept) {
            if self.deleted.contains(&words.record.id) {
                continue;
            }
            let saved = self.db.save(&words, now);
            self.changed = true;
            if saved.is_err() {
                self.unkept.push(words);
            }
            self.log(saved);
        }
        lock(&self.shared).history.failing = self.fails();
    }

    /// Deletes a chat the user closed, now or once the database lets it.
    fn forget(&mut self, chat: &str) -> Result<()> {
        // One that was never kept is gone already, and stays so.
        self.deleted.insert(chat.to_owned());
        let found = self
            .db
            .one("SELECT n FROM chats WHERE id = ?", [chat], |row| {
                row.get::<_, i64>(0)
            });
        let deleted = found.and_then(|n| n.map_or(Ok(()), |n| self.delete(&[n])));
        if deleted.is_err() {
            self.undeleted.push(chat.to_owned());
        }
        lock(&self.shared).history.failing = self.fails();
        deleted.map_err(|fault| {
            format!("This chat could not be deleted yet, and will be tried again: {fault}").into()
        })
    }

    pub(super) fn work(&mut self, job: Job) {
        let now = now_ms();
        match job {
            Job::Ask(ask) => {
                let answer = self.answer(&ask, now);
                // Known to lists before the one who asked hears it is done.
                self.tell();
                let answer = match answer {
                    Ok(None) => return,
                    Ok(Some(answer)) => Ok(answer),
                    Err(fault) => Err(fault.to_string()),
                };
                ask.answer(&self.host, answer);
            },
            Job::Records(records) => {
                // An older one says something only of a chat not among them.
                let mut all = self.unrecorded.take().unwrap_or_default();
                all.retain(|older| !records.iter().any(|record| record.id == older.id));
                all.extend(records);
                self.unrecorded = Some(all);
                self.keep(now);
            },
            Job::Save(words) => {
                // What was refused before may have a start this one lacks, as
                // its agent lets go of that: they are kept as one.
                let id = &words.record.id;
                let older = self.unkept.iter().position(|older| older.record.id == *id);
                let words = match older {
                    Some(at) => self.unkept.remove(at).then(*words),
                    None => *words,
                };
                self.unkept.push(words);
                self.keep(now);
            },
            Job::Working => self.changed = true,
            Job::Seen(chat) => {
                let read = self
                    .db
                    .run("UPDATE chats SET unread = 0 WHERE id = ? AND unread = 1", [
                        chat,
                    ]);
                self.changed |= matches!(read, Ok(1..));
                self.log(read.map(|_| ()));
            },
            Job::Delete(chat, ask) => {
                let deleted = self.forget(&chat);
                self.tell();
                if let Some(ask) = ask {
                    let answer = match &deleted {
                        Ok(()) => Ok(json!({ "chat": chat })),
                        Err(fault) => Err(fault.to_string()),
                    };
                    ask.answer(&self.host, answer);
                }
                self.log(deleted);
            },
            Job::Fill(chat) => {
                let words = self.find(&chat).and_then(|n| self.db.messages(n));
                if let Ok(words) = words {
                    let mut state = lock(&self.shared);
                    let mut chats = state.chats.iter_mut();
                    let changed = chats
                        .find(|found| found.id == chat)
                        .is_some_and(|chat| chat.recall(words));
                    state.dirty |= changed;
                    drop(state);
                    if changed {
                        self.host.wake();
                    }
                }
            },
            Job::Load(chat) => {
                let loaded = if self.deleted.contains(&chat) {
                    Ok(false)
                } else {
                    // At once, or it could leave memory again as it comes.
                    self.load(&chat, |state| {
                        state.history.loaded.push((chat.clone(), Loaded::Here));
                    })
                };
                let missed = match &loaded {
                    Ok(true) => None,
                    Ok(false) => Some(Loaded::Gone),
                    Err(_) => Some(Loaded::Failed),
                };
                if let Some(missed) = missed {
                    lock(&self.shared).history.loaded.push((chat, missed));
                }
                self.log(loaded.map(drop));
                self.host.wake();
            },
            Job::Launch => {
                let launched = self.launch(now);
                self.log(launched);
            },
            Job::Day => {
                // Today's chats are yesterday's.
                self.changed = true;
                let swept = self.sweep_due(now);
                self.log(swept);
            },
        }
    }

    fn launch(&mut self, now: u64) -> Result<()> {
        self.changed = true;
        self.purge = self.db.setting("purge")? == Some(1);
        self.sweep_due(now)?;
        self.unheard = self.db.all(
            "SELECT n, session FROM chats
             WHERE heard = 0 AND agent = 'claude' AND session IS NOT NULL ORDER BY updated",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(())
    }

    /// Takes in what Claude recorded of a chat from before the history.
    fn hear(&mut self, n: i64, session: &str) -> Result<()> {
        let stop = Arc::clone(&self.stop);
        let Some((said, last)) = claude::said(session, || stop.load(Ordering::Relaxed)) else {
            if !self.stop.load(Ordering::Relaxed) {
                self.db.run("UPDATE chats SET heard = 2 WHERE n = ?", [n])?;
            }
            return Ok(());
        };
        self.changed |= self.db.take(n, &said, last)?;
        Ok(())
    }

    /// Shares `app.chat.history`, when it changed.
    fn tell(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        self.revision += 1;
        match self.db.summary() {
            Ok(mut summary) => {
                summary["revision"] = json!(self.revision);
                let mut state = lock(&self.shared);
                state.history.shared = summary;
                state.dirty = true;
                drop(state);
                self.host.wake();
            },
            Err(error) => tracing::warn!("chat: {error}"),
        }
    }

    fn find(&self, chat: &str) -> Result<i64> {
        let n = self
            .db
            .one("SELECT n FROM chats WHERE id = ?", [chat], |row| row.get(0))?;
        n.ok_or_else(|| "no such chat".into())
    }

    /// Whether no chat `id` is left, here or loaded. One still to be written
    /// is there.
    fn is_gone(&self, id: &str) -> Result<bool> {
        if self.deleted.contains(id) {
            return Ok(true);
        }
        let known = (self.db).one("SELECT 1 FROM chats WHERE id = ?", [id], |row| {
            row.get::<_, i64>(0)
        })?;
        Ok(
            known.is_none()
                && !self.pending().contains(id)
                && lock(&self.shared).chat(id).is_none(),
        )
    }

    fn delete(&mut self, chats: &[i64]) -> Result<()> {
        let gone = self.db.whole(|db| {
            let mut gone: Vec<(String, String)> = Vec::new();
            for n in chats {
                gone.extend(db.one("SELECT id, cwd FROM chats WHERE n = ?", [n], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?);
                db.delete(*n)?;
            }
            db.set("purge", 1)?;
            Ok(gone)
        })?;
        if !gone.is_empty() {
            self.deletions += 1;
            // A sweep has no requesting window. Tell every shell only
            // after the deletion commits, including when a retry succeeds.
            for batch in gone.chunks(128) {
                let ids: Vec<_> = batch.iter().map(|(id, _)| id).collect();
                crate::send(&self.host, "shell", &json!({ "deleted_chats": ids }));
            }
        }
        versions::closed(&self.shared, &gone);
        self.deleted.extend(gone.into_iter().map(|(id, _)| id));
        self.unheard.retain(|(n, _)| !chats.contains(n));
        self.purge = true;
        self.changed = true;
        Ok(())
    }

    /// Deletes what the user's own setting says, unless the clock leapt.
    fn sweep_due(&mut self, now: u64) -> Result<()> {
        let keep = self.db.keep()?;
        if self.db.settled(now)? {
            self.sweep(keep, now)?;
        } else if keep.days > 0 {
            tracing::info!("chat: the clock is far ahead, so no old chat is deleted yet");
        }
        Ok(())
    }

    /// The chats with something still to be kept. The database knows them only
    /// as they were, so none of them is old by what it says.
    fn pending(&self) -> HashSet<String> {
        let records = self.unrecorded.iter().flatten();
        let words = self.unkept.iter().map(|words| &words.record);
        words.chain(records).map(|one| one.id.clone()).collect()
    }

    pub(super) fn sweep(&mut self, keep: Keep, now: u64) -> Result<usize> {
        let old = self.db.old(keep, now, &self.pending())?;
        if old.is_empty() {
            return Ok(0);
        }
        let mut going = Vec::new();
        {
            // Out of the chats loaded first, so none can start meanwhile.
            let mut state = lock(&self.shared);
            for (n, id) in old {
                if !state.is_busy(&id) {
                    state.chats.retain(|chat| chat.id != id);
                    going.push(n);
                }
            }
            state.unsaved = true;
            state.dirty = true;
        }
        self.delete(&going)?;
        Ok(going.len())
    }

    pub(super) fn answer(&mut self, ask: &Ask, now: u64) -> Result<Option<Value>> {
        let message = &ask.message;
        let value = message.get(ask.action).unwrap_or(&Value::Null);
        let named = || {
            let name = value.as_str();
            name.ok_or_else(|| Fault::from(format!("`{}` is a string", ask.action)))
        };
        let on = |key: &str| message.get(key).and_then(Value::as_bool);
        let working = || -> HashSet<String> {
            let state = lock(&self.shared);
            let working = state
                .chats
                .iter()
                .filter(|chat| chat.phase == Phase::Live && chat.past.stands == Stands::Working);
            working.map(|chat| chat.id.clone()).collect()
        };
        let answer = match ask.action {
            "history" => {
                let after = message.get("after").and_then(Value::as_str);
                let place = (
                    Place::read(named()?)?,
                    Span::read(message, now, &chrono::Local)?,
                );
                let now = Now {
                    time: now,
                    working: &working(),
                };
                let mut page = self.db.page(place, after, pages::limit(message), &now)?;
                page["deletions"] = json!(self.deletions);
                page
            },
            "keep_chat" => {
                let id = named()?;
                let gone = self.is_gone(id)?;
                if gone {
                    let mut state = lock(&self.shared);
                    state.kept.forget(id);
                    state.unsaved = true;
                }
                json!({ "chat": id, "gone": gone })
            },
            "read_chat" => {
                let words = message.get("words").and_then(Value::as_str);
                let at = message.get("at").and_then(Value::as_f64);
                let at = at.map(|at| at.max(0.0) as usize);
                (self.db).read_chat(named()?, words.unwrap_or_default(), at)?
            },
            "search" => {
                let place = message.get("folder").and_then(Value::as_str);
                let within = (
                    place.map_or(Ok(Place::All), Place::read)?,
                    Span::read(message, now, &chrono::Local)?,
                );
                let after = message.get("after").and_then(Value::as_str);
                let now = Now {
                    time: now,
                    working: &working(),
                };
                let mut hits =
                    self.db
                        .search(named()?, within, after, pages::limit(message), &now)?;
                hits["seq"] = message.get("seq").cloned().unwrap_or_default();
                hits["deletions"] = json!(self.deletions);
                hits
            },
            "open_past" => {
                if !self.open(named()?, &ask.owner, on("wake") == Some(true))? {
                    return Ok(Some(
                        json!({ "ok": false, "error": "no such chat", "chat": value, "gone": true }),
                    ));
                }
                json!({ "chat": value })
            },
            "favorite" => {
                let on = on("on").ok_or("`on` is true or false")?;
                self.db.favorite(&ask.owner, named()?, on, now)?;
                // A record still to be kept is from before this.
                for record in self.unrecorded.iter_mut().flatten() {
                    if record.id == named()? {
                        record.favorite = on;
                    }
                }
                self.changed = true;
                json!({ "chat": value })
            },
            "close" => {
                let there = self.db.one(
                    "SELECT 1 FROM chats WHERE id = ? AND owner = ?",
                    [named()?, &ask.owner],
                    |_| Ok(()),
                )?;
                there.ok_or("no such chat")?;
                {
                    let mut state = lock(&self.shared);
                    state.kept.forget(named()?);
                    state.unsaved = true;
                }
                self.forget(named()?)?;
                json!({ "chat": value })
            },
            "read" => {
                if value == &Value::Bool(true) {
                    self.db.read_all()?;
                } else {
                    self.db
                        .read(&ask.owner, named()?, on("on").unwrap_or(true))?;
                }
                self.changed = true;
                json!({ "chat": value.as_str() })
            },
            "move" => {
                let folder = match message.get("folder") {
                    Some(Value::Bool(false)) => None,
                    Some(Value::String(name)) => Some(pages::folder(name)?),
                    _ => return Err("`folder` is a folder's id, or false".into()),
                };
                self.db.file(&ask.owner, named()?, folder, now)?;
                self.changed = true;
                json!({ "chat": value })
            },
            "about_chat" => self.db.about(&ask.owner, named()?)?,
            "rename_chat" => {
                let id = named()?;
                let name = message.get("name").and_then(Value::as_str);
                let name = name.ok_or("`name` is a string, empty for none")?;
                let title = self.db.rename(&ask.owner, id, name)?;
                let answer =
                    json!({ "chat": id, "title": title.text(), "named": title.is_given() });
                let mut state = lock(&self.shared);
                if let Some(chat) = state.chat_mut(id) {
                    chat.call(title);
                    state.dirty = true;
                }
                drop(state);
                self.changed = true;
                answer
            },
            "new_folder" => {
                let name = named()?;
                let id = match message.get("chat") {
                    None => self.db.new_folder(name)?,
                    Some(Value::String(chat)) => {
                        self.db.new_folder_of(&ask.owner, chat, name, now)?
                    },
                    Some(_) => return Err("`chat` is a chat's id".into()),
                };
                self.changed = true;
                json!({ "folder": pages::folder_name(id) })
            },
            "rename_folder" => {
                let name = message.get("name").and_then(Value::as_str);
                self.db
                    .rename_folder(pages::folder(named()?)?, name.unwrap_or_default())?;
                self.changed = true;
                json!({ "folder": value })
            },
            "delete_folder" => {
                self.db.delete_folder(pages::folder(named()?)?, now)?;
                self.changed = true;
                json!({ "folder": value })
            },
            "keep_chats" => {
                let keep = Keep::read(value)?;
                if on("confirm") == Some(true) {
                    self.db.set_keep(keep, now)?;
                    self.changed = true;
                    json!({ "deleted": self.sweep(keep, now)? })
                } else {
                    let mut stay = self.pending();
                    stay.extend(lock(&self.shared).busy());
                    json!({ "would_delete": self.db.old(keep, now, &stay)?.len() })
                }
            },
            _ => return Err(format!("unknown action `{}`", ask.action).into()),
        };
        Ok(Some(answer))
    }

    /// Loads the chat `id` for a window that shows it. False where there is
    /// none.
    pub(super) fn open(&self, id: &str, owner: &str, wake: bool) -> Result<bool> {
        self.load(id, |state| {
            state.show(id);
            if wake {
                state.history.wakes.push(Wake {
                    owner: owner.to_owned(),
                    chat: id.to_owned(),
                });
            }
        })
    }

    /// Loads the chat `id` among the others, with what was said in it, and does
    /// `then` before any may leave memory for it. False where there is none.
    fn load(&self, id: &str, then: impl FnOnce(&mut crate::State)) -> Result<bool> {
        let found = self.db.one(
            "SELECT n, owner, agent, cwd, created, session, favorite, asleep,
                coalesce(names.was, title), hosts.id, hosts.name, pinned.folder, names.name,
                unbriefed.chat IS NOT NULL
             FROM chats LEFT JOIN hosts ON hosts.chat = n LEFT JOIN pinned ON pinned.chat = n
                LEFT JOIN unbriefed ON unbriefed.chat = n
                LEFT JOIN names ON names.chat = n
             WHERE chats.id = ?",
            [id],
            |row| {
                let why = if row.get(7)? {
                    wake::ASLEEP
                } else {
                    "the chat had ended"
                };
                let agent: String = row.get(2)?;
                let mut chat = Chat::starting(
                    id.to_owned(),
                    row.get(1)?,
                    moonframe_chat_view::agent_id(&agent).to_owned(),
                    row.get(3)?,
                );
                chat.created = time(row.get(4)?);
                chat.session = row.get(5)?;
                chat.favorite = row.get(6)?;
                chat.unbriefed = row.get(13)?;
                chat.phase = Phase::Ended(why.to_owned());
                chat.past.title = row.get(8)?;
                chat.past.name = row.get(12)?;
                let host: (Option<String>, Option<String>) = (row.get(9)?, row.get(10)?);
                chat.folder = row.get::<_, Option<String>>(11)?.map(Into::into);
                chat.host = host.0.zip(host.1).map(|(id, name)| Host::new(id, name));
                if chat.host.is_some() {
                    chat.endpoint = remote::Place::of(&chat.cwd).and_then(|place| place.endpoint());
                }
                Ok((row.get(0)?, chat))
            },
        )?;
        let Some((n, mut chat)): Option<(i64, Chat)> = found else {
            return Ok(false);
        };
        if chat.agent == "moltis"
            && (chat.host.is_some() != remote::Place::of(&chat.cwd).is_some()
                || chat.host.as_ref().is_some_and(|host| host.id.is_empty()))
        {
            return Err("The saved Lumen computer is missing its identity.".into());
        }
        if chat.agent == "moltis"
            && let Some((profile, thread)) = self.db.one(
                "SELECT profile, thread FROM moltis WHERE chat = ?",
                [n],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )?
        {
            if profile != crate::models::profile() {
                return Err("This Lumen chat belongs to another provider profile.".into());
            }
            chat.thread_id = thread
                .map(|s| s.parse())
                .transpose()
                .map_err(|_| "Invalid saved Lumen thread ID.")?;
        }
        chat.recall(self.db.messages(n)?);
        if chat.host.is_some() {
            chat.show_kept_window();
        }
        let mut state = lock(&self.shared);
        // Asked for twice, it is there already.
        if !state.chats.iter().any(|loaded| loaded.id == id) {
            state.chats.insert(0, chat);
        }
        then(&mut state);
        let most = state.history.keep;
        keep::trim(&mut state, false, most);
        state.unsaved = true;
        state.dirty = true;
        drop(state);
        self.host.wake();
        Ok(true)
    }
}

/// Whether a later search of the same view waits, so nobody reads this one's.
fn replaced(job: &Job, waiting: &VecDeque<Job>) -> bool {
    let Job::Ask(ask) = job else {
        return false;
    };
    ask.action == "search"
        && waiting.iter().any(|later| {
            matches!(later, Job::Ask(later)
                if later.action == "search" && later.from == ask.from && later.to == ask.to)
        })
}

impl crate::State {
    /// Whether the chat `id` runs, a window has it open, or a plugin keeps it:
    /// none goes for being old. Those shared whole for being shown last may.
    pub(super) fn is_busy(&self, id: &str) -> bool {
        self.history.is_open(id)
            || self.kept.has(id)
            || self.chats.iter().any(|chat| {
                chat.id == id && !matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_))
            })
    }

    fn busy(&self) -> HashSet<String> {
        let loaded = self
            .chats
            .iter()
            .filter(|chat| chat.agent != recording::AGENT);
        loaded
            .map(|chat| chat.id.clone())
            .filter(|id| self.is_busy(id))
            .chain(self.kept.chats().map(str::to_owned))
            .collect()
    }
}
