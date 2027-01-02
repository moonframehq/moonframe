//! Sheprd's chat program (`sheprd-acp`, once `herdr-acp`): finding it, starting a chat in it with no view
//! of its own, finding where that chat listens, and ending it.
//!
//! A chat is given the endpoint it listens at as it starts. A program from
//! before that picks its own, which on Unix is found by its process.

// keep-sorted start
pub(crate) mod bounded;
pub(crate) mod endpoint;
pub(crate) mod goose;
mod process;
#[cfg(windows)]
mod windows;
// keep-sorted end

#[cfg(windows)]
use self::windows::helper;
#[cfg(windows)]
pub(crate) use self::windows::search_path;
#[cfg(unix)]
pub(crate) use moonframe_providers::program::search_path;

pub(crate) use self::process::{Process, apart, end, kill_and_reap};

use {
    self::bounded::Bounds,
    crate::{
        connection,
        offers::{self, Offer},
    },
    herdr_chat_protocol::{ENDPOINT_ENV, EndpointId, SETTINGS_ENV},
    std::{
        ffi::OsStr,
        fs::File,
        io,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    },
};

/// Ends a chat's program, when it is still the one the chat started. It waits
/// on other programs: `chat` is out of the state, and that unlocked.
pub(super) fn end_chat(chat: &mut crate::Chat) {
    if let Some(writer) = chat.writer.take() {
        writer.close();
    }
    let here = chat.endpoint.as_ref().filter(|_| chat.host.is_none());
    let running = here.is_some_and(alive);
    if running && let Some(pid) = chat.pid {
        end(pid);
    }
}

/// The program's file names, newest first: Sheprd still bundles it under
/// its old name too, and older installs have only that.
pub(crate) const PROGRAMS: &[&str] = &["sheprd-acp", "herdr-acp"];
/// How long a new chat may take to start listening.
const LISTEN_TIMEOUT: Duration = Duration::from_secs(20);
/// How long it has to listen where it was told, before it is looked for
/// elsewhere.
#[cfg(unix)]
const TOLD: Duration = Duration::from_secs(3);
/// How long `--help` may take before giving up on app-provided MCP servers.
const HELP_TIMEOUT: Duration = Duration::from_secs(5);
/// How much of `--help` output to keep in memory; the rest is drained.
const HELP_MAX_BYTES: u64 = 256 << 10;
/// How long looking for the installed agents may take, on a thread of its own.
const AGENTS_TIMEOUT: Duration = Duration::from_secs(60);
/// How long it may take where a chat's start waits for it.
const INSTALLED_TIMEOUT: Duration = Duration::from_secs(5);
/// How much of the list of agents to keep in memory; the rest is drained.
const AGENTS_MAX_BYTES: u64 = 4 << 20;
/// The option that gives a chat's agent an MCP server of the app's. An
/// older program lacks it and would refuse to start a chat given it.
const MCP_OPTION: &str = "--mcp-server";
/// Leaves out the servers set up in Sheprd, for an app with a list of its own.
const NO_GATEWAY_OPTION: &str = "--no-gateway";

/// The apps that bundle the program, in the order they are tried.
const BUNDLES: &[&str] = &[
    "Applications/Sheprd.app/Contents/MacOS",
    "Applications/Herdr.app/Contents/MacOS",
];

/// Where an installed app keeps the program: in `/Applications`, then in
/// the user's own `~/Applications`, each app's newest name first; on Windows
/// where Sheprd's installer put it.
pub(crate) fn bundled(home: Option<&Path>) -> Vec<PathBuf> {
    let roots = [Some(Path::new("/")), home];
    roots
        .into_iter()
        .flatten()
        .filter(|_| !cfg!(windows))
        .flat_map(|root| {
            BUNDLES.iter().flat_map(move |bundle| {
                PROGRAMS
                    .iter()
                    .map(move |program| root.join(bundle).join(program))
            })
        })
        .chain(
            PROGRAMS
                .iter()
                .filter_map(|program| moonframe_providers::program::sheprd(program)),
        )
        .collect()
}

/// Where an app bundle ships the program: a released app carries the one it
/// was built against, so it chats on a machine without Sheprd. On Linux it is
/// among the app's own files (`share/<binary>`), as `bin` may be shared with
/// other apps and Sheprd, and an update replaces only the app's own binary
/// there; elsewhere it is beside the executable (`Contents/MacOS`).
pub(crate) fn shipped(executable: Option<&Path>) -> Vec<PathBuf> {
    let Some(folder) = executable.and_then(Path::parent) else {
        return Vec::new();
    };
    let files = folder
        .parent()
        .filter(|_| !cfg!(windows))
        .zip(executable.and_then(Path::file_name))
        .map(|(prefix, name)| prefix.join("share").join(name));
    files
        .iter()
        .map(PathBuf::as_path)
        .chain([folder])
        .flat_map(|folder| {
            PROGRAMS.iter().map(move |program| {
                folder.join(format!("{program}{}", std::env::consts::EXE_SUFFIX))
            })
        })
        .collect()
}

/// Where the program was found, and a `program` setting that named no file
/// and so was passed over for the search.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) program: Option<PathBuf>,
    pub(crate) missing: Option<PathBuf>,
}

/// Where the program is: the setting when it names a file, else the one
/// this app ships (`shipped`), the search path, then inside an installed
/// app (`bundled`).
pub(crate) fn find(
    setting: Option<&Path>,
    shipped: &[PathBuf],
    path: &OsStr,
    bundled: &[PathBuf],
) -> Found {
    if let Some(setting) = setting.filter(|setting| setting.is_file()) {
        return Found {
            program: Some(setting.to_path_buf()),
            missing: None,
        };
    }
    let first = |candidates: &[PathBuf]| {
        candidates
            .iter()
            .find(|candidate| candidate.is_file())
            .cloned()
    };
    let on_path = || {
        PROGRAMS
            .iter()
            .find_map(|program| moonframe_providers::program::find(program, path))
    };
    let program = first(shipped).or_else(on_path).or_else(|| first(bundled));
    Found {
        program,
        missing: setting.map(Path::to_path_buf),
    }
}

/// The agents installed here and what they offer, as the program's `agents
/// --json` lists them, or their names alone from one that refuses `--json`;
/// none when it could not tell, which is not the same as no agent.
pub(crate) fn agents(program: &Path, path: &OsStr) -> Option<Vec<Offer>> {
    list_agents(program, path, AGENTS_TIMEOUT, &|| false)
}

/// [`agents`], for a chat's start that waits: sooner none, and none once
/// nobody waits for it any more (`cancelled`).
pub(crate) fn installed(
    program: &Path,
    path: &OsStr,
    cancelled: &dyn Fn() -> bool,
) -> Option<Vec<Offer>> {
    list_agents(program, path, INSTALLED_TIMEOUT, cancelled)
}

#[cfg(unix)]
fn helper(program: &Path) -> Command {
    Command::new(program)
}

fn list_agents(
    program: &Path,
    path: &OsStr,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Option<Vec<Offer>> {
    let bounds = Bounds {
        deadline: Instant::now() + timeout,
        keep: AGENTS_MAX_BYTES,
        cancelled,
    };
    let list = |args: &[&str]| {
        bounded::output(
            helper(program)
                .args(args)
                .env("PATH", path)
                .env("SHEPRD_PROVIDER_PROFILE", crate::models::profile()),
            &bounds,
        )
        .inspect_err(|error| {
            tracing::debug!("chat: {} {args:?}: {error}", program.display());
        })
        .ok()
    };
    let output = list(&["agents", "--json"]).or_else(|| list(&["agents"]))?;
    let mut offers = offers::parse(&String::from_utf8_lossy(&output));
    if crate::models::profile() == "simple" {
        goose::inventory(&mut offers, path, &bounds);
    } else {
        offers.retain(|offer| offer.agent != "moltis");
    }
    Some(offers)
}

/// Spawns `command`, retrying briefly on Linux `ETXTBSY` when a concurrent
/// `fork` inherits a write descriptor to a freshly written executable.
fn spawn_retrying_busy(command: &mut Command, deadline: Instant) -> io::Result<Child> {
    loop {
        match command.spawn() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(error);
                }
                thread::sleep(remaining.min(Duration::from_millis(10)));
            },
            result => return result,
        }
    }
}

/// What `program` takes, as its help names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Takes {
    /// [`MCP_OPTION`].
    pub mcp_servers: bool,
    /// [`NO_GATEWAY_OPTION`].
    pub no_gateway: bool,
}

/// Asked once more when it does not answer, as a busy computer's may not: a
/// chat would run without the app's servers, and maybe with Sheprd's.
pub(crate) fn takes(program: &Path, path: &OsStr) -> Takes {
    takes_within(program, path, HELP_TIMEOUT)
        .or_else(|| takes_within(program, path, HELP_TIMEOUT))
        .unwrap_or_default()
}

fn takes_within(program: &Path, path: &OsStr, timeout: Duration) -> Option<Takes> {
    let bounds = Bounds {
        deadline: Instant::now() + timeout,
        keep: HELP_MAX_BYTES,
        cancelled: &|| false,
    };
    match bounded::output(helper(program).arg("--help").env("PATH", path), &bounds) {
        Ok(output) => {
            let help = String::from_utf8_lossy(&output);
            Some(Takes {
                mcp_servers: help_names(&help, MCP_OPTION),
                no_gateway: help_names(&help, NO_GATEWAY_OPTION),
            })
        },
        Err(error) => {
            tracing::warn!(
                "chat: {} --help: {error}; not known to take {MCP_OPTION}",
                program.display()
            );
            None
        },
    }
}

/// Whether help text lists `option` as one of its options.
pub(crate) fn help_names(help: &str, option: &str) -> bool {
    help.lines()
        .any(|line| line.split_whitespace().next() == Some(option))
}

/// What starts one chat.
pub(crate) struct Spawn<'a> {
    pub program: &'a Path,
    pub fixture: Option<&'a Path>,
    pub agent: &'a str,
    pub cwd: &'a Path,
    /// The agent's session to continue; a new conversation instead lets
    /// the user switch to another installed agent (`--choose`), which the
    /// program refuses for a continued one.
    pub load: Option<&'a str>,
    pub thread_id: Option<herdr_chat_protocol::thread::ThreadId>,
    /// The settings its new session opens with, encoded.
    pub settings: Option<&'a str>,
    /// Whether it starts asking when the settings pick no mode.
    pub asks: bool,
    pub path: &'a OsStr,
    /// Where the program's errors go.
    pub log: Option<&'a Path>,
    /// MCP servers for the agent, each as ACP's `McpServerStdio`; given
    /// only to a program that takes them (`takes`).
    pub mcp_servers: &'a [serde_json::Value],
}

/// A chat's program, once it listens.
pub(crate) struct Started {
    pub pid: u32,
    pub endpoint: EndpointId,
    /// The names of the MCP servers it took.
    pub given: Vec<String>,
    /// Its agent also has the ones set up in Sheprd ([`Chat::sheprds`]).
    ///
    /// [`Chat::sheprds`]: crate::Chat::sheprds
    pub sheprds: bool,
}

/// Starts the chat program with no view, in a process group of its own so
/// it outlives the app (the next launch attaches again) and ends whole.
/// Tells `runs` its process id at once.
pub(crate) fn spawn(
    spawn: &Spawn<'_>,
    runs: impl FnOnce(u32),
    cancelled: impl Fn() -> bool,
) -> Result<Started, String> {
    let told = EndpointId::random();
    if endpoint::address(&told).is_none() {
        return Err("Sheprd's chat folder is unknown here".to_owned());
    }
    let mut command = helper(spawn.program);
    let mut given = Vec::new();
    let mut sheprds = false;
    if let Some(path) = spawn.fixture {
        command.args(["mockup", "--headless"]).arg(path);
    } else {
        command.arg("--headless").arg("--cwd").arg(spawn.cwd);
        let own = moonframe_providers::mcp::has_own_servers();
        let takes = if own || !spawn.mcp_servers.is_empty() {
            takes(spawn.program, spawn.path)
        } else {
            Takes::default()
        };
        if own && takes.no_gateway {
            command.arg(NO_GATEWAY_OPTION);
        } else if own {
            sheprds = true;
            tracing::warn!(
                "chat: {} takes no {NO_GATEWAY_OPTION}; its agent also gets the MCP servers set up in Sheprd",
                spawn.program.display()
            );
        }
        if !spawn.mcp_servers.is_empty() {
            if takes.mcp_servers {
                for server in spawn.mcp_servers {
                    command.arg(MCP_OPTION).arg(server.to_string());
                    given.extend(server["name"].as_str().map(str::to_owned));
                }
            } else {
                tracing::info!(
                    "chat: {} takes no {MCP_OPTION}; its agent starts without the app's MCP servers",
                    spawn.program.display()
                );
            }
        }
    }
    command
        // The user's variables for this agent and folder, first: what the
        // app sets after them is its own.
        .envs(moonframe_env::for_launch(
            Some(spawn.cwd),
            Some(spawn.agent),
        ))
        .current_dir(spawn.cwd)
        .env("PATH", spawn.path)
        .env("SHEPRD_PROVIDER_PROFILE", crate::models::profile())
        // Its own, also when the app was launched from inside another chat.
        .env(ENDPOINT_ENV, told.as_str())
        // Not a Herdr pane or terminal, even when the app runs in one.
        .env_remove("HC_TERMINAL_ID")
        .env_remove("HC_TERMINAL_SOCKET")
        .env_remove("HERDR_PANE_ID")
        .env_remove("HERDR_SOCKET_PATH")
        // Its own settings, not those of a chat the app was started from.
        .env_remove(SETTINGS_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(match spawn.log.and_then(|log| File::create(log).ok()) {
            Some(file) => Stdio::from(file),
            None => Stdio::null(),
        });
    if spawn.fixture.is_none() {
        agent_command(&mut command, spawn, &cancelled)?;
    }
    if let Some(settings) = spawn.settings {
        command.env(SETTINGS_ENV, settings);
    }
    apart(&mut command);
    let mut child = spawn_retrying_busy(&mut command, Instant::now() + LISTEN_TIMEOUT)
        .map_err(|error| format!("cannot start {}: {error}", spawn.program.display()))?;
    let pid = child.id();
    runs(pid);
    let started = Instant::now();
    loop {
        if cancelled() {
            end(pid);
            let _ = child.wait();
            return Err("it was closed as it started".into());
        }
        let listens = if alive(&told) {
            Some(told.clone())
        } else {
            #[cfg(unix)]
            let own = (started.elapsed() > TOLD)
                .then(|| endpoint::listening(pid, &endpoint::folders()))
                .flatten();
            #[cfg(not(unix))]
            let own = None;
            own
        };
        if let Some(endpoint) = listens {
            // Reap it whenever it ends; it is not waited on otherwise.
            let _ = thread::Builder::new()
                .name("chat-reap".to_owned())
                .spawn(move || child.wait());
            return Ok(Started {
                pid,
                endpoint,
                given,
                sheprds,
            });
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "the chat program ended before it listened ({status})"
            ));
        }
        if started.elapsed() > LISTEN_TIMEOUT {
            end(pid);
            let _ = child.wait();
            return Err("the chat program did not start listening in time".to_owned());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Agent arguments come last. Everything after -- belongs to the agent.
fn agent_command(
    command: &mut Command,
    spawn: &Spawn<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if spawn.agent == goose::ID {
        return goose::command(command, spawn, cancelled);
    }
    match spawn.load {
        Some(session) if spawn.agent == "moltis" => {
            if let Some(thread) = spawn.thread_id {
                command.arg("--thread").arg(thread.to_string());
            }
            command.arg("--resume").arg(session)
        },
        Some(session) => command.arg("--load").arg(session),
        None => command.arg("--choose"),
    };
    command.arg(spawn.agent);
    command.args(crate::asks::arguments(
        spawn.agent,
        spawn.settings,
        spawn.asks,
    ));
    Ok(())
}

/// Whether the chat at `endpoint` may still be running: it has its socket, or
/// its pipe.
pub(crate) fn alive(endpoint: &EndpointId) -> bool {
    endpoint::address(endpoint).is_some_and(|address| connection::listens(&address))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
