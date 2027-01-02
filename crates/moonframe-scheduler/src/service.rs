//! The running service, as the app that started it sees it.
use std::{io, path::Path};

/// The process serving `dir`. An app that was updated may find the service its
/// older version left running.
pub fn pid(dir: &Path) -> io::Result<Option<i32>> {
    let stream = super::connect(dir)?;
    stream.set_nonblocking(true)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    runtime.block_on(async { Ok(tokio::net::UnixStream::from_std(stream)?.peer_cred()?.pid()) })
}
