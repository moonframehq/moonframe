//! What runs on the other computer: short `/bin/sh` scripts that find Sheprd's
//! chat program, start a chat with it, look whether it still runs, end it and
//! read its window. Nothing is installed, and nothing is written there but in
//! the chat's own folder.
//!
//! `~/.local/state/moonframe/chats/<key>/` holds the chat's window, the folder
//! its agent works in, and beside it the program's `pid` and `log`. The key is
//! the endpoint the chat was first started with, so it is nobody else's.

use {
    crate::remote::{Worker, shell::NO_PROGRAM, tools},
    herdr_chat_protocol::{ENDPOINT_ENV, EndpointId, SETTINGS_ENV, mux},
    moonframe_providers::mcp::elsewhere,
    sheprd_client::shell_quote,
};

/// Where a chat is on the other computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// Its folder there, once a script said where that is.
    folder: Option<String>,
    key: String,
    window: String,
}

/// The folder all chats are in, under the state folder there.
const CHATS: &str = "moonframe/chats";

impl Place {
    /// For a chat first started at `endpoint`, in `window` (`window-7`).
    pub(crate) fn new(endpoint: &EndpointId, window: &str) -> Self {
        Self {
            folder: None,
            key: endpoint.as_str().to_owned(),
            window: window.to_owned(),
        }
    }

    /// Where the chat whose folder there is `cwd` is; None for a path no
    /// script of ours makes.
    pub(crate) fn of(cwd: &str) -> Option<Self> {
        if cwd.chars().any(char::is_control) || cwd.split('/').any(|part| part == "..") {
            return None;
        }
        let (rest, window) = cwd.rsplit_once('/')?;
        let (chats, key) = rest.rsplit_once('/')?;
        let number = window.rsplit_once('-')?.1;
        let plain = |name: &str| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        let known = chats.ends_with(&format!("/{CHATS}"))
            && plain(window)
            && !number.is_empty()
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && key.parse::<EndpointId>().is_ok()
            && plain(key);
        if !known {
            return None;
        }
        let folder = match cwd.split_at(1).0 {
            "/" => Some(cwd.to_owned()),
            "~" => None,
            _ => return None,
        };
        Some(Self {
            folder,
            key: key.to_owned(),
            window: window.to_owned(),
        })
    }

    /// The path to show: the whole one, or what is known of it.
    pub(crate) fn cwd(&self) -> String {
        self.folder
            .clone()
            .unwrap_or_else(|| format!("~/.local/state/{CHATS}/{}/{}", self.key, self.window))
    }

    /// The folder around its window's, once it is known.
    pub(super) fn base(&self) -> Option<&str> {
        Some(self.folder.as_deref()?.rsplit_once('/')?.0)
    }

    /// The name of its window's folder.
    pub(crate) fn window(&self) -> &str {
        &self.window
    }

    /// What no other chat's place has.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Where the chat's program listens there.
    pub(crate) fn endpoint(&self) -> Option<EndpointId> {
        self.key.parse().ok()
    }

    /// `said` by a script as its folder, where it is this same place.
    pub(crate) fn found(&self, said: &str) -> Option<String> {
        let there = Self::of(said)?;
        (there.folder.is_some() && there.key == self.key && there.window == self.window)
            .then(|| said.to_owned())
    }

    /// Shell lines that set `dir`, its window's folder, and `base`, around it.
    pub(super) fn lines(&self) -> String {
        match &self.folder {
            Some(folder) => format!("dir={}\nbase=\"${{dir%/*}}\"\n", shell_quote(folder)),
            None => format!(
                "base=\"${{XDG_STATE_HOME:-$HOME/.local/state}}/{CHATS}/{}\"\ndir=\"$base/{}\"\n",
                self.key, self.window
            ),
        }
    }
}

/// Finds the chat program as `$program`, where Sheprd's own app looks for it.
fn find_program() -> String {
    let mut folders = String::new();
    for root in ["$HOME/", "/"] {
        for name in ["Sheprd", "Herdr"] {
            folders.push_str(&format!(
                " \"{root}Applications/{name}.app/Contents/MacOS\""
            ));
        }
    }
    let profile = crate::models::profile();
    format!(
        "export SHEPRD_PROVIDER_PROFILE={profile}
program=
for name in sheprd-acp herdr-acp; do
  for at in \"$HOME/.herdr/bin\" \"$HOME/.cargo/bin\" \"$HOME/.local/bin\"{folders}; do
    if [ -z \"$program\" ] && [ -x \"$at/$name\" ]; then program=\"$at/$name\"; fi
  done
  if [ -z \"$program\" ]; then program=\"$(command -v $name 2>/dev/null)\"; fi
done
[ -n \"$program\" ] || exit {NO_PROGRAM}
"
    )
}

/// `running` says whether the chat's program runs: a number may be another
/// process's by now, so its arguments have to name the chat's folder.
const RUNNING: &str = "running() {
  pid=\"$(cat \"$base/pid\" 2>/dev/null)\"
  case \"$pid\" in ''|*[!0-9]*) return 1;; esac
  if [ -r \"/proc/$pid/cmdline\" ]; then tr '\\0' ' ' <\"/proc/$pid/cmdline\"
  else ps -ww -o args= -p \"$pid\"; fi 2>/dev/null | grep -F -- \"$dir\" >/dev/null
}
";

/// `listening` says whether the chat's socket is there, in either folder that
/// chat programs use.
fn listening(endpoint: &EndpointId) -> String {
    format!(
        "state=\"${{XDG_STATE_HOME:-$HOME/.local/state}}\"
listening() {{
  [ -S \"$state/sheprd/chats/{endpoint}.sock\" ] || [ -S \"$state/herdr/acp/{endpoint}.sock\" ]
}}
"
    )
}

/// Tells which agents are there and what each offers.
pub(super) fn agents() -> String {
    format!(
        "{}\"$program\" agents --json </dev/null 2>/dev/null || \"$program\" agents </dev/null",
        find_program()
    )
}

/// Only finds the program: whether the computer can be reached, and used.
pub(crate) fn probe() -> String {
    find_program()
}

/// Carries every chat's connection over one channel (Sheprd's own
/// `sheprd-acp multiplex`).
pub(super) fn multiplex() -> String {
    format!(
        "{}export {}={}\nexec \"$program\" multiplex",
        find_program(),
        mux::VERSION_ENV,
        mux::VERSION
    )
}

/// What a chat starts with.
pub(crate) struct Start<'a> {
    pub(crate) place: &'a Place,
    pub(crate) endpoint: &'a EndpointId,
    pub(crate) agent: &'a str,
    /// The agent's session to go on with.
    pub(crate) load: Option<&'a str>,
    pub(crate) thread_id: Option<herdr_chat_protocol::thread::ThreadId>,
    /// Its settings, encoded.
    pub(crate) settings: Option<&'a str>,
    pub(crate) asks: bool,
    /// Its agent gets this computer's tools (see `tools`).
    pub(crate) tools: bool,
    pub(crate) worker: Option<&'a Worker>,
    /// The app keeps MCP servers of its own, so the ones set up in Sheprd
    /// there are left out.
    pub(crate) own_servers: bool,
    /// And these of plugins, with them.
    pub(crate) plugins: Vec<elsewhere::Tool>,
}

/// Leaves out the servers set up in Sheprd there, or notes in the chat's
/// folder that the program can't.
const APART: &str = "case \"$(\"$program\" --help 2>/dev/null </dev/null)\" in
  *--no-gateway*) set -- \"$@\" --no-gateway;;
  *) : >\"$base/sheprds\";;
esac
";

/// Whether a start's script said that the agent also has the servers set up
/// in Sheprd there.
pub(super) fn has_sheprds(said: &[u8]) -> bool {
    said.split(|byte| *byte == b'\n')
        .any(|line| line == b"sheprds")
}

/// Starts the chat, unless it already runs, and answers its folder once it
/// listens. It is in a group of its own and holds none of the connection's
/// files, so it outlives both that and this app.
pub(super) fn start(start: &Start<'_>) -> String {
    let mut words = ["--cwd", "\"$dir\""].map(str::to_owned).to_vec();
    match start.load {
        Some(session) if start.agent == "moltis" => {
            if let Some(thread) = start.thread_id {
                words.extend(["--thread".to_owned(), shell_quote(&thread.to_string())]);
            }
            words.extend(["--resume".to_owned(), shell_quote(session)]);
        },
        Some(session) => words.extend(["--load".to_owned(), shell_quote(session)]),
        None => words.push("--choose".to_owned()),
    }
    words.push(shell_quote(start.agent));
    let own = crate::asks::arguments(start.agent, start.settings, start.asks);
    words.extend(own.iter().map(|word| shell_quote(word)));
    let settings = match start.settings {
        Some(settings) => format!("export {SETTINGS_ENV}={}\n", shell_quote(settings)),
        None => format!("unset {SETTINGS_ENV}\n"),
    };
    let offer = start
        .tools
        .then(|| tools::offer(start.place, start.plugins.clone()));
    let offer = offer.flatten().unwrap_or_default();
    let worker = start.worker.map(Worker::offer).unwrap_or_default();
    let apart = if start.own_servers {
        APART
    } else {
        ""
    };
    format!(
        "umask 077
set --
gave=
{find}{place}{RUNNING}{listening}mkdir -p \"$dir\" || exit 1
dir=\"$(cd \"$dir\" && pwd -P)\" || exit 1
base=\"${{dir%/*}}\"
if ! running; then
  rm -f \"$state/sheprd/chats/{endpoint}.sock\" \"$state/herdr/acp/{endpoint}.sock\"
  rm -rf \"$base/tools\" \"$base/sheprds\"
  unset HC_TERMINAL_ID HC_TERMINAL_SOCKET HERDR_PANE_ID HERDR_SOCKET_PATH
  export {ENDPOINT_ENV}={endpoint}
  {settings}{offer}{worker}{apart}  cd \"$dir\" || exit 1
  trap '' HUP
  if command -v setsid >/dev/null 2>&1; then
    setsid \"$program\" --headless \"$@\" {words} </dev/null >/dev/null 2>\"$base/log\" &
  else
    set -m
    \"$program\" --headless \"$@\" {words} </dev/null >/dev/null 2>\"$base/log\" &
  fi
  echo $! >\"$base/pid\"
elif [ -f \"$base/tools/serve.sh\" ]; then
  gave=gave
fi
tries=0
until listening; do
  if [ $tries -ge 100 ] || ! kill -0 \"$(cat \"$base/pid\")\" 2>/dev/null; then
    echo 'the chat program did not start' >&2
    tail -n 3 \"$base/log\" >&2
    exit 1
  fi
  tries=$((tries + 1))
  sleep 0.2
done
[ -z \"$gave\" ] || echo gave
[ ! -f \"$base/sheprds\" ] || echo sheprds
printf 'at %s\\n' \"$dir\"
",
        find = find_program(),
        place = start.place.lines(),
        listening = listening(start.endpoint),
        endpoint = start.endpoint,
        words = words.join(" "),
    )
}

/// Whether the chat's program still runs: `at <folder>`, or `gone`.
pub(super) fn look(place: &Place, endpoint: &EndpointId) -> String {
    format!(
        "{}[ -d \"$dir\" ] && dir=\"$(cd \"$dir\" && pwd -P)\"
base=\"${{dir%/*}}\"
{RUNNING}{}if running && listening; then printf 'at %s\\n' \"$dir\"; else echo gone; fi
",
        place.lines(),
        listening(endpoint),
    )
}

/// Ends the chat's program and the agent under it, and has a call of this
/// computer's tools that still waits end too. Its folder stays: what the
/// agent made there may be the user's.
pub(super) fn end(place: &Place) -> String {
    format!(
        "{}[ -d \"$dir\" ] || {{ echo ended; exit 0; }}
dir=\"$(cd \"$dir\" && pwd -P)\"
base=\"${{dir%/*}}\"
{RUNNING}if running; then
  kill -TERM -- \"-$pid\" 2>/dev/null || kill -TERM \"$pid\" 2>/dev/null
  tries=0
  while running && [ $tries -lt 25 ]; do tries=$((tries + 1)); sleep 0.2; done
  if running; then kill -KILL -- \"-$pid\" 2>/dev/null || kill -KILL \"$pid\"; fi
fi
rm -f \"$base/pid\"
[ ! -d \"$base/tools\" ] || : >\"$base/tools/off\"
echo ended
",
        place.lines(),
    )
}

/// Keeps what it reads, `size` bytes, as the file `name` in the folder the
/// chat's agent works in, and answers where: `at <path>`.
pub(super) fn receive(place: &Place, name: &str, size: u64) -> String {
    format!(
        "umask 077
{}n=1
mkdir -p \"$dir/files\" || exit 1
until mkdir \"$dir/files/$n\" 2>/dev/null; do
  n=$((n + 1))
  [ $n -le 9999 ] || exit 1
done
file=\"$dir/files/$n/\"{}
cat >\"$file\" || exit 1
[ $(($(wc -c <\"$file\"))) -eq {size} ] || {{ rm -f \"$file\"; exit 1; }}
printf 'at %s\\n' \"$file\"
",
        place.lines(),
        shell_quote(name),
    )
}

/// Says `plain` where the window's folder, its `components` and `paths`, files
/// in them by name, are no links: an edit of them changes nothing else. A path
/// that is not whole, or not in the folder, is never `plain`.
pub(super) fn plain(place: &Place, paths: &[String]) -> String {
    let paths: Vec<String> = paths.iter().map(|path| shell_quote(path)).collect();
    format!(
        "{}[ \"$(cd \"$dir\" && pwd -P)\" = \"$dir\" ] || exit 0
for path in \"$dir/components\" {}; do
  case \"$path\" in \"$dir\"/*) ;; *) exit 0;; esac
  [ ! -L \"$path\" ] || exit 0
done
echo plain
",
        place.lines(),
        paths.join(" "),
    )
}

/// Reads the window's Luau files: `same` where they are those of `had`, else
/// `sum <n>` and, for each file, `file <bytes> <name>` with its bytes after
/// it. Links are not followed.
pub(super) fn window(place: &Place, had: Option<u64>) -> String {
    let had = had.map(|sum| sum.to_string()).unwrap_or_default();
    format!(
        "{}cd \"$dir\" 2>/dev/null || {{ echo none; exit 0; }}
files() {{
  for file in *.luau; do printf '%s\\n' \"$file\"; done
  if [ -d components ] && [ ! -L components ]; then
    for file in components/*.luau; do printf '%s\\n' \"$file\"; done
  fi
}}
each() {{
  files | while IFS= read -r file; do
    if [ -f \"$file\" ] && [ ! -L \"$file\" ]; then \"$1\" \"$file\"; fi
  done
}}
sum() {{ cksum \"$1\"; }}
give() {{
  size=$(($(wc -c <\"$1\")))
  printf 'file %s %s\\n' \"$size\" \"$1\"
  head -c \"$size\" \"$1\"
}}
[ -f main.luau ] || {{ echo none; exit 0; }}
sum=\"$(each sum | cksum | cut -d ' ' -f 1)\"
if [ \"$sum\" = '{had}' ]; then echo same; exit 0; fi
printf 'sum %s\\n' \"$sum\"
each give
",
        place.lines(),
    )
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
