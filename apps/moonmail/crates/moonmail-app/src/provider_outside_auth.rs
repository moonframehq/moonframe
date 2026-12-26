//! Window-side per-account authorization and state redaction for agent
//! requests (`app_state`, `app_action`, `show_message`, `open_draft`, `sync`).
//!
//! Every request carrying an `agent_id` is re-authenticated against the live
//! `agents` table before mutating window state, every concrete message/folder/
//! draft/rule/operation target is checked against per-account capabilities, and
//! every returned window snapshot is filtered to accounts the agent may read.

use {
    super::*,
    moonmail_store::{AgentRecord, AgentRequest, Capability},
    std::collections::BTreeSet,
};

/// Maximum rows reported by `app_state` / `app_action`.
const STATE_ROWS: usize = 50;

impl Mail {
    /// Load and verify the calling agent for a pending request. Returns `None`
    /// only for trusted local (non-key) requests.
    pub(super) fn resolve_request_agent(
        &self,
        request: &AgentRequest,
    ) -> Result<Option<AgentRecord>> {
        let Some(agent_id) = request.agent_id.as_deref() else {
            return Ok(None);
        };
        let archive = self.archive()?;
        if !archive.agent_access_enabled()? {
            bail!(
                "Agent access is disabled. Turn it on in Settings → Agents & MCP or run `moonmail agent access on`."
            );
        }
        let Some(agent) = archive
            .agent_by_id_or_name(agent_id)?
            .filter(|record| record.id == agent_id)
        else {
            bail!("Invalid or revoked agent key");
        };
        if !agent.is_active() {
            bail!("Invalid or revoked agent key");
        }
        Ok(Some(agent))
    }

    /// Enforce per-account capabilities for a window request BEFORE executing it.
    pub(super) fn authorize_agent_request(
        &self,
        agent: &AgentRecord,
        request: &AgentRequest,
    ) -> Result<()> {
        let archive = self.archive()?;
        match request.kind.as_str() {
            "open_draft" => {
                let draft = archive
                    .draft(&request.target)?
                    .context("The draft no longer exists")?;
                require_account(agent, &draft.account, Capability::Read)?;
            },
            "show_message" => {
                let id: u64 = request.target.parse().context("Invalid message ID")?;
                let account = archive.message_account(MessageId(id))?;
                require_account(agent, &account, Capability::Read)?;
            },
            "show_search" => {
                require_any(agent, Capability::Read)?;
            },
            "sync" => {
                if !(agent.allows_any_account(Capability::Move)
                    || agent.allows_any_account(Capability::Flags)
                    || agent.allows_any_account(Capability::Folders))
                {
                    require_any(agent, Capability::Folders)?;
                }
            },
            "state" => {
                if !(agent.allows_any_account(Capability::Read)
                    || agent.allows_any_account(Capability::CalendarRead))
                {
                    require_any(agent, Capability::Read)?;
                }
            },
            "action" => {
                let message: serde_json::Value =
                    serde_json::from_str(&request.target).context("Invalid UI action")?;
                let action = message
                    .get("action")
                    .and_then(serde_json::Value::as_str)
                    .context("Name the UI action")?;
                let Some(action) = Action::parse(action) else {
                    bail!("Action `{action}` is not permitted for agents");
                };
                self.authorize_ui_action(agent, action, &message)?;
            },
            _ => bail!("Moonmail does not know this request"),
        }
        Ok(())
    }

    fn authorize_ui_action(
        &self,
        agent: &AgentRecord,
        action: Action,
        message: &serde_json::Value,
    ) -> Result<()> {
        let Some(base_cap) = crate::agent::access::app_action_capability(action) else {
            bail!("Action `{action}` is not permitted for agents");
        };
        let archive = self.archive()?;
        let str_field = |key: &str| {
            message
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
        };
        let i64_field = |key: &str| message.get(key).and_then(serde_json::Value::as_i64);

        match action {
            // Read / navigation with explicit target accounts or folders.
            Action::Account => {
                let account = str_field("account");
                if account.is_empty() {
                    require_any(agent, Capability::Read)?;
                } else {
                    require_account(agent, account, Capability::Read)?;
                }
            },
            Action::Folder => {
                if let Some(id) = i64_field("id").filter(|id| *id > 0) {
                    let folder = find_mailbox(archive, id)?;
                    require_account(agent, &folder.account, Capability::Read)?;
                } else {
                    require_any(agent, Capability::Read)?;
                }
            },
            Action::Select | Action::Related | Action::ToggleSelection | Action::Expand => {
                if let Some(id) = i64_field("id").filter(|id| *id > 0) {
                    let account = archive.message_account(MessageId(id as u64))?;
                    require_account(agent, &account, Capability::Read)?;
                } else {
                    require_any(agent, Capability::Read)?;
                }
            },
            Action::ThreadBranch => {
                for key in ["group", "id"] {
                    if let Some(id) = i64_field(key).filter(|id| *id > 0) {
                        let account = archive.message_account(MessageId(id as u64))?;
                        require_account(agent, &account, Capability::Read)?;
                    }
                }
                require_any(agent, Capability::Read)?;
            },
            Action::KeywordFirst | Action::KeywordNext => {
                let account = str_field("account");
                if !account.is_empty() {
                    require_account(agent, account, Capability::Read)?;
                } else {
                    require_any(agent, Capability::Read)?;
                }
            },
            Action::CalendarFolder
            | Action::CalendarJump
            | Action::CalendarLoad
            | Action::CalendarOpen => {
                let account = str_field("account");
                if !account.is_empty() {
                    require_account(agent, account, Capability::CalendarRead)?;
                } else if let Some(active) = self.current_calendar_account() {
                    require_account(agent, &active, Capability::CalendarRead)?;
                } else {
                    require_any(agent, Capability::CalendarRead)?;
                }
            },
            Action::CalendarInvite
            | Action::CalendarAccept
            | Action::CalendarAttach
            | Action::CalendarConnect => {
                let account = str_field("account");
                if !account.is_empty() {
                    require_account(agent, account, Capability::CalendarWrite)?;
                } else if let Some(active) = self.current_calendar_account() {
                    require_account(agent, &active, Capability::CalendarWrite)?;
                } else {
                    self.require_all_accounts(agent, Capability::CalendarWrite)?;
                }
            },
            // Flag & keyword mutations on selected messages / threads / accounts.
            Action::Star | Action::Unread => {
                let selected = self.selected.as_ref().context("Select a message first")?;
                let account = archive.message_account(selected.summary.id)?;
                require_account(agent, &account, Capability::Flags)?;
            },
            Action::SelectionFlag => {
                let ids = self.move_selection();
                anyhow::ensure!(!ids.is_empty(), "Select a message first");
                require_messages(archive, agent, &ids, Capability::Flags)?;
            },
            Action::ThreadRead | Action::ThreadUnread => {
                let selected = self.selected.as_ref().context("Select a message first")?;
                let id = selected.summary.id;
                let account = archive.message_account(id)?;
                require_account(agent, &account, Capability::Flags)?;
                let thread_ids: Vec<MessageId> = archive
                    .thread_occurrence_seen_states(id)?
                    .into_iter()
                    .map(|(_, msg_id, _)| msg_id)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                require_messages(archive, agent, &thread_ids, Capability::Flags)?;
            },
            Action::KeywordSet | Action::GmailLabelSet => {
                let account = str_field("account");
                anyhow::ensure!(!account.is_empty(), "Choose an existing account");
                require_account(agent, account, Capability::Flags)?;
                let ids = self.move_selection();
                anyhow::ensure!(!ids.is_empty(), "Select a message first");
                require_messages(archive, agent, &ids, Capability::Flags)?;
            },
            Action::KeywordAccount | Action::KeywordLabel => {
                let account = str_field("account");
                anyhow::ensure!(!account.is_empty(), "Choose an existing account");
                require_account(agent, account, Capability::Flags)?;
            },
            Action::KeywordRetry | Action::KeywordDiscard => {
                let account = str_field("account");
                anyhow::ensure!(!account.is_empty(), "Choose an existing account");
                require_account(agent, account, Capability::Flags)?;
                let op_id = i64_field("id").context("Choose a keyword operation")?;
                let op_account = archive
                    .keyword_operation_account(op_id)?
                    .context("No keyword operation with that ID")?;
                require_account(agent, &op_account, Capability::Flags)?;
            },
            // Move, copy & trash mutations.
            Action::ArchiveMessages
            | Action::TrashMessages
            | Action::MoveMessages
            | Action::CopyMessages
            | Action::ChooseMove
            | Action::ChooseCopy => {
                let ids = self.move_selection();
                anyhow::ensure!(!ids.is_empty(), "Select a message first");
                let dest_folder = match action {
                    Action::ArchiveMessages | Action::TrashMessages => None,
                    _ => Some(find_mailbox(
                        archive,
                        i64_field("id").context("Choose a destination folder")?,
                    )?),
                };
                let cap = if action == Action::TrashMessages
                    || dest_folder
                        .as_ref()
                        .is_some_and(|folder| folder.role == Some(MailboxRole::Trash))
                {
                    Capability::Trash
                } else {
                    Capability::Move
                };
                require_messages(archive, agent, &ids, cap)?;
                if let Some(dest) = dest_folder {
                    require_account(agent, &dest.account, cap)?;
                }
            },
            Action::CancelMove | Action::DismissMove | Action::UndoMove => {
                let op_id = i64_field("id").context("Choose a mail operation")?;
                let op_account = archive
                    .move_operation_account(op_id)?
                    .context("No mail operation with that ID")?;
                require_account(agent, &op_account, Capability::Move)?;
            },
            // Draft creation, editing & outbox management.
            Action::Compose => {
                let account = self.compose_account()?;
                require_account(agent, &account, Capability::Draft)?;
            },
            Action::Reply
            | Action::ReplyAll
            | Action::ReplyList
            | Action::Forward
            | Action::ForwardText
            | Action::ForwardAttachment => {
                let detail = self
                    .selected
                    .as_ref()
                    .context("Select a message to reply to")?;
                let original = archive.message_account(detail.summary.id)?;
                require_account(agent, &original, Capability::Read)?;
                let sending_account = if moonmail_network::validate_address(&original).is_ok() {
                    original
                } else {
                    self.configured_account().unwrap_or(original)
                };
                require_account(agent, &sending_account, Capability::Draft)?;
            },
            Action::Draft
            | Action::DraftClose
            | Action::DraftDetach
            | Action::DraftDiscard
            | Action::DraftIdentity
            | Action::DraftMarkdown
            | Action::DraftOpen
            | Action::DraftSignature
            | Action::QueueOnly => {
                let draft_account = self.resolve_draft_account(str_field("id"))?;
                require_account(agent, &draft_account, Capability::Draft)?;
            },
            Action::DraftAccount => {
                let current_account = self.resolve_draft_account(str_field("id"))?;
                require_account(agent, &current_account, Capability::Draft)?;
                let target_account = str_field("account");
                anyhow::ensure!(!target_account.is_empty(), "Choose a sending account");
                require_account(agent, target_account, Capability::Draft)?;
            },
            Action::OutboxCancel | Action::OutboxEdit => {
                let id = i64_field("id").context("Missing outbox item")?;
                let item = archive.outbox_item(id)?;
                require_account(agent, &item.account, Capability::Draft)?;
            },
            // Rules & saved searches.
            Action::RuleSave => {
                let mailbox_id = i64_field("mailbox").context("Missing rule folder")?;
                let folder = find_mailbox(archive, mailbox_id)?;
                require_account(agent, &folder.account, Capability::Rules)?;
                if let Some(dest_id) = i64_field("destination") {
                    let dest = find_mailbox(archive, dest_id)?;
                    require_account(agent, &dest.account, Capability::Rules)?;
                }
                if let Some(rule_id) = i64_field("id").filter(|id| *id > 0) {
                    let existing = archive
                        .keyword_rules()?
                        .into_iter()
                        .find(|rule| rule.id == rule_id)
                        .context("No rule with that ID")?;
                    let existing_folder = find_mailbox(archive, existing.mailbox)?;
                    require_account(agent, &existing_folder.account, Capability::Rules)?;
                }
            },
            Action::RuleDelete => {
                let rule_id = i64_field("id").context("Missing rule identity")?;
                let existing = archive
                    .keyword_rules()?
                    .into_iter()
                    .find(|rule| rule.id == rule_id)
                    .context("No rule with that ID")?;
                let existing_folder = find_mailbox(archive, existing.mailbox)?;
                require_account(agent, &existing_folder.account, Capability::Rules)?;
            },
            Action::RuleApply => {
                let rule_id = i64_field("id").context("Missing rule identity")?;
                let existing = archive
                    .keyword_rules()?
                    .into_iter()
                    .find(|rule| rule.id == rule_id)
                    .context("No rule with that ID")?;
                let existing_folder = find_mailbox(archive, existing.mailbox)?;
                require_account(agent, &existing_folder.account, Capability::Rules)?;
                let ids = self.move_selection();
                anyhow::ensure!(!ids.is_empty(), "Select a message first");
                require_messages(archive, agent, &ids, Capability::Rules)?;
            },
            Action::SearchSave | Action::SearchDelete => {
                self.require_all_accounts(agent, Capability::Rules)?;
            },
            // Folders & sync operations.
            Action::FolderCreate => {
                let account = str_field("account");
                anyhow::ensure!(!account.is_empty(), "Choose an account");
                require_account(agent, account, Capability::Folders)?;
            },
            Action::FolderRename
            | Action::FolderDelete
            | Action::FolderRole
            | Action::FolderSync => {
                let folder_id = i64_field("id").context("Choose a folder")?;
                let folder = find_mailbox(archive, folder_id)?;
                require_account(agent, &folder.account, Capability::Folders)?;
                let account = str_field("account");
                if !account.is_empty() {
                    require_account(agent, account, Capability::Folders)?;
                }
            },
            Action::FolderCancel | Action::FolderDismiss => {
                let op_id = i64_field("id").context("Choose a folder operation")?;
                let op_account = archive
                    .folder_operation_account(op_id)?
                    .context("No folder operation with that ID")?;
                require_account(agent, &op_account, Capability::Folders)?;
            },
            Action::ExpungeDismiss => {
                let op_id = i64_field("id").context("Missing operation")?;
                let op_account = archive
                    .expunge_operation_account(op_id)?
                    .context("No expunge operation with that ID")?;
                require_account(agent, &op_account, Capability::Folders)?;
            },
            Action::Sync | Action::CancelSync | Action::Reindex => {
                self.require_all_accounts(agent, Capability::Folders)?;
            },
            // Remaining pure read/navigation/view-only actions verified against Read.
            _ => {
                require_any(agent, base_cap)?;
            },
        }
        Ok(())
    }

    /// Snapshot of what the window currently shows, filtered strictly to the
    /// accounts `agent` is allowed to read (or unfiltered for trusted local callers).
    pub(super) fn window_state(
        &self,
        agent: Option<&AgentRecord>,
        include_status: bool,
    ) -> Result<serde_json::Value> {
        let archive = self.archive()?;
        let mut account_cache: HashMap<MessageId, String> = HashMap::new();
        let mut msg_readable = |id: MessageId| -> Result<bool> {
            let Some(agent) = agent else {
                return Ok(true);
            };
            let account = match account_cache.get(&id) {
                Some(account) => account.as_str(),
                None => {
                    let fetched = archive.message_account(id)?;
                    account_cache.entry(id).or_insert(fetched).as_str()
                },
            };
            Ok(agent.allows(account, Capability::Read))
        };

        let mut rows = Vec::new();
        for row in &self.page.rows {
            if rows.len() >= STATE_ROWS {
                break;
            }
            if msg_readable(row.id)? {
                rows.push(json!({
                    "id": row.id,
                    "subject": row.subject,
                    "sender": row.sender,
                    "date": row.date_label,
                    "unread": row.unread,
                    "starred": row.starred,
                    "checked": self.checked.contains(&row.id),
                }));
            }
        }

        let folder = match self.query.mailbox {
            Some(id) => archive
                .mailboxes()?
                .into_iter()
                .find(|folder| folder.id == id)
                .filter(|folder| agent.is_none_or(|a| a.allows(&folder.account, Capability::Read)))
                .map(|folder| {
                    json!({ "id": folder.id, "name": folder.name, "account": folder.account })
                }),
            None => None,
        };

        let account = self
            .query
            .account
            .as_ref()
            .filter(|acc| agent.is_none_or(|a| a.allows(acc, Capability::Read)));

        let selected = match &self.selected {
            Some(detail) if msg_readable(detail.summary.id)? => Some(&detail.summary),
            _ => None,
        };

        let related_row = |row: &moonmail_core::MailSummary| {
            json!({
                "id": row.id,
                "subject": row.subject.chars().take(256).collect::<String>(),
                "sender": row.sender.chars().take(96).collect::<String>(),
                "date": row.date,
            })
        };
        let related = match self.related_page()? {
            Some(page) if msg_readable(page.anchor.id)? => {
                let mut rel_rows = Vec::new();
                let mut truncated = false;
                for row in &page.rows {
                    if !msg_readable(row.id)? {
                        continue;
                    }
                    if rel_rows.len() >= 200 {
                        truncated = true;
                        break;
                    }
                    rel_rows.push(related_row(row));
                }
                Some(json!({
                    "mode": self.relationship,
                    "anchor": related_row(&page.anchor),
                    "rows": rel_rows,
                    "more": page.next.is_some() || truncated,
                }))
            },
            _ => None,
        };

        let mut checked = Vec::new();
        for &id in &self.checked {
            if msg_readable(id)? {
                checked.push(id);
            }
        }

        let draft = self
            .draft
            .as_ref()
            .filter(|d| agent.is_none_or(|a| a.allows(&d.account, Capability::Read)));

        let calendar = {
            let raw = self.calendar_agent_state();
            match agent {
                None => raw,
                Some(agent) => filter_calendar_state(agent, raw),
            }
        };

        let status = if include_status || agent.is_none() {
            self.status.as_str()
        } else {
            ""
        };

        Ok(json!({
            "folder": folder,
            "unified_inbox": self.query.unified_inbox,
            "account": account,
            "filter": match self.query.filter {
                ViewFilter::All => "all",
                ViewFilter::Unread => "unread",
                ViewFilter::Starred => "starred",
            },
            "search": self.search,
            "rows": rows,
            "more": self.page.next.is_some(),
            "selected": selected,
            "related": related,
            "checked": checked,
            "draft": draft,
            "layout": self.preferences.layout,
            "list_position": self.preferences.list_position,
            "busy": self.job.is_some(),
            "status": status,
            "error": self.error,
            "calendar": calendar,
        }))
    }

    fn resolve_draft_account(&self, id: &str) -> Result<String> {
        if !id.is_empty()
            && let Some(draft) = self.archive()?.draft(id)?
        {
            return Ok(draft.account);
        }
        if let Some(open) = &self.draft
            && (id.is_empty() || open.id == id)
        {
            return Ok(open.account.clone());
        }
        bail!("No draft with that ID")
    }

    fn current_calendar_account(&self) -> Option<String> {
        let state = self.calendar_agent_state();
        if state
            .get("read_only_folder")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            return None;
        }
        state
            .get("account")
            .and_then(serde_json::Value::as_str)
            .filter(|acc| !acc.is_empty())
            .map(str::to_owned)
    }

    fn require_all_accounts(&self, agent: &AgentRecord, cap: Capability) -> Result<()> {
        let accounts = crate::agent::access::known_accounts(&self.root, self.archive()?)?;
        if accounts.is_empty() {
            return require_any(agent, cap);
        }
        for account in &accounts {
            require_account(agent, account, cap)?;
        }
        Ok(())
    }
}

fn filter_calendar_state(agent: &AgentRecord, raw: serde_json::Value) -> serde_json::Value {
    let Some(obj) = raw.as_object() else {
        return serde_json::Value::Null;
    };
    let is_local_folder = obj
        .get("read_only_folder")
        .and_then(serde_json::Value::as_bool)
        == Some(true);
    let allowed = if is_local_folder {
        agent.allows_any_account(Capability::CalendarRead)
    } else {
        obj.get("account")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|acc| !acc.is_empty() && agent.allows(acc, Capability::CalendarRead))
    };
    if allowed {
        raw
    } else {
        serde_json::Value::Null
    }
}

fn find_mailbox(archive: &Archive, id: i64) -> Result<moonmail_core::Mailbox> {
    archive
        .mailboxes()?
        .into_iter()
        .find(|folder| folder.id == id)
        .context("No folder with that ID")
}

fn require_messages(
    archive: &Archive,
    agent: &AgentRecord,
    ids: &[MessageId],
    cap: Capability,
) -> Result<()> {
    for &id in ids {
        let account = archive.message_account(id)?;
        require_account(agent, &account, cap)?;
    }
    Ok(())
}

fn require_account(agent: &AgentRecord, account: &str, cap: Capability) -> Result<()> {
    if !agent.allows(account, cap) {
        bail!(
            "Permission denied: agent `{}` lacks `{}` on account `{account}`",
            agent.name,
            cap.as_str(),
        );
    }
    Ok(())
}

fn require_any(agent: &AgentRecord, cap: Capability) -> Result<()> {
    if !agent.allows_any_account(cap) {
        bail!(
            "Permission denied: agent `{}` lacks `{}` on any account",
            agent.name,
            cap.as_str(),
        );
    }
    Ok(())
}
