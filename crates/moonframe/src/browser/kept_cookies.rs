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

/// Where a renewal stands: changes that come while one is under way are
/// read once it is done, in a single renewal more.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Renewing {
    Idle,
    Busy,
    BusyAgain,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the observer
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoonframeKeptCookies"]
    #[ivars = Cell<Renewing>]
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
        let this = Self::alloc(main).set_ivars(Cell::new(Renewing::Idle));
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// Reads the store's cookies and sets each session one again, kept.
    /// Setting them changes the store once more, which finds none left.
    fn renew(&self, store: &WKHTTPCookieStore) {
        let state = self.ivars();
        match state.get() {
            Renewing::Idle => state.set(Renewing::Busy),
            Renewing::Busy | Renewing::BusyAgain => {
                state.set(Renewing::BusyAgain);
                return;
            },
        }
        let this = self.retain();
        let target = store.retain();
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            // SAFETY: WebKit hands its completion a valid array.
            let cookies = unsafe { cookies.as_ref() };
            for cookie in cookies {
                if let Some(kept) = kept(&cookie) {
                    // SAFETY: a cookie for the store it came from, on the
                    // main thread, where WebKit answers.
                    unsafe { target.setCookie_completionHandler(&kept, None) };
                }
            }
            let again = this.ivars().replace(Renewing::Idle) == Renewing::BusyAgain;
            if again {
                this.renew(&target);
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
        let session = cookie("sid=1; Path=/; Secure; HttpOnly");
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
        assert_eq!(property(&kept, "Discard"), None);
        let shared = kept_domain(&cookie("dc=3; Domain=acme.example; Path=/"));
        assert_eq!(shared, ".acme.example");
    }

    fn kept_domain(cookie: &NSHTTPCookie) -> String {
        kept(cookie).unwrap().domain().to_string()
    }

    #[test]
    fn a_lasting_or_partitioned_cookie_is_left_alone() {
        assert!(kept(&cookie("pref=dark; Path=/; Max-Age=3600")).is_none());
        let names = |list: &[&str]| {
            list.iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(partitioned(&names(&["Name", "StoragePartition"])));
        assert!(!partitioned(&names(&["Name", "Domain", "Path"])));
    }
}
