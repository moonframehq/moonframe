//! The file: a line of JSON for each event, `[milliseconds, event]`, in
//! zstd. One cut short, as when the app is killed, reads up to its last flush.

use {
    crate::Event,
    std::{
        fs::{DirBuilder, File, OpenOptions},
        io::{self, BufRead, BufReader, BufWriter, Write},
        path::Path,
    },
};

const LEVEL: i32 = 6;

/// A new file only the user can read, where there may be none yet: a
/// recording shows all they did.
pub fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// The same for a folder, made with those above it.
pub fn private_folder(path: &Path) -> io::Result<()> {
    let mut folder = DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.create(path)
}

pub struct Writer {
    out: zstd::Encoder<'static, BufWriter<File>>,
    /// Bytes given, before they were packed.
    plain: u64,
}

impl Writer {
    /// A new log at `path`, where there may be none yet.
    pub fn create(path: &Path) -> io::Result<Self> {
        let file = private_file(path)?;
        // Until it is written out nobody takes it for one left behind. Not
        // every disk has locks, and on Windows one keeps readers out too.
        #[cfg(unix)]
        let _ = file.try_lock();
        Ok(Self {
            out: zstd::Encoder::new(BufWriter::new(file), LEVEL)?,
            plain: 0,
        })
    }

    pub fn write(&mut self, at_ms: u64, event: &Event) -> io::Result<()> {
        let mut line = serde_json::to_vec(&(at_ms, event))?;
        line.push(b'\n');
        self.plain += line.len() as u64;
        self.out.write_all(&line)
    }

    /// Puts all so far on the disk, readable.
    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()?;
        self.out.get_mut().flush()
    }

    pub fn plain(&self) -> u64 {
        self.plain
    }

    pub fn finish(self) -> io::Result<()> {
        self.out.finish()?.flush()
    }
}

/// The events of a log, in order.
pub struct Reader {
    lines: BufReader<zstd::Decoder<'static, BufReader<File>>>,
    line: Vec<u8>,
}

impl Reader {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            lines: BufReader::new(zstd::Decoder::new(File::open(path)?)?),
            line: Vec::new(),
        })
    }

    /// The next event, its time and the bytes it took unpacked. `None` at the
    /// end, or where the log was cut short.
    pub fn next_event(&mut self) -> io::Result<Option<(u64, Event, usize)>> {
        self.line.clear();
        match self.lines.read_until(b'\n', &mut self.line) {
            Err(error) if error.kind() != io::ErrorKind::UnexpectedEof => return Err(error),
            _ if self.line.last() != Some(&b'\n') => return Ok(None),
            _ => {},
        }
        let (at, event) = serde_json::from_slice(&self.line)?;
        Ok(Some((at, event, self.line.len())))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_log_cut_short_reads_to_its_last_flush() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        let mut log = Writer::create(&path).unwrap();
        log.write(1, &Event::Move(1., 2.)).unwrap();
        log.write(2, &Event::HostGone("git".into())).unwrap();
        log.flush().unwrap();
        log.write(3, &Event::Move(3., 4.)).unwrap();
        // Never finished.
        std::mem::forget(log);
        let mut reader = Reader::open(&path).unwrap();
        let mut found = Vec::new();
        while let Some((at, event, _)) = reader.next_event().unwrap() {
            found.push((at, event));
        }
        assert_eq!(found, [
            (1, Event::Move(1., 2.)),
            (2, Event::HostGone("git".into()))
        ]);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_a_recording() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("day");
        private_folder(&folder).unwrap();
        let path = folder.join("log");
        Writer::create(&path).unwrap().finish().unwrap();
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&path)), (0o700, 0o600));
    }

    #[test]
    fn a_log_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        Writer::create(&path).unwrap().finish().unwrap();
        assert!(Writer::create(&path).is_err());
    }
}
