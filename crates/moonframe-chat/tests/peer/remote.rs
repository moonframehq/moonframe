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
/// Where the chat there works, how its last request was answered.
const ALLOWED: &str = "allowed";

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

/// What a prompt `edit <file>` has the agent ask for: a change of that file in
/// the folder it works in.
pub(crate) fn edit(prompt: &str, id: u64) -> Vec<Change> {
    let Some(name) = prompt.strip_prefix("edit ") else {
        return Vec::new();
    };
    let path = std::env::current_dir().unwrap().join(name);
    let entry = json!({ "id": id, "kind": { "type": "tool", "call_id": name, "title": "Edit",
        "kind": "edit", "status": "pending", "locations": [path],
        "content": [{ "type": "diff", "path": path, "new": "x" }] } });
    let asked = json!({ "id": 7, "title": "Edit", "call_id": name,
        "options": [{ "id": "yes", "name": "Yes", "kind": "allow_once" }] });
    vec![
        Change::Push {
            entry: serde_json::from_value(entry).unwrap(),
        },
        Change::PermissionAsked {
            permission: serde_json::from_value(asked).unwrap(),
        },
    ]
}

/// The app answered: it is no longer asked, and a file says how.
pub(crate) fn allowed(
    transcript: &mut Transcript,
    cursor: &mut Cursor,
    id: herdr_chat_protocol::CommandId,
    option: &str,
) -> Vec<ServerMessage> {
    fs::write(Path::new(ALLOWED), option).unwrap();
    let change = Change::PermissionResolved {
        id: transcript.permissions[0].id,
    };
    cursor.seq += 1;
    transcript.apply(&change).unwrap();
    let cursor = *cursor;
    vec![
        ServerMessage::Change { change, cursor },
        ServerMessage::Ack { id, rejected: None },
    ]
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
        // A login shell there says hello first, and is a Mac's where there is one.
        let shell = if Path::new("/bin/zsh").exists() {
            "/bin/zsh"
        } else {
            "/bin/sh"
        };
        let reach = format!(
            "if [ -e '{home}/off' ]; then exit 255; fi; echo Welcome; export HOME='{home}'; \
             export XDG_STATE_HOME='{home}/.local/state'; exec {shell} -c \"$1\""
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
    // Kept under the chat's own key, as its folder there is.
    let key = there.chat().file_name().unwrap().to_owned();
    let kept = user
        .join("mods/window-1/remote")
        .join(key)
        .join("main.luau");
    app.wait("the window", |_| fs::read_to_string(&kept).ok());

    // It edits that window unasked, but not a link in it, which could be any
    // file there.
    app.send(&json!({ "prompt": "edit main.luau", "chat": chat }));
    let answered = cwd.join(ALLOWED);
    app.wait("the edit is allowed", |_| {
        fs::read_to_string(&answered).ok()
    });
    app.chat("it is no longer asked", |chat| chat["waiting"] != true);
    fs::remove_file(&answered).unwrap();
    symlink(there.home.join("other"), cwd.join("odd.luau")).unwrap();
    app.anew();
    app.send(&json!({ "prompt": "edit odd.luau", "chat": chat }));
    app.chat("it asks", |chat| chat["waiting"] == true);
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        app.chats.tick(&app.host);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!answered.exists());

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

    // One sent while the computer is away goes with its file once it is back,
    // and what is sent after it stays behind it.
    app.anew();
    there.turn_off();
    app.chat("it is off once more", |chat| {
        chat["host"]["away"].is_string()
    });
    app.send(&json!({ "prompt": "five", "chat": chat, "files": [file] }));
    app.send(&json!({ "prompt": "six", "chat": chat }));
    there.turn_on();
    app.send(&json!({ "focus": chat, "wake": true }));
    app.shows("heard six");
    let shown = app.chat("both are there", |chat| chat["status"] == "live");
    let view = shown["view"]["rows"].to_string();
    assert!(view.find("heard five").unwrap() < view.find("heard six").unwrap());
    assert!(cwd.join("files/2/notes.txt").exists());

    // The computer starts again: its program is gone, and goes on when asked.
    app.anew();
    let pid = there.pid();
    kill(&pid);
    there.cut();
    app.chat("it ended", |chat| chat["status"] == "ended");
    // It was live before that too.
    app.anew();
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
