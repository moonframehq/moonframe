use {crate::Error, std::fmt};

/// A document's name, also its file name on disk, so it can't name a path:
/// 1 to 200 of a-z, 0-9, '-', '_' and '.', not starting with '.'.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocId(String);

impl DocId {
    pub fn new(id: impl Into<String>) -> Result<Self, Error> {
        let id = id.into();
        let valid = (1..=200).contains(&id.len())
            && !id.starts_with('.')
            && id.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
            });
        if valid {
            Ok(Self(id))
        } else {
            Err(Error::BadId(id))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DocId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::DocId;

    #[test]
    fn refuses_paths_and_odd_names() {
        for bad in ["", "../x", ".x", "a/b", "Trip", "a b", &"x".repeat(201)] {
            assert!(DocId::new(bad).is_err(), "{bad:?}");
        }
        assert!(DocId::new("trip-stops_2").is_ok());
        assert!(DocId::new("77696e646f772d31.trip").is_ok());
    }
}
