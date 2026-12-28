use {
    crate::{
        Bounds, Cache, Disk, Found, Key, Scope, Store, call::Call, disk::UNUSED, flight::Landed,
    },
    moonframe_http::{
        Client, Error, HeaderMap, Layer as _, Method, Next, Pace, Request, Response, header,
    },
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
    accept: "",
    address: "https://api.example.com/issues?per_page=30",
    generation: 0,
};

fn request(call: &Call) -> Request {
    let mut request = Request::get(call.address);
    if !call.accept.is_empty() {
        let accept = call.accept.parse().unwrap();
        request.headers.insert(header::ACCEPT, accept);
    }
    request.extensions.insert(Scope {
        server: call.server.to_owned(),
        revision: call.revision.to_owned(),
        generation: call.generation,
        changes: false,
    });
    request
}

/// Sends `request` through the cache alone, to a server that is `send`: it
/// hears the headers.
fn through(
    cache: &Cache,
    request: Request,
    send: impl FnOnce(&HeaderMap) -> Landed + Send,
) -> Landed {
    let send = Mutex::new(Some(send));
    let server = |request: Request| {
        let send = send.lock().unwrap().take().expect("asked twice");
        send(&request.headers)
    };
    cache.handle(request, Next::last(&server))
}

fn get(cache: &Cache, call: &Call, send: impl FnOnce(&HeaderMap) -> Landed + Send) -> Landed {
    through(cache, request(call), send)
}

/// Makes a request that changes something, which does `work`.
fn change(cache: &Cache, call: &Call, work: impl FnOnce() + Send) {
    let mut request = request(call);
    request.method = Method::POST;
    let scope = request.extensions.get_mut::<Scope>().unwrap();
    scope.changes = true;
    let done = through(cache, request, |_| {
        work();
        Ok(reply(201, "", ""))
    });
    assert_eq!(done.unwrap().status, 201);
}

fn stored(cache: &Cache, call: &Call) -> Option<(Response, SystemTime)> {
    cache.stored(&request(call))
}

fn body(cache: &Cache, call: &Call) -> Option<String> {
    let (stored, _) = stored(cache, call)?;
    Some(String::from_utf8(stored.body).unwrap())
}

fn reply(status: u16, body: &str, etag: &str) -> Response {
    let mut reply = Response::new(status, body);
    if !etag.is_empty() {
        reply.headers.insert(header::ETAG, etag.parse().unwrap());
    }
    reply
}

fn no_store(mut reply: Response) -> Response {
    let control = "private, No-Store".parse().unwrap();
    reply.headers.insert(header::CACHE_CONTROL, control);
    reply
}

/// Asks, when the server has `body` under `etag`, and says whether it had to
/// send it.
fn ask(cache: &Cache, call: &Call, body: &str, etag: &str) -> (Response, bool) {
    let mut sent = false;
    let got = get(cache, call, |headers| {
        let known = headers.get(header::IF_NONE_MATCH);
        if !etag.is_empty() && known.is_some_and(|known| known == etag) {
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
    assert_eq!(body(&cache, &ISSUES).unwrap(), "two");
}

#[test]
fn a_date_does_where_there_is_no_etag_and_neither_is_not_stored() {
    let cache = Cache::new(Memory::default());
    let date = "Fri, 25 Dec 2026 08:13:20 GMT";
    let mut dated = reply(200, "one", "");
    dated
        .headers
        .insert(header::LAST_MODIFIED, date.parse().unwrap());
    get(&cache, &ISSUES, |_| Ok(dated.clone())).unwrap();
    let again = get(&cache, &ISSUES, |headers| {
        assert_eq!(headers[header::IF_MODIFIED_SINCE], date);
        Ok(reply(304, "", ""))
    });
    assert_eq!(again, Ok(dated));
    // One it cannot check takes the stored one's place: neither stays.
    ask(&cache, &ISSUES, "two", "");
    assert!(stored(&cache, &ISSUES).is_none());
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
            accept: "text/html",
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
    let failed = get(&cache, &ISSUES, |_| {
        Err(Error::Network("offline".to_owned()))
    });
    assert_eq!(failed, Err(Error::Network("offline".to_owned())));
    let busy = get(&cache, &ISSUES, |_| Ok(reply(503, "later", "")));
    assert_eq!(busy.unwrap().status, 503);
    assert!(stored(&cache, &ISSUES).is_some());
    let gone = get(&cache, &ISSUES, |_| Ok(reply(404, "Not Found", "x")));
    assert_eq!(gone.unwrap().status, 404);
    assert!(stored(&cache, &ISSUES).is_none());
    assert!(get(&cache, &ISSUES, |_| Ok(reply(304, "", ""))).is_err());
}

#[test]
fn identical_requests_at_once_are_one() {
    let cache = Cache::new(Memory::default());
    let asked = AtomicU64::new(0);
    let (started, starts) = mpsc::channel();
    let gate = Barrier::new(2);
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            get(&cache, &ISSUES, |_| {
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
            get(&cache, &ISSUES, |_| {
                started.send(()).unwrap();
                gate.wait();
                panic!("a bug in the request")
            })
        });
        starts.recv().unwrap();
        let joined = scope.spawn(|| get(&cache, &ISSUES, |_| Ok(reply(200, "two", ""))));
        thread::sleep(Duration::from_millis(50));
        gate.wait();
        assert!(first.join().is_err());
        // Joined it, or came once it was over.
        let joined = joined.join().unwrap();
        assert!(joined.is_err() || joined == Ok(reply(200, "two", "")));
    });
    assert!(get(&cache, &ISSUES, |_| Ok(reply(200, "three", ""))).is_ok());
}

#[test]
fn what_was_asked_before_a_change_is_not_stored_or_joined() {
    let cache = Cache::new(Memory::default());
    let other = Call {
        server: "gitlab",
        ..ISSUES
    };
    ask(&cache, &other, "theirs", "t");
    let old = get(&cache, &ISSUES, |_| {
        change(&cache, &ISSUES, || {});
        // Asked since the change: a request of its own, which may be stored.
        assert_eq!(
            ask(&cache, &ISSUES, "new", "b"),
            (reply(200, "new", "b"), true)
        );
        Ok(reply(200, "old", "a"))
    });
    assert_eq!(old.unwrap().body, b"old");
    assert_eq!(body(&cache, &ISSUES).unwrap(), "new");

    // Signed out of meanwhile.
    get(&cache, &ISSUES, |_| {
        cache.forget("github").unwrap();
        Ok(reply(200, "late", "c"))
    })
    .unwrap();
    assert!(stored(&cache, &ISSUES).is_none());
    assert!(stored(&cache, &other).is_some());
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
    assert!(stored(&cache, &ISSUES).is_none());

    // Nor does it take what the next account stored with it.
    let next = Call {
        generation: cache.generation(),
        revision: "2",
        ..ISSUES
    };
    ask(&cache, &next, "new", "b");
    ask(&cache, &late, "old", "a");
    assert_eq!(body(&cache, &next).unwrap(), "new");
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
                assert!(stored(&cache, &ISSUES).is_none());
            } else {
                change(&cache, &ISSUES, || {});
                ask(&cache, &ISSUES, "new", "b");
            }
        });
        let stored = body(&cache, &ISSUES);
        assert_eq!(stored, (!sign_out).then(|| "new".to_owned()));
    }
}

#[test]
fn a_304_may_bring_a_new_tag_or_forbid_storing() {
    let cache = Cache::new(Memory::default());
    ask(&cache, &ISSUES, "one", "a");
    let renamed = get(&cache, &ISSUES, |_| Ok(reply(304, "", "b")));
    assert_eq!(renamed, Ok(reply(200, "one", "b")));
    assert_eq!(stored(&cache, &ISSUES).unwrap().0, reply(200, "one", "b"));

    let forbids = no_store(reply(304, "", "b"));
    let last = get(&cache, &ISSUES, |_| Ok(forbids)).unwrap();
    assert_eq!((last.status, last.body), (200, b"one".to_vec()));
    assert!(stored(&cache, &ISSUES).is_none());
    get(&cache, &ISSUES, |_| Ok(no_store(reply(200, "two", "c")))).unwrap();
    assert!(stored(&cache, &ISSUES).is_none());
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
    assert!(stored(&cache, &ISSUES).is_none(), "in a run that goes on");
    assert!(files(&root).is_empty());
}

#[test]
fn a_read_made_during_a_change_is_not_joined_after_it() {
    let cache = Cache::new(Memory::default());
    change(&cache, &ISSUES, || {
        // Its server answered before the change was made.
        let old = get(&cache, &ISSUES, |_| {
            change(&cache, &ISSUES, || {});
            Ok(reply(200, "old", "a"))
        });
        assert_eq!(old.unwrap().body, b"old");
    });
    assert!(stored(&cache, &ISSUES).is_none());
}

#[test]
fn a_304_brings_its_headers_and_keeps_the_others() {
    let cache = Cache::new(Memory::default());
    let headed = |status, body: &str, left: &str| {
        let mut reply = reply(status, body, "a");
        reply.headers.insert("x-left", left.parse().unwrap());
        reply
    };
    let mut first = headed(200, "one", "9");
    first.headers.insert("link", "<x>".parse().unwrap());
    let session = "id=1".parse().unwrap();
    first.headers.insert(header::SET_COOKIE, session);
    get(&cache, &ISSUES, |_| Ok(first)).unwrap();
    let again = get(&cache, &ISSUES, |_| Ok(headed(304, "", "8"))).unwrap();
    assert_eq!(
        (again.header("x-left"), again.header("link")),
        (Some("8"), Some("<x>"))
    );
    assert_eq!((again.status, again.header("set-cookie")), (200, None));
}

#[test]
fn a_body_is_kept_as_it_came() {
    let cache = Cache::new(Memory::default());
    let body = b"\n\xff{\"a\":\n1}\0\n".to_vec();
    let mut bytes = reply(200, "", "a");
    bytes.body.clone_from(&body);
    get(&cache, &ISSUES, |_| Ok(bytes)).unwrap();
    assert_eq!(stored(&cache, &ISSUES).unwrap().0.body, body);
}

#[test]
fn what_is_not_its_to_keep_goes_through() {
    let cache = Cache::new(Memory::default());
    ask(&cache, &ISSUES, "one", "a");
    // No scope, a condition of its own, and what is no GET.
    let mut nobody = request(&ISSUES);
    nobody.extensions.remove::<Scope>();
    let mut own = request(&ISSUES);
    own.headers
        .insert(header::IF_NONE_MATCH, "mine".parse().unwrap());
    let mut post = request(&ISSUES);
    post.method = Method::POST;
    for (request, known) in [(nobody, None), (own, Some("mine")), (post, None)] {
        let answer = through(&cache, request, |headers| {
            let sent = headers.get(header::IF_NONE_MATCH);
            assert_eq!(sent.map(|sent| sent.to_str().unwrap()), known);
            Ok(reply(304, "", "z"))
        });
        assert_eq!(answer.unwrap().status, 304);
    }
    assert_eq!(body(&cache, &ISSUES).unwrap(), "one");
}

/// GitHub turns away who asks too often with a 403, which says nothing of what
/// is stored.
#[test]
fn asking_too_often_loses_nothing_stored() {
    let busy = Arc::new(AtomicU64::new(0));
    let server = busy.clone();
    let client = Client::new(move |_| {
        if server.load(Ordering::SeqCst) == 0 {
            return Ok(reply(200, "one", "a"));
        }
        let mut refused = reply(403, "slow down", "");
        refused.headers.insert("retry-after", "30".parse().unwrap());
        Ok(refused)
    });
    let cache = Arc::new(Cache::new(Memory::default()));
    client.push("cache", cache.clone());
    client.push("pace", Pace::default());
    client.send(request(&ISSUES)).unwrap();
    busy.store(1, Ordering::SeqCst);
    let refused = client.send(request(&ISSUES));
    assert_eq!(refused, Err(Error::Limited(Duration::from_secs(30))));
    assert_eq!(body(&cache, &ISSUES).unwrap(), "one");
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
    assert_eq!(stored(&open(), &ISSUES).unwrap().1, yesterday);
    assert_eq!(
        ask(&open(), &ISSUES, "one", "a"),
        (reply(200, "one", "a"), false)
    );
    let checked = stored(&open(), &ISSUES).unwrap().1;
    assert!(checked > yesterday + MINUTE, "a 304 says it holds now");

    fs::write(file, "half a fi").unwrap();
    assert!(stored(&open(), &ISSUES).is_none());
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
