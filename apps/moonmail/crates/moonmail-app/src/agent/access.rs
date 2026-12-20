//! Server-side authentication and per-account capability enforcement for
//! Moonmail's MCP server and agent CLI.

use {
    super::tools::Tool,
    anyhow::{Result, bail},
    moonmail_core::MailRepository,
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
    pub fn allowed_accounts(&self, cap: Capability) -> Option<Vec<String>> {
        self.agent.as_ref().map(|agent| {
            agent
                .permissions
                .keys()
                .filter(|account| agent.allows(account, cap))
                .cloned()
                .collect()
        })
    }

    /// Enforce capability for a UI `app_action` command by action name.
    pub fn check_app_action(&self, action: &str) -> Result<()> {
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
pub fn app_action_capability(action: &str) -> Option<Capability> {
    match action {
        // Calendar read/navigation
        "calendar_folder" | "calendar_jump" | "calendar_load" | "calendar_open" => {
            Some(Capability::CalendarRead)
        },
        // Calendar writes
        "calendar_invite" | "calendar_accept" | "calendar_attach" | "calendar_connect" => {
            Some(Capability::CalendarWrite)
        },
        // Mail navigation & selection
        "account" | "attachments" | "clear_selection" | "columns_edit" | "drafts_first"
        | "drafts_next" | "expand" | "filter" | "first" | "folder" | "inbox" | "keyword_first"
        | "keyword_next" | "layout" | "list_position" | "move" | "next" | "outbox_first"
        | "outbox_next" | "partition_choose" | "partition_close" | "partition_field"
        | "partition_first" | "partition_next" | "partition_open" | "people" | "previous"
        | "related" | "related_first" | "related_mode" | "related_next" | "related_sort"
        | "rule_first" | "rule_next" | "search" | "search_open" | "seek_thread" | "seek_unread"
        | "select" | "sort" | "thread_branch" | "thread_first" | "thread_next" | "threaded"
        | "toggle_selection" => Some(Capability::Read),
        // Flags & keywords
        "gmail_label_set" | "keyword_account" | "keyword_discard" | "keyword_label"
        | "keyword_retry" | "keyword_set" | "selection_flag" | "star" | "thread_read"
        | "thread_unread" | "unread" => Some(Capability::Flags),
        // Move & copy
        "archive_messages" | "cancel_move" | "choose_copy" | "choose_move" | "copy_messages"
        | "dismiss_move" | "move_messages" | "undo_move" => Some(Capability::Move),
        // Trash
        "trash_messages" => Some(Capability::Trash),
        // Drafts
        "compose" | "draft" | "draft_account" | "draft_close" | "draft_detach"
        | "draft_discard" | "draft_identity" | "draft_markdown" | "draft_open"
        | "draft_signature" | "forward" | "forward_attachment" | "forward_text"
        | "outbox_cancel" | "outbox_edit" | "queue_only" | "reply" | "reply_all" | "reply_list" => {
            Some(Capability::Draft)
        },
        // Send (still gated by human approval card)
        "queue" => Some(Capability::Send),
        // Rules & saved searches
        "rule_apply" | "rule_delete" | "rule_save" | "search_delete" | "search_save" => {
            Some(Capability::Rules)
        },
        // Folders & sync
        "cancel_sync" | "expunge_dismiss" | "folder_cancel" | "folder_create" | "folder_delete"
        | "folder_dismiss" | "folder_rename" | "folder_role" | "folder_sync" | "reindex"
        | "sync" => Some(Capability::Folders),
        _ => None,
    }
}

/// All accounts known in this archive (connected accounts + mailbox accounts).
pub fn known_accounts(root: &Path, archive: &Archive) -> Result<Vec<String>> {
    let mut accounts = BTreeSet::new();
    for account in Account::load_all(root)? {
        if !account.email.trim().is_empty() {
            accounts.insert(account.email);
        }
    }
    for mailbox in archive.mailboxes()? {
        if !mailbox.account.trim().is_empty() {
            accounts.insert(mailbox.account);
        }
    }
    Ok(accounts.into_iter().collect())
}
