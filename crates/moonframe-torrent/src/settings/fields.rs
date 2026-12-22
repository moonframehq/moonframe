//! The engine settings the settings window may show and change: one line
//! each, with what a value may be and qBittorrent's default. A key the
//! engine does not report is not shown, so the built-in engine lists only
//! what it does.

use {
    crate::{
        qbit::{Client, Failure},
        storage::{self, invalid},
    },
    serde_json::{Value, json},
    std::net::IpAddr,
};

/// What a setting's value may be.
#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Flag,
    /// A whole number from `min` to `max`, shown divided by `scale` (1024
    /// shows bytes a second as KiB/s).
    Number {
        min: i64,
        max: i64,
        scale: i64,
    },
    /// One of these numbers (qBittorrent's enumerations).
    Choice(&'static [i64]),
    /// One of these words.
    Word(&'static [&'static str]),
    /// An absolute folder on the engine's computer.
    Folder,
    /// An absolute file on the engine's computer, or empty for none.
    File,
    /// Lines of text, shown and sent as a list.
    Lines,
    /// Lines of IP addresses, shown and sent as a list.
    Addresses,
}

const fn number(min: i64, max: i64) -> Kind {
    Kind::Number { min, max, scale: 1 }
}

/// Bytes a second, shown in KiB/s; 0 is unlimited.
const RATE: Kind = Kind::Number {
    min: 0,
    max: 2_000_000,
    scale: 1024,
};
const FLAG: Kind = Kind::Flag;
const LAYOUTS: Kind = Kind::Word(&["Original", "Subfolder", "NoSubfolder"]);

/// Each setting: its `app/preferences` key, its kind, and qBittorrent's
/// default as JSON in shown units (none: no fixed default, such as the
/// listening port or the download folder).
pub(super) const FIELDS: &[(&str, Kind, Option<&str>)] = &[
    // keep-sorted start
    ("add_stopped_enabled", FLAG, Some("false")),
    ("alt_dl_limit", RATE, Some("10")),
    ("alt_up_limit", RATE, Some("10")),
    ("anonymous_mode", FLAG, Some("false")),
    ("auto_tmm_enabled", FLAG, Some("false")),
    ("banned_IPs", Kind::Addresses, Some("[]")),
    ("bittorrent_protocol", Kind::Choice(&[0, 1, 2]), Some("0")),
    ("dht", FLAG, Some("true")),
    ("dl_limit", RATE, Some("0")),
    ("encryption", Kind::Choice(&[0, 1, 2]), Some("0")),
    ("excluded_file_names", Kind::Lines, Some("[]")),
    ("excluded_file_names_enabled", FLAG, Some("false")),
    ("incomplete_files_ext", FLAG, Some("false")),
    ("ip_filter_enabled", FLAG, Some("false")),
    ("ip_filter_path", Kind::File, Some("\"\"")),
    ("limit_lan_peers", FLAG, Some("true")),
    ("limit_tcp_overhead", FLAG, Some("false")),
    ("limit_utp_rate", FLAG, Some("true")),
    ("listen_port", number(1, 65535), None),
    ("lsd", FLAG, Some("true")),
    ("max_connec", number(-1, 65535), Some("500")),
    ("max_connec_per_torrent", number(-1, 65535), Some("100")),
    ("max_uploads", number(-1, 65535), Some("20")),
    ("max_uploads_per_torrent", number(-1, 65535), Some("4")),
    ("pex", FLAG, Some("true")),
    ("preallocate_all", FLAG, Some("false")),
    ("save_path", Kind::Folder, None),
    ("start_paused_enabled", FLAG, Some("false")),
    ("temp_path", Kind::Folder, None),
    ("temp_path_enabled", FLAG, Some("false")),
    ("torrent_content_layout", LAYOUTS, Some("\"Original\"")),
    ("up_limit", RATE, Some("0")),
    ("upnp", FLAG, Some("true")),
    // keep-sorted end
];

/// Where the built-in engine's defaults differ from qBittorrent's.
const NATIVE_DEFAULTS: &[(&str, &str)] = &[("alt_dl_limit", "1024"), ("alt_up_limit", "512")];

/// Settings that may only be turned off: private trackers ban anonymous
/// mode (it hides the client and the port they check).
pub(super) const ONLY_OFF: &[&str] = &["anonymous_mode"];

pub(super) fn find(key: &str) -> Option<Kind> {
    FIELDS
        .iter()
        .find(|(name, ..)| *name == key)
        .map(|(_, kind, _)| *kind)
}

/// Each setting's default, in shown units, for the engine.
pub(super) fn defaults(native: bool) -> Value {
    let mut out = json!({});
    for (key, _, default) in FIELDS {
        let native_default = NATIVE_DEFAULTS
            .iter()
            .find(|(name, _)| native && name == key)
            .map(|(_, value)| *value);
        if let Some(value) = native_default
            .or(*default)
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
        {
            out[*key] = value;
        }
    }
    out
}

/// The engine's value as the window shows it.
pub(super) fn shown(kind: Kind, value: &Value) -> Value {
    match kind {
        Kind::Number { scale, .. } if scale > 1 => {
            json!(value.as_i64().unwrap_or(0).max(0) / scale)
        },
        Kind::Lines | Kind::Addresses => json!(
            value
                .as_str()
                .unwrap_or("")
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
        ),
        _ => value.clone(),
    }
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn lines(value: &Value) -> Result<Vec<String>, Failure> {
    // Luau sends an empty list as an empty table, which arrives as a map.
    let empty = Vec::new();
    let list = match value {
        Value::Array(list) => list,
        Value::Object(map) if map.is_empty() => &empty,
        _ => return Err(invalid("Send a list of lines")),
    };
    let lines: Vec<String> = list
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if lines.len() != list.len() || lines.iter().any(|line| line.contains(['\n', '\r', '\0'])) {
        return Err(invalid("Each entry is one line of text"));
    }
    Ok(lines)
}

/// The value to send to the engine for a shown one, or why not.
pub(super) fn engine_value(
    client: &Client,
    key: &str,
    kind: Kind,
    value: &Value,
) -> Result<Value, Failure> {
    match kind {
        Kind::Flag => {
            let on = value.as_bool().ok_or_else(|| invalid("Use on or off"))?;
            if on && ONLY_OFF.contains(&key) {
                return Err(invalid(
                    "Anonymous mode stays off: private trackers ban clients that hide themselves",
                ));
            }
            Ok(json!(on))
        },
        Kind::Number { min, max, scale } => {
            let n = text(value)
                .and_then(|t| t.parse::<i64>().ok())
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| invalid(&format!("Use a whole number from {min} to {max}")))?;
            Ok(json!(n * scale))
        },
        Kind::Choice(allowed) => value
            .as_i64()
            .filter(|n| allowed.contains(n))
            .map(|n| json!(n))
            .ok_or_else(|| invalid("Choose one of the options")),
        Kind::Word(allowed) => value
            .as_str()
            .filter(|word| allowed.contains(word))
            .map(|word| json!(word))
            .ok_or_else(|| invalid("Choose one of the options")),
        Kind::Folder => {
            let path = text(value).unwrap_or_default();
            storage::destination(client, &path)?;
            Ok(json!(path))
        },
        Kind::File => {
            let path = text(value).unwrap_or_default();
            if !path.is_empty() {
                storage::server_folder(&path)
                    .map_err(|_| invalid("Choose an absolute file on the download server"))?;
            }
            Ok(json!(path))
        },
        Kind::Lines => Ok(json!(lines(value)?.join("\n"))),
        Kind::Addresses => {
            let list = lines(value)?;
            if let Some(bad) = list.iter().find(|ip| ip.parse::<IpAddr>().is_err()) {
                return Err(invalid(&format!("{bad} is not an IP address")));
            }
            Ok(json!(list.join("\n")))
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{FIELDS, Kind, defaults, engine_value, find, shown},
        crate::qbit::{Account, Client},
        serde_json::json,
    };

    #[test]
    fn every_default_parses_and_keys_are_unique() {
        let all = defaults(false);
        for (key, _, default) in FIELDS {
            assert_eq!(all.get(*key).is_some(), default.is_some(), "{key}");
            assert_eq!(FIELDS.iter().filter(|(k, ..)| k == key).count(), 1, "{key}");
        }
        assert_eq!(defaults(true)["alt_dl_limit"], 1024);
        assert_eq!(all["alt_dl_limit"], 10);
    }

    #[test]
    fn values_convert_both_ways_and_refuse_the_unsafe() {
        let client = Client::new(Account::default());
        let rate = find("up_limit").unwrap();
        assert_eq!(
            engine_value(&client, "up_limit", rate, &json!("40")),
            Ok(json!(40960))
        );
        assert_eq!(shown(rate, &json!(40960)), json!(40));
        assert!(engine_value(&client, "up_limit", rate, &json!("-1")).is_err());
        let port = find("listen_port").unwrap();
        assert!(engine_value(&client, "listen_port", port, &json!(0)).is_err());
        assert_eq!(
            engine_value(&client, "listen_port", port, &json!(51413)),
            Ok(json!(51413))
        );
        let anonymous = find("anonymous_mode").unwrap();
        assert!(engine_value(&client, "anonymous_mode", anonymous, &json!(true)).is_err());
        assert_eq!(
            engine_value(&client, "anonymous_mode", anonymous, &json!(false)),
            Ok(json!(false))
        );
        assert!(engine_value(&client, "encryption", Kind::Choice(&[0, 1, 2]), &json!(3)).is_err());
        let banned = find("banned_IPs").unwrap();
        assert_eq!(
            engine_value(&client, "banned_IPs", banned, &json!(["10.0.0.1", "::1"])),
            Ok(json!("10.0.0.1\n::1"))
        );
        assert!(engine_value(&client, "banned_IPs", banned, &json!(["10.0.0.300"])).is_err());
        assert_eq!(
            engine_value(&client, "banned_IPs", banned, &json!({})),
            Ok(json!(""))
        );
        assert_eq!(
            shown(banned, &json!("10.0.0.1\n\n::1\n")),
            json!(["10.0.0.1", "::1"])
        );
        let folder = find("save_path").unwrap();
        assert!(engine_value(&client, "save_path", folder, &json!("relative/path")).is_err());
        let file = find("ip_filter_path").unwrap();
        assert_eq!(
            engine_value(&client, "ip_filter_path", file, &json!("")),
            Ok(json!(""))
        );
        assert!(engine_value(&client, "ip_filter_path", file, &json!("list.p2p")).is_err());
    }
}
