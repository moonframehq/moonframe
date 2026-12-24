//! `ui.machine`: a Sheprd virtual machine's screen, captured by the host
//! while it shows and, with `control`, driven by the pointer and keys.

use crate::{Data, Extras, Look};

tokens! {
    /// How a `ui.machine` fits the guest's screen in its box.
    MachineFit {
        /// All of it, as large as fits, letterboxed.
        Contain = "contain",
        /// The whole box, cropping what overflows.
        Cover = "cover",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    pub look: Look,
    /// The Sheprd machine's name.
    pub name: String,
    /// Another computer's machine: its host id or label.
    pub host: Option<String>,
    /// Clicks, the wheel, keys and typed text go to the guest.
    pub control: bool,
    pub fit: MachineFit,
    /// Frames a second at most, 0.2 to 10: a list of thumbnails asks for
    /// fewer. A machine shown twice is captured at the higher.
    pub fps: f32,
    /// Sent as the stream's state changes, with `state` (`connecting`,
    /// `live` or `unavailable`) added, `reason` when unavailable, and
    /// `width` and `height` (guest pixels) when live.
    pub status: Option<Data>,
    /// The mod `status` and `context` go to; the drawing mod when unset.
    pub to: Option<String>,
    /// Tells two machines of one mod apart; the name when unset.
    pub id: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub grow: bool,
    pub extras: Extras,
}

impl Machine {
    pub const LEAST_FPS: f32 = 0.2;
    /// Frames a second when no `fps` is given, and the most there are.
    pub const MOST_FPS: f32 = 10.;

    /// What tells this element apart from the mod's others.
    pub fn key(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.name)
    }
}
