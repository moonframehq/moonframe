//! The list's groups: rows under a heading for their status, category,
//! tracker, folder or the day they were added. The provider sends the
//! headings within the rows' virtual list, so the table stays virtual
//! whatever the library's size.

use {
    crate::{format, model::Torrent, words::words},
    moonframe_core::Data,
    std::cmp::Ordering,
};

words! {
    /// What rows can be grouped by, in the order the options list them.
    Grouping {
        Status = "status",
        Category = "category",
        Tracker = "tracker",
        Folder = "folder",
        Added = "added",
    }
}

/// A heading's row id is this and the group's key.
pub(crate) const PREFIX: &str = "group:";

impl Grouping {
    /// What the options call it.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Status => "Status",
            Self::Category => "Category",
            Self::Tracker => "Tracker",
            Self::Folder => "Folder",
            Self::Added => "Day added",
        }
    }

    /// The group `torrent` falls in.
    pub(crate) fn key(self, torrent: &Torrent) -> String {
        match self {
            Self::Status => torrent.look().0.to_owned(),
            Self::Category => torrent.category.clone(),
            Self::Tracker => format::tracker_name(&torrent.tracker),
            Self::Folder => {
                let path = torrent.save_path.trim_end_matches(['/', '\\']);
                if path.is_empty() && !torrent.save_path.is_empty() {
                    return "/".to_owned();
                }
                path.to_owned()
            },
            Self::Added => format::day(torrent.added),
        }
    }

    /// What the heading of the group `key` says.
    pub(crate) fn title(self, key: &str, today: &str, yesterday: &str) -> String {
        match (self, key) {
            (Self::Category, "") => "Uncategorized",
            (Self::Tracker, "") => "Trackerless",
            (Self::Folder | Self::Added, "") => "Unknown",
            (Self::Added, day) if day == today => "Today",
            (Self::Added, day) if day == yesterday => "Yesterday",
            (_, key) => key,
        }
        .to_owned()
    }

    /// Whether the group `a` comes before `b`: the newest day first, else in
    /// order with the empty group (Uncategorized, Trackerless) last.
    pub(crate) fn before(self, a: &str, b: &str) -> Ordering {
        if self == Self::Added {
            return b.cmp(a);
        }
        // The key itself breaks a tie in case, so groups keep their places.
        (a.is_empty(), a.to_lowercase())
            .cmp(&(b.is_empty(), b.to_lowercase()))
            .then_with(|| a.cmp(b))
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
        keys.sort_by(|a, b| Grouping::Category.before(a, b));
        assert_eq!(keys, ["Movies", "tv", ""]);
        let mut cased = vec!["tv", "TV", "Tv"];
        cased.sort_by(|a, b| Grouping::Category.before(a, b));
        assert_eq!(cased, ["TV", "Tv", "tv"], "a tie in case keeps one order");
        let mut days = vec!["2026-12-01", "2026-12-20", "2026-11-30"];
        days.sort_by(|a, b| Grouping::Added.before(a, b));
        assert_eq!(days, ["2026-12-20", "2026-12-01", "2026-11-30"]);
        assert_eq!(
            Grouping::Added.title("2026-12-20", "2026-12-20", "2026-12-19"),
            "Today"
        );
        assert_eq!(Grouping::Category.title("", "", ""), "Uncategorized");
    }

    #[test]
    fn folders_ignore_a_trailing_slash() {
        let torrent = Torrent {
            save_path: "/data/tv/".to_owned(),
            ..Torrent::default()
        };
        assert_eq!(Grouping::Folder.key(&torrent), "/data/tv");
    }
}
