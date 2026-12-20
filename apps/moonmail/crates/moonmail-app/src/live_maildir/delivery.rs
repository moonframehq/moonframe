use {
    super::{Entry, FLAG_SEPARATOR, fingerprint},
    anyhow::{Context, Result, ensure},
    std::{
        fs::{self, File},
        io::Read,
    },
};

fn format_name(entry: &Entry, (seen, star): (bool, bool)) -> String {
    let mut flags: Vec<_> = entry
        .flags
        .chars()
        .filter(|c| !matches!(c, 'S' | 'F'))
        .collect();
    if seen {
        flags.push('S');
    }
    if star {
        flags.push('F');
    }
    flags.sort_unstable();
    format!(
        "{}{FLAG_SEPARATOR}{}{}",
        entry.stem,
        flags.into_iter().collect::<String>(),
        entry.extension
    )
}

#[cfg(unix)]
pub(super) fn read_delivery(entry: &Entry) -> Result<(Vec<u8>, i64)> {
    let file = File::from(rustix::fs::open(
        &entry.path,
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK,
        rustix::fs::Mode::empty(),
    )?);
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && fingerprint(&meta) == entry.fingerprint && meta.len() <= 64 * 1024 * 1024,
        "Maildir file changed or exceeds 64 MiB"
    );
    let mut raw = Vec::new();
    (&file).take(64 * 1024 * 1024 + 1).read_to_end(&mut raw)?;
    ensure!(
        fingerprint(&file.metadata()?) == entry.fingerprint
            && fingerprint(&fs::symlink_metadata(&entry.path)?) == entry.fingerprint,
        "Maildir delivery changed during read"
    );
    Ok((raw, std::os::unix::fs::MetadataExt::mtime(&meta)))
}

#[cfg(not(unix))]
pub(super) fn read_delivery(entry: &Entry) -> Result<(Vec<u8>, i64)> {
    let link_meta = fs::symlink_metadata(&entry.path)?;
    ensure!(
        link_meta.file_type().is_file() && fingerprint(&link_meta) == entry.fingerprint,
        "Maildir file changed or is not a regular file"
    );
    let file = File::open(&entry.path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && fingerprint(&meta) == entry.fingerprint && meta.len() <= 64 * 1024 * 1024,
        "Maildir file changed or exceeds 64 MiB"
    );
    let mut raw = Vec::new();
    (&file).take(64 * 1024 * 1024 + 1).read_to_end(&mut raw)?;
    ensure!(
        fingerprint(&file.metadata()?) == entry.fingerprint
            && fingerprint(&fs::symlink_metadata(&entry.path)?) == entry.fingerprint,
        "Maildir delivery changed during read"
    );
    let mtime = match meta.modified()?.duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(0),
    };
    Ok((raw, mtime))
}

#[cfg(unix)]
pub(super) fn write_flags(entry: &Entry, desired: (bool, bool)) -> Result<()> {
    let parent = entry.path.parent().context("Invalid Maildir path")?;
    let mailbox = parent.parent().context("Invalid Maildir parent")?;
    let open_dir =
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::NOFOLLOW;
    let mode = rustix::fs::Mode::empty();
    let folder = rustix::fs::open(mailbox, open_dir, mode)?;
    let source = rustix::fs::openat(
        &folder,
        parent.file_name().context("Invalid Maildir subdirectory")?,
        open_dir,
        mode,
    )?;
    let cur = rustix::fs::openat(&folder, "cur", open_dir, mode)?;
    let name = format_name(entry, desired);
    ensure!(
        fingerprint(&fs::symlink_metadata(&entry.path)?) == entry.fingerprint,
        "Maildir source changed before flag rename"
    );
    rustix::fs::renameat_with(
        &source,
        entry.path.file_name().context("Invalid Maildir filename")?,
        &cur,
        name,
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    rustix::fs::fsync(&cur)?;
    if parent.ends_with("new") {
        rustix::fs::fsync(&source)?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn write_flags(entry: &Entry, desired: (bool, bool)) -> Result<()> {
    let parent = entry.path.parent().context("Invalid Maildir path")?;
    let mailbox = parent.parent().context("Invalid Maildir parent")?;
    let cur = mailbox.join("cur");
    ensure!(
        fs::symlink_metadata(&cur)?.file_type().is_dir(),
        "Invalid Maildir cur directory"
    );
    ensure!(
        fingerprint(&fs::symlink_metadata(&entry.path)?) == entry.fingerprint,
        "Maildir source changed before flag rename"
    );
    let destination = cur.join(format_name(entry, desired));
    // Hard-link + unlink provides atomic non-clobbering rename semantics on
    // Windows without replacing an existing file at the destination path.
    fs::hard_link(&entry.path, &destination)?;
    if let Err(error) = fs::remove_file(&entry.path) {
        let _ = fs::remove_file(&destination);
        return Err(error.into());
    }
    Ok(())
}
