//! Composition in the editor actually mounted by the shell. TestWindow has
//! no OS IME, so drive the same EntityInputHandler used by the platform.

use {
    super::*,
    crate::input::Editor,
    gpui_kit::{EntityInputHandler as _, base::input::InputState},
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, native::Factory},
    serde_json::Value,
    std::{
        sync::{Mutex, mpsc},
        time::{Duration, Instant},
    },
};

fn field(w: &mut Window<'_>, id: &str) -> Entity<InputState> {
    w.cx.update(|win, cx| {
        let inputs = &w.app.read(cx).inputs;
        let field = inputs.test_field("shell", id).expect("mounted input");
        assert!(field.focus_handle(cx).is_focused(win));
        let Editor::Line(editor) = field else {
            panic!("expected a single-line editor");
        };
        editor
    })
}

fn tree(w: &mut Window<'_>) -> Value {
    w.cx.update(|win, _| serde_json::from_str(&win.debug_a11y_tree_json().unwrap()).unwrap())
}

pub(super) struct Composition {
    id: &'static str,
    label: &'static str,
    editor: Entity<InputState>,
}

impl Composition {
    pub(super) fn begin(w: &mut Window<'_>, id: &'static str, label: &'static str) -> Self {
        w.cx.simulate_accessibility_activation();
        w.settle();
        let editor = field(w, id);
        w.cx.update(|win, cx| {
            editor.update(cx, |state, cx| {
                state.replace_text_in_range(None, "🎵ab", win, cx);
            });
        });
        w.settle();
        w.keys("left shift-left");
        w.cx.update(|win, cx| {
            editor.update(cx, |state, cx| {
                let selection = state.selected_text_range(false, win, cx).unwrap();
                assert_eq!(selection.range, 2..3);
                assert!(selection.reversed);
                assert_eq!(state.cursor(), 4);
                state.replace_and_mark_text_in_range(None, "かな", Some(1..2), win, cx);
            });
        });
        w.settle();
        let composition = Self { id, label, editor };
        composition.check(w);
        composition
    }

    pub(super) fn check(&self, w: &mut Window<'_>) {
        assert_eq!(field(w, self.id), self.editor);
        w.cx.update(|win, cx| {
            self.editor.update(cx, |state, cx| {
                assert_eq!(state.value().as_ref(), "🎵かなb");
                assert_eq!(state.marked_text_range(win, cx), Some(2..4));
                assert_eq!(
                    state.selected_text_range(false, win, cx).unwrap().range,
                    3..4
                );
                assert_eq!(state.selected_range(), 7..10);
                assert_eq!(state.cursor(), 10);
            });
        });
        let snapshot = tree(w);
        let focused =
            &snapshot["nodes"][snapshot["gpui_focus"].as_str().expect("accessible focus")]["aria"];
        assert_eq!(focused["role"], "TextInput");
        assert_eq!(focused["label"], self.label);
    }

    pub(super) fn commit(self, w: &mut Window<'_>) {
        self.check(w);
        w.cx.update(|win, cx| {
            self.editor.update(cx, |state, cx| {
                state.replace_text_in_range(None, "仮名", win, cx);
            });
        });
        w.settle();
        assert_eq!(field(w, self.id), self.editor);
        w.cx.update(|win, cx| {
            self.editor.update(cx, |state, cx| {
                assert_eq!(state.marked_text_range(win, cx), None);
                assert_eq!(state.value().as_ref(), "🎵仮名b");
                assert_eq!(state.selected_range(), 10..10);
            });
        });
        w.typed("x");
        assert_eq!(
            self.editor
                .read_with(w.cx, |state, _| state.value())
                .as_ref(),
            "🎵仮名xb"
        );
    }
}

const NOTES: &str = r#"
return mod {
    init = function() return { text = "", log = "", visible = true } end,
    update = function(state, msg)
        if msg == "wait" then
            return state, { { to = "provider:player", msg = "wait" } }
        elseif msg == "hide" then
            state.visible = false
        elseif msg == "ready" then
            state.visible = true
            logged(state, "ready")
        elseif msg.msg == "edit" then
            state.text = msg.value
            logged(state, msg.value)
        end
    end,
    view = function(state)
        return shell(state, ui.column {
            ui.input { id = "note", placeholder = "Sleeve note", focus = true,
                value = state.text, caret = "end", change = "edit" },
            if state.visible then ui.input { id = "filter", placeholder = "Filter tracks" }
                else ui.text { "Hidden" },
        })
    end,
}
"#;

struct Player {
    entered: mpsc::Sender<()>,
    release: Arc<Mutex<mpsc::Receiver<()>>>,
}

impl Native for Player {
    fn start(&mut self, _: &Handle) -> Result<(), String> {
        Ok(())
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, _: Data) {
        self.entered.send(()).unwrap();
        if self.release.lock().unwrap().recv_timeout(TIMEOUT).is_ok() {
            host.send(from, Data::from("ready"));
        }
    }
}

const TIMEOUT: Duration = Duration::from_secs(10);

fn assert_visible(w: &mut Window<'_>, id: &str, label: &str, visible: bool) {
    let snapshot = tree(w);
    let mut fields = snapshot["nodes"]
        .as_object()
        .unwrap()
        .values()
        .filter(|node| node["aria"]["role"] == "TextInput" && node["aria"]["label"] == label);
    assert_eq!(fields.next().is_some(), visible);
    assert!(fields.next().is_none());
    assert_eq!(
        w.app
            .read_with(w.cx, |app, cx| app.inputs.text("shell", id, cx))
            .is_some(),
        visible
    );
}

#[gpui_kit::test]
fn blocked_provider_and_sibling_remount_preserve_composition(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(NOTES);
    let provider = dir.path().join("providers/player");
    std::fs::create_dir_all(&provider).unwrap();
    std::fs::write(
        provider.join("provider.toml"),
        "kind = 'native'\ninterval = 50\n",
    )
    .unwrap();
    let (entered, waiting) = mpsc::channel();
    let (resume, release) = mpsc::channel();
    let release = Arc::new(Mutex::new(release));
    let player: Factory = Arc::new(move || {
        Box::new(Player {
            entered: entered.clone(),
            release: release.clone(),
        })
    });
    let mut w = open_with_natives(
        cx,
        dir,
        Registry::default(),
        Natives::from([("player".into(), player)]),
    );
    w.app
        .update(w.cx, |app, cx| app.deliver("shell", "wait".into(), cx));
    w.settle();
    waiting.recv_timeout(TIMEOUT).unwrap();
    let composition = Composition::begin(&mut w, "note", "Sleeve note");
    assert_visible(&mut w, "filter", "Filter tracks", true);
    w.app
        .update(w.cx, |app, cx| app.deliver("shell", "hide".into(), cx));
    w.settle();
    assert_visible(&mut w, "filter", "Filter tracks", false);
    composition.check(&mut w);
    assert_eq!(w.log(), "|🎵ab");

    resume.send(()).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    while !w.log().ends_with("|ready") {
        assert!(Instant::now() < deadline, "provider reply missing");
        // Allow the hub to resume a yielded provider batch in simulated time.
        w.cx.executor().advance_clock(Duration::from_millis(2));
        w.settle();
        std::thread::sleep(Duration::from_millis(5));
    }
    w.settle();
    assert_visible(&mut w, "filter", "Filter tracks", true);
    composition.commit(&mut w);
    assert_eq!(w.log(), "|🎵ab|ready|🎵仮名b|🎵仮名xb");
}

#[gpui_kit::test]
fn remounted_editor_retains_selection_and_skips_keys_while_hidden(cx: &mut TestAppContext) {
    let mut w = open(
        cx,
        r#"
return mod {
    init = function() return { log = "", field = "Note" } end,
    update = function(state, msg)
        if type(msg) == "string" then state.field = msg
        else logged(state, msg.msg .. "=" .. msg.value) end
    end,
    view = function(state)
        return shell(state, ui.input { id = state.field, placeholder = state.field,
            focus = true, change = state.field })
    end,
}
"#,
    );
    w.cx.simulate_accessibility_activation();
    w.typed("abc");
    w.keys("shift-left shift-left");
    let note = field(&mut w, "Note");
    let switch = |w: &mut Window<'_>, name: &str| {
        w.app
            .update(w.cx, |app, cx| app.deliver("shell", Data::from(name), cx));
        w.settle();
    };
    switch(&mut w, "Filter");
    assert_visible(&mut w, "Note", "Note", false);
    w.typed("x");
    assert!(w.log().ends_with("|Filter=x"));
    switch(&mut w, "Note");
    assert_visible(&mut w, "Filter", "Filter", false);
    assert_visible(&mut w, "Note", "Note", true);
    assert_eq!(field(&mut w, "Note"), note);
    note.read_with(w.cx, |state, _| {
        assert_eq!(state.selected_range(), 1..3);
        assert_eq!(state.cursor(), 1);
    });
    w.typed("z");
    assert!(w.log().ends_with("|Filter=x|Note=az"));
}
