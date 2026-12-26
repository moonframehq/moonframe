//! `app:devtools` `{ activity = ... }` handler: executes all SQLite queries,
//! mining passes, and Tailor actions off the main thread and delivers the
//! snapshot strictly back to the trusted devtools mod.
//!
//! Security: mutating actions require `self.activity_user_gesture == true`
//! (a direct user click/key on `devtools-activity`), so no other loaded mod
//! can grant consent or trigger agent runs by messaging `devtools-activity`.

// keep-sorted start
mod action;
mod snapshot;
#[cfg(test)]
mod tests;
// keep-sorted end

use {
    super::{
        persist::PersistQueue,
        prep::{PreparedProposer, PreparedWriter},
    },
    crate::app::*,
    action::{Action, Asked},
    moonframe_activity::Via,
    moonframe_core::with_fields,
    snapshot::snapshot,
    std::collections::BTreeMap,
};

/// Whose Tailor an action is for, as the hub had it when asked.
#[derive(Clone)]
struct Tailor {
    memory_dir: PathBuf,
    user_memory_dir: PathBuf,
    agent: String,
    model: String,
    usage_ratio: Option<f64>,
    consent_epoch: u64,
}

/// What an action came to.
#[derive(Default)]
struct Outcome {
    /// What only the hub can do about it, on the main thread.
    next: Next,
    note: Option<String>,
    error: Option<String>,
}

#[derive(Default)]
enum Next {
    // keep-sorted start
    CancelActiveRuns,
    StartProposer(Box<PreparedProposer>),
    StartWriter(Box<PreparedWriter>),
    UndoRun(String),
    // keep-sorted end
    #[default]
    Nothing,
}

impl Outcome {
    fn note(text: impl Into<String>) -> Self {
        Self {
            note: Some(text.into()),
            ..Self::default()
        }
    }

    fn error(text: impl Into<String>) -> Self {
        Self {
            error: Some(text.into()),
            ..Self::default()
        }
    }

    fn next(next: Next) -> Self {
        Self {
            next,
            ..Self::default()
        }
    }

    /// Has the hub do what is left, and keeps what came of it.
    fn finish(&mut self, hub: &mut Hub) {
        let (done, started) = match std::mem::take(&mut self.next) {
            Next::Nothing => return,
            Next::StartWriter(prepared) => (
                "Started memory writer",
                hub.start_prepared_writer(*prepared),
            ),
            Next::StartProposer(prepared) => (
                if prepared.is_edit {
                    "Started applying change"
                } else {
                    "Started drafting suggestion"
                },
                hub.start_prepared_proposer(*prepared),
            ),
            Next::CancelActiveRuns => return hub.cancel_active_tailor_runs(),
            Next::UndoRun(run) => {
                hub.bump_tailor_consent_epoch();
                hub.undo_tailor_run(&run);
                return;
            },
        };
        match started {
            Ok(id) => self.note = Some(format!("{done} ({id})")),
            Err(problem) => self.error = Some(problem),
        }
    }
}

impl MoonframeApp {
    /// Handles `app:devtools` `{ activity = action, data?, reply? }` off the
    /// main thread and delivers the result ONLY to the trusted devtools mod.
    pub(in crate::app) fn activity_request(
        &mut self,
        from: &str,
        name: String,
        data: Data,
        reply: Data,
        cx: &mut Context<Self>,
    ) {
        let action = Action::parse(&name);
        let changes = action != Some(Action::Snapshot);
        if changes && !self.activity_user_gesture {
            let problem = "Activity changes require a direct click in Developer tools";
            return self.refuse_activity(from, &reply, problem, cx);
        }
        let Some(log) = self.activity.clone() else {
            let problem = "Activity logging is disabled (running without a user folder)";
            return self.refuse_activity(from, &reply, problem, cx);
        };
        let (tailor, persist) = self.tailor_for(action, &data, cx);

        let from = from.to_owned();
        let filter_via = map_str(&data, "via").and_then(Via::parse);
        let background = cx.background_executor().clone();
        let work = background.spawn({
            let (log, tailor) = (log.clone(), tailor.clone());
            async move {
                let outcome = match action {
                    Some(action) => Asked::new(&log, &tailor, &data).run(action),
                    None => Outcome::error(format!("unknown activity action `{name}`")),
                };
                let ready = matches!(outcome.next, Next::Nothing)
                    .then(|| snapshot(&log, &tailor, filter_via, &outcome));
                (outcome, ready)
            }
        });

        cx.spawn(async move |this, cx| {
            let (mut outcome, ready) = work.await;
            if let Some(fields) = ready {
                let _ = this.update(cx, |app, cx| {
                    if changes {
                        app.hub.update(cx, |hub, _| hub.bump_tailor_consent_epoch());
                    }
                    app.deliver(&from, with_fields(&reply, fields), cx);
                });
                return;
            }
            let _ = this.update(cx, |app, cx| {
                app.hub.update(cx, |hub, _| outcome.finish(hub));
            });
            if let Some(persist) = persist {
                let _ = persist.flush().await;
            }
            let fields = background
                .spawn(async move {
                    log.flush();
                    snapshot(&log, &tailor, filter_via, &outcome)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.deliver(&from, with_fields(&reply, fields), cx);
            });
        })
        .detach();
    }

    fn refuse_activity(&mut self, from: &str, reply: &Data, problem: &str, cx: &mut Context<Self>) {
        let fields = BTreeMap::from([
            ("ok".to_owned(), Data::Bool(false)),
            ("error".to_owned(), Data::from(problem)),
        ]);
        self.deliver(from, with_fields(reply, fields), cx);
    }

    /// The Tailor `action` is for, and where its runs are kept.
    fn tailor_for(
        &mut self,
        action: Option<Action>,
        data: &Data,
        cx: &mut Context<Self>,
    ) -> (Tailor, Option<PersistQueue>) {
        self.hub.update(cx, |hub, _| {
            // Bump consent epoch and cancel active runs immediately on revoke /
            // level=off so no concurrent background preparation can start an
            // agent with stale consent.
            match action {
                Some(Action::RevokeConsent) => hub.cancel_active_tailor_runs(),
                Some(Action::SetLevel) if map_str(data, "level") == Some("off") => {
                    hub.cancel_active_tailor_runs();
                },
                Some(Action::Snapshot) => {},
                _ => hub.bump_tailor_consent_epoch(),
            }
            let Some(tailor) = &hub.tailor else {
                let tailor = Tailor {
                    memory_dir: paths::memory_dir(self.folders.profile.as_deref()),
                    user_memory_dir: paths::user_memory_dir(),
                    agent: "claude".to_owned(),
                    model: "default".to_owned(),
                    usage_ratio: None,
                    consent_epoch: 0,
                };
                return (tailor, None);
            };
            (
                Tailor {
                    memory_dir: tailor.memory_dir.clone(),
                    user_memory_dir: tailor.user_memory_dir.clone(),
                    agent: tailor.active_agent.clone(),
                    model: tailor.active_model.clone(),
                    usage_ratio: tailor.usage_ratio,
                    consent_epoch: tailor.consent_epoch,
                },
                Some(tailor.persist.clone()),
            )
        })
    }
}

fn map_str<'a>(data: &'a Data, key: &str) -> Option<&'a str> {
    let Data::Map(fields) = data else {
        return None;
    };
    match fields.get(key) {
        Some(Data::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn map_int(data: &Data, key: &str) -> Option<i64> {
    let Data::Map(fields) = data else {
        return None;
    };
    match fields.get(key) {
        Some(Data::Integer(n)) => Some(*n),
        Some(Data::Number(n)) if n.is_finite() => Some(*n as i64),
        _ => None,
    }
}
