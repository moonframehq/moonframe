//! The user's other computers, as Sheprd has them saved, and what each offers
//! a new chat. They are read on a thread as the user looks, never by a timer.

use {
    super::{
        scripts,
        shell::{Fault, Machine},
    },
    crate::{
        Shared, lock,
        offers::{self, Offer},
        room,
    },
    moonframe_core::Data,
    moonframe_reach::saved,
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        ffi::{OsStr, OsString},
        path::{Path, PathBuf},
        sync::Arc,
        thread,
    },
};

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
        let machines = moonframe_reach::machines(settings);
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
        moonframe_reach::saved_machine(id, &self.programs)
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
                    // A remote chat still needs a configured model before it can start.
                    offers.retain(|offer| {
                        offer.agent != "moltis"
                            || (crate::models::profile() == "simple" && offer.has_models())
                    });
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
        let command = vec!["ssh".to_owned(), "box".to_owned()];
        let machine = Machine::by_command("box", "The box", command);
        assert_eq!(hosts.machine("box").unwrap(), machine);
        assert_eq!(hosts.machine("other"), Err(Fault::Unknown));
    }
}
