//! Edits that could not be saved stop further ones until they are, or until
//! the person quits without them; and the app leaves only once they are.
//! Nothing here waits for the disk but the system ending the app.

use {
    crate::app::MoonframeApp,
    futures::{FutureExt as _, StreamExt as _, channel::mpsc, select_biased},
    gpui_kit::{AnyWindowHandle, App, Entity, Global, PromptLevel},
    moonframe_store::durable::{DurableHandle, SaveStatus},
    std::time::Duration,
};

/// How long the system ending the app (logging out) waits for the last save;
/// it gives an app a few seconds.
const LAST_SAVE: Duration = Duration::from_secs(2);

const AGAIN: &str = "Try Again";
const WITHOUT: &str = "Quit Without Saving";

/// What the store's own thread tells the window.
enum Told {
    Failed(String),
    Closed,
}

/// The one window's saving.
struct Saving {
    handle: DurableHandle,
    app: Entity<MoonframeApp>,
    told: mpsc::UnboundedSender<Told>,
    /// Whether the person asked to quit: the app does once all is saved.
    leaving: bool,
}

impl Global for Saving {}

/// Whether this process runs an exported app.
pub(crate) fn on(cx: &App) -> bool {
    cx.has_global::<Saving>()
}

/// Takes over closing the window or quitting, in an exported app: it leaves
/// once all is saved. False in any other.
pub(crate) fn closes(cx: &mut App) -> bool {
    if !on(cx) {
        return false;
    }
    // The app may be in the middle of something, a click on it even.
    cx.defer(leave);
    true
}

fn leave(cx: &mut App) {
    let saving = cx.global_mut::<Saving>();
    if std::mem::replace(&mut saving.leaving, true) {
        return;
    }
    finish(cx);
}

/// Saves all there is and closes the store, or tells why it could not.
fn finish(cx: &mut App) {
    let saving = cx.global::<Saving>();
    let (handle, told) = (saving.handle.clone(), saving.told.clone());
    let app = saving.app.clone();
    app.update(cx, |app, _| app.workspace.flush());
    handle.finish(move |status| {
        let _ = told.unbounded_send(match status {
            SaveStatus::Failed { reason } => Told::Failed(reason),
            _ => Told::Closed,
        });
    });
}

/// Follows the saving of `app`, shown in `window`.
pub(crate) fn watch(
    handle: DurableHandle,
    app: Entity<MoonframeApp>,
    window: AnyWindowHandle,
    cx: &mut App,
) {
    let (told, mut hears) = mpsc::unbounded();
    let failed = told.clone();
    handle.subscribe(move |status| {
        if let SaveStatus::Failed { reason } = status {
            let _ = failed.unbounded_send(Told::Failed(reason.clone()));
        }
    });
    if let SaveStatus::Failed { reason } = handle.status() {
        let _ = told.unbounded_send(Told::Failed(reason));
    }
    // After the app's own, which hands the store what the workspace has.
    let last = handle.clone();
    cx.on_app_quit(move |_| {
        wait_for_last_save(&last);
        async {}
    })
    .detach();
    cx.set_global(Saving {
        handle: handle.clone(),
        app,
        told,
        leaving: false,
    });
    cx.spawn(async move |cx| {
        while let Some(told) = hears.next().await {
            let Told::Failed(reason) = told else {
                cx.update(|cx| cx.quit());
                return;
            };
            // Solved meanwhile, as by the retry a quit makes.
            if !matches!(handle.status(), SaveStatus::Failed { .. }) {
                continue;
            }
            let asked = window.update(cx, |_, window, cx| {
                // Over the whole window, which takes no edit until answered.
                window.prompt(
                    PromptLevel::Critical,
                    "Your latest changes are not saved",
                    Some(&format!(
                        "“{}” could not write them to this computer: {reason}. Until it can, \
                         nothing more can be changed.",
                        crate::title()
                    )),
                    &[AGAIN, WITHOUT],
                    cx,
                )
            });
            let Ok(answer) = asked else {
                return;
            };
            let mut answer = answer.fuse();
            let answer = loop {
                select_biased! {
                    told = hears.next() => match told {
                        // Still not saved, as the question says.
                        Some(Told::Failed(_)) => {},
                        // A quit asked another way tried again, and saved.
                        _ => {
                            cx.update(|cx| cx.quit());
                            return;
                        },
                    },
                    answer = answer => break answer,
                }
            };
            cx.update(|cx| {
                if answer == Ok(1) {
                    handle.discard();
                    finish(cx);
                } else if cx.global::<Saving>().leaving {
                    finish(cx);
                } else {
                    handle.retry();
                }
            });
        }
    })
    .detach();
}

fn wait_for_last_save(handle: &DurableHandle) {
    let (sender, saved) = std::sync::mpsc::channel();
    handle.finish(move |status| {
        let _ = sender.send(status);
    });
    if saved.recv_timeout(LAST_SAVE) != Ok(SaveStatus::Saved) {
        tracing::error!("the app ended with changes that could not be saved");
    }
}
