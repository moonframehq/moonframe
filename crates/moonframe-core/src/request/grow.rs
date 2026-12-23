//! `app:grow`: room for what a mod is about to show: the window becomes at
//! least `{ width, height }`, in whole points, and never smaller than it is.
//! `"back"` gives that room back once what needed it is gone: the window
//! returns to its size before the grows that made it larger, unless the
//! user has resized it since.

use {
    super::APP,
    crate::{Data, Error},
};

/// The most points a mod may ask for, either way; the window also stays
/// within its screen.
const MAX_GROW: f32 = 4000.0;

/// What `app:grow` asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Room {
    /// At least this wide and high.
    AtLeast { width: f32, height: f32 },
    /// The size before the last grows, if nothing resized it since.
    Back,
}

/// `{ width, height }`, the least the window's content measures, or
/// `"back"`.
pub(super) fn grow(msg: &Data) -> Result<Room, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}grow`: {problem}"));
    let usage = r#"takes { width = <points>, height = <points> } or "back""#;
    let fields = match msg {
        Data::String(word) if word == "back" => return Ok(Room::Back),
        Data::Map(fields) => fields,
        _ => return Err(fail(usage)),
    };
    if let Some(key) = fields
        .keys()
        .find(|key| !matches!(key.as_str(), "width" | "height"))
    {
        return Err(fail(&format!(
            "unknown key `{key}`; it takes width and height"
        )));
    }
    let read = |key: &str| {
        let points = match fields.get(key) {
            Some(Data::Integer(points)) => *points as f32,
            Some(Data::Number(points)) => *points as f32,
            _ => return Err(fail(&format!("needs `{key}`, a number of points"))),
        };
        if !(1.0..=MAX_GROW).contains(&points) {
            return Err(fail(&format!("`{key}` {points} is not within 1 to 4000")));
        }
        Ok(points)
    };
    Ok(Room::AtLeast {
        width: read("width")?,
        height: read("height")?,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn asked(fields: &[(&str, Data)]) -> Data {
        Data::Map(
            fields
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    #[test]
    fn room_is_a_width_and_a_height_or_back() {
        let room = asked(&[
            ("width", Data::Integer(1180)),
            ("height", Data::Number(760.)),
        ]);
        assert_eq!(
            grow(&room),
            Ok(Room::AtLeast {
                width: 1180.,
                height: 760.
            })
        );
        assert_eq!(grow(&"back".into()), Ok(Room::Back));
        for (bad, said) in [
            (asked(&[("width", Data::Integer(900))]), "needs `height`"),
            (
                asked(&[("width", Data::Integer(0)), ("height", Data::Integer(9))]),
                "not within",
            ),
            (asked(&[("wide", Data::Integer(9))]), "unknown key `wide`"),
            (Data::Integer(900), "takes { width"),
            ("forth".into(), "or \"back\""),
        ] {
            let error = grow(&bad).unwrap_err().to_string();
            assert!(error.contains(said), "{error}");
        }
    }
}
