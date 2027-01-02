//! Who an exported app is, for as long as its creator updates it.

use {
    serde::{Deserialize, Serialize},
    std::{fmt, str::FromStr},
    uuid::Uuid,
};

/// A random UUID, kept through edits and renames. Written in lowercase.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(into = "String", try_from = "String")]
pub struct Identity(Uuid);

#[derive(Debug, thiserror::Error)]
#[error("not an exported app's identity")]
pub struct NotAnIdentity;

impl Identity {
    pub fn random() -> Self {
        Self(Uuid::new_v4())
    }

    /// The profile its records are kept under.
    pub fn profile(self) -> String {
        format!("player-{self}")
    }

    /// `CFBundleIdentifier`.
    pub fn bundle_id(self) -> String {
        format!("dev.moonframe.app.{}", self.profile())
    }
}

impl From<Identity> for String {
    fn from(identity: Identity) -> Self {
        identity.to_string()
    }
}

impl TryFrom<String> for Identity {
    type Error = NotAnIdentity;

    fn try_from(text: String) -> Result<Self, NotAnIdentity> {
        text.parse()
    }
}

impl fmt::Display for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.as_hyphenated().fmt(f)
    }
}

impl FromStr for Identity {
    type Err = NotAnIdentity;

    /// Only the form it is written in, so one app has one name.
    fn from_str(text: &str) -> Result<Self, NotAnIdentity> {
        let identity = Self(Uuid::parse_str(text).map_err(|_| NotAnIdentity)?);
        (identity.to_string() == text)
            .then_some(identity)
            .ok_or(NotAnIdentity)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_names_its_profile_and_bundle() {
        let text = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let identity: Identity = text.parse().unwrap();
        assert_eq!(identity.profile(), format!("player-{text}"));
        assert_eq!(
            identity.bundle_id(),
            format!("dev.moonframe.app.player-{text}")
        );
        assert!(text.to_uppercase().parse::<Identity>().is_err());
        assert_ne!(Identity::random(), Identity::random());
    }
}
