/// Why a document could not be opened, changed or saved.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("a document id is 1 to 200 of a-z, 0-9, '-', '_' and '.', not first: {0:?}")]
    BadId(String),
    #[error("not a valid update or snapshot: {0}")]
    Decode(String),
    #[error("could not export the document: {0}")]
    Encode(String),
    #[error("could not save or read {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("the sync thread has stopped")]
    Stopped,
    #[error("an update of {size} bytes is over the limit of {limit}")]
    TooLarge { size: usize, limit: usize },
    #[error("the document would hold {ops} operations, over the limit of {limit}")]
    TooManyOps { ops: usize, limit: usize },
    // keep-sorted end
}
