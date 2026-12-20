//! Headless Rune keyboard and IME events while a desktop preview is in flight.
use {
    super::{PLAYER, Reply},
    crate::{
        Ui, on_key, poll,
        tests::{FRAME, folder, open, shows},
    },
    moonframe_core::{DesktopRequest, SHELL, Workspace},
    moonframe_providers::{
        ProviderOptions,
        desktop::{DesktopError, DesktopHost, DesktopState, Selection},
    },
    rune::{
        Ime, Key, KeyEvent, Mods, Runtime,
        accesskit::{Action, Role},
    },
    std::{
        cell::Cell,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

const SLEEVE: &str = r#"
return mod {
    init = function()
        return { title = "Side A", preview = "idle", edits = 0, saves = 0 }
    end,
    update = function(state, msg)
        if msg.desktop then state.preview = msg.desktop.state end
        if msg.edit then
            state.title = msg.value
            state.edits += 1
        end
        if msg.save then state.saves += 1 end
    end,
    view = function(state)
        return ui.column {
            ui.input {
                id = "title", placeholder = "Sleeve title", value = state.title,
                caret = { 5, 6 }, change = { edit = true }, submit = { save = true },
            },
            ui.button { "Stop preview", disabled = true, msg = { stop = true } },
            ui.button { "Save sleeve", msg = { save = true } },
            ui.text("Preview: " .. state.preview),
            ui.text(state.title .. " / edits " .. state.edits .. " / saves " .. state.saves),
        }
    end,
}
"#;

fn sleeve() -> (tempfile::TempDir, Runtime<Ui>) {
    let dir = folder(SLEEVE);
    let mut window = open(dir.path());
    window.on_key = Some(on_key);
    window.poll = Some(poll);
    key(&mut window, Key::Tab, false);
    (dir, window)
}

fn key(window: &mut Runtime<Ui>, key: Key, shift: bool) {
    window.key(KeyEvent {
        key,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    });
    window.frame(FRAME);
}

#[test]
fn named_editor_exposes_selection() {
    let (_dir, window) = sleeve();
    let tree = window.accessibility_tree();
    let (_, input) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
    assert_eq!(input.role(), Role::TextInput);
    assert_eq!(input.label(), Some("Sleeve title"));
    assert_eq!(input.placeholder(), Some("Sleeve title"));
    assert_eq!(input.value(), Some("Side A"));
    let selection = input.text_selection().unwrap();
    assert_eq!(selection.anchor.character_index, 5);
    assert_eq!(selection.focus.character_index, 6);
}

#[test]
fn tab_skips_disabled_preview_and_space_saves_once() {
    let (_dir, mut window) = sleeve();
    key(&mut window, Key::Tab, false);
    let tree = window.accessibility_tree();
    let (_, button) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
    assert_eq!(button.role(), Role::Button);
    assert_eq!(button.label(), Some("Save sleeve"));
    assert!(button.supports_action(Action::Click));
    key(&mut window, Key::Text(" ".into()), false);
    assert!(shows(&window, "Side A / edits 0 / saves 1"));
    key(&mut window, Key::Tab, true);
    assert!(window.state.fields.borrow()["shell:title"].edit.focused);
}

#[test]
fn pointer_save_preserves_the_editor_and_cancelling_leaves_the_selection() {
    let (_dir, mut window) = sleeve();
    window.ime(Ime::Preedit("umi".into(), Some((0, 3))));
    window.frame(FRAME);
    let [x, y, w, h] = window
        .elements()
        .iter()
        .find(|e| e.text.as_deref() == Some("Save sleeve"))
        .unwrap()
        .rect;
    window.pointer_down(x + w / 2., y + h / 2.);
    window.pointer_up(x + w / 2., y + h / 2.);
    window.frame(FRAME);
    assert!(shows(&window, "Side A / edits 0 / saves 1"));
    assert!(
        window.state.fields.borrow()["shell:title"]
            .edit
            .preedit
            .is_some()
    );
    window.cancel_composition();
    window.frame(FRAME);
    let fields = window.state.fields.borrow();
    let edit = &fields["shell:title"].edit;
    assert!(edit.focused && edit.preedit.is_none());
    assert_eq!(edit.range(), (5, 6));
    assert!(shows(&window, "Side A / edits 0 / saves 1"));
}

// DesktopHost takes a function pointer. Hand the channel endpoints to the
// synchronous capture on this test thread, then wait only in the worker.
fn preview(window: &mut Runtime<Ui>) -> (mpsc::Sender<()>, mpsc::Receiver<Reply>) {
    thread_local! {
        static CAPTURE: Cell<Option<Selection>> = const { Cell::new(None) };
    }
    let (ready, started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    CAPTURE.set(Some(Selection {
        revision: 1,
        read: Box::new(move |_| {
            ready.send(()).unwrap();
            gate.recv_timeout(Duration::from_secs(10))
                .map_err(|_| DesktopError::Unavailable)?;
            Ok(vec![4, 5, 6])
        }),
    }));
    let dir = folder(PLAYER);
    let player = Workspace::open(dir.path().to_owned(), false);
    let host = DesktopHost::player(
        &player,
        SHELL,
        |_, _, _| CAPTURE.take().ok_or(DesktopError::Unavailable),
        |bytes, _, _, running| {
            assert_eq!(bytes, [4, 5, 6]);
            running();
            Ok(DesktopState::Completed)
        },
    )
    .unwrap();
    window.state.install_desktop(&ProviderOptions {
        desktop: Some(host),
        ..ProviderOptions::default()
    });
    let request = DesktopRequest::Choose {
        request: "sleeve-preview".into(),
        ticket: "1.0".into(),
        command: "audio.play-object".into(),
        generation: window.state.workspace().desktop_generation(SHELL).unwrap(),
    };
    let (post, replies) = mpsc::channel();
    window.state.route_desktop(SHELL, request, move |reply| {
        let _ = post.send(reply);
    });
    started.recv_timeout(Duration::from_secs(10)).unwrap();
    (release, replies)
}

fn deliver(window: &mut Runtime<Ui>, replies: &mpsc::Receiver<Reply>, state: &str) {
    let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(window.update_if(|ui, _| ui.desktop_reply(reply)));
    window.frame(FRAME);
    assert!(shows(window, &format!("Preview: {state}")));
    let tree = window.accessibility_tree();
    let (_, input) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
    assert_eq!(input.label(), Some("Sleeve title"));
    assert_eq!(input.value(), Some("Side A"));
}

fn composing(window: &Runtime<Ui>, marked: &str) {
    let fields = window.state.fields.borrow();
    let edit = &fields["shell:title"].edit;
    assert!(edit.focused);
    assert_eq!((edit.anchor, edit.focus), (6, 5));
    assert_eq!(edit.text, "Side A");
    assert_eq!(edit.preedit, Some((marked.into(), Some((0, marked.len())))));
    assert!(shows(window, "Side A / edits 0 / saves 0"));
}

#[test]
fn composition_survives_preview_replies_and_a_blocked_read() {
    let (_dir, mut window) = sleeve();
    let (release, replies) = preview(&mut window);
    // Select backwards while the provider is blocked. Reapplying the Luau
    // caret on any subsequent redraw would silently reverse this selection.
    key(&mut window, Key::Right, false);
    key(&mut window, Key::Left, true);
    window.ime(Ime::Preedit("う".into(), Some((0, 3))));
    window.frame(FRAME);
    deliver(&mut window, &replies, "accepted");
    composing(&window, "う");
    window.ime(Ime::Preedit("うみ".into(), Some((0, 6))));
    key(&mut window, Key::Enter, false);
    composing(&window, "うみ");
    release.send(()).unwrap();
    for state in ["running", "completed"] {
        deliver(&mut window, &replies, state);
        composing(&window, "うみ");
    }

    window.ime(Ime::Commit("海".into()));
    window.frame(FRAME);
    assert!(shows(&window, "Side 海 / edits 1 / saves 0"));
    {
        let fields = window.state.fields.borrow();
        let edit = &fields["shell:title"].edit;
        assert!(edit.focused && edit.preedit.is_none());
        assert_eq!(edit.range(), (8, 8));
    }
    key(&mut window, Key::Enter, false);
    assert!(shows(&window, "Side 海 / edits 1 / saves 1"));
}

#[test]
#[ignore = "local timing, run alone with --nocapture"]
fn preedit_frame_cost() {
    let (_dir, mut window) = sleeve();
    // Begin with the same collapsed selection on both builds.
    key(&mut window, Key::End, false);
    let mut samples = Vec::new();
    for i in 0..550 {
        let marked = if i % 2 == 0 {
            "u"
        } else {
            "umi"
        };
        let event = Ime::Preedit(marked.into(), Some((0, marked.len())));
        let before = window.stats.commits;
        let start = Instant::now();
        window.ime(event);
        window.frame(FRAME);
        let elapsed = start.elapsed().as_nanos();
        assert!(window.stats.commits > before);
        if i >= 50 {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    for p in [50, 95, 99] {
        println!(
            "preedit + headless frame p{p}: {} ns",
            samples[samples.len() * p / 100 - 1]
        );
    }
}
