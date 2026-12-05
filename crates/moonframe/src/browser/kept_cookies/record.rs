//! The kept sign-ins as saved: each session cookie's properties, and when it
//! was first kept, so it is kept [`KEPT`] from then and no longer, however
//! often the store changes.

use {
    serde::{Deserialize, Serialize},
    std::collections::{BTreeMap, HashMap},
};

/// How long a session cookie is kept from when it was first seen: 400 days,
/// in seconds (Chromium's cap on any cookie's life).
pub(super) const KEPT: u64 = 400 * 24 * 60 * 60;

/// A cookie's properties, as Foundation names them (`Name`, `Value`,
/// `Domain`, `Path`, `Secure`, `HttpOnly`, `SameSite`, ...), all strings.
pub(super) type Properties = BTreeMap<String, String>;

/// One session cookie kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Kept {
    /// When it was first kept, in seconds since the Unix epoch.
    pub(super) since: u64,
    pub(super) properties: Properties,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    cookies: Vec<Kept>,
}

/// What makes a cookie the same one: a site that sets a new value has
/// signed its reader in again, and that one is kept from then.
fn identity(properties: &Properties) -> [Option<&str>; 4] {
    ["Name", "Value", "Domain", "Path"].map(|key| properties.get(key).map(String::as_str))
}

/// Whether `kept` is still to be kept at `now`.
pub(super) fn due(kept: &Kept, now: u64) -> bool {
    kept.since.saturating_add(KEPT) > now
}

/// The session cookies `seen` in the store at `now`, each with when it was
/// first seen in `previous`, or `now`. Those past their time stay, with
/// their time, so a cookie that outlives it is never seen as new again:
/// only saving ([`encode`]) and restoring ([`decode`]) leave them out.
pub(super) fn merge(previous: &[Kept], seen: Vec<Properties>, now: u64) -> Vec<Kept> {
    // Looked up, not scanned: a page may fill the store with cookies.
    let first: HashMap<_, u64> = previous
        .iter()
        .map(|kept| (identity(&kept.properties), kept.since))
        .collect();
    seen.into_iter()
        .map(|properties| {
            let since = first.get(&identity(&properties)).copied().unwrap_or(now);
            Kept { since, properties }
        })
        .collect()
}

/// Those of `kept` still due at `now`, as saved, within `limit` bytes: the
/// ones kept longest go first when they do not all fit, so a page that sets
/// many new cookies never pushes out sign-ins kept before it. `None` when
/// there are none to save.
pub(super) fn encode(kept: &[Kept], now: u64, limit: usize) -> Option<String> {
    let mut cookies: Vec<&Kept> = kept.iter().filter(|kept| due(kept, now)).collect();
    cookies.sort_by_key(|kept| kept.since);
    // Each written once: `{"cookies":[` and `]}` around them, commas between.
    let mut size = OPEN.len() + CLOSE.len();
    let mut written = Vec::new();
    for kept in cookies {
        let text = serde_json::to_string(kept).ok()?;
        let more = text.len() + usize::from(!written.is_empty());
        if size + more > limit {
            break;
        }
        size += more;
        written.push(text);
    }
    (!written.is_empty()).then(|| format!("{OPEN}{}{CLOSE}", written.join(",")))
}

/// A record's text around its cookies, as [`Record`] serializes.
const OPEN: &str = "{\"cookies\":[";
const CLOSE: &str = "]}";

/// The cookies `text` keeps that are still due at `now`; nothing when it
/// cannot be read.
pub(super) fn decode(text: &str, now: u64) -> Vec<Kept> {
    serde_json::from_str::<Record>(text)
        .map(|record| record.cookies)
        .unwrap_or_default()
        .into_iter()
        .filter(|kept| due(kept, now))
        .collect()
}

/// Whether `text` is a record this module wrote, within `limit` bytes.
pub(super) fn valid(text: &str, limit: usize) -> bool {
    text.len() <= limit && serde_json::from_str::<Record>(text).is_ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn cookie(name: &str, value: &str) -> Properties {
        [
            ("Name", name),
            ("Value", value),
            ("Domain", "acme.example"),
            ("Path", "/"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
    }

    #[test]
    fn a_cookie_seen_again_keeps_its_first_time() {
        let first = merge(&[], vec![cookie("sid", "1")], 100);
        assert_eq!(first[0].since, 100);
        let again = merge(&first, vec![cookie("sid", "1")], 200);
        assert_eq!(again[0].since, 100, "the store changing never renews it");
    }

    #[test]
    fn a_new_value_is_kept_from_when_it_came() {
        let first = merge(&[], vec![cookie("sid", "1")], 100);
        let rotated = merge(&first, vec![cookie("sid", "2")], 200);
        assert_eq!(rotated[0].since, 200);
    }

    #[test]
    fn a_cookie_gone_from_the_store_is_no_longer_kept() {
        let first = merge(&[], vec![cookie("sid", "1"), cookie("pref", "dark")], 100);
        let signed_out = merge(&first, vec![cookie("pref", "dark")], 200);
        assert_eq!(signed_out.len(), 1);
        assert_eq!(signed_out[0].properties["Name"], "pref");
    }

    #[test]
    fn a_cookie_is_kept_no_longer_than_its_time() {
        let first = merge(&[], vec![cookie("sid", "1")], 100);
        let text = encode(&first, 100, 64 * 1024).unwrap();
        assert_eq!(decode(&text, 100 + KEPT - 1), first);
        assert!(decode(&text, 100 + KEPT).is_empty());
        let late = merge(&first, vec![cookie("sid", "1")], 100 + KEPT);
        assert_eq!(encode(&late, 100 + KEPT, 64 * 1024), None, "nor saved");
    }

    /// A cookie still in the store past its time keeps that time through
    /// every later change, so it is never kept afresh.
    #[test]
    fn a_cookie_past_its_time_is_never_renewed() {
        let first = merge(&[], vec![cookie("sid", "1")], 100);
        let late = merge(&first, vec![cookie("sid", "1")], 100 + KEPT);
        let later = merge(&late, vec![cookie("sid", "1")], 200 + KEPT);
        assert_eq!(later[0].since, 100);
        assert_eq!(encode(&later, 200 + KEPT, 64 * 1024), None);
    }

    #[test]
    fn a_record_is_written_as_serde_writes_it() {
        let kept = merge(&[], vec![cookie("sid", "1"), cookie("pref", "dark")], 100);
        let whole = serde_json::to_string(&Record {
            cookies: kept.clone(),
        })
        .unwrap();
        assert_eq!(encode(&kept, 100, usize::MAX).unwrap(), whole);
    }

    #[test]
    fn a_record_reads_back_and_an_odd_one_reads_as_none() {
        let kept = merge(&[], vec![cookie("sid", "1")], 100);
        let text = encode(&kept, 100, 64 * 1024).unwrap();
        assert!(valid(&text, 64 * 1024));
        assert_eq!(decode(&text, 100), kept);
        assert!(decode("{\"other\":1}", 100).is_empty());
        assert!(!valid("[]", 64 * 1024));
        assert_eq!(encode(&[], 100, 64 * 1024), None);
    }

    /// A page that fills the store with cookies: merging and saving stay
    /// linear, and what is saved fits and reads back.
    #[test]
    fn a_stuffed_store_is_kept_within_the_limit() {
        let seen: Vec<_> = (0..3000).map(|n| cookie(&format!("c{n}"), "x")).collect();
        let first = merge(&[], seen.clone(), 100);
        let again = merge(&first, seen, 200);
        assert!(again.iter().all(|kept| kept.since == 100));
        let text = encode(&again, 200, 64 * 1024).unwrap();
        assert!(text.len() <= 64 * 1024);
        assert!(valid(&text, 64 * 1024));
        assert!(!decode(&text, 200).is_empty());
    }

    /// A page sets many new cookies: the sign-in kept before them is
    /// saved first, and the newest are left out when all do not fit.
    #[test]
    fn a_page_cannot_push_out_a_kept_sign_in() {
        let signed_in = merge(&[], vec![cookie("sid", "1")], 100);
        let mut seen: Vec<_> = (0..50)
            .map(|n| cookie(&format!("junk{n}"), &"x".repeat(200)))
            .collect();
        seen.push(cookie("sid", "1"));
        let kept = merge(&signed_in, seen, 200);
        let room = encode(&signed_in, 200, usize::MAX).unwrap().len() + 300;
        let saved = decode(&encode(&kept, 200, room).unwrap(), 200);
        assert_eq!(saved[0].properties["Name"], "sid");
        assert_eq!(saved.len(), 2, "one newest fits beside it");
    }
}
