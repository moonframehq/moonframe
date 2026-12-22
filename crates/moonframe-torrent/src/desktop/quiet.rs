//! Quiet mode: upload capped to a set value so calls and games keep the
//! network. The normal and alternative upload limits it takes the place of
//! are saved first, in a file of the server's own (`quiet-<id>.json`, so a
//! crash still restores them and no other server reads them), and put back
//! when switched off or once its time is up, by the server's session even
//! while another server is selected.

use {
    crate::{
        Provider, now, profiles,
        qbit::{Client, Failure},
        storage::invalid,
    },
    serde_json::{Value, json},
    std::path::{Path, PathBuf},
};

/// One server's Quiet mode: what it replaced, and when it ends.
#[derive(Default)]
pub(crate) struct Record {
    pub(crate) url: String,
    file: Option<PathBuf>,
    /// `{ up_limit, alt_up_limit, until }` while on, else null.
    saved: Value,
}

impl Record {
    /// The record for the server at `url`, kept beside `settings`.
    pub(crate) fn open(settings: &Path, url: &str) -> Self {
        let file = settings.with_file_name(format!("quiet-{}.json", profiles::id(url)));
        let saved = profiles::load(&file, Value::Null).unwrap_or_else(|problem| {
            tracing::warn!("quiet mode: {problem}");
            Value::Null
        });
        Self {
            url: url.to_owned(),
            file: Some(file),
            saved: if saved.is_object() {
                saved
            } else {
                Value::Null
            },
        }
    }

    pub(crate) fn on(&self) -> bool {
        !self.saved.is_null()
    }

    pub(crate) fn until(&self) -> i64 {
        self.saved["until"].as_i64().unwrap_or(0)
    }

    fn store(&mut self, saved: Value) -> Result<(), Failure> {
        let file = self.file.as_ref().ok_or_else(|| invalid("Connect first"))?;
        profiles::save(file, &saved).map_err(|e| invalid(&e))?;
        self.saved = saved;
        Ok(())
    }
}

/// The upload limit while quiet: the cap, or the limit already set when
/// it is lower (0 is unlimited).
pub(crate) fn capped(limit: i64, cap: i64) -> i64 {
    if limit > 0 {
        limit.min(cap)
    } else {
        cap
    }
}

fn limits(client: &mut Client) -> Result<(i64, i64), Failure> {
    let prefs = client.get_json("app/preferences")?;
    let read = |key: &str| prefs[key].as_i64().unwrap_or(0).max(0);
    Ok((read("up_limit"), read("alt_up_limit")))
}

impl Provider {
    /// Switch Quiet mode on or off for this server.
    pub(crate) fn quiet(&mut self, on: bool) -> Result<String, Failure> {
        let record = &mut self.desktop.quiet;
        if on == record.on() {
            return Ok(String::new());
        }
        let client = self
            .client
            .as_mut()
            .filter(|c| self.connected && c.url() == record.url)
            .ok_or_else(|| invalid("Connect first"))?;
        if on {
            let (cap, minutes) = {
                let shared = self
                    .desktop
                    .shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let quiet = &shared.settings["quiet"];
                (
                    quiet["cap"].as_i64().unwrap_or(50).max(1) * 1024,
                    quiet["minutes"].as_i64().unwrap_or(0),
                )
            };
            let (up, alt_up) = limits(client)?;
            let until = if minutes > 0 {
                now() + minutes * 60
            } else {
                0
            };
            // Saved first: whatever happens next, the limits can come back.
            record.store(json!({ "up_limit": up, "alt_up_limit": alt_up, "until": until }))?;
            let quiet = json!({ "up_limit": capped(up, cap), "alt_up_limit": capped(alt_up, cap) });
            client.post_form("app/setPreferences", &[("json", &quiet.to_string())])?;
            Ok("Quiet mode on".to_owned())
        } else {
            let saved = &record.saved;
            let back =
                json!({ "up_limit": saved["up_limit"], "alt_up_limit": saved["alt_up_limit"] });
            client.post_form("app/setPreferences", &[("json", &back.to_string())])?;
            record.store(Value::Null)?;
            Ok("Quiet mode off".to_owned())
        }
    }

    /// End Quiet mode once its time is up.
    pub(crate) fn quiet_tick(&mut self) {
        let until = self.desktop.quiet.until();
        if self.desktop.quiet.on() && until > 0 && now() >= until && self.connected {
            match self.quiet(false) {
                Ok(done) => self.notify("success", done, "Upload limits restored".to_owned()),
                Err(e) => {
                    self.notify("error", "Quiet mode did not end".to_owned(), e.to_string());
                    // Try again in a minute rather than every tick.
                    self.desktop.quiet.saved["until"] = json!(now() + 60);
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{Record, capped},
        serde_json::json,
    };

    #[test]
    fn the_cap_never_raises_a_lower_limit() {
        assert_eq!(capped(0, 51_200), 51_200);
        assert_eq!(capped(10_240, 51_200), 10_240);
        assert_eq!(capped(1_048_576, 51_200), 51_200);
    }

    #[test]
    fn each_server_keeps_its_own_record() {
        let dir = std::env::temp_dir().join(format!("riptide-quiet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("desktop.json");
        let mut a = Record::open(&settings, "http://a:8080");
        a.store(json!({"up_limit": 1, "alt_up_limit": 2, "until": 0}))
            .unwrap();
        assert!(Record::open(&settings, "http://a:8080").on());
        assert!(!Record::open(&settings, "http://b:8080").on());
        a.store(serde_json::Value::Null).unwrap();
        assert!(!Record::open(&settings, "http://a:8080").on());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
