//! What each action leaves for the hub, says, and keeps.

#![allow(clippy::unwrap_used)]

use {
    super::{
        Next, Outcome, Tailor,
        action::{Action, Asked},
        snapshot::snapshot,
    },
    crate::app::Data,
    moonframe_activity::{
        ActivityLog,
        memory::{MemoryStore, MemoryType},
        tailor::{Suggestion, SuggestionSize, SuggestionStatus, TailorLevel},
    },
    std::collections::BTreeMap,
    tempfile::TempDir,
};

struct Bench {
    _dir: TempDir,
    log: ActivityLog,
    tailor: Tailor,
}

fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let log = ActivityLog::open(&dir.path().join("activity.sqlite"), "starter", false).unwrap();
    let tailor = Tailor {
        memory_dir: dir.path().join("memory"),
        user_memory_dir: dir.path().join("user-memory"),
        agent: "claude".to_owned(),
        model: "sonnet".to_owned(),
        usage_ratio: Some(0.25),
        consent_epoch: 3,
    };
    Bench {
        _dir: dir,
        log,
        tailor,
    }
}

impl Bench {
    fn ask(&self, action: Action, fields: &[(&str, &str)]) -> Outcome {
        let data = Data::Map(
            fields
                .iter()
                .map(|(name, value)| ((*name).to_owned(), Data::from(*value)))
                .collect(),
        );
        Asked::new(&self.log, &self.tailor, &data).run(action)
    }

    fn suggest(&self, id: &str, status: SuggestionStatus, run: Option<&str>) {
        self.log.upsert_suggestion(Suggestion {
            id: id.to_owned(),
            memory_name: format!("memory-{id}"),
            app: "starter".to_owned(),
            title: "Bind a key".to_owned(),
            observed: "clicked 12 times".to_owned(),
            change_summary: "adds a shortcut".to_owned(),
            size: SuggestionSize::Small,
            signal_key: format!("mouse:shell:{id}"),
            baseline_rate: 1.0,
            acp_run_id: run.map(str::to_owned),
            before_shot: None,
            after_shot: None,
            status,
            created_at: 1_700_000_000_000,
            applied_at: None,
            measured_at: None,
            outcome: None,
        });
        self.log.flush();
    }

    fn status(&self, id: &str) -> SuggestionStatus {
        let found = self.log.suggestions(100).into_iter().find(|s| s.id == id);
        found.unwrap().status
    }

    fn rejected(&self, id: &str) -> bool {
        MemoryStore::new(self.tailor.memory_dir.clone())
            .list()
            .iter()
            .any(|memory| {
                memory.kind == MemoryType::Rejected
                    && memory.signal_key.as_deref() == Some(&format!("mouse:shell:{id}"))
            })
    }
}

fn undone_run(outcome: &Outcome) -> Option<&str> {
    match &outcome.next {
        Next::UndoRun(run) => Some(run),
        _ => None,
    }
}

#[test]
fn tailor_turns_on_only_with_consent_and_off_stops_its_runs() {
    let bench = bench();
    let refused = bench.ask(Action::SetLevel, &[("level", "suggest")]);
    assert!(refused.error.is_some());
    assert_eq!(bench.log.settings().level, TailorLevel::Off);

    let granted = bench.ask(Action::GrantConsent, &[]);
    assert!(granted.error.is_none());
    assert_eq!(bench.log.settings().level, TailorLevel::Suggest);
    assert!(bench.log.settings().agent_authorized("claude", "sonnet"));

    let off = bench.ask(Action::SetLevel, &[("level", "off")]);
    assert!(matches!(off.next, Next::CancelActiveRuns));
    assert_eq!(bench.log.settings().level, TailorLevel::Off);

    let revoked = bench.ask(Action::RevokeConsent, &[]);
    assert!(matches!(revoked.next, Next::CancelActiveRuns));
    assert!(!bench.log.settings().agent_authorized("claude", "sonnet"));
}

#[test]
fn only_an_applied_change_is_kept_or_undone() {
    let bench = bench();
    bench.suggest("draft", SuggestionStatus::Pending, None);
    bench.suggest("applied", SuggestionStatus::Applied, Some("run-1"));

    for action in [Action::KeepSuggestion, Action::UndoSuggestion] {
        let refused = bench.ask(action, &[("id", "draft")]);
        assert!(refused.error.is_some(), "{action:?}");
        assert!(matches!(refused.next, Next::Nothing));
        assert_eq!(bench.status("draft"), SuggestionStatus::Pending);
    }

    bench.ask(Action::KeepSuggestion, &[("id", "applied")]);
    assert_eq!(bench.status("applied"), SuggestionStatus::Kept);
    // A kept change can still be undone, which also rules its memory out.
    let undone = bench.ask(Action::UndoSuggestion, &[("id", "applied")]);
    assert_eq!(undone_run(&undone), Some("run-1"));
    assert_eq!(bench.status("applied"), SuggestionStatus::Undone);
    assert!(bench.rejected("applied"));
    // Once undone, there is nothing left to undo.
    let again = bench.ask(Action::UndoSuggestion, &[("id", "applied")]);
    assert!(again.error.is_some() && undone_run(&again).is_none());
}

#[test]
fn never_rejects_a_suggestion_and_undoes_only_an_applied_one() {
    let bench = bench();
    bench.suggest("draft", SuggestionStatus::Pending, None);
    bench.suggest("offered", SuggestionStatus::OfferUndo, Some("run-2"));

    let draft = bench.ask(Action::NeverSuggestion, &[("id", "draft")]);
    assert!(matches!(draft.next, Next::Nothing) && draft.note.is_some());
    let offered = bench.ask(Action::NeverSuggestion, &[("id", "offered")]);
    assert_eq!(undone_run(&offered), Some("run-2"));
    for id in ["draft", "offered"] {
        assert_eq!(bench.status(id), SuggestionStatus::Rejected);
        assert!(bench.rejected(id));
    }
}

#[test]
fn an_action_about_nothing_says_and_changes_nothing() {
    let bench = bench();
    for action in [
        Action::DeleteMemory,
        Action::ForgetDay,
        Action::KeepSuggestion,
        Action::NeverSuggestion,
        Action::RejectMemory,
        Action::SetLevel,
        Action::UndoSuggestion,
    ] {
        let outcome = bench.ask(action, &[("id", "gone"), ("level", "loud")]);
        assert!(matches!(outcome.next, Next::Nothing), "{action:?}");
        assert_eq!((outcome.note, outcome.error), (None, None), "{action:?}");
    }
    assert!(bench.ask(Action::ApplySuggestion, &[]).error.is_some());
    assert_eq!(Action::parse("no_such_action"), None);
}

#[test]
fn the_snapshot_says_what_the_action_came_to() {
    let bench = bench();
    let shown = |outcome: &Outcome| snapshot(&bench.log, &bench.tailor, None, outcome);
    let get = |fields: &BTreeMap<String, Data>, key: &str| fields.get(key).cloned();

    let paused = shown(&bench.ask(Action::Pause, &[]));
    assert_eq!(get(&paused, "ok"), Some(Data::Bool(true)));
    assert_eq!(
        get(&paused, "status"),
        Some(Data::from("Activity logging paused"))
    );
    assert_eq!(get(&paused, "error"), None);
    let Some(Data::Map(settings)) = get(&paused, "settings") else {
        panic!("the settings are a map");
    };
    assert_eq!(settings.get("logging_paused"), Some(&Data::Bool(true)));

    let failed = shown(&Outcome::error("no"));
    assert_eq!(get(&failed, "ok"), Some(Data::Bool(false)));
    assert_eq!(get(&failed, "error"), Some(Data::from("no")));
}
