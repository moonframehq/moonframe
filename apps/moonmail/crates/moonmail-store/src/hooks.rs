//! Durable mail arrival events, event-triggered AI hooks, queue, and run audit log.
//!
//! Automatic hooks enqueue lightweight work rows inside [`crate::rules::on_entry`]
//! without ever blocking ingest or the UI thread. A background worker drains the
//! queue and runs each hook under a short-lived, server-verified capability token.
use {
    crate::{Archive, Error, Result, content_digest},
    moonmail_core::{MailPredicate, MessageId},
    rusqlite::{Connection, OptionalExtension, params, types::Value},
    serde::{Deserialize, Serialize},
};

const MAX_HOOKS: i64 = 50;
const KEEP_EVENTS: i64 = 10_000;
const KEEP_RUNS: i64 = 1_000;
/// Clock-skew grace when checking whether an arriving message is newer than
/// when a hook was enabled.
const ARM_GRACE_SECS: i64 = 300;
const INITIAL_SYNC_AGE_SECS: i64 = 86_400;

/// Hard server-side capability ceiling for an autonomous AI hook run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookProfile {
    ReadOnly,
    Triage,
    Draft,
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
    Message,
    Thread,
    Correspondence,
    Archive,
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
    pub state: String,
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

fn decode_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiHookRun> {
    let profile: String = row.get(7)?;
    let scope: String = row.get(8)?;
    let actions_raw: String = row.get(13)?;
    let actions = serde_json::from_str(&actions_raw).unwrap_or_default();
    Ok(AiHookRun {
        id: row.get(0)?,
        hook_id: row.get(1)?,
        hook_revision: row.get(2)?,
        hook_name: row.get(3)?,
        message_id: MessageId(row.get::<_, i64>(4)? as u64),
        mailbox_id: row.get(5)?,
        manual: row.get(6)?,
        runner: row.get(17)?,
        profile: HookProfile::parse(&profile).unwrap_or(HookProfile::ReadOnly),
        mail_scope: HookMailScope::parse(&scope).unwrap_or(HookMailScope::Message),
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
        state: row.get(11)?,
        summary: row.get(12)?,
        actions,
        draft_id: row.get(14)?,
        error: row.get(15)?,
        session_id: row.get(16)?,
    })
}

const RUN_SELECT: &str = "SELECT id,hook_id,hook_revision,hook_name,message_id,mailbox_id,manual,profile,mail_scope,started_at,finished_at,state,summary,actions_json,draft_id,error,session_id,runner FROM ai_hook_runs";

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn valid_runner(name: &str) -> bool {
    matches!(
        name,
        "auto" | "opencode" | "claude" | "codex" | "herdr" | "tmux" | "command"
    )
}

fn matches_predicate(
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
        if let Some(predicate) = &hook.predicate
            && hook.smart_mailbox.is_none()
            && !matches_predicate(db, mailbox, id, predicate)?
        {
            continue;
        }
        let already_ran: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM ai_hook_runs WHERE hook_id=?1 AND message_id=?2)",
            params![hook.id, id.0 as i64],
            |r| r.get(0),
        )?;
        if already_ran {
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

    /// Durable arrival events strictly after `after_id`, oldest first.
    pub fn mail_events_after(
        &self,
        after_id: i64,
        mailbox: Option<i64>,
        account: Option<&str>,
        include_initial: bool,
        limit: usize,
    ) -> Result<Vec<MailEvent>> {
        let limit = limit.clamp(1, 500) as i64;
        let mut query = self.connection.prepare(
            "SELECT e.id, e.at, e.kind, e.account, e.mailbox_id, b.name, e.message_id,
                    m.sender, m.address, m.subject, m.date,
                    COALESCE((SELECT NOT o.seen FROM occurrences o WHERE o.message_id=e.message_id AND o.mailbox_id=e.mailbox_id), 0),
                    m.snippet, e.initial_sync
             FROM mail_events e
             JOIN mailboxes b ON b.id=e.mailbox_id
             JOIN messages m ON m.id=e.message_id
             WHERE e.id>?1
               AND (?2 IS NULL OR e.mailbox_id=?2)
               AND (?3 IS NULL OR e.account=?3)
               AND (?4 = 1 OR e.initial_sync = 0)
             ORDER BY e.id ASC
             LIMIT ?5",
        )?;
        Ok(query
            .query_map(
                params![
                    after_id,
                    mailbox,
                    account,
                    i64::from(include_initial),
                    limit
                ],
                |r| {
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
                },
            )?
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
            if !hook.enabled {
                tx.execute(
                    "DELETE FROM ai_hook_queue WHERE hook_id=?1 AND manual=0",
                    [hook.id],
                )?;
            }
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

    /// Enqueue a manual test run of `hook_id` against `message_id`, even if the
    /// hook is disabled or the message is old.
    pub fn enqueue_manual_hook(&mut self, hook_id: i64, message_id: MessageId) -> Result<i64> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let revision: i64 = tx
            .query_row(
                "SELECT revision FROM ai_hooks WHERE id=?1",
                [hook_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid("No AI hook with that ID"))?;
        let mailbox_id: i64 = tx
            .query_row(
                "SELECT mailbox_id FROM occurrences WHERE message_id=?1 ORDER BY mailbox_id LIMIT 1",
                [message_id.0 as i64],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid("Message is not in any folder"))?;
        let now: i64 = tx.query_row("SELECT unixepoch()", [], |r| r.get(0))?;
        tx.execute(
            "INSERT OR REPLACE INTO ai_hook_queue(hook_id,hook_revision,message_id,mailbox_id,event_id,manual,enqueued_at)
             VALUES (?1,?2,?3,?4,NULL,1,?5)",
            params![hook_id, revision, message_id.0 as i64, mailbox_id, now],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    /// Peek the next queued job (manual jobs first, then oldest automatic job).
    pub fn next_ai_hook_job(&self) -> Result<Option<AiHookJob>> {
        let paused = self.ai_hooks_paused()?;
        let sql = if paused {
            "SELECT id,hook_id,message_id,mailbox_id,event_id,manual FROM ai_hook_queue WHERE manual=1 ORDER BY id ASC LIMIT 1"
        } else {
            "SELECT id,hook_id,message_id,mailbox_id,event_id,manual FROM ai_hook_queue ORDER BY manual DESC, id ASC LIMIT 1"
        };
        let row = self
            .connection
            .query_row(sql, [], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    MessageId(r.get::<_, i64>(2)? as u64),
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, bool>(5)?,
                ))
            })
            .optional()?;
        let Some((id, hook_id, message_id, mailbox_id, event_id, manual)) = row else {
            return Ok(None);
        };
        let Some(hook) = self.ai_hook(hook_id)? else {
            return Ok(None);
        };
        Ok(Some(AiHookJob {
            id,
            hook,
            message_id,
            mailbox_id,
            event_id,
            manual,
        }))
    }

    pub fn dequeue_ai_hook_job(&mut self, queue_id: i64) -> Result<()> {
        self.connection
            .execute("DELETE FROM ai_hook_queue WHERE id=?1", [queue_id])?;
        Ok(())
    }

    pub fn hook_runs_in_last_hour(&self, hook_id: i64) -> Result<u32> {
        let count: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM ai_hook_runs WHERE hook_id=?1 AND manual=0 AND state IN ('running','done','failed','timed_out') AND started_at >= unixepoch() - 3600",
            [hook_id],
            |r| r.get(0),
        )?;
        Ok(u32::try_from(count.max(0)).unwrap_or(u32::MAX))
    }

    /// Atomically remove `queue_id` and create a `running` row in `ai_hook_runs`
    /// carrying only the SHA-256 digest of the ephemeral runtime token.
    pub fn start_ai_hook_run(
        &mut self,
        job: &AiHookJob,
        runner_id: &str,
        raw_secret: &str,
    ) -> Result<i64> {
        let hash = content_digest(raw_secret.as_bytes());
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM ai_hook_queue WHERE id=?1", [job.id])?;
        tx.execute(
            "INSERT INTO ai_hook_runs(hook_id,hook_revision,hook_name,message_id,mailbox_id,manual,runner,profile,mail_scope,started_at,state,token_hash)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,unixepoch(),'running',?10)",
            params![
                job.hook.id,
                job.hook.revision,
                job.hook.name,
                job.message_id.0 as i64,
                job.mailbox_id,
                job.manual,
                runner_id,
                job.hook.profile.as_str(),
                job.hook.mail_scope.as_str(),
                hash,
            ],
        )?;
        let run_id = tx.last_insert_rowid();
        if run_id > KEEP_RUNS {
            tx.execute(
                "DELETE FROM ai_hook_runs WHERE id<=?1 AND state<>'running'",
                [run_id - KEEP_RUNS],
            )?;
        }
        tx.commit()?;
        Ok(run_id)
    }

    /// Record a non-executing terminal outcome (`skipped` or `rate_limited`) and
    /// dequeue `queue_id` atomically.
    pub fn record_hook_skip(&mut self, job: &AiHookJob, state: &str, reason: &str) -> Result<i64> {
        if !matches!(state, "skipped" | "rate_limited") {
            return Err(Error::Invalid("Invalid skipped hook state"));
        }
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM ai_hook_queue WHERE id=?1", [job.id])?;
        tx.execute(
            "INSERT INTO ai_hook_runs(hook_id,hook_revision,hook_name,message_id,mailbox_id,manual,runner,profile,mail_scope,started_at,finished_at,state,error)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,unixepoch(),unixepoch(),?10,?11)",
            params![
                job.hook.id,
                job.hook.revision,
                job.hook.name,
                job.message_id.0 as i64,
                job.mailbox_id,
                job.manual,
                job.hook.runner,
                job.hook.profile.as_str(),
                job.hook.mail_scope.as_str(),
                state,
                reason,
            ],
        )?;
        let run_id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(run_id)
    }

    /// Verify a runtime hook token for a currently `running` hook run.
    pub fn verify_hook_token(
        &self,
        run_id: i64,
        raw_secret: &str,
    ) -> Result<Option<HookTokenGrant>> {
        let row = self
            .connection
            .query_row(
                "SELECT hook_id,hook_name,message_id,profile,mail_scope,draft_id,token_hash
                 FROM ai_hook_runs WHERE id=?1 AND state='running' AND token_hash IS NOT NULL",
                [run_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        MessageId(r.get::<_, i64>(2)? as u64),
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((hook_id, hook_name, message_id, profile, scope, draft_id, expected_hash)) = row
        else {
            return Ok(None);
        };
        let actual_hash = content_digest(raw_secret.as_bytes());
        if !constant_time_eq(&expected_hash, &actual_hash) {
            return Ok(None);
        }
        Ok(Some(HookTokenGrant {
            run_id,
            hook_id,
            hook_name,
            message_id,
            profile: HookProfile::parse(&profile)?,
            mail_scope: HookMailScope::parse(&scope)?,
            draft_id,
        }))
    }

    /// Record a tool action summary on an active hook run.
    pub fn append_hook_action(&mut self, run_id: i64, action: &str) -> Result<()> {
        let tx = self.connection.transaction()?;
        let current: Option<String> = tx
            .query_row(
                "SELECT actions_json FROM ai_hook_runs WHERE id=?1",
                [run_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(raw) = current {
            let mut items: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
            if items.len() < 100 {
                items.push(action.chars().take(240).collect());
                tx.execute(
                    "UPDATE ai_hook_runs SET actions_json=?2 WHERE id=?1",
                    params![run_id, serde_json::to_string(&items)?],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Record the advisory summary written by `hook_summary`.
    pub fn record_hook_summary(&mut self, run_id: i64, summary: &str) -> Result<()> {
        let text: String = summary.trim().chars().take(2000).collect();
        self.connection.execute(
            "UPDATE ai_hook_runs SET summary=?2 WHERE id=?1 AND state='running'",
            params![run_id, text],
        )?;
        Ok(())
    }

    /// Bind a draft created during this hook run so `update_draft` can only edit it.
    pub fn record_hook_draft(&mut self, run_id: i64, draft_id: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE ai_hook_runs SET draft_id=?2 WHERE id=?1 AND state='running'",
            params![run_id, draft_id],
        )?;
        Ok(())
    }

    /// Finalize a running hook, revoking its runtime token immediately.
    pub fn finish_ai_hook_run(
        &mut self,
        run_id: i64,
        state: &str,
        fallback_summary: Option<&str>,
        error: &str,
        session_id: Option<&str>,
    ) -> Result<()> {
        if !matches!(state, "done" | "failed" | "timed_out") {
            return Err(Error::Invalid("Invalid terminal hook run state"));
        }
        let fallback: String = fallback_summary
            .unwrap_or_default()
            .trim()
            .chars()
            .take(2000)
            .collect();
        let error: String = error.trim().chars().take(1000).collect();
        self.connection.execute(
            "UPDATE ai_hook_runs
             SET finished_at=unixepoch(),
                 state=?2,
                 summary=CASE WHEN summary='' THEN ?3 ELSE summary END,
                 error=?4,
                 session_id=COALESCE(?5, session_id),
                 token_hash=NULL
             WHERE id=?1",
            params![run_id, state, fallback, error, session_id],
        )?;
        Ok(())
    }

    /// Recover runs left in `running` state after an unclean shutdown, clearing
    /// any lingering tokens.
    pub fn recover_interrupted_hook_runs(&self) -> Result<usize> {
        Ok(self.connection.execute(
            "UPDATE ai_hook_runs
             SET finished_at=unixepoch(),
                 state='failed',
                 error='Moonmail stopped before the hook finished',
                 token_hash=NULL
             WHERE state='running'",
            [],
        )?)
    }

    pub fn ai_hook_runs(
        &self,
        hook_id: Option<i64>,
        message_id: Option<MessageId>,
        limit: usize,
    ) -> Result<Vec<AiHookRun>> {
        let limit = limit.clamp(1, 200) as i64;
        let msg = message_id.map(|id| id.0 as i64);
        let mut query = self.connection.prepare(&format!(
            "{RUN_SELECT} WHERE (?1 IS NULL OR hook_id=?1) AND (?2 IS NULL OR message_id=?2) ORDER BY id DESC LIMIT ?3"
        ))?;
        Ok(query
            .query_map(params![hook_id, msg, limit], decode_run)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn message_hook_runs(&self, message_id: MessageId, limit: usize) -> Result<Vec<AiHookRun>> {
        self.ai_hook_runs(None, Some(message_id), limit)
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
