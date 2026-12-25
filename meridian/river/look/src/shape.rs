use {
    mlua::{Result, Table, Value},
    tiny_skia::Color,
};

/// What a click on a shape does. The window manager gives names meaning.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Hit {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Color),
    /// Top to bottom, or left to right when `across`.
    Gradient {
        from: Color,
        to: Color,
        across: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Corner radii are clockwise from the top left.
    Rect {
        radius: [f32; 4],
    },
    Ellipse,
    /// Points relative to the shape's origin.
    Poly {
        points: Vec<(f32, f32)>,
        open: bool,
    },
    Text {
        text: String,
        size: f32,
        bold: bool,
        mono: bool,
        align: Align,
    },
    /// A picture from the look's folder, repeated when `tile`.
    Image {
        src: String,
        tile: bool,
    },
    /// A soft shadow around the rectangle, `spread` pixels wide.
    Shadow {
        radius: f32,
        spread: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub fill: Option<Fill>,
    pub stroke: Option<(Color, f32)>,
    pub kind: Kind,
}

// Generous for a desktop, small enough that a mistake cannot exhaust memory.
const LIMIT: f32 = 16_384.0;
const MAX_POINTS: usize = 4_096;
const MAX_TEXT: usize = 1_024;

fn bad<T>(message: impl Into<String>) -> Result<T> {
    Err(mlua::Error::runtime(message.into()))
}

fn number(t: &Table, key: &str, default: f32) -> Result<f32> {
    let value = t.get::<Option<f32>>(key)?.unwrap_or(default);
    if !value.is_finite() || value.abs() > LIMIT {
        return bad(format!("{key} is out of range"));
    }
    Ok(value)
}

pub(crate) fn color(text: &str) -> Result<Color> {
    let digits = text.strip_prefix('#').unwrap_or_default();
    if digits.is_ascii()
        && matches!(digits.len(), 6 | 8)
        && let Ok(value) = u32::from_str_radix(digits, 16)
    {
        let rgba = if digits.len() == 6 {
            value << 8 | 0xff
        } else {
            value
        };
        let [r, g, b, a] = rgba.to_be_bytes();
        return Ok(Color::from_rgba8(r, g, b, a));
    }
    bad(format!("expected #rrggbb or #rrggbbaa, got {text:?}"))
}

fn fill(value: Value) -> Result<Option<Fill>> {
    match value {
        Value::Nil => Ok(None),
        Value::String(s) => Ok(Some(Fill::Solid(color(&s.to_str()?)?))),
        Value::Table(t) => Ok(Some(Fill::Gradient {
            from: color(&t.get::<String>("from")?)?,
            to: color(&t.get::<String>("to")?)?,
            across: t.get::<Option<bool>>("across")?.unwrap_or(false),
        })),
        other => bad(format!("fill cannot be a {}", other.type_name())),
    }
}

fn radius(value: Value) -> Result<[f32; 4]> {
    let radii = match value {
        Value::Nil => [0.0; 4],
        Value::Integer(n) => [n as f32; 4],
        Value::Number(n) => [n as f32; 4],
        Value::Table(t) => [t.get(1)?, t.get(2)?, t.get(3)?, t.get(4)?],
        other => return bad(format!("radius cannot be a {}", other.type_name())),
    };
    if radii.iter().any(|r| !(0.0..=LIMIT).contains(r)) {
        return bad("radius is out of range");
    }
    Ok(radii)
}

fn points(t: &Table) -> Result<Vec<(f32, f32)>> {
    let list: Table = t.get("points")?;
    let len = list.raw_len();
    if !len.is_multiple_of(2) || !(4..=MAX_POINTS * 2).contains(&len) {
        return bad("points needs x, y pairs");
    }
    let mut points = Vec::with_capacity(len / 2);
    for i in (1..=len).step_by(2) {
        let (x, y): (f32, f32) = (list.get(i)?, list.get(i + 1)?);
        if !(x.abs() <= LIMIT && y.abs() <= LIMIT) {
            return bad("a point is out of range");
        }
        points.push((x, y));
    }
    Ok(points)
}

impl Shape {
    /// Read one shape table, offset by its group's origin.
    pub(crate) fn read(t: &Table, dx: f32, dy: f32) -> Result<(Self, Option<Hit>)> {
        let name: String = t.get::<Option<String>>("kind")?.unwrap_or("rect".into());
        let kind = match name.as_str() {
            "rect" => Kind::Rect {
                radius: radius(t.get("radius")?)?,
            },
            "ellipse" => Kind::Ellipse,
            "poly" => Kind::Poly {
                points: points(t)?,
                open: t.get::<Option<bool>>("open")?.unwrap_or(false),
            },
            "text" => {
                let mut text: String = t.get("text")?;
                if text.len() > MAX_TEXT {
                    let end = text.floor_char_boundary(MAX_TEXT);
                    text.truncate(end);
                }
                Kind::Text {
                    text,
                    size: number(t, "size", 13.0)?.clamp(1.0, 256.0),
                    bold: t.get::<Option<bool>>("bold")?.unwrap_or(false),
                    mono: t.get::<Option<bool>>("mono")?.unwrap_or(false),
                    align: match t.get::<Option<String>>("align")?.as_deref() {
                        None | Some("left") => Align::Left,
                        Some("center") => Align::Center,
                        Some("right") => Align::Right,
                        Some(other) => return bad(format!("unknown align {other:?}")),
                    },
                }
            },
            "image" => Kind::Image {
                src: t.get("src")?,
                tile: t.get::<Option<bool>>("tile")?.unwrap_or(false),
            },
            "shadow" => Kind::Shadow {
                radius: number(t, "radius", 0.0)?.max(0.0),
                spread: number(t, "spread", 20.0)?.clamp(1.0, 128.0),
            },
            other => return bad(format!("unknown shape kind {other:?}")),
        };
        let stroke = match t.get::<Option<String>>("stroke")? {
            Some(c) => Some((color(&c)?, number(t, "stroke_width", 1.0)?.max(0.0))),
            None => None,
        };
        let shape = Self {
            x: number(t, "x", 0.0)? + dx,
            y: number(t, "y", 0.0)? + dy,
            width: number(t, "width", 0.0)?.max(0.0),
            height: number(t, "height", 0.0)?.max(0.0),
            fill: fill(t.get("fill")?)?,
            stroke,
            kind,
        };
        let hit = t.get::<Option<String>>("hit")?.map(|name| Hit {
            name,
            x: shape.x,
            y: shape.y,
            width: shape.width,
            height: shape.height,
        });
        Ok((shape, hit))
    }
}
