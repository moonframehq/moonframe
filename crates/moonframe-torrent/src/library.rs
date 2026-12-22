//! User-initiated, read-only snapshots. Only the provider owns the engine.
//! Fetch manifests in short batches between VPN checks. All filesystem work
//! (including optional hashing) runs separately and can be cancelled.
mod report;

use {
    crate::{Provider, model::Torrent, qbit::Client, storage},
    moonframe_providers::{Handle, from_json, owner},
    report::Report,
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Receiver, TryRecvError},
        },
        time::{Duration, Instant},
    },
};

#[derive(Default)]
pub(crate) struct Library {
    pending: Option<Snapshot>,
    job: Option<Worker>,
    report: Option<Report>,
    problem: Option<String>,
    generation: u64,
}

struct Worker {
    stop: Arc<AtomicBool>,
    result: Receiver<Report>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Snapshot {
    local: bool,
    verify: bool,
    orphans: bool,
    entries: Vec<Entry>,
    next: usize,
}

struct Entry {
    hash: String,
    name: String,
    save_path: String,
    trackers: String,
    eligible: bool,
    files: Vec<File>,
}

struct File {
    name: PathBuf,
    size: u64,
    complete: bool,
}

fn manifest(value: &Value) -> Option<Vec<File>> {
    value
        .as_array()?
        .iter()
        .map(|v| {
            let name = v["name"].as_str()?;
            if !storage::relative(name) {
                return None;
            }
            Some(File {
                name: PathBuf::from(name),
                size: v["size"].as_u64()?,
                complete: v["progress"].as_f64()? >= 1.0,
            })
        })
        .collect()
}

impl Library {
    pub(crate) fn clear(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }

    /// The last scan's file issues (missing files, size changes).
    pub(crate) fn issues(&self) -> &[Value] {
        self.report
            .as_ref()
            .and_then(|r| r.groups.get("issues"))
            .map_or(&[], Vec::as_slice)
    }

    /// Whether a scan finished and none is running: its report is whole.
    pub(crate) fn scanned(&self) -> bool {
        self.report.is_some() && self.job.is_none() && self.pending.is_none()
    }

    /// Take the torrent `hash` off the report's file issues, once checked
    /// again.
    pub(crate) fn forget(&mut self, hash: &str) {
        if let Some(rows) = self
            .report
            .as_mut()
            .and_then(|r| r.groups.get_mut("issues"))
        {
            let before = rows.len();
            rows.retain(|row| row["hash"] != hash);
            if rows.len() != before {
                // The Library page reloads what it shows.
                self.generation = self.generation.wrapping_add(1);
            }
        }
    }

    pub(crate) fn page(&self, client: Option<&Client>) -> Value {
        let progress = self
            .pending
            .as_ref()
            .map(|s| format!("Reading file lists · {} of {}", s.next, s.entries.len()))
            .or_else(|| {
                self.job
                    .as_ref()
                    .map(|_| "Checking storage and comparing files…".into())
            });
        json!({"local_disk":client.is_some_and(|c|storage::local(c.url())),
            "progress":progress,"problem":self.problem,"generation":self.generation,
            "summary":self.report.as_ref().map(Report::summary)})
    }

    pub(crate) fn step(&mut self, client: Option<&mut Client>, connected: bool) {
        if let Some(worker) = &self.job {
            match worker.result.try_recv() {
                Ok(report) => self.report = Some(report),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.problem = Some("Storage scan was interrupted".into())
                },
            }
            self.job = None;
            return;
        }
        let Some(mut snapshot) = self.pending.take() else {
            return;
        };
        let Some(client) = client.filter(|_| connected) else {
            self.problem = Some("Connection lost. Reconnect and scan again.".into());
            return;
        };
        let start = Instant::now();
        for entry in snapshot.entries.iter_mut().skip(snapshot.next).take(64) {
            let hash = &entry.hash;
            if hash.bytes().all(|c| c.is_ascii_hexdigit())
                && !hash.is_empty()
                && (!snapshot.local || storage::folder(&entry.save_path).is_ok())
            {
                let path = format!("torrents/files?hash={hash}");
                match client.get_json(&path) {
                    Ok(list) => entry.files = manifest(&list).unwrap_or_default(),
                    Err(error) => {
                        self.problem = Some(format!(
                            "Could not read the file list for {} · {error}",
                            entry.name
                        ));
                        return;
                    },
                }
            }
            snapshot.next += 1;
            if start.elapsed() >= Duration::from_millis(40) {
                break;
            }
        }
        if snapshot.next < snapshot.entries.len() {
            self.pending = Some(snapshot);
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&stop);
        let (tx, result) = mpsc::channel();
        match std::thread::Builder::new()
            .name("riptide-library".into())
            .spawn(move || {
                if let Some(report) = report::scan(snapshot, &signal) {
                    let _ = tx.send(report);
                }
            }) {
            Ok(_) => self.job = Some(Worker { stop, result }),
            Err(error) => self.problem = Some(error.to_string()),
        }
    }

    pub(crate) fn rows(&self, request: &Value) -> Option<Value> {
        let kind = request["kind"].as_str()?;
        let offset = usize::try_from(crate::gate::whole(&request["offset"])?).ok()?;
        let report = self.report.as_ref()?;
        let rows = report.groups.get(kind)?;
        Some(
            json!({"generation":self.generation,"kind":kind,"offset":offset,
            "rows":rows.iter().skip(offset).take(100).collect::<Vec<_>>() }),
        )
    }
}

impl Provider {
    pub(crate) fn scan_library(&mut self, request: &Value) {
        self.library.clear();
        if request["cancel"] == true {
            return;
        }
        let Some(client) = self.client.as_ref().filter(|_| self.connected) else {
            self.library.problem = Some("Connect to the engine before scanning.".into());
            return;
        };
        let local = storage::local(client.url());
        let policies = self.policies.index(&self.data, true);
        let entries = self
            .data
            .torrents
            .iter()
            .map(|(hash, fields)| {
                let torrent = Torrent::from_qbittorrent(hash, fields);
                Entry {
                    eligible: policies.eligible(&torrent),
                    name: torrent.name,
                    hash: torrent.hash,
                    save_path: torrent.save_path,
                    trackers: policies.tracker_names(hash),
                    files: Vec::new(),
                }
            })
            .collect();
        self.library.pending = Some(Snapshot {
            local,
            verify: local && request["verify"] == true,
            orphans: local && request["orphans"] == true,
            entries,
            next: 0,
        });
        self.library.step(self.client.as_mut(), self.connected);
    }

    pub(crate) fn library_request(&mut self, request: &Value, host: &Handle, from: &str) {
        // Paths, including names of files outside the torrent manifests,
        // go only to the requesting writer, never on app.torrent.
        if request.get("kind").is_some() {
            if let Some(page) = self.library.rows(request)
                && let Ok(data) = from_json(&json!({"library_page":page}))
            {
                host.send(owner(from), data);
            }
        } else {
            self.scan_library(request);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        crate::{
            gate,
            library::{Entry, Library, Snapshot, manifest, report::scan},
        },
        serde_json::json,
        std::{env, fs, path::Path, sync::atomic::AtomicBool},
    };

    fn entry(dir: &Path, name: &str, eligible: bool) -> Entry {
        Entry {
            trackers: String::new(),
            hash: name.into(),
            name: name.into(),
            save_path: dir.to_string_lossy().into_owned(),
            eligible,
            files: manifest(&json!([{"name":name,"size":4,"progress":1}])).unwrap(),
        }
    }

    #[test]
    fn verification_rejects_different_bytes_and_finds_renamed_copies() {
        let root = env::temp_dir().join(format!("riptide-copies-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("one"), b"film").unwrap();
        fs::write(root.join("two"), b"film").unwrap();
        fs::write(root.join("other"), b"book").unwrap();
        fs::write(root.join("changed"), b"longer").unwrap();
        fs::write(root.join("loose"), b"loose").unwrap();
        fs::write(root.join("partial.!qB"), b"temp").unwrap();
        let snapshot = |verify| Snapshot {
            local: true,
            verify,
            orphans: true,
            next: 0,
            entries: vec![
                entry(&root, "one", true),
                entry(&root, "two", false),
                entry(&root, "other", false),
                entry(&root, "missing", true),
                entry(&root, "changed", true),
            ],
        };
        let stop = AtomicBool::new(false);
        assert_eq!(
            scan(snapshot(false), &stop).unwrap().groups["matches"].len(),
            3
        );
        let report = scan(snapshot(true), &stop).unwrap();
        let groups = &report.groups;
        assert_eq!(groups["matches"].len(), 2);
        assert_eq!(groups["matches"][0]["label"], "#1 · SHA-256 match");
        assert_eq!(groups["matches"][1]["hash"], "two");
        assert_eq!(groups["issues"][0]["label"], "Missing");
        assert_eq!(groups["issues"][1]["label"], "Size changed");
        assert_eq!(groups["reclaim"].len(), 1);
        assert_eq!(groups["reclaim"][0]["name"], "one");
        assert_eq!(groups["orphans"].len(), 1);
        assert_eq!(groups["orphans"][0]["name"], "loose");
        assert!(scan(snapshot(true), &AtomicBool::new(true)).is_none());
        let mut incomplete = snapshot(false);
        incomplete.entries[0].files.clear();
        let partial = scan(incomplete, &stop).unwrap();
        assert!(!partial.groups.contains_key("orphans"));
        assert!(!partial.groups.contains_key("reclaim"));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_count_once_and_symlinks_are_not_scanned() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let root = env::temp_dir().join(format!("riptide-links-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a"), b"film").unwrap();
        fs::hard_link(root.join("a"), root.join("b")).unwrap();
        let stop = AtomicBool::new(false);
        let listed = |name| entry(&root, name, true);
        let report = scan(
            Snapshot {
                local: true,
                entries: vec![listed("a"), listed("b")],
                ..Snapshot::default()
            },
            &stop,
        )
        .unwrap();
        let bytes = fs::metadata(root.join("a")).unwrap().blocks() * 512;
        let expected = crate::format::size(i64::try_from(bytes).unwrap());
        assert_eq!(report.summary()["allocated"], expected);
        assert_eq!(report.summary()["shared"], expected);
        assert_eq!(report.summary()["reclaim"], "0 B");
        assert_eq!(report.groups["matches"][0]["label"], "#1 · Same files");
        symlink(root.join("a"), root.join("link")).unwrap();
        let report = scan(
            Snapshot {
                local: true,
                entries: vec![listed("a"), listed("link")],
                ..Snapshot::default()
            },
            &stop,
        )
        .unwrap();
        assert_eq!(report.groups["storage"][0]["label"], "Hard linked");
        assert_eq!(report.groups["issues"][0]["label"], "Cannot inspect");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn remote_paths_never_require_local_files_and_results_are_paged() {
        assert!(!gate::open(&json!({"library":{"orphans":true}})));
        assert!(!gate::open(
            &json!({"library":{"kind":"storage","offset":0}})
        ));
        for name in ["../outside", "/absolute", "folder/../other", ""] {
            assert!(manifest(&json!([{"name":name,"size":1,"progress":1}])).is_none());
        }
        let snapshot = Snapshot {
            entries: (0..101)
                .map(|_| entry(Path::new("/remote-only"), "x", true))
                .collect(),
            ..Snapshot::default()
        };
        let report = scan(snapshot, &AtomicBool::new(false)).unwrap();
        assert!(!report.groups.contains_key("reclaim"));
        assert_eq!(report.groups["matches"][0]["label"], "#1 · Same paths");
        assert_eq!(report.summary()["allocated"], "4 B");
        let library = Library {
            report: Some(report),
            ..Library::default()
        };
        let page = |offset| {
            library
                .rows(&json!({"kind":"storage","offset":offset}))
                .unwrap()
        };
        assert_eq!(page(0)["rows"].as_array().unwrap().len(), 100);
        assert_eq!(page(100)["rows"].as_array().unwrap().len(), 1);
    }
}
