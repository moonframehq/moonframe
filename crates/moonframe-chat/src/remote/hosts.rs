//! The user's other computers, as Sheprd has them saved, and what each offers
//! a new chat. They are read on a thread as the user looks, never by a timer.

use {
    super::{
        scripts,
        shell::{Fault, Machine, Reach},
    },
    crate::{
        Shared, lock,
        offers::{self, Offer},
        program::bounded::{self, Bounds},
        room,
    },
    moonframe_core::Data,
    serde_json::{Value, json},
    sheprd_client::{SavedHost, relay_host},
    std::{
        collections::BTreeMap,
        ffi::{OsStr, OsString},
        path::{Path, PathBuf},
        process::Command,
        sync::{Arc, Once},
        thread,
        time::{Duration, Instant},
    },
};

/// How long Sheprd may take to say which way to a host works now.
const ROUTES: Duration = Duration::from_secs(5);
/// The most a host's agents and their settings may be, in bytes.
const MAX_AGENTS: u64 = 4 << 20;
/// The most of one host's agents that are offered.
const MOST_AGENTS: usize = 32;

/// Which computers there are.
#[derive(Clone, Default)]
pub(crate) struct Hosts {
    /// From the settings.
    machines: Vec<Machine>,
    /// Sheprd's are looked for too.
    sheprd: bool,
    /// Sheprd's own folder and the search path, for its programs.
    programs: Vec<PathBuf>,
    /// By id: their names, in the order they are shown.
    known: Vec<(String, String)>,
    looks: BTreeMap<String, Look>,
    cached: Option<(Data, usize)>,
}

/// What a computer said when it was asked for its agents.
#[derive(Clone, Debug)]
enum Look {
    // keep-sorted start
    Asked,
    Failed(String),
    Ready(Vec<Offer>),
    // keep-sorted end
}

impl Hosts {
    pub(super) fn from_settings(settings: &Value, sheprd: bool) -> Self {
        let machines = settings.get("machines").and_then(Value::as_array);
        let machines: Vec<Machine> = machines
            .into_iter()
            .flatten()
            .filter_map(machine_of)
            .collect();
        Self {
            known: named(&machines),
            machines,
            sheprd,
            ..Self::default()
        }
    }

    pub(super) fn name(&self, id: &str) -> Option<String> {
        let known = self.known.iter().find(|(known, _)| known == id)?;
        Some(known.1.clone())
    }

    /// As the computer `id` had said it has `agents`.
    #[cfg(all(test, unix))]
    pub(super) fn found(&mut self, id: &str, agents: &[&str]) {
        let offers = offers::parse(&agents.join("\n"));
        self.looks.insert(id.to_owned(), Look::Ready(offers));
    }

    /// What `agent` offers on the computer `id`.
    pub(crate) fn offers(&self, id: &str) -> &[Offer] {
        match self.looks.get(id) {
            Some(Look::Ready(offers)) => offers,
            _ => &[],
        }
    }

    /// The computer `id` and the way to it that works now. It reads files and
    /// asks Sheprd, so not under the state's lock.
    pub(super) fn machine(&self, id: &str) -> Result<Machine, Fault> {
        if let Some(machine) = self.machines.iter().find(|machine| machine.id == id) {
            return Ok(machine.clone());
        }
        if !self.sheprd {
            return Err(Fault::Unknown);
        }
        let saved = saved().into_iter().find(|saved| saved.id == id);
        let saved = saved.ok_or(Fault::Unknown)?;
        prepare(&self.programs);
        let target = route(&self.programs, id).unwrap_or(saved.target);
        Ok(Machine {
            id: saved.id,
            name: saved.label,
            reach: Reach::Ssh(target),
        })
    }

    /// `app.chat.hosts`, converted once as it changes, and how many values
    /// it holds.
    pub(crate) fn shared(&mut self) -> (Data, usize) {
        if let Some((data, count)) = &self.cached {
            return (data.clone(), *count);
        }
        let hosts: Vec<Value> = self
            .known
            .iter()
            .map(|(id, name)| {
                let mut host = json!({ "id": id, "name": name, "state": "unknown" });
                match self.looks.get(id) {
                    None => {},
                    Some(Look::Asked) => host["state"] = json!("looking"),
                    Some(Look::Failed(why)) => {
                        host["state"] = json!("failed");
                        host["error"] = json!(why);
                    },
                    Some(Look::Ready(offers)) => {
                        let agents: Vec<&str> =
                            offers.iter().map(|offer| offer.agent.as_str()).collect();
                        host["state"] = json!("ready");
                        host["agents"] = json!(agents);
                        host["controls"] = offers::controls(offers);
                    },
                }
                host
            })
            .collect();
        let hosts = json!(hosts);
        let count = room::values(&hosts);
        let data = moonframe_providers::from_json(&hosts).unwrap_or(Data::List(Vec::new()));
        self.cached = Some((data.clone(), count));
        (data, count)
    }
}

fn named(machines: &[Machine]) -> Vec<(String, String)> {
    let named = machines.iter();
    named
        .map(|machine| (machine.id.clone(), machine.name.clone()))
        .collect()
}

/// One of `[settings] machines`.
fn machine_of(setting: &Value) -> Option<Machine> {
    let text = |key: &str| {
        let text = setting.get(key)?.as_str()?;
        (!text.is_empty()).then(|| text.to_owned())
    };
    let words = setting.get("command")?.as_array()?;
    let words: Option<Vec<String>> = words
        .iter()
        .map(|word| word.as_str().map(str::to_owned))
        .collect();
    let id = text("id")?;
    Some(Machine {
        name: text("name").unwrap_or_else(|| id.clone()),
        id,
        reach: Reach::Command(words.filter(|words| !words.is_empty())?),
    })
}

/// The hosts saved in Sheprd that are on.
fn saved() -> Vec<SavedHost> {
    match sheprd_client::load_saved_hosts(false) {
        Ok(hosts) => hosts.into_iter().filter(|host| host.enabled).collect(),
        Err(error) => {
            tracing::debug!("chat: Sheprd's hosts are not read: {error}");
            Vec::new()
        },
    }
}

/// Has Sheprd's client reach hosts as Sheprd does: with what the user's login
/// shell sets (their SSH agent), which an app opened from the Dock lacks, and
/// through its relay for those behind one.
fn prepare(programs: &[PathBuf]) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        sheprd_client::set_command_environment(sheprd_client::login_env::apply);
        let state = std::env::var_os("XDG_STATE_HOME")
            .filter(|state| !state.is_empty())
            .map(PathBuf::from)
            .or_else(|| moonframe_providers::program::home().map(|home| home.join(".local/state")));
        let program = beside(programs, "sheprd-remote-control");
        if let (Some(program), Some(state)) = (program, state) {
            relay_host::set_relay_proxy(Some(relay_host::RelayProxy {
                program,
                state_dir: state.join("sheprd/gpui/remote"),
            }));
        }
    });
}

/// Sheprd's program `name`, in the first of `folders` that has it.
fn beside(folders: &[PathBuf], name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let mut found = folders.iter().map(|folder| folder.join(&name));
    found.find(|program| program.is_file())
}

/// Where Sheprd's programs may be: beside its chat program, in an installed
/// app, then on the search path.
fn programs(program: Option<&Path>, path: &OsStr) -> Vec<PathBuf> {
    let home = moonframe_providers::program::home();
    let bundled = crate::program::bundled(home.as_deref());
    program
        .into_iter()
        .chain(bundled.iter().map(PathBuf::as_path))
        .filter_map(|program| program.parent().map(Path::to_owned))
        .chain(std::env::split_paths(path))
        .collect()
}

/// The address of the route to host `id` that Sheprd uses now, when it runs.
/// The one saved may be a network the user is not on.
fn route(programs: &[PathBuf], id: &str) -> Option<String> {
    let sheprd = beside(programs, "sheprd")?;
    let bounds = Bounds {
        deadline: Instant::now() + ROUTES,
        keep: MAX_AGENTS,
        cancelled: &|| false,
    };
    let said = bounded::output(
        Command::new(sheprd).args(["host", "list", "--json"]),
        &bounds,
    );
    route_in(&serde_json::from_slice(&said.ok()?).ok()?, id)
}

fn route_in(listed: &Value, id: &str) -> Option<String> {
    let listed = listed.as_array()?.iter();
    let name = format!("ssh:{id}");
    let mut found = listed.filter(|host| host.get("id").and_then(Value::as_str) == Some(&name));
    let target = found.next()?.get("route")?.get("target")?.as_str()?;
    (!target.is_empty()).then(|| target.to_owned())
}

/// Reads which computers there are, and asks the one `which` names for its
/// agents, on a thread.
pub(super) fn look(
    shared: &Shared,
    program: Option<&Path>,
    path: &OsStr,
    which: Option<&str>,
) -> Result<(), String> {
    let which = which.map(str::to_owned);
    if let Some(id) = &which {
        let mut state = lock(shared);
        let hosts = &mut state.remote.hosts;
        hosts.name(id).ok_or("no such computer")?;
        if matches!(hosts.looks.get(id), Some(Look::Asked)) {
            return Ok(());
        }
        // What it said before stays until it answers.
        if hosts.offers(id).is_empty() {
            hosts.looks.insert(id.clone(), Look::Asked);
            hosts.cached = None;
            state.dirty = true;
        }
    }
    let (shared, path) = (Arc::clone(shared), OsString::from(path));
    let program = program.map(Path::to_owned);
    thread::Builder::new()
        .name("chat-hosts".to_owned())
        .spawn(move || {
            let programs = programs(program.as_deref(), &path);
            let hosts = {
                let mut state = lock(&shared);
                state.remote.hosts.programs = programs;
                state.remote.hosts.clone()
            };
            let mut known = named(&hosts.machines);
            if hosts.sheprd {
                known.extend(saved().into_iter().map(|host| (host.id, host.label)));
            }
            {
                let mut state = lock(&shared);
                if state.remote.hosts.known != known {
                    state.remote.hosts.known = known;
                    state.remote.hosts.cached = None;
                    state.dirty = true;
                }
            }
            let Some(id) = which else {
                return;
            };
            let name = hosts.name(&id).unwrap_or_default();
            let said = hosts.machine(&id).and_then(|machine| {
                // The user asked: it is tried whatever went wrong before.
                machine.try_anew();
                machine.run(&scripts::agents(), MAX_AGENTS)
            });
            let look = match said {
                Ok(said) => {
                    let mut offers = offers::parse(&String::from_utf8_lossy(&said));
                    offers.truncate(MOST_AGENTS);
                    Look::Ready(offers)
                },
                Err(fault) => Look::Failed(fault.told(&name)),
            };
            let mut state = lock(&shared);
            state.remote.hosts.looks.insert(id, look);
            state.remote.hosts.cached = None;
            state.dirty = true;
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_name_computers_and_the_ways_to_them() {
        let settings = json!({ "machines": [
            { "id": "box", "name": "The box", "command": ["ssh", "box"] },
            { "id": "bare", "command": ["ssh", "bare"] },
            { "id": "nothing", "command": [] },
            { "name": "No id", "command": ["ssh", "x"] },
        ]});
        let hosts = Hosts::from_settings(&settings, false);
        assert_eq!(hosts.name("box").as_deref(), Some("The box"));
        assert_eq!(hosts.name("bare").as_deref(), Some("bare"));
        assert_eq!(hosts.known.len(), 2, "{:?}", hosts.known);
        let reach = Reach::Command(vec!["ssh".to_owned(), "box".to_owned()]);
        assert_eq!(hosts.machine("box").unwrap().reach, reach);
        assert_eq!(hosts.machine("other"), Err(Fault::Unknown));
    }

    #[test]
    fn a_host_is_reached_the_way_sheprd_reaches_it() {
        let listed = json!([
            { "id": "local", "status": "online" },
            { "id": "ssh:abc", "route": { "kind": "relay", "target": "me@abc.sheprd.invalid" } },
            { "id": "ssh:def", "route": {} },
        ]);
        let route = |id| route_in(&listed, id);
        assert_eq!(route("abc").as_deref(), Some("me@abc.sheprd.invalid"));
        assert_eq!(route("def"), None);
        assert_eq!(route("local"), None);
    }
}
