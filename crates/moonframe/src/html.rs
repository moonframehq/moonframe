//! `ui.html`: an HTML document laid out by litehtml off the UI thread and
//! painted in GPUI ([`moonframe_html_view::HtmlView`]), kept by mod and
//! `id` like any hosted view.
//!
//! What it never does: run JavaScript, fetch anything (only `data:` images
//! show; remote ones draw their alt text), read a stylesheet from outside the
//! document, or take more than [`moonframe_html::MAX_HTML_BYTES`] or deeper
//! nesting than its limits: a document over them shows as plain text.
//! `http` and `https` links open in the system browser; any other the
//! document keeps (an app's own, such as `note:`; never `javascript:`,
//! `file:`, `data:` and the like) is the mod's `link` message, with `url`
//! added, so the app opens it itself.
//!
//! Props: `html`, `font` (a family, else the theme's), `size` (pixels,
//! else 14), `dark` (else the theme's), `link`.

use {
    crate::hosted::{HostView, Messenger, Registry, ViewInit},
    gpui_kit::{
        component::{self, ActiveTheme as _},
        *,
    },
    moonframe_core::Data,
    moonframe_html::{LinkSchemes, RenderInput},
    moonframe_html_view::{HtmlDocument, HtmlView, HtmlViewEvent},
    std::sync::Arc,
};

/// The default text size, in pixels.
const SIZE: f32 = 14.0;

/// Registers the view as `html`, which `ui.html` names.
pub(crate) fn register(registry: &mut Registry) {
    registry.insert("html", HtmlHost::new);
}

/// What of the props makes the document.
#[derive(Clone, PartialEq)]
struct Source {
    html: Data,
    font: Option<String>,
    size: f32,
}

pub(crate) struct HtmlHost {
    view: Entity<HtmlView>,
    source: Option<Source>,
    /// The `link` message, sent with `url` added.
    link: Data,
    messenger: Messenger,
    /// Counts the documents set, for the view.
    revision: u64,
    /// The family the document was made with, to remake it when the
    /// theme's changes and `font` is not set.
    family: Option<SharedString>,
    /// The document being made off the UI thread.
    _making: Option<Task<()>>,
    _events: Subscription,
    _theme: Subscription,
}

impl HtmlHost {
    fn new(init: &ViewInit, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.new(HtmlView::new);
        let events = cx.subscribe(&view, |host: &mut Self, _, event: &HtmlViewEvent, cx| {
            let HtmlViewEvent::LinkClicked(href) = event;
            match classify(href) {
                Click::Web(url) => cx.open_url(&url),
                Click::App => {
                    if let Some(msg) = with_url(host.link.clone(), href) {
                        host.messenger.send(msg);
                    }
                },
                Click::Refused => {},
            }
        });
        // A theme's font change reaches a view whose props did not change.
        let theme = cx.observe_global::<component::Theme>(|host: &mut Self, cx| {
            if host.family.as_ref() != Some(&host.family_for(cx)) {
                host.make(cx);
            }
        });
        let mut host = Self {
            view,
            source: None,
            link: Data::Nil,
            messenger: init.messenger(),
            revision: 0,
            family: None,
            _making: None,
            _events: events,
            _theme: theme,
        };
        host.set_props(init.props(), cx);
        host
    }
}

/// Where a click on a link goes.
#[derive(Debug, PartialEq)]
enum Click {
    /// Opens this page in the browser.
    Web(String),
    /// Goes to the mod as its `link` message.
    App,
    /// Nothing: a web address [`web_url`] turns down never reaches the mod
    /// as one of its own links.
    Refused,
}

fn classify(href: &str) -> Click {
    if let Some(url) = web_url(href) {
        return Click::Web(url);
    }
    let scheme = href.split_once(':').map(|(scheme, _)| scheme.trim());
    if scheme.is_some_and(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https")) {
        Click::Refused
    } else {
        Click::App
    }
}

/// `value` when it is a plain web page to open in the browser: `http` or
/// `https` with a host, no credentials and no control characters.
fn web_url(value: &str) -> Option<String> {
    if value.len() > 8192 || value.chars().any(char::is_control) {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url.into())
}

/// The mod's `link` message with `url` added; nothing without one.
fn with_url(template: Data, url: &str) -> Option<Data> {
    let Data::Map(mut map) = template else {
        return None;
    };
    map.insert("url".to_owned(), Data::String(url.to_owned()));
    Some(Data::Map(map))
}

/// The whole document for `html`, or the plain text of it when it is over
/// the renderer's limits.
fn bounded(html: &str) -> String {
    if moonframe_html::check_html_limits(html).is_ok() {
        html.to_owned()
    } else {
        moonframe_html::plain_text_document(html)
    }
}

/// The document's input: the app's own links kept, nothing loaded but its
/// `data:` images.
fn render_input(html: String, family: String, size: f32) -> RenderInput {
    let mut input = RenderInput::new(html);
    input.default_font_family = family;
    input.default_font_size = size;
    input.link_schemes = LinkSchemes::App;
    input
}

impl HostView for HtmlHost {
    fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        self.link = props.get("link").cloned().unwrap_or(Data::Nil);
        let dark = props.get("dark").and_then(Data::as_bool);
        self.view
            .update(cx, |view, cx| view.set_dark_mode(dark, cx));

        let source = Source {
            html: props.get("html").cloned().unwrap_or(Data::Nil),
            font: props.get("font").and_then(Data::as_str).map(str::to_owned),
            size: props
                .get("size")
                .and_then(Data::as_f64)
                .map_or(SIZE, |size| size.clamp(6.0, 96.0) as f32),
        };
        if self.source.as_ref() == Some(&source) {
            return;
        }
        self.source = Some(source);
        self.make(cx);
    }
}

impl HtmlHost {
    /// The family the document uses: `font`, else the theme's.
    fn family_for(&self, cx: &App) -> SharedString {
        match self.source.as_ref().and_then(|source| source.font.as_ref()) {
            Some(font) => SharedString::from(font.clone()),
            None => cx.theme().font_family.clone(),
        }
    }

    /// Makes the document from the props, off the UI thread.
    fn make(&mut self, cx: &mut Context<Self>) {
        let family = self.family_for(cx);
        self.family = Some(family.clone());
        let Some(source) = &self.source else {
            return;
        };
        let Some(html) = source.html.as_str().filter(|html| !html.is_empty()) else {
            self._making = None;
            self.view
                .update(cx, |view, cx| view.set_document(None, 0, cx));
            return;
        };
        let html = html.to_owned();
        let size = source.size;
        // Checking the limits and keying the document read all of it: not
        // on the UI thread.
        let made = cx.background_spawn(async move {
            Arc::new(
                HtmlDocument::new(render_input(bounded(&html), family.to_string(), size))
                    .with_theme_colors(),
            )
        });
        self._making = Some(cx.spawn(async move |this, cx| {
            let document = made.await;
            let _ = this.update(cx, |host, cx| {
                host.revision += 1;
                let revision = host.revision;
                host.view.update(cx, |view, cx| {
                    view.set_document(Some(document), revision, cx);
                });
            });
        }));
    }
}

impl Render for HtmlHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.view.clone()
    }
}

#[cfg(test)]
mod tests {
    use {
        super::{Click, bounded, classify, web_url, with_url},
        moonframe_core::Data,
    };

    #[test]
    fn a_link_is_the_mods_message_with_its_url() {
        let template = Data::map([("type", Data::from("open"))]);
        let sent = with_url(template, "note:Inbox");
        assert_eq!(
            sent,
            Some(Data::map([
                ("type", Data::from("open")),
                ("url", Data::from("note:Inbox")),
            ]))
        );
        assert_eq!(with_url(Data::Nil, "note:Inbox"), None);
    }

    #[test]
    fn a_document_over_the_limits_shows_as_escaped_text() {
        assert_eq!(bounded("<p>fine</p>"), "<p>fine</p>");
        let mut deep = "<div>".repeat(moonframe_html::MAX_ELEMENT_DEPTH + 10);
        deep.push_str("deep &lt;b&gt; text");
        let shown = bounded(&deep);
        assert!(shown.starts_with("<pre"), "{shown}");
        assert!(shown.contains("deep &lt;b&gt; text"), "{shown}");
        assert!(moonframe_html::check_html_limits(&shown).is_ok());
        // `/>` closes nothing on an HTML element: this nests as deep.
        let slashed = "<div/>".repeat(16_000);
        assert!(bounded(&slashed).starts_with("<pre"));
    }

    #[test]
    fn only_plain_web_pages_open_in_the_browser() {
        assert_eq!(
            web_url("https://example.org/a").as_deref(),
            Some("https://example.org/a")
        );
        for refused in [
            "note:Inbox",
            "mailto:a@example.org",
            "https://user:pw@example.org/",
            "https://example.org/\u{7}",
            "file:///etc/passwd",
        ] {
            assert_eq!(web_url(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_refused_web_address_never_reaches_the_mod() {
        assert_eq!(
            classify("https://example.org/"),
            Click::Web("https://example.org/".to_owned())
        );
        assert_eq!(classify("note:Inbox"), Click::App);
        assert_eq!(classify("mailto:a@example.org"), Click::App);
        for refused in [
            "https://user:pw@example.org/",
            "HTTP://user@example.org/",
            "http://example.org/\u{7}",
            "https:",
        ] {
            assert_eq!(classify(refused), Click::Refused, "{refused}");
        }
    }
}
