//! Preflight a set against the app's own gateway. Recheck under the gateway
//! lock at install time so a concurrent edit cannot redirect credentials.

use {
    crate::{own, own_app},
    herdr_mcp::gateway::{Auth, Config, Error, Record, Server, Settings},
};

/// Configuration sets can only add remote servers, never local commands.
pub struct Remote {
    pub name: String,
    pub url: String,
    pub auth: Authentication,
}

pub enum Authentication {
    OAuth { client_id: Option<String> },
    None,
    Bearer,
    Header(String),
}

impl From<Remote> for Server {
    fn from(remote: Remote) -> Self {
        let mut server = Self {
            name: remote.name,
            url: Some(remote.url),
            enabled: true,
            ..Self::default()
        };
        server.auth = match remote.auth {
            Authentication::OAuth { client_id } => {
                server.client_id = client_id;
                Auth::Oauth
            },
            Authentication::None => Auth::None,
            Authentication::Bearer => Auth::Bearer,
            Authentication::Header(header) => {
                server.header = Some(header);
                Auth::Header
            },
        };
        server
    }
}

pub struct Servers {
    config: Config,
    entries: Vec<Server>,
}

impl Servers {
    pub fn prepare(entries: Vec<Remote>) -> Result<Self, String> {
        Self::at(own::config(), entries)
    }

    fn at(config: Config, entries: Vec<Remote>) -> Result<Self, String> {
        let mut servers = Self {
            config,
            entries: Vec::with_capacity(entries.len()),
        };
        if entries.is_empty() {
            return Ok(servers);
        }
        let mut settings = servers.config.read().map_err(|e| own::told(&e))?;
        for entry in entries {
            let server = Server::from(entry);
            if let Some(service) = own_app::lacks_client(&server) {
                return Err(service.needs_client());
            }
            insert(&mut settings, &server)
                .map_err(|e| format!("{}: {}", server.name, own::told(&e)))?;
            servers.entries.push(server);
        }
        settings.validate().map_err(|e| own::told(&e))?;
        Ok(servers)
    }

    /// Only after confirmation, consult the local keyring for the servers
    /// in this set. A disabled server stays off and needs no prompt.
    pub fn install(self, committed: impl FnOnce()) -> Result<Vec<String>, String> {
        if self.entries.is_empty() {
            return Ok(Vec::new());
        }
        self.config
            .edit(|settings| {
                for server in &self.entries {
                    insert(settings, server)?;
                }
                Ok(())
            })
            .map_err(|e| own::told(&e))?;
        committed();
        let settings = self.config.read().map_err(|e| own::told(&e))?;
        let candidates = self.entries.iter().filter_map(|server| {
            let record = settings.find(&server.name).ok()?;
            (record.server == *server && server.requires_secret()).then_some(record)
        });
        let mut candidates = candidates.peekable();
        if candidates.peek().is_none() {
            return Ok(Vec::new());
        }
        let signed = self.config.all_signed_in().map_err(|error| {
            format!(
                "Servers saved, but sign-ins could not be checked. {}",
                own::told(&error)
            )
        })?;
        Ok(candidates
            .filter(|record| !signed.contains(&record.id))
            .map(|record| record.server.name.clone())
            .collect())
    }
}

fn insert(settings: &mut Settings, server: &Server) -> Result<(), Error> {
    if let Ok(existing) = settings.find(&server.name) {
        let mut wanted = server.clone();
        wanted.enabled = existing.server.enabled;
        return if existing.server == wanted {
            Ok(())
        } else {
            Err(Error::Changed)
        };
    }
    settings.put(None, Record::new(server.clone()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            configuration_set::{Authentication, Remote, Servers},
            edit, own,
        },
        serde_json::json,
    };

    fn remote(name: &str) -> Remote {
        Remote {
            name: name.into(),
            url: format!("https://{name}.example.org/mcp"),
            auth: Authentication::OAuth { client_id: None },
        }
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_credentials_report_a_committed_import_and_disabled_servers_skip_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let config = own::at("test", "Test", dir.path().into());
        config
            .edit(|settings| {
                settings.allow_plaintext = true;
                Ok(())
            })
            .unwrap();
        std::fs::create_dir(dir.path().join("mcp-credentials")).unwrap();
        let prepare = || Servers::at(config.clone(), vec![remote("docs")]).unwrap();
        let mut committed = false;
        let error = prepare().install(|| committed = true).unwrap_err();
        assert!(committed && error.contains("Servers saved"));
        edit::enable(&config, "docs", false).unwrap();
        assert!(prepare().install(|| {}).unwrap().is_empty());
    }

    #[test]
    fn configuration_set_keeps_identity_and_disabled_state_and_rechecks_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        // Let Config create its private directory, even with a group-writable umask.
        let config = own::at("simple", "Simple", dir.path().join("mcp"));
        config
            .edit(|settings| {
                settings.allow_plaintext = true;
                Ok(())
            })
            .unwrap();
        let prepare = || Servers::at(config.clone(), vec![remote("docs")]).unwrap();
        assert_eq!(prepare().install(|| {}).unwrap(), ["docs"]);
        edit::enable(&config, "docs", false).unwrap();
        let before = config.read().unwrap().find("docs").unwrap().clone();
        assert!(prepare().install(|| {}).unwrap().is_empty());
        let read = config.read().unwrap();
        assert_eq!(read.active().count(), 1);
        assert_eq!(read.find("docs").unwrap(), &before);
        let pending = Servers::at(config.clone(), vec![remote("wiki"), remote("search")]).unwrap();
        edit::add(
            &config,
            &json!({"name":"search","url":"https://other.example.org/mcp"}),
        )
        .unwrap();
        assert!(pending.install(|| {}).is_err());
        assert!(Servers::at(config.clone(), vec![remote("search")]).is_err());
        assert!(config.read().unwrap().find("wiki").is_err());
    }
}
