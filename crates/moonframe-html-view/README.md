# moonframe-html-view

A GPUI view for [moonframe-html](../moonframe-html). `HtmlView` lays an
`HtmlDocument` out on its own worker thread with text measured by GPUI's text
system (`GpuiTextMeasurer`), then paints the display list directly: quads,
borders, gradients, shadows, clips, images uploaded once per document, and
shaped text. It scrolls, selects by drag, copies and selects all with the
platform keys, shows a hovered link's URL, and follows the app theme for the
selection color and the blank background (`set_dark_mode` overrides it, and
the document's `prefers-color-scheme` follows). Nothing in it is specific to
mail.

## Safety invariants

It keeps every invariant of moonframe-html and adds no capability: images
come only from the document's resources, nothing is fetched, and the view
never opens a URL. A click on a link (only `http`, `https` and `mailto`
survive the engine, plus an app's own schemes under `LinkSchemes::App`) is
emitted as `HtmlViewEvent::LinkClicked` for the owner to check and open.
`HtmlDocument::with_theme_colors` gives text and links readable colors in
dark mode, beneath any the document sets. Layout never runs on the main thread, and an idle view
draws no frames: it repaints when a layout lands or input changes it.

## Usage

```rust,no_run
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, Subscription, Window};
use moonframe_html::RenderInput;
use moonframe_html_view::{HtmlDocument, HtmlView, HtmlViewEvent};
use std::sync::Arc;

struct Page {
    html: Entity<HtmlView>,
    _links: Subscription,
}

impl Page {
    fn new(cx: &mut Context<Self>) -> Self {
        let html = cx.new(HtmlView::new);
        let links = cx.subscribe(&html, |_, _, event: &HtmlViewEvent, _| {
            let HtmlViewEvent::LinkClicked(url) = event;
            println!("open {url} after checking it");
        });
        let mut input = RenderInput::new("<h1>Hello</h1><p>Static HTML.</p>");
        input.user_css = Arc::from("body { margin: 16px }");
        let document = Arc::new(HtmlDocument::new(input));
        html.update(cx, |view, cx| view.set_document(Some(document), 1, cx));
        Self { html, _links: links }
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.html.clone()
    }
}
```

`set_document` with a document of the same `key()` keeps the scroll position
and the parsed tree; `ready(revision)` returns the display list once the
document tagged with that revision is on screen.
