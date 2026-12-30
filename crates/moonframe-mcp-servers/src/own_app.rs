//! Services whose MCP server registers no app by itself, so the user makes one
//! with the service and gives its client ID. Sheprd's presets have none of
//! them. Their sign-in asks for every scope the server advertises, or for those
//! that only read.

use {
    herdr_mcp::gateway::{App, Auth, Server},
    serde_json::{Value, json},
};

/// Where the sign-in returns to for an app of the user's own. The service
/// takes only an address registered with it, to the letter.
pub(crate) const CALLBACK: &str = "http://127.0.0.1:17823/callback";

#[derive(Debug)]
pub(crate) struct Service {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    icon: &'static str,
    about: &'static str,
    url: &'static str,
    /// Where the user makes the app.
    console: &'static str,
    /// The kind of app to make there, one that needs no secret.
    kind: &'static str,
    /// What a sign-in that only reads asks for, space separated.
    reads: &'static str,
}

pub(crate) const SERVICES: &[Service] = &[
    // keep-sorted start
    Service {
        id: "x",
        name: "X",
        icon: "at-sign",
        about: "Read, search and write posts, bookmarks and messages",
        url: "https://api.x.com/mcp",
        console: "https://console.x.com",
        kind: "Native App",
        reads: "tweet.read users.read bookmark.read follows.read like.read list.read mute.read \
                block.read space.read dm.read offline.access",
    },
    // keep-sorted end
];

pub(crate) fn find(id: &str) -> Option<&'static Service> {
    SERVICES.iter().find(|service| service.id == id)
}

/// The service `server` is, whatever it is named.
pub(crate) fn of(server: &Server) -> Option<&'static Service> {
    let url = server.url.as_deref()?;
    let url = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    SERVICES
        .iter()
        .find(|service| service.url.eq_ignore_ascii_case(url))
}

/// The service `server` is, when it signs in with an app of the user's, given
/// or not.
pub(crate) fn wants_app(server: &Server) -> Option<&'static Service> {
    of(server).filter(|_| matches!(server.auth, Auth::Oauth | Auth::None))
}

/// The service `server` is, when it signs in with no app of the user's.
pub(crate) fn lacks_client(server: &Server) -> Option<&'static Service> {
    wants_app(server).filter(|_| server.client_id.is_none())
}

impl Service {
    /// The server, signing in as the user's app `client_id`, for all the
    /// service offers or `read_only`.
    pub(crate) fn to_server(&self, client_id: &str, read_only: bool) -> Result<Server, String> {
        let client_id = client_id.trim();
        if client_id.is_empty() {
            return Err(self.needs_client());
        }
        if client_id.len() > 256 || !client_id.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("that is not a client ID".to_owned());
        }
        Ok(Server {
            name: self.id.to_owned(),
            url: Some(self.url.to_owned()),
            auth: Auth::Oauth,
            client_id: Some(client_id.to_owned()),
            app: App {
                scope: read_only.then(|| self.reads.to_owned()),
                ..App::default()
            },
            enabled: true,
            ..Server::default()
        })
    }

    pub(crate) fn needs_client(&self) -> String {
        format!(
            "{} needs the client ID of an app of your own: add it in Settings, Connections",
            self.name
        )
    }

    /// Its row of `app.mcp.presets`.
    pub(crate) fn row(&self, added: bool) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "kind": "http",
            "target": self.url,
            "added": added,
            "icon": self.icon,
            "about": self.about,
            "own_app": { "console": self.console, "kind": self.kind, "callback": CALLBACK },
        })
    }
}
