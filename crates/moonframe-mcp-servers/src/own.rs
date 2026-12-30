//! The list is this app's own: its folder, its credentials, and the gateway
//! that gives its servers to its chats. Sheprd has a list like it, made by
//! the same crates, and neither reads the other's.

use {
    crate::own_app,
    herdr_mcp::{
        client::{ClientAuth, Owner, SHEPRD},
        gateway::{Auth, Config, Error, Server, Settings, forward_to, sourced_candidates},
    },
    moonframe_packages::paths,
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{Mutex, OnceLock, PoisonError},
    },
};

/// What the gateway is called in a chat: its tools are
/// `moonframe-gateway__<server>__<tool>`.
pub const GATEWAY: &str = "moonframe-gateway";

/// Where the user changes these servers, as errors say it.
const SETTINGS: &str = "Settings, Connections";

/// Whose list the one in `dir` is, for the sign-in page and the keyring. The
/// folder is in the keyring's name: its credentials are one record, which
/// lists in two folders would take from each other, and a gateway started on
/// another folder reaches none of them.
pub(crate) fn owner(name: &str, title: &str, dir: &Path) -> &'static Owner {
    static OWNERS: Mutex<Vec<&'static Owner>> = Mutex::new(Vec::new());
    let keyring = format!("org.moonframe.{name}.mcp:{}", dir.display());
    let mut owners = OWNERS.lock().unwrap_or_else(PoisonError::into_inner);
    let had = (owners.iter()).find(|one| one.keyring == keyring && one.name == title);
    if let Some(owner) = had {
        return owner;
    }
    // Kept for good, as there is one for each list this process opens.
    let owner: &'static Owner = Box::leak(Box::new(Owner {
        name: title.to_owned().leak(),
        keyring: keyring.leak(),
        keyring_label: format!("{title}'s MCP servers").leak(),
        signed: moonframe_providers::signed::SIGNED,
        gateway: GATEWAY,
        client: name.to_owned().leak(),
        settings: SETTINGS,
        scheme: None,
        logo: None,
        client_metadata: None,
    }));
    owners.push(owner);
    owner
}

pub(crate) fn at(name: &str, title: &str, dir: PathBuf) -> Config {
    Config::of(owner(name, title, &dir), dir)
}

/// The app this run is: its name, its title, and the folder of its list.
pub(crate) struct App {
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) dir: PathBuf,
}

impl App {
    /// `profile` is an app Moonframe runs, whose list is not Moonframe's own.
    pub(crate) fn of(profile: Option<&str>, title: Option<&str>, state: &Path) -> Self {
        let identity = moonframe_packages::identity();
        Self {
            name: profile.unwrap_or(&identity.name).to_owned(),
            title: title.unwrap_or(&identity.title).to_owned(),
            dir: state.join(match profile {
                Some(profile) => format!("mcp-{profile}"),
                None => "mcp".to_owned(),
            }),
        }
    }

    fn here() -> Self {
        let title = moonframe_providers::editable().map(|editable| editable.title.as_str());
        Self::of(moonframe_providers::profile(), title, &paths::state_dir())
    }
}

/// This app's list.
pub(crate) fn config() -> Config {
    let App { name, title, dir } = App::here();
    at(&name, &title, dir)
}

/// The app's list while its provider runs: only then do its chats get it.
static OPENED: OnceLock<Config> = OnceLock::new();

pub(crate) fn opened(config: &Config) {
    let _ = OPENED.set(config.clone());
}

/// What gives a chat the servers that are on, as ACP lists one, run by
/// `exe`; nothing when none is.
pub fn server(exe: &Path) -> Option<Value> {
    let config = OPENED.get()?;
    let settings = config
        .read()
        .inspect_err(|error| tracing::warn!("mcp: chats get no servers: {error}"))
        .ok()?;
    settings
        .active()
        .any(|record| settings.trusted(record) && record.server.enabled)
        .then(|| {
            let app = App::here();
            json!({
                "name": GATEWAY,
                "command": exe,
                "args": [
                    "mcp", "servers", "--dir", config.path().parent(), "--app", app.name,
                    "--title", app.title, "--agent", "{agent}",
                ],
                "env": [],
            })
        })
}

/// Serves one chat on stdio: `moonframe mcp servers`.
pub fn serve(name: &str, title: &str, dir: PathBuf, agent: String) -> Result<(), String> {
    forward_to(at(name, title, dir), agent).map_err(|error| told(&error))
}

/// A server another app here has.
#[derive(Clone)]
pub(crate) struct Found {
    /// Whose it is.
    pub(crate) source: &'static str,
    pub(crate) server: Server,
    /// Kept to some folders there, so not one for every chat here.
    pub(crate) limited: bool,
}

/// The servers other apps here have, those the user could sign in to here.
/// Their credentials stay where they are: the user signs in again.
pub(crate) fn found() -> Vec<Found> {
    let theirs = sourced_candidates().unwrap_or_default().into_iter();
    let mut found: Vec<Found> = theirs
        .map(|(source, server)| Found {
            source,
            // Those apps have no such switch.
            server: Server {
                enabled: true,
                ..server
            },
            limited: false,
        })
        .collect();
    if let Ok(settings) = Config::local().and_then(|config| config.read()) {
        found.extend(sheprds(&settings));
    }
    found.retain(|found| can_connect(&found.server));
    found
}

/// Sheprd's, as they are there: one that is off, or kept to some folders, is
/// not one the user gave every chat.
pub(crate) fn sheprds(settings: &Settings) -> impl Iterator<Item = Found> {
    settings
        .active()
        .filter(|record| settings.trusted(record))
        .map(|record| {
            let policy = settings.policy(record);
            Found {
                source: "Sheprd",
                server: record.server.clone(),
                limited: !policy.future || policy.folders.values().any(|on| !on),
            }
        })
}

/// Whether the user can sign in to it here: a command's secret variables, an
/// app that signs in as itself and one with a client secret have no form, and
/// a service that needs an app of the user's own has a form of its own. That
/// also says that signing in with an app another program uses, as an import
/// would, signs that one out.
pub(crate) fn can_connect(server: &Server) -> bool {
    server.secret_env.is_empty()
        && server.auth != Auth::ClientCredentials
        && (server.auth != Auth::Oauth || server.app.client_auth == ClientAuth::None)
        && own_app::wants_app(server).is_none()
}

/// An error in this app's words: the crate's name Sheprd's own settings.
pub(crate) fn told(error: &Error) -> String {
    use {herdr_credentials::Error as Kept, herdr_mcp::client::Error as Client};
    match error {
        Error::Store(Kept::Io(_) | Kept::Permissions) => {
            "The file sign-ins are kept in cannot be used: it must be yours, and only yours to read."
                .to_owned()
        },
        Error::Store(_) => if cfg!(target_os = "linux") {
            "The desktop keyring, where sign-ins are kept, is locked or not running. Unlock it, or start GNOME Keyring, KWallet or KeePassXC, then try again."
        } else {
            "The system's keyring, where sign-ins are kept, cannot be used. Unlock it, then try again."
        }
        .to_owned(),
        Error::Client(Client::CallbackBusy(port)) => format!(
            "Another program uses port {port}, which the sign-in comes back to. Close it, then try again."
        ),
        Error::Client(Client::ClientIdRequired) => {
            "This server needs an app of your own: add it again with its client ID.".to_owned()
        },
        error => error.to_string().replace(SHEPRD.settings, SETTINGS),
    }
}
