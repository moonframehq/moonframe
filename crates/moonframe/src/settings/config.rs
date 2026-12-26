//! App flags live under [config] in the profile's settings.toml. Only
//! preferences declared by the app cross into Luau, never host settings.

use {moonframe_core::Data, moonframe_packages::paths::Folders, std::process::ExitCode};

pub(crate) fn run(folders: &Folders, words: &[String]) -> ExitCode {
    match set(folders, words) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("config: {problem}");
            ExitCode::from(2)
        },
    }
}

fn set(folders: &Folders, words: &[String]) -> Result<(), String> {
    let [key, value] = words else {
        return Err("expected KEY true|false".to_owned());
    };
    let own = folders.own().ok_or("cannot save with --no-user")?;
    if !folders.config_keys().contains(key) {
        return Err(format!("unknown flag `{key}`"));
    }
    let enabled = value
        .parse::<bool>()
        .map_err(|_| format!("`{key}` takes true or false"))?;
    super::update(&own.join("settings.toml"), |settings| {
        let flags = settings
            .entry("config")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let table = flags.as_table_mut().ok_or("expected a [config] table")?;
        table.insert(key.clone(), enabled.into());
        Ok(())
    })
}

pub(crate) fn read(folders: &Folders) -> Option<Data> {
    let own = folders.own()?;
    let keys = folders.config_keys();
    if keys.is_empty() {
        return None;
    }
    let flags = super::value(&own.join("settings.toml"), "config");
    let mut values = std::collections::BTreeMap::new();
    for key in keys {
        if let Some(value) = flags
            .as_ref()
            .and_then(|t| t.get(&key))
            .and_then(toml::Value::as_bool)
        {
            values.insert(key, Data::Bool(value));
        }
    }
    Some(Data::Map(values))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_declared_flags_in_the_selected_profile_are_shared() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders {
            builtin: dir.path().into(),
            host: Some(moonframe_core::AppLayer {
                path: dir.path().into(),
                keep: Vec::new(),
            }),
            user: Some(dir.path().into()),
            profile: Some("test".into()),
            bundled: None,
        };
        std::fs::write(
            dir.path().join("moonframe.toml"),
            "[app]\nname = 'test'\nconfig = ['counts']",
        )
        .unwrap();
        let own = folders.own().unwrap();
        std::fs::create_dir_all(&own).unwrap();
        let path = own.join("settings.toml");
        std::fs::write(&path, "zoom = 2\n[config]\nother = true").unwrap();
        assert_eq!(read(&folders), Some(Data::Map(Default::default())));
        let change = |key: &str, value: &str| set(&folders, &[key.into(), value.into()]);
        for enabled in [true, false] {
            change("counts", &enabled.to_string()).unwrap();
            assert_eq!(
                read(&folders),
                Some(Data::map([("counts", enabled.into())]))
            );
        }
        assert!(change("zoom", "true").is_err());
        assert!(change("counts", "maybe").is_err());
        assert_eq!(super::super::number(&path, "zoom"), Some(2.0));
        assert!(!dir.path().join("settings.toml").exists());
    }
}
