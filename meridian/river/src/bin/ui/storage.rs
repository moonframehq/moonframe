//! Checkpoints for the two durable apps. Call from the worker process.
// keep-sorted start
mod disk;
#[cfg(test)]
mod tests;
// keep-sorted end

use {
    self::disk::{Disk, Format, invalid},
    serde_json::{Value, json},
    std::{io, path::Path},
};

type Rows = Vec<(String, bool)>;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Checkpoint {
    // keep-sorted start
    Tally { count: i64, step: i64 },
    Tasks(Rows),
    // keep-sorted end
}

#[derive(Clone, PartialEq)]
struct Tally {
    count: i64,
    step: i64,
}

impl Format for Tally {
    const NAME: &str = ".meridian-tally.json";
    const SUBDIR: Option<&'static str> = Some(".meridian-tally");

    fn decode(bytes: &[u8]) -> io::Result<Self> {
        let value: Value = serde_json::from_slice(bytes)?;
        Ok(Self {
            count: value["count"].as_i64().ok_or_else(invalid)?,
            step: value["step"].as_i64().ok_or_else(invalid)?,
        })
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        if !(0..=999_999).contains(&self.count) || !matches!(self.step, 1 | 5 | 10) {
            return Err(invalid());
        }
        Ok(serde_json::to_vec(&json!({
            "count": self.count,
            "step": self.step,
        }))?)
    }
}

enum Backend {
    // keep-sorted start
    Tally(Disk<Tally>),
    Tasks(Disk<Rows>),
    // keep-sorted end
}

pub(super) struct Storage(Backend);

impl Storage {
    /// Hold the app's exclusive directory lock until this handle is dropped.
    pub(super) fn open(home: &Path, id: &str) -> io::Result<Self> {
        match id {
            "tasks" => Ok(Self(Backend::Tasks(Disk::open(home)?))),
            "tally" => Ok(Self(Backend::Tally(Disk::open(home)?))),
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }

    /// Last accepted snapshot. Only a missing file gives None.
    pub(super) fn load(&self) -> Option<Checkpoint> {
        match &self.0 {
            Backend::Tasks(disk) => disk.load().cloned().map(Checkpoint::Tasks),
            Backend::Tally(disk) => disk.load().map(|tally| Checkpoint::Tally {
                count: tally.count,
                step: tally.step,
            }),
        }
    }

    pub(super) fn save(&mut self, state: &Checkpoint) -> io::Result<()> {
        match (&mut self.0, state) {
            (Backend::Tasks(disk), Checkpoint::Tasks(rows)) => disk.save(rows),
            (Backend::Tally(disk), Checkpoint::Tally { count, step }) => disk.save(&Tally {
                count: *count,
                step: *step,
            }),
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }
}
