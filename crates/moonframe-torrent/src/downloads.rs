//! Simple's request-only subset of the torrent provider. No shared topic,
//! polling, stored profiles, local engine or Riptide automation. All replies
//! go back to the requesting activity in the originating window.

use {
    crate::{
        actions::{self, Action, Api},
        column::Column,
        gate,
        model::{Activity, Status, Torrent},
        qbit::{Account, Client, Failure, Remote},
        sync::Maindata,
        view::{self, Choice},
    },
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Origin, from_json, to_json},
    serde_json::{Value, json},
    std::{collections::BTreeMap, env},
};

// keep-sorted start
mod page;
#[cfg(test)]
mod tests;
// keep-sorted end

const SHOWN: &str = "downloads#shown";
const PRESENCE: &str = "downloads#shown/downloads-presence#screen";
const CONFIG: &str = "Check SIMPLE_QBITTORRENT_URL and restart Simple.";
const STALE: &str = "The selection changed. Refresh and select the transfer again.";
const FAILED: &str = "qBittorrent did not confirm the request. Check the server and refresh.";
const PAGE: usize = 20;
type Answer = Result<Value, &'static str>;

/// An origin only. No URL from Luau, profile fallback, credentials in the
/// authority, proxy, redirects or cleartext password to a remote machine.
fn validate(url: &str) -> Result<String, &'static str> {
    let uri = url.parse::<ureq::http::Uri>().map_err(|_| CONFIG)?;
    let host = uri.host().ok_or(CONFIG)?;
    let local = matches!(host, "127.0.0.1" | "[::1]" | "localhost");
    let scheme = uri.scheme_str().ok_or(CONFIG)?;
    let authority = uri.authority().ok_or(CONFIG)?.as_str();
    if !(scheme == "https" || (local && scheme == "http"))
        || url.len() > 1024
        || url != format!("{scheme}://{authority}")
        || authority.contains('@')
        || host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
        || (authority != host && uri.port_u16().is_none_or(|p| p == 0))
    {
        return Err(CONFIG);
    }
    Ok(url.to_owned())
}

fn configured() -> Result<String, &'static str> {
    match env::var("SIMPLE_QBITTORRENT_URL") {
        Ok(url) => validate(url.trim_end_matches('/')),
        Err(env::VarError::NotPresent) => Ok("http://127.0.0.1:8080".into()),
        Err(_) => Err(CONFIG),
    }
}

pub(super) trait Web: Sized {
    fn open(account: Account) -> Result<(Self, Api, String), Failure>;
    fn read(&mut self, path: &str) -> Result<Value, Failure>;
    fn control(&mut self, api: Api, action: Action) -> Result<(), Failure>;
    fn limit(&mut self, path: &str, hash: &str, bytes: u32) -> Result<(), Failure>;
}

impl Web for Client {
    fn open(account: Account) -> Result<(Self, Api, String), Failure> {
        let mut client = Self::Remote(Remote::direct(account));
        if !client.is_open() {
            client.login()?;
        }
        let version = client.get_text("app/version")?;
        let api = Api::parse(&client.get_text("app/webapiVersion")?);
        Ok((client, api, version.trim().chars().take(64).collect()))
    }

    fn read(&mut self, path: &str) -> Result<Value, Failure> {
        self.get_json(path)
    }

    fn control(&mut self, api: Api, action: Action) -> Result<(), Failure> {
        actions::run(self, api, &action).map(drop)
    }

    fn limit(&mut self, path: &str, hash: &str, bytes: u32) -> Result<(), Failure> {
        self.post_form(path, &[("hashes", hash), ("limit", &bytes.to_string())])
            .map(drop)
    }
}

pub(super) struct Downloads<C = Client> {
    server: Result<String, &'static str>,
    drafts: BTreeMap<Origin, Account>,
    writable: bool,
    windows: BTreeMap<Origin, Session<C>>,
}

impl Downloads {
    pub(super) fn new(settings: &Data) -> Result<Self, String> {
        if settings.get("private") != Some(&Data::Bool(true))
            || !Mods::from_settings(settings, "readers").allows(SHOWN)
        {
            return Err("Downloads requires private access for its mounted reader".into());
        }
        Ok(Self {
            server: configured(),
            drafts: BTreeMap::new(),
            writable: Mods::from_settings(settings, "writers").allows(SHOWN),
            windows: BTreeMap::new(),
        })
    }

    pub(super) fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let origin = host.origin();
        if let Some(reply) = self.route(origin, from, &message) {
            host.send_to_origin(origin, SHOWN, reply);
        }
    }
}

impl<C: Web> Downloads<C> {
    fn route(&mut self, origin: Origin, from: &str, message: &Data) -> Option<Data> {
        if (from == SHOWN || from == PRESENCE) && message.as_str() == Some("disconnect") {
            self.windows.remove(&origin);
            self.drafts.remove(&origin);
            return None;
        }
        if from != SHOWN {
            return None;
        }
        let Data::Map(fields) = message else {
            return None;
        };
        // Secret fields target Rust directly. Even a stale login form cannot
        // forward a draft to a different endpoint after a configuration reload.
        if let Some(field) = message.get("credential").and_then(Data::as_str) {
            let server = self.server.as_ref().ok()?;
            if self.windows.contains_key(&origin)
                || message.get("for_server")?.as_str()? != server
                || fields
                    .keys()
                    .any(|k| !matches!(k.as_str(), "credential" | "for_server" | "value" | "caret"))
            {
                return None;
            }
            let value = message.get("value")?.as_str()?;
            let draft = self.drafts.entry(origin).or_default();
            match field {
                "username" => draft.username = value.to_owned(),
                "password" => draft.password = value.to_owned(),
                _ => {},
            }
            return None;
        }
        if fields
            .keys()
            .any(|key| !matches!(key.as_str(), "request" | "action" | "value" | "hash"))
        {
            return None;
        }
        let request = message.get("request")?.as_str()?;
        if request.len() != 16 || !request.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let msg = to_json(message);
        let action = msg["action"].as_str()?;
        let mut reply = match self.answer(origin, action, &msg) {
            Ok(page) => page,
            Err(error) => json!({"error": error}),
        };
        reply["request"] = json!(request);
        from_json(&reply).ok()
    }

    fn answer(&mut self, origin: Origin, action: &str, msg: &Value) -> Answer {
        let server = self.server.as_ref().map_err(|e| *e)?;
        if action == "describe" {
            return Ok(json!({"server":server, "writable":self.writable}));
        }
        if action == "connect" {
            if self.windows.contains_key(&origin) {
                return Err("Disconnect before signing in again.");
            }
            let mut account = self.drafts.remove(&origin).unwrap_or_default();
            if account.username.trim().is_empty() || account.password.is_empty() {
                return Err("Enter both your username and password.");
            }
            account.url.clone_from(server);
            let (client, api, version) = C::open(account).map_err(|error| match error {
                Failure::Forbidden => "Sign-in refused. Check your qBittorrent credentials.",
                _ => "Could not connect. Check the address and qBittorrent Web UI.",
            })?;
            let mut session = Session {
                client,
                api,
                version,
                data: Maindata::default(),
                choice: Choice::default(),
                torrents: Vec::new(),
                visible: Vec::new(),
                detail: Value::Null,
            };
            session.refresh()?;
            let page = session.page();
            self.windows.insert(origin, session);
            return Ok(page);
        }
        let session = self
            .windows
            .get_mut(&origin)
            .ok_or("Disconnected. Connect again.")?;
        session.handle(action, msg, self.writable)?;
        Ok(session.page())
    }
}

struct Session<C> {
    client: C,
    api: Api,
    version: String,
    data: Maindata,
    choice: Choice,
    torrents: Vec<Torrent>,
    visible: Vec<usize>,
    detail: Value,
}

impl<C: Web> Session<C> {
    fn refresh(&mut self) -> Result<(), &'static str> {
        let answer = self
            .client
            .read(&format!("sync/maindata?rid={}", self.data.rid))
            .map_err(|_| FAILED)?;
        if answer["rid"].as_u64().is_none() || (self.data.rid == 0 && answer["full_update"] != true)
        {
            return Err(FAILED);
        }
        if self.data.apply(&answer) {
            self.torrents = self
                .data
                .torrents
                .iter()
                .filter(|(hash, _)| {
                    matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit())
                })
                .map(|(hash, fields)| Torrent::from_qbittorrent(hash, fields))
                .collect();
        }
        self.rebuild();
        Ok(())
    }

    fn rebuild(&mut self) {
        let filter = view::Filter::new(&self.data, &self.choice);
        self.visible = view::order(
            &self.torrents,
            (self.choice.sort, self.choice.descending),
            None,
        );
        self.visible.retain(|&i| filter.shows(&self.torrents[i]));
        self.choice.offset = self
            .choice
            .offset
            .min(self.visible.len().saturating_sub(1) / PAGE * PAGE);
        self.choice.selected = None;
        self.detail = Value::Null;
    }

    fn current(&self) -> impl Iterator<Item = &Torrent> {
        self.visible
            .iter()
            .skip(self.choice.offset)
            .take(PAGE)
            .map(|&i| &self.torrents[i])
    }

    fn handle(&mut self, action: &str, msg: &Value, writable: bool) -> Result<(), &'static str> {
        let value = msg["value"].as_str().unwrap_or_default();
        match action {
            "refresh" => return self.refresh(),
            "filter" if Status::parse(value).is_some() => self.choice.filter_id = value.into(),
            "query" if value.len() <= 512 => self.choice.query = value.into(),
            "sort" => {
                let column = Column::parse(value).ok_or(STALE)?;
                self.choice.descending = if column == self.choice.sort {
                    !self.choice.descending
                } else {
                    !column.ascending()
                };
                self.choice.sort = column;
            },
            "next" | "previous" => {
                if action == "next" && self.choice.offset + PAGE < self.visible.len() {
                    self.choice.offset += PAGE;
                } else if action == "previous" {
                    self.choice.offset = self.choice.offset.saturating_sub(PAGE);
                }
                self.choice.selected = None;
                self.detail = Value::Null;
                return Ok(());
            },
            "more" | "less" => {
                let rows = self.detail["rows"].as_array().ok_or(STALE)?;
                let at = self.detail["offset"]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(0);
                if action == "more" && at + PAGE < rows.len() {
                    self.detail["offset"] = json!(at + PAGE);
                } else if action == "less" {
                    self.detail["offset"] = json!(at.saturating_sub(PAGE));
                }
                return Ok(());
            },
            "back" => {
                self.choice.selected = None;
                self.detail = Value::Null;
                return Ok(());
            },
            "server" | "rules" => {
                self.detail = self.server(action)?;
                self.choice.selected = None;
                return Ok(());
            },
            "select" if self.current().any(|t| t.hash == value) => {
                self.choice.selected = Some(value.into());
                self.detail = Value::Null;
                return Ok(());
            },
            _ => return self.selected_action(action, msg, writable),
        }
        self.choice.offset = 0;
        self.rebuild();
        Ok(())
    }

    fn selected_action(
        &mut self,
        action: &str,
        msg: &Value,
        writable: bool,
    ) -> Result<(), &'static str> {
        let hash = msg["hash"].as_str().ok_or(STALE)?;
        if self.choice.selected.as_deref() != Some(hash) {
            return Err(STALE);
        }
        let torrent = self.current().find(|t| t.hash == hash).ok_or(STALE)?;
        let activity = torrent.activity();
        match action {
            "files" | "trackers" | "peers" => {
                self.detail = self.details(action, hash)?;
                return Ok(());
            },
            "overview" => {
                self.detail = Value::Null;
                return Ok(());
            },
            _ if !writable => return Err("This connection is read-only."),
            "pause" | "resume" if control(activity) == Some(action) => {
                let ids = vec![hash.to_owned()];
                let command = if action == "pause" {
                    Action::Stop(ids)
                } else {
                    Action::Start(ids)
                };
                self.client.control(self.api, command).map_err(|_| FAILED)?;
            },
            "download-limit" | "upload-limit" => {
                let kib = gate::whole(&msg["value"])
                    .filter(|n| *n <= 2_000_000)
                    .ok_or("Enter 0–2000000 whole KiB/s.")?;
                let path = if action == "download-limit" {
                    "torrents/setDownloadLimit"
                } else {
                    "torrents/setUploadLimit"
                };
                self.client
                    .limit(path, hash, kib * 1024)
                    .map_err(|_| FAILED)?;
            },
            _ => return Err(STALE),
        }
        // Never repeat a write on a failed follow-up read.
        self.choice.selected = None;
        self.detail = Value::Null;
        self.refresh()
            .map_err(|_| "Change sent. Refresh failed. Refresh before making another change.")?;
        if self.current().any(|t| t.hash == hash) {
            self.choice.selected = Some(hash.into());
        }
        Ok(())
    }
}

fn control(activity: Activity) -> Option<&'static str> {
    match activity {
        Activity::Stopped => Some("resume"),
        Activity::Downloading
        | Activity::Seeding
        | Activity::Queued
        | Activity::Stalled
        | Activity::Metadata => Some("pause"),
        _ => None,
    }
}
