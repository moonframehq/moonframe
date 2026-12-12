//! `app:window` with `closed`: the mod that opened another's window hears
//! it close, once. The message belongs to the window it was asked of, so
//! a window closed and opened again in one update reports only its own
//! close; and what a mod does on hearing it opens no window, so a window
//! can't be made to open and close forever.

use super::*;

/// What a close report is flushed as, for the logs. The requests it
/// brought are known by `hearing_closed`, not by this: a mod may be named
/// so too.
const TAG: &str = "window-closed";

impl MoonframeApp {
    /// Tells `asker` `msg` as the mod `name`'s window closes: the window
    /// open once the requests before this have run, or at once when there
    /// is none.
    pub(super) fn tell_on_close(
        &mut self,
        asker: &str,
        name: &str,
        msg: Data,
        cx: &mut Context<Self>,
    ) {
        let app = cx.entity();
        let (asker, name) = (asker.to_owned(), name.to_owned());
        // After the open `show_mod_window` queued has finished, as GPUI opens
        // a window in a task, and any close queued before it.
        windows::after_opening(cx, move |cx| {
            let open = (app.read(cx).mod_windows.get(&name).copied()).filter(|handle| {
                cx.windows()
                    .iter()
                    .any(|window| window.window_id() == handle.window_id())
            });
            app.update(cx, |app, cx| match open {
                Some(handle) => {
                    // Each mod hears what it asked last.
                    let told = app.window_closed.entry(handle.window_id()).or_default();
                    told.retain(|(earlier, _)| *earlier != asker);
                    told.push((asker, msg));
                },
                None => app.tell_closed(vec![(asker, msg)], cx),
            });
        });
    }

    /// The mod window `id` closed: whoever asked hears it.
    pub(crate) fn mod_window_gone(&mut self, id: WindowId, cx: &mut Context<Self>) {
        if let Some(told) = self.window_closed.remove(&id) {
            self.tell_closed(told, cx);
        }
    }

    fn tell_closed(&mut self, told: Vec<(String, Data)>, cx: &mut Context<Self>) {
        if told.is_empty() {
            return;
        }
        for (asker, msg) in told {
            self.workspace.send(&asker, &asker, msg);
        }
        self.hearing_closed = true;
        self.flush(TAG, cx);
        self.hearing_closed = false;
    }

    /// Refuses the windows the updates that heard a close asked to open.
    pub(super) fn refuse_reopening(&mut self, requests: &mut Vec<(String, Request)>) {
        if !self.hearing_closed {
            return;
        }
        requests.retain(|(asker, request)| {
            let opens = matches!(
                request,
                Request::Window(WindowRequest::Open { .. } | WindowRequest::Scratch(_))
            );
            if opens {
                self.workspace.refuse(
                    asker,
                    Error::new("`app:window`: a window's `closed` message opens no window"),
                );
            }
            !opens
        });
    }
}
