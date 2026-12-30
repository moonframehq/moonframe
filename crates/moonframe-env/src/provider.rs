//! The `env` native provider: reads the variables from its `secrets` as it
//! starts, on its own thread, shares them for launches, publishes what may
//! be shown of them, and takes the page's changes.

// keep-sorted start
mod changes;
mod commits;
mod consent;
mod signing_store;
// keep-sorted end

pub use consent::{Question, SigningPrompt};
use {
    crate::{
        SshKey,
        agents::{Ask, Asker, Listens},
        chats::{self, Chat},
        forget, given_to,
        key::{self, Private},
        merge::merge,
        share,
        signer::Open,
        ssh,
        var::{MAX_VARS, Scope, Var, check_name, check_value, dotenv, is_risky, real_folder},
    },
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, to_json},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{
        fs::{self, File},
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        time::Duration,
    },
};

/// The secret the record is kept as.
const NAME: &str = "env";

/// What the variable of the key made for agents is called.
const KEY: &str = "AGENT_SSH_KEY";

/// Most bytes the record takes as the secrets store keeps it, a JSON string
/// in an object: the store keeps 64 KiB a provider, its name and braces in.
/// The private halves of the keys are beside it there.
const MAX_KEPT: usize = 63 * 1024;

/// Tells provider instances apart, so one stopping never takes back what a
/// newer one shared.
static INSTANCES: AtomicU64 = AtomicU64::new(1);

pub fn native() -> Box<dyn Native> {
    Box::new(Env::new(None))
}

/// Only an embedding host can provide this confirmation channel.
pub fn native_with_signing(show: fn(SigningPrompt), copy: fn(String)) -> Box<dyn Native> {
    let mut env = Env::new(None);
    (env.show, env.copy) = (Some(show), Some(copy));
    Box::new(env)
}

/// Where the record is.
pub(crate) trait Keep: Send {
    fn load(&self) -> Result<Option<SecretString>, String>;
    fn save(&self, record: &SecretString) -> Result<(), String>;
    /// An agent key, by its public identifier.
    fn private(&self, name: &str) -> Result<Option<SecretString>, String>;
    /// Keeps one, or forgets it. Refused where it would be in a plain file.
    fn set_private(&self, name: &str, private: Option<&SecretString>) -> Result<(), String>;
    /// Signing always requires a persistent system keyring.
    fn keyring(&self) -> bool {
        false
    }
    /// Whether all this is in a plain file, as this build has no keyring.
    fn in_file(&self) -> bool {
        false
    }
}

/// The provider's own secrets.
struct Secrets(Handle);

impl Secrets {
    fn get(&self, name: &str) -> Result<Option<SecretString>, String> {
        let answer = self
            .0
            .host_call("secrets", "get", &json!({ "name": name }).to_string())?;
        let answer: Value =
            serde_json::from_str(&answer).map_err(|_| "secrets: no answer".to_owned())?;
        Ok(answer["value"]
            .as_str()
            .map(|text| SecretString::from(text.to_owned())))
    }

    fn set(&self, name: &str, value: &SecretString) -> Result<(), String> {
        let args = json!({ "name": name, "value": value.expose_secret() });
        self.0
            .host_call("secrets", "set", &args.to_string())
            .map(drop)
    }
}

impl Keep for Secrets {
    fn keyring(&self) -> bool {
        self.0.secrets_in_keyring()
    }

    fn load(&self) -> Result<Option<SecretString>, String> {
        self.get(NAME)
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        self.set(NAME, record)
    }

    fn private(&self, name: &str) -> Result<Option<SecretString>, String> {
        self.get(name)
    }

    fn set_private(&self, name: &str, private: Option<&SecretString>) -> Result<(), String> {
        let Some(private) = private else {
            let args = json!({ "name": name }).to_string();
            return self.0.host_call("secrets", "delete", &args).map(drop);
        };
        if !self.0.secrets_in_keyring() {
            // The page says so too, by `in_file`.
            return Err(
                "this build of the app has no keyring, and any program could copy the key from a file. A released app keeps it in the Keychain".to_owned(),
            );
        }
        self.set(name, private)
    }

    fn in_file(&self) -> bool {
        // Without a folder of its own the app keeps nothing at all.
        self.0.files_dir().is_some() && !self.0.secrets_in_keyring()
    }
}

pub(crate) struct Env {
    /// This instance, for [`share`] and [`forget`].
    owner: u64,
    keep: Option<Box<dyn Keep>>,
    /// Where the public halves of the SSH keys it makes are.
    pub(crate) keys: Option<PathBuf>,
    /// The file that gives one app or profile at a time the turn to change
    /// the record; None when nothing is kept.
    pub(crate) lock: Option<PathBuf>,
    /// Agents that ask for one.
    listens: Option<Listens>,
    /// The chats that may log in with one now.
    opens: Vec<Open>,
    grants: Vec<commits::Grant>,
    pending: Vec<commits::Pending>,
    pub(crate) show: Option<fn(SigningPrompt)>,
    /// Puts what the user approved copying on the clipboard.
    pub(crate) copy: Option<fn(String)>,
    waiting: Option<consent::Waiting>,
    pub(crate) vars: Vec<Var>,
    /// The variables as last read or saved: what differs is not saved yet.
    base: Vec<Var>,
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
            opens: Vec::new(),
            grants: Vec::new(),
            pending: Vec::new(),
            show: None,
            copy: None,
            waiting: None,
            vars: Vec::new(),
            base: Vec::new(),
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
        let kept = kept.unwrap_or_else(|| SecretString::from("{}".to_owned()));
        let Ok(kept) = serde_json::from_str::<Value>(kept.expose_secret()) else {
            self.unread = Some("the saved variables can't be read".to_owned());
            return;
        };
        let mut theirs: Vec<Var> = kept["vars"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Var::from_kept)
            // Signing permissions can only come from the dedicated keyring entry.
            .filter(|var| var.gpg.is_none())
            .collect();
        match signing_store::load(keep.as_ref()) {
            Ok(Some(row)) => theirs.push(row),
            Ok(None) => {},
            Err(error) => {
                self.unread = Some(error);
                return;
            },
        }
        let base = std::mem::replace(&mut self.base, theirs.clone());
        self.vars = merge(&base, std::mem::take(&mut self.vars), theirs);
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
        let vars: Vec<Value> = self
            .vars
            .iter()
            .filter(|v| v.gpg.is_none())
            .map(Var::to_kept)
            .collect();
        keep.save(&SecretString::from(json!({"vars":vars}).to_string()))?;
        self.base.clone_from(&self.vars);
        Ok(())
    }

    fn record(&self) -> String {
        let vars: Vec<Value> = self.vars.iter().map(Var::to_kept).collect();
        json!({ "vars": vars }).to_string()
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
        if let Some(pending) = self.pending.first() {
            shown["pending_commit"] = json!(pending.id);
        }
        if let Some(error) = &self.unsaved {
            shown["unsaved"] = json!(error);
        }
        if let Some(error) = &self.unread {
            shown["unread"] = json!(error);
        }
        if cfg!(unix)
            && self.show.is_some()
            && self.listens.is_some()
            && self.keep.as_ref().is_some_and(|keep| keep.keyring())
        {
            shown["commit_signing"] = json!(true);
        }
        if self.keep.as_ref().is_some_and(|keep| keep.in_file()) {
            shown["in_file"] = json!(true);
        } else if cfg!(target_os = "linux") {
            // Its Secret Service answers any program of the user's session.
            shown["open_keyring"] = json!(true);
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
    fn process(&mut self, message: &Value, gate: &mut consent::Gate) -> Option<Value> {
        if let Some(id) = message["review_commit"].as_u64() {
            self.review_commit(id, gate);
            return None;
        }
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
            return Some(answer_to(message, json!({"error":error})));
        }
        if let Some(id) = message["export_revocation"].as_u64() {
            return Some(
                self.export_revocation(id, gate)
                    .unwrap_or_else(|error| answer_to(message, json!({"error":error}))),
            );
        }
        if message["make_ssh"] == true {
            let answer = match self.make_first_key() {
                Ok(id) => json!({"saved":id}),
                Err(error) => json!({"error":error}),
            };
            return Some(answer_to(message, answer));
        }
        if message["save"].is_object() {
            let answer = match self.save_row(&message["save"], gate) {
                Ok(id) => json!({"saved":id}),
                Err(error) => json!({"error":error}),
            };
            return Some(answer_to(message, answer));
        }
        if message["host"].is_object() {
            return self
                .settle(&message["host"])
                .err()
                .map(|error| json!({ "error": error }));
        }
        if let Some(id) = message["delete"].as_u64() {
            let at = self.vars.iter().position(|var| var.id == id)?;
            if let Some(key) = &self.vars[at].gpg {
                let question = Question::key(
                    "Delete signing key",
                    "This permanently deletes the private key and its revocation certificate. Save a backup first and remove the public key from your Git host.",
                    key,
                );
                if let Err(error) = gate.check(question) {
                    return Some(json!({"error":error}));
                }
            }
            // First: a key the user deleted must log in nowhere any more, so
            // its row stays until that is so.
            if let Err(error) = self.forget_key(at) {
                return Some(json!({ "error": error }));
            }
            self.vars.remove(at);
            self.changed();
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

    /// What an agent of `chat` is told of the key made for agents, made now
    /// if there is none; it says it just logged in to `hosts`. `open` lets the
    /// chat log in with a key, by its public half, and says at which socket.
    pub(crate) fn key_for(
        &mut self,
        chat: &Chat,
        hosts: &Value,
        open: impl FnOnce(&mut Self, &str) -> Result<PathBuf, String>,
    ) -> Result<String, String> {
        let _turn = self.turn()?;
        self.refresh();
        if let Some(unread) = &self.unread {
            return Err(format!(
                "the app can't read what it keeps: {unread}. Ask the user to unlock the keyring, then press Try again in Settings, Security"
            ));
        }
        let worked = ssh::hosts(hosts)?;
        let given = given_to(
            &self.vars,
            chat.folder.as_deref(),
            Some(&chat.agent),
            |vars| vars.iter().find(|var| var.ssh.is_some()).map(|var| var.id),
        );
        let id = match given {
            Some(id) => id,
            None if self.vars.iter().any(|var| var.ssh.is_some()) => {
                return Err("the user keeps an SSH key for agents, but not for you in this folder: ask them, they change that in Settings, Security".to_owned());
            },
            None => self.make_key()?,
        };
        let var = self.vars.iter().find(|var| var.id == id);
        let key = var.and_then(|var| Some((var, var.ssh.as_ref()?)));
        let (var, key) = key.ok_or("the key is gone")?;
        let public = key.public.clone();
        if self.private(&public)?.is_none() {
            return Err(format!(
                "the keyring no longer has the private half of {0}: ask the user to delete {0} in Settings, Security, then ask for a new one",
                var.name
            ));
        }
        let path = PathBuf::from(var.value.expose_secret());
        if !path.is_file() {
            fs::write(&path, format!("{public}\n"))
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        let noted = self.note(id, worked)?;
        let socket = open(self, &public)?;
        let var = self.vars.iter().find(|var| var.id == id);
        let key = var.and_then(|var| var.ssh.as_ref());
        let mut told = ssh::told(&path, key.ok_or("the key is gone")?, &socket);
        if noted {
            told.push_str(
                "\n\nNoted. The user confirms it in Settings, Security before later chats are told.",
            );
        }
        Ok(told)
    }

    /// The private half of the key `public`, from the keyring.
    fn private(&self, public: &str) -> Result<Option<Private>, String> {
        let (Some(keep), Some(name)) = (&self.keep, key::name(public)) else {
            return Ok(None);
        };
        let kept = keep.private(&name)?;
        Ok(kept.and_then(|kept| Private::from_kept(&kept, public)))
    }

    /// The socket where `chat` logs in with the key `public`, opened now or
    /// kept open longer.
    fn open(&mut self, chat: &Chat, public: &str, asker: Asker) -> Result<PathBuf, String> {
        let had = self
            .opens
            .iter_mut()
            .find(|open| open.pid == chat.pid && open.public == public);
        if let Some(open) = had {
            open.used = std::time::Instant::now();
            return Ok(open.path().to_owned());
        }
        // One of a key the chat had before.
        self.opens.retain(|open| open.pid != chat.pid);
        let open = Open::start(chat.pid, public, asker)?;
        let path = open.path().to_owned();
        self.opens.push(open);
        Ok(path)
    }

    /// The signature of `data` that logs `chat` in with the key `public`, if
    /// the user still gives it that key.
    pub(crate) fn sign(
        &mut self,
        chat: &Chat,
        public: &str,
        data: &[u8],
    ) -> Result<Vec<u8>, String> {
        let _turn = self.turn()?;
        self.refresh();
        if let Some(unread) = &self.unread {
            return Err(unread.clone());
        }
        let given = given_to(
            &self.vars,
            chat.folder.as_deref(),
            Some(&chat.agent),
            |vars| {
                vars.iter()
                    .filter_map(|var| var.ssh.as_ref())
                    .any(|key| key.public == public)
            },
        );
        if !given {
            return Err("the key is no longer this chat's".to_owned());
        }
        let private = self.private(public)?;
        Ok(private.ok_or("the keyring has no such key")?.sign(data))
    }

    /// Removes the key of the variable `at`, if it is one, for good.
    fn forget_key(&mut self, at: usize) -> Result<(), String> {
        let Some(var) = self.vars.get(at) else {
            return Ok(());
        };
        if let Some(key) = &var.gpg {
            self.keep
                .as_ref()
                .ok_or("No keyring")?
                .set_private(&key.name(), None)?;
            self.keep
                .as_ref()
                .ok_or("No keyring")?
                .set_private(signing_store::META, None)?;
            self.cancel_signing();
            return Ok(());
        }
        let Some(ssh) = &var.ssh else {
            return Ok(());
        };
        if let (Some(keep), Some(name)) = (&self.keep, key::name(&ssh.public)) {
            keep.set_private(&name, None)
                .map_err(|error| format!("{} is not deleted: {error}", var.name))?;
        }
        self.opens.retain(|open| open.public != ssh.public);
        ssh::remove(Path::new(var.value.expose_secret()));
        Ok(())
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

    /// The SSH key the user asks for before any agent did.
    fn make_first_key(&mut self) -> Result<u64, String> {
        if !cfg!(unix) {
            return Err("SSH keys for agents need Unix sockets".into());
        }
        if self.vars.iter().any(|var| var.ssh.is_some()) {
            return Err("There is already an SSH key for agents".into());
        }
        self.make_key()
    }

    /// Makes an SSH key and the variable that names its public half's file,
    /// given everywhere, under a name no other has.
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
        let keep = self.keep.as_ref().ok_or("this app keeps no secrets")?;
        let private = Private::generate()?;
        let public = private.public();
        let kept_as = key::name(&public).ok_or("the new key can't be read")?;
        keep.set_private(&kept_as, Some(&private.to_kept()))
            .map_err(|error| format!("no key was made: {error}. Tell the user"))?;
        let path = match ssh::write_public(dir, &public) {
            Ok(path) => path,
            Err(error) => {
                let _ = keep.set_private(&kept_as, None);
                return Err(error);
            },
        };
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
                        within: None,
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
            if let Some(Err(error)) =
                (self.keep.as_ref()).map(|keep| keep.set_private(&kept_as, None))
            {
                tracing::warn!("env: a key no host has stays in the keyring: {error}");
            }
        }
        added
    }

    /// Hears agents through `listens`.
    #[cfg(all(test, unix))]
    pub(crate) fn listen(&mut self, listens: Listens) {
        self.listens = Some(listens);
    }

    /// Answers the agents, and their logins, that asked since.
    pub(crate) fn answer_agents(&mut self) {
        self.expire_review();
        // Return to the provider mailbox between requests so that even a
        // busy signing socket cannot starve scope changes or deletion.
        if let Some((asker, ask)) = self
            .listens
            .as_ref()
            .and_then(|on| Some((on.asker.clone(), on.asks.try_recv().ok()?)))
        {
            asker.wake();
            match ask {
                Ask::Commit {
                    chat,
                    request,
                    tell,
                } => {
                    if let Err(error) = self.submit_commit(&chat, &request, tell.clone()) {
                        let _ = tell.send(Err(error));
                    }
                },
                Ask::Gpg { chat, tell } => {
                    let _ = tell.send(self.grant(&chat));
                },
                Ask::Key { chat, hosts, tell } => {
                    let told =
                        self.key_for(&chat, &hosts, |env, public| env.open(&chat, public, asker));
                    let _ = tell.send(told);
                },
                Ask::Sign {
                    pid,
                    public,
                    data,
                    tell,
                } => {
                    let _ = tell.send(self.log_in(pid, &public, &data));
                },
            }
        }
        self.opens.retain(|open| !open.left().is_zero());
    }

    /// [`sign`](Self::sign), for the chat whose program is `pid`, while it
    /// runs and may.
    fn log_in(&mut self, pid: u32, public: &str, data: &[u8]) -> Result<Vec<u8>, String> {
        let chat = chats::running(pid).ok_or("the chat has ended")?;
        let signed = self.sign(&chat, public, data)?;
        let open = self.opens.iter_mut().find(|open| open.pid == pid);
        // Closed while it asked.
        open.ok_or("the key is no longer open to this chat")?.used = std::time::Instant::now();
        Ok(signed)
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
                // Keep its public file path or fingerprint.
                if var.is_key() {
                    let within = match &scope {
                        // Not looked up again as its hosts, say, change.
                        Scope::Folder(_) if scope == var.scope && var.within().is_some() => {
                            var.within().map(str::to_owned)
                        },
                        Scope::Folder(folder) => Some(real_folder(folder)?),
                        _ => None,
                    };
                    if let Some(ssh) = &mut var.ssh
                        && !asked["hosts"].is_null()
                    {
                        ssh.set(ssh::hosts(&asked["hosts"])?);
                    }
                    var.set_within(within);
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
        let id = new_id()?;
        self.vars.push(Var {
            id,
            name,
            value: SecretString::from(value.to_owned()),
            secret,
            scope,
            gpg: None,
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
                if var.is_key() {
                    errors.push(format!("{name}: a key made here; delete it first"));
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

/// An id no other variable has, in this profile or one that shares the record
/// and could not save yet: the page changes and deletes by it, so it is never
/// given again nor changed. A Luau number holds up to 53 bits exactly.
fn new_id() -> Result<u64, String> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| format!("no randomness: {error}"))?;
    Ok(u64::from_le_bytes(bytes) >> 11)
}

/// Match an answer to the save, import or export that requested it.
fn answer_to(message: &Value, mut answer: Value) -> Value {
    for field in ["request", "export_revocation"] {
        if !message[field].is_null() {
            answer[field] = message[field].clone();
        }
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
        // Without it, no agent is told of a key either.
        match Listens::start(host) {
            Ok(listens) => self.listens = Some(listens),
            Err(error) => tracing::info!("env: agents cannot request keys: {error}"),
        }
        // Read or not, launches waiting for it go on.
        share(self.owner, &self.vars);
        self.publish(host);
        Ok(())
    }

    /// Close idle sockets and expire unanswered reviews.
    fn needs_tick(&self) -> bool {
        !self.opens.is_empty() || !self.pending.is_empty() || self.waiting.is_some()
    }

    fn next_tick(&self) -> Option<Duration> {
        self.opens
            .iter()
            .map(Open::left)
            .chain(self.pending.iter().map(commits::Pending::left))
            .chain(self.waiting.iter().map(consent::Waiting::left))
            .min()
    }

    fn tick(&mut self, host: &Handle) {
        self.finish_prompt(host);
        self.answer_agents();
        self.publish(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if !self.editors.allows(from) {
            return;
        }
        if let Some(answer) = self.request(host, from, to_json(&message))
            && let Ok(answer) = moonframe_providers::from_json(&answer)
        {
            host.send(from, answer);
        }
        self.publish(host);
    }
}
