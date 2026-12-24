//! `desktop.json`: which screens exist and which apps the desktop can start.

use {
    serde_json::Value,
    std::{fs, path::Path},
};

const MAX: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub command: Vec<String>,
    /// The Wayland app id its windows use. Defaults to `id`.
    pub app_id: String,
    pub screen: usize,
    pub size: (i32, i32),
    pub at: Option<(i32, i32)>,
    /// Start with the desktop.
    pub start: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub look: String,
    pub screens: Vec<String>,
    pub apps: Vec<App>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key)?.as_str()?;
    (!text.is_empty() && text.len() <= 256).then(|| text.to_owned())
}

fn pair(value: &Value, key: &str) -> Option<(i32, i32)> {
    let [x, y] = value.get(key)?.as_array()?.as_slice() else {
        return None;
    };
    let read = |n: &Value| {
        i32::try_from(n.as_i64()?)
            .ok()
            .filter(|n| n.abs() <= 16_384)
    };
    Some((read(x)?, read(y)?))
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let fail = |err: &dyn std::fmt::Display| format!("{}: {err}", path.display());
        let source = fs::read_to_string(path).map_err(|err| fail(&err))?;
        Self::parse(&source).map_err(|err| fail(&err))
    }

    fn parse(source: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(source).map_err(|err| err.to_string())?;
        let list = |key: &str| {
            root.get(key)
                .and_then(Value::as_array)
                .filter(|l| l.len() <= MAX)
                .ok_or(format!("{key} needs a list of at most {MAX}"))
        };
        let screens: Vec<String> = list("screens")?
            .iter()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .collect();
        if screens.is_empty() {
            return Err("screens needs a name".into());
        }
        let mut apps: Vec<App> = Vec::new();
        for value in list("apps")? {
            let id = text(value, "id").ok_or("an app needs an id")?;
            if apps.iter().any(|a| a.id == id) {
                return Err(format!("{id} is listed twice"));
            }
            let command: Vec<String> = value
                .get("command")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect();
            if command.is_empty() {
                return Err(format!("{id} needs a command"));
            }
            let screen = match text(value, "screen") {
                Some(name) => screens
                    .iter()
                    .position(|s| *s == name)
                    .ok_or(format!("{id}: there is no screen {name:?}"))?,
                None => 0,
            };
            let (w, h) = pair(value, "size").unwrap_or((480, 320));
            apps.push(App {
                title: text(value, "title").unwrap_or_else(|| id.clone()),
                icon: text(value, "icon").unwrap_or_default(),
                app_id: text(value, "app_id").unwrap_or_else(|| id.clone()),
                command,
                screen,
                size: (w.max(1), h.max(1)),
                at: pair(value, "at"),
                start: value.get("start").and_then(Value::as_bool) == Some(true),
                id,
            });
        }
        Ok(Self {
            look: text(&root, "look").ok_or("look needs a name")?,
            screens,
            apps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_get_sensible_defaults() -> Result<(), String> {
        let config = Config::parse(
            r#"{"look": "low-tide", "screens": ["Desk", "Studio"], "apps": [
                {"id": "foot", "command": ["foot"]},
                {"id": "tape", "command": ["t"], "screen": "Studio", "at": [40, 50], "size": [0, 9]}
            ]}"#,
        )?;
        let [foot, tape] = config.apps.as_slice() else {
            return Err("expected two apps".into());
        };
        assert_eq!(
            (foot.title.as_str(), foot.app_id.as_str()),
            ("foot", "foot")
        );
        assert_eq!(
            (tape.screen, tape.at, tape.size),
            (1, Some((40, 50)), (1, 9))
        );
        Ok(())
    }

    #[test]
    fn mistakes_are_named() {
        for (source, expected) in [
            (r#"{"look": "x", "screens": [], "apps": []}"#, "screens"),
            (r#"{"screens": ["a"], "apps": []}"#, "look"),
            (
                r#"{"look": "x", "screens": ["a"], "apps": [{"id": "b"}]}"#,
                "command",
            ),
            (
                r#"{"look": "x", "screens": ["a"], "apps": [{"id": "b", "command": ["b"], "screen": "c"}]}"#,
                "no screen",
            ),
            (
                r#"{"look": "x", "screens": ["a"], "apps": [{"id": "b", "command": ["b"]}, {"id": "b", "command": ["b"]}]}"#,
                "twice",
            ),
        ] {
            let err = Config::parse(source).err().unwrap_or_default();
            assert!(err.contains(expected), "{err}");
        }
    }
}
