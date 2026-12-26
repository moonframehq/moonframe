//! Which agent of a chat made a tool call: the chat's own, or a sub-agent it
//! started. They share the chat's servers, so nothing a server is asked with
//! says who asks; the call's id does, once the chat has heard of that call.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// Give the transcript two chances to catch up without polling a missing
/// call for the lifetime of the request.
const RETRIES_MS: &[u64] = &[10, 40];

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
    let mut found = callers(window, call);
    for &delay in RETRIES_MS {
        if found.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(delay));
        found = callers(window, call);
    }
    found
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::mcp::caller::{Caller, RETRIES_MS, caller, offer_callers},
        std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    #[test]
    fn a_chat_that_is_behind_is_waited_for_but_not_for_long() {
        let count = Arc::new(AtomicUsize::new(0));
        let looks = Arc::clone(&count);
        offer_callers(move |window, call| {
            let late = looks.fetch_add(1, Ordering::SeqCst) < RETRIES_MS.len();
            (window == "window-1" && call == "late" && !late)
                .then(|| Caller::Helper("task".to_owned()))
        });
        let helper = Caller::Helper("task".to_owned());
        assert_eq!(caller("window-1", "late"), Some(helper));
        count.store(0, Ordering::SeqCst);
        assert_eq!(caller("window-1", "never"), None);
        assert_eq!(count.load(Ordering::SeqCst), 1 + RETRIES_MS.len());
    }
}
