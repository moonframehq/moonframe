//! A local model's files: fetched once, from Hugging Face, each pinned to a
//! commit and checked against its size and SHA-256, and resumed where a
//! download stopped. Each model has its own, fetched and deleted alone.

use {
    crate::Shared,
    sha2::{Digest, Sha256},
    std::{
        collections::BTreeSet,
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::Duration,
    },
};

/// Bytes asked for at once: what arrived of a stalled request is kept.
const PIECE: u64 = 32 << 20;
const PIECE_LIMIT: Duration = Duration::from_secs(600);
/// Failures in a row, with nothing new arriving, before giving up.
const TRIES: u32 = 5;

/// A file a model needs, downloaded once.
pub(crate) struct ModelFile {
    /// Its path below the models' folder, with `/`.
    pub(crate) path: String,
    /// Https, pinned to a commit, from a server that answers `Range`.
    pub(crate) url: String,
    pub(crate) size: u64,
    /// Lowercase hex.
    pub(crate) sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum State {
    Missing,
    Downloading,
    Ready,
    Failed(String),
}

struct Progress {
    state: State,
    done: u64,
}

/// Why a download ended before all was there.
#[derive(Debug, PartialEq)]
enum Ended {
    /// Nobody needs it any more.
    Stopped,
    Failed(String),
}

impl From<String> for Ended {
    fn from(problem: String) -> Self {
        Self::Failed(problem)
    }
}

/// The files in one folder, shared with the thread fetching them.
pub(crate) struct Models {
    dir: PathBuf,
    /// The model's own, in the folder.
    name: String,
    files: Vec<ModelFile>,
    progress: Shared<Progress>,
    /// The providers that asked for the download.
    askers: Mutex<BTreeSet<&'static str>>,
    /// Set once the last of them ends, so a download stops with it.
    stopped: AtomicBool,
}

impl Models {
    pub(crate) fn new(dir: PathBuf, name: &str, files: Vec<ModelFile>) -> Arc<Self> {
        let models = Self {
            dir,
            name: name.replace('/', "-"),
            files,
            progress: Shared::new(
                Progress {
                    state: State::Missing,
                    done: 0,
                }
                .into(),
            ),
            askers: Mutex::default(),
            stopped: AtomicBool::new(false),
        };
        models.look();
        Arc::new(models)
    }

    /// Looks at the files again: another app sharing the folder may have
    /// fetched or deleted them.
    pub(crate) fn look(&self) {
        // Looked at while held: a download or a deletion that ended between
        // the look and what it found would be undone.
        let mut progress = crate::lock(&self.progress);
        if progress.state == State::Downloading {
            return;
        }
        progress.done = self.there();
        let whole = self.files.iter().all(|file| self.whole(file));
        progress.state = match &progress.state {
            _ if whole => State::Ready,
            State::Ready => State::Missing,
            other => other.clone(),
        };
    }

    pub(crate) fn state(&self) -> State {
        crate::lock(&self.progress).state.clone()
    }

    pub(crate) fn ready(&self) -> bool {
        self.state() == State::Ready
    }

    /// Bytes there, of how many.
    pub(crate) fn amount(&self) -> (u64, u64) {
        let total = self.files.iter().map(|file| file.size).sum();
        (crate::lock(&self.progress).done, total)
    }

    /// Fetches what is missing for `who` on a thread of its own; nothing to
    /// do while it runs, or once all is there. `changed` runs as it ends.
    pub(crate) fn download(
        self: &Arc<Self>,
        who: &'static str,
        changed: impl FnOnce() + Send + 'static,
    ) {
        {
            let mut progress = crate::lock(&self.progress);
            if progress.state == State::Ready {
                return;
            }
            let mut askers = crate::lock(&self.askers);
            // One told to stop that has not yet goes on.
            self.stopped.store(false, Ordering::Release);
            if progress.state == State::Downloading {
                askers.insert(who);
                return;
            }
            *askers = BTreeSet::from([who]);
            progress.state = State::Downloading;
        }
        let models = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("voice-download".into())
            .spawn(move || {
                while !models.end(models.fetch_all()) {}
                changed();
            });
        if let Err(error) = spawned {
            crate::lock(&self.progress).state = State::Failed(error.to_string());
        }
    }

    /// Keeps how a download `ended`. False when it stopped but was asked for
    /// again since: it goes on.
    fn end(&self, ended: Result<(), Ended>) -> bool {
        let mut progress = crate::lock(&self.progress);
        progress.state = match ended {
            Ok(()) => State::Ready,
            Err(Ended::Stopped) if !self.stopped.load(Ordering::Acquire) => return false,
            Err(Ended::Stopped) => State::Missing,
            Err(Ended::Failed(error)) => {
                tracing::warn!(target: "moonframe::speech", "voice models: {error}");
                State::Failed(error)
            },
        };
        true
    }

    /// `who` no longer needs it: the download stops unless another does.
    pub(crate) fn stop(&self, who: &'static str) {
        let mut askers = crate::lock(&self.askers);
        if askers.remove(who) && askers.is_empty() {
            self.stopped.store(true, Ordering::Release);
        }
    }

    /// Deletes every file, whole or not. Only these: the folder may hold
    /// others.
    pub(crate) fn remove(&self) -> Result<(), String> {
        let mut progress = crate::lock(&self.progress);
        if progress.state == State::Downloading {
            return Err("The download is still running".into());
        }
        for file in &self.files {
            for path in [self.dir.join(&file.path), self.part(file)] {
                match fs::remove_file(&path) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(format!("Could not delete {}: {error}", path.display()));
                    },
                    _ => {},
                }
            }
        }
        progress.state = State::Missing;
        progress.done = 0;
        Ok(())
    }

    /// Only a checked download gets the file's own name, so a file of its
    /// size is the file.
    fn whole(&self, file: &ModelFile) -> bool {
        length(&self.dir.join(&file.path)) == file.size
    }

    fn part(&self, file: &ModelFile) -> PathBuf {
        self.dir
            .join(format!("{}.{}.part", file.path, &file.sha256[..8]))
    }

    /// The bytes on the disk.
    fn there(&self) -> u64 {
        let sizes = self.files.iter().map(|file| {
            if self.whole(file) {
                file.size
            } else {
                length(&self.part(file)).min(file.size)
            }
        });
        sizes.sum()
    }

    fn count(&self) {
        let done = self.there();
        crate::lock(&self.progress).done = done;
    }

    fn fetch_all(&self) -> Result<(), Ended> {
        let failed = |error: std::io::Error| format!("Could not keep the voice models: {error}");
        fs::create_dir_all(&self.dir).map_err(failed)?;
        // An app from before each model had a lock of its own holds this one
        // alone while it fetches; the others share it.
        let all = File::create(self.dir.join(".download.lock")).map_err(failed)?;
        all.lock_shared().map_err(failed)?;
        // Another app sharing the folder may be fetching the same model.
        let own = format!(".download-{}.lock", self.name);
        let own = File::create(self.dir.join(own)).map_err(failed)?;
        own.lock().map_err(failed)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(PIECE_LIMIT))
            .http_status_as_error(false)
            .build()
            .into();
        for file in &self.files {
            if !self.whole(file) {
                self.fetch(&agent, file)?;
            }
            self.count();
        }
        Ok(())
    }

    fn fetch(&self, agent: &ureq::Agent, file: &ModelFile) -> Result<(), Ended> {
        let failed = |error: std::io::Error| format!("Could not keep {}: {error}", file.path);
        let (path, part) = (self.dir.join(&file.path), self.part(file));
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let mut failures = 0;
        while length(&part) < file.size {
            let before = length(&part);
            let Err(error) = self.piece(agent, file, &part, before) else {
                failures = 0;
                continue;
            };
            if self.stopped.load(Ordering::Acquire) {
                return Err(Ended::Stopped);
            }
            failures = if length(&part) > before {
                0
            } else {
                failures + 1
            };
            if failures >= TRIES {
                return Err(format!("Could not download {}: {error}", file.path).into());
            }
            thread::sleep(Duration::from_secs(1 << failures));
        }
        if checksum(&part).map_err(failed)? != file.sha256 {
            fs::remove_file(&part).map_err(failed)?;
            return Err(format!("{} arrived damaged: try again", file.path).into());
        }
        fs::rename(&part, &path).map_err(failed)?;
        Ok(())
    }

    /// Appends the next piece of `file` to `part`, which holds `from` bytes.
    fn piece(
        &self,
        agent: &ureq::Agent,
        file: &ModelFile,
        part: &Path,
        from: u64,
    ) -> Result<(), String> {
        let to = (from + PIECE).min(file.size) - 1;
        let mut answer = agent
            .get(&file.url)
            .header("Range", format!("bytes={from}-{to}"))
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(|error| error.to_string())?;
        let status = answer.status();
        if !status.is_success() {
            return Err(format!("the server answered {status}"));
        }
        // 200: a server without ranges sends it all from the start.
        let partial = status.as_u16() == 206;
        let mut out = OpenOptions::new()
            .create(true)
            .write(true)
            .append(partial)
            .truncate(!partial)
            .open(part)
            .map_err(|error| error.to_string())?;
        let mut room = if partial {
            to + 1 - from
        } else {
            file.size
        };
        let mut body = answer.body_mut().with_config().limit(u64::MAX).reader();
        let mut buffer = vec![0; 1 << 16];
        let mut since = 0;
        loop {
            if self.stopped.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            let read = body.read(&mut buffer).map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            room = room
                .checked_sub(read as u64)
                .ok_or("it is longer than expected")?;
            out.write_all(&buffer[..read])
                .map_err(|error| error.to_string())?;
            since += read;
            if since > 1 << 21 {
                since = 0;
                self.count();
            }
        }
        if room > 0 {
            return Err("the connection ended early".into());
        }
        Ok(())
    }
}

fn length(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

fn checksum(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hash
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect());
        }
        hash.update(&buffer[..read]);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{
            io::{BufRead, BufReader},
            net::TcpListener,
        },
    };

    /// Serves `body`, cutting each connection after `cut` bytes, and says
    /// the ranges asked for.
    fn serve(body: Vec<u8>, cut: usize) -> (String, Shared<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let asked = Shared::<Vec<String>>::default();
        let ranges = Arc::clone(&asked);
        thread::spawn(move || {
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let mut range = String::new();
                for line in BufReader::new(socket.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_lowercase();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("range: bytes=") {
                        value.clone_into(&mut range);
                    }
                }
                let (from, to) = range.split_once('-').unwrap();
                let piece = &body[from.parse().unwrap()..=to.parse().unwrap()];
                ranges.lock().unwrap().push(range.clone());
                let _ = write!(
                    socket,
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    piece.len()
                );
                let _ = socket.write_all(&piece[..piece.len().min(cut)]);
            }
        });
        (url, asked)
    }

    fn file(url: String, body: &[u8], sha256: Option<String>) -> ModelFile {
        let sum = Sha256::digest(body)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        ModelFile {
            path: "a/model.bin".into(),
            url,
            size: body.len() as u64,
            sha256: sha256.unwrap_or(sum),
        }
    }

    #[test]
    fn a_broken_download_goes_on_where_it_stopped() {
        let body: Vec<u8> = (0..100_000u32).map(|n| (n * 7 % 251) as u8).collect();
        let (url, asked) = serve(body.clone(), 60_000);
        let dir = tempfile::tempdir().unwrap();
        let models = Models::new(dir.path().into(), "a", vec![file(url, &body, None)]);
        assert_eq!(models.state(), State::Missing);
        models.fetch_all().unwrap();
        assert_eq!(fs::read(dir.path().join("a/model.bin")).unwrap(), body);
        assert_eq!(*asked.lock().unwrap(), ["0-99999", "60000-99999"]);
        assert_eq!(models.amount(), (100_000, 100_000));
    }

    #[test]
    fn a_file_with_another_checksum_is_refused_and_not_kept() {
        let body = vec![1; 1000];
        let (url, _) = serve(body.clone(), usize::MAX);
        let dir = tempfile::tempdir().unwrap();
        let wrong = file(url, &body, Some("0".repeat(64)));
        let models = Models::new(dir.path().into(), "a", vec![wrong]);
        let ended = models.fetch_all().unwrap_err();
        assert!(matches!(ended, Ended::Failed(why) if why.contains("damaged")));
        models.count();
        assert_eq!(models.amount().0, 0);
    }

    #[test]
    fn a_download_stops_with_the_last_provider_that_asked() {
        // A server that never answers.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let models = Models::new(dir.path().into(), "a", vec![file(url, &[1; 1000], None)]);
        let stopped = || models.stopped.load(Ordering::Acquire);
        models.download("speech", || {});
        models.stop("voice");
        assert!(!stopped());
        models.download("voice", || {});
        models.stop("speech");
        assert!(!stopped());
        models.stop("voice");
        assert!(stopped());
        drop(listener);
    }

    #[test]
    fn a_model_does_not_wait_for_another_ones_download() {
        let body = vec![1; 1000];
        let (url, _) = serve(body.clone(), usize::MAX);
        let dir = tempfile::tempdir().unwrap();
        // Another is being fetched.
        let all = File::create(dir.path().join(".download.lock")).unwrap();
        all.lock_shared().unwrap();
        let other = File::create(dir.path().join(".download-large.lock")).unwrap();
        other.lock().unwrap();
        let small = Models::new(dir.path().into(), "a/small", vec![file(url, &body, None)]);
        let (sender, ended) = std::sync::mpsc::channel();
        small.download("speech", move || sender.send(()).unwrap());
        ended.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(small.ready());
    }

    #[test]
    fn a_download_asked_for_again_as_it_stops_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let missing = file(String::new(), &[1; 1000], None);
        let models = Models::new(dir.path().into(), "a", vec![missing]);
        crate::lock(&models.progress).state = State::Downloading;
        assert!(!models.end(Err(Ended::Stopped)));
        assert_eq!(models.state(), State::Downloading);
        models.stopped.store(true, Ordering::Release);
        assert!(models.end(Err(Ended::Stopped)));
        assert_eq!(models.state(), State::Missing);
    }

    #[test]
    fn a_look_waits_for_a_deletion_to_end() {
        let body = vec![1; 1000];
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("a")).unwrap();
        let path = dir.path().join("a/model.bin");
        fs::write(&path, &body).unwrap();
        let models = Models::new(dir.path().into(), "a", vec![file(
            String::new(),
            &body,
            None,
        )]);
        let mut deleting = crate::lock(&models.progress);
        let looking = Arc::clone(&models);
        let look = thread::spawn(move || looking.look());
        // Time to look at the files, were it not to wait.
        thread::sleep(Duration::from_millis(50));
        fs::remove_file(&path).unwrap();
        deleting.state = State::Missing;
        drop(deleting);
        look.join().unwrap();
        assert_eq!(models.state(), State::Missing);
    }

    #[test]
    fn removing_deletes_the_models_alone() {
        let body = vec![1; 1000];
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("a")).unwrap();
        for name in ["a/model.bin", "a/mine.txt"] {
            fs::write(dir.path().join(name), &body).unwrap();
        }
        let models = Models::new(dir.path().into(), "a", vec![file(
            String::new(),
            &body,
            None,
        )]);
        assert!(models.ready());
        models.remove().unwrap();
        assert_eq!(models.state(), State::Missing);
        assert!(!dir.path().join("a/model.bin").exists());
        assert!(dir.path().join("a/mine.txt").exists());
    }
}
