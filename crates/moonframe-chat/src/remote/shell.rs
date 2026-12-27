//! A script run on another computer of the user's (see `moonframe-reach`), and a
//! file copied to one.

pub(super) use moonframe_reach::{Fault, MARK, Machine, NO_PROGRAM};

use {
    super::scripts::{self, Place},
    std::{fs::File, io, path::Path},
};

/// Copies `file` to `machine`, where the agent of the chat at `place` may read
/// it; its path on it.
pub(super) fn copy(machine: &Machine, place: &Place, file: &Path) -> Result<String, Fault> {
    let failed = |error: io::Error| Fault::Failed(format!("{}: {error}", file.display()));
    let name = file.file_name().and_then(|name| name.to_str());
    let name = name.filter(|name| !name.chars().any(char::is_control));
    let name = name.ok_or_else(|| Fault::Failed("a file has no plain name".to_owned()))?;
    let read = File::open(file).map_err(failed)?;
    let found = read.metadata().map_err(failed)?;
    if !found.is_file() {
        return Err(Fault::Failed(format!("{name} is not a file")));
    }
    let script = scripts::receive(place, name, found.len());
    let said = machine.feed(&script, read, 8 << 10)?;
    let said = String::from_utf8(said).ok();
    said.and_then(|said| Some(said.lines().next()?.strip_prefix("at ")?.to_owned()))
        .ok_or_else(|| Fault::Failed(format!("{name} was not copied whole")))
}
