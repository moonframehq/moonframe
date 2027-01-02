use {
    crate::remote::scripts::*,
    serde_json::json,
    std::{path::Path, process::Command},
};

/// Runs `script` as the other computer would, with `home` as its home.
fn run(home: &Path, script: &str) -> (Option<i32>, String) {
    run_with("/usr/bin:/bin", home, script)
}

/// The same, with only the programs in the folders of `path`.
fn run_with(path: &str, home: &Path, script: &str) -> (Option<i32>, String) {
    let output = Command::new("/bin/sh")
        .args(["-c", script])
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    (output.status.code(), said)
}

fn place() -> Place {
    Place::new(&EndpointId::random(), "window-7")
}

#[test]
fn a_place_is_only_what_our_own_scripts_make() {
    let place = place();
    let first = place.cwd();
    assert!(
        first.starts_with("~/.local/state/moonframe/chats/"),
        "{first}"
    );
    assert_eq!(Place::of(&first), Some(place.clone()));
    let there = format!("/home/me/{}", first.trim_start_matches("~/"));
    assert_eq!(place.found(&there), Some(there.clone()));
    assert_eq!(Place::of(&there).unwrap().cwd(), there);
    assert_eq!(place.found(&first), None, "not said where");
    let key = first.split('/').nth(5).unwrap();
    let other = EndpointId::random();
    for odd in [
        "/etc".to_owned(),
        "/Users/me/.config/moonframe/profiles/simple/mods/window-1".to_owned(),
        there.replace("window-7", "window-8"),
        there.replace("window-7", "window-"),
        there.replace("window-7", "x'y-7"),
        there.replace(key, other.as_str()),
        there.replace(key, ".."),
        there.replace("/home/me", "/home/me/.."),
        there.replace("/home/me", "/home/me\n/x"),
        there.replace("moonframe/chats", "elsewhere"),
    ] {
        assert_eq!(place.found(&odd), None, "{odd}");
    }
}

#[test]
fn a_computer_without_the_program_says_so() {
    let home = tempfile::tempdir().unwrap();
    let endpoint = EndpointId::random();
    let place = place();
    let start = start(&Start {
        place: &place,
        endpoint: &endpoint,
        agent: "claude",
        load: None,
        thread_id: None,
        settings: None,
        asks: true,
        tools: false,
        worker: None,
        own_servers: false,
        plugins: Vec::new(),
    });
    // One may be installed for all users of the computer the test runs on.
    let installed = ["Sheprd", "Herdr"]
        .iter()
        .any(|app| Path::new(&format!("/Applications/{app}.app/Contents/MacOS")).is_dir());
    if installed {
        return;
    }
    // Nor from a package, in `/usr/bin`: no programs at all.
    let none = tempfile::tempdir().unwrap();
    let path = none.path().to_str().unwrap();
    for script in [probe(), agents(), multiplex(), start] {
        assert_eq!(run_with(path, home.path(), &script).0, Some(NO_PROGRAM));
    }
    assert!(
        !home.path().join(".local").exists(),
        "nothing is left there"
    );
}

#[test]
fn what_never_ran_is_gone_and_ends_at_once() {
    let home = tempfile::tempdir().unwrap();
    let place = place();
    let endpoint = EndpointId::random();
    let gone = (Some(0), "gone\n".to_owned());
    assert_eq!(run(home.path(), &look(&place, &endpoint)), gone);
    let ended = (Some(0), "ended\n".to_owned());
    assert_eq!(run(home.path(), &end(&place)), ended);
    // A number left from before is another process's by now.
    let folder = home.path().join(place.cwd().trim_start_matches("~/"));
    std::fs::create_dir_all(&folder).unwrap();
    let pid = folder.parent().unwrap().join("pid");
    std::fs::write(&pid, std::process::id().to_string()).unwrap();
    assert_eq!(run(home.path(), &look(&place, &endpoint)), gone);
    assert_eq!(run(home.path(), &end(&place)), ended);
    assert!(!pid.exists());
}

#[test]
fn a_window_is_read_once_until_it_changes() {
    let home = tempfile::tempdir().unwrap();
    let place = place();
    let read = |had| run(home.path(), &window(&place, had)).1;
    assert_eq!(read(None), "none\n");
    let folder = home.path().join(place.cwd().trim_start_matches("~/"));
    std::fs::create_dir_all(folder.join("components")).unwrap();
    std::fs::write(folder.join("components/row.luau"), "row").unwrap();
    assert_eq!(read(None), "none\n", "no main.luau yet");
    std::fs::write(folder.join("main.luau"), "main\n").unwrap();
    std::fs::write(folder.join("notes.txt"), "no").unwrap();
    std::fs::write(home.path().join("secret.luau"), "secret").unwrap();
    std::os::unix::fs::symlink(home.path().join("secret.luau"), folder.join("a.luau")).unwrap();
    let first = read(None);
    let (sum, files) = first.split_once('\n').unwrap();
    assert_eq!(
        files,
        "file 5 main.luau\nmain\nfile 3 components/row.luau\nrow"
    );
    let sum = sum.strip_prefix("sum ").unwrap().parse().unwrap();
    assert_eq!(read(Some(sum)), "same\n");
    std::fs::write(folder.join("main.luau"), "more\n").unwrap();
    assert!(read(Some(sum)).contains("more"));
}

#[test]
fn a_file_goes_in_a_folder_of_its_own_and_only_whole() {
    let home = tempfile::tempdir().unwrap();
    let place = place();
    let keep = |size| {
        let script = receive(&place, "it's a.txt", size);
        run(home.path(), &format!("printf notes | {{ {script} }}"))
    };
    let folder = home.path().join(place.cwd().trim_start_matches("~/"));
    for n in 1..=2 {
        let there = folder.join(format!("files/{n}/it's a.txt"));
        assert_eq!(keep(5), (Some(0), format!("at {}\n", there.display())));
        assert_eq!(std::fs::read_to_string(there).unwrap(), "notes");
    }
    assert_eq!(keep(6).0, Some(1));
    assert!(!folder.join("files/3/it's a.txt").exists());
}

#[test]
fn what_a_chat_starts_with_is_never_run_by_the_shell() {
    let odd = "x'; touch /tmp/moonframe-odd; '";
    let script = start(&Start {
        place: &place(),
        endpoint: &EndpointId::random(),
        agent: odd,
        load: Some(odd),
        thread_id: None,
        settings: Some(odd),
        asks: false,
        tools: false,
        worker: None,
        own_servers: false,
        plugins: Vec::new(),
    });
    let quoted = shell_quote(odd);
    let named = script.matches("touch").count();
    assert!(named >= 3);
    assert_eq!(script.matches(&quoted).count(), named);
}

#[test]
fn a_file_that_is_a_link_is_not_the_windows() {
    let home = tempfile::tempdir().unwrap();
    // As the script that starts a chat says it: with links followed.
    let root = home.path().canonicalize().unwrap();
    let folder = root.join(place().cwd().trim_start_matches("~/"));
    std::fs::create_dir_all(&folder).unwrap();
    let there = Place::of(folder.to_str().unwrap()).unwrap();
    let ask = |name: &str| {
        let path = folder.join(name).to_str().unwrap().to_owned();
        run(home.path(), &plain(&there, &[path])).1
    };
    assert_eq!(ask("main.luau"), "plain\n", "one being made");
    std::fs::write(folder.join("main.luau"), "x").unwrap();
    assert_eq!(ask("main.luau"), "plain\n");
    assert_eq!(ask("components/row.luau"), "plain\n");
    // One that is not whole would be looked for in another folder.
    for other in ["main.luau", "./main.luau", "/tmp/main.luau"] {
        let said = run(home.path(), &plain(&there, &[other.to_owned()])).1;
        assert_eq!(said, "", "{other}");
    }
    std::os::unix::fs::symlink(root.join(".bashrc"), folder.join("a.luau")).unwrap();
    assert_eq!(ask("a.luau"), "");
    std::os::unix::fs::symlink(&root, folder.join("components")).unwrap();
    assert_eq!(ask("components/row.luau"), "");
}

#[test]
fn moltis_keeps_the_remote_thread_and_requires_the_saved_session() {
    let id = herdr_chat_protocol::thread::ThreadId::random();
    let script = start(&Start {
        place: &place(),
        endpoint: &EndpointId::random(),
        agent: "moltis",
        load: Some("our saved session"),
        thread_id: Some(id),
        worker: None,
        own_servers: false,
        plugins: Vec::new(),
        settings: None,
        asks: false,
        tools: false,
    });
    assert!(script.contains(&format!(
        "--thread {} --resume {}",
        shell_quote(&id.to_string()),
        shell_quote("our saved session")
    )));
    assert!(!script.contains("--load"));
    assert!(script.contains(&format!(
        "export SHEPRD_PROVIDER_PROFILE={}",
        crate::models::profile()
    )));
}

/// Starts a chat there with a program whose help says `help`, and answers with
/// what the script said and what the program was started with. The agent gets
/// this computer's tools when there are `plugins`' to go with them.
fn started(help: &str, own_servers: bool, plugins: Vec<elsewhere::Tool>) -> (Vec<u8>, String) {
    use std::os::unix::{fs::PermissionsExt as _, net::UnixListener};
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join(".herdr/bin");
    std::fs::create_dir_all(&bin).unwrap();
    // Listens at once: its socket was made before it ran.
    let _socket = UnixListener::bind(home.path().join("s")).unwrap();
    let program = bin.join("sheprd-acp");
    let fake = format!(
        "#!/bin/sh
if [ \"$1\" = --help ]; then echo '{help}'; exit 0; fi
echo \"$*\" >\"$HOME/words\"
mkdir -p \"$HOME/.local/state/sheprd/chats\"
mv \"$HOME/s\" \"$HOME/.local/state/sheprd/chats/${ENDPOINT_ENV}.sock\"
exec sleep 3
"
    );
    std::fs::write(&program, fake).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Its folder is known, as tools are only given then.
    let root = home.path().canonicalize().unwrap();
    let cwd = place().cwd().replacen('~', root.to_str().unwrap(), 1);
    let script = start(&Start {
        place: &Place::of(&cwd).unwrap(),
        endpoint: &EndpointId::random(),
        agent: "claude",
        load: None,
        thread_id: None,
        settings: None,
        asks: false,
        tools: !plugins.is_empty(),
        worker: None,
        own_servers,
        plugins,
    });
    let (code, said) = run(home.path(), &script);
    assert_eq!(code, Some(0), "{said}");
    let words = std::fs::read_to_string(home.path().join("words")).unwrap();
    (said.into_bytes(), words)
}

/// An agent there gets the servers set up in Sheprd there only where the app
/// keeps none of its own, or it is said.
#[test]
fn an_app_with_its_own_servers_leaves_out_the_ones_of_sheprd_there() {
    let (said, words) = started("  --no-gateway  Leave out", true, Vec::new());
    assert!(words.starts_with("--headless --no-gateway "), "{words}");
    assert!(!has_sheprds(&said));
    let (said, words) = started("  --name NAME", true, Vec::new());
    assert!(!words.contains("--no-gateway"), "{words}");
    assert!(has_sheprds(&said));
    let (said, words) = started("  --no-gateway  Leave out", false, Vec::new());
    assert!(!words.contains("--no-gateway"), "{words}");
    assert!(!has_sheprds(&said));
}

#[test]
fn leaving_out_the_servers_of_sheprd_there_keeps_the_tools_of_plugins() {
    let tool = elsewhere::Tool {
        name: "notes__find".to_owned(),
        listed: json!({ "name": "notes__find", "inputSchema": { "type": "object" } }),
        unasked: false,
    };
    let help = "  --mcp-server JSON  --no-gateway  Leave out";
    let (said, words) = started(help, true, vec![tool]);
    assert!(words.starts_with("--headless --mcp-server {"), "{words}");
    assert!(words.contains(" --no-gateway --cwd "), "{words}");
    assert!(tools::gave(&said) && !has_sheprds(&said));
}

#[test]
fn worker_launch_appends_one_direct_server_for_new_and_loaded_sessions() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let cwd = place().cwd().replacen('~', root.to_str().unwrap(), 1);
    let there = Place::of(&cwd).unwrap();
    let worker = Worker::parse("Build_7-a").unwrap();
    for (load, tools) in [(None, false), (Some("saved session"), true)] {
        let endpoint = EndpointId::random();
        let mut request = Start {
            place: &there,
            endpoint: &endpoint,
            agent: "codex",
            load,
            thread_id: None,
            settings: None,
            asks: false,
            tools,
            worker: None,
            own_servers: true,
            plugins: Vec::new(),
        };
        let plain = start(&request);
        assert!(!plain.contains("simple-worker"));
        request.worker = Some(&worker);
        let script = start(&request);
        assert_eq!(script.replace(&worker.offer(), ""), plain);
        assert_eq!(script.contains("--load"), load.is_some());
        assert_eq!(script.contains("their-computer"), tools);
        // Let /bin/sh parse the real argument line, including any earlier server.
        let append = script
            .lines()
            .find(|line| line.starts_with("set -- \"$@\" --mcp-server "))
            .unwrap();
        let earlier = if tools {
            "set -- --mcp-server desktop"
        } else {
            "set --"
        };
        let (code, said) = run(
            home.path(),
            &format!("{earlier}\n{append}\nprintf '%s\\n' \"$@\""),
        );
        assert_eq!(code, Some(0));
        let mut args = said.lines();
        if tools {
            assert_eq!(args.next(), Some("--mcp-server"));
            assert_eq!(args.next(), Some("desktop"));
        }
        assert_eq!(args.next(), Some("--mcp-server"));
        let server: serde_json::Value = serde_json::from_str(args.next().unwrap()).unwrap();
        assert_eq!(
            server,
            json!({"name":"simple-worker","command":"simple-worker-host",
            "args":["mcp","--target","Build_7-a"],"env":[]})
        );
        assert_eq!(args.next(), None);
    }
}

#[test]
fn worker_preflight_stops_before_launch_without_support_or_host() {
    let home = tempfile::tempdir().unwrap();
    let offer = Worker::parse("box").unwrap().offer();
    let check = |script: &str| {
        let (code, said) = run(home.path(), &format!("{script}\necho started"));
        assert_eq!(code, Some(1));
        assert!(said.is_empty());
    };
    check(&format!("program=/usr/bin/false\n{offer}"));
    let (_, host) = offer.split_once("command -v").unwrap();
    check(&format!("PATH=/nonexistent\ncommand -v{host}"));
}
