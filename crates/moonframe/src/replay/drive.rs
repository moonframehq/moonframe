//! For trying it out: plays a script of clicks and words into the window that
//! is recorded, and keeps pictures of it to compare a replay with.
//!
//! `MOONFRAME_RECORD_SCRIPT=/abs/steps.json` holds a list of steps:
//! `{"wait": ms}`, `{"click": [x, y]}`, `{"move": [x, y]}`, `{"type": "words"}`,
//! `{"key": "enter"}`, `{"wheel": [x, y, by], "times": n}`, `{"quit": true}`.
//! `MOONFRAME_RECORD_PICTURES=ms` keeps a picture that often.

use {
    gpui_kit::{
        App, AppContext as _, AsyncWindowContext, Keystroke, Modifiers, MouseButton,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta,
        ScrollEvent, Window, point, px,
    },
    serde_json::Value,
    std::time::{Duration, Instant},
};

/// A window behind others gets no frames: it is drawn this often instead.
const FRAME: Duration = Duration::from_millis(50);
const TYPING: Duration = Duration::from_millis(45);
/// Steps of the pointer on its way, and the time between them.
const GLIDE: (u32, Duration) = (12, Duration::from_millis(30));

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

pub(super) fn start(window: &mut Window, cx: &mut App) {
    let script = setting("MOONFRAME_RECORD_SCRIPT");
    let every = setting("MOONFRAME_RECORD_PICTURES").and_then(|ms| ms.parse().ok());
    if script.is_none() && every.is_none() {
        return;
    }
    let every = every.map(Duration::from_millis);
    window
        .spawn(cx, async move |cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor().timer(FRAME).await;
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
    window
        .spawn(cx, async move |cx| {
            let read = cx.background_spawn(async move {
                let text = std::fs::read_to_string(&script).map_err(|error| error.to_string())?;
                serde_json::from_str::<Vec<Value>>(&text).map_err(|error| error.to_string())
            });
            let steps = match read.await {
                Ok(steps) => steps,
                Err(error) => return eprintln!("MOONFRAME_RECORD_SCRIPT: {error}"),
            };
            let mut at = point(px(640.), px(400.));
            for step in steps {
                if play(&step, &mut at, cx).await.is_none() {
                    eprintln!("the script stopped at {step}");
                    return;
                }
            }
        })
        .detach();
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

/// Two numbers of a step.
fn place(step: &Value) -> Option<Point<Pixels>> {
    let number = |index: usize| Some(px(step.get(index)?.as_f64()? as f32));
    Some(point(number(0)?, number(1)?))
}

async fn glide(
    at: &mut Point<Pixels>,
    to: Point<Pixels>,
    cx: &mut AsyncWindowContext,
) -> Option<()> {
    let from = *at;
    for step in 1..=GLIDE.0 {
        let part = step as f32 / GLIDE.0 as f32;
        *at = from + (to - from) * part;
        send(
            cx,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: *at,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
        )?;
        pause(cx, GLIDE.1).await;
    }
    // One more, past how often a place is kept.
    pause(cx, GLIDE.1 * 2).await;
    send(
        cx,
        PlatformInput::MouseMove(MouseMoveEvent {
            position: to,
            pressed_button: None,
            modifiers: Modifiers::default(),
        }),
    )
}

/// Plays one step. `None` when it is not one, or the window is gone.
async fn play(step: &Value, at: &mut Point<Pixels>, cx: &mut AsyncWindowContext) -> Option<()> {
    if let Some(ms) = step.get("wait").and_then(Value::as_u64) {
        pause(cx, Duration::from_millis(ms)).await;
    } else if let Some(to) = step.get("move") {
        glide(at, place(to)?, cx).await?;
    } else if let Some(to) = step.get("click") {
        glide(at, place(to)?, cx).await?;
        let position = *at;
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
        )?;
    } else if let Some(words) = step.get("type").and_then(Value::as_str) {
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
    } else if let Some(key) = step.get("key").and_then(Value::as_str) {
        let os = cx.update(|_, cx| cx.platform_info().os).ok()?;
        let keystroke = Keystroke::parse_with_os(key, os).ok()?;
        cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx))
            .ok()?;
    } else if let Some(wheel) = step.get("wheel") {
        glide(at, place(wheel)?, cx).await?;
        let by = wheel.get(2)?.as_f64()? as f32;
        for _ in 0..step.get("times").and_then(Value::as_u64).unwrap_or(1) {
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
    } else if step.get("quit").is_some() {
        // It waits for the disk.
        cx.background_spawn(async { super::record::stop() }).await;
        cx.update(|_, cx| cx.quit()).ok()?;
    } else {
        return None;
    }
    Some(())
}
