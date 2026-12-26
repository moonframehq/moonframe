//! AI hook queue operations, runtime token verification, and execution audit log.
use {
    crate::{
        Archive, Error, HookRunState, Result, content_digest,
        hooks::{AiHookJob, AiHookRun, HookMailScope, HookProfile, HookTokenGrant},
    },
    moonmail_core::MessageId,
    rusqlite::{OptionalExtension, params},
};

const KEEP_RUNS: i64 = 1_000;

const RUN_SELECT: &str = "SELECT id,hook_id,hook_revision,hook_name,message_id,mailbox_id,manual,profile,mail_scope,started_at,finished_at,state,summary,actions_json,draft_id,error,session_id,runner FROM ai_hook_runs";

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

impl Archive {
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

    pub fn hook_runs_in_last_hour(&self, hook_id: i64) -> Result<u32> {
        let count: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM ai_hook_runs WHERE hook_id=?1 AND manual=0 AND state IN ('running','done','failed','timed_out') AND started_at >= unixepoch() - 3600",
            [hook_id],
            |r| r.get(0),
        )?;
        Ok(u32::try_from(count.max(0)).unwrap_or(u32::MAX))
    }

    /// Atomically claim `job.id`, recheck that the hook still exists at the
    /// expected revision (and is enabled/unpaused for automatic runs), record
    /// durable dedup membership in `ai_hook_seen`, and create a `running` row
    /// holding only the SHA-256 digest of `raw_secret`.
    ///
    /// Returns `Ok(None)` if the job was cancelled, edited, disabled, or
    /// paused concurrently before start.
    pub fn start_ai_hook_run(
        &mut self,
        job: &AiHookJob,
        runner_id: &str,
        raw_secret: &str,
    ) -> Result<Option<i64>> {
        let hash = content_digest(raw_secret.as_bytes());
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let claimed = tx.execute("DELETE FROM ai_hook_queue WHERE id=?1", [job.id])?;
        if claimed != 1 {
            tx.commit()?;
            return Ok(None);
        }
        let current: Option<(i64, bool)> = tx
            .query_row(
                "SELECT revision, enabled FROM ai_hooks WHERE id=?1",
                [job.hook.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((revision, enabled)) = current else {
            tx.commit()?;
            return Ok(None);
        };
        if revision != job.hook.revision {
            tx.commit()?;
            return Ok(None);
        }
        if !job.manual {
            let paused: bool = tx
                .query_row("SELECT paused FROM ai_hook_settings", [], |r| r.get(0))
                .optional()?
                .unwrap_or(false);
            if !enabled || paused {
                tx.commit()?;
                return Ok(None);
            }
            tx.execute(
                "INSERT OR IGNORE INTO ai_hook_seen(hook_id,message_id) VALUES (?1,?2)",
                params![job.hook.id, job.message_id.0 as i64],
            )?;
        }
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
        Ok(Some(run_id))
    }

    /// Record a non-executing terminal outcome (`skipped`, `rate_limited`, or
    /// `failed` when the runner is unavailable) and claim `job.id` atomically.
    pub fn record_hook_skip(
        &mut self,
        job: &AiHookJob,
        state: HookRunState,
        reason: &str,
    ) -> Result<Option<i64>> {
        if !matches!(
            state,
            HookRunState::Skipped | HookRunState::RateLimited | HookRunState::Failed
        ) {
            return Err(Error::Invalid("Invalid skipped hook state"));
        }
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if tx.execute("DELETE FROM ai_hook_queue WHERE id=?1", [job.id])? != 1 {
            tx.commit()?;
            return Ok(None);
        }
        if !job.manual {
            tx.execute(
                "INSERT OR IGNORE INTO ai_hook_seen(hook_id,message_id) VALUES (?1,?2)",
                params![job.hook.id, job.message_id.0 as i64],
            )?;
        }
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
        Ok(Some(run_id))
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
        state: HookRunState,
        fallback_summary: Option<&str>,
        error: &str,
        session_id: Option<&str>,
    ) -> Result<()> {
        if !matches!(
            state,
            HookRunState::Done | HookRunState::Failed | HookRunState::TimedOut
        ) {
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

    /// Hook runs restricted to `allowed_accounts` in SQL before `LIMIT`.
    pub fn ai_hook_runs_for_accounts(
        &self,
        hook_id: Option<i64>,
        message_id: Option<MessageId>,
        allowed_accounts: &[String],
        limit: usize,
    ) -> Result<Vec<AiHookRun>> {
        if allowed_accounts.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 200) as i64;
        let mut clauses = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(h) = hook_id {
            clauses.push("r.hook_id=?".to_owned());
            values.push(rusqlite::types::Value::Integer(h));
        }
        if let Some(m) = message_id {
            clauses.push("r.message_id=?".to_owned());
            values.push(rusqlite::types::Value::Integer(m.0 as i64));
        }
        let placeholders = vec!["?"; allowed_accounts.len()].join(",");
        clauses.push(format!("m.account IN ({placeholders})"));
        for acc in allowed_accounts {
            values.push(rusqlite::types::Value::Text(acc.clone()));
        }
        values.push(rusqlite::types::Value::Integer(limit));
        let sql = format!(
            "SELECT r.id,r.hook_id,r.hook_revision,r.hook_name,r.message_id,r.mailbox_id,r.manual,r.profile,r.mail_scope,r.started_at,r.finished_at,r.state,r.summary,r.actions_json,r.draft_id,r.error,r.session_id,r.runner
             FROM ai_hook_runs r
             JOIN messages m ON m.id=r.message_id
             WHERE {}
             ORDER BY r.id DESC
             LIMIT ?",
            clauses.join(" AND ")
        );
        let mut query = self.connection.prepare(&sql)?;
        Ok(query
            .query_map(rusqlite::params_from_iter(values), decode_run)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn message_hook_runs(&self, message_id: MessageId, limit: usize) -> Result<Vec<AiHookRun>> {
        self.ai_hook_runs(None, Some(message_id), limit)
    }
}
