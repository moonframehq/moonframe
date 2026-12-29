//! Provider handlers and background brief builder for Meeting Briefs.
#![allow(dead_code)]

use {
    chrono::{DateTime, FixedOffset, Utc},
    moonframe::Data,
    moonmail_calendar::Event as CalendarEvent,
    moonmail_store::{
        Archive, ArchiveWriterHandle,
        meeting_briefs::{
            AttendeeDossier, BriefMessage, BriefParticipantInput, MeetingBrief,
            MeetingDossierInput, now_unix,
        },
    },
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::{Arc, mpsc},
    },
};

/// Maximum prompt size handed to the ACP Assistant for meeting summarization.
pub(super) const MAX_AI_SUMMARY_PROMPT_BYTES: usize = 24 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BriefRequest {
    pub account: String,
    pub calendar_id: String,
    pub event_id: String,
    pub event_etag: String,
    pub event_title: String,
    pub event_start: String,
    pub event_end: String,
    pub event_start_unix: Option<i64>,
    pub location: String,
    pub notes_preview: String,
    pub participants: Vec<BriefParticipantInput>,
    pub own_addresses: Vec<String>,
    pub force_refresh: bool,
}

impl BriefRequest {
    pub(super) fn from_event(
        account: String,
        calendar_id: String,
        event: &CalendarEvent,
        force_refresh: bool,
    ) -> Self {
        let mut participants: Vec<BriefParticipantInput> = event
            .participants
            .iter()
            .map(|p| BriefParticipantInput {
                email: p.email.clone(),
                name: p.name.clone(),
                rsvp_status: p.status.as_str().to_owned(),
                is_organizer: p.is_organizer,
                is_resource: p.is_resource,
            })
            .collect();
        if participants.is_empty() {
            for guest in &event.accepted_guests {
                participants.push(BriefParticipantInput {
                    email: guest.clone(),
                    name: String::new(),
                    rsvp_status: "accepted".into(),
                    is_organizer: false,
                    is_resource: false,
                });
            }
        }
        let event_start_unix = event.span_in(&Utc).map(|(s, _)| s.and_utc().timestamp());
        Self {
            account,
            calendar_id,
            event_id: event.id.clone(),
            event_etag: event.etag.clone(),
            event_title: event.title.clone(),
            event_start: event.start.clone(),
            event_end: event.end.clone(),
            event_start_unix,
            location: event.location.clone(),
            notes_preview: event.notes_preview.clone(),
            participants,
            own_addresses: Vec::new(),
            force_refresh,
        }
    }

    pub(super) fn from_data(msg: &Data, force_refresh: bool) -> Option<Self> {
        let str_field = |k: &str| {
            msg.get(k)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let event_id = str_field("event_id");
        if event_id.is_empty() {
            return None;
        }
        let mut participants = Vec::new();
        if let Some(Data::List(items)) = msg.get("participants") {
            for item in items {
                let email = item
                    .get("email")
                    .and_then(Data::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                if email.is_empty() {
                    continue;
                }
                participants.push(BriefParticipantInput {
                    email,
                    name: item
                        .get("name")
                        .and_then(Data::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    rsvp_status: item
                        .get("status")
                        .or_else(|| item.get("rsvp_status"))
                        .and_then(Data::as_str)
                        .unwrap_or("unknown")
                        .to_owned(),
                    is_organizer: item
                        .get("is_organizer")
                        .and_then(Data::as_bool)
                        .unwrap_or(false),
                    is_resource: item
                        .get("is_resource")
                        .and_then(Data::as_bool)
                        .unwrap_or(false),
                });
            }
        }
        if participants.is_empty()
            && let Some(Data::List(guests)) = msg.get("accepted_guests")
        {
            for guest in guests {
                let Some(email) = guest.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                participants.push(BriefParticipantInput {
                    email: email.to_owned(),
                    name: String::new(),
                    rsvp_status: "accepted".into(),
                    is_organizer: false,
                    is_resource: false,
                });
            }
        }
        Some(Self {
            account: str_field("account"),
            calendar_id: str_field("calendar_id"),
            event_id,
            event_etag: str_field("event_etag"),
            event_title: str_field("event_title"),
            event_start: str_field("event_start"),
            event_end: str_field("event_end"),
            event_start_unix: msg.get("event_start_unix").and_then(Data::as_i64),
            location: str_field("location"),
            notes_preview: str_field("notes_preview"),
            participants,
            own_addresses: Vec::new(),
            force_refresh,
        })
    }

    fn key(&self) -> (String, String, String) {
        (
            self.account.clone(),
            self.calendar_id.clone(),
            self.event_id.clone(),
        )
    }

    fn into_dossier_input(self) -> MeetingDossierInput {
        MeetingDossierInput {
            account: self.account,
            calendar_id: self.calendar_id,
            event_id: self.event_id,
            event_etag: self.event_etag,
            event_title: self.event_title,
            event_start: self.event_start,
            event_end: self.event_end,
            event_start_unix: self.event_start_unix,
            location: self.location,
            notes_preview: self.notes_preview,
            participants: self.participants,
            own_addresses: self.own_addresses,
        }
    }
}

struct BriefJobResult {
    generation: u64,
    result: Result<MeetingBrief, String>,
}

/// UI-side state for the selected calendar event's Meeting Brief.
/// All SQLite dossier queries execute on a dedicated background thread using a
/// read-only connection so the UI thread never blocks.
#[derive(Default)]
pub(super) struct MeetingBriefState {
    pub current: Option<MeetingBrief>,
    pub event_key: Option<(String, String, String)>,
    pub loading: bool,
    pub error: String,
    generation: u64,
    receiver: Option<mpsc::Receiver<BriefJobResult>>,
    summary_prompt_seq: u64,
    summary_prompt_request_seq: Option<i64>,
    summary_prompt: Option<String>,
}

impl MeetingBriefState {
    pub(super) fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.receiver = None;
        self.current = None;
        self.event_key = None;
        self.loading = false;
        self.error.clear();
        self.summary_prompt = None;
        self.summary_prompt_request_seq = None;
    }

    pub(super) fn set_ai_summary(&mut self, summary: Option<String>) {
        if let Some(brief) = &mut self.current {
            brief.ai_summary = summary;
        }
    }

    pub(super) fn current_prompt(&self) -> Option<String> {
        self.current.as_ref().map(build_ai_summary_prompt)
    }

    /// Build and stage the 24 KiB-capped brief prompt so the Assistant panel
    /// pre-fills it in the active conversation.
    pub(super) fn prepare_summary_prompt(&mut self, request_seq: Option<i64>) -> Option<&str> {
        let prompt = self.current_prompt()?;
        self.summary_prompt_seq = self.summary_prompt_seq.wrapping_add(1);
        self.summary_prompt_request_seq = request_seq;
        self.summary_prompt = Some(prompt);
        self.summary_prompt.as_deref()
    }

    /// Launch background brief assembly on a dedicated thread using a read-only
    /// `Archive::open_read_only` connection.
    pub(super) fn request_brief(&mut self, root: PathBuf, request: BriefRequest) {
        self.request_brief_with(root, request, None, None);
    }

    /// Launch background brief assembly, optionally persisting newly computed
    /// dossiers via `writer` on the low-priority lane and invoking `wake` when
    /// ready.
    pub(super) fn request_brief_with(
        &mut self,
        root: PathBuf,
        request: BriefRequest,
        writer: Option<ArchiveWriterHandle>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        let key = request.key();
        if self.event_key.as_ref() != Some(&key) {
            self.current = None;
        }
        self.event_key = Some(key);
        self.loading = true;
        self.error.clear();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);

        let spawned = std::thread::Builder::new()
            .name("meeting-brief".into())
            .spawn(move || {
                let result = run_brief_job(&root, request, writer);
                let _ = tx.send(BriefJobResult { generation, result });
                if let Some(wake) = wake {
                    wake();
                }
            });
        if let Err(error) = spawned {
            self.loading = false;
            self.receiver = None;
            self.error = format!("Could not start meeting brief worker: {error}");
        }
    }

    /// Poll for a completed background brief without blocking. Returns `true`
    /// when state changed and a fresh snapshot should be published.
    pub(super) fn poll_brief(&mut self) -> bool {
        let Some(receiver) = &self.receiver else {
            return false;
        };
        let received = match receiver.try_recv() {
            Ok(item) => item,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.receiver = None;
                self.loading = false;
                self.error = "Meeting brief worker stopped unexpectedly".into();
                return true;
            },
        };
        self.receiver = None;
        if received.generation != self.generation {
            return false;
        }
        self.loading = false;
        match received.result {
            Ok(brief) => {
                self.current = Some(brief);
                self.error.clear();
            },
            Err(error) => {
                self.error = error;
            },
        }
        true
    }

    /// Serialize current brief state for the Luau UI snapshot.
    pub(super) fn snapshot(&self, now: DateTime<FixedOffset>) -> Value {
        let brief = self.current.as_ref().map(|b| brief_snapshot(b, now));
        let summary_prompt = self.summary_prompt.as_ref().map(|text| {
            let mut obj = json!({
                "n": self.summary_prompt_seq,
                "text": text,
                "by": "Meeting Brief",
            });
            if let Some(req) = self.summary_prompt_request_seq {
                obj["request_seq"] = json!(req);
            }
            obj
        });
        json!({
            "loading": self.loading,
            "error": self.error,
            "brief": brief,
            "summary_prompt": summary_prompt,
        })
    }
}

fn run_brief_job(
    root: &PathBuf,
    mut request: BriefRequest,
    writer: Option<ArchiveWriterHandle>,
) -> Result<MeetingBrief, String> {
    if request.own_addresses.is_empty()
        && let Ok(accounts) = moonmail_network::Account::load_all(root)
    {
        request.own_addresses = accounts.into_iter().map(|a| a.email).collect();
    }
    let archive = Archive::open_read_only(root).map_err(|e| format!("Archive unavailable: {e}"))?;
    let force_refresh = request.force_refresh;
    let attendee_emails: Vec<String> = request
        .participants
        .iter()
        .filter(|p| !p.is_resource)
        .map(|p| p.email.clone())
        .collect();

    if !force_refresh
        && let Ok(Some(cached)) =
            archive.load_meeting_brief(&request.account, &request.calendar_id, &request.event_id)
    {
        let same_etag = cached.dossier.event_etag == request.event_etag;
        let latest_id = archive
            .latest_mail_id_for_addresses(&attendee_emails)
            .unwrap_or(cached.last_mail_id);
        if same_etag && latest_id <= cached.last_mail_id {
            return Ok(cached);
        }
    }

    let input = request.into_dossier_input();
    let dossier = archive
        .build_meeting_dossier(&input)
        .map_err(|e| format!("Could not build meeting dossier: {e}"))?;
    let brief = MeetingBrief {
        last_mail_id: dossier.last_mail_id,
        dossier,
        ai_summary: None,
        generated_at: now_unix(),
    };
    if let Some(writer) = writer {
        let to_save = brief.clone();
        let _ = writer.write_low_labeled("save_meeting_brief", move |archive| {
            archive.save_meeting_brief(&to_save)
        });
    }
    Ok(brief)
}

fn format_date_short(ts: i64, now: DateTime<FixedOffset>) -> String {
    let Some(fmt) = crate::date_format::format_local(ts, now) else {
        return String::new();
    };
    fmt.relative.unwrap_or(fmt.medium)
}

fn format_relative_ago(ts: i64, now: DateTime<FixedOffset>) -> String {
    let delta_secs = now.timestamp() - ts;
    if delta_secs < 0 {
        return format_date_short(ts, now);
    }
    if delta_secs < 3_600 {
        let mins = (delta_secs / 60).max(1);
        return format!("{mins}m ago");
    }
    if delta_secs < 86_400 {
        return format!("{}h ago", delta_secs / 3_600);
    }
    let days = delta_secs / 86_400;
    if days < 30 {
        return format!("{days}d ago");
    }
    format_date_short(ts, now)
}

fn message_snapshot(msg: &BriefMessage, now: DateTime<FixedOffset>) -> Value {
    json!({
        "id": msg.id,
        "subject": msg.subject,
        "sender": msg.sender,
        "date": msg.date,
        "date_label": format_date_short(msg.date, now),
        "snippet": msg.snippet,
        "outbound": msg.outbound,
        "unread": msg.unread,
    })
}

fn attendee_snapshot(attendee: &AttendeeDossier, now: DateTime<FixedOffset>) -> Value {
    let last_contact_label = attendee
        .last_contact_at
        .map(|ts| format_relative_ago(ts, now))
        .unwrap_or_default();
    let recent: Vec<Value> = attendee
        .recent_messages
        .iter()
        .map(|m| message_snapshot(m, now))
        .collect();
    json!({
        "email": attendee.email,
        "name": attendee.name,
        "is_external": attendee.is_external,
        "is_organizer": attendee.is_organizer,
        "rsvp_status": attendee.rsvp_status,
        "sent_count": attendee.sent_count,
        "received_count": attendee.received_count,
        "total_count": attendee.sent_count.saturating_add(attendee.received_count),
        "last_contact_at": attendee.last_contact_at,
        "last_contact_label": last_contact_label,
        "first_time_contact": attendee.first_time_contact,
        "recent_messages": recent,
    })
}

fn brief_snapshot(brief: &MeetingBrief, now: DateTime<FixedOffset>) -> Value {
    let d = &brief.dossier;
    let attendees: Vec<Value> = d
        .attendees
        .iter()
        .map(|a| attendee_snapshot(a, now))
        .collect();
    let related_messages: Vec<Value> = d
        .related_messages
        .iter()
        .map(|m| message_snapshot(m, now))
        .collect();
    let open_loops: Vec<Value> = d
        .open_loops
        .iter()
        .map(|l| {
            json!({
                "message_id": l.message_id,
                "subject": l.subject,
                "counterparty": l.counterparty,
                "state": l.state,
                "last_at": l.last_at,
                "last_label": format_relative_ago(l.last_at, now),
            })
        })
        .collect();
    json!({
        "account": d.account,
        "calendar_id": d.calendar_id,
        "event_id": d.event_id,
        "event_etag": d.event_etag,
        "event_title": d.event_title,
        "event_start": d.event_start,
        "event_end": d.event_end,
        "location": d.location,
        "notes_preview": d.notes_preview,
        "attendees": attendees,
        "related_messages": related_messages,
        "open_loops": open_loops,
        "ai_summary": brief.ai_summary,
        "generated_at": brief.generated_at,
        "last_mail_id": brief.last_mail_id,
    })
}

fn push_bounded(out: &mut String, chunk: &str, max_bytes: usize) -> bool {
    if out.len() >= max_bytes {
        return false;
    }
    let remaining = max_bytes - out.len();
    if chunk.len() <= remaining {
        out.push_str(chunk);
        return true;
    }
    let mut end = remaining;
    while end > 0 && !chunk.is_char_boundary(end) {
        end -= 1;
    }
    out.push_str(&chunk[..end]);
    false
}

/// Format a bounded (<= 24 KiB) prompt from a Tier 1 local Meeting Brief
/// dossier ready to send to the ACP Assistant panel.
pub(super) fn build_ai_summary_prompt(brief: &MeetingBrief) -> String {
    const FOOTER: &str = "\n\nProduce a concise pre-meeting brief with:\n\
         1. Key context from recent correspondence\n\
         2. Open items, commitments, or unanswered questions\n\
         3. Suggested talking points for this meeting.\n";

    let body_budget = MAX_AI_SUMMARY_PROMPT_BYTES.saturating_sub(FOOTER.len());
    let mut out = String::with_capacity(body_budget.min(4096));
    let d = &brief.dossier;

    let mut add = |s: &str| push_bounded(&mut out, s, body_budget);
    let _ = add("Prepare a concise meeting brief from the local mail dossier below.\n\n");
    let _ = add(&format!("Meeting: {}\n", d.event_title));
    if !d.event_start.is_empty() {
        let span = if d.event_end.is_empty() {
            d.event_start.clone()
        } else {
            format!("{} – {}", d.event_start, d.event_end)
        };
        let _ = add(&format!("When: {span}\n"));
    }
    if !d.location.is_empty() {
        let _ = add(&format!("Location: {}\n", d.location));
    }
    if !d.notes_preview.is_empty() {
        let _ = add(&format!("Invite notes: {}\n", d.notes_preview));
    }

    if !d.attendees.is_empty() {
        let _ = add("\nAttendees:\n");
        for attendee in &d.attendees {
            let scope = if attendee.is_external {
                "External"
            } else {
                "Internal"
            };
            let org = if attendee.is_organizer {
                ", organizer"
            } else {
                ""
            };
            let total = attendee.sent_count.saturating_add(attendee.received_count);
            let history = if attendee.first_time_contact {
                "First meeting (no prior emails)".to_owned()
            } else {
                format!(
                    "{total} emails ({} sent, {} received)",
                    attendee.sent_count, attendee.received_count
                )
            };
            let display = if attendee.name.is_empty() {
                attendee.email.clone()
            } else {
                format!("{} <{}>", attendee.name, attendee.email)
            };
            if !add(&format!(
                "- {display} [{scope}{org}, rsvp: {}] — {history}\n",
                attendee.rsvp_status
            )) {
                break;
            }
            for msg in &attendee.recent_messages {
                let dir = if msg.outbound { "Sent" } else { "From" };
                let unread = if msg.unread { " [unread]" } else { "" };
                if !add(&format!(
                    "  * [#{id}] {dir}: {subj}{unread} — {snip}\n",
                    id = msg.id,
                    subj = msg.subject,
                    snip = msg.snippet,
                )) {
                    break;
                }
            }
        }
    }

    if !d.open_loops.is_empty() {
        let _ = add("\nOpen loops:\n");
        for item in &d.open_loops {
            if !add(&format!(
                "- [#{id}] ({state}) {cp}: {subj}\n",
                id = item.message_id,
                state = item.state,
                cp = item.counterparty,
                subj = item.subject,
            )) {
                break;
            }
        }
    }

    if !d.related_messages.is_empty() {
        let _ = add("\nRelated emails matching meeting title:\n");
        for msg in &d.related_messages {
            if !add(&format!(
                "- [#{id}] {sender}: {subj} — {snip}\n",
                id = msg.id,
                sender = msg.sender,
                subj = msg.subject,
                snip = msg.snippet,
            )) {
                break;
            }
        }
    }

    out.push_str(FOOTER);
    debug_assert!(out.len() <= MAX_AI_SUMMARY_PROMPT_BYTES);
    out
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        moonmail_store::meeting_briefs::{MeetingDossier, OpenLoop},
        tempfile::tempdir,
    };

    #[test]
    fn prompt_builder_formats_dossier_and_respects_24kib_cap() {
        let big_snippet = "é".repeat(10_000);
        let brief = MeetingBrief {
            dossier: MeetingDossier {
                account: "me@acme.com".into(),
                calendar_id: "primary".into(),
                event_id: "ev1".into(),
                event_etag: "\"v1\"".into(),
                event_title: "Apollo Renewal".into(),
                event_start: "2026-10-10 10:00 UTC".into(),
                event_end: "2026-10-10 11:00 UTC".into(),
                location: "Zoom".into(),
                notes_preview: "Discuss Q4 terms".into(),
                attendees: vec![AttendeeDossier {
                    email: "alice@partner.io".into(),
                    name: "Alice Chen".into(),
                    is_external: true,
                    is_organizer: true,
                    rsvp_status: "accepted".into(),
                    sent_count: 5,
                    received_count: 9,
                    last_contact_at: Some(1_760_000_000),
                    first_time_contact: false,
                    recent_messages: vec![BriefMessage {
                        id: 42,
                        subject: "Redlines".into(),
                        sender: "Alice Chen".into(),
                        date: 1_760_000_000,
                        snippet: big_snippet.clone(),
                        outbound: false,
                        unread: true,
                    }],
                }],
                related_messages: vec![BriefMessage {
                    id: 99,
                    subject: "Apollo pricing".into(),
                    sender: "Finance".into(),
                    date: 1_759_900_000,
                    snippet: big_snippet,
                    outbound: false,
                    unread: false,
                }],
                open_loops: vec![OpenLoop {
                    message_id: 42,
                    subject: "Redlines".into(),
                    counterparty: "alice@partner.io".into(),
                    state: "needs_reply".into(),
                    last_at: 1_760_000_000,
                }],
                last_mail_id: 99,
            },
            ai_summary: None,
            generated_at: 1_760_000_100,
            last_mail_id: 99,
        };
        let prompt = build_ai_summary_prompt(&brief);
        assert!(prompt.len() <= MAX_AI_SUMMARY_PROMPT_BYTES);
        assert!(prompt.contains("Apollo Renewal"));
        assert!(prompt.contains("Alice Chen <alice@partner.io>"));
        assert!(prompt.contains("Suggested talking points"));
    }

    #[test]
    fn background_brief_worker_loads_and_publishes_snapshot()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempdir()?;
        let _archive = Archive::open(dir.path())?;
        let mut state = MeetingBriefState::default();
        state.request_brief(
            dir.path().to_path_buf(),
            BriefRequest {
                account: "me@acme.com".into(),
                calendar_id: "primary".into(),
                event_id: "ev-bg".into(),
                event_etag: "\"1\"".into(),
                event_title: "Intro Call".into(),
                event_start: "2026-10-12 15:00 UTC".into(),
                event_end: "2026-10-12 15:30 UTC".into(),
                event_start_unix: Some(1_760_000_000),
                location: "Meet".into(),
                notes_preview: "Quick intro".into(),
                participants: vec![BriefParticipantInput {
                    email: "alex@outside.org".into(),
                    name: "Alex".into(),
                    rsvp_status: "accepted".into(),
                    is_organizer: true,
                    is_resource: false,
                }],
                own_addresses: vec!["me@acme.com".into()],
                force_refresh: false,
            },
        );
        assert!(state.loading);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.loading && std::time::Instant::now() < deadline {
            if state.poll_brief() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!state.loading);
        assert!(state.error.is_empty(), "unexpected error: {}", state.error);
        let snap = state.snapshot(chrono::Local::now().fixed_offset());
        assert_eq!(snap["loading"], false);
        assert_eq!(snap["brief"]["event_id"], "ev-bg");
        assert_eq!(snap["brief"]["attendees"][0]["email"], "alex@outside.org");
        assert_eq!(snap["brief"]["attendees"][0]["first_time_contact"], true);
        assert!(snap["summary_prompt"].is_null());

        let prepared = state
            .prepare_summary_prompt(Some(7))
            .ok_or_else(|| anyhow::anyhow!("summary prompt prepared"))?;
        assert!(prepared.len() <= MAX_AI_SUMMARY_PROMPT_BYTES);
        assert!(prepared.contains("Intro Call"));
        let snap = state.snapshot(chrono::Local::now().fixed_offset());
        assert_eq!(snap["summary_prompt"]["n"], 1);
        assert_eq!(snap["summary_prompt"]["request_seq"], 7);
        assert_eq!(snap["summary_prompt"]["by"], "Meeting Brief");
        assert!(
            snap["summary_prompt"]["text"]
                .as_str()
                .is_some_and(|t| t.contains("alex@outside.org"))
        );
        Ok(())
    }

    #[test]
    fn calendar_click_auto_loads_meeting_brief_and_summarize_prefills_assistant()
    -> anyhow::Result<()> {
        use {
            crate::provider::{
                Mail,
                tests::{data, ui_workspace},
            },
            anyhow::Context,
        };

        let root = tempdir()?;
        let folder = tempdir()?;
        std::fs::write(
            folder.path().join("studio.ics"),
            include_bytes!("../../../fixtures/caldav/studio.ics"),
        )?;
        let mut mail = Mail::new(root.path().to_owned(), true);
        mail.initialize()?;
        mail.handle(data(json!({
            "action": "calendar_attach",
            "paths": [folder.path()],
            "anchor": "2026-11-25"
        })))?;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while mail.calendar_slot.with(|cal| cal.view.is_none()) {
            mail.poll_calendar_folder()?;
            anyhow::ensure!(std::time::Instant::now() < until, "Calendar load timed out");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        let snap = mail.snapshot()?;
        let revision = snap["calendar"]["revision"]
            .as_str()
            .context("calendar revision")?
            .to_owned();
        let drawings_index = snap["calendar"]["events"]
            .as_array()
            .context("events")?
            .iter()
            .position(|e| e["title"] == "Drawings review")
            .context("Drawings review")?
            + 1;
        let event_key = format!("{revision}/{drawings_index}");

        let mut workspace = ui_workspace()?;
        workspace.set_host("mail", data(snap));
        workspace.send("shell", "shell", "calendars".into());
        workspace.take_outbox();

        // Clicking a calendar event automatically emits `meeting_brief_load`.
        workspace.send("shell", "shell", data(json!({"calendar_event": event_key})));
        let load_msg = workspace
            .take_outbox()
            .into_iter()
            .find(|(provider, _, msg)| {
                provider == "mail"
                    && msg.get("action").and_then(Data::as_str) == Some("meeting_brief_load")
            })
            .map(|(_, _, msg)| msg)
            .context("clicking a calendar event must automatically emit meeting_brief_load")?;

        // `Mail::handle` resolves `calendar_event` and assembles the dossier in the background.
        mail.handle(load_msg)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while mail.meeting_brief.loading && std::time::Instant::now() < deadline {
            if mail.meeting_brief.poll_brief() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!mail.meeting_brief.loading);
        assert_eq!(
            mail.meeting_brief
                .current
                .as_ref()
                .map(|b| b.dossier.event_title.as_str()),
            Some("Drawings review")
        );
        workspace.set_host("mail", data(mail.snapshot()?));
        workspace.take_outbox();

        // Clicking "Summarize with Assistant" opens Assistant and stages the bounded brief prompt.
        workspace.send(
            "shell",
            "shell",
            data(json!({
                "action": "meeting_brief_summarize",
                "event_id": mail.meeting_brief.current.as_ref().map(|b| b.dossier.event_id.as_str()).unwrap_or_default(),
            })),
        );
        let summarize_msg = workspace
            .take_outbox()
            .into_iter()
            .find(|(provider, _, msg)| {
                provider == "mail"
                    && msg.get("action").and_then(Data::as_str) == Some("meeting_brief_summarize")
            })
            .map(|(_, _, msg)| msg)
            .context("meeting_brief_summarize forwarded to provider:mail")?;
        mail.handle(summarize_msg)?;
        let after_summarize = mail.snapshot()?;
        let staged_text = after_summarize["meeting_brief"]["summary_prompt"]["text"]
            .as_str()
            .context("summary_prompt staged in snapshot")?;
        assert!(staged_text.len() <= MAX_AI_SUMMARY_PROMPT_BYTES);
        assert!(staged_text.contains("Drawings review"));

        workspace.set_host("mail", data(after_summarize));
        let chat_view = format!(
            "{:?}",
            workspace
                .slot("mail-agent/agent-chat#mail-assistant-1")
                .context("Missing agent-chat#mail-assistant-1")?
                .view()
                .context("Missing agent-chat view")?
                .snapshot()
                .tree
        );
        assert!(
            chat_view
                .contains("Prepare a concise meeting brief from the local mail dossier below.")
                && chat_view.contains("Meeting: Drawings review"),
            "Assistant composer should be pre-filled with the meeting brief prompt: {chat_view}"
        );
        let suggested_view = format!(
            "{:?}",
            workspace
                .slot("mail-agent/agent-chat#mail-assistant-1/chat-suggested#suggested-1")
                .context("Missing chat-suggested#suggested-1")?
                .view()
                .context("Missing chat-suggested view")?
                .snapshot()
                .tree
        );
        assert!(
            suggested_view.contains("Suggested by Meeting Brief"),
            "chat-suggested should attribute the prompt to Meeting Brief: {suggested_view}"
        );

        // Starting a new chat must NOT re-inject the previous brief prompt.
        workspace.send("shell", "mail-agent", "new".into());
        let fresh_view = format!(
            "{:?}",
            workspace
                .slot("mail-agent/agent-chat#mail-assistant-2")
                .context("Missing agent-chat#mail-assistant-2")?
                .view()
                .context("Missing fresh agent-chat view")?
                .snapshot()
                .tree
        );
        assert!(
            !fresh_view.contains("Prepare a concise meeting brief")
                && !fresh_view.contains("suggested-1"),
            "New chat must start clean without re-injecting old meeting brief prompt: {fresh_view}"
        );
        Ok(())
    }
}
