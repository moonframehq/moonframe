//! `moonframe mcp <server>`: the MCP servers this build serves over stdio,
//! for the agents it starts (offered with each session) and for any agent
//! told the command. Handled before anything else starts, as stdout is the
//! protocol's.
//!
//!   moonframe mcp accounts --socket PATH --window NAME --pass-file FILE
//!   moonframe mcp app --socket PATH [--window NAME --pass-file FILE]
//!   moonframe mcp boards --socket PATH --window NAME --pass-file FILE
//!   moonframe mcp calendars --socket PATH
//!   moonframe mcp collections --socket PATH --window NAME --pass-file FILE
//!   moonframe mcp diagrams [--dir FOLDER] [--agent NAME] [--run ID]
//!   moonframe mcp edit [--dir FOLDER] [--agent NAME]
//!   moonframe mcp cabinet --dir FOLDER --token TOKEN
//!   moonframe mcp location --socket PATH
//!   moonframe mcp memories --socket PATH --agent NAME --window NAME
//!   moonframe mcp msgvault --socket PATH --window NAME
//!   moonframe mcp plugin --mod NAME --socket PATH [--window NAME --pass-file FILE]
//!   moonframe mcp ssh --socket PATH
//!   moonframe mcp scheduler <serve|init|mcp|admin> DIR ...
//!   moonframe mcp servers --dir FOLDER --app NAME --title TITLE --agent NAME

#[cfg(any(feature = "diagram", feature = "tracks", feature = "fs"))]
use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(any(feature = "acp", feature = "chat"))]
mod program;

impl crate::Moonframe {
    /// Entry point for the bundled MCP executable. Keep the same arguments
    /// and servers as the main binary without linking the window startup.
    #[doc(hidden)]
    pub fn run_mcp() -> ExitCode {
        dispatch::<false>().unwrap_or(ExitCode::from(2))
    }
}

/// Whether the command line asks for an MCP server, which
/// [`run_if_asked`] runs.
pub(crate) fn asked() -> bool {
    std::env::args().nth(1).is_some_and(|word| word == "mcp")
}

pub(crate) fn run_if_asked() -> Option<ExitCode> {
    dispatch::<true>()
}

/// The user's own servers, for one chat of the app that keeps the list.
#[cfg(feature = "mcp-servers")]
fn servers(words: &[&str]) -> ExitCode {
    let [
        "--dir",
        dir,
        "--app",
        app,
        "--title",
        title,
        "--agent",
        agent,
    ] = words
    else {
        eprintln!("moonframe mcp servers: needs --dir, --app, --title and --agent, in that order");
        return ExitCode::from(2);
    };
    match moonframe_mcp_servers::serve(app, title, dir.into(), (*agent).to_owned()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("moonframe mcp servers: {error}");
            ExitCode::FAILURE
        },
    }
}

// The chat scheduler starts its own daemon and bridge through the host CLI
// (or a configured scheduler program), never through offer(). Keep that
// separate service out of the link for every stdio helper.
fn dispatch<const WITH_SCHEDULER: bool>() -> Option<ExitCode> {
    let mut args = std::env::args().skip(1);
    if args.next()? != "mcp" {
        return None;
    }
    Some(run::<WITH_SCHEDULER>(&args.collect::<Vec<_>>()))
}

fn run<const WITH_SCHEDULER: bool>(words: &[String]) -> ExitCode {
    let mut words = words.iter();
    match words.next().map(String::as_str) {
        #[cfg(all(unix, feature = "chat"))]
        Some("scheduler") if WITH_SCHEDULER => {
            match moonframe_scheduler::run(words.cloned().collect()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("scheduler: {error}");
                    ExitCode::FAILURE
                },
            }
        },
        #[cfg(feature = "accounts")]
        Some("accounts") => accounts(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(feature = "boards")]
        Some("boards") => boards(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(feature = "collections")]
        Some("collections") => collections(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(any(feature = "acp", feature = "chat"))]
        Some("app") => app(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(feature = "calendars")]
        Some("calendars") => at_socket("calendars", words, |socket| {
            let (input, output) = (std::io::stdin(), std::io::stdout());
            moonframe_calendars::mcp::serve(socket, input.lock(), output.lock())
        }),
        #[cfg(feature = "diagram")]
        Some("diagrams") => {
            let (mut dir, mut agent, mut run) = (None, None, None);
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--dir" => dir = words.next().map(PathBuf::from),
                    "--agent" => agent = words.next().cloned(),
                    "--run" => run = words.next().cloned(),
                    other => {
                        eprintln!("moonframe mcp diagrams: unknown option `{other}`");
                        return ExitCode::from(2);
                    },
                }
            }
            match moonframe_diagrams::serve_stdio(dir, agent, run) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("moonframe mcp diagrams: {e}");
                    ExitCode::FAILURE
                },
            }
        },
        #[cfg(feature = "tracks")]
        Some("edit") => {
            let (mut dir, mut agent) = (None, None);
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--dir" => dir = words.next().map(PathBuf::from),
                    "--agent" => agent = words.next().cloned(),
                    other => {
                        eprintln!("moonframe mcp edit: unknown option `{other}`");
                        return ExitCode::from(2);
                    },
                }
            }
            match moonframe_edits::serve_stdio(dir, agent) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("moonframe mcp edit: {e}");
                    ExitCode::FAILURE
                },
            }
        },
        #[cfg(feature = "fs")]
        Some("cabinet") => {
            let (mut dir, mut token) = (None, None);
            while let Some(word) = words.next() {
                match word.as_str() {
                    "--dir" => dir = words.next().map(PathBuf::from),
                    "--token" => token = words.next().cloned(),
                    other => {
                        eprintln!("moonframe mcp cabinet: unknown option `{other}`");
                        return ExitCode::from(2);
                    },
                }
            }
            match moonframe_fs::serve_cabinet_stdio(dir, token) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("moonframe mcp cabinet: {e}");
                    ExitCode::FAILURE
                },
            }
        },
        #[cfg(feature = "location")]
        Some("location") => at_socket("location", words, |socket| {
            let (input, output) = (std::io::stdin(), std::io::stdout());
            moonframe_location::mcp::serve(socket, input.lock(), output.lock())
        }),
        #[cfg(feature = "env")]
        Some("ssh") => ssh(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(feature = "memories")]
        Some("memories") => memories(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(feature = "mcp-servers")]
        Some("servers") => servers(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(any(feature = "acp", feature = "chat"))]
        Some("plugin") => plugin(&words.map(String::as_str).collect::<Vec<_>>()),
        #[cfg(feature = "msgvault")]
        Some("msgvault") => msgvault(&words.map(String::as_str).collect::<Vec<_>>()),
        other => {
            let has: Vec<&str> = [
                (cfg!(feature = "accounts"), "accounts"),
                (cfg!(any(feature = "acp", feature = "chat")), "app"),
                (cfg!(feature = "boards"), "boards"),
                (cfg!(feature = "calendars"), "calendars"),
                (cfg!(feature = "collections"), "collections"),
                (cfg!(feature = "diagram"), "diagrams"),
                (cfg!(feature = "tracks"), "edit"),
                (cfg!(feature = "fs"), "cabinet"),
                (cfg!(feature = "location"), "location"),
                (cfg!(feature = "memories"), "memories"),
                (cfg!(feature = "env"), "ssh"),
                (cfg!(feature = "msgvault"), "msgvault"),
                (cfg!(any(feature = "acp", feature = "chat")), "plugin"),
                (
                    WITH_SCHEDULER && cfg!(all(unix, feature = "chat")),
                    "scheduler",
                ),
            ]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect();
            eprintln!(
                "moonframe mcp: no server `{}` in this build{}",
                other.unwrap_or(""),
                if has.is_empty() {
                    String::new()
                } else {
                    format!("; it has {}", has.join(", "))
                }
            );
            ExitCode::from(2)
        },
    }
}

/// Runs the server of the user's accounts, for the chat of one window.
#[cfg(feature = "accounts")]
fn accounts(words: &[&str]) -> ExitCode {
    let ["--socket", socket, "--window", window, "--pass-file", file] = words else {
        eprintln!("moonframe mcp accounts: takes `--socket PATH --window NAME --pass-file FILE`");
        return ExitCode::from(2);
    };
    let pass = match std::fs::read_to_string(file) {
        Ok(pass) => pass,
        Err(e) => {
            eprintln!("moonframe mcp accounts: {file}: {e}");
            return ExitCode::FAILURE;
        },
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    let served =
        moonframe_accounts::mcp::serve(socket.as_ref(), window, &pass, input.lock(), output.lock());
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp accounts: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the boards' server, for the chat of one window.
#[cfg(feature = "boards")]
fn boards(words: &[&str]) -> ExitCode {
    let ["--socket", socket, "--window", window, "--pass-file", file] = words else {
        eprintln!("moonframe mcp boards: takes `--socket PATH --window NAME --pass-file FILE`");
        return ExitCode::from(2);
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    let served = std::fs::read_to_string(file).and_then(|pass| {
        moonframe_boards::mcp::serve(socket.as_ref(), window, &pass, input.lock(), output)
    });
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp boards: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the collections' server, for the chat of one window.
#[cfg(feature = "collections")]
fn collections(words: &[&str]) -> ExitCode {
    let ["--socket", socket, "--window", window, "--pass-file", file] = words else {
        eprintln!(
            "moonframe mcp collections: takes `--socket PATH --window NAME --pass-file FILE`"
        );
        return ExitCode::from(2);
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    let served = std::fs::read_to_string(file).and_then(|pass| {
        moonframe_collections::mcp::serve(
            socket.as_ref(),
            window,
            &pass,
            input.lock(),
            output.lock(),
        )
    });
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp collections: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the server of the SSH key made for agents, for the chat of one.
#[cfg(feature = "env")]
fn ssh(words: &[&str]) -> ExitCode {
    let ["--socket", socket] = words else {
        eprintln!("moonframe mcp ssh: takes `--socket PATH`");
        return ExitCode::from(2);
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    match moonframe_env::serve(socket.as_ref(), input.lock(), output.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp ssh: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the memories' server, for the chat of one agent.
#[cfg(feature = "memories")]
fn memories(words: &[&str]) -> ExitCode {
    let ["--socket", socket, "--agent", agent, "--window", window] = words else {
        eprintln!("moonframe mcp memories: takes `--socket PATH --agent NAME --window NAME`");
        return ExitCode::from(2);
    };
    let asker = moonframe_memories::mcp::Asker {
        agent: (*agent).to_owned(),
        window: (*window).to_owned(),
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    match moonframe_memories::mcp::serve(socket.as_ref(), &asker, input.lock(), output.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp memories: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the server of the user's msgvault archive, for the chat of one window.
#[cfg(feature = "msgvault")]
fn msgvault(words: &[&str]) -> ExitCode {
    let ["--socket", socket, "--window", window] = words else {
        eprintln!("moonframe mcp msgvault: takes `--socket PATH --window NAME`");
        return ExitCode::from(2);
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    match moonframe_msgvault::mcp::serve(socket.as_ref(), window, input.lock(), output.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp msgvault: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the app's own server, for the chat of one window. One started before
/// the app said which has none.
#[cfg(any(feature = "acp", feature = "chat"))]
fn app(words: &[&str]) -> ExitCode {
    let (socket, window, file) = match words {
        ["--socket", socket] => (socket, "", None),
        ["--socket", socket, "--window", window, "--pass-file", file] => {
            (socket, *window, Some(file))
        },
        _ => {
            eprintln!("moonframe mcp app: takes `--socket PATH [--window NAME --pass-file FILE]`");
            return ExitCode::from(2);
        },
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    let served = file
        .map_or_else(|| Ok(String::new()), std::fs::read_to_string)
        .and_then(|pass| {
            crate::agent_access::serve(socket.as_ref(), window, &pass, input.lock(), output.lock())
        });
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp app: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the server of the tools a plugin gives agents, for one chat.
#[cfg(any(feature = "acp", feature = "chat"))]
fn plugin(words: &[&str]) -> ExitCode {
    let (name, socket, window, file) = match words {
        ["--mod", name, "--socket", socket] => (*name, socket, "", None),
        [
            "--mod",
            name,
            "--socket",
            socket,
            "--window",
            window,
            "--pass-file",
            file,
        ] => (*name, socket, *window, Some(file)),
        _ => {
            eprintln!(
                "moonframe mcp plugin: takes `--mod NAME --socket PATH [--window NAME --pass-file FILE]`"
            );
            return ExitCode::from(2);
        },
    };
    let (input, output) = (std::io::stdin(), std::io::stdout());
    let served = file
        .map_or_else(|| Ok(String::new()), std::fs::read_to_string)
        .and_then(|pass| {
            let chat = (window, pass.as_str());
            let (input, output) = (input.lock(), output.lock());
            crate::agent_access::tools::serve(socket.as_ref(), name, chat, input, output)
        });
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp plugin: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Runs the server `name`, which asks the app at the `--socket` it takes.
#[cfg(any(feature = "calendars", feature = "location"))]
fn at_socket(
    name: &str,
    mut words: std::slice::Iter<'_, String>,
    serve: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
) -> ExitCode {
    let (Some("--socket"), Some(socket), None) =
        (words.next().map(String::as_str), words.next(), words.next())
    else {
        eprintln!("moonframe mcp {name}: takes `--socket PATH`");
        return ExitCode::from(2);
    };
    match serve(socket.as_ref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("moonframe mcp {name}: {e}");
            ExitCode::FAILURE
        },
    }
}

/// The MCP servers to offer each agent session, `acp`'s runs and `chat`'s
/// chats alike, as ACP's `mcpServers` lists a stdio server: this
/// executable serving `app`, what the running app's mods offer agents,
/// `diagrams` into the folder the `diagrams` provider
/// reads, `edit` through the folder the `edit` provider answers, and
/// `calendars`, `location` and `memories` where the app has those providers.
#[cfg(any(feature = "acp", feature = "chat"))]
pub(crate) fn offer() {
    moonframe_providers::mcp::offer(|| {
        let Ok(exe) = program::current() else {
            return Vec::new();
        };
        #[allow(unused_mut)]
        let mut servers: Vec<_> = crate::agent_access::server(&exe, None)
            .into_iter()
            .collect();
        #[cfg(feature = "diagram")]
        servers.push(serde_json::json!({
            "name": "moonframe-diagrams",
            "command": exe,
            "args": ["mcp", "diagrams", "--dir", moonframe_diagrams::store::agents_dir(), "--agent", "{agent}", "--run", "{run}"],
            "env": [],
        }));
        #[cfg(feature = "tracks")]
        servers.push(serde_json::json!({
            "name": "moonframe-edit",
            "command": exe,
            "args": ["mcp", "edit", "--dir", moonframe_edits::mailbox::current_dir(), "--agent", "{agent}"],
            "env": [],
        }));
        // Only in an app that has the `calendars` provider, and can answer.
        #[cfg(feature = "calendars")]
        if let Some(socket) = moonframe_calendars::socket() {
            servers.push(serde_json::json!({
                "name": "moonframe-calendars",
                "command": exe,
                "args": ["mcp", "calendars", "--socket", socket],
                "env": [],
            }));
        }
        // Only in an app that has the `location` provider, and can answer.
        #[cfg(feature = "location")]
        if let Some(socket) = moonframe_location::socket() {
            servers.push(serde_json::json!({
                "name": "moonframe-location",
                "command": exe,
                "args": ["mcp", "location", "--socket", socket],
                "env": [],
            }));
        }
        // Only in an app that has the `memories` provider, and can answer.
        #[cfg(feature = "memories")]
        if let Some(socket) = moonframe_memories::socket() {
            servers.push(serde_json::json!({
                "name": "moonframe-memories",
                "command": exe,
                "args": moonframe_memories::mcp::arguments(&socket),
                "env": [],
            }));
        }
        servers
    });
    #[cfg(feature = "memories")]
    moonframe_providers::mcp::offer_words(moonframe_memories::words);
    // What plugins the user allowed tell new chats, and the tools they give.
    moonframe_providers::mcp::offer_words(crate::agent_access::tools::briefs);
    moonframe_providers::mcp::elsewhere::offer(
        crate::agent_access::tools::elsewhere,
        crate::agent_access::tools::call_elsewhere,
    );
    moonframe_providers::mcp::offer_window_words(crate::agent_access::tools::window_briefs);
    moonframe_providers::mcp::offer_chats(|window| {
        let Ok(exe) = program::current() else {
            return Vec::new();
        };
        #[allow(unused_mut)]
        let mut servers = crate::agent_access::tools::servers(&exe, window);
        // Only in an app that has the `env` provider, and can answer; and for
        // chats alone, as it answers no agent a mod runs unseen.
        #[cfg(feature = "env")]
        servers.extend(moonframe_env::server(&exe));
        #[cfg(feature = "mcp-servers")]
        servers.extend(moonframe_mcp_servers::server(&exe));
        servers
    });
    // Only for the chat that writes a window, which it speaks for.
    moonframe_providers::mcp::offer_windowed(|window, _numbered| {
        let Ok(exe) = program::current() else {
            return Vec::new();
        };
        #[allow(unused_mut)]
        let mut servers: Vec<_> = crate::agent_access::server(&exe, Some(window))
            .into_iter()
            .collect();
        #[cfg(feature = "accounts")]
        servers.extend(moonframe_accounts::servers(&exe, window));
        #[cfg(feature = "boards")]
        servers.extend(moonframe_boards::servers(&exe, window, _numbered));
        #[cfg(feature = "collections")]
        servers.extend(moonframe_collections::servers(&exe, window));
        #[cfg(feature = "msgvault")]
        servers.extend(moonframe_msgvault::servers(&exe, window));
        servers
    });
    #[cfg(feature = "fs")]
    moonframe_providers::mcp::offer_scoped(|owner| {
        if owner == "assistant"
            && let Ok(exe) = program::current()
            && let Some(session) = moonframe_fs::agent_session()
        {
            return vec![serde_json::json!({
                "name": "moonframe-cabinet",
                "command": exe,
                "args": ["mcp", "cabinet", "--dir", session.dir, "--token", session.token],
                "env": [],
            })];
        }
        Vec::new()
    });
}
