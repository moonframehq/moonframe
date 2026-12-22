//! Numbers as a torrent client shows them: binary sizes, speeds, times
//! left, ages, and tracker addresses with their passkeys hidden.

/// Bytes as `3.9 GiB`, `214 GiB`, `640 KiB`, `0 B`.
pub(crate) fn size(bytes: i64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes <= 0 {
        return "0 B".to_owned();
    }
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Bytes a second as `11.8 MiB/s`; nothing when still.
pub(crate) fn speed(bytes: i64) -> String {
    if bytes <= 0 {
        String::new()
    } else {
        format!("{}/s", size(bytes))
    }
}

/// Bytes a second, `0 B/s` when still: for totals in a status bar.
pub(crate) fn rate(bytes: i64) -> String {
    format!("{}/s", size(bytes.max(0)))
}

/// Seconds left as `9m`, `1h 4m`, `3d 2h`; `∞` for qBittorrent's
/// "never" (8640000) and more.
pub(crate) fn eta(seconds: i64) -> String {
    if !(0..8_640_000).contains(&seconds) {
        return "∞".to_owned();
    }
    duration(seconds)
}

/// Seconds as `42s`, `9m`, `1h 4m`, `41d 6h`.
pub(crate) fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3_600 % 24, seconds / 60 % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if seconds >= 3_600 {
        format!("{}h {minutes}m", seconds / 3_600)
    } else if seconds >= 60 {
        format!("{minutes}m")
    } else {
        format!("{seconds}s")
    }
}

/// A share ratio to two places; `∞` for qBittorrent's 9999 or more.
pub(crate) fn ratio(value: f64) -> String {
    if value >= 9999.0 {
        "∞".to_owned()
    } else {
        format!("{:.2}", value.max(0.0))
    }
}

/// A tracker's name for a sidebar: its host, without `tracker.` or
/// `announce.` in front or a port behind. Not a URL: DHT and the like.
pub(crate) fn tracker_name(url: &str) -> String {
    let Some(rest) = url.split_once("://").map(|(_, rest)| rest) else {
        return url.to_owned();
    };
    let authority = rest.split(['/', '?']).next().unwrap_or(rest);
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host.split_once(']') {
        // [::1]:6969 keeps its brackets and drops the port.
        Some((address, _)) if host.starts_with('[') => &host[..=address.len()],
        _ => host.split(':').next().unwrap_or(host),
    };
    let host = host.to_ascii_lowercase();
    for prefix in ["tracker.", "announce.", "www."] {
        if let Some(stripped) = host.strip_prefix(prefix)
            && stripped.contains('.')
        {
            return stripped.to_owned();
        }
    }
    host
}

/// A tracker or feed address safe to show: the scheme, host and port, and
/// the path with only known public words kept (`announce`, `rss`,
/// `torrents.xml`); every other path part, any `user:pass@`, and every
/// query value become dots. Private trackers put the user's secret in the
/// address, in any of those places and of any length, and screenshots and
/// mods get shared: it errs on hiding too much.
pub(crate) fn mask_tracker(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, Some(query)),
        None => (rest, None),
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let authority = match authority.rsplit_once('@') {
        Some((_, host)) => format!("{MASK}@{host}"),
        None => authority.to_owned(),
    };
    let mut out = format!("{scheme}://{authority}");
    if !path.is_empty() || rest.contains('/') {
        let parts: Vec<String> = path.split('/').map(mask_part).collect();
        out.push('/');
        out.push_str(&parts.join("/"));
    }
    if let Some(query) = query {
        let pairs: Vec<String> = query
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((key, _)) => format!("{key}={MASK}"),
                None => MASK.to_owned(),
            })
            .collect();
        out.push('?');
        out.push_str(&pairs.join("&"));
    }
    out
}

/// `text` with every address in it masked as [`mask_tracker`] masks one:
/// an HTTP library's error may print the address it failed to reach, which
/// may hold a passkey or a `user:pass@`.
pub(crate) fn mask_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = ["http://", "https://", "udp://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
    {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '>' | ','))
            .unwrap_or(tail.len());
        // A colon or full stop after the address is the sentence's.
        let address = tail[..end].trim_end_matches([':', '.', ';']);
        out.push_str(&mask_tracker(address));
        rest = &tail[address.len()..];
    }
    out.push_str(rest);
    out
}

/// What a hidden part shows.
const MASK: &str = "••••••";

/// Path words trackers and feeds use that carry no secret.
const PUBLIC: &[&str] = &[
    // keep-sorted start
    "a",
    "ann",
    "announce",
    "api",
    "dl",
    "download",
    "downloads",
    "feed",
    "feeds",
    "index",
    "news",
    "rss",
    "scrape",
    "torrent",
    "torrents",
    "tracker",
    "v1",
    "v2",
    // keep-sorted end
];

/// Endings kept after a hidden name (`KEY.xml` shows `••••••.xml`).
const ENDINGS: &[&str] = &["json", "php", "rss", "torrent", "xml"];

/// One path part: kept when it is a public word (with a known ending or
/// none), else dots, keeping a known ending.
fn mask_part(part: &str) -> String {
    if part.is_empty() {
        return String::new();
    }
    let (stem, ending) = match part.rsplit_once('.') {
        Some((stem, ending)) if ENDINGS.contains(&ending.to_ascii_lowercase().as_str()) => {
            (stem, Some(ending))
        },
        _ => (part, None),
    };
    if PUBLIC.contains(&stem.to_ascii_lowercase().as_str()) {
        return part.to_owned();
    }
    match ending {
        Some(ending) => format!("{MASK}.{ending}"),
        None => MASK.to_owned(),
    }
}

/// How long ago `then` was, from `now` (both Unix seconds): `just now`,
/// `5m ago`, `3d ago`; nothing for qBittorrent's "never" (-1 or 0).
pub(crate) fn ago(then: i64, now: i64) -> String {
    if then <= 0 {
        return String::new();
    }
    let elapsed = now - then;
    if elapsed < 60 {
        "just now".to_owned()
    } else {
        format!("{} ago", duration(elapsed))
    }
}

/// A moment (Unix seconds) as the local date and time, `2026-12-20
/// 14:03`; nothing for "never" (-1 or 0).
pub(crate) fn date(at: i64) -> String {
    local(at).map_or_else(String::new, |at| at.format("%Y-%m-%d %H:%M").to_string())
}

/// The local day of a moment, `2026-12-20`; nothing for "never".
pub(crate) fn day(at: i64) -> String {
    local(at).map_or_else(String::new, |at| at.format("%Y-%m-%d").to_string())
}

fn local(at: i64) -> Option<chrono::DateTime<chrono::Local>> {
    use chrono::TimeZone;
    (at > 0)
        .then(|| chrono::Local.timestamp_opt(at, 0).single())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::mask_tracker;

    #[test]
    fn every_key_in_a_path_is_masked() {
        for url in [
            "https://t.example/announce/ABCDEFGHIJKLMNOPQRSTUVWX",
            "https://t.example/abcdefabcdefabcd/announce",
            "https://t.example/rss/0123456789ab",
            "https://t.example/announce/ab12cd34ef",
            "https://t.example/ab.12/announce",
            "https://t.example/rss/k3y.xml",
        ] {
            assert!(mask_tracker(url).contains("••••••"), "{url}");
        }
        assert_eq!(
            mask_tracker("https://t.example/announce/ab12cd34ef"),
            "https://t.example/announce/••••••"
        );
        assert_eq!(
            mask_tracker("https://t.example/rss/k3y.xml"),
            "https://t.example/rss/••••••.xml"
        );
        assert_eq!(
            mask_tracker("https://me:secret@t.example:8443/announce"),
            "https://••••••@t.example:8443/announce"
        );
        assert_eq!(
            mask_tracker("udp://tracker.opentrackr.org:1337/announce"),
            "udp://tracker.opentrackr.org:1337/announce"
        );
        assert_eq!(
            mask_tracker("https://distrowatch.com/news/torrents.xml"),
            "https://distrowatch.com/news/torrents.xml"
        );
        assert_eq!(
            mask_tracker("https://t.example/announce.php?passkey=abc&key"),
            "https://t.example/announce.php?passkey=••••••&••••••"
        );
        assert_eq!(mask_tracker("http://t.example"), "http://t.example");
    }

    #[test]
    fn addresses_in_error_text_are_masked() {
        assert_eq!(
            super::mask_addresses(
                "https://t.example/announce/k3y: Connection refused (os error 61)"
            ),
            "https://t.example/announce/••••••: Connection refused (os error 61)"
        );
        assert_eq!(
            super::mask_addresses("cannot reach 'http://me:pw@nas:8080/api' now"),
            "cannot reach 'http://••••••@nas:8080/api' now"
        );
        assert_eq!(super::mask_addresses("no address here"), "no address here");
    }
}
