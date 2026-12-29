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

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.stream.set_read_timeout(Some(self.left()?)) {
            Ok(()) => self.stream.read(buf),
            // macOS rejects socket options after the peer closes. Drain any
            // queued reply without risking a blocking read with no timeout.
            #[cfg(target_os = "macos")]
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
                use rustix::net::{RecvFlags, recv};
                let (read, _) = recv(self.stream, buf, RecvFlags::DONTWAIT)?;
                Ok(read)
            },
            Err(error) => Err(error),
        }
    }
}

impl Write for Deadline<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_remains_readable_after_the_sender_closes() {
        let (one, mut other) = UnixStream::pair().unwrap();
        other.write_all(b"done\n").unwrap();
        drop(other);

        let mut reply = Deadline::new(&one, Duration::from_secs(5));
        let mut buf = [0; 2];
        reply.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"do");
        let mut rest = String::new();
        reply.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "ne\n");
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
