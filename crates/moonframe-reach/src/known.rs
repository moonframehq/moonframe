//! Which computers there are, and the way to one that works now.

use {
    crate::{Fault, Machine, ScriptLimits, machine::Reach, ssh_config},
    serde_json::Value,
    sha2::{Digest, Sha256},
    sheprd_client::{Destination, SavedHost, relay_host, resolve_destination},
    std::{
        io,
        path::{Path, PathBuf},
        process::Command,
        sync::{Once, atomic::AtomicBool},
        time::Duration,
    },
};

/// How long Sheprd may take to say which way to a host works now, and the most
/// it may say, in bytes.
const ROUTES: Duration = Duration::from_secs(5);
const MAX_ROUTES: u64 = 4 << 20;

/// What the id of a computer the SSH configuration names starts with: Sheprd's
/// and the settings' have ids of their own.
const SSH: &str = "ssh-config:";

/// All the computers an app may offer.
#[derive(Clone, Default)]
pub struct Computers {
    /// From the settings.
    machines: Vec<Machine>,
    /// Sheprd's, and the SSH configuration's, are looked for too.
    own: bool,
}

impl Computers {
    pub fn new(settings: &Value, own: bool) -> Self {
        Self {
            machines: machines(settings),
            own,
        }
    }

    /// Their ids and names, in the order to show them. No computer is reached.
    pub fn list(&self) -> Vec<(String, String)> {
        let machines = self.machines.iter();
        let mut all: Vec<_> = machines
            .map(|machine| (machine.id.clone(), machine.name.clone()))
            .collect();
        if !self.own {
            return all;
        }
        let saved = saved();
        for host in ssh_config::hosts(moonframe_providers::program::home().as_deref()) {
            // One saved in Sheprd is reached as Sheprd does.
            if !saved.iter().any(|saved| host.is(&saved.target)) {
                all.push((format!("{SSH}{}", host.alias), host.alias));
            }
        }
        let at = self.machines.len();
        let saved = saved.into_iter().map(|host| (host.id, host.label));
        all.splice(at..at, saved);
        all
    }

    /// Bind unattended access to the configured target without storing command
    /// arguments in the shared cache. A saved host's current route may change.
    pub fn sync_identity(&self, id: &str) -> Option<[u8; 32]> {
        if let Some(machine) = self.machines.iter().find(|machine| machine.id == id) {
            let Reach::Command(argv) = &machine.reach else {
                return None;
            };
            let bytes = serde_json::to_vec(&("command", id, argv)).ok()?;
            return Some(Sha256::digest(bytes).into());
        }
        if !self.own {
            return None;
        }
        let target = if let Some(alias) = id.strip_prefix(SSH) {
            let hosts = ssh_config::hosts(moonframe_providers::program::home().as_deref());
            hosts.into_iter().find(|host| host.alias == alias)?.alias
        } else {
            saved().into_iter().find(|host| host.id == id)?.target
        };
        // The discovery parser only lists aliases. Ask OpenSSH for the
        // effective account, host and port, including wildcard and Match rules.
        prepare(&programs());
        let destination = resolve_destination(&target).ok()?;
        ssh_identity(id, &target, &destination)
    }

    /// The computer `id` and the way to it that works now.
    pub fn machine(&self, id: &str) -> Result<Machine, Fault> {
        if let Some(machine) = self.machines.iter().find(|machine| machine.id == id) {
            return Ok(machine.clone());
        }
        if !self.own {
            return Err(Fault::Unknown);
        }
        let Some(alias) = id.strip_prefix(SSH) else {
            return saved_machine(id, &programs());
        };
        let known = self.list().into_iter().any(|(known, _)| known == id);
        if !known {
            return Err(Fault::Unknown);
        }
        prepare(&programs());
        Ok(Machine {
            id: id.to_owned(),
            name: alias.to_owned(),
            reach: Reach::Ssh(alias.to_owned()),
        })
    }
}

fn ssh_identity(id: &str, target: &str, destination: &Destination) -> Option<[u8; 32]> {
    let Destination { user, host, port } = destination;
    let bytes = serde_json::to_vec(&("ssh", id, target, user, host, port)).ok()?;
    Some(Sha256::digest(bytes).into())
}

/// Where Sheprd's programs may be: in an installed app, then on the search path.
fn programs() -> Vec<PathBuf> {
    let home = moonframe_providers::program::home();
    let apps = home.iter().map(PathBuf::as_path).chain([Path::new("/")]);
    let mut folders: Vec<PathBuf> = apps
        .map(|root| root.join("Applications/Sheprd.app/Contents/MacOS"))
        .collect();
    let path = std::env::var_os("PATH");
    let path = moonframe_providers::program::search_path(path.as_deref(), home.as_deref());
    folders.extend(std::env::split_paths(&path));
    folders
}

/// The `[settings] machines`.
pub fn machines(settings: &Value) -> Vec<Machine> {
    let machines = settings.get("machines").and_then(Value::as_array);
    machines
        .into_iter()
        .flatten()
        .filter_map(machine_of)
        .collect()
}

/// The host `id` saved in Sheprd, whose programs may be in the folders
/// `programs`, and the way to it that works now.
pub fn saved_machine(id: &str, programs: &[PathBuf]) -> Result<Machine, Fault> {
    let saved = saved().into_iter().find(|saved| saved.id == id);
    let saved = saved.ok_or(Fault::Unknown)?;
    prepare(programs);
    let target = route(programs, id).unwrap_or(saved.target);
    Ok(Machine {
        id: saved.id,
        name: saved.label,
        reach: Reach::Ssh(target),
    })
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
    let name = text("name").unwrap_or_else(|| id.clone());
    let words = words.filter(|words| !words.is_empty())?;
    Some(Machine::by_command(&id, &name, words))
}

/// The hosts saved in Sheprd that are on.
pub fn saved() -> Vec<SavedHost> {
    match sheprd_client::load_saved_hosts(false) {
        Ok(hosts) => hosts.into_iter().filter(|host| host.enabled).collect(),
        Err(error) => {
            tracing::debug!("Sheprd's hosts are not read: {error}");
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

/// The address of the route to host `id` that Sheprd uses now, when it runs.
/// The one saved may be a network the user is not on.
fn route(programs: &[PathBuf], id: &str) -> Option<String> {
    let sheprd = beside(programs, "sheprd")?;
    let mut command = Command::new(sheprd);
    command.args(["host", "list", "--json"]);
    let limits = ScriptLimits {
        output: MAX_ROUTES,
        idle: ROUTES,
    };
    let mut said = Vec::new();
    let never = AtomicBool::new(false);
    sheprd_client::run_script_command(command, io::empty(), &mut said, limits, &never).ok()?;
    route_in(&serde_json::from_slice(&said).ok()?, id)
}

fn route_in(listed: &Value, id: &str) -> Option<String> {
    let listed = listed.as_array()?.iter();
    let name = format!("ssh:{id}");
    let mut found = listed.filter(|host| host.get("id").and_then(Value::as_str) == Some(&name));
    let target = found.next()?.get("route")?.get("target")?.as_str()?;
    (!target.is_empty()).then(|| target.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    #[test]
    fn ssh_consent_tracks_the_effective_destination_behind_an_alias() {
        let identity = |user: &str, host: &str, port| {
            let destination = Destination {
                user: user.into(),
                host: host.into(),
                port,
            };
            ssh_identity("ssh-config:box", "box", &destination).unwrap()
        };
        let allowed = identity("me", "example.test", 22);
        assert_ne!(allowed, identity("other", "example.test", 22));
        assert_ne!(allowed, identity("me", "elsewhere.test", 22));
        assert_ne!(allowed, identity("me", "example.test", 2222));
    }

    #[test]
    fn the_settings_name_computers_and_the_ways_to_them() {
        let settings = json!({ "machines": [
            { "id": "box", "name": "The box", "command": ["ssh", "box"] },
            { "id": "bare", "command": ["ssh", "bare"] },
            { "id": "nothing", "command": [] },
            { "name": "No id", "command": ["ssh", "x"] },
        ]});
        let computers = Computers::new(&settings, false);
        let named = |id: &str, name: &str| (id.to_owned(), name.to_owned());
        assert_eq!(computers.list(), [
            named("box", "The box"),
            named("bare", "bare")
        ]);
        let reach = Reach::Command(vec!["ssh".to_owned(), "box".to_owned()]);
        assert_eq!(computers.machine("box").unwrap().reach, reach);
        assert_eq!(computers.machine("other"), Err(Fault::Unknown));
        assert_eq!(computers.machine("ssh-config:x"), Err(Fault::Unknown));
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
