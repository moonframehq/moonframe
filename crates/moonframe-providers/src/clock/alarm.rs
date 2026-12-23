//! Wakes the clock at midnight by the wall clock, and as the time zone
//! changes. A thread's own sleep stands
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
pub(super) mod system {
    use {
        super::Shared,
        block2::{Block, RcBlock},
        dispatch2::{
            DispatchQoS, DispatchQueue, DispatchRetained, DispatchTime, GlobalQueueIdentifier,
        },
        std::{
            ffi::{CStr, c_char, c_int},
            sync::Arc,
        },
    };

    pub(super) const LONGEST: f64 = 3600.0;
    /// What macOS posts as the user's time zone changes.
    const ZONE: &CStr = c"com.apple.system.timezone";

    #[derive(Default)]
    pub(super) struct Timer {
        zone: Option<Notice>,
    }

    impl Timer {
        pub(super) fn set(&mut self, shared: &Arc<Shared>, at: i64, now: f64) -> bool {
            if self.zone.is_none() {
                self.zone = Notice::watch(shared, ZONE);
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let nanos = ((at as f64 - now).max(0.0) * 1e9) as i64;
            // Not kept alive by it: a clock that went away is not rung.
            let shared = Arc::downgrade(shared);
            let set = queue().after(DispatchTime::WALLTIME_NOW.time(nanos), move || {
                if let Some(shared) = shared.upgrade() {
                    shared.ring();
                }
            });
            set.is_ok() && self.zone.is_some()
        }
    }

    fn queue() -> DispatchRetained<DispatchQueue> {
        DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
            DispatchQoS::Utility,
        ))
    }

    // notify.h, in libSystem.
    #[allow(unsafe_code, reason = "notify.h has no safe binding")]
    unsafe extern "C" {
        fn notify_register_dispatch(
            name: *const c_char,
            token: *mut c_int,
            queue: &DispatchQueue,
            handler: &Block<dyn Fn(c_int)>,
        ) -> u32;
        fn notify_cancel(token: c_int) -> u32;
    }

    /// Rings a clock at each system notice of a name, while it is held.
    pub(in crate::clock) struct Notice(c_int);

    impl Notice {
        #[allow(unsafe_code, reason = "notify.h has no safe binding; see SAFETY")]
        pub(in crate::clock) fn watch(shared: &Arc<Shared>, name: &CStr) -> Option<Self> {
            let shared = Arc::downgrade(shared);
            let handler = RcBlock::new(move |_: c_int| {
                if let Some(shared) = shared.upgrade() {
                    shared.ring();
                }
            });
            let mut token = 0;
            // SAFETY: the name ends in NUL and the token is written before
            // this returns. The call keeps the queue and a copy of the block,
            // which holds a `Weak` of what may be used from any thread.
            let status =
                unsafe { notify_register_dispatch(name.as_ptr(), &mut token, &queue(), &handler) };
            (status == 0).then_some(Self(token))
        }
    }

    impl Drop for Notice {
        #[allow(unsafe_code, reason = "notify.h has no safe binding; see SAFETY")]
        fn drop(&mut self) {
            // SAFETY: the token is this one's own, cancelled once.
            unsafe { notify_cancel(self.0) };
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) mod system {
    use {
        super::Shared,
        rustix::{
            event::{PollFd, PollFlags, poll},
            fs::inotify,
            io::{read, retry_on_intr},
            time::{
                Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec,
                timerfd_create, timerfd_settime,
            },
        },
        std::{
            mem::MaybeUninit,
            os::fd::OwnedFd,
            path::Path,
            sync::{Arc, Weak},
        },
    };

    pub(super) const LONGEST: f64 = 3600.0;

    /// A timer of the kernel's, and a thread that waits on it and on the
    /// time zone, the file `localtime` of `/etc`.
    #[derive(Default)]
    pub(super) struct Timer {
        file: Option<Watch>,
    }

    impl Timer {
        pub(super) fn set(&mut self, shared: &Arc<Shared>, at: i64, _now: f64) -> bool {
            if self.file.is_none() {
                self.file = Watch::new(shared, Path::new("/etc"));
            }
            self.file.as_ref().is_some_and(|file| file.arm(at))
        }
    }

    pub(in crate::clock) struct Watch(Arc<OwnedFd>);

    impl Watch {
        pub(in crate::clock) fn new(shared: &Arc<Shared>, folder: &Path) -> Option<Self> {
            let timer =
                Arc::new(timerfd_create(TimerfdClockId::Realtime, TimerfdFlags::CLOEXEC).ok()?);
            let zone =
                inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK)
                    .ok()?;
            // A new zone is a new link, made there or moved over the old.
            let made = inotify::WatchFlags::CREATE | inotify::WatchFlags::MOVED_TO;
            inotify::add_watch(&zone, folder, made).ok()?;
            let (held, shared) = (Arc::clone(&timer), Arc::downgrade(shared));
            std::thread::Builder::new()
                .name("clock-alarm".to_owned())
                .spawn(move || wait(&held, &zone, &shared))
                .ok()?;
            Some(Self(timer))
        }

        fn arm(&self, at: i64) -> bool {
            let time = |tv_sec| Timespec { tv_sec, tv_nsec: 0 };
            let when = Itimerspec {
                it_interval: time(0),
                it_value: time(at),
            };
            timerfd_settime(&*self.0, TimerfdTimerFlags::ABSTIME, &when).is_ok()
        }
    }

    impl Drop for Watch {
        /// Rings at once, so that the thread sees its clock is gone.
        fn drop(&mut self) {
            self.arm(1);
        }
    }

    fn wait(timer: &OwnedFd, zone: &OwnedFd, shared: &Weak<Shared>) {
        let mut events = [MaybeUninit::uninit(); 1024];
        loop {
            let mut files = [
                PollFd::new(timer, PollFlags::IN),
                PollFd::new(zone, PollFlags::IN),
            ];
            if retry_on_intr(|| poll(&mut files, None)).is_err() {
                return;
            }
            let [rang, moved] = files.map(|file| file.revents().contains(PollFlags::IN));
            if !rang && !moved {
                return; // Neither can be waited on any more.
            }
            let mut look = rang;
            if rang && read(timer, &mut [0_u8; 8]).is_err() {
                return;
            }
            if moved {
                let mut events = inotify::Reader::new(zone, &mut events);
                while let Ok(event) = events.next() {
                    look |= event.file_name() == Some(c"localtime");
                }
            }
            if look && !shared.upgrade().is_some_and(|shared| shared.ring()) {
                return;
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod system {
    use {super::Shared, std::sync::Arc};

    /// No alarm here: the date is looked at each hour, for a machine that
    /// slept over midnight or changed time zones.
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
