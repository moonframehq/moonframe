//! Local rules are scoped like credentials, to a record and its exact target.
//! The gateway reads an atomic snapshot at every call. Writers share the
//! config lock so neither a replacement nor another editor can race a save.

use {
    crate::{own, state::Tools, view::opaque},
    herdr_mcp::gateway::{Config, Error, Record, Settings},
    moonframe_connections::{Permission, ToolAction, ToolRules, ToolSettings},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs::File,
        io::{ErrorKind, Read as _, Write as _},
        path::PathBuf,
    },
};

const LIMIT: usize = 2 * 1024 * 1024;
const UNREADABLE: &str =
    "Cannot read MCP tool permissions. Calls are blocked until the permissions file is repaired.";

#[derive(Default)]
pub(super) struct Rules(BTreeMap<String, ToolRules>);

pub(super) fn path(config: &Config) -> PathBuf {
    config.path().with_file_name("tool-permissions.json")
}

impl Rules {
    pub(super) fn read(config: &Config) -> Result<Self, Error> {
        let file = match File::open(path(config)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > LIMIT {
            return Err(Error::Limit);
        }
        Ok(Self(serde_json::from_slice(&bytes)?))
    }

    pub(super) fn permission(&self, key: &str, tool: &str) -> Permission {
        self.0
            .get(key)
            .map_or(Permission::Allow, |rules| rules.permission(tool))
    }

    /// Delete only after removal commits. If cleanup fails the orphaned
    /// key is inert and the next settings write will also prune it.
    pub(super) fn removed(config: &Config, record: &Record) {
        let cleanup = config.edit(|settings| {
            let mut rules = Self::read(config)?;
            if rules.0.contains_key(&record.key()?) {
                rules.write(config, settings)?;
            }
            Ok(())
        });
        if let Err(error) = cleanup {
            tracing::warn!("Could not clean up old tool permissions: {error}");
        }
    }

    fn write(&mut self, config: &Config, settings: &Settings) -> Result<(), Error> {
        let live = settings
            .active()
            .map(Record::key)
            .collect::<Result<BTreeSet<_>, _>>()?;
        self.0
            .retain(|key, rules| live.contains(key) && rules != &ToolRules::default());
        let bytes = serde_json::to_vec_pretty(&self.0)?;
        if bytes.len() > LIMIT {
            return Err(Error::Limit);
        }
        let path = path(config);
        let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(Error::Invalid)?)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
}

/// Shown in native Settings only. A sign-in in progress can have a different
/// handle, so never associate its row with a replacement by name alone.
pub(super) fn settings(
    rules: &Result<Rules, Error>,
    binding: &str,
    command: bool,
    tools: &Tools,
) -> ToolSettings {
    let rules = rules
        .as_ref()
        .map_err(|_| UNREADABLE.to_owned())
        .map(|rules| {
            rules
                .0
                .iter()
                .find(|(key, _)| opaque(key) == binding)
                .map(|(_, rules)| rules.clone())
                .unwrap_or_default()
        });
    ToolSettings {
        binding: binding.to_owned(),
        command,
        names: tools.names(binding),
        rules,
    }
}

pub(super) fn configure(
    config: &Config,
    tools: &Tools,
    name: &str,
    binding: &str,
    action: ToolAction,
) -> Result<(), String> {
    let reviewed = |settings: &Settings| {
        let record = settings.find(name)?;
        if !settings.trusted(record) || opaque(&record.key()?) != binding {
            return Err(Error::Changed);
        }
        Ok(record.clone())
    };
    if matches!(action, ToolAction::Discover) {
        let record = config
            .read()
            .and_then(|settings| reviewed(&settings))
            .map_err(|error| own::told(&error))?;
        if !record.server.enabled {
            return Err("Turn on this connection before listing tools.".to_owned());
        }
        // Starting a command requires an explicit click. Never hold the
        // config lock while waiting on the process or a remote server.
        return tools
            .discover(config, &record)
            .map_err(|error| own::told(&error));
    }
    config
        .edit(|settings| {
            let key = reviewed(settings)?.key()?;
            let mut all = Rules::read(config)?;
            let rules = all.0.entry(key).or_default();
            match action {
                ToolAction::Default(permission) if rules.default == permission => return Ok(()),
                ToolAction::Default(permission) => rules.default = permission,
                ToolAction::Override(tool, permission) => {
                    if !rules.overrides.contains_key(&tool)
                        && !tools
                            .names(binding)
                            .is_some_and(|names| names.contains(&tool))
                    {
                        return Err(Error::Changed);
                    }
                    if rules.overrides.get(&tool).copied() == permission {
                        return Ok(());
                    }
                    if let Some(permission) = permission {
                        rules.overrides.insert(tool, permission);
                    } else {
                        rules.overrides.remove(&tool);
                    }
                },
                ToolAction::Discover => return Err(Error::Invalid),
            }
            all.write(config, settings)
        })
        .map_err(|error| format!("Could not save tool permissions. {}", own::told(&error)))
}
