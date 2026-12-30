//! Wayland selection changes arrive asynchronously in GPUI. Use a separate
//! connection on a worker so neither copying nor expiry reads on the UI thread.
use {
    crate::signing_dialog::CopyRequest,
    arboard::{Clipboard, SetExtLinux as _},
    futures::channel::mpsc::UnboundedSender,
    std::{
        sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
        thread,
        time::{Duration, Instant},
    },
};

/// Plain copies the worker cannot write are handed to `unwritten`.
pub(super) fn start(
    lifetime: Duration,
    unwritten: UnboundedSender<String>,
) -> std::io::Result<Sender<CopyRequest>> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("private-clipboard".into())
        .spawn(move || run(rx, lifetime, unwritten))?;
    Ok(tx)
}

fn run(rx: Receiver<CopyRequest>, lifetime: Duration, unwritten: UnboundedSender<String>) {
    // Keep the owner alive for X11. Wayland's data-control backend confirms
    // the selection request with a round trip before returning from set().
    let mut board = None;
    let mut expiry: Option<(Instant, String)> = None;
    loop {
        let request = match &expiry {
            None => rx.recv().ok(),
            Some((until, _)) => {
                match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(request) => Some(request),
                    Err(RecvTimeoutError::Timeout) => {
                        if let (Some(board), Some((_, text))) = (&mut board, expiry.take()) {
                            clear_if_current(board, &text);
                        }
                        continue;
                    },
                    Err(RecvTimeoutError::Disconnected) => None,
                }
            },
        };
        let Some(CopyRequest { text, link }) = request else {
            break;
        };
        if board.is_none() {
            board = Clipboard::new().ok();
        }
        let copied = board
            .as_mut()
            .is_some_and(|b| b.set().exclude_from_history().text(text.as_str()).is_ok());
        if copied {
            expiry = Some((Instant::now() + lifetime, text));
        } else if link.is_none() {
            let _ = unwritten.unbounded_send(text);
        }
        if let Some(finish) = link {
            finish(copied);
        }
    }
}

fn clear_if_current(board: &mut Clipboard, text: &str) {
    if board.get_text().is_ok_and(|current| current == text) {
        let _ = board.clear();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::signing_dialog::{CopyRequest, linux::start},
        std::{
            process::Command,
            sync::mpsc,
            time::{Duration, Instant},
        },
    };

    /// Run only inside a disposable compositor. wl-copy owns the initial
    /// selection, and wl-paste is independent of the application's connection.
    #[test]
    #[ignore = "requires a disposable Wayland session and wl-clipboard"]
    fn wayland_replaces_an_external_offer_and_expires_only_our_copy() {
        assert_eq!(
            std::env::var("MOONFRAME_TEST_CLIPBOARD").as_deref(),
            Ok("isolated")
        );
        let put = |text: &str| {
            assert!(
                Command::new("wl-copy")
                    .arg(text)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        let read = || {
            Command::new("wl-paste")
                .arg("--no-newline")
                .output()
                .unwrap()
                .stdout
        };
        let lifetime = Duration::from_millis(500);
        let (unwritten, _fallback) = futures::channel::mpsc::unbounded();
        let worker = start(lifetime, unwritten).unwrap();
        let copy = || {
            let (tx, rx) = mpsc::channel();
            worker
                .send(CopyRequest {
                    text: "invitation".into(),
                    link: Some(Box::new(move |copied| tx.send(copied).unwrap())),
                })
                .unwrap();
            assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap());
            assert_eq!(read(), b"invitation");
        };
        put("earlier");
        assert_eq!(read(), b"earlier");
        copy();
        let deadline = Instant::now() + Duration::from_secs(5);
        while read() == b"invitation" {
            assert!(Instant::now() < deadline, "invitation did not expire");
        }
        assert!(read().is_empty());
        copy();
        put("replacement");
        drop(worker);
        // Exercise the same conditional cleanup without relying on timing.
        let mut board = arboard::Clipboard::new().unwrap();
        crate::signing_dialog::linux::clear_if_current(&mut board, "invitation");
        assert_eq!(read(), b"replacement");
    }
}
