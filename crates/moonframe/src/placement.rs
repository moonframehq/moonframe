//! Where the main window was and how large, kept per app (and profile) in
//! the app's state folder, so the next launch opens it there.
//!
//! The file is read before the event loop starts and written off the UI
//! thread, at most twice a second while the window moves, and once more as
//! the app quits. A frame is never dropped: one whose screen is gone goes to
//! the screen it overlaps most (else the primary one), and one moved off its
//! screen comes back onto it, sized between the window's smallest and the
//! screen's work area.
//! Runs without the user's folder (`--no-user`: checks, screenshots) and
//! shells that say `window = { remember = false }` keep nothing.

use {
    gpui_kit::{
        App, AppContext as _, Bounds, Context, DisplayId, Pixels, Subscription, Window,
        WindowBounds, point, px, size,
    },
    serde::{Deserialize, Serialize},
    std::{
        cell::{Cell, RefCell},
        path::{Path, PathBuf},
        rc::Rc,
        time::Duration,
    },
};

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

/// How long a burst of moves and resizes settles before it is saved.
const SETTLE: Duration = Duration::from_millis(500);
/// The main window as it last was.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Saved {
    /// Windowed, maximized, or fullscreen; the frame is the one it goes
    /// back to when it is neither.
    state: State,
    frame: Frame,
    /// The screen it was on: the system's stable id for it, where there is
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display: Option<String>,
    /// That screen's bounds in the desktop's coordinates, to find the
    /// nearest one should it be gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screen: Option<Frame>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Windowed,
    Maximized,
    Fullscreen,
}

/// A rectangle in logical pixels, as GPUI places windows.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Frame {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Frame {
    fn of(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
        }
    }

    fn bounds(self) -> Bounds<Pixels> {
        Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width), px(self.height)),
        )
    }

    fn finite(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
    }

    /// How much of `self` lies on `other`, in square pixels.
    fn overlap(self, other: Self) -> f32 {
        let along = |start: f32, length: f32, other_start: f32, other_length: f32| {
            ((start + length).min(other_start + other_length) - start.max(other_start)).max(0.)
        };
        along(self.x, self.width, other.x, other.width)
            * along(self.y, self.height, other.y, other.height)
    }

    fn moved(self, by: (f32, f32)) -> Self {
        Self {
            x: self.x + by.0,
            y: self.y + by.1,
            ..self
        }
    }
}

/// Where the main window's place is kept: `window.json` beside the state
/// database, `window-<profile>.json` for a profile.
pub(crate) fn file(profile: Option<&str>) -> PathBuf {
    crate::paths::state(profile).with_file_name(match profile {
        Some(profile) => format!("window-{profile}.json"),
        None => "window.json".to_owned(),
    })
}

/// What `path` keeps, or `None` when there is nothing (yet) or it is
/// unreadable, which opens the window at its default place.
pub(crate) fn load(path: &Path) -> Option<Saved> {
    let text = std::fs::read_to_string(path).ok()?;
    parse(&text)
        .inspect_err(|problem| {
            tracing::warn!(
                "{}: {problem}; opening at the default place",
                path.display()
            );
        })
        .ok()
}

fn parse(text: &str) -> serde_json::Result<Saved> {
    serde_json::from_str(text)
}

fn serialize(saved: &Saved) -> serde_json::Result<String> {
    serde_json::to_string_pretty(saved)
}

/// `frame` kept within `screen`, both in the same coordinates: sized
/// between `smallest` and the screen, then moved fully onto it, however
/// far off it was. `None` only when it is no frame at all.
pub(crate) fn fit(frame: Frame, screen: Frame, smallest: (f32, f32)) -> Option<Frame> {
    if !frame.finite()
        || !screen.finite()
        || frame.width <= 0.
        || frame.height <= 0.
        || screen.width <= 0.
        || screen.height <= 0.
    {
        return None;
    }
    let width = frame.width.max(smallest.0).min(screen.width);
    let height = frame.height.max(smallest.1).min(screen.height);
    Some(Frame {
        x: frame.x.clamp(screen.x, screen.x + screen.width - width),
        y: frame.y.clamp(screen.y, screen.y + screen.height - height),
        width,
        height,
    })
}

/// The bounds and screen to reopen `saved` at: its own screen if it is
/// still there, else the one it overlaps most, else the primary one, the
/// frame kept on it.
pub(crate) fn reopen(
    saved: &Saved,
    smallest: (f32, f32),
    cx: &App,
) -> Option<(WindowBounds, DisplayId)> {
    let displays = cx.displays();
    let own = saved.display.as_deref().and_then(|id| {
        displays
            .iter()
            .find(|display| display.uuid().is_ok_and(|uuid| uuid.to_string() == id))
    });
    let (display, frame) = match own {
        Some(display) => (display.clone(), saved.frame),
        None => {
            let desktop = on_desktop(saved);
            let screens: Vec<Frame> = displays
                .iter()
                .map(|display| Frame::of(display.bounds()))
                .collect();
            let display = match desktop.and_then(|desktop| nearest(desktop, &screens)) {
                Some(index) => displays[index].clone(),
                None => cx.primary_display()?,
            };
            // Its place on the desktop, as that screen's windows are placed.
            let frame = desktop.map_or(saved.frame, |desktop| {
                let (x, y) = origin(Frame::of(display.bounds()));
                desktop.moved((-x, -y))
            });
            (display, frame)
        },
    };
    let frame = fit(frame, screen_frame(display.visible_bounds()), smallest)?;
    let bounds = frame.bounds();
    let bounds = match saved.state {
        State::Windowed => WindowBounds::Windowed(bounds),
        State::Maximized => WindowBounds::Maximized(bounds),
        State::Fullscreen => WindowBounds::Fullscreen(bounds),
    };
    Some((bounds, display.id()))
}

/// Where `saved`'s frame lay on the desktop. macOS places a window from
/// the top left of its own screen, so that screen's place is added: unknown
/// for a place saved before screens were kept.
fn on_desktop(saved: &Saved) -> Option<Frame> {
    if cfg!(target_os = "macos") {
        let (x, y) = origin(saved.screen?);
        Some(saved.frame.moved((x, y)))
    } else {
        Some(saved.frame)
    }
}

/// Where a window on `screen` (its bounds on the desktop) is placed from:
/// its top left on macOS, the desktop's elsewhere.
fn origin(screen: Frame) -> (f32, f32) {
    if cfg!(target_os = "macos") {
        (screen.x, screen.y)
    } else {
        (0., 0.)
    }
}

/// Of `screens`, the one `frame` overlaps most, if it overlaps any: both in
/// the desktop's coordinates.
fn nearest(frame: Frame, screens: &[Frame]) -> Option<usize> {
    screens
        .iter()
        .map(|screen| frame.overlap(*screen))
        .enumerate()
        .filter(|(_, overlap)| *overlap > 0.)
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(index, _)| index)
}

/// The screen as window bounds see it. macOS gives a window's bounds from
/// the top left of its own screen; the others in the desktop's coordinates.
fn screen_frame(visible: Bounds<Pixels>) -> Frame {
    let mut frame = Frame::of(visible);
    if cfg!(target_os = "macos") {
        frame.x = 0.;
        frame.y = 0.;
    }
    frame
}

/// How much of its screen's width and height a maximized or fullscreen
/// window covers at least; compositor gaps leave it a little short.
const FILLS: f32 = 0.9;

/// The state to keep and its frame, from what the window `reported`,
/// whether it says it is `maximized`, its `live` bounds, and its screen's
/// (visible, whole) bounds. Some compositors, such as Hyprland, mark a
/// floating window maximized while it covers only part of the screen: GPUI
/// then reports the frame it had before, and every later move or resize
/// would go unsaved. A window that says it is maximized or fullscreen but
/// does not fill its screen is kept as the window it visibly is.
fn kept(
    reported: WindowBounds,
    maximized: bool,
    live: Bounds<Pixels>,
    screen: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
) -> (State, Bounds<Pixels>) {
    let (state, bounds) = match reported {
        WindowBounds::Windowed(bounds) if maximized => (State::Maximized, bounds),
        WindowBounds::Windowed(bounds) => return (State::Windowed, bounds),
        WindowBounds::Maximized(bounds) => (State::Maximized, bounds),
        WindowBounds::Fullscreen(bounds) => (State::Fullscreen, bounds),
    };
    let Some((visible, whole)) = screen else {
        return (state, bounds);
    };
    let covered = if state == State::Fullscreen {
        whole
    } else {
        visible
    };
    let fills = f32::from(live.size.width) >= f32::from(covered.size.width) * FILLS
        && f32::from(live.size.height) >= f32::from(covered.size.height) * FILLS;
    if fills {
        (state, bounds)
    } else {
        (State::Windowed, live)
    }
}

/// What `window` is now, to save. Its inner bounds, without the shadow band
/// a client-decorated Linux window draws around itself: a window opens with
/// that band outside the size it is given, so the outer bounds would reopen
/// it larger by the band each launch.
fn snapshot(window: &Window, cx: &App) -> Saved {
    let display = window.display(cx);
    let (state, bounds) = kept(
        window.inner_window_bounds(),
        window.is_maximized(),
        window.bounds(),
        display
            .as_ref()
            .map(|display| (display.visible_bounds(), display.bounds())),
    );
    Saved {
        state,
        frame: Frame::of(bounds),
        display: window
            .display(cx)
            .and_then(|display| display.uuid().ok())
            .map(|uuid| uuid.to_string()),
        screen: window
            .display(cx)
            .map(|display| Frame::of(display.bounds())),
    }
}

/// Saves `window`'s place to `path` as it moves, resizes, or goes
/// fullscreen, and once more as the app quits; the caller keeps the
/// subscriptions as long as the window is open.
pub(crate) fn remember<T: 'static>(
    path: PathBuf,
    window: &mut Window,
    cx: &mut Context<T>,
) -> [Subscription; 2] {
    // The newest place not yet written, and whether a write is waiting
    // for the burst to settle.
    let latest: Rc<RefCell<Option<Saved>>> = Rc::default();
    let waiting = Rc::new(Cell::new(false));
    let path = Rc::new(path);
    let (on_quit, quit_path) = (latest.clone(), path.clone());
    let moved = cx.observe_window_bounds(window, move |_, window, cx| {
        let now = snapshot(window, cx);
        if latest.borrow().as_ref() == Some(&now) {
            return;
        }
        *latest.borrow_mut() = Some(now);
        if waiting.replace(true) {
            return;
        }
        let (latest, waiting, path) = (latest.clone(), waiting.clone(), path.clone());
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SETTLE).await;
            waiting.set(false);
            let Some(saved) = latest.borrow_mut().take() else {
                return;
            };
            let path = PathBuf::clone(&path);
            cx.background_spawn(async move { write(&path, &saved) })
                .await;
        })
        .detach();
    });
    let quitting = cx.on_app_quit(move |_, cx| {
        let saved = on_quit.borrow_mut().take();
        let path = PathBuf::clone(&quit_path);
        cx.background_spawn(async move {
            if let Some(saved) = saved {
                write(&path, &saved);
            }
        })
    });
    [moved, quitting]
}

/// Writes `saved` to `path` through a temporary file, so a crash mid-write
/// leaves the last place whole.
fn write(path: &Path, saved: &Saved) {
    let written = serialize(saved)
        .map_err(std::io::Error::other)
        .and_then(|text| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let temporary = path.with_extension("json.tmp");
            std::fs::write(&temporary, text)?;
            std::fs::rename(&temporary, path)
        });
    if let Err(problem) = written {
        tracing::warn!(
            "cannot keep the window's place in {}: {problem}",
            path.display()
        );
    }
}
