//! A page going away, with its window, its tab or the app, first keeps what
//! it still gathers: an editor waits a moment before it keeps a change. It
//! is told (`moonframe.leaving` in `host.js`) and let go once it answered.

use {
    super::store::{self, Store},
    crate::browser::native::Native,
    futures::future::{LocalBoxFuture, join_all, select},
    gpui_kit::{App, BackgroundExecutor},
    std::{cell::RefCell, future::Future, rc::Rc, sync::Arc, time::Duration},
};

/// The longest a page takes to answer; one that hangs is let go.
const ANSWER: Duration = Duration::from_millis(500);
/// The longest quitting waits for the disk.
const SAVE: Duration = Duration::from_secs(3);

pub(super) type Open = (Rc<Native>, Arc<Store>);

thread_local! {
    /// Pages no view shows any more, until they answer.
    static LEAVING: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
}

/// Tells the page to keep what it has; done once that reached its store.
pub(super) fn ask(
    (page, store): &Open,
    executor: &BackgroundExecutor,
) -> impl Future<Output = ()> + use<> {
    let answered = store.settled();
    page.call_on("moonframe", "__leave", &serde_json::Value::Null);
    let late = executor.timer(ANSWER);
    async move {
        select(answered, late).await;
    }
}

/// Takes the page out of its window; done once it has answered and is gone.
pub(super) fn part(open: Open, cx: &App) -> impl Future<Output = ()> + use<> {
    open.0.detach();
    let answered = ask(&open, cx.background_executor());
    let page = Rc::downgrade(&open.0);
    LEAVING.with_borrow_mut(|leaving| leaving.push(open));
    async move {
        answered.await;
        let gone = LEAVING.with_borrow_mut(|leaving| {
            let at = (leaving.iter()).position(|(other, _)| Rc::as_ptr(other) == page.as_ptr())?;
            Some(leaving.remove(at))
        });
        drop(gone);
    }
}

/// Lets go of a page whose view is gone, once it answers. Its file is free
/// at once: a page that opens it next waits for this one's save.
pub(super) fn leave(open: Open, cx: &App) {
    open.1.leave();
    let parted = part(open, cx);
    cx.spawn(async move |_| parted.await).detach();
}

/// Done once `open` and the pages leaving have kept what they had, and it is
/// saved; `None` when there are none.
pub(super) fn all_settled(open: &[Open], cx: &App) -> Option<LocalBoxFuture<'static, ()>> {
    let executor = cx.background_executor().clone();
    let mut asked: Vec<_> = open.iter().map(|open| ask(open, &executor)).collect();
    LEAVING.with_borrow(|leaving| {
        asked.extend(leaving.iter().map(|open| ask(open, &executor)));
    });
    (!asked.is_empty()).then(|| -> LocalBoxFuture<'static, ()> {
        Box::pin(async move {
            join_all(asked).await;
            end();
            select(store::flush(), executor.timer(SAVE)).await;
        })
    })
}

/// Lets go of the pages leaving, answered or not.
pub(super) fn end() {
    let gone = LEAVING.with_borrow_mut(std::mem::take);
    drop(gone);
}
