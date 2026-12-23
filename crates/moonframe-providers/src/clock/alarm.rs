//! Wakes the clock at midnight by the wall clock. A thread's own sleep stands
//! still while the machine sleeps, so it would be hours late the morning
//! after; the system's wall clock timers go on, and nothing polls.

use {super::Shared, std::sync::Arc};

/// One alarm for a [`Shared`], set again as midnight moves.
#[derive(Default)]
pub(super) struct Alarm {
    /// When it rings, in unix seconds.
    at: Option<i64>,
    system: system::Timer,
}

impl Alarm {
    /// Rings `shared` at `at`. Returns the longest its thread may sleep
    /// without another look at the time.
    pub(super) fn set(&mut self, shared: &Arc<Shared>, at: i64, now: f64) -> f64 {
        if self.at != Some(at) {
            self.at = self.system.set(shared, at, now).then_some(at);
        }
        if self.at.is_some() {
            f64::INFINITY
        } else {
            system::LONGEST
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use {
        super::Shared,
        dispatch2::{DispatchQoS, DispatchQueue, DispatchTime, GlobalQueueIdentifier},
        std::sync::Arc,
    };

    pub(super) const LONGEST: f64 = 3600.0;

    #[derive(Default)]
    pub(super) struct Timer;

    impl Timer {
        #[allow(clippy::unused_self)]
        pub(super) fn set(&mut self, shared: &Arc<Shared>, at: i64, now: f64) -> bool {
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let nanos = ((at as f64 - now).max(0.0) * 1e9) as i64;
            // Not kept alive by it: a clock that went away is not rung.
            let shared = Arc::downgrade(shared);
            DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
                DispatchQoS::Utility,
            ))
            .after(DispatchTime::WALLTIME_NOW.time(nanos), move || {
                if let Some(shared) = shared.upgrade() {
                    shared.ring();
                }
            })
            .is_ok()
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use {
        super::Shared,
        rustix::time::{
            Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
            timerfd_settime,
        },
        std::{os::fd::OwnedFd, sync::Arc},
    };

    pub(super) const LONGEST: f64 = 3600.0;

    /// A timer of the kernel's, and a thread that waits on it.
    #[derive(Default)]
    pub(super) struct Timer {
        file: Option<Arc<OwnedFd>>,
    }

    impl Timer {
        pub(super) fn set(&mut self, shared: &Arc<Shared>, at: i64, _now: f64) -> bool {
            if self.file.is_none() {
                self.file = watched(shared);
            }
            self.file.as_ref().is_some_and(|file| arm(file, at))
        }
    }

    impl Drop for Timer {
        /// Rings at once, so that the thread sees its clock is gone.
        fn drop(&mut self) {
            if let Some(file) = &self.file {
                arm(file, 1);
            }
        }
    }

    fn arm(file: &OwnedFd, at: i64) -> bool {
        let when = Itimerspec {
            it_interval: Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            },
            it_value: Timespec {
                tv_sec: at,
                tv_nsec: 0,
            },
        };
        timerfd_settime(file, TimerfdTimerFlags::ABSTIME, &when).is_ok()
    }

    fn watched(shared: &Arc<Shared>) -> Option<Arc<OwnedFd>> {
        let file = Arc::new(timerfd_create(TimerfdClockId::Realtime, TimerfdFlags::CLOEXEC).ok()?);
        let (timer, shared) = (Arc::clone(&file), Arc::downgrade(shared));
        std::thread::Builder::new()
            .name("clock-alarm".to_owned())
            .spawn(move || {
                // Each read waits for the timer, and says how often it rang.
                let mut rang = [0_u8; 8];
                while rustix::io::retry_on_intr(|| rustix::io::read(&timer, &mut rang)).is_ok() {
                    match shared.upgrade() {
                        Some(shared) if shared.ring() => {},
                        _ => return,
                    }
                }
            })
            .ok()?;
        Some(file)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod system {
    use {super::Shared, std::sync::Arc};

    /// No alarm here: the date is looked at each hour, for a machine that
    /// slept over midnight.
    pub(super) const LONGEST: f64 = 3600.0;

    #[derive(Default)]
    pub(super) struct Timer;

    impl Timer {
        #[allow(clippy::unused_self)]
        pub(super) fn set(&mut self, _shared: &Arc<Shared>, _at: i64, _now: f64) -> bool {
            false
        }
    }
}
