//! Meeting Briefs SQLite cache persistence, freshness checks, live state refresh, and settings.

use {
    super::*,
    rusqlite::{OptionalExtension, params, params_from_iter, types::Value},
};

fn map_brief_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, Option<String>, i64, i64)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
}

fn decode_brief_row(
    (dossier_json, ai_summary, generated_at, last_mail_id): (String, Option<String>, i64, i64),
) -> Result<MeetingBrief> {
    let dossier: MeetingDossier = serde_json::from_str(&dossier_json)?;
    Ok(MeetingBrief {
        dossier,
        ai_summary,
        generated_at,
        last_mail_id,
    })
}

fn latest_related_mail_id_in_tx(
    tx: &Transaction<'_>,
    event_title: &str,
    event_start: &str,
    event_start_unix: Option<i64>,
    junk_trash: &[i64],
) -> Result<i64> {
    let words = meaningful_title_words(event_title);
    if words.is_empty() {
        return Ok(0);
    }
    let center = parse_event_center_unix(event_start, event_start_unix);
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
        "SELECT COALESCE(MAX(m.id), 0)
         FROM messages m
         WHERE m.date BETWEEN ?1 AND ?2
           AND ({})
           AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id){exclude}",
        like_clauses.join(" OR ")
    );
    Ok(tx.query_row(&sql, params_from_iter(args), |row| row.get(0))?)
}

impl Archive {
    /// Returns the highest non-Junk/Trash message ID involving any of `addresses`.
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

    /// Highest non-Junk/Trash message ID involving `addresses` OR matching
    /// `event_title` within ±30 days of `event_start`, used to invalidate
    /// cached meeting briefs when either attendee or related mail arrives.
    pub fn latest_relevant_mail_id(
        &self,
        addresses: &[String],
        event_title: &str,
        event_start: &str,
        event_start_unix: Option<i64>,
    ) -> Result<i64> {
        let addr_max = self.latest_mail_id_for_addresses(addresses)?;
        let tx = read_transaction(&self.connection)?;
        let junk_trash = excluded_mailbox_ids(&tx)?;
        let rel_max = latest_related_mail_id_in_tx(
            &tx,
            event_title,
            event_start,
            event_start_unix,
            &junk_trash,
        )?;
        tx.commit()?;
        Ok(addr_max.max(rel_max))
    }

    /// Refreshes mutable live fields on a cached Meeting Brief (`open_loops`
    /// from Reply Zero and `unread` flags / Junk-Trash removal on cached
    /// messages) without re-running full attendee correspondence scans.
    pub fn refresh_meeting_brief_live_state(&self, brief: &mut MeetingBrief) -> Result<()> {
        let attendee_emails: Vec<String> = brief
            .dossier
            .attendees
            .iter()
            .map(|a| a.email.clone())
            .collect();
        brief.dossier.open_loops = self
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

        let mut msg_ids: Vec<i64> = Vec::new();
        let mut seen: HashSet<i64> = HashSet::new();
        for attendee in &brief.dossier.attendees {
            for msg in &attendee.recent_messages {
                if seen.insert(msg.id) {
                    msg_ids.push(msg.id);
                }
            }
        }
        for msg in &brief.dossier.related_messages {
            if seen.insert(msg.id) {
                msg_ids.push(msg.id);
            }
        }
        if msg_ids.is_empty() {
            return Ok(());
        }

        let tx = read_transaction(&self.connection)?;
        let junk_trash = excluded_mailbox_ids(&tx)?;
        let placeholders = vec!["?"; msg_ids.len()].join(",");
        let mut args: Vec<Value> = msg_ids.into_iter().map(Value::Integer).collect();
        let exclude = junk_trash_clause(&junk_trash, &mut args);
        let sql = format!(
            "SELECT m.id,
                    EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id AND o.seen=0) AS unread
             FROM messages m
             WHERE m.id IN ({placeholders})
               AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id){exclude}"
        );
        let mut stmt = tx.prepare(&sql)?;
        let mut live_unread: HashMap<i64, bool> = HashMap::new();
        for row in stmt.query_map(params_from_iter(args), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?))
        })? {
            let (id, unread) = row?;
            live_unread.insert(id, unread);
        }
        drop(stmt);
        tx.commit()?;

        for attendee in &mut brief.dossier.attendees {
            attendee.recent_messages.retain_mut(|msg| {
                let Some(&unread) = live_unread.get(&msg.id) else {
                    return false;
                };
                msg.unread = unread;
                true
            });
        }
        brief.dossier.related_messages.retain_mut(|msg| {
            let Some(&unread) = live_unread.get(&msg.id) else {
                return false;
            };
            msg.unread = unread;
            true
        });
        Ok(())
    }

    pub fn load_meeting_brief(
        &self,
        account: &str,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<Option<MeetingBrief>> {
        self.load_meeting_brief_occurrence(account, calendar_id, event_id, "", "")
    }

    /// Load a cached brief for a specific event occurrence. When neither
    /// `recurrence_id` nor `event_start` is supplied, matches an exact key or
    /// a single unique stored occurrence (never guessing across multiple
    /// occurrences of a recurring series).
    pub fn load_meeting_brief_occurrence(
        &self,
        account: &str,
        calendar_id: &str,
        event_id: &str,
        recurrence_id: &str,
        event_start: &str,
    ) -> Result<Option<MeetingBrief>> {
        let cache_key = occurrence_event_id(event_id, recurrence_id, event_start);
        if cache_key.is_empty() {
            return Ok(None);
        }
        let exact = self
            .connection
            .query_row(
                "SELECT dossier_json, ai_summary, generated_at, last_mail_id
                 FROM meeting_briefs
                 WHERE account=?1 AND calendar_id=?2 AND event_id=?3",
                params![account, calendar_id, cache_key],
                map_brief_row,
            )
            .optional()?;
        if let Some(row) = exact {
            return Ok(Some(decode_brief_row(row)?));
        }

        if recurrence_id.trim().is_empty()
            && event_start.trim().is_empty()
            && !event_id.contains("::")
        {
            let prefix = format!("{}::%", escape_like_fragment(event_id.trim()));
            let mut stmt = self.connection.prepare_cached(
                "SELECT dossier_json, ai_summary, generated_at, last_mail_id
                 FROM meeting_briefs
                 WHERE account=?1 AND calendar_id=?2 AND event_id LIKE ?3 ESCAPE '\\'
                 LIMIT 2",
            )?;
            let mut rows = stmt
                .query_map(params![account, calendar_id, prefix], map_brief_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if rows.len() == 1 {
                return Ok(Some(decode_brief_row(rows.remove(0))?));
            }
        }
        Ok(None)
    }

    pub fn save_meeting_brief(&self, brief: &MeetingBrief) -> Result<()> {
        let d = &brief.dossier;
        let cache_key = d.occurrence_key();
        let dossier_json = serde_json::to_string(d)?;
        self.connection.execute(
            "INSERT INTO meeting_briefs(account,calendar_id,event_id,event_etag,event_title,event_start,dossier_json,ai_summary,generated_at,last_mail_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(account,calendar_id,event_id) DO UPDATE SET
             event_etag=excluded.event_etag,event_title=excluded.event_title,event_start=excluded.event_start,
             dossier_json=excluded.dossier_json,ai_summary=excluded.ai_summary,generated_at=excluded.generated_at,last_mail_id=excluded.last_mail_id",
            params![d.account, d.calendar_id, cache_key, d.event_etag, d.event_title, d.event_start, dossier_json, brief.ai_summary, brief.generated_at, brief.last_mail_id],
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
        self.save_meeting_brief_summary_occurrence(
            account,
            calendar_id,
            event_id,
            "",
            "",
            ai_summary,
        )
    }

    pub fn save_meeting_brief_summary_occurrence(
        &self,
        account: &str,
        calendar_id: &str,
        event_id: &str,
        recurrence_id: &str,
        event_start: &str,
        ai_summary: Option<&str>,
    ) -> Result<bool> {
        let cache_key = occurrence_event_id(event_id, recurrence_id, event_start);
        if cache_key.is_empty() {
            return Ok(false);
        }
        let changed = self.connection.execute(
            "UPDATE meeting_briefs SET ai_summary=?4
             WHERE account=?1 AND calendar_id=?2 AND event_id=?3",
            params![account, calendar_id, cache_key, ai_summary],
        )?;
        if changed > 0 {
            return Ok(true);
        }
        if recurrence_id.trim().is_empty()
            && event_start.trim().is_empty()
            && !event_id.contains("::")
        {
            let prefix = format!("{}::%", escape_like_fragment(event_id.trim()));
            let mut stmt = self.connection.prepare_cached(
                "SELECT event_id FROM meeting_briefs
                 WHERE account=?1 AND calendar_id=?2 AND event_id LIKE ?3 ESCAPE '\\'
                 LIMIT 2",
            )?;
            let ids = stmt
                .query_map(params![account, calendar_id, prefix], |r| {
                    r.get::<_, String>(0)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if ids.len() == 1 {
                let updated = self.connection.execute(
                    "UPDATE meeting_briefs SET ai_summary=?4
                     WHERE account=?1 AND calendar_id=?2 AND event_id=?3",
                    params![account, calendar_id, ids[0], ai_summary],
                )?;
                return Ok(updated > 0);
            }
        }
        Ok(false)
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
