//! Which native providers are starting, for work that needs one ready: each
//! starts on a thread of its own, so an agent's session may begin before the
//! provider behind one of its tools has opened.

use std::{
    collections::BTreeMap,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

static STARTING: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
static DONE: Condvar = Condvar::new();

fn lock() -> MutexGuard<'static, BTreeMap<String, usize>> {
    STARTING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One that starts, until dropped: once it has, or failed to.
pub(crate) struct Starting(String);

impl Starting {
    /// Taken before its thread is made, so before any message can reach a
    /// provider that would wait for it.
    pub(crate) fn new(name: &str) -> Self {
        *lock().entry(name.to_owned()).or_default() += 1;
        Self(name.to_owned())
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        let mut starting = lock();
        if let Some(count) = starting.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                starting.remove(&self.0);
            }
        }
        drop(starting);
        DONE.notify_all();
    }
}

/// Waits, `most` at the longest, until the native provider `name` has started
/// if it is starting: at once if it runs, failed, or the app has none. Never
/// call it on a window's thread, nor from that provider's own start.
pub fn started(name: &str, most: Duration) {
    let waited = DONE.wait_timeout_while(lock(), most, |starting| starting.contains_key(name));
    drop(waited);
}

#[cfg(test)]
mod tests {
    use {super::*, std::time::Instant};

    #[test]
    fn it_waits_only_for_one_that_starts() {
        let long = Duration::from_secs(20);
        let since = Instant::now();
        started("starting-test-none", long);
        let one = Starting::new("starting-test");
        started("starting-test", Duration::from_millis(20));
        assert!(since.elapsed() >= Duration::from_millis(20));
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            drop(one);
        });
        started("starting-test", long);
        assert!(since.elapsed() < long);
        assert!(ends.join().is_ok());
    }
}
