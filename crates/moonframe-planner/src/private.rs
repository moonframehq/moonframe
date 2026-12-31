//! Opt-in private delivery for hosts with other, untrusted mods. The host
//! supplies the sender's instance key and window. Never take either from
//! message contents or treat a nested mount as the named instance.

use {
    chrono::{DateTime, Local, NaiveTime},
    moonframe_core::Data,
    moonframe_providers::{Handle, Origin, from_json, to_json},
    serde_json::Value,
    std::{
        collections::BTreeSet,
        time::{Duration, Instant},
    },
};

#[derive(Default)]
pub(super) struct Private {
    readers: BTreeSet<String>,
    writers: BTreeSet<String>,
    watching: BTreeSet<(Origin, String)>,
    pub(super) unsaved: bool,
    refresh: Option<Instant>,
    today: Option<String>,
}

impl Private {
    pub(super) fn configured(host: &Handle) -> Option<Self> {
        let settings = to_json(host.settings());
        if settings.get("readers").is_none() && settings.get("writers").is_none() {
            return None;
        }
        // A missing or malformed list gives nobody that right.
        let names = |key: &str| {
            settings[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        Some(Self {
            readers: names("readers"),
            writers: names("writers"),
            ..Self::default()
        })
    }

    pub(super) fn watch(&mut self, origin: Origin, from: &str) -> bool {
        if !self.readers.contains(from) {
            return false;
        }
        self.watching.insert((origin, from.to_owned()));
        true
    }

    pub(super) fn unwatch(&mut self, origin: Origin, from: &str) {
        let reader = from
            .strip_suffix("/planner-presence#screen")
            .unwrap_or(from);
        self.watching
            .retain(|(window, name)| *window != origin || (!from.is_empty() && name != reader));
        if self.idle() {
            self.refresh = None;
        }
    }

    pub(super) fn may_write(&self, from: &str) -> bool {
        self.writers.contains(from)
    }

    pub(super) fn idle(&self) -> bool {
        self.watching.is_empty()
    }

    // Simple has no live clock. The next change is an item's due time
    // today or midnight (new agenda, habit streaks and check-in history).
    pub(super) fn next_tick(&self) -> Option<Duration> {
        self.refresh
            .map(|at| at.saturating_duration_since(Instant::now()))
    }

    pub(super) fn snapshot(&mut self, planner: &mut super::Planner, now: DateTime<Local>) -> Value {
        let today = now.date_naive().to_string();
        if self.today == planner.selected && self.today.as_ref().is_some_and(|day| *day != today) {
            planner.selected = None;
        }
        self.today = Some(today.clone());
        let mut value = planner.published(now.naive_local());
        let midnight = now
            .date_naive()
            .succ_opt()
            .and_then(|date| date.and_hms_opt(0, 0, 0));
        let due = planner
            .items()
            .filter(|item| {
                item.get("date").and_then(Value::as_str) == Some(&today)
                    && item.get("kind").and_then(Value::as_str) != Some("note")
                    && !super::messages::is_done_today(item, &today)
            })
            .filter_map(|item| {
                let time = NaiveTime::parse_from_str(item.get("time")?.as_str()?, "%H:%M").ok()?;
                Some(now.date_naive().and_time(time))
            });
        let until = due
            .chain(midnight)
            .filter_map(|time| time.and_local_timezone(Local).earliest())
            .filter(|time| *time > now)
            .min()
            .and_then(|time| (time - now).to_std().ok())
            .unwrap_or(Duration::from_secs(3600));
        self.refresh = Some(Instant::now() + until);

        // Daybook also sends a minute hand and an unbounded habit history.
        // The activity shows only the last week, with streaks computed above.
        if let Some(map) = value.as_object_mut() {
            map.remove("now_hour");
            map.remove("greeting");
        }
        let first = crate::dates::day(now.date_naive(), None, -6);
        for item in value["items"].as_array_mut().into_iter().flatten() {
            if let Some(dates) = item["done_dates"].as_array_mut() {
                dates.retain(|d| {
                    d.as_str()
                        .is_some_and(|day| day >= first.as_str() && day <= today.as_str())
                });
            }
        }
        value
    }

    pub(super) fn send(&self, host: &Handle, value: &Value) {
        let message = match from_json(value) {
            Ok(data) => Data::map([("planner", data), ("unsaved", self.unsaved.into())]),
            Err(error) => Data::map([("problem", Data::String(error.to_string()))]),
        };
        for (origin, reader) in &self.watching {
            host.send_to_origin(*origin, reader, message.clone());
        }
    }
}
