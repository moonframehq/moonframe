//! The kept sign-ins as saved: each session cookie's properties, and when it
//! was first kept, so it is kept [`KEPT`] from then and no longer, however
//! often the store changes.

use {
    serde::{Deserialize, Serialize},
    std::collections::BTreeMap,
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
fn same(a: &Properties, b: &Properties) -> bool {
    ["Name", "Value", "Domain", "Path"]
        .iter()
        .all(|key| a.get(*key) == b.get(*key))
}

/// Whether `kept` is still to be kept at `now`.
pub(super) fn due(kept: &Kept, now: u64) -> bool {
    kept.since.saturating_add(KEPT) > now
}

/// The session cookies `seen` in the store at `now`, each kept since it
/// was first kept in `previous`, or from `now`; those past their time are
/// left out.
pub(super) fn merge(previous: &[Kept], seen: Vec<Properties>, now: u64) -> Vec<Kept> {
    seen.into_iter()
        .map(|properties| {
            let since = previous
                .iter()
                .find(|kept| same(&kept.properties, &properties))
                .map_or(now, |kept| kept.since);
            Kept { since, properties }
        })
        .filter(|kept| due(kept, now))
        .collect()
}

/// `kept` as saved, within `limit` bytes: the cookies kept longest go
/// first when they do not all fit. `None` when there are none to save.
pub(super) fn encode(kept: &[Kept], limit: usize) -> Option<String> {
    let mut cookies = kept.to_vec();
    cookies.sort_by_key(|kept| std::cmp::Reverse(kept.since));
    while !cookies.is_empty() {
        let text = serde_json::to_string(&Record {
            cookies: cookies.clone(),
        })
        .ok()?;
        if text.len() <= limit {
            return Some(text);
        }
        cookies.pop();
    }
    None
}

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
        assert!(merge(&first, vec![cookie("sid", "1")], 100 + KEPT).is_empty());
        let text = encode(&first, 64 * 1024).unwrap();
        assert_eq!(decode(&text, 100 + KEPT - 1), first);
        assert!(decode(&text, 100 + KEPT).is_empty());
    }

    #[test]
    fn a_record_reads_back_and_an_odd_one_reads_as_none() {
        let kept = merge(&[], vec![cookie("sid", "1")], 100);
        let text = encode(&kept, 64 * 1024).unwrap();
        assert!(valid(&text, 64 * 1024));
        assert_eq!(decode(&text, 100), kept);
        assert!(decode("{\"other\":1}", 100).is_empty());
        assert!(!valid("[]", 64 * 1024));
        assert_eq!(encode(&[], 64 * 1024), None);
    }

    #[test]
    fn the_newest_fit_when_all_do_not() {
        let old = merge(&[], vec![cookie("old", &"x".repeat(200))], 100);
        let mut kept = merge(&old, vec![cookie("new", "1")], 200);
        kept.extend(old);
        let one = encode(&kept[..1], usize::MAX).unwrap().len();
        let text = encode(&kept, one).unwrap();
        assert_eq!(decode(&text, 200)[0].properties["Name"], "new");
        assert_eq!(decode(&text, 200).len(), 1);
    }
}
