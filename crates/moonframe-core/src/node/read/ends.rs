//! A scrolling stack's or list's `at_end`, `scroll_end` and `reach_end`.

use super::*;

/// The keys [`Ends`] reads.
pub(super) const ENDS: &[&str] = &["at_end", "scroll_end", "reach_end", "reach_end_within"];

/// The keys [`ReachEnd`] reads, on its own (a `ui.pane`).
pub(super) const REACH_END: &[&str] = &["reach_end", "reach_end_within", "to"];

impl ReachEnd {
    /// Its `reach_end`, with `to` and `reach_end_within`; `reach_end_within`
    /// alone says nothing and is an error.
    pub(super) fn from_fields(fields: &Fields) -> Result<Option<Self>, Error> {
        let within = fields.number("reach_end_within", PIXELS)?;
        let Some(msg) = fields.get::<Data>("reach_end")? else {
            if within.is_some() {
                return Err(fields.cx().key("reach_end_within").fail(
                    "`reach_end_within` is how near `reach_end` fires; give it `reach_end`",
                ));
            }
            return Ok(None);
        };
        Ok(Some(Self {
            msg,
            to: fields.get("to")?,
            within,
        }))
    }
}

impl Ends {
    /// Its ends for an element that always scrolls (such as `ui.list`).
    pub(super) fn from_scrolling_fields(fields: &Fields) -> Result<Option<Box<Self>>, Error> {
        let ends = Self {
            at_end: fields.get("at_end")?,
            scroll_end: fields.get("scroll_end")?,
            reach_end: ReachEnd::from_fields(fields)?,
        };
        Ok((ends != Self::default()).then(|| Box::new(ends)))
    }

    /// Its ends, if it has `at_end`, `scroll_end` or `reach_end`; they need
    /// `scroll`.
    pub(super) fn from_fields(fields: &Fields) -> Result<Option<Box<Self>>, Error> {
        let Some(ends) = Self::from_scrolling_fields(fields)? else {
            return Ok(None);
        };
        if Frame::from_fields(fields)?.scroll == Scroll::No {
            let key = if ends.at_end.is_some() {
                "at_end"
            } else if ends.scroll_end.is_some() {
                "scroll_end"
            } else {
                "reach_end"
            };
            return Err(fields.cx().key(key).fail(format!(
                "`{key}` is a scrolling row's or column's end; give it `scroll`"
            )));
        }
        Ok(Some(ends))
    }
}
