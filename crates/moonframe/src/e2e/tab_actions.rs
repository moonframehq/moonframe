//! Route actual pointer and shortcut events through GPUI's test window.
#[path = "../../../moonframe-core/fixtures/tab_actions.rs"]
mod shared;

use {
    crate::e2e::{TestAppContext, Window, open},
    gpui_kit::AppContext as _,
    shared::{DEMO, INITIAL, ROTATED, check},
};

const CLOSE: &str = if cfg!(target_os = "macos") {
    "cmd-backspace"
} else {
    "ctrl-backspace"
};

fn demo(cx: &mut TestAppContext) -> Window<'_> {
    let window = open(cx, DEMO);
    window.app.update(window.cx, |app, _| {
        app.workspace.trace_view("shell", true);
    });
    window
}

// Measure through the inspector, then stop picking before dispatching the click.
fn click_first(window: &mut Window<'_>, label: &str) {
    window
        .app
        .update(window.cx, |app, cx| app.toggle_inspect(cx));
    window.settle();
    let position = window.cx.read_entity(&window.app, |app, _| {
        let sink = app.inspector.recorded();
        let placed = sink.borrow();
        placed
            .iter()
            .filter(|p| p.crumb.label == label)
            .min_by(|a, b| f32::from(a.visible.left()).total_cmp(&f32::from(b.visible.left())))
            .unwrap_or_else(|| panic!("missing {label}"))
            .visible
            .center()
    });
    window
        .app
        .update(window.cx, |app, cx| app.toggle_inspect(cx));
    window.settle();
    window.click_at(position);
}

fn verify(window: &Window<'_>, ids: &[&str], selected: &str, count: usize) {
    window.cx.read_entity(&window.app, |app, _| {
        check(&app.workspace, ids, selected, count)
    });
}

#[gpui_kit::test]
fn pin_and_background_close_after_reorder(cx: &mut TestAppContext) {
    let mut window = demo(cx);
    click_first(&mut window, "row.tabs-icon");
    verify(&window, INITIAL, "api", 0);
    click_first(&mut window, r#"button "Move first to end""#);
    verify(&window, ROTATED, "api", 1);
    click_first(&mut window, "row.tabs-close");
    verify(&window, &["forge", "notes", "api"], "api", 2);
}

#[gpui_kit::test]
fn shortcut_rechecks_pin(cx: &mut TestAppContext) {
    let mut window = demo(cx);
    click_first(&mut window, r#"text.tabs-label "ledger-api""#);
    window.keys(CLOSE);
    verify(&window, INITIAL, "api", 1);
}

#[gpui_kit::test]
fn shortcut_closes_selected_once(cx: &mut TestAppContext) {
    let mut window = demo(cx);
    click_first(&mut window, r#"text.tabs-label "harbor-docs""#);
    verify(&window, INITIAL, "docs", 1);
    window.keys(CLOSE);
    verify(&window, &["api", "forge", "notes"], "forge", 2);
}

#[gpui_kit::test]
fn causal_pass_follows_native_click(cx: &mut TestAppContext) {
    use moonframe_core::{ActionPermission, ActionScope, SHELL, causal::Renderer};
    let mut window = demo(cx);
    click_first(&mut window, r#"text.tabs-label "harbor-docs""#);
    window.settle();
    window.cx.read_entity(&window.app, |app, _| {
        let ws = &app.workspace;
        let read = ActionScope {
            namespace: None,
            permission: ActionPermission::Read,
        };
        let rev = ws.view_actions(SHELL, read).unwrap().revision;
        assert!(matches!(
            ws.causal_construction(SHELL, read, &rev),
            Ok(Some((Renderer::Gpui, _)))
        ));
    });
}
