//! The chats' records, saved so the next launch finds them again.

use {
    crate::{
        Chat, Chats, Phase, State, attach, bar::Bar, interface::Interface, kept::Kept, lock,
        program, quick::Quick, quiet, recording, remote, wake, warm,
    },
    herdr_chat_protocol::EndpointId,
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::sync::Arc,
};

impl Chats {
    /// Shutdown can beat the next publish after ACP reports its session.
    /// Preserve identity only. Never serialize held commands or approvals.
    pub(super) fn flush_records(&self, state: &State) {
        if state.unsaved {
            self.save(state);
            state.keep_records();
        }
    }

    pub(crate) fn save(&self, state: &State) {
        let Some(store) = &self.store else {
            return;
        };
        let records: Vec<Value> = state
            .chats
            .iter()
            .filter(|chat| chat.agent != recording::AGENT)
            .map(|chat| {
                json!({
                    "id": chat.id, "owner": chat.owner, "agent": chat.agent, "cwd": chat.cwd,
                    "folder": chat.folder.as_ref().and_then(|folder| folder.to_str()),
                    "created": chat.created, "pid": chat.pid,
                    "endpoint": chat.endpoint.as_ref().map(EndpointId::as_str),
                    "session": chat.session, "thread": chat.thread_id, "favorite": chat.favorite,
                    "branch_prefix": chat.past.branch_prefix,
                    "branch_unsent": chat.past.branch_prefix.is_some() && chat.fresh,
                    "quiet": chat.quiet.as_ref().map(quiet::Tie::record),
                    "given": chat.given, "sheprds": chat.sheprds,
                    "host": chat.host.as_ref().map(remote::Host::record),
                    "ended": match &chat.phase {
                        // Still to wake, if the user never opened it.
                        Phase::Ended(why) => why != wake::ASLEEP,
                        Phase::Failed(_) => true,
                        _ => false,
                    },
                })
            })
            .collect();
        let warm = state.warm.as_ref().map(warm::Warm::record);
        let leaving = state.remote.leaving.iter();
        let leaving: Vec<Value> = leaving.map(remote::Leaving::record).collect();
        if let Some(dir) = store.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let records = json!({
            "profile": crate::models::profile(),
            "chats": records, "warm": warm, "bar": state.bar.shared(), "leaving": leaving,
            "interface": state.interface.shared(),
            "preferred_agent": state.preferred_agent, "recent_agent": state.default_agent.record(),
            "quick": state.quick.record(), "kept": state.kept.record(),
            "mends": state.versions.mends.record(),
            "shown": state.shown.record(|id| state.chats.iter().any(|chat| chat.id == id)),
        });
        if let Err(error) = write_records(store, &records) {
            tracing::warn!("chat: could not save chat identities: {error}");
        }
    }

    /// What the last launch saved; null without one.
    pub(crate) fn saved(&self) -> Result<Value, String> {
        let store = self.store.as_ref();
        let text = store.and_then(|store| std::fs::read_to_string(store).ok());
        let saved: Value = text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        if saved
            .get("profile")
            .is_some_and(|profile| profile != crate::models::profile())
        {
            return Err("These chat records belong to another provider profile.".into());
        }
        for record in saved["chats"].as_array().into_iter().flatten() {
            if record["agent"].as_str().map(moonframe_chat_view::agent_id) != Some("moltis") {
                continue;
            }
            let remote = !record["host"].is_null();
            let place = record["cwd"].as_str().and_then(remote::Place::of);
            if remote != place.is_some()
                || remote
                    && (record["host"]["id"].as_str().is_none_or(str::is_empty)
                        || !record["host"]["name"].is_string()
                        || record["endpoint"].as_str() != place.as_ref().map(remote::Place::key))
            {
                return Err("The saved Lumen computer is missing its identity.".into());
            }
            if !record["thread"].is_null()
                && serde_json::from_value::<herdr_chat_protocol::thread::ThreadId>(
                    record["thread"].clone(),
                )
                .is_err()
            {
                return Err("The saved Lumen thread ID is invalid.".into());
            }
        }
        Ok(saved)
    }

    /// The chats `saved` at the last launch: attached again where their
    /// program still runs, ended (and resumable) where it does not.
    pub(crate) fn restore(&mut self, saved: &Value, host: &Handle) {
        if saved.is_null() {
            return;
        }
        if let Some(left) = saved.get("warm") {
            warm::end_left(left);
        }
        let records = saved.get("chats").and_then(Value::as_array);
        let (left, records): (Vec<Value>, Vec<Value>) =
            (records.into_iter().flatten().cloned()).partition(quiet::is_left);
        quiet::end_left(&left);
        let (mut attach_to, mut attach_there) = (Vec::new(), Vec::new());
        let mut state = lock(&self.state);
        let leaving = saved.get("leaving").and_then(Value::as_array);
        let leaving = leaving.into_iter().flatten();
        state.remote.leaving = leaving.filter_map(remote::Leaving::restore).collect();
        state.bar = saved.get("bar").map(Bar::restore).unwrap_or_default();
        state.interface = Interface::restore(&saved["interface"]);
        state.preferred_agent = saved["preferred_agent"]
            .as_str()
            .map(moonframe_chat_view::agent_id)
            .map(str::to_owned);
        state.quick = Quick::restore(&saved["quick"]);
        state.kept = Kept::restore(&saved["kept"]);
        quiet::forget_left(&mut state, &left);
        for record in records {
            let text = |key: &str| record.get(key).and_then(Value::as_str).map(str::to_owned);
            let (Some(id), Some(owner), Some(agent), Some(cwd)) = (
                text("id"),
                text("owner"),
                record["agent"].as_str(),
                text("cwd"),
            ) else {
                continue;
            };
            let agent = moonframe_chat_view::agent_id(agent).to_owned();
            let endpoint =
                text("endpoint").and_then(|endpoint| endpoint.parse::<EndpointId>().ok());
            // While the app ran, so it waits for the user to resume it.
            let ended = record.get("ended") == Some(&Value::Bool(true));
            let there = record.get("host").and_then(remote::Host::restore);
            // Whether one runs on another computer is not known before that is
            // reached.
            let running = !ended
                && (endpoint.as_ref())
                    .is_some_and(|endpoint| there.is_some() || program::alive(endpoint));
            if running && there.is_some() {
                attach_there.push(id.clone());
            } else if running && let Some(endpoint) = &endpoint {
                if agent == "moltis" {
                    state.setup.checking_moltis.insert(id.clone());
                }
                attach_to.push((id.clone(), endpoint.clone()));
            }
            let mut chat = Chat {
                created: record
                    .get("created")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                pid: record
                    .get("pid")
                    .and_then(Value::as_u64)
                    .and_then(|pid| u32::try_from(pid).ok()),
                endpoint,
                host: there,
                session: text("session"),
                thread_id: text("thread").and_then(|s| s.parse().ok()),
                folder: text("folder").map(Into::into),
                phase: if running {
                    Phase::Reconnecting
                } else if ended {
                    Phase::Ended("the chat had ended".to_owned())
                } else {
                    Phase::Ended(wake::ASLEEP.to_owned())
                },
                given: serde_json::from_value(record["given"].clone()).unwrap_or_default(),
                // A version that didn't save this never left Sheprd's out, and
                // the program it started still runs. One started anew says.
                sheprds: record
                    .get("sheprds")
                    .map_or(running, |saved| *saved == Value::Bool(true)),
                favorite: record.get("favorite") == Some(&Value::Bool(true)),
                quiet: quiet::Tie::restore(&record["quiet"]),
                ..Chat::starting(id, owner, agent, cwd)
            };
            // Only a chat the history doesn't have yet is told so by this.
            chat.past.old = chat.host.is_none();
            chat.past.branch_prefix = record["branch_prefix"]
                .as_u64()
                .and_then(|n| n.try_into().ok());
            chat.fresh = chat.past.branch_prefix.is_some() && record["branch_unsent"] == true;
            if chat.host.is_some() {
                chat.show_kept_window();
            }
            state.recall_ahead(&mut chat);
            state.chats.push(chat);
        }
        drop(state);
        for (id, endpoint) in attach_to {
            attach(Arc::clone(&self.state), host.clone(), id, endpoint);
        }
        for id in attach_there {
            remote::attach(Arc::clone(&self.state), host.clone(), id);
        }
        remote::go_on(&self.state);
    }
}

/// A unique, owner-only file in the same directory, even under a permissive umask.
fn write_records(store: &std::path::Path, records: &Value) -> std::io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(
        store.parent().unwrap_or_else(|| std::path::Path::new(".")),
    )?;
    std::io::Write::write_all(&mut file, &serde_json::to_vec(records)?)?;
    file.persist(store)?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
