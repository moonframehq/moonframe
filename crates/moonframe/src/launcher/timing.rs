//! What a press took, for `MOONFRAME_LAUNCHER_LOG` and
//! `MOONFRAME_LAUNCHER_BENCH`.
//!
//! Each line has, in milliseconds from the shortcut's handler: `drawn` (what
//! had changed was drawn), `ordered` (AppKit took the window) and `listed`
//! (the window server, asked from another thread, says it is on screen). The
//! display shows it at its next refresh after that, at most `refresh` later.
//! `key` is whether it had the keyboard by then.

use {
    crate::launcher::macos::toggle,
    gpui_kit::App,
    objc2::MainThreadMarker,
    objc2_app_kit::{NSScreen, NSWindow},
    serde_json::json,
    std::{
        fs::OpenOptions,
        io::Write as _,
        path::PathBuf,
        thread,
        time::{Duration, Instant},
    },
};

/// How long the window server may take before a press is logged as lost.
const LOST: Duration = Duration::from_secs(1);

fn log_path() -> Option<PathBuf> {
    std::env::var_os("MOONFRAME_LAUNCHER_LOG")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub(super) fn shown(window: &NSWindow, main: MainThreadMarker, pressed: Instant, drawn: Instant) {
    let Some(path) = log_path() else {
        return;
    };
    let ordered = Instant::now();
    let refresh = NSScreen::mainScreen(main).map_or(60, |screen| screen.maximumFramesPerSecond());
    let number = window.windowNumber();
    let key = window.isKeyWindow();
    thread::spawn(move || {
        let listed = loop {
            if on_screen(number) {
                break Some(Instant::now());
            }
            if pressed.elapsed() > LOST {
                break None;
            }
            thread::sleep(Duration::from_micros(100));
        };
        let ms = |at: Instant| (at - pressed).as_secs_f64() * 1000.0;
        let line = json!({
            "drawn": ms(drawn),
            "ordered": ms(ordered),
            "key": key,
            "listed": listed.map(ms),
            "refresh": 1000.0 / refresh.max(1) as f64,
        });
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    });
}

/// Whether the window server lists window `number` as on screen.
#[allow(unsafe_code, reason = "CoreGraphics' window list; see SAFETY")]
fn on_screen(number: isize) -> bool {
    use objc2_core_graphics::{CGWindowListCreate, CGWindowListOption};

    let Some(list) = CGWindowListCreate(CGWindowListOption::OptionOnScreenOnly, 0) else {
        return false;
    };
    (0..list.count()).any(|at| {
        // SAFETY: `at` is within the array, whose values are window numbers
        // stored as pointers, never dereferenced.
        let value = unsafe { list.value_at_index(at) };
        value as isize == number
    })
}

/// Shows and hides the launcher `MOONFRAME_LAUNCHER_BENCH` times, as the
/// shortcut does, then quits.
pub(super) fn bench(cx: &App) {
    let Some(times) = std::env::var("MOONFRAME_LAUNCHER_BENCH")
        .ok()
        .and_then(|times| times.parse::<u32>().ok())
    else {
        return;
    };
    cx.spawn(async move |cx| {
        let wait = |ms: u64| cx.background_executor().timer(Duration::from_millis(ms));
        wait(3000).await;
        for turn in 0..u64::from(times) {
            // Uneven, so presses land anywhere within a refresh.
            toggle();
            wait(150 + turn * 7 % 41).await;
            toggle();
            wait(150 + turn * 13 % 37).await;
        }
        wait(500).await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}
