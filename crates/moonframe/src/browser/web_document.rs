//! A warm, persistent sealed WebView host view backed by an in-memory slot.
//!
//! Host apps write sanitized HTML fragments and CSS into a [`WebDocumentSlot`]
//! without touching disk or passing bodies across the Luau boundary. Once the
//! sealed shell document loads once, every update swaps only the `<style>` (on
//! change) and `document.body.innerHTML` in place, keeping the strict CSP,
//! disabled content JavaScript, ephemeral store, blocked navigations, and macOS
//! content rules active across every message.

use {
    crate::hosted::HostView,
    gpui_kit::*,
    moonframe_core::Data,
    std::{
        cell::{Cell, RefCell},
        sync::{Arc, Mutex},
    },
};

#[cfg(all(feature = "browser", target_os = "macos"))]
use {
    super::native, crate::alerts::Alerts, futures::StreamExt as _,
    gpui_kit::component::ActiveTheme as _, std::rc::Rc,
};

/// One revision's stylesheet and sanitized plain/rich HTML fragments.
#[derive(Clone, Default)]
pub struct WebDocumentPages {
    pub revision: u64,
    pub style: Arc<str>,
    pub plain: Option<Arc<str>>,
    pub rich: Option<Arc<str>>,
}

/// Thread-safe slot carrying sanitized reader fragments directly from a native
/// provider to a [`WebDocumentView`] without crossing Luau or disk.
#[derive(Clone, Default)]
pub struct WebDocumentSlot(Arc<Mutex<WebDocumentPages>>);

impl WebDocumentSlot {
    pub fn replace(&self, pages: WebDocumentPages) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = pages;
    }

    pub fn read(&self, revision: u64, rich: bool) -> Option<(Arc<str>, Arc<str>)> {
        let pages = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pages.revision != revision {
            return None;
        }
        let body = if rich {
            pages.rich.as_ref().or(pages.plain.as_ref())
        } else {
            pages.plain.as_ref()
        }?;
        Some((Arc::clone(&pages.style), Arc::clone(body)))
    }
}

#[cfg(all(feature = "browser", target_os = "macos"))]
const WARM_SHELL: &str = concat!(
    "<!doctype html><html><head><meta charset=\"utf-8\">",
    "<meta data-moonframe http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; ",
    "style-src 'unsafe-inline' data:; img-src data:; font-src data:; media-src data:; ",
    "form-action 'none'; base-uri 'none'\">",
    "<meta data-moonframe http-equiv=\"x-dns-prefetch-control\" content=\"off\">",
    "<meta data-moonframe name=\"color-scheme\" content=\"light dark\">",
    "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
    "<meta name=\"referrer\" content=\"no-referrer\">",
    "<style id=\"__moonframe_style\"></style></head><body></body></html>",
);

/// Persistent sealed WebView `HostView` that swaps sanitized body fragments in
/// place without triggering full `WKWebView` navigations or writing temp files.
pub struct WebDocumentView {
    slot: WebDocumentSlot,
    revision: u64,
    rich: bool,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    native: Option<Rc<native::Native>>,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    failed: Option<String>,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    ready: bool,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    applied: Option<(u64, bool)>,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    applied_style: Option<Arc<str>>,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    applied_dark: Option<bool>,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    alerts: Alerts,
}

impl WebDocumentView {
    pub fn new(
        slot: WebDocumentSlot,
        props: &Data,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (revision, rich) = parse_props(props);
        #[cfg(all(feature = "browser", target_os = "macos"))]
        {
            let (finish_tx, mut finish_rx) = futures::channel::mpsc::unbounded::<()>();
            cx.spawn(async move |this, cx| {
                while finish_rx.next().await.is_some() {
                    let _ = this.update(cx, |view, cx| {
                        view.ready = true;
                        view.sync_content();
                        cx.notify();
                    });
                }
            })
            .detach();
            let (link_tx, mut link_rx) = futures::channel::mpsc::unbounded::<String>();
            cx.spawn(async move |this, cx| {
                while let Some(raw) = link_rx.next().await {
                    let _ = this.update(cx, |view, cx| {
                        if let Some(url) = allowed_external_url(&raw) {
                            if view.alerts.may_open() {
                                cx.open_url(&url);
                            } else {
                                tracing::warn!("web document: link open rate limited");
                            }
                        }
                    });
                }
            })
            .detach();
            let constructing = Rc::new(Cell::new(true));
            let sync_result: Rc<RefCell<Option<Result<native::Native, String>>>> =
                Rc::new(RefCell::new(None));
            let constructing_cb = Rc::clone(&constructing);
            let sync_result_cb = Rc::clone(&sync_result);
            let weak = cx.weak_entity();
            let async_cx = cx.to_async();
            let dark = cx.theme().is_dark();
            native::Native::build_warm_sealed(
                move || {
                    let _ = finish_tx.unbounded_send(());
                },
                move |url| {
                    let _ = link_tx.unbounded_send(url);
                },
                move |built| {
                    route_ready(&constructing_cb, &sync_result_cb, built, move |built| {
                        let _ = weak.update(&mut async_cx.clone(), |view, cx| {
                            view.attach_built(built, dark);
                            cx.notify();
                        });
                    });
                },
                window,
                cx,
            );
            constructing.set(false);
            let mut view = Self {
                slot,
                revision,
                rich,
                native: None,
                failed: None,
                ready: false,
                applied: None,
                applied_style: None,
                applied_dark: None,
                bounds: Rc::new(Cell::new(None)),
                alerts: Alerts::default(),
            };
            if let Some(built) = sync_result.borrow_mut().take() {
                view.attach_built(built, dark);
            }
            view
        }
        #[cfg(not(all(feature = "browser", target_os = "macos")))]
        {
            let _ = (window, cx);
            Self {
                slot,
                revision,
                rich,
            }
        }
    }

    #[cfg(all(feature = "browser", target_os = "macos"))]
    fn attach_built(&mut self, built: Result<native::Native, String>, dark: bool) {
        match built {
            Ok(native) => {
                native.set_dark(dark);
                self.applied_dark = Some(dark);
                native.load_html(WARM_SHELL);
                self.native = Some(Rc::new(native));
            },
            Err(error) => {
                self.failed = Some(error);
            },
        }
    }

    #[cfg(all(feature = "browser", target_os = "macos"))]
    fn sync_content(&mut self) {
        if !self.ready {
            return;
        }
        let Some(native) = &self.native else {
            return;
        };
        let target = (self.revision, self.rich);
        if self.applied == Some(target) {
            return;
        }
        if self.revision == 0 {
            native.call("replace", &serde_json::json!({ "body": "" }));
            self.applied = Some(target);
            return;
        }
        let Some((style, body)) = self.slot.read(self.revision, self.rich) else {
            return;
        };
        let payload = if self.applied_style.as_ref() == Some(&style) {
            serde_json::json!({ "body": body.as_ref() })
        } else {
            self.applied_style = Some(Arc::clone(&style));
            serde_json::json!({ "style": style.as_ref(), "body": body.as_ref() })
        };
        native.call("replace", &payload);
        self.applied = Some(target);
    }
}

/// Routes a `build_warm_sealed` completion: while `WebDocumentView::new` is
/// still running inside `cx.new`, stash the result in `sync_slot` so the
/// constructor attaches it directly instead of calling `weak.update`
/// re-entrantly; once construction finishes, hand it to `async_deliver`.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn route_ready<T>(
    constructing: &Cell<bool>,
    sync_slot: &RefCell<Option<T>>,
    value: T,
    async_deliver: impl FnOnce(T),
) {
    if constructing.get() {
        *sync_slot.borrow_mut() = Some(value);
    } else {
        async_deliver(value);
    }
}

/// Validates a link clicked inside a sealed document before forwarding it to
/// the system browser: only explicit `http`/`https` URLs without embedded
/// credentials, whitespace, or control characters are permitted.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn allowed_external_url(raw: &str) -> Option<String> {
    if !moonframe_core::is_remote_url(raw) {
        return None;
    }
    let parsed = url::Url::parse(raw).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    Some(parsed.into())
}

fn parse_props(props: &Data) -> (u64, bool) {
    let revision = props
        .get("revision")
        .and_then(Data::as_i64)
        .unwrap_or_default()
        .max(0) as u64;
    let rich = props.get("rich").and_then(Data::as_bool) == Some(true);
    (revision, rich)
}

impl HostView for WebDocumentView {
    fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        let (revision, rich) = parse_props(props);
        if self.revision == revision && self.rich == rich {
            return;
        }
        self.revision = revision;
        self.rich = rich;
        #[cfg(all(feature = "browser", target_os = "macos"))]
        self.sync_content();
        cx.notify();
    }
}

impl Render for WebDocumentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(feature = "browser", target_os = "macos"))]
        {
            let dark = cx.theme().is_dark();
            if self.applied_dark != Some(dark)
                && let Some(native) = &self.native
            {
                native.set_dark(dark);
                self.applied_dark = Some(dark);
            }
            self.sync_content();
            if let Some(error) = &self.failed {
                return div()
                    .size_full()
                    .p_4()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("reader unavailable: {error}"))
                    .into_any_element();
            }
            if let Some(native) = &self.native
                && let Some(nv) = native.native_view()
            {
                let bounds_cell = self.bounds.clone();
                let focus_handle = nv.focus_handle(cx);
                let native_for_blur = Rc::clone(native);
                let tracker = canvas(
                    move |bounds, _, _| bounds_cell.set(Some(bounds)),
                    move |bounds, (), window, _| {
                        let focus_handle = focus_handle.clone();
                        let native_for_blur = Rc::clone(&native_for_blur);
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture && !bounds.contains(&event.position)
                            {
                                if focus_handle.is_focused(window) {
                                    window.blur(cx);
                                }
                                native_for_blur.blur();
                            }
                        });
                    },
                )
                .absolute()
                .size_full();
                return div()
                    .size_full()
                    .relative()
                    .child(nv)
                    .child(tracker)
                    .into_any_element();
            }
            let _ = window;
            div().size_full().into_any_element()
        }
        #[cfg(not(all(feature = "browser", target_os = "macos")))]
        {
            let _ = (&self.slot, self.revision, self.rich, window, cx);
            div().size_full().into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::{WebDocumentPages, WebDocumentSlot, allowed_external_url, route_ready},
        std::{
            cell::{Cell, RefCell},
            sync::Arc,
        },
    };

    #[test]
    fn slot_reads_matching_revision_and_falls_back_to_plain() {
        let slot = WebDocumentSlot::default();
        assert!(slot.read(1, true).is_none());
        slot.replace(WebDocumentPages {
            revision: 3,
            style: Arc::from("body{color:red}"),
            plain: Some(Arc::from("<pre>hello</pre>")),
            rich: None,
        });
        assert!(slot.read(2, false).is_none());
        assert_eq!(
            slot.read(3, true),
            Some((Arc::from("body{color:red}"), Arc::from("<pre>hello</pre>")))
        );

        slot.replace(WebDocumentPages {
            revision: 4,
            style: Arc::from("body{color:blue}"),
            plain: Some(Arc::from("<pre>plain</pre>")),
            rich: Some(Arc::from("<p>rich</p>")),
        });
        assert_eq!(
            slot.read(4, true),
            Some((Arc::from("body{color:blue}"), Arc::from("<p>rich</p>")))
        );
        assert_eq!(
            slot.read(4, false),
            Some((Arc::from("body{color:blue}"), Arc::from("<pre>plain</pre>")))
        );
    }

    #[test]
    fn route_ready_stashes_sync_result_and_delivers_async_result() {
        let constructing = Cell::new(true);
        let sync_slot = RefCell::new(None);
        let async_delivered = RefCell::new(None);

        // Synchronous completion (e.g. cached WKContentRuleList) must not run
        // the async entity update while cx.new is still constructing.
        route_ready(&constructing, &sync_slot, "sync-built", |value| {
            *async_delivered.borrow_mut() = Some(value);
        });
        assert_eq!(sync_slot.borrow_mut().take(), Some("sync-built"));
        assert_eq!(async_delivered.borrow().as_deref(), None);

        // Asynchronous completion after construction runs async_deliver.
        constructing.set(false);
        route_ready(&constructing, &sync_slot, "async-built", |value| {
            *async_delivered.borrow_mut() = Some(value);
        });
        assert_eq!(sync_slot.borrow().as_deref(), None);
        assert_eq!(async_delivered.borrow_mut().take(), Some("async-built"));
    }

    #[test]
    fn allowed_external_url_filters_to_safe_http_and_https_links() {
        assert_eq!(
            allowed_external_url("https://example.org/path?q=1#top").as_deref(),
            Some("https://example.org/path?q=1#top")
        );
        assert_eq!(
            allowed_external_url("http://example.org").as_deref(),
            Some("http://example.org/")
        );
        for blocked in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<h1>x</h1>",
            "mailto:user@example.org",
            "vscode://file/tmp/x",
            "https://user:pass@example.org/",
            "https://user@example.org/",
            "https://example.org/a b",
            "https://example.org/\n",
            "/relative/path",
            "#anchor",
            "",
        ] {
            assert!(
                allowed_external_url(blocked).is_none(),
                "expected link to be rejected: {blocked:?}"
            );
        }
    }
}
