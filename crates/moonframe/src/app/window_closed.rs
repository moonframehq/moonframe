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
            let open = (app.read(cx).mod_windows.get(&name).copied())
                .filter(|handle| windows::is_open(*handle, cx));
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

    /// The mod window `id` closed: whoever asked hears it. A `pane` that
    /// went with the main window, or as the app quits, was not closed by the
    /// user: it is not told, so what a mod keeps says it is open and the
    /// next launch can open it again.
    pub(crate) fn mod_window_gone(&mut self, id: WindowId, pane: bool, cx: &mut Context<Self>) {
        let Some(told) = self.window_closed.remove(&id) else {
            return;
        };
        let main = self.main_window;
        if !pane || cx.windows().iter().any(|window| window.window_id() == main) {
            self.tell_closed(told, cx);
        }
    }

    /// The main window closed: the windows its views were moved to go too.
    pub(super) fn close_panes(&mut self, cx: &mut Context<Self>) {
        // But for those that stand alone.
        let names: Vec<_> = (self.workspace.window_panes())
            .filter(|name| !self.alone.contains_key(*name))
            .map(str::to_owned)
            .collect();
        // After any the last update opened.
        let app = cx.entity();
        #[cfg(feature = "connections")]
        let hub = self.hub.clone();
        windows::after_opening(cx, move |cx| {
            // Settings showing this app's pages would hear nothing more.
            #[cfg(feature = "connections")]
            if let Some((settings, shown)) = hub.read(cx).plugins.clone()
                && (shown.upgrade()).is_some_and(|shown| shown.read(cx).belongs_to(&app))
            {
                let _ = settings.update(cx, |_, window, _| window.remove_window());
            }
            for name in names {
                let handle = app.update(cx, |app, _| app.mod_windows.remove(&name));
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
        });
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
    pub(super) fn refuse_reopening(&mut self, requests: &mut Vec<(String, Request)>, cx: &App) {
        if !self.hearing_closed {
            return;
        }
        requests.retain(|(asker, request)| {
            let opens = matches!(
                request,
                Request::Window(
                    WindowRequest::Open { .. } | WindowRequest::Pane(_) | WindowRequest::Scratch(_)
                )
            );
            if opens {
                // The copy it was kept for, unless its window is open.
                if let Request::Window(WindowRequest::Pane(pane)) = request {
                    let name = pane.instance.key(asker);
                    let open = self.mod_windows.get(&name).copied();
                    if !open.is_some_and(|handle| windows::is_open(handle, cx)) {
                        self.workspace.set_mod_window(&name, None);
                    }
                }
                self.workspace.refuse(
                    asker,
                    Error::new("`app:window`: a window's `closed` message opens no window"),
                );
            }
            !opens
        });
    }
}
