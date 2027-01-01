//! A saved UI installed as an app of its own, from its card's menu.

use {
    super::*,
    crate::{Launcher, LauncherAsk, LauncherIcon, WindowRequest},
};

const SHEET: &str = "shell/apps-page#apps/saved-uis#saved/install-app#install-saved-1";

/// What was asked with `app:launcher`, and by whom.
fn asked(ws: &mut Workspace) -> Vec<(String, LauncherAsk, Option<Data>)> {
    ws.take_requests()
        .into_iter()
        .filter_map(|(from, request)| match request {
            Request::Launcher(request) => Some((from, request.ask, request.reply)),
            _ => None,
        })
        .collect()
}

/// Answers the list with `installed` as the app does.
fn list(ws: &mut Workspace, installed: Vec<Data>) {
    let answer = map([
        ("launchers", true.into()),
        ("ok", true.into()),
        ("list", Data::List(installed)),
    ]);
    ws.send(SAVED, SAVED, answer);
}

fn act(ws: &mut Workspace, id: &str) {
    ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
    ws.send(SAVED, SAVED, map([("act", id.into())]));
}

fn opened(user: &Path) -> Workspace {
    let mut ws = launch(user, &Memory::default());
    ws.send(SHELL, SHELL, "show-saved".into());
    let asks = asked(&mut ws);
    assert!(
        matches!(&asks[..], [(from, LauncherAsk::List, _)] if from == SAVED),
        "{asks:?}"
    );
    let card = map([("id", "saved-1".into()), ("name", "Runs".into())]);
    let cards = map([
        ("action", "list_ui".into()),
        ("list", Data::List(vec![card])),
    ]);
    ws.send(SAVED, SAVED, cards);
    ws
}

#[test]
fn it_is_offered_only_where_it_can_be() {
    let user = folder();
    let mut ws = opened(user.path());
    ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
    assert!(!text(&ws, SAVED).contains("Install as App"));
    ws.send(
        SAVED,
        SAVED,
        map([
            ("launchers", true.into()),
            ("ok", false.into()),
            ("error", "macOS and Linux only".into()),
        ]),
    );
    assert!(!text(&ws, SAVED).contains("Install as App"));
    list(&mut ws, Vec::new());
    assert!(text(&ws, SAVED).contains("Install as App"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn it_is_installed_with_its_name_and_a_symbol_then_uninstalled() {
    let user = folder();
    let mut ws = opened(user.path());
    list(&mut ws, Vec::new());
    act(&mut ws, "install");
    ws.send(SHEET, SHEET, map([("symbol", "activity".into())]));
    ws.send(SHEET, SHEET, map([("color", "#ea580c".into())]));
    ws.send(SHEET, SHEET, "install".into());
    // A second click while it is installing asks nothing more.
    ws.send(SHEET, SHEET, "install".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let asks = asked(&mut ws);
    let [(from, LauncherAsk::Install(launcher), reply)] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert_eq!(from, SHEET);
    let Launcher {
        of,
        id,
        props,
        name,
        icon,
        ..
    } = launcher;
    // The copy Simple shows full width, so its state is the same one.
    assert_eq!((of.as_str(), id.as_str()), ("saved-1", "shown"));
    assert_eq!(props.get("alone"), Some(&true.into()));
    assert_eq!(name, "Runs");
    assert!(matches!(icon, LauncherIcon::Symbol {
        color: 0x00ea_580c,
        ..
    }));

    let answer = |ok: bool| {
        let Some(Data::Map(mut fields)) = reply.clone() else {
            panic!("{reply:?}");
        };
        fields.insert("ok".to_owned(), ok.into());
        fields.insert("error".to_owned(), "No room".into());
        Data::Map(fields)
    };
    ws.send(SHEET, SHEET, answer(false));
    assert!(text(&ws, SHEET).contains("No room"));
    ws.send(SHEET, SHEET, answer(true));
    assert!(ws.slot(SHEET).is_none(), "the sheet closes");
    assert!(matches!(&asked(&mut ws)[..], [(_, LauncherAsk::List, _)]));

    let entry = map([("mod", "saved-1".into()), ("name", "Runs".into())]);
    list(&mut ws, vec![entry]);
    act(&mut ws, "uninstall");
    let asks = asked(&mut ws);
    assert!(
        matches!(&asks[..], [(_, LauncherAsk::Remove(of), _)] if of == "saved-1"),
        "{asks:?}"
    );
}

#[test]
fn a_deleted_one_is_uninstalled_and_its_window_closes() {
    let user = folder();
    let mut ws = opened(user.path());
    let deletion = |ok: bool| {
        map([
            ("action", "delete_ui".into()),
            ("saved", "saved-1".into()),
            ("ok", ok.into()),
        ])
    };
    let gone = |ws: &mut Workspace| {
        let requests = ws.take_requests().into_iter();
        let requests: Vec<_> = requests.filter(|(from, _)| from == SHELL).collect();
        let removed = requests.iter().any(|(_, request)| {
            matches!(request, Request::Launcher(request) if request.ask == LauncherAsk::Remove("saved-1".to_owned()))
        });
        let closed = requests.iter().any(|(_, request)| {
            matches!(request, Request::Window(WindowRequest::ClosePane(copy)) if copy.key(SHELL) == "saved-1#shown")
        });
        (removed, closed)
    };
    ws.send(SHELL, SHELL, deletion(false));
    assert_eq!(gone(&mut ws), (false, false));
    ws.send(SHELL, SHELL, deletion(true));
    assert_eq!(gone(&mut ws), (true, true));
}
