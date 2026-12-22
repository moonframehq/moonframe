//! Torznab, the search API Prowlarr and Jackett serve: the address asked
//! and the results read from its RSS answer. Nothing here touches the
//! network.

/// Results asked of one indexer per search.
const LIMIT: u32 = 100;

/// One result, as read. Its `link` (an address that may carry the
/// indexer's key, or a magnet with a passkey) never leaves the provider.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Found {
    pub name: String,
    pub link: String,
    /// Where the indexer says it came from (Prowlarr's and Jackett's
    /// `*indexer` field), else the indexer's own name.
    pub source: String,
    pub size: i64,
    pub seeds: i64,
    pub peers: i64,
    /// Unix seconds, 0 when unknown.
    pub date: i64,
    pub category: &'static str,
    /// Its indexer is on this computer or its network, so its link may be
    /// too.
    pub local: bool,
}

/// The address of a search for `query`. `base` is what the user typed:
/// with or without its trailing `/api`.
pub(crate) fn search_url(base: &str, key: &str, query: &str) -> String {
    // The path takes `/api`; arguments the address had stay after it.
    let base = base.trim();
    let (path, kept) = base.split_once('?').unwrap_or((base, ""));
    let path = path.trim_end_matches('/');
    let api = if path.ends_with("/api") {
        path.to_owned()
    } else {
        format!("{path}/api")
    };
    let kept = if kept.is_empty() {
        String::new()
    } else {
        format!("{kept}&")
    };
    format!(
        "{api}?{kept}t=search&limit={LIMIT}&q={}&apikey={}",
        encode(query),
        encode(key)
    )
}

/// `text` percent-encoded for a query value.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// An indexer address as typed, without an `apikey` in it, and the key it
/// held (empty when none).
pub(crate) fn split_key(url: &str) -> (String, String) {
    let url = url.trim();
    let Some((base, query)) = url.split_once('?') else {
        return (url.to_owned(), String::new());
    };
    let mut key = String::new();
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| match pair.split_once('=') {
            Some((name, value)) if name.eq_ignore_ascii_case("apikey") => {
                key = value.to_owned();
                false
            },
            _ => !pair.is_empty(),
        })
        .collect();
    if kept.is_empty() {
        (base.to_owned(), key)
    } else {
        (format!("{base}?{}", kept.join("&")), key)
    }
}

/// The results in a Torznab answer, or what the indexer said was wrong.
pub(crate) fn parse(text: &str, indexer: &str) -> Result<Vec<Found>, String> {
    let doc = moonframe_core::xml::parse(text, 200_000)
        .map_err(|_| "the indexer's answer is not Torznab".to_owned())?;
    let root = doc.root_element();
    if root.tag_name().name() == "error" {
        let said = root
            .attribute("description")
            .or_else(|| root.attribute("code"))
            .unwrap_or("an error");
        // What it says may quote an address with a key in it.
        return Err(format!(
            "the indexer said: {}",
            crate::format::mask_addresses(said)
        ));
    }
    let channel = root
        .children()
        .find(|n| n.tag_name().name() == "channel")
        .ok_or_else(|| "the indexer's answer is not Torznab".to_owned())?;
    let mut found = Vec::new();
    for item in channel.children().filter(|n| n.tag_name().name() == "item") {
        let field = |name: &str| {
            item.children()
                .find(|c| c.tag_name().name() == name)
                .and_then(|c| c.text())
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        let attr = |name: &str| {
            item.children()
                .filter(|c| c.tag_name().name() == "attr")
                .find(|c| c.attribute("name") == Some(name))
                .and_then(|c| c.attribute("value"))
        };
        let enclosure = item.children().find(|c| c.tag_name().name() == "enclosure");
        let Some(name) = field("title") else {
            continue;
        };
        // The .torrent first: only a file can be matched for cross-seeding.
        let link = enclosure
            .and_then(|e| e.attribute("url"))
            .or_else(|| field("link"))
            .or_else(|| attr("magneturl"));
        let Some(link) = link else {
            continue;
        };
        let number = |text: Option<&str>| {
            text.and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(0)
                .max(0)
        };
        let size = number(field("size"))
            .max(number(attr("size")))
            .max(number(enclosure.and_then(|e| e.attribute("length"))));
        let seeds = number(attr("seeders"));
        // Torznab's `peers` counts seeds and leechers both.
        let peers = number(attr("peers")).saturating_sub(seeds);
        let category = attr("category")
            .and_then(|c| c.parse::<u32>().ok())
            .map_or("", category);
        found.push(Found {
            name: name.to_owned(),
            link: link.trim().to_owned(),
            source: field("jackettindexer")
                .or_else(|| field("prowlarrindexer"))
                .or_else(|| field("indexer"))
                .unwrap_or(indexer)
                .to_owned(),
            size,
            seeds,
            peers,
            date: field("pubDate").map_or(0, rfc2822),
            category,
            // Set by the search, which knows the indexer.
            local: false,
        });
    }
    Ok(found)
}

/// Newznab's top categories, by thousands.
fn category(id: u32) -> &'static str {
    match id / 1000 {
        1 => "Console",
        2 => "Movies",
        3 => "Audio",
        4 => "PC",
        5 => "TV",
        6 => "XXX",
        7 => "Books",
        _ => "Other",
    }
}

/// Unix seconds from an RSS date (`Sat, 19 Dec 2026 10:00:00 +0000`); 0
/// when it is not one.
pub(crate) fn rfc2822(text: &str) -> i64 {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let text = text.split_once(',').map_or(text, |(_, rest)| rest);
    let mut parts = text.split_whitespace();
    let (Some(day), Some(month), Some(year), Some(time)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return 0;
    };
    let zone = parts.next().unwrap_or("+0000");
    let month = month.get(..3).unwrap_or("").to_ascii_lowercase();
    let Some(month) = MONTHS.iter().position(|m| *m == month) else {
        return 0;
    };
    let (Ok(day), Ok(year)) = (day.parse::<i64>(), year.parse::<i64>()) else {
        return 0;
    };
    let mut clock = time.split(':').map(|n| n.parse::<i64>().unwrap_or(0));
    let seconds = clock.next().unwrap_or(0) * 3600
        + clock.next().unwrap_or(0) * 60
        + clock.next().unwrap_or(0);
    let offset = match zone.as_bytes() {
        // Five ASCII digits and sign: a slice of anything else could split
        // a character and panic.
        [sign @ (b'+' | b'-'), digits @ ..]
            if digits.len() == 4 && digits.iter().all(u8::is_ascii_digit) =>
        {
            let hours = zone[1..3].parse::<i64>().unwrap_or(0);
            let minutes = zone[3..5].parse::<i64>().unwrap_or(0);
            let total = hours * 3600 + minutes * 60;
            if *sign == b'-' {
                -total
            } else {
                total
            }
        },
        _ => 0,
    };
    let month = i64::try_from(month).unwrap_or(0) + 1;
    days(year, month, day) * 86_400 + seconds - offset
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 {
        year - 1
    } else {
        year
    };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year =
        (153 * (if month > 2 {
            month - 3
        } else {
            month + 9
        }) + 2)
            / 5
            + day
            - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_cycle - 719_468
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const ANSWER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
<channel><title>Prowlarr</title>
<item>
  <title>Debian 13 netinst</title>
  <guid>1</guid>
  <prowlarrindexer id="3">Linux Tracker</prowlarrindexer>
  <link>http://localhost:9696/3/download?apikey=SECRET&amp;link=abc</link>
  <pubDate>Sat, 19 Dec 2026 10:00:00 +0100</pubDate>
  <size>700000000</size>
  <enclosure url="http://localhost:9696/3/download?apikey=SECRET&amp;link=abc" length="700000000" type="application/x-bittorrent"/>
  <torznab:attr name="category" value="4050"/>
  <torznab:attr name="seeders" value="12"/>
  <torznab:attr name="peers" value="15"/>
</item>
<item>
  <title>Magnet only</title>
  <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:0123"/>
  <torznab:attr name="seeders" value="1"/>
</item>
<item><title>No link at all</title></item>
</channel></rss>"#;

    #[test]
    fn results_are_read_with_their_counts_and_links() {
        let found = parse(ANSWER, "Prowlarr").unwrap();
        assert_eq!(found.len(), 2);
        let first = &found[0];
        assert_eq!(first.name, "Debian 13 netinst");
        assert_eq!(first.source, "Linux Tracker");
        assert_eq!(first.size, 700_000_000);
        assert_eq!((first.seeds, first.peers), (12, 3));
        assert_eq!(first.category, "PC");
        assert_eq!(first.date, 1_797_670_800);
        assert!(first.link.starts_with("http://localhost:9696/3/download"));
        assert_eq!(found[1].link, "magnet:?xt=urn:btih:0123");
        assert_eq!(found[1].source, "Prowlarr");
    }

    #[test]
    fn an_indexer_error_is_said() {
        let error = parse(r#"<error code="100" description="Invalid API Key"/>"#, "x").unwrap_err();
        assert!(error.contains("Invalid API Key"));
        let error = parse(
            r#"<error description="bad http://t/announce?passkey=SECRET"/>"#,
            "x",
        )
        .unwrap_err();
        assert!(!error.contains("SECRET"), "{error}");
        assert!(parse("not xml", "x").is_err());
    }

    #[test]
    fn the_search_address_takes_api_once() {
        assert_eq!(
            search_url("http://h:9696/3/", "k y", "a&b"),
            "http://h:9696/3/api?t=search&limit=100&q=a%26b&apikey=k%20y"
        );
        assert!(search_url("http://h/api", "k", "q").starts_with("http://h/api?t=search"));
        assert!(search_url("http://h/3?x=1", "k", "q").starts_with("http://h/3/api?x=1&t=search"));
    }

    #[test]
    fn a_key_typed_in_the_address_is_taken_out() {
        assert_eq!(
            split_key("http://h/api?apikey=abc&x=1"),
            ("http://h/api?x=1".to_owned(), "abc".to_owned())
        );
        assert_eq!(
            split_key("http://h/api?apikey=abc"),
            ("http://h/api".to_owned(), "abc".to_owned())
        );
        assert_eq!(
            split_key("http://h"),
            ("http://h".to_owned(), String::new())
        );
    }

    #[test]
    fn dates_read_with_their_zone() {
        assert_eq!(rfc2822("Thu, 01 Jan 1970 00:00:00 +0000"), 0);
        assert_eq!(rfc2822("Thu, 01 Jan 1970 01:00:00 +0100"), 0);
        assert_eq!(rfc2822("1 Mar 2000 00:00:00 GMT"), 951_868_800);
        assert_eq!(rfc2822("garbage"), 0);
        // A zone with a two-byte character must not split it.
        assert_eq!(rfc2822("Sat, 19 Dec 2026 10:00:00 +aéb"), 1_797_674_400);
    }
}
