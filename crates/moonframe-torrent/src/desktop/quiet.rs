//! Quiet mode: upload capped to a set value so calls and games keep the
//! network, the normal and alternative upload limits it took the place of
//! saved first (in `desktop.json`, so a crash still restores them), and put
//! back when switched off or once its time is up.

use {
    crate::{
        Provider, now,
        qbit::{Client, Failure},
        storage::invalid,
    },
    serde_json::{Value, json},
};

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
    pub(crate) fn quiet_on(&self) -> bool {
        !self.desktop.settings["quiet"]["saved"].is_null()
    }

    /// Switch Quiet mode on or off.
    pub(crate) fn quiet(&mut self, on: bool) -> Result<String, Failure> {
        if on == self.quiet_on() {
            return Ok(String::new());
        }
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        let url = client.url().to_owned();
        let settings = &mut self.desktop.settings;
        if on {
            let (up, alt_up) = limits(client)?;
            let cap = settings["quiet"]["cap"].as_i64().unwrap_or(50).max(1) * 1024;
            let minutes = settings["quiet"]["minutes"].as_i64().unwrap_or(0);
            settings["quiet"]["saved"] =
                json!({ "url": url, "up_limit": up, "alt_up_limit": alt_up });
            settings["quiet"]["until"] = json!(if minutes > 0 {
                now() + minutes * 60
            } else {
                0
            });
            // Saved first: whatever happens next, the limits can come back.
            self.desktop.save()?;
            let quiet = json!({ "up_limit": capped(up, cap), "alt_up_limit": capped(alt_up, cap) });
            client.post_form("app/setPreferences", &[("json", &quiet.to_string())])?;
            Ok("Quiet mode on".to_owned())
        } else {
            let saved = settings["quiet"]["saved"].clone();
            // Another server's limits are not this one's to change.
            if saved["url"] == json!(url) {
                let back =
                    json!({ "up_limit": saved["up_limit"], "alt_up_limit": saved["alt_up_limit"] });
                client.post_form("app/setPreferences", &[("json", &back.to_string())])?;
            }
            settings["quiet"]["saved"] = Value::Null;
            settings["quiet"]["until"] = json!(0);
            self.desktop.save()?;
            Ok("Quiet mode off".to_owned())
        }
    }

    /// End Quiet mode once its time is up.
    pub(crate) fn quiet_tick(&mut self) {
        let until = self.desktop.settings["quiet"]["until"]
            .as_i64()
            .unwrap_or(0);
        if self.quiet_on() && until > 0 && now() >= until && self.connected {
            match self.quiet(false) {
                Ok(done) => self.notify("success", done, "Upload limits restored".to_owned()),
                Err(e) => {
                    self.notify("error", "Quiet mode did not end".to_owned(), e.to_string());
                    // Try again in a minute rather than every tick.
                    self.desktop.settings["quiet"]["until"] = json!(now() + 60);
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::capped;

    #[test]
    fn the_cap_never_raises_a_lower_limit() {
        assert_eq!(capped(0, 51_200), 51_200);
        assert_eq!(capped(10_240, 51_200), 10_240);
        assert_eq!(capped(1_048_576, 51_200), 51_200);
    }
}
