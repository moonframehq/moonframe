use {
    super::{answers, freely, plugins},
    herdr_chat_protocol::{Command, Transcript},
    moonframe_providers::Editable,
    serde_json::{Value, json},
    std::path::PathBuf,
};

const CHECK: &str = "\"/x/moonframe\" --profile simple --check";

struct Rig {
    dir: tempfile::TempDir,
    window: PathBuf,
    editable: Editable,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user");
    let window = user.join("mods/window-1");
    std::fs::create_dir_all(&window).unwrap();
    std::fs::create_dir_all(user.join("mods/window-2")).unwrap();
    for layer in ["app", "toolbox", "user"] {
        let components = dir.path().join(layer).join("components");
        std::fs::create_dir_all(&components).unwrap();
        for name in ["card.luau", "notes.txt"] {
            std::fs::write(components.join(name), "").unwrap();
        }
    }
    std::fs::write(dir.path().join("app/main.luau"), "").unwrap();
    Rig {
        window,
        editable: Editable {
            layers: vec![
                ("toolbox".to_owned(), dir.path().join("toolbox")),
                ("app".to_owned(), dir.path().join("app")),
                ("user".to_owned(), user),
            ],
            check: CHECK.to_owned(),
            ..Editable::default()
        },
        dir,
    }
}

impl Rig {
    fn path(&self, path: &str) -> String {
        self.window.join(path).display().to_string()
    }

    /// Whether a request about `tool` is answered, with `more` in it.
    fn answers_with(&self, tool: Value, more: Value) -> bool {
        let transcript = asking(tool, more);
        answered(&answers(&transcript, &self.window, Some(&self.editable)))
    }

    fn answers(&self, tool: Value) -> bool {
        self.answers_with(tool, json!({}))
    }

    fn edits(&self, path: &str) -> bool {
        self.answers(edit(path))
    }
}

/// A transcript whose agent asks about `tool`, with `more` in the request.
fn asking(tool: Value, more: Value) -> Transcript {
    let mut call = json!({ "type": "tool", "call_id": "c", "title": "Write" });
    call.as_object_mut()
        .unwrap()
        .extend(tool.as_object().unwrap().clone());
    let mut asked = json!({
        "id": 7, "call_id": "c", "title": "Write",
        "options": [
            { "id": "always", "kind": "allow_always", "name": "Always" },
            { "id": "once", "kind": "allow_once", "name": "Yes" },
            { "id": "no", "kind": "reject_once", "name": "No" },
        ],
    });
    asked
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let mut whole = serde_json::to_value(Transcript::default()).unwrap();
    whole["entries"] = json!([{ "id": 1, "kind": call }]);
    whole["permissions"] = json!([asked]);
    serde_json::from_value(whole).unwrap()
}

/// Whether that is answered, and then with "allow once".
fn answered(answers: &[Command]) -> bool {
    match answers {
        [] => false,
        [Command::Answer { option, permission }] => {
            assert_eq!((option.as_str(), permission.0), ("once", 7));
            true
        },
        other => panic!("{other:?}"),
    }
}

fn read(places: &[String]) -> Value {
    json!({ "kind": "read", "locations": places, "content": [] })
}

fn edit(path: &str) -> Value {
    json!({
        "kind": "edit", "locations": [path],
        "content": [{ "type": "diff", "path": path, "new": "return mod {}" }],
    })
}

#[test]
fn an_agent_edits_its_own_window_without_asking() {
    let rig = rig();
    assert!(rig.edits(&rig.path("main.luau")));
    assert!(rig.edits(&rig.path("parts/row.luau")));
    std::fs::write(rig.window.join("main.luau"), "").unwrap();
    assert!(rig.edits(&rig.path("main.luau")));
}

#[test]
fn app_requirements_are_only_for_the_local_window() {
    let rig = rig();
    let path = rig.path("APP.md");
    assert!(rig.edits(&path));
    std::fs::write(&path, "requirements").unwrap();
    assert!(rig.answers(read(&[format!("{path}:2")])));
    for other in [
        "notes.md",
        "parts/APP.md",
        "../window-2/APP.md",
        "../window-1/APP.md",
    ] {
        let name = rig.path(other);
        std::fs::create_dir_all(std::path::Path::new(&name).parent().unwrap()).unwrap();
        std::fs::write(&name, "other").unwrap();
        assert!(!rig.edits(&name));
        assert!(!rig.answers(read(&[path.clone(), name])));
    }
    #[cfg(unix)]
    {
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(rig.path("notes.md"), &path).unwrap();
        assert!(!rig.edits(&path));
        assert!(!rig.answers(read(&[path])));
    }
}

#[test]
fn files_elsewhere_or_of_another_kind_ask() {
    let rig = rig();
    for path in [
        "../window-2/main.luau",
        "../../providers/chat/provider.toml",
        "provider.toml",
        "run.sh",
        "/tmp/main.luau",
    ] {
        assert!(!rig.edits(&rig.path(path)), "{path}");
    }
    let other = rig.window.with_file_name("window-2").join("main.luau");
    assert!(!rig.edits(&other.display().to_string()));
}

#[test]
fn a_path_that_is_not_whole_asks() {
    let rig = rig();
    for path in [
        "main.luau",
        "~/main.luau",
        "~me/main.luau",
        " /tmp/main.luau",
        "$HOME/a.luau",
    ] {
        assert!(!rig.edits(path), "{path}");
    }
}

#[cfg(unix)]
#[test]
fn links_out_of_the_window_ask() {
    let rig = rig();
    let out = rig.window.with_file_name("window-2");
    std::os::unix::fs::symlink(&out, rig.window.join("away")).unwrap();
    std::os::unix::fs::symlink(out.join("new.luau"), rig.window.join("link.luau")).unwrap();
    assert!(!rig.edits(&rig.path("away/main.luau")));
    assert!(!rig.edits(&rig.path("link.luau")));
}

#[cfg(windows)]
#[test]
fn a_windows_path_is_taken_for_the_file_it_leads_to() {
    let rig = rig();
    let whole = rig.window.canonicalize().unwrap().display().to_string();
    let drive = whole.strip_prefix(r"\\?\").unwrap();
    let (letter, rest) = drive.split_at(1);
    // The same folder, however its drive and separators are written.
    for window in [
        whole.clone(),
        format!("{}{rest}", letter.to_lowercase()),
        format!("{}{rest}", letter.to_uppercase()),
        drive.replace('\\', "/"),
    ] {
        assert!(rig.edits(&format!(r"{window}\main.luau")), "{window}");
    }
    for path in [
        // Streams in a file, which its folder doesn't show.
        format!(r"{drive}\main.luau:hidden.luau"),
        format!(r"{drive}\run.cmd:main.luau"),
        // No separators to Windows here, but maybe to the agent.
        format!(r"{whole}\a/../../window-2/main.luau"),
        format!(r"{whole}\..\window-2\main.luau"),
        // On the drive the agent is on, or in its folder there.
        format!("{}\\main.luau", &rest[1..]),
        format!("{letter}:main.luau"),
        r"\\server\share\main.luau".to_owned(),
    ] {
        assert!(!rig.edits(&path), "{path}");
    }
}

/// A junction, which any user can make, unlike a symbolic link.
#[cfg(windows)]
#[test]
fn junctions_out_of_the_window_ask() {
    let rig = rig();
    // `mklink` takes a `/` for an option.
    let mods = rig.dir.path().join("user").join("mods");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(mods.join("window-1").join("away"))
        .arg(mods.join("window-2"))
        .status()
        .unwrap();
    assert!(made.success() && mods.join("window-1").join("away").is_dir());
    assert!(!rig.edits(&rig.path(r"away\main.luau")));
}

#[test]
fn the_apps_own_components_are_read_without_asking() {
    let rig = rig();
    let root = rig.dir.path().display().to_string();
    let reads = |paths: &[&str]| {
        let places: Vec<_> = paths.iter().map(|path| format!("{root}/{path}")).collect();
        rig.answers(read(&places))
    };
    for layer in ["app", "toolbox", "user"] {
        let folder = rig.dir.path().join(layer).join("templates");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("timer.luau"), "").unwrap();
        assert_eq!(
            reads(&[&format!("{layer}/templates/timer.luau")]),
            layer == "app"
        );
    }
    assert!(reads(&["app/components/card.luau"]));
    assert!(reads(&["toolbox/components/card.luau:20"]));
    assert!(reads(&[
        "app/components/card.luau",
        "toolbox/components/card.luau"
    ]));
    for path in [
        "app/components/none.luau",
        "app/components/notes.txt",
        "app/components",
        "app/main.luau",
        "app/components/../main.luau",
        "user/components/card.luau",
        "user/mods/window-2/main.luau",
    ] {
        assert!(!reads(&[path]), "{path}");
        assert!(!reads(&["app/components/card.luau", path]), "{path}");
    }
    assert!(!rig.answers(read(&[])));
    assert!(!rig.answers(read(&["app/components/card.luau".to_owned()])));
    let card = format!("{root}/app/components/card.luau");
    // Reading them is all it may do.
    assert!(!rig.edits(&card));
    for kind in ["search", "execute", "fetch", "other"] {
        let mut call = read(std::slice::from_ref(&card));
        call["kind"] = json!(kind);
        assert!(!rig.answers(call), "{kind}");
    }
}

#[cfg(unix)]
#[test]
fn links_out_of_the_components_ask() {
    let rig = rig();
    let root = rig.dir.path();
    let link = root.join("app/components/link.luau");
    std::os::unix::fs::symlink(root.join("app/main.luau"), &link).unwrap();
    let away = root.join("app/components/away");
    std::os::unix::fs::symlink(root.join("user/components"), &away).unwrap();
    let templates = root.join("app/templates");
    std::os::unix::fs::symlink(root.join("user/components"), &templates).unwrap();
    for path in [link, away.join("card.luau"), templates.join("card.luau")] {
        assert!(!rig.answers(read(&[path.display().to_string()])));
    }
}

#[test]
fn an_edit_that_does_not_show_all_it_touches_asks() {
    let rig = rig();
    let mine = rig.path("main.luau");
    let mut also = edit(&mine);
    also["locations"] = json!([mine, "/etc/hosts"]);
    assert!(!rig.answers(also));
    let mut told = edit(&mine);
    told["content"] = json!([{ "type": "text", "text": "a patch" }]);
    assert!(!rig.answers(told));
    let mut bare = edit(&mine);
    bare["content"] = json!([]);
    assert!(!rig.answers(bare));
    for kind in ["delete", "move", "execute", "other"] {
        let mut changed = edit(&mine);
        changed["kind"] = json!(kind);
        assert!(!rig.answers(changed), "{kind}");
    }
}

#[test]
fn an_agent_manages_the_app_with_the_apps_own_tools_only() {
    let rig = rig();
    let tool = |title: &str, more: Value| {
        let mut tool = json!({ "title": title, "kind": "other" });
        tool.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        rig.answers_with(tool, json!({}))
    };
    for name in ["look", "act", "appear", "helpers", "run"] {
        assert!(
            tool(&format!("mcp__moonframe-app__{name}"), json!({})),
            "{name}"
        );
    }
    for name in ["accounts", "account_request"] {
        let name = format!("mcp__moonframe-accounts__{name}");
        assert!(tool(&name, json!({})), "{name}");
    }
    for name in ["change", "list", "note", "open", "read", "undo"] {
        let name = format!("mcp__moonframe-boards__board_{name}");
        assert!(tool(&name, json!({})), "{name}");
    }
    for name in ["progress_open", "progress_report"] {
        let tool_name = format!("mcp__moonframe-boards__{name}");
        assert!(tool(&tool_name, json!({})), "{name}");
    }
    // It finds and proposes what to remember, but asks before it forgets any.
    for name in ["memory_add", "memory_search", "memory_update"] {
        let name = format!("mcp__moonframe-memories__{name}");
        assert!(tool(&name, json!({})), "{name}");
    }
    assert!(tool("mcp__moonframe-ssh__ssh_key", json!({})));
    for name in [
        "mcp__moonframe-boards__progress_answer",
        "mcp__moonframe-accounts__answer",
        "mcp__moonframe-memories__memory_forget",
        "mcp__moonframe-app__accounts__accounts",
        "mcp__moonframe-app__other",
        "mcp__moonframe-app__look; rm -rf ~",
        "mcp__moonframe-apps__look",
        "`mcp__moonframe-app__look`",
        "mcp__other__look",
        "look",
    ] {
        assert!(!tool(name, json!({})), "{name}");
    }
    // A sub-agent's, or a command's, title is whatever the agent says.
    for more in [
        json!({ "kind": "think" }),
        json!({ "kind": "execute" }),
        json!({ "locations": ["/etc/hosts"] }),
    ] {
        assert!(!tool("mcp__moonframe-app__look", more.clone()), "{more}");
    }
}

#[test]
fn only_the_check_itself_runs_without_asking() {
    let rig = rig();
    let run = |title: String| json!({ "kind": "execute", "title": title });
    assert!(rig.answers(run(format!("`{CHECK}`"))));
    for cut in [
        "2>&1",
        "| tail -1",
        "2>&1 | tail -30",
        "| head -n 5",
        "| tail -n5",
    ] {
        assert!(rig.answers(run(format!("`{CHECK} {cut}`"))), "{cut}");
    }
    for more in [
        "; rm -rf ~",
        "-other",
        " /etc",
        " | sh",
        " | tail -1 /etc/hosts",
        " | tail -f",
        " | tail -1 | sh",
        " | tail -n $(ls)",
        " > main.luau",
        " 2>&1 && ls",
        " &",
        "\tls",
    ] {
        assert!(!rig.answers(run(format!("`{CHECK}{more}`"))), "{more}");
    }
    assert!(!rig.answers(run(format!("`{CHECK}` (+1 more line)"))));
    assert!(!rig.answers(run("`ls`".to_owned())));
    let mut more = run(format!("`{CHECK}`"));
    more["content"] = json!([{ "type": "text", "text": "ls" }]);
    assert!(!rig.answers(more));
}

#[test]
fn what_only_the_user_can_answer_waits() {
    let mut rig = rig();
    let mine = rig.path("main.luau");
    let always = json!({ "options": [{ "id": "a", "kind": "allow_always", "name": "Always" }] });
    assert!(!rig.answers_with(edit(&mine), always));
    assert!(!rig.answers_with(edit(&mine), json!({ "call_id": "another" })));
    // A chat that works anywhere but in a window's folder.
    rig.window = rig.window.parent().unwrap().to_owned();
    assert!(!rig.edits(&mine));
}

#[test]
fn a_mode_that_never_asks_allows_what_still_waits() {
    let answered = |mode: &str, more: Value| {
        let mut asked = json!({
            "id": 7, "title": "`rm -rf build`",
            "options": [
                { "id": "always", "kind": "allow_always", "name": "Always" },
                { "id": "once", "kind": "allow_once", "name": "Yes" },
            ],
        });
        let more = more.as_object().unwrap().clone();
        asked.as_object_mut().unwrap().extend(more);
        let mut whole = serde_json::to_value(Transcript::default()).unwrap();
        whole["modes"] = json!({ "current": mode, "available": [] });
        whole["permissions"] = json!([asked]);
        let transcript: Transcript = serde_json::from_value(whole).unwrap();
        freely(&transcript)
    };
    for mode in ["bypassPermissions", "full-access", "yolo"] {
        let answers = answered(mode, json!({}));
        assert!(
            matches!(answers.as_slice(), [Command::Answer { option, permission }]
                if option == "once" && permission.0 == 7),
            "{mode}: {answers:?}"
        );
    }
    for mode in ["default", "acceptEdits", "plan", "auto"] {
        assert!(answered(mode, json!({})).is_empty(), "{mode}");
    }
    // What only the user can say: which choice, or yes to once and for all.
    let question = json!({ "question": { "text": "Which?", "options": [] } });
    assert!(answered("bypassPermissions", question).is_empty());
    let always = json!({ "options": [{ "id": "a", "kind": "allow_always", "name": "Always" }] });
    assert!(answered("bypassPermissions", always).is_empty());
}

#[test]
fn a_plan_waits_for_the_user_in_a_mode_that_never_asks() {
    let answered = |kind: &str| {
        let mut whole = serde_json::to_value(Transcript::default()).unwrap();
        whole["modes"] = json!({ "current": "bypassPermissions", "available": [] });
        whole["entries"] = json!([{ "id": 1, "at_ms": 0, "kind": {
            "type": "tool", "call_id": "c", "kind": kind,
            "title": "Ready to code?", "status": "pending",
        } }]);
        whole["permissions"] = json!([{
            "id": 7, "call_id": "c", "title": "Ready to code?",
            "options": [{ "id": "plan-default", "kind": "allow_once", "name": "Yes, and ask before edits" }],
        }]);
        let transcript: Transcript = serde_json::from_value(whole).unwrap();
        freely(&transcript).len()
    };
    assert_eq!(answered("switch_mode"), 0);
    assert_eq!(answered("execute"), 1);
}

#[test]
fn a_plugin_s_tools_go_unasked_only_where_the_user_said_so() {
    let given = ["moonframe-app", "plugin-brain"].map(str::to_owned);
    let asks_with = |title: &str, kind: &str, given: &[String]| {
        let tool = json!({ "title": title, "kind": kind });
        !answered(&plugins(&asking(tool, json!({})), given))
    };
    let asks = |title: &str, kind: &str| asks_with(title, kind, &given);
    let recall = "mcp__plugin-brain__recall";
    assert!(asks(recall, "other"));
    moonframe_providers::mcp::trust(vec![recall.to_owned()]);
    assert!(!asks(recall, "other"));
    for other in [
        "mcp__plugin-brain__wipe",
        "mcp__plugin-brain__recall; rm -rf ~",
        "`mcp__plugin-brain__recall`",
        "recall",
    ] {
        assert!(asks(other, "other"), "{other}");
    }
    // A chat without the app's server may have one of its agent's own, so named.
    assert!(asks_with(recall, "other", &given[..1]));
    // A command's title is whatever the agent says.
    assert!(asks(recall, "execute"));
    moonframe_providers::mcp::trust(Vec::new());
    assert!(asks(recall, "other"));
}
