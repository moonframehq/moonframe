//! Tighter limits on reading one view, for a reader of untrusted ones (a
//! `ui.luau` component): fewer elements, and a cap on the bytes of text
//! copied out of Luau. A view can name one long string many times, so the
//! bytes are counted as each copy is made, before it is made, not after.
//! Without [`within`], reading is limited only as usual.

use {super::Cx, crate::Error, std::cell::Cell};

#[derive(Clone, Copy)]
struct Limit {
    nodes: usize,
    /// Bytes still allowed.
    bytes: usize,
    /// Set once a read went over either limit.
    over: bool,
}

thread_local! {
    static LIMIT: Cell<Option<Limit>> = const { Cell::new(None) };
}

/// Runs `read` with at most `nodes` elements and `bytes` of text copied on
/// this thread; an error when it went over either, whatever it returned.
pub(crate) fn within<T>(
    nodes: usize,
    bytes: usize,
    read: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            LIMIT.set(None);
        }
    }
    let _reset = Reset;
    LIMIT.set(Some(Limit {
        nodes,
        bytes,
        over: false,
    }));
    let read = read();
    if LIMIT.get().is_some_and(|limit| limit.over) {
        return Err(Error::new(format!(
            "draws more than {nodes} elements or {bytes} bytes of text"
        )));
    }
    read
}

/// The most elements this view may have, `usual` unless [`within`] says
/// fewer; going past it fails the view.
pub(crate) fn nodes(usual: usize) -> usize {
    LIMIT.get().map_or(usual, |limit| limit.nodes.min(usual))
}

/// Notes that a view went past [`nodes`].
pub(crate) fn exceeded() {
    if let Some(mut limit) = LIMIT.get() {
        limit.over = true;
        LIMIT.set(Some(limit));
    }
}

/// Counts `bytes` of text about to be copied; an error, once over, for
/// every copy after.
pub(crate) fn spend(bytes: usize, cx: &Cx) -> Result<(), Error> {
    if take(bytes) {
        Ok(())
    } else {
        Err(cx.fail("more text than a ui.luau component may draw"))
    }
}

/// [`spend`] where no [`Cx`] is at hand: false when over.
pub(crate) fn take(bytes: usize) -> bool {
    let Some(mut limit) = LIMIT.get() else {
        return true;
    };
    match limit.bytes.checked_sub(bytes) {
        Some(left) if !limit.over => limit.bytes = left,
        _ => limit.over = true,
    }
    LIMIT.set(Some(limit));
    !limit.over
}
