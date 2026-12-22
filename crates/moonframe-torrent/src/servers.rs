//! Each connected endpoint owns its engine, guard, jobs and credentials.
//! A parked session ticks on its own thread so a slow seedbox cannot stall
//! the local kill switch or the loopback API.
use {
    crate::{
        Provider,
        automation::Automation,
        policies,
        profiles::{self, id},
        qbit::{Account, Client, Failure},
        storage::invalid,
        vpn,
    },
    serde_json::{Value, json},
    std::{collections::BTreeMap, path::PathBuf, sync::mpsc, thread, time::Duration},
};

#[derive(Default)]
pub(crate) struct Servers {
    file: PathBuf,
    profiles: Value,
    login: Option<mpsc::Receiver<Result<Login, Failure>>>,
    parked: BTreeMap<String, Background>,
}

struct Login {
    client: Client,
    version: String,
    api: crate::actions::Api,
    initial: Value,
}

impl Login {
    fn start(mut client: Client) -> Result<Self, Failure> {
        if !client.is_open() {
            client.login()?;
        }
        let version = client.get_text("app/version")?.trim().to_owned();
        let api = crate::actions::Api::parse(&client.get_text("app/webapiVersion")?);
        let initial = client.get_json("sync/maindata?rid=0")?;
        if initial["full_update"] != true {
            return Err(invalid("Server did not send a full torrent list"));
        }
        Ok(Self {
            client,
            version,
            api,
            initial,
        })
    }
}

struct Background {
    resume: mpsc::Sender<()>,
    worker: thread::JoinHandle<Box<Provider>>,
    guarded: bool,
    notices: mpsc::Receiver<crate::Notice>,
}

impl Background {
    fn resume(self) -> Result<Box<Provider>, Failure> {
        let _ = self.resume.send(());
        self.worker
            .join()
            .map_err(|_| invalid("Server session unexpectedly ended"))
    }
}

fn endpoint(url: &str) -> Result<&str, Failure> {
    let url = url.trim().trim_end_matches('/');
    let uri = url
        .parse::<ureq::http::Uri>()
        .map_err(|_| invalid("Enter a server URL"))?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || uri.host().is_none()
        || url.contains(['@', '?', '#'])
        || url.len() > 1024
    {
        return Err(invalid(
            "Enter an HTTP or HTTPS server URL without credentials",
        ));
    }
    Ok(url)
}

impl Servers {
    pub(crate) fn open(file: PathBuf, first: &str) -> Result<Self, String> {
        let profiles = profiles::load(&file, json!({"primary":id(first),"saved":{}}))?;
        if !profiles["saved"].is_object() || !profiles["primary"].is_string() {
            return Err("Invalid Riptide server settings".into());
        }
        if !file.exists() {
            profiles::save(&file, &profiles)?;
        }
        Ok(Self {
            file,
            profiles,
            ..Self::default()
        })
    }

    fn remember(&mut self, request: &Value) -> Result<String, Failure> {
        let url = endpoint(request["url"].as_str().unwrap_or(""))?;
        let mut next = self.profiles.clone();
        let saved = next["saved"]
            .as_object_mut()
            .ok_or_else(|| invalid("Open a profile first"))?;
        if request["forget"] == true {
            if self.parked.get(url).is_some_and(|s| s.guarded) {
                return Err(invalid(
                    "Disable this server's VPN guard and resolve holds first",
                ));
            }
            saved.remove(url);
        } else {
            let name = request["name"].as_str().unwrap_or("").trim();
            let username = request["username"].as_str().unwrap_or("").trim();
            if name.is_empty() || name.len() > 100 || username.len() > 256 {
                return Err(invalid("Give the server a short name and username"));
            }
            if saved.len() >= 16 && !saved.contains_key(url) {
                return Err(invalid("Remove a saved server first (16 maximum)"));
            }
            saved.insert(url.into(), json!({"name":name,"username":username}));
        }
        profiles::save(&self.file, &next).map_err(|e| invalid(&e))?;
        self.profiles = next;
        if request["forget"] == true {
            self.parked.remove(url);
            Ok("Server forgotten".into())
        } else {
            Ok("Server saved".into())
        }
    }

    pub(crate) fn guard_file(&self, url: &str) -> PathBuf {
        let file = vpn::file();
        if self.profiles["primary"] == id(url) {
            file
        } else {
            self.file.with_file_name(format!("vpn-{}.json", id(url)))
        }
    }
}

impl Provider {
    pub(crate) fn background_notices(&mut self) {
        let mut incoming = Vec::new();
        for (url, session) in &self.servers.parked {
            for mut notice in session.notices.try_iter() {
                let name = self.servers.profiles["saved"][url]
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(url);
                notice.title = format!("{name} · {}", notice.title);
                incoming.push(notice);
            }
        }
        for notice in incoming {
            self.notify(notice.level, notice.title, notice.body);
        }
    }

    pub(crate) fn connecting(&self) -> bool {
        self.servers.login.is_some()
    }

    pub(crate) fn server_page(&self) -> Value {
        let current = self.client.as_ref().map_or("", Client::url);
        let mut rows = BTreeMap::new();
        for (url, profile) in self.servers.profiles["saved"]
            .as_object()
            .into_iter()
            .flatten()
        {
            rows.insert(
                url.as_str(),
                json!({"name":profile["name"],"username":profile["username"],"saved":true}),
            );
        }
        for url in self
            .servers
            .parked
            .keys()
            .map(String::as_str)
            .chain([current])
        {
            if !url.is_empty() {
                rows.entry(url).or_insert_with(|| json!({"name":url}));
            }
        }
        if cfg!(feature = "native") {
            rows.insert("native", json!({"name":"Riptide · Native"}));
        }
        rows.into_iter()
            .map(|(url, mut row)| {
                row["url"] = json!(url);
                row["active"] = json!(url == current);
                row["running"] = json!(self.servers.parked.contains_key(url));
                row
            })
            .collect()
    }

    pub(crate) fn prepare_server(
        &mut self,
        guard_file: PathBuf,
        client: Client,
    ) -> Result<(), String> {
        self.policies = policies::Policies::open();
        self.list = crate::list::List::open(
            guard_file.with_file_name(format!("list-{}.json", id(client.url()))),
        );
        self.load_rules(guard_file, client.url())?;
        self.client = Some(client);
        self.refresh();
        self.guard_tick();
        Ok(())
    }

    fn load_rules(&mut self, guard_file: PathBuf, url: &str) -> Result<(), String> {
        self.automation =
            Automation::open(guard_file.with_file_name(format!("automation-{}.json", id(url))))?;
        self.open_fixes(&guard_file, url);
        self.pause = crate::pause::Pause::open(
            guard_file.with_file_name(format!("paused-{}.json", id(url))),
        );
        self.guard = Some(vpn::Guard::new(guard_file, url)?);
        Ok(())
    }

    pub(crate) fn server_action(&mut self, request: &Value) -> Result<String, Failure> {
        if self.connecting() {
            return Err(invalid("A sign-in is already in progress"));
        }
        if request.get("switch").is_none() {
            if request["forget"] == true
                && self
                    .client
                    .as_ref()
                    .is_some_and(|c| request["url"] == c.url())
            {
                return Err(invalid("Switch away before forgetting the active server"));
            }
            return self.servers.remember(request);
        }
        let url = request["switch"].as_str().unwrap_or("");
        if self.servers.parked.contains_key(url) {
            return self.switch_to(url, None);
        }
        #[cfg(feature = "native")]
        if url == "native" {
            if self.client.as_ref().is_some_and(|c| c.url() == "native") {
                return Err(invalid("Already using this engine"));
            }
            let folder = vpn::file().with_file_name("native");
            let native = crate::native::Native::start(&folder, true).map_err(|e| invalid(&e))?;
            return self.switch_to(url, Some(Login::start(Client::Native(Box::new(native)))?));
        }
        Err(invalid("Enter the server credentials to connect"))
    }

    pub(crate) fn change_server(&mut self, request: &Value) -> Result<String, Failure> {
        let url = endpoint(request["url"].as_str().unwrap_or(""))?;
        if self.connecting() {
            return Err(invalid("A sign-in is already in progress"));
        }
        let client = Client::new(Account {
            url: url.to_owned(),
            username: request["username"].as_str().unwrap_or("").trim().to_owned(),
            password: match &self.password {
                Some((origin, password)) if endpoint(origin)? == url => password.clone(),
                Some(_) => return Err(invalid("Server changed. Re-enter the password.")),
                None => String::new(),
            },
        });
        let (send, recv) = mpsc::channel();
        thread::Builder::new()
            .name("riptide-sign-in".into())
            .spawn(move || {
                let _ = send.send(Login::start(client));
            })
            .map_err(|e| invalid(&e.to_string()))?;
        self.servers.login = Some(recv);
        Ok(String::new())
    }

    pub(crate) fn finish_login(&mut self) -> bool {
        let Some(login) = &self.servers.login else {
            return false;
        };
        let result = match login.try_recv() {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(invalid("Sign-in interrupted")),
        };
        self.servers.login = None;
        match result.and_then(|login| {
            let url = login.client.url().to_owned();
            self.switch_to(&url, Some(login))
        }) {
            Ok(done) => {
                self.action_error = None;
                self.acknowledge(&json!({"connection":true}));
                self.notify("success", done, String::new());
                true
            },
            Err(e) => {
                self.action_error = Some(e.to_string());
                self.notify("error", "Connection failed".into(), e.to_string());
                false
            },
        }
    }

    /// Select the parked session whose server's id is `server`, if any.
    pub(crate) fn select_parked(&mut self, server: &str) -> Option<Result<String, Failure>> {
        // As for any switch: a sign-in under way would switch again.
        if self.connecting() {
            return Some(Err(invalid("Wait for the sign-in to finish")));
        }
        let url = self
            .servers
            .parked
            .keys()
            .find(|url| id(url) == server)?
            .clone();
        Some(self.switch_to(&url, None))
    }

    fn switch_to(&mut self, url: &str, login: Option<Login>) -> Result<String, Failure> {
        let current = self.client.as_ref().map_or("", Client::url).to_owned();
        if current != url
            && self.servers.parked.len() >= 16
            && !self.servers.parked.contains_key(url)
        {
            return Err(invalid("Close a server session first"));
        }
        let desktop = self.desktop.handle();
        let mut next = if current == url {
            Box::new(std::mem::take(self))
        } else if let Some(session) = self.servers.parked.remove(url) {
            session.resume()?
        } else {
            Box::<Self>::default()
        };
        if let Some(login) = login {
            if next.client.is_none() {
                next.load_rules(self.servers.guard_file(url), url)
                    .map_err(|e| invalid(&e))?;
                #[cfg(feature = "native")]
                if url == "native" {
                    next.serve_api(&self.settings);
                }
            }
            next.client = Some(login.client);
            next.failed = None;
            next.error = None;
            next.connected = true;
            next.api = login.api;
            next.version = login.version;
            next.data.apply(&login.initial);
            next.automation.observe(&next.data, &login.initial);
            next.desktop.observe(&next.data, &login.initial);
            next.choice = crate::Choice::default();
            next.checked.clear();
            next.details = None;
            next.rss = Value::Null;
            next.library.clear();
            next.guard_tick();
        }
        if current != url {
            let (start, started) = mpsc::channel::<Box<Provider>>();
            let (resume, wait) = mpsc::channel();
            let (send, notices) = mpsc::sync_channel(3);
            let worker = thread::Builder::new()
                .name("riptide-server".into())
                .spawn(move || {
                    let Ok(mut session) = started.recv() else {
                        return Box::default();
                    };
                    while let Err(mpsc::RecvTimeoutError::Timeout) =
                        wait.recv_timeout(Duration::from_secs(1))
                    {
                        session.step();
                        for notice in session.notices.drain(..) {
                            let _ = send.try_send(notice);
                        }
                    }
                    session
                })
                .map_err(|e| invalid(&e.to_string()))?;
            next.servers = std::mem::take(&mut self.servers);
            next.writers = self.writers.clone();
            next.policies = self.policies.clone();
            next.settings = self.settings.clone();
            next.window = std::mem::take(&mut self.window).follow();
            next.acted = self.acted;
            next.next_notice = self.next_notice.max(next.next_notice);
            self.password = None;
            self.feed_url.clear();
            self.choice = crate::Choice::default();
            self.checked.clear();
            self.notices.clear();
            self.details = None;
            self.last = None;
            self.rss = Value::Null;
            self.library.clear();
            let guarded = self
                .guard
                .as_ref()
                .is_some_and(|g| g.config.enabled || !g.config.stopped.is_empty());
            if !current.is_empty() {
                next.servers.parked.insert(current, Background {
                    resume,
                    worker,
                    guarded,
                    notices,
                });
                let _ = start.send(Box::new(std::mem::take(self)));
            }
        }
        *self = *next;
        self.desktop.select(desktop);
        self.password = None;
        self.last = None;
        Ok("Server selected".into())
    }
}
