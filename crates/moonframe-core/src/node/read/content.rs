//! Leaf elements that show something: text, buttons, items, badges,
//! icons, lines, hatches and images.

use crate::node::read::*;

impl Build for Text {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, ATTACHED, &[
        "text",
        "tone",
        "size",
        "weight",
        "truncate",
        "lines",
        "wrap",
        "strike",
        "syntax",
        "marks",
        "reason_display",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        let text: String = fields.need("text")?;
        if fields.keys().all(|key| {
            matches!(
                key,
                "type" | "text" | "class" | "style" | "state" | "size" | "truncate"
            )
        }) {
            return Ok(Self {
                look: Look::from_fields(fields)?,
                size: fields.get("size")?,
                truncate: fields.get("truncate")?.unwrap_or(false),
                ..Self::plain(text)
            });
        }
        let marks = match fields.get::<Vec<Vec<i64>>>("marks")? {
            Some(pairs) => text_marks::byte_ranges(&text, &pairs)
                .map_err(|problem| fields.cx().key("marks").fail(problem))?,
            None => Vec::new(),
        };
        Ok(Self {
            look: Look::from_fields(fields)?,
            text,
            reason_display: fields.get("reason_display")?,
            marks,
            tone: fields.get("tone")?,
            size: fields.get("size")?,
            weight: fields.get("weight")?,
            truncate: fields.get("truncate")?.unwrap_or(false),
            lines: fields
                .number("lines", 1.0..=100.0)?
                .map(|lines| lines as u8),
            wrap: fields.get("wrap")?.unwrap_or(true),
            strike: fields.get("strike")?.unwrap_or(false),
            syntax: fields.get("syntax")?,
            extras: Extras::from_fields(fields)?,
        })
    }
}

impl ActionDeclaration {
    pub(super) fn from_fields(fields: &Fields) -> Result<Option<Box<Self>>, Error> {
        let Some(mut action) = fields.get::<Self>("declaration")? else {
            return Ok(None);
        };
        if let Some((line, input)) = action.guard_site(fields) {
            action.availability_line = Some(line);
            action.guard_input = input;
        }
        Ok(Some(Box::new(action)))
    }

    fn guard_site(&self, fields: &Fields) -> Option<(u32, Option<Box<GuardInput>>)> {
        let declaration = fields.raw("declaration")?;
        // Ordinary enabled bindings need no registry lookup.
        if self.enabled && !matches!(declaration, Value::Table(t) if t.is_readonly()) {
            return None;
        }
        match crate::vm::guard_site(declaration)? {
            Value::Integer(line) => Some((line.try_into().ok()?, None)),
            Value::Table(site) => {
                // Require the very same frozen target. Even a copy of its
                // fields cannot transfer evidence to a different control.
                let target: Value = site.raw_get("target").ok()?;
                if fields.raw("semantic")? != &target {
                    return None;
                }
                let input = GuardInput {
                    name: site.raw_get("name").ok()?,
                    value: site.raw_get("value").ok()?,
                };
                Some((site.raw_get("line").ok()?, Some(Box::new(input))))
            },
            _ => None,
        }
    }
}

impl Read for ActionDeclaration {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&["enabled", "reason", "effects"]])?;
        let effects: Vec<ActionEffect> = fields.need("effects")?;
        if effects.len() > ActionEffect::NAMES.len()
            || effects
                .iter()
                .enumerate()
                .any(|(i, effect)| effects[..i].contains(effect))
        {
            return Err(cx.key("effects").fail("expected distinct action effects"));
        }
        let enabled = fields.need("enabled")?;
        let reason = fields.need("reason")?;
        if matches!(
            (enabled, reason),
            (false, AvailabilityReason::Available) | (true, AvailabilityReason::Unavailable)
        ) {
            return Err(cx
                .key("reason")
                .fail("conflicts with declared availability"));
        }
        Ok(Self {
            enabled,
            reason,
            effects,
            line: fields.line(),
            availability_line: None,
            guard_input: None,
        })
    }
}

impl Build for Button {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, ACTION, EXTRAS, &[
        "label",
        "icon",
        "variant",
        "small",
        "disabled",
        "declaration",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        let declaration = ActionDeclaration::from_fields(fields)?;
        let disabled = fields.get("disabled")?.unwrap_or(false);
        if let Some(action) = &declaration {
            if fields.raw("semantic").is_none() {
                return Err(fields
                    .cx()
                    .key("declaration")
                    .fail("expected a semantic button"));
            }
            if action.enabled == disabled {
                return Err(fields
                    .cx()
                    .key("disabled")
                    .fail("conflicts with declared availability"));
            }
        }
        let icon = fields.get("icon")?;
        let label = match icon {
            Some(_) => fields.get("label")?.unwrap_or_default(),
            None => fields.need("label")?,
        };
        Ok(Self {
            look: Look::from_fields(fields)?,
            declaration,
            label,
            icon,
            variant: fields.get("variant")?.unwrap_or(Variant::Normal),
            small: fields.get("small")?.unwrap_or(false),
            disabled,
            action: Action::from_fields(fields)?,
            extras: Extras::from_fields(fields)?,
        })
    }
}

impl Build for Item {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, ACTION, EXTRAS, &[
        "label",
        "detail",
        "badge",
        "selected",
        "selection",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        let mut extras = Extras::from_fields(fields)?;
        Ok(Self {
            look: Look::from_fields(fields)?,
            label: fields.need("label")?,
            detail: fields.get("detail")?,
            badge: fields.get("badge")?,
            selected: extras.selected(fields)?,
            action: Action::from_fields(fields)?,
            extras,
        })
    }
}

impl Build for Badge {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, ATTACHED, &["text", "tone"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        Ok(Self {
            look: Look::from_fields(fields)?,
            text: fields.need("text")?,
            tone: fields.get("tone")?,
            extras: Extras::from_fields(fields)?,
        })
    }
}

impl Build for Icon {
    const KEYS: &'static [&'static [&'static str]] =
        &[TYPE, LOOK, ATTACHED, &["name", "tone", "size", "spin"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        Ok(Self {
            look: Look::from_fields(fields)?,
            name: fields.need("name")?,
            tone: fields.get("tone")?,
            size: fields.get("size")?,
            spin: fields.get("spin")?.unwrap_or(false),
            extras: Extras::from_fields(fields)?,
        })
    }
}

/// The most points a `ui.line` draws.
const MOST_POINTS: usize = 2000;

impl Build for Line {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "points", "min", "max", "baseline", "area", "dots", "stroke", "dashed", "width", "height",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree) -> Result<Self, Error> {
        let points: Vec<f32> = fields.need("points")?;
        if points.len() > MOST_POINTS {
            return Err(fields
                .cx()
                .key("points")
                .fail(format!("at most {MOST_POINTS} points")));
        }
        if points.iter().any(|value| !value.is_finite()) {
            return Err(fields.cx().key("points").fail("points are numbers"));
        }
        let value = -1.0e12..=1.0e12;
        Ok(Self {
            look: Look::from_fields(fields)?,
            points,
            min: fields.number("min", value.clone())?,
            max: fields.number("max", value.clone())?,
            baseline: fields.number("baseline", value)?,
            area: fields.get("area")?.unwrap_or(false),
            dots: fields.get("dots")?,
            stroke: fields.number("stroke", 0.5..=8.0)?.unwrap_or(1.5),
            dashed: fields.get("dashed")?.unwrap_or(false),
            width: fields.number("width", PIXELS)?,
            height: fields.number("height", PIXELS)?,
        })
    }
}

/// The most lines a `ui.paths` draws, and points each line has.
const MOST_PATHS: usize = 500;
const MOST_CORNERS: usize = 200;
/// How a `dashed` line is drawn, and how long each part of a `dash` may be.
const DASH: [f32; 2] = [4.0, 3.0];
const DASHES: std::ops::RangeInclusive<f32> = 1.0..=64.0;

impl Build for Paths {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &["paths", "width", "height"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree) -> Result<Self, Error> {
        let paths: Vec<Polyline> = fields.get("paths")?.unwrap_or_default();
        if paths.len() > MOST_PATHS {
            return Err(fields
                .cx()
                .key("paths")
                .fail(format!("at most {MOST_PATHS} paths")));
        }
        Ok(Self {
            look: Look::from_fields(fields)?,
            paths,
            width: fields.number("width", PIXELS)?,
            height: fields.number("height", PIXELS)?,
        })
    }
}

/// `{ points = { x1, y1, x2, y2, ... }, color, stroke, dashed, radius,
/// arrow }`: the points in pixels, flat.
impl Read for Polyline {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&[
            "points", "color", "stroke", "dashed", "dash", "radius", "arrow",
        ]])?;
        let flat: Vec<f32> = fields.need("points")?;
        let points = cx.key("points");
        if !flat.len().is_multiple_of(2) || flat.len() < 4 {
            return Err(
                points.fail("points are x, y pairs, at least two of them: { x1, y1, x2, y2 }")
            );
        }
        if flat.len() / 2 > MOST_CORNERS {
            return Err(points.fail(format!("at most {MOST_CORNERS} points")));
        }
        if flat
            .iter()
            .any(|value| !value.is_finite() || value.abs() > 1e6)
        {
            return Err(points.fail("points are numbers of pixels"));
        }
        let dashed = fields.get("dashed")?.unwrap_or(false);
        let dash = match fields.get::<Vec<f32>>("dash")?.as_deref() {
            None => dashed.then_some(DASH),
            Some(&[on, off]) if [on, off].iter().all(|length| DASHES.contains(length)) => {
                Some([on, off])
            },
            Some(_) => {
                return Err(cx.key("dash").fail(
                    "a dash is { drawn, left out }, each 1 to 64 pixels: { 2, 4 } for dots",
                ));
            },
        };
        Ok(Self {
            points: flat.as_chunks::<2>().0.to_vec(),
            color: fields.get("color")?,
            stroke: fields.number("stroke", 0.5..=4096.0)?.unwrap_or(1.5),
            dash,
            radius: fields.number("radius", 0.0..=64.0)?.unwrap_or(0.0),
            arrow: fields.get("arrow")?,
        })
    }
}

impl Build for Hatch {
    const KEYS: &'static [&'static [&'static str]] =
        &[TYPE, LOOK, &["gap", "width", "height", "grow"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree) -> Result<Self, Error> {
        Ok(Self {
            look: Look::from_fields(fields)?,
            gap: fields.number("gap", 2.0..=64.0)?.unwrap_or(6.0),
            width: fields.number("width", PIXELS)?,
            height: fields.number("height", PIXELS)?,
            grow: fields.get("grow")?.unwrap_or(false),
        })
    }
}

impl Build for Progress {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "value", "busy", "tone", "width", "height", "grow",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree) -> Result<Self, Error> {
        Ok(Self {
            look: Look::from_fields(fields)?,
            value: fields.number("value", 0.0..=1.0)?,
            busy: fields.get("busy")?.unwrap_or(false),
            tone: fields.get("tone")?,
            width: fields.number("width", PIXELS)?,
            height: fields.number("height", PIXELS)?,
            grow: fields.get("grow")?.unwrap_or(false),
        })
    }
}

impl Build for Image {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, ATTACHED, &[
        "src", "width", "height", "fit", "zoom", "center", "measure", "overlay",
    ]];

    fn build(_: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let center = fields
            .get::<Vec<f32>>("center")?
            .map(|center| match center[..] {
                [x, y] => Ok([x, y]),
                _ => Err(fields.cx().key("center").fail(
                    "`center` is { x, y }, two fractions of the picture, such as { 0.5, 0.5 }",
                )),
            })
            .transpose()?;
        Ok(Self {
            look: Look::from_fields(fields)?,
            src: fields.need::<ImageSrc>("src")?.0,
            width: fields.number("width", PIXELS)?,
            height: fields.number("height", PIXELS)?,
            fit: fields.get("fit")?.unwrap_or(Fit::Contain),
            zoom: fields.number("zoom", 0.001..=1000.0)?,
            center,
            measure: fields.get("measure")?,
            to: fields.get("to")?,
            overlay: tree.list(fields, "overlay")?,
            extras: Extras::from_fields(fields)?,
        })
    }
}

/// An image's `src`: a file. The host has no HTTP client, and a view must
/// not make the app fetch things, so a URL is refused with what to do.
struct ImageSrc(String);

impl Read for ImageSrc {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let src = String::read(value, cx)?;
        let scheme = src
            .split_once("://")
            .map(|(scheme, _)| scheme)
            .filter(|scheme| {
                !scheme.is_empty()
                    && scheme
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
            });
        if let Some(scheme) = scheme {
            return Err(cx.fail(format!(
                "images are files, not {scheme}:// URLs; have a provider download it to a \
                 cache and pass the path"
            )));
        }
        if src.trim().is_empty() {
            return Err(cx.fail("an empty path"));
        }
        Ok(Self(src))
    }
}

/// Why `name` is no icon, with the bundled names closest to it rather than
/// all of them, which would bury the message.
fn unknown_icon(name: &str) -> String {
    let close: Vec<&str> = ICONS
        .iter()
        .copied()
        .filter(|icon| {
            icon.contains(name)
                || name.contains(icon)
                || icon
                    .split('-')
                    .any(|part| part.len() > 2 && name.contains(part))
                || crate::schema::edits(icon, name) <= 2
        })
        .take(6)
        .collect();
    let all = "see `IconName` in types/moonframe.d.luau for all of them";
    if close.is_empty() {
        format!("no icon named `{name}`; {all}")
    } else {
        format!(
            "no icon named `{name}`; close ones: {}; {all}",
            close.join(", ")
        )
    }
}

impl Read for IconName {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let name = String::read(value, cx)?;
        let icon = Self::new(&name).ok_or_else(|| {
            cx.fail(unknown_icon(&name)).with(|detail| {
                let close = crate::schema::nearest(&name, ICONS.iter().copied());
                detail.suggestion =
                    (!close.is_empty()).then(|| format!("close icon names: {}", close.join(", ")));
            })
        })?;
        note(&icon);
        Ok(icon)
    }
}
