//! `app:record`: the window is recorded as what it is drawn from, to be drawn
//! again as a film.

/// Declares what `app:record` takes, each once, by the name it has there.
macro_rules! records {
    ($($(#[$doc:meta])* $name:literal => $record:ident,)*) => {
        /// What `app:record` asks.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Record {
            $($(#[$doc])* $record,)*
        }

        impl Record {
            pub const NAMES: &'static [&'static str] = &[$($name,)*];

            pub fn parse(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$record),)*
                    _ => None,
                }
            }
        }
    };
}

records! {
    /// Starts a short recording, meant to be shown: once stopped, it is made
    /// into a smooth film.
    "clip" => Clip,
    /// Starts a long one, which leaves out what was said.
    "day" => Day,
    /// Stops, and keeps nothing.
    "discard" => Discard,
    /// Makes a film of the last long one.
    "film" => Film,
    /// The controls opened: what follows is not worth showing if it ends in
    /// a stop.
    "menu" => Menu,
    "pause" => Pause,
    "resume" => Resume,
    /// Shows the last film in its folder.
    "show" => Show,
    "stop" => Stop,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_reads_as_something_else() {
        let read: Vec<Record> = (Record::NAMES.iter())
            .filter_map(|name| Record::parse(name))
            .collect();
        assert_eq!(read.len(), Record::NAMES.len());
        for (at, record) in read.iter().enumerate() {
            assert!(!read[..at].contains(record), "{record:?}");
        }
        assert_eq!(Record::parse("Clip"), None);
    }
}
