//! Durable mail arrival events, event-triggered AI hooks, and folder-entry
//! matching. Queue draining, token verification, and run audit history live in
//! [`crate::hooks_runs`].
use {
    crate::{Archive, Error, Result},
    moonmail_core::{MailPredicate, MessageId},
    rusqlite::{Connection, OptionalExtension, params, types::Value},
    serde::{Deserialize, Serialize},
};

const MAX_HOOKS: i64 = 50;
const KEEP_EVENTS: i64 = 10_000;
/// Clock-skew grace when checking whether an arriving message is newer than
/// when a hook was enabled.
const ARM_GRACE_SECS: i64 = 300;
const INITIAL_SYNC_AGE_SECS: i64 = 86_400;

/// Hard server-side capability ceiling for an autonomous AI hook run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookProfile {
    // keep-sorted start
    Draft,
    ReadOnly,
    Triage,
    // keep-sorted end
}

impl HookProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Triage => "triage",
            Self::Draft => "draft",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "read_only" => Ok(Self::ReadOnly),
            "triage" => Ok(Self::Triage),
            "draft" => Ok(Self::Draft),
            _ => Err(Error::Invalid(
                "Choose profile `read_only`, `triage`, or `draft`",
            )),
        }
    }
}

/// Which emails a hook run is allowed to read via MCP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookMailScope {
    // keep-sorted start
    Archive,
    Correspondence,
    Message,
    Thread,
    // keep-sorted end
}

impl HookMailScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Thread => "thread",
            Self::Correspondence => "correspondence",
            Self::Archive => "archive",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "message" => Ok(Self::Message),
            "thread" => Ok(Self::Thread),
            "correspondence" => Ok(Self::Correspondence),
            "archive" => Ok(Self::Archive),
            _ => Err(Error::Invalid(
                "Choose mail_scope `message`, `thread`, `correspondence`, or `archive`",
            )),
        }
    }
}

/// One arrival event from `mail_events`, enriched with message metadata for
/// `moonmail watch` and the `events` agent/MCP tool.
#[derive(Clone, Debug, Serialize)]
pub struct MailEvent {
    pub id: i64,
    pub at: i64,
    pub kind: String,
    pub account: String,
    pub mailbox_id: i64,
    pub mailbox: String,
    pub message_id: MessageId,
    pub sender: String,
    pub address: String,
    pub subject: String,
    pub date: i64,
    pub unread: bool,
    pub snippet: String,
    pub initial_sync: bool,
}

/// One event-triggered AI hook definition.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiHook {
    pub id: i64,
    pub revision: i64,
    pub name: String,
    pub enabled: bool,
    pub armed_at: i64,
    /// Specific physical folder, or `None` for all effective Inboxes (unless
    /// `smart_mailbox` is set).
    pub mailbox: Option<i64>,
    pub smart_mailbox: Option<i64>,
    pub source: String,
    pub predicate: Option<MailPredicate>,
    pub runner: String,
    pub model: String,
    pub command: String,
    pub prompt: String,
    pub profile: HookProfile,
    pub mail_scope: HookMailScope,
    pub unread_only: bool,
    pub timeout_secs: u32,
    pub max_per_hour: u32,
}

/// One queued job waiting for the background hook worker.
#[derive(Clone, Debug)]
pub struct AiHookJob {
    pub id: i64,
    pub hook: AiHook,
    pub message_id: MessageId,
    pub mailbox_id: i64,
    pub event_id: Option<i64>,
    pub manual: bool,
}

/// One recorded execution of an AI hook.
#[derive(Clone, Debug, Serialize)]
pub struct AiHookRun {
    pub id: i64,
    pub hook_id: i64,
    pub hook_revision: i64,
    pub hook_name: String,
    pub message_id: MessageId,
    pub mailbox_id: i64,
    pub manual: bool,
    pub runner: String,
    pub profile: HookProfile,
    pub mail_scope: HookMailScope,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub state: crate::HookRunState,
    pub summary: String,
    pub actions: Vec<String>,
    pub draft_id: Option<String>,
    pub error: String,
    pub session_id: Option<String>,
}

/// Verified runtime capability grant for a scoped `moonmail mcp --hook-run` call.
#[derive(Clone, Debug)]
pub struct HookTokenGrant {
    pub run_id: i64,
    pub hook_id: i64,
    pub hook_name: String,
    pub message_id: MessageId,
    pub profile: HookProfile,
    pub mail_scope: HookMailScope,
    pub draft_id: Option<String>,
}

fn decode_hook(row: &rusqlite::Row<'_>) -> rusqlite::Result<(AiHook, Option<String>)> {
    let profile: String = row.get(12)?;
    let scope: String = row.get(13)?;
    Ok((
        AiHook {
            id: row.get(0)?,
            revision: row.get(1)?,
            name: row.get(2)?,
            enabled: row.get(3)?,
            armed_at: row.get(4)?,
            mailbox: row.get(5)?,
            smart_mailbox: row.get(6)?,
            source: row.get(7)?,
            predicate: None,
            runner: row.get(9)?,
            model: row.get(10)?,
            command: row.get(11)?,
            prompt: row.get(14)?,
            profile: HookProfile::parse(&profile).unwrap_or(HookProfile::ReadOnly),
            mail_scope: HookMailScope::parse(&scope).unwrap_or(HookMailScope::Message),
            unread_only: row.get(15)?,
            timeout_secs: u32::try_from(row.get::<_, i64>(16)?.clamp(5, 600)).unwrap_or(90),
            max_per_hour: u32::try_from(row.get::<_, i64>(17)?.clamp(1, 500)).unwrap_or(30),
        },
        row.get(8)?,
    ))
}

const HOOK_SELECT: &str = "SELECT id,revision,name,enabled,armed_at,mailbox_id,smart_mailbox_id,source,predicate,runner,model,command,profile,mail_scope,prompt,unread_only,timeout_secs,max_per_hour FROM ai_hooks";

fn list_hooks(db: &Connection, only_enabled: bool) -> Result<Vec<AiHook>> {
    let sql = if only_enabled {
        format!("{HOOK_SELECT} WHERE enabled=1 ORDER BY id LIMIT {MAX_HOOKS}")
    } else {
        format!("{HOOK_SELECT} ORDER BY id LIMIT {MAX_HOOKS}")
    };
    let mut query = db.prepare(&sql)?;
    query
        .query_map([], decode_hook)?
        .map(|row| {
            let (mut hook, predicate) = row?;
            if let Some(json) = predicate
                && !json.is_empty()
            {
                hook.predicate = Some(serde_json::from_str(&json)?);
            }
            Ok(hook)
        })
        .collect()
}

fn valid_runner(name: &str) -> bool {
    matches!(
        name,
        "auto" | "opencode" | "claude" | "codex" | "herdr" | "tmux" | "command"
    )
}

pub(crate) fn matches_predicate(
    db: &Connection,
    mailbox: i64,
    id: MessageId,
    predicate: &MailPredicate,
) -> Result<bool> {
    let compiled = crate::predicates::compile_for(predicate, true)?;
    if !compiled.terms.is_empty() {
        crate::rules::stage_subjects(db, &[id])?;
    }
    let mut args = vec![Value::from(id.0 as i64), Value::from(mailbox)];
    args.extend(compiled.arguments);
    let sql = format!(
        "SELECT EXISTS(SELECT 1 FROM messages m WHERE m.id=? AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id AND o.mailbox_id=?) AND ({}))",
        compiled.sql
    );
    Ok(db.query_row(&sql, rusqlite::params_from_iter(args), |r| r.get(0))?)
}

/// Record a durable arrival event and enqueue any matching automatic AI hooks.
/// Runs inside the ingest transaction: strictly fast SQLite work, no I/O.
pub(crate) fn on_entry(db: &Connection, mailbox: i64, id: MessageId) -> Result<()> {
    let Some((account, date, seen, role)): Option<(String, i64, bool, Option<String>)> = db
        .query_row(
            &format!(
                "SELECT m.account, COALESCE(m.received_at, m.date), o.seen, {}
                 FROM messages m
                 JOIN occurrences o ON o.message_id=m.id AND o.mailbox_id=?2
                 JOIN mailboxes b ON b.id=o.mailbox_id
                 WHERE m.id=?1",
                crate::queries::EFFECTIVE_ROLE
            ),
            params![id.0 as i64, mailbox],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
    else {
        return Ok(());
    };
    let now: i64 = db.query_row("SELECT unixepoch()", [], |r| r.get(0))?;
    let initial_sync = date > 0 && date < now - INITIAL_SYNC_AGE_SECS;
    db.execute(
        "INSERT INTO mail_events(at,kind,account,mailbox_id,message_id,initial_sync)
         VALUES (?1,'arrived',?2,?3,?4,?5)",
        params![now, account, mailbox, id.0 as i64, initial_sync],
    )?;
    let event_id = db.last_insert_rowid();
    if event_id > KEEP_EVENTS {
        db.execute(
            "DELETE FROM mail_events WHERE id<=?1",
            [event_id - KEEP_EVENTS],
        )?;
    }
    let paused: bool = db
        .query_row("SELECT paused FROM ai_hook_settings", [], |r| r.get(0))
        .optional()?
        .unwrap_or(false);
    if paused {
        return Ok(());
    }
    let hooks = list_hooks(db, true)?;
    if hooks.is_empty() {
        return Ok(());
    }
    let is_inbox = role.as_deref() == Some("inbox");
    for hook in hooks {
        if hook.unread_only && seen {
            continue;
        }
        // Never replay historical messages that predate when the hook was armed.
        if date < hook.armed_at - ARM_GRACE_SECS {
            continue;
        }
        let folder_matches = if hook.smart_mailbox.is_some() {
            true
        } else if let Some(target_box) = hook.mailbox {
            target_box == mailbox
        } else {
            is_inbox
        };
        if !folder_matches {
            continue;
        }
        // Always enforce the hook's own metadata/subject condition, even when a
        // smart mailbox is also selected (smart-mailbox membership is verified
        // post-index on the background worker).
        if let Some(predicate) = &hook.predicate
            && !matches_predicate(db, mailbox, id, predicate)?
        {
            continue;
        }
        // Durable dedup table survives `ai_hook_runs` display-history pruning.
        let already_seen: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM ai_hook_seen WHERE hook_id=?1 AND message_id=?2)",
            params![hook.id, id.0 as i64],
            |r| r.get(0),
        )?;
        if already_seen {
            continue;
        }
        db.execute(
            "INSERT OR IGNORE INTO ai_hook_queue(hook_id,hook_revision,message_id,mailbox_id,event_id,manual,enqueued_at)
             VALUES (?1,?2,?3,?4,?5,0,?6)",
            params![hook.id, hook.revision, id.0 as i64, mailbox, event_id, now],
        )?;
    }
    Ok(())
}

impl Archive {
    /// Latest `mail_events.id`, or `0` if none exist yet.
    pub fn latest_mail_event_id(&self) -> Result<i64> {
        Ok(self
            .connection
            .query_row("SELECT COALESCE(MAX(id), 0) FROM mail_events", [], |r| {
                r.get(0)
            })?)
    }

    /// Latest `mail_events.id` restricted to `allowed_accounts`, or `0`.
    pub fn latest_mail_event_id_for_accounts(&self, allowed_accounts: &[String]) -> Result<i64> {
        if allowed_accounts.is_empty() {
            return Ok(0);
        }
        let placeholders = vec!["?"; allowed_accounts.len()].join(",");
        let values: Vec<Value> = allowed_accounts
            .iter()
            .map(|acc| Value::Text(acc.clone()))
            .collect();
        let sql = format!(
            "SELECT COALESCE(MAX(id), 0) FROM mail_events WHERE account IN ({placeholders})"
        );
        Ok(self
            .connection
            .query_row(&sql, rusqlite::params_from_iter(values), |r| r.get(0))?)
    }

    /// Durable arrival events strictly after `after_id`, oldest first.
    pub fn mail_events_after(
        &self,
        after_id: i64,
        mailbox: Option<i64>,
        account: Option<&str>,
        include_initial: bool,
        limit: usize,
    ) -> Result<Vec<MailEvent>> {
        self.mail_events_after_filtered(after_id, mailbox, account, None, include_initial, limit)
    }

    /// Durable arrival events strictly after `after_id` restricted to
    /// `allowed_accounts` in SQL before `LIMIT`.
    pub fn mail_events_after_for_accounts(
        &self,
        after_id: i64,
        mailbox: Option<i64>,
        account: Option<&str>,
        allowed_accounts: &[String],
        include_initial: bool,
        limit: usize,
    ) -> Result<Vec<MailEvent>> {
        if allowed_accounts.is_empty() {
            return Ok(Vec::new());
        }
        self.mail_events_after_filtered(
            after_id,
            mailbox,
            account,
            Some(allowed_accounts),
            include_initial,
            limit,
        )
    }

    fn mail_events_after_filtered(
        &self,
        after_id: i64,
        mailbox: Option<i64>,
        account: Option<&str>,
        allowed_accounts: Option<&[String]>,
        include_initial: bool,
        limit: usize,
    ) -> Result<Vec<MailEvent>> {
        let limit = limit.clamp(1, 500) as i64;
        let mut clauses = vec!["e.id>?".to_owned()];
        let mut values: Vec<Value> = vec![Value::Integer(after_id)];
        if let Some(mailbox_id) = mailbox {
            clauses.push("e.mailbox_id=?".to_owned());
            values.push(Value::Integer(mailbox_id));
        }
        if let Some(acc) = account {
            clauses.push("e.account=?".to_owned());
            values.push(Value::Text(acc.to_owned()));
        }
        if let Some(allowed) = allowed_accounts {
            let placeholders = vec!["?"; allowed.len()].join(",");
            clauses.push(format!("e.account IN ({placeholders})"));
            for acc in allowed {
                values.push(Value::Text(acc.clone()));
            }
        }
        if !include_initial {
            clauses.push("e.initial_sync=0".to_owned());
        }
        values.push(Value::Integer(limit));
        let sql = format!(
            "SELECT e.id, e.at, e.kind, e.account, e.mailbox_id, b.name, e.message_id,
                    m.sender, m.address, m.subject, m.date,
                    COALESCE((SELECT NOT o.seen FROM occurrences o WHERE o.message_id=e.message_id AND o.mailbox_id=e.mailbox_id), 0),
                    m.snippet, e.initial_sync
             FROM mail_events e
             JOIN mailboxes b ON b.id=e.mailbox_id
             JOIN messages m ON m.id=e.message_id
             WHERE {}
             ORDER BY e.id ASC
             LIMIT ?",
            clauses.join(" AND ")
        );
        let mut query = self.connection.prepare(&sql)?;
        Ok(query
            .query_map(rusqlite::params_from_iter(values), |r| {
                Ok(MailEvent {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    kind: r.get(2)?,
                    account: r.get(3)?,
                    mailbox_id: r.get(4)?,
                    mailbox: r.get(5)?,
                    message_id: MessageId(r.get::<_, i64>(6)? as u64),
                    sender: r.get(7)?,
                    address: r.get(8)?,
                    subject: r.get(9)?,
                    date: r.get(10)?,
                    unread: r.get(11)?,
                    snippet: r.get(12)?,
                    initial_sync: r.get(13)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn ai_hooks(&self) -> Result<Vec<AiHook>> {
        list_hooks(&self.connection, false)
    }

    pub fn ai_hook(&self, id: i64) -> Result<Option<AiHook>> {
        let row = self
            .connection
            .query_row(&format!("{HOOK_SELECT} WHERE id=?1"), [id], decode_hook)
            .optional()?;
        match row {
            Some((mut hook, predicate)) => {
                if let Some(json) = predicate
                    && !json.is_empty()
                {
                    hook.predicate = Some(serde_json::from_str(&json)?);
                }
                Ok(Some(hook))
            },
            None => Ok(None),
        }
    }

    pub fn ai_hooks_paused(&self) -> Result<bool> {
        Ok(self
            .connection
            .query_row("SELECT paused FROM ai_hook_settings", [], |r| r.get(0))
            .optional()?
            .unwrap_or(false))
    }

    pub fn set_ai_hooks_paused(&mut self, paused: bool) -> Result<()> {
        self.connection
            .execute("UPDATE ai_hook_settings SET paused=?1", [paused])?;
        Ok(())
    }

    /// Create (`id == 0 && revision == 0`) or update an AI hook with optimistic
    /// revision checking. Enabling a hook sets `armed_at = unixepoch()` unless
    /// an explicit positive `armed_at` is supplied (used by tests).
    pub fn save_ai_hook(&mut self, hook: &AiHook) -> Result<i64> {
        let name = hook.name.trim();
        if name.is_empty()
            || name.len() > 100
            || name.chars().any(char::is_control)
            || hook.source.len() > 4096
        {
            return Err(Error::Invalid("Invalid AI hook name or condition"));
        }
        let prompt = hook.prompt.trim();
        if prompt.is_empty() || prompt.len() > 8192 {
            return Err(Error::Invalid("AI hook prompt must be 1–8192 bytes"));
        }
        if !valid_runner(&hook.runner) {
            return Err(Error::Invalid(
                "Choose runner `auto`, `opencode`, `claude`, `codex`, `herdr`, `tmux`, or `command`",
            ));
        }
        if hook.runner == "command" && hook.command.trim().is_empty() {
            return Err(Error::Invalid(
                "Command runner requires an executable path or command",
            ));
        }
        if hook.mailbox.is_some() && hook.smart_mailbox.is_some() {
            return Err(Error::Invalid(
                "Choose either a physical folder or a smart mailbox, not both",
            ));
        }
        if let Some(predicate) = &hook.predicate {
            crate::predicates::compile_for(predicate, true)?;
        }
        let timeout_secs = i64::from(hook.timeout_secs.clamp(5, 600));
        let max_per_hour = i64::from(hook.max_per_hour.clamp(1, 500));
        let predicate_json = hook
            .predicate
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(mailbox) = hook.mailbox {
            let active: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM mailboxes WHERE id=?1 AND active=1 AND selectable=1)",
                [mailbox],
                |r| r.get(0),
            )?;
            if !active {
                return Err(Error::Invalid("Choose an active selectable source folder"));
            }
        }
        if let Some(smart) = hook.smart_mailbox {
            crate::search_sources::resolve(smart, &crate::saved_searches::list(&tx)?)?;
        }
        let now: i64 = tx.query_row("SELECT unixepoch()", [], |r| r.get(0))?;
        let id = if hook.id == 0 && hook.revision == 0 {
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM ai_hooks", [], |r| r.get(0))?;
            if count >= MAX_HOOKS {
                return Err(Error::Invalid("At most 50 AI hooks"));
            }
            let armed_at = if hook.enabled {
                if hook.armed_at > 0 {
                    hook.armed_at
                } else {
                    now
                }
            } else {
                0
            };
            tx.execute(
                "INSERT INTO ai_hooks(name,enabled,armed_at,mailbox_id,smart_mailbox_id,source,predicate,runner,model,command,prompt,profile,mail_scope,unread_only,timeout_secs,max_per_hour)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
                params![
                    name,
                    hook.enabled,
                    armed_at,
                    hook.mailbox,
                    hook.smart_mailbox,
                    hook.source,
                    predicate_json,
                    hook.runner,
                    hook.model.trim(),
                    hook.command.trim(),
                    prompt,
                    hook.profile.as_str(),
                    hook.mail_scope.as_str(),
                    hook.unread_only,
                    timeout_secs,
                    max_per_hour,
                ],
            )?;
            tx.last_insert_rowid()
        } else {
            let previous: Option<(bool, i64)> = tx
                .query_row(
                    "SELECT enabled, armed_at FROM ai_hooks WHERE id=?1 AND revision=?2",
                    params![hook.id, hook.revision],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((was_enabled, prev_armed)) = previous else {
                return Err(Error::Invalid("Hook changed; reopen its editor"));
            };
            let armed_at = if !hook.enabled {
                prev_armed
            } else if !was_enabled || prev_armed == 0 {
                if hook.armed_at > 0 {
                    hook.armed_at
                } else {
                    now
                }
            } else {
                prev_armed
            };
            tx.execute(
                "UPDATE ai_hooks SET revision=revision+1,name=?3,enabled=?4,armed_at=?5,mailbox_id=?6,smart_mailbox_id=?7,source=?8,predicate=?9,runner=?10,model=?11,command=?12,prompt=?13,profile=?14,mail_scope=?15,unread_only=?16,timeout_secs=?17,max_per_hour=?18
                 WHERE id=?1 AND revision=?2",
                params![
                    hook.id,
                    hook.revision,
                    name,
                    hook.enabled,
                    armed_at,
                    hook.mailbox,
                    hook.smart_mailbox,
                    hook.source,
                    predicate_json,
                    hook.runner,
                    hook.model.trim(),
                    hook.command.trim(),
                    prompt,
                    hook.profile.as_str(),
                    hook.mail_scope.as_str(),
                    hook.unread_only,
                    timeout_secs,
                    max_per_hour,
                ],
            )?;
            // Drop any automatic jobs queued against the previous revision.
            tx.execute(
                "DELETE FROM ai_hook_queue WHERE hook_id=?1 AND manual=0",
                [hook.id],
            )?;
            hook.id
        };
        tx.commit()?;
        Ok(id)
    }

    pub fn delete_ai_hook(&self, id: i64, revision: i64) -> Result<()> {
        if self.connection.execute(
            "DELETE FROM ai_hooks WHERE id=?1 AND revision=?2",
            params![id, revision],
        )? != 1
        {
            return Err(Error::Invalid("Hook changed; reopen its editor"));
        }
        Ok(())
    }

    /// Check whether a single message occurrence matches a metadata/subject predicate.
    pub fn message_matches_predicate(
        &self,
        mailbox: i64,
        id: MessageId,
        predicate: &MailPredicate,
    ) -> Result<bool> {
        matches_predicate(&self.connection, mailbox, id, predicate)
    }
}
