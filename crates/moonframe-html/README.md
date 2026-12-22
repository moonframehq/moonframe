# moonframe-html

Native HTML and CSS layout with no browser and no GUI. Vendored
[litehtml](third_party/litehtml/UPSTREAM.md) (BSD-3-Clause, built with `cc`)
parses and lays a document out; the crate turns it into a flat `DisplayList`
of rectangles, borders, gradients, shadows, clips, images and positioned text
runs, plus link hit rectangles, ready for any painter. Moonmail's reader is
its first client; [moonframe-html-view](../moonframe-html-view) paints it in
GPUI, and a server can use the display list or `html_to_plain_text` alone.

Layout runs on a `LayoutWorker` thread: submit a job, get a wake callback,
take the latest result. A width-only resize reuses the parsed document unless
media queries or viewport units change. Text is measured through the
`TextMeasurer` trait so layout matches the painter's fonts
(`FallbackMeasurer` estimates without any font stack).

## Safety invariants

The input is treated as hostile.

- **No scripts.** litehtml has no script engine; `<script>` is inert.
- **No network or files.** An image loads only from an inline
  `data:image/...;base64,` URI or from the `Resources` the caller supplies,
  keyed by URL (`cid:logo`, `asset:a.png`, an `https:` URL the caller fetched
  itself). Anything else shows its `alt` text. `LoadPolicy` can narrow this
  further (`LoadPolicy::text_only()`) but never widen it.
- **No external stylesheets.** `<link rel=stylesheet>` and `@import` load
  nothing; only the document's own `<style>`, the caller's `user_css` (over
  it) and `default_css` (beneath it, as a browser's defaults are) apply.
- **Bounded documents.** `check_html_limits` rejects input over
  `MAX_HTML_BYTES` (2 MiB), `MAX_ELEMENT_COUNT` (16,384) elements or
  `MAX_ELEMENT_DEPTH` (256) nesting, more than `MAX_START_TAGS` start tags or
  CSS nested past `MAX_CSS_NESTING` before any C or C++ code sees it, reading
  tags as the HTML tokenizer does (`<div/>` opens a `div`). Behind it,
  patches to gumbo and litehtml (listed in `third_party/litehtml/UPSTREAM.md`)
  bound the tree, formatting clones, CSS nesting and `var()` work as they
  run, and the worker thread has 64 MiB of stack. A document litehtml refuses
  still shows: the worker publishes the layout of its plain text. Clips nest
  at most `MAX_CLIP_DEPTH` deep.
- **Bounded images.** Each image is at most 8 MiB encoded and 4096 px a side,
  dimensions are checked from the header before pixels are allocated, and a
  document decodes at most 64 MiB of RGBA in total. SVG is not decoded.
- **Safe links only.** Only `http`, `https` and `mailto` links become
  `LinkHitRect`s; `javascript:`, `file:` and the rest are dropped.
  `LinkSchemes::App` also keeps an app's own schemes such as `note:`, never
  those in `BLOCKED_SCHEMES`.
- `unsafe` lives in `src/ffi.rs` alone, the narrow bridge to `cpp/bridge.cpp`.

## Usage

```rust
use moonframe_html::{FallbackMeasurer, RenderInput, Resource, Resources, render_once};
use std::sync::Arc;

# fn main() -> Result<(), moonframe_html::RenderError> {
let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
let mut resources = Resources::new();
resources.insert("asset:dot.png", Resource::DataUri(Arc::from(png)));

let mut input = RenderInput::new(
    r#"<h1>Hello</h1><img src="asset:dot.png" alt="dot">
       <p>Read <a href="https://example.org">more</a>.</p>"#,
);
input.resources = Arc::new(resources);
input.viewport_width = 640.0;

let list = render_once(&input, Arc::new(FallbackMeasurer))?;
assert!(list.plain_text().contains("Hello"));
assert_eq!(list.images.len(), 1);
assert_eq!(list.links[0].href, "https://example.org/");
# Ok(())
# }
```

A UI keeps one `LayoutWorker` per view instead of `render_once`, and calls
`submit` on resize, `latest` when woken.
