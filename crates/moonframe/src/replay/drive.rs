//! For trying it out: plays a script of clicks and words into the window that
//! is recorded, and keeps pictures of it to compare a replay with.
//!
//! `MOONFRAME_RECORD_SCRIPT=/abs/steps.json` holds a list of [`Step`]s:
//! `[{"wait": 500}, {"click": [40, 20]}, {"type": "words"}, "quit"]`.
//! `MOONFRAME_RECORD_PICTURES=ms` keeps a picture in the recording that often.

use {
    crate::app::MoonframeApp,
    gpui_kit::{
        App, AppContext as _, AsyncWindowContext, Entity, Keystroke, Modifiers, MouseButton,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta,
        ScrollEvent, WeakEntity, Window, point, px,
    },
    serde::Deserialize,
    std::{
        cell::Cell,
        path::PathBuf,
        rc::Rc,
        time::{Duration, Instant},
    },
};

/// A window behind others gets no frames: it is drawn this often instead.
const FRAME: Duration = Duration::from_millis(16);
const TYPING: Duration = Duration::from_millis(45);
/// How long the pointer takes on its way.
const GLIDE: Duration = Duration::from_millis(450);

/// A place in the window, in points.
type Place = (f32, f32);

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "lowercase")]
enum Step {
    /// Milliseconds.
    Wait(u64),
    Move(Place),
    Click(Place),
    Type(String),
    /// A key by its name, as `enter` or `cmd-n`.
    Key(String),
    Wheel {
        at: Place,
        /// Points at a time.
        by: f32,
        times: usize,
    },
    /// Keeps a picture of the window as it is, in a file of its own.
    Picture(PathBuf),
    /// Asks what the shell's button asks with `app:record`, wherever that is.
    Record(String),
    Quit,
}

/// What the environment says of `name`, if anything.
pub(super) fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Whether a script plays.
pub(super) fn is_on() -> bool {
    setting("MOONFRAME_RECORD_SCRIPT").is_some()
}

pub(super) fn start(app: &Entity<MoonframeApp>, window: &mut Window, cx: &mut App) {
    let script = setting("MOONFRAME_RECORD_SCRIPT");
    let every = setting("MOONFRAME_RECORD_PICTURES").and_then(|ms| ms.parse().ok());
    if script.is_none() && every.is_none() {
        return;
    }
    let every = every.map(Duration::from_millis);
    // A window behind others is asked for no frames, and what a script does is
    // to show: it is drawn at every frame, but only while the script plays.
    let plays = Rc::new(Cell::new(script.is_some()));
    let playing = plays.clone();
    window
        .spawn(cx, async move |cx| {
            let mut last = Instant::now();
            loop {
                let wait = match (playing.get(), every) {
                    (true, _) => FRAME,
                    (false, Some(every)) => every,
                    (false, None) => return,
                };
                cx.background_executor().timer(wait).await;
                let due = every.is_some_and(|every| last.elapsed() >= every);
                if due {
                    last = Instant::now();
                }
                let drawn = cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                    if due && let Ok(picture) = window.render_to_image() {
                        super::record::picture(picture);
                    }
                });
                if drawn.is_err() {
                    return;
                }
            }
        })
        .detach();
    let Some(script) = script else {
        return;
    };
    let app = app.downgrade();
    window
        .spawn(cx, async move |cx| {
            let read = cx.background_spawn(async move {
                let text = std::fs::read_to_string(&script).map_err(|error| error.to_string())?;
                serde_json::from_str::<Vec<Step>>(&text).map_err(|error| error.to_string())
            });
            match read.await {
                Ok(steps) => play_all(steps, &app, cx).await,
                Err(error) => eprintln!("MOONFRAME_RECORD_SCRIPT: {error}"),
            }
            plays.set(false);
        })
        .detach();
}

async fn play_all(steps: Vec<Step>, app: &WeakEntity<MoonframeApp>, cx: &mut AsyncWindowContext) {
    let mut at = point(px(640.), px(400.));
    for step in steps {
        if play(step.clone(), &mut at, app, cx).await.is_none() {
            return eprintln!("the script stopped at {step:?}");
        }
    }
}

async fn pause(cx: &AsyncWindowContext, time: Duration) {
    cx.background_executor().timer(time).await;
}

fn send(cx: &mut AsyncWindowContext, event: PlatformInput) -> Option<()> {
    cx.update(|window, cx| {
        window.dispatch_event(event, cx);
    })
    .ok()
}

async fn glide(at: &mut Point<Pixels>, to: Place, cx: &mut AsyncWindowContext) -> Option<()> {
    let (from, to) = (*at, point(px(to.0), px(to.1)));
    let steps = (GLIDE.as_millis() / FRAME.as_millis()) as u32;
    for step in 1..=steps {
        // Slower at both ends, as a hand moves it.
        let part = step as f32 / steps as f32;
        *at = from + (to - from) * (part * part * (3. - 2. * part));
        send(
            cx,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: *at,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
        )?;
        pause(cx, FRAME).await;
    }
    Some(())
}

async fn click(position: Point<Pixels>, cx: &mut AsyncWindowContext) -> Option<()> {
    send(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }),
    )?;
    pause(cx, Duration::from_millis(80)).await;
    send(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }),
    )
}

async fn words(words: &str, cx: &mut AsyncWindowContext) -> Option<()> {
    for letter in words.chars() {
        let keystroke = Keystroke {
            modifiers: Modifiers::default(),
            key: match letter {
                ' ' => "space".to_owned(),
                letter => letter.to_lowercase().to_string(),
            },
            key_char: Some(letter.to_string()),
        };
        cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx))
            .ok()?;
        pause(cx, TYPING).await;
    }
    Some(())
}

/// Plays one step. `None` when it could not, or the window is gone.
async fn play(
    step: Step,
    at: &mut Point<Pixels>,
    app: &WeakEntity<MoonframeApp>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    match step {
        Step::Wait(ms) => {
            pause(cx, Duration::from_millis(ms)).await;
            Some(())
        },
        Step::Move(to) => glide(at, to, cx).await,
        Step::Click(to) => {
            glide(at, to, cx).await?;
            click(*at, cx).await
        },
        Step::Type(text) => words(&text, cx).await,
        Step::Key(key) => {
            let os = cx.update(|_, cx| cx.platform_info().os).ok()?;
            let keystroke = Keystroke::parse_with_os(&key, os).ok()?;
            cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx))
                .ok()
                .map(|_| ())
        },
        Step::Wheel { at: to, by, times } => {
            glide(at, to, cx).await?;
            for _ in 0..times {
                send(
                    cx,
                    PlatformInput::Scroll(ScrollEvent {
                        position: *at,
                        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                        ..Default::default()
                    }),
                )?;
                pause(cx, FRAME).await;
            }
            Some(())
        },
        Step::Picture(path) => {
            let picture = cx.update(|window, _| window.render_to_image()).ok()?.ok()?;
            cx.background_spawn(async move { picture.save(path) })
                .await
                .ok()
        },
        Step::Record(what) => {
            let what = moonframe_core::Record::parse(&what)?;
            app.update(cx, |app, cx| app.record_request(what, cx)).ok()
        },
        Step::Quit => {
            // It waits for the disk.
            if let Some(ended) = super::record::finish() {
                cx.background_spawn(async move { ended.wait() })
                    .await
                    .ok()?;
            }
            cx.update(|_, cx| cx.quit()).ok()
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_script_reads_as_its_steps() {
        let script = r#"[{"wait": 5}, {"click": [1, 2]}, {"wheel": {"at": [1, 2], "by": -9, "times": 3}}, "quit"]"#;
        let steps: Vec<Step> = serde_json::from_str(script).unwrap();
        assert!(matches!(steps[..], [
            Step::Wait(5),
            Step::Click((1., 2.)),
            Step::Wheel { times: 3, .. },
            Step::Quit
        ]));
        assert!(serde_json::from_str::<Step>(r#"{"clack": [1, 2]}"#).is_err());
    }
}
