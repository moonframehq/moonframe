//! A chat's program over its life: started on a thread, started again on the
//! agent's session, and ended.

use {
    crate::{
        Chat, Chats, Phase, attach, end_chat, history::Ask, lock, missing, place, program,
        recording, remote, versions,
    },
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::Arc,
        thread,
    },
};

impl Chat {
    /// Whether its agent has the server `name`, or may: a program that has
    /// not started yet has still to say which it takes.
    pub(crate) fn may_have(&self, name: &str) -> bool {
        matches!(self.phase, Phase::Starting) || self.given.iter().any(|one| one == name)
    }
}

/// `cwd` when no link is in it, for a chat from before its folder was kept:
/// its agent ran, and may have put a link to another in its place.
fn unlinked(cwd: &Path) -> Option<PathBuf> {
    cwd.canonicalize().ok().filter(|real| real == cwd)
}

impl Chats {
    /// Starts the chat's program on a thread, then attaches to it.
    pub(crate) fn launch(
        &mut self,
        host: &Handle,
        id: &str,
        agent: &str,
        cwd: &Path,
        load: Option<String>,
        numbered: bool,
    ) {
        let Some(program) = self.program.clone() else {
            let mut state = lock(&self.state);
            if let Some(chat) = state.chat_mut(id) {
                chat.phase = Phase::Failed("sheprd-acp is not installed".to_owned());
            }
            return;
        };
        let shared = Arc::clone(&self.state);
        let host = host.clone();
        let launched = id;
        let (fresh, thread_id) = {
            let state = lock(&shared);
            (
                state.is_warm(id) || state.chat(id).is_some_and(|chat| chat.fresh),
                state.chat(id).and_then(|chat| chat.thread_id),
            )
        };
        let (id, agent, cwd, path) = (
            id.to_owned(),
            agent.to_owned(),
            cwd.to_owned(),
            self.path.clone(),
        );
        let scripted = agent == recording::AGENT;
        let log = self.store.as_ref().filter(|_| !scripted).and_then(|store| {
            let dir = store.parent()?.join("logs");
            std::fs::create_dir_all(&dir).ok()?;
            Some(dir.join(format!("{id}.log")))
        });
        let fixture = self.fixture.clone().filter(|_| scripted);
        let asks = self.asks;
        // The mod its agent writes, for the tools that speak for it.
        let window = moonframe_providers::editable()
            .and_then(|editable| place::window(&cwd, editable))
            .and_then(|window| Some(window.file_name()?.to_str()?.to_owned()));
        // A session that continues keeps its own.
        let settings = match load {
            Some(_) => None,
            None => lock(&self.state)
                .chat(&id)
                .and_then(|chat| chat.settings.as_ref().map(|s| s.encoded.clone())),
        };
        #[cfg(unix)]
        let scheduler = self
            .scheduler
            .as_ref()
            .filter(|_| {
                !scripted
                    && window.is_some()
                    && lock(&shared).chat(&id).is_some_and(|c| c.owner == "shell")
            })
            .map(|b| b.home.clone());
        let spawned = thread::Builder::new()
            .name("chat-start".to_owned())
            .spawn(move || {
                let cancelled = || {
                    let state = lock(&shared);
                    state.chat(&id).is_none() || (scripted && state.detached)
                };
                let caller = format!("chat:{id}");
                let servers = moonframe_providers::mcp::for_window(
                    window.as_deref(),
                    Some(&caller),
                    &agent,
                    numbered,
                );
                #[cfg(unix)]
                let servers = {
                    let mut servers = servers;
                    if let Some(home) = scheduler {
                        match home.offer(&id) {
                            Ok(Some(server)) => servers.push(server),
                            Ok(None) => {},
                            Err(error) => tracing::warn!("chat: cannot offer schedules: {error}"),
                        }
                    }
                    servers
                };
                let mut birth = None;
                let started = program::spawn(
                    &program::Spawn {
                        program: &program,
                        fixture: fixture.as_deref(),
                        agent: &agent,
                        cwd: &cwd,
                        load: load.as_deref(),
                        thread_id,
                        settings: settings.as_deref(),
                        asks,
                        path: &path,
                        log: log.as_deref(),
                        // No run of the app's: the server stamps its own.
                        mcp_servers: &servers,
                    },
                    |pid| {
                        if fresh
                            && !scripted
                            && servers.iter().any(|s| s["name"] == moonframe_env::SERVER)
                        {
                            birth = moonframe_env::signing_birth(pid);
                        }
                        if !lock(&shared).keeps_process(&id) {
                            return;
                        }
                        let process = program::Process::of(pid);
                        let mut state = lock(&shared);
                        if let Some(warm) = &mut state.warm
                            && warm.chat.id == id
                        {
                            warm.process = process;
                        } else if let Some(chat) = state.chat_mut(&id)
                            && let Some(tie) = &mut chat.quiet
                        {
                            tie.program = process;
                        } else {
                            return;
                        }
                        state.unsaved = true;
                        host.wake();
                    },
                    cancelled,
                );
                // Asked before the lock is taken, as it runs the program.
                let started = started.map_err(|error| {
                    if scripted {
                        return error;
                    }
                    missing::why(error, &agent, &program, &path, log.as_deref(), &cancelled)
                });
                let mut state = lock(&shared);
                // Closed meanwhile, or the provider is gone: nothing would
                // know of the program, so it ends.
                let detached = state.detached;
                let Some(chat) = state.chat_mut(&id).filter(|_| !detached) else {
                    if let Ok(started) = started {
                        program::end(started.pid);
                    }
                    return;
                };
                match started {
                    Ok(program::Started {
                        pid,
                        endpoint,
                        given,
                        sheprds,
                    }) => {
                        chat.signing_birth = birth;
                        (chat.given, chat.sheprds) = (given, sheprds);
                        chat.pid = Some(pid);
                        chat.endpoint = Some(endpoint.clone());
                        chat.phase = Phase::Reconnecting;
                        state.unsaved |= !scripted;
                        state.touch(&id);
                        drop(state);
                        attach(shared, host, id, endpoint);
                    },
                    Err(error) => {
                        chat.phase = Phase::Failed(error.clone());
                        chat.drop_waiting();
                        state.settle(&host, &id, &error);
                        state.touch(&id);
                    },
                }
            });
        match spawned {
            Ok(starting) if scripted => {
                self.awaited_starts.retain(|thread| !thread.is_finished());
                self.awaited_starts.push(starting);
            },
            Ok(starting) => {
                let mut state = lock(&self.state);
                if let Some(warm) = &mut state.warm
                    && warm.chat.id == launched
                {
                    warm.starting = Some(starting);
                } else if state
                    .chat(launched)
                    .is_some_and(|chat| chat.quiet.is_some())
                {
                    self.quiet_starts.retain(|thread| !thread.is_finished());
                    self.quiet_starts.push(starting);
                }
            },
            Err(error) => tracing::warn!("chat: cannot start a chat: {error}"),
        }
    }

    pub(crate) fn resume(
        &mut self,
        host: &Handle,
        owner: &str,
        id: &str,
    ) -> Result<Option<Value>, String> {
        let (agent, cwd, session, there) = {
            let mut state = lock(&self.state);
            state.require_moltis_if_local(id)?;
            let keeps = state.history.on();
            let chat = state
                .chat_mut(id)
                .filter(|chat| chat.owner == owner)
                .ok_or_else(|| "no such chat".to_owned())?;
            if !matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_)) {
                return Err("the chat is still running".to_owned());
            }
            if chat.restarts() {
                return Err("the chat is starting again already".to_owned());
            }
            if chat.agent == "moltis" && chat.session.as_deref().is_none_or(str::is_empty) {
                return Err("No saved Lumen session. Start a new chat to continue.".into());
            }
            if let Some(why) = chat.lost().filter(|_| keeps) {
                chat.phase = Phase::Failed(why.clone());
                state.dirty = true;
                return Err(why);
            }
            if keeps {
                chat.hold_words();
            }
            chat.signing_birth = None;
            chat.fresh &= chat.past.branch_prefix.is_some();
            chat.phase = Phase::Starting;
            chat.cursor = None;
            (
                chat.agent.clone(),
                PathBuf::from(&chat.cwd),
                chat.session.clone(),
                chat.host.is_some(),
            )
        };
        if there {
            self.launch_there(host, id, session);
            return Ok(Some(json!({ "chat": id })));
        }
        let folder = unlinked(&cwd);
        if let Some(chat) = lock(&self.state).chat_mut(id)
            && chat.folder.is_none()
        {
            chat.folder = folder;
        }
        self.launch(host, id, &agent, &cwd, session, false);
        Ok(Some(json!({ "chat": id })))
    }

    pub(crate) fn close(
        &mut self,
        host: &Handle,
        (from, owner): (&str, &str),
        id: &str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let kept = {
            let state = lock(&self.state);
            if !(state.chats.iter()).any(|chat| chat.id == id && chat.owner == owner) {
                return Err("no such chat".to_owned());
            }
            state.history.on()
        };
        let ask = kept.then(|| Ask::of(host, (from, owner), "close", message));
        self.end(host, id, ask);
        // With a history, answered once the chat is gone from that too.
        Ok((!kept).then(|| json!({ "chat": id })))
    }

    /// Ends the chat `id` and forgets it; `ask` is answered once the history,
    /// where there is one, forgot it too, also when the chat is gone already.
    pub(crate) fn end(&mut self, host: &Handle, id: &str, ask: Option<Ask>) {
        let mut state = lock(&self.state);
        let Some(at) = state.chats.iter().position(|chat| chat.id == id) else {
            // The history let it go meanwhile (`retention`).
            state.history.forget(id, ask);
            return;
        };
        state.stop_sharing(id);
        let mut chat = state.chats.remove(at);
        chat.closing = true;
        state.settle(host, id, "the chat was closed");
        state.kept.forget(id);
        state.pokes.forget(id);
        state.history.forget(id, ask);
        state.unsaved |= chat.agent != recording::AGENT;
        state.dirty = true;
        state.leave(&chat);
        drop(state);
        remote::go_on(&self.state);
        versions::closed(&self.state, &[(chat.id.clone(), chat.cwd.clone())]);
        end_chat(&mut chat);
        #[cfg(unix)]
        if let Some(b) = &self.scheduler {
            b.forget(id)
        }
        if self
            .output_cache
            .as_ref()
            .is_some_and(|cached| cached.chat_id() == id)
        {
            self.output_cache = None;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::history};

    #[test]
    fn a_chat_may_have_a_server_until_its_program_says_which_it_took() {
        let mut chat = Chat {
            id: "new".to_owned(),
            owner: "chat".to_owned(),
            agent: "claude".to_owned(),
            cwd: "/".to_owned(),
            folder: None,
            created: 0,
            pid: None,
            signing_birth: None,
            endpoint: None,
            session: None,
            thread_id: None,
            phase: Phase::Starting,
            context: None,
            fresh: true,
            validation: None,
            settings: None,
            given: Vec::new(),
            sheprds: false,
            transcript: None,
            output_revisions: Default::default(),
            opened: Default::default(),
            cursor: None,
            writer: None,
            held: Vec::new(),
            closing: false,
            favorite: false,
            quiet: None,
            host: None,
            past: history::Past::default(),
            ran: Default::default(),
        };
        assert!(chat.may_have("moonframe-ssh"));
        chat.phase = Phase::Reconnecting;
        assert!(!chat.may_have("moonframe-ssh"));
        chat.given = vec!["moonframe-ssh".to_owned()];
        assert!(chat.may_have("moonframe-ssh"));
    }

    #[cfg(unix)]
    #[test]
    fn a_chat_that_ran_before_is_in_no_folder_a_link_leads_to() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("work")).unwrap();
        assert_eq!(unlinked(&root.join("work")), Some(root.join("work")));
        std::os::unix::fs::symlink(root.join("work"), root.join("other")).unwrap();
        assert_eq!(unlinked(&root.join("other")), None);
        assert_eq!(unlinked(&root.join("none")), None);
    }
}
