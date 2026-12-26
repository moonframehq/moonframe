//! Mail provider wiring for event-triggered AI hooks: background worker
//! lifecycle, cached runner discovery (zero PATH scans on hot mail publishes),
//! snapshot fields, and UI actions (`hook_open`, `hook_save`, `hook_delete`,
//! `hook_preview`, `hook_test`, `hook_pause`, `hook_retry`).
use {super::*, moonmail_store::HookRunState};

#[derive(Default)]
pub(super) struct HooksState {
    pub(super) worker: Option<crate::hooks::Worker>,
    pub(super) preview: Option<serde_json::Value>,
    pub(super) preview_job: Option<Receiver<Result<serde_json::Value>>>,
    pub(super) error: Option<String>,
    /// Cached executable probe results; refreshed asynchronously off the UI thread.
    pub(super) runners: Vec<crate::hooks::runners::RunnerInfo>,
    pub(super) runner_probe: Option<Receiver<Vec<crate::hooks::runners::RunnerInfo>>>,
    /// Newly saved hook to sync back to the UI editor so a second save carries
    /// the updated ID and revision.
    pub(super) last_saved: Option<serde_json::Value>,
}

impl Mail {
    #[cfg(not(test))]
    pub(super) fn start_hooks(&mut self) -> Result<()> {
        if self.hooks.worker.is_none()
            && let Ok(writer) = self.writer_handle()
        {
            self.hooks.worker = Some(crate::hooks::Worker::start(self.root.clone(), writer)?);
        }
        self.refresh_hook_runners();
        Ok(())
    }

    pub(super) fn stop_hooks(&mut self) {
        self.hooks.worker = None;
        self.hooks.runner_probe = None;
        self.hooks.preview_job = None;
    }

    /// Spawn a background PATH probe for available runners (never scans the
    /// filesystem on the provider thread).
    pub(super) fn refresh_hook_runners(&mut self) {
        if self.hooks.runner_probe.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("moonmail-hook-probe".into())
            .spawn(move || {
                let _ = tx.send(crate::hooks::available_runners());
            })
            .is_ok()
        {
            self.hooks.runner_probe = Some(rx);
        }
    }

    pub(super) fn poll_hooks(&mut self) -> Result<bool> {
        let mut changed = false;
        if let Some(rx) = &self.hooks.runner_probe {
            match rx.try_recv() {
                Ok(runners) => {
                    self.hooks.runners = runners;
                    self.hooks.runner_probe = None;
                    changed = true;
                },
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.hooks.runner_probe = None;
                },
                Err(mpsc::TryRecvError::Empty) => {},
            }
        }
        if let Some(rx) = &self.hooks.preview_job {
            match rx.try_recv() {
                Ok(Ok(preview)) => {
                    self.hooks.preview = Some(preview);
                    self.hooks.preview_job = None;
                    changed = true;
                },
                Ok(Err(error)) => {
                    self.error = format!("{error:#}");
                    self.hooks.preview_job = None;
                    changed = true;
                },
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.hooks.preview_job = None;
                },
                Err(mpsc::TryRecvError::Empty) => {},
            }
        }
        let Some(worker) = &self.hooks.worker else {
            return Ok(changed);
        };
        let mut flush = false;
        let events: Vec<_> = worker.events.try_iter().collect();
        for event in events {
            changed = true;
            if self.apply_hook_worker_event(event) {
                flush = true;
            }
        }
        if flush && self.workers.running() {
            self.workers.flush_all();
        }
        Ok(changed)
    }

    fn apply_hook_worker_event(&mut self, event: crate::hooks::HookWorkerEvent) -> bool {
        match event {
            crate::hooks::HookWorkerEvent::Finished {
                hook_name,
                state,
                wrote_mail,
                circuit_open,
            } => {
                self.status = format!("AI hook “{hook_name}”: {state}");
                if state == HookRunState::Done && !circuit_open {
                    self.hooks.error = None;
                }
                wrote_mail
            },
            crate::hooks::HookWorkerEvent::CircuitBroken(reason) => {
                self.hooks.error = Some(reason);
                false
            },
        }
    }

    pub(super) fn hook_snapshot(&self, snapshot: &mut serde_json::Value) -> Result<()> {
        let archive = self.archive()?;
        snapshot["ai_hooks"] = json!(archive.ai_hooks()?);
        snapshot["ai_hook_runs"] = json!(archive.ai_hook_runs(None, None, 50)?);
        snapshot["ai_hook_runners"] = json!(self.hooks.runners);
        snapshot["ai_hooks_paused"] = json!(archive.ai_hooks_paused()?);
        snapshot["ai_hooks_error"] = json!(self.hooks.error);
        snapshot["ai_hook_preview"] = json!(self.hooks.preview);
        snapshot["selected_hook_runs"] = match &self.selected {
            Some(detail) => json!(archive.message_hook_runs(detail.summary.id, 10)?),
            None => json!([]),
        };
        Ok(())
    }

    pub(super) fn handle_hook(&mut self, action: Action, message: &Data) -> Result<()> {
        let text = |key| message.get(key).and_then(Data::as_str).unwrap_or_default();
        let integer = |key| {
            message
                .get(key)
                .and_then(Data::as_i64)
                .context("Missing hook identity")
        };
        match action {
            Action::HookOpen => {
                self.refresh_hook_runners();
            },
            Action::HookPreview => {
                self.hooks.preview = None;
                let source = text("source").to_owned();
                let predicate = if source.trim().is_empty() {
                    None
                } else {
                    Some(moonmail_search::parse_query(&source)?)
                };
                let mailbox = message
                    .get("mailbox")
                    .and_then(Data::as_i64)
                    .filter(|id| *id > 0);
                let smart_mailbox = message
                    .get("smart_mailbox")
                    .and_then(Data::as_i64)
                    .filter(|id| *id > 0);
                let unread_only = message
                    .get("unread_only")
                    .and_then(Data::as_bool)
                    .unwrap_or(true);
                let root = self.root.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("moonmail-hook-preview".into())
                    .spawn(move || {
                        let result = compute_hook_preview(
                            &root,
                            mailbox,
                            smart_mailbox,
                            &source,
                            predicate.as_ref(),
                            unread_only,
                        );
                        let _ = tx.send(result);
                    })?;
                self.hooks.preview_job = Some(rx);
            },
            Action::HookSave => {
                let source = text("source");
                let predicate = if source.trim().is_empty() {
                    None
                } else {
                    Some(moonmail_search::parse_query(source)?)
                };
                let (profile, mail_scope) = crate::hooks::parse_profile_and_scope(
                    message.get("profile").and_then(Data::as_str),
                    message.get("mail_scope").and_then(Data::as_str),
                )?;
                let mailbox = message
                    .get("mailbox")
                    .and_then(Data::as_i64)
                    .filter(|id| *id > 0);
                let smart_mailbox = message
                    .get("smart_mailbox")
                    .and_then(Data::as_i64)
                    .filter(|id| *id > 0);
                let runner = match text("runner").trim() {
                    "" => "auto",
                    value => value,
                };
                let hook = moonmail_store::AiHook {
                    id: integer("id")?,
                    revision: integer("revision")?,
                    name: text("name").trim().into(),
                    enabled: message
                        .get("enabled")
                        .and_then(Data::as_bool)
                        .unwrap_or(false),
                    armed_at: 0,
                    mailbox,
                    smart_mailbox,
                    source: source.into(),
                    predicate,
                    runner: runner.into(),
                    model: text("model").trim().into(),
                    command: text("command").trim().into(),
                    prompt: text("prompt").trim().into(),
                    profile,
                    mail_scope,
                    unread_only: message
                        .get("unread_only")
                        .and_then(Data::as_bool)
                        .unwrap_or(true),
                    timeout_secs: u32::try_from(
                        message
                            .get("timeout_secs")
                            .and_then(Data::as_i64)
                            .unwrap_or(90)
                            .clamp(5, 600),
                    )
                    .unwrap_or(90),
                    max_per_hour: u32::try_from(
                        message
                            .get("max_per_hour")
                            .and_then(Data::as_i64)
                            .unwrap_or(30)
                            .clamp(1, 500),
                    )
                    .unwrap_or(30),
                };
                let saved_id =
                    self.write_high("save_ai_hook", move |archive| archive.save_ai_hook(&hook))?;
                if let Some(saved) = self.archive()?.ai_hook(saved_id)? {
                    self.hooks.last_saved = Some(json!(saved));
                }
                self.status =
                    "AI hook saved for future arrivals; use Test on selected to try it now".into();
            },
            Action::HookDelete => {
                let id = integer("id")?;
                let revision = integer("revision")?;
                self.write_high("delete_ai_hook", move |archive| {
                    archive.delete_ai_hook(id, revision)
                })?;
                self.status = "Deleted AI hook".into();
            },
            Action::HookTest => {
                let hook_id = integer("id")?;
                let message_id = message
                    .get("message")
                    .and_then(Data::as_i64)
                    .filter(|id| *id > 0)
                    .map(|id| MessageId(id as u64))
                    .or_else(|| self.selected.as_ref().map(|d| d.summary.id))
                    .context("Select a message first")?;
                self.write_high("enqueue_manual_hook", move |archive| {
                    archive.enqueue_manual_hook(hook_id, message_id)
                })?;
                if let Some(worker) = &self.hooks.worker {
                    worker.wake();
                }
                self.status = "Queued AI hook test run".into();
            },
            Action::HookPause => {
                let paused = message
                    .get("paused")
                    .and_then(Data::as_bool)
                    .unwrap_or(!self.archive()?.ai_hooks_paused()?);
                self.write_high("set_ai_hooks_paused", move |archive| {
                    archive.set_ai_hooks_paused(paused)
                })?;
                if !paused {
                    self.hooks.error = None;
                    if let Some(worker) = &self.hooks.worker {
                        worker.retry();
                    }
                }
                self.status = if paused {
                    "Paused automatic AI hooks".into()
                } else {
                    "Resumed automatic AI hooks".into()
                };
            },
            Action::HookRetry => {
                self.hooks.error = None;
                if let Some(worker) = &self.hooks.worker {
                    worker.retry();
                }
                self.status = "Retrying AI hook queue".into();
            },
            _ => bail!("Unknown AI hook action"),
        }
        Ok(())
    }
}

/// Preview up to 10 current messages off the main/provider thread using the
/// exact same folder, smart mailbox, predicate, and unread filters that
/// automatic hooks apply.
fn compute_hook_preview(
    root: &std::path::Path,
    mailbox: Option<i64>,
    smart_mailbox: Option<i64>,
    source: &str,
    predicate: Option<&moonmail_core::MailPredicate>,
    unread_only: bool,
) -> Result<serde_json::Value> {
    let mut matches: Vec<moonmail_core::MailSummary> = Vec::new();
    let mut more = false;
    if let Some(smart_id) = smart_mailbox {
        let mut archive = Archive::open_read_only_searchable(root)?;
        let (_, smart_pred) = archive.resolve_search(smart_id)?;
        let combined = match predicate {
            Some(extra) => moonmail_core::MailPredicate::All(vec![smart_pred, extra.clone()]),
            None => smart_pred,
        };
        let index = SqliteIndex::open_read_only(root.join("search.sqlite3"))
            .context("Search index is not ready yet")?;
        archive.prepare_predicate(&index, &combined)?;
        let query = MailQuery {
            search_matches: true,
            filter: if unread_only {
                ViewFilter::Unread
            } else {
                ViewFilter::All
            },
            ..MailQuery::default()
        };
        let page = archive.page(&query, 11)?;
        more = page.rows.len() > 10 || page.next.is_some();
        matches.extend(page.rows.into_iter().take(10));
    } else {
        let archive = Archive::open_read_only_searchable(root)?;
        let mailboxes: Vec<i64> = if let Some(id) = mailbox {
            vec![id]
        } else {
            archive
                .mailboxes()?
                .into_iter()
                .filter(|b| b.selectable && b.role == Some(MailboxRole::Inbox))
                .map(|b| b.id)
                .collect()
        };
        anyhow::ensure!(
            !mailboxes.is_empty(),
            "No Inbox folder available to preview"
        );
        let mut seen_ids = HashSet::new();
        for folder_id in mailboxes {
            let (rows, folder_more) = archive.preview_entry_rule(folder_id, predicate, 100)?;
            if folder_more {
                more = true;
            }
            for row in rows {
                if unread_only && !row.unread {
                    continue;
                }
                if seen_ids.insert(row.id) {
                    matches.push(row);
                }
            }
        }
        matches.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| b.id.cmp(&a.id)));
        if matches.len() > 10 {
            more = true;
            matches.truncate(10);
        }
    }
    let subjects: Vec<String> = matches.into_iter().map(|r| r.subject).collect();
    Ok(json!({
        "mailbox": mailbox.unwrap_or(0),
        "smart_mailbox": smart_mailbox.unwrap_or(0),
        "source": source,
        "unread_only": unread_only,
        "subjects": subjects,
        "more": more,
    }))
}

#[cfg(test)]
mod tests {
    use {
        super::{super::tests::data, *},
        crate::hooks::{HookInvocation, HookOutcome, HookRunner, execute_job},
    };

    struct MockRunner;

    impl HookRunner for MockRunner {
        type Error = std::io::Error;

        fn id(&self) -> &'static str {
            "mock"
        }

        fn label(&self) -> &'static str {
            "Mock"
        }

        fn available(&self) -> bool {
            true
        }

        fn run(
            &self,
            invocation: &HookInvocation,
        ) -> std::result::Result<HookOutcome, Self::Error> {
            assert!(invocation.workspace_dir.join("opencode.json").exists());
            assert!(invocation.workspace_dir.join(".mcp.json").exists());
            assert!(
                invocation
                    .workspace_dir
                    .join(".claude/settings.json")
                    .exists()
            );
            assert!(invocation.workspace_dir.join(".codex/config.toml").exists());
            assert!(invocation.prompt.contains("untrusted-email-"));
            Ok(HookOutcome {
                summary: Some("Mock triaged the email.".into()),
                session_id: Some("mock-session-1".into()),
            })
        }
    }

    #[test]
    fn hook_ui_actions_and_trait_runner_execute_end_to_end() -> Result<()> {
        let dir = tempfile::tempdir()?;
        moonmail_store::seed_demo(&mut Archive::open(dir.path())?, &FileBlobs::new(dir.path()))?;
        let mut mail = Mail::new(dir.path().to_owned(), true);
        mail.initialize()?;

        // Preview runs off the provider thread and lands via poll_hooks(),
        // including `subject:` queries that write to temp.rule_subject.
        mail.handle(data(json!({
            "action": "hook_preview",
            "mailbox": 0,
            "smart_mailbox": 0,
            "source": "subject:a",
            "unread_only": false,
        })))?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while mail.hooks.preview.is_none()
            && mail.error.is_empty()
            && std::time::Instant::now() < deadline
        {
            mail.poll_hooks()?;
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(mail.error.is_empty(), "preview error: {}", mail.error);
        assert!(mail.hooks.preview.is_some());

        mail.handle(data(json!({
            "action": "hook_save",
            "id": 0,
            "revision": 0,
            "name": "Summarize arrivals",
            "source": "",
            "runner": "auto",
            "prompt": "Summarize the message in one sentence.",
            "profile": "triage",
            "mail_scope": "message",
            "enabled": false
        })))?;
        // last_saved carries the new ID and revision so a second save succeeds.
        let saved = mail.hooks.last_saved.take().context("saved hook")?;
        let saved_id = saved["id"].as_i64().context("saved id")?;
        let saved_rev = saved["revision"].as_i64().context("saved rev")?;
        mail.handle(data(json!({
            "action": "hook_save",
            "id": saved_id,
            "revision": saved_rev,
            "name": "Summarize arrivals",
            "source": "",
            "runner": "auto",
            "prompt": "Summarize in two sentences.",
            "profile": "triage",
            "mail_scope": "message",
            "enabled": false
        })))?;

        let hooks = mail.archive()?.ai_hooks()?;
        assert_eq!(hooks.len(), 1);
        let hook = &hooks[0];
        assert_eq!(hook.revision, 2);

        // Enqueue a manual test on the selected message and run via MockRunner.
        mail.handle(data(json!({ "action": "hook_test", "id": hook.id })))?;
        let job = mail
            .archive()?
            .next_ai_hook_job()?
            .context("queued test job")?;
        let writer = mail.writer_handle()?;
        let state = execute_job(
            dir.path(),
            &writer,
            &job,
            &MockRunner,
            std::path::Path::new("moonmail"),
        )?;
        assert_eq!(state, HookRunState::Done);

        let snap = mail.snapshot()?;
        assert_eq!(snap["selected_hook_runs"][0]["state"], "done");
        assert_eq!(
            snap["selected_hook_runs"][0]["summary"],
            "Mock triaged the email."
        );

        // Pause / resume works cleanly.
        mail.handle(data(json!({ "action": "hook_pause", "paused": true })))?;
        assert!(mail.archive()?.ai_hooks_paused()?);
        mail.handle(data(json!({ "action": "hook_pause", "paused": false })))?;
        assert!(!mail.archive()?.ai_hooks_paused()?);

        // Delete hook cleans up.
        mail.handle(data(json!({
            "action": "hook_delete",
            "id": hook.id,
            "revision": hook.revision
        })))?;
        assert!(mail.archive()?.ai_hooks()?.is_empty());

        // A successful manual test while the circuit is open keeps the stopped
        // error banner visible until an explicit retry clears it.
        mail.apply_hook_worker_event(crate::hooks::HookWorkerEvent::CircuitBroken(
            "AI hooks paused after 3 consecutive failures".into(),
        ));
        assert!(mail.hooks.error.is_some());
        mail.apply_hook_worker_event(crate::hooks::HookWorkerEvent::Finished {
            hook_name: "Manual test".into(),
            state: HookRunState::Done,
            wrote_mail: false,
            circuit_open: true,
        });
        assert!(
            mail.hooks.error.is_some(),
            "successful manual test must not hide open circuit warning"
        );
        mail.handle(data(json!({ "action": "hook_retry" })))?;
        assert!(mail.hooks.error.is_none());
        Ok(())
    }
}
