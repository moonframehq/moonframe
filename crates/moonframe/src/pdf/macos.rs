//! PDFs with WebKit: a `WKWebView` in an offscreen window, a session of its
//! own (`nonPersistentDataStore`), content rules that keep it off the
//! network (HTML) or off this machine and its network (a web page, whose
//! connections all go through the PDF proxy too), then
//! its print operation, saving to a file without a panel.

#![allow(
    unsafe_code,
    reason = "WebKit and AppKit calls the bindings mark unsafe; each says why it is sound"
)]

// keep-sorted start
mod network;
mod proxy;
// keep-sorted end

use {
    super::{Job, Source},
    block2::RcBlock,
    futures::channel::oneshot,
    moonframe_core::Paper,
    objc2::{
        DefinedClass as _, MainThreadMarker, MainThreadOnly as _, Message as _, define_class,
        msg_send,
        rc::Retained,
        runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
        sel,
    },
    objc2_app_kit::{
        NSBackingStoreType, NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob,
        NSPrintingPaginationMode, NSWindow, NSWindowStyleMask,
    },
    objc2_foundation::{NSError, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest},
    objc2_web_kit::{
        WKContentRuleList, WKContentRuleListStore, WKContentWorld, WKNavigation,
        WKNavigationDelegate, WKUserScript, WKUserScriptInjectionTime, WKWebView,
        WKWebViewConfiguration, WKWebsiteDataStore,
    },
    std::{
        cell::{Cell, RefCell},
        collections::{HashMap, HashSet},
        ffi::c_void,
        path::PathBuf,
    },
};

/// Most PDFs made at once.
const MAX_RUNNING: usize = 3;
/// Each page's margins, in points: half an inch.
const MARGIN: f64 = 36.0;

/// For HTML: nothing from anywhere but the page itself and `data:`.
const OFFLINE: &str = r#"[
    {"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^data:"}, "action": {"type": "ignore-previous-rules"}},
    {"trigger": {"url-filter": "^about:"}, "action": {"type": "ignore-previous-rules"}}
]"#;

/// For an `.html` file: the same, and the file itself, the only one its
/// view may read.
const OFFLINE_FILE: &str = r#"[
    {"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^data:"}, "action": {"type": "ignore-previous-rules"}},
    {"trigger": {"url-filter": "^file:"}, "action": {"type": "ignore-previous-rules"}}
]"#;

/// For a web page: the web, never this machine or its network by address
/// (rules have no alternation, so one each), nor files. Text alone: the
/// proxy every connection goes through checks the address it reaches.
const ONLINE: &str = r#"[
    {"trigger": {"url-filter": "^file:"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://localhost\\.?[:/]"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://[^/:]*\\.localhost\\.?[:/]"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://127\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://0\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://10\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://169\\.254\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://192\\.168\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://172\\.1[6-9]\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://172\\.2[0-9]\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://172\\.3[01]\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://100\\.6[4-9]\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://100\\.[7-9][0-9]\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://100\\.1[01][0-9]\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://100\\.12[0-7]\\."}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://\\["}, "action": {"type": "block"}}
]"#;

/// A PDF being made: the window its view lays out in, and the delegate
/// that prints it once loaded.
struct Running {
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    delegate: Retained<Delegate>,
}

thread_local! {
    static RUNNING: RefCell<HashMap<u64, Running>> = RefCell::new(HashMap::new());
    /// PDFs waiting for their rules to compile, counted with `RUNNING`;
    /// one taken out before its rules are ready was given up.
    static STARTING: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
    /// The compiled rules for each kind of page, once compiled.
    static RULES: RefCell<[Option<Retained<WKContentRuleList>>; 3]> =
        const { RefCell::new([None, None, None]) };
}

pub(super) fn render(source: Source, paper: Option<Paper>, out: PathBuf) -> Result<Job, String> {
    let main = MainThreadMarker::new().ok_or("PDFs are made on the main thread only")?;
    if RUNNING.with_borrow(HashMap::len) + STARTING.with_borrow(HashSet::len) >= MAX_RUNNING {
        return Err(format!(
            "{MAX_RUNNING} PDFs are being made already; ask again once one is done"
        ));
    }
    let id = NEXT.get();
    NEXT.set(id + 1);
    STARTING.with_borrow_mut(|starting| starting.insert(id));
    let starting = Starting(id);
    let (answer, done) = oneshot::channel();
    let kind = match source {
        Source::Html(_) => 0,
        Source::HtmlFile(_) => 1,
        Source::Url(_) => WEB,
    };
    let job = Pending {
        id,
        source,
        paper,
        out,
        answer,
    };
    with_rules(kind, main, move |rules| {
        let given_up = !STARTING.with_borrow(|starting| starting.contains(&id));
        drop(starting);
        match rules {
            // Dropping the job tells its `done` it was given up.
            _ if given_up => {},
            Ok(rules) => start(job, &rules, main),
            Err(problem) => {
                let _ = job.answer.send(Err(problem));
            },
        }
    });
    Ok(Job { id, done })
}

/// Holds a PDF's place in `STARTING` until its rules are ready, or they
/// never come.
struct Starting(u64);

impl Drop for Starting {
    fn drop(&mut self) {
        STARTING.with_borrow_mut(|starting| starting.remove(&self.0));
    }
}

/// Lets the view of the PDF `id` go, done or not. One printing is kept
/// until its print is over, as AppKit holds its delegate till then: that
/// answers its `done`, and a second call lets it go.
pub(super) fn finish(id: u64) {
    if STARTING.with_borrow_mut(|starting| starting.remove(&id)) {
        return;
    }
    let printing = RUNNING.with_borrow(|running| {
        running.get(&id).map(|running| {
            // SAFETY: the view is ours, on the main thread; it loads no more.
            unsafe { running.view.setNavigationDelegate(None) };
            running.delegate.ivars().printing.get()
        })
    });
    if printing != Some(false) {
        return;
    }
    if let Some(running) = RUNNING.with_borrow_mut(|running| running.remove(&id)) {
        running.window.close();
    }
}

/// What a PDF needs until its view starts.
struct Pending {
    id: u64,
    source: Source,
    paper: Option<Paper>,
    out: PathBuf,
    answer: oneshot::Sender<Result<(), String>>,
}

/// The rules for a web page, for [`with_rules`].
pub(crate) const WEB: usize = 2;

/// Runs `then` with the rules for HTML (`0`), an `.html` file (`1`) or a
/// web page ([`WEB`]), compiling them the first time.
pub(crate) fn with_rules(
    kind: usize,
    main: MainThreadMarker,
    then: impl FnOnce(Result<Retained<WKContentRuleList>, String>) + 'static,
) {
    let slot = kind;
    if let Some(rules) = RULES.with_borrow(|rules| rules[slot].clone()) {
        return then(Ok(rules));
    }
    // SAFETY: the main thread's default store.
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(main) }) else {
        return then(Err("WebKit has no content rule store".to_owned()));
    };
    let then = RefCell::new(Some(then));
    let compiled = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
        let Some(then) = then.borrow_mut().take() else {
            return;
        };
        // SAFETY: WebKit passes a valid list or error, or null.
        let list = unsafe { list.as_ref() }.map(|list| list.retain());
        match list {
            Some(list) => {
                RULES.with_borrow_mut(|rules| rules[slot] = Some(list.clone()));
                then(Ok(list));
            },
            None => {
                let why = unsafe { error.as_ref() }.map_or_else(
                    || "unknown".to_owned(),
                    |error| error.localizedDescription().to_string(),
                );
                then(Err(format!(
                    "WebKit would not take the page's rules: {why}"
                )));
            },
        }
    });
    let (identifier, rules) = [
        ("moonframe-pdf-html", OFFLINE),
        ("moonframe-pdf-file", OFFLINE_FILE),
        ("moonframe-pdf-web", ONLINE),
    ][slot];
    // SAFETY: plain strings, and a block WebKit calls once on the main thread.
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str(identifier)),
            Some(&NSString::from_str(rules)),
            Some(&compiled),
        );
    }
}

/// The paper the PDF's pages are, in points: `None` for `css`, read from
/// the page once it is loaded.
fn paper_size(paper: Option<Paper>) -> Option<NSSize> {
    match paper {
        Some(Paper::A4) => Some(NSSize::new(595.28, 841.89)),
        Some(Paper::Letter) => Some(NSSize::new(612.0, 792.0)),
        Some(Paper::Css) => None,
        None => Some(system_paper()),
    }
}

fn system_paper() -> NSSize {
    NSPrintInfo::sharedPrintInfo().paperSize()
}

/// Loads the page in a view of its own; its delegate prints it.
fn start(job: Pending, rules: &WKContentRuleList, main: MainThreadMarker) {
    let paper = paper_size(job.paper);
    // Laid out for the paper it is printed on; for `css`, the system's until
    // the page says.
    let width = (paper.unwrap_or_else(system_paper).width - 2.0 * MARGIN).max(100.0);
    let online = matches!(job.source, Source::Url(_));
    let configuration = if online {
        web_configuration(rules, main)
    } else {
        Ok(configuration(rules, false, main))
    };
    let configuration = match configuration {
        Ok(configuration) => configuration,
        Err(problem) => {
            let _ = job.answer.send(Err(problem));
            return;
        },
    };
    // SAFETY: the configuration's own preferences, before any view takes it.
    // Colours and pictures behind the text print, as the page shows them.
    unsafe { configuration.preferences().setShouldPrintBackgrounds(true) };
    let (window, view) = offscreen(&configuration, NSSize::new(width, 1000.0), main);
    let id = job.id;
    let delegate = Delegate::new(main, Printing {
        id,
        paper,
        out: job.out,
        answer: RefCell::new(Some(job.answer)),
        printing: Cell::new(false),
        started: Cell::new(false),
    });
    // SAFETY: the delegate lives in `RUNNING` as long as the view does.
    unsafe { view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    let loading = match &job.source {
        // SAFETY: a string and no base, so the page has no origin to reach.
        Source::Html(html) => unsafe {
            view.loadHTMLString_baseURL(&NSString::from_str(html), None)
        },
        Source::HtmlFile(file) => {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
            // SAFETY: the file alone may be read, nothing beside it.
            unsafe { view.loadFileURL_allowingReadAccessToURL(&url, &url) }
        },
        Source::Url(address) => load(&view, address),
    };
    if loading.is_none() {
        delegate.answer(Err("the page did not start loading".to_owned()));
    }
    RUNNING.with_borrow_mut(|running| {
        running.insert(id, Running {
            window,
            view,
            delegate,
        })
    });
}

/// A configuration for a web page with its script, in a session of its own
/// whose connections all go through the proxy, which reaches the public
/// internet alone (the content rules, `rules` for [`WEB`], are only a
/// first check), and without WebRTC, whose connections would pass it by.
pub(crate) fn web_configuration(
    rules: &WKContentRuleList,
    main: MainThreadMarker,
) -> Result<Retained<WKWebViewConfiguration>, String> {
    let configuration = configuration(rules, true, main);
    // SAFETY: the configuration's own store, before any view takes it.
    let store = unsafe { configuration.websiteDataStore() };
    proxy::proxy().and_then(|proxy| network::through_proxy(&store, &proxy))?;
    without_webrtc(&configuration, main)?;
    Ok(configuration)
}

/// A configuration in a fresh session of its own, with `rules`, running the
/// page's script when `script`.
fn configuration(
    rules: &WKContentRuleList,
    script: bool,
    main: MainThreadMarker,
) -> Retained<WKWebViewConfiguration> {
    // SAFETY: a fresh session and configuration on the main thread, given
    // its store, script setting and rules before any view takes it.
    unsafe {
        let store = WKWebsiteDataStore::nonPersistentDataStore(main);
        let configuration = WKWebViewConfiguration::new(main);
        configuration.setWebsiteDataStore(&store);
        configuration
            .defaultWebpagePreferences()
            .setAllowsContentJavaScript(script);
        configuration
            .userContentController()
            .addContentRuleList(rules);
        configuration
    }
}

/// A view `size` big with `configuration`, in a borderless window far off
/// any screen, never shown, which it lays out in. The window is kept (not
/// released) when closed, as its caller holds it.
pub(crate) fn offscreen(
    configuration: &WKWebViewConfiguration,
    size: NSSize,
    main: MainThreadMarker,
) -> (Retained<NSWindow>, Retained<WKWebView>) {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), size);
    // SAFETY: a fresh view with the configuration given.
    let view = unsafe {
        WKWebView::initWithFrame_configuration(WKWebView::alloc(main), frame, configuration)
    };
    let place = NSRect::new(NSPoint::new(-30_000.0, -30_000.0), size);
    // SAFETY: a fresh borderless window, kept when closed.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main),
            place,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setContentView(Some(&view));
    (window, view)
}

/// Starts loading the web page at `address` in `view`; `None` when it is
/// no address or did not start.
pub(crate) fn load(view: &WKWebView, address: &str) -> Option<Retained<WKNavigation>> {
    NSURL::URLWithString(&NSString::from_str(address)).and_then(|url| {
        // SAFETY: a request for a checked web address.
        unsafe { view.loadRequest(&NSURLRequest::requestWithURL(&url)) }
    })
}

/// Takes WebRTC from a web page: its connections are its own, not the
/// session's, so they would pass the proxy by. WebKit's switch, which
/// takes it from every frame, the page's own included, is required; the
/// page's constructors are also removed in every frame before its script
/// runs, should a frame escape it.
fn without_webrtc(
    configuration: &WKWebViewConfiguration,
    main: MainThreadMarker,
) -> Result<(), String> {
    const SCRIPT: &str = "for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', \
                          'RTCDataChannel', 'RTCRtpSender', 'RTCRtpReceiver', \
                          'RTCRtpTransceiver', 'RTCIceCandidate', 'RTCIceTransport', \
                          'RTCSessionDescription']) { try { delete window[name]; } catch {} }";
    // SAFETY: the configuration's own preferences, asked whether they
    // answer WebKit's switch before it is called with a flag.
    unsafe {
        let preferences = configuration.preferences();
        let switchable: bool =
            msg_send![&*preferences, respondsToSelector: sel!(_setPeerConnectionEnabled:)];
        if !switchable {
            return Err("this system's WebKit cannot turn WebRTC off for a web page".to_owned());
        }
        let () = msg_send![&*preferences, _setPeerConnectionEnabled: false];
        let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
            WKUserScript::alloc(main),
            &NSString::from_str(SCRIPT),
            WKUserScriptInjectionTime::AtDocumentStart,
            false,
        );
        configuration.userContentController().addUserScript(&script);
    }
    Ok(())
}

/// What the delegate prints, and to whom it answers.
struct Printing {
    id: u64,
    /// The paper; `None` reads the page's `@page` first (`paper = "css"`).
    paper: Option<NSSize>,
    out: PathBuf,
    answer: RefCell<Option<oneshot::Sender<Result<(), String>>>>,
    /// A print operation is running: AppKit holds this delegate, unretained,
    /// until it calls `printed`.
    printing: Cell<bool>,
    /// The page finished loading and is being printed (or, for `css`, read
    /// first): a load after that prints nothing more.
    started: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the delegate
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = objc2::MainThreadOnly]
    #[name = "MoonframePdfDelegate"]
    #[ivars = Printing]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, view: &WKWebView, _navigation: Option<&WKNavigation>) {
            // A page that goes on to another (a redirect from script, or a
            // reload) is printed once, as it first finished.
            if self.ivars().started.replace(true) || self.ivars().answer.borrow().is_none() {
                return;
            }
            let printed = match self.ivars().paper {
                Some(paper) => self.print(view, paper, [MARGIN; 4]),
                None => self.print_as_css_asks(view),
            };
            if let Err(problem) = printed {
                self.answer(Err(problem));
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            if self.ivars().started.get() {
                return;
            }
            self.answer(Err(format!("the page did not load: {}", error.localizedDescription())));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_early(
            &self,
            _view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if self.ivars().started.get() {
                return;
            }
            self.answer(Err(format!("the page did not load: {}", error.localizedDescription())));
        }
    }

    impl Delegate {
        /// The print operation is over.
        #[unsafe(method(printOperationDidRun:success:contextInfo:))]
        fn printed(&self, _operation: &NSPrintOperation, success: Bool, _context: *mut c_void) {
            self.ivars().printing.set(false);
            let out = &self.ivars().out;
            self.answer(if success.as_bool() && out.is_file() {
                Ok(())
            } else {
                Err("WebKit did not print the page".to_owned())
            });
        }
    }
);

impl Delegate {
    fn new(main: MainThreadMarker, printing: Printing) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(printing);
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// Answers once; later answers (a failure after a print) are dropped.
    fn answer(&self, result: Result<(), String>) {
        if let Some(answer) = self.ivars().answer.borrow_mut().take() {
            let _ = answer.send(result);
        }
    }

    /// Reads the loaded page's `@page` rule, in a world of the app's own (the
    /// page's script may be off), then prints on the paper and margins it
    /// asks, the system's paper and half-inch margins where it says none.
    fn print_as_css_asks(&self, view: &WKWebView) -> Result<(), String> {
        let main = MainThreadMarker::from(self);
        let delegate = self.retain();
        let page = view.retain();
        let done = RcBlock::new(move |result: *mut AnyObject, _error: *mut NSError| {
            // SAFETY: WebKit passes the script's value, or null.
            let json = unsafe { result.as_ref() }
                .and_then(|value| value.downcast_ref::<NSString>())
                .map(ToString::to_string)
                .unwrap_or_default();
            // Answered meanwhile (the load failed, or the PDF was given up).
            if delegate.ivars().answer.borrow().is_none() {
                return;
            }
            let asked = super::page_size::read(&json);
            let fallback = system_paper();
            let (width, height) = asked.paper((fallback.width, fallback.height));
            let margins = asked.margins.map(|margin| margin.unwrap_or(MARGIN));
            // The page laid out again for the paper's width, as it prints.
            let mut frame = page.frame();
            frame.size.width = (width - margins[1] - margins[3]).max(100.0);
            page.setFrame(frame);
            if let Err(problem) = delegate.print(&page, NSSize::new(width, height), margins) {
                delegate.answer(Err(problem));
            }
        });
        // SAFETY: a script string, the main frame, a world of WebKit's own
        // for scripts the app runs, and a block WebKit calls once on the
        // main thread.
        unsafe {
            view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(super::page_size::SCRIPT),
                None,
                &WKContentWorld::defaultClientWorld(main),
                Some(&done),
            );
        }
        Ok(())
    }

    /// Prints the loaded page to the PDF file on `paper`, with `margins`
    /// (top, right, bottom, left), in its window, without a panel;
    /// `printed` hears how it went.
    fn print(&self, view: &WKWebView, paper: NSSize, margins: [f64; 4]) -> Result<(), String> {
        let printing = self.ivars();
        let window = RUNNING
            .with_borrow(|running| {
                running
                    .get(&printing.id)
                    .map(|running| running.window.clone())
            })
            .ok_or("the PDF was given up")?;
        // SAFETY: `copy` of the shared print info gives a print info of
        // our own, its settings changed below before any operation runs.
        let info: Retained<NSPrintInfo> =
            unsafe { msg_send![&*NSPrintInfo::sharedPrintInfo(), copy] };
        info.setPaperSize(paper);
        let [top, right, bottom, left] = margins;
        info.setTopMargin(top);
        info.setRightMargin(right);
        info.setBottomMargin(bottom);
        info.setLeftMargin(left);
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
        info.setHorizontallyCentered(false);
        info.setVerticallyCentered(false);
        let url = NSURL::fileURLWithPath(&NSString::from_str(&printing.out.to_string_lossy()));
        // SAFETY: AppKit's own keys and values, a URL where it wants one.
        unsafe {
            info.setJobDisposition(NSPrintSaveJob);
            info.dictionary()
                .setObject_forKey(&url, ProtocolObject::from_ref(NSPrintJobSavingURL));
        }
        // SAFETY: WKWebView's print operation (macOS 11), for its page.
        let operation: Option<Retained<NSPrintOperation>> =
            unsafe { msg_send![view, printOperationWithPrintInfo: &*info] };
        let operation = operation.ok_or("WebKit has no print operation")?;
        operation.setShowsPrintPanel(false);
        operation.setShowsProgressPanel(false);
        // WebKit's print view has no size until given one.
        if let Some(printed) = operation.view() {
            printed.setFrame(view.bounds());
        }
        let delegate: &AnyObject = self;
        printing.printing.set(true);
        // SAFETY: the window holds the view; the delegate answers the
        // selector, with the operation, a flag and the null context, and
        // `finish` keeps it until then.
        unsafe {
            operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                &window,
                Some(delegate),
                Some(sel!(printOperationDidRun:success:contextInfo:)),
                std::ptr::null_mut(),
            );
        }
        Ok(())
    }
}
