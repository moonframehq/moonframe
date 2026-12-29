//! Reply Zero: To Reply / Awaiting Reply thread tracking and business-day nudges.

mod sync;

pub(crate) use sync::mark_account_dirty_on;

use {
    crate::{Archive, Error, Result},
    moonmail_core::MessageId,
    rusqlite::{Connection, OptionalExtension, params, types::Value},
    serde::{Deserialize, Serialize},
    std::collections::{HashMap, HashSet},
    time::{OffsetDateTime, Weekday},
};

const DEFAULT_REBUILD_LIMIT: usize = 1_000;
const MAX_THRESHOLD_DAYS: u32 = 365;

const NON_EXCLUDED_MAILBOX: &str = "COALESCE(b.user_role,b.server_role,CASE
    WHEN b.name='INBOX' COLLATE NOCASE THEN 'inbox'
    WHEN LOWER(b.name) IN ('junk','spam','[gmail]/spam') THEN 'junk'
    WHEN LOWER(b.name) IN ('trash','deleted','deleted items','[gmail]/trash') THEN 'trash'
    WHEN LOWER(b.name) IN ('drafts','[gmail]/drafts') THEN 'drafts'
    ELSE '' END) NOT IN ('junk','trash','drafts')";

const INBOX_MAILBOX: &str = "COALESCE(b.user_role,b.server_role,CASE WHEN b.name='INBOX' COLLATE NOCASE THEN 'inbox' END)='inbox'";

const ITEM_SELECT: &str = "SELECT rt.account,rt.thread_ref,rt.last_message_id,m.subject,m.sender,
    rt.counterparty,rt.last_at,rt.state,rt.source,rt.reason,rt.snoozed_until
    FROM reply_threads rt JOIN messages m ON m.id=rt.last_message_id";

const LIVE_OCCURRENCE: &str =
    "EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=rt.last_message_id)";

const LEAVING: &str = "EXISTS(SELECT 1 FROM move_operations mo
    WHERE mo.source_id=o.mailbox_id AND mo.epoch=o.epoch AND mo.uid=o.uid
    AND mo.state IN ('queued','running') AND mo.kind='move')";

const AUTOMATED_LOCAL_PARTS: &[&str] = &[
    "noreply",
    "no-reply",
    "donotreply",
    "do-not-reply",
    "mailer-daemon",
    "notifications",
    "notification",
    "bounce",
    "bounces",
    "autoreply",
    "auto-reply",
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyState {
    // keep-sorted start
    AwaitingReply,
    #[default]
    None,
    ToReply,
    // keep-sorted end
}

impl ReplyState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ToReply => "to_reply",
            Self::AwaitingReply => "awaiting_reply",
            Self::None => "none",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "to_reply" => Some(Self::ToReply),
            "awaiting_reply" => Some(Self::AwaitingReply),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplySource {
    // keep-sorted start
    Ai,
    #[default]
    Heuristic,
    Manual,
    // keep-sorted end
}

impl ReplySource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Heuristic => "heuristic",
            Self::Ai => "ai",
            Self::Manual => "manual",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "heuristic" => Some(Self::Heuristic),
            "ai" => Some(Self::Ai),
            "manual" => Some(Self::Manual),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReplyThreadItem {
    pub account: String,
    pub thread_ref: String,
    pub message_id: MessageId,
    pub subject: String,
    pub sender: String,
    pub counterparty: String,
    pub last_at: i64,
    pub business_days: u32,
    pub overdue: bool,
    pub state: ReplyState,
    pub source: ReplySource,
    pub reason: String,
    pub snoozed_until: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReplyZeroCounts {
    pub to_reply: u64,
    pub to_reply_overdue: u64,
    pub awaiting_reply: u64,
    pub awaiting_overdue: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplyZeroSettings {
    pub enabled: bool,
    pub to_reply_days: u32,
    pub awaiting_days: u32,
    pub include_cc: bool,
}

impl Default for ReplyZeroSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            to_reply_days: 3,
            awaiting_days: 3,
            include_cc: false,
        }
    }
}

/// Number of UTC weekdays in `[1969-12-29 (Mon), day_since_epoch]` inclusive.
fn weekdays_up_to(day_since_epoch: i64) -> i64 {
    let x = day_since_epoch + 3;
    x.div_euclid(7) * 5 + (x.rem_euclid(7) + 1).min(5)
}

/// Count UTC business days (Monday–Friday) strictly after `from_epoch_secs`'s
/// date up to and including `now_epoch_secs`'s date.
pub fn business_days_elapsed(from_epoch_secs: i64, now_epoch_secs: i64) -> u32 {
    if now_epoch_secs <= from_epoch_secs {
        return 0;
    }
    let from_day = from_epoch_secs.div_euclid(86_400);
    let now_day = now_epoch_secs.div_euclid(86_400);
    if now_day <= from_day {
        return 0;
    }
    u32::try_from((weekdays_up_to(now_day) - weekdays_up_to(from_day)).max(0)).unwrap_or(u32::MAX)
}

/// Latest UTC epoch timestamp `ts <= now_epoch_secs` such that
/// `business_days_elapsed(ts, now_epoch_secs) >= days`.
pub fn business_day_cutoff(now_epoch_secs: i64, days: u32) -> i64 {
    if days == 0 {
        return now_epoch_secs;
    }
    let Ok(now_dt) = OffsetDateTime::from_unix_timestamp(now_epoch_secs) else {
        return now_epoch_secs.saturating_sub(i64::from(days) * 86_400);
    };
    let mut date = now_dt.date();
    while matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
        let Some(prev) = date.previous_day() else {
            return i64::MIN;
        };
        date = prev;
    }
    let full_weeks = (days - 1) / 5;
    let mut remaining = days - full_weeks * 5;
    if full_weeks > 0 {
        date = date.saturating_sub(time::Duration::days(i64::from(full_weeks) * 7));
    }
    while remaining > 0 {
        if !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
            remaining -= 1;
        }
        let Some(prev) = date.previous_day() else {
            return i64::MIN;
        };
        date = prev;
    }
    date.next_day()
        .map(|next| next.midnight().assume_utc().unix_timestamp() - 1)
        .unwrap_or(now_epoch_secs)
}

/// Whether an email address belongs to an automated/no-reply sender.
pub fn is_automated_sender(address: &str) -> bool {
    let Some((local, _)) = address.trim().rsplit_once('@') else {
        return false;
    };
    let local = local.to_ascii_lowercase();
    AUTOMATED_LOCAL_PARTS.iter().any(|prefix| {
        local == *prefix
            || local
                .strip_prefix(prefix)
                .is_some_and(|rest| matches!(rest.as_bytes().first(), Some(b'+' | b'-' | b'.')))
    })
}

fn now_unix_secs() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

struct ExistingRow {
    state: ReplyState,
    source: ReplySource,
    reason: String,
    last_message_id: i64,
    dismissed_at_message_id: Option<i64>,
    snoozed_until: Option<i64>,
}

struct CandidateMessage {
    id: i64,
    date: i64,
    address: String,
    rfc_id: Option<String>,
    live_non_excluded: bool,
    in_inbox: bool,
    in_list: bool,
}

fn load_settings(db: &Connection) -> Result<ReplyZeroSettings> {
    let row = db
        .query_row(
            "SELECT enabled,to_reply_days,awaiting_days,include_cc FROM reply_zero_settings WHERE singleton=1",
            [],
            |row| {
                Ok(ReplyZeroSettings {
                    enabled: row.get::<_, i64>(0)? != 0,
                    to_reply_days: row.get::<_, i64>(1)?.max(1) as u32,
                    awaiting_days: row.get::<_, i64>(2)?.max(1) as u32,
                    include_cc: row.get::<_, i64>(3)? != 0,
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_default())
}

fn own_addresses_for_account(db: &Connection, account: &str) -> Result<HashSet<String>> {
    let mut own = HashSet::new();
    if !account.trim().is_empty() {
        own.insert(account.trim().to_ascii_lowercase());
    }
    let mut stmt = db.prepare_cached("SELECT address FROM identities WHERE account=?1")?;
    for address in stmt.query_map([account], |row| row.get::<_, String>(0))? {
        let addr = address?;
        if !addr.trim().is_empty() {
            own.insert(addr.trim().to_ascii_lowercase());
        }
    }
    Ok(own)
}

fn thread_ref_for_message(db: &Connection, message_id: i64) -> Result<Option<(String, String)>> {
    let sql = format!(
        "SELECT m.account,{} FROM messages m WHERE m.id=?1",
        crate::thread_graph::KEY
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_row([message_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?)
}

fn map_candidate(row: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateMessage> {
    Ok(CandidateMessage {
        id: row.get(0)?,
        date: row.get(1)?,
        address: row.get(2)?,
        rfc_id: row.get(3)?,
        live_non_excluded: row.get(4)?,
        in_inbox: row.get(5)?,
        in_list: row.get(6)?,
    })
}

fn thread_candidates(
    db: &Connection,
    account: &str,
    thread_ref: &str,
) -> Result<Vec<CandidateMessage>> {
    let cols = format!(
        "m.id,m.date,m.address,m.rfc_id,
         (EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=m.id AND b.active=1 AND {NON_EXCLUDED_MAILBOX} AND NOT {LEAVING})
          OR EXISTS(SELECT 1 FROM move_operations mo JOIN mailboxes b ON b.id=mo.destination_id WHERE mo.message_id=m.id AND mo.state IN ('queued','running') AND b.active=1 AND {NON_EXCLUDED_MAILBOX})),
         (EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=m.id AND b.active=1 AND {INBOX_MAILBOX} AND NOT {LEAVING})
          OR EXISTS(SELECT 1 FROM move_operations mo JOIN mailboxes b ON b.id=mo.destination_id WHERE mo.message_id=m.id AND mo.state IN ('queued','running') AND b.active=1 AND {INBOX_MAILBOX})),
         EXISTS(SELECT 1 FROM message_lists ml WHERE ml.message_id=m.id)"
    );
    if let Some(component) = thread_ref
        .strip_prefix("graph:")
        .and_then(|s| s.parse::<i64>().ok())
    {
        let sql = format!(
            "SELECT {cols} FROM thread_nodes n JOIN thread_members t ON t.node_id=n.id
             JOIN messages m ON m.id=t.message_id WHERE n.component=?1 AND m.account=?2
             ORDER BY m.date DESC,m.id DESC"
        );
        let mut stmt = db.prepare_cached(&sql)?;
        return Ok(stmt
            .query_map(params![component, account], map_candidate)?
            .collect::<rusqlite::Result<_>>()?);
    }
    let Some(legacy_key) = thread_ref.strip_prefix("legacy:") else {
        return Ok(Vec::new());
    };
    let sql = format!(
        "SELECT {cols} FROM messages m WHERE m.account=?1 AND m.thread_key=?2 ORDER BY m.date DESC,m.id DESC"
    );
    let mut stmt = db.prepare_cached(&sql)?;
    Ok(stmt
        .query_map(params![account, legacy_key], map_candidate)?
        .collect::<rusqlite::Result<_>>()?)
}

fn thread_is_muted(db: &Connection, account: &str, messages: &[CandidateMessage]) -> Result<bool> {
    let mut stmt = db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM muted_messages WHERE account=?1 AND key=?2)",
    )?;
    for msg in messages {
        let key = msg
            .rfc_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("moonmail:{}", msg.id));
        if stmt.query_row(params![account, key], |row| row.get::<_, bool>(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn message_addresses(
    db: &Connection,
    message_id: i64,
) -> Result<(Vec<String>, Vec<String>, Vec<String>)> {
    let mut stmt = db.prepare_cached(
        "SELECT role,address FROM addresses WHERE message_id=?1 ORDER BY role,address",
    )?;
    let (mut from, mut to, mut cc) = (Vec::new(), Vec::new(), Vec::new());
    for row in stmt.query_map([message_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (role, address) = row?;
        match role.as_str() {
            "from" => from.push(address),
            "to" => to.push(address),
            "cc" => cc.push(address),
            _ => {},
        }
    }
    Ok((from, to, cc))
}

fn existing_reply_row(
    db: &Connection,
    account: &str,
    thread_ref: &str,
) -> Result<Option<ExistingRow>> {
    Ok(db
        .prepare_cached(
            "SELECT state,source,reason,last_message_id,dismissed_at_message_id,snoozed_until
             FROM reply_threads WHERE account=?1 AND thread_ref=?2",
        )?
        .query_row(params![account, thread_ref], |row| {
            Ok(ExistingRow {
                state: ReplyState::parse(&row.get::<_, String>(0)?).unwrap_or(ReplyState::None),
                source: ReplySource::parse(&row.get::<_, String>(1)?)
                    .unwrap_or(ReplySource::Heuristic),
                reason: row.get(2)?,
                last_message_id: row.get(3)?,
                dismissed_at_message_id: row.get(4)?,
                snoozed_until: row.get(5)?,
            })
        })
        .optional()?)
}

fn recompute_thread_on(
    db: &Connection,
    account: &str,
    thread_ref: &str,
    settings: &ReplyZeroSettings,
    own_cache: &mut HashMap<String, HashSet<String>>,
    now_secs: i64,
) -> Result<()> {
    let candidates = thread_candidates(db, account, thread_ref)?;
    let Some(latest) = candidates.iter().find(|msg| msg.live_non_excluded) else {
        db.execute(
            "DELETE FROM reply_threads WHERE account=?1 AND thread_ref=?2",
            params![account, thread_ref],
        )?;
        return Ok(());
    };
    if candidates.len() > 1 {
        let mut stmt = db.prepare_cached(
            "DELETE FROM reply_threads WHERE account=?1 AND thread_ref<>?2 AND last_message_id=?3",
        )?;
        for msg in &candidates {
            stmt.execute(params![account, thread_ref, msg.id])?;
        }
    }

    let existing = existing_reply_row(db, account, thread_ref)?;
    let same_message = existing
        .as_ref()
        .is_some_and(|r| r.last_message_id == latest.id);
    let preserved_dismissal = existing
        .as_ref()
        .and_then(|r| r.dismissed_at_message_id)
        .filter(|id| *id == latest.id);
    let preserved_snooze = existing
        .as_ref()
        .filter(|_| same_message)
        .and_then(|r| r.snoozed_until);

    if !own_cache.contains_key(account) {
        own_cache.insert(account.to_owned(), own_addresses_for_account(db, account)?);
    }
    let own = &own_cache[account];
    let is_own = |addr: &str| own.contains(&addr.to_ascii_lowercase());

    let (from_addrs, to_addrs, cc_addrs) = message_addresses(db, latest.id)?;
    let effective_from = if !from_addrs.is_empty() {
        from_addrs
    } else if !latest.address.is_empty() {
        vec![latest.address.clone()]
    } else {
        Vec::new()
    };
    let last_from_own = effective_from.iter().any(|a| is_own(a));

    let (mut state, mut source, mut reason, counterparty) =
        if thread_is_muted(db, account, &candidates)? || latest.in_list {
            (
                ReplyState::None,
                ReplySource::Heuristic,
                String::new(),
                String::new(),
            )
        } else if last_from_own {
            match to_addrs
                .iter()
                .chain(cc_addrs.iter())
                .find(|a| !is_own(a) && !is_automated_sender(a))
            {
                Some(cp) => (
                    ReplyState::AwaitingReply,
                    ReplySource::Heuristic,
                    "Waiting for reply".to_owned(),
                    cp.clone(),
                ),
                None => (
                    ReplyState::None,
                    ReplySource::Heuristic,
                    String::new(),
                    String::new(),
                ),
            }
        } else {
            let sender_addr = effective_from
                .first()
                .cloned()
                .unwrap_or_else(|| latest.address.clone());
            let in_to = to_addrs.iter().any(|a| is_own(a));
            let in_cc = settings.include_cc && cc_addrs.iter().any(|a| is_own(a));
            if !is_automated_sender(&sender_addr) && latest.in_inbox && (in_to || in_cc) {
                let why = if in_to {
                    "Direct message in Inbox"
                } else {
                    "CC'd in Inbox"
                };
                (
                    ReplyState::ToReply,
                    ReplySource::Heuristic,
                    why.to_owned(),
                    sender_addr,
                )
            } else {
                (
                    ReplyState::None,
                    ReplySource::Heuristic,
                    String::new(),
                    sender_addr,
                )
            }
        };

    if same_message
        && let Some(prev) = &existing
        && matches!(prev.source, ReplySource::Manual | ReplySource::Ai)
    {
        state = prev.state;
        source = prev.source;
        reason = prev.reason.clone();
    }
    if state == ReplyState::None
        && source == ReplySource::Heuristic
        && preserved_dismissal.is_none()
    {
        db.execute(
            "DELETE FROM reply_threads WHERE account=?1 AND thread_ref=?2",
            params![account, thread_ref],
        )?;
        return Ok(());
    }
    db.execute(
        "INSERT INTO reply_threads(account,thread_ref,state,source,last_message_id,last_at,last_from_own,counterparty,reason,dismissed_at_message_id,snoozed_until,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(account,thread_ref) DO UPDATE SET
            state=excluded.state,source=excluded.source,last_message_id=excluded.last_message_id,
            last_at=excluded.last_at,last_from_own=excluded.last_from_own,counterparty=excluded.counterparty,
            reason=excluded.reason,dismissed_at_message_id=excluded.dismissed_at_message_id,
            snoozed_until=excluded.snoozed_until,updated_at=excluded.updated_at",
        params![
            account, thread_ref, state.as_str(), source.as_str(), latest.id, latest.date,
            i64::from(last_from_own), counterparty, reason, preserved_dismissal, preserved_snooze,
            now_secs,
        ],
    )?;
    Ok(())
}

fn item_from_row(
    row: &rusqlite::Row<'_>,
    now_secs: i64,
    settings: &ReplyZeroSettings,
) -> rusqlite::Result<ReplyThreadItem> {
    let state = ReplyState::parse(&row.get::<_, String>(7)?).unwrap_or(ReplyState::None);
    let source = ReplySource::parse(&row.get::<_, String>(8)?).unwrap_or(ReplySource::Heuristic);
    let last_at: i64 = row.get(6)?;
    let business_days = business_days_elapsed(last_at, now_secs);
    let threshold = match state {
        ReplyState::ToReply => settings.to_reply_days,
        ReplyState::AwaitingReply => settings.awaiting_days,
        ReplyState::None => u32::MAX,
    };
    Ok(ReplyThreadItem {
        account: row.get(0)?,
        thread_ref: row.get(1)?,
        message_id: MessageId(row.get::<_, i64>(2)? as u64),
        subject: row.get(3)?,
        sender: row.get(4)?,
        counterparty: row.get(5)?,
        last_at,
        business_days,
        overdue: business_days >= threshold,
        state,
        source,
        reason: row.get(9)?,
        snoozed_until: row.get(10)?,
    })
}

/// Incrementally recompute the Reply Zero row for `message_id`'s thread inside
/// an open SQLite transaction (called on ingest, move, and mute commits).
pub(crate) fn recompute_message_on(
    db: &Connection,
    account: &str,
    message_id: MessageId,
) -> Result<()> {
    let Some((msg_account, thread_ref)) = thread_ref_for_message(db, message_id.0 as i64)? else {
        return Ok(());
    };
    let target = if account.is_empty() {
        msg_account.as_str()
    } else {
        account
    };
    let settings = load_settings(db)?;
    let mut own_cache = HashMap::new();
    recompute_thread_on(
        db,
        target,
        &thread_ref,
        &settings,
        &mut own_cache,
        now_unix_secs(),
    )
}

impl Archive {
    /// Recompute the Reply Zero state for the thread containing `message_id`.
    pub fn recompute_reply_thread(&mut self, account: &str, message_id: MessageId) -> Result<()> {
        let transaction = self.connection.transaction()?;
        recompute_message_on(&transaction, account, message_id)?;
        transaction.commit()?;
        Ok(())
    }

    /// True when no threads are tracked yet while messages exist in the archive.
    pub fn reply_zero_needs_backfill(&self) -> Result<bool> {
        let has_tracked: bool =
            self.connection
                .query_row("SELECT EXISTS(SELECT 1 FROM reply_threads)", [], |r| {
                    r.get(0)
                })?;
        if has_tracked {
            return Ok(false);
        }
        Ok(self
            .connection
            .query_row("SELECT EXISTS(SELECT 1 FROM messages)", [], |r| r.get(0))?)
    }

    /// Bounded backfill over the most recent active threads (plus tracked rows).
    pub fn rebuild_reply_threads(&mut self) -> Result<usize> {
        self.rebuild_reply_threads_limit(DEFAULT_REBUILD_LIMIT)
    }

    pub fn rebuild_reply_threads_limit(&mut self, limit: usize) -> Result<usize> {
        if limit == 0 {
            return Ok(0);
        }
        let transaction = self.connection.transaction()?;
        let settings = load_settings(&transaction)?;
        let scan_limit = limit.saturating_mul(6).max(200) as i64;
        let sql = format!(
            "SELECT m.account,{} FROM messages m
             WHERE EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id
                 WHERE o.message_id=m.id AND b.active=1 AND {NON_EXCLUDED_MAILBOX})
             ORDER BY m.date DESC,m.id DESC LIMIT ?1",
            crate::thread_graph::KEY
        );
        let mut targets = Vec::new();
        let mut seen = HashSet::new();
        {
            let mut stmt = transaction.prepare(&sql)?;
            for row in stmt.query_map([scan_limit], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let pair = row?;
                if seen.insert(pair.clone()) {
                    targets.push(pair);
                    if targets.len() >= limit {
                        break;
                    }
                }
            }
        }
        {
            let mut stmt = transaction.prepare("SELECT account,thread_ref FROM reply_threads")?;
            for row in
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let pair = row?;
                if seen.insert(pair.clone()) {
                    targets.push(pair);
                }
            }
        }
        let now_secs = now_unix_secs();
        let mut own_cache = HashMap::new();
        for (account, thread_ref) in &targets {
            recompute_thread_on(
                &transaction,
                account,
                thread_ref,
                &settings,
                &mut own_cache,
                now_secs,
            )?;
        }
        transaction.execute("DELETE FROM reply_zero_dirty", [])?;
        transaction.commit()?;
        Ok(targets.len())
    }

    pub fn reply_zero_counts(&self, now_secs: i64) -> Result<ReplyZeroCounts> {
        let settings = load_settings(&self.connection)?;
        let to_cutoff = business_day_cutoff(now_secs, settings.to_reply_days);
        let awaiting_cutoff = business_day_cutoff(now_secs, settings.awaiting_days);
        let sql = format!(
            "SELECT
                COALESCE(SUM(CASE WHEN rt.state='to_reply' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN rt.state='to_reply' AND rt.last_at<=?2 THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN rt.state='awaiting_reply' THEN 1 ELSE 0 END),0),
                COALESCE(SUM(CASE WHEN rt.state='awaiting_reply' AND rt.last_at<=?3 THEN 1 ELSE 0 END),0)
             FROM reply_threads rt
             WHERE rt.state IN ('to_reply','awaiting_reply') AND rt.dismissed_at_message_id IS NULL
               AND (rt.snoozed_until IS NULL OR rt.snoozed_until<=?1) AND {LIVE_OCCURRENCE}"
        );
        Ok(self.connection.prepare_cached(&sql)?.query_row(
            params![now_secs, to_cutoff, awaiting_cutoff],
            |row| {
                Ok(ReplyZeroCounts {
                    to_reply: row.get::<_, i64>(0)? as u64,
                    to_reply_overdue: row.get::<_, i64>(1)? as u64,
                    awaiting_reply: row.get::<_, i64>(2)? as u64,
                    awaiting_overdue: row.get::<_, i64>(3)? as u64,
                })
            },
        )?)
    }

    pub fn reply_zero_list(
        &self,
        state: ReplyState,
        now_secs: i64,
        limit: usize,
    ) -> Result<Vec<ReplyThreadItem>> {
        if state == ReplyState::None || limit == 0 {
            return Ok(Vec::new());
        }
        let settings = load_settings(&self.connection)?;
        let threshold = match state {
            ReplyState::ToReply => settings.to_reply_days,
            ReplyState::AwaitingReply => settings.awaiting_days,
            ReplyState::None => return Ok(Vec::new()),
        };
        let cutoff = business_day_cutoff(now_secs, threshold);
        let sql = format!(
            "{ITEM_SELECT}
             WHERE rt.state=?1 AND rt.dismissed_at_message_id IS NULL
               AND (rt.snoozed_until IS NULL OR rt.snoozed_until<=?2) AND {LIVE_OCCURRENCE}
             ORDER BY CASE WHEN rt.last_at<=?3 THEN 0 ELSE 1 END,
                      CASE WHEN rt.last_at<=?3 THEN rt.last_at ELSE -rt.last_at END,
                      rt.last_message_id DESC
             LIMIT ?4"
        );
        let mut stmt = self.connection.prepare_cached(&sql)?;
        Ok(stmt
            .query_map(
                params![state.as_str(), now_secs, cutoff, limit as i64],
                |r| item_from_row(r, now_secs, &settings),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Reply Zero status for the thread containing `message_id` (for the reader banner).
    pub fn reply_zero_for_message(
        &self,
        message_id: MessageId,
        now_secs: i64,
    ) -> Result<Option<ReplyThreadItem>> {
        let Some((account, thread_ref)) =
            thread_ref_for_message(&self.connection, message_id.0 as i64)?
        else {
            return Ok(None);
        };
        let settings = load_settings(&self.connection)?;
        let sql = format!(
            "{ITEM_SELECT}
             WHERE rt.account=?1 AND rt.thread_ref=?2 AND rt.state IN ('to_reply','awaiting_reply')
               AND rt.dismissed_at_message_id IS NULL
               AND (rt.snoozed_until IS NULL OR rt.snoozed_until<=?3) AND {LIVE_OCCURRENCE}"
        );
        Ok(self
            .connection
            .prepare_cached(&sql)?
            .query_row(params![account, thread_ref, now_secs], |r| {
                item_from_row(r, now_secs, &settings)
            })
            .optional()?)
    }

    /// Open Reply Zero loops involving any of `addresses` (used by Meeting Briefs).
    pub fn reply_zero_for_addresses(
        &self,
        addresses: &[String],
        now_secs: i64,
        limit: usize,
    ) -> Result<Vec<ReplyThreadItem>> {
        self.reply_zero_for_addresses_in_accounts(addresses, None, now_secs, limit)
    }

    /// Open Reply Zero loops involving any of `addresses`, optionally scoped in
    /// SQL to `allowed_accounts` before applying `LIMIT`.
    pub fn reply_zero_for_addresses_in_accounts(
        &self,
        addresses: &[String],
        allowed_accounts: Option<&[String]>,
        now_secs: i64,
        limit: usize,
    ) -> Result<Vec<ReplyThreadItem>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if let Some(accounts) = allowed_accounts
            && accounts.is_empty()
        {
            return Ok(Vec::new());
        }
        let mut normalized = Vec::new();
        let mut seen = HashSet::new();
        for addr in addresses {
            let clean = addr.trim().to_ascii_lowercase();
            if !clean.is_empty() && seen.insert(clean.clone()) {
                normalized.push(clean);
            }
        }
        if normalized.is_empty() {
            return Ok(Vec::new());
        }
        let settings = load_settings(&self.connection)?;
        let ph = vec!["?"; normalized.len()].join(",");
        let mut args: Vec<Value> = Vec::with_capacity(
            2 + normalized.len() * 2 + allowed_accounts.map_or(0, <[String]>::len),
        );
        args.push(now_secs.into());
        let account_clause = if let Some(accounts) = allowed_accounts {
            let aph = vec!["?"; accounts.len()].join(",");
            args.extend(
                accounts
                    .iter()
                    .map(|a| Value::from(a.trim().to_ascii_lowercase())),
            );
            format!(" AND LOWER(rt.account) IN ({aph})")
        } else {
            String::new()
        };
        args.extend(normalized.iter().cloned().map(Value::from));
        args.extend(normalized.iter().cloned().map(Value::from));
        args.push((limit as i64).into());
        let sql = format!(
            "{ITEM_SELECT}
             WHERE rt.state IN ('to_reply','awaiting_reply') AND rt.dismissed_at_message_id IS NULL
               AND (rt.snoozed_until IS NULL OR rt.snoozed_until<=?) AND {LIVE_OCCURRENCE}{account_clause}
               AND (LOWER(rt.counterparty) IN ({ph})
                    OR EXISTS(SELECT 1 FROM addresses a WHERE a.message_id=rt.last_message_id AND LOWER(a.address) IN ({ph})))
             ORDER BY rt.last_at DESC,rt.last_message_id DESC LIMIT ?"
        );
        let mut stmt = self.connection.prepare(&sql)?;
        Ok(stmt
            .query_map(rusqlite::params_from_iter(args), |r| {
                item_from_row(r, now_secs, &settings)
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn mark_reply_thread_done(&mut self, account: &str, thread_ref: &str) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE reply_threads SET dismissed_at_message_id=last_message_id,updated_at=?3
             WHERE account=?1 AND thread_ref=?2",
            params![account, thread_ref, now_unix_secs()],
        )?;
        Ok(changed > 0)
    }

    pub fn snooze_reply_thread(
        &mut self,
        account: &str,
        thread_ref: &str,
        until_secs: i64,
    ) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE reply_threads SET snoozed_until=?3,updated_at=?4 WHERE account=?1 AND thread_ref=?2",
            params![account, thread_ref, until_secs, now_unix_secs()],
        )?;
        Ok(changed > 0)
    }

    pub fn set_reply_thread_state(
        &mut self,
        account: &str,
        thread_ref: &str,
        state: ReplyState,
        source: ReplySource,
        reason: &str,
    ) -> Result<()> {
        let now_secs = now_unix_secs();
        let transaction = self.connection.transaction()?;
        let updated = transaction.execute(
            "UPDATE reply_threads SET state=?3,source=?4,reason=?5,dismissed_at_message_id=NULL,snoozed_until=NULL,updated_at=?6
             WHERE account=?1 AND thread_ref=?2",
            params![account, thread_ref, state.as_str(), source.as_str(), reason, now_secs],
        )?;
        if updated == 0 {
            let candidates = thread_candidates(&transaction, account, thread_ref)?;
            let Some(latest) = candidates
                .iter()
                .find(|m| m.live_non_excluded)
                .or_else(|| candidates.first())
            else {
                return Err(Error::NotFound);
            };
            let own = own_addresses_for_account(&transaction, account)?;
            let (from_addrs, to_addrs, cc_addrs) = message_addresses(&transaction, latest.id)?;
            let is_own = |addr: &str| own.contains(&addr.to_ascii_lowercase());
            let last_from_own = from_addrs.iter().any(|a| is_own(a)) || is_own(&latest.address);
            let counterparty = if last_from_own {
                to_addrs
                    .iter()
                    .chain(cc_addrs.iter())
                    .find(|a| !is_own(a))
                    .cloned()
                    .unwrap_or_default()
            } else {
                from_addrs
                    .first()
                    .cloned()
                    .unwrap_or_else(|| latest.address.clone())
            };
            transaction.execute(
                "INSERT INTO reply_threads(account,thread_ref,state,source,last_message_id,last_at,last_from_own,counterparty,reason,dismissed_at_message_id,snoozed_until,updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,NULL,NULL,?10)",
                params![account, thread_ref, state.as_str(), source.as_str(), latest.id, latest.date, i64::from(last_from_own), counterparty, reason, now_secs],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn reply_zero_settings(&self) -> Result<ReplyZeroSettings> {
        load_settings(&self.connection)
    }

    pub fn save_reply_zero_settings(&mut self, settings: &ReplyZeroSettings) -> Result<()> {
        if settings.to_reply_days == 0
            || settings.to_reply_days > MAX_THRESHOLD_DAYS
            || settings.awaiting_days == 0
            || settings.awaiting_days > MAX_THRESHOLD_DAYS
        {
            return Err(Error::Invalid(
                "Follow-up day thresholds must be between 1 and 365 business days",
            ));
        }
        let previous = load_settings(&self.connection)?;
        self.connection.execute(
            "INSERT INTO reply_zero_settings(singleton,enabled,to_reply_days,awaiting_days,include_cc)
             VALUES (1,?1,?2,?3,?4)
             ON CONFLICT(singleton) DO UPDATE SET
                enabled=excluded.enabled,to_reply_days=excluded.to_reply_days,
                awaiting_days=excluded.awaiting_days,include_cc=excluded.include_cc",
            params![
                i64::from(settings.enabled),
                i64::from(settings.to_reply_days),
                i64::from(settings.awaiting_days),
                i64::from(settings.include_cc),
            ],
        )?;
        if previous.include_cc != settings.include_cc {
            sync::mark_all_accounts_dirty_on(&self.connection)?;
        }
        Ok(())
    }
}
