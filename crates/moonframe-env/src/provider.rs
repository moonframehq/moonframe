//! The `env` native provider: reads the variables from its `secrets` as it
//! starts, on its own thread, shares them for launches, publishes what may
//! be shown of them, and takes the page's changes.

use {
    crate::{
        SshKey,
        agents::{Asked, Listens},
        forget, given_to,
        merge::merge,
        share, ssh,
        var::{MAX_VARS, Scope, Var, check_name, check_value, dotenv, is_risky},
    },
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, to_json},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{
        fs::{self, File},
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// The secret the record is kept as.
const NAME: &str = "env";

/// What the variable of the key made for agents is called.
const KEY: &str = "AGENT_SSH_KEY";

/// Most bytes the record takes as the secrets store keeps it, a JSON string
/// in an object: the store keeps 64 KiB a provider, its name and braces in.
const MAX_KEPT: usize = 64 * 1024 - 256;

/// Tells provider instances apart, so one stopping never takes back what a
/// newer one shared.
static INSTANCES: AtomicU64 = AtomicU64::new(1);

pub fn native() -> Box<dyn Native> {
    Box::new(Env::new(None))
}

/// Where the record is.
pub(crate) trait Keep: Send {
    fn load(&self) -> Result<Option<SecretString>, String>;
    fn save(&self, record: &SecretString) -> Result<(), String>;
}

/// The provider's own secrets.
struct Secrets(Handle);

impl Keep for Secrets {
    fn load(&self) -> Result<Option<SecretString>, String> {
        let answer = self
            .0
            .host_call("secrets", "get", &json!({ "name": NAME }).to_string())?;
        let answer: Value =
            serde_json::from_str(&answer).map_err(|_| "secrets: no answer".to_owned())?;
        Ok(answer["value"]
            .as_str()
            .map(|text| SecretString::from(text.to_owned())))
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        let args = json!({ "name": NAME, "value": record.expose_secret() });
        self.0
            .host_call("secrets", "set", &args.to_string())
            .map(drop)
    }
}

pub(crate) struct Env {
    /// This instance, for [`share`] and [`forget`].
    owner: u64,
    keep: Option<Box<dyn Keep>>,
    /// Where the SSH keys it makes are.
    pub(crate) keys: Option<PathBuf>,
    /// The file that gives one app or profile at a time the turn to change
    /// the record; None when nothing is kept.
    pub(crate) lock: Option<PathBuf>,
    /// Agents that ask for one.
    listens: Option<Listens>,
    pub(crate) vars: Vec<Var>,
    /// The variables as last read or saved: what differs is not saved yet.
    base: Vec<Var>,
    next: u64,
    /// Why the record could not be read; it is then never written over.
    unread: Option<String>,
    /// Why the last change is not saved: the next launch would not know it.
    unsaved: Option<String>,
    editors: Mods,
    published: Value,
}

impl Env {
    /// `keep` stands in for the provider's own secrets.
    pub(crate) fn new(keep: Option<Box<dyn Keep>>) -> Self {
        Self {
            owner: INSTANCES.fetch_add(1, Ordering::Relaxed),
            keep,
            keys: None,
            lock: None,
            listens: None,
            vars: Vec::new(),
            base: Vec::new(),
            next: 1,
            unread: None,
            unsaved: None,
            editors: Mods::default(),
            published: Value::Null,
        }
    }

    /// Reads the record, and puts the changes not saved yet on top.
    pub(crate) fn load(&mut self) {
        let Some(keep) = &self.keep else {
            return;
        };
        let kept = match keep.load() {
            Ok(kept) => kept,
            Err(error) => {
                self.unread = Some(error);
                return;
            },
        };
        self.unread = None;
        let Some(kept) = kept else {
            return;
        };
        let Ok(kept) = serde_json::from_str::<Value>(kept.expose_secret()) else {
            self.unread = Some("the saved variables can't be read".to_owned());
            return;
        };
        let theirs: Vec<Var> = kept["vars"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Var::from_kept)
            .collect();
        let base = std::mem::replace(&mut self.base, theirs.clone());
        self.vars = merge(&base, std::mem::take(&mut self.vars), theirs);
        let highest = self.vars.iter().map(|var| var.id).max().unwrap_or(0);
        self.next = kept["next"]
            .as_u64()
            .unwrap_or(1)
            .max(highest + 1)
            .max(self.next);
    }

    /// Waits for the turn to change the record, until the file is dropped:
    /// two profiles may share one, and each writes it whole, so what one
    /// read must still be there as it saves.
    fn turn(&self) -> Result<Option<File>, String> {
        let Some(path) = &self.lock else {
            return Ok(None);
        };
        let open = || {
            path.parent().map_or(Ok(()), fs::create_dir_all)?;
            let file = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path)?;
            file.lock().map(|()| file)
        };
        open()
            .map(Some)
            .map_err(|error: std::io::Error| format!("{}: {error}", path.display()))
    }

    /// Takes what another run of the app kept since, in this one's
    /// [`turn`](Self::turn): a change made to an older record would drop the
    /// other's, a key with it.
    fn refresh(&mut self) {
        if self.unread.is_some() {
            return;
        }
        let before = self.record();
        self.load();
        if self.record() != before {
            share(self.owner, &self.vars);
        }
    }

    /// Shares the change for launches, and keeps it.
    fn changed(&mut self) {
        share(self.owner, &self.vars);
        self.unsaved = self.save().err();
        if let Some(error) = &self.unsaved {
            tracing::warn!("env: not saved: {error}");
        }
    }

    fn save(&mut self) -> Result<(), String> {
        if let Some(unread) = &self.unread {
            return Err(unread.clone());
        }
        let Some(keep) = &self.keep else {
            return Ok(());
        };
        keep.save(&SecretString::from(self.record()))?;
        self.base.clone_from(&self.vars);
        Ok(())
    }

    fn record(&self) -> String {
        let vars: Vec<Value> = self.vars.iter().map(Var::to_kept).collect();
        json!({ "vars": vars, "next": self.next }).to_string()
    }

    /// Takes a change made since `before` when the store can keep it all;
    /// puts `before` back when it can't, as a saved change it would lose.
    fn commit(&mut self, before: Vec<Var>) -> Result<(), String> {
        let kept = Value::String(self.record()).to_string().len();
        if kept > MAX_KEPT {
            self.vars = before;
            return Err(format!(
                "the variables would take {} KiB, more than the {} KiB kept; remove some first",
                kept.div_ceil(1024),
                MAX_KEPT / 1024
            ));
        }
        self.changed();
        Ok(())
    }

    pub(crate) fn snapshot(&self) -> Value {
        let vars: Vec<Value> = self.vars.iter().map(Var::shown).collect();
        let mut shown = json!({ "vars": vars });
        if let Some(error) = &self.unsaved {
            shown["unsaved"] = json!(error);
        }
        if let Some(error) = &self.unread {
            shown["unread"] = json!(error);
        }
        shown
    }

    fn publish(&mut self, host: &Handle) {
        let snapshot = self.snapshot();
        if snapshot != self.published {
            host.publish_json(&snapshot);
            self.published = snapshot;
        }
    }

    /// What the page asked; the answer for the mod that asked.
    pub(crate) fn manage(&mut self, message: &Value) -> Option<Value> {
        let _turn = match self.turn() {
            Ok(turn) => turn,
            Err(error) => {
                tracing::warn!("env: not changed: {error}");
                return Some(answer_to(message, json!({ "error": error })));
            },
        };
        if message["retry"] == true {
            self.retry();
            return None;
        }
        self.refresh();
        // What was kept can't be read: a change now would be lost, or
        // would write over it once it can.
        if let Some(unread) = &self.unread {
            let error = format!("{unread}; unlock the keyring and press Try again");
            if message["import"].is_string() {
                return Some(answer_to(message, json!({ "error": error })));
            }
            return message["save"]
                .is_object()
                .then(|| json!({ "error": error }));
        }
        if message["save"].is_object() {
            let before = self.vars.clone();
            let saved = self
                .save_one(&message["save"])
                .and_then(|id| self.commit(before).map(|()| id));
            return Some(match saved {
                Ok(id) => json!({ "saved": id }),
                Err(error) => json!({ "error": error }),
            });
        }
        if message["host"].is_object() {
            return self
                .settle(&message["host"])
                .err()
                .map(|error| json!({ "error": error }));
        }
        if let Some(id) = message["delete"].as_u64() {
            let at = self.vars.iter().position(|var| var.id == id)?;
            let gone = self.vars.remove(at);
            self.changed();
            // Saved or not: a key the user deleted opens nothing any more.
            if gone.ssh.is_some() {
                ssh::remove(Path::new(gone.value.expose_secret()));
            }
            return None;
        }
        if let Some(text) = message["import"].as_str() {
            let answer = self.import(text, &message["scope"], message["risky"].as_str());
            return Some(answer_to(message, answer));
        }
        None
    }

    /// Reads what was kept again when it could not be read, as after the
    /// keyring was unlocked; saves again what could not be saved.
    fn retry(&mut self) {
        self.load();
        if self.unsaved.is_none() || self.unread.is_some() {
            share(self.owner, &self.vars);
            return;
        }
        self.changed();
    }

    /// What an agent is told of the key made for agents ([`agents`]), made
    /// now if there is none.
    pub(crate) fn key_for(&mut self, asked: &Asked) -> Result<String, String> {
        let _turn = self.turn()?;
        self.refresh();
        if let Some(unread) = &self.unread {
            return Err(format!(
                "the app can't read what it keeps: {unread}. Ask the user to unlock the keyring, then press Try again in Settings, Environment"
            ));
        }
        let worked = ssh::hosts(&asked.hosts)?;
        let given = given_to(&self.vars, Some(&asked.cwd), Some(&asked.agent), |vars| {
            vars.iter().find(|var| var.ssh.is_some()).map(|var| var.id)
        });
        let id = match given {
            Some(id) => id,
            None if self.vars.iter().any(|var| var.ssh.is_some()) => {
                return Err("the user keeps an SSH key for agents, but not for you in this folder: ask them, they change that in Settings, Environment".to_owned());
            },
            None => self.make_key()?,
        };
        let noted = self.note(id, worked)?;
        let var = self.vars.iter().find(|var| var.id == id);
        let key = var.and_then(|var| Some((var, var.ssh.as_ref()?)));
        let (var, key) = key.ok_or("the key is gone")?;
        let path = Path::new(var.value.expose_secret());
        if !path.is_file() {
            return Err(format!(
                "the key's file is gone: ask the user to delete {} in Settings, Environment, then ask for it again",
                var.name
            ));
        }
        let mut told = ssh::told(path, key);
        if noted {
            told.push_str(
                "\n\nNoted. The user confirms it in Settings, Environment before later chats are told.",
            );
        }
        Ok(told)
    }

    /// Notes that an agent says the key `id` works on `hosts`: whether one is
    /// new.
    fn note(&mut self, id: u64, hosts: Vec<String>) -> Result<bool, String> {
        let before = self.vars.clone();
        let Some(key) = self
            .vars
            .iter_mut()
            .find(|var| var.id == id)
            .and_then(|var| var.ssh.as_mut())
        else {
            return Ok(false);
        };
        if !key.note(hosts)? {
            return Ok(false);
        }
        self.commit(before).map(|()| true)
    }

    /// Takes what the user says of a host an agent noted.
    fn settle(&mut self, asked: &Value) -> Result<(), String> {
        let before = self.vars.clone();
        let id = asked["id"].as_u64();
        let key = self.vars.iter_mut().find(|var| Some(var.id) == id);
        let key = key
            .and_then(|var| var.ssh.as_mut())
            .ok_or("the key is gone")?;
        let host = asked["name"].as_str().unwrap_or_default();
        key.settle(host, asked["keep"] == true)?;
        self.commit(before)
    }

    /// Makes an SSH key and the variable that names its file, given
    /// everywhere, under a name no other has.
    fn make_key(&mut self) -> Result<u64, String> {
        let name = (1..)
            .map(|count| match count {
                1 => KEY.to_owned(),
                _ => format!("{KEY}_{count}"),
            })
            .find(|name| self.vars.iter().all(|var| var.name != *name))
            .ok_or("no name is free")?;
        let (before, unsaved) = (self.vars.clone(), self.unsaved.clone());
        let dir = self.keys.as_ref().ok_or("this app keeps no files")?;
        let (path, public) = ssh::generate(dir)?;
        let added = path
            .to_str()
            .ok_or_else(|| "the key's folder has a name that is not text".to_owned())
            .and_then(|value| self.add(name, value, false, Scope::Everywhere))
            .and_then(|id| {
                if let Some(var) = self.vars.last_mut() {
                    var.ssh = Some(SshKey {
                        public,
                        hosts: Vec::new(),
                        waiting: Vec::new(),
                    });
                }
                self.commit(before.clone()).map(|()| id)
            });
        // One the next launch would not know must never reach a host: the
        // user would have put it there for nothing.
        let added = match (added, self.unsaved.take()) {
            (Ok(_), Some(error)) => {
                self.vars = before;
                share(self.owner, &self.vars);
                Err(format!(
                    "no key was made, as the app can't save it: {error}. Tell the user, and ask again once that is mended"
                ))
            },
            (added, _) => added,
        };
        // As it was before: that is still what is not saved.
        if added.is_err() {
            self.unsaved = unsaved;
            ssh::remove(&path);
        }
        added
    }

    /// Answers the agents that asked since.
    fn answer_agents(&mut self) {
        while let Some(ask) = self.listens.as_ref().and_then(|on| on.asks.try_recv().ok()) {
            // One that stopped waiting has gone.
            let _ = ask.tell.send(self.key_for(&ask.asked));
        }
    }

    /// Whether no other variable than `id` has `name` in `scope`.
    fn check_free(&self, id: Option<u64>, name: &str, scope: &Scope) -> Result<(), String> {
        let clash = self
            .vars
            .iter()
            .any(|var| Some(var.id) != id && var.name == name && var.scope == *scope);
        if clash {
            return Err(format!("{name} is already given there"));
        }
        Ok(())
    }

    fn save_one(&mut self, asked: &Value) -> Result<u64, String> {
        let name = asked["name"].as_str().unwrap_or_default().trim().to_owned();
        check_name(&name)?;
        let scope = Scope::from_json(&asked["scope"])?;
        let value = asked["value"].as_str();
        if let Some(value) = value {
            check_value(value)?;
        }
        let secret = asked["secret"].as_bool().unwrap_or(true);
        let id = asked["id"].as_u64();
        self.check_free(id, &name, &scope)?;
        let id = match id {
            Some(id) => {
                let var = self
                    .vars
                    .iter_mut()
                    .find(|var| var.id == id)
                    .ok_or_else(|| "that variable is gone".to_owned())?;
                // Its value stays the file that was made for it.
                if let Some(ssh) = &mut var.ssh {
                    if !asked["hosts"].is_null() {
                        ssh.set(ssh::hosts(&asked["hosts"])?);
                    }
                    var.name = name;
                    var.scope = scope;
                    return Ok(id);
                }
                // Plain, every mod reads it: only who knows it may show it.
                if var.secret && !secret && value.is_none() {
                    return Err("type its value again to make it plain".to_owned());
                }
                var.name = name;
                var.secret = secret;
                var.scope = scope;
                if let Some(value) = value {
                    var.value = SecretString::from(value.to_owned());
                }
                id
            },
            None => {
                let value = value.ok_or_else(|| "give it a value".to_owned())?;
                self.add(name, value, secret, scope)?
            },
        };
        Ok(id)
    }

    fn add(
        &mut self,
        name: String,
        value: &str,
        secret: bool,
        scope: Scope,
    ) -> Result<u64, String> {
        if self.vars.len() >= MAX_VARS {
            return Err(format!("at most {MAX_VARS} variables are kept"));
        }
        // By the time too, so that two profiles that could not save give two
        // variables no one id: the page changes and deletes by it.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        let id = self.next.max(u64::try_from(now).unwrap_or(0));
        self.next = id + 1;
        self.vars.push(Var {
            id,
            name,
            value: SecretString::from(value.to_owned()),
            secret,
            scope,
            ssh: None,
        });
        Ok(id)
    }

    /// `risky` says what to do with names a tool may run: `keep` or `leave`
    /// them; else nothing is imported while there are some, and they are
    /// named.
    fn import(&mut self, text: &str, scope: &Value, risky: Option<&str>) -> Value {
        let scope = if scope.is_null() {
            Scope::Everywhere
        } else {
            match Scope::from_json(scope) {
                Ok(scope) => scope,
                Err(error) => return json!({ "imported": 0, "errors": [error] }),
            }
        };
        let before = self.vars.clone();
        let (mut found, mut errors) = dotenv(text);
        match risky {
            Some("keep") => {},
            Some("leave") => found.retain(|(name, _)| !is_risky(name)),
            _ => {
                let mut asks: Vec<&str> = found
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .filter(|name| is_risky(name))
                    .collect();
                asks.sort_unstable();
                asks.dedup();
                if !asks.is_empty() {
                    return json!({ "asks": asks });
                }
            },
        }
        let mut imported = 0;
        for (name, value) in found {
            if let Err(error) = check_value(&value) {
                errors.push(format!("{name}: {error}"));
                continue;
            }
            if let Some(var) = self
                .vars
                .iter_mut()
                .find(|var| var.name == name && var.scope == scope)
            {
                if var.ssh.is_some() {
                    errors.push(format!("{name}: an SSH key made here; delete it first"));
                    continue;
                }
                // Kept as a secret, as every imported value is: the line may
                // hold a token the plain one never did.
                var.value = SecretString::from(value);
                var.secret = true;
                imported += 1;
                continue;
            }
            match self.add(name.clone(), &value, true, scope.clone()) {
                Ok(_) => imported += 1,
                Err(error) => errors.push(format!("{name}: {error}")),
            }
        }
        if imported > 0
            && let Err(error) = self.commit(before)
        {
            return json!({ "imported": 0, "errors": [error] });
        }
        json!({ "imported": imported, "errors": errors })
    }
}

/// `answer` with the `request` of the message it is for: the page may have
/// moved on to another import since.
fn answer_to(message: &Value, mut answer: Value) -> Value {
    if !message["request"].is_null() {
        answer["request"] = message["request"].clone();
    }
    answer
}

impl Drop for Env {
    /// The provider was stopped or removed: what it shared goes with it.
    fn drop(&mut self) {
        forget(self.owner);
    }
}

impl Native for Env {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.editors = Mods::from_settings(host.settings(), "env");
        if self.keep.is_none() {
            self.keep = Some(Box::new(Secrets(host.clone())));
        }
        self.keys = host.files_dir().map(|dir| dir.join("ssh"));
        // The user's, not the profile's: the keyring has one record for all.
        self.lock = self
            .keys
            .as_ref()
            .map(|_| moonframe_packages::paths::state_dir().join("env.lock"));
        self.load();
        if let Some(error) = &self.unread {
            tracing::warn!("env: {error}");
        }
        // Without it, a key there is still told of.
        match Listens::start(host) {
            Ok(listens) => self.listens = Some(listens),
            Err(error) => tracing::info!("env: agents can't ask for an SSH key: {error}"),
        }
        // Read or not, launches waiting for it go on.
        share(self.owner, &self.vars);
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, host: &Handle) {
        self.answer_agents();
        self.publish(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if !self.editors.allows(from) {
            return;
        }
        if let Some(answer) = self.manage(&to_json(&message))
            && let Ok(answer) = moonframe_providers::from_json(&answer)
        {
            host.send(from, answer);
        }
        self.publish(host);
    }
}
