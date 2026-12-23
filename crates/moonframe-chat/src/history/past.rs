//! What a chat keeps in memory of its own history: how it stood when last
//! heard of, and what was said before, shown until its agent tells it again.

use {
    super::said,
    crate::{Chat, Phase, export::session},
    herdr_chat_protocol::{
        Agent, Entry, EntryId, EntryKind, SessionInfo, Status, Transcript,
    },
};

#[derive(Default)]
pub(crate) struct Past {
    /// The chat is from before the app kept a history.
    pub(crate) old: bool,
    pub(super) stands: Stands,
    /// The title last kept.
    pub(super) title: Option<String>,
    words: Vec<Entry>,
    /// What to show while the agent has told nothing itself.
    drawn: Option<Transcript>,
}

/// Where a chat is, as far as keeping its words goes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Stands {
    /// Its agent may be telling an old session again.
    #[default]
    Starting,
    Working,
    Quiet,
}

impl Stands {
    pub(super) fn of(status: &Status) -> Self {
        match status {
            Status::Starting => Self::Starting,
            Status::Working => Self::Working,
            _ => Self::Quiet,
        }
    }
}

impl Chat {
    /// The conversation to show: the agent's own telling, or what was kept of
    /// it while there is none.
    pub(crate) fn told(&self) -> Option<&Transcript> {
        self.past.drawn.as_ref().or(self.transcript.as_ref())
    }

    /// Whether `told` has nothing that was said to show.
    pub(super) fn silent(&self) -> bool {
        !self.told().is_some_and(said::any)
    }

    /// Shows `words`, kept from before, until the agent tells them.
    pub(super) fn recall(&mut self, words: Vec<Entry>) {
        if words.is_empty() || !self.silent() {
            return;
        }
        self.past.words = words;
        self.draw();
    }

    /// Before the agent starts again, which begins with an empty transcript:
    /// what it has now stays until it told it all again.
    pub(crate) fn hold(&mut self) {
        if self.past.words.is_empty()
            && let Some(transcript) = &self.transcript
        {
            self.past.words = said::entries(said::of(transcript));
        }
    }

    pub(super) fn draw(&mut self) {
        if self.past.words.is_empty() {
            return;
        }
        if self.transcript.as_ref().is_some_and(said::any) {
            self.past.words = Vec::new();
            self.past.drawn = None;
            return;
        }
        let mut drawn = self.transcript.clone().unwrap_or_else(|| Transcript {
            agent: self
                .agent
                .parse::<Agent>()
                .map_or_else(|_| self.agent.clone(), |agent| agent.display_name().to_owned()),
            status: Status::Idle,
            ..Transcript::default()
        });
        // The program's own notes on this start, such as why it failed.
        let notes = std::mem::replace(&mut drawn.entries, self.past.words.clone());
        for (note, id) in notes.into_iter().zip(drawn.entries.len() as u64 + 1..) {
            drawn.entries.push(Entry {
                id: EntryId(id),
                kind: note.kind,
            });
        }
        if drawn.session.is_none()
            && let Some(id) = &self.session
        {
            drawn.session = serde_json::from_value::<SessionInfo>(serde_json::json!({
                "id": id, "title": self.past.title,
            }))
            .ok();
        }
        self.past.drawn = Some(drawn);
    }

    /// Why an ended chat can't go on, where that is known before its agent
    /// is asked: it would start anew, with no word of what was said.
    pub(crate) fn lost(&self) -> Option<String> {
        if !matches!(self.phase, Phase::Ended(_) | Phase::Failed(_)) {
            return None;
        }
        let answered = self.told()?.entries.iter();
        let mut answered = answered.filter(|entry| matches!(entry.kind, EntryKind::Agent { .. }));
        answered.next()?;
        let gone = match &self.session {
            None => true,
            Some(id) => self.agent == "claude" && session::gone(id),
        };
        gone.then(|| {
            "The agent no longer has this conversation, so it can't go on. You can still read it, \
             or start a new chat."
                .to_owned()
        })
    }
}
