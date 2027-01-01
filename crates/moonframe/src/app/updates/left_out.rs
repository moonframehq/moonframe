//! A build without `updates`, tested: `just test` runs one (`sealed`).
#![allow(clippy::unwrap_used)]

use {
    crate::{
        app::{Hub, Launch, MoonframeApp},
        backends::Backends,
        hosted::Registry,
    },
    gpui_kit::{AppContext as _, TestAppContext, component::Root},
    moonframe_core::Workspace,
    moonframe_packages::paths::Folders,
    moonframe_providers::Natives,
    std::{path::Path, sync::Arc},
};

const BUTTON: &str = "shell/update-button#update";

const MAIN: &str = r#"
local update_button = use "update-button"
return mod { view = function(state, app)
    return ui.row { update_button { id = "update", update = app.update } }
end }"#;

/// Simple's button asks to draw the offer in every build. Refused, it would
/// show an error over the title bar with no update to speak of.
#[gpui_kit::test]
fn a_shell_that_draws_the_offer_is_not_refused(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let dir = tempfile::tempdir().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let components = dir.path().join("components");
    std::fs::create_dir(&components).unwrap();
    std::fs::write(dir.path().join("main.luau"), MAIN).unwrap();
    for from in [
        "apps/simple/components/update-button.luau",
        "apps/simple/components/whats-new.luau",
        "app/components/progress.luau",
    ] {
        let from = repo.join(from);
        std::fs::copy(&from, components.join(from.file_name().unwrap())).unwrap();
    }

    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let chrome = workspace.chrome();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: None,
        profile: None,
        bundled: None,
    };
    let backends = Arc::new(Backends::for_app("updates-left-out"));
    let views = Registry::default();
    cx.update(|cx| {
        Hub::install(
            &workspace,
            Natives::default(),
            Launch {
                view_diagnostics: None,
                entries: Default::default(),
                providers: Default::default(),
                folders: folders.clone(),
                backends: backends.clone(),
                views: views.clone(),
                chrome,
                windows: Default::default(),
            },
            cx,
        );
    });
    let mut app = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view =
            cx.new(|cx| MoonframeApp::new(workspace, chrome, folders, backends, views, window, cx));
        app = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let app = app.unwrap();
    let problems = |cx: &gpui_kit::VisualTestContext| {
        app.read_with(cx, |app, _| {
            assert!(app.workspace.slot(BUTTON).is_some());
            format!("{:?}", app.workspace.problems())
        })
    };
    assert_eq!(problems(cx), "[]");

    // Asked for more than that, the build says what it lacks.
    app.update(cx, |app, cx| {
        app.update_request(BUTTON, moonframe_core::Update::Install, cx);
    });
    assert!(problems(cx).contains("`updates`"), "{}", problems(cx));
}
