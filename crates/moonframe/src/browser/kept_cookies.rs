//! Sign-ins that last across launches. A site that signs its reader in
//! with a session cookie (no `Expires`, no `Max-Age`) would sign them out at
//! every launch and update, since WebKit writes only persistent cookies to
//! disk. So each session cookie in the store `ui.browser`'s pages share is
//! set again with an expiry [`KEPT`] from now (Chromium's cap on any
//! cookie's life), in the same store, with all else as it was: a host-only
//! cookie stays host-only. One that names a storage partition is left as it
//! is, since its partition could not be kept. Sealed pages have a store of
//! their own, never on disk, and are not in this one.

#![allow(
    unsafe_code,
    reason = "WebKit's cookie store and Foundation's cookies; each call says why it is sound"
)]

use {
    block2::RcBlock,
    objc2::{
        DefinedClass as _, MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
    },
    objc2_foundation::{
        NSArray, NSDate, NSDictionary, NSHTTPCookie, NSHTTPCookieDiscard, NSHTTPCookieExpires,
        NSHTTPCookieMaximumAge, NSString,
    },
    objc2_web_kit::{WKHTTPCookieStore, WKHTTPCookieStoreObserver, WKWebsiteDataStore},
    std::{
        cell::{Cell, OnceCell},
        ptr::NonNull,
    },
};

/// How long a session cookie is kept for: 400 days, in seconds.
const KEPT: f64 = 400.0 * 24.0 * 60.0 * 60.0;

thread_local! {
    /// The store's observer, once pages started: the store holds it weakly.
    static OBSERVER: OnceCell<Retained<Observer>> = const { OnceCell::new() };
}

/// Starts keeping the session cookies of the store pages share, once.
pub(super) fn start(main: MainThreadMarker) {
    OBSERVER.with(|started| {
        started.get_or_init(|| {
            let observer = Observer::new(main);
            // SAFETY: the default store and its cookie store, on the main
            // thread; the observer lives as long as this thread, so the
            // store's weak reference never dangles.
            let store = unsafe { WKWebsiteDataStore::defaultDataStore(main).httpCookieStore() };
            unsafe { store.addObserver(ProtocolObject::from_ref(&*observer)) };
            observer.renew(&store);
            observer
        });
    });
}

/// `cookie` set again to last [`KEPT`], when it is a session cookie that
/// names no storage partition; otherwise `None`, left as it is.
fn kept(cookie: &NSHTTPCookie) -> Option<Retained<NSHTTPCookie>> {
    if !cookie.isSessionOnly() {
        return None;
    }
    let (keys, values) = cookie.properties()?.to_vecs();
    let names: Vec<String> = keys.iter().map(ToString::to_string).collect();
    if partitioned(&names) {
        return None;
    }
    // SAFETY: Foundation's own property names, read-only statics.
    let replaced = unsafe {
        [
            NSHTTPCookieDiscard,
            NSHTTPCookieExpires,
            NSHTTPCookieMaximumAge,
        ]
    };
    let expires = NSDate::dateWithTimeIntervalSinceNow(KEPT);
    let mut kept_keys: Vec<&NSString> = Vec::new();
    let mut kept_values: Vec<&AnyObject> = Vec::new();
    for (key, value) in keys.iter().zip(&values) {
        if !replaced.iter().any(|replaced| **replaced == **key) {
            kept_keys.push(key);
            kept_values.push(value);
        }
    }
    // SAFETY: as above.
    kept_keys.push(unsafe { NSHTTPCookieExpires });
    kept_values.push(&expires);
    let properties = NSDictionary::from_slices(&kept_keys, &kept_values);
    // SAFETY: the properties of a cookie Foundation made, with an expiry.
    unsafe { NSHTTPCookie::cookieWithProperties(&properties) }
}

/// Whether a cookie's property `names` include a storage partition.
fn partitioned(names: &[String]) -> bool {
    names
        .iter()
        .any(|name| name.to_ascii_lowercase().contains("partition"))
}

/// Where reading the store stands. A read that a change overtook (a site
/// rotated or removed a cookie, and the store said so before the read came
/// back) is stale: none of its cookies are written, and the store is read
/// again. The store has no compare-and-set, so a change WebKit makes after
/// a read's snapshot, and reports only once its cookies are written, can
/// still be set back: a window of one round trip to WebKit's network
/// process, which this narrows but cannot close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    Idle,
    Current,
    Stale,
}

/// The store changed: whether to start reading it now. A read already
/// under way turns stale instead.
fn store_changed(reading: &Cell<Reading>) -> bool {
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

/// A read came back: whether its cookies may be written. When it is stale
/// they may not, and the store is to be read again, a read now current.
fn read_back(reading: &Cell<Reading>) -> bool {
    match reading.replace(Reading::Idle) {
        Reading::Stale => {
            reading.set(Reading::Current);
            false
        },
        Reading::Idle | Reading::Current => true,
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the observer
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoonframeKeptCookies"]
    #[ivars = Cell<Reading>]
    struct Observer;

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
    fn new(main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Cell::new(Reading::Idle));
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// The store changed (or pages started): reads it, unless a read is
    /// under way, which that change makes stale.
    fn renew(&self, store: &WKHTTPCookieStore) {
        if store_changed(self.ivars()) {
            self.read(store);
        }
    }

    /// Reads the store's cookies and, unless a change overtook the read,
    /// sets each session one again, kept. Setting them changes the store
    /// once more, which then finds none left.
    fn read(&self, store: &WKHTTPCookieStore) {
        let this = self.retain();
        let target = store.retain();
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            if !read_back(this.ivars()) {
                this.read(&target);
                return;
            }
            // SAFETY: WebKit hands its completion a valid array.
            let cookies = unsafe { cookies.as_ref() };
            for cookie in cookies {
                if let Some(kept) = kept(&cookie) {
                    // SAFETY: a cookie for the store it came from, on the
                    // main thread, where WebKit answers.
                    unsafe { target.setCookie_completionHandler(&kept, None) };
                }
            }
        });
        // SAFETY: the store's own read, on the main thread.
        unsafe { store.getAllCookies(&block) };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, objc2_foundation::NSURL};

    fn cookie(header: &str) -> Retained<NSHTTPCookie> {
        let url = NSURL::URLWithString(&NSString::from_str("https://acme.example/a")).unwrap();
        let fields = NSDictionary::from_slices(&[&*NSString::from_str("Set-Cookie")], &[
            &*NSString::from_str(header),
        ]);
        NSHTTPCookie::cookiesWithResponseHeaderFields_forURL(&fields, &url)
            .firstObject()
            .unwrap()
    }

    fn property(cookie: &NSHTTPCookie, name: &str) -> Option<String> {
        let properties = cookie.properties()?;
        let value = properties.objectForKey(&NSString::from_str(name))?;
        Some(value.downcast::<NSString>().ok()?.to_string())
    }

    #[test]
    fn a_session_cookie_is_kept_as_it_was_with_an_expiry() {
        let session = cookie("sid=1; Path=/a; Secure; HttpOnly; SameSite=Strict");
        assert!(session.isSessionOnly());
        let kept = kept(&session).unwrap();
        assert!(!kept.isSessionOnly());
        let expires = kept.expiresDate().unwrap().timeIntervalSinceNow();
        assert!((KEPT - 60.0..=KEPT).contains(&expires), "{expires}");
        // Host-only stays host-only (no leading dot), and all else stays.
        assert_eq!(kept.domain().to_string(), "acme.example");
        assert_eq!(kept.name().to_string(), "sid");
        assert_eq!(kept.value().to_string(), "1");
        assert!(kept.isSecure() && kept.isHTTPOnly());
        assert_eq!(kept.path().to_string(), "/a");
        let same_site = kept.sameSitePolicy().map(|policy| policy.to_string());
        assert_eq!(same_site.as_deref(), Some("strict"));
        assert_eq!(property(&kept, "Discard"), None);
        let shared = kept_domain(&cookie("dc=3; Domain=acme.example; Path=/"));
        assert_eq!(shared, ".acme.example");
    }

    fn kept_domain(cookie: &NSHTTPCookie) -> String {
        kept(cookie).unwrap().domain().to_string()
    }

    /// A session cookie as WebKit's store hands out a partitioned one: its
    /// partition is a property `StoragePartition` (Foundation's header
    /// parser drops `Partitioned`, so this is built from properties).
    fn partitioned_cookie() -> Retained<NSHTTPCookie> {
        let pairs = [
            ("Name", "chips"),
            ("Value", "1"),
            ("Domain", "acme.example"),
            ("Path", "/"),
            ("Secure", "TRUE"),
            ("StoragePartition", "https://top.example"),
        ];
        let keys: Vec<_> = pairs
            .iter()
            .map(|(key, _)| NSString::from_str(key))
            .collect();
        let values: Vec<_> = pairs
            .iter()
            .map(|(_, value)| NSString::from_str(value))
            .collect();
        let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
        let values: Vec<&AnyObject> = values.iter().map(|value| value.as_ref()).collect();
        let properties = NSDictionary::from_slices(&keys, &values);
        // SAFETY: a cookie's properties, all strings.
        unsafe { NSHTTPCookie::cookieWithProperties(&properties) }.unwrap()
    }

    #[test]
    fn a_lasting_or_partitioned_cookie_is_left_alone() {
        assert!(kept(&cookie("pref=dark; Path=/; Max-Age=3600")).is_none());
        let partitioned = partitioned_cookie();
        assert!(partitioned.isSessionOnly());
        assert!(property(&partitioned, "StoragePartition").is_some());
        assert!(kept(&partitioned).is_none());
    }

    #[test]
    fn a_quiet_read_is_written() {
        let reading = Cell::new(Reading::Idle);
        assert!(store_changed(&reading));
        assert!(read_back(&reading));
        assert_eq!(reading.get(), Reading::Idle);
    }

    /// A site rotates or removes a cookie while the store is read: that
    /// change makes the read stale, so its older cookies are never written,
    /// and one read more follows, however many changes came.
    #[test]
    fn a_read_overtaken_by_a_change_is_dropped_and_read_again() {
        let reading = Cell::new(Reading::Idle);
        assert!(store_changed(&reading));
        assert!(!store_changed(&reading), "rotated");
        assert!(!store_changed(&reading), "removed");
        assert!(!read_back(&reading), "the stale read is not written");
        assert_eq!(reading.get(), Reading::Current, "it reads again");
        assert!(read_back(&reading), "the next read is current");
        assert_eq!(reading.get(), Reading::Idle);
    }
}
