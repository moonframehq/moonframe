//! Looks for the Meridian desktop.
//!
//! A look is a folder with a `look.luau` that draws the window tabs, screen
//! bars, wallpapers and panels as plain shapes. This crate runs those
//! functions and rasterizes the result. It knows nothing about Wayland, so a
//! look can be previewed on any machine.

// keep-sorted start
mod look;
mod paint;
mod shape;
// keep-sorted end

pub use {
    look::{
        App, Drawing, Error, Frame, Look, LookSources, PanelInfo, ScreenInfo, Tab, WindowInfo,
        read_sources,
    },
    paint::{MAX_IMAGE_BYTES, Painted, Painter, decode_image, decode_image_within},
    shape::{Hit, Shape},
    tiny_skia::Pixmap,
};
