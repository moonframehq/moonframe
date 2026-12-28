//! Services whose MCP server registers no app by itself, so the user makes one
//! with the service and gives its client ID. Sheprd's presets have none of
//! them. Their sign-in asks for every scope the server advertises.

use {
    herdr_mcp::gateway::{Auth, Server},
    serde_json::{Value, json},
};

/// Where Sheprd's sign-in returns to for an app of the user's own. The service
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

impl Service {
    /// The server, signing in as the user's app `client_id`.
    pub(crate) fn to_server(&self, client_id: &str) -> Result<Server, String> {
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
