//! Report Issue (`examples/plugins/report-issue`) in Simple: the link it opens
//! fills in the repository's own form, within what `app:open` takes, and holds
//! nothing said in a chat.

use {
    super::{
        plugin_packages::{data, host, simple, state, tell, words},
        *,
    },
    crate::{Request, SHELL},
    serde_json::{Value, json},
    std::collections::BTreeMap,
};

const MOD: &str = "report-issue";
const FORM: &str = include_str!("../../../../.github/ISSUE_TEMPLATE/bug_report.yml");
const FEATURE_FORM: &str = include_str!("../../../../.github/ISSUE_TEMPLATE/feature_request.yml");

fn click(ws: &mut Workspace, msg: Value) {
    tell(ws, MOD, MOD, msg);
}

fn write_text(ws: &mut Workspace, text: &str) {
    click(ws, json!({ "msg": "type", "value": text }));
}

/// The address behind **Continue on GitHub**.
fn link(ws: &Workspace) -> String {
    let drawn = format!("{:?}", ws.slot(MOD).unwrap().view().unwrap());
    let from = drawn.find("https://github.com/").expect("no link");
    drawn[from..].split('"').next().unwrap().to_owned()
}

/// What **Continue on GitHub** copies.
fn copied(ws: &Workspace) -> Option<String> {
    let drawn = format!("{:?}", ws.slot(MOD).unwrap().view().unwrap());
    let from = drawn.split_once("copy: Some(")?.1;
    // The debug form of a string of these tests is JSON too.
    let mut read = serde_json::Deserializer::from_str(from).into_iter();
    read.next()?.ok()
}

fn fields(link: &str) -> BTreeMap<String, String> {
    url::Url::parse(link)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

fn failed_chat(ws: &mut Workspace) {
    ws.send(
        SHELL,
        "topic:simple/chats",
        data(json!({ "current": "a", "titles": { "a": "secret title" }, "heard": 0 })),
    );
    host(
        ws,
        "chat",
        json!({ "available": true, "default": "codex", "chats": [{
            "id": "a", "agent": "claude", "status": "live", "error": "secret error",
            "view": { "status": "failed", "title": "secret title", "message": "secret message" },
        }] }),
    );
}

#[test]
fn the_link_fills_in_the_form_and_tells_nothing_of_a_chat() {
    let (_user, mut ws) = simple(MOD);
    assert!(words(&ws, MOD).contains("Report issue"));
    assert!(!words(&ws, MOD).contains("Continue"), "it starts closed");
    host(
        &mut ws,
        "about",
        json!({ "app": "1.11.7", "moonframe": "1.11.7", "system": "macOS 26.2, Apple M1 Pro, 32 GB RAM" }),
    );
    failed_chat(&mut ws);
    click(&mut ws, json!("toggle"));
    write_text(&mut ws, "It broke & won't start: 100% “é”\n+1");

    let address = link(&ws);
    assert!(!address.contains("secret"), "{address}");
    assert!(!words(&ws, MOD).contains("secret"));
    let given = fields(&address);
    assert_eq!(given["template"], "bug_report.yml");
    assert_eq!(given["version"], "1.11.7");
    assert_eq!(given["system"], "macOS 26.2, Apple M1 Pro, 32 GB RAM");
    assert_eq!(given["agent"], "Claude Code");
    assert_eq!(given["error"], "The chat's agent stopped");
    assert_eq!(given["what"], "It broke & won't start: 100% “é”\n+1");
    for name in given.keys().filter(|name| *name != "template") {
        assert!(
            FORM.contains(&format!("\n    id: {name}\n")),
            "no field {name}"
        );
    }
    assert!(
        FORM.contains(&format!("\n        - {}\n", given["app"])),
        "{}",
        given["app"]
    );
    // The apps the plugin names are options of the form.
    for app in ["Simple", "Moonframe"] {
        assert!(FORM.contains(&format!("\n        - {app}\n")));
    }

    click(&mut ws, json!("error"));
    assert!(!fields(&link(&ws)).contains_key("error"), "left out");
}

#[test]
fn going_on_opens_the_link_and_closing_keeps_the_words() {
    let (_user, mut ws) = simple(MOD);
    click(&mut ws, json!("toggle"));
    write_text(&mut ws, "It broke");
    click(&mut ws, json!("close"));
    click(&mut ws, json!("toggle"));
    assert_eq!(state(&ws, MOD, "text"), Some("It broke".into()));

    let address = link(&ws);
    ws.take_requests();
    click(&mut ws, json!({ "go": address }));
    let opened: Vec<String> = (ws.take_requests().into_iter())
        .filter_map(|asked| match asked.1 {
            Request::Open(url) => Some(url),
            _ => None,
        })
        .collect();
    assert_eq!(opened, [address]);
    assert_eq!(state(&ws, MOD, "text"), Some("".into()));
    assert_eq!(state(&ws, MOD, "open"), Some(false.into()));
}

#[test]
fn a_long_report_fits_the_longest_link_and_never_splits_a_character() {
    let (_user, mut ws) = simple(MOD);
    host(
        &mut ws,
        "about",
        json!({ "app": "1.0.0", "moonframe": "1.11.7", "system": "Linux" }),
    );
    host(
        &mut ws,
        "crash",
        json!({ "message": "é".repeat(2000), "report": "/home/me/secret" }),
    );
    click(&mut ws, json!("toggle"));
    write_text(&mut ws, &"日本".repeat(2000));
    let address = link(&ws);
    assert!(
        address.len() <= 2048 && address.len() > 2000,
        "{}",
        address.len()
    );
    let given = fields(&address);
    assert_eq!(given["version"], "1.0.0 (Moonframe 1.11.7)");
    assert!(given["error"].starts_with("It quit unexpectedly: é"));
    for value in given.values() {
        assert!(!value.contains('\u{fffd}') && !value.contains("secret"));
    }
    assert!(given["what"].chars().count() > 50);
    assert!(words(&ws, MOD).contains("too long for a link"));
}

#[test]
fn a_chat_asleep_is_no_error_and_a_failed_part_of_the_app_is() {
    let (_user, mut ws) = simple(MOD);
    ws.send(
        SHELL,
        "topic:simple/chats",
        data(json!({ "current": "a", "titles": {}, "heard": 0 })),
    );
    let chat = |status: &str| json!({ "available": true, "chats": [{ "id": "a", "agent": "claude", "status": status }] });
    host(&mut ws, "chat", chat("ended"));
    click(&mut ws, json!("toggle"));
    assert!(!fields(&link(&ws)).contains_key("error"));
    host(
        &mut ws,
        "providers",
        json!({
            "chat": { "state": "running" },
            "media": { "state": "stopped", "why": "failed", "reason": "no such program" },
        }),
    );
    assert_eq!(fields(&link(&ws))["error"], "media: no such program");
    host(&mut ws, "chat", chat("failed"));
    assert_eq!(fields(&link(&ws))["error"], "The chat could not start");
}

#[test]
fn a_long_error_is_said_to_be_cut_and_the_button_copies_all_of_it() {
    let (_user, mut ws) = simple(MOD);
    let long = format!("{} the end", "it broke ".repeat(200));
    host(&mut ws, "crash", json!({ "message": long }));
    click(&mut ws, json!("toggle"));
    write_text(&mut ws, "Short");
    let given = fields(&link(&ws));
    assert!(!given["error"].contains("the end"));
    assert_eq!(given["what"], "Short");
    assert!(words(&ws, MOD).contains("too long for a link"));
    assert_eq!(
        copied(&ws),
        Some(format!("It quit unexpectedly: {long}")),
        "the error alone: the words are all in the link"
    );

    let words_too = "a b ".repeat(1000);
    write_text(&mut ws, &words_too);
    assert_eq!(
        copied(&ws),
        Some(format!("{words_too}\n\nIt quit unexpectedly: {long}"))
    );

    write_text(&mut ws, "Short");
    click(&mut ws, json!("error"));
    assert!(!words(&ws, MOD).contains("too long for a link"));
    assert_eq!(copied(&ws), None, "left out, so nothing is cut");
}

#[test]
fn a_report_is_of_the_chat_in_an_apps_panel_while_it_shows() {
    let (_user, mut ws) = simple(MOD);
    failed_chat(&mut ws);
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": [
            { "id": "a", "agent": "claude", "status": "failed" },
            { "id": "b", "agent": "codex", "status": "live" },
        ] }),
    );
    click(&mut ws, json!("toggle"));
    let panel = |ws: &mut Workspace, chat: Value| {
        ws.send(SHELL, "topic:shell/panel-chat", data(chat));
        fields(&link(ws))
    };
    let given = panel(&mut ws, json!("b"));
    assert_eq!(given["agent"], "Codex");
    assert!(!given.contains_key("error"), "of the chat behind it");
    let given = panel(&mut ws, json!(false));
    assert_eq!(given["agent"], "Claude Code");
    assert_eq!(given["error"], "The chat could not start");
}

#[test]
fn idea_and_feedback_fills_in_the_feature_form_with_no_chat_or_error_data() {
    let (_user, mut ws) = simple(MOD);
    host(
        &mut ws,
        "about",
        json!({ "app": "1.11.7", "moonframe": "1.11.7", "system": "macOS 26.2, Apple M1 Pro, 32 GB RAM" }),
    );
    failed_chat(&mut ws);
    click(&mut ws, json!("toggle"));
    click(&mut ws, json!({ "kind": "feature" }));
    write_text(&mut ws, "Jump between worktrees with a shortcut");

    let address = link(&ws);
    assert!(!address.contains("secret"), "{address}");
    assert!(!words(&ws, MOD).contains("secret"));
    assert!(!words(&ws, MOD).contains("For"));
    let given = fields(&address);
    assert_eq!(given["template"], "feature_request.yml");
    assert!(!given["app"].is_empty());
    assert_eq!(given["idea"], "Jump between worktrees with a shortcut");
    for absent in ["version", "system", "agent", "error", "what"] {
        assert!(
            !given.contains_key(absent),
            "unexpected {absent} in {given:?}"
        );
    }
    for name in given.keys().filter(|name| *name != "template") {
        assert!(
            FEATURE_FORM.contains(&format!("\n    id: {name}\n")),
            "no field {name}"
        );
    }
    assert!(
        FEATURE_FORM.contains(&format!("\n        - {}\n", given["app"])),
        "{}",
        given["app"]
    );
    for app in [
        "Simple",
        "Moonframe, the starter app",
        "Another app made with Moonframe",
    ] {
        assert!(
            FEATURE_FORM.contains(&format!("\n        - {app}\n")),
            "missing option {app}"
        );
    }

    // Switching back keeps what the user typed and fills the bug report form.
    click(&mut ws, json!({ "kind": "bug" }));
    let bug = fields(&link(&ws));
    assert_eq!(bug["template"], "bug_report.yml");
    assert_eq!(bug["what"], "Jump between worktrees with a shortcut");
}

#[test]
fn command_palette_opens_report_issue_and_ignores_stale_topic_replays() {
    let (_user, mut ws) = simple(MOD);
    assert_eq!(state(&ws, MOD, "open"), Some(false.into()));

    ws.send(SHELL, SHELL, data(json!("palette")));
    let palette = "shell/simple-palette#palette";
    ws.send(
        SHELL,
        palette,
        data(json!({ "msg": "query", "value": "bug" })),
    );
    ws.send(SHELL, palette, data(json!({ "msg": "run" })));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(state(&ws, MOD, "open"), Some(true.into()));
    assert!(words(&ws, MOD).contains("Continue on GitHub"));

    // Closing and replaying the same topic number does not reopen the popover.
    click(&mut ws, json!("close"));
    assert_eq!(state(&ws, MOD, "open"), Some(false.into()));
    ws.send(SHELL, "topic:simple/report-issue", data(json!({ "n": 1 })));
    assert_eq!(state(&ws, MOD, "open"), Some(false.into()));

    // A fresh request can also open straight on Idea / feedback.
    ws.send(
        SHELL,
        "topic:simple/report-issue",
        data(json!({ "n": 2, "kind": "feature" })),
    );
    assert_eq!(state(&ws, MOD, "open"), Some(true.into()));
    assert_eq!(state(&ws, MOD, "kind"), Some("feature".into()));
}
