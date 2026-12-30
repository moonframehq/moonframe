use {
    crate::{
        Calendar, CalendarApi, Error, Event, Invitation, Participant, RsvpStatus, Window,
        event::{sanitize_location, sanitize_notes_preview, upsert_participant},
        http,
    },
    moonmail_network::WriteAccess,
    reqwest::{
        Method,
        blocking::{Client, RequestBuilder},
    },
    secrecy::{ExposeSecret, SecretString},
    serde::Deserialize,
    serde_json::{Value, json},
    url::Url,
};
pub struct Google {
    client: Client,
    base: Url,
    token: SecretString,
}
impl Google {
    pub fn new(token: SecretString) -> Result<Self, Error> {
        Ok(Self {
            client: http::client()?,
            base: Url::parse("https://www.googleapis.com/calendar/v3/")?,
            token,
        })
    }
    pub fn verify_account(&self, email: &str) -> Result<(), Error> {
        #[derive(Deserialize)]
        struct Primary {
            id: String,
        }
        let url = self.url(&["users", "me", "calendarList", "primary"])?;
        let primary: Primary = serde_json::from_str(&http::read(self.request(Method::GET, url))?)?;
        if !primary.id.eq_ignore_ascii_case(email) {
            return Err(Error::Invalid(
                "Sign in to Google with the selected account's primary calendar address",
            ));
        }
        Ok(())
    }
    fn url(&self, path: &[&str]) -> Result<Url, Error> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| Error::Invalid("Invalid API endpoint"))?
            .pop_if_empty()
            .extend(path);
        Ok(url)
    }
    fn request(&self, method: Method, url: Url) -> RequestBuilder {
        self.client
            .request(method, url)
            .bearer_auth(self.token.expose_secret())
    }
    fn list<T: serde::de::DeserializeOwned>(&self, url: Url) -> Result<Vec<T>, Error> {
        #[derive(Deserialize)]
        struct Page<T> {
            items: Option<Vec<T>>,
            #[serde(rename = "nextPageToken")]
            next: Option<String>,
        }
        let mut token = None;
        let mut items = Vec::new();
        for _ in 0..32 {
            let mut request = self
                .request(Method::GET, url.clone())
                .query(&[("maxResults", "250")]);
            if let Some(token) = token {
                request = request.query(&[("pageToken", token)])
            }
            let page: Page<T> = serde_json::from_str(&http::read(request)?)?;
            items.extend(page.items.unwrap_or_default());
            token = page.next;
            if token.is_none() {
                return Ok(items);
            }
        }
        Err(Error::Invalid("Calendar listing exceeds page limit"))
    }
}
#[derive(Deserialize)]
struct Entry {
    id: String,
    summary: Option<String>,
    etag: String,
    start: Option<Value>,
    end: Option<Value>,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    organizer: Option<Organizer>,
    attendees: Option<Vec<Guest>>,
    status: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Organizer {
    email: Option<String>,
    display_name: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Guest {
    email: Option<String>,
    display_name: Option<String>,
    response_status: Option<String>,
    #[serde(default)]
    organizer: bool,
    #[serde(default)]
    resource: bool,
    #[serde(rename = "self", default)]
    own: bool,
}

fn google_rsvp(status: Option<&str>) -> RsvpStatus {
    match status.unwrap_or_default() {
        "accepted" => RsvpStatus::Accepted,
        "tentative" => RsvpStatus::Tentative,
        "declined" => RsvpStatus::Declined,
        "needsAction" => RsvpStatus::NeedsAction,
        _ => RsvpStatus::Unknown,
    }
}

impl Entry {
    fn into_event(self) -> Event {
        let attendees = self.attendees.unwrap_or_default();
        let accepted_guests = attendees
            .iter()
            .filter(|g| g.response_status.as_deref() == Some("accepted"))
            .filter_map(|g| g.email.clone())
            .collect();
        let mut participants = Vec::new();
        if let Some(org) = self.organizer
            && let Some(email) = org.email
        {
            upsert_participant(
                &mut participants,
                Participant {
                    email,
                    name: org.display_name.unwrap_or_default(),
                    status: RsvpStatus::Unknown,
                    is_organizer: true,
                    is_resource: false,
                },
            );
        }
        let mut own_pending = None;
        for guest in attendees {
            if guest.own
                && guest.response_status.as_deref() == Some("needsAction")
                && own_pending.is_none()
            {
                own_pending = guest.email.clone();
            }
            if let Some(email) = guest.email {
                upsert_participant(
                    &mut participants,
                    Participant {
                        email,
                        name: guest.display_name.unwrap_or_default(),
                        status: google_rsvp(guest.response_status.as_deref()),
                        is_organizer: guest.organizer,
                        is_resource: guest.resource,
                    },
                );
            }
        }
        let date = |v: &Option<Value>| {
            v.as_ref()
                .and_then(|s| s.get("dateTime").or_else(|| s.get("date")))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Event {
            recurrence_id: String::new(),
            id: self.id,
            title: self.summary.unwrap_or_else(|| "(Untitled event)".into()),
            start: date(&self.start),
            end: date(&self.end),
            etag: self.etag,
            pending: own_pending.is_some(),
            own_attendee: own_pending.unwrap_or_default(),
            accepted_guests,
            participants,
            location: self
                .location
                .as_deref()
                .map(sanitize_location)
                .unwrap_or_default(),
            notes_preview: self
                .description
                .as_deref()
                .map(sanitize_notes_preview)
                .unwrap_or_default(),
        }
    }
}
impl CalendarApi for Google {
    type Error = Error;
    fn calendars(&self) -> Result<Vec<Calendar>, Error> {
        #[derive(Deserialize)]
        struct Row {
            id: String,
            summary: String,
        }
        Ok(self
            .list::<Row>(self.url(&["users", "me", "calendarList"])?)?
            .into_iter()
            .map(|r| Calendar {
                id: r.id,
                name: r.summary,
            })
            .collect())
    }
    fn events(&self, c: &Calendar, w: &Window) -> Result<Vec<Event>, Error> {
        let mut url = self.url(&["calendars", &c.id, "events"])?;
        url.query_pairs_mut()
            .append_pair("timeMin", &format!("{}T00:00:00Z", w.start))
            .append_pair("timeMax", &format!("{}T00:00:00Z", w.end))
            .append_pair("singleEvents", "true")
            .append_pair("timeZone", "UTC");
        Ok(self
            .list::<Entry>(url)?
            .into_iter()
            .filter(|r| r.status.as_deref() != Some("cancelled"))
            .map(Entry::into_event)
            .collect())
    }
    fn invite(&self, _access: &WriteAccess, c: &Calendar, i: &Invitation) -> Result<(), Error> {
        let url = self.url(&["calendars", &c.id, "events"])?;
        let body = json!({
            "id":i.uid, "summary":i.title,
            "start":{"dateTime":i.start.to_rfc3339()},
            "end":{"dateTime":i.end.to_rfc3339()},
            "attendees":[{"email":i.guest}],
        });
        http::read(
            self.request(Method::POST, url)
                .query(&[("sendUpdates", "all")])
                .json(&body),
        )?;
        Ok(())
    }
    fn accept(&self, _access: &WriteAccess, c: &Calendar, e: &Event) -> Result<(), Error> {
        if !e.pending || e.own_attendee.is_empty() || e.etag.is_empty() {
            return Err(Error::Invalid("Refresh the pending invitation"));
        }
        let url = self.url(&["calendars", &c.id, "events", &e.id])?;
        let reply = json!({
            "attendeesOmitted":true,
            "attendees":[{"email":e.own_attendee,"responseStatus":"accepted"}],
        });
        http::read(
            self.request(Method::PATCH, url)
                .query(&[("sendUpdates", "all")])
                .header("If-Match", &e.etag)
                .json(&reply),
        )?;
        Ok(())
    }
}

// A read-only build sends no guest update; see `http::tests`.
#[cfg(test)]
mod entry_tests {
    use super::*;

    #[test]
    fn google_entry_populates_participants_location_and_bounded_notes()
    -> Result<(), Box<dyn std::error::Error>> {
        let description = format!("Notes:\n\x01{}", "a".repeat(3000));
        let entry: Entry = serde_json::from_value(json!({
            "id": "ev1",
            "summary": "Partner Sync",
            "etag": "\"e1\"",
            "start": { "dateTime": "2026-10-12T14:00:00Z" },
            "end": { "dateTime": "2026-10-12T15:00:00Z" },
            "location": "Zoom\nRoom 2",
            "description": description,
            "organizer": { "email": "alice@partner.io", "displayName": "Alice Chen" },
            "attendees": [
                { "email": "alice@partner.io", "responseStatus": "accepted", "organizer": true },
                { "email": "bob@acme.com", "displayName": "Bob", "responseStatus": "tentative" },
                { "email": "carol@partner.io", "responseStatus": "declined" },
                { "email": "conf@resource.calendar.google.com", "displayName": "Conf 1", "resource": true, "responseStatus": "accepted" },
                { "email": "me@acme.com", "self": true, "responseStatus": "needsAction" }
            ]
        }))?;
        let event = entry.into_event();
        assert!(event.pending);
        assert_eq!(event.own_attendee, "me@acme.com");
        assert_eq!(event.location, "Zoom Room 2");
        assert_eq!(
            event.notes_preview.chars().count(),
            crate::event::MAX_NOTES_PREVIEW_CHARS
        );
        assert!(!event.notes_preview.chars().any(char::is_control));
        assert_eq!(event.participants.len(), 5);
        assert!(
            event
                .accepted_guests
                .contains(&"alice@partner.io".to_owned())
        );

        let alice = event
            .participants
            .iter()
            .find(|p| p.email == "alice@partner.io")
            .ok_or("missing alice")?;
        assert!(alice.is_organizer);
        assert_eq!(alice.name, "Alice Chen");
        assert_eq!(alice.status, RsvpStatus::Accepted);

        let room = event
            .participants
            .iter()
            .find(|p| p.email == "conf@resource.calendar.google.com")
            .ok_or("missing room")?;
        assert!(room.is_resource);
        Ok(())
    }
}

#[cfg(all(test, not(feature = "read-only")))]
mod tests {
    use {
        super::*,
        std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
            time::Duration,
        },
    };
    /// Permission to change the test server, from a writable synthetic account.
    fn write() -> moonmail_network::Result<WriteAccess> {
        moonmail_network::Account::fastmail("writer@example.org")?.write_access()
    }

    #[test]
    fn pages_and_conditional_guest_updates_follow_the_calendar_api()
    -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let mut client = Google::new("fixture".into())?;
        client.base = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
        let server = thread::spawn(move || -> std::io::Result<()> {
            for step in 0..6 {
                let (mut stream, _) = listener.accept()?;
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                let mut input = BufReader::new(&stream);
                let mut line = String::new();
                input.read_line(&mut line)?;
                let mut size = 0;
                let mut headers = String::new();
                loop {
                    let mut h = String::new();
                    if input.read_line(&mut h)? == 0 || h == "\r\n" {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if let Some(n) = lower.strip_prefix("content-length:") {
                        size = n.trim().parse().map_err(std::io::Error::other)?
                    }
                    headers.push_str(&lower);
                }
                assert!(headers.contains("authorization: bearer fixture"));
                let mut bytes = vec![0; size];
                input.read_exact(&mut bytes)?;
                let body = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
                let data = match step {
                    0 => {
                        assert!(line.starts_with("GET /users/me/calendarList?"));
                        json!({"items":[],"nextPageToken":"page2"})
                    },
                    1 => {
                        assert!(line.contains("pageToken=page2"));
                        json!({"items":[{"id":"team/a","summary":"Team"}]})
                    },
                    2 => {
                        assert!(
                            line.starts_with("POST /calendars/team%2Fa/events?sendUpdates=all")
                        );
                        assert_eq!(body["attendees"][0]["email"], "bob@example.test");
                        json!({})
                    },
                    3 => {
                        assert!(line.contains("singleEvents=true"));
                        assert!(line.contains("timeMin="));
                        json!({"items":[{"id":"event","etag":"\"v1\"","start":{"date":"2026-12-04"},"attendees":[{"self":true,"email":"bob@example.test","responseStatus":"needsAction"}]}]})
                    },
                    4 => {
                        assert!(
                            line.starts_with(
                                "PATCH /calendars/team%2Fa/events/event?sendUpdates=all"
                            )
                        );
                        assert!(headers.contains("if-match: \"v1\""));
                        assert_eq!(
                            body,
                            json!({"attendeesOmitted":true,"attendees":[{"email":"bob@example.test","responseStatus":"accepted"}]})
                        );
                        json!({})
                    },
                    _ => json!({"id":"bob@example.test"}),
                };
                let data = data.to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    data.len(),
                    data
                )?;
            }
            Ok(())
        });
        let c = client.calendars()?.pop().ok_or("missing calendar")?;
        let i = Invitation::new(
            uuid::Uuid::new_v4(),
            "Review",
            "bob@example.test",
            "2026-12-04T10:00:00Z".parse()?,
            "2026-12-04T11:00:00Z".parse()?,
        )?;
        client.invite(&write()?, &c, &i)?;
        let event = client
            .events(
                &c,
                &Window {
                    start: "2026-12-01".parse()?,
                    end: "2027-01-01".parse()?,
                },
            )?
            .pop()
            .ok_or("missing event")?;
        assert!(event.pending);
        client.accept(&write()?, &c, &event)?;
        client.verify_account("bob@example.test")?;
        server.join().map_err(|_| "fixture failed")??;
        Ok(())
    }
}
