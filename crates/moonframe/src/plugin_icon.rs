//! `moonframe mod icon DIR`: the icon the Plugins window draws for a plugin
//! nobody installed yet, as its entry in the reviewed list carries it: the
//! one the plugin brings, else its view in miniature.

use {
    crate::{
        packages::{self, plugins},
        paths::Folders,
    },
    moonframe_core::{Data, Miniature},
    serde::Serialize,
    serde_json::Value,
    std::{fs, path::Path, process::ExitCode},
};

const USAGE: &str = "\
Usage: moonframe mod icon DIR [--data FILE]

Prints the icon of the plugin in DIR, for its entry in the reviewed list:
its icon.svg or icon.png, else its view in miniature. FILE is JSON, what the
view reads as `app` by key, so it draws with something in it.";

/// Runs `words`, those after `mod icon`.
pub(crate) fn run(folders: &Folders, words: &[String]) -> ExitCode {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let icon = match words.as_slice() {
        [dir] => icon(folders, dir, None),
        [dir, "--data", file] | ["--data", file, dir] => icon(folders, dir, Some(Path::new(file))),
        _ => Err(USAGE.to_owned()),
    };
    match icon {
        Ok(icon) => {
            println!("{icon}");
            ExitCode::SUCCESS
        },
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        },
    }
}

/// One of the list's two fields, as it is written there.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Printed {
    Icon(String),
    Miniature(Miniature),
}

pub(crate) fn icon(folders: &Folders, dir: &str, data: Option<&Path>) -> Result<String, String> {
    // Linked in a folder of its own, so nothing of the user's is read or
    // changed. It is drawn, sandboxed as any mod; its providers never run.
    let own = tempfile::tempdir().map_err(|error| error.to_string())?;
    packages::link(own.path(), dir, &|_| Ok(()))?;
    let plugin = plugins::installed(own.path())?
        .pop()
        .ok_or("it is a whole app, not a plugin")?;
    if let Some(problem) = plugin.problem {
        return Err(problem);
    }
    if let Some(icon) = plugin.icon {
        return written(&Printed::Icon(icon.written()));
    }
    let mut workspace = crate::capabilities::open(folders.roots_with(own.path()), false, None);
    for (key, value) in data.map(read).transpose()?.unwrap_or_default() {
        workspace.set_host(&key, value);
    }
    let miniature = (plugin.mods.iter()).find_map(|name| Miniature::of(&workspace, name));
    let failed = |name: &String| {
        let error = workspace.slot(name)?.error()?;
        Some(format!(
            "{name} does not draw here; its view may need data, from --data: {error}"
        ))
    };
    match miniature {
        Some(miniature) => written(&Printed::Miniature(miniature)),
        None => Err(plugin.mods.iter().find_map(failed).unwrap_or_else(|| {
            "it draws nothing here: add an icon.svg or icon.png, or give its view data with --data"
                .to_owned()
        })),
    }
}

fn written(icon: &Printed) -> Result<String, String> {
    serde_json::to_string(icon).map_err(|error| error.to_string())
}

fn read(file: &Path) -> Result<Vec<(String, Data)>, String> {
    let problem = |error: String| format!("{}: {error}", file.display());
    let text = fs::read_to_string(file).map_err(|error| problem(error.to_string()))?;
    let fields: serde_json::Map<String, Value> =
        serde_json::from_str(&text).map_err(|error| problem(error.to_string()))?;
    fields
        .iter()
        .map(|(key, value)| {
            let value = moonframe_providers::from_json(value);
            Ok((
                key.clone(),
                value.map_err(|error| problem(error.to_string()))?,
            ))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_s_own_icon_goes_over_its_view() {
        let app = tempfile::tempdir().unwrap();
        fs::write(
            app.path().join("main.luau"),
            r#"return mod { view = function() return ui.region "right" end }"#,
        )
        .unwrap();
        let plugin = tempfile::tempdir().unwrap();
        let source = r#"return mod { region = "right", view = function(_, app)
            return if app.clock then ui.row { ui.icon "clock", ui.text(app.clock.now) } else ui.row {}
        end }"#;
        let dir = plugin.path().join("mods/clock");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.luau"), source).unwrap();
        let folders = Folders {
            builtin: app.path().to_owned(),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        let path = plugin.path().to_str().unwrap();
        assert!(icon(&folders, path, None).unwrap_err().contains("--data"));
        let data = app.path().join("data.json");
        fs::write(&data, r#"{ "clock": { "now": "14:22" } }"#).unwrap();
        let drawn: Value =
            serde_json::from_str(&icon(&folders, path, Some(&data)).unwrap()).unwrap();
        let pieces = drawn["miniature"]["mark"].as_array().unwrap();
        assert_eq!(pieces[0]["icon"]["name"], "clock");
        assert_eq!(pieces[1]["word"]["text"], "14:22");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"/>"#;
        fs::write(plugin.path().join("icon.svg"), svg).unwrap();
        let printed: Value = serde_json::from_str(&icon(&folders, path, None).unwrap()).unwrap();
        assert_eq!(printed["icon"], svg);
    }

    #[test]
    fn a_plugin_is_drawn_in_the_profile_s_app_without_the_user_s_own() {
        let write = |root: &Path, file: &str, text: &str| {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let shell = r#"return mod { view = function() return ui.region "right" end }"#;
        let dir = tempfile::tempdir().unwrap();
        let [builtin, app, parts, plugin, mine, user] =
            ["builtin", "app", "app/parts", "plugin", "mine", "user"]
                .map(|name| dir.path().join(name));
        write(&builtin, "main.luau", shell);
        write(&app, "main.luau", shell);
        let manifest = "[app]\nname = \"studio\"\nrequires = [\"./parts\"]\n";
        write(&app, "moonframe.toml", manifest);
        let component = |icon: &str| {
            format!(r#"return component {{ build = function() return ui.icon "{icon}" end }}"#)
        };
        write(&parts, "components/mark.luau", &component("clock"));
        // The user's own plugin has another of the same name.
        write(&mine, "components/mark.luau", &component("plug"));
        write(
            &plugin,
            "mods/marked/main.luau",
            r#"return mod { region = "right", view = function() return use "mark" {} end }"#,
        );
        let own = crate::paths::profile(&user, "studio");
        for package in [&app, &parts, &mine] {
            packages::link(&own, package.to_str().unwrap(), &|_| Ok(())).unwrap();
        }
        let folders = Folders {
            builtin,
            host: None,
            user: Some(user),
            profile: Some("studio".to_owned()),
            bundled: None,
        };
        let drawn = icon(&folders, plugin.to_str().unwrap(), None).unwrap();
        let drawn: Value = serde_json::from_str(&drawn).unwrap();
        assert_eq!(drawn["miniature"]["mark"][0]["icon"]["name"], "clock");
    }
}
