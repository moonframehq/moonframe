//! Native cross-platform HTML/CSS layout engine powered by upstream
//! BSD-3-Clause `litehtml`, with no GUI dependency.
//!
//! Produces flat GPU-ready [`DisplayList`] primitives on an off-UI-thread
//! [`LayoutWorker`], with strict security invariants for untrusted HTML: zero
//! JavaScript, zero network or filesystem access, zero external stylesheets,
//! bounded document complexity ([`check_html_limits`]), and bounded in-memory
//! decoding for inline `data:` images and caller-supplied [`Resources`].

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

// keep-sorted start
mod engine;
mod ffi;
mod images;
mod limits;
mod measure;
mod resources;
mod types;
mod worker;
// keep-sorted end

pub use {
    engine::{LiteDocument, render_once},
    limits::{
        HtmlLimitError, MAX_CLIP_DEPTH, MAX_CSS_NESTING, MAX_ELEMENT_COUNT, MAX_ELEMENT_DEPTH,
        MAX_HTML_BYTES, MAX_START_TAGS, check_html_limits, html_to_plain_text, plain_text_document,
    },
    measure::{FallbackMeasurer, ResolvedFontMetrics, TextMeasurer, primary_font_family},
    resources::{LoadPolicy, Resource, Resources},
    types::{
        BLOCKED_SCHEMES, BorderSide, BorderStyle, Borders, Color, Corners, DecodedImage,
        DisplayList, DrawCommand, FontSpec, GradientStop, ImageId, LayoutStats, LinkHitRect,
        LinkSchemes, Rect, RenderError, RenderInput, TextRun,
    },
    worker::{LayoutResult, LayoutWorker, WakeCallback},
};

#[cfg(test)]
mod tests {
    use {
        super::*,
        std::{sync::Arc, time::Instant},
    };

    const ONE_BY_ONE_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

    fn input(html: &str) -> RenderInput {
        let mut input = RenderInput::new(html);
        input.default_font_family = "Helvetica".into();
        input.default_font_size = 14.0;
        input.viewport_width = 680.0;
        input.viewport_height = 480.0;
        input
    }

    fn one_by_one_png_bytes() -> Vec<u8> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let payload = ONE_BY_ONE_PNG.split_once(',').map_or("", |(_, b64)| b64);
        STANDARD.decode(payload).unwrap_or_default()
    }

    #[test]
    fn renders_basic_blocks_borders_links_and_selection() -> Result<(), RenderError> {
        let html = r#"<!doctype html><html><body>
            <div style="background:#f5f7fa;border:1px solid #d0d7de;border-radius:8px;padding:16px">
                <h2 style="margin:0 0 8px 0">Invoice #42</h2>
                <p>Review details at <a href="https://example.org/invoice/42">open invoice</a>.</p>
                <p><a href="javascript:alert(1)">unsafe link</a></p>
            </div>
        </body></html>"#;
        let dl = render_once(&input(html), Arc::new(FallbackMeasurer))?;
        assert!(dl.content_height > 40.0);
        assert!(dl.plain_text().contains("Invoice #42"));
        assert!(dl.plain_text().contains("open invoice"));
        assert!(
            dl.commands
                .iter()
                .any(|c| matches!(c, DrawCommand::SolidRect { color, .. } if *color == Color::rgba(0xf5, 0xf7, 0xfa, 0xff)))
        );
        assert!(
            dl.commands
                .iter()
                .any(|c| matches!(c, DrawCommand::Borders { .. }))
        );
        // Only safe http/https/mailto links become LinkHitRects; javascript: is dropped.
        assert_eq!(dl.links.len(), 1);
        assert_eq!(dl.links[0].href, "https://example.org/invoice/42");
        let mid_x = dl.links[0].bounds.x + dl.links[0].bounds.width * 0.5;
        let mid_y = dl.links[0].bounds.y + dl.links[0].bounds.height * 0.5;
        assert_eq!(
            dl.link_at(mid_x, mid_y),
            Some("https://example.org/invoice/42")
        );

        let selected = dl.select_text(0.0, 0.0, 680.0, dl.content_height);
        assert!(selected.contains("Invoice #42"));
        Ok(())
    }

    #[test]
    fn deeply_nested_newsletter_tables_do_not_stall() -> Result<(), RenderError> {
        // 24 levels of nested email layout tables (would be O(3^24) without caching).
        let depth = 24;
        let mut html = String::from("<!doctype html><html><body>");
        for i in 0..depth {
            html.push_str(&format!(
                r#"<table width="100%" cellpadding="2" cellspacing="0"><tr><td align="center"><table width="{}"><tr><td>"#,
                600 - i * 4
            ));
        }
        html.push_str("<p>Deep newsletter content inside 24 nested tables.</p>");
        for _ in 0..depth {
            html.push_str("</td></tr></table></td></tr></table>");
        }
        html.push_str("</body></html>");

        let start = Instant::now();
        let dl = render_once(&input(&html), Arc::new(FallbackMeasurer))?;
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 2000,
            "24-level nested tables took {elapsed:?}, expected linear-time layout"
        );
        assert!(dl.plain_text().contains("Deep newsletter content"));
        Ok(())
    }

    #[test]
    fn center_align_cellpadding_and_overflow_wrap_layout_correctly() -> Result<(), RenderError> {
        let html = r#"<!doctype html><html><body style="margin:0">
            <center>
                <table width="300" cellpadding="12" style="background:#eeeeee">
                    <tr><td style="overflow-wrap:anywhere">SuperLongUnbreakableTokenABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789</td></tr>
                </table>
            </center>
        </body></html>"#;
        let dl = render_once(&input(html), Arc::new(FallbackMeasurer))?;
        let table_rect = dl.commands.iter().find_map(|c| match c {
            DrawCommand::SolidRect {
                bounds,
                color,
                is_root: false,
                ..
            } if *color == Color::rgba(0xee, 0xee, 0xee, 0xff) => Some(*bounds),
            _ => None,
        });
        let Some(rect) = table_rect else {
            panic!("expected centered table background rect");
        };
        // Centered within 680px viewport: (680 - 300) / 2 = 190px.
        assert!(
            (rect.x - 190.0).abs() < 20.0,
            "expected table centered near x=190, got x={}",
            rect.x
        );
        // Cellpadding=12 indents text inside the table.
        let first_text = dl.text_runs().next();
        assert!(first_text.is_some());
        if let Some(run) = first_text {
            assert!(
                run.bounds.x >= rect.x + 10.0,
                "expected cellpadding offset, got text x={} vs table x={}",
                run.bounds.x,
                rect.x
            );
        }
        // Long word wraps across multiple lines inside the 300px table.
        let text_lines: Vec<f32> = dl.text_runs().map(|r| r.bounds.y).collect();
        assert!(
            text_lines.windows(2).any(|w| (w[1] - w[0]).abs() > 4.0),
            "expected overflow-wrap to break long token across lines"
        );
        Ok(())
    }

    #[test]
    fn rtl_text_and_tables_order_from_right() -> Result<(), RenderError> {
        let html = r#"<!doctype html><html><body style="margin:0">
            <div dir="rtl" style="width:600px">
                <p>مرحبا بالعالم</p>
                <table width="400"><tr><td>الأول</td><td>الثاني</td></tr></table>
            </div>
        </body></html>"#;
        let dl = render_once(&input(html), Arc::new(FallbackMeasurer))?;
        let runs: Vec<&TextRun> = dl.text_runs().collect();
        assert!(runs.iter().any(|r| r.rtl), "expected RTL text runs");
        let first_cell = runs.iter().find(|r| r.text.contains("الأول"));
        let second_cell = runs.iter().find(|r| r.text.contains("الثاني"));
        assert!(first_cell.is_some() && second_cell.is_some());
        if let (Some(a), Some(b)) = (first_cell, second_cell) {
            assert!(
                a.bounds.x > b.bounds.x,
                "expected RTL table first cell to sit right of second cell ({} vs {})",
                a.bounds.x,
                b.bounds.x
            );
        }
        Ok(())
    }

    #[test]
    fn resource_images_decode_in_memory_and_missing_or_blocked_images_show_alt_text()
    -> Result<(), RenderError> {
        let mut resources = Resources::new();
        resources.insert("cid:logo", Resource::DataUri(Arc::from(ONE_BY_ONE_PNG)));

        let html = r#"<!doctype html><html><body>
            <img src="cid:logo" width="40" height="20" alt="Loaded Logo">
            <img src="cid:missing" alt="Missing CID Alt">
            <img src="https://tracker.invalid/pixel.png" alt="Blocked Remote Alt">
            <img src="file:///etc/passwd" alt="Blocked File Alt">
        </body></html>"#;

        let mut req = input(html);
        req.resources = Arc::new(resources);
        let dl = render_once(&req, Arc::new(FallbackMeasurer))?;

        assert_eq!(
            dl.images.len(),
            1,
            "only the cid:logo resource should decode into memory"
        );
        assert!(
            dl.commands
                .iter()
                .any(|c| matches!(c, DrawCommand::Image { .. }))
        );
        let text = dl.plain_text();
        assert!(!text.contains("Loaded Logo"));
        assert!(text.contains("Missing CID Alt"));
        assert!(text.contains("Blocked Remote Alt"));
        assert!(text.contains("Blocked File Alt"));
        Ok(())
    }

    #[test]
    fn byte_resources_decode_and_the_policy_narrows_what_loads() -> Result<(), RenderError> {
        let mut resources = Resources::new();
        resources.insert(
            "asset:dot.png",
            Resource::Bytes(Arc::from(one_by_one_png_bytes())),
        );
        let html = format!(
            r#"<img src="asset:dot.png" alt="Resource Alt"><img src="{ONE_BY_ONE_PNG}" alt="Inline Alt">"#
        );
        let mut req = input(&html);
        req.resources = Arc::new(resources);
        assert_eq!(
            render_once(&req, Arc::new(FallbackMeasurer))?.images.len(),
            2
        );

        req.policy.inline_images = false;
        let dl = render_once(&req, Arc::new(FallbackMeasurer))?;
        assert_eq!(dl.images.len(), 1);
        assert!(dl.plain_text().contains("Inline Alt"));

        req.policy = LoadPolicy::text_only();
        let dl = render_once(&req, Arc::new(FallbackMeasurer))?;
        assert!(dl.images.is_empty());
        assert!(dl.plain_text().contains("Resource Alt"));
        Ok(())
    }

    #[test]
    fn width_only_resize_reuses_parsed_document_unless_media_or_viewport_units_change()
    -> Result<(), RenderError> {
        let worker = LayoutWorker::start(Arc::new(FallbackMeasurer), None)?;

        // 1. Static HTML without media queries or viewport units: reuses parsed DOM on resize.
        let static_html = r#"<!doctype html><html><body><p>Hello resize world with enough words to wrap nicely across widths.</p></body></html>"#;
        let mut req = input(static_html);
        req.viewport_width = 700.0;
        let first = worker.render_blocking(1, 1, 100, req.clone())?;
        assert!(!first.display_list.stats.reused_parse);

        req.viewport_width = 320.0;
        let second = worker.render_blocking(1, 2, 100, req)?;
        assert!(
            second.display_list.stats.reused_parse,
            "width-only resize without media queries or vw units must reuse parsed document"
        );
        assert!(second.display_list.content_height >= first.display_list.content_height);

        // 2. HTML with @media breakpoint crossing: must re-parse when crossing 500px.
        let media_html = r#"<!doctype html><html><head><style>
            .box { width: 400px; height: 40px; background: #112233; }
            @media (max-width: 500px) { .box { width: 200px; height: 80px; } }
        </style></head><body><div class="box"></div></body></html>"#;
        let mut mreq = input(media_html);
        mreq.viewport_width = 700.0;
        let m1 = worker.render_blocking(2, 1, 200, mreq.clone())?;
        assert!(!m1.display_list.stats.reused_parse);
        // Resize within same media range (700 -> 600): reuses parse!
        mreq.viewport_width = 600.0;
        let m2 = worker.render_blocking(2, 2, 200, mreq.clone())?;
        assert!(m2.display_list.stats.reused_parse);
        // Resize across media breakpoint (600 -> 400): triggers re-parse!
        mreq.viewport_width = 400.0;
        let m3 = worker.render_blocking(2, 3, 200, mreq)?;
        assert!(!m3.display_list.stats.reused_parse);

        // 3. HTML with viewport units (vw): marks uses_viewport_units and re-parses on resize.
        let vw_html = r#"<!doctype html><html><body><div style="padding:5vw">Viewport padded</div></body></html>"#;
        let mut vreq = input(vw_html);
        vreq.viewport_width = 600.0;
        let v1 = worker.render_blocking(3, 1, 300, vreq.clone())?;
        assert!(v1.display_list.stats.uses_viewport_units);
        vreq.viewport_width = 400.0;
        let v2 = worker.render_blocking(3, 2, 300, vreq)?;
        assert!(!v2.display_list.stats.reused_parse);
        Ok(())
    }

    #[test]
    fn dark_mode_media_query_switches_colors() -> Result<(), RenderError> {
        let html = r#"<!doctype html><html><head><style>
            body { background: #ffffff; color: #111111; }
            @media (prefers-color-scheme: dark) {
                body { background: #202020; color: #eeeeee; }
            }
        </style></head><body><p>Themed page</p></body></html>"#;
        let mut light = input(html);
        light.dark_mode = false;
        let dl_light = render_once(&light, Arc::new(FallbackMeasurer))?;

        let mut dark = input(html);
        dark.dark_mode = true;
        let dl_dark = render_once(&dark, Arc::new(FallbackMeasurer))?;

        assert_eq!(
            dl_light.root_background,
            Some(Color::rgba(0xff, 0xff, 0xff, 0xff))
        );
        assert_eq!(
            dl_dark.root_background,
            Some(Color::rgba(0x20, 0x20, 0x20, 0xff))
        );
        Ok(())
    }

    #[test]
    fn rejects_deeply_nested_html_and_element_bombs_without_crashing() {
        // 100,000 nested <div>s must be rejected immediately without overflowing the stack.
        let mut deep = String::with_capacity(1_200_000);
        for _ in 0..100_000 {
            deep.push_str("<div>");
        }
        deep.push_str("boom");
        for _ in 0..100_000 {
            deep.push_str("</div>");
        }
        // Past the start-tag bound as well as the depth limit.
        let err = render_once(&input(&deep), Arc::new(FallbackMeasurer));
        assert!(matches!(
            err,
            Err(RenderError::LimitExceeded(
                HtmlLimitError::Depth { .. } | HtmlLimitError::Elements { .. }
            ))
        ));
        let mut deep = "<div>".repeat(MAX_ELEMENT_DEPTH + 1);
        deep.push_str("boom");
        assert!(matches!(
            check_html_limits(&deep),
            Err(HtmlLimitError::Depth { .. })
        ));

        // More than MAX_ELEMENT_COUNT flat elements must also be rejected.
        let mut flat = String::from("<!doctype html><html><body>");
        for _ in 0..(MAX_ELEMENT_COUNT + 50) {
            flat.push_str("<span>x</span>");
        }
        flat.push_str("</body></html>");
        let err = render_once(&input(&flat), Arc::new(FallbackMeasurer));
        assert!(matches!(
            err,
            Err(RenderError::LimitExceeded(HtmlLimitError::Elements { .. }))
        ));

        // 200 unclosed <p> tags auto-close per HTML5 rules and should still render cleanly.
        let mut unclosed_p = String::from("<!doctype html><html><body>");
        for idx in 0..200 {
            unclosed_p.push_str(&format!("<p>Paragraph {idx}"));
        }
        unclosed_p.push_str("</body></html>");
        assert!(render_once(&input(&unclosed_p), Arc::new(FallbackMeasurer)).is_ok());
    }

    #[test]
    fn nesting_the_parser_builds_is_counted_as_the_parser_builds_it() {
        let depth = |result| matches!(result, Err(HtmlLimitError::Depth { .. }));
        // `<div/>` opens a div in HTML; only SVG and MathML honour the slash.
        assert!(depth(check_html_limits(&"<div/>".repeat(16_000))));
        // `<!-->` and `<!--->` are whole comments, `--!>` ends one.
        for comment in ["<!-->", "<!--->", "<!-- a --!>"] {
            let html = format!("{comment}{}", "<div>".repeat(1_000));
            assert!(depth(check_html_limits(&html)), "{comment}");
        }
        // CDATA outside SVG ends at the first `>`.
        let cdata = format!("<![CDATA[ > {} ]]>", "<div>".repeat(1_000));
        assert!(depth(check_html_limits(&cdata)));
        // An HTML tag inside SVG breaks out, so its slash means nothing.
        let breakout = format!("<svg>{}</svg>", "<div/>".repeat(1_000));
        assert!(depth(check_html_limits(&breakout)));
        // Under an SVG <foreignObject> it is HTML again.
        let foreign = format!("<svg><foreignObject>{}", "<span/>".repeat(1_000));
        assert!(depth(check_html_limits(&foreign)));
        // Real SVG and MathML still pass.
        let icons = format!(
            "<svg>{}</svg><math><mi/></math>",
            "<path d='M0 0'/>".repeat(1_000)
        );
        assert!(check_html_limits(&icons).is_ok());
        let comments = "<!-- a --><!----><p>x</p>".repeat(500);
        assert!(check_html_limits(&comments).is_ok());
    }

    #[test]
    fn css_nested_past_the_limit_is_refused_before_litehtml_parses_it() {
        let nesting = |result| matches!(result, Err(HtmlLimitError::CssNesting { .. }));
        let sheet = format!("<style>a{{{}}}</style><p>x</p>", "(".repeat(200_000));
        assert!(nesting(check_html_limits(&sheet)));
        let attribute = format!(r#"<p style="color:{}">x</p>"#, "[".repeat(200_000));
        assert!(nesting(check_html_limits(&attribute)));
        assert!(matches!(
            render_once(&input(&attribute), Arc::new(FallbackMeasurer)),
            Err(RenderError::LimitExceeded(
                HtmlLimitError::CssNesting { .. }
            ))
        ));
        let usual = r#"<style>@media (max-width: 500px) { .a { width: calc(var(--w, calc(1px + 2%))); } }</style><p style="margin:calc((1px + 2px) * 2)">x</p>"#;
        assert!(check_html_limits(usual).is_ok());
        // Any case, quoted or not.
        let unquoted = format!("<p STYLE=color:{}>x</p>", "(".repeat(40));
        assert!(nesting(check_html_limits(&unquoted)));
        // Brackets that are no CSS, or nest nothing in it, keep the page.
        let deep = "(".repeat(200_000);
        for harmless in [
            format!(r#"<p title="{deep}">x</p>"#),
            format!(r#"<style>a::after {{ content: "{deep}"; }} /* {deep} */</style><p>x</p>"#),
            format!(r#"<p style='content:"{deep}"'>x</p>"#),
            format!(
                r#"<style>a\{deep}{{}}</style><p>x</p>"#,
                deep = r"(\".repeat(1_000)
            ),
        ] {
            assert!(check_html_limits(&harmless).is_ok(), "{}", &harmless[..40]);
            let laid_out = render_once(&input(&harmless), Arc::new(FallbackMeasurer));
            assert!(laid_out.is_ok_and(|dl| dl.plain_text().contains('x')));
        }
    }

    #[test]
    fn litehtml_refuses_what_the_scanner_misses_without_recursing() -> Result<(), RenderError> {
        // Brackets as character references: the scanner reads them as text,
        // litehtml's CSS parser sees the brackets.
        let encoded = format!(r#"<p style="color:{}">styled</p>"#, "&#40;".repeat(200_000));
        assert!(check_html_limits(&encoded).is_ok());
        let dl = render_once(&input(&encoded), Arc::new(FallbackMeasurer))?;
        assert!(dl.plain_text().contains("styled"));

        // `</div>` inside a cell closes nothing in HTML (the div is outside
        // the table's scope), so the tree deepens where the scanner thinks
        // it does not; litehtml's own depth check refuses it.
        let scoped = format!(
            "<p>refused page</p>{}",
            "<div><table><tr><td></div>".repeat(MAX_ELEMENT_COUNT / 4 - 96)
        );
        assert!(check_html_limits(&scoped).is_ok());
        let worker = LayoutWorker::start(Arc::new(FallbackMeasurer), None)?;
        assert!(matches!(
            worker.render_blocking(9, 1, 900, input(&scoped)),
            Err(RenderError::ParseFailed)
        ));
        // The view is shown its plain text, not the page before it.
        let shown = worker.latest(9).ok_or(RenderError::ParseFailed)?;
        assert_eq!((shown.revision, shown.doc_key), (1, 900));
        assert!(shown.display_list.plain_text().contains("refused page"));
        // A quote opens a value only after `=`: these hide nothing.
        for tag in [r#"<p a=b">"#, r#"<p =">"#, r#"<p a"b>"#] {
            let html = format!(r#"{tag}{}"#, "<div>".repeat(1_000));
            assert!(check_html_limits(&html).is_err(), "{tag}");
        }
        // Whatever the scanner reads, `<` and a letter count.
        let hidden = format!("<!--{}-->", "<b>".repeat(MAX_START_TAGS + 1));
        assert!(matches!(
            check_html_limits(&hidden),
            Err(HtmlLimitError::Elements { .. })
        ));
        // Chained, doubling and fallback-heavy custom properties stay bounded.
        let mut vars = String::from("--v0: 1px;");
        for n in 1..200 {
            vars.push_str(&format!("--v{n}: var(--v{}) var(--v{});", n - 1, n - 1));
        }
        for n in 0..200 {
            vars.push_str(&format!(
                "--f{n}: var(--nope, var(--f{m}, 1px) var(--f{m}, 1px));",
                m = n + 1
            ));
        }
        let laughs =
            format!(r#"<p style="{vars} margin: var(--v199); padding: var(--f0)">laughs</p>"#);
        let dl = render_once(&input(&laughs), Arc::new(FallbackMeasurer))?;
        assert!(dl.plain_text().contains("laughs"));
        // `</p>` leaves each `<b>` active, and every `<p>` would clone them
        // all again: quadratic, unless the list of active ones is bounded.
        let formatting = (0..MAX_ELEMENT_COUNT / 3 - 100)
            .map(|n| format!(r#"<p><b class="c{n}"></p>"#))
            .collect::<String>();
        assert!(check_html_limits(&formatting).is_ok());
        let started = Instant::now();
        let result = worker.render_blocking(9, 2, 901, input(&formatting));
        assert!(
            matches!(result, Ok(_) | Err(RenderError::ParseFailed)),
            "{:?}",
            result.err()
        );
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
        // Stopped before it made a root: refused, not dereferenced.
        let bangs = "<!>".repeat(270_000);
        let mut bangs_input = input(&bangs);
        bangs_input.html = Arc::from(bangs.as_str());
        assert!(matches!(
            worker.render_blocking(9, 3, 902, bangs_input),
            Err(RenderError::ParseFailed | RenderError::LimitExceeded(_))
        ));
        // One large attribute cloned with every reconstruction.
        let big = format!(
            r#"<b title="{}">{}"#,
            "x".repeat(1_000_000),
            "<p>x</p>".repeat(4_000)
        );
        let started = Instant::now();
        let result = worker.render_blocking(9, 4, 903, input(&big));
        assert!(
            matches!(result, Ok(_) | Err(RenderError::ParseFailed)),
            "{:?}",
            result.err()
        );
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
        // A large custom property used by every element.
        let value = "1px ".repeat(10_000);
        let many = format!(
            "<style>:root {{ --big: {value}; }} p {{ margin: var(--big); padding: var(--big); }}</style>{}",
            "<p>x</p>".repeat(8_000)
        );
        let started = Instant::now();
        let result = worker.render_blocking(9, 5, 904, input(&many));
        assert!(result.is_ok() || matches!(result, Err(RenderError::ParseFailed)));
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
        // A long number keeps its text only in repr; it costs its bytes too.
        let digits = "9".repeat(500_000);
        let numeric = format!(
            "<style>:root {{ --n: {digits}px; }} p {{ margin: var(--n); padding: var(--n); }}</style>{}",
            "<p>x</p>".repeat(8_000)
        );
        let started = Instant::now();
        let result = worker.render_blocking(9, 6, 905, input(&numeric));
        assert!(result.is_ok() || matches!(result, Err(RenderError::ParseFailed)));
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
        // A foreign <style> is no raw text: what follows is still counted.
        let svg_style = format!("<svg><style>{}", "<div>".repeat(1_000));
        assert!(check_html_limits(&svg_style).is_err());
        Ok(())
    }

    #[test]
    fn default_css_sits_beneath_the_documents_own() -> Result<(), RenderError> {
        let html = r#"<p>plain</p><p style="color:#f00">red</p><style>.own{color:#0f0}</style><p class=own>green</p><a href="https://example.org">link</a>"#;
        let mut with_defaults = input(html);
        with_defaults.default_css = Arc::from("html { color: #eee; } a:link { color: #8ab4f8; }");
        let dl = render_once(&with_defaults, Arc::new(FallbackMeasurer))?;
        let color_of = |text: &str| {
            dl.text_runs()
                .find(|run| run.text.contains(text))
                .map(|run| run.color)
        };
        assert_eq!(color_of("plain"), Some(Color::rgba(0xee, 0xee, 0xee, 255)));
        assert_eq!(color_of("red"), Some(Color::rgba(0xff, 0, 0, 255)));
        assert_eq!(color_of("green"), Some(Color::rgba(0, 0xff, 0, 255)));
        assert_eq!(color_of("link"), Some(Color::rgba(0x8a, 0xb4, 0xf8, 255)));
        Ok(())
    }

    #[test]
    fn rejects_oversized_png_header_before_decoding_pixel_buffer() {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        // Construct a minimal PNG header claiming 11585x11585 RGBA (~512 MiB if decoded).
        let mut png = Vec::new();
        png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&11_585u32.to_be_bytes());
        ihdr.extend_from_slice(&11_585u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        png.extend_from_slice(&(ihdr.len() as u32).to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&ihdr);
        // CRC is unchecked when dimension limits reject first, but write a valid placeholder.
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0xae, 0x42, 0x60, 0x82]);

        let uri = format!("data:image/png;base64,{}", STANDARD.encode(&png));
        let mut store = images::ImageStore::new(Arc::default(), LoadPolicy::default());
        assert!(store.resolve(&uri).is_none());
    }

    #[test]
    fn concurrent_layout_threads_intern_string_ids_safely() {
        let handles: Vec<_> = (0..4)
            .map(|tid| {
                std::thread::spawn(move || {
                    for iter in 0..25 {
                        let mut html = String::from("<!doctype html><html><head><style>");
                        for k in 0..20 {
                            let cls = format!("mm_t{tid}_i{iter}_k{k}");
                            html.push_str(&format!(".{cls} {{ color: #112233; }}"));
                        }
                        html.push_str("</style></head><body>");
                        for k in 0..20 {
                            let cls = format!("mm_t{tid}_i{iter}_k{k}");
                            html.push_str(&format!(
                                r#"<div class="{cls}" id="id_{cls}">Item {k}</div>"#
                            ));
                        }
                        html.push_str("</body></html>");
                        let dl = render_once(&input(&html), Arc::new(FallbackMeasurer));
                        assert!(dl.is_ok(), "concurrent render failed: {:?}", dl.err());
                    }
                })
            })
            .collect();
        for handle in handles {
            assert!(handle.join().is_ok());
        }
    }

    #[test]
    fn evict_slot_blocks_stale_in_flight_results_and_drop_is_non_blocking()
    -> Result<(), RenderError> {
        use std::time::Duration;

        // Slow measurer to verify evict_slot prevents an in-flight job from publishing
        // and LayoutWorker::drop returns immediately without joining the worker thread.
        struct SlowMeasurer;
        impl TextMeasurer for SlowMeasurer {
            fn font_metrics(&self, font: &FontSpec) -> ResolvedFontMetrics {
                FallbackMeasurer.font_metrics(font)
            }

            fn text_width(&self, spec: &FontSpec, text: &str) -> f32 {
                std::thread::sleep(Duration::from_millis(25));
                FallbackMeasurer.text_width(spec, text)
            }
        }

        let worker = LayoutWorker::start(Arc::new(SlowMeasurer), None)?;
        let req = input("<!doctype html><html><body><p>Slow job</p></body></html>");
        assert!(worker.submit(1, 1, 100, req.clone()));
        // Evict immediately while job 1 is queued or in flight.
        worker.evict_slot(1);
        std::thread::sleep(Duration::from_millis(60));
        assert!(
            worker.latest(1).is_none(),
            "evicted in-flight job must never publish into latest()"
        );

        // Queue another slow job and drop the worker: drop must not block waiting for layout.
        assert!(worker.submit(1, 2, 200, req));
        let start = Instant::now();
        drop(worker);
        assert!(
            start.elapsed() < Duration::from_millis(20),
            "LayoutWorker::drop blocked for {:?} waiting on worker",
            start.elapsed()
        );
        Ok(())
    }
}
