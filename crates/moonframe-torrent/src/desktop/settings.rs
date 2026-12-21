//! What the desktop side keeps between launches, in `desktop.json` beside
//! `servers.json`: which notifications post, when the computer stays
//! awake, whether the Dock shows progress, Quiet mode's cap and how long it
//! lasts, the watch folders and the command lines confirmed to run. What
//! Quiet mode replaced is each server's own (`quiet.rs`).

use {
    crate::{
        profiles,
        qbit::Failure,
        storage::{self, invalid},
    },
    serde_json::{Value, json},
    std::path::Path,
};

/// The notification kinds, each of which can be turned off.
pub(crate) const KINDS: &[&str] = &["completed", "guard", "rule", "tracker"];
/// When the computer stays awake.
const AWAKE: &[&str] = &["off", "downloading", "seeding"];
/// The most watch folders.
const FOLDERS: usize = 16;

pub(crate) fn defaults() -> Value {
    json!({
        "notify": { "completed": true, "guard": true, "rule": true, "tracker": true },
        "awake": "off",
        "dock": true,
        "quiet": { "cap": 50, "minutes": 60 },
        "watch": [],
        "confirmed": [],
    })
}

/// Read the file, keeping each default the file lacks.
pub(crate) fn load(file: &Path) -> Result<Value, String> {
    let saved = profiles::load(file, json!({}))?;
    let mut out = defaults();
    for key in ["notify", "quiet"] {
        if let Some(fields) = saved.get(key).and_then(Value::as_object) {
            for (k, v) in fields {
                // Only the keys this version knows.
                if out[key].get(k).is_some() {
                    out[key][k] = v.clone();
                }
            }
        }
    }
    for key in ["awake", "dock", "watch", "confirmed"] {
        if let Some(value) = saved.get(key) {
            out[key] = value.clone();
        }
    }
    Ok(out)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("").trim()
}

/// Apply `change` (`{ notify = { kind = bool }, awake, dock, quiet_cap,
/// quiet_minutes }`) to `settings`, checked.
pub(crate) fn change(settings: &mut Value, change: &Value) -> Result<(), Failure> {
    let mut next = settings.clone();
    if let Some(kinds) = change.get("notify").and_then(Value::as_object) {
        for (kind, on) in kinds {
            if !KINDS.contains(&kind.as_str()) || !on.is_boolean() {
                return Err(invalid("Unknown notification"));
            }
            next["notify"][kind] = on.clone();
        }
    }
    if let Some(awake) = change.get("awake") {
        if !awake.as_str().is_some_and(|a| AWAKE.contains(&a)) {
            return Err(invalid("Keep awake: off, downloading or seeding"));
        }
        next["awake"] = awake.clone();
    }
    if let Some(dock) = change.get("dock") {
        next["dock"] = json!(dock == true);
    }
    for (key, field, most) in [
        ("quiet_cap", "cap", 1_000_000),
        ("quiet_minutes", "minutes", 24 * 60),
    ] {
        if let Some(value) = change.get(key) {
            let n = whole(value)
                .filter(|n| *n <= most && (field == "minutes" || *n > 0))
                .ok_or_else(|| {
                    invalid("Quiet mode: a cap of at least 1 KiB/s, minutes up to a day")
                })?;
            next["quiet"][field] = json!(n);
        }
    }
    *settings = next;
    Ok(())
}

/// A number typed or sent: `"40"`, 40 or 40.0.
pub(crate) fn whole(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => text.trim().parse().ok(),
        other => crate::gate::whole(other).map(u64::from),
    }
}

/// Add or replace a watch folder (`{ path, save_path, category, start }`),
/// or remove one (`{ remove = path }`).
pub(crate) fn watch(settings: &mut Value, request: &Value) -> Result<&'static str, Failure> {
    let list = settings["watch"].as_array().cloned().unwrap_or_default();
    if let Some(path) = request.get("remove").and_then(Value::as_str) {
        let kept: Vec<Value> = list.into_iter().filter(|f| f["path"] != path).collect();
        settings["watch"] = json!(kept);
        return Ok("Watch folder removed");
    }
    let path = text(request, "path");
    let save_path = text(request, "save_path");
    let category = text(request, "category");
    storage::folder(path)?;
    if !Path::new(path).is_dir() {
        return Err(invalid(
            "The watch folder must be a folder on this computer",
        ));
    }
    if !save_path.is_empty() {
        storage::server_folder(save_path)?;
    }
    if category.len() > 256 || category.contains(['\n', '\r', '\0']) {
        return Err(invalid("Check the category"));
    }
    let folder = json!({
        "path": path,
        "save_path": save_path,
        "category": category,
        "start": request["start"] != false,
    });
    let mut list: Vec<Value> = list.into_iter().filter(|f| f["path"] != path).collect();
    if list.len() >= FOLDERS {
        return Err(invalid("Remove a watch folder first (16 at most)"));
    }
    list.push(folder);
    settings["watch"] = json!(list);
    Ok("Watch folder saved")
}

/// The program a command line runs: its first word.
pub(crate) fn program(line: &str) -> Option<String> {
    super::autorun::split(line)
        .ok()
        .and_then(|words| words.into_iter().next())
}

/// Whether the command line `line` was confirmed, arguments and all: they
/// decide what runs as much as the program does.
pub(crate) fn confirmed(settings: &Value, line: &str) -> bool {
    let line = line.trim();
    !line.is_empty()
        && settings["confirmed"]
            .as_array()
            .is_some_and(|list| list.iter().any(|p| p.as_str() == Some(line)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{change, confirmed, defaults, load, watch},
        serde_json::json,
    };

    #[test]
    fn changes_are_checked_and_saved_settings_keep_new_defaults() {
        let mut s = defaults();
        change(
            &mut s,
            &json!({"notify":{"guard":false},"awake":"seeding","quiet_cap":"20"}),
        )
        .unwrap();
        assert_eq!(s["notify"]["guard"], false);
        assert_eq!(s["notify"]["completed"], true);
        assert_eq!(s["awake"], "seeding");
        assert_eq!(s["quiet"]["cap"], 20);
        for bad in [
            json!({"notify":{"mail":true}}),
            json!({"awake":"always"}),
            json!({"quiet_cap":0}),
            json!({"quiet_minutes":5000}),
        ] {
            assert!(change(&mut s, &bad).is_err(), "{bad}");
        }
        let file =
            std::env::temp_dir().join(format!("riptide-desktop-{}.json", std::process::id()));
        std::fs::write(&file, r#"{"notify":{"rule":false},"awake":"downloading"}"#).unwrap();
        let read = load(&file).unwrap();
        assert_eq!(read["notify"]["rule"], false);
        assert_eq!(read["notify"]["tracker"], true);
        assert_eq!(read["quiet"]["cap"], 50);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn watch_folders_must_be_absolute_folders_and_replace_by_path() {
        let mut s = defaults();
        let dir = std::env::temp_dir();
        let path = dir.display().to_string();
        assert!(watch(&mut s, &json!({"path":"relative"})).is_err());
        assert!(watch(&mut s, &json!({"path":"/no/such/riptide/folder"})).is_err());
        watch(&mut s, &json!({"path":path,"category":"tv","start":false})).unwrap();
        watch(&mut s, &json!({"path":path,"category":"movies"})).unwrap();
        assert_eq!(s["watch"].as_array().unwrap().len(), 1);
        assert_eq!(s["watch"][0]["category"], "movies");
        assert_eq!(s["watch"][0]["start"], true);
        watch(&mut s, &json!({"remove":path})).unwrap();
        assert_eq!(s["watch"], json!([]));
    }

    #[test]
    fn only_a_confirmed_program_runs() {
        let mut s = defaults();
        s["confirmed"] = json!(["'/usr/local/bin/notify me' %N"]);
        assert!(confirmed(&s, " '/usr/local/bin/notify me' %N "));
        assert!(!confirmed(&s, "'/usr/local/bin/notify me' %N; evil"));
        assert!(!confirmed(&s, "'/usr/local/bin/notify me'"));
        assert!(!confirmed(&s, ""));
    }
}
