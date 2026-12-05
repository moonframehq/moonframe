//! The cookie store's side: reading the session cookies pages hold after
//! each change, putting kept ones back before any page loads, and
//! forgetting them. The store is only read while pages run, never written
//! back, so nothing a site removes or replaces is ever set again.

use {
    super::{
        record::{self, Kept, Properties},
        vault::{Writer, now},
    },
    block2::RcBlock,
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

/// Where reading the store stands. A read a change overtook (the store
/// reported a change before the read came back) is stale: it is not
/// saved, and the store is read again, so the last read saved is one
/// begun after the last change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    // keep-sorted start
    Current,
    Idle,
    Stale,
    // keep-sorted end
}

/// The store changed: whether to start reading it now. A read already
/// under way turns stale instead.
pub(super) fn store_changed(reading: &Cell<Reading>) -> bool {
    match reading.get() {
        Reading::Idle => {
            reading.set(Reading::Current);
            true
        },
        Reading::Current | Reading::Stale => {
            reading.set(Reading::Stale);
            false
        },
    }
}

/// A read came back: whether to save it. When it is stale it is not, and
/// the store is to be read again, a read now current.
pub(super) fn read_back(reading: &Cell<Reading>) -> bool {
    match reading.replace(Reading::Idle) {
        Reading::Stale => {
            reading.set(Reading::Current);
            false
        },
        Reading::Idle | Reading::Current => true,
    }
}

pub(super) struct State {
    reading: Cell<Reading>,
    /// What was last saved.
    kept: RefCell<Vec<Kept>>,
    writer: Writer,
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
    /// An observer that has saved `kept`, saving through `writer`.
    pub(super) fn new(main: MainThreadMarker, kept: Vec<Kept>, writer: Writer) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(State {
            reading: Cell::new(Reading::Idle),
            kept: RefCell::new(kept),
            writer,
        });
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// The store changed: reads it, unless a read is under way, which that
    /// change makes stale.
    pub(super) fn renew(&self, store: &WKHTTPCookieStore) {
        if store_changed(&self.ivars().reading) {
            self.read(store);
        }
    }

    /// Reads the store's session cookies and, unless a change overtook the
    /// read, saves them when they differ from what was saved.
    fn read(&self, store: &WKHTTPCookieStore) {
        let this = self.retain();
        let target = store.retain();
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            let state = this.ivars();
            if !read_back(&state.reading) {
                this.read(&target);
                return;
            }
            // SAFETY: WebKit hands its completion a valid array.
            let cookies = unsafe { cookies.as_ref() };
            let mut seen: Vec<Properties> = cookies
                .iter()
                .filter_map(|cookie| session_properties(&cookie))
                .collect();
            // The store lists them in no set order.
            seen.sort();
            let kept = record::merge(&state.kept.borrow(), seen, now());
            if *state.kept.borrow() != kept {
                state.kept.replace(kept.clone());
                state.writer.save(kept);
            }
        });
        // SAFETY: the store's own read, on the main thread.
        unsafe { store.getAllCookies(&block) };
    }

    /// Forgets the saved sign-ins.
    pub(super) fn forget(&self) {
        let state = self.ivars();
        state.kept.replace(Vec::new());
        state.writer.save(Vec::new());
    }

    /// Waits a moment for the last save.
    pub(super) fn flush(&self) {
        self.ivars().writer.flush();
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
        assert!(store_changed(&reading));
        assert!(read_back(&reading));
        assert_eq!(reading.get(), Reading::Idle);
    }

    /// A site rotates or removes a cookie while the store is read: that
    /// read is not saved, and one read more follows, however many changes
    /// came, so the copy saved last is one read after the last change.
    #[test]
    fn a_read_overtaken_by_a_change_is_dropped_and_read_again() {
        let reading = Cell::new(Reading::Idle);
        assert!(store_changed(&reading));
        assert!(!store_changed(&reading), "rotated");
        assert!(!store_changed(&reading), "removed");
        assert!(!read_back(&reading), "the stale read is not saved");
        assert_eq!(reading.get(), Reading::Current, "it reads again");
        assert!(read_back(&reading), "the next read is current");
        assert_eq!(reading.get(), Reading::Idle);
    }
}
