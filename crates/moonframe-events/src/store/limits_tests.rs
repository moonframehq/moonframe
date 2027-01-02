#![allow(clippy::unwrap_used)]

use super::*;

const NOW: i64 = 1_800_000_000;
const ANA: &str = "packages/ana/weather";

fn open(folder: &tempfile::TempDir) -> Store {
    Store::open(&folder.path().join("events.sqlite"), NOW).unwrap()
}

fn say(
    store: &mut Store,
    (owner, package): (&str, &str),
    name: &str,
    data: &str,
    now: i64,
) -> Result<i64, String> {
    let by = Publisher { owner, package };
    let stream = format!("{owner}/{name}");
    let published = store.publish(by, &stream, data, None, now)?;
    Ok(published.seq)
}

/// Bytes kept of `package`, as noted, after a look that they are right.
fn kept(store: &Store, package: &str) -> i64 {
    let sql =
        "SELECT coalesce(sum(bytes), 0), (SELECT coalesce(sum(length(CAST(e.data AS BLOB))), 0)
        FROM events e JOIN streams o ON o.name = e.stream WHERE o.package = ?1)
        FROM streams WHERE package = ?1";
    let (noted, real): (i64, i64) = store
        .0
        .query_row(sql, [package], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    assert_eq!(noted, real);
    noted
}

#[test]
fn the_mods_of_a_plugin_keep_so_much_together() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    // What this is about is not how safely each is written.
    store.0.pragma_update(None, "synchronous", "OFF").unwrap();
    say(&mut store, ("quiet", ANA), "one", "\"old\"", NOW).unwrap();
    say(
        &mut store,
        ("notes", "packages/bo/notes"),
        "saved",
        "1",
        NOW,
    )
    .unwrap();
    say(
        &mut store,
        ("notes", "packages/bo/notes"),
        "saved",
        "2",
        NOW,
    )
    .unwrap();
    let big = format!("\"{}\"", "x".repeat(60_000));
    // Six streams of two mods, each within what a stream may keep.
    let mut most = 0;
    for n in 0..360_i64 {
        let owner = ["weather", "radar"][usize::try_from(n % 2).unwrap()];
        let stream = (n % 6).to_string();
        say(&mut store, (owner, ANA), &stream, &big, NOW + n).unwrap();
        most = most.max(kept(&store, ANA));
    }
    assert!(most <= MAX_THEIR_BYTES, "{most}");
    assert!(most > LEFT_BYTES, "{most}");
    // The newest of a stream stays, however old, and what another keeps.
    let (event, _) = store.latest("quiet/one").unwrap().unwrap();
    assert_eq!(event.data, "old");
    assert_eq!(kept(&store, "packages/bo/notes"), 2);
}

#[test]
fn the_mods_of_a_plugin_have_so_many_streams_together() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    for n in 0..MAX_THEIRS {
        let owner = format!("mod-{}", n % 4);
        say(&mut store, (&owner, ANA), &n.to_string(), "1", NOW).unwrap();
    }
    assert!(say(&mut store, ("mod-9", ANA), "more", "1", NOW).is_err());
    // Not in the way of one it has, of another's, nor of the user's own mods.
    say(&mut store, ("mod-0", ANA), "0", "1", NOW).unwrap();
    say(&mut store, ("notes", "packages/bo/notes"), "a", "1", NOW).unwrap();
    say(&mut store, ("mine", ""), "a", "1", NOW).unwrap();
    // One unused for long makes room.
    let later = NOW + MAX_AGE + 1;
    say(&mut store, ("mod-9", ANA), "more", "1", later).unwrap();
}

#[test]
fn a_plugin_that_takes_the_streams_of_another_needs_room_for_them() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let all: Vec<_> = (0..=MAX_THEIRS)
        .map(|n| (format!("mod-{}", n % 4), n.to_string()))
        .collect();
    for (owner, name) in &all {
        // Of two plugins, as one may not have so many.
        let old = ["packages/old/a", "packages/old/b"][name.len() - 1];
        say(&mut store, (owner, old), name, "1", NOW).unwrap();
    }
    let (last, others) = all.split_last().unwrap();
    for (owner, name) in others {
        say(&mut store, (owner, ANA), name, "2", NOW).unwrap();
    }
    assert!(say(&mut store, (&last.0, ANA), &last.1, "2", NOW).is_err());
    // It goes on with those it has.
    say(&mut store, ("mod-0", ANA), "0", "3", NOW).unwrap();
}

#[test]
fn a_plugin_gone_for_long_leaves_nothing_but_its_numbers() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    for name in ["followed", "alone"] {
        say(&mut store, ("weather", ANA), name, "1", NOW).unwrap();
    }
    say(&mut store, ("notes", "packages/bo/notes"), "a", "1", NOW).unwrap();
    say(&mut store, ("mine", ""), "a", "1", NOW).unwrap();
    store
        .follow("dash", "dash", "weather/followed", false, true, NOW)
        .unwrap();
    let on = |package: &str| package != ANA;
    // Missed for the first time long after its last event: that starts it.
    let missed = NOW + 100 * DAY;
    store.sweep(on, missed).unwrap();
    store.sweep(on, missed + GONE_AGE).unwrap();
    assert_eq!(store.streams().unwrap().len(), 4);
    // Back in between, it starts over.
    store.sweep(|_| true, missed + GONE_AGE).unwrap();
    store.sweep(on, missed + GONE_AGE + DAY).unwrap();
    assert_eq!(kept(&store, ANA), 2);

    let end = missed + 2 * GONE_AGE + 2 * DAY;
    store.sweep(on, end).unwrap();
    assert_eq!(kept(&store, ANA), 0);
    let left = store.streams().unwrap();
    let left: Vec<_> = left.keys().map(String::as_str).collect();
    assert_eq!(left, ["mine/a", "notes/a", "weather/followed"]);
    // Back at last, who follows hears it: the numbers went on.
    assert_eq!(
        say(&mut store, ("weather", ANA), "followed", "2", end),
        Ok(2)
    );
    store.sweep(on, end).unwrap();
    assert!(store.latest("weather/followed").unwrap().is_some());
}

#[test]
fn the_mods_of_a_plugin_follow_so_many_streams_together() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let mut follow = |owner: &str, stream: &str| {
        store.follow(owner, owner, &format!("weather/{stream}"), false, true, NOW)
    };
    for n in 0..MAX_THEIR_FOLLOWS {
        let owner = format!("mod-{} (packages/ana/dash)", n % 8);
        follow(&owner, &n.to_string()).unwrap();
    }
    assert!(follow("mod-9 (packages/ana/dash)", "more").is_err());
    // It has its place in one it follows, and nobody else is held up.
    follow("mod-0 (packages/ana/dash)", "0").unwrap();
    follow("mod-9 (packages/bo/ana/dash)", "more").unwrap();
    follow("mine", "more").unwrap();
}
