//! The torrent list's columns, and how each one sorts.

use {
    crate::{format, model::Torrent, words::words},
    std::cmp::Ordering,
};

words! {
    /// A column a row can show and the list can sort by, in the order the
    /// options list them; `Name` is always shown first.
    Column {
        Name = "name",
        Size = "size",
        Progress = "progress",
        Status = "status",
        Tracker = "tracker",
        Seeds = "seeds",
        Peers = "peers",
        Down = "down",
        Up = "up",
        Ratio = "ratio",
        Eta = "eta",
        Added = "added",
        Completed = "completed",
        Seeded = "seeded",
        Category = "category",
        Tags = "tags",
        SavePath = "save_path",
        Queue = "queue",
        Availability = "availability",
        RatioLimit = "ratio_limit",
        Uploaded = "uploaded",
        Downloaded = "downloaded",
    }
}

/// A sort: the column and whether it runs the other way.
pub(crate) type Sort = (Column, bool);

impl Column {
    /// Whether its first sort goes up: text columns read best from A,
    /// numbers biggest first.
    pub(crate) const fn ascending(self) -> bool {
        matches!(
            self,
            Self::Name
                | Self::Status
                | Self::Tracker
                | Self::Eta
                | Self::Category
                | Self::Tags
                | Self::SavePath
                | Self::Queue
        )
    }

    pub(crate) fn compare(self, a: &Torrent, b: &Torrent) -> Ordering {
        match self {
            Self::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Self::Size => a.size.cmp(&b.size),
            Self::Progress => a.progress.total_cmp(&b.progress),
            Self::Status => a.look().0.cmp(b.look().0),
            Self::Tracker => {
                format::tracker_name(&a.tracker).cmp(&format::tracker_name(&b.tracker))
            },
            Self::Seeds => a.seeds.cmp(&b.seeds),
            Self::Peers => a.peers.cmp(&b.peers),
            Self::Down => a.down.cmp(&b.down),
            Self::Up => a.up.cmp(&b.up),
            Self::Ratio => a.ratio.total_cmp(&b.ratio),
            Self::Eta => a.eta.cmp(&b.eta),
            Self::Added => a.added.cmp(&b.added),
            Self::Completed => a.completed.cmp(&b.completed),
            Self::Seeded => a.seeding_time.cmp(&b.seeding_time),
            Self::Category => a.category.cmp(&b.category),
            Self::Tags => a.tags.cmp(&b.tags),
            Self::SavePath => a.save_path.cmp(&b.save_path),
            // Queued first, in their places; the rest after.
            Self::Queue => (a.queue == 0, a.queue).cmp(&(b.queue == 0, b.queue)),
            Self::Availability => a.availability.total_cmp(&b.availability),
            Self::RatioLimit => a.ratio_limit.total_cmp(&b.ratio_limit),
            Self::Uploaded => a.uploaded.cmp(&b.uploaded),
            Self::Downloaded => a.downloaded.cmp(&b.downloaded),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_column_has_a_word_of_its_own() {
        for &column in Column::ALL {
            assert_eq!(Column::parse(column.word()), Some(column));
        }
        assert_eq!(Column::parse("bogus"), None);
    }
}
