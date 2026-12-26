//! Which agent of a chat made a tool call: the chat's own, or a sub-agent it
//! started. They share the chat's servers, so nothing a server is asked with
//! says who asks; the call's id does, once the chat has heard of that call.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long a call may be here before the chat hears that it was made.
const LATE: Duration = Duration::from_millis(500);
/// Between looks for one that is late.
const PAUSE: Duration = Duration::from_millis(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    // keep-sorted start block=yes
    /// The agent the user talks to.
    Chat,
    /// A sub-agent, by the call that started it.
    Helper(String),
    // keep-sorted end
}

type Callers = Arc<dyn Fn(&str, &str) -> Option<Caller> + Send + Sync>;
static CALLERS: Mutex<Option<Callers>> = Mutex::new(None);

/// Sets what knows who made a call, by the window of its chat and its id:
/// the provider that has the chats, each time it starts.
pub fn offer_callers(callers: impl Fn(&str, &str) -> Option<Caller> + Send + Sync + 'static) {
    if let Ok(mut offered) = CALLERS.lock() {
        *offered = Some(Arc::new(callers));
    }
}

/// Who made `call` in the chat that writes `window`, or none when the chat
/// does not know the call. It waits a little for a chat that is behind, so it
/// is for a thread that may.
pub fn caller(window: &str, call: &str) -> Option<Caller> {
    let callers = CALLERS.lock().ok().and_then(|slot| slot.clone())?;
    let until = Instant::now() + LATE;
    loop {
        let found = callers(window, call);
        if found.is_some() || Instant::now() >= until {
            return found;
        }
        std::thread::sleep(PAUSE);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::sync::atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn a_chat_that_is_behind_is_waited_for_but_not_for_long() {
        let looks = AtomicUsize::new(0);
        offer_callers(move |window, call| {
            let late = looks.fetch_add(1, Ordering::SeqCst) < 3;
            (window == "window-1" && call == "late" && !late)
                .then(|| Caller::Helper("task".to_owned()))
        });
        let helper = Caller::Helper("task".to_owned());
        assert_eq!(caller("window-1", "late"), Some(helper));
        let asked = Instant::now();
        assert_eq!(caller("window-1", "never"), None);
        assert!(asked.elapsed() >= LATE);
    }
}
