//! The list is this app's own: its folder, its credentials, and the gateway
//! that gives its servers to its chats. Sheprd has a list like it, made by
//! the same crates, and neither reads the other's.

use {
    herdr_mcp::{
        client::{Owner, SHEPRD},
        gateway::{Config, Error, Server, forward_to, sourced_candidates},
    },
    moonframe_packages::paths,
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::OnceLock,
    },
};

/// What the gateway is called in a chat: its tools are
/// `moonframe-gateway__<server>__<tool>`.
pub const GATEWAY: &str = "moonframe-gateway";

/// Whose list it is, for the sign-in page and the keyring.
fn owner(name: &str, title: &str) -> &'static Owner {
    static OWNER: OnceLock<Owner> = OnceLock::new();
    OWNER.get_or_init(|| Owner {
        name: title.to_owned().leak(),
        keyring: format!("org.moonframe.{name}.mcp").leak(),
        keyring_label: format!("{title}'s MCP servers").leak(),
        // As the app's other sign-ins (moonframe-providers' `secrets`).
        signed: SHEPRD.signed,
        gateway: GATEWAY,
        scheme: None,
        logo: None,
        client_metadata: None,
    })
}

pub(crate) fn at(name: &str, title: &str, dir: PathBuf) -> Config {
    Config::of(owner(name, title), dir)
}

/// This app's list.
pub(crate) fn config() -> Config {
    let identity = moonframe_packages::identity();
    at(
        &identity.name,
        &identity.title,
        paths::state_dir().join("mcp"),
    )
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
            let identity = moonframe_packages::identity();
            json!({
                "name": GATEWAY,
                "command": exe,
                "args": [
                    "mcp", "servers", "--dir", config.path().parent(), "--app", identity.name,
                    "--title", identity.title, "--agent", "{agent}",
                ],
                "env": [],
            })
        })
}

/// Serves one chat on stdio: `moonframe mcp servers`.
pub fn serve(name: &str, title: &str, dir: PathBuf, agent: String) -> Result<(), String> {
    forward_to(at(name, title, dir), agent).map_err(|error| told(&error))
}

/// The servers other apps here have, with whose each is. Their credentials
/// stay where they are: the user signs in again.
pub(crate) fn found() -> Vec<(&'static str, Server)> {
    let mut found = sourced_candidates().unwrap_or_default();
    let sheprd = Config::local().and_then(|config| config.read());
    found.extend(sheprd.iter().flat_map(|settings| {
        settings
            .active()
            .filter(|record| settings.trusted(record) && takes(&record.server))
            .map(|record| ("Sheprd", record.server.clone()))
    }));
    found
}

/// Whether the user can sign in to it here: a command's secret variables and
/// an app that signs in as itself have no form.
fn takes(server: &Server) -> bool {
    use herdr_mcp::gateway::Auth;
    server.secret_env.is_empty() && server.auth != Auth::ClientCredentials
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
        error => error
            .to_string()
            .replace("Settings > MCP", "Settings, Connections"),
    }
}
