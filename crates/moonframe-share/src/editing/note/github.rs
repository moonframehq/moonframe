//! Who a guest is on GitHub, asked by the host's own computer with OAuth's
//! device flow (RFC 8628). The app registered for it asks for no permission.
//! Its token answers one question, whose it is, and is dropped.
//!
//! An account is its numeric id. A login can be given up and taken by
//! someone else, so it is only ever shown.

use {
    crate::editing::note::model::valid_name,
    secrecy::{ExposeSecret, SecretString},
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::time::Duration,
};

const GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// The largest answer read, in bytes.
const ANSWER: u64 = 64 << 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: u64,
    pub login: String,
    /// What they go by there, else the login.
    pub name: String,
}

/// Why nobody was identified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    // keep-sorted start
    Declined,
    Expired,
    Unavailable,
    Unknown,
    // keep-sorted end
}

pub struct Code {
    pub device: SecretString,
    /// What the guest types at github.com.
    pub user: String,
    pub interval: Duration,
    pub lifetime: Duration,
}

pub enum Poll {
    // keep-sorted start
    Done(Account),
    /// Not entered yet. True when GitHub asks for a longer interval.
    Wait(bool),
    // keep-sorted end
}

/// Each call blocks, so the note runs it off its event loop.
pub trait Accounts: Send + Sync {
    fn find(&self, login: &str) -> Result<Account, Problem>;
    fn start(&self) -> Result<Code, Problem>;
    fn poll(&self, device: &SecretString) -> Result<Poll, Problem>;
}

/// A GitHub login, or an enterprise's with its `_company` suffix.
pub fn valid_login(login: &str) -> bool {
    (1..=64).contains(&login.len())
        && !login.starts_with('-')
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(super) fn valid_code(code: &str) -> bool {
    (4..=16).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub struct GitHub {
    agent: ureq::Agent,
    client: String,
    site: String,
    api: String,
}

impl GitHub {
    /// `client` is the public id of an app with the device flow enabled.
    pub fn new(client: &str) -> Option<Self> {
        let plausible = (8..=64).contains(&client.len())
            && client
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.');
        plausible.then(|| Self::at(client, "https://github.com", "https://api.github.com", true))
    }

    // No redirects: the token must not travel to another host.
    fn at(client: &str, site: &str, api: &str, https_only: bool) -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(10)))
                .timeout_global(Some(Duration::from_secs(20)))
                .max_redirects(0)
                .http_status_as_error(false)
                .https_only(https_only)
                .user_agent("Moonframe (+https://moonframe.dev)")
                .build()
                .new_agent(),
            client: client.into(),
            site: site.into(),
            api: api.into(),
        }
    }

    fn form(&self, path: &str, fields: &[(&str, &str)]) -> Result<Value, Problem> {
        let sent = self
            .agent
            .post(format!("{}{path}", self.site))
            .header("Accept", "application/json")
            .send_form(fields.iter().copied());
        answer(sent)
    }

    fn get(&self, path: &str, token: Option<&SecretString>) -> Result<Value, Problem> {
        let mut request = self
            .agent
            .get(format!("{}{path}", self.api))
            .header("Accept", "application/vnd.github+json");
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {}", token.expose_secret()));
        }
        answer(request.call())
    }
}

impl Accounts for GitHub {
    fn find(&self, login: &str) -> Result<Account, Problem> {
        if !valid_login(login) {
            return Err(Problem::Unknown);
        }
        let found = self.get(&format!("/users/{login}"), None)?;
        // An organisation has a page too, and nobody signs in as one.
        if found["type"] != "User" {
            return Err(Problem::Unknown);
        }
        account(&found).ok_or(Problem::Unavailable)
    }

    fn start(&self) -> Result<Code, Problem> {
        let answer = self.form("/login/device/code", &[("client_id", &self.client)])?;
        code(&answer).ok_or(Problem::Unavailable)
    }

    fn poll(&self, device: &SecretString) -> Result<Poll, Problem> {
        let answer = self.form("/login/oauth/access_token", &[
            ("client_id", &self.client),
            ("device_code", device.expose_secret()),
            ("grant_type", GRANT),
        ]);
        let answer = match answer {
            // A blip. The code is still good, and its lifetime bounds this.
            Err(Problem::Unavailable) => return Ok(Poll::Wait(false)),
            answer => answer?,
        };
        match answer["error"].as_str() {
            Some("authorization_pending") => return Ok(Poll::Wait(false)),
            Some("slow_down") => return Ok(Poll::Wait(true)),
            Some("expired_token") => return Err(Problem::Expired),
            Some("access_denied") => return Err(Problem::Declined),
            Some(_) => return Err(Problem::Unavailable),
            None => {},
        }
        // A client id that grants more than a name is the wrong app.
        if answer["scope"]
            .as_str()
            .is_some_and(|scope| !scope.is_empty())
        {
            return Err(Problem::Unavailable);
        }
        let token = answer["access_token"]
            .as_str()
            .ok_or(Problem::Unavailable)?;
        let token = SecretString::from(token.to_owned());
        account(&self.get("/user", Some(&token))?)
            .map(Poll::Done)
            .ok_or(Problem::Unavailable)
    }
}

fn code(answer: &Value) -> Option<Code> {
    let user = answer["user_code"]
        .as_str()
        .filter(|code| valid_code(code))?;
    Some(Code {
        device: SecretString::from(answer["device_code"].as_str()?.to_owned()),
        user: user.to_owned(),
        interval: Duration::from_secs(answer["interval"].as_u64().unwrap_or(5).clamp(1, 60)),
        lifetime: Duration::from_secs(answer["expires_in"].as_u64().unwrap_or(900).clamp(60, 1800)),
    })
}

fn account(found: &Value) -> Option<Account> {
    let login = found["login"].as_str().filter(|login| valid_login(login))?;
    let name = found["name"]
        .as_str()
        .map(str::trim)
        .filter(|name| valid_name(name))
        .unwrap_or(login);
    Some(Account {
        id: found["id"].as_u64()?,
        login: login.to_owned(),
        name: name.to_owned(),
    })
}

// What goes wrong never carries the body, which may hold a token.
fn answer(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Value, Problem> {
    let mut response = response.map_err(|_| Problem::Unavailable)?;
    match response.status().as_u16() {
        200 => {},
        404 => return Err(Problem::Unknown),
        _ => return Err(Problem::Unavailable),
    }
    let text = response
        .body_mut()
        .with_config()
        .limit(ANSWER)
        .read_to_string()
        .map_err(|_| Problem::Unavailable)?;
    serde_json::from_str(&text).map_err(|_| Problem::Unavailable)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::editing::note::github::{Accounts, GitHub, Poll, Problem, valid_login},
        secrecy::ExposeSecret,
        std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        },
    };

    /// GitHub, answering each request in turn. Returns what it was sent.
    fn github(answers: Vec<(u16, &'static str)>) -> (GitHub, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let heard = thread::spawn(move || {
            let mut heard = Vec::new();
            for (status, body) in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let lower = line.to_ascii_lowercase();
                    if let Some(size) = lower.strip_prefix("content-length:") {
                        length = size.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    head.push_str(&line);
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).unwrap();
                heard.push(format!("{head}{}", String::from_utf8(sent).unwrap()));
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            heard
        });
        (GitHub::at("Iv1.client", &base, &base, false), heard)
    }

    #[test]
    fn a_guest_is_asked_for_no_permission_and_identified_by_number() {
        let (github, heard) = github(vec![
            (
                200,
                r#"{"device_code":"dev","user_code":"WDJB-MJHT","interval":5,"expires_in":900}"#,
            ),
            (200, r#"{"error":"authorization_pending"}"#),
            (200, r#"{"error":"slow_down"}"#),
            (200, r#"{"access_token":"ghu_secret","scope":""}"#),
            (200, r#"{"id":7,"login":"mayachen","name":"Maya Chen"}"#),
        ]);
        let code = github.start().unwrap();
        assert_eq!(code.user, "WDJB-MJHT");
        assert_eq!(code.device.expose_secret(), "dev");
        assert!(matches!(github.poll(&code.device), Ok(Poll::Wait(false))));
        assert!(matches!(github.poll(&code.device), Ok(Poll::Wait(true))));
        let Ok(Poll::Done(maya)) = github.poll(&code.device) else {
            panic!("not signed in")
        };
        assert_eq!(
            (maya.id, maya.login.as_str(), maya.name.as_str()),
            (7, "mayachen", "Maya Chen")
        );
        let heard = heard.join().unwrap();
        assert!(heard.iter().all(|sent| !sent.contains("scope")));
        assert!(heard[4].contains("Bearer ghu_secret"));
    }

    #[test]
    fn a_token_that_can_do_more_than_name_its_owner_is_refused_unused() {
        let (github, heard) = github(vec![(200, r#"{"access_token":"gho_x","scope":"repo"}"#)]);
        let device = "dev".to_owned().into();
        assert!(matches!(github.poll(&device), Err(Problem::Unavailable)));
        assert_eq!(heard.join().unwrap().len(), 1);
    }

    #[test]
    fn refusals_are_told_apart_and_a_blip_keeps_waiting() {
        let (github, heard) = github(vec![
            (200, r#"{"error":"expired_token"}"#),
            (200, r#"{"error":"access_denied"}"#),
            (500, ""),
        ]);
        let device = "dev".to_owned().into();
        assert!(matches!(github.poll(&device), Err(Problem::Expired)));
        assert!(matches!(github.poll(&device), Err(Problem::Declined)));
        assert!(matches!(github.poll(&device), Ok(Poll::Wait(false))));
        heard.join().unwrap();
    }

    #[test]
    fn an_invited_account_must_be_a_person_who_exists() {
        let (github, heard) = github(vec![
            (
                200,
                r#"{"id":7,"login":"mayachen","name":null,"type":"User"}"#,
            ),
            (
                200,
                r#"{"id":8,"login":"acme","name":"Acme","type":"Organization"}"#,
            ),
            (404, "{}"),
        ]);
        assert_eq!(github.find("mayachen").unwrap().name, "mayachen");
        assert_eq!(github.find("acme"), Err(Problem::Unknown));
        assert_eq!(github.find("nobody"), Err(Problem::Unknown));
        // Nothing that could change the address is ever sent.
        assert_eq!(github.find("../user"), Err(Problem::Unknown));
        heard.join().unwrap();
        for bad in ["", "-a", "a b", "a/b", "é", "a?b"] {
            assert!(!valid_login(bad), "{bad}");
        }
        assert!(GitHub::new("").is_none());
        assert!(GitHub::new("bad id&x").is_none());
    }
}
