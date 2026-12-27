//! `fit` rows where others share the room: in a row region after another
//! mod, as in the default app's status bar, and beside text.

use super::{simple_drag::open_simple_with, *};

/// Three versions of one thing, 100, 50 and 20 wide.
fn versions(name: &str) -> String {
    format!(
        "ui.row {{ fit = 'one',
            ui.row {{ class = '{name}-100', width = 100, height = 10 }},
            ui.row {{ class = '{name}-50', width = 50, height = 10 }},
            ui.row {{ class = '{name}-20', width = 20, height = 10 }} }}"
    )
}

/// The versions of `names` that show, left to right.
fn shown(window: &mut Window<'_>, names: &[&str]) -> Vec<u32> {
    let mut found = Vec::new();
    for name in names {
        for wide in [100, 50, 20] {
            if window.shows(Box::leak(format!("{name}-{wide}").into_boxed_str())) {
                found.push(wide);
            }
        }
    }
    found
}

/// A status bar `width` wide: a mod of 60, then one of three services in a
/// menu, as the Usage plugin draws them.
fn bar(cx: &mut TestAppContext, width: u32) -> Window<'_> {
    let window = open_simple_with(
        cx,
        &format!(
            "return mod {{ view = function() return ui.column {{
                ui.row {{ class = 'bar', width = {width}, height = 28, gap = 'none',
                    ui.region {{ name = 'status', direction = 'row', gap = 'none' }} }} }} end }}"
        ),
    );
    let services = ["a", "b", "c"].map(versions).join(", ");
    for (name, view) in [
        (
            "before",
            "ui.row { class = 'before', width = 60, height = 10 }".to_owned(),
        ),
        (
            "services",
            format!(
                "ui.popover {{ open = false, content = ui.text 'sheet', ui.column {{ grow = true,
                    ui.row {{ fit = 'all', gap = 'none', {services} }} }} }}"
            ),
        ),
    ] {
        let folder = window._folder.path().join("mods").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let source =
            format!("return mod {{ region = 'status', view = function() return {view} end }}");
        std::fs::write(folder.join("main.luau"), source).unwrap();
    }
    let app = window.app.clone();
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.workspace.reload();
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{problems:?}");
            cx.notify();
        })
    });
    window.cx.run_until_parked();
    window
}

#[gpui_kit::test]
fn a_mod_after_another_in_a_row_region_says_less_before_it_leaves(cx: &mut TestAppContext) {
    for (width, services) in [
        (400, vec![100, 100, 100]),
        (300, vec![100, 100, 20]),
        (200, vec![100, 20, 20]),
        (130, vec![20, 20, 20]),
        (90, vec![20]),
        (70, vec![]),
    ] {
        let mut window = bar(cx, width);
        assert!(window.shows("before"));
        assert_eq!(shown(&mut window, &["a", "b", "c"]), services, "{width}");
        // In the middle of the bar, as high as it.
        let (bar, before) = (window.bounds("bar"), window.bounds("before"));
        assert!((bar.center().y - before.center().y).abs() <= px(1.));
    }
}

#[gpui_kit::test]
fn text_beside_versions_keeps_its_width_while_they_say_less(cx: &mut TestAppContext) {
    let mut at = |width: u32| {
        let mut window = open_simple_with(
            cx,
            &format!(
                "return mod {{ view = function() return ui.column {{
                    ui.row {{ fit = 'all', width = {width}, gap = 'none', ui.row {{ gap = 'none',
                        ui.row {{ class = 'words', ui.text 'Claude Code usage' }}, {} }} }} }} end }}",
                versions("v")
            ),
        );
        let words = window.bounds("words").size.width;
        (words, shown(&mut window, &["v"]))
    };
    let (natural, widest) = at(400);
    assert_eq!(widest, [100]);
    let room = f32::from(natural).ceil() as u32;
    assert_eq!(at(room + 60), (natural, vec![50]));
    assert_eq!(at(room + 30), (natural, vec![20]));
    // Short of even the narrowest, that is cut, and the words are whole.
    assert_eq!(at(room + 10), (natural, vec![20]));
}
