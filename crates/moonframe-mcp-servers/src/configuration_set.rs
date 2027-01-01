//! Preflight a set against the app's own gateway. Recheck under the gateway
//! lock at install time so a concurrent edit cannot redirect credentials.

use {
    crate::{edit, own, own_app},
    herdr_mcp::gateway::{Config, Error, Record, Server, Settings},
    serde_json::Value,
};

pub struct Servers {
    config: Config,
    entries: Vec<Server>,
}

impl Servers {
    pub fn prepare(entries: &[Value]) -> Result<Self, String> {
        Self::at(own::config(), entries)
    }

    fn at(config: Config, entries: &[Value]) -> Result<Self, String> {
        let mut servers = Self {
            config,
            entries: Vec::new(),
        };
        if entries.is_empty() {
            return Ok(servers);
        }
        let mut settings = servers.config.read().map_err(|e| own::told(&e))?;
        for entry in entries {
            if entry.get("url").and_then(Value::as_str).is_none()
                || entry.get("name").and_then(Value::as_str).is_none()
                || entry.get("command").is_some()
            {
                return Err("Expected a named remote server.".into());
            }
            let server = edit::by_hand(entry.as_object().ok_or("Expected an MCP server.")?)?;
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
    pub fn install(self) -> Result<Vec<String>, String> {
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
        let settings = self.config.read().map_err(|e| own::told(&e))?;
        let signed = self.config.all_signed_in().unwrap_or_default();
        Ok(self
            .entries
            .iter()
            .filter_map(|server| {
                let record = settings.find(&server.name).ok()?;
                (record.server == *server
                    && server.requires_secret()
                    && !signed.contains(&record.id))
                .then(|| server.name.clone())
            })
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
        crate::{configuration_set::Servers, edit, own},
        serde_json::json,
    };

    #[test]
    fn configuration_set_keeps_identity_and_disabled_state_and_rechecks_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let config = own::at("simple", "Simple", dir.path().into());
        let one = json!({"name":"docs","url":"https://docs.example.org/mcp"});
        let prepare = || Servers::at(config.clone(), std::slice::from_ref(&one)).unwrap();
        assert_eq!(prepare().install().unwrap(), ["docs"]);
        edit::enable(&config, "docs", false).unwrap();
        let before = config.read().unwrap().find("docs").unwrap().clone();
        assert!(prepare().install().unwrap().is_empty());
        let read = config.read().unwrap();
        assert_eq!(read.active().count(), 1);
        assert_eq!(read.find("docs").unwrap(), &before);
        let two = json!({"name":"search","url":"https://search.example.org/mcp"});
        let pending = Servers::at(config.clone(), &[
            json!({"name":"wiki","url":"https://wiki.example.org/mcp"}),
            two.clone(),
        ])
        .unwrap();
        edit::add(
            &config,
            &json!({"name":"search","url":"https://other.example.org/mcp"}),
        )
        .unwrap();
        assert!(pending.install().is_err());
        assert!(Servers::at(config.clone(), &[two]).is_err());
        assert!(config.read().unwrap().find("wiki").is_err());
    }
}
