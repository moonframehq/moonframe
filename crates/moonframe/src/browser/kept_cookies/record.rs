//! The kept sign-ins as saved: each session cookie's properties, and when it
//! was first kept, so it is kept [`KEPT`] from then and no longer, however
//! often the store changes.

use {
    serde::{Deserialize, Serialize},
    std::collections::{BTreeMap, HashMap, HashSet},
};

/// How long a session cookie is kept from when it was first seen: 400 days,
/// in milliseconds (Chromium's cap on any cookie's life).
pub(super) const KEPT: u64 = 400 * 24 * 60 * 60 * 1000;

/// A cookie's properties, as Foundation names them (`Name`, `Value`,
/// `Domain`, `Path`, `Secure`, `HttpOnly`, `SameSite`, ...), all strings.
pub(super) type Properties = BTreeMap<String, String>;

/// One session cookie kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Kept {
    /// When it was first kept, in milliseconds since the Unix epoch.
    pub(super) since: u64,
    pub(super) properties: Properties,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    cookies: Vec<Kept>,
    #[serde(default)]
    forgotten: u64,
}

/// What is saved: the cookies kept, and when the user last had them all
/// forgotten (in milliseconds since the Unix epoch; 0 for never). Every instance
/// of the app reads that time before it saves, and saves no cookie it had
/// first seen by then, so one instance never brings back what the user had
/// another forget.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Saved {
    pub(super) kept: Vec<Kept>,
    pub(super) forgotten: u64,
}

/// Whether `kept` is to be saved and restored at `now`: still due, and
/// first seen after the user last had sign-ins `forgotten`.
fn keeps(kept: &Kept, forgotten: u64, now: u64) -> bool {
    due(kept, now) && kept.since > forgotten
}

/// What makes a cookie the same one: a site that sets a new value has
/// signed its reader in again, and that one is kept from then.
fn identity(properties: &Properties) -> [Option<&str>; 4] {
    ["Name", "Value", "Domain", "Path"].map(|key| properties.get(key).map(String::as_str))
}

/// Where a cookie lives: a site holds one cookie at a time there, whatever
/// its value.
fn slot(properties: &Properties) -> [Option<&str>; 3] {
    ["Name", "Domain", "Path"].map(|key| properties.get(key).map(String::as_str))
}

/// Each cookie of `list` by its slot, all its properties: a site that
/// makes a cookie `Secure` or `HttpOnly`, its value the same, changed it.
fn by_slot(list: &[Kept]) -> HashMap<[Option<&str>; 3], &Properties> {
    list.iter()
        .map(|kept| (slot(&kept.properties), &kept.properties))
        .collect()
}

/// What is to be saved when another instance of the app may have saved
/// since: what `disk` holds, with each cookie slot this instance changed
/// since it last saved (`base`) as it now has it (`ours`): a new value in
/// its place, a removed one gone. Slots it left alone keep what is saved,
/// another instance's sign-ins and newer values included.
pub(super) fn rebase(disk: &[Kept], base: &[Kept], ours: &[Kept]) -> Vec<Kept> {
    let changed = changed(base, ours);
    disk.iter()
        .filter(|kept| !changed.contains(&slot(&kept.properties)))
        .chain(
            ours.iter()
                .filter(|kept| changed.contains(&slot(&kept.properties))),
        )
        .cloned()
        .collect()
}

/// The cookie slots `ours` changed from `base`, any property of them.
fn changed<'a>(base: &'a [Kept], ours: &'a [Kept]) -> HashSet<[Option<&'a str>; 3]> {
    let (before, now) = (by_slot(base), by_slot(ours));
    before
        .keys()
        .chain(now.keys())
        .filter(|slot| before.get(*slot) != now.get(*slot))
        .copied()
        .collect()
}

/// What an instance counts as saved after a save of `ours` over `base`
/// left `stored`: each slot it changed as `ours` has it where the change
/// landed, and as `base` had it where it did not (a failed save, the size
/// limit), so that change is made again next time. Slots it left alone
/// stay as `base` had them, whatever another instance did to them, so it
/// never writes them back.
pub(super) fn advance(base: &[Kept], ours: &[Kept], stored: &[Kept]) -> Vec<Kept> {
    let changed = changed(base, ours);
    let (now, on_disk) = (by_slot(ours), by_slot(stored));
    let landed = |slot: &[Option<&str>; 3]| match now.get(slot) {
        Some(properties) => on_disk.get(slot) == Some(properties),
        None => !on_disk.contains_key(slot),
    };
    base.iter()
        .filter(|kept| {
            let slot = slot(&kept.properties);
            !changed.contains(&slot) || !landed(&slot)
        })
        .chain(ours.iter().filter(|kept| {
            let slot = slot(&kept.properties);
            changed.contains(&slot) && landed(&slot)
        }))
        .cloned()
        .collect()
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

/// Those of `kept` [`keeps`] keeps at `now`, as saved with `forgotten`,
/// within `limit` bytes: the ones kept longest go first when they do not
/// all fit, so a page that sets many new cookies never pushes out sign-ins
/// kept before it. `None` when there is nothing to save.
pub(super) fn encode(kept: &[Kept], forgotten: u64, now: u64, limit: usize) -> Option<String> {
    let mut cookies: Vec<&Kept> = kept
        .iter()
        .filter(|kept| keeps(kept, forgotten, now))
        .collect();
    cookies.sort_by_key(|kept| kept.since);
    // Each written once, as [`Record`] serializes: `{"cookies":[` and
    // `],"forgotten":N}` around them, commas between.
    let close = format!("],\"forgotten\":{forgotten}}}");
    let mut size = OPEN.len() + close.len();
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
    (!written.is_empty() || forgotten > 0).then(|| format!("{OPEN}{}{close}", written.join(",")))
}

/// A record's text before its cookies.
const OPEN: &str = "{\"cookies\":[";

/// What `text` saved, with only the cookies [`keeps`] keeps at `now`;
/// nothing when it cannot be read.
pub(super) fn decode(text: &str, now: u64) -> Saved {
    let Ok(record) = serde_json::from_str::<Record>(text) else {
        return Saved::default();
    };
    let forgotten = record.forgotten;
    Saved {
        kept: record
            .cookies
            .into_iter()
            .filter(|kept| keeps(kept, forgotten, now))
            .collect(),
        forgotten,
    }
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
        let text = encode(&first, 0, 100, 64 * 1024).unwrap();
        assert_eq!(decode(&text, 100 + KEPT - 1).kept, first);
        assert!(decode(&text, 100 + KEPT).kept.is_empty());
        let late = merge(&first, vec![cookie("sid", "1")], 100 + KEPT);
        assert_eq!(encode(&late, 0, 100 + KEPT, 64 * 1024), None, "nor saved");
    }

    /// A cookie still in the store past its time keeps that time through
    /// every later change, so it is never kept afresh.
    #[test]
    fn a_cookie_past_its_time_is_never_renewed() {
        let first = merge(&[], vec![cookie("sid", "1")], 100);
        let late = merge(&first, vec![cookie("sid", "1")], 100 + KEPT);
        let later = merge(&late, vec![cookie("sid", "1")], 200 + KEPT);
        assert_eq!(later[0].since, 100);
        assert_eq!(encode(&later, 0, 200 + KEPT, 64 * 1024), None);
    }

    #[test]
    fn a_record_is_written_as_serde_writes_it() {
        let kept = merge(&[], vec![cookie("sid", "1"), cookie("pref", "dark")], 100);
        let whole = serde_json::to_string(&Record {
            cookies: kept.clone(),
            forgotten: 50,
        })
        .unwrap();
        assert_eq!(encode(&kept, 50, 100, usize::MAX).unwrap(), whole);
    }

    /// The user had sign-ins forgotten: a cookie first seen before then is
    /// never saved again, by whichever instance; one seen after is.
    #[test]
    fn a_cookie_seen_before_a_forget_is_never_saved_again() {
        let old = merge(&[], vec![cookie("sid", "1")], 100);
        let mut kept = merge(&old, vec![cookie("sid", "1"), cookie("new", "1")], 300);
        kept.sort_by_key(|kept| kept.since);
        let text = encode(&kept, 200, 300, 64 * 1024).unwrap();
        let saved = decode(&text, 300);
        assert_eq!(saved.forgotten, 200);
        assert_eq!(saved.kept.len(), 1);
        assert_eq!(saved.kept[0].properties["Name"], "new");
        let none = encode(&old, 200, 300, 64 * 1024).unwrap();
        assert!(
            decode(&none, 300).kept.is_empty(),
            "the time is saved alone"
        );
        assert_eq!(decode(&none, 300).forgotten, 200);
    }

    /// Two instances save in turn: each keeps the other's sign-ins, and
    /// drops only what it had and no longer has.
    #[test]
    fn an_instance_keeps_what_another_saved() {
        let mine = merge(&[], vec![cookie("sid", "1")], 100);
        let theirs = merge(&[], vec![cookie("other", "1")], 100);
        let disk: Vec<Kept> = mine.iter().chain(&theirs).cloned().collect();
        // This one signed out of `sid`, and in to `new`.
        let ours = merge(&mine, vec![cookie("new", "1")], 200);
        let saved = rebase(&disk, &mine, &ours);
        let names: Vec<&str> = saved
            .iter()
            .map(|kept| kept.properties["Name"].as_str())
            .collect();
        assert_eq!(names, ["other", "new"]);
    }

    /// Two instances restore `sid=A`; one rotates it to `B`, the other
    /// saves something else still holding `A`, then the first signs out:
    /// no value of `sid` is left to restore.
    #[test]
    fn a_sign_out_leaves_no_old_value_of_the_cookie() {
        let restored = merge(&[], vec![cookie("sid", "A")], 100);
        // The first rotates and saves.
        let first = merge(&restored, vec![cookie("sid", "B")], 200);
        let disk = rebase(&restored, &restored, &first);
        // The other, untouched `sid=A` and a new cookie, saves.
        let other = merge(&restored, vec![cookie("sid", "A"), cookie("x", "1")], 300);
        let disk = rebase(&disk, &restored, &other);
        let values: Vec<_> = disk
            .iter()
            .map(|kept| format!("{}={}", kept.properties["Name"], kept.properties["Value"]))
            .collect();
        assert_eq!(values, ["sid=B", "x=1"], "the other left `sid` alone");
        // The first signs out.
        let disk = rebase(&disk, &first, &[]);
        assert!(disk.iter().all(|kept| kept.properties["Name"] != "sid"));
    }

    /// A site makes a cookie `Secure`, its value the same: the saved one
    /// takes the flag.
    #[test]
    fn a_cookie_made_stricter_is_saved_stricter() {
        let plain = merge(&[], vec![cookie("sid", "A")], 100);
        let mut secure = cookie("sid", "A");
        secure.insert("Secure".to_owned(), "TRUE".to_owned());
        let stricter = merge(&plain, vec![secure], 200);
        assert_eq!(stricter[0].since, 100, "the same cookie, kept as long");
        let disk = rebase(&plain, &plain, &stricter);
        assert_eq!(
            disk[0].properties.get("Secure").map(String::as_str),
            Some("TRUE")
        );
    }

    #[test]
    fn a_record_reads_back_and_an_odd_one_reads_as_none() {
        let kept = merge(&[], vec![cookie("sid", "1")], 100);
        let text = encode(&kept, 0, 100, 64 * 1024).unwrap();
        assert!(valid(&text, 64 * 1024));
        assert_eq!(decode(&text, 100).kept, kept);
        assert!(decode("{\"other\":1}", 100).kept.is_empty());
        assert!(!valid("[]", 64 * 1024));
        assert_eq!(encode(&[], 0, 100, 64 * 1024), None);
    }

    /// A page that fills the store with cookies: merging and saving stay
    /// linear, and what is saved fits and reads back.
    #[test]
    fn a_stuffed_store_is_kept_within_the_limit() {
        let seen: Vec<_> = (0..3000).map(|n| cookie(&format!("c{n}"), "x")).collect();
        let first = merge(&[], seen.clone(), 100);
        let again = merge(&first, seen, 200);
        assert!(again.iter().all(|kept| kept.since == 100));
        let text = encode(&again, 0, 200, 64 * 1024).unwrap();
        assert!(text.len() <= 64 * 1024);
        assert!(valid(&text, 64 * 1024));
        assert!(!decode(&text, 200).kept.is_empty());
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
        let room = encode(&signed_in, 0, 200, usize::MAX).unwrap().len() + 300;
        let saved = decode(&encode(&kept, 0, 200, room).unwrap(), 200).kept;
        assert_eq!(saved[0].properties["Name"], "sid");
        assert_eq!(saved.len(), 2, "one newest fits beside it");
    }
}
