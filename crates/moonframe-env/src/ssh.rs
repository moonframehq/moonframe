//! An SSH key made for the agents, so they reach the user's hosts without a
//! key of the user's own: a variable whose value is the private key's path
//! (`AGENT_SSH_KEY`), with its public half and the hosts it works on. The app
//! makes it when an agent first asks. Scoped as any variable; a new chat it
//! is given to is told of it, by [`words`].
//!
//! The private key is a file only the user can open, as `ssh -i` needs one:
//! it never goes through a mod, nor into the record. It has no passphrase,
//! which an agent could not type.

use {
    crate::Var,
    serde_json::{Value, json},
    std::path::Path,
};

#[cfg(feature = "provider")]
use std::{
    path::PathBuf,
    process::{Command, Stdio},
};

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
}

impl SshKey {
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
        json!({ "public": self.public, "hosts": self.hosts, "waiting": self.waiting })
    }

    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            public: value["public"].as_str()?.to_owned(),
            hosts: kept(&value["hosts"]),
            waiting: kept(&value["waiting"]),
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

/// How to connect, whichever key it is.
const CONNECT: &str = "Connect with `ssh -i KEY_PATH -o IdentitiesOnly=yes -o BatchMode=yes HOST`; `scp`, `rsync -e` and `GIT_SSH_COMMAND` take the same options. If ssh does not know the host's own key, ask the user before accepting it.";

/// The user's keys stay theirs, and the agents' private one where it is.
const CARE: &str = "Never print, copy or send the private key, and do not use the user's own keys instead unless they ask you to.";

/// What a new chat is told while there is no key.
pub(crate) const NONE_YET: &str = "# SSH to the user's hosts\n\
     When a task needs one of the user's hosts, call the `ssh_key` tool (moonframe-ssh), if \
     you have it: the app makes an SSH key for agents, and says how to use it. Do not make one yourself, nor use the \
     user's own keys unless they ask you to.";

/// What an agent given `vars` is told of the keys among them; none without
/// one whose file is there. `asks` says it has the `ssh_key` tool.
pub(crate) fn words(vars: &[(&str, &Path, &SshKey)], asks: bool) -> Option<String> {
    let told: Vec<String> = vars
        .iter()
        .filter(|(_, path, _)| path.is_file())
        .map(|(name, path, key)| {
            format!(
                "- `{name}`, the private key at `{}`. {}",
                path.display(),
                known(key)
            )
        })
        .collect();
    if told.is_empty() {
        return None;
    }
    let tool = if asks {
        " The `ssh_key` tool (moonframe-ssh), if you have it, gives its public half for the user \
         to add to a host that refuses it; call it with `hosts` once a login to another one works."
    } else {
        ""
    };
    Some(format!(
        "# SSH to the user's hosts\n\
         When a task needs one of them, use the SSH key the app made for agents:\n\
         {}\n\
         {CONNECT} {CARE}{tool}",
        told.join("\n")
    ))
}

fn known(key: &SshKey) -> String {
    if key.hosts.is_empty() {
        return "It is not known to work on any host yet.".to_owned();
    }
    format!("Known to work on: {}.", key.hosts.join(", "))
}

/// What the `ssh_key` tool says of the key at `path`.
#[cfg(feature = "provider")]
pub(crate) fn told(path: &Path, key: &SshKey) -> String {
    let public = public_of(path);
    let public = public.to_string_lossy().replace('\'', "'\\''");
    format!(
        "Private key: {}\nPublic key: {}\n{}\n\n{CONNECT} {CARE}\n\n\
         A host that refuses it does not have its public half yet. Show the user the public key to \
         add to `~/.ssh/authorized_keys` there, or this command to run themselves, which adds it \
         with their own login: `ssh-copy-id -f -i '{public}' HOST`. Then wait for them. Once a \
         login works, call this tool with that host in `hosts`.",
        path.display(),
        key.public,
        known(key)
    )
}

/// Makes a key in `dir`, which is closed to others: its private half's path,
/// and its public line. Runs `ssh-keygen`, so never on the window's thread.
#[cfg(feature = "provider")]
pub(crate) fn generate(dir: &Path) -> Result<(PathBuf, String), String> {
    private_dir(dir).map_err(|error| format!("no folder for the key: {error}"))?;
    let path = (1..=1000)
        .map(|count| match count {
            1 => dir.join("agent_ed25519"),
            _ => dir.join(format!("agent_ed25519_{count}")),
        })
        .find(|path| !path.exists() && !public_of(path).exists())
        .ok_or_else(|| "too many keys are kept; delete some first".to_owned())?;
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&path)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("ssh-keygen can't run, is OpenSSH installed? {error}"))?;
    if !made.status.success() {
        remove(&path);
        let why = String::from_utf8_lossy(&made.stderr);
        return Err(format!("ssh-keygen made no key: {}", why.trim()));
    }
    match named(&path) {
        Ok(line) => Ok((path, line)),
        Err(error) => {
            remove(&path);
            Err(format!("the new key can't be read: {error}"))
        },
    }
}

/// Reads the public line, and says in it whose it is: `ssh-keygen` names it
/// `me@laptop`, as it does a key of the user's own, and a host's
/// `authorized_keys` should tell the two apart.
#[cfg(feature = "provider")]
fn named(path: &Path) -> std::io::Result<String> {
    let public = public_of(path);
    let line = std::fs::read_to_string(&public)?;
    let mut parts = line.trim().splitn(3, ' ');
    let (Some(kind), Some(key)) = (parts.next(), parts.next()) else {
        return Err(std::io::Error::other("it has no public line"));
    };
    let line = format!("{kind} {key} agents-of-{}", parts.next().unwrap_or("me"));
    std::fs::write(&public, format!("{line}\n"))?;
    Ok(line)
}

/// Forgets the key at `path`, both halves.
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
pub(crate) fn keys<'a>(vars: &[&'a Var]) -> Vec<(&'a str, &'a Path, &'a SshKey)> {
    use secrecy::ExposeSecret as _;
    vars.iter()
        .filter_map(|var| {
            let key = var.ssh.as_ref()?;
            Some((var.name.as_str(), Path::new(var.value.expose_secret()), key))
        })
        .collect()
}
