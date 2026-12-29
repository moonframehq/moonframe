//! A system Mooncast does not know: it finds nothing.

use {
    crate::apps::{Application, Found},
    std::{
        collections::{HashMap, HashSet},
        path::PathBuf,
    },
};

#[derive(Default)]
pub(crate) struct Board;

impl Board {
    pub(crate) fn read(&mut self) -> Option<(String, Option<String>)> {
        None
    }
}

pub(crate) fn apps(_: &HashMap<String, Found>) -> Option<Vec<Found>> {
    None
}

pub(crate) fn copy(_: &str) {}

pub(crate) fn folders() -> Vec<PathBuf> {
    Vec::new()
}

pub(crate) fn icon(_: &Found) -> Option<Vec<u8>> {
    None
}

pub(crate) fn open(_: &Found) {}

pub(crate) fn running(_: &[Application]) -> HashSet<String> {
    HashSet::new()
}

pub(crate) mod login {
    use std::{io, path::Path};

    pub(crate) fn read() -> Option<String> {
        None
    }

    pub(crate) fn write(_: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn remove() -> io::Result<()> {
        Ok(())
    }

    pub(crate) fn entry(_: &Path, _: Option<&str>) -> Option<String> {
        None
    }

    pub(crate) fn named(_: &str) -> Option<std::path::PathBuf> {
        None
    }
}
