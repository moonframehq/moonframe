//! One variable: its name, its value, whether that is a secret, and where it
//! is given. Also how a record of them is read and written, how a secret is
//! shown, and how a `.env` file is read.

use {
    crate::SshKey,
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::path::{Path, PathBuf},
};

/// Longest name.
pub(crate) const MAX_NAME: usize = 128;
/// Longest value: a record holds them all, and a keyring keeps 64 KiB.
pub(crate) const MAX_VALUE: usize = 8 * 1024;
/// Most variables kept.
pub(crate) const MAX_VARS: usize = 200;

/// Names the app or the system sets for a program, or that a shell or a
/// runtime runs as code (a startup file, a command, a module to load):
/// never the user's to set here, as a pasted `.env` could hide one.
const RESERVED: &[&str] = &[
    // keep-sorted start
    "_JAVA_OPTIONS",
    "BASH_ENV",
    "BASH_LOADABLES_PATH",
    "CDPATH",
    "DOTNET_STARTUP_HOOKS",
    "ENV",
    "EXINIT",
    "FPATH",
    "GCONV_PATH",
    "GVIMINIT",
    "HOME",
    "IFS",
    "JAVA_TOOL_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "KSH_ENV",
    "LESSCLOSE",
    "LESSOPEN",
    "LOGNAME",
    "NODE_OPTIONS",
    "NODE_PATH",
    "NODE_REPL_EXTERNAL_MODULE",
    "PATH",
    "PERL5DB",
    "PERL5LIB",
    "PERL5OPT",
    "PROMPT_COMMAND",
    "PS1",
    "PS4",
    "PWD",
    "PYTHONBREAKPOINT",
    "PYTHONHOME",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "RUBYLIB",
    "RUBYOPT",
    "SHELL",
    "SHELLOPTS",
    "SSH_ASKPASS",
    "SUDO_ASKPASS",
    "TERM",
    "USER",
    "VIMINIT",
    "ZDOTDIR",
    // keep-sorted end
];
/// Git runs what many of its variables say (a pager, an editor, a proxy, any
/// setting by `GIT_CONFIG_*`) and gains more, so only these of its names are
/// the user's to set.
const GIT_PREFIX: &str = "GIT_";
const GIT_ALLOWED: &[&str] = &[
    // keep-sorted start
    "GIT_AUTHOR_DATE",
    "GIT_AUTHOR_EMAIL",
    "GIT_AUTHOR_NAME",
    "GIT_COMMITTER_DATE",
    "GIT_COMMITTER_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_PASSWORD",
    "GIT_TERMINAL_PROMPT",
    "GIT_TOKEN",
    "GIT_USER",
    "GIT_USERNAME",
    // keep-sorted end
];
const RESERVED_PREFIXES: &[&str] = &[
    // keep-sorted start
    "BASH_FUNC_",
    "DYLD_",
    "HC_",
    "HERDR_",
    "LD_",
    "MOONFRAME_",
    "SHEPRD_",
    // keep-sorted end
];

/// The last word of a name that only holds a credential or a figure
/// (`GITHUB_TOKEN`, `DB_PASSWORD`, `PORT`). An import asks about every other
/// name: which ones make some tool run a command (`EDITOR`, `CC_<target>`,
/// `ERL_FLAGS`) is a list without an end.
const PLAIN_WORDS: &[&str] = &[
    // keep-sorted start
    "DSN", "EMAIL", "ID", "KEY", "LEVEL", "LIMIT", "PASSWORD", "PORT", "REGION", "SECRET",
    "TIMEOUT", "TOKEN", "USERNAME",
    // keep-sorted end
];
/// Last words that are plain only for an app's own services
/// ([`PLAIN_SERVICES`]): elsewhere a tool may fetch code from a place
/// (`PIP_INDEX_URL`), take orders from it (`ANTHROPIC_BASE_URL`), or run a
/// file of the user's (`R_PROFILE_USER`).
const SERVICE_WORDS: &[&str] = &[
    // keep-sorted start
    "DEBUG", "DOMAIN", "HOST", "NAME", "URI", "URL", "USER",
    // keep-sorted end
];
const PLAIN_SERVICES: &[&str] = &[
    // keep-sorted start
    "API", "APP", "DATABASE", "DB", "MAIL", "MONGO", "MONGODB", "MYSQL", "POSTGRES", "REDIS",
    "SITE", "SMTP",
    // keep-sorted end
];
const PLAIN_NAMES: &[&str] = &[
    // keep-sorted start
    "APP_ENV",
    "DEBUG",
    "NODE_ENV",
    "RACK_ENV",
    "RAILS_ENV",
    "RUST_BACKTRACE",
    "RUST_LOG",
    // keep-sorted end
];
/// Any setting or command of a tool, whatever its last word.
const TOOL_PREFIXES: &[&str] = &[
    // keep-sorted start
    "CARGO_ALIAS_",
    "NPM_CONFIG_",
    // keep-sorted end
];

#[derive(Clone)]
pub struct Var {
    /// Stable while it is kept: the page edits it by this.
    pub id: u64,
    pub name: String,
    pub value: SecretString,
    pub secret: bool,
    pub scope: Scope,
    /// The fingerprint of an agent commit key.
    pub gpg: Option<GpgKey>,
    /// The path of the public half of an agent SSH key.
    pub ssh: Option<SshKey>,
}

/// Where a variable is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every terminal and agent the app starts.
    Everywhere,
    /// Those started in this folder or under it, as the user wrote it
    /// (`~/code/app`).
    Folder(String),
    /// These agents (`claude`, `codex`), wherever they start; never a
    /// terminal.
    Agents(Vec<String>),
}

impl Scope {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        match value["kind"].as_str().unwrap_or("everywhere") {
            "everywhere" => Ok(Self::Everywhere),
            "folder" => {
                let folder = value["folder"].as_str().unwrap_or_default().trim();
                if folder.is_empty() {
                    return Err("pick the folder it is given in".to_owned());
                }
                if !folder.starts_with('/') && !folder.starts_with("~/") && folder != "~" {
                    return Err("the folder is a full path, or one under ~/".to_owned());
                }
                // `/` stays itself.
                let trimmed = folder.trim_end_matches('/');
                let folder = if trimmed.is_empty() {
                    "/"
                } else {
                    trimmed
                };
                Ok(Self::Folder(folder.to_owned()))
            },
            "agents" => {
                let agents: Vec<String> = value["agents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|agent| !agent.is_empty())
                    .map(str::to_owned)
                    .collect();
                if agents.is_empty() {
                    return Err("pick the agents it is given to".to_owned());
                }
                Ok(Self::Agents(agents))
            },
            other => Err(format!(
                "`{other}` is not where a variable goes: everywhere, folder or agents"
            )),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        match self {
            Self::Everywhere => json!({ "kind": "everywhere" }),
            Self::Folder(folder) => json!({ "kind": "folder", "folder": folder }),
            Self::Agents(agents) => json!({ "kind": "agents", "agents": agents }),
        }
    }

    /// How closely it fits a launch in `cwd` of `agent`: none when it does
    /// not, and a closer one wins over a wider one. `cwd` is resolved
    /// already and `resolve` resolves the folder (`..`, links), so neither
    /// a `..` nor a link reaches a folder's secrets from outside it.
    pub(crate) fn fit(
        &self,
        cwd: Option<&Path>,
        agent: Option<&str>,
        home: Option<&Path>,
        resolve: &dyn Fn(&Path) -> Option<PathBuf>,
    ) -> Option<usize> {
        match self {
            Self::Everywhere => Some(0),
            Self::Folder(folder) => {
                let folder = resolve(&expand(folder, home)?)?;
                let cwd = cwd?;
                cwd.starts_with(&folder)
                    .then(|| 1 + folder.components().count())
            },
            Self::Agents(agents) => {
                let agent = agent?;
                agents
                    .iter()
                    .any(|one| one.eq_ignore_ascii_case(agent))
                    .then_some(usize::MAX)
            },
        }
    }
}

/// The folder the user wrote, as it is now, with no link left in it.
pub(crate) fn real_folder(folder: &str) -> Result<String, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let real = expand(folder, home.as_deref())
        .and_then(|folder| folder.canonicalize().ok())
        .filter(|folder| folder.is_dir())
        .ok_or_else(|| format!("{folder} is no folder here: pick one that exists"))?;
    let real = real
        .to_str()
        .ok_or("the folder has a name that is not text")?;
    Ok(real.to_owned())
}

/// `~/code` under `home`; `None` without a home to put it under.
fn expand(folder: &str, home: Option<&Path>) -> Option<PathBuf> {
    if folder == "~" {
        return home.map(Path::to_owned);
    }
    match folder.strip_prefix("~/") {
        Some(rest) => home.map(|home| home.join(rest)),
        None => Some(PathBuf::from(folder)),
    }
}

/// Why `name` can't be a variable's, if it can't.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_NAME {
        return Err(format!("a name is 1 to {MAX_NAME} characters"));
    }
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    if !first_ok || !chars.all(|rest| rest.is_ascii_alphanumeric() || rest == '_') {
        return Err("a name is letters, digits and _, and starts with a letter or _".to_owned());
    }
    let upper = name.to_ascii_uppercase();
    if RESERVED.contains(&upper.as_str()) {
        return Err(format!("{name} is the system's to set"));
    }
    if upper.starts_with(GIT_PREFIX) && !GIT_ALLOWED.contains(&upper.as_str()) {
        return Err(format!("{name} could make Git run a command"));
    }
    if let Some(prefix) = RESERVED_PREFIXES
        .iter()
        .find(|prefix| upper.starts_with(**prefix))
    {
        return Err(format!(
            "names starting with {prefix} are the app's or the system's"
        ));
    }
    Ok(())
}

/// Whether an import asks about `name`: it is not one known to only hold a
/// credential or a figure ([`PLAIN_WORDS`]), so a tool may run what it says.
pub(crate) fn is_risky(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if PLAIN_NAMES.contains(&upper.as_str()) {
        return false;
    }
    if TOOL_PREFIXES.iter().any(|prefix| upper.starts_with(prefix)) {
        return true;
    }
    let mut words = upper.split('_');
    let first = words.next().unwrap_or_default();
    let last = words.next_back().unwrap_or(first);
    let plain = PLAIN_WORDS.contains(&last)
        || (SERVICE_WORDS.contains(&last) && PLAIN_SERVICES.contains(&first));
    !plain
}

pub(crate) fn check_value(value: &str) -> Result<(), String> {
    if value.len() > MAX_VALUE {
        return Err(format!("a value is at most {MAX_VALUE} bytes"));
    }
    if value.contains('\0') {
        return Err("a value can't hold a NUL character".to_owned());
    }
    Ok(())
}

/// What every mod may read of a secret: its last four characters, when
/// it is long enough that they give nothing away.
pub(crate) fn masked(value: &str) -> String {
    let count = value.chars().count();
    if count < 16 {
        return "••••••••".to_owned();
    }
    let end: String = value.chars().skip(count - 4).collect();
    format!("••••••••{end}")
}

/// The public certificate of a key the user made for agent commits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpgKey {
    pub public: String,
    pub fingerprint: String,
    pub email: String,
    pub within: Option<String>,
}

impl GpgKey {
    fn to_json(&self) -> Value {
        json!({"public": self.public, "fingerprint": self.fingerprint,
               "email": self.email, "within": self.within})
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            public: value["public"].as_str()?.to_owned(),
            fingerprint: value["fingerprint"].as_str()?.to_owned(),
            email: value["email"].as_str()?.to_owned(),
            within: value["within"].as_str().map(str::to_owned),
        })
    }
}

impl Var {
    pub(crate) fn is_key(&self) -> bool {
        self.gpg.is_some() || self.ssh.is_some()
    }

    pub(crate) fn within(&self) -> Option<&str> {
        self.gpg
            .as_ref()
            .and_then(|key| key.within.as_deref())
            .or_else(|| self.ssh.as_ref()?.within.as_deref())
    }

    pub(crate) fn set_within(&mut self, within: Option<String>) {
        if let Some(key) = &mut self.gpg {
            key.within = within;
        } else if let Some(key) = &mut self.ssh {
            key.within = within;
        }
    }

    /// [`Scope::fit`] for a key, whose folder is never looked up again; nor
    /// is `folder`, the asking chat's.
    pub(crate) fn key_fit(&self, folder: Option<&Path>, agent: Option<&str>) -> Option<usize> {
        if !matches!(self.scope, Scope::Folder(_)) {
            return self.scope.fit(None, agent, None, &|_| None);
        }
        let within = Path::new(self.within()?);
        let fits = folder?.starts_with(within);
        fits.then(|| 1 + within.components().count())
    }

    /// Whether programs get the same of it as of `other`.
    pub(crate) fn gives(&self, other: &Self) -> bool {
        self.name == other.name
            && self.scope == other.scope
            && self.value.expose_secret() == other.value.expose_secret()
    }

    pub(crate) fn to_kept(&self) -> Value {
        let mut kept = json!({
            "id": self.id,
            "name": self.name,
            "value": self.value.expose_secret(),
            "secret": self.secret,
            "scope": self.scope.to_json(),
        });
        if let Some(gpg) = &self.gpg {
            kept["gpg"] = gpg.to_json();
        }
        if let Some(ssh) = &self.ssh {
            kept["ssh"] = ssh.to_json();
        }
        kept
    }

    /// One the record kept; `None` for one it can't read, left out.
    pub(crate) fn from_kept(kept: &Value) -> Option<Self> {
        Some(Self {
            id: kept["id"].as_u64()?,
            name: kept["name"].as_str()?.to_owned(),
            value: SecretString::from(kept["value"].as_str()?.to_owned()),
            secret: kept["secret"].as_bool().unwrap_or(true),
            scope: Scope::from_json(&kept["scope"]).ok()?,
            gpg: GpgKey::from_json(&kept["gpg"]),
            ssh: SshKey::from_json(&kept["ssh"]),
        })
    }

    /// What `app.env` says of it: never a secret's value. `refused` is why
    /// no launch gets it: it was kept before its name was refused.
    pub(crate) fn shown(&self) -> Value {
        let value = self.value.expose_secret();
        let mut shown = json!({
            "id": self.id,
            "name": self.name,
            "secret": self.secret,
            "shown": if self.secret { masked(value) } else { value.to_owned() },
            "scope": self.scope.to_json(),
        });
        if let Some(gpg) = &self.gpg {
            shown["gpg"] = gpg.to_json();
        }
        if let Some(ssh) = &self.ssh {
            shown["ssh"] = ssh.to_json();
            shown["ssh"]["path"] = json!(value);
        }
        if let Err(refused) = check_name(&self.name) {
            shown["refused"] = json!(refused);
        }
        shown
    }
}

/// The variables of a `.env` file: `NAME=value` lines, with `export` before
/// or not, values quoted or not; comments and blank lines left out. A line
/// it can't read is named in the errors.
pub(crate) fn dotenv(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut found = Vec::new();
    let mut errors = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let Some((name, value)) = line.split_once('=') else {
            errors.push(format!("line {}: no `=`", number + 1));
            continue;
        };
        let name = name.trim();
        if let Err(error) = check_name(name) {
            errors.push(format!("line {}: {error}", number + 1));
            continue;
        }
        let value = unquote(value.trim());
        found.push((name.to_owned(), value));
    }
    (found, errors)
}

fn unquote(value: &str) -> String {
    for quote in ['"', '\''] {
        let Some(rest) = value.strip_prefix(quote) else {
            continue;
        };
        // Up to the closing quote: a comment may follow it.
        let mut inner = String::new();
        let mut chars = rest.chars();
        while let Some(char) = chars.next() {
            if char == quote {
                return inner;
            }
            if quote == '"' && char == '\\' {
                match chars.next() {
                    Some('n') => inner.push('\n'),
                    Some(other) => inner.push(other),
                    None => inner.push('\\'),
                }
                continue;
            }
            inner.push(char);
        }
        // No closing quote: taken as written.
        return value.to_owned();
    }
    // An unquoted value ends at a comment.
    match value.split_once(" #") {
        Some((value, _)) => value.trim_end().to_owned(),
        None => value.to_owned(),
    }
}
