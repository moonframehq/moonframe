//! The agents `acp` knows how to start, and finding their commands: the
//! table sheprd-acp uses (`herdr_chat_protocol::Agent`), read from it so an
//! agent Sheprd adds comes here too, with each agent's ACP command first and
//! an `npx` fallback for the adapters.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// A command that starts an agent: its program and arguments.
type Candidate = (&'static str, &'static [&'static str]);

/// An agent: its name in messages, its title, how to sign in, and the
/// commands that start it over ACP, most preferred first.
pub(crate) struct Agent {
    pub(crate) name: &'static str,
    pub(crate) title: &'static str,
    pub(crate) login: &'static str,
    candidates: &'static [Candidate],
}

pub(crate) static AGENTS: LazyLock<Vec<Agent>> = LazyLock::new(|| {
    herdr_chat_protocol::Agent::ALL
        .iter()
        .map(|agent| Agent {
            name: agent.name(),
            title: agent.display_name(),
            login: agent.login_hint(),
            candidates: agent.candidates(),
        })
        .collect()
});

/// Antigravity's command, a name its editor's launcher has too.
const ANTIGRAVITY: &str = "agy";

/// The runner that fetches an adapter package on first use.
const FETCHER: &str = "npx";

pub(crate) fn find(name: &str) -> Option<&'static Agent> {
    AGENTS.iter().find(|agent| agent.name == name)
}

/// How an agent can be started here.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Found {
    /// Its own ACP command is installed.
    Installed(PathBuf, Vec<String>),
    /// Only `npx` can start it, downloading the adapter on first use.
    Fetched(PathBuf, Vec<String>),
    Missing,
}

impl Agent {
    pub(crate) fn locate(&self, path: &OsStr) -> Found {
        let mut fetched = None;
        for (program, args) in self.candidates {
            let found = if *program == ANTIGRAVITY {
                let home = std::env::var_os("HOME").map(PathBuf::from);
                let path = cli_first(path, home.as_deref());
                moonframe_providers::program::find(program, &path)
            } else {
                moonframe_providers::program::find(program, path)
            };
            let Some(found) = found else {
                continue;
            };
            let args = args.iter().map(|arg| (*arg).to_owned()).collect();
            if *program == FETCHER {
                fetched.get_or_insert(Found::Fetched(found, args));
            } else {
                return Found::Installed(found, args);
            }
        }
        fetched.unwrap_or(Found::Missing)
    }

    /// What to install to run it, for an agent with no command here.
    pub(crate) fn missing(&self) -> String {
        let first = self.candidates.first().map(|(program, _)| *program);
        format!(
            "{} is not installed here (looked for `{}`)",
            self.title,
            first.unwrap_or(self.name)
        )
    }
}

/// `path` with the folders Antigravity's CLI installs to moved first, as
/// sheprd-acp looks for it: its editor puts an `agy` of its own on `PATH`,
/// which speaks no ACP. Adds no folder `path` lacks.
fn cli_first(path: &OsStr, home: Option<&Path>) -> OsString {
    let preferred: Vec<PathBuf> = home
        .map(|home| home.join(".local/bin"))
        .into_iter()
        .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from))
        .collect();
    let (first, rest): (Vec<PathBuf>, Vec<PathBuf>) =
        std::env::split_paths(path).partition(|dir| preferred.contains(dir));
    std::env::join_paths(first.into_iter().chain(rest)).unwrap_or_else(|_| path.to_owned())
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::os::unix::fs::PermissionsExt};

    fn install(dir: &Path, program: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let file = dir.join(program);
        std::fs::write(&file, "").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file
    }

    #[test]
    fn every_agent_sheprd_starts_is_found_by_its_own_command() {
        for agent in herdr_chat_protocol::Agent::ALL {
            let known = find(agent.name()).unwrap();
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(known.locate(dir.path().as_os_str()), Found::Missing);
            // Lumen has no command of its own to look for.
            let Some((program, args)) = agent.candidates().first() else {
                assert_eq!(*agent, herdr_chat_protocol::Agent::Moltis);
                continue;
            };
            let file = install(dir.path(), program);
            let args = args.iter().map(|arg| (*arg).to_owned()).collect();
            assert_eq!(
                known.locate(dir.path().as_os_str()),
                Found::Installed(file, args),
                "{agent}"
            );
        }
    }

    #[test]
    fn omp_needs_only_its_own_acp_server() {
        let dir = tempfile::tempdir().unwrap();
        let agent = find("omp").unwrap();
        install(dir.path(), "pi-acp");
        assert_eq!(agent.locate(dir.path().as_os_str()), Found::Missing);
        let omp = install(dir.path(), "omp");
        assert_eq!(
            agent.locate(dir.path().as_os_str()),
            Found::Installed(omp, vec!["acp".into()])
        );
    }

    #[test]
    fn antigravitys_cli_wins_over_its_editors_launcher() {
        let home = tempfile::tempdir().unwrap();
        let editor = home.path().join("editor");
        let cli = home.path().join(".local/bin");
        install(&editor, ANTIGRAVITY);
        let file = install(&cli, ANTIGRAVITY);
        let path = std::env::join_paths([&editor, &cli]).unwrap();
        let path = cli_first(&path, Some(home.path()));
        assert_eq!(
            moonframe_providers::program::find(ANTIGRAVITY, &path),
            Some(file)
        );
    }
}
