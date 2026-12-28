//! An SSH key made for the agents, so they reach the user's hosts without a
//! key of the user's own: a variable whose value is the path of its public
//! half (`AGENT_SSH_KEY`), with that half and the hosts it works on. The app
//! makes it when an agent first asks. Scoped as any variable; a new chat it
//! is given to is told of it, by [`words`].
//!
//! The private half is in the system's keyring, never in a file nor in this
//! record ([`key`](crate::key)). The app logs in with it for a chat that
//! asked, for a while ([`signer`](crate::signer)). That limits what the app
//! signs, not who may read the keyring: on Linux any program of the user's
//! session can while it is unlocked, and the page says so.

use {
    crate::{Scope, Var},
    serde_json::{Value, json},
    std::path::Path,
};

#[cfg(feature = "provider")]
use std::{io::Write as _, path::PathBuf};

/// Most hosts a key names.
const MAX_HOSTS: usize = 50;
/// Longest `user@host`.
const MAX_HOST: usize = 255;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshKey {
    /// The line for a host's `authorized_keys`.
    pub public: String,
    /// Where the user says it works, each as `ssh` takes it: chats given the
    /// key are told of these.
    pub hosts: Vec<String>,
    /// Where an agent says it works, until the user confirms or dismisses
    /// it: no other chat hears of one, as an agent may have been tricked.
    pub waiting: Vec<String>,
    /// The folder it is limited to, if it is, as it was when the user chose
    /// it, with no link left in it. An agent asks for the key as it runs, so
    /// a folder it moved or linked since must not count.
    pub within: Option<String>,
}

impl SshKey {
    /// [`Scope::fit`] for a key, whose folder is never looked up again; nor
    /// is `folder`, the asking chat's.
    pub(crate) fn fit(
        &self,
        scope: &Scope,
        folder: Option<&Path>,
        agent: Option<&str>,
    ) -> Option<usize> {
        if !matches!(scope, Scope::Folder(_)) {
            return scope.fit(None, agent, None, &|_| None);
        }
        let within = Path::new(self.within.as_deref()?);
        let fits = folder?.starts_with(within);
        fits.then(|| 1 + within.components().count())
    }

    /// Keeps the `hosts` an agent names that it does not know yet, for the
    /// user to confirm: whether there was one.
    #[cfg(feature = "provider")]
    pub(crate) fn note(&mut self, hosts: Vec<String>) -> Result<bool, String> {
        let before = self.waiting.len();
        for host in hosts {
            if !self.hosts.contains(&host) && !self.waiting.contains(&host) {
                self.waiting.push(host);
            }
        }
        if self.waiting.len() > before.max(MAX_HOSTS) {
            self.waiting.truncate(before);
            return Err(format!(
                "{MAX_HOSTS} hosts wait for the user already, in Settings, Environment"
            ));
        }
        Ok(self.waiting.len() > before)
    }

    /// What the user says of `host`, which waits: `keep` it, or not.
    #[cfg(feature = "provider")]
    pub(crate) fn settle(&mut self, host: &str, keep: bool) -> Result<(), String> {
        let at = self.waiting.iter().position(|one| one == host);
        let at = at.ok_or_else(|| format!("{host} no longer waits"))?;
        if keep && self.hosts.len() >= MAX_HOSTS {
            return Err(too_many());
        }
        let host = self.waiting.remove(at);
        if keep && !self.hosts.contains(&host) {
            self.hosts.push(host);
        }
        Ok(())
    }

    /// Takes the `hosts` the user typed; one of them no longer waits.
    #[cfg(feature = "provider")]
    pub(crate) fn set(&mut self, hosts: Vec<String>) {
        self.waiting.retain(|host| !hosts.contains(host));
        self.hosts = hosts;
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({ "public": self.public, "hosts": self.hosts, "waiting": self.waiting, "within": self.within })
    }

    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            public: value["public"].as_str()?.to_owned(),
            hosts: kept(&value["hosts"]),
            waiting: kept(&value["waiting"]),
            within: value["within"].as_str().map(str::to_owned),
        })
    }
}

/// The hosts of a list, each once. They are written into commands and told
/// to agents, so only what a login and a host are made of is taken. None are
/// in a null, nor in an empty map, which an empty Luau table comes as.
pub(crate) fn hosts(list: &Value) -> Result<Vec<String>, String> {
    let wrong = || "`hosts` is a list of names, each as host or user@host".to_owned();
    let list = match list {
        Value::Null => return Ok(Vec::new()),
        Value::Object(map) if map.is_empty() => return Ok(Vec::new()),
        list => list.as_array().ok_or_else(wrong)?,
    };
    let mut hosts: Vec<String> = Vec::new();
    for host in list {
        let host = host.as_str().ok_or_else(wrong)?.trim();
        if host.is_empty() || hosts.iter().any(|one| one == host) {
            continue;
        }
        check_host(host)?;
        hosts.push(host.to_owned());
    }
    if hosts.len() > MAX_HOSTS {
        return Err(too_many());
    }
    Ok(hosts)
}

/// The hosts of a list the record kept, without any that is none. However
/// many: two profiles' joined may pass the most one may add.
fn kept(list: &Value) -> Vec<String> {
    let hosts = list.as_array().into_iter().flatten();
    hosts
        .filter_map(Value::as_str)
        .filter(|host| check_host(host).is_ok())
        .map(str::to_owned)
        .collect()
}

fn too_many() -> String {
    format!("a key names at most {MAX_HOSTS} hosts")
}

fn check_host(host: &str) -> Result<(), String> {
    let fail = || format!("`{host}` is not a host: write it as host or user@host");
    let (user, name) = host.split_once('@').unwrap_or(("me", host));
    let plain = |text: &str, more: &str| {
        !text.is_empty()
            && !text.starts_with('-')
            && text
                .chars()
                .all(|one| one.is_ascii_alphanumeric() || more.contains(one))
    };
    if host.len() > MAX_HOST || !plain(user, "._-") || !plain(name, "._-:") {
        return Err(fail());
    }
    // More than one is an IPv6 address.
    if name.matches(':').count() == 1 {
        return Err(format!(
            "`{host}`: give its port in ~/.ssh/config, and its name there here"
        ));
    }
    Ok(())
}

/// What a new chat is told while there is no key.
pub(crate) const NONE_YET: &str = "# SSH to the user's hosts\n\
     When a task needs one of the user's hosts, call the `ssh_key` tool (moonframe-ssh), if \
     you have it: the app makes an SSH key for agents, and says how to use it. Do not make one yourself, nor use the \
     user's own keys unless they ask you to.";

/// What an agent given `keys` is told; none without one. It has the `ssh_key`
/// tool, without which no key is of use.
pub(crate) fn words(keys: &[(&str, &SshKey)]) -> Option<String> {
    let told: Vec<String> = keys
        .iter()
        .map(|(name, key)| format!("- `{name}`. {}", known(key)))
        .collect();
    if told.is_empty() {
        return None;
    }
    Some(format!(
        "# SSH to the user's hosts\n\
         The app has an SSH key for agents:\n\
         {}\n\
         When a task needs one of the user's hosts, call the `ssh_key` tool (moonframe-ssh), if \
         you have it, which says how to log in with it. Do not use the user's own keys instead \
         unless they ask you to.",
        told.join("\n")
    ))
}

fn known(key: &SshKey) -> String {
    if key.hosts.is_empty() {
        return "It is not known to work on any host yet.".to_owned();
    }
    format!("Known to work on: {}.", key.hosts.join(", "))
}

/// What the `ssh_key` tool says of `key`, whose public half is at `path`,
/// while the app signs at `socket`.
///
/// The options keep the user's own `ssh` settings from passing the socket on
/// to a host (`ForwardAgent`), or from leaving a connection open that any
/// program could use (`ControlPath`).
#[cfg(feature = "provider")]
pub(crate) fn told(path: &Path, key: &SshKey, socket: &Path) -> String {
    let (public, socket) = (quoted(path), quoted(socket));
    format!(
        "Public key: {}\n{}\n\n\
         Connect with `ssh -i {public} -o IdentityAgent={socket} -o IdentitiesOnly=yes -o \
         ForwardAgent=no -o ControlPath=none -o BatchMode=yes HOST`; `scp`, `rsync -e` and \
         `GIT_SSH_COMMAND` take the same options. Never forward the agent to a host. If ssh does \
         not know the host's own key, ask the user before accepting it. The app signs these \
         logins, only for what this chat runs, until it has not been used for 10 minutes: if ssh \
         then can't reach the agent, call this tool again. Do not use the user's own keys instead \
         unless they ask you to.\n\n\
         A host that refuses it does not have its public half yet. Show the user the public key to \
         add to `~/.ssh/authorized_keys` there, or this command to run themselves, which adds it \
         with their own login: `ssh-copy-id -f -i {public} HOST`. Then wait for them. Once a \
         login works, call this tool with that host in `hosts`.",
        key.public,
        known(key)
    )
}

/// `path` as one word of a shell's.
#[cfg(feature = "provider")]
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// Writes the public half in `dir`, which `ssh` picks the key by: its path.
#[cfg(feature = "provider")]
pub(crate) fn write_public(dir: &Path, public: &str) -> Result<PathBuf, String> {
    let failed = |error: std::io::Error| format!("no file for the public key: {error}");
    private_dir(dir).map_err(failed)?;
    for count in 1..=1000 {
        let path = match count {
            1 => dir.join("agent_ed25519.pub"),
            _ => dir.join(format!("agent_ed25519_{count}.pub")),
        };
        let made = std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&path);
        match made {
            Ok(mut file) => {
                return writeln!(file, "{public}").map(|()| path).map_err(failed);
            },
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {},
            Err(error) => return Err(failed(error)),
        }
    }
    Err("too many keys are kept; delete some first".to_owned())
}

/// Removes the files of the key at `path`: its public half, and the private
/// one an early build kept beside it.
#[cfg(feature = "provider")]
pub(crate) fn remove(path: &Path) {
    for file in [path.to_owned(), public_of(path)] {
        if let Err(error) = std::fs::remove_file(&file)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("env: {} is still there: {error}", file.display());
        }
    }
}

#[cfg(feature = "provider")]
fn public_of(path: &Path) -> PathBuf {
    let mut public = path.as_os_str().to_owned();
    public.push(".pub");
    public.into()
}

#[cfg(feature = "provider")]
fn private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// The keys among `vars`, as [`words`] takes them.
pub(crate) fn keys<'a>(vars: &[&'a Var]) -> Vec<(&'a str, &'a SshKey)> {
    vars.iter()
        .filter_map(|var| Some((var.name.as_str(), var.ssh.as_ref()?)))
        .collect()
}
