//! A single budget for all system calls in one request or response. The
//! underlying socket timeout alone starts over after every short read.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

pub struct Deadline<'a> {
    stream: &'a UnixStream,
    start: Instant,
    budget: Duration,
}

impl<'a> Deadline<'a> {
    pub fn new(stream: &'a UnixStream, budget: Duration) -> Self {
        Self {
            stream,
            start: Instant::now(),
            budget,
        }
    }

    fn left(&self) -> io::Result<Duration> {
        self.budget
            .checked_sub(self.start.elapsed())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

/// macOS refuses a timeout (EINVAL) once the other end is closed. What it had
/// said can still be read, and nothing waits on such a socket. A zero timeout,
/// the other invalid one, never gets here.
fn unless_closed(set: io::Result<()>) -> io::Result<()> {
    match set {
        Err(error) if cfg!(target_os = "macos") && error.kind() == io::ErrorKind::InvalidInput => {
            Ok(())
        },
        set => set,
    }
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        unless_closed(self.stream.set_read_timeout(Some(self.left()?)))?;
        self.stream.read(buf)
    }
}

impl Write for Deadline<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        unless_closed(self.stream.set_write_timeout(Some(self.left()?)))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::mcp::socket::Deadline,
        std::{
            io::{self, Read as _, Write as _},
            os::unix::net::UnixStream,
            time::Duration,
        },
    };

    #[test]
    fn what_was_said_before_the_other_end_closed_is_read() {
        let (one, mut other) = UnixStream::pair().unwrap();
        other.write_all(b"told").unwrap();
        drop(other);
        let mut frame = Deadline::new(&one, Duration::from_secs(5));
        let mut told = String::new();
        frame.read_to_string(&mut told).unwrap();
        assert_eq!(told, "told");
        assert_eq!(
            frame.write_all(b"x").unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    #[test]
    fn short_reads_and_writes_do_not_renew_the_budget() {
        let (one, mut other) = UnixStream::pair().unwrap();
        let mut frame = Deadline::new(&one, Duration::from_secs(5));
        other.write_all(b"a").unwrap();
        frame.read_exact(&mut [0]).unwrap();
        frame.write_all(b"x").unwrap();
        // Simulate a second fragment arriving after the absolute deadline.
        frame.start -= frame.budget;
        other.write_all(b"b").unwrap();
        assert_eq!(
            frame.read_exact(&mut [0]).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(
            frame.write_all(b"y").unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }
}
