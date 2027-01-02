//! Where a chat's views show in Simple (`components/window-places`): beside
//! the chat while there is room, else in windows of their own.
use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::{Data, InstanceOf, PaneWindow, Request, SHELL, WindowRequest},
};

const PLACES: &str = "shell/window-places#places";
const PAGE: &str = "{ id = 'page', title = 'Crumb', min = 700, width = 1100, height = 760 }";

/// A window whose agent lists `props`; each view says which it is.
fn window(props: &str) -> String {
    format!(
        "return mod {{ tab = {{ title = 'Code', props = {{ {props} }} }},
            init = function(previous) return previous or {{ n = 0 }} end,
            update = function(state) state.n += 1 end,
            view = function(state, app, props)
                local what = props and (props.pane or props.tab) or 'main'
                return ui.text(`{{what}} {{state.n}}{{if props and props.alone then ' alone' else ''}}`)
            end }}"
    )
}

fn save(dir: &tempfile::TempDir, ws: &mut Workspace, props: &str) {
    let user = dir.path().join("user");
    write(&user, "mods/window-7/main.luau", &window(props));
    ws.reload();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Simple `width` wide, on the chat `a` whose window lists `props`.
fn on_chat(width: u32, props: &str) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    sized(&mut ws, width, 900);
    save(&dir, &mut ws, props);
    let started = Data::map([
        ("started", Data::Integer(1)),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
        ("prompt", "a site".into()),
    ]);
    ws.send(SHELL, SHELL, started);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

/// The windows asked for since the last call.
fn windows(ws: &mut Workspace) -> (Vec<PaneWindow>, Vec<String>) {
    let (mut opened, mut closed) = (Vec::new(), Vec::new());
    for (from, request) in ws.take_requests() {
        match request {
            Request::Window(WindowRequest::Pane(pane)) => opened.push(pane),
            Request::Window(WindowRequest::ClosePane(copy)) => closed.push(copy.key(&from)),
            _ => {},
        }
    }
    (opened, closed)
}

/// What shows beside the chat, by copy.
fn beside(ws: &Workspace) -> Vec<String> {
    let frame = ws
        .slot(SHELL)
        .and_then(|slot| slot.view())
        .map(|view| {
            let mut found = None;
            view.mounts(&mut |node| {
                if let Node::Instance(instance) = node
                    && instance.of == InstanceOf::Component("window-frame".to_owned())
                {
                    found = Some(instance.key(SHELL));
                }
            });
            found
        })
        .unwrap();
    let mut out = Vec::new();
    // The editable main window is nested inside change-this. Follow
    // that wrapper to check the actual mounted copy alongside its panes.
    if let Some(key) = frame
        && let Some(view) = ws.slot(&key).and_then(|slot| slot.view())
    {
        view.mounts(&mut |node| {
            let Node::Instance(instance) = node else {
                return;
            };
            if matches!(&instance.of, InstanceOf::Component(name) if name == "change-this") {
                let wrapper = ws.slot(&instance.key(&key)).unwrap().view().unwrap();
                wrapper.mounts(&mut |node| {
                    if let Node::Instance(inner) = node
                        && matches!(&inner.of, InstanceOf::Mod(name) if name == "window-7")
                    {
                        out.push(inner.id.clone());
                    }
                });
                return;
            }
            out.push(instance.id.clone());
        });
    }
    out
}

fn says(ws: &Workspace, copy: &str) -> String {
    match ws.slot(copy).and_then(|slot| slot.view()) {
        Some(Node::Text(text)) => text.text.to_string(),
        other => panic!("{copy}: {other:?}"),
    }
}

fn place(ws: &mut Workspace, view: &str, at: &str) {
    let msg = Data::map([("place", view.into()), ("at", at.into())]);
    ws.send(SHELL, SHELL, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The window on `pane` goes, as by its close button.
fn gone(ws: &mut Workspace, pane: &PaneWindow) {
    // Its opener hears first, as the app does it.
    ws.send(PLACES, PLACES, pane.closed.clone().unwrap());
    ws.set_mod_window(&pane.instance.key(PLACES), None);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_pane_with_no_room_beside_opens_a_window_of_its_own() {
    // The app's window is a launcher still: what counts is what it grows to.
    let (_dir, mut ws) = on_chat(680, &format!("panes = {{ {PAGE} }}"));
    assert_eq!(beside(&ws), ["shown"]);
    let (opened, closed) = windows(&mut ws);
    let [page] = &opened[..] else {
        panic!("{opened:?}");
    };
    assert_eq!(page.instance.key(PLACES), "window-7#pane-page");
    assert_eq!(page.title.as_deref(), Some("Crumb"));
    assert_eq!(page.size, Some((1100., 760.)));
    // It comes by itself: the user goes on typing in the chat.
    assert!(!page.focus);
    assert!(closed.is_empty());
    assert_eq!(says(&ws, "window-7#pane-page"), "page 0 alone");
}

#[test]
fn a_pane_with_room_shows_beside_and_stays_as_the_window_narrows() {
    let (_dir, mut ws) = on_chat(1900, &format!("panes = {{ {PAGE} }}"));
    assert_eq!(beside(&ws), ["shown", "pane-page"]);
    assert!(windows(&mut ws).0.is_empty());
    sized(&mut ws, 1180, 900);
    assert_eq!(beside(&ws), ["shown", "pane-page"]);
    assert!(windows(&mut ws).0.is_empty());
}

#[test]
fn panes_take_room_from_each_other() {
    let two = "panes = { { id = 'one', min = 500 }, { id = 'two', min = 500 } }";
    let (_dir, mut ws) = on_chat(1400, two);
    assert_eq!(beside(&ws), ["shown", "pane-one"]);
    let (opened, _) = windows(&mut ws);
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].instance.id, "pane-two");
}

#[test]
fn an_agent_can_ask_for_either_whatever_the_room() {
    let (dir, mut ws) = on_chat(1900, "panes = { { id = 'page', where = 'window' } }");
    assert_eq!(beside(&ws), ["shown"]);
    assert_eq!(windows(&mut ws).0.len(), 1);
    save(
        &dir,
        &mut ws,
        "panes = { { id = 'page', where = 'beside', min = 1600 } }",
    );
    assert_eq!(beside(&ws), ["shown", "pane-page"]);
    assert_eq!(windows(&mut ws).1, ["window-7#pane-page"]);
}

#[test]
fn any_view_moves_out_and_back_as_it_is() {
    let tabs = "{ id = 'budget', title = 'Budget' }";
    let (_dir, mut ws) = on_chat(1900, &format!("panes = {{ {PAGE} }}, tabs = {{ {tabs} }}"));
    windows(&mut ws);
    for (view, copy, words) in [
        ("main", "window-7#shown", "main 1"),
        ("pane-page", "window-7#pane-page", "page 1"),
        ("tab-budget", "window-7#chat-budget", "budget 1"),
    ] {
        ws.send(copy, copy, "count".into());
        place(&mut ws, view, "window");
        let (opened, _) = windows(&mut ws);
        assert_eq!(opened.len(), 1, "{view}");
        // The user asked, so it takes the keyboard.
        assert!(opened[0].focus);
        assert_eq!(opened[0].instance.key(PLACES), copy);
        // It is told that no chat is beside it there, and when one is again.
        assert_eq!(says(&ws, copy), format!("{words} alone"));
        place(&mut ws, view, "beside");
        assert_eq!(windows(&mut ws).1, [copy]);
        // The window goes, and its message changes nothing.
        gone(&mut ws, &opened[0]);
        assert_eq!(says(&ws, copy), words);
        assert_eq!(beside(&ws), ["shown", "pane-page"]);
    }
}

#[test]
fn closing_a_window_puts_its_view_back_where_there_is_room() {
    let (_dir, mut ws) = on_chat(1180, &format!("panes = {{ {PAGE} }}"));
    let (opened, _) = windows(&mut ws);
    // No room for the page: it hides, and the button brings it back.
    gone(&mut ws, &opened[0]);
    assert_eq!(beside(&ws), ["shown"]);
    assert!(windows(&mut ws).0.is_empty());
    place(&mut ws, "pane-page", "window");
    assert_eq!(windows(&mut ws).0.len(), 1);
    // The chat's own window comes back, as it was.
    ws.send("window-7#shown", "window-7#shown", "count".into());
    place(&mut ws, "main", "window");
    assert_eq!(beside(&ws), Vec::<String>::new());
    let (opened, _) = windows(&mut ws);
    gone(&mut ws, &opened[0]);
    assert_eq!(beside(&ws), ["shown"]);
    assert_eq!(says(&ws, "window-7#shown"), "main 1");
}

#[test]
fn closing_a_window_goes_by_the_room_there_is_now() {
    // Placed with no room beside, then the app is made wide enough.
    let (_dir, mut ws) = on_chat(1180, &format!("panes = {{ {PAGE} }}"));
    let (opened, _) = windows(&mut ws);
    sized(&mut ws, 1900, 900);
    gone(&mut ws, &opened[0]);
    assert_eq!(beside(&ws), ["shown", "pane-page"]);
    // Moved out again, and the app narrowed: beside, it would be squeezed.
    place(&mut ws, "pane-page", "window");
    let (opened, _) = windows(&mut ws);
    sized(&mut ws, 1180, 900);
    gone(&mut ws, &opened[0]);
    assert_eq!(beside(&ws), ["shown"]);
}

#[test]
fn a_view_no_longer_listed_or_a_chat_deleted_closes_its_windows() {
    let (dir, mut ws) = on_chat(1180, &format!("panes = {{ {PAGE} }}"));
    windows(&mut ws);
    save(&dir, &mut ws, "");
    assert_eq!(windows(&mut ws).1, ["window-7#pane-page"]);
    save(&dir, &mut ws, &format!("panes = {{ {PAGE} }}"));
    assert_eq!(windows(&mut ws).0.len(), 1);
    // Another chat leaves them open.
    ws.send(SHELL, SHELL, "new".into());
    assert_eq!(windows(&mut ws), (vec![], vec![]));
    ws.send(SHELL, SHELL, Data::map([("forget", "a".into())]));
    assert_eq!(windows(&mut ws).1, ["window-7#pane-page"]);
}

#[test]
fn an_agent_sees_the_views_and_moves_them() {
    let (_dir, mut ws) = on_chat(1180, &format!("panes = {{ {PAGE} }}"));
    windows(&mut ws);
    let offers = ws.agent_offers();
    let told = offers[0].tells.as_ref().unwrap().get("views").cloned();
    let view = |id: &str, title: &str, at: &str| {
        Data::map([
            ("id", id.into()),
            ("title", title.into()),
            ("at", at.into()),
        ])
    };
    assert_eq!(
        told,
        Some(Data::List(vec![
            view("main", "Code", "beside"),
            view("pane-page", "Crumb", "window"),
        ]))
    );
    let (to, msg) = ws
        .agent_command(SHELL, "open_in_window", Some("main"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let (opened, _) = windows(&mut ws);
    assert_eq!(opened[0].instance.key(PLACES), "window-7#shown");
    assert!(!opened[0].focus);
}

#[test]
fn a_pane_listed_otherwise_shows_so_where_it_is() {
    let two = |first: &str, second: &str| format!("panes = {{ {first}, {second} }}");
    let (one, other) = ("{ id = 'one', min = 300 }", "{ id = 'two', min = 300 }");
    let (dir, mut ws) = on_chat(1900, &two(one, other));
    place(&mut ws, "pane-two", "window");
    windows(&mut ws);
    let views = |ws: &Workspace| {
        let tells = ws.agent_offers().remove(0).tells.unwrap();
        format!("{:?}", tells.get("views"))
    };
    save(
        &dir,
        &mut ws,
        &two(
            "{ id = 'two', title = 'Second', min = 300 }",
            "{ id = 'one', title = 'First', min = 400 }",
        ),
    );
    assert_eq!(beside(&ws), ["shown", "pane-one"]);
    assert_eq!(windows(&mut ws), (vec![], vec![]));
    assert!(views(&ws).contains("First") && views(&ws).contains("Second"));
    // In the order they are listed in now.
    place(&mut ws, "pane-two", "beside");
    assert_eq!(beside(&ws), ["shown", "pane-two", "pane-one"]);
}

#[test]
fn only_panes_go_out_by_themselves() {
    // A small layout has no room to spare, and keeps its window and tabs.
    let props = "small = true, tabs = { { id = 'budget' } }";
    let (_dir, mut ws) = on_chat(680, props);
    assert_eq!(beside(&ws), ["shown"]);
    assert_eq!(windows(&mut ws), (vec![], vec![]));
}

#[test]
fn a_view_whose_window_is_refused_stays_beside() {
    let (dir, mut ws) = on_chat(1180, "");
    let pane = |n: usize| format!("{{ id = 'p{n}', where = 'window' }}");
    let panes: Vec<_> = (0..8).map(pane).collect();
    let tabs: Vec<_> = (0..8).map(|n| format!("{{ id = 't{n}' }}")).collect();
    save(
        &dir,
        &mut ws,
        &format!(
            "panes = {{ {} }}, tabs = {{ {} }}",
            panes.join(", "),
            tabs.join(", ")
        ),
    );
    let mut open = windows(&mut ws).0.len();
    assert_eq!(open, panes.len());
    let mut refused = false;
    for n in 0..tabs.len() {
        place(&mut ws, &format!("tab-t{n}"), "window");
        let more = windows(&mut ws).0.len();
        open += more;
        refused |= more == 0;
    }
    assert!(refused && open > panes.len());
    // The next is refused, and stays in sight.
    place(&mut ws, "main", "window");
    assert!(windows(&mut ws).0.is_empty());
    assert_eq!(beside(&ws), ["shown"]);
}

#[test]
fn a_chats_windows_come_forward_as_it_shows_again() {
    let (dir, mut ws) = on_chat(1900, "");
    place(&mut ws, "main", "window");
    windows(&mut ws);
    // Another chat shows: nothing of this one's comes forward.
    write(
        &dir.path().join("user"),
        "mods/window-8/main.luau",
        &window(""),
    );
    ws.reload();
    let other = Data::map([
        ("started", Data::Integer(2)),
        ("chat", "b".into()),
        ("cwd", "/mods/window-8".into()),
        ("prompt", "notes".into()),
    ]);
    ws.send(SHELL, SHELL, other);
    assert!(windows(&mut ws).0.is_empty());
    // Back on the first, its window comes forward, the keyboard staying.
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(7))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    let (opened, closed) = windows(&mut ws);
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].instance.key(PLACES), "window-7#shown");
    assert!(!opened[0].focus);
    // As it is: a window made smaller stays so.
    assert_eq!(opened[0].size, None);
    assert!(closed.is_empty());
    // Earlier Chats covers it, and closing the list brings them forward too.
    ws.send(SHELL, SHELL, "history".into());
    assert!(windows(&mut ws).0.is_empty());
    ws.send(SHELL, SHELL, "history".into());
    let (opened, _) = windows(&mut ws);
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].instance.key(PLACES), "window-7#shown");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
