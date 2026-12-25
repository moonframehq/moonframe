//! The words the operation journals keep in their `state` and `kind`
//! columns. Each enum lists what its tables' CHECK allows, so a misspelled
//! state fails to compile instead of failing a write to someone's mail.

use {
    rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef},
    serde::{Serialize, Serializer},
    std::fmt,
};

/// Declares an enum with the word each variant is stored and shown as.
macro_rules! words {
    ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $word:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$doc])* $variant,)+
        }

        impl $name {
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$variant),+];

            /// The word the archive stores and the views show.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                Ok(self.as_str().into())
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                match value.as_str()? {
                    $($word => Ok(Self::$variant),)+
                    other => Err(FromSqlError::Other(
                        format!("unknown {} {other:?}", stringify!($name)).into(),
                    )),
                }
            }
        }
    };
}

words! {
    /// Where a queued move, copy or folder change stands.
    OperationState {
        // keep-sorted start
        /// Withdrawn before anything was sent.
        Cancelled = "cancelled",
        /// A person looked at an `Unknown` outcome and let it go.
        Dismissed = "dismissed",
        /// The server acknowledged it.
        Done = "done",
        /// The server refused it, or nothing was sent.
        Failed = "failed",
        Queued = "queued",
        /// Claimed: a command may be on its way to the server.
        Running = "running",
        /// Sent, but the answer was lost. Never retried by itself.
        Unknown = "unknown",
        // keep-sorted end
    }
}

words! {
    /// Where a permanent deletion on the server stands. Draft uploads, listed
    /// beside them, are only ever `Unknown` or `Unsupported`.
    DeletionState {
        // keep-sorted start
        /// A person looked at the outcome and let it go.
        Dismissed = "dismissed",
        Done = "done",
        Queued = "queued",
        /// The message left the confirmed folder, so it was not deleted.
        Stale = "stale",
        /// Claimed: until the server answers, it may or may not be gone.
        Unknown = "unknown",
        /// The server cannot, or will not, do it.
        Unsupported = "unsupported",
        // keep-sorted end
    }
}

words! {
    /// Where a keyword or label change stands. One the server took is gone.
    KeywordState {
        // keep-sorted start
        /// Refused, and kept until a person retries or discards it.
        Blocked = "blocked",
        Queued = "queued",
        // keep-sorted end
    }
}

words! {
    /// What a transfer does with the original.
    TransferKind {
        // keep-sorted start
        /// Always keeps the source.
        Copy = "copy",
        /// Removes the source once the server acknowledged the move.
        Move = "move",
        // keep-sorted end
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::{Archive, Result},
        std::collections::BTreeSet,
    };

    /// The words the CHECK on `column` of `table` allows, in the schema a
    /// new archive ends up with.
    fn allowed(archive: &Archive, table: &str, column: &str) -> Result<BTreeSet<String>> {
        let sql: String = archive.connection.query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name=?1",
            [table],
            |row| row.get(0),
        )?;
        let (_, rest) = sql.split_once(&format!("CHECK({column} IN (")).unwrap();
        let (list, _) = rest.split_once(')').unwrap();
        Ok(list
            .split(',')
            .map(|word| word.trim().trim_matches('\'').to_owned())
            .collect())
    }

    #[test]
    fn the_enums_name_exactly_what_the_tables_allow() -> Result<()> {
        fn words<T: fmt::Display>(all: &[T]) -> BTreeSet<String> {
            all.iter().map(T::to_string).collect()
        }
        let dir = tempfile::tempdir()?;
        let archive = Archive::open(dir.path())?;
        let check = |table, column| allowed(&archive, table, column);
        let operation = words(OperationState::ALL);
        assert_eq!(check("move_operations", "state")?, operation);
        assert_eq!(check("folder_operations", "state")?, operation);
        assert_eq!(check("move_operations", "kind")?, words(TransferKind::ALL));
        assert_eq!(
            check("keyword_operations", "state")?,
            words(KeywordState::ALL)
        );
        let deletion = words(DeletionState::ALL);
        assert_eq!(check("expunge_operations", "state")?, deletion);
        // These two only ever hold some of them.
        assert!(check("graph_draft_cleanups", "state")?.is_subset(&deletion));
        assert!(check("draft_uploads", "state")?.is_subset(&deletion));
        Ok(())
    }

    #[test]
    fn an_unknown_word_is_an_error_not_a_guess() {
        assert_eq!(
            OperationState::column_result(ValueRef::Text(b"done")).unwrap(),
            OperationState::Done
        );
        assert!(OperationState::column_result(ValueRef::Text(b"Done")).is_err());
    }
}
