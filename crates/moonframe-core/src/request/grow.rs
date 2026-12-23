//! `app:grow`: room for what a mod is about to show: the window becomes at
//! least `{ width, height }`, in whole points, and never smaller than it is;
//! with `shrink = true` it becomes that size, smaller too, as when what
//! needed the room is gone.

use {
    super::APP,
    crate::{Data, Error},
};

/// The most points a mod may ask for, either way; the window also stays
/// within its screen.
const MAX_GROW: f32 = 4000.0;

/// The size `app:grow` asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub width: f32,
    pub height: f32,
    /// The window may become smaller than it is.
    pub shrink: bool,
}

/// `{ width, height, shrink? }`: the least the window's content measures.
pub(super) fn grow(msg: &Data) -> Result<Room, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}grow`: {problem}"));
    let Data::Map(fields) = msg else {
        return Err(fail("takes { width = <points>, height = <points> }"));
    };
    if let Some(key) = fields
        .keys()
        .find(|key| !matches!(key.as_str(), "width" | "height" | "shrink"))
    {
        return Err(fail(&format!(
            "unknown key `{key}`; it takes width, height and shrink"
        )));
    }
    let shrink = match fields.get("shrink") {
        None => false,
        Some(Data::Bool(shrink)) => *shrink,
        Some(_) => return Err(fail("`shrink` is true or false")),
    };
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
    Ok(Room {
        width: read("width")?,
        height: read("height")?,
        shrink,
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
    fn room_is_a_width_and_a_height() {
        let room = asked(&[
            ("width", Data::Integer(1180)),
            ("height", Data::Number(760.)),
        ]);
        assert_eq!(
            grow(&room),
            Ok(Room {
                width: 1180.,
                height: 760.,
                shrink: false
            })
        );
        let back = asked(&[
            ("width", Data::Integer(680)),
            ("height", Data::Integer(136)),
            ("shrink", Data::Bool(true)),
        ]);
        assert!(grow(&back).unwrap().shrink);
        for (bad, said) in [
            (asked(&[("width", Data::Integer(900))]), "needs `height`"),
            (
                asked(&[("width", Data::Integer(0)), ("height", Data::Integer(9))]),
                "not within",
            ),
            (asked(&[("wide", Data::Integer(9))]), "unknown key `wide`"),
            (Data::Integer(900), "takes { width"),
            (
                asked(&[
                    ("width", Data::Integer(9)),
                    ("height", Data::Integer(9)),
                    ("shrink", Data::Integer(1)),
                ]),
                "true or false",
            ),
        ] {
            let error = grow(&bad).unwrap_err().to_string();
            assert!(error.contains(said), "{error}");
        }
    }
}
