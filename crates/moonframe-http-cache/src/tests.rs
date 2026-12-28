use {
    crate::{Bounds, Cache, Call, Disk, Found, Key, Known, Reply, Store, disk::UNUSED},
    serde_json::json,
    std::{
        collections::HashMap,
        fs, io,
        path::{Path, PathBuf},
        sync::{
            Arc, Barrier, Mutex,
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, SystemTime},
    },
};

const MINUTE: Duration = Duration::from_secs(60);

type Shelf = HashMap<(String, Key), Found>;

/// A store that is not a disk: what the trait is for.
#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Shelf>>);

impl Store for Memory {
    fn load(&self, server: &str, key: &Key) -> io::Result<Option<Found>> {
        let kept = self.0.lock().unwrap();
        Ok(kept.get(&(server.to_owned(), key.clone())).cloned())
    }

    fn save(&self, server: &str, key: &Key, bytes: &[u8]) -> io::Result<()> {
        let found = Found {
            bytes: bytes.to_vec(),
            checked: SystemTime::now(),
        };
        let at = (server.to_owned(), key.clone());
        self.0.lock().unwrap().insert(at, found);
        Ok(())
    }

    fn touch(&self, server: &str, key: &Key) -> io::Result<()> {
        let at = (server.to_owned(), key.clone());
        if let Some(found) = self.0.lock().unwrap().get_mut(&at) {
            found.checked = SystemTime::now();
        }
        Ok(())
    }

    fn remove(&self, server: &str, key: &Key) -> io::Result<()> {
        let at = (server.to_owned(), key.clone());
        self.0.lock().unwrap().remove(&at);
        Ok(())
    }

    fn forget(&self, server: &str) -> io::Result<()> {
        self.0.lock().unwrap().retain(|(of, _), _| of != server);
        Ok(())
    }

    fn clear(&self) -> io::Result<()> {
        self.0.lock().unwrap().clear();
        Ok(())
    }
}

const ISSUES: Call = Call {
    server: "github",
    revision: "1",
    address: "/issues?per_page=30",
    generation: 0,
};

fn reply(status: u16, body: &str, etag: &str) -> Reply {
    Reply {
        status,
        body: json!(body),
        known: Known {
            etag: (!etag.is_empty()).then(|| etag.to_owned()),
            modified: None,
        },
        stores: true,
    }
}

/// Asks, when the server has `body` under `etag`, and says whether it had to
/// send it.
fn ask(cache: &Cache, call: &Call, body: &str, etag: &str) -> (Reply, bool) {
    let mut sent = false;
    let got = cache.get(call, |known| {
        if !etag.is_empty() && known.etag.as_deref() == Some(etag) {
            return Ok(reply(304, "", ""));
        }
        sent = true;
        Ok(reply(200, body, etag))
    });
    (got.unwrap(), sent)
}

fn files(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root)
        .unwrap()
        .flat_map(|folder| fs::read_dir(folder.unwrap().path()).unwrap())
        .map(|file| file.unwrap().path())
        .collect()
}

#[test]
fn an_answer_is_sent_again_only_when_it_changed() {
    let cache = Cache::new(Memory::default());
    let (first, sent) = ask(&cache, &ISSUES, "one", "a");
    assert_eq!((first, sent), (reply(200, "one", "a"), true));
    let (again, sent) = ask(&cache, &ISSUES, "one", "a");
    assert_eq!((again, sent), (reply(200, "one", "a"), false));
    let (after, sent) = ask(&cache, &ISSUES, "two", "b");
    assert_eq!((after, sent), (reply(200, "two", "b"), true));
    assert_eq!(cache.stored(&ISSUES).unwrap().0.body, json!("two"));
}

#[test]
fn a_date_does_where_there_is_no_etag_and_neither_is_not_stored() {
    let cache = Cache::new(Memory::default());
    let known = Known {
        etag: None,
        modified: Some("Fri, 25 Dec 2026 08:13:20 GMT".to_owned()),
    };
    let dated = Reply {
        known: known.clone(),
        ..reply(200, "one", "")
    };
    cache.get(&ISSUES, |_| Ok(dated.clone())).unwrap();
    let again = cache.get(&ISSUES, |sent| {
        assert_eq!(*sent, known);
        Ok(reply(304, "", ""))
    });
    assert_eq!(again, Ok(dated));
    // One it cannot check takes the stored one's place: neither stays.
    ask(&cache, &ISSUES, "two", "");
    assert!(cache.stored(&ISSUES).is_none());
}

#[test]
fn what_an_answer_depends_on_tells_calls_apart() {
    let calls = [
        ISSUES,
        Call {
            server: "gitlab",
            ..ISSUES
        },
        Call {
            revision: "2",
            ..ISSUES
        },
        Call {
            address: "/issues",
            ..ISSUES
        },
        Call {
            server: "github1",
            revision: "",
            ..ISSUES
        },
    ];
    let keys: std::collections::HashSet<_> = calls.iter().map(Call::key).collect();
    assert_eq!(keys.len(), calls.len());
}

#[test]
fn trouble_keeps_what_is_stored_and_a_refusal_drops_it() {
    let cache = Cache::new(Memory::default());
    ask(&cache, &ISSUES, "one", "a");
    let failed = cache.get(&ISSUES, |_| Err("offline".to_owned()));
    assert_eq!(failed, Err("offline".to_owned()));
    let busy = cache.get(&ISSUES, |_| Ok(reply(503, "later", "")));
    assert_eq!(busy.unwrap().status, 503);
    assert!(cache.stored(&ISSUES).is_some());
    let gone = cache.get(&ISSUES, |_| Ok(reply(404, "Not Found", "x")));
    assert_eq!(gone.unwrap().status, 404);
    assert!(cache.stored(&ISSUES).is_none());
    assert!(cache.get(&ISSUES, |_| Ok(reply(304, "", ""))).is_err());
}

#[test]
fn identical_requests_at_once_are_one() {
    let cache = Cache::new(Memory::default());
    let asked = AtomicU64::new(0);
    let (started, starts) = mpsc::channel();
    let gate = Barrier::new(2);
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            cache.get(&ISSUES, |_| {
                asked.fetch_add(1, Ordering::SeqCst);
                started.send(()).unwrap();
                gate.wait();
                Ok(reply(200, "one", "a"))
            })
        });
        starts.recv().unwrap();
        let others: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| ask(&cache, &ISSUES, "one", "a")))
            .collect();
        thread::sleep(Duration::from_millis(50));
        gate.wait();
        first.join().unwrap().unwrap();
        for other in others {
            // One late enough to miss it finds what it stored.
            assert_eq!(other.join().unwrap(), (reply(200, "one", "a"), false));
        }
    });
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn a_request_that_panics_leaves_nobody_waiting() {
    let cache = Cache::new(Memory::default());
    let (started, starts) = mpsc::channel();
    let gate = Barrier::new(2);
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            cache.get(&ISSUES, |_| {
                started.send(()).unwrap();
                gate.wait();
                panic!("a bug in the request")
            })
        });
        starts.recv().unwrap();
        let joined = scope.spawn(|| cache.get(&ISSUES, |_| Ok(reply(200, "two", ""))));
        thread::sleep(Duration::from_millis(50));
        gate.wait();
        assert!(first.join().is_err());
        // Joined it, or came once it was over.
        let joined = joined.join().unwrap();
        assert!(joined.is_err() || joined == Ok(reply(200, "two", "")));
    });
    assert!(cache.get(&ISSUES, |_| Ok(reply(200, "three", ""))).is_ok());
}

#[test]
fn what_was_asked_before_a_change_is_not_stored_or_joined() {
    let cache = Cache::new(Memory::default());
    let other = Call {
        server: "gitlab",
        ..ISSUES
    };
    ask(&cache, &other, "theirs", "t");
    let old = cache.get(&ISSUES, |_| {
        cache.changed("github");
        // Asked since the change: a request of its own, which may be stored.
        assert_eq!(
            ask(&cache, &ISSUES, "new", "b"),
            (reply(200, "new", "b"), true)
        );
        Ok(reply(200, "old", "a"))
    });
    assert_eq!(old.unwrap().body, json!("old"));
    assert_eq!(cache.stored(&ISSUES).unwrap().0.body, json!("new"));

    // Signed out of meanwhile.
    cache
        .get(&ISSUES, |_| {
            cache.forget("github").unwrap();
            Ok(reply(200, "late", "c"))
        })
        .unwrap();
    assert!(cache.stored(&ISSUES).is_none());
    assert!(cache.stored(&other).is_some());
}

#[test]
fn a_request_decided_on_before_a_sign_out_is_not_stored_after_it() {
    let cache = Cache::new(Memory::default());
    let late = Call {
        generation: cache.generation(),
        ..ISSUES
    };
    // Its thread starts only once the account's answers are dropped.
    cache.forget("github").unwrap();
    assert!(ask(&cache, &late, "old", "a").1);
    assert!(cache.stored(&ISSUES).is_none());

    // Nor does it take what the next account stored with it.
    let next = Call {
        generation: cache.generation(),
        revision: "2",
        ..ISSUES
    };
    ask(&cache, &next, "new", "b");
    ask(&cache, &late, "old", "a");
    assert_eq!(cache.stored(&next).unwrap().0.body, json!("new"));
}

/// A store whose first save waits, for a change to come in the middle.
struct Slow {
    memory: Memory,
    first: AtomicU64,
    saving: Arc<Barrier>,
}

impl Store for Slow {
    fn load(&self, server: &str, key: &Key) -> io::Result<Option<Found>> {
        self.memory.load(server, key)
    }

    fn save(&self, server: &str, key: &Key, bytes: &[u8]) -> io::Result<()> {
        if self.first.fetch_add(1, Ordering::SeqCst) == 0 {
            self.saving.wait();
            thread::sleep(Duration::from_millis(50));
        }
        self.memory.save(server, key, bytes)
    }

    fn touch(&self, server: &str, key: &Key) -> io::Result<()> {
        self.memory.touch(server, key)
    }

    fn remove(&self, server: &str, key: &Key) -> io::Result<()> {
        self.memory.remove(server, key)
    }

    fn forget(&self, server: &str) -> io::Result<()> {
        self.memory.forget(server)
    }

    fn clear(&self) -> io::Result<()> {
        self.memory.clear()
    }
}

#[test]
fn what_comes_while_an_answer_is_saved_has_the_last_word() {
    for sign_out in [false, true] {
        let saving = Arc::new(Barrier::new(2));
        let cache = Cache::new(Slow {
            memory: Memory::default(),
            first: AtomicU64::new(0),
            saving: saving.clone(),
        });
        thread::scope(|scope| {
            scope.spawn(|| ask(&cache, &ISSUES, "old", "a"));
            saving.wait();
            if sign_out {
                cache.forget("github").unwrap();
                assert!(cache.stored(&ISSUES).is_none());
            } else {
                cache.changed("github");
                ask(&cache, &ISSUES, "new", "b");
            }
        });
        let stored = cache.stored(&ISSUES).map(|(reply, _)| reply.body);
        assert_eq!(stored, (!sign_out).then(|| json!("new")));
    }
}

#[test]
fn a_304_may_bring_a_new_tag_or_forbid_storing() {
    let cache = Cache::new(Memory::default());
    ask(&cache, &ISSUES, "one", "a");
    let renamed = cache.get(&ISSUES, |_| Ok(reply(304, "", "b")));
    assert_eq!(renamed, Ok(reply(200, "one", "b")));
    assert_eq!(cache.stored(&ISSUES).unwrap().0, reply(200, "one", "b"));

    let forbids = Reply {
        stores: false,
        ..reply(304, "", "b")
    };
    let last = cache.get(&ISSUES, |_| Ok(forbids)).unwrap();
    assert_eq!((last.status, last.body), (200, json!("one")));
    assert!(cache.stored(&ISSUES).is_none());
    cache
        .get(&ISSUES, |_| {
            Ok(Reply {
                stores: false,
                ..reply(200, "two", "c")
            })
        })
        .unwrap();
    assert!(cache.stored(&ISSUES).is_none());
}

#[test]
fn a_week_unused_is_gone_without_anything_new_saved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("http");
    let open = || Cache::new(Disk::open(root.clone(), Bounds::default()).unwrap());
    let age = || {
        let file = files(&root).remove(0);
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(SystemTime::now() - UNUSED).unwrap();
    };
    ask(&open(), &ISSUES, "one", "a");
    age();
    drop(open());
    assert!(files(&root).is_empty(), "as the next run opens it");

    let cache = open();
    ask(&cache, &ISSUES, "one", "a");
    age();
    assert!(cache.stored(&ISSUES).is_none(), "in a run that goes on");
    assert!(files(&root).is_empty());
}

#[test]
fn a_disk_keeps_answers_for_the_next_run_and_drops_what_it_cannot_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("http");
    let open = || Cache::new(Disk::open(root.clone(), Bounds::default()).unwrap());
    ask(&open(), &ISSUES, "one", "a");
    let [file] = &files(&root)[..] else {
        panic!("one answer, one file")
    };
    let yesterday = SystemTime::now() - MINUTE * 60 * 24;
    let opened = fs::File::options().write(true).open(file).unwrap();
    opened.set_modified(yesterday).unwrap();
    assert_eq!(open().stored(&ISSUES).unwrap().1, yesterday);
    assert_eq!(
        ask(&open(), &ISSUES, "one", "a"),
        (reply(200, "one", "a"), false)
    );
    let checked = open().stored(&ISSUES).unwrap().1;
    assert!(checked > yesterday + MINUTE, "a 304 says it holds now");

    fs::write(file, "half a fi").unwrap();
    assert!(open().stored(&ISSUES).is_none());
    assert!(files(&root).is_empty());

    ask(&open(), &ISSUES, "one", "a");
    open().clear().unwrap();
    assert!(files(&root).is_empty());
}

#[cfg(unix)]
#[test]
fn a_disk_is_the_users_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("http");
    // Left open by something else.
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    let cache = Cache::new(Disk::open(root.clone(), Bounds::default()).unwrap());
    ask(&cache, &ISSUES, "one", "a");
    let file = files(&root).remove(0);
    assert_eq!(mode(&root), 0o700);
    assert_eq!(mode(file.parent().unwrap()), 0o700);
    assert_eq!(mode(&file), 0o600);

    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&root, &link).unwrap();
    assert!(Disk::open(link, Bounds::default()).is_err());
}

#[test]
fn a_disk_stays_within_its_room() {
    let dir = tempfile::tempdir().unwrap();
    let bounds = Bounds {
        entry: 300,
        total: 2_000,
    };
    let disk = Disk::open(dir.path().join("http"), bounds).unwrap();
    let key = |n: u32| {
        let address = n.to_string();
        let call = Call {
            address: &address,
            ..ISSUES
        };
        call.key()
    };
    let size = || -> u64 {
        files(&dir.path().join("http"))
            .iter()
            .map(|file| fs::metadata(file).unwrap().len())
            .sum()
    };
    let aged = |n: u32, age: Duration| {
        let name = format!("{}.json", key(n).as_str());
        let file = files(&dir.path().join("http"))
            .into_iter()
            .find(|file| file.ends_with(&name))
            .unwrap();
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    };
    for n in 0..30 {
        disk.save("github", &key(n), &[b'x'; 250]).unwrap();
        aged(n, MINUTE * (60 - n));
        assert!(size() <= bounds.total);
    }
    assert!(disk.load("github", &key(0)).unwrap().is_none());
    assert!(disk.load("github", &key(29)).unwrap().is_some());

    aged(29, UNUSED);
    disk.save("github", &key(30), &[b'x'; 250]).unwrap();
    assert!(
        disk.load("github", &key(29)).unwrap().is_none(),
        "a week unused"
    );

    // Too large to keep: nor is what it replaces.
    disk.save("github", &key(30), &[b'x'; 301]).unwrap();
    assert!(disk.load("github", &key(30)).unwrap().is_none());
}
