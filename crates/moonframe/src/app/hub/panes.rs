//! Opens tabs requested via `moonframe pane new` (and relaunched app links)
//! in the front main window.

use {
    super::{Folders, front, links},
    gpui::App,
};

/// Opens the tabs `moonframe pane new` asks for, also those left before
/// the app opened, in the front main window. Runs without the user's
/// folder (checks, screenshots) take none.
pub(super) fn take(folders: &Folders, cx: &mut App) {
    let Some(user) = &folders.user else {
        return;
    };
    let inbox = crate::panes::inbox(user, folders.profile.as_deref());
    let mut again = crate::launcher::Again::new(&inbox);
    cx.spawn(async move |cx| {
        loop {
            cx.update(|cx| {
                // Left waiting while no window is open to take them.
                let Some(app) = front(cx) else {
                    return;
                };
                let requests = crate::panes::take(&inbox);
                app.update(cx, |app, cx| {
                    for request in requests {
                        if request.forward && request.links.is_empty() && crate::launcher::on() {
                            crate::launcher::toggle();
                        } else if request.forward {
                            // Another launch of this app, which runs once.
                            // One that opens a window leaves the main one be.
                            if !links::opens_window(&request.links) {
                                app.come_forward(cx);
                            }
                            links::opened(request.links);
                        } else {
                            app.open_pane(request, cx);
                        }
                    }
                });
            });
            again.wait(cx).await;
        }
    })
    .detach();
}
