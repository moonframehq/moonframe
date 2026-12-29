//! Meeting Briefs: external-guest classification, local Correspondence dossiers, and caching.

use {
    crate::{
        Archive, Result,
        archive::{canonical_address, read_transaction},
    },
    rusqlite::{OptionalExtension, Transaction, params, params_from_iter, types::Value},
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

fn own_address_set(tx: &Transaction<'_>, input: &MeetingDossierInput) -> Result<Vec<String>> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut push = |addr: &str| {
        let lower = addr.trim().to_ascii_lowercase();
        if !lower.is_empty() && seen.insert(lower.clone()) {
            out.push(lower);
        }
    };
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
    max_mail_id: &mut i64,
) -> Result<AttendeeDossier> {
    let canonical = canonical_address(participant.email.trim());
    let lower = participant.email.trim().to_ascii_lowercase();

    let mut args: Vec<Value> = vec![Value::Text(canonical), Value::Text(lower)];
    let exclude = junk_trash_clause(junk_trash, &mut args);
    let sql = format!(
        "SELECT m.id, m.subject, m.sender, m.address, m.date, m.snippet,
                EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id AND o.seen=0) AS unread
         FROM messages m
         WHERE m.id IN (
             SELECT DISTINCT a.message_id FROM addresses a
             WHERE a.address IN (?1, ?2) AND a.role IN ('from', 'to', 'cc')
         )
           AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id){exclude}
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

fn parse_event_center_unix(input: &MeetingDossierInput) -> i64 {
    if let Some(ts) = input.event_start_unix {
        return ts;
    }
    if input.event_start.len() >= 10
        && let Ok(year) = input.event_start[0..4].parse::<i32>()
        && let Ok(month_u8) = input.event_start[5..7].parse::<u8>()
        && let Ok(month) = time::Month::try_from(month_u8)
        && let Ok(day) = input.event_start[8..10].parse::<u8>()
        && let Ok(date) = time::Date::from_calendar_date(year, month, day)
    {
        return date.midnight().assume_utc().unix_timestamp();
    }
    now_unix()
}

fn escape_like(word: &str) -> String {
    let mut escaped = String::with_capacity(word.len() + 2);
    escaped.push('%');
    for ch in word.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped.push('%');
    escaped
}

fn find_related_messages(
    tx: &Transaction<'_>,
    input: &MeetingDossierInput,
    own_set: &HashSet<String>,
    junk_trash: &[i64],
    max_mail_id: &mut i64,
) -> Result<Vec<BriefMessage>> {
    let words = meaningful_title_words(&input.event_title);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let center = parse_event_center_unix(input);
    let start_ts = center.saturating_sub(RELATED_WINDOW_SECONDS);
    let end_ts = center.saturating_add(RELATED_WINDOW_SECONDS);

    let mut args: Vec<Value> = vec![Value::Integer(start_ts), Value::Integer(end_ts)];
    let mut like_clauses = Vec::with_capacity(words.len());
    for word in &words {
        args.push(Value::Text(escape_like(word)));
        like_clauses.push("lower(m.subject) LIKE ? ESCAPE '\\'");
    }
    let exclude = junk_trash_clause(junk_trash, &mut args);
    let sql = format!(
        "SELECT m.id, m.subject, m.sender, m.address, m.date, m.snippet,
                EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id AND o.seen=0) AS unread
         FROM messages m
         WHERE m.date BETWEEN ?1 AND ?2
           AND ({})
           AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id){exclude}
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
    /// Assemble a Tier 1 local Meeting Brief dossier directly from SQLite.
    /// Runs inside a deferred read transaction so it never takes the write lock.
    pub fn build_meeting_dossier(&self, input: &MeetingDossierInput) -> Result<MeetingDossier> {
        let tx = read_transaction(&self.connection)?;
        let own_list = own_address_set(&tx, input)?;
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
                &mut max_mail_id,
            )?);
        }

        let related_messages =
            find_related_messages(&tx, input, &own_set, &junk_trash, &mut max_mail_id)?;
        tx.commit()?;

        let attendee_emails: Vec<String> = attendees.iter().map(|a| a.email.clone()).collect();
        let open_loops = self
            .reply_zero_for_addresses(&attendee_emails, now_unix(), 10)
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

    /// Returns the highest non-Junk/Trash message ID involving any of `addresses`,
    /// used to verify whether a cached meeting brief is still up to date.
    pub fn latest_mail_id_for_addresses(&self, addresses: &[String]) -> Result<i64> {
        let mut normalized: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for addr in addresses {
            let trimmed = addr.trim();
            if trimmed.is_empty() {
                continue;
            }
            for candidate in [canonical_address(trimmed), trimmed.to_ascii_lowercase()] {
                if seen.insert(candidate.clone()) {
                    normalized.push(candidate);
                }
            }
        }
        if normalized.is_empty() {
            return Ok(0);
        }
        let tx = read_transaction(&self.connection)?;
        let junk_trash = excluded_mailbox_ids(&tx)?;
        let placeholders = vec!["?"; normalized.len()].join(",");
        let mut args: Vec<Value> = normalized.into_iter().map(Value::Text).collect();
        let exclude = junk_trash_clause(&junk_trash, &mut args);
        let sql = format!(
            "SELECT COALESCE(MAX(m.id), 0)
             FROM messages m
             WHERE m.id IN (
                 SELECT DISTINCT a.message_id FROM addresses a
                 WHERE a.address IN ({placeholders}) AND a.role IN ('from', 'to', 'cc')
             )
               AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id){exclude}"
        );
        let max_id: i64 = tx.query_row(&sql, params_from_iter(args), |row| row.get(0))?;
        tx.commit()?;
        Ok(max_id)
    }

    pub fn load_meeting_brief(
        &self,
        account: &str,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<Option<MeetingBrief>> {
        let row: Option<(String, Option<String>, i64, i64)> = self
            .connection
            .query_row(
                "SELECT dossier_json, ai_summary, generated_at, last_mail_id
                 FROM meeting_briefs
                 WHERE account=?1 AND calendar_id=?2 AND event_id=?3",
                params![account, calendar_id, event_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((dossier_json, ai_summary, generated_at, last_mail_id)) = row else {
            return Ok(None);
        };
        let dossier: MeetingDossier = serde_json::from_str(&dossier_json)?;
        Ok(Some(MeetingBrief {
            dossier,
            ai_summary,
            generated_at,
            last_mail_id,
        }))
    }

    pub fn save_meeting_brief(&self, brief: &MeetingBrief) -> Result<()> {
        let d = &brief.dossier;
        let dossier_json = serde_json::to_string(d)?;
        self.connection.execute(
            "INSERT INTO meeting_briefs(account,calendar_id,event_id,event_etag,event_title,event_start,dossier_json,ai_summary,generated_at,last_mail_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(account,calendar_id,event_id) DO UPDATE SET
             event_etag=excluded.event_etag,event_title=excluded.event_title,event_start=excluded.event_start,
             dossier_json=excluded.dossier_json,ai_summary=excluded.ai_summary,generated_at=excluded.generated_at,last_mail_id=excluded.last_mail_id",
            params![d.account, d.calendar_id, d.event_id, d.event_etag, d.event_title, d.event_start, dossier_json, brief.ai_summary, brief.generated_at, brief.last_mail_id],
        )?;
        Ok(())
    }

    pub fn save_meeting_brief_summary(
        &self,
        account: &str,
        calendar_id: &str,
        event_id: &str,
        ai_summary: Option<&str>,
    ) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE meeting_briefs SET ai_summary=?4
             WHERE account=?1 AND calendar_id=?2 AND event_id=?3",
            params![account, calendar_id, event_id, ai_summary],
        )?;
        Ok(changed > 0)
    }

    pub fn meeting_brief_settings(&self) -> Result<MeetingBriefSettings> {
        let row: Option<(bool, i64, bool)> = self
            .connection
            .query_row(
                "SELECT enabled, lead_minutes, external_only
                 FROM meeting_brief_settings WHERE singleton=1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        Ok(row.map_or_else(
            MeetingBriefSettings::default,
            |(enabled, lead_minutes, external_only)| MeetingBriefSettings {
                enabled,
                lead_minutes,
                external_only,
            },
        ))
    }

    pub fn save_meeting_brief_settings(&self, settings: &MeetingBriefSettings) -> Result<()> {
        let lead = settings.lead_minutes.clamp(5, 10_080);
        self.connection.execute(
            "INSERT INTO meeting_brief_settings(singleton,enabled,lead_minutes,external_only) VALUES (1,?1,?2,?3)
             ON CONFLICT(singleton) DO UPDATE SET enabled=excluded.enabled,lead_minutes=excluded.lead_minutes,external_only=excluded.external_only",
            params![settings.enabled, lead, settings.external_only],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::{FileBlobs, IncomingMessage},
        moonmail_mime::StalwartParser,
        tempfile::{TempDir, tempdir},
    };

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    struct Fixture {
        _dir: TempDir,
        archive: Archive,
        blobs: FileBlobs,
    }

    impl Fixture {
        fn open() -> std::result::Result<Self, Box<dyn std::error::Error>> {
            let dir = tempdir()?;
            let archive = Archive::open(dir.path())?;
            let blobs = FileBlobs::new(dir.path().join("blobs"));
            Ok(Self {
                _dir: dir,
                archive,
                blobs,
            })
        }

        fn add(
            &mut self,
            mbox: i64,
            id: &str,
            hdr: (&str, &str, &str),
            ts: i64,
            seen: bool,
        ) -> std::result::Result<i64, Box<dyn std::error::Error>> {
            let (from, to, subject) = hdr;
            let raw = format!(
                "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: <{id}@test>\r\n\r\nBody.\r\n"
            );
            let msg_id = self.archive.ingest(
                &StalwartParser::default(),
                &self.blobs,
                IncomingMessage {
                    account: "me@acme.com",
                    mailbox: mbox,
                    origin: id,
                    epoch: 1,
                    uid: None,
                    seen,
                    starred: false,
                    received_at: ts,
                    raw: raw.as_bytes(),
                },
            )?;
            Ok(msg_id.0 as i64)
        }
    }

    fn participant(
        email: &str,
        name: &str,
        is_organizer: bool,
        is_resource: bool,
    ) -> BriefParticipantInput {
        BriefParticipantInput {
            email: email.into(),
            name: name.into(),
            rsvp_status: "accepted".into(),
            is_organizer,
            is_resource,
        }
    }

    #[test]
    fn public_domains_and_participant_classification_split_external_internal_and_drop_resources() {
        for domain in ["gmail.com", "GMAIL.COM", "proton.me", "hey.com"] {
            assert!(is_public_email_domain(domain));
        }
        assert!(!is_public_email_domain("acme.com"));
        assert!(!is_public_email_domain(""));

        let classified = classify_participants(
            &["me@acme.com".into()],
            &[
                participant("me@acme.com", "Me", false, false),
                participant("bob@acme.com", "Bob", false, false),
                participant("alice@partner.io", "Alice", true, false),
                participant("carol@gmail.com", "Carol", false, false),
                participant("room@acme.com", "Boardroom", false, true),
            ],
        );
        assert_eq!(classified.internal.len(), 1);
        assert_eq!(classified.internal[0].email, "bob@acme.com");
        assert_eq!(classified.external.len(), 2);
        assert_eq!(classified.external[0].email, "alice@partner.io");
        assert_eq!(classified.external[1].email, "carol@gmail.com");

        let consumer = classify_participants(
            &["me@gmail.com".into()],
            &[
                participant("me@gmail.com", "Me", false, false),
                participant("friend@gmail.com", "Friend", false, false),
            ],
        );
        assert!(consumer.internal.is_empty());
        assert_eq!(consumer.external.len(), 1);
        assert_eq!(consumer.external[0].email, "friend@gmail.com");
    }

    #[test]
    fn dossier_assembles_correspondence_excludes_junk_trash_and_finds_related_mail() -> TestResult {
        let mut f = Fixture::open()?;
        let inbox = f.archive.mailbox("me@acme.com", "INBOX")?;
        let sent = f.archive.mailbox("me@acme.com", "Sent")?;
        let junk = f.archive.mailbox("me@acme.com", "Junk")?;
        let trash = f.archive.mailbox("me@acme.com", "Trash")?;
        let ts = 1_760_000_000i64;

        let me = "me@acme.com";
        let alice = "alice@partner.io";
        let m1 = f.add(
            inbox,
            "m1",
            ("Alice Chen <alice@partner.io>", me, "Redlines"),
            ts - 86_400 * 3,
            false,
        )?;
        let m2 = f.add(sent, "m2", (me, alice, "Re: Redlines"), ts - 86_400, true)?;
        let _ = f.add(junk, "m3", (alice, me, "Spam"), ts - 100, false)?;
        let _ = f.add(trash, "m4", (alice, me, "Deleted"), ts - 50, true)?;
        let m5 = f.add(
            inbox,
            "m5",
            ("legal@acme.com", me, "Apollo renewal"),
            ts - 86_400 * 5,
            true,
        )?;
        let _ = f.add(
            inbox,
            "m6",
            ("legal@acme.com", me, "Apollo renewal 2024"),
            ts - 86_400 * 90,
            true,
        )?;

        let input = MeetingDossierInput {
            account: me.into(),
            calendar_id: "primary".into(),
            event_id: "ev-1".into(),
            event_etag: "\"v1\"".into(),
            event_title: "Apollo Renewal Call".into(),
            event_start: "2025-10-09 10:00 UTC".into(),
            event_start_unix: Some(ts),
            participants: vec![
                participant(me, "Me", false, false),
                participant(alice, "", true, false),
                participant("firsttimer@other.io", "New Person", false, false),
                participant("bob@acme.com", "Bob", false, false),
                participant("room@acme.com", "Room A", false, true),
            ],
            own_addresses: vec![me.into()],
            ..Default::default()
        };

        let dossier = f.archive.build_meeting_dossier(&input)?;
        assert_eq!(dossier.attendees.len(), 3);
        let alice = &dossier.attendees[0];
        assert_eq!(alice.email, "alice@partner.io");
        assert!(alice.is_external);
        assert_eq!(alice.name, "Alice Chen");
        assert_eq!((alice.sent_count, alice.received_count), (1, 1));
        assert!(!alice.first_time_contact);
        assert_eq!(alice.recent_messages.len(), 2);
        assert_eq!(alice.recent_messages[0].id, m2);
        assert!(alice.recent_messages[0].outbound);
        assert_eq!(alice.recent_messages[1].id, m1);
        assert!(alice.recent_messages[1].unread);

        assert!(dossier.attendees[1].first_time_contact);
        assert!(!dossier.attendees[2].is_external);
        assert_eq!(dossier.related_messages.len(), 1);
        assert_eq!(dossier.related_messages[0].id, m5);
        assert_eq!(dossier.last_mail_id, m5.max(m2));
        Ok(())
    }

    #[test]
    fn cache_crud_invalidation_and_settings_roundtrip() -> TestResult {
        let mut f = Fixture::open()?;
        let inbox = f.archive.mailbox("me@acme.com", "INBOX")?;

        assert_eq!(
            f.archive.meeting_brief_settings()?,
            MeetingBriefSettings::default()
        );
        let updated = MeetingBriefSettings {
            enabled: false,
            lead_minutes: 90,
            external_only: false,
        };
        f.archive.save_meeting_brief_settings(&updated)?;
        assert_eq!(f.archive.meeting_brief_settings()?, updated);

        let m1 = f.add(
            inbox,
            "c1",
            ("alice@partner.io", "me@acme.com", "Prep"),
            1_760_000_000,
            true,
        )?;
        let dossier = f.archive.build_meeting_dossier(&MeetingDossierInput {
            account: "me@acme.com".into(),
            calendar_id: "cal".into(),
            event_id: "ev-cache".into(),
            event_etag: "\"v1\"".into(),
            event_title: "Sync".into(),
            event_start: "2025-10-09 10:00 UTC".into(),
            event_start_unix: Some(1_760_000_500),
            participants: vec![participant("alice@partner.io", "Alice", true, false)],
            own_addresses: vec!["me@acme.com".into()],
            ..Default::default()
        })?;
        let brief = MeetingBrief {
            last_mail_id: dossier.last_mail_id,
            dossier,
            ai_summary: None,
            generated_at: 1_760_000_100,
        };
        f.archive.save_meeting_brief(&brief)?;
        let loaded = f
            .archive
            .load_meeting_brief("me@acme.com", "cal", "ev-cache")?
            .ok_or("missing brief")?;
        assert_eq!(loaded, brief);
        assert_eq!(loaded.last_mail_id, m1);

        assert!(f.archive.save_meeting_brief_summary(
            "me@acme.com",
            "cal",
            "ev-cache",
            Some("Confirm timeline.")
        )?);
        let with_summary = f
            .archive
            .load_meeting_brief("me@acme.com", "cal", "ev-cache")?
            .ok_or("missing brief")?;
        assert_eq!(
            with_summary.ai_summary.as_deref(),
            Some("Confirm timeline.")
        );

        assert_eq!(
            f.archive
                .latest_mail_id_for_addresses(&["alice@partner.io".into()])?,
            m1
        );
        let m2 = f.add(
            inbox,
            "c2",
            ("alice@partner.io", "me@acme.com", "Agenda"),
            1_760_000_200,
            false,
        )?;
        assert_eq!(
            f.archive
                .latest_mail_id_for_addresses(&["alice@partner.io".into()])?,
            m2
        );
        assert!(m2 > with_summary.last_mail_id);
        Ok(())
    }
}
