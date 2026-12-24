//! The signals that ask a window to leave. The first quits as ⌘Q does, so a
//! guard is asked, state is saved and providers are stopped; a second ends
//! the process as the signal would have, for an app that hangs or holds on.

#[cfg(unix)]
pub(crate) use unix::listen;

/// Elsewhere signals keep their default behavior.
#[cfg(not(unix))]
pub(crate) fn listen(_: &mut gpui_kit::App) {}

#[cfg(unix)]
mod unix {
    use {
        futures::{StreamExt as _, channel::mpsc},
        signal_hook::{
            consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM},
            iterator::Signals,
            low_level,
        },
        std::io,
    };

    /// Ctrl-C, `kill`, the terminal closing and Ctrl-\.
    const LEAVE: [i32; 4] = [SIGHUP, SIGINT, SIGQUIT, SIGTERM];

    /// Quits the app on the first of [`LEAVE`].
    pub(crate) fn listen(cx: &mut gpui_kit::App) {
        let heeded = LEAVE.into_iter().filter(|&signal| !ignored(signal));
        let mut asked = match watch(heeded) {
            Ok(asked) => asked,
            Err(error) => {
                tracing::warn!("cannot listen for signals: {error}");
                return;
            },
        };
        cx.spawn(async move |cx| {
            while asked.next().await.is_some() {
                cx.update(crate::app::guard::quit);
            }
        })
        .detach();
    }

    /// Whether the app was started with `signal` ignored (`nohup`, or a
    /// script's background job), which stands.
    #[allow(unsafe_code, reason = "reading a signal's action; see SAFETY")]
    fn ignored(signal: i32) -> bool {
        // SAFETY: a zeroed `sigaction` is a valid value, and with no new
        // action the call only writes the current one into it.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &mut action) == 0
                && action.sa_sigaction == libc::SIG_IGN
        }
    }

    /// Tells of the first of `signals` to arrive. The next one is handled
    /// here, off the main thread, so it works on an app that hangs.
    fn watch(signals: impl IntoIterator<Item = i32>) -> io::Result<mpsc::UnboundedReceiver<i32>> {
        let mut signals = Signals::new(signals)?;
        let (tell, asked) = mpsc::unbounded();
        std::thread::Builder::new()
            .name("signals".to_owned())
            .spawn(move || {
                let mut leaving = false;
                for signal in signals.forever() {
                    let name = low_level::signal_name(signal).unwrap_or("a signal");
                    if leaving {
                        tracing::warn!("{name} again: stopping now");
                        // Returns only if it fails.
                        if let Err(error) = low_level::emulate_default_handler(signal) {
                            tracing::error!("cannot stop on {name}: {error}");
                            low_level::exit(128 + signal);
                        }
                    }
                    leaving = true;
                    tracing::info!("{name}: quitting (send it again to stop now)");
                    let _ = tell.unbounded_send(signal);
                }
            })?;
        Ok(asked)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_signal_asks_to_leave() -> io::Result<()> {
            let mut asked = watch([SIGHUP])?;
            low_level::raise(SIGHUP)?;
            assert_eq!(futures::executor::block_on(asked.next()), Some(SIGHUP));
            Ok(())
        }
    }
}
