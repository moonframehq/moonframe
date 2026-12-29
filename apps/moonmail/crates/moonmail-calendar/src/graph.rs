//! Blocking Microsoft Graph calendar adapter (`/me/calendars`,
//! `/me/calendars/{id}/calendarView/delta`, and event mutations behind
//! [`WriteAccess`]).
use {
    crate::{
        Calendar, CalendarApi, Error, Event, Invitation, Participant, RsvpStatus, Window,
        event::{sanitize_location, sanitize_notes_preview, upsert_participant},
        http, windows_tz,
    },
    chrono::{DateTime, Utc},
    moonmail_network::{BlockedError, Service, WriteAccess},
    reqwest::{
        Method, StatusCode,
        blocking::{Client, RequestBuilder, Response},
    },
    secrecy::{ExposeSecret, SecretString},
    serde::Deserialize,
    serde_json::{Value, json},
    std::time::{Duration, Instant},
    url::Url,
};

const GRAPH_BASE: &str = "https://graph.microsoft.com/v1.0/";
const PREFER_IMMUTABLE: &str = "IdType=\"ImmutableId\"";
const PREFER_DELTA: &str = "IdType=\"ImmutableId\", odata.maxpagesize=50";
const MAX_PAGES: usize = 128;
const DEFAULT_MAX_RETRIES: u8 = 3;
const DEFAULT_MAX_RETRY_SLEEP: Duration = Duration::from_secs(30);

/// Result of syncing a Microsoft Graph calendar via `calendarView/delta`.
#[derive(Clone, Debug, PartialEq)]
pub struct DeltaPage {
    pub events: Vec<Event>,
    pub removed: Vec<String>,
    pub delta_link: String,
}

/// Partial update fields for `PATCH /me/calendars/{id}/events/{eventId}`.
#[derive(Clone, Debug, Default)]
pub struct EventPatch {
    pub title: Option<String>,
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub location: Option<String>,
    pub body: Option<String>,
    pub attendees: Option<Vec<String>>,
}

/// RSVP action for a Microsoft Graph calendar invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rsvp {
    Accept,
    Decline,
    Tentative,
}

impl Rsvp {
    fn action_segment(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Decline => "decline",
            Self::Tentative => "tentativelyAccept",
        }
    }
}

pub struct Graph {
    client: Client,
    base: Url,
    email: String,
    token: SecretString,
    max_retries: u8,
    max_retry_sleep: Duration,
}

impl Graph {
    pub fn new(email: impl Into<String>, token: SecretString) -> Result<Self, Error> {
        Self::with_base_url(GRAPH_BASE, email, token)
    }

    /// Connect to a caller-provided endpoint (`https://`, or `http://127.0.0.1`
    /// for offline tests).
    pub fn with_base_url(
        base_url: &str,
        email: impl Into<String>,
        token: SecretString,
    ) -> Result<Self, Error> {
        let mut base = Url::parse(base_url)?;
        let local = base.scheme() == "http" && base.host_str() == Some("127.0.0.1");
        if !(base.scheme() == "https" || local)
            || !base.username().is_empty()
            || base.password().is_some()
            || base.fragment().is_some()
        {
            return Err(Error::Invalid("Invalid Microsoft Graph calendar URL"));
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Ok(Self {
            client: http::client()?,
            base,
            email: email.into(),
            token,
            max_retries: DEFAULT_MAX_RETRIES,
            max_retry_sleep: DEFAULT_MAX_RETRY_SLEEP,
        })
    }

    pub fn with_retry_policy(mut self, max_retries: u8, max_retry_sleep: Duration) -> Self {
        self.max_retries = max_retries;
        self.max_retry_sleep = max_retry_sleep;
        self
    }

    fn url(&self, segments: &[&str]) -> Result<Url, Error> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| Error::Invalid("Invalid Graph calendar endpoint"))?
            .pop_if_empty()
            .extend(segments);
        Ok(url)
    }

    fn resolve_link(&self, link: &str) -> Result<Url, Error> {
        let url = self.base.join(link)?;
        if url.origin() != self.base.origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(Error::Invalid(
                "Microsoft Graph calendar link changed origin",
            ));
        }
        Ok(url)
    }

    /// Raw HTTP dispatch stays private to this module; all mutating callers
    /// require `&WriteAccess`.
    fn send_with_retry(&self, build: impl Fn() -> RequestBuilder) -> Result<String, Error> {
        let mut attempt = 0u8;
        loop {
            let response = build().bearer_auth(self.token.expose_secret()).send()?;
            match classify_response(response) {
                Ok(text) => return Ok(text),
                Err(Error::Throttled(retry_after)) if attempt < self.max_retries => {
                    let wait = Duration::from_secs(retry_after.unwrap_or(1 << attempt));
                    if wait > self.max_retry_sleep {
                        return Err(Error::Throttled(Some(wait.as_secs())));
                    }
                    attempt += 1;
                    let deadline = Instant::now() + wait;
                    while Instant::now() < deadline {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        std::thread::sleep(remaining.min(Duration::from_millis(50)));
                    }
                },
                Err(other) => return Err(other),
            }
        }
    }

    /// Incremental or initial delta query over `/me/calendars/{id}/calendarView/delta`.
    /// Returns [`Error::CursorExpired`] on HTTP 410 or `syncStateNotFound`.
    pub fn calendar_view_delta(
        &self,
        calendar_id: &str,
        window: &Window,
        delta_link: Option<&str>,
    ) -> Result<DeltaPage, Error> {
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            value: Vec<GraphEvent>,
            #[serde(rename = "@odata.nextLink")]
            next_link: Option<String>,
            #[serde(rename = "@odata.deltaLink")]
            delta_link: Option<String>,
        }
        let mut next = match delta_link {
            Some(link) => Some(self.resolve_link(link)?),
            None => {
                let mut url =
                    self.url(&["me", "calendars", calendar_id, "calendarView", "delta"])?;
                url.query_pairs_mut()
                    .append_pair("startDateTime", &format!("{}T00:00:00Z", window.start))
                    .append_pair("endDateTime", &format!("{}T00:00:00Z", window.end));
                Some(url)
            },
        };
        let mut events = Vec::new();
        let mut removed = Vec::new();
        let mut new_delta_link = None;
        for _ in 0..MAX_PAGES {
            let Some(url) = next.take() else {
                break;
            };
            let text = self.send_with_retry(|| {
                self.client
                    .request(Method::GET, url.clone())
                    .header("Prefer", PREFER_DELTA)
            })?;
            let page: Page = serde_json::from_str(&text)?;
            for item in page.value {
                if item.removed.is_some() || item.is_cancelled.unwrap_or(false) {
                    removed.push(item.id);
                } else {
                    events.push(item.into_event(&self.email));
                }
            }
            if let Some(link) = page.next_link {
                next = Some(self.resolve_link(&link)?);
            } else {
                new_delta_link = page.delta_link;
                break;
            }
        }
        if next.is_some() {
            return Err(Error::Invalid("Calendar delta exceeds page limit"));
        }
        let delta_link =
            new_delta_link.ok_or(Error::Invalid("Calendar delta missing @odata.deltaLink"))?;
        let _ = self.resolve_link(&delta_link)?;
        Ok(DeltaPage {
            events,
            removed,
            delta_link,
        })
    }

    pub fn create_event(
        &self,
        _access: &WriteAccess,
        calendar: &Calendar,
        invite: &Invitation,
    ) -> Result<Event, Error> {
        let url = self.url(&["me", "calendars", &calendar.id, "events"])?;
        let body = json!({
            "subject": invite.title(),
            "start": {
                "dateTime": invite.start().format("%Y-%m-%dT%H:%M:%S").to_string(),
                "timeZone": "UTC",
            },
            "end": {
                "dateTime": invite.end().format("%Y-%m-%dT%H:%M:%S").to_string(),
                "timeZone": "UTC",
            },
            "attendees": [{
                "emailAddress": { "address": invite.guest() },
                "type": "required",
            }],
            "transactionId": invite.uid(),
        });
        let text = self.send_with_retry(|| {
            self.client
                .request(Method::POST, url.clone())
                .header("Prefer", PREFER_IMMUTABLE)
                .json(&body)
        })?;
        let created: GraphEvent = serde_json::from_str(&text)?;
        Ok(created.into_event(&self.email))
    }

    pub fn update_event(
        &self,
        _access: &WriteAccess,
        calendar: &Calendar,
        event_id: &str,
        etag: &str,
        patch: &EventPatch,
    ) -> Result<Event, Error> {
        let url = self.url(&["me", "calendars", &calendar.id, "events", event_id])?;
        let mut map = serde_json::Map::new();
        if let Some(title) = &patch.title {
            map.insert("subject".into(), json!(title));
        }
        if let Some(start) = &patch.start {
            map.insert(
                "start".into(),
                json!({
                    "dateTime": start.format("%Y-%m-%dT%H:%M:%S").to_string(),
                    "timeZone": "UTC",
                }),
            );
        }
        if let Some(end) = &patch.end {
            map.insert(
                "end".into(),
                json!({
                    "dateTime": end.format("%Y-%m-%dT%H:%M:%S").to_string(),
                    "timeZone": "UTC",
                }),
            );
        }
        if let Some(location) = &patch.location {
            map.insert("location".into(), json!({ "displayName": location }));
        }
        if let Some(body) = &patch.body {
            map.insert(
                "body".into(),
                json!({ "contentType": "Text", "content": body }),
            );
        }
        if let Some(attendees) = &patch.attendees {
            let list: Vec<Value> = attendees
                .iter()
                .map(|addr| {
                    json!({
                        "emailAddress": { "address": addr },
                        "type": "required",
                    })
                })
                .collect();
            map.insert("attendees".into(), Value::Array(list));
        }
        let body = Value::Object(map);
        let text = self.send_with_retry(|| {
            let mut req = self
                .client
                .request(Method::PATCH, url.clone())
                .header("Prefer", PREFER_IMMUTABLE)
                .json(&body);
            if !etag.is_empty() {
                req = req.header("If-Match", etag);
            }
            req
        })?;
        let updated: GraphEvent = serde_json::from_str(&text)?;
        Ok(updated.into_event(&self.email))
    }

    pub fn delete_event(
        &self,
        _access: &WriteAccess,
        calendar: &Calendar,
        event_id: &str,
        etag: &str,
    ) -> Result<(), Error> {
        let url = self.url(&["me", "calendars", &calendar.id, "events", event_id])?;
        let _ = self.send_with_retry(|| {
            let mut req = self
                .client
                .request(Method::DELETE, url.clone())
                .header("Prefer", PREFER_IMMUTABLE);
            if !etag.is_empty() {
                req = req.header("If-Match", etag);
            }
            req
        })?;
        Ok(())
    }

    pub fn rsvp(
        &self,
        _access: &WriteAccess,
        calendar: &Calendar,
        event_id: &str,
        response: Rsvp,
        comment: Option<&str>,
        send_response: bool,
    ) -> Result<(), Error> {
        let url = self.url(&[
            "me",
            "calendars",
            &calendar.id,
            "events",
            event_id,
            response.action_segment(),
        ])?;
        let mut body = json!({ "sendResponse": send_response });
        if let Some(text) = comment {
            body["comment"] = json!(text);
        }
        let _ = self.send_with_retry(|| {
            self.client
                .request(Method::POST, url.clone())
                .header("Prefer", PREFER_IMMUTABLE)
                .json(&body)
        })?;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphDateTime {
    date_time: String,
    #[serde(default)]
    time_zone: String,
}

#[derive(Deserialize)]
struct EmailAddress {
    address: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ResponseStatus {
    response: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphOrganizer {
    email_address: Option<EmailAddress>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphLocation {
    display_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphBody {
    content: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphAttendee {
    email_address: Option<EmailAddress>,
    status: Option<ResponseStatus>,
    #[serde(rename = "type", default)]
    attendee_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphEvent {
    id: String,
    #[serde(rename = "@odata.etag", default)]
    etag: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    start: Option<GraphDateTime>,
    #[serde(default)]
    end: Option<GraphDateTime>,
    #[serde(default)]
    is_all_day: Option<bool>,
    #[serde(default)]
    is_cancelled: Option<bool>,
    #[serde(default)]
    organizer: Option<GraphOrganizer>,
    #[serde(default)]
    location: Option<GraphLocation>,
    #[serde(default)]
    body_preview: Option<String>,
    #[serde(default)]
    body: Option<GraphBody>,
    #[serde(default)]
    attendees: Option<Vec<GraphAttendee>>,
    #[serde(default)]
    response_status: Option<ResponseStatus>,
    #[serde(default)]
    series_master_id: Option<String>,
    #[serde(rename = "@removed", default)]
    removed: Option<Value>,
}

fn graph_rsvp(response: Option<&str>) -> RsvpStatus {
    match response.unwrap_or_default().to_ascii_lowercase().as_str() {
        "accepted" | "organizer" => RsvpStatus::Accepted,
        "tentativelyaccepted" => RsvpStatus::Tentative,
        "declined" => RsvpStatus::Declined,
        "notresponded" | "none" => RsvpStatus::NeedsAction,
        _ => RsvpStatus::Unknown,
    }
}

impl GraphEvent {
    fn into_event(self, own_email: &str) -> Event {
        let all_day = self.is_all_day.unwrap_or(false);
        let format_dt = |dt: Option<GraphDateTime>| {
            dt.map(|d| windows_tz::format_graph_datetime(&d.date_time, &d.time_zone, all_day))
                .unwrap_or_default()
        };
        let attendees = self.attendees.unwrap_or_default();
        let accepted_guests: Vec<String> = attendees
            .iter()
            .filter(|a| {
                a.status
                    .as_ref()
                    .and_then(|s| s.response.as_deref())
                    .is_some_and(|r| r.eq_ignore_ascii_case("accepted"))
            })
            .filter_map(|a| a.email_address.as_ref()?.address.clone())
            .collect();
        let mut participants = Vec::new();
        if let Some(org) = self.organizer.and_then(|o| o.email_address)
            && let Some(email) = org.address
        {
            upsert_participant(
                &mut participants,
                Participant {
                    email,
                    name: org.name.unwrap_or_default(),
                    status: RsvpStatus::Unknown,
                    is_organizer: true,
                    is_resource: false,
                },
            );
        }
        let own_from_attendees = attendees.iter().find_map(|a| {
            let addr = a.email_address.as_ref()?.address.as_deref()?;
            if !addr.eq_ignore_ascii_case(own_email) {
                return None;
            }
            let status = a
                .status
                .as_ref()
                .and_then(|s| s.response.as_deref())
                .unwrap_or("");
            Some((
                addr.to_owned(),
                matches!(
                    status.to_ascii_lowercase().as_str(),
                    "notresponded" | "none" | ""
                ),
            ))
        });
        for attendee in attendees {
            let Some(addr) = attendee.email_address else {
                continue;
            };
            let Some(email) = addr.address else {
                continue;
            };
            let status = graph_rsvp(attendee.status.as_ref().and_then(|s| s.response.as_deref()));
            let is_resource = attendee
                .attendee_type
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case("resource"));
            upsert_participant(
                &mut participants,
                Participant {
                    email,
                    name: addr.name.unwrap_or_default(),
                    status,
                    is_organizer: false,
                    is_resource,
                },
            );
        }
        let top_pending = self
            .response_status
            .as_ref()
            .and_then(|s| s.response.as_deref())
            .is_some_and(|r| r.eq_ignore_ascii_case("notResponded"));
        let (own_attendee, pending) = match own_from_attendees {
            Some((addr, is_pending)) => (addr, is_pending),
            None if top_pending => (own_email.to_owned(), true),
            None => (String::new(), false),
        };
        let location = self
            .location
            .and_then(|l| l.display_name)
            .as_deref()
            .map(sanitize_location)
            .unwrap_or_default();
        let raw_notes = self
            .body_preview
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.body.and_then(|b| b.content));
        let notes_preview = raw_notes
            .as_deref()
            .map(sanitize_notes_preview)
            .unwrap_or_default();
        Event {
            id: self.id,
            etag: self.etag.unwrap_or_default(),
            recurrence_id: self.series_master_id.unwrap_or_default(),
            title: self
                .subject
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "(Untitled event)".into()),
            start: format_dt(self.start),
            end: format_dt(self.end),
            pending,
            accepted_guests,
            participants,
            location,
            notes_preview,
            own_attendee,
        }
    }
}

impl CalendarApi for Graph {
    type Error = Error;

    fn calendars(&self) -> Result<Vec<Calendar>, Error> {
        #[derive(Deserialize)]
        struct Row {
            id: String,
            name: String,
        }
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            value: Vec<Row>,
            #[serde(rename = "@odata.nextLink")]
            next_link: Option<String>,
        }
        let mut next = Some(self.url(&["me", "calendars"])?);
        let mut out = Vec::new();
        for _ in 0..MAX_PAGES {
            let Some(url) = next.take() else {
                return Ok(out);
            };
            let text = self.send_with_retry(|| {
                self.client
                    .request(Method::GET, url.clone())
                    .header("Prefer", PREFER_IMMUTABLE)
            })?;
            let page: Page = serde_json::from_str(&text)?;
            out.extend(page.value.into_iter().map(|r| Calendar {
                id: r.id,
                name: r.name,
            }));
            if let Some(link) = page.next_link {
                next = Some(self.resolve_link(&link)?);
            }
        }
        Err(Error::Invalid("Calendar listing exceeds page limit"))
    }

    fn events(&self, calendar: &Calendar, window: &Window) -> Result<Vec<Event>, Error> {
        Ok(self.calendar_view_delta(&calendar.id, window, None)?.events)
    }

    fn invite(
        &self,
        access: &WriteAccess,
        calendar: &Calendar,
        invite: &Invitation,
    ) -> Result<(), Error> {
        self.create_event(access, calendar, invite)?;
        Ok(())
    }

    fn accept(
        &self,
        access: &WriteAccess,
        calendar: &Calendar,
        event: &Event,
    ) -> Result<(), Error> {
        if !event.pending {
            return Err(Error::Invalid("Refresh the pending invitation"));
        }
        self.rsvp(access, calendar, &event.id, Rsvp::Accept, None, true)
    }
}

fn classify_response(response: Response) -> Result<String, Error> {
    let status = response.status();
    if status.is_success() {
        return http::body(response);
    }
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    let text = http::body(response).unwrap_or_default();
    let code = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().map(str::to_owned));
    if status == StatusCode::GONE
        || code.as_deref().is_some_and(|c| {
            c.eq_ignore_ascii_case("syncStateNotFound")
                || c.eq_ignore_ascii_case("syncStateInvalid")
        })
    {
        return Err(Error::CursorExpired);
    }
    if matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Err(Error::Throttled(retry_after));
    }
    if status == StatusCode::FORBIDDEN {
        return Err(Error::Blocked(BlockedError::admin_consent(
            Service::Calendar,
            None,
        )));
    }
    Err(Error::Status(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_event_populates_participants_resources_location_and_notes()
    -> Result<(), Box<dyn std::error::Error>> {
        let preview = format!("Kickoff\x00 notes {}", "z".repeat(2500));
        let raw: GraphEvent = serde_json::from_value(json!({
            "id": "g1",
            "@odata.etag": "W/\"1\"",
            "subject": "Design Review",
            "start": { "dateTime": "2026-10-15T10:00:00", "timeZone": "UTC" },
            "end": { "dateTime": "2026-10-15T11:00:00", "timeZone": "UTC" },
            "location": { "displayName": "Teams Meeting" },
            "bodyPreview": preview,
            "organizer": { "emailAddress": { "address": "alice@partner.io", "name": "Alice" } },
            "attendees": [
                { "emailAddress": { "address": "alice@partner.io" }, "status": { "response": "organizer" }, "type": "required" },
                { "emailAddress": { "address": "bob@acme.com", "name": "Bob" }, "status": { "response": "tentativelyAccepted" }, "type": "optional" },
                { "emailAddress": { "address": "room@acme.com", "name": "Room 1" }, "status": { "response": "accepted" }, "type": "resource" },
                { "emailAddress": { "address": "me@acme.com" }, "status": { "response": "notResponded" }, "type": "required" }
            ]
        }))?;
        let event = raw.into_event("me@acme.com");
        assert!(event.pending);
        assert_eq!(event.location, "Teams Meeting");
        assert_eq!(
            event.notes_preview.chars().count(),
            crate::event::MAX_NOTES_PREVIEW_CHARS
        );
        assert!(!event.notes_preview.chars().any(char::is_control));
        assert_eq!(event.participants.len(), 4);

        let alice = event
            .participants
            .iter()
            .find(|p| p.email == "alice@partner.io")
            .ok_or("missing alice")?;
        assert!(alice.is_organizer);
        assert_eq!(alice.status, RsvpStatus::Accepted);

        let bob = event
            .participants
            .iter()
            .find(|p| p.email == "bob@acme.com")
            .ok_or("missing bob")?;
        assert_eq!(bob.status, RsvpStatus::Tentative);

        let room = event
            .participants
            .iter()
            .find(|p| p.email == "room@acme.com")
            .ok_or("missing room")?;
        assert!(room.is_resource);
        Ok(())
    }
}
