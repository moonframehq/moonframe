//! The cookie store's side: reading the session cookies pages hold after
//! each change, putting kept ones back before any page loads, and
//! forgetting them. The store is only read while pages run, never written
//! back, so nothing a site removes or replaces is ever set again.

use {
    super::{
        record::{Kept, Properties},
        vault::now,
        writer::Writer,
    },
    block2::RcBlock,
    dispatch2::{DispatchQueue, DispatchTime},
    futures::channel::oneshot,
    objc2::{
        DefinedClass as _, MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObject, NSObjectProtocol},
    },
    objc2_foundation::{NSArray, NSDictionary, NSHTTPCookie, NSString},
    objc2_web_kit::{WKHTTPCookieStore, WKHTTPCookieStoreObserver},
    std::{
        cell::{Cell, RefCell},
        ptr::NonNull,
        rc::Rc,
        time::Duration,
    },
};

/// Properties a kept cookie leaves out: it goes back as a session cookie.
const LIFETIME: [&str; 3] = ["Expires", "Max-Age", "Created"];

/// `cookie`'s properties, when it is a session cookie that names no
/// storage partition (its partition could not be put back); its string
/// properties only, which are all a cookie is made from.
pub(super) fn session_properties(cookie: &NSHTTPCookie) -> Option<Properties> {
    if !cookie.isSessionOnly() {
        return None;
    }
    let (keys, values) = cookie.properties()?.to_vecs();
    if keys
        .iter()
        .any(|key| key.to_string().to_ascii_lowercase().contains("partition"))
    {
        return None;
    }
    Some(
        keys.iter()
            .zip(values)
            .filter(|(key, _)| !LIFETIME.contains(&key.to_string().as_str()))
            .filter_map(|(key, value)| {
                let value = value.downcast::<NSString>().ok()?;
                Some((key.to_string(), value.to_string()))
            })
            .collect(),
    )
}

/// The session cookie `properties` make.
pub(super) fn cookie(properties: &Properties) -> Option<Retained<NSHTTPCookie>> {
    let keys: Vec<_> = properties
        .keys()
        .map(|key| NSString::from_str(key))
        .collect();
    let values: Vec<_> = properties
        .values()
        .map(|value| NSString::from_str(value))
        .collect();
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let values: Vec<&AnyObject> = values.iter().map(|value| value.as_ref()).collect();
    let properties = NSDictionary::from_slices(&keys, &values);
    // SAFETY: a cookie's properties, all strings, as Foundation named them.
    unsafe { NSHTTPCookie::cookieWithProperties(&properties) }
}

/// Sets each of `kept` in `store`, as a session cookie; resolves once the
/// store has them all.
pub(super) fn restore(store: &WKHTTPCookieStore, kept: &[Kept]) -> oneshot::Receiver<()> {
    let (done, restored) = oneshot::channel();
    let cookies: Vec<_> = kept
        .iter()
        .filter_map(|kept| cookie(&kept.properties))
        .collect();
    if cookies.is_empty() {
        let _ = done.send(());
        return restored;
    }
    let left = Rc::new(Cell::new(cookies.len()));
    let done = Rc::new(RefCell::new(Some(done)));
    let block = RcBlock::new(move || {
        left.set(left.get().saturating_sub(1));
        if left.get() == 0
            && let Some(done) = done.borrow_mut().take()
        {
            let _ = done.send(());
        }
    });
    for cookie in &cookies {
        // SAFETY: a cookie for the store pages share, on the main thread,
        // before any of them loads.
        unsafe { store.setCookie_completionHandler(cookie, Some(&block)) };
    }
    restored
}

/// Removes every session cookie from `store`, signing pages out of them.
pub(super) fn sign_out(store: &WKHTTPCookieStore) {
    let target = store.retain();
    let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        // SAFETY: WebKit hands its completion a valid array.
        for cookie in unsafe { cookies.as_ref() } {
            if cookie.isSessionOnly() {
                // SAFETY: a cookie the store holds, on the main thread.
                unsafe { target.deleteCookie_completionHandler(&cookie, None) };
            }
        }
    });
    // SAFETY: the store's own read, on the main thread.
    unsafe { store.getAllCookies(&block) };
}

/// The least time between two reads of the store: a page that sets
/// cookies in a loop makes it read four times a second at most.
const BETWEEN: Duration = Duration::from_millis(250);

/// Where reading the store stands. Changes wait [`BETWEEN`] and are read
/// together. A read a change overtook (the store reported a change before
/// the read came back) is stale: it is not saved, and the store is read
/// again, so the last read saved is one begun after the last change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    // keep-sorted start
    Current,
    Idle,
    Stale,
    Waiting,
    // keep-sorted end
}

/// The store changed: whether to set a read going, [`BETWEEN`] from now.
/// One waiting reads this change too; one under way turns stale.
pub(super) fn store_changed(reading: &Cell<Reading>) -> bool {
    match reading.get() {
        Reading::Idle => {
            reading.set(Reading::Waiting);
            true
        },
        Reading::Waiting => false,
        Reading::Current | Reading::Stale => {
            reading.set(Reading::Stale);
            false
        },
    }
}

/// The wait is over: whether to read now.
pub(super) fn time_to_read(reading: &Cell<Reading>) -> bool {
    let waiting = reading.get() == Reading::Waiting;
    if waiting {
        reading.set(Reading::Current);
    }
    waiting
}

/// A read came back: whether to save it. When it is stale it is not, and
/// another read waits its turn.
pub(super) fn read_back(reading: &Cell<Reading>) -> bool {
    match reading.replace(Reading::Idle) {
        Reading::Stale => {
            reading.set(Reading::Waiting);
            false
        },
        Reading::Current | Reading::Idle | Reading::Waiting => true,
    }
}

/// Reads the store [`BETWEEN`] from now, on the main thread.
fn read_later() {
    let Ok(when) = DispatchTime::try_from(BETWEEN) else {
        return;
    };
    let _ = DispatchQueue::main().after(when, super::time_to_read);
}

pub(super) struct State {
    reading: Cell<Reading>,
    writer: Writer,
    /// Waiting for the store's last change to reach the writer: quitting.
    settling: RefCell<Vec<oneshot::Sender<()>>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the observer
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoonframeKeptSignIns"]
    #[ivars = State]
    pub(super) struct Observer;

    unsafe impl NSObjectProtocol for Observer {}

    unsafe impl WKHTTPCookieStoreObserver for Observer {
        /// A page set or removed a cookie.
        #[unsafe(method(cookiesDidChangeInCookieStore:))]
        fn changed(&self, store: &WKHTTPCookieStore) {
            self.renew(store);
        }
    }
);

impl Observer {
    /// An observer handing what it reads to `writer`.
    pub(super) fn new(main: MainThreadMarker, writer: Writer) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(State {
            reading: Cell::new(Reading::Idle),
            writer,
            settling: RefCell::new(Vec::new()),
        });
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// The store changed: reads it soon, unless a read waits already, or
    /// is under way, which that change makes stale.
    pub(super) fn renew(&self, _store: &WKHTTPCookieStore) {
        if store_changed(&self.ivars().reading) {
            read_later();
        }
    }

    /// The wait for a read is over: reads `store`.
    pub(super) fn wait_over(&self, store: &WKHTTPCookieStore) {
        if time_to_read(&self.ivars().reading) {
            self.read(store);
        }
    }

    /// Reads the store's session cookies and, unless a change overtook the
    /// read, hands them all to the writer thread, which keeps and saves
    /// them: only reading them happens here, on the main thread. None are
    /// left out, so none loses the time it was first seen.
    fn read(&self, store: &WKHTTPCookieStore) {
        let this = self.retain();
        let target = store.retain();
        // What it finds is as of now, however late it comes back.
        let begun = now();
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            let state = this.ivars();
            if !read_back(&state.reading) {
                // Quitting waits for it: no waiting its turn then.
                if state.settling.borrow().is_empty() {
                    read_later();
                } else if time_to_read(&state.reading) {
                    this.read(&target);
                }
                return;
            }
            // SAFETY: WebKit hands its completion a valid array.
            let cookies = unsafe { cookies.as_ref() };
            let seen: Vec<Properties> = cookies
                .iter()
                .filter_map(|cookie| session_properties(&cookie))
                .collect();
            state.writer.seen(seen, begun);
            for settled in state.settling.take() {
                let _ = settled.send(());
            }
        });
        // SAFETY: the store's own read, on the main thread.
        unsafe { store.getAllCookies(&block) };
    }

    /// Quitting: reads now a change still waiting its turn; resolves once the
    /// store's last change is with the writer, `None` when it is already.
    pub(super) fn settle(&self, store: &WKHTTPCookieStore) -> Option<oneshot::Receiver<()>> {
        let state = self.ivars();
        if state.reading.get() == Reading::Idle {
            return None;
        }
        let (settled, done) = oneshot::channel();
        state.settling.borrow_mut().push(settled);
        if time_to_read(&state.reading) {
            self.read(store);
        }
        Some(done)
    }

    /// Forgets the saved sign-ins.
    pub(super) fn forget(&self) {
        self.ivars().writer.forget();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, objc2_foundation::NSURL};

    fn parsed(header: &str) -> Retained<NSHTTPCookie> {
        let url = NSURL::URLWithString(&NSString::from_str("https://acme.example/a")).unwrap();
        let fields = NSDictionary::from_slices(&[&*NSString::from_str("Set-Cookie")], &[
            &*NSString::from_str(header),
        ]);
        NSHTTPCookie::cookiesWithResponseHeaderFields_forURL(&fields, &url)
            .firstObject()
            .unwrap()
    }

    fn properties(pairs: &[(&str, &str)]) -> Properties {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn a_session_cookie_goes_back_as_it_was() {
        let session = parsed("sid=1; Path=/a; Secure; HttpOnly; SameSite=Strict");
        let back = cookie(&session_properties(&session).unwrap()).unwrap();
        assert!(
            back.isSessionOnly(),
            "it never reaches WebKit's cookie file"
        );
        assert_eq!(back.name().to_string(), "sid");
        assert_eq!(back.value().to_string(), "1");
        // Host-only stays host-only (no leading dot).
        assert_eq!(back.domain().to_string(), "acme.example");
        assert_eq!(back.path().to_string(), "/a");
        assert!(back.isSecure() && back.isHTTPOnly());
        let same_site = back.sameSitePolicy().map(|policy| policy.to_string());
        assert_eq!(same_site.as_deref(), Some("strict"));
        let shared = parsed("dc=3; Domain=acme.example; Path=/");
        let shared = cookie(&session_properties(&shared).unwrap()).unwrap();
        assert_eq!(shared.domain().to_string(), ".acme.example");
    }

    /// A partitioned cookie as WebKit's store hands it out carries a
    /// `StoragePartition` property (Foundation's header parser drops
    /// `Partitioned`, so this one is built from properties).
    #[test]
    fn a_lasting_or_partitioned_cookie_is_not_kept() {
        assert!(session_properties(&parsed("pref=dark; Path=/; Max-Age=3600")).is_none());
        let partitioned = cookie(&properties(&[
            ("Name", "chips"),
            ("Value", "1"),
            ("Domain", "acme.example"),
            ("Path", "/"),
            ("Secure", "TRUE"),
            ("StoragePartition", "https://top.example"),
        ]))
        .unwrap();
        assert!(partitioned.isSessionOnly());
        let names: Vec<String> = partitioned
            .properties()
            .unwrap()
            .to_vecs()
            .0
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(names.iter().any(|name| name == "StoragePartition"));
        assert!(session_properties(&partitioned).is_none());
    }

    #[test]
    fn a_quiet_read_is_saved() {
        let reading = Cell::new(Reading::Idle);
        assert!(store_changed(&reading), "a read is set going");
        assert!(time_to_read(&reading));
        assert!(read_back(&reading));
        assert_eq!(reading.get(), Reading::Idle);
    }

    /// A page sets cookies in a loop: the changes while a read waits are
    /// read together, once.
    #[test]
    fn changes_while_a_read_waits_are_read_once() {
        let reading = Cell::new(Reading::Idle);
        assert!(store_changed(&reading));
        for _ in 0..100 {
            assert!(!store_changed(&reading), "no read more is set going");
        }
        assert!(time_to_read(&reading));
        assert!(!time_to_read(&reading), "only one read");
        assert!(read_back(&reading));
    }

    /// A site rotates or removes a cookie while the store is read: that
    /// read is not saved, and one read more waits its turn, however many
    /// changes came, so the copy saved last is one read after the last
    /// change.
    #[test]
    fn a_read_overtaken_by_a_change_is_dropped_and_read_again() {
        let reading = Cell::new(Reading::Idle);
        assert!(store_changed(&reading));
        assert!(time_to_read(&reading));
        assert!(!store_changed(&reading), "rotated");
        assert!(!store_changed(&reading), "removed");
        assert!(!read_back(&reading), "the stale read is not saved");
        assert_eq!(reading.get(), Reading::Waiting, "another read waits");
        assert!(time_to_read(&reading));
        assert!(read_back(&reading), "the next read is current");
        assert_eq!(reading.get(), Reading::Idle);
    }
}
