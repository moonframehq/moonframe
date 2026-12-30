//! Documents kept on a thread of their own, so neither merging nor saving
//! ever runs on the window's thread.

use {
    crate::{DocId, Document, Error, Limits},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        hash::{BuildHasher, RandomState},
        io,
        path::{Path, PathBuf},
        sync::mpsc::{self, Receiver, Sender},
        thread::{self, JoinHandle},
    },
};

#[cfg(feature = "provider")]
pub(crate) mod editing;

/// What the sync thread tells its owner. Called on the sync thread.
pub trait Events: Send + 'static {
    /// The documents a burst of commands changed, each once, after they were
    /// saved, to read what a view shows, and those it removed. This is where
    /// the window is woken, once per burst.
    fn changed(&mut self, docs: &[(&DocId, &Document)], removed: &[DocId]);

    /// A local edit's update, to send to the other copies.
    fn outgoing(&mut self, doc: &DocId, update: Vec<u8>);

    /// Another copy's update was refused (too large, too many operations, or
    /// not valid). The sender should be cut off.
    fn refused(&mut self, doc: &DocId, error: &Error);

    /// A document could not be saved or read back.
    fn failed(&mut self, doc: &DocId, error: &Error);
}

/// Work on a document, or what kept it from being read.
type Job = Box<dyn FnOnce(Result<&Document, &Error>) + Send>;

/// Which documents to remove, and what to tell of how many went.
type Removal = (
    Box<dyn Fn(&DocId) -> bool + Send>,
    Box<dyn FnOnce(Result<usize, Error>) + Send>,
);

enum Command {
    // keep-sorted start
    Apply(DocId, Vec<u8>),
    Edit(DocId, Job),
    #[cfg(feature = "provider")]
    Join(editing::Subscriber),
    Open(DocId),
    Read(DocId, Job),
    Remove(Removal),
    Stop,
    #[cfg(feature = "provider")]
    Submit(editing::Submission),
    // keep-sorted end
}

/// The handle to the sync thread. Dropping it saves and stops the thread.
pub struct Syncer {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Syncer {
    /// Starts the thread, keeping each document as `DIR/ID.loro`.
    pub fn start(dir: PathBuf, limits: Limits, events: impl Events) -> Result<Self, Error> {
        fs::create_dir_all(&dir).map_err(|source| Error::Io {
            path: dir.clone(),
            source,
        })?;
        let (commands, receiver) = mpsc::channel();
        let worker = Worker {
            dir,
            limits,
            events,
            docs: BTreeMap::new(),
            #[cfg(feature = "provider")]
            editors: editing::Editors::default(),
        };
        let thread = thread::Builder::new()
            .name("moonframe-sync".to_owned())
            .spawn(move || worker.run(&receiver))
            .map_err(|source| Error::Io {
                path: PathBuf::new(),
                source,
            })?;
        Ok(Self {
            commands,
            thread: Some(thread),
        })
    }

    /// The documents saved in `dir`, to open each as the app starts. Reads
    /// the folder, so never call it on the window's thread.
    pub fn saved(dir: &Path) -> Result<Vec<DocId>, Error> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(Error::Io {
                    path: dir.to_path_buf(),
                    source,
                });
            },
        };
        let mut ids: Vec<DocId> = entries
            .filter_map(|entry| {
                let name = entry.ok()?.file_name().into_string().ok()?;
                DocId::new(name.strip_suffix(".loro")?).ok()
            })
            .collect();
        ids.sort();
        Ok(ids)
    }

    /// Reads a document from disk, if it isn't yet, and announces it with the
    /// next burst's [`Events::changed`], to show what was saved.
    pub fn open(&self, doc: DocId) -> Result<(), Error> {
        self.send(Command::Open(doc))
    }

    /// Edits a document on the sync thread. What `edit` changed is committed
    /// as one change, saved, and handed to [`Events::outgoing`]. When the
    /// document can't be read, `edit` gets why, to answer whoever asked.
    pub fn edit(
        &self,
        doc: DocId,
        edit: impl FnOnce(Result<&Document, &Error>) + Send + 'static,
    ) -> Result<(), Error> {
        self.send(Command::Edit(doc, Box::new(edit)))
    }

    /// Removes the documents `which` picks, open or saved, from memory and
    /// from disk, after the commands sent before, and announces them with the
    /// burst's [`Events::changed`]. `done` hears how many, on the sync thread,
    /// or the first that could not be removed; one whose file stays is kept,
    /// so it shows as long as it would come back at launch.
    pub fn remove(
        &self,
        which: impl Fn(&DocId) -> bool + Send + 'static,
        done: impl FnOnce(Result<usize, Error>) + Send + 'static,
    ) -> Result<(), Error> {
        self.send(Command::Remove((Box::new(which), Box::new(done))))
    }

    /// Merges another copy's update into a document.
    pub fn apply(&self, doc: DocId, update: Vec<u8>) -> Result<(), Error> {
        self.send(Command::Apply(doc, update))
    }

    /// Reads a document on the sync thread; the answer comes back on the
    /// returned channel, so the caller never waits unless it chooses to.
    pub fn read<T: Send + 'static>(
        &self,
        doc: DocId,
        read: impl FnOnce(Result<&Document, &Error>) -> T + Send + 'static,
    ) -> Result<Receiver<T>, Error> {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Read(
            doc,
            Box::new(move |document| {
                let _ = reply.send(read(document));
            }),
        ))?;
        Ok(answer)
    }

    fn send(&self, command: Command) -> Result<(), Error> {
        self.commands.send(command).map_err(|_| Error::Stopped)
    }
}

impl Drop for Syncer {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a burst of commands did: documents changed, to save and announce,
/// and documents opened, only to announce.
#[derive(Default)]
struct Burst {
    changed: BTreeSet<DocId>,
    opened: BTreeSet<DocId>,
    removed: BTreeSet<DocId>,
}

struct Worker<E> {
    dir: PathBuf,
    limits: Limits,
    events: E,
    docs: BTreeMap<DocId, Document>,
    #[cfg(feature = "provider")]
    editors: editing::Editors,
}

impl<E: Events> Worker<E> {
    fn run(mut self, commands: &Receiver<Command>) {
        while let Ok(first) = commands.recv() {
            // Take the whole burst, so it is saved and announced once.
            let mut burst = Burst::default();
            let mut stop = self.handle(first, &mut burst);
            while !stop && let Ok(next) = commands.try_recv() {
                stop = self.handle(next, &mut burst);
            }
            for id in &burst.changed {
                if let Err(error) = self.save(id) {
                    self.events.failed(id, &error);
                }
            }
            let changed: Vec<(&DocId, &Document)> = burst
                .changed
                .union(&burst.opened)
                .filter_map(|id| Some((id, self.docs.get(id)?)))
                .collect();
            let removed: Vec<DocId> = burst.removed.into_iter().collect();
            if !changed.is_empty() || !removed.is_empty() {
                self.events.changed(&changed, &removed);
            }
            if stop {
                break;
            }
        }
    }

    fn handle(&mut self, command: Command, burst: &mut Burst) -> bool {
        let changed = &mut burst.changed;
        match command {
            #[cfg(feature = "provider")]
            Command::Join(sub) => {
                let doc = self.docs.get(&sub.doc);
                self.editors.join(sub, doc);
            },
            #[cfg(feature = "provider")]
            Command::Submit(submission) => {
                let id = submission.doc.clone();
                if self.editors.submit(submission, self.docs.get(&id)) {
                    changed.insert(id);
                }
            },
            Command::Open(id) => match self.document(&id) {
                Ok(_) => {
                    burst.opened.insert(id);
                },
                Err(error) => self.events.failed(&id, &error),
            },
            Command::Edit(id, edit) => {
                let document = match self.document(&id) {
                    Ok(document) => document,
                    Err(error) => {
                        edit(Err(&error));
                        self.events.failed(&id, &error);
                        return false;
                    },
                };
                let before = document.version();
                edit(Ok(document));
                document.commit();
                if document.version() != before {
                    match document.updates_since(&before) {
                        Ok(update) => {
                            #[cfg(feature = "provider")]
                            self.editors.broadcast(&id, &update, None);
                            self.events.outgoing(&id, update);
                        },
                        Err(error) => {
                            #[cfg(feature = "provider")]
                            self.editors.end(&id);
                            self.events.failed(&id, &error);
                        },
                    }
                    changed.insert(id);
                }
            },
            Command::Apply(id, update) => {
                let document = match self.document(&id) {
                    Ok(document) => document,
                    Err(error) => {
                        self.events.failed(&id, &error);
                        return false;
                    },
                };
                match document.apply(&update) {
                    Ok(true) => {
                        #[cfg(feature = "provider")]
                        self.editors.broadcast(&id, &update, None);
                        changed.insert(id);
                    },
                    Ok(false) => {},
                    Err(error) => self.events.refused(&id, &error),
                }
            },
            Command::Read(id, read) => match self.document(&id) {
                Ok(document) => read(Ok(document)),
                Err(error) => read(Err(&error)),
            },
            Command::Remove((which, done)) => {
                // Those open, which may not be saved yet, and those saved.
                let saved = match Syncer::saved(&self.dir) {
                    Ok(saved) => saved,
                    Err(error) => {
                        done(Err(error));
                        return false;
                    },
                };
                let mut ids: BTreeSet<DocId> = self.docs.keys().cloned().collect();
                ids.extend(saved);
                ids.retain(|id| which(id));
                let (mut removed, mut first) = (0, None);
                for id in ids {
                    let path = self.path(&id);
                    match fs::remove_file(&path) {
                        Ok(()) => {},
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {},
                        Err(source) => {
                            first.get_or_insert(Error::Io { path, source });
                            continue;
                        },
                    }
                    #[cfg(feature = "provider")]
                    self.editors.end(&id);
                    self.docs.remove(&id);
                    changed.remove(&id);
                    burst.opened.remove(&id);
                    burst.removed.insert(id);
                    removed += 1;
                }
                done(first.map_or(Ok(removed), Err));
            },
            Command::Stop => return true,
        }
        false
    }

    /// The document, read from disk the first time it is used. One that
    /// can't be read is tried again next time, and its file left as it is.
    fn document(&mut self, id: &DocId) -> Result<&Document, Error> {
        if !self.docs.contains_key(id) {
            let document = self.load(id)?;
            self.docs.insert(id.clone(), document);
        }
        self.docs.get(id).ok_or(Error::Stopped)
    }

    fn load(&self, id: &DocId) -> Result<Document, Error> {
        let path = self.path(id);
        match fs::read(&path) {
            Ok(bytes) => Document::open(fresh_peer(), &bytes, self.limits),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Document::new(fresh_peer(), self.limits)
            },
            Err(source) => Err(Error::Io { path, source }),
        }
    }

    /// Writes the whole document beside its file, then moves it over, so a
    /// crash leaves the old copy or the new, never half of one.
    fn save(&self, id: &DocId) -> Result<(), Error> {
        let Some(document) = self.docs.get(id) else {
            return Ok(());
        };
        let bytes = document.snapshot()?;
        let path = self.path(id);
        let partial = path.with_extension("loro.partial");
        write_then_rename(&partial, &path, &bytes).map_err(|source| Error::Io { path, source })
    }

    fn path(&self, id: &DocId) -> PathBuf {
        self.dir.join(format!("{id}.loro"))
    }
}

fn write_then_rename(partial: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(partial, bytes)?;
    fs::rename(partial, path)
}

/// A peer id for this copy of a document for this run. Never reused across
/// runs: an edit made after the last save and lost in a crash may already have
/// been sent, and writing again as that peer would clash with it.
pub(crate) fn fresh_peer() -> u64 {
    // Each `RandomState` is seeded at random; loro reserves `u64::MAX`.
    RandomState::new().hash_one(std::process::id()) & (u64::MAX >> 1)
}
