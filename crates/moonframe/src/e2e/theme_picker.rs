//! View > Themes in a headless window: its order, its keys and its search,
//! and what a frame of it costs. The cost, in release:
//!
//!   cargo test --release -p moonframe --lib e2e::theme_picker -- --ignored --nocapture

use {super::*, crate::e2e::layers_frame_bench::frames, moonframe_core::Appearance};

const SHELL: &str = "return mod { view = function() return ui.text { 'test' } end }";

/// The Themes window over a dark app.
fn themes(window: &mut Window) -> VisualTestContext {
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.set_appearance(Appearance::Dark, cx);
        app.show_themes(cx);
    });
    window.settle();
    let main = window.cx.update(|window, _| window.window_handle());
    let opened = window.cx.windows().into_iter().find(|open| *open != main);
    let picker = VisualTestContext::from_window(opened.expect("the Themes window"), window.cx);
    picker.run_until_parked();
    picker
}

#[gpui_kit::test]
fn themes_lists_the_popular_ones_first_and_builds_only_the_rows_in_view(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let mut picker = themes(&mut window);
    let top = |picker: &mut VisualTestContext, name: &'static str| {
        picker.debug_bounds(name).map(|bounds| bounds.top())
    };
    let first = top(&mut picker, "theme Default").unwrap();
    assert!(top(&mut picker, "theme Atom One Dark").unwrap() > first);
    // Each row fills the list, however short its name, less the padding.
    let row = picker.debug_bounds("theme Atom One Dark").unwrap();
    let width = picker.update(|window, _| window.viewport_size().width);
    assert!(row.size.width > width - px(24.), "{row:?}");
    // Far down the rest, which the wheel or a search reaches.
    assert_eq!(top(&mut picker, "theme Zenburn"), None);

    picker.simulate_input("zenburn");
    picker.run_until_parked();
    assert!(top(&mut picker, "theme Zenburn").is_some());
    picker.simulate_keystrokes("enter");
    picker.run_until_parked();
    let app = window.app.clone();
    app.read_with(window.cx, |app, _| assert_eq!(app.theme_name(), "Zenburn"));
}

#[gpui_kit::test]
fn the_arrows_step_over_headings_and_wrap_to_the_last_theme(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let mut picker = themes(&mut window);
    let app = window.app.clone();
    // Default, then the heading, then the first popular theme.
    picker.simulate_keystrokes("down enter");
    picker.run_until_parked();
    app.read_with(&picker, |app, _| {
        assert_eq!(app.theme_name(), "Atom One Dark");
    });
    picker.simulate_keystrokes("up up enter");
    picker.run_until_parked();
    let last = crate::themes::sections(true);
    let last = *last.last().unwrap().names.last().unwrap();
    app.read_with(&picker, |app, _| assert_eq!(app.theme_name(), last));
}

#[gpui_kit::test]
fn a_preview_stays_as_the_users_own_themes_are_read_again(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let mut picker = themes(&mut window);
    let app = window.app.clone();
    let background = |cx: &mut VisualTestContext| {
        use gpui_kit::component::ActiveTheme as _;
        cx.update(|_, cx| cx.theme().background)
    };
    let stock = background(&mut picker);
    app.update(&mut *picker, |app, cx| app.preview_theme(Some("Nord"), cx));
    let nord = background(&mut picker);
    assert_ne!(nord, stock);
    app.update(&mut *picker, |app, cx| app.own_themes_changed(cx));
    assert_eq!(background(&mut picker), nord);
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_the_themes_window(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let mut picker = themes(&mut window);
    println!("themes window: {}", frames(&mut picker));
    let app = window.app.clone();
    let mut runs: Vec<_> = ["Nord", "Dracula"]
        .into_iter()
        .cycle()
        .take(200)
        .map(|name| {
            app.update(&mut *picker, |app, cx| {
                let start = std::time::Instant::now();
                app.preview_theme(Some(name), cx);
                start.elapsed()
            })
        })
        .collect();
    runs.sort_unstable();
    println!(
        "previewing a theme: median {:?}, 95th {:?}",
        runs[100], runs[190]
    );
}
