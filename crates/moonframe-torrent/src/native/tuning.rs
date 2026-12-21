//! What the settings window changes on the built-in engine besides the
//! network settings the guard owns: connection limits, uTP and TCP,
//! encryption, adding stopped and the IP filter. Kept in the store under
//! `tuning`, with qBittorrent's names, and given to libtorrent by name.

use {
    moonframe_libtorrent::Tune,
    serde_json::{Value, json},
    std::{
        fs,
        net::{IpAddr, Ipv4Addr},
    },
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tuning {
    /// Connections in all, and peers uploaded to at once; -1 is no limit.
    pub max_connec: i32,
    pub max_uploads: i32,
    /// 0 TCP and uTP, 1 TCP only, 2 uTP only.
    pub protocol: i32,
    pub limit_tcp_overhead: bool,
    /// 0 prefer encryption, 1 require it, 2 off.
    pub encryption: i32,
    pub add_stopped: bool,
    pub ip_filter_enabled: bool,
    pub ip_filter_path: String,
    /// Banned peers, one address a line.
    pub banned: String,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            max_connec: 500,
            max_uploads: 20,
            protocol: 0,
            limit_tcp_overhead: false,
            encryption: 0,
            add_stopped: false,
            ip_filter_enabled: false,
            ip_filter_path: String::new(),
            banned: String::new(),
        }
    }
}

impl Tuning {
    pub(crate) fn load(value: Option<&Value>) -> Self {
        let mut tuning = Self::default();
        if let Some(value) = value {
            tuning.set(value);
        }
        tuning
    }

    /// As `app/preferences` reports them.
    pub(crate) fn json(&self) -> Value {
        json!({
            "max_connec": self.max_connec,
            "max_uploads": self.max_uploads,
            "bittorrent_protocol": self.protocol,
            "limit_tcp_overhead": self.limit_tcp_overhead,
            "encryption": self.encryption,
            // Always off: private trackers ban clients that hide themselves.
            "anonymous_mode": false,
            "add_stopped_enabled": self.add_stopped,
            "ip_filter_enabled": self.ip_filter_enabled,
            "ip_filter_path": self.ip_filter_path,
            "banned_IPs": self.banned,
        })
    }

    /// Take what `preferences` carries. Returns whether the IP filter
    /// changed.
    pub(crate) fn set(&mut self, preferences: &Value) -> bool {
        let number = |key: &str, slot: &mut i32, min: i32, max: i32| {
            if let Some(n) = preferences.get(key).and_then(Value::as_i64) {
                *slot = i32::try_from(n.clamp(i64::from(min), i64::from(max))).unwrap_or(*slot);
            }
        };
        number("max_connec", &mut self.max_connec, -1, 65535);
        number("max_uploads", &mut self.max_uploads, -1, 65535);
        number("bittorrent_protocol", &mut self.protocol, 0, 2);
        number("encryption", &mut self.encryption, 0, 2);
        let before = (
            self.ip_filter_enabled,
            self.ip_filter_path.clone(),
            self.banned.clone(),
        );
        for (key, slot) in [
            ("limit_tcp_overhead", &mut self.limit_tcp_overhead),
            ("add_stopped_enabled", &mut self.add_stopped),
            ("ip_filter_enabled", &mut self.ip_filter_enabled),
        ] {
            if let Some(on) = preferences.get(key).and_then(Value::as_bool) {
                *slot = on;
            }
        }
        for (key, slot) in [
            ("ip_filter_path", &mut self.ip_filter_path),
            ("banned_IPs", &mut self.banned),
        ] {
            if let Some(text) = preferences.get(key).and_then(Value::as_str) {
                text.clone_into(slot);
            }
        }
        before
            != (
                self.ip_filter_enabled,
                self.ip_filter_path.clone(),
                self.banned.clone(),
            )
    }

    /// libtorrent's settings by name, as qBittorrent sets them.
    pub(crate) fn libtorrent(&self) -> Vec<Tune> {
        let limit = |n: i32| {
            if n <= 0 {
                i32::MAX
            } else {
                n
            }
        };
        // libtorrent's enc_policy: 0 forced, 1 enabled, 2 disabled.
        let policy = match self.encryption {
            1 => 0,
            2 => 2,
            _ => 1,
        };
        [
            ("connections_limit", limit(self.max_connec)),
            (
                "unchoke_slots_limit",
                if self.max_uploads <= 0 {
                    -1
                } else {
                    self.max_uploads
                },
            ),
            ("enable_incoming_tcp", i32::from(self.protocol != 2)),
            ("enable_outgoing_tcp", i32::from(self.protocol != 2)),
            ("enable_incoming_utp", i32::from(self.protocol != 1)),
            ("enable_outgoing_utp", i32::from(self.protocol != 1)),
            ("rate_limit_ip_overhead", i32::from(self.limit_tcp_overhead)),
            ("out_enc_policy", policy),
            ("in_enc_policy", policy),
        ]
        .into_iter()
        .map(|(name, value)| Tune {
            name: name.to_owned(),
            value,
        })
        .collect()
    }

    /// The address ranges to block: each banned peer, and the blocklist's
    /// when it is on. A blocklist that cannot be read blocks every address
    /// (failing closed, trackers too) and says why, until it can be.
    pub(crate) fn blocked(&self) -> (Vec<(String, String)>, Option<String>) {
        let mut ranges: Vec<(String, String)> = self
            .banned
            .lines()
            .filter_map(address)
            .map(|ip| (ip.to_string(), ip.to_string()))
            .collect();
        let mut problem = None;
        if self.ip_filter_enabled && !self.ip_filter_path.is_empty() {
            match self.read_blocklist() {
                Ok(list) => ranges.extend(list),
                Err(why) => {
                    ranges.extend(EVERYTHING.map(|(a, b)| (a.to_owned(), b.to_owned())));
                    problem = Some(format!("{why}: every peer is blocked until it can be read"));
                },
            }
        }
        (ranges, problem)
    }

    /// The blocklist's ranges, or why it cannot be used: unreadable, or
    /// holding no range (a compressed list, another format).
    pub(crate) fn read_blocklist(&self) -> Result<Vec<(String, String)>, String> {
        let path = &self.ip_filter_path;
        let text = fs::read(path).map_err(|e| format!("IP filter {path}: {e}"))?;
        let ranges = blocklist(&String::from_utf8_lossy(&text));
        if ranges.is_empty() {
            return Err(format!(
                "IP filter {path}: no address ranges in it (use an uncompressed P2P or eMule .dat list)"
            ));
        }
        Ok(ranges)
    }
}

/// Every IPv4 and IPv6 address.
const EVERYTHING: [(&str, &str); 2] = [
    ("0.0.0.0", "255.255.255.255"),
    ("::", "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff"),
];

/// An address as blocklists write them, `001.002.003.004` too.
fn address(text: &str) -> Option<IpAddr> {
    let text = text.trim();
    text.parse().ok().or_else(|| {
        let parts: Vec<u8> = text
            .split('.')
            .map(|part| part.parse::<u8>().ok())
            .collect::<Option<_>>()?;
        let [a, b, c, d] = parts[..] else {
            return None;
        };
        Some(IpAddr::V4(Ipv4Addr::new(a, b, c, d)))
    })
}

/// The ranges a blocklist blocks: P2P (`name:1.2.3.0-1.2.3.255`) or eMule
/// DAT (`001.002.003.000 - 001.002.003.255 , 000 , name`, blocked below
/// level 128). Lines it cannot read are skipped.
pub(crate) fn blocklist(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(['#', '/']))
        .filter_map(|line| {
            let p2p = line.rsplit_once(':').map_or(line, |(_, range)| range);
            span(p2p).or_else(|| {
                let mut fields = line.split(',');
                let range = fields.next()?;
                let level = fields.next()?.trim().parse::<u32>().ok()?;
                if level >= 128 {
                    return None;
                }
                span(range)
            })
        })
        .collect()
}

/// `first-last`, both of one family and in order.
fn span(range: &str) -> Option<(String, String)> {
    let (first, last) = range.split_once('-')?;
    let (first, last) = (address(first)?, address(last)?);
    (first.is_ipv4() == last.is_ipv4() && first <= last)
        .then(|| (first.to_string(), last.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{Tuning, blocklist},
        serde_json::json,
    };

    #[test]
    fn blocklists_read_in_both_formats() {
        let text = "# comment\nBad people:1.2.3.0-1.2.3.255\n\
            001.002.004.000 - 001.002.004.255 , 000 , Worse\n\
            001.002.005.000 - 001.002.005.255 , 200 , Allowed\n\
            garbage\n9.9.9.9-1.1.1.1\n";
        assert_eq!(blocklist(text), vec![
            ("1.2.3.0".to_owned(), "1.2.3.255".to_owned()),
            ("1.2.4.0".to_owned(), "1.2.4.255".to_owned()),
        ]);
    }

    #[test]
    fn tuning_round_trips_and_maps_to_libtorrent() {
        let mut tuning = Tuning::default();
        assert!(!tuning.set(&json!({"max_connec": 50, "encryption": 1, "bittorrent_protocol": 1})));
        assert!(tuning.set(&json!({"banned_IPs": "10.0.0.1\nnot one"})));
        assert_eq!(Tuning::load(Some(&tuning.json())), tuning);
        let names: Vec<(String, i32)> = tuning
            .libtorrent()
            .into_iter()
            .map(|t| (t.name, t.value))
            .collect();
        assert!(names.contains(&("connections_limit".to_owned(), 50)));
        assert!(names.contains(&("out_enc_policy".to_owned(), 0)));
        assert!(names.contains(&("enable_outgoing_utp".to_owned(), 0)));
        assert!(names.contains(&("enable_outgoing_tcp".to_owned(), 1)));
        let banned = ("10.0.0.1".to_owned(), "10.0.0.1".to_owned());
        assert_eq!(tuning.blocked(), (vec![banned.clone()], None));
        // An unreadable blocklist keeps the bans and blocks everyone else.
        tuning.set(&json!({"ip_filter_enabled": true, "ip_filter_path": "/no/such/blocklist.p2p"}));
        let (ranges, problem) = tuning.blocked();
        assert!(problem.is_some());
        assert!(ranges.contains(&banned));
        assert!(ranges.contains(&("0.0.0.0".to_owned(), "255.255.255.255".to_owned())));
        assert!(tuning.read_blocklist().is_err());
        // A file with no range in it (a compressed list) is no blocklist.
        let empty = std::env::temp_dir().join(format!("riptide-empty-{}.p2p", std::process::id()));
        std::fs::write(&empty, b"\x1f\x8b compressed").unwrap();
        tuning.set(&json!({ "ip_filter_path": empty }));
        assert!(tuning.read_blocklist().is_err());
        assert!(tuning.blocked().1.is_some());
        let _ = std::fs::remove_file(empty);
    }
}
