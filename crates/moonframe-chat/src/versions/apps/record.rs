//! The Mac app a saved UI is exported as, in its record: who it is, the next
//! build, and how far an export got. Nothing here reads or writes a file.

use {
    moonframe_export::Digest,
    moonframe_player_kit::Identity,
    serde::{Deserialize, Serialize},
    std::path::{Path, PathBuf},
};

/// One export, a UUID as an app's identity is.
pub(super) type ExportId = Identity;

const PENDING: &str = "An export of this app is not finished yet.";

/// `app` in a saved UI's record. Never in a copy sent to someone.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Exported {
    pub(super) identity: Identity,
    /// Grows as one is reserved, so none is used twice.
    next_build: u64,
    /// What it was last exported with, for the sheet to start from.
    pub(super) look: Look,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Pending>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) published: Option<Published>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(super) struct Look {
    pub(super) title: String,
    pub(super) version: String,
    /// None for a picture, which is picked again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) color: Option<String>,
}

/// How far an export got. Only a verified one has a digest, and only that
/// lets an image be put in place.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase", tag = "phase")]
pub(super) enum Pending {
    Reserved(Reservation),
    Verified(Verified),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Reservation {
    pub(super) export: ExportId,
    pub(super) build: u64,
    /// The saved UI's revision it is made from.
    pub(super) revision: u64,
    pub(super) destination: PathBuf,
    /// The release of the player inside, and the format of its content.
    pub(super) player: String,
    pub(super) format: u32,
    /// The saved UI was made for this export, and goes if nothing comes of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) forked: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Verified {
    #[serde(flatten)]
    pub(super) reservation: Reservation,
    pub(super) digest: Digest,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Published {
    #[serde(flatten)]
    pub(super) verified: Verified,
    pub(super) version: String,
    /// In Unix milliseconds.
    pub(super) at: u64,
}

impl Reservation {
    /// Where its image is made: on the destination's volume, so putting it in
    /// place only renames it. By its id, so a later launch can remove it.
    pub(super) fn staging(&self) -> Option<PathBuf> {
        let folder = self.destination.parent()?;
        Some(folder.join(format!(".moonframe-export-{}", self.export)))
    }
}

impl Pending {
    pub(super) fn reservation(&self) -> &Reservation {
        match self {
            Self::Reserved(reservation) => reservation,
            Self::Verified(verified) => &verified.reservation,
        }
    }
}

impl Exported {
    pub(super) fn new() -> Self {
        Self {
            identity: Identity::random(),
            next_build: 1,
            look: Look::default(),
            pending: None,
            published: None,
        }
    }

    pub(super) fn next_build(&self) -> u64 {
        self.next_build
    }

    pub(super) fn pending(&self) -> Option<&Pending> {
        self.pending.as_ref()
    }

    /// Takes the next build for an export of `revision` to `destination`.
    pub(super) fn reserve(
        &mut self,
        revision: u64,
        destination: &Path,
        player: &str,
        look: Look,
    ) -> Result<&mut Reservation, String> {
        if self.pending.is_some() {
            return Err(PENDING.to_owned());
        }
        let build = self.next_build;
        self.next_build = build.checked_add(1).ok_or("no build numbers are left")?;
        self.look = look;
        let pending = self.pending.insert(Pending::Reserved(Reservation {
            export: ExportId::random(),
            build,
            revision,
            destination: destination.to_owned(),
            player: player.to_owned(),
            format: moonframe_player_kit::FORMAT,
            forked: false,
        }));
        match pending {
            Pending::Reserved(reservation) => Ok(reservation),
            Pending::Verified(_) => Err(PENDING.to_owned()),
        }
    }

    /// `export`'s image is made and checked: what may be put in place.
    pub(super) fn verify(&mut self, export: ExportId, digest: Digest) -> Result<Verified, String> {
        let Some(Pending::Reserved(reservation)) = &self.pending else {
            return Err("This export is no longer waiting.".to_owned());
        };
        if reservation.export != export {
            return Err("Another export took this one’s place.".to_owned());
        }
        let verified = Verified {
            reservation: reservation.clone(),
            digest,
        };
        self.pending = Some(Pending::Verified(verified.clone()));
        Ok(verified)
    }

    /// The image of `export` is at its destination. Says so and lets the
    /// reservation go at once.
    pub(super) fn publish(&mut self, export: ExportId, at: u64) -> Result<(), String> {
        match self.pending.take() {
            Some(Pending::Verified(verified)) if verified.reservation.export == export => {
                self.published = Some(Published {
                    verified,
                    version: self.look.version.clone(),
                    at,
                });
                Ok(())
            },
            other => {
                self.pending = other;
                Err("This export was not verified.".to_owned())
            },
        }
    }

    /// Lets `export` go. Its build is not used again.
    pub(super) fn retire(&mut self, export: ExportId) -> Option<Reservation> {
        let pending = self
            .pending
            .take_if(|pending| pending.reservation().export == export)?;
        Some(pending.reservation().clone())
    }
}
