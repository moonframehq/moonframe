use super::*;

/// A scrolling row's or column's end, for a chat or log that offers to go
/// back to the latest line: it says when it leaves or reaches its end, and
/// scrolls there when asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ends {
    /// Sent to the drawing mod, with `at_end` added, as the stack first
    /// lays out and each time it reaches or leaves its end.
    pub at_end: Option<Data>,
    /// Scroll to the end each time this value changes (a `{ seq = n }`
    /// asked twice is two requests).
    pub scroll_end: Option<Data>,
    /// Asks for more as its end comes within reach: a notes page that
    /// loads older entries as the reader scrolls down.
    pub reach_end: Option<ReachEnd>,
}

/// `reach_end`: a message sent once as a scrolling container's end comes
/// within `within` pixels, and again only once its content grew or the
/// reader scrolled out of reach and back.
#[derive(Clone, Debug, PartialEq)]
pub struct ReachEnd {
    /// What to send.
    pub msg: Data,
    /// The mod to send it to, if not the drawing one.
    pub to: Option<String>,
    /// How near the end, in pixels, counts as within reach; without one,
    /// the container's own length along its axis (a screenful).
    pub within: Option<f32>,
}
