//! Metadata for the system media controls. A mod provides a display
//! title, never a file or a stream address for the host to open.
use crate::{Data, Error};

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub duration: f64,
    pub position: f64,
    /// Zero means paused.
    pub rate: f64,
    pub next: bool,
    pub previous: bool,
}

pub(super) fn parse(msg: &Data) -> Result<Option<NowPlaying>, Error> {
    let fail = |reason: &str| Error::new(format!("app:now-playing: {reason}"));
    if msg == &Data::Bool(false) {
        return Ok(None);
    }
    let Data::Map(fields) = msg else {
        return Err(fail("expected a table or false"));
    };
    let Some(Data::String(title)) = fields.get("title") else {
        return Err(fail("expected a title"));
    };
    if title.trim().is_empty() || title.len() > 1024 {
        return Err(fail("title must be nonempty and at most 1024 bytes"));
    }
    let number = |key: &str| {
        let invalid = || fail(&format!("expected a nonnegative number for {key}"));
        let value = match fields.get(key) {
            Some(Data::Integer(value)) => *value as f64,
            Some(Data::Number(value)) => *value,
            _ => return Err(invalid()),
        };
        (value.is_finite() && value >= 0.)
            .then_some(value)
            .ok_or_else(invalid)
    };
    let enabled = |key: &str| match fields.get(key) {
        Some(Data::Bool(value)) => Ok(*value),
        None => Ok(false),
        _ => Err(fail(&format!("expected a boolean for {key}"))),
    };
    let duration = number("duration")?;
    Ok(Some(NowPlaying {
        title: title.clone(),
        duration,
        position: number("position")?.min(duration),
        rate: number("rate")?,
        next: enabled("next")?,
        previous: enabled("previous")?,
    }))
}

#[cfg(test)]
mod tests {
    use crate::{Data, Request};

    #[test]
    fn now_playing_accepts_paused_media_and_releases_only_on_false() {
        let read = |msg| Request::parse("now-playing", &msg);
        let info = |rate| {
            Data::Map(
                [
                    ("title".into(), Data::String("Movie".into())),
                    ("duration".into(), Data::Integer(40)),
                    ("position".into(), Data::Number(12.5)),
                    ("rate".into(), Data::Number(rate)),
                    ("next".into(), Data::Bool(true)),
                ]
                .into(),
            )
        };
        let Ok(Request::NowPlaying(Some(item))) = read(info(0.)) else {
            panic!("expected a media session")
        };
        assert!(item.next && !item.previous);
        assert_eq!(item.position, 12.5);
        assert!(read(info(-1.)).is_err());
        assert!(read(info(f64::NAN)).is_err());
        assert!(read(Data::Bool(true)).is_err());
        assert_eq!(
            read(Data::Bool(false)).ok(),
            Some(Request::NowPlaying(None))
        );
    }
}
