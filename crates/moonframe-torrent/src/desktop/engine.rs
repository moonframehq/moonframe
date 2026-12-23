//! The engine's own automation preferences, under qBittorrent's names, read
//! and written through `app/preferences` whichever engine runs: the
//! alternative speeds and their schedule, and the program run when a
//! torrent is added or completes. Only these keys go through.

use {
    super::settings,
    crate::{
        Provider,
        qbit::{Client, Failure},
        storage::invalid,
    },
    serde_json::{Map, Value, json},
};

const FLAGS: &[&str] = &[
    "autorun_enabled",
    "autorun_on_torrent_added_enabled",
    "scheduler_enabled",
];
/// Each number and the most it may be.
const NUMBERS: &[(&str, u64)] = &[
    ("schedule_from_hour", 23),
    ("schedule_from_min", 59),
    ("schedule_to_hour", 23),
    ("schedule_to_min", 59),
    ("scheduler_days", 9),
];
/// In KiB/s here, bytes a second to the engine.
const LIMITS: &[&str] = &["alt_dl_limit", "alt_up_limit"];
const PROGRAMS: &[&str] = &["autorun_on_torrent_added_program", "autorun_program"];

/// What the page shows of `prefs`.
pub(crate) fn read(client: &mut Client) -> Result<Value, Failure> {
    let prefs = client.get_json("app/preferences")?;
    let mut out = Map::new();
    for key in FLAGS {
        out.insert((*key).to_owned(), json!(prefs[*key] == true));
    }
    for (key, _) in NUMBERS {
        out.insert((*key).to_owned(), json!(prefs[*key].as_u64().unwrap_or(0)));
    }
    for key in LIMITS {
        out.insert(
            (*key).to_owned(),
            json!(prefs[*key].as_i64().unwrap_or(0).max(0) / 1024),
        );
    }
    for key in PROGRAMS {
        out.insert((*key).to_owned(), json!(prefs[*key].as_str().unwrap_or("")));
    }
    Ok(Value::Object(out))
}

/// The preferences to send for `input`, checked. Returns them and the
/// command lines among them not yet confirmed, arguments and all.
pub(crate) fn changes(input: &Value, desktop: &Value) -> Result<(Value, Vec<String>), Failure> {
    let mut out = Map::new();
    for key in FLAGS {
        if let Some(flag) = input.get(*key) {
            out.insert((*key).to_owned(), json!(flag == true));
        }
    }
    for (key, most) in NUMBERS {
        if let Some(value) = input.get(*key) {
            let n = settings::whole(value)
                .filter(|n| n <= most)
                .ok_or_else(|| invalid(&format!("Choose a time and days ({key})")))?;
            out.insert((*key).to_owned(), json!(n));
        }
    }
    for key in LIMITS {
        if let Some(value) = input.get(*key) {
            let bytes = settings::whole(value)
                .and_then(|n| i32::try_from(n).ok())
                .and_then(|n| n.checked_mul(1024))
                .ok_or_else(|| invalid("Use whole KiB/s, or 0 for unlimited"))?;
            out.insert((*key).to_owned(), json!(bytes));
        }
    }
    let mut unconfirmed = Vec::new();
    for key in PROGRAMS {
        if let Some(line) = input.get(*key) {
            let line = line.as_str().unwrap_or("").trim();
            if line.len() > 4096 || line.contains(['\n', '\r', '\0']) {
                return Err(invalid("Enter the program on one line"));
            }
            if !line.is_empty() {
                let program =
                    settings::program(line).ok_or_else(|| invalid("Check the program's quotes"))?;
                if !std::path::Path::new(&program).is_absolute() {
                    return Err(invalid("Give the program's full path"));
                }
                if !settings::confirmed(desktop, line) {
                    unconfirmed.push(line.to_owned());
                }
            }
            out.insert((*key).to_owned(), json!(line));
        }
    }
    Ok((Value::Object(out), unconfirmed))
}

impl Provider {
    /// `engine_automation = { ...preferences, confirm }`: a program not run
    /// before needs `confirm = true`, the dialog's answer.
    pub(crate) fn engine_automation(&mut self, input: &Value) -> Result<String, Failure> {
        let (changes, unconfirmed) = changes(input, &self.desktop.shared().settings)?;
        if !unconfirmed.is_empty() {
            if input["confirm"] != true {
                return Err(invalid("Confirm the program first"));
            }
            let mut shared = self.desktop.shared();
            let list = shared.settings["confirmed"]
                .as_array_mut()
                .ok_or_else(|| invalid("Settings unreadable"))?;
            for line in unconfirmed {
                list.retain(|known| known != &json!(line));
                list.push(json!(line));
            }
            // The latest few: an old line confirmed long ago asks again.
            let excess = list.len().saturating_sub(32);
            list.drain(..excess);
            shared.save()?;
        }
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        client.post_form("app/setPreferences", &[("json", &changes.to_string())])?;
        self.desktop.engine = read(client)?;
        Ok("Automation saved".to_owned())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {super::changes, crate::desktop::settings::defaults, serde_json::json};

    /// A program by its full path, which on Windows starts with a drive.
    const HOOK: &str = if cfg!(windows) {
        "C:/opt/hook"
    } else {
        "/opt/hook"
    };

    #[test]
    fn only_known_keys_go_and_new_programs_need_confirming() {
        let mut desktop = defaults();
        let line = format!("{HOOK} \"%N\"");
        let input = json!({
            "scheduler_enabled": true, "schedule_from_hour": "7", "alt_up_limit": "100",
            "autorun_program": line, "listen_port": 1, "confirm": true,
        });
        let (out, unconfirmed) = changes(&input, &desktop).unwrap();
        assert_eq!(
            out,
            json!({
                "scheduler_enabled": true, "schedule_from_hour": 7, "alt_up_limit": 102_400,
                "autorun_program": line,
            })
        );
        assert_eq!(unconfirmed, [line.as_str()]);
        // A confirmed program with other arguments asks again.
        desktop["confirmed"] = json!([HOOK]);
        assert_eq!(changes(&input, &desktop).unwrap().1.len(), 1);
        desktop["confirmed"] = json!([line]);
        assert!(changes(&input, &desktop).unwrap().1.is_empty());
        for bad in [
            json!({"schedule_to_min": 60}),
            json!({"scheduler_days": 10}),
            json!({"autorun_program": "hook %N"}),
            json!({"autorun_program": format!("'{HOOK}")}),
            json!({"alt_dl_limit": "-1"}),
        ] {
            assert!(changes(&bad, &desktop).is_err(), "{bad}");
        }
        assert_eq!(
            changes(&json!({"autorun_program": ""}), &desktop)
                .unwrap()
                .1
                .len(),
            0
        );
    }
}
