//! `moonframe.view` in the window: a provider's call, on its own thread,
//! asks a main window to read a mod's view or act on it, and waits for the
//! answer. Each ask runs on the main thread as a job of its own, so what
//! an act sets off (a field's `change`) has landed before the next ask
//! reads the view again; the read goes to the window the act went to. A
//! job its caller stopped waiting for is dropped, never run late.

use {
    super::*,
    moonframe_core::{Acting, Input, ViewAct, ViewTree},
    std::{
        collections::BTreeSet,
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicU8, Ordering},
            mpsc,
        },
    },
};

/// Work for the main thread, from a provider's thread.
type Job = Box<dyn FnOnce(&mut App) + Send>;

/// Where a provider's calls reach the app's main windows: empty until the
/// app runs them. Each app has its own, made with its launch.
#[derive(Clone, Default)]
pub(crate) struct Windows(Arc<Mutex<Option<futures::channel::mpsc::UnboundedSender<Job>>>>);

/// The window that took an act, for the read after it.
pub(crate) type Chosen = WindowId;

impl Windows {
    /// Runs the jobs providers send, from now on.
    pub(super) fn serve(&self, cx: &mut App) {
        let (jobs, mut waiting) = futures::channel::mpsc::unbounded::<Job>();
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(jobs);
        cx.spawn(async move |cx| {
            while let Some(job) = waiting.next().await {
                cx.update(job);
            }
        })
        .detach();
    }

    /// Runs `work` on the app of the main window `chosen`, else the front
    /// one, on the main thread, and waits up to `timeout` for its answer
    /// and the window it ran in: from a provider's thread, never the main
    /// one. Given up, it does not run later.
    pub(crate) fn on<R: Send + 'static>(
        &self,
        chosen: Option<Chosen>,
        timeout: Duration,
        work: impl FnOnce(
            &mut MoonframeApp,
            &mut Window,
            &mut Context<MoonframeApp>,
        ) -> Result<R, String>
        + Send
        + 'static,
    ) -> Result<(R, Chosen), String> {
        const PENDING: u8 = 0;
        const RUNNING: u8 = 1;
        const CANCELLED: u8 = 2;
        let (answer, answered) = mpsc::channel();
        let state = Arc::new(AtomicU8::new(PENDING));
        let job_state = Arc::clone(&state);
        let job: Job = Box::new(move |cx| {
            // Atomically claim the job; if the caller timed out first, drop it.
            if job_state
                .compare_exchange(PENDING, RUNNING, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            let result = match main_window(chosen, cx) {
                Some((app, window)) => window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |app, cx| work(app, window, cx))
                    })
                    .unwrap_or_else(|error| Err(format!("the window is gone: {error}")))
                    .map(|answer| (answer, window.window_id())),
                None => Err("the app has no such main window open".to_owned()),
            };
            let _ = answer.send(result);
        });
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .ok_or("the app has not started its windows")?
            .unbounded_send(job)
            .map_err(|_| "the app is closing".to_owned())?;
        match answered.recv_timeout(timeout) {
            Ok(result) => result,
            Err(_) => {
                // If the main thread already transitioned PENDING -> RUNNING,
                // wait briefly for its result rather than returning timeout
                // while the mutation is already executing.
                if state
                    .compare_exchange(PENDING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                    && let Ok(result) = answered.recv_timeout(timeout)
                {
                    return result;
                }
                Err("the window did not answer in time".to_owned())
            },
        }
    }
}

/// The main window `chosen`, else the front one, and its app.
fn main_window(
    chosen: Option<Chosen>,
    cx: &App,
) -> Option<(Entity<MoonframeApp>, AnyWindowHandle)> {
    let app = match chosen {
        Some(id) => hub::every(cx)
            .into_iter()
            .find(|app| app.read(cx).main_window == id)?,
        None => hub::front(cx)?,
    };
    let id = app.read(cx).main_window;
    let window = cx
        .windows()
        .into_iter()
        .find(|window| window.window_id() == id)?;
    Some((app, window))
}

impl MoonframeApp {
    /// The mod `name`'s view as `reaches` lets it be read, its fields
    /// showing the text typed in them.
    pub(crate) fn read_view(
        &self,
        name: &str,
        reaches: &dyn Fn(&str) -> bool,
        cx: &App,
    ) -> Result<ViewTree, String> {
        let live = |owner: &str, id: &str| self.inputs.text(owner, id, cx);
        self.workspace.view_tree(name, reaches, &live)
    }

    /// Does `act` to the element `reference` of the mod `name`'s view, as
    /// a person's click, typing or key would: the element's own messages,
    /// a field's through the field itself while it is drawn.
    pub(crate) fn act_on_view(
        &mut self,
        name: &str,
        reaches: &dyn Fn(&str) -> bool,
        reference: &str,
        act: &ViewAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match self.workspace.view_act(name, reaches, reference, act)? {
            Acting::Send { owner, action } => self.dispatch(&owner, &action, window, cx),
            Acting::Copy { owner, text, then } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if let Some(action) = then {
                    self.dispatch(&owner, &action, window, cx);
                }
            },
            Acting::Fill {
                owner,
                id,
                to,
                change,
                text,
            } => {
                let typed = id
                    .as_deref()
                    .is_some_and(|id| self.inputs.fill(&owner, id, &text, window, cx).is_ok());
                match change {
                    _ if typed => {},
                    Some(change) => {
                        let action = Action::Send {
                            to,
                            msg: Input::message_at(&change, &text, text.len()),
                        };
                        self.dispatch(&owner, &action, window, cx);
                    },
                    None => return Err("the field is not drawn, and has no `change`".to_owned()),
                }
            },
            Acting::FieldKey {
                owner,
                id,
                to,
                msg,
                browser,
                value,
            } => {
                let value = id
                    .and_then(|id| self.inputs.text(&owner, &id, cx))
                    .unwrap_or(value);
                if let Some(browser) = browser {
                    let mod_of = to.as_deref().unwrap_or(&owner);
                    if self.browsers.visit(mod_of, &browser, &value) {
                        cx.notify();
                    }
                }
                if let Some(msg) = msg {
                    let action = Action::Send {
                        to,
                        msg: Input::message(&msg, &value),
                    };
                    self.dispatch(&owner, &action, window, cx);
                }
            },
        }
        Ok(())
    }

    /// What the mods `owners` (those a view read reached) report wrong, as
    /// `name: problem` lines, and the stylesheet (`<entry>/style.luau`) of
    /// an entry the read reached, itself or a mounted copy (`<entry>#id`).
    pub(crate) fn view_problems(&self, owners: &BTreeSet<String>) -> Vec<String> {
        self.workspace
            .problems()
            .into_iter()
            .filter(|(name, _)| reached(name, owners))
            .map(|(name, problem)| format!("{name}: {problem}"))
            .collect()
    }
}

/// Whether the problem `name` is one a view read that reached `owners`
/// tells: theirs, or the stylesheet of an entry it reached, itself or a
/// mounted copy (`<entry>#id`). Nothing else under an owner's name.
fn reached(name: &str, owners: &BTreeSet<String>) -> bool {
    match name.strip_suffix("/style.luau") {
        Some(scope) => owners.iter().any(|owner| {
            owner
                .split_once('#')
                .map_or(owner.as_str(), |(entry, _)| entry)
                == scope
        }),
        None => owners.contains(name),
    }
}

#[cfg(test)]
mod reached_tests {
    use {super::reached, std::collections::BTreeSet};

    #[test]
    fn a_read_tells_its_owners_problems_and_their_entry_stylesheets_alone() {
        let owners: BTreeSet<String> = ["user:mini#second", "demos", "shell"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert!(reached("shell", &owners));
        // A mounted copy's entry stylesheet.
        assert!(reached("user:mini/style.luau", &owners));
        // Not a demo's or a hidden component's problem under an owner's name.
        assert!(!reached("demos/button.luau", &owners));
        assert!(!reached("shell/#3", &owners));
        // Nor an entry the read never reached.
        assert!(!reached("user:other/style.luau", &owners));
    }
}
