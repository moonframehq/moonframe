//! One worker per machine shown: a thread that takes screenshots with
//! `sheprd machine screenshot` while some `ui.machine` shows it, decodes
//! each off the main thread to the largest size it is drawn at, and keeps
//! only the newest as the frame. It
//! wakes the main thread only for a frame that differs from the last, or a
//! change of state. It ends once no element has shown the machine for
//! [`GRACE`], or once none has painted it for about as long, which it
//! checks itself: an element taken away with no frame after it never says
//! it went. Ending, it lets go of its frame and of the machine's entry, and
//! nothing runs until an element shows it again.

use {
    super::{
        Event,
        command::{self, Target},
        decode::decode,
        geometry::{Drawn, largest},
    },
    futures::channel::mpsc::UnboundedSender,
    gpui_kit::RenderImage,
    moonframe_core::Machine,
    std::{
        collections::HashMap,
        hash::{Hash as _, Hasher as _},
        io::Read as _,
        path::Path,
        sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError},
        thread,
        time::{Duration, Instant},
    },
};

/// How long a machine stays captured after the last element showing it
/// went: a tab switched away and back keeps its stream.
const GRACE: Duration = Duration::from_secs(1);
/// How long a shown machine goes unpainted before its worker asks its
/// views to paint it, and then how long it waits for one to before it
/// ends. A guest whose screen does not change draws no frame, so the ask
/// tells a screen still on show from one taken away with no frame after.
const QUIET: Duration = Duration::from_millis(500);
/// The waits after a failed screenshot: the first, then each after.
const FIRST_RETRY: Duration = Duration::from_secs(2);
const LATER_RETRY: Duration = Duration::from_secs(5);
/// The largest screenshot read; a guest screen is far smaller.
const MOST_BYTES: u64 = 64 << 20;
/// The most machines captured at once: one worker, and one `sheprd`
/// process at a time, each. A view drawing more shows the rest as
/// unavailable until one stops; a machine that fails to show gives up its
/// place to one asked for after it, so names that never answer can't keep
/// every other screen out.
const MOST_SHOWN: usize = 8;
/// How long a machine that gave up its place waits before it may take one
/// again, so failing machines don't keep pushing each other out.
const REST: Duration = Duration::from_secs(30);

/// How the elements in sight show a machine.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    /// The most frames a second any asks for.
    pub(crate) fps: f32,
    /// The boxes they draw it in: a frame is decoded for the largest.
    pub(crate) boxes: Vec<Drawn>,
}

/// How the stream of a machine is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    // keep-sorted start
    Connecting,
    Live,
    Unavailable(String),
    // keep-sorted end
}

/// What the main thread draws of a machine.
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub(crate) frame: Option<Arc<RenderImage>>,
    /// The guest's screen, in pixels; zero before the first frame.
    pub(crate) size: (u32, u32),
    pub(crate) status: Status,
}

impl Snapshot {
    fn connecting() -> Self {
        Self {
            frame: None,
            size: (0, 0),
            status: Status::Connecting,
        }
    }
}

struct Inner {
    frame: Option<Arc<RenderImage>>,
    size: (u32, u32),
    /// What the frame was shrunk to, for the boxes showing it then.
    fitted: (u32, u32),
    hash: Option<u64>,
    status: Status,
    /// How the elements showing it do; `None` when none does.
    shown: Option<Shown>,
    /// When the last element showing it went.
    hidden_since: Option<Instant>,
    /// When an element showing it last painted.
    painted: Instant,
    /// When the worker, finding it unpainted for [`QUIET`], asked its
    /// views to paint it; cleared as one does.
    asked: Option<Instant>,
    running: bool,
    /// Failing, it gave its place to another machine: its worker ends.
    evicted: bool,
}

/// What a worker does next.
#[derive(Debug, PartialEq)]
enum Next {
    // keep-sorted start
    /// Ask the views showing it to paint it.
    Ask,
    /// Take a screenshot, at most this many a second.
    Capture(f32),
    Stop,
    /// Nothing until then, or until told.
    Wait(Duration),
    // keep-sorted end
}

impl Inner {
    fn new(now: Instant) -> Self {
        Self {
            frame: None,
            size: (0, 0),
            fitted: (0, 0),
            hash: None,
            status: Status::Connecting,
            shown: None,
            hidden_since: None,
            painted: now,
            asked: None,
            running: false,
            evicted: false,
        }
    }

    /// What a worker whose next screenshot is `due` does at `now`.
    fn next(&self, now: Instant, due: Instant) -> Next {
        if self.evicted {
            return Next::Stop;
        }
        let Some(shown) = &self.shown else {
            let left = self.hidden_since.map_or(Duration::ZERO, |since| {
                GRACE.saturating_sub(now.saturating_duration_since(since))
            });
            return if left.is_zero() {
                Next::Stop
            } else {
                Next::Wait(left)
            };
        };
        let changes = if now.saturating_duration_since(self.painted) < QUIET {
            self.painted + QUIET
        } else {
            match self.asked {
                None => return Next::Ask,
                Some(asked) if now.saturating_duration_since(asked) >= QUIET => {
                    return Next::Stop;
                },
                Some(asked) => asked + QUIET,
            }
        };
        if now >= due {
            Next::Capture(shown.fps)
        } else {
            Next::Wait(due.min(changes).saturating_duration_since(now))
        }
    }

    /// Whether a box showing its frame needs more pixels than it has: the
    /// guest's screen may not change for long, so growing asks for one.
    fn too_small(&self) -> bool {
        let (Status::Live, Some(shown)) = (&self.status, &self.shown) else {
            return false;
        };
        let wanted = largest(&shown.boxes, self.size);
        wanted.0 > self.fitted.0 || wanted.1 > self.fitted.1
    }

    /// Lets go of what it showed: its worker ended.
    fn stopped(&mut self) {
        self.running = false;
        self.evicted = false;
        self.frame = None;
        self.size = (0, 0);
        self.fitted = (0, 0);
        self.hash = None;
        self.status = Status::Connecting;
    }
}

/// A machine's stream, shared by its worker and the main thread.
struct Shared {
    target: Target,
    inner: Mutex<Inner>,
    /// Wakes a waiting worker: an element shows it again.
    shown: Condvar,
}

/// The machines some element shows, or whose worker has yet to end. Taken
/// before a machine's own lock, never after.
static MACHINES: LazyLock<Mutex<HashMap<Target, Arc<Shared>>>> = LazyLock::new(Mutex::default);
/// The machines that gave up their place, and until when they wait. Taken
/// only with [`MACHINES`] held.
static RESTING: LazyLock<Mutex<HashMap<Target, Instant>>> = LazyLock::new(Mutex::default);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `target` is `shown` so, painted just now, or no longer (`None`). Starts its worker if
/// none runs. What to draw of it.
pub(crate) fn show(
    target: &Target,
    shown: Option<Shown>,
    events: &UnboundedSender<Event>,
) -> Snapshot {
    let mut machines = lock(&MACHINES);
    let idle = machines
        .get(target)
        .is_none_or(|shared| !lock(&shared.inner).running);
    if shown.is_some() && idle {
        let mut resting = lock(&RESTING);
        if let Err(reason) = make_room(&machines, &mut resting, target, Instant::now(), events) {
            return Snapshot {
                frame: None,
                size: (0, 0),
                status: Status::Unavailable(reason),
            };
        }
    }
    let shared = match (machines.get(target), &shown) {
        (Some(shared), _) => shared.clone(),
        (None, None) => return Snapshot::connecting(),
        (None, Some(_)) => {
            let shared = Arc::new(Shared {
                target: target.clone(),
                inner: Mutex::new(Inner::new(Instant::now())),
                shown: Condvar::new(),
            });
            machines.insert(target.clone(), shared.clone());
            shared
        },
    };
    shared.show(shown, events);
    drop(machines);
    shared.snapshot()
}

/// Whether a worker may start for `target` at `now`, or why not: fewer
/// than [`MOST_SHOWN`] run, counting those yet to exit. When all run, one
/// failing gives up its place: it ends, and the screens refused one ask
/// again as it does (see `Event::Stopped`), while it rests for [`REST`]; its
/// own screens ask again once that is over.
fn make_room(
    machines: &HashMap<Target, Arc<Shared>>,
    resting: &mut HashMap<Target, Instant>,
    target: &Target,
    now: Instant,
    events: &UnboundedSender<Event>,
) -> Result<(), String> {
    resting.retain(|_, until| *until > now);
    let full = format!("{MOST_SHOWN} machines are already shown; close one to see this one");
    if resting.contains_key(target) {
        return Err(format!("{full}, as this one isn't answering"));
    }
    let mut failing = None;
    let mut busy = 0;
    let mut leaving = false;
    for (shown, shared) in machines {
        let inner = lock(&shared.inner);
        if !inner.running {
            continue;
        }
        busy += 1;
        leaving |= inner.evicted;
        if shown != target && !inner.evicted && matches!(inner.status, Status::Unavailable(_)) {
            failing = Some((shown, shared));
        }
    }
    if busy < MOST_SHOWN {
        return Ok(());
    }
    // One place at a time: a worker already leaving makes room soon.
    let (false, Some((shown, failing))) = (leaving, failing) else {
        return Err(full);
    };
    resting.insert(shown.clone(), now + REST);
    let (rested, events) = (shown.clone(), events.clone());
    // One wake per machine pushed out, never a poll.
    let _ = thread::Builder::new()
        .name("machine-rest".to_owned())
        .spawn(move || {
            thread::sleep(REST);
            let _ = events.unbounded_send(Event::Stopped(rested));
        });
    let mut inner = lock(&failing.inner);
    inner.evicted = true;
    inner.status = Status::Unavailable(format!("{full}, as this one isn't answering"));
    drop(inner);
    failing.shown.notify_all();
    Err(full)
}

/// Whether a worker captures `target` now.
pub(crate) fn running(target: &Target) -> bool {
    lock(&MACHINES)
        .get(target)
        .is_some_and(|shared| lock(&shared.inner).running)
}

impl Shared {
    fn snapshot(&self) -> Snapshot {
        let inner = lock(&self.inner);
        Snapshot {
            frame: inner.frame.clone(),
            size: inner.size,
            status: inner.status.clone(),
        }
    }

    /// See [`show`]; called with [`MACHINES`] held.
    fn show(self: &Arc<Self>, shown: Option<Shown>, events: &UnboundedSender<Event>) {
        let mut inner = lock(&self.inner);
        let was = std::mem::replace(&mut inner.shown, shown);
        if inner.shown.is_none() {
            if was.is_some() {
                inner.hidden_since = Some(Instant::now());
            }
            return;
        }
        inner.hidden_since = None;
        inner.painted = Instant::now();
        inner.asked = None;
        if !inner.running {
            inner.running = true;
            if !matches!(inner.status, Status::Live) {
                inner.status = Status::Connecting;
            }
            let (this, events) = (self.clone(), events.clone());
            let started = thread::Builder::new()
                .name(format!("machine-{}", self.target.name))
                .spawn(move || this.run(&events));
            if let Err(error) = started {
                inner.running = false;
                inner.status = Status::Unavailable(format!("cannot start: {error}"));
            }
        }
        self.shown.notify_all();
    }

    /// Takes screenshots until it is no longer shown (see [`Inner::next`]).
    fn run(&self, events: &UnboundedSender<Event>) {
        let folder = scratch();
        let mut failures = 0u32;
        let mut due = Instant::now();
        // While a box it is drawn in grows, no sooner than the top rate.
        let mut soonest = due;
        while let Some(fps) = self.wait_shown(due, soonest, events) {
            let started = Instant::now();
            soonest = started + Duration::from_secs_f32(1. / Machine::MOST_FPS);
            let taken = match &folder {
                Ok(folder) => {
                    let path = folder.path().join("screen.png");
                    command::binary().and_then(|binary| {
                        command::run(&binary, &command::screenshot(&self.target, &path))?;
                        read(&path)
                    })
                },
                Err(error) => Err(format!("no folder for screenshots: {error}")),
            };
            due = match taken {
                Ok(bytes) => {
                    failures = 0;
                    if self.arrived(&bytes) {
                        let _ = events.unbounded_send(Event::Changed(self.target.clone()));
                    }
                    started + Duration::from_secs_f32(1. / fps)
                },
                Err(reason) => {
                    failures += 1;
                    if self.set_status(Status::Unavailable(reason)) {
                        let _ = events.unbounded_send(Event::Changed(self.target.clone()));
                    }
                    Instant::now()
                        + if failures == 1 {
                            FIRST_RETRY
                        } else {
                            LATER_RETRY
                        }
                },
            };
        }
        drop(folder);
        let _ = events.unbounded_send(Event::Stopped(self.target.clone()));
    }

    /// The rate it is shown at once its next screenshot is `due`; `None`
    /// once it is no longer shown, its frame let go and its entry gone.
    /// A frame too small for a box that grew is due at `soonest`.
    fn wait_shown(
        &self,
        due: Instant,
        soonest: Instant,
        events: &UnboundedSender<Event>,
    ) -> Option<f32> {
        loop {
            {
                let mut inner = lock(&self.inner);
                loop {
                    let due = if inner.too_small() {
                        due.min(soonest)
                    } else {
                        due
                    };
                    match inner.next(Instant::now(), due) {
                        Next::Capture(fps) => return Some(fps),
                        Next::Ask => {
                            inner.asked = Some(Instant::now());
                            let _ = events.unbounded_send(Event::Changed(self.target.clone()));
                        },
                        Next::Wait(left) => {
                            inner = self
                                .shown
                                .wait_timeout(inner, left)
                                .unwrap_or_else(PoisonError::into_inner)
                                .0;
                        },
                        Next::Stop => break,
                    }
                }
            }
            if self.stop(due) {
                return None;
            }
        }
    }

    /// Ends the worker unless it was shown again meanwhile: lets go of its
    /// frame, and of its entry, under the lock that [`show`] starts workers
    /// under, so a machine never has two.
    fn stop(&self, due: Instant) -> bool {
        let mut machines = lock(&MACHINES);
        let mut inner = lock(&self.inner);
        if inner.next(Instant::now(), due) != Next::Stop {
            return false;
        }
        inner.stopped();
        drop(inner);
        if machines
            .get(&self.target)
            .is_some_and(|shared| std::ptr::eq(Arc::as_ptr(shared), self))
        {
            machines.remove(&self.target);
        }
        true
    }

    /// Takes in a screenshot: whether what shows changed.
    fn arrived(&self, bytes: &[u8]) -> bool {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let hash = hasher.finish();
        let boxes = {
            let inner = lock(&self.inner);
            let boxes = inner.shown.as_ref().map(|shown| shown.boxes.clone());
            let boxes = boxes.unwrap_or_default();
            if inner.hash == Some(hash) && inner.fitted == largest(&boxes, inner.size) {
                drop(inner);
                return self.set_status(Status::Live);
            }
            boxes
        };
        match decode(bytes, |guest| largest(&boxes, guest)) {
            Ok(decoded) => {
                let mut inner = lock(&self.inner);
                inner.frame = Some(decoded.frame);
                inner.size = decoded.guest;
                inner.fitted = largest(&boxes, decoded.guest);
                inner.hash = Some(hash);
                inner.status = Status::Live;
                true
            },
            Err(reason) => self.set_status(Status::Unavailable(reason)),
        }
    }

    /// Whether the status changed.
    fn set_status(&self, status: Status) -> bool {
        let mut inner = lock(&self.inner);
        if inner.status == status {
            return false;
        }
        inner.status = status;
        true
    }
}

/// Where a worker's screenshots land: a folder of a random name only this
/// user can enter, so no one else can put a link where a screenshot is
/// written or swap the file read back. Gone as the worker ends.
fn scratch() -> std::io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("moonframe-machine-");
    // Made so, not after: the umask could leave it open to others.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    builder.tempdir()
}

/// The screenshot at `path`, read through one handle so the size checked
/// is the file read.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|error| format!("no screenshot: {error}"))?;
    let size = file
        .metadata()
        .map_err(|error| format!("no screenshot: {error}"))?
        .len();
    if size > MOST_BYTES {
        return Err("the screenshot is too large".to_owned());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or_default());
    file.take(MOST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("no screenshot: {error}"))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MOST_BYTES {
        return Err("the screenshot is too large".to_owned());
    }
    Ok(bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {super::*, moonframe_core::MachineFit};

    fn png() -> Vec<u8> {
        let mut png = Vec::new();
        let picture = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        picture
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    fn at_fps(fps: f32) -> Shown {
        Shown {
            fps,
            boxes: vec![Drawn {
                fit: MachineFit::Contain,
                size: (3., 2.),
            }],
        }
    }

    /// An instant `ago` before now.
    fn before(ago: Duration) -> Instant {
        Instant::now().checked_sub(ago).unwrap()
    }

    #[test]
    fn a_shown_machine_is_captured_when_due_and_waits_until_then() {
        let now = Instant::now();
        let mut inner = Inner::new(now);
        inner.shown = Some(at_fps(2.));
        assert_eq!(inner.next(now, now), Next::Capture(2.));
        let due = now + Duration::from_millis(100);
        assert_eq!(inner.next(now, due), Next::Wait(Duration::from_millis(100)));
        // Waking for the paint check comes before a later screenshot.
        let far = now + Duration::from_secs(5);
        assert_eq!(inner.next(now, far), Next::Wait(QUIET));
    }

    #[test]
    fn an_unpainted_machine_asks_once_then_stops_without_another_frame() {
        let now = Instant::now();
        let mut inner = Inner::new(now);
        inner.shown = Some(at_fps(1.));
        let later = now + QUIET;
        assert_eq!(inner.next(later, later), Next::Ask);
        inner.asked = Some(later);
        assert_eq!(inner.next(later, later), Next::Capture(1.));
        let end = later + QUIET;
        assert_eq!(inner.next(end, end + GRACE), Next::Stop);
        // Within about a second of its last paint.
        assert!(end.duration_since(now) <= GRACE);
    }

    #[test]
    fn a_paint_answers_the_ask() {
        let now = Instant::now();
        let mut inner = Inner::new(now);
        inner.shown = Some(at_fps(1.));
        let later = now + QUIET;
        inner.asked = Some(later);
        // `show` as the element paints again.
        inner.painted = later;
        inner.asked = None;
        let end = later + QUIET / 2;
        assert_eq!(inner.next(end, end), Next::Capture(1.));
    }

    #[test]
    fn a_hidden_machine_stops_after_its_grace() {
        let now = Instant::now();
        let mut inner = Inner::new(now);
        inner.hidden_since = Some(now);
        assert_eq!(inner.next(now, now), Next::Wait(GRACE));
        assert_eq!(inner.next(now + GRACE, now), Next::Stop);
    }

    #[test]
    fn a_stopped_worker_lets_go_of_its_frame_and_entry() {
        let target = Target {
            name: "capture-stop-test".to_owned(),
            host: None,
        };
        let mut inner = Inner::new(Instant::now());
        let decoded = decode(&png(), |guest| guest).unwrap();
        let frame = decoded.frame;
        inner.frame = Some(frame.clone());
        inner.size = decoded.guest;
        inner.status = Status::Live;
        inner.running = true;
        inner.hidden_since = Some(before(GRACE * 2));
        let shared = Arc::new(Shared {
            target: target.clone(),
            inner: Mutex::new(inner),
            shown: Condvar::new(),
        });
        lock(&MACHINES).insert(target.clone(), shared.clone());
        assert!(running(&target));
        assert!(shared.stop(Instant::now()));
        assert!(!lock(&MACHINES).contains_key(&target));
        let snapshot = shared.snapshot();
        assert!(snapshot.frame.is_none());
        assert_eq!(snapshot.size, (0, 0));
        assert_eq!(Arc::strong_count(&frame), 1);
        assert!(!running(&target));
    }

    #[test]
    fn a_worker_shown_again_does_not_stop() {
        let target = Target {
            name: "capture-again-test".to_owned(),
            host: None,
        };
        let mut inner = Inner::new(Instant::now());
        inner.shown = Some(at_fps(1.));
        inner.running = true;
        let shared = Arc::new(Shared {
            target: target.clone(),
            inner: Mutex::new(inner),
            shown: Condvar::new(),
        });
        lock(&MACHINES).insert(target.clone(), shared.clone());
        assert!(!shared.stop(Instant::now()));
        assert!(running(&target));
        lock(&MACHINES).remove(&target);
    }

    #[test]
    fn a_failing_machine_gives_its_place_to_another_once_it_ends() {
        let named = |name: &str| Target {
            name: name.to_owned(),
            host: None,
        };
        let shown = |name: &str, status: Status| {
            let mut inner = Inner::new(Instant::now());
            inner.shown = Some(at_fps(1.));
            inner.running = true;
            inner.status = status;
            let shared = Arc::new(Shared {
                target: named(name),
                inner: Mutex::new(inner),
                shown: Condvar::new(),
            });
            (named(name), shared)
        };
        let now = Instant::now();
        let (events, _heard) = futures::channel::mpsc::unbounded();
        let mut resting = HashMap::new();
        let mut machines: HashMap<_, _> = (1..MOST_SHOWN)
            .map(|n| shown(&format!("live-{n}"), Status::Live))
            .collect();
        let (bad, failing) = shown("missing", Status::Unavailable("no such machine".to_owned()));
        machines.insert(bad.clone(), failing.clone());
        let new = named("new");
        // All places taken: the failing one is told to end, and the new one
        // waits for it.
        assert!(make_room(&machines, &mut resting, &new, now, &events).is_err());
        assert_eq!(lock(&failing.inner).next(now, now), Next::Stop);
        // Still counted until it ends; nothing else is pushed out meanwhile.
        assert!(make_room(&machines, &mut resting, &new, now, &events).is_err());
        assert!(
            machines
                .values()
                .filter(|shared| lock(&shared.inner).evicted)
                .count()
                == 1
        );
        lock(&failing.inner).stopped();
        machines.remove(&bad);
        assert!(make_room(&machines, &mut resting, &new, now, &events).is_ok());
        // The one that left can't take a place back until it has rested.
        assert!(make_room(&machines, &mut resting, &bad, now, &events).is_err());
        assert!(make_room(&machines, &mut resting, &bad, now + REST, &events).is_ok());
    }

    #[test]
    fn hiding_an_unknown_machine_starts_nothing() {
        let (events, _heard) = futures::channel::mpsc::unbounded();
        let target = Target {
            name: "capture-unknown-test".to_owned(),
            host: None,
        };
        let snapshot = show(&target, None, &events);
        assert_eq!(snapshot.status, Status::Connecting);
        assert!(!lock(&MACHINES).contains_key(&target));
    }

    #[cfg(unix)]
    #[test]
    fn screenshots_land_in_a_folder_only_this_user_enters() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = scratch().unwrap();
        let other = scratch().unwrap();
        assert_ne!(folder.path(), other.path());
        let mode = std::fs::metadata(folder.path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        let path = folder.path().join("screen.png");
        std::fs::write(&path, png()).unwrap();
        assert_eq!(read(&path).unwrap(), png());
        assert!(read(&folder.path().join("missing.png")).is_err());
    }

    #[test]
    fn a_frame_is_decoded_for_its_largest_box_and_again_as_that_changes() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(400, 200)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let bytes = bytes.into_inner();
        let shown = |widths: &[f32]| Shown {
            fps: 1.,
            boxes: widths
                .iter()
                .map(|width| Drawn {
                    fit: MachineFit::Contain,
                    size: (*width, 200.),
                })
                .collect(),
        };
        let shared = Shared {
            target: Target {
                name: "capture-size-test".to_owned(),
                host: None,
            },
            inner: Mutex::new(Inner::new(Instant::now())),
            shown: Condvar::new(),
        };
        let show = |widths: &[f32]| lock(&shared.inner).shown = Some(shown(widths));
        let width = || shared.snapshot().frame.unwrap().size(0).width.0;
        show(&[40., 100.]);
        assert!(shared.arrived(&bytes));
        assert_eq!(width(), 100);
        // Input still maps to the guest's own pixels.
        assert_eq!(shared.snapshot().size, (400, 200));
        assert!(!shared.arrived(&bytes));
        // A box that grew needs a frame now; the same screenshot gives it.
        show(&[40., 300.]);
        assert!(lock(&shared.inner).too_small());
        assert!(shared.arrived(&bytes));
        assert_eq!(width(), 300);
        assert!(!lock(&shared.inner).too_small());
        // The large one went: the thumbnail asks for no frame of its own,
        // and the next is small again.
        show(&[40.]);
        assert!(!lock(&shared.inner).too_small());
        assert!(shared.arrived(&bytes));
        assert_eq!(width(), 40);
        // No box asks for more than the guest has.
        show(&[4000.]);
        assert!(shared.arrived(&bytes));
        assert_eq!(width(), 400);
        assert!(!lock(&shared.inner).too_small());
    }
}
