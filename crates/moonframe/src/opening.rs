//! Opens windows, and keeps what follows an open in order.
//!
//! GPUI opens a window in a task of its own rather than before
//! `App::open_window` returns, and dropping that task cancels the window. So
//! what uses a new window goes in [`window`]'s `then`, and what expects one
//! asked for earlier, or must not ask for a second one meanwhile, goes through
//! [`settled`].
use std::collections::VecDeque;

use gpui_kit::{App, Entity, Global, Render, Window, WindowHandle, WindowOptions};

/// A window just opened, or why it could not.
pub(crate) type Opened<V> = gpui_kit::Result<WindowHandle<V>>;

type Waiting = Box<dyn FnOnce(&mut App)>;

#[derive(Default)]
struct Opening {
    /// Windows asked for that are not open yet.
    pending: usize,
    /// What waits for them, in the order it was asked for.
    waiting: VecDeque<Waiting>,
}

impl Global for Opening {}

/// Opens a window showing what `build` returns, then hands `then` its handle,
/// or why it could not open.
pub(crate) fn window<V: Render + 'static>(
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    then: impl FnOnce(Opened<V>, &mut App) + 'static,
    cx: &mut App,
) {
    let opening = cx.open_window(options, build);
    after(opening, then, cx);
}

/// Hands `then` what `work` comes to, and counts as a window still opening
/// until it has: for what one needs read before it opens.
pub(crate) fn after<T: 'static>(
    work: impl Future<Output = T> + 'static,
    then: impl FnOnce(T, &mut App) + 'static,
    cx: &mut App,
) {
    cx.default_global::<Opening>().pending += 1;
    cx.spawn(async move |cx| {
        let done = work.await;
        cx.update(|cx| {
            then(done, cx);
            settle(cx);
        });
    })
    .detach();
}

/// One window fewer is opening; what waited for the last runs.
fn settle(cx: &mut App) {
    cx.default_global::<Opening>().pending -= 1;
    // One of them may open a window itself; the rest then wait again.
    while let Some(next) = next(cx) {
        next(cx);
    }
}

/// Makes a window count as still opening while `during` runs: a test's own
/// open before anything else can happen.
#[cfg(all(test, unix, feature = "markdown"))]
pub(crate) fn while_opening(
    cx: &mut gpui_kit::TestAppContext,
    during: impl FnOnce(&mut gpui_kit::TestAppContext),
) {
    cx.update(|cx| cx.default_global::<Opening>().pending += 1);
    during(cx);
    cx.update(settle);
}

/// Runs `f` once no window is still opening: now, when none is.
pub(crate) fn settled(f: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    let opening = cx.default_global::<Opening>();
    if opening.pending == 0 {
        f(cx);
    } else {
        opening.waiting.push_back(Box::new(f));
    }
}

/// Whether a window asked for is not open yet.
pub(crate) fn any(cx: &App) -> bool {
    cx.try_global::<Opening>()
        .is_some_and(|opening| opening.pending > 0)
}

fn next(cx: &mut App) -> Option<Waiting> {
    let opening = cx.default_global::<Opening>();
    (opening.pending == 0)
        .then(|| opening.waiting.pop_front())
        .flatten()
}

#[cfg(test)]
mod tests {
    use {
        super::{settled, window},
        gpui_kit::{AppContext, Empty, Global, TestAppContext, WindowOptions},
    };

    #[derive(Default)]
    struct Log(Vec<&'static str>);

    impl Global for Log {}

    fn log(entry: &'static str, cx: &mut gpui_kit::App) {
        cx.default_global::<Log>().0.push(entry);
    }

    fn open(entry: &'static str, cx: &mut gpui_kit::App) {
        window(
            WindowOptions::default(),
            |_, cx| cx.new(|_| Empty),
            move |opened, cx| {
                assert!(opened.is_ok());
                log(entry, cx);
            },
            cx,
        );
    }

    #[gpui_kit::test]
    fn what_waits_runs_in_order_and_behind_the_windows_it_opens(cx: &mut TestAppContext) {
        cx.update(|cx| {
            settled(|cx| log("at once", cx), cx);
            open("first", cx);
            settled(|cx| open("second", cx), cx);
            settled(|cx| log("after second", cx), cx);
            // The window opens after this update, so nothing ran yet.
            assert_eq!(cx.global::<Log>().0, ["at once"]);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(cx.windows().len(), 2);
            assert_eq!(cx.global::<Log>().0, [
                "at once",
                "first",
                "second",
                "after second"
            ]);
        });
    }
}
