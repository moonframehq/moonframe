//! `app/preferences` and `app/setPreferences`: the settings qBittorrent's
//! clients read and write, kept in the store.

use {
    super::{Native, routes::Form},
    crate::qbit::Failure,
    serde_json::{Value, json},
};

/// `app/setPreferences`: the `json` field, only the keys it carries.
pub(super) fn set(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let preferences: Value =
        serde_json::from_str(&form.field("json")).map_err(|e| Failure::Body(e.to_string()))?;
    // A blocklist turned on or moved must be readable, so the window says
    // so instead of saving one that blocks every peer.
    let before = &native.store.tuning;
    let mut tuning = before.clone();
    tuning.set(&preferences);
    let moved = (tuning.ip_filter_enabled, &tuning.ip_filter_path)
        != (before.ip_filter_enabled, &before.ip_filter_path);
    if moved && tuning.ip_filter_enabled && !tuning.ip_filter_path.is_empty() {
        tuning
            .read_blocklist()
            .map_err(|why| Failure::Refused(409, why))?;
    }
    if preferences.get("rss_processing_enabled").is_some()
        || preferences.get("rss_auto_downloading_enabled").is_some()
    {
        native.feeds.configure(&preferences)?;
    }
    native.automation.configure(&preferences)?;
    native.options.set_preferences(&preferences);
    native.set_preferences(&preferences);
    Ok(String::new())
}

/// `torrents/editCategory`: a category's folder (empty: its own under the
/// default folder). The category must exist, as qBittorrent requires.
pub(super) fn edit_category(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let category = form.field("category");
    let Some(folder) = native.store.categories.get_mut(&category) else {
        return Err(Failure::Refused(409, "no such category".to_owned()));
    };
    *folder = form.field("savePath");
    native.store.save(&native.file);
    Ok(String::new())
}

impl Native {
    pub(super) fn preferences(&self) -> Value {
        let mut all = json!({
            "current_network_interface": self.store.interface,
            "current_interface_address": "",
            "listen_port": self.store.listen_port,
            "random_port": false,
            "upnp": self.store.upnp,
            "lsd": self.store.lsd,
            "dht": self.store.dht,
            "dl_limit": self.store.down,"up_limit":self.store.up,"alt_dl_limit":self.store.alt_down,"alt_up_limit":self.store.alt_up,
            "save_path": self.store.save_path,
            "proxy_type": if self.store.proxy.is_empty() { "None" } else { "SOCKS5" },
            "proxy_ip": self.store.proxy.rsplit_once(':').map_or("", |(host, _)| host),
            "proxy_port": self.store.proxy.rsplit_once(':').and_then(|(_, port)| port.parse::<u16>().ok()).unwrap_or(0),
            "proxy_peer_connections": !self.store.proxy.is_empty(),
            "proxy_bittorrent": !self.store.proxy.is_empty(),
            "proxy_hostname_lookup": true,
            "rss_processing_enabled": self.feeds.enabled(),
            "rss_auto_downloading_enabled": self.feeds.auto(),
        });
        // The queue and the global share limits (native/options.rs).
        if let Some(map) = all.as_object_mut() {
            map.extend(self.options.preferences().clone());
            map.extend(self.automation.preferences().clone());
            if let Value::Object(tuning) = self.store.tuning.json() {
                map.extend(tuning);
            }
        }
        all
    }

    fn set_preferences(&mut self, preferences: &Value) {
        if let Some(interface) = preferences
            .get("current_network_interface")
            .and_then(Value::as_str)
        {
            self.store.interface = interface.to_owned();
        }
        if let Some(port) = preferences
            .get("listen_port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
        {
            self.store.listen_port = port;
        }
        for (key, slot) in [
            ("upnp", &mut self.store.upnp),
            ("lsd", &mut self.store.lsd),
            ("dht", &mut self.store.dht),
        ] {
            if let Some(value) = preferences.get(key).and_then(Value::as_bool) {
                *slot = value;
            }
        }
        // The guard sends only what changed: a new host or port alone
        // keeps the rest of the proxy saved, and the type alone too.
        let (saved_host, saved_port) = self
            .store
            .proxy
            .rsplit_once(':')
            .map_or(("127.0.0.1", 1080), |(host, port)| {
                (host, port.parse::<u64>().unwrap_or(1080))
            });
        let socks = match preferences.get("proxy_type") {
            Some(Value::String(kind)) => kind == "SOCKS5",
            Some(Value::Number(kind)) => matches!(kind.as_i64(), Some(2 | 4)),
            Some(_) => false,
            None => !self.store.proxy.is_empty(),
        };
        let touched = ["proxy_type", "proxy_ip", "proxy_port"]
            .iter()
            .any(|key| preferences.get(*key).is_some());
        if touched {
            if socks {
                let host = preferences
                    .get("proxy_ip")
                    .and_then(Value::as_str)
                    .unwrap_or(saved_host)
                    .to_owned();
                let port = preferences
                    .get("proxy_port")
                    .and_then(Value::as_u64)
                    .unwrap_or(saved_port);
                self.store.proxy = format!("{host}:{port}");
            } else {
                self.store.proxy.clear();
            }
        }
        self.store.limits(preferences);
        if self.store.tuning.set(preferences) {
            self.filter();
        }
        if let Some(path) = preferences.get("save_path").and_then(Value::as_str) {
            self.store.save_path = path.to_owned();
        }
        self.apply();
    }
}
