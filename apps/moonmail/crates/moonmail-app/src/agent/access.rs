//! Server-side authentication and per-account capability enforcement for
//! Moonmail's MCP server and agent CLI.

use {
    super::tools::Tool,
    crate::action::Action,
    anyhow::{Result, bail},
    moonmail_network::Account,
    moonmail_store::{AgentRecord, Archive, Capability},
    secrecy::SecretString,
    std::{collections::BTreeSet, path::Path},
};

/// How an agent call is authenticated.
pub enum AgentAuth {
    /// External MCP client or CLI caller presenting a `mmk_*` API key.
    Key(SecretString),
    /// Internal trusted caller (pre-authorized scoped hook run or in-process tests).
    TrustedLocal,
}

/// Resolved authorization context loaded fresh from SQLite on every call so
/// revocations, rotations, and permission edits take effect immediately.
pub struct AccessContext {
    agent: Option<AgentRecord>,
}

impl AccessContext {
    pub fn trusted_local() -> Self {
        Self { agent: None }
    }

    pub fn resolve(root: &Path, auth: &AgentAuth) -> Result<Self> {
        match auth {
            AgentAuth::TrustedLocal => Ok(Self { agent: None }),
            AgentAuth::Key(secret) => {
                let archive = Archive::open(root)?;
                if !archive.agent_access_enabled()? {
                    bail!(
                        "Agent access is disabled. Turn it on in Settings → Agents & MCP or run `moonmail agent access on`."
                    );
                }
                let Some(record) = archive.authenticate_agent(secret)? else {
                    bail!(
                        "Invalid or revoked agent key. Create or rotate a key in Settings → Agents & MCP or run `moonmail agent keys list`."
                    );
                };
                Ok(Self {
                    agent: Some(record),
                })
            },
        }
    }

    pub fn agent(&self) -> Option<&AgentRecord> {
        self.agent.as_ref()
    }

    pub fn agent_id(&self) -> Option<&str> {
        self.agent.as_ref().map(|record| record.id.as_str())
    }

    /// Activity log source tag (`mcp:<name>` or `cli:<name>`, capped to 32 bytes).
    pub fn source_label(&self, transport: &str) -> String {
        let Some(record) = &self.agent else {
            return transport.to_owned();
        };
        let raw = format!("{transport}:{}", record.name);
        if raw.len() <= 32 {
            return raw;
        }
        let mut end = 32;
        while !raw.is_char_boundary(end) {
            end -= 1;
        }
        raw[..end].to_owned()
    }

    /// True if `tool` should be exposed in `tools/list` and callable by this context.
    pub fn tool_visible(&self, tool: &Tool) -> bool {
        let Some(agent) = &self.agent else {
            return true;
        };
        match tool.name {
            // Agents never connect accounts or touch credentials/settings.
            "add_account" => false,
            "undo" => {
                agent.allows_any_account(Capability::Flags)
                    || agent.allows_any_account(Capability::Move)
                    || agent.allows_any_account(Capability::Trash)
                    || agent.allows_any_account(Capability::Draft)
            },
            "move" => {
                agent.allows_any_account(Capability::Move)
                    || agent.allows_any_account(Capability::Trash)
            },
            "app_state" => {
                agent.allows_any_account(Capability::Read)
                    || agent.allows_any_account(Capability::CalendarRead)
            },
            "sync" => {
                agent.allows_any_account(Capability::Move)
                    || agent.allows_any_account(Capability::Flags)
                    || agent.allows_any_account(Capability::Folders)
            },
            "app_action" => {
                agent.allows_any_account(Capability::Flags)
                    || agent.allows_any_account(Capability::Move)
                    || agent.allows_any_account(Capability::Trash)
                    || agent.allows_any_account(Capability::Draft)
                    || agent.allows_any_account(Capability::Send)
                    || agent.allows_any_account(Capability::Rules)
                    || agent.allows_any_account(Capability::Folders)
                    || agent.allows_any_account(Capability::CalendarWrite)
            },
            _ => tool
                .capability
                .is_some_and(|cap| agent.allows_any_account(cap)),
        }
    }

    pub fn allows(&self, account: &str, cap: Capability) -> bool {
        match &self.agent {
            None => true,
            Some(agent) => agent.allows(account, cap),
        }
    }

    pub fn allows_any(&self, cap: Capability) -> bool {
        match &self.agent {
            None => true,
            Some(agent) => agent.allows_any_account(cap),
        }
    }

    pub fn require(&self, account: &str, cap: Capability) -> Result<()> {
        if let Some(agent) = &self.agent
            && !agent.allows(account, cap)
        {
            let base_note = cap
                .base()
                .filter(|base| !agent.allows(account, *base))
                .map(|base| format!(" (requires base `{}`)", base.as_str()))
                .unwrap_or_default();
            bail!(
                "Permission denied: agent `{}` lacks `{}` on account `{account}`{base_note}. Grant it in Settings → Agents & MCP or `moonmail agent permissions`.",
                agent.name,
                cap.as_str(),
            );
        }
        Ok(())
    }

    pub fn require_any(&self, cap: Capability) -> Result<()> {
        if let Some(agent) = &self.agent
            && !agent.allows_any_account(cap)
        {
            bail!(
                "Permission denied: agent `{}` lacks `{}` on any account. Grant it in Settings → Agents & MCP or `moonmail agent permissions`.",
                agent.name,
                cap.as_str(),
            );
        }
        Ok(())
    }

    /// True if this caller holds `cap` on every known account in this archive.
    pub fn allows_all_known(
        &self,
        root: &Path,
        archive: &Archive,
        cap: Capability,
    ) -> Result<bool> {
        if self.agent.is_none() {
            return Ok(true);
        }
        let accounts = known_accounts(root, archive)?;
        if accounts.is_empty() {
            return Ok(self.allows_any(cap));
        }
        Ok(accounts.iter().all(|account| self.allows(account, cap)))
    }

    /// Require `cap` on every known account in this archive (used for
    /// archive-wide mutations such as global AI hooks or saved searches).
    pub fn require_all_known(&self, root: &Path, archive: &Archive, cap: Capability) -> Result<()> {
        if self.agent.is_none() {
            return Ok(());
        }
        let accounts = known_accounts(root, archive)?;
        if accounts.is_empty() {
            return self.require_any(cap);
        }
        for account in &accounts {
            self.require(account, cap)?;
        }
        Ok(())
    }

    /// Accounts granted `cap` for this caller (`None` when unrestricted).
    /// Starts from explicit permission entries and only enumerates archive
    /// accounts when a wildcard `"*"` grant needs expansion.
    pub fn allowed_accounts(
        &self,
        root: &Path,
        archive: &Archive,
        cap: Capability,
    ) -> Result<Option<Vec<String>>> {
        let Some(agent) = &self.agent else {
            return Ok(None);
        };
        let has_wildcard = agent
            .permissions
            .get("*")
            .is_some_and(|caps| caps.effective().has(cap));
        let mut candidates: BTreeSet<String> = if has_wildcard {
            known_accounts(root, archive)?.into_iter().collect()
        } else {
            BTreeSet::new()
        };
        for key in agent.permissions.keys() {
            if key != "*" && !key.trim().is_empty() {
                candidates.insert(key.clone());
            }
        }
        Ok(Some(
            candidates
                .into_iter()
                .filter(|account| agent.allows(account, cap))
                .collect(),
        ))
    }

    /// Enforce capability for a UI `app_action` command by action name.
    pub(crate) fn check_app_action(&self, action: Action) -> Result<()> {
        let Some(required) = app_action_capability(action) else {
            bail!("Action `{action}` is not permitted for agents");
        };
        self.require_any(required)
    }
}

/// Read an agent API key from a file path (used for `MOONMAIL_AGENT_KEY_FILE`
/// so secrets never appear in process arguments or shell history).
pub fn read_key_from_file(path: &Path) -> Result<SecretString> {
    let raw = std::fs::read_to_string(path).map_err(|error| {
        anyhow::anyhow!(
            "Could not read agent key file `{}`: {error}",
            path.display()
        )
    })?;
    let trimmed = raw.trim();
    anyhow::ensure!(
        !trimmed.is_empty(),
        "Agent key file `{}` is empty",
        path.display()
    );
    Ok(SecretString::from(trimmed.to_owned()))
}

/// Map every allowed UI `app_action` name to its required capability.
pub(crate) fn app_action_capability(action: Action) -> Option<Capability> {
    match action {
        // Calendar read/navigation
        Action::CalendarFolder
        | Action::CalendarJump
        | Action::CalendarLoad
        | Action::CalendarOpen => Some(Capability::CalendarRead),
        // Calendar writes
        Action::CalendarInvite
        | Action::CalendarAccept
        | Action::CalendarAttach
        | Action::CalendarConnect => Some(Capability::CalendarWrite),
        // Mail navigation & selection
        Action::Account
        | Action::Attachments
        | Action::ClearSelection
        | Action::ColumnsEdit
        | Action::DraftsFirst
        | Action::DraftsNext
        | Action::Expand
        | Action::Filter
        | Action::First
        | Action::Folder
        | Action::Inbox
        | Action::KeywordFirst
        | Action::KeywordNext
        | Action::Layout
        | Action::ListPosition
        | Action::Move
        | Action::Next
        | Action::OutboxFirst
        | Action::OutboxNext
        | Action::PartitionChoose
        | Action::PartitionClose
        | Action::PartitionField
        | Action::PartitionFirst
        | Action::PartitionNext
        | Action::PartitionOpen
        | Action::People
        | Action::Previous
        | Action::Related
        | Action::RelatedFirst
        | Action::RelatedMode
        | Action::RelatedNext
        | Action::RelatedSort
        | Action::RuleFirst
        | Action::RuleNext
        | Action::Search
        | Action::SearchOpen
        | Action::SeekThread
        | Action::SeekUnread
        | Action::Select
        | Action::Sort
        | Action::ThreadBranch
        | Action::ThreadFirst
        | Action::ThreadNext
        | Action::Threaded
        | Action::ToggleSelection => Some(Capability::Read),
        // Flags & keywords
        Action::GmailLabelSet
        | Action::KeywordAccount
        | Action::KeywordDiscard
        | Action::KeywordLabel
        | Action::KeywordRetry
        | Action::KeywordSet
        | Action::SelectionFlag
        | Action::Star
        | Action::ThreadRead
        | Action::ThreadUnread
        | Action::Unread => Some(Capability::Flags),
        // Move & copy
        Action::ArchiveMessages
        | Action::CancelMove
        | Action::ChooseCopy
        | Action::ChooseMove
        | Action::CopyMessages
        | Action::DismissMove
        | Action::MoveMessages
        | Action::UndoMove => Some(Capability::Move),
        // Trash
        Action::TrashMessages => Some(Capability::Trash),
        // Drafts
        Action::Compose
        | Action::Draft
        | Action::DraftAccount
        | Action::DraftClose
        | Action::DraftDetach
        | Action::DraftDiscard
        | Action::DraftIdentity
        | Action::DraftMarkdown
        | Action::DraftOpen
        | Action::DraftSignature
        | Action::Forward
        | Action::ForwardAttachment
        | Action::ForwardText
        | Action::OutboxCancel
        | Action::OutboxEdit
        | Action::QueueOnly
        | Action::Reply
        | Action::ReplyAll
        | Action::ReplyList => Some(Capability::Draft),
        // Send (still gated by human approval card)
        Action::Queue => Some(Capability::Send),
        // Rules & saved searches
        Action::RuleApply
        | Action::RuleDelete
        | Action::RuleSave
        | Action::SearchDelete
        | Action::SearchSave => Some(Capability::Rules),
        // Folders & sync
        Action::CancelSync
        | Action::ExpungeDismiss
        | Action::FolderCancel
        | Action::FolderCreate
        | Action::FolderDelete
        | Action::FolderDismiss
        | Action::FolderRename
        | Action::FolderRole
        | Action::FolderSync
        | Action::Reindex
        | Action::Sync => Some(Capability::Folders),
        _ => None,
    }
}

/// All accounts known in this archive (connected accounts + mailboxes,
/// messages, drafts, outbox, and mail events).
pub fn known_accounts(root: &Path, archive: &Archive) -> Result<Vec<String>> {
    let mut accounts = BTreeSet::new();
    for account in Account::load_all(root)? {
        if !account.email.trim().is_empty() {
            accounts.insert(account.email);
        }
    }
    for account in archive.distinct_accounts()? {
        if !account.trim().is_empty() {
            accounts.insert(account);
        }
    }
    Ok(accounts.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        anyhow::Context,
        moonmail_store::{AgentPreset, Draft, FileBlobs, IncomingMessage},
        serde_json::json,
    };

    fn call(
        root: &Path,
        key: &SecretString,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<serde_json::Value> {
        crate::agent::tools::call_with_auth(
            root,
            "mcp",
            &AgentAuth::Key(key.clone()),
            tool,
            args.as_object().context("args")?,
        )
    }

    #[test]
    fn draft_and_archive_hooks_enforce_full_write_capabilities() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let box_a = archive.mailbox("a@example.com", "INBOX")?;
        let _box_b = archive.mailbox("b@example.com", "INBOX")?;

        // Agent with Read + Rules + Draft (NO Flags/Move/Trash) on A.
        let (agent, key) = archive.create_agent(
            "DraftNoFlags",
            AgentPreset::ReadOnly,
            &["a@example.com".to_owned()],
        )?;
        archive.set_agent_account_capability(
            &agent.id,
            "a@example.com",
            Capability::Rules,
            true,
        )?;
        archive.set_agent_account_capability(
            &agent.id,
            "a@example.com",
            Capability::Draft,
            true,
        )?;

        // Full agent on A ONLY (no access on B).
        let (_, key_full_a) = archive.create_agent(
            "FullOnlyA",
            AgentPreset::Full,
            &["a@example.com".to_owned()],
        )?;
        drop(archive);

        // Draft hook exposes set_flag/set_keyword/move, so Draft-only agent is denied.
        assert!(
            call(
                dir.path(),
                &key,
                "hook_save",
                json!({
                    "name": "Draft bypass",
                    "mailbox": box_a,
                    "profile": "draft",
                    "mail_scope": "message",
                    "prompt": "triage and draft",
                }),
            )
            .is_err()
        );
        // Archive-scoped triage hook on A-only full agent is denied (could touch B).
        assert!(
            call(
                dir.path(),
                &key_full_a,
                "hook_save",
                json!({
                    "name": "Archive write",
                    "mailbox": box_a,
                    "profile": "triage",
                    "mail_scope": "archive",
                    "prompt": "triage all",
                }),
            )
            .is_err()
        );
        // Message-scoped draft hook on A-only full agent succeeds.
        assert!(
            call(
                dir.path(),
                &key_full_a,
                "hook_save",
                json!({
                    "name": "Scoped draft hook",
                    "mailbox": box_a,
                    "profile": "draft",
                    "mail_scope": "message",
                    "prompt": "draft reply",
                }),
            )
            .is_ok()
        );
        Ok(())
    }

    #[test]
    fn wildcard_grants_and_events_sql_filtering_work_without_starvation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let parser = moonmail_mime::StalwartParser::default();
        let mut archive = Archive::open(dir.path())?;
        let box_a = archive.mailbox("a@example.com", "INBOX")?;
        let box_b = archive.mailbox("b@example.com", "INBOX")?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1_700_000_000, |d| d.as_secs() as i64);

        // 6 events in denied account B FIRST, followed by 2 events in allowed account A.
        for i in 0..6 {
            archive.ingest(
                &parser,
                &blobs,
                IncomingMessage {
                    account: "b@example.com",
                    mailbox: box_b,
                    origin: &format!("ev:b:{i}"),
                    epoch: 1,
                    uid: Some(i + 1),
                    seen: false,
                    starred: false,
                    received_at: now,
                    raw: format!(
                        "Message-ID: <ev-b-{i}@example.com>\r\nFrom: b@example.com\r\nSubject: B-{i}\r\n\r\nb"
                    )
                    .as_bytes(),
                },
            )?;
        }
        for i in 0..2 {
            archive.ingest(
                &parser,
                &blobs,
                IncomingMessage {
                    account: "a@example.com",
                    mailbox: box_a,
                    origin: &format!("ev:a:{i}"),
                    epoch: 1,
                    uid: Some(i + 1),
                    seen: false,
                    starred: false,
                    received_at: now,
                    raw: format!(
                        "Message-ID: <ev-a-{i}@example.com>\r\nFrom: a@example.com\r\nSubject: A-{i}\r\n\r\na"
                    )
                    .as_bytes(),
                },
            )?;
            archive.save_draft(&Draft {
                id: format!("wc-draft-a-{i}"),
                account: "a@example.com".into(),
                recipients: "x@example.com".into(),
                subject: format!("WC A {i}"),
                body: "a".into(),
                ..Default::default()
            })?;
        }
        archive.save_draft(&Draft {
            id: "wc-draft-b".into(),
            account: "b@example.com".into(),
            recipients: "y@example.com".into(),
            subject: "WC B".into(),
            body: "b".into(),
            ..Default::default()
        })?;

        // Grant wildcard `*` Read + Flags, with explicit denial on b@example.com.
        let (agent, key) = archive.create_agent("WildcardBot", AgentPreset::ReadOnly, &[])?;
        archive.set_agent_account_capability(&agent.id, "*", Capability::Read, true)?;
        archive.set_agent_account_capability(&agent.id, "*", Capability::Flags, true)?;
        archive.set_agent_account_capability(
            &agent.id,
            "b@example.com",
            Capability::Read,
            false,
        )?;
        drop(archive);

        // Wildcard expands to real account A while respecting explicit denial on B.
        let search = call(dir.path(), &key, "search", json!({"limit": 10}))?;
        assert_eq!(search["messages"].as_array().map_or(0, Vec::len), 2);
        let drafts = call(dir.path(), &key, "drafts", json!({"limit": 10}))?;
        assert_eq!(drafts["drafts"].as_array().map_or(0, Vec::len), 2);

        // Explicit-only grants return allowed accounts directly without wildcard expansion.
        let (_, explicit_key) = Archive::open(dir.path())?.create_agent(
            "ExplicitOnly",
            AgentPreset::ReadOnly,
            &["a@example.com".into()],
        )?;
        let explicit_ctx = AccessContext::resolve(dir.path(), &AgentAuth::Key(explicit_key))?;
        let archive = Archive::open(dir.path())?;
        assert_eq!(
            explicit_ctx.allowed_accounts(dir.path(), &archive, Capability::Read)?,
            Some(vec!["a@example.com".to_owned()])
        );
        assert_eq!(
            explicit_ctx.allowed_accounts(dir.path(), &archive, Capability::Move)?,
            Some(Vec::new())
        );
        drop(archive);

        // Events SQL filter skips the 6 denied B events before LIMIT=2 and returns A's 2 events!
        let evs = call(dir.path(), &key, "events", json!({"after": 0, "limit": 2}))?;
        let list = evs["events"].as_array().context("events")?;
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|e| e["account"] == "a@example.com"));
        assert_eq!(evs["next"], list[1]["id"]);
        assert_eq!(evs["latest"], list[1]["id"]);

        // Atomic activity + action commit exposes action_id immediately in activity_after.
        let msg_a_id = list[0]["message_id"].as_u64().context("msg_a")?;
        let res = call(
            dir.path(),
            &key,
            "set_flag",
            json!({"ids": [msg_a_id], "flag": "seen", "value": true}),
        )?;
        let action_id = res["action_id"].as_str().context("action_id")?;
        let entries = Archive::open(dir.path())?.activity_after(0, 100)?;
        let row = entries
            .iter()
            .find(|e| e.action_id.as_deref() == Some(action_id))
            .context("activity row has action_id atomically")?;
        assert!(row.reversible);
        Ok(())
    }

    #[test]
    fn removed_assistant_stays_disabled_and_merged_local_move_is_not_reversible() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let parser = moonmail_mime::StalwartParser::default();
        let mut archive = Archive::open(dir.path())?;
        let folder_a = archive.mailbox("local", "FolderA")?;
        let folder_b = archive.mailbox("local", "FolderB")?;
        let msg = archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "local",
                mailbox: folder_a,
                origin: "local:copy-merge",
                epoch: 0,
                uid: None,
                seen: false,
                starred: false,
                received_at: 1_700_000_000,
                raw: b"Message-ID: <cm@local>\r\nFrom: a@local\r\nSubject: CopyMerge\r\n\r\nhi",
            },
        )?;
        let (_, key) = archive.create_agent("LocalMover", AgentPreset::Full, &["local".into()])?;
        drop(archive);

        // 1. Provision Assistant, then delete it -> subsequent prepare() must NOT recreate it!
        crate::agent::workspace::prepare(dir.path(), true)?;
        assert!(
            crate::agent::workspace::assistant_key_path(dir.path()).exists(),
            "first launch provisions assistant"
        );
        Archive::open(dir.path())?.delete_agent(crate::agent::workspace::BUILTIN_ASSISTANT_NAME)?;
        crate::agent::workspace::remove_assistant_key_file(dir.path());
        crate::agent::workspace::prepare(dir.path(), true)?;
        assert!(
            !crate::agent::workspace::assistant_key_path(dir.path()).exists(),
            "removed assistant must not be re-provisioned on next launch"
        );
        assert!(
            Archive::open(dir.path())?
                .agent_by_id_or_name(crate::agent::workspace::BUILTIN_ASSISTANT_NAME)?
                .is_none()
        );

        // 2. Copy local msg A -> B, then move A -> B -> merges into existing B, so NOT reversible!
        call(
            dir.path(),
            &key,
            "copy",
            json!({"ids": [msg.0], "from": folder_a, "to": folder_b}),
        )?;
        assert_eq!(
            Archive::open(dir.path())?.message_mailbox_ids(msg)?,
            vec![folder_a, folder_b]
        );
        let merged = call(
            dir.path(),
            &key,
            "move",
            json!({"ids": [msg.0], "from": folder_a, "to": folder_b}),
        )?;
        assert_eq!(
            merged["reversible"], false,
            "merging into an existing destination copy must not be marked reversible"
        );
        let action_id = merged["action_id"].as_str().context("action_id")?;
        assert!(call(dir.path(), &key, "undo", json!({"action_id": action_id})).is_err());
        assert_eq!(
            Archive::open(dir.path())?.message_mailbox_ids(msg)?,
            vec![folder_b],
            "existing destination copy B remains intact"
        );
        Ok(())
    }
}
