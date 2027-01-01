//! `app:update`: the app's shell draws the offer of a newer release itself,
//! from `app.update`, in place of the pill over the window, and answers it.

use {
    super::APP,
    crate::{Data, Error},
};

tokens! {
    /// What `app:update` asks.
    Update {
        /// The asker draws `app.update` for as long as it is mounted: no pill.
        Draw = "draw",
        /// Takes what is offered: downloads it, then starts again.
        Install = "install",
        /// Puts this version off until a newer one is out.
        Later = "later",
        /// Stops the download; the offer stands.
        Cancel = "cancel",
        /// The user saw what is new in the version running, or put it away.
        Seen = "seen",
    }
}

pub(super) fn update(msg: &Data) -> Result<Update, Error> {
    if let Data::String(name) = msg
        && let Some(update) = Update::parse(name)
    {
        return Ok(update);
    }
    Err(Error::new(format!(
        "`{APP}update` takes one of {}",
        Update::NAMES.join(", ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_each_name_and_nothing_else() {
        for name in Update::NAMES {
            assert!(update(&Data::from(*name)).is_ok(), "{name}");
        }
        assert!(update(&Data::from("reinstall")).is_err());
        assert!(update(&Data::Nil).is_err());
    }
}
