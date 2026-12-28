//! Another computer here is a folder: its home, and programs of its own that
//! stand in for `uname`, `systemctl` and `loginctl`.
#![allow(clippy::unwrap_used)]
use {
    super::*,
    std::{
        os::unix::{fs::PermissionsExt, net::UnixListener},
        time::Instant,
    },
};

const SCHEDULER: &str = "#!/bin/sh
case $1 in
  --version) echo 1.0 ;;
  init) mkdir \"$2\" && printf '%064d\\n' 7 ;;
esac
";

struct Box {
    home: tempfile::TempDir,
    app: tempfile::TempDir,
}

impl Box {
    fn new() -> Self {
        let it = Self {
            home: tempfile::tempdir().unwrap(),
            app: tempfile::tempdir().unwrap(),
        };
        it.program("uname", "[ \"$1\" = -s ] && echo Linux || echo x86_64");
        it.program(
            "systemctl",
            "[ \"$2\" != show ] || { echo inactive; exit; }; echo \"$*\" >>\"$HOME/services\"",
        );
        it.program("loginctl", "[ \"$1\" != show-user ] || echo yes");
        it
    }

    fn program(&self, name: &str, script: &str) {
        let bin = self.home.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join(name), format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The app, which reaches the computer by a command as `ssh` would be.
    fn shared(&self) -> Shared {
        let home = self.home.path().display();
        let reach = format!(
            "echo Welcome; export HOME='{home}' PATH='{home}/bin':/usr/bin:/bin; \
             unset XDG_CONFIG_HOME; eval \"$1\""
        );
        let settings = json!({ "machines": [
            { "id": "box", "name": "The box", "command": ["/bin/sh", "-c", reach, "ssh"] }
        ] });
        let events: moonframe_providers::Events = Arc::new(|_| {});
        let shared = Shared {
            computers: Computers::new(&settings, false),
            file: self.app.path().join("simple.schedulers.json"),
            host: Handle::new("chat", self.app.path(), moonframe_core::Data::Nil, events),
            inner: Mutex::default(),
        };
        shared.list();
        shared
    }

    /// Where the scheduler of `kept` is there.
    fn base(&self, kept: &Installed) -> PathBuf {
        let schedulers = ".local/share/moonframe/schedulers";
        self.home.path().join(schedulers).join(&kept.key)
    }

    fn services(&self) -> String {
        fs::read_to_string(self.home.path().join("services")).unwrap_or_default()
    }
}

impl Shared {
    fn working(&self, doing: Doing) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        self.lock().work.insert("box".to_owned(), Work {
            doing,
            stop: Arc::clone(&stop),
        });
        stop
    }

    fn put_there(&self, there: &Box, program: &Program) -> Result<(), String> {
        self.put_on(there, Target::LinuxIntel, program)
    }

    fn put_on(&self, there: &Box, target: Target, program: &Program) -> Result<(), String> {
        let stop = self.working(Doing::Installing {
            found: None,
            step: Step::Copy,
            sent: 0,
            size: 0,
        });
        let machine = self.computers.machine("box").unwrap();
        // The service binds its socket once its state is there.
        let home = there.home.path().to_owned();
        let done = Arc::new(AtomicBool::new(false));
        let over = Arc::clone(&done);
        let service = thread::spawn(move || {
            let began = Instant::now();
            while !over.load(Ordering::Acquire) && began.elapsed() < Duration::from_secs(20) {
                let started = fs::read_to_string(home.join("services"))
                    .is_ok_and(|services| services.contains("restart"));
                let schedulers = home.join(".local/share/moonframe/schedulers");
                let folder = fs::read_dir(schedulers).ok().and_then(|mut all| all.next());
                if let (true, Some(Ok(folder))) = (started, folder) {
                    // A path short enough for a socket.
                    let near = tempfile::tempdir_in("/tmp").unwrap();
                    let state = near.path().join("s");
                    std::os::unix::fs::symlink(folder.path().join("state"), &state).unwrap();
                    return UnixListener::bind(state.join("s")).ok();
                }
                thread::sleep(Duration::from_millis(20));
            }
            None
        });
        let result = self.put("box", &stop, &machine, target, program);
        done.store(true, Ordering::Release);
        drop(service.join().unwrap());
        self.lock().work.clear();
        result
    }
}

fn kept(shared: &Shared) -> Installed {
    shared.lock().kept.hosts.get("box").cloned().unwrap()
}

#[test]
fn it_is_installed_brought_up_to_date_and_removed() {
    let there = Box::new();
    let shared = there.shared();
    let program = Program::new(SCHEDULER.as_bytes().to_vec());
    shared.put_there(&there, &program).unwrap();

    let first = kept(&shared);
    let base = there.base(&first);
    let token = format!("{:064}", 7);
    assert_eq!(first.token.as_deref(), Some(token.as_str()));
    assert!(first.stays);
    assert_eq!(
        fs::read(base.join("moonframe-schedulerd")).unwrap(),
        program.bytes
    );
    let unit = format!("moonframe-scheduler-{}.service", first.key);
    let units = there.home.path().join(".config/systemd/user");
    let written = fs::read_to_string(units.join(&unit)).unwrap();
    let folder = format!("%h/.local/share/moonframe/schedulers/{}", first.key);
    assert!(
        written.contains(&format!(
            "ExecStart={folder}/moonframe-schedulerd serve {folder}/state\n"
        )),
        "{written}"
    );
    assert_eq!(shared.lock().host("box")["state"], "on");
    // The credential is this computer's alone.
    for entry in fs::read_dir(&base)
        .unwrap()
        .chain(fs::read_dir(&units).unwrap())
    {
        let path = entry.unwrap().path();
        if path.is_file() {
            assert!(
                !fs::read_to_string(&path).unwrap().contains(&token),
                "{path:?}"
            );
        }
    }
    let mode = fs::metadata(&shared.file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    // Again, it keeps the schedules and the credential.
    fs::write(base.join("state/schedules"), "mine").unwrap();
    fs::remove_file(there.home.path().join("services")).unwrap();
    let newer = Program::new(format!("{SCHEDULER}# newer\n").into_bytes());
    shared.put_there(&there, &newer).unwrap();
    let again = kept(&shared);
    assert_eq!((again.key, again.token), (first.key.clone(), first.token));
    assert_eq!(
        fs::read(base.join("moonframe-schedulerd")).unwrap(),
        newer.bytes
    );
    assert_eq!(
        fs::read_to_string(base.join("state/schedules")).unwrap(),
        "mine"
    );
    assert!(
        there
            .services()
            .starts_with(&format!("--user stop {unit}\n"))
    );

    // Another launch of the app knows of it, and takes it away.
    let shared = there.shared();
    assert_eq!(shared.lock().host("box")["state"], "on");
    let stop = shared.working(Doing::Removing);
    shared.remove("box", &stop).unwrap();
    assert!(!base.exists());
    assert!(!units.join(&unit).exists());
    assert!(read(&shared.file).hosts.is_empty());
}

#[test]
fn a_copy_that_is_damaged_changes_nothing() {
    let there = Box::new();
    let shared = there.shared();
    let good = Program::new(SCHEDULER.as_bytes().to_vec());
    shared.put_there(&there, &good).unwrap();
    let services = there.services();

    let mut bad = Program::new(b"#!/bin/sh\necho 2.0\n".to_vec());
    bad.sum = "0".repeat(64);
    let why = shared.put_there(&there, &bad).unwrap_err();
    assert_eq!(why, "The box: the copy was damaged on the way");
    // Nor one that does not run there.
    let broken = Program::new(b"#!/bin/sh\nexit 1\n".to_vec());
    let why = shared.put_there(&there, &broken).unwrap_err();
    assert_eq!(why, "The box: the scheduler does not run on this computer");

    let base = there.base(&kept(&shared));
    assert_eq!(
        fs::read(base.join("moonframe-schedulerd")).unwrap(),
        good.bytes
    );
    assert_eq!(there.services(), services);
    let left: Vec<_> = fs::read_dir(&base)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(
        !left
            .iter()
            .any(|name| name.to_string_lossy().starts_with("new.")),
        "{left:?}"
    );
}

#[test]
fn a_service_that_does_not_start_can_be_tried_again_or_removed() {
    let there = Box::new();
    there.program(
        "systemctl",
        "[ \"$2\" != show ] || echo inactive; [ \"$2\" != restart ] || { echo 'no such luck' >&2; exit 1; }",
    );
    let shared = there.shared();
    let program = Program::new(SCHEDULER.as_bytes().to_vec());
    let why = shared.put_there(&there, &program).unwrap_err();
    assert_eq!(why, "The box: no such luck");
    // Its credential was said before that.
    assert!(kept(&shared).token.is_some());
    assert_eq!(shared.lock().host("box")["state"], "unfinished");
    let stop = shared.working(Doing::Removing);
    shared.remove("box", &stop).unwrap();
    assert_eq!(shared.lock().host("box")["state"], "removing");
}

#[test]
fn a_computer_is_looked_at_before_anything_is_put_there() {
    let there = Box::new();
    there.program("sheprd-acp", "");
    let shared = there.shared();
    let stop = shared.working(Doing::Looking);
    shared.look("box", &stop).unwrap();
    let host = shared.lock().host("box");
    assert_eq!(
        (&host["state"], &host["chats"]),
        (&json!("review"), &json!(true))
    );
    assert_eq!(host["system"], "Linux · x86_64");
    assert!(!there.home.path().join(".local").exists());

    there.program("systemctl", "exit 1");
    let why = shared.look("box", &stop).unwrap_err();
    assert!(why.contains("no systemd user services"), "{why}");
    there.program("uname", "[ \"$1\" = -s ] && echo FreeBSD || echo amd64");
    let why = shared.look("box", &stop).unwrap_err();
    assert!(
        why.starts_with("There is no scheduler for The box (FreeBSD amd64)"),
        "{why}"
    );
}

#[test]
fn a_scheduler_that_cannot_be_stopped_is_not_forgotten() {
    let there = Box::new();
    let shared = there.shared();
    let program = Program::new(SCHEDULER.as_bytes().to_vec());
    shared.put_there(&there, &program).unwrap();
    let base = there.base(&kept(&shared));
    for lost in ["exit 1", "[ \"$2\" != show ] || echo active"] {
        there.program("systemctl", lost);
        let stop = shared.working(Doing::Removing);
        let why = shared.remove("box", &stop).unwrap_err();
        assert_eq!(why, "The box: the scheduler could not be stopped");
        assert!(base.join("moonframe-schedulerd").exists());
        assert!(read(&shared.file).hosts.contains_key("box"));
    }
}

#[test]
fn a_stopped_copy_keeps_the_computer_until_it_has_ended() {
    let there = Box::new();
    let shared = Arc::new(there.shared());
    let copying = |step| Doing::Installing {
        found: None,
        step,
        sent: 0,
        size: 0,
    };
    let stop = shared.working(copying(Step::Copy));
    shared.stop("box");
    assert!(stop.load(Ordering::Acquire));
    assert_eq!(shared.lock().host("box")["state"], "stopping");
    // Another install does not begin beside it.
    shared.begin("box".to_owned(), copying(Step::Check), |_, _, _| Ok(()));
    assert!(shared.lock().is_doing("box", &stop));
    // What was cut short changed nothing there.
    let machine = shared.computers.machine("box").unwrap();
    let program = Program::new(SCHEDULER.as_bytes().to_vec());
    let put = shared.put("box", &stop, &machine, Target::LinuxIntel, &program);
    assert!(put.is_err());
    let base = there.base(&kept(&shared));
    assert!(!base.join("moonframe-schedulerd").exists() && !base.join("state").exists());

    // Stopped before the copy, it never begins one.
    shared.lock().work.clear();
    let stop = shared.working(copying(Step::Download));
    shared.stop("box");
    assert!(shared.lock().work.is_empty());
    let put = shared.put("box", &stop, &machine, Target::LinuxIntel, &program);
    assert_eq!(put.unwrap_err(), "stopped");
    // And a whole copy is put to use.
    let stop = shared.working(copying(Step::Start));
    shared.stop("box");
    assert!(!stop.load(Ordering::Acquire));
}

#[test]
fn work_that_was_stopped_says_nothing_more() {
    let there = Box::new();
    let shared = there.shared();
    let old = shared.working(Doing::Looking);
    shared.stop("box");
    assert!(old.load(Ordering::Acquire));
    let new = shared.working(Doing::Removing);
    shared.step("box", &old, Step::Start);
    shared.look("box", &old).unwrap();
    assert_eq!(shared.lock().host("box")["state"], "removing");
    // A removal is not left half-way.
    shared.stop("box");
    assert!(!new.load(Ordering::Acquire));
}

#[test]
fn what_a_login_shell_says_is_not_taken_for_an_answer() {
    let mut heard = Heard::default();
    let mut steps = Vec::new();
    let mut listening = Listening {
        heard: &mut heard,
        line: Vec::new(),
        step: |step| steps.push(step),
    };
    let token = "a".repeat(64);
    let said = format!("done\ntoken {token}\n{MARK}\nstep verify\ntoken short\nsta");
    io::Write::write_all(&mut listening, said.as_bytes()).unwrap();
    io::Write::write_all(&mut listening, b"ys\n").unwrap();
    assert_eq!(steps, [Step::Verify]);
    assert!(heard.stays && !heard.done && heard.token.is_none());
}

#[test]
fn a_mac_runs_it_as_a_launch_agent() {
    let there = Box::new();
    there.program("uname", "[ \"$1\" = -s ] && echo Darwin || echo arm64");
    // `gui/` takes none: nobody is at its screen.
    there.program(
        "launchctl",
        "[ \"$1\" != print ] || exit 113\necho \"$*\" >>\"$HOME/services\"\ncase $2 in gui/*) exit 1 ;; esac\n\
         [ \"$1\" != bootstrap ] || echo restart >>\"$HOME/services\"",
    );
    let shared = there.shared();
    let program = Program::new(SCHEDULER.as_bytes().to_vec());
    shared.put_on(&there, Target::MacArm, &program).unwrap();
    let on = kept(&shared);
    assert!(on.stays);
    let label = format!("dev.moonframe.scheduler.{}", on.key);
    let agents = there.home.path().join("Library/LaunchAgents");
    let plist = fs::read_to_string(agents.join(format!("{label}.plist"))).unwrap();
    let base = there.base(&on);
    for line in [
        format!("<string>{label}</string>"),
        format!(
            "<string>{}</string>",
            base.join("moonframe-schedulerd").display()
        ),
        format!("<string>{}</string>", base.join("state").display()),
    ] {
        assert!(plist.contains(&line), "{line} is not in {plist}");
    }
    assert!(there.services().contains("bootstrap user/"));
    let stop = shared.working(Doing::Removing);
    shared.remove("box", &stop).unwrap();
    assert!(there.services().contains("bootout user/"));
    assert_eq!(fs::read_dir(&agents).unwrap().count(), 0);
    assert!(!base.exists());
}

/// Against a real computer, or a container of one, reached by the JSON list of
/// words `MOONFRAME_TEST_COMPUTER`, with the programs of
/// `MOONFRAME_SCHEDULER_BUILDS`. It installs, updates and removes there.
#[test]
#[ignore = "installs a service on the computer MOONFRAME_TEST_COMPUTER names"]
fn a_real_computer_runs_it() {
    let words: Value =
        serde_json::from_str(&std::env::var("MOONFRAME_TEST_COMPUTER").unwrap()).unwrap();
    let there = Box::new();
    let settings = json!({ "machines": [{ "id": "box", "name": "The box", "command": words }] });
    let shared = Shared {
        computers: Computers::new(&settings, false),
        ..there.shared()
    };
    for _ in 0..2 {
        let stop = shared.working(Doing::Installing {
            found: None,
            step: Step::Check,
            sent: 0,
            size: 0,
        });
        shared.install("box", &stop).unwrap();
        let host = shared.lock().host("box");
        assert_eq!(
            (&host["step"], &host["sent"]),
            (&json!("start"), &host["size"])
        );
    }
    let on = kept(&shared);
    assert!(on.stays, "it ends as the user logs out");
    let machine = shared.computers.machine("box").unwrap();
    let base = format!("$HOME/.local/share/moonframe/schedulers/{}", on.key);
    let ask = format!(
        "MOONFRAME_SCHEDULER_TOKEN={} {base}/moonframe-schedulerd admin {base}/state simple reviews",
        on.token.unwrap()
    );
    let said = machine.run(&ask, 4096).unwrap();
    assert!(String::from_utf8_lossy(&said).contains("\"ok\":true"));
    let stop = shared.working(Doing::Removing);
    shared.remove("box", &stop).unwrap();
    assert!(machine.run(&format!("ls {base}"), 4096).is_err());
}
