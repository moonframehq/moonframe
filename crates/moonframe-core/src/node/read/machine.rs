//! `ui.machine`.

use super::*;

/// The longest machine name and host the host passes on.
const MAX_NAME: usize = 64;
const MAX_HOST: usize = 128;

impl Build for Machine {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, ATTACHED, &[
        "name", "host", "control", "fit", "fps", "status", "id", "width", "height", "grow",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        Ok(Self {
            look: Look::from_fields(fields)?,
            name: fields.need::<MachineName>("name")?.0,
            host: fields.get::<MachineHost>("host")?.map(|host| host.0),
            control: fields.get("control")?.unwrap_or(false),
            fit: fields.get("fit")?.unwrap_or(MachineFit::Contain),
            fps: fields.get::<f32>("fps")?.map_or(Machine::MOST_FPS, |fps| {
                fps.clamp(Machine::LEAST_FPS, Machine::MOST_FPS)
            }),
            status: fields.get("status")?,
            to: fields.get("to")?,
            id: fields.get::<BrowserId>("id")?.map(|id| id.0),
            width: fields.number("width", PIXELS)?,
            height: fields.number("height", PIXELS)?,
            grow: fields.get("grow")?.unwrap_or(false),
            extras: Extras::from_fields(fields)?,
        })
    }
}

/// A word the host passes to `sheprd` as one argument: never an option.
fn word(value: &Value, cx: &Cx, most: usize, extra: &[char]) -> Result<String, Error> {
    let word = String::read(value, cx)?;
    let plain = !word.is_empty()
        && word.len() <= most
        && !word.starts_with('-')
        && word.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') || extra.contains(&c)
        });
    if plain {
        Ok(word)
    } else {
        Err(cx.fail(format!(
            "is 1 to {most} of a-z, A-Z, 0-9, -, _ and .{}, not starting with -",
            extra.iter().map(|c| format!(", {c}")).collect::<String>()
        )))
    }
}

/// A Sheprd machine's name.
struct MachineName(String);

impl Read for MachineName {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        word(value, cx, MAX_NAME, &[]).map(Self)
    }
}

/// Another computer's host id or label.
struct MachineHost(String);

impl Read for MachineHost {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        word(value, cx, MAX_HOST, &[':', '@']).map(Self)
    }
}
