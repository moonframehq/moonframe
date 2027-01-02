//! A saved UI exported as a Mac app, from its card's menu.

use {
    super::*,
    crate::{LauncherAsk, LauncherIcon, PickKind},
};

const SHEET: &str = "shell/apps-page#apps/saved-uis#saved/export-app#export-saved-1";

/// What the provider says it does for `saved-1`; None where no app can be made.
fn apps(ws: &mut Workspace, live: Option<Data>) {
    let chat = match live {
        Some(live) => map([
            ("available", true.into()),
            ("mac_apps", map([("saved-1", live)])),
        ]),
        None => map([("available", true.into())]),
    };
    ws.set_host("chat", chat);
}

fn phase(name: &'static str, also: &[(&'static str, Data)]) -> Option<Data> {
    let mut fields = vec![("phase", Data::from(name))];
    fields.extend(also.iter().cloned());
    Some(Data::map(fields))
}

fn say(ws: &mut Workspace, msg: Data) {
    ws.send(SHEET, SHEET, msg);
}

/// What the provider was sent since.
fn sent(ws: &mut Workspace) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter().map(|(_, _, msg)| msg);
    let sent = sent.collect();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    sent
}

/// Saved UIs, with one saved as it was at `123`.
fn saved_uis(user: &Path, live: Option<Data>) -> Workspace {
    let mut ws = launch(user, &Memory::default());
    apps(&mut ws, live);
    ws.send(SHELL, SHELL, "show-saved".into());
    let card = map([
        ("id", "saved-1".into()),
        ("name", "Runs".into()),
        ("updated", "123".into()),
    ]);
    let cards = map([
        ("action", "list_ui".into()),
        ("list", Data::List(vec![card])),
    ]);
    ws.send(SAVED, SAVED, cards);
    ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
    ws
}

fn checked(ws: &mut Workspace, title: &str, problem: Option<&str>) {
    let mut fields = vec![
        ("action", "app_title".into()),
        ("ok", true.into()),
        ("title", title.into()),
        ("version", "1.0".into()),
    ];
    fields.extend(problem.map(|problem| ("problem", problem.into())));
    say(ws, Data::map(fields));
}

/// The sheet, reviewed; `published` is the app exported before.
fn sheet(user: &Path, published: Option<Data>) -> Workspace {
    let mut ws = saved_uis(user, Some(map([])));
    ws.take_outbox();
    ws.send(SAVED, SAVED, map([("act", "export".into())]));
    let asked = sent(&mut ws);
    let review = find(&asked, "app_review");
    assert_eq!(review.get("updated"), Some(&"123".into()));
    let part = map([
        ("name", "The window".into()),
        ("text", "private rows".into()),
    ]);
    let mut fields = vec![
        ("action", "app_review".into()),
        ("ok", true.into()),
        ("title", "Runs".into()),
        ("version", "1.0".into()),
        ("build", Data::Integer(4)),
        ("parts", Data::List(vec![part])),
    ];
    if let Some(published) = published {
        fields.push(("published", published));
        fields.push(("icon", "activity".into()));
    }
    say(&mut ws, Data::map(fields));
    assert!(
        sent(&mut ws)
            .iter()
            .any(|msg| msg.get("app_title").is_some())
    );
    checked(&mut ws, "Runs", None);
    ws.take_requests();
    ws
}

fn asked(ws: &mut Workspace) -> Option<Request> {
    let requests = ws.take_requests().into_iter();
    let mut mine = requests.filter(|(from, _)| from == SHEET);
    mine.next().map(|(_, request)| request)
}

/// Clicks Preview, draws the icon and returns what is previewed.
fn preview(ws: &mut Workspace) -> Data {
    say(ws, "preview".into());
    let Some(Request::Launcher(request)) = asked(ws) else {
        panic!("no icon is drawn");
    };
    assert!(matches!(
        request.ask,
        LauncherAsk::Draw(LauncherIcon::Symbol { .. })
    ));
    let Some(Data::Map(mut answer)) = request.reply else {
        panic!("no reply");
    };
    answer.insert("ok".to_owned(), true.into());
    answer.insert("path".to_owned(), "/cache/icon.png".into());
    say(ws, Data::Map(answer));
    find(&sent(ws), "app_preview").clone()
}

#[test]
fn it_is_offered_only_with_a_player() {
    let user = folder();
    let ws = saved_uis(user.path(), None);
    let menu = text(&ws, SAVED);
    assert!(menu.contains("Share…") && !menu.contains("Export Mac App…"));
    let ws = saved_uis(user.path(), Some(map([])));
    let menu = text(&ws, SAVED);
    assert!(menu.contains("Share…") && menu.contains("Export Mac App…"));
}

#[test]
fn a_ui_is_previewed_then_saved_where_the_user_picks() {
    let user = folder();
    let mut ws = sheet(user.path(), None);
    assert!(text(&ws, SHEET).contains("Build 4"));
    let asked_for = preview(&mut ws);
    for (key, value) in [
        ("app_preview", "saved-1"),
        ("updated", "123"),
        ("title", "Runs"),
        ("version", "1.0"),
        ("picture", "/cache/icon.png"),
        ("values", "built-in"),
    ] {
        assert_eq!(asked_for.get(key), Some(&value.into()), "{key}");
    }
    apps(&mut ws, phase("trying", &[("step", "Checking it".into())]));
    assert!(text(&ws, SHEET).contains("Checking it"));
    let ready = [("approval", "run-1".into()), ("open", true.into())];
    apps(&mut ws, phase("ready", &ready));
    assert!(text(&ws, SHEET).contains("The preview is open"));

    say(&mut ws, map([("export", "run-1".into())]));
    let Some(Request::Pick(pick)) = asked(&mut ws) else {
        panic!("no save panel");
    };
    assert_eq!(pick.kind, PickKind::Save);
    assert_eq!(pick.name.as_deref(), Some("Runs.dmg"));
    // Left without a place: nothing is exported.
    say(&mut ws, pick.reply.clone());
    assert!(sent(&mut ws).is_empty());
    say(&mut ws, map([("export", "run-1".into())]));
    let Data::Map(mut picked) = pick.reply else {
        panic!("no reply");
    };
    picked.insert("path".to_owned(), "/out/Runs.dmg".into());
    say(&mut ws, Data::Map(picked));
    let messages = sent(&mut ws);
    let export = find(&messages, "app_export");
    assert_eq!(export.get("approval"), Some(&"run-1".into()));
    assert_eq!(export.get("to"), Some(&"/out/Runs.dmg".into()));
    assert_eq!(export.get("as_new"), Some(&false.into()));

    apps(&mut ws, phase("exporting", &[("step", "Saving it".into())]));
    assert!(text(&ws, SHEET).contains("Saving it"));
    say(&mut ws, "stop".into());
    assert!(
        find(&sent(&mut ws), "app_cancel")
            .get("app_cancel")
            .is_some()
    );
    let done = [
        ("path", "/out/Runs.dmg".into()),
        ("build", Data::Integer(4)),
    ];
    apps(&mut ws, phase("done", &done));
    let said = text(&ws, SHEET);
    assert!(
        said.contains("Saved to /out/Runs.dmg") && said.contains("build 4"),
        "{said}"
    );
    say(&mut ws, "dismiss".into());
    assert!(ws.slot(SHEET).is_none(), "the sheet closes");
}

#[test]
fn any_change_closes_the_preview_and_needs_another() {
    let changes = [
        map([("msg", "name".into()), ("value", "Races".into())]),
        map([("msg", "version".into()), ("value", "2.0".into())]),
        map([("symbol", "star".into())]),
        map([("color", "#ea580c".into())]),
        map([("values", "saved".into())]),
    ];
    for change in changes {
        let user = folder();
        let mut ws = sheet(user.path(), None);
        preview(&mut ws);
        apps(&mut ws, phase("ready", &[("approval", "run-1".into())]));
        // The save panel is open as it changes.
        say(&mut ws, map([("export", "run-1".into())]));
        let Some(Request::Pick(pick)) = asked(&mut ws) else {
            panic!("no save panel");
        };
        say(&mut ws, change.clone());
        let messages = sent(&mut ws);
        find(&messages, "app_cancel");
        assert!(!text(&ws, SHEET).contains("This is what will be exported"));
        let Data::Map(mut picked) = pick.reply else {
            panic!("no reply");
        };
        picked.insert("path".to_owned(), "/out/Runs.dmg".into());
        say(&mut ws, Data::Map(picked));
        assert!(sent(&mut ws).is_empty(), "{change:?}");
    }
}

#[test]
fn a_name_that_cannot_be_says_so_beside_it() {
    let user = folder();
    let mut ws = sheet(user.path(), None);
    let named = map([("msg", "name".into()), ("value", "a/b".into())]);
    say(&mut ws, named);
    // Nothing is made of a name nobody looked at yet.
    say(&mut ws, "preview".into());
    assert!(asked(&mut ws).is_none());
    checked(&mut ws, "a/b", Some("A name cannot have a slash."));
    assert!(text(&ws, SHEET).contains("A name cannot have a slash."));
    say(&mut ws, "preview".into());
    assert!(asked(&mut ws).is_none());
}

#[test]
fn saved_values_are_shown_before_they_are_included() {
    let user = folder();
    let mut ws = sheet(user.path(), None);
    assert!(!text(&ws, SHEET).contains("private rows"));
    say(&mut ws, map([("values", "saved".into())]));
    assert!(text(&ws, SHEET).contains("Look Through the Saved Values"));
    say(&mut ws, "review".into());
    assert!(text(&ws, SHEET).contains("private rows"));
    let asked_for = preview(&mut ws);
    assert_eq!(asked_for.get("values"), Some(&"saved".into()));
}

#[test]
fn problems_say_where_and_how_to_fix_them() {
    let user = folder();
    let mut ws = sheet(user.path(), None);
    preview(&mut ws);
    let problem = map([
        ("message", "It asks for the weather.".into()),
        ("at", "main.luau:12".into()),
        ("fix", "Keep the value in the window.".into()),
    ]);
    apps(
        &mut ws,
        phase("problems", &[("problems", Data::List(vec![problem]))]),
    );
    let said = text(&ws, SHEET);
    for part in [
        "asks for the weather",
        "main.luau:12",
        "Keep the value in the window",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
}

#[test]
fn an_app_exported_before_is_updated_or_made_new() {
    let user = folder();
    let published = map([("build", Data::Integer(3))]);
    let mut ws = sheet(user.path(), Some(published));
    assert!(text(&ws, SHEET).contains("Export as New App"));
    preview(&mut ws);
    apps(&mut ws, phase("ready", &[("approval", "run-1".into())]));
    say(&mut ws, "as-new".into());
    assert!(text(&ws, SHEET).contains("Build 1"));
    let picked = map([("saving", "run-1".into()), ("path", "/out/New.dmg".into())]);
    say(&mut ws, map([("export", "run-1".into())]));
    say(&mut ws, picked);
    let messages = sent(&mut ws);
    let export = find(&messages, "app_export");
    assert_eq!(export.get("as_new"), Some(&true.into()));
}

#[test]
fn one_nobody_saw_the_end_of_can_be_looked_at_again_or_let_go() {
    let user = folder();
    let mut ws = sheet(user.path(), None);
    let unsure = map([
        ("path", "/disk/Runs.dmg".into()),
        ("build", Data::Integer(3)),
    ]);
    apps(&mut ws, Some(map([("unsure", unsure)])));
    assert!(text(&ws, SHEET).contains("/disk/Runs.dmg"));
    assert!(text(&ws, SHEET).contains("left any file there alone"));
    for (msg, retire) in [("look", false), ("retire", true)] {
        say(&mut ws, msg.into());
        let messages = sent(&mut ws);
        let settle = find(&messages, "app_settle");
        assert_eq!(settle.get("retire"), Some(&retire.into()));
        let answer = map([
            ("action", "app_settle".into()),
            ("ok", true.into()),
            ("found", "other".into()),
        ]);
        say(&mut ws, answer);
        assert!(text(&ws, SHEET).contains("left as it is"));
        find(&sent(&mut ws), "app_review");
    }
}
