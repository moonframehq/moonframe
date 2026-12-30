use {
    crate::Patch,
    serde::{Deserialize, Serialize},
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Button {
    #[serde(rename = "l")]
    Left,
    #[serde(rename = "m")]
    Middle,
    #[serde(rename = "r")]
    Right,
}

/// The window itself.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Look {
    pub width: u32,
    pub height: u32,
    pub dark: bool,
    pub system_dark: Option<bool>,
    pub active: bool,
    pub fullscreen: bool,
    pub zoom: f32,
}

/// One thing that happened, under a short name, as there are many of them.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Event {
    /// The first of a log: the app, and when it began, in milliseconds since
    /// 1970.
    #[serde(rename = "start")]
    Start { app: String, unix_ms: u64 },
    /// `app.<key>` changed.
    #[serde(rename = "h")]
    Host(String, Patch),
    #[serde(rename = "hx")]
    HostGone(String),
    /// A mod's state changed.
    #[serde(rename = "s")]
    State(String, Patch),
    #[serde(rename = "look")]
    Look(Look),
    /// A file of the user's own changed; `None` when it is gone.
    #[serde(rename = "src")]
    Source(String, Option<String>),
    /// A text field's words.
    #[serde(rename = "f")]
    Field(String, String),
    #[serde(rename = "mv")]
    Move(f32, f32),
    #[serde(rename = "dn")]
    Down(f32, f32, Button, u32),
    #[serde(rename = "up")]
    Up(f32, f32, Button, u32),
    /// At, by, and whether by pixels rather than lines.
    #[serde(rename = "wh")]
    Wheel(f32, f32, f32, f32, bool),
    /// The recording stopped here: nothing may have changed for a while.
    #[serde(rename = "end")]
    End,
    /// A picture of the window was kept, to compare a replay with.
    #[serde(rename = "pic")]
    Picture(String),
}
