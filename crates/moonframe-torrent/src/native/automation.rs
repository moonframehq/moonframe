//! The native engine's automation preferences, under qBittorrent's names:
//! the alternative speed schedule (`scheduler_enabled`, `schedule_from_*`,
//! `schedule_to_*`, `scheduler_days`) and the program run when a torrent
//! is added or completes (`autorun_*`). The schedule runs here, switching
//! the alternative limits at the window's edges; the program is run by
//! the provider (`desktop/autorun.rs`), which reads it from
//! `app/preferences`.

use {
    super::Native,
    crate::{profiles, qbit::Failure, storage::invalid},
    chrono::{Datelike, Local, Timelike},
    serde_json::{Map, Value, json},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

/// How often the schedule is looked at.
const EVERY: Duration = Duration::from_secs(20);

/// Each preference and its value when never set.
fn defaults() -> Map<String, Value> {
    json!({
        "autorun_enabled": false,
        "autorun_on_torrent_added_enabled": false,
        "autorun_on_torrent_added_program": "",
        "autorun_program": "",
        "schedule_from_hour": 8,
        "schedule_from_min": 0,
        "schedule_to_hour": 20,
        "schedule_to_min": 0,
        "scheduler_days": 0,
        "scheduler_enabled": false,
    })
    .as_object()
    .cloned()
    .unwrap_or_default()
}

pub(crate) struct Automation {
    file: PathBuf,
    values: Map<String, Value>,
    /// Whether the last look found the time inside the window.
    inside: Option<bool>,
    looked: Option<Instant>,
}

impl Automation {
    pub(crate) fn open(file: PathBuf) -> Self {
        let mut values = defaults();
        if let Ok(Value::Object(saved)) = profiles::load(&file, json!({})) {
            for (key, value) in saved {
                if values.contains_key(&key) {
                    values.insert(key, value);
                }
            }
        }
        Self {
            file,
            values,
            inside: None,
            looked: None,
        }
    }

    pub(crate) fn preferences(&self) -> &Map<String, Value> {
        &self.values
    }

    /// Takes the keys of `preferences` it knows, checked, and saves them.
    /// Returns whether any was there.
    pub(crate) fn configure(&mut self, preferences: &Value) -> Result<bool, Failure> {
        let mut next = self.values.clone();
        let mut touched = false;
        for (key, default) in defaults() {
            let Some(value) = preferences.get(&key) else {
                continue;
            };
            touched = true;
            let value = match (&default, value) {
                (Value::Bool(_), Value::Bool(_)) => value.clone(),
                (Value::String(_), Value::String(text))
                    if text.len() <= 4096 && !text.contains(['\n', '\r', '\0']) =>
                {
                    value.clone()
                },
                (Value::Number(_), _) => {
                    let most = match key.as_str() {
                        "scheduler_days" => 9,
                        k if k.ends_with("_hour") => 23,
                        _ => 59,
                    };
                    match value.as_u64().filter(|n| *n <= most) {
                        Some(n) => json!(n),
                        None => return Err(invalid(&format!("{key} must be 0 to {most}"))),
                    }
                },
                _ => return Err(invalid(&format!("{key} has the wrong type"))),
            };
            next.insert(key, value);
        }
        if touched {
            profiles::save(&self.file, &Value::Object(next.clone())).map_err(|e| invalid(&e))?;
            // A new window (or the schedule turned on) applies at once; a
            // program saved, or the same window again, leaves a switch by
            // hand alone until the next edge.
            let moved = defaults()
                .keys()
                .filter(|key| key.starts_with("schedule"))
                .any(|key| next.get(key) != self.values.get(key));
            self.values = next;
            if moved {
                self.inside = None;
                self.looked = None;
            }
        }
        Ok(touched)
    }

    fn number(&self, key: &str) -> u32 {
        self.values
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0)
    }

    /// Whether the alternative limits should now switch, and to what: only
    /// at the window's edges (and when the schedule is first turned on),
    /// so a switch by hand holds until the next edge.
    fn due(&mut self) -> Option<bool> {
        if self.values.get("scheduler_enabled") != Some(&Value::Bool(true)) {
            self.inside = None;
            return None;
        }
        if self.looked.is_some_and(|at| at.elapsed() < EVERY) {
            return None;
        }
        self.looked = Some(Instant::now());
        let now = Local::now();
        let inside = inside(
            self.number("schedule_from_hour") * 60 + self.number("schedule_from_min"),
            self.number("schedule_to_hour") * 60 + self.number("schedule_to_min"),
            self.number("scheduler_days"),
            now.weekday().num_days_from_monday(),
            now.hour() * 60 + now.minute(),
        );
        (self.inside.replace(inside) != Some(inside)).then_some(inside)
    }
}

/// Whether `minute` (of the day) on `weekday` (0 Monday) falls in the
/// window from `from` to `to` on qBittorrent's `days`: 0 every day, 1
/// weekdays, 2 weekends, 3 to 9 Monday to Sunday. A window whose end comes
/// before its start runs past midnight.
pub(crate) fn inside(from: u32, to: u32, days: u32, weekday: u32, minute: u32) -> bool {
    let day = match days {
        0 => true,
        1 => weekday < 5,
        2 => weekday >= 5,
        n => n - 3 == weekday,
    };
    let time = match from.cmp(&to) {
        std::cmp::Ordering::Less => (from..to).contains(&minute),
        std::cmp::Ordering::Greater => minute >= from || minute < to,
        std::cmp::Ordering::Equal => false,
    };
    day && time
}

impl Native {
    /// Switch the alternative limits as the schedule says.
    pub(super) fn run_schedule(&mut self) {
        if let Some(alt) = self.automation.due()
            && self.store.alt_speeds != alt
        {
            self.store.alt_speeds = alt;
            self.apply();
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{Automation, inside},
        serde_json::json,
    };

    #[test]
    fn the_window_follows_qbittorrent_days_and_runs_past_midnight() {
        let (eight, twenty) = (8 * 60, 20 * 60);
        assert!(inside(eight, twenty, 0, 6, 12 * 60));
        assert!(!inside(eight, twenty, 0, 6, twenty));
        assert!(inside(eight, twenty, 1, 4, 9 * 60));
        assert!(!inside(eight, twenty, 1, 5, 9 * 60));
        assert!(inside(eight, twenty, 2, 6, 9 * 60));
        assert!(inside(eight, twenty, 3, 0, 9 * 60));
        assert!(!inside(eight, twenty, 3, 1, 9 * 60));
        assert!(inside(eight, twenty, 9, 6, 9 * 60));
        // 22:00 to 06:00.
        assert!(inside(22 * 60, 6 * 60, 0, 2, 23 * 60));
        assert!(inside(22 * 60, 6 * 60, 0, 2, 60));
        assert!(!inside(22 * 60, 6 * 60, 0, 2, 12 * 60));
        assert!(!inside(eight, eight, 0, 0, eight));
    }

    #[test]
    fn preferences_are_checked_saved_and_read_back() {
        let file =
            std::env::temp_dir().join(format!("riptide-native-auto-{}.json", std::process::id()));
        let mut prefs = Automation::open(file.clone());
        assert!(!prefs.configure(&json!({"listen_port": 1})).unwrap());
        assert!(prefs.configure(&json!({"schedule_from_hour": 24})).is_err());
        assert!(
            prefs
                .configure(&json!({"scheduler_enabled": "yes"}))
                .is_err()
        );
        assert!(
            prefs
                .configure(&json!({"autorun_program": "a\nb"}))
                .is_err()
        );
        assert!(
            prefs
                .configure(&json!({"scheduler_enabled": true, "schedule_to_min": 30, "autorun_program": "/bin/echo %N"}))
                .unwrap()
        );
        let again = Automation::open(file.clone());
        assert_eq!(again.preferences()["schedule_to_min"], 30);
        assert_eq!(again.preferences()["autorun_program"], "/bin/echo %N");
        assert_eq!(again.preferences()["scheduler_enabled"], true);
        std::fs::remove_file(file).unwrap();
    }
}
