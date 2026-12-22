//! Only the settings shown in the dialog cross the provider boundary.
//! The password never goes into saved Luau state or the published topic.
use {
    crate::{
        Provider, gate,
        qbit::{Client, Failure},
        storage::{self, invalid},
    },
    serde_json::{Value, json},
};

const LIMITS: &[&str] = &["dl_limit", "up_limit", "alt_dl_limit", "alt_up_limit"];

fn options(client: &Client, input: &Value) -> Result<Value, Failure> {
    let mut out = json!({});
    if let Some(path) = input["save_path"]
        .as_str()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        storage::destination(client, path)?;
        out["save_path"] = json!(path);
    }
    for key in LIMITS {
        if let Some(text) = input[*key]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            let bytes = text
                .parse::<i32>()
                .ok()
                .filter(|n| *n >= 0)
                .and_then(|n| n.checked_mul(1024))
                .ok_or_else(|| invalid("Use whole KiB/s, or 0 for unlimited"))?;
            out[*key] = json!(bytes);
        }
    }
    Ok(out)
}

impl Provider {
    pub(crate) fn acknowledge(&mut self, message: &Value) {
        if let Some(kind) = gate::acted(message) {
            self.acted.0 += 1;
            self.acted.1 = kind;
        }
    }

    pub(crate) fn configure(&mut self, message: &Value) -> bool {
        if message.get("settings").is_some() {
            self.settings_message(message);
            return true;
        }
        if let Some(url) = message["password_for"].as_str() {
            self.password = Some((
                url.to_owned(),
                message["value"].as_str().unwrap_or("").to_owned(),
            ));
            return true;
        }
        if message["preferences"] == "read" {
            self.password = None;
            self.action_error = None;
            if !self.connected {
                return true;
            }
        }
        let result = if let Some(request) = message.get("server") {
            self.server_action(request)
        } else if let Some(request) = message.get("automation") {
            self.automation
                .edit(request)
                .inspect(|_| self.automation.baseline(&self.data))
        } else if let Some(server) = message.get("connection") {
            self.change_server(server)
        } else if let Some(value) = message.get("preferences") {
            self.preferences_action(value)
        } else if let Some(request) = message.get("options") {
            self.options_action(request)
        } else if let Some(request) = message.get("queue") {
            self.queue_action(request)
        } else if let Some(request) = message.get("queueing") {
            self.queueing_action(request)
        } else if let Some(action) = message.get("manage") {
            self.client
                .as_mut()
                .filter(|_| self.connected)
                .ok_or_else(|| invalid("Connect first"))
                .and_then(|client| storage::manage(client, action))
        } else {
            return false;
        };
        match result {
            Ok(done) => {
                self.action_error = None;
                if !done.is_empty() {
                    self.acknowledge(message);
                    self.notify("success", done, String::new());
                }
                self.fetched = None;
            },
            Err(e) => {
                self.action_error = Some(e.to_string());
                self.notify("error", "Could not apply changes".to_owned(), e.to_string());
            },
        }
        true
    }

    fn preferences_action(&mut self, value: &Value) -> Result<String, Failure> {
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        let read = value == "read";
        if !read {
            let changes = options(client, value)?;
            client.post_form("app/setPreferences", &[("json", &changes.to_string())])?;
        }
        let current = client.get_json("app/preferences")?;
        self.preferences = json!({"save_path":current["save_path"]});
        for key in LIMITS {
            self.preferences[*key] = json!(current[*key].as_i64().unwrap_or(0).max(0) / 1024);
        }
        Ok(if read {
            String::new()
        } else {
            "Preferences saved".to_owned()
        })
    }
}

#[cfg(test)]
mod tests {
    use {
        crate::{
            preferences::options,
            qbit::{Account, Client},
        },
        serde_json::json,
    };
    #[test]
    fn preferences_use_bytes_and_never_forward_other_settings() {
        let client = Client::new(Account::default());
        let input = json!({"save_path":"/data","up_limit":"40","alt_dl_limit":"0","upnp":true,"proxy_type":"None"});
        assert_eq!(
            options(&client, &input),
            Ok(json!({"save_path":"/data","up_limit":40960,"alt_dl_limit":0}))
        );
        for bad in ["-1", "2147483647", "abc"] {
            assert!(options(&client, &json!({"up_limit":bad})).is_err());
        }
    }
}
