//! Compatibility adapter for the original Tasks worker.
#[path = "../ui/storage/disk.rs"]
mod disk;

use {
    self::disk::Disk,
    super::Rows,
    std::{io, path::Path},
};

#[cfg(test)]
pub(super) const NAME: &str = <Rows as disk::Format>::NAME;

pub(super) struct Store(Disk<Rows>);

impl Store {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        Disk::open(path).map(Self)
    }

    pub(super) fn rows(&self) -> Rows {
        self.0.load().cloned().unwrap_or_default()
    }

    pub(super) fn save(&mut self, rows: &Rows) -> io::Result<()> {
        self.0.save(rows)
    }
}
