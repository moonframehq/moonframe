//! `point`: an agent shows the user where something in the app is.

use {
    super::{DRAWN, WAIT, may_act},
    crate::app::{MoonframeApp, Which, Windows},
    gpui_kit::Window,
    serde::Deserialize,
    serde_json::{Value, json},
    std::time::Duration,
};

/// How long the user has with one before the agent may point at the next.
const SEEN: Duration = Duration::from_millis(1200);

#[derive(Debug, Deserialize)]
pub(super) struct Point {
    #[serde(rename = "mod")]
    name: String,
    #[serde(rename = "ref")]
    reference: String,
    #[serde(default)]
    say: Option<String>,
}

impl Point {
    /// The element, and the line about it.
    #[cfg(feature = "connections")]
    pub(super) fn at(self) -> (String, Option<String>) {
        (self.reference, self.say)
    }

    #[cfg(feature = "connections")]
    pub(super) fn is_in(&self, name: &str) -> bool {
        self.name == name
    }
}

/// Brings a window beside the main one over it: what is in one that the main
/// window covers is shown to nobody. The app does not come forward itself.
pub(super) fn raise(app: &MoonframeApp, window: &mut Window) {
    if !app.is_main(window) && !window.is_window_active() && !crate::background() {
        window.activate_window();
    }
}

/// What the agent hears of what it pointed at.
pub(super) fn told(seen: bool) -> Result<String, String> {
    if !seen {
        return Err("the user can't see that now: its window is hidden, or it is not drawn. Say where it is instead".to_owned());
    }
    std::thread::sleep(SEEN);
    Ok("It glows, with your pointer on it, until they press somewhere.".to_owned())
}

pub(super) fn point(windows: &Windows, who: &str, asked: Point) -> Result<String, String> {
    let Point {
        name,
        reference,
        say,
    } = asked;
    may_act(windows, who, Which::Showing(name.clone()), name.clone())?;
    let (agent, of) = (who.to_owned(), name.clone());
    let (seen, _) = windows.on(Which::Showing(name), WAIT, move |app, window, cx| {
        let seen = app.agent_points(&agent, (&of, &reference), say.as_deref(), cx)?;
        raise(app, window);
        Ok(seen)
    })?;
    told(seen.is_some_and(|seen| seen.recv_timeout(DRAWN).unwrap_or(false)))
}

pub(super) fn schema() -> Value {
    let text = |about: &str| json!({ "type": "string", "description": about });
    json!({
        "name": "point",
        "description": "Show the user where something in the app is: your pointer moves to it and it glows until they press somewhere. It does nothing to it, so use it whenever they ask where something is, to highlight it, or how to do something. For several steps, call it once for each, in order.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "mod": text("The part it is in, as `look` lists it"),
                "ref": text("The element's [ref], from `look` at that part"),
                "say": text("A short line shown beside it, such as `Your writing app opens here`"),
            },
            "required": ["mod", "ref"],
        },
        "annotations": { "readOnlyHint": true, "openWorldHint": false },
    })
}
