//! One variable: its name, its value, whether that is a secret, and where it
//! is given. Also how a record of them is read and written, how a secret is
//! shown, and how a `.env` file is read.

use {
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::path::{Path, PathBuf},
};

/// Longest name.
const MAX_NAME: usize = 128;
/// Longest value: a record holds them all, and a keyring keeps 64 KiB.
pub(crate) const MAX_VALUE: usize = 8 * 1024;
/// Most variables kept.
pub(crate) const MAX_VARS: usize = 200;

/// Names the app or the system sets for a program, or that a shell or a
/// runtime runs as code (a startup file, a command, a module to load):
/// never the user's to set here, as a pasted `.env` could hide one.
const RESERVED: &[&str] = &[
    // keep-sorted start
    "BASH_ENV",
    "CDPATH",
    "ENV",
    "GIT_ASKPASS",
    "GIT_EXEC_PATH",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "HOME",
    "IFS",
    "JAVA_TOOL_OPTIONS",
    "LOGNAME",
    "NODE_OPTIONS",
    "NODE_PATH",
    "PATH",
    "PERL5LIB",
    "PERL5OPT",
    "PROMPT_COMMAND",
    "PS1",
    "PS4",
    "PWD",
    "PYTHONHOME",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "RUBYLIB",
    "RUBYOPT",
    "SHELL",
    "SHELLOPTS",
    "SSH_ASKPASS",
    "TERM",
    "USER",
    "ZDOTDIR",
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

#[derive(Clone)]
pub struct Var {
    /// Stable while it is kept: the page edits it by this.
    pub id: u64,
    pub name: String,
    pub value: SecretString,
    pub secret: bool,
    pub scope: Scope,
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

impl Var {
    pub(crate) fn to_kept(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "value": self.value.expose_secret(),
            "secret": self.secret,
            "scope": self.scope.to_json(),
        })
    }

    /// One the record kept; `None` for one it can't read, left out.
    pub(crate) fn from_kept(kept: &Value) -> Option<Self> {
        Some(Self {
            id: kept["id"].as_u64()?,
            name: kept["name"].as_str()?.to_owned(),
            value: SecretString::from(kept["value"].as_str()?.to_owned()),
            secret: kept["secret"].as_bool().unwrap_or(true),
            scope: Scope::from_json(&kept["scope"]).ok()?,
        })
    }

    /// What `app.env` says of it: never a secret's value.
    pub(crate) fn shown(&self) -> Value {
        let value = self.value.expose_secret();
        json!({
            "id": self.id,
            "name": self.name,
            "secret": self.secret,
            "shown": if self.secret { masked(value) } else { value.to_owned() },
            "scope": self.scope.to_json(),
        })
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
