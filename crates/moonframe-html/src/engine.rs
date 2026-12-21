//! Safe, high-level wrapper around a parsed `litehtml` document.

use {
    crate::{
        ffi::{HostState, RawDoc},
        measure::TextMeasurer,
        types::{DisplayList, LayoutStats, RenderError, RenderInput},
    },
    std::{sync::Arc, time::Instant},
};

/// A parsed `litehtml` document that can be re-laid out at new widths without
/// re-parsing HTML/CSS unless media queries or viewport units require it.
pub struct LiteDocument {
    raw: RawDoc,
    viewport_width: f32,
    viewport_height: f32,
    dark_mode: bool,
    parse_us: u64,
}

impl LiteDocument {
    /// Parse HTML + user stylesheet into a `LiteDocument`.
    pub fn parse(
        input: &RenderInput,
        measurer: Arc<dyn TextMeasurer>,
    ) -> Result<Self, RenderError> {
        let start = Instant::now();
        let host = HostState::new(
            measurer,
            input.default_font_family.clone(),
            Arc::clone(&input.resources),
            input.policy,
        );
        let raw = RawDoc::create(
            &input.html,
            &input.user_css,
            input.viewport_width,
            input.viewport_height,
            input.default_font_size,
            &input.default_font_family,
            input.dark_mode,
            host,
        )?;
        Ok(Self {
            raw,
            viewport_width: input.viewport_width.max(1.0),
            viewport_height: input.viewport_height.max(1.0),
            dark_mode: input.dark_mode,
            parse_us: start.elapsed().as_micros() as u64,
        })
    }

    /// Returns `true` if changing viewport dimensions or color scheme requires
    /// a full re-parse (because media queries changed or viewport units were used).
    pub fn needs_reparse_for_viewport(&mut self, width: f32, height: f32, dark_mode: bool) -> bool {
        if self.dark_mode != dark_mode {
            return true;
        }
        self.raw
            .needs_reparse_for_viewport(width, height, dark_mode)
    }

    /// True if any CSS length in this document resolved against `vw`/`vh`/`vmin`/`vmax`.
    pub fn uses_viewport_units(&self) -> bool {
        self.raw.uses_viewport_units()
    }

    /// Lay out at `width` and emit a GPU-ready [`DisplayList`].
    pub fn render_at(
        &mut self,
        width: f32,
        height: f32,
        dark_mode: bool,
        reused_parse: bool,
    ) -> DisplayList {
        let width = width.max(1.0);
        let height = height.max(1.0);
        self.viewport_width = width;
        self.viewport_height = height;
        self.dark_mode = dark_mode;
        self.raw.set_viewport(width, height, dark_mode);

        let layout_start = Instant::now();
        let (content_width, content_height) = self.raw.layout(width);
        let layout_us = layout_start.elapsed().as_micros() as u64;

        let draw_start = Instant::now();
        self.raw.draw(width, height);
        let draw_us = draw_start.elapsed().as_micros() as u64;

        let uses_viewport_units = self.raw.uses_viewport_units();
        let host = self.raw.host_mut();
        DisplayList {
            viewport_width: width,
            viewport_height: height,
            content_width,
            content_height,
            root_background: host.root_background,
            commands: std::mem::take(&mut host.commands),
            images: host.images.snapshot(),
            links: std::mem::take(&mut host.links),
            stats: LayoutStats {
                reused_parse,
                uses_viewport_units,
                parse_us: if reused_parse {
                    0
                } else {
                    self.parse_us
                },
                layout_us,
                draw_us,
            },
        }
    }
}

/// Convenience one-shot parse + layout + draw helper (primarily for tests and offline tools).
pub fn render_once(
    input: &RenderInput,
    measurer: Arc<dyn TextMeasurer>,
) -> Result<DisplayList, RenderError> {
    let mut doc = LiteDocument::parse(input, measurer)?;
    Ok(doc.render_at(
        input.viewport_width,
        input.viewport_height,
        input.dark_mode,
        false,
    ))
}
