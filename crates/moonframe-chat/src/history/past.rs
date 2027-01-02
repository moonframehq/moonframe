//! What a chat keeps in memory of its own history: how it stood when last
//! heard of, and what was said before that its agent does not tell again.

use {
    super::{
        names::Title,
        said::{self, Said},
    },
    crate::{Chat, Phase, export::session},
    herdr_chat_protocol::{Agent, EntryId, EntryKind, SessionInfo, Status, Transcript},
    std::sync::OnceLock,
};

#[derive(Default)]
pub(crate) struct Past {
    /// The chat is from before the app kept a history.
    pub(crate) old: bool,
    /// A new session has never seen the local prefix. Even a repeated
    /// first prompt is a new turn, never a replay of that prefix.
    pub(crate) branch_prefix: Option<usize>,
    /// One prompt awaiting an asynchronous state snapshot from its window.
    pub(crate) checkpoint: Option<(String, Box<crate::versions::branch::Point>)>,
    pub(super) stands: Stands,
    /// What the user calls it, over whatever its agent does.
    pub(crate) name: Option<String>,
    /// The title last kept.
    pub(super) title: Option<String>,
    /// What was said before what the agent tells, shown over it: all that is
    /// known while it told nothing, then only what it leaves out.
    words: Vec<Said>,
    /// `words` was fitted to what the agent tells.
    fitted: bool,
    /// The agent's entries up to this one are in `words`.
    after: Option<EntryId>,
    /// What is kept was looked at since the agent told all it has.
    pub(super) whole: bool,
    /// `words` and the agent's entries as one, made when next asked for.
    drawn: OnceLock<Transcript>,
}

/// Where a chat is, as far as keeping its words goes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Stands {
    // keep-sorted start
    Quiet,
    /// Its agent may be telling an old session again.
    #[default]
    Starting,
    Working,
    // keep-sorted end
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
    /// The conversation to show: the agent's own telling, under what was kept
    /// and it leaves out.
    pub(crate) fn told(&self) -> Option<&Transcript> {
        if self.past.words.is_empty() {
            return self.transcript.as_ref();
        }
        Some(self.past.drawn.get_or_init(|| self.join()))
    }

    /// It is called `title` now; its agent's holds until that says another.
    pub(super) fn call(&mut self, title: Title) {
        match title {
            Title::Given(name) => self.past.name = Some(name),
            Title::Agents(title) => {
                self.past.name = None;
                self.past.title = Some(title);
                self.past.drawn = OnceLock::new();
            },
        }
    }

    /// Shows `words`, all that was kept, where the agent tells less; whether
    /// that changes anything.
    pub(super) fn recall(&mut self, words: Vec<Said>) -> bool {
        if words.is_empty() || self.past.whole {
            return false;
        }
        let shown = self.past.words.len();
        self.past.whole = true;
        if self.fresh && self.context.is_none() && self.past.branch_prefix == Some(words.len()) {
            // Restored before the first send. Rebuild from visible history,
            // without persisting hidden instructions or pending commands.
            self.context = Some(super::branch::context(&words));
        }
        self.past.words = words;
        self.past.fitted = false;
        self.draw();
        self.past.words.len() != shown || !self.past.fitted
    }

    /// Before the agent starts again, which begins with an empty transcript:
    /// what is shown now stays until it told it all again.
    pub(crate) fn hold_words(&mut self) {
        let shown = self.told().map(said::of).unwrap_or_default();
        if !shown.is_empty() {
            self.past.words = shown;
        }
        self.told_again();
    }

    /// The agent tells the whole chat anew, or let go of its start: what is
    /// kept may have more.
    pub(super) fn told_again(&mut self) {
        self.past.whole = false;
        self.past.fitted = false;
        self.past.after = None;
        self.past.drawn = OnceLock::new();
    }

    /// After the agent told something.
    pub(super) fn draw(&mut self) {
        if self.past.words.is_empty() {
            return;
        }
        self.past.drawn = OnceLock::new();
        let Some(transcript) = &self.transcript else {
            return;
        };
        // An old session may still be coming, a message at a time.
        if self.past.fitted || matches!(transcript.status, Status::Starting) {
            return;
        }
        let told = said::of(transcript);
        if told.is_empty() {
            return;
        }
        // ACP can replay only what happened in its own session. Match
        // the suffix independently even when prompts on both sides repeat.
        let prefix = self
            .past
            .branch_prefix
            .unwrap_or(0)
            .min(self.past.words.len());
        let missing = said::missing(&self.past.words[prefix..], &told);
        self.past.words.truncate(prefix + missing.keep);
        self.past.after = transcript
            .entries
            .last()
            .map(|entry| entry.id)
            .filter(|_| missing.known);
        self.past.fitted = true;
    }

    fn join(&self) -> Transcript {
        let mut drawn = self.transcript.clone().unwrap_or_else(|| Transcript {
            agent: self.agent.parse::<Agent>().map_or_else(
                |_| self.agent.clone(),
                |agent| moonframe_chat_view::agent_label(agent.display_name()).to_owned(),
            ),
            status: Status::Idle,
            ..Transcript::default()
        });
        let (fitted, after) = (self.past.fitted, self.past.after);
        // Until then only the program's own notes on this start, such as why
        // it failed.
        drawn.entries.retain(|entry| match fitted {
            true => after.is_none_or(|after| entry.id > after),
            false => !said::is(entry),
        });
        let mut entries = said::entries(self.past.words.clone());
        entries.append(&mut drawn.entries);
        drawn.entries = entries;
        drawn.truncated = false;
        if drawn.session.is_none()
            && let Some(id) = &self.session
        {
            drawn.session = serde_json::from_value::<SessionInfo>(serde_json::json!({
                "id": id, "title": self.past.title,
            }))
            .ok();
        }
        drawn
    }

    /// Why an ended chat can't go on, where that is known before its agent
    /// is asked: it would start anew, with no word of what was said.
    pub(crate) fn lost(&self) -> Option<String> {
        if !matches!(self.phase, Phase::Ended(_) | Phase::Failed(_)) {
            return None;
        }
        if self.fresh && self.past.branch_prefix.is_some() && self.session.is_none() {
            return None;
        }
        let answered = self.told()?.entries.iter();
        let mut answered = answered.filter(|entry| matches!(entry.kind, EntryKind::Agent { .. }));
        answered.next()?;
        let gone = match &self.session {
            None => true,
            // Another computer keeps its own.
            Some(id) => self.host.is_none() && self.agent == "claude" && session::gone(id),
        };
        gone.then(|| {
            "The agent no longer has this conversation, so it can't go on. You can still read it, \
             or start a new chat."
                .to_owned()
        })
    }
}
