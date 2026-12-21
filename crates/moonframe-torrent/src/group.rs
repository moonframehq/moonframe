//! The list's groups: rows under a heading for their status, category,
//! tracker, folder or the day they were added. The provider sends the
//! headings within the rows' virtual list, so the table stays virtual
//! whatever the library's size.

use {
    crate::{format, model::Torrent},
    moonframe_core::Data,
};

/// What rows can be grouped by, in the order the options list them.
pub(crate) const KINDS: &[(&str, &str)] = &[
    ("status", "Status"),
    ("category", "Category"),
    ("tracker", "Tracker"),
    ("folder", "Folder"),
    ("added", "Day added"),
];

/// A heading's row id is this and the group's key.
pub(crate) const PREFIX: &str = "group:";

/// Whether `by` names a grouping.
pub(crate) fn known(by: &str) -> bool {
    KINDS.iter().any(|(id, _)| *id == by)
}

/// The group `torrent` falls in when grouped `by`.
pub(crate) fn key(torrent: &Torrent, by: &str) -> String {
    match by {
        "status" => torrent.look().0.to_owned(),
        "category" => torrent.category.clone(),
        "tracker" => format::tracker_name(&torrent.tracker),
        "folder" => {
            let path = torrent.save_path.trim_end_matches(['/', '\\']);
            if path.is_empty() && !torrent.save_path.is_empty() {
                "/".to_owned()
            } else {
                path.to_owned()
            }
        },
        "added" => format::day(torrent.added),
        _ => String::new(),
    }
}

/// What the heading of the group `key` says.
pub(crate) fn title(by: &str, key: &str, today: &str, yesterday: &str) -> String {
    match (by, key) {
        ("category", "") => "Uncategorized".to_owned(),
        ("tracker", "") => "Trackerless".to_owned(),
        ("folder" | "added", "") => "Unknown".to_owned(),
        ("added", day) if day == today => "Today".to_owned(),
        ("added", day) if day == yesterday => "Yesterday".to_owned(),
        (_, key) => key.to_owned(),
    }
}

/// Whether the group `a` comes before `b`: the newest day first, else in
/// order with the empty group (Uncategorized, Trackerless) last.
pub(crate) fn before(by: &str, a: &str, b: &str) -> std::cmp::Ordering {
    match by {
        "added" => b.cmp(a),
        // The key itself breaks a tie in case, so groups keep their places.
        _ => (a.is_empty(), a.to_lowercase())
            .cmp(&(b.is_empty(), b.to_lowercase()))
            .then_with(|| a.cmp(b)),
    }
}

/// A heading's cells: `{ id, group = true, title, count, size, collapsed }`.
pub(crate) fn heading(key: &str, title: String, count: usize, size: i64, collapsed: bool) -> Data {
    Data::map([
        ("id", format!("{PREFIX}{key}").into()),
        ("group", true.into()),
        ("name", title.into()),
        ("count", i64::try_from(count).unwrap_or(i64::MAX).into()),
        ("size", format::size(size).into()),
        ("collapsed", collapsed.into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_groups_go_last_and_days_newest_first() {
        let mut keys = vec!["tv", "", "Movies"];
        keys.sort_by(|a, b| before("category", a, b));
        assert_eq!(keys, ["Movies", "tv", ""]);
        let mut cased = vec!["tv", "TV", "Tv"];
        cased.sort_by(|a, b| before("category", a, b));
        assert_eq!(cased, ["TV", "Tv", "tv"], "a tie in case keeps one order");
        let mut days = vec!["2026-12-01", "2026-12-20", "2026-11-30"];
        days.sort_by(|a, b| before("added", a, b));
        assert_eq!(days, ["2026-12-20", "2026-12-01", "2026-11-30"]);
        assert_eq!(
            title("added", "2026-12-20", "2026-12-20", "2026-12-19"),
            "Today"
        );
        assert_eq!(title("category", "", "", ""), "Uncategorized");
    }

    #[test]
    fn folders_ignore_a_trailing_slash() {
        let torrent = Torrent {
            save_path: "/data/tv/".to_owned(),
            ..Torrent::default()
        };
        assert_eq!(key(&torrent, "folder"), "/data/tv");
    }
}
