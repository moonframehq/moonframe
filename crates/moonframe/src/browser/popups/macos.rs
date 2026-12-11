//! A popup's or a web window's AppKit window around a WebKit view, and the
//! delegate that keeps it: shown once a document of its own commits, its
//! main frame kept where its rule allows, closed as its page closes it.

#![allow(
    unsafe_code,
    reason = "WebKit's and AppKit's views and delegates; each call says why it is sound"
)]

use {
    super::Popups,
    dispatch2::DispatchQueue,
    objc2::{
        DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
        runtime::{NSObject, NSObjectProtocol, ProtocolObject},
    },
    objc2_app_kit::{
        NSApplication, NSBackingStoreType, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    },
    objc2_foundation::{
        NSError, NSNotification, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest,
    },
    objc2_web_kit::{
        WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
        WKUIDelegate, WKWebView, WKWebViewConfiguration,
    },
    std::{
        cell::{Cell, RefCell},
        time::Duration,
    },
};

/// A web window's size when it opens, in points.
const WEB_WINDOW: (f64, f64) = (1000.0, 760.0);
/// A popup's, when its page gives none.
const POPUP: (f64, f64) = (500.0, 640.0);
/// How long a popup may stay hidden on a blank page, loading nothing,
/// before it goes: its opener never sent it anywhere.
const BLANK_FOR: Duration = Duration::from_secs(15);
/// How many popups may be open at once, across the app's pages: a page
/// that keeps calling `window.open` gets no more windows past it (its
/// address goes to the mod's `open`, as any refused one does).
const MAX_POPUPS: usize = 4;
/// How many web windows (`app:web-window`) may be open at once: a mod that
/// keeps asking gets no more past it until one closes.
const MAX_WEB_WINDOWS: usize = 6;

thread_local! {
    /// The windows open now, with their views and delegates: kept until
    /// they close.
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    /// The number the next window opened is known by.
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

struct Open {
    id: u64,
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    delegate: Retained<Keeper>,
}

/// A popup for the page whose new-window request gave `features`, made from
/// its configuration so it shares its data store and answers its opener;
/// WebKit loads it. Hidden until its document commits.
pub(crate) fn popup(
    features: &wry::NewWindowFeatures,
    rule: Popups,
) -> Option<Retained<WKWebView>> {
    let main = MainThreadMarker::new()?;
    if open_now(true) >= MAX_POPUPS {
        tracing::warn!("browser: {MAX_POPUPS} popups are open already; this one is refused");
        return None;
    }
    let size = features.size.map_or(POPUP, |size| {
        (
            size.width.clamp(200.0, 1600.0),
            size.height.clamp(200.0, 1200.0),
        )
    });
    Some(window(
        &features.opener.target_configuration,
        size,
        Some(rule),
        main,
    ))
}

/// Opens `url` in a web window: a configuration of its own on the default
/// data store, which the app's browsers share, so their sign-ins are its.
pub(crate) fn web_window(url: &str) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    if open_now(false) >= MAX_WEB_WINDOWS {
        tracing::warn!("browser: {MAX_WEB_WINDOWS} web windows are open already; not opened");
        return;
    }
    let Some(address) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return;
    };
    // SAFETY: a new configuration, on the main thread.
    let configuration = unsafe { WKWebViewConfiguration::new(main) };
    let view = window(&configuration, WEB_WINDOW, None, main);
    // SAFETY: a request for a web address, on the main thread.
    unsafe { view.loadRequest(&NSURLRequest::requestWithURL(&address)) };
}

/// A window around a new view from `configuration`, `size` points large: a
/// popup's, kept to `rule` and hidden until it commits, or a web window's,
/// shown now.
fn window(
    configuration: &WKWebViewConfiguration,
    size: (f64, f64),
    rule: Option<Popups>,
    main: MainThreadMarker,
) -> Retained<WKWebView> {
    prune();
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size.0, size.1));
    let popup = rule.is_some();
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: a new window, on the main thread; it is kept in `OPEN` and
    // not released as it closes, so its delegate outlives it.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    // SAFETY: a view from WebKit's own configuration, on the main thread.
    let view = unsafe {
        WKWebView::initWithFrame_configuration(WKWebView::alloc(main), frame, configuration)
    };
    let keeper = Keeper::new(main, State {
        rule,
        committed: Cell::new(false),
        closed: Cell::new(false),
        window: window.clone(),
    });
    // SAFETY: delegates kept as long as the window, on the main thread.
    unsafe {
        view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*keeper)));
        view.setUIDelegate(Some(ProtocolObject::from_ref(&*keeper)));
        window.setDelegate(Some(ProtocolObject::from_ref(&*keeper)));
    }
    window.setContentView(Some(&view));
    // Over the app's window in front, untitled until it has a page.
    window.setTitle(&NSString::from_str(""));
    if let Some(front) = NSApplication::sharedApplication(main).keyWindow() {
        let over = front.frame();
        window.setFrameOrigin(NSPoint::new(
            over.origin.x + (over.size.width - size.0) / 2.0,
            over.origin.y + (over.size.height - size.1) / 2.0,
        ));
    } else {
        window.center();
    }
    if !popup {
        window.makeKeyAndOrderFront(None);
    }
    let id = NEXT.replace(NEXT.get() + 1);
    OPEN.with_borrow_mut(|open| {
        open.push(Open {
            id,
            window,
            view: view.clone(),
            delegate: keeper,
        });
    });
    if popup && let Ok(when) = BLANK_FOR.try_into() {
        let _ = DispatchQueue::main().after(when, move || close_if_blank(id));
    }
    view
}

/// Closes popup `id` if it is still hidden with nothing loading: a blank
/// page its opener never sent anywhere.
fn close_if_blank(id: u64) {
    let idle = OPEN.with_borrow(|open| {
        open.iter()
            .find(|kept| kept.id == id)
            .filter(|kept| {
                let state = kept.delegate.ivars();
                // SAFETY: a plain read, on the main thread.
                !state.committed.get() && !state.closed.get() && !unsafe { kept.view.isLoading() }
            })
            .map(|kept| kept.window.clone())
    });
    // Closed outside the borrow: its delegate's close prunes `OPEN` later.
    if let Some(window) = idle {
        window.close();
    }
}

/// Lets go of the windows that closed.
/// How many popups (`popups`) or web windows are open now, closed ones
/// let go first.
fn open_now(popups: bool) -> usize {
    prune();
    OPEN.with_borrow(|open| {
        open.iter()
            .filter(|kept| kept.delegate.ivars().rule.is_some() == popups)
            .count()
    })
}

fn prune() {
    OPEN.with_borrow_mut(|open| open.retain(|kept| !kept.delegate.ivars().closed.get()));
}

/// What a window's delegate keeps.
struct State {
    /// Where a popup's main frame may go; none for a web window.
    rule: Option<Popups>,
    /// A document of its own committed: it shows.
    committed: Cell<bool>,
    closed: Cell<bool>,
    window: Retained<NSWindow>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the delegate
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MoonframeWebWindowKeeper"]
    #[ivars = State]
    struct Keeper;

    unsafe impl NSObjectProtocol for Keeper {}

    unsafe impl WKNavigationDelegate for Keeper {
        /// A popup's main frame goes only where its rule allows; its
        /// frames, and a web window, anywhere on the web or to the inline
        /// documents a page makes, as a `ui.browser` page's do.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _view: &WKWebView,
            action: &WKNavigationAction,
            decide: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: plain reads of the action, on the main thread.
            let (url, main_frame) = unsafe {
                let url = action.request().URL().and_then(|url| url.absoluteString());
                let main_frame = action.targetFrame().is_none_or(|frame| frame.isMainFrame());
                (
                    url.map(|url| url.to_string()).unwrap_or_default(),
                    main_frame,
                )
            };
            let allowed = match &self.ivars().rule {
                Some(rule) if main_frame => rule.allows(&url),
                _ => super::in_a_page(&url),
            };
            decide.call((if allowed {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, view: &WKWebView, _navigation: Option<&WKNavigation>) {
            // SAFETY: a plain read, on the main thread.
            let url = unsafe { view.URL() }.and_then(|url| url.absoluteString());
            let url = url.map(|url| url.to_string()).unwrap_or_default();
            if url.starts_with("about:") {
                return;
            }
            let state = self.ivars();
            let first = !state.committed.replace(true);
            let host = super::host_of(&url).unwrap_or_default();
            state.window.setTitle(&NSString::from_str(&host));
            if first {
                state.window.makeKeyAndOrderFront(None);
            }
        }

        /// A blank page it goes on from is no first load.
        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, view: &WKWebView, _navigation: Option<&WKNavigation>) {
            // SAFETY: a plain read, on the main thread.
            let url = unsafe { view.URL() }.and_then(|url| url.absoluteString());
            if !url.is_some_and(|url| url.to_string().starts_with("about:")) {
                self.close_unless_committed();
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, _error: &NSError) {
            self.close_unless_committed();
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_early(
            &self,
            _view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            _error: &NSError,
        ) {
            self.close_unless_committed();
        }
    }

    // Without `webView:createWebViewWithConfiguration:...`, WebKit opens no
    // window for it: a popup opens none of its own.
    unsafe impl WKUIDelegate for Keeper {
        /// Its page closed it (`window.close()`, as a sign-in does once
        /// done).
        #[unsafe(method(webViewDidClose:))]
        fn page_closed(&self, _view: &WKWebView) {
            self.ivars().window.close();
        }
    }

    unsafe impl NSWindowDelegate for Keeper {
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _notification: &NSNotification) {
            // Let go of once this delegate call returns, not from inside it.
            self.ivars().closed.set(true);
            DispatchQueue::main().exec_async(prune);
        }
    }
);

impl Keeper {
    fn new(main: MainThreadMarker, state: State) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(state);
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// A popup whose first load ended with no document of its own goes.
    fn close_unless_committed(&self) {
        let state = self.ivars();
        if state.rule.is_some() && !state.committed.get() && !state.closed.get() {
            state.window.close();
        }
    }
}
