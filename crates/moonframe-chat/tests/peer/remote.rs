//! Another computer: a home folder of its own on this one, reached by a
//! command as `ssh` would be, with this executable installed as its chat
//! program. What happens to computers happens to it.

use {
    super::*,
    herdr_chat_protocol::mux::{self, Mux},
    moonframe_providers::Editable,
    std::{
        fs,
        io::{self, Read, Write},
        os::unix::fs::symlink,
        path::PathBuf,
    },
};

/// Where a connection's process id is, to cut it.
const LINE: &str = "line";

/// `sheprd-acp multiplex`: each stream is a connection to one chat.
pub(crate) fn multiplex() {
    fs::write(
        Path::new(&std::env::var_os("HOME").unwrap()).join(LINE),
        std::process::id().to_string(),
    )
    .unwrap();
    let host = Mux::host(mux::MAX_STREAMS);
    let sends = host.clone();
    thread::spawn(move || sends.send_loop(io::stdout()));
    let accepts = host.clone();
    thread::spawn(move || {
        while let Some((endpoint, stream)) = accepts.accept() {
            thread::spawn(move || {
                let address = endpoint_address(&endpoint).unwrap();
                let Ok(chat) = Connection::connect(&address, Duration::from_secs(1)) else {
                    stream.close_with(mux::CloseReason::Unreachable);
                    return;
                };
                let (mut from_chat, mut to_chat, closer) = chat.split().unwrap();
                let (mut to_app, mut from_app) = (stream.clone(), stream.clone());
                thread::spawn(move || {
                    let _ = copy(&mut from_app, &mut to_chat);
                    closer.close();
                });
                let _ = copy(&mut from_chat, &mut to_app);
                stream.close();
            });
        }
    });
    let _ = host.receive_loop(io::stdin());
}

fn copy(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut bytes = [0; 4096];
    loop {
        let read = from.read(&mut bytes)?;
        if read == 0 {
            return Ok(());
        }
        to.write_all(&bytes[..read])?;
    }
}

/// The other computer, whose home is `home`; `off` in it means it is.
struct There {
    home: PathBuf,
}

impl There {
    fn new(folder: &Path) -> Self {
        let home = folder.join("r");
        fs::create_dir_all(home.join(".local/bin")).unwrap();
        let program = home.join(".local/bin/sheprd-acp");
        symlink(std::env::current_exe().unwrap(), program).unwrap();
        Self { home }
    }

    /// The setting that names it.
    fn machine(&self) -> Value {
        let home = self.home.display();
        // A login shell there says hello first.
        let reach = format!(
            "if [ -e '{home}/off' ]; then exit 255; fi; echo Welcome; export HOME='{home}'; \
             export XDG_STATE_HOME='{home}/.local/state'; exec /bin/sh -c \"$1\""
        );
        json!({ "id": "box", "name": "The box", "command": ["/bin/sh", "-c", reach, "ssh"] })
    }

    fn turn_off(&self) {
        fs::write(self.home.join("off"), "").unwrap();
        self.cut();
    }

    fn turn_on(&self) {
        fs::remove_file(self.home.join("off")).unwrap();
    }

    fn cut(&self) {
        kill(&fs::read_to_string(self.home.join(LINE)).unwrap());
    }

    /// The folder of the only chat there.
    fn chat(&self) -> PathBuf {
        let chats = self.home.join(".local/state/moonframe/chats");
        let mut chats = fs::read_dir(chats).unwrap();
        chats.next().unwrap().unwrap().path()
    }

    fn pid(&self) -> String {
        fs::read_to_string(self.chat().join("pid")).unwrap()
    }
}

fn kill(pid: &str) {
    let ended = Program::new("kill").args(["-KILL", pid.trim()]).status();
    assert!(ended.unwrap().success());
}

fn runs(pid: &str) -> bool {
    let there = Program::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status();
    there.unwrap().success()
}

fn open(folder: &Path, there: &There) -> App {
    let settings = json!({
        "starters": ["shell"], "program": std::env::current_exe().unwrap(), "history": true,
        "builds": true, "cwd": "user:mods", "store": folder.join("there.json"),
        "machines": [there.machine()],
    });
    App::with(folder, &settings)
}

impl App {
    /// Waits until the first chat is as `is` has it.
    fn chat(&mut self, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        self.wait(what, move |event| {
            let Event::Published { data, .. } = event else {
                return None;
            };
            let chat = to_json(data)["chats"][0].clone();
            is(&chat).then_some(chat)
        })
    }

    /// Forgets what was said so far.
    fn anew(&mut self) {
        self.seen.lock().unwrap().clear();
    }
}

pub(crate) fn a_chat_on_another_computer_outlives_what_happens_to_it(folder: &Path) {
    let there = There::new(folder);
    let user = folder.join("user");
    moonframe_providers::set_editable(Editable {
        layers: vec![("user".to_owned(), user.clone())],
        ..Editable::default()
    });
    let mut app = open(folder, &there);
    app.send(&json!({ "look_host": "box" }));
    app.wait("its agents", |event| {
        let Event::Published { data, .. } = event else {
            return None;
        };
        let host = &to_json(data)["hosts"][0];
        (host["state"] == "ready" && host["agents"] == json!(["claude"])).then_some(())
    });

    app.send(&json!({ "start": "claude", "host": "box", "cwd": "user:mods/window-*" }));
    let started = app.answer("start");
    assert_eq!(started["ok"], true, "{started}");
    let chat = started["chat"].clone();
    app.send(&json!({ "prompt": "one", "chat": chat }));
    app.shows("heard one");
    assert_eq!(app.answer("prompt")["ok"], true);
    let shown = app.chat("it is there", |chat| chat["status"] == "live");
    assert_eq!(shown["host"]["name"], "The box");
    let cwd = there.chat().join("window-1").canonicalize().unwrap();
    assert_eq!(shown["cwd"], json!(cwd));
    assert_eq!(fs::read_dir(user.join("mods/window-1")).unwrap().count(), 0);

    // The connection drops: the same chat is there again.
    app.anew();
    there.cut();
    app.chat("it is noticed", |chat| chat["status"] == "reconnecting");
    app.send(&json!({ "prompt": "two", "chat": chat }));
    app.shows("heard two");

    // Its agent writes a window, which is read as the turn ends.
    fs::write(cwd.join("main.luau"), "return {}\n").unwrap();
    app.send(&json!({ "prompt": "three", "chat": chat }));
    let kept = user.join("mods/window-1/remote/main.luau");
    app.wait("the window", |_| fs::read_to_string(&kept).ok());

    // It is off, which is said, and what was said stays.
    app.anew();
    there.turn_off();
    let shown = app.chat("it is off", |chat| chat["host"]["away"].is_string());
    assert_eq!(shown["status"], "reconnecting");
    assert!(shown["view"].to_string().contains("heard two"));
    // The app starts again meanwhile, then the computer.
    drop(app);
    let mut app = open(folder, &there);
    app.send(&json!({ "focus": chat }));
    app.chat("it is still off", |chat| {
        chat["host"]["away"].is_string() && chat["view"].to_string().contains("heard two")
    });
    there.turn_on();
    app.send(&json!({ "focus": chat, "wake": true }));
    app.shows("heard three");

    // A file sent with a prompt is copied there first.
    let file = folder.join("notes.txt");
    fs::write(&file, "some notes").unwrap();
    app.send(&json!({ "prompt": "four", "chat": chat, "files": [file] }));
    app.shows("heard four");
    let copied = fs::read_to_string(cwd.join("files/1/notes.txt"));
    assert_eq!(copied.unwrap(), "some notes");

    // The computer starts again: its program is gone, and goes on when asked.
    app.anew();
    let pid = there.pid();
    kill(&pid);
    there.cut();
    app.chat("it ended", |chat| chat["status"] == "ended");
    app.send(&json!({ "resume": chat }));
    app.chat("it runs again", |chat| chat["status"] == "live");
    let next = there.pid();
    assert_ne!(pid, next);

    // Closed while the computer is off, it ends once that is back.
    app.anew();
    there.turn_off();
    app.chat("it is off again", |chat| chat["host"]["away"].is_string());
    app.send(&json!({ "close": chat }));
    app.wait("it is closed", |event| match event {
        Event::Published { data, .. } => (to_json(data)["chats"] == json!([])).then_some(()),
        _ => None,
    });
    assert!(runs(&next));
    drop(app);
    there.turn_on();
    let mut app = open(folder, &there);
    app.wait("its program ends", |_| (!runs(&next)).then_some(()));
    // What the agent made there is left to the user.
    assert!(cwd.join("main.luau").exists());
}
