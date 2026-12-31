//! `point`: an agent shows the user where something in the app is.

use {
    super::{DRAWN, WAIT, may_act},
    crate::app::{MoonframeApp, Which, Windows},
    gpui_kit::Window,
    serde::Deserialize,
    serde_json::{Value, json},
    std::{sync::mpsc, time::Duration},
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
/// window covers is shown to nobody. The app does not come forward itself, and
/// the user goes on typing where they were.
pub(super) fn raise(app: &MoonframeApp, window: &mut Window) {
    if !app.is_main(window) && !window.is_window_active() && !crate::background() {
        crate::window_flags::raise(window);
    }
}

/// What became of a pointer that set out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Shown {
    // keep-sorted start block=yes
    /// The user pressed somewhere, or it was sent elsewhere, before it got
    /// there.
    Dismissed,
    Drawn,
    /// No frame drew it in time.
    Unseen,
    // keep-sorted end
}

impl Shown {
    /// Waits for a frame to say; `None` is a window known to draw none.
    pub(super) fn wait(seen: Option<mpsc::Receiver<bool>>) -> Self {
        let Some(seen) = seen else {
            return Self::Unseen;
        };
        match seen.recv_timeout(DRAWN) {
            Ok(true) => Self::Drawn,
            Ok(false) | Err(mpsc::RecvTimeoutError::Timeout) => Self::Unseen,
            Err(mpsc::RecvTimeoutError::Disconnected) => Self::Dismissed,
        }
    }
}

/// What the agent hears of what it pointed at.
pub(super) fn told(shown: Shown) -> Result<String, String> {
    match shown {
        Shown::Drawn => {
            std::thread::sleep(SEEN);
            Ok("It glows, with your pointer on it, until they press somewhere.".to_owned())
        },
        Shown::Dismissed => Err("the user pressed somewhere before your pointer got there, so it does not glow. Point again only if they still look for it".to_owned()),
        Shown::Unseen => Err("the user can't see that now: its window is hidden, or it is not drawn. Say where it is instead".to_owned()),
    }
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
    told(Shown::wait(seen))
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_the_user_dismissed_is_not_one_they_cannot_see() {
        let (tell, seen) = mpsc::channel();
        tell.send(true).unwrap();
        assert_eq!(Shown::wait(Some(seen)), Shown::Drawn);
        let (tell, seen) = mpsc::channel();
        tell.send(false).unwrap();
        assert_eq!(Shown::wait(Some(seen)), Shown::Unseen);
        assert_eq!(Shown::wait(None), Shown::Unseen);
        let (tell, seen) = mpsc::channel();
        drop(tell);
        let shown = Shown::wait(Some(seen));
        assert_eq!(shown, Shown::Dismissed);
        assert!(told(shown).unwrap_err().contains("pressed somewhere"));
    }
}
