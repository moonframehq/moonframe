//! Mods that load once they show (`on_mount`) are offered as tabs before.

use super::*;

const SHELL: &str = r#"return mod {
    view = function(_, app)
        local column = {}
        for _, kind in app.kinds do
            table.insert(column, ui.row { class = kind.icon, ui.text(kind.title) })
        end
        return ui.column(column)
    end,
}"#;

#[gpui_kit::test]
fn a_waiting_window_has_its_icon_soon_after_the_first_frame(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let path = dir.path().join("mods/window-1");
    std::fs::create_dir_all(&path).unwrap();
    let source = r#"return mod {
        tab = { title = "Factory", icon = "rocket" },
        view = function() return ui.text "Factory" end,
    }"#;
    std::fs::write(path.join("main.luau"), source).unwrap();
    let roots = moonframe_core::Roots::from(dir.path()).loading_on_mount(["window-*".to_owned()]);
    let workspace = crate::capabilities::open_for_window(roots, false, None);
    let (views, natives) = (Registry::default(), Natives::default());
    let mut window = open_with_root(cx, workspace, dir, views, natives, Root::new);
    window.settle();
    assert!(window.cx.debug_bounds("rocket").is_some());
    let app = window.app.clone();
    app.read_with(window.cx, |app, _| {
        let waiting = app.workspace.slot("window-1");
        assert!(waiting.is_some_and(|slot| slot.view().is_none()));
    });
}
