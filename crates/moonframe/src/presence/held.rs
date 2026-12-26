//! Whether the user lets an agent go on in the app. A click or a key of
//! theirs where it works pauses it, and so does the pill, which also stops
//! it. Asked on an agent's own thread, which waits a while for a pause to end.

use std::{
    collections::BTreeMap,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// How long an agent's call waits for the user to let it go on. Agents give
/// a tool about a minute.
const WAITS: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Hold {
    // keep-sorted start
    Paused,
    Stopped,
    // keep-sorted end
}

static HELD: Mutex<BTreeMap<String, Hold>> = Mutex::new(BTreeMap::new());
/// Counts the pauses that ran out, which is no yes from the user.
static RAN_OUT: AtomicU64 = AtomicU64::new(0);
static CHANGED: Condvar = Condvar::new();

fn held() -> MutexGuard<'static, BTreeMap<String, Hold>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn of(who: &str) -> Option<Hold> {
    held().get(who).copied()
}

/// Those whose hold is one on `who` too: itself, or any for an agent that
/// can't show which chat is its own.
pub(super) fn holding(who: &str) -> Vec<String> {
    let held = held();
    let of = held.keys().filter(|held| who.is_empty() || *held == who);
    of.cloned().collect()
}

/// Whether the user holds `who`.
pub(crate) fn is_held(who: &str) -> bool {
    !holding(who).is_empty()
}

pub(super) fn set(who: &str, hold: Option<Hold>) {
    match hold {
        Some(hold) => held().insert(who.to_owned(), hold),
        None => held().remove(who),
    };
    CHANGED.notify_all();
}

/// The pause of `who` ran out: a call that waited for it is refused, and only
/// a new one goes on.
pub(super) fn run_out(who: &str) {
    let mut held = held();
    RAN_OUT.fetch_add(1, Ordering::SeqCst);
    held.remove(who);
    drop(held);
    CHANGED.notify_all();
}

/// What holds `who`. An agent that can't show which chat is its own may be
/// any of them, so it is held while one is.
fn hold(held: &BTreeMap<String, Hold>, who: &str) -> Option<Hold> {
    if who.is_empty() {
        let any = |hold| held.values().any(|held| *held == hold).then_some(hold);
        return any(Hold::Stopped).or_else(|| any(Hold::Paused));
    }
    held.get(who).copied()
}

/// Waits until the user lets `who` act: an error when they don't.
pub(crate) fn may_act(who: &str) -> Result<(), String> {
    may_act_within(who, WAITS)
}

/// Whether `who` may act right now, waiting for nobody: for the window's
/// thread, where no press of the user's can come between this and the act.
pub(crate) fn still_may_act(who: &str) -> Result<(), String> {
    may_act_within(who, Duration::ZERO)
}

fn may_act_within(who: &str, waits: Duration) -> Result<(), String> {
    let until = Instant::now() + waits;
    let mut now = held();
    let ran_out = RAN_OUT.load(Ordering::SeqCst);
    let paused = || {
        Err("the user paused you, as they are using the window: nothing was done. Say what you were about to do, and wait for them".to_owned())
    };
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match hold(&now, who) {
            None if RAN_OUT.load(Ordering::SeqCst) != ran_out => return paused(),
            None => return Ok(()),
            Some(Hold::Stopped) => {
                return Err("the user stopped you using the app: nothing was done. Don't try again until they press Allow on the window".to_owned());
            },
            Some(Hold::Paused) if left.is_zero() => return paused(),
            Some(Hold::Paused) => {
                now = CHANGED
                    .wait_timeout(now, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            },
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_agent_goes_on_when_let_and_a_stopped_one_does_not() {
        let long = Duration::from_secs(20);
        assert!(may_act("held-1").is_ok());
        set("held-1", Some(Hold::Paused));
        assert!(
            may_act_within("held-1", Duration::from_millis(5))
                .unwrap_err()
                .contains("paused")
        );
        assert!(may_act("held-2").is_ok(), "another agent goes on");
        let waiting = std::thread::spawn(move || may_act_within("held-1", long));
        set("held-1", None);
        assert!(waiting.join().unwrap().is_ok());
        // One that ran out lets no call through that waited for it.
        set("held-3", Some(Hold::Paused));
        let waiting = std::thread::spawn(move || may_act_within("held-3", long));
        std::thread::sleep(Duration::from_millis(200));
        run_out("held-3");
        assert!(waiting.join().unwrap().unwrap_err().contains("paused"));
        assert!(may_act("held-3").is_ok());
        set("held-1", Some(Hold::Stopped));
        assert!(
            may_act_within("held-1", long)
                .unwrap_err()
                .contains("stopped")
        );
        // One that does not show whose it is may be the one stopped.
        assert!(may_act_within("", long).unwrap_err().contains("stopped"));
        set("held-1", None);
    }
}
