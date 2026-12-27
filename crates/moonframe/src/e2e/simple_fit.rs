//! Simple's status line short of room (`fit` rows): widgets say less, then
//! leave, and never lie over one another.

use {
    super::{simple_drag::open_simple_with, *},
    std::fmt::Write as _,
};

/// The line at several widths, with a widget of three services in three
/// versions each (100, 50 and 20 wide) between two fixed ones of 60.
fn shell() -> String {
    let mut lines = String::new();
    for width in WIDTHS {
        let _ = write!(
            lines,
            "ui.row {{ class = 'line-{width}', width = {width}, ui.column {{ grow = true,
                status_line {{ id = 'line-{width}', height = 28, left = {{ 'one', 'services-{width}' }}, right = {{ 'two' }} }} }} }},"
        );
    }
    format!(
        "local status_line = use 'status-line'
        return mod {{ init = function() return {{ log = '' }} end,
            view = function(state) return shell(state, ui.column {{ {lines} }}) end }}"
    )
}

const WIDTHS: [u32; 6] = [700, 440, 330, 260, 220, 150];

fn open(cx: &mut TestAppContext) -> Window<'_> {
    let window = open_simple_with(cx, &shell());
    let app = window.app.clone();
    let root = window._folder.path().to_owned();
    for width in WIDTHS {
        let folder = root.join("mods").join(format!("services-{width}"));
        std::fs::create_dir_all(&folder).unwrap();
        let source = format!(
            "return mod {{ init = function() return {{ said = 'none' }} end,
                update = function(state, msg) state.said = msg end,
                view = function(state)
                local services = {{}}
                for service = 1, 3 do
                    local versions = {{}}
                    for index, wide in {{ 100, 50, 20 }} do
                        versions[index] = ui.row {{ class = `s-{width}-{{service}}-{{wide}}`, width = wide, height = 10 }}
                    end
                    services[service] = ui.row {{ class = 'service', msg = 'clicked', ui.row {{ fit = 'one', table.unpack(versions) }} }}
                end
                return ui.popover {{ open = false, content = ui.text 'sheet',
                    ui.row {{ class = `said-{width}-{{state.said}}`, context = 'asked', fit = 'all', gap = 'small', table.unpack(services) }} }}
            end }}"
        );
        std::fs::write(folder.join("main.luau"), source).unwrap();
    }
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.workspace.reload();
            cx.notify();
        })
    });
    window.cx.run_until_parked();
    window
}

/// How wide each service came out on the line `width` wide, left to right,
/// having checked that none lies over the next, nor over the widgets around.
fn drawn_at(window: &mut Window<'_>, width: u32) -> Vec<u32> {
    let line = window.bounds(leak(format!("line-{width}")));
    let mut end = line.left();
    let mut widths = Vec::new();
    for service in 1..=3 {
        for wide in [100, 50, 20] {
            let name = leak(format!("s-{width}-{service}-{wide}"));
            if !window.shows(name) {
                continue;
            }
            let at = window.bounds(name);
            assert!(at.left() >= end, "{name} lies over what is before it");
            assert!(
                (at.size.width - px(wide as f32)).abs() < px(1.),
                "{name} is squeezed"
            );
            end = at.right();
            widths.push(wide);
        }
    }
    assert!(end <= line.right());
    widths
}

fn leak(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

#[gpui_kit::test]
fn services_say_less_and_then_leave_before_anything_overlaps(cx: &mut TestAppContext) {
    let mut window = open(cx);
    // Beside the services: two widgets of 60, 8 around each of the three, and
    // two gaps of 4 between services: 176.
    assert_eq!(drawn_at(&mut window, 700), [100, 100, 100]);
    assert_eq!(drawn_at(&mut window, 440), [100, 100, 50]);
    assert_eq!(drawn_at(&mut window, 330), [100, 20, 20]);
    assert_eq!(drawn_at(&mut window, 260), [20, 20, 20]);
    // Then they leave, from the last, before a widget does.
    assert_eq!(drawn_at(&mut window, 220), [20, 20]);
    assert_eq!(drawn_at(&mut window, 150), [20]);
}

#[gpui_kit::test]
fn a_version_takes_its_row_s_click_and_the_line_s_right_click(cx: &mut TestAppContext) {
    let mut window = open(cx);
    window.click("s-330-2-20");
    assert!(window.shows("said-330-clicked"));
    let at = window.bounds("s-330-3-20").center();
    window
        .cx
        .simulate_mouse_down(at, gpui_kit::MouseButton::Right, Modifiers::none());
    window
        .cx
        .simulate_mouse_up(at, gpui_kit::MouseButton::Right, Modifiers::none());
    window.settle();
    assert!(window.shows("said-330-asked"));
}

/// A `fit` row `width` wide whose last child holds an open popover, above a
/// box that says when it is clicked.
fn menu(cx: &mut TestAppContext, width: u32) -> Window<'_> {
    open_simple_with(
        cx,
        &format!(
            "return mod {{ init = function() return {{ said = 'none' }} end,
                update = function(state, msg) state.said = msg end,
                view = function(state) return ui.column {{
                    ui.row {{ class = `menu-said-{{state.said}}`, width = 10, height = 10 }},
                    ui.row {{ class = 'under', msg = 'under', width = 60, height = 60 }},
                    ui.row {{ fit = 'all', width = {width}, gap = 'none',
                        ui.row {{ width = 90, height = 20 }},
                        ui.popover {{ open = true, dismiss = 'dismissed', content = ui.text 'menu',
                            ui.row {{ class = 'menu-anchor', width = 90, height = 20 }} }} }} }} end }}"
        ),
    )
}

#[gpui_kit::test]
fn an_open_menu_takes_clicks_and_escape_while_its_widget_shows(cx: &mut TestAppContext) {
    let mut window = menu(cx, 300);
    assert!(window.shows("menu-anchor"));
    window.click("under");
    assert!(window.shows("menu-said-dismissed"));
    let mut window = menu(cx, 300);
    window.keys("escape");
    assert!(window.shows("menu-said-dismissed"));
}

#[gpui_kit::test]
fn a_menu_leaves_with_its_widget_and_takes_nothing(cx: &mut TestAppContext) {
    let mut window = menu(cx, 100);
    assert!(!window.shows("menu-anchor"));
    window.keys("escape");
    assert!(window.shows("menu-said-none"));
    window.click("under");
    assert!(window.shows("menu-said-under"));
}
