//! `ui.cells`: a letter per square, and a look per letter.

use {crate::node::read::*, std::collections::BTreeMap};

/// The most squares, and squares in a row.
const MOST_CELLS: usize = 10_000;
const MOST_COLUMNS: i64 = 1_000;

impl Build for Cells {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "cells", "columns", "size", "gap", "radius", "looks",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree) -> Result<Self, Error> {
        let cells: String = fields.need("cells")?;
        let at = fields.cx();
        if !cells.is_ascii() {
            return Err(at.key("cells").fail("cells are ASCII letters, one each"));
        }
        if cells.len() > MOST_CELLS {
            return Err(at.key("cells").fail(format!("at most {MOST_CELLS} cells")));
        }
        let columns: i64 = fields.need("columns")?;
        if !(1..=MOST_COLUMNS).contains(&columns) {
            return Err(at
                .key("columns")
                .fail(format!("a whole number from 1 to {MOST_COLUMNS}")));
        }
        let looks: BTreeMap<String, Named> = fields.need("looks")?;
        let looks = looks
            .into_iter()
            .map(
                |(letter, Named { color, scale })| match *letter.as_bytes() {
                    [letter] if letter.is_ascii() => Ok(CellLook {
                        letter,
                        color,
                        scale,
                    }),
                    _ => Err(at
                        .key("looks")
                        .key(&letter)
                        .fail("a look is named by one ASCII letter")),
                },
            )
            .collect::<Result<_, _>>()?;
        let size = fields.number("size", 1.0..=256.0)?.unwrap_or(14.0);
        Ok(Self {
            look: Look::from_fields(fields)?,
            cells,
            columns: columns as usize,
            size,
            gap: fields.number("gap", 0.0..=64.0)?.unwrap_or(3.0),
            radius: fields.number("radius", 0.0..=128.0)?.unwrap_or(size / 4.0),
            looks,
        })
    }
}

/// A look before its letter is known: a color, or `{ color, scale }`.
struct Named {
    color: crate::Color,
    scale: f32,
}

impl Read for Named {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        if !crate::read::is_table_like(value) {
            return Ok(Self {
                color: Read::read(value, cx)?,
                scale: 1.0,
            });
        }
        let fields = Fields::read(value, cx, &[&["color", "scale"]])?;
        Ok(Self {
            color: fields.need("color")?,
            scale: fields.number("scale", 0.05..=1.0)?.unwrap_or(1.0),
        })
    }
}
