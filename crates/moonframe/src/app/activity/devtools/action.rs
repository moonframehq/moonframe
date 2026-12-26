//! What the devtools can ask of the activity log and Tailor. Each runs off
//! the main thread; what needs the hub is left to it in [`Next`].

use {
    super::{Next, Outcome, Tailor, map_int, map_str},
    crate::app::{
        Data,
        activity::{
            now_ms,
            prep::{prepare_proposer_on_bg, prepare_writer_on_bg, run_cross_app_mining},
        },
    },
    moonframe_activity::{
        ActivityLog, format_day,
        memory::MemoryStore,
        miners::format_date,
        tailor::{Suggestion, SuggestionStatus, TailorLevel},
    },
};

macro_rules! actions {
    ($($action:ident = $word:literal,)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Action {
            $($action,)+
        }

        impl Action {
            pub(super) fn parse(word: &str) -> Option<Self> {
                match word {
                    $($word => Some(Self::$action),)+
                    _ => None,
                }
            }
        }
    };
}

actions! {
    // keep-sorted start
    ApplySuggestion = "apply_suggestion",
    DeleteMemory = "delete_memory",
    Disable = "disable",
    Enable = "enable",
    ForgetAll = "forget_all",
    ForgetDay = "forget_day",
    ForgetToday = "forget_today",
    GrantConsent = "grant_consent",
    KeepSuggestion = "keep_suggestion",
    Mine = "mine",
    NeverSuggestion = "never_suggestion",
    Pause = "pause",
    RejectMemory = "reject_memory",
    Resume = "resume",
    RevokeConsent = "revoke_consent",
    RunProposer = "run_proposer",
    RunWriter = "run_writer",
    SetLevel = "set_level",
    Snapshot = "snapshot",
    UndoSuggestion = "undo_suggestion",
    // keep-sorted end
}

/// An action's log and Tailor, with what it was sent.
pub(super) struct Asked<'a> {
    log: &'a ActivityLog,
    tailor: &'a Tailor,
    data: &'a Data,
    store: MemoryStore,
    now: i64,
}

impl<'a> Asked<'a> {
    pub(super) fn new(log: &'a ActivityLog, tailor: &'a Tailor, data: &'a Data) -> Self {
        Self {
            log,
            tailor,
            data,
            store: MemoryStore::new(tailor.memory_dir.clone()),
            now: now_ms(),
        }
    }

    pub(super) fn run(&self, action: Action) -> Outcome {
        match action {
            Action::ApplySuggestion => match map_str(self.data, "id") {
                Some(id) => self.propose(Some(id)),
                None => Outcome::error("missing suggestion id"),
            },
            Action::DeleteMemory => self.delete_memory(),
            Action::Disable => {
                self.log.set_enabled(false);
                self.saved("Activity logging turned off")
            },
            Action::Enable => {
                self.log.set_enabled(true);
                self.log.set_paused(false);
                self.saved("Activity logging enabled")
            },
            Action::ForgetAll => {
                self.log.forget_all();
                self.saved("Cleared all raw activity events")
            },
            Action::ForgetDay => self.forget_day(),
            Action::ForgetToday => {
                self.log.forget_today();
                self.saved("Cleared today's activity")
            },
            Action::GrantConsent => self.grant_consent(),
            Action::KeepSuggestion => self.keep_suggestion(),
            Action::Mine => self.mine(),
            Action::NeverSuggestion => self.never_suggestion(),
            Action::Pause => {
                self.log.set_paused(true);
                self.saved("Activity logging paused")
            },
            Action::RejectMemory => self.reject_memory(),
            Action::Resume => {
                self.log.set_paused(false);
                self.saved("Activity logging resumed")
            },
            Action::RevokeConsent => {
                self.log.revoke_agent_consent();
                Outcome {
                    next: Next::CancelActiveRuns,
                    ..self.saved("Tailor agent runs turned off; memories stay local")
                }
            },
            Action::RunProposer => self.propose(None),
            Action::RunWriter => self.write_memories(),
            Action::SetLevel => self.set_level(),
            Action::Snapshot => Outcome::default(),
            Action::UndoSuggestion => self.undo_suggestion(),
        }
    }

    /// Waits for the log to keep what was changed.
    fn saved(&self, note: impl Into<String>) -> Outcome {
        self.log.flush();
        Outcome::note(note)
    }

    fn write_memories(&self) -> Outcome {
        let report = self.log.run_miners(&self.store);
        let prepared = prepare_writer_on_bg(
            self.log,
            &self.tailor.memory_dir,
            &report,
            self.tailor.consent_epoch,
        );
        Outcome::next(Next::StartWriter(Box::new(prepared)))
    }

    /// Drafts a suggestion, or applies the one of `id`.
    fn propose(&self, id: Option<&str>) -> Outcome {
        let prepared = prepare_proposer_on_bg(
            self.log,
            &self.tailor.memory_dir,
            true,
            id,
            &self.tailor.agent,
            &self.tailor.model,
            self.tailor.usage_ratio,
            self.tailor.consent_epoch,
            self.now,
        );
        match prepared {
            Ok(prepared) => Outcome::next(Next::StartProposer(Box::new(prepared))),
            Err(problem) => Outcome::error(problem),
        }
    }

    fn forget_day(&self) -> Outcome {
        let Some(day) = map_int(self.data, "day") else {
            return Outcome::default();
        };
        self.log.forget_day(day);
        self.saved(format!("Cleared activity for {}", format_day(day)))
    }

    fn mine(&self) -> Outcome {
        let report = self.log.run_miners(&self.store);
        run_cross_app_mining(&self.tailor.memory_dir, &self.tailor.user_memory_dir);
        self.saved(format!(
            "Mined {} events -> {} patterns",
            report.event_count,
            report.findings.len()
        ))
    }

    fn grant_consent(&self) -> Outcome {
        let Tailor { agent, model, .. } = self.tailor;
        let level = self.level().unwrap_or(TailorLevel::Suggest);
        self.log.grant_agent_consent(agent, model, level);
        self.saved(format!("Tailor agent runs enabled for {agent} ({model})"))
    }

    fn set_level(&self) -> Outcome {
        let Some(level) = self.level() else {
            return Outcome::default();
        };
        if !self
            .log
            .set_level(level, &self.tailor.agent, &self.tailor.model)
        {
            return Outcome::error("Grant agent consent before turning Tailor on");
        }
        let next = match level {
            TailorLevel::Off => Next::CancelActiveRuns,
            _ => Next::Nothing,
        };
        Outcome {
            next,
            ..self.saved(format!("Tailor level set to {}", level.as_str()))
        }
    }

    fn level(&self) -> Option<TailorLevel> {
        map_str(self.data, "level").and_then(TailorLevel::parse)
    }

    fn keep_suggestion(&self) -> Outcome {
        let Some(suggestion) = self.suggestion() else {
            return Outcome::default();
        };
        let applied = matches!(
            suggestion.status,
            SuggestionStatus::Applied | SuggestionStatus::OfferUndo
        );
        if suggestion.acp_run_id.is_none() || !applied {
            return Outcome::error("Only verified applied changes can be marked Kept");
        }
        self.mark(suggestion, SuggestionStatus::Kept);
        self.saved("Kept; Tailor will measure the outcome in 14 days")
    }

    fn undo_suggestion(&self) -> Outcome {
        let Some(suggestion) = self.suggestion() else {
            return Outcome::default();
        };
        let Some(run) = applied_run(&suggestion) else {
            return Outcome::error("No applied change is recorded for this suggestion");
        };
        self.reject(&suggestion, "undone by user");
        self.mark(suggestion, SuggestionStatus::Undone);
        Outcome {
            next: Next::UndoRun(run),
            ..self.saved("Undid change and marked memory rejected")
        }
    }

    fn never_suggestion(&self) -> Outcome {
        let Some(suggestion) = self.suggestion() else {
            return Outcome::default();
        };
        let next = applied_run(&suggestion).map_or(Next::Nothing, Next::UndoRun);
        self.reject(&suggestion, "dismissed with Never");
        self.mark(suggestion, SuggestionStatus::Rejected);
        Outcome {
            next,
            ..self.saved("Dismissed and recorded as rejected")
        }
    }

    /// The suggestion named by the message's `id`.
    fn suggestion(&self) -> Option<Suggestion> {
        let id = map_str(self.data, "id")?;
        self.log
            .suggestions(100)
            .into_iter()
            .find(|suggestion| suggestion.id == id)
    }

    fn mark(&self, mut suggestion: Suggestion, status: SuggestionStatus) {
        suggestion.status = status;
        self.log.upsert_suggestion(suggestion);
    }

    /// Records that the user does not want what `suggestion` was for.
    fn reject(&self, suggestion: &Suggestion, reason: &str) {
        let _ = self.store.mark_rejected_signal(
            &suggestion.memory_name,
            self.log.app_name(),
            Some(&suggestion.signal_key),
            reason,
            &format_date(self.now),
        );
    }

    fn reject_memory(&self) -> Outcome {
        let Some(name) = map_str(self.data, "name") else {
            return Outcome::default();
        };
        let _ = self.store.mark_rejected(
            name,
            self.log.app_name(),
            "rejected in devtools",
            &format_date(self.now),
        );
        Outcome::note(format!("Marked `{name}` rejected"))
    }

    fn delete_memory(&self) -> Outcome {
        let Some(name) = map_str(self.data, "name") else {
            return Outcome::default();
        };
        let _ = self.store.remove(name);
        Outcome::note(format!("Deleted memory `{name}`"))
    }
}

/// The run that made `suggestion`'s change, while the change is in place.
fn applied_run(suggestion: &Suggestion) -> Option<String> {
    matches!(
        suggestion.status,
        SuggestionStatus::Applied | SuggestionStatus::Kept | SuggestionStatus::OfferUndo
    )
    .then(|| suggestion.acp_run_id.clone())
    .flatten()
}
