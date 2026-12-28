//! The words jobs, reviews, runs and deliveries keep in their stored JSON and
//! show to clients. The catalog lists them too, and a test holds the two equal.
use super::{V, text};

/// A state, kept in a record as one word.
pub(super) trait Word: Copy + 'static {
    const ALL: &'static [Self];

    fn as_str(self) -> &'static str;

    fn parse(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|w| w.as_str() == word)
    }

    /// The word under `key` in a record, if it is one of these.
    fn read(record: &V, key: &str) -> Option<Self> {
        Self::parse(text(record, key))
    }
}

/// Declares an enum with the word each variant is stored and shown as. It
/// compares with stored JSON, so `job["state"] == JobState::Active` works.
macro_rules! words {
    ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $word:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(super) enum $name {
            $($(#[$doc])* $variant,)+
        }

        impl Word for $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)+
                }
            }
        }

        impl From<$name> for V {
            fn from(word: $name) -> V {
                word.as_str().into()
            }
        }

        impl PartialEq<$name> for V {
            fn eq(&self, word: &$name) -> bool {
                self == word.as_str()
            }
        }
    };
}

words! {
    JobState {
        // keep-sorted start
        Active = "active",
        /// Its conversation was revoked: it needs a new target.
        Attention = "attention",
        /// Kept for a while, so that clients can see it go.
        Deleted = "deleted",
        /// It has no run left.
        Disarmed = "disarmed",
        Expired = "expired",
        Paused = "paused",
        // keep-sorted end
    }
}

words! {
    ReviewStatus {
        // keep-sorted start
        Approved = "approved",
        Declined = "declined",
        Expired = "expired",
        Pending = "pending",
        /// Its job changed since, or its plan no longer holds.
        Stale = "stale",
        // keep-sorted end
    }
}

words! {
    /// What a review asks to do.
    Operation {
        // keep-sorted start
        Create = "create",
        Delete = "delete",
        Edit = "edit",
        Pause = "pause",
        Resume = "resume",
        RunNow = "run_now",
        // keep-sorted end
    }
}

words! {
    /// How a run went. The catalog has more, which no run here ends in.
    RunState {
        // keep-sorted start
        Changed = "changed",
        Failed = "failed",
        Unchanged = "unchanged",
        // keep-sorted end
    }
}

words! {
    DeliveryState {
        // keep-sorted start
        /// The receiver took the lease's delivery.
        Accepted = "accepted",
        /// It may be submitted from here on.
        Authorized = "authorized",
        Blocked = "blocked",
        Canceled = "canceled",
        /// Leased to a receiver.
        Claimed = "claimed",
        Completed = "completed",
        Expired = "expired",
        Failed = "failed",
        Pending = "pending",
        Started = "started",
        /// Submitted, perhaps: its conversation is held until someone looks.
        Unknown = "unknown",
        // keep-sorted end
    }
}

words! {
    /// Whether a plugin's job has a time to come. The user pausing it, or the
    /// plugin gone, is kept beside this.
    PluginJobState {
        // keep-sorted start
        Active = "active",
        /// The plugin took it back while it was paused, which is remembered.
        Canceled = "canceled",
        /// The user deleted it: asked for again unchanged, it stays gone.
        Deleted = "deleted",
        /// It had one time, which came.
        Done = "done",
        // keep-sorted end
    }
}

words! {
    PluginRunState {
        // keep-sorted start
        Done = "done",
        /// Given up on.
        Failed = "failed",
        /// Told to the plugin, which has not ended it.
        Running = "running",
        /// Tried again later.
        Waiting = "waiting",
        // keep-sorted end
    }
}

impl DeliveryState {
    /// Nothing was submitted, so it can still be withdrawn or tried again.
    pub(super) fn before_dispatch(self) -> bool {
        matches!(self, Self::Pending | Self::Claimed | Self::Accepted)
    }

    pub(super) fn in_flight(self) -> bool {
        matches!(self, Self::Authorized | Self::Started)
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        anyhow::{Context, Result},
        std::collections::BTreeSet,
    };

    /// Every list of words the catalog gives a property called `key`.
    fn lists<'a>(schema: &'a V, key: &str, found: &mut Vec<BTreeSet<&'a str>>) {
        match schema {
            V::Array(items) => items.iter().for_each(|v| lists(v, key, found)),
            V::Object(fields) => {
                for (name, value) in fields {
                    if name == key
                        && let Some(words) = value["enum"].as_array()
                    {
                        found.push(words.iter().filter_map(V::as_str).collect());
                    }
                    lists(value, key, found);
                }
            },
            _ => {},
        }
    }

    fn words<T: Word>() -> BTreeSet<&'static str> {
        T::ALL.iter().map(|w| w.as_str()).collect()
    }

    #[test]
    fn the_enums_name_what_the_catalog_lists() -> Result<()> {
        let catalog: V = serde_json::from_str(include_str!("../catalog.json"))?;
        let listed = |key: &str| {
            let mut found = vec![];
            lists(&catalog, key, &mut found);
            found
        };
        assert!(listed("state").contains(&words::<JobState>()));
        assert!(listed("state").contains(&words::<DeliveryState>()));
        assert!(listed("status").contains(&words::<ReviewStatus>()));
        assert!(listed("operation").contains(&words::<Operation>()));
        let runs = listed("state")
            .into_iter()
            .find(|words| words.contains("unchanged"))
            .context("no run states")?;
        assert!(words::<RunState>().is_subset(&runs));
        Ok(())
    }

    #[test]
    fn a_record_reads_only_the_words_it_may_hold() {
        let record = serde_json::json!({"state":"paused","other":"Paused"});
        assert_eq!(JobState::read(&record, "state"), Some(JobState::Paused));
        assert_eq!(JobState::read(&record, "other"), None);
        assert_eq!(JobState::read(&record, "missing"), None);
        assert!(record["state"] == JobState::Paused);
        assert!(record["missing"] != JobState::Paused);
    }
}
