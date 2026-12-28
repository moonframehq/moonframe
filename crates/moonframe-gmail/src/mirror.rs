//! The mail kept here: a folder with Moonmail's archive and search index.

use {
    crate::server::Server,
    moonmail_core::{
        BlobStore as _, IndexChange, MailDetail, MailQuery, MailRepository as _, MailSummary,
        MessageId, SearchIndex as _,
    },
    moonmail_network::{
        Error as NetworkError, IncomingMail as _, LoginSecret, SyncError, synchronize_cancellable,
    },
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, FileBlobs},
    std::{
        fs, io,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

/// Whose mail is in the folder.
const OWNER: &str = "owner";
/// Says that the user wanted the folder gone, until it is.
const GOING: &str = "going";
const INDEX: &str = "search.sqlite3";
/// How many messages are made searchable at once.
const BATCH: usize = 100;
/// How often a sync says how far it is, and makes what came searchable.
const TELL: Duration = Duration::from_secs(2);

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    // keep-sorted start
    #[error("the mail kept here can't be read or written: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Network(#[from] NetworkError),
    #[error("Gmail hides All Mail: in Gmail's settings, under Labels, tick “Show in IMAP” for it")]
    NoAllMail,
    #[error("there is no message with this id")]
    NoMessage,
    #[error("this mail is of another account")]
    Owner,
    #[error("{0}")]
    Query(#[from] moonmail_search::QueryError),
    #[error(transparent)]
    Search(#[from] moonmail_search::Error),
    #[error(transparent)]
    Store(#[from] moonmail_store::Error),
    // keep-sorted end
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

impl From<moonmail_store::SearchError<moonmail_search::Error>> for Error {
    fn from(error: moonmail_store::SearchError<moonmail_search::Error>) -> Self {
        match error {
            moonmail_store::SearchError::Index(error) => Self::Search(error),
            moonmail_store::SearchError::Store(error) => Self::Store(error),
        }
    }
}

impl Error {
    pub fn cancelled(&self) -> bool {
        matches!(self, Self::Network(NetworkError::Cancelled))
    }

    pub fn refused(&self) -> bool {
        matches!(self, Self::Network(NetworkError::LoginRejected))
    }
}

/// What a search found, the newest first.
pub(crate) struct Found {
    pub rows: Vec<MailSummary>,
    pub more: bool,
}

pub(crate) struct Mirror {
    root: PathBuf,
}

impl Mirror {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Makes the folder ready for the mail of `email`: another account's is
    /// deleted first.
    pub fn open(&self, email: &str) -> Result<()> {
        let owner = fs::read_to_string(self.root.join(OWNER)).ok();
        if self.root.exists() && (owner.as_deref() != Some(email) || self.is_going()) {
            self.delete()?;
        }
        private_dir(&self.root)?;
        fs::write(self.root.join(OWNER), email)?;
        Ok(())
    }

    /// Deletes all of it. What is left by a failure goes the next time, as
    /// [`Self::is_going`] says.
    pub fn delete(&self) -> Result<()> {
        if !self.root.exists() {
            return Ok(());
        }
        fs::write(self.root.join(GOING), "")?;
        // The marker is the last to go.
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if entry.file_name() == GOING {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        fs::remove_dir_all(&self.root)?;
        Ok(())
    }

    pub fn exists(&self) -> bool {
        self.root.exists()
    }

    fn is_going(&self) -> bool {
        self.root.join(GOING).exists()
    }

    /// Downloads what is new on the server, the newest first, and takes off
    /// what is gone there. What came stays when it is interrupted, and the
    /// next sync goes on from there. `progress` hears how many are kept.
    pub fn sync(
        &self,
        server: &Server,
        email: &str,
        secret: &LoginSecret,
        mut progress: impl FnMut(u64),
        cancelled: impl Fn() -> bool,
    ) -> Result<()> {
        let account = server.account(email)?;
        let mut incoming = server.connect(&account, secret)?;
        let mut archive = Archive::open(&self.root)?;
        let folders = incoming.folders()?;
        if !folders.iter().any(|folder| server.keeps(folder)) {
            return Err(Error::NoAllMail);
        }
        // A folder is listed once: Moonmail's sync leaves this choice alone.
        archive.discover_mailboxes(
            email,
            folders
                .iter()
                .map(|folder| (folder.name.as_str(), server.keeps(folder))),
        )?;
        let mut indexer = Indexer::open(&self.root)?;
        let mut told = Instant::now();
        // Said between two messages, when no transaction is open.
        let heard = |_: String| {
            if told.elapsed() < TELL {
                return;
            }
            match indexer.catch_up(&cancelled) {
                Ok(total) => progress(total),
                Err(error) => tracing::warn!("gmail: not searchable yet: {error}"),
            }
            told = Instant::now();
        };
        let synced = synchronize_cancellable(
            &mut incoming,
            &account,
            &mut archive,
            &FileBlobs::new(&self.root),
            heard,
            &cancelled,
        );
        let total = indexer.catch_up(&cancelled)?;
        progress(total);
        match synced {
            // Messages over 64 MiB, which Gmail itself does not take.
            Ok(()) | Err(SyncError::Incomplete(_)) => Ok(()),
            Err(error) => Err(NetworkError::from(error).into()),
        }
    }

    pub fn total(&self) -> Result<u64> {
        Ok(Archive::open_read_only(&self.root)?.total()?)
    }

    /// How much room it takes. Slow: it looks at every file.
    pub fn bytes(&self) -> u64 {
        bytes(&self.root)
    }

    pub fn search(&self, email: &str, text: &str, limit: usize) -> Result<Found> {
        let predicate = moonmail_search::parse_query(text)?;
        let mut archive = Archive::open_read_only_searchable(&self.root)?;
        let index = SqliteIndex::open_read_only(self.root.join(INDEX))?;
        archive.prepare_predicate(&index, &predicate)?;
        let query = MailQuery {
            account: Some(email.to_owned()),
            search_matches: true,
            ..MailQuery::default()
        };
        let page = archive.page(&query, limit)?;
        Ok(Found {
            more: page.next.is_some(),
            rows: page.rows,
        })
    }

    /// A message, and the names of the files in it.
    pub fn message(&self, email: &str, id: u64) -> Result<(MailDetail, Vec<String>)> {
        let id = MessageId(id);
        let archive = Archive::open_read_only(&self.root)?;
        // One deleted in Gmail is not told, though its file may be here still.
        if archive.live_summary(id)?.is_none() {
            return Err(Error::NoMessage);
        }
        if archive.message_account(id)? != email {
            return Err(Error::Owner);
        }
        let detail = archive.detail(id)?;
        let files = FileBlobs::new(&self.root)
            .get(&detail.blob)
            .ok()
            .and_then(|raw| moonmail_mime::attachment_filenames(&raw).ok())
            .unwrap_or_default();
        Ok((detail, files))
    }
}

/// Makes the messages that came searchable, with connections of its own.
struct Indexer {
    archive: Archive,
    blobs: FileBlobs,
    index: SqliteIndex,
}

impl Indexer {
    fn open(root: &Path) -> Result<Self> {
        let archive = Archive::open(root)?;
        let path = root.join(INDEX);
        if !path.exists() {
            archive.reset_index()?;
        }
        Ok(Self {
            archive,
            blobs: FileBlobs::new(root),
            index: SqliteIndex::open(path)?,
        })
    }

    /// Answers how many messages are kept.
    fn catch_up(&mut self, cancelled: &impl Fn() -> bool) -> Result<u64> {
        while !cancelled() && self.batch()? {}
        Ok(self.archive.total()?)
    }

    fn batch(&mut self) -> Result<bool> {
        let mut work = self.archive.index_work(BATCH)?;
        let Some(last) = work.last().map(|entry| entry.sequence) else {
            return Ok(false);
        };
        for entry in &mut work {
            // A message whose files have no readable names is still found by
            // its words.
            if let Ok(raw) = self.blobs.get(&entry.blob)
                && let Ok(names) = moonmail_mime::attachment_filenames(&raw)
            {
                entry.document.filenames = names.join("\n");
            }
        }
        let changes: Vec<_> = work
            .iter()
            .map(|entry| IndexChange::Upsert(entry.id, &entry.document))
            .collect();
        self.index.apply(&changes)?;
        self.archive.acknowledge_index(last)?;
        Ok(true)
    }
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

fn bytes(folder: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(folder) else {
        return 0;
    };
    let of = |entry: fs::DirEntry| match entry.metadata() {
        Ok(metadata) if metadata.is_dir() => bytes(&entry.path()),
        Ok(metadata) => metadata.len(),
        Err(_) => 0,
    };
    entries.flatten().map(of).sum()
}
