//! Meeting Briefs: external-guest classification, local Correspondence dossiers, and caching.

mod cache;

use {
    crate::{
        Archive, Result,
        archive::{canonical_address, read_transaction},
    },
    rusqlite::{Transaction, params_from_iter, types::Value},
    serde::{Deserialize, Serialize},
    std::{
        collections::{HashMap, HashSet},
        time::{SystemTime, UNIX_EPOCH},
    },
};

const MAX_ATTENDEES: usize = 12;
const MAX_RECENT_MESSAGES_PER_ATTENDEE: usize = 5;
const MAX_RELATED_MESSAGES: usize = 5;
const RELATED_WINDOW_SECONDS: i64 = 30 * 86_400;

/// Consumer / public email providers where sharing a domain does not imply
/// belonging to the same organization.
const PUBLIC_EMAIL_DOMAINS: &str = "aol.com fastmail.com fastmail.fm gmail.com googlemail.com \
    hey.com hotmail.com icloud.com live.com mac.com me.com outlook.com proton.me \
    protonmail.com yahoo.com";

const TITLE_STOPWORDS: &str = "about agenda biweekly breakfast call catch catchup chat check \
    checkin coffee daily demo dinner discussion event follow followup from group intro \
    introduction lunch meet meeting monthly notes office prep quick regular review session \
    standup sync team that this touch touchbase untitled update weekly with";

fn is_title_stopword(word: &str) -> bool {
    TITLE_STOPWORDS.split(' ').any(|stop| stop == word)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefParticipantInput {
    pub email: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub rsvp_status: String,
    #[serde(default)]
    pub is_organizer: bool,
    #[serde(default)]
    pub is_resource: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassifiedParticipants {
    pub external: Vec<BriefParticipantInput>,
    pub internal: Vec<BriefParticipantInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefMessage {
    pub id: i64,
    pub subject: String,
    pub sender: String,
    pub date: i64,
    pub snippet: String,
    pub outbound: bool,
    pub unread: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttendeeDossier {
    pub email: String,
    pub name: String,
    pub is_external: bool,
    pub is_organizer: bool,
    pub rsvp_status: String,
    pub sent_count: u64,
    pub received_count: u64,
    pub last_contact_at: Option<i64>,
    pub first_time_contact: bool,
    pub recent_messages: Vec<BriefMessage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenLoop {
    pub message_id: i64,
    pub subject: String,
    pub counterparty: String,
    pub state: String,
    pub last_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingDossierInput {
    pub account: String,
    pub calendar_id: String,
    pub event_id: String,
    #[serde(default)]
    pub recurrence_id: String,
    pub event_etag: String,
    pub event_title: String,
    pub event_start: String,
    #[serde(default)]
    pub event_end: String,
    #[serde(default)]
    pub event_start_unix: Option<i64>,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes_preview: String,
    #[serde(default)]
    pub participants: Vec<BriefParticipantInput>,
    #[serde(default)]
    pub own_addresses: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingDossier {
    pub account: String,
    pub calendar_id: String,
    pub event_id: String,
    #[serde(default)]
    pub recurrence_id: String,
    pub event_etag: String,
    pub event_title: String,
    pub event_start: String,
    pub event_end: String,
    pub location: String,
    pub notes_preview: String,
    pub attendees: Vec<AttendeeDossier>,
    pub related_messages: Vec<BriefMessage>,
    pub open_loops: Vec<OpenLoop>,
    pub last_mail_id: i64,
}

impl MeetingDossier {
    /// Canonical cache key distinguishing recurring occurrences that share
    /// `event_id` and `event_etag`.
    pub fn occurrence_key(&self) -> String {
        occurrence_event_id(&self.event_id, &self.recurrence_id, &self.event_start)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingBrief {
    pub dossier: MeetingDossier,
    pub ai_summary: Option<String>,
    pub generated_at: i64,
    pub last_mail_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingBriefSettings {
    pub enabled: bool,
    pub lead_minutes: i64,
    pub external_only: bool,
}

impl Default for MeetingBriefSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            lead_minutes: 240,
            external_only: true,
        }
    }
}

/// Builds the canonical cache key for a calendar event occurrence so recurring
/// instances sharing `event_id` and `event_etag` never overwrite or collide.
pub fn occurrence_event_id(event_id: &str, recurrence_id: &str, event_start: &str) -> String {
    let id = event_id.trim();
    if id.is_empty() {
        return String::new();
    }
    let occ = recurrence_id.trim();
    let suffix = if !occ.is_empty() {
        occ
    } else {
        event_start.trim()
    };
    if suffix.is_empty() {
        id.to_owned()
    } else {
        format!("{id}::{suffix}")
    }
}

/// Returns whether `domain` belongs to a public consumer mail provider.
pub fn is_public_email_domain(domain: &str) -> bool {
    let normalized = domain.trim().trim_start_matches('@').to_ascii_lowercase();
    !normalized.is_empty() && PUBLIC_EMAIL_DOMAINS.split(' ').any(|d| d == normalized)
}

fn email_domain(email: &str) -> Option<String> {
    let (_, domain) = email.trim().rsplit_once('@')?;
    let domain = domain.trim().to_ascii_lowercase();
    if domain.is_empty() {
        return None;
    }
    Some(domain)
}

/// Splits event participants into external and internal attendees, dropping own
/// addresses and calendar resources (rooms, equipment).
pub fn classify_participants(
    own_addresses: &[String],
    participants: &[BriefParticipantInput],
) -> ClassifiedParticipants {
    let mut own_emails: HashSet<String> = HashSet::new();
    let mut own_org_domains: HashSet<String> = HashSet::new();
    for raw in own_addresses {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if let Some(domain) = email_domain(&lower)
            && !is_public_email_domain(&domain)
        {
            own_org_domains.insert(domain);
        }
        own_emails.insert(lower);
    }

    // Deduplicate participants case-insensitively before classifying so a
    // resource or organizer flag on a duplicate entry is respected.
    let mut order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, BriefParticipantInput> = HashMap::new();
    for p in participants {
        let email = p.email.trim();
        let Some(_) = email_domain(email) else {
            continue;
        };
        let key = email.to_ascii_lowercase();
        if let Some(existing) = merged.get_mut(&key) {
            if existing.name.trim().is_empty() && !p.name.trim().is_empty() {
                existing.name = p.name.trim().to_owned();
            }
            if (existing.rsvp_status.is_empty() || existing.rsvp_status == "unknown")
                && !p.rsvp_status.is_empty()
            {
                existing.rsvp_status = p.rsvp_status.clone();
            }
            existing.is_organizer |= p.is_organizer;
            existing.is_resource |= p.is_resource;
        } else {
            order.push(key.clone());
            merged.insert(
                key,
                BriefParticipantInput {
                    email: email.to_owned(),
                    name: p.name.trim().to_owned(),
                    rsvp_status: p.rsvp_status.clone(),
                    is_organizer: p.is_organizer,
                    is_resource: p.is_resource,
                },
            );
        }
    }

    let mut classified = ClassifiedParticipants::default();
    for key in order {
        let Some(participant) = merged.remove(&key) else {
            continue;
        };
        if participant.is_resource || own_emails.contains(&key) {
            continue;
        }
        let is_internal = email_domain(&key).is_some_and(|domain| {
            !is_public_email_domain(&domain) && own_org_domains.contains(&domain)
        });
        if is_internal {
            classified.internal.push(participant);
        } else {
            classified.external.push(participant);
        }
    }
    classified
}

fn excluded_mailbox_ids(tx: &Transaction<'_>) -> Result<Vec<i64>> {
    let mut stmt = tx.prepare_cached(
        "SELECT id FROM mailboxes
         WHERE COALESCE(user_role, server_role,
               CASE WHEN lower(name) IN ('junk','spam') THEN 'junk'
                    WHEN lower(name) IN ('trash','deleted items') THEN 'trash' END)
               IN ('junk','trash')",
    )?;
    let ids = stmt
        .query_map([], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

fn account_filter_clause(
    allowed_accounts: Option<&[String]>,
    col: &str,
    args: &mut Vec<Value>,
) -> String {
    let Some(accounts) = allowed_accounts else {
        return String::new();
    };
    let normalized: Vec<String> = accounts
        .iter()
        .map(|a| a.trim().to_ascii_lowercase())
        .filter(|a| !a.is_empty())
        .collect();
    if normalized.is_empty() {
        return " AND 0=1".to_owned();
    }
    let placeholders = vec!["?"; normalized.len()].join(",");
    args.extend(normalized.into_iter().map(Value::Text));
    format!(" AND lower({col}) IN ({placeholders})")
}

fn own_address_set(
    tx: &Transaction<'_>,
    input: &MeetingDossierInput,
    allowed_accounts: Option<&[String]>,
) -> Result<Vec<String>> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut push = |addr: &str| {
        let lower = addr.trim().to_ascii_lowercase();
        if !lower.is_empty() && seen.insert(lower.clone()) {
            out.push(lower);
        }
    };

    if let Some(accounts) = allowed_accounts {
        let allowed_list: Vec<String> = accounts
            .iter()
            .map(|a| a.trim().to_ascii_lowercase())
            .filter(|a| !a.is_empty())
            .collect();
        if allowed_list.is_empty() {
            return Ok(out);
        }
        let allowed_set: HashSet<&str> = allowed_list.iter().map(String::as_str).collect();
        for acct in &allowed_list {
            push(acct);
        }
        let input_acct = input.account.trim().to_ascii_lowercase();
        if allowed_set.contains(input_acct.as_str()) {
            push(&input_acct);
        }
        for addr in &input.own_addresses {
            let lower = addr.trim().to_ascii_lowercase();
            if allowed_set.contains(lower.as_str()) {
                push(&lower);
            }
        }
        let placeholders = vec!["?"; allowed_list.len()].join(",");
        let sql = format!(
            "SELECT lower(address) FROM identities WHERE lower(account) IN ({placeholders})"
        );
        let args: Vec<Value> = allowed_list.into_iter().map(Value::Text).collect();
        let mut stmt = tx.prepare(&sql)?;
        for row in stmt.query_map(params_from_iter(args), |row| row.get::<_, String>(0))? {
            push(&row?);
        }
        return Ok(out);
    }

    push(&input.account);
    for addr in &input.own_addresses {
        push(addr);
    }
    let mut stmt = tx.prepare_cached(
        "SELECT lower(address) FROM identities UNION SELECT DISTINCT lower(account) FROM messages",
    )?;
    for row in stmt.query_map([], |row| row.get::<_, String>(0))? {
        push(&row?);
    }
    Ok(out)
}

fn junk_trash_clause(junk_trash: &[i64], args: &mut Vec<Value>) -> String {
    if junk_trash.is_empty() {
        return String::new();
    }
    let placeholders = vec!["?"; junk_trash.len()].join(",");
    args.extend(junk_trash.iter().map(|&id| Value::Integer(id)));
    format!(
        " AND NOT EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id AND o.mailbox_id IN ({placeholders}))"
    )
}

type RawMailRow = (i64, String, String, String, i64, String, bool);

fn map_mail_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawMailRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

fn build_attendee_dossier(
    tx: &Transaction<'_>,
    participant: &BriefParticipantInput,
    is_external: bool,
    own_set: &HashSet<String>,
    junk_trash: &[i64],
    allowed_accounts: Option<&[String]>,
    max_mail_id: &mut i64,
) -> Result<AttendeeDossier> {
    let canonical = canonical_address(participant.email.trim());
    let lower = participant.email.trim().to_ascii_lowercase();

    let mut args: Vec<Value> = vec![Value::Text(canonical), Value::Text(lower)];
    let account_filter = account_filter_clause(allowed_accounts, "m.account", &mut args);
    let exclude = junk_trash_clause(junk_trash, &mut args);
    let sql = format!(
        "SELECT m.id, m.subject, m.sender, m.address, m.date, m.snippet,
                EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id AND o.seen=0) AS unread
         FROM messages m
         WHERE m.id IN (
             SELECT DISTINCT a.message_id FROM addresses a
             WHERE a.address IN (?1, ?2) AND a.role IN ('from', 'to', 'cc')
         )
           AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id){account_filter}{exclude}
         ORDER BY m.date DESC, m.id DESC"
    );

    let mut stmt = tx.prepare(&sql)?;
    let mut sent_count = 0u64;
    let mut received_count = 0u64;
    let mut last_contact_at: Option<i64> = None;
    let mut recent_messages = Vec::with_capacity(MAX_RECENT_MESSAGES_PER_ATTENDEE);
    let mut discovered_name = participant.name.clone();

    let rows = stmt.query_map(params_from_iter(args), map_mail_row)?;

    for row in rows {
        let (id, subject, sender, from_address, date, snippet, unread) = row?;
        if id > *max_mail_id {
            *max_mail_id = id;
        }
        if last_contact_at.is_none() {
            last_contact_at = Some(date);
        }
        let from_lower = from_address.trim().to_ascii_lowercase();
        let outbound = own_set.contains(&from_lower);
        if outbound {
            sent_count += 1;
        } else {
            received_count += 1;
            if discovered_name.is_empty()
                && from_lower == participant.email.trim().to_ascii_lowercase()
                && !sender.trim().is_empty()
            {
                discovered_name = sender.trim().to_owned();
            }
        }
        if recent_messages.len() < MAX_RECENT_MESSAGES_PER_ATTENDEE {
            recent_messages.push(BriefMessage {
                id,
                subject,
                sender,
                date,
                snippet,
                outbound,
                unread,
            });
        }
    }

    let first_time_contact = sent_count == 0 && received_count == 0;
    Ok(AttendeeDossier {
        email: participant.email.clone(),
        name: discovered_name,
        is_external,
        is_organizer: participant.is_organizer,
        rsvp_status: participant.rsvp_status.clone(),
        sent_count,
        received_count,
        last_contact_at,
        first_time_contact,
        recent_messages,
    })
}

fn meaningful_title_words(title: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for token in title.split(|c: char| !c.is_alphanumeric()) {
        let lower = token.to_ascii_lowercase();
        if lower.chars().count() < 4 || lower.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if is_title_stopword(&lower) {
            continue;
        }
        if seen.insert(lower.clone()) {
            words.push(lower);
        }
    }
    words.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    words.truncate(4);
    words
}

fn parse_event_center_unix(event_start: &str, event_start_unix: Option<i64>) -> i64 {
    if let Some(ts) = event_start_unix {
        return ts;
    }
    if event_start.len() >= 10
        && let Ok(year) = event_start[0..4].parse::<i32>()
        && let Ok(month_u8) = event_start[5..7].parse::<u8>()
        && let Ok(month) = time::Month::try_from(month_u8)
        && let Ok(day) = event_start[8..10].parse::<u8>()
        && let Ok(date) = time::Date::from_calendar_date(year, month, day)
    {
        return date.midnight().assume_utc().unix_timestamp();
    }
    now_unix()
}

fn escape_like_fragment(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn escape_like(word: &str) -> String {
    format!("%{}%", escape_like_fragment(word))
}

fn find_related_messages(
    tx: &Transaction<'_>,
    input: &MeetingDossierInput,
    own_set: &HashSet<String>,
    junk_trash: &[i64],
    allowed_accounts: Option<&[String]>,
    max_mail_id: &mut i64,
) -> Result<Vec<BriefMessage>> {
    let words = meaningful_title_words(&input.event_title);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let center = parse_event_center_unix(&input.event_start, input.event_start_unix);
    let start_ts = center.saturating_sub(RELATED_WINDOW_SECONDS);
    let end_ts = center.saturating_add(RELATED_WINDOW_SECONDS);

    let mut args: Vec<Value> = vec![Value::Integer(start_ts), Value::Integer(end_ts)];
    let mut like_clauses = Vec::with_capacity(words.len());
    for word in &words {
        args.push(Value::Text(escape_like(word)));
        like_clauses.push("lower(m.subject) LIKE ? ESCAPE '\\'");
    }
    let account_filter = account_filter_clause(allowed_accounts, "m.account", &mut args);
    let exclude = junk_trash_clause(junk_trash, &mut args);
    let sql = format!(
        "SELECT m.id, m.subject, m.sender, m.address, m.date, m.snippet,
                EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id AND o.seen=0) AS unread
         FROM messages m
         WHERE m.date BETWEEN ?1 AND ?2
           AND ({})
           AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id){account_filter}{exclude}
         ORDER BY m.date DESC, m.id DESC
         LIMIT 50",
        like_clauses.join(" OR ")
    );

    let mut stmt = tx.prepare(&sql)?;
    let mut scored: Vec<(usize, BriefMessage)> = Vec::new();
    let rows = stmt.query_map(params_from_iter(args), map_mail_row)?;
    for row in rows {
        let (id, subject, sender, from_address, date, snippet, unread) = row?;
        let subject_lower = subject.to_ascii_lowercase();
        let hits = words
            .iter()
            .filter(|w| subject_lower.contains(w.as_str()))
            .count();
        if hits == 0 {
            continue;
        }
        let outbound = own_set.contains(&from_address.trim().to_ascii_lowercase());
        scored.push((
            hits,
            BriefMessage {
                id,
                subject,
                sender,
                date,
                snippet,
                outbound,
                unread,
            },
        ));
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.date.cmp(&a.1.date))
            .then_with(|| b.1.id.cmp(&a.1.id))
    });
    scored.truncate(MAX_RELATED_MESSAGES);
    let mut related = Vec::with_capacity(scored.len());
    for (_, msg) in scored {
        if msg.id > *max_mail_id {
            *max_mail_id = msg.id;
        }
        related.push(msg);
    }
    Ok(related)
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Archive {
    /// Assemble a Tier 1 local Meeting Brief dossier across all accounts.
    pub fn build_meeting_dossier(&self, input: &MeetingDossierInput) -> Result<MeetingDossier> {
        self.build_meeting_dossier_for_accounts(input, None)
    }

    /// Assemble a Tier 1 local Meeting Brief dossier directly from SQLite,
    /// optionally scoped in SQL to `allowed_accounts` before counting, naming,
    /// or capping recent/related messages and Reply Zero open loops.
    /// Runs inside a deferred read transaction so it never takes the write lock.
    pub fn build_meeting_dossier_for_accounts(
        &self,
        input: &MeetingDossierInput,
        allowed_accounts: Option<&[String]>,
    ) -> Result<MeetingDossier> {
        let tx = read_transaction(&self.connection)?;
        let own_list = own_address_set(&tx, input, allowed_accounts)?;
        let own_set: HashSet<String> = own_list.iter().cloned().collect();
        let classified = classify_participants(&own_list, &input.participants);
        let junk_trash = excluded_mailbox_ids(&tx)?;

        let mut max_mail_id = 0i64;
        let mut attendees = Vec::new();
        let ordered = classified
            .external
            .iter()
            .map(|p| (p, true))
            .chain(classified.internal.iter().map(|p| (p, false)))
            .take(MAX_ATTENDEES);
        for (participant, is_external) in ordered {
            attendees.push(build_attendee_dossier(
                &tx,
                participant,
                is_external,
                &own_set,
                &junk_trash,
                allowed_accounts,
                &mut max_mail_id,
            )?);
        }

        let related_messages = find_related_messages(
            &tx,
            input,
            &own_set,
            &junk_trash,
            allowed_accounts,
            &mut max_mail_id,
        )?;
        tx.commit()?;

        let attendee_emails: Vec<String> = attendees.iter().map(|a| a.email.clone()).collect();
        let open_loops = self
            .reply_zero_for_addresses_in_accounts(
                &attendee_emails,
                allowed_accounts,
                now_unix(),
                10,
            )
            .unwrap_or_default()
            .into_iter()
            .map(|item| OpenLoop {
                message_id: item.message_id.0 as i64,
                subject: item.subject,
                counterparty: item.counterparty,
                state: item.state.as_str().to_owned(),
                last_at: item.last_at,
            })
            .collect();

        Ok(MeetingDossier {
            account: input.account.clone(),
            calendar_id: input.calendar_id.clone(),
            event_id: input.event_id.clone(),
            recurrence_id: input.recurrence_id.clone(),
            event_etag: input.event_etag.clone(),
            event_title: input.event_title.clone(),
            event_start: input.event_start.clone(),
            event_end: input.event_end.clone(),
            location: input.location.clone(),
            notes_preview: input.notes_preview.clone(),
            attendees,
            related_messages,
            open_loops,
            last_mail_id: max_mail_id,
        })
    }
}
