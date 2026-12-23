//! CoreLocation. Its manager lives on the main thread, whose run loop
//! delivers the question to the user and the positions; the thread that
//! asks has the main queue look at it until there is an answer.
#![allow(unsafe_code)] // CoreLocation is only reachable through Objective-C messages.

use {
    crate::Fix,
    dispatch2::DispatchQueue,
    objc2::rc::Retained,
    objc2_core_location::{
        CLAuthorizationStatus, CLLocationManager, kCLLocationAccuracyHundredMeters,
    },
    objc2_foundation::NSBundle,
    std::{
        cell::RefCell,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

/// Between two looks at the manager, only while a question is open.
const LOOK: Duration = Duration::from_millis(300);
/// How long the user may take to answer macOS's question.
const DECIDE: Duration = Duration::from_secs(90);
/// How long a position may take once allowed.
const FIND: Duration = Duration::from_secs(20);
/// Good enough to stop at once: which part of town.
const NEAR_METERS: f64 = 200.0;
/// A rougher one is taken after this long.
const SETTLE: Duration = Duration::from_secs(5);
/// A position older than this may be where the Mac was before.
const FRESH_SECONDS: f64 = 300.0;

thread_local! {
    static MANAGER: RefCell<Option<Retained<CLLocationManager>>> = const { RefCell::new(None) };
}

enum Seen {
    Undecided,
    Refused,
    Allowed(Option<Fix>),
}

/// Whether this process runs from a `.app`, the only kind CoreLocation
/// serves: it throws in any other.
pub(crate) fn bundled() -> bool {
    NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app")
}

/// One position, asking the user first when they never answered. Waits, so
/// never call it on the main thread.
pub(crate) fn find() -> Result<Fix, String> {
    let found = wait();
    DispatchQueue::main().exec_async(|| {
        MANAGER.with_borrow_mut(|manager| {
            if let Some(manager) = manager.take() {
                // SAFETY: on the main thread, which made it.
                unsafe { manager.stopUpdatingLocation() };
            }
        });
    });
    found
}

fn wait() -> Result<Fix, String> {
    let started = Instant::now();
    let mut allowed: Option<Instant> = None;
    loop {
        let (seen, answer) = mpsc::channel();
        DispatchQueue::main().exec_async(move || {
            let _ = seen.send(look());
        });
        let seen = answer
            .recv_timeout(FIND)
            .map_err(|_| "the app is busy".to_owned())?;
        match seen {
            Seen::Refused => {
                return Err("the user does not share their location with this app (System Settings, Privacy & Security, Location Services); ask them where they are".to_owned());
            },
            Seen::Undecided if started.elapsed() > DECIDE => {
                return Err("the user has not answered macOS's question about sharing their location; ask them where they are".to_owned());
            },
            Seen::Undecided => {},
            Seen::Allowed(fix) => {
                let since = allowed.get_or_insert_with(Instant::now).elapsed();
                match fix {
                    Some(fix) if fix.meters <= NEAR_METERS || since > SETTLE => return Ok(fix),
                    _ if since > FIND => {
                        return Err(
                            "macOS found no position; ask the user where they are".to_owned()
                        );
                    },
                    _ => {},
                }
            },
        }
        std::thread::sleep(LOOK);
    }
}

/// One look at the manager, on the main thread, made on the first.
fn look() -> Seen {
    MANAGER.with_borrow_mut(|slot| {
        // SAFETY (both blocks): the manager is made, configured and read on
        // the main thread only; the constant is CoreLocation's own static.
        let manager = slot.get_or_insert_with(|| unsafe {
            let manager = CLLocationManager::new();
            manager.setDesiredAccuracy(kCLLocationAccuracyHundredMeters);
            manager.requestWhenInUseAuthorization();
            manager.startUpdatingLocation();
            manager
        });
        unsafe {
            match manager.authorizationStatus() {
                CLAuthorizationStatus::NotDetermined => Seen::Undecided,
                CLAuthorizationStatus::Denied | CLAuthorizationStatus::Restricted => Seen::Refused,
                _ => Seen::Allowed(manager.location().and_then(|location| {
                    let meters = location.horizontalAccuracy();
                    let age = -location.timestamp().timeIntervalSinceNow();
                    let at = location.coordinate();
                    (meters >= 0.0 && age < FRESH_SECONDS).then_some(Fix {
                        lat: at.latitude,
                        lon: at.longitude,
                        meters,
                    })
                })),
            }
        }
    })
}
