use std::{
    collections::HashSet,
    env, fs, io,
    os::fd::OwnedFd,
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};

use {
    moonkit_exec::SystemExecRequest,
    rustix::fs::{Access, Mode, OFlags, access, open, openat},
    serde::Deserialize,
};

use crate::worker::Object;

const MAX_MS: u64 = 300_000;
const USAGE: &str = "usage: simple-worker serve [--config /absolute/path]";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    id: String,
    root: PathBuf,
    commands: Vec<Object<Operation>>,
    max_timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Operation {
    name: String,
    program: PathBuf,
    args: Vec<String>,
    // Only the worker owner can grant repeated use without a desktop prompt.
    #[serde(default)]
    allow_unattended: bool,
}

pub(super) struct Config {
    pub(super) id: String,
    root: OwnedFd,
    commands: Vec<Object<Operation>>,
    limit: Duration,
}

fn config_path() -> io::Result<PathBuf> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [action] if action == "serve" => {
            let home = env::var_os("HOME").ok_or_else(|| io::Error::other("missing HOME"))?;
            Ok(PathBuf::from(home).join(".config/simple/worker.json"))
        },
        [action, flag, path] if action == "serve" && flag == "--config" => Ok(path.into()),
        _ => Err(io::Error::other(USAGE)),
    }
}

fn absolute(path: &Path) -> io::Result<&Path> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(io::Error::other("expected absolute path without '..'"));
    }
    Ok(path)
}

fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

impl Config {
    pub(super) fn load() -> io::Result<Self> {
        let path = config_path()?;
        if !absolute(&path)?.is_file() {
            return Err(io::Error::other("missing worker configuration"));
        }
        let Object(settings): Object<Settings> = serde_json::from_slice(&fs::read(path)?)?;
        if !valid_id(&settings.id) || !(1..=MAX_MS).contains(&settings.max_timeout_ms) {
            return Err(io::Error::other("invalid worker id or maxTimeoutMs"));
        }
        let root = open(
            absolute(&settings.root)?,
            OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let mut seen = HashSet::new();
        for Object(op) in &settings.commands {
            if !seen.insert((&op.name, &op.args)) {
                return Err(io::Error::other("duplicate operation and arguments"));
            }
            if op.name.trim().is_empty()
                || op.name.contains(['/', '\\', '\0'])
                || matches!(op.name.as_str(), "." | "..")
                || !absolute(&op.program)?.is_file()
                || access(&op.program, Access::EXEC_OK).is_err()
                || op.args.iter().any(|arg| arg.contains('\0'))
            {
                return Err(io::Error::other("invalid command configuration"));
            }
        }
        Ok(Self {
            id: settings.id,
            root,
            commands: settings.commands,
            limit: Duration::from_millis(settings.max_timeout_ms),
        })
    }

    pub(super) fn authorize(
        &self,
        req: &SystemExecRequest,
    ) -> Result<(Command, Duration), &'static str> {
        req.validate()
            .map_err(|_| "invalid arguments, cwd or environment")?;
        if !(1..=MAX_MS).contains(&req.timeout_ms) {
            return Err("invalid timeoutMs");
        }
        let Object(op) = self
            .commands
            .iter()
            .find(|Object(op)| op.name == req.program && op.args == req.args)
            .ok_or("command or arguments not allowed")?;
        if !op.allow_unattended {
            return Err("worker owner has not enabled unattended execution for this command");
        }
        self.enter(req.cwd.as_deref().unwrap_or("."))
            .map_err(|_| "cwd not allowed")?;
        let mut command = Command::new(&op.program);
        command.args(&op.args).env_clear().envs(&req.env);
        Ok((command, req.effective_timeout(self.limit)))
    }

    fn enter(&self, cwd: &str) -> io::Result<()> {
        if cwd.is_empty() || cwd.contains('\\') {
            return Err(io::Error::other("invalid cwd"));
        }
        let mut dir = self.root.try_clone()?;
        for component in Path::new(cwd).components() {
            if component == Component::CurDir {
                continue;
            }
            let Component::Normal(name) = component else {
                return Err(io::Error::other("invalid cwd component"));
            };
            dir = openat(
                &dir,
                name,
                OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
        }
        // This single-threaded process serves exactly one command. Inherit the
        // pinned directory rather than resolving a checked path a second time.
        rustix::process::fchdir(dir)?;
        Ok(())
    }
}
