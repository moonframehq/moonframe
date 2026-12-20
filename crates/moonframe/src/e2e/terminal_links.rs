//! Clicks on web addresses in a terminal open them, double-clicks select
//! instead of opening, padding clicks and non-web schemes do nothing.

use {
    super::*,
    gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent, Size},
    std::time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const TERMINAL: &str = r##"
return mod {
	init = function()
		return { log = "" }
	end,
	update = function() end,
	view = function(state)
		return shell(state, ui.column {
			class = "term",
			grow = true,
			ui.terminal { id = "links", backend = BACKEND, engine = "alacritty", cwd = "/" },
		})
	end,
}
"##;

/// Longer than `render::terminal::DOUBLE_CLICK_DELAY`.
const PAST_DOUBLE_CLICK: Duration = Duration::from_millis(400);

fn inspect_terminal(
    window: &mut Window<'_>,
) -> Option<(
    &'static str,
    Option<moonframe_terminal::Screen>,
    Option<(Point<Pixels>, Size<Pixels>)>,
    bool,
)> {
    let app = window.app.clone();
    window
        .cx
        .read_entity(&app, |app, _| app.terminals.inspect("shell/links"))
}

/// Opens a terminal window requesting `backend` and returns it along with the
/// backend that actually opened it.
fn open_terminal<'a>(cx: &'a mut TestAppContext, backend: &str) -> (Window<'a>, &'static str) {
    cx.executor().allow_parking();
    let main = format!("local BACKEND = \"{backend}\"\n{TERMINAL}");
    let mut window = open(cx, &main);
    let deadline = Instant::now() + Duration::from_secs(10);
    let actual = loop {
        window.settle();
        if let Some((opened, Some(_), Some(_), _)) = inspect_terminal(&mut window)
            && !opened.is_empty()
        {
            break opened;
        }
        assert!(
            Instant::now() < deadline,
            "terminal on `{backend}` did not open in time"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    // Let the shell initialize its prompt before typing commands.
    std::thread::sleep(Duration::from_millis(400));
    window.settle();
    (window, actual)
}

/// Runs `command` on a cleared screen and returns the screen position of the
/// first cell of a line starting with `needle`, along with the left padding
/// beside column 0 on that row.
fn print_and_locate(
    window: &mut Window<'_>,
    command: &str,
    needle: &str,
) -> (Point<Pixels>, Point<Pixels>) {
    let frame = window.bounds("term");
    window.click_at(frame.origin + point(px(40.), px(40.)));
    window.typed(&format!("clear; {command}"));
    window.keys("enter");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        window.settle();
        if let Some((_, Some(screen), Some((origin, cell)), _)) = inspect_terminal(window) {
            for row in 0..screen.rows {
                let line: String = screen.row(row).iter().map(|c| c.ch).collect();
                if line.starts_with(needle) {
                    let target =
                        origin + point(cell.width * 0.5, cell.height * (f32::from(row) + 0.5));
                    let left_padding = point(
                        frame.origin.x + px(2.),
                        origin.y + cell.height * (f32::from(row) + 0.5),
                    );
                    return (target, left_padding);
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "expected a line starting with `{needle}` in terminal output"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn plain_click(window: &mut Window<'_>, position: Point<Pixels>, click_count: usize) {
    window
        .cx
        .simulate_mouse_move(position, None, Modifiers::none());
    window.cx.simulate_event(MouseDownEvent {
        position,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count,
        first_mouse: false,
    });
    window.cx.simulate_event(MouseUpEvent {
        position,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count,
    });
    window.settle();
}

#[gpui_kit::test]
fn a_click_on_an_address_in_a_terminal_opens_it(cx: &mut TestAppContext) {
    let (mut window, backend) = open_terminal(cx, "pty");
    assert_eq!(backend, "pty");
    let (target, left_padding) = print_and_locate(
        &mut window,
        "echo https://example.com/abc",
        "https://example.com/abc",
    );
    // Hovering left padding keeps the I-beam cursor; Cmd-clicking it must not open the link.
    window
        .cx
        .simulate_mouse_move(left_padding, None, Modifiers::none());
    window.settle();
    assert!(!inspect_terminal(&mut window).unwrap().3);
    window.cx.simulate_event(MouseDownEvent {
        position: left_padding,
        modifiers: Modifiers::command(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    window.settle();
    assert_eq!(window.cx.opened_url(), None);

    // Hovering the link switches to the pointing hand cursor.
    window
        .cx
        .simulate_mouse_move(target, None, Modifiers::none());
    window.settle();
    assert!(inspect_terminal(&mut window).unwrap().3);

    // A single plain click opens after the double-click window elapses.
    plain_click(&mut window, target, 1);
    assert_eq!(window.cx.opened_url(), None);
    window.cx.executor().advance_clock(PAST_DOUBLE_CLICK);
    window.settle();
    assert_eq!(
        window.cx.opened_url().as_deref(),
        Some("https://example.com/abc")
    );
}

#[gpui_kit::test]
fn double_clicking_a_link_selects_it_without_opening(cx: &mut TestAppContext) {
    let (mut window, backend) = open_terminal(cx, "pty");
    assert_eq!(backend, "pty");
    let (target, _) = print_and_locate(
        &mut window,
        "echo https://example.com/copyme",
        "https://example.com/copyme",
    );
    window
        .cx
        .write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
    plain_click(&mut window, target, 1);
    plain_click(&mut window, target, 2);
    window.cx.executor().advance_clock(PAST_DOUBLE_CLICK);
    window.settle();
    assert_eq!(window.cx.opened_url(), None);
    let copied = window.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("https://example.com/copyme"));
}

#[gpui_kit::test]
fn non_web_schemes_never_open_from_terminal(cx: &mut TestAppContext) {
    let (mut window, backend) = open_terminal(cx, "pty");
    assert_eq!(backend, "pty");
    let command = r"printf 'file:///tmp/secret.txt \033]8;;file:///tmp/tool.app\033\\HIDDEN_LINK\033]8;;\033\\\n'";
    let (file_pos, _) = print_and_locate(&mut window, command, "file:///tmp/secret.txt");
    plain_click(&mut window, file_pos, 1);
    assert!(!inspect_terminal(&mut window).unwrap().3);
    window.cx.executor().advance_clock(PAST_DOUBLE_CLICK);
    window.settle();
    assert_eq!(window.cx.opened_url(), None);

    // Find and click the hidden OSC 8 file:// link as well.
    let hidden_pos = {
        let (_, Some(screen), Some((origin, cell)), _) = inspect_terminal(&mut window).unwrap()
        else {
            panic!("screen missing");
        };
        let mut found = None;
        for row in 0..screen.rows {
            let line: String = screen.row(row).iter().map(|c| c.ch).collect();
            if let Some(byte_idx) = line.find("HIDDEN_LINK") {
                let col = line[..byte_idx].chars().count();
                found = Some(
                    origin
                        + point(
                            cell.width * (col as f32 + 0.5),
                            cell.height * (f32::from(row) + 0.5),
                        ),
                );
                break;
            }
        }
        found.expect("HIDDEN_LINK on screen")
    };
    window.cx.simulate_event(MouseDownEvent {
        position: hidden_pos,
        modifiers: Modifiers::command(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    plain_click(&mut window, hidden_pos, 1);
    assert!(!inspect_terminal(&mut window).unwrap().3);
    window.cx.executor().advance_clock(PAST_DOUBLE_CLICK);
    window.settle();
    assert_eq!(window.cx.opened_url(), None);
}

#[gpui_kit::test]
fn a_click_on_a_hidden_link_through_herdr_core_opens_it(cx: &mut TestAppContext) {
    if !moonframe_mux::herdr_core_installed() {
        eprintln!("herdr-core is not installed; skipped");
        return;
    }
    let (mut window, backend) = open_terminal(cx, "herdr-core");
    assert_eq!(
        backend, "herdr-core",
        "expected herdr-core backend, got fallback `{backend}`"
    );
    // herdr-core keeps the terminal alive across runs, so include a fresh
    // token to ensure we match the new output rather than a prior run's.
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let label = format!("!1939 MR {nonce}");
    let printed =
        format!(r"printf '\033]8;;https://example.com/mr/1939\033\\{label}\033]8;;\033\\\n'");
    let (target, _) = print_and_locate(&mut window, &printed, &label);
    plain_click(&mut window, target, 1);
    window.cx.executor().advance_clock(PAST_DOUBLE_CLICK);
    window.settle();
    assert_eq!(
        window.cx.opened_url().as_deref(),
        Some("https://example.com/mr/1939")
    );
}
