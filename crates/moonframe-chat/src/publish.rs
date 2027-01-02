//! What the provider shares as `app.chat`.

use {
    crate::{Chats, State, auto, lock, now_ms, project, room, versions},
    moonframe_core::Data,
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::time::{Duration, Instant},
};

/// Wake on the first visible change, then group a burst into at most one
/// transcript projection per 16 ms. A quiet stream arms no extra timer.
#[derive(Default)]
pub(super) struct Frames {
    pending: bool,
    last: Option<Instant>,
}

impl State {
    pub(super) fn request_frame(&mut self, id: &str) -> bool {
        if self.frames.pending || !self.dirty || !self.history.visible(id, &self.shown) {
            return false;
        }
        self.frames.pending = true;
        true
    }
}

impl Frames {
    pub(super) fn wait(&self, now: Instant) -> Option<Duration> {
        self.pending.then(|| {
            self.last.map_or(Duration::ZERO, |last| {
                Duration::from_millis(16).saturating_sub(now.saturating_duration_since(last))
            })
        })
    }

    fn sent(&mut self, now: Instant) {
        if std::mem::take(&mut self.pending) {
            self.last = Some(now);
        }
    }
}

impl Chats {
    pub(super) fn publish_tick(&self, host: &Handle) {
        let mut state = lock(&self.state);
        if state
            .frames
            .wait(Instant::now())
            .is_some_and(|left| !left.is_zero())
        {
            // Native::next_tick will deliver the tail even if no more text arrives.
            return;
        }
        if state.ticking && now_ms().saturating_sub(state.published_ms) >= 1000 {
            state.dirty = true;
        }
        drop(state);
        self.publish(host);
    }

    pub(crate) fn publish(&self, host: &Handle) {
        let mut state = lock(&self.state);
        if state.unsaved {
            state.unsaved = false;
            self.save(&state);
            state.keep_records();
        }
        state.dirty |= state.teams.apply_stops();
        state.frames.sent(Instant::now());
        if !std::mem::take(&mut state.dirty) {
            return;
        }
        let now = now_ms();
        let helpers = state.share_helpers();
        state.ticking = state.chats.iter().any(project::ticking);
        state.published_ms = now;
        let program = self.program.as_ref().map(|path| path.display().to_string());
        let (copies, copies_entries) = state.copies.shared_data();
        let (hosts, hosts_entries) = state.remote.hosts.shared();
        let mut published = json!({
            "available": program.is_some(),
            "runs": self.runs,
            "commands": state.commands,
            "program": program,
            "agents": state.agents,
            "default": state.default_agent(),
            "deciding": state.deciding(),
            "cwd": self.cwd.display().to_string(),
            "chats": [],
            "examples": state.examples.shared(),
            "history": state.history.shared,
            "saved": state.versions.shared(),
            "setup": state.setup.shared(),
            "bar": state.bar.shared(),
            "interface": state.interface.shared(),
            "menu_bar": state.quick.menu_bar,
            "new_chat_keys": state.quick.keys,
            "versions": versions::shared(&state),
            "mends": state.versions.mends.on(),
            "mends_full": state.versions.mends.full(now_ms()),
            "busy": state.versions.all_busy(&state.chats),
            "auto": auto::shared(&state),
        });
        #[cfg(unix)]
        if self.scheduler.is_some() {
            published["scheduler"] = state.scheduler.badge.clone();
        }
        if self.copy_link.is_some() {
            published["alternate_relay"] =
                Value::Bool(host.settings().get("share_relay").is_none());
            published["group_chat"] = Value::Bool(self.starters.allows("shell"));
            published["shared_notes"] = Value::Bool(self.starters.allows("shell"));
            let eligible = state
                .chats
                .iter()
                .filter(|chat| state.is_shareable(chat))
                .map(|chat| (chat.id.clone(), state.can_start_share(chat).into()))
                .collect();
            published["live_links"] = Value::Object(eligible);
            published["sharing"] = state.sharing.status();
        }
        if let Some(agent) = state.preferred_agent() {
            published["preferred_agent"] = json!(agent);
        }
        if !helpers.is_empty() {
            published["helpers"] = json!(helpers);
        }
        if !self.list_only.is_empty() {
            published["list_only_mods"] = json!(self.list_only);
        }
        if self.program.is_none() {
            published["reason"] = json!(
                "sheprd-acp was not found: install Sheprd, or set `program` in \
                 providers/chat"
            );
        }
        if let Some(error) = &self.fixture_error {
            published["warning"] = json!(error);
        } else if let Some(missing) = &self.missing {
            published["warning"] = json!(format!(
                "`program` {} is not a file; sheprd-acp was looked for instead",
                missing.display()
            ));
        }
        // An unread chat says so in one more value, which the room keeps a
        // place for: a publish over the cap is refused whole.
        let unread: Vec<bool> = (state.chats.iter())
            .map(|chat| state.history.unread(&chat.id))
            .collect();
        let marks = unread.iter().filter(|unread| **unread).count();
        let mut chats = room::share_with_reserved(
            &state.chats,
            &state.shown,
            self.raw,
            now,
            &published,
            copies_entries + hosts_entries + marks,
        );
        let paused = !state.moltis_available();
        let looking = state.setup.first_look();
        for (chat, unread) in chats.iter_mut().zip(unread) {
            if paused {
                crate::models::availability::restrict(chat, looking);
            }
            if unread {
                chat["unread"] = json!(true);
            }
        }
        published["chats"] = json!(chats);
        let controls = state.controls.clone();
        drop(state);
        match moonframe_providers::from_json(&published) {
            Ok(Data::Map(mut fields)) => {
                fields.insert("controls".to_owned(), controls);
                fields.insert("copies".to_owned(), copies);
                fields.insert("hosts".to_owned(), hosts);
                host.publish(Data::Map(fields));
            },
            Ok(data) => host.publish(data),
            Err(problem) => host.fail(problem.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_transcripts_wake_once_per_burst_and_flush_the_last_fragment() {
        let mut state = State::default();
        let now = Instant::now();
        state.shown.show("main", |_| false);
        state.shown.show_beside("side", |_| false);
        assert!(!state.request_frame("main"));
        state.touch("background");
        assert!(!state.request_frame("background"));
        assert_eq!(state.frames.wait(now), None);

        state.touch("main");
        assert!(state.request_frame("main"));
        assert_eq!(state.frames.wait(now), Some(Duration::ZERO));
        state.frames.sent(now);
        assert_eq!(state.frames.wait(now), None);

        state.shown.show("side", |_| false);
        state.touch("main");
        assert!(!state.request_frame("main"));
        state.touch("side");
        assert!(state.request_frame("side"));
        assert!(!state.request_frame("main"));
        assert_eq!(
            state.frames.wait(now + Duration::from_millis(5)),
            Some(Duration::from_millis(11))
        );
        let due = now + Duration::from_millis(16);
        assert_eq!(state.frames.wait(due), Some(Duration::ZERO));
        state.frames.sent(due);
        assert_eq!(state.frames.wait(due), None);
    }
}
