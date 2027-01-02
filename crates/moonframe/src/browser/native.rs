//! The platform's web view for a page: built as a child of the window, then
//! moved and shown where the element laid out.
//!
//! - **macOS:** a `WKWebView` attached through GPUI's `NativeView`, which
//!   composites it beneath the window's drawing and clips it to the layout,
//!   so popovers, toasts and dialogs paint over the page.
//! - **Windows:** a WebView2 child window. WebView2 builds through callbacks
//!   that wry waits for in a nested message pump, which must not run while
//!   GPUI holds the App, so the page is built in a foreground task.
//! - **Elsewhere:** nothing. wry has no working GPUI child-view backend on
//!   Linux yet, so the element shows its address and opens it in the system
//!   browser instead.

#[cfg(all(feature = "browser", any(target_os = "macos", windows)))]
pub(crate) use platform::*;
#[cfg(not(all(feature = "browser", any(target_os = "macos", windows))))]
pub(crate) use unsupported::*;

#[cfg(all(feature = "browser", any(target_os = "macos", windows)))]
mod platform {
    use {
        super::super::{Build, Control, Event, Outbox, Page, Serve, folder, sealed},
        gpui_kit::{App, Bounds, NativeView, Pixels, Window},
        moonframe_core::is_web_url,
        std::{
            borrow::Cow,
            cell::Cell,
            rc::Rc,
            sync::{
                Arc,
                atomic::{AtomicBool, AtomicUsize, Ordering},
                mpsc::{self, TrySendError},
            },
        },
        wry::{NewWindowResponse, PageLoadEvent, Rect, RequestAsyncResponder, WebViewBuilder},
    };

    #[cfg(target_os = "macos")]
    use super::super::profile::{Store, kept};

    /// This platform shows pages.
    pub(crate) const SUPPORTED: bool = true;

    pub(crate) struct Native {
        /// Dropped before `view` so GPUI detaches its container and returns
        /// first responder before wry tears the WKWebView down.
        /// `None` only between two windows (see `leave`).
        #[cfg(target_os = "macos")]
        native_view: std::cell::RefCell<Option<NativeView>>,
        #[cfg(target_os = "macos")]
        pub(in crate::browser) shared: super::super::shared::Shared,
        view: wry::WebView,
        #[cfg(windows)]
        shown: Cell<bool>,
        /// Where it was last put, whole and as much as shows.
        #[cfg(windows)]
        placed: Cell<Option<(Bounds<Pixels>, Bounds<Pixels>)>>,
        zoom: Cell<f32>,
    }

    /// The page as the user may take it: web addresses, file addresses
    /// while the page shows a file (`local`, so a web page cannot reach the
    /// machine's files), and the blank and inline documents pages make.
    /// Anything else, such as `mailto:` or an app's own scheme, stays
    /// unopened rather than reaching the OS.
    fn navigable(url: &str, local: bool) -> bool {
        if moonframe_core::is_file_url(url) {
            return local && is_web_url(url);
        }
        url == "about:blank"
            || url.starts_with("about:srcdoc")
            || url.starts_with("blob:")
            || is_web_url(url)
    }

    /// The builder for a page going to `url`, reporting to `outbox`; `local`
    /// says whether the page shows a file, and `left` hears it show another
    /// document.
    fn builder(
        url: String,
        outbox: Outbox,
        local: Arc<AtomicBool>,
        popups: super::super::popups::Popups,
        left: impl Fn(&str) + 'static,
    ) -> WebViewBuilder<'static> {
        let (title, load, open) = (outbox.clone(), outbox.clone(), outbox);
        let (opens, loaded) = (popups.clone(), popups);
        WebViewBuilder::new()
            .with_url(url)
            // Built hidden and unfocused: it shows where the layout puts it,
            // and takes keys once clicked.
            .with_visible(false)
            .with_focused(false)
            .with_bounds(Rect::default())
            .with_navigation_handler(move |url| navigable(&url, local.load(Ordering::Relaxed)))
            .with_new_window_req_handler(move |url, features| {
                // A sign-in popup onto a host the element lists.
                #[cfg(target_os = "macos")]
                if opens.opens(&url, features.size.is_some())
                    && let Some(webview) = super::super::popups::macos::popup(&features, opens.clone())
                {
                    return NewWindowResponse::Create { webview };
                }
                #[cfg(not(target_os = "macos"))]
                let _ = (&opens, features);
                open.report(Event::Open(url));
                NewWindowResponse::Deny
            })
            // Nothing a page offers is saved to disk.
            .with_download_started_handler(|_, _| false)
            .with_document_title_changed_handler(move |text| title.report(Event::Title(text)))
            .with_on_page_load_handler(move |event, url| {
                // The page's own host, once its document commits: wry's
                // `Started` comes from WebKit's `didCommitNavigation` and
                // WebView2's `ContentLoading`, both after the commit, with
                // the committed address; never one a failed navigation
                // only started towards.
                loaded.page_at(&url);
                // At once, not as a report: what is asked of the page before
                // the app hears of it is asked of the new document.
                if matches!(event, PageLoadEvent::Started) {
                    left(&url);
                }
                load.report(match event {
                    PageLoadEvent::Started => Event::Started(url),
                    PageLoadEvent::Finished => Event::Finished(url),
                });
            })
    }

    /// The builder for a `ui.document`'s page, reporting to `outbox`: its
    /// scripts off but the host's, a session that keeps nothing, and no
    /// navigation but the document's own load. It loads the document once
    /// sealed ([`seal`]).
    fn sealed_builder(outbox: Outbox) -> WebViewBuilder<'static> {
        let (load, reports) = (outbox.clone(), outbox);
        WebViewBuilder::new()
            .with_visible(false)
            .with_focused(false)
            .with_bounds(Rect::default())
            .with_javascript_disabled()
            .with_incognito(true)
            .with_initialization_script_for_main_only(sealed::SCRIPT, true)
            .with_ipc_handler(move |request| {
                if let Some(reported) = sealed::read(request.body()) {
                    reports.report(Event::Document(reported));
                }
            })
            .with_navigation_handler(|url| url == sealed::BLANK)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, PageLoadEvent::Finished) {
                    load.report(Event::Finished(url));
                }
            })
    }

    /// Maximum queued custom-protocol requests per folder view before excess
    /// requests are shed with `429 Too Many Requests`.
    const MAX_PENDING_REQUESTS: usize = 32;
    /// Maximum response bytes in flight waiting to be delivered to the web view
    /// per folder app.
    const MAX_IN_FLIGHT_BYTES: usize = 64 * 1024 * 1024;

    /// Releases reserved in-flight response bytes once delivery completes or is
    /// dropped.
    struct ByteBudget {
        bytes: usize,
        in_flight: Arc<AtomicUsize>,
    }

    impl Drop for ByteBudget {
        fn drop(&mut self) {
            self.in_flight.fetch_sub(self.bytes, Ordering::AcqRel);
        }
    }

    fn folder_response(answer: folder::Answer) -> wry::http::Response<Cow<'static, [u8]>> {
        let mut response = wry::http::Response::builder()
            .status(answer.status)
            .header("Content-Type", answer.mime);
        for (name, value) in folder::headers() {
            response = response.header(name, value);
        }
        response
            .body(Cow::Owned(answer.body))
            .unwrap_or_else(|_| wry::http::Response::new(Cow::Owned(Vec::new())))
    }

    fn deliver_folder_response(
        responder: RequestAsyncResponder,
        answer: folder::Answer,
        in_flight: &Arc<AtomicUsize>,
    ) {
        let bytes = answer.body.len();
        in_flight.fetch_add(bytes, Ordering::AcqRel);
        let budget = ByteBudget {
            bytes,
            in_flight: in_flight.clone(),
        };
        let response = folder_response(answer);
        #[cfg(target_os = "macos")]
        dispatch2::DispatchQueue::main().exec_async(move || {
            responder.respond(response);
            drop(budget);
        });
        #[cfg(windows)]
        {
            responder.respond(response);
            drop(budget);
        }
    }

    /// The builder for a folder app ([`folder`]), reporting to `outbox`: its
    /// pages answered from its folder off the main thread under the folder
    /// policy once the runtime opaque-origin probe passes, a session that keeps
    /// nothing, the host's storage standing in, and no navigation out of the
    /// folder.
    fn folder_builder(serve: Serve, outbox: Outbox) -> WebViewBuilder<'static> {
        let Serve { root, keeper, gate } = serve;
        let reports = keeper.clone();
        let (gate_ipc, gate_title) = (gate.clone(), gate.clone());
        let (title, load, probe_outbox) = (outbox.clone(), outbox.clone(), outbox);
        let (requests_tx, requests_rx) =
            mpsc::sync_channel::<(String, String, RequestAsyncResponder)>(MAX_PENDING_REQUESTS);
        let in_flight = Arc::new(AtomicUsize::new(0));
        let requests = std::thread::Builder::new()
            .name("folder-app-files".to_owned())
            .spawn(move || {
                while let Ok((method, path, responder)) = requests_rx.recv() {
                    if in_flight.load(Ordering::Acquire) >= MAX_IN_FLIGHT_BYTES {
                        deliver_folder_response(
                            responder,
                            folder::Answer {
                                status: 429,
                                mime: "text/plain",
                                body: Vec::new(),
                            },
                            &in_flight,
                        );
                        continue;
                    }
                    let root = root.lock().map(|root| root.clone()).unwrap_or_default();
                    let answer = gate.serve(&root, &keeper, &method, &path);
                    deliver_folder_response(responder, answer, &in_flight);
                }
            })
            .map(|_| requests_tx)
            .map_err(|error| tracing::warn!("folder app files: {error}"))
            .ok();
        WebViewBuilder::new()
            .with_url(folder::probe_url())
            .with_visible(false)
            .with_focused(false)
            .with_bounds(Rect::default())
            .with_incognito(true)
            .with_initialization_script_for_main_only(folder::storage::script(), true)
            .with_asynchronous_custom_protocol(
                folder::SCHEME.to_owned(),
                move |_, request, responder| {
                    let method = request.method().as_str().to_owned();
                    let path = request.uri().path().to_owned();
                    let Some(tx) = &requests else {
                        responder.respond(folder_response(folder::Answer {
                            status: 503,
                            mime: "text/plain",
                            body: Vec::new(),
                        }));
                        return;
                    };
                    if let Err(
                        TrySendError::Full((_, _, responder))
                        | TrySendError::Disconnected((_, _, responder)),
                    ) = tx.try_send((method, path, responder))
                    {
                        responder.respond(folder_response(folder::Answer {
                            status: 429,
                            mime: "text/plain",
                            body: Vec::new(),
                        }));
                    }
                },
            )
            // Probe messages are short-circuited by prefix; storage reports are
            // only swapped in, read and saved off this turn.
            .with_ipc_handler(move |request| {
                let body = request.into_body();
                match folder::storage::probe(&body) {
                    Some(folder::storage::Probe::Opaque) => {
                        if gate_ipc.verify() {
                            probe_outbox.control(Control::Verified);
                        }
                    },
                    Some(folder::storage::Probe::Unboxed(origin)) => {
                        let reason =
                            format!("folder app did not run in an opaque origin ({origin})");
                        if gate_ipc.refuse(&reason) {
                            probe_outbox.control(Control::Failed(reason));
                        }
                    },
                    None => reports.report(body),
                }
            })
            .with_navigation_handler(|url: String| folder::navigable(&url))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            // Downloads require explicit confirmation via the host's Save panel.
            .with_download_started_handler(|_, destination| confirm_download(destination))
            .with_document_title_changed_handler(move |text| {
                if gate_title.verified() {
                    title.report(Event::Title(text));
                }
            })
            .with_on_page_load_handler(move |event, url| {
                if folder::is_probe(&url) {
                    return;
                }
                load.report(match event {
                    PageLoadEvent::Started => Event::Started(url),
                    PageLoadEvent::Finished => Event::Finished(url),
                });
            })
    }

    pub(crate) fn confirm_download(destination: &mut std::path::PathBuf) -> bool {
        #[cfg(target_os = "macos")]
        {
            macos::confirm_download(destination)
        }
        #[cfg(windows)]
        {
            windows::confirm_download(destination)
        }
    }

    /// Builds `page`'s view on a later turn, outside this frame, and hands it
    /// to the page; the window draws again to place it.
    pub(crate) fn start(
        page: Rc<Page>,
        build: Build,
        outbox: Outbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let sealed = matches!(build, Build::Sealed);
        let web = matches!(build, Build::Web { .. });
        // A web page loads once the sign-ins kept from the last launch are
        // back in the store it shares; the others share none.
        #[cfg(target_os = "macos")]
        let shares = matches!(&build, Build::Web { store, .. } if store.shared());
        #[cfg(target_os = "macos")]
        let restored =
            shares.then(|| super::super::kept_cookies::restored(cx.background_executor()));
        #[cfg(target_os = "macos")]
        let (shared, mut profile) = (super::super::shared::Shared::default(), None);
        let builder = match build {
            Build::Sealed => sealed_builder(outbox),
            #[cfg(target_os = "macos")]
            Build::Web {
                url,
                local,
                popups,
                store,
                kept,
            } => {
                profile = Some(kept::written_down(store, kept, cx.background_executor()));
                builder(url, outbox, local, popups, shared.leaving())
            },
            #[cfg(windows)]
            Build::Web {
                url,
                local,
                popups,
                store,
            } => store.apply(builder(url, outbox, local, popups, |_| {})),
            Build::Folder(serve) => folder_builder(serve, outbox),
        };
        window
            .spawn(cx, async move |cx| {
                #[cfg(target_os = "macos")]
                if let Some(restored) = restored {
                    restored.await;
                }
                #[cfg(target_os = "macos")]
                let (builder, fleeting) = match profile {
                    Some(profile) => {
                        let store = profile.await;
                        (store.apply(builder), store == Store::Fleeting)
                    },
                    None => (builder, false),
                };
                #[cfg(target_os = "macos")]
                let _ = cx.update(|window, cx| {
                    let built = macos::build(builder, window, cx);
                    page.built(built.map(|mut native| {
                        native.shared = shared;
                        if fleeting {
                            kept::is_fleeting(&native.web_view());
                        }
                        native
                    }));
                    if sealed {
                        macos::seal(page.clone());
                    }
                    if web {
                        crate::browser::blocking::settle(&page);
                    }
                    page.arrived(window, cx);
                });
                #[cfg(windows)]
                {
                    let parent = match cx.update(|window, _| windows::parent(window)) {
                        Ok(parent) => parent,
                        Err(_) => return,
                    };
                    let built = match parent {
                        Ok(parent) => builder
                            .build_as_child_async(&parent)
                            .await
                            .map_err(|error| error.to_string())
                            .map(Native::new),
                        Err(error) => Err(error),
                    };
                    let _ = cx.update(|window, cx| {
                        page.built(built);
                        // WebView2 has no content rules: the document's
                        // policy and the refused navigations hold it.
                        if sealed {
                            page.sealed();
                        }
                        // Blocking is macOS's so far: this settles nothing.
                        if web {
                            crate::browser::blocking::settle(&page);
                        }
                        page.arrived(window, cx);
                    });
                }
            })
            .detach();
    }

    impl Native {
        /// Builds a view of the host's own, as `builder` says.
        #[cfg(all(feature = "web-view", target_os = "macos"))]
        pub(crate) fn build(
            builder: WebViewBuilder<'static>,
            window: &mut Window,
            cx: &mut App,
        ) -> Result<Native, String> {
            macos::build(builder, window, cx)
        }

        /// Apply the document network rules before any MCP resource runs.
        #[cfg(all(feature = "web-view", feature = "mcp-servers", target_os = "macos"))]
        pub(crate) fn seal_app(self, ready: impl FnOnce(Result<Native, String>) + 'static) {
            macos::seal_native(self, ready);
        }

        /// Builds and seals a standalone warm `WKWebView` document host on
        /// macOS, invoking `on_ready` on the main thread once content rules
        /// are installed. `on_finish` fires whenever a load finishes, and
        /// `on_link` receives external links clicked inside the sealed page.
        #[cfg(target_os = "macos")]
        pub(crate) fn build_warm_sealed(
            on_finish: impl Fn() + Send + Sync + 'static,
            on_link: impl Fn(String) + Send + Sync + 'static,
            on_ready: impl FnOnce(Result<Native, String>) + 'static,
            window: &mut Window,
            cx: &mut App,
        ) {
            let builder = WebViewBuilder::new()
                .with_visible(false)
                .with_focused(false)
                .with_bounds(Rect::default())
                .with_javascript_disabled()
                .with_incognito(true)
                .with_initialization_script_for_main_only(sealed::SCRIPT, true)
                .with_ipc_handler(move |request| {
                    if let Some(sealed::Reported::Link { url, .. }) = sealed::read(request.body()) {
                        on_link(url);
                    }
                })
                .with_navigation_handler(|url| url == sealed::BLANK)
                .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                .with_download_started_handler(|_, _| false)
                .with_on_page_load_handler(move |event, _| {
                    if matches!(event, PageLoadEvent::Finished) {
                        on_finish();
                    }
                });
            let built = match macos::build(builder, window, cx) {
                Ok(native) => native,
                Err(error) => {
                    on_ready(Err(error));
                    return;
                },
            };
            macos::seal_native(built, on_ready);
        }

        /// The GPUI `NativeView` hosting this page, on macOS.
        pub(crate) fn native_view(&self) -> Option<NativeView> {
            #[cfg(target_os = "macos")]
            return self.native_view.borrow().clone();
            #[cfg(not(target_os = "macos"))]
            None
        }

        /// Takes the page out of the window it is in, which is closing. Does
        /// nothing on Windows, where the page closes with it: it is built
        /// again where it is drawn next.
        pub(crate) fn leave(&mut self) {
            #[cfg(target_os = "macos")]
            {
                *self.native_view.get_mut() = None;
            }
        }

        /// [`leave`](Self::leave), while a frame may still hold the page.
        #[cfg(all(feature = "web-view", target_os = "macos"))]
        pub(crate) fn detach(&self) {
            let place = self.native_view.take();
            drop(place);
        }

        /// Takes the page, as it is, from the window it is in to `window`.
        /// On an error it is in neither, and has to be built again.
        pub(crate) fn carry(&mut self, window: &mut Window, cx: &mut App) -> Result<(), String> {
            #[cfg(target_os = "macos")]
            {
                // Its place in the window it leaves goes first: GPUI takes a
                // view that is in no other hierarchy.
                self.leave();
                *self.native_view.get_mut() = Some(macos::attach(&self.view, window, cx)?);
            }
            #[cfg(windows)]
            {
                use wry::WebViewExtWindows as _;
                let _ = cx;
                self.hide();
                self.view
                    .reparent(windows::parent(window)?.hwnd())
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        }

        /// The page's WebKit view.
        #[cfg(target_os = "macos")]
        pub(crate) fn web_view(&self) -> objc2::rc::Retained<objc2_web_kit::WKWebView> {
            use wry::WebViewExtMacOS as _;
            objc2::rc::Retained::into_super(self.view.webview())
        }

        /// Whether the page is on no screen: hidden, or in no window.
        #[cfg(all(feature = "web-view", target_os = "macos"))]
        pub(crate) fn hidden(&self) -> bool {
            let view = self.web_view();
            view.window().is_none() || view.isHiddenOrHasHiddenAncestor()
        }

        pub(crate) fn load(&self, url: &str) {
            if let Err(error) = self.view.load_url(url) {
                tracing::debug!(%error, "browser navigation failed");
            }
        }

        pub(crate) fn reload(&self) {
            if let Err(error) = self.view.reload() {
                tracing::debug!(%error, "browser reload failed");
            }
        }

        /// Runs one of the host's own scripts, never one a mod wrote.
        pub(crate) fn script(&self, script: &'static str) {
            if let Err(error) = self.view.evaluate_script(script) {
                tracing::debug!(%error, "browser script failed");
            }
        }

        /// Shows `html`, a sealed document, in place of what it showed.
        pub(crate) fn load_html(&self, html: &str) {
            if let Err(error) = self.view.load_html(html) {
                tracing::debug!(%error, "document load failed");
            }
        }

        /// Calls `function` of the host's document script with `argument`,
        /// data written as JSON, which no mod's text can make code of.
        pub(crate) fn call(&self, function: &'static str, argument: &serde_json::Value) {
            self.call_on("__moonframeDocument", function, argument);
        }

        /// [`call`](Self::call) on `object`, another script of the host's.
        pub(crate) fn call_on(
            &self,
            object: &'static str,
            function: &'static str,
            argument: &serde_json::Value,
        ) {
            let arg = argument
                .to_string()
                .replace('\u{2028}', "\\u2028")
                .replace('\u{2029}', "\\u2029");
            let script = format!("window.{object} && window.{object}.{function}({arg})");
            if let Err(error) = self.view.evaluate_script(&script) {
                tracing::debug!(%error, "document call failed");
            }
        }

        /// Looks dark or light, as the app does: what `color-scheme` and a
        /// page's `prefers-color-scheme` follow.
        pub(crate) fn set_dark(&self, dark: bool) {
            #[cfg(target_os = "macos")]
            macos::appearance(&self.view, dark);
            #[cfg(windows)]
            {
                use wry::WebViewExtWindows as _;
                let theme = if dark {
                    wry::Theme::Dark
                } else {
                    wry::Theme::Light
                };
                if let Err(error) = self.view.set_theme(theme) {
                    tracing::debug!(%error, "document theme failed");
                }
            }
        }

        /// Where the page is now.
        pub(crate) fn url(&self) -> Option<String> {
            self.view.url().ok()
        }

        /// Whether the page can go back, and forward; None where the
        /// platform can't say.
        pub(crate) fn history(&self) -> Option<(bool, bool)> {
            #[cfg(target_os = "macos")]
            return Some(macos::history(&self.view));
            #[cfg(windows)]
            None
        }

        /// Draws the page at `factor`; only a change reaches the platform.
        pub(crate) fn zoom(&self, factor: f32) {
            if self.zoom.get() == factor {
                return;
            }
            match self.view.zoom(f64::from(factor)) {
                Ok(()) => self.zoom.set(factor),
                Err(error) => tracing::debug!(%error, "browser zoom failed"),
            }
        }

        pub(crate) fn show(&self) {
            #[cfg(windows)]
            if !self.shown.replace(true) {
                let _ = self.view.set_visible(true);
            }
        }

        /// Hides the page, first taking the keyboard back from it: a hidden
        /// view would go on taking keys.
        pub(crate) fn hide(&self) {
            #[cfg(windows)]
            if self.shown.replace(false) {
                self.blur();
                let _ = self.view.set_visible(false);
                self.placed.set(None);
            }
        }

        /// Hands the keyboard back to the window, if the page holds it.
        pub(crate) fn blur(&self) {
            if self.holds_keyboard() {
                let _ = self.view.focus_parent();
            }
        }

        fn holds_keyboard(&self) -> bool {
            #[cfg(target_os = "macos")]
            return macos::holds_keyboard(&self.view);
            // Windows moves its focus to the parent itself when asked.
            #[cfg(windows)]
            true
        }

        /// Puts the page at `bounds`, showing only `visible` of it, both in
        /// the window's points.
        pub(crate) fn place(&self, bounds: Bounds<Pixels>, visible: Bounds<Pixels>) {
            #[cfg(windows)]
            {
                use wry::dpi::{LogicalPosition, LogicalSize};
                if self.placed.replace(Some((bounds, visible))) == Some((bounds, visible)) {
                    return;
                }
                let _ = self.view.set_bounds(Rect {
                    position: LogicalPosition::new(
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                    )
                    .into(),
                    size: LogicalSize::new(
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    )
                    .into(),
                });
            }
            #[cfg(not(windows))]
            let _ = (bounds, visible);
        }
    }

    impl Drop for Native {
        fn drop(&mut self) {
            self.hide();
        }
    }

    #[cfg(target_os = "macos")]
    #[allow(
        unsafe_code,
        reason = "attaching WKWebView to GPUI NativeView; see SAFETY"
    )]
    mod macos {
        use {
            super::Native,
            gpui_kit::{App, NativeView, Window, component::ActiveTheme as _},
            objc2::{MainThreadMarker, rc::Retained},
            objc2_app_kit::{NSApplication, NSModalResponseOK, NSSavePanel, NSView},
            objc2_foundation::{NSString, NSURL},
            std::{cell::Cell, path::PathBuf, ptr::NonNull},
            wry::{WebViewExtMacOS as _, raw_window_handle::HasWindowHandle},
        };

        /// Builds the page and attaches its `WKWebView` through GPUI's
        /// `NativeView` so GPUI composites it beneath overlays and clips it to
        /// the layout.
        pub(super) fn build(
            builder: wry::WebViewBuilder<'static>,
            window: &mut Window,
            cx: &mut App,
        ) -> Result<Native, String> {
            let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
            // Window has an inherent `window_handle` of its own.
            let handle =
                HasWindowHandle::window_handle(window).map_err(|error| error.to_string())?;
            // wry brings the app to the front as it builds a page; one
            // running in the background (`--background`) stays there.
            let app = NSApplication::sharedApplication(mtm);
            let active = app.isActive();
            let built = builder.build_as_child(&handle);
            if !active {
                app.deactivate();
            }
            let view = built.map_err(|error| error.to_string())?;
            // GPUI's NativeView hides and shows its own container view, so the
            // WKWebView inside it stays unhidden.
            let _ = view.set_visible(true);
            let native_view = attach(&view, window, cx)?;
            super::super::super::keys::install();
            Ok(Native {
                native_view: std::cell::RefCell::new(Some(native_view)),
                shared: super::super::super::shared::Shared::default(),
                view,
                zoom: Cell::new(1.0),
            })
        }

        /// Puts `view` in `window` as a GPUI `NativeView`, out of whatever
        /// it was in.
        pub(super) fn attach(
            view: &wry::WebView,
            window: &mut Window,
            cx: &mut App,
        ) -> Result<NativeView, String> {
            let page: Retained<NSView> = Retained::into_super(Retained::into_super(view.webview()));
            page.removeFromSuperview();
            let ptr = NonNull::from(&*page).cast();
            // SAFETY: `page` is a live `NSView` detached from its superview
            // above, retained by GPUI until `native_view` drops before `view`.
            let native_view =
                unsafe { NativeView::new(ptr, window, cx) }.map_err(|error| error.to_string())?;
            native_view.set_background(cx.theme().background, cx);
            Ok(native_view)
        }

        /// Gives `page`'s view WebKit's content rules for a document, which
        /// block every load but `about:` and `data:`, then lets it load. A
        /// view the rules cannot reach shows nothing.
        pub(super) fn seal(page: std::rc::Rc<super::super::super::Page>) {
            let Some(main) = MainThreadMarker::new() else {
                return;
            };
            crate::pdf::macos::with_rules(0, main, move |rules| {
                let rules = match rules {
                    Ok(rules) => rules,
                    Err(error) => {
                        tracing::warn!("document: {error}");
                        return;
                    },
                };
                let sealed = page.native.borrow().as_ref().is_some_and(|native| {
                    let view: Retained<objc2_web_kit::WKWebView> =
                        Retained::into_super(native.view.webview());
                    // SAFETY: the view's own content controller, shared by its
                    // configuration's copies, on the main thread.
                    unsafe {
                        view.configuration()
                            .userContentController()
                            .addContentRuleList(&rules);
                    }
                    true
                });
                if sealed {
                    page.sealed();
                }
            });
        }

        /// Installs WebKit's sealed document content rules on a standalone
        /// [`Native`] view before handing it to `on_ready`.
        pub(super) fn seal_native(
            native: Native,
            on_ready: impl FnOnce(Result<Native, String>) + 'static,
        ) {
            let Some(main) = MainThreadMarker::new() else {
                on_ready(Err("not on the main thread".to_owned()));
                return;
            };
            let mut native = Some(native);
            let mut on_ready = Some(on_ready);
            crate::pdf::macos::with_rules(0, main, move |rules| {
                let Some(callback) = on_ready.take() else {
                    return;
                };
                let Some(built) = native.take() else {
                    return;
                };
                match rules {
                    Ok(rules) => {
                        let view: Retained<objc2_web_kit::WKWebView> =
                            Retained::into_super(built.view.webview());
                        // SAFETY: the view's own content controller, on the main thread.
                        unsafe {
                            view.configuration()
                                .userContentController()
                                .addContentRuleList(&rules);
                        }
                        callback(Ok(built));
                    },
                    Err(error) => callback(Err(error)),
                }
            });
        }

        /// Gives the page the dark or the light look.
        pub(super) fn appearance(view: &wry::WebView, dark: bool) {
            use objc2_app_kit::{
                NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameAqua,
                NSAppearanceNameDarkAqua,
            };
            // SAFETY: AppKit's own appearance names.
            let name = unsafe {
                if dark {
                    NSAppearanceNameDarkAqua
                } else {
                    NSAppearanceNameAqua
                }
            };
            let page: Retained<NSView> = Retained::into_super(Retained::into_super(view.webview()));
            page.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
        }

        /// Whether the page can go back, and forward.
        pub(super) fn history(view: &wry::WebView) -> (bool, bool) {
            let page = view.webview();
            // SAFETY: property reads on the page's view, on the main thread.
            unsafe { (page.canGoBack(), page.canGoForward()) }
        }

        /// Whether the page is its window's first responder, which takes keys.
        pub(super) fn holds_keyboard(view: &wry::WebView) -> bool {
            let page: Retained<NSView> = Retained::into_super(Retained::into_super(view.webview()));
            page.window()
                .and_then(|window| window.firstResponder())
                .is_some_and(|responder| std::ptr::addr_eq(&*responder, &*page))
        }

        /// Asks the user where to save a folder app's download: nothing is
        /// written to disk without an explicit confirmation in the system's
        /// Save panel, and background instances refuse downloads outright.
        pub(super) fn confirm_download(destination: &mut PathBuf) -> bool {
            let Some(mtm) = MainThreadMarker::new() else {
                return false;
            };
            if !NSApplication::sharedApplication(mtm).isActive() {
                return false;
            }
            let panel = NSSavePanel::savePanel(mtm);
            if let Some(folder) = destination.parent().and_then(|path| path.to_str()) {
                let dir = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(folder), true);
                panel.setDirectoryURL(Some(&dir));
            }
            if let Some(name) = destination.file_name().and_then(|name| name.to_str()) {
                panel.setNameFieldStringValue(&NSString::from_str(name));
            }
            if panel.runModal() != NSModalResponseOK {
                return false;
            }
            let Some(chosen) = panel.URL().and_then(|url| url.path()) else {
                return false;
            };
            *destination = PathBuf::from(chosen.to_string());
            true
        }
    }

    #[cfg(windows)]
    #[allow(unsafe_code, reason = "a window handle a future can hold; see SAFETY")]
    mod windows;
}

#[cfg(not(all(feature = "browser", any(target_os = "macos", windows))))]
mod unsupported {
    use {
        super::super::{Build, Outbox, Page},
        gpui_kit::{App, Bounds, Pixels, Window},
        std::rc::Rc,
    };

    /// This platform has no web view; the element offers the system browser.
    pub(crate) const SUPPORTED: bool = false;

    /// Never built.
    pub(crate) enum Native {}

    pub(crate) fn start(page: Rc<Page>, _: Build, _: Outbox, _: &mut Window, _: &mut App) {
        page.built(Err("this platform has no web view".to_owned()));
    }

    impl Native {
        pub(crate) fn native_view(&self) -> Option<gpui_kit::NativeView> {
            None
        }

        pub(crate) fn leave(&mut self) {}

        pub(crate) fn carry(&mut self, _: &mut Window, _: &mut App) -> Result<(), String> {
            Ok(())
        }

        pub(crate) fn load(&self, _: &str) {}

        pub(crate) fn reload(&self) {}

        pub(crate) fn script(&self, _: &'static str) {}

        pub(crate) fn load_html(&self, _: &str) {}

        pub(crate) fn call(&self, _: &'static str, _: &serde_json::Value) {}

        pub(crate) fn set_dark(&self, _: bool) {}

        pub(crate) fn url(&self) -> Option<String> {
            None
        }

        pub(crate) fn history(&self) -> Option<(bool, bool)> {
            None
        }

        pub(crate) fn zoom(&self, _: f32) {}

        pub(crate) fn show(&self) {}

        pub(crate) fn hide(&self) {}

        pub(crate) fn blur(&self) {}

        pub(crate) fn place(&self, _: Bounds<Pixels>, _: Bounds<Pixels>) {}
    }
}
