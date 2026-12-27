//! Where a wiki run stands, as the runs file and the views spell it.

use {
    serde::{Deserialize, Serialize},
    std::fmt,
};

/// Where a run stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::provider) enum Status {
    // keep-sorted start
    /// Decided by the person, or nothing in it to decide.
    Accepted,
    /// It changed nothing, so no list shows it.
    Dropped,
    /// Cut short before it wrote anything.
    Interrupted,
    /// Taken back instead of accepted.
    Rejected,
    /// Ended, waiting on the person.
    Review,
    /// The agent is at work.
    #[default]
    Running,
    /// Accepted, then taken back.
    Undone,
    // keep-sorted end
    /// A word another version of the app wrote. Without this one unknown
    /// word would fail the whole file, and every run in it would be lost.
    #[serde(other)]
    Unknown,
}

impl Status {
    /// Whether the run still waits on its agent or the person.
    pub(super) fn open(self) -> bool {
        matches!(self, Self::Review | Self::Running)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Accepted => "accepted",
            Self::Dropped => "dropped",
            Self::Interrupted => "interrupted",
            Self::Rejected => "rejected",
            Self::Review => "review",
            Self::Running => "running",
            Self::Undone => "undone",
            Self::Unknown => "unknown",
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::Status;

    #[test]
    fn a_word_from_another_version_does_not_lose_the_other_runs() {
        let read: Vec<Status> =
            serde_json::from_str(r#"["review", "postponed", "accepted"]"#).unwrap();
        assert_eq!(read, [Status::Review, Status::Unknown, Status::Accepted]);
    }

    #[test]
    fn it_is_shown_as_it_is_kept() {
        for status in [
            Status::Accepted,
            Status::Dropped,
            Status::Interrupted,
            Status::Rejected,
            Status::Review,
            Status::Running,
            Status::Undone,
            Status::Unknown,
        ] {
            assert_eq!(serde_json::json!(status), status.to_string());
        }
    }
}
