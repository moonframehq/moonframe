//! Length includes the kind byte. Read only the current frame, even when
//! later bytes have already arrived. There is no unbounded read-ahead.
use {
    super::{TIMEOUT, invalid},
    serde::{Deserialize, Serialize},
    std::{
        io::{self, Read, Write},
        os::unix::net::UnixStream,
        time::{Duration, Instant},
    },
};

pub(super) const CHUNK: usize = 64 * 1024;
const JSON: u8 = 1;
const DATA: u8 = 2;

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Control {
    // keep-sorted start
    Accepted {},
    Alive {},
    Begin {
        operation: String,
        size: usize,
    },
    Cancel {},
    Cancelled {},
    Completed {},
    End {
        operation: String,
    },
    Failed {
        code: String,
    },
    Hello {
        version: u8,
    },
    Pause {},
    Ready {},
    Received {
        size: usize,
    },
    Resume {},
    Running {},
    Seek {
        frame: u64,
    },
    Start {},
    StartWithSeekAcks {},
    Status {
        playing: bool,
        position: u64,
        total: u64,
        sample_rate: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        seek_ack: bool,
    },
    // keep-sorted end
}

#[derive(Debug)]
pub(super) enum Frame {
    // keep-sorted start
    Control(Control),
    Data(Vec<u8>),
    // keep-sorted end
}

pub(super) struct Channel(UnixStream);

impl Channel {
    pub(super) fn new(socket: UnixStream) -> Self {
        Self(socket)
    }

    pub(super) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(self.0.try_clone()?))
    }

    pub(super) fn send(&mut self, value: Control) -> io::Result<()> {
        self.write(JSON, &serde_json::to_vec(&value)?)
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.write(DATA, bytes)
    }

    fn write(&mut self, kind: u8, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() || bytes.len() > CHUNK {
            return Err(invalid());
        }
        let mut header = [0; 5];
        header[..4].copy_from_slice(&(bytes.len() as u32 + 1).to_be_bytes());
        header[4] = kind;
        let deadline = Instant::now() + TIMEOUT;
        for mut part in [header.as_slice(), bytes] {
            while !part.is_empty() {
                self.0.set_write_timeout(Some(remaining(deadline)?))?;
                match self.0.write(part) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => part = &part[n..],
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }

    pub(super) fn expect(&mut self, wanted: Control) -> io::Result<()> {
        match self.recv()? {
            Frame::Control(msg) if msg == wanted => Ok(()),
            _ => Err(invalid()),
        }
    }

    pub(super) fn recv(&mut self) -> io::Result<Frame> {
        self.until(Instant::now() + TIMEOUT, TIMEOUT)?
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }

    /// Block without a polling timeout while idle (such as paused playback).
    /// Once the first header byte arrives, the rest of the frame must finish
    /// within `TIMEOUT`. Peer exit delivers EOF immediately.
    pub(super) fn recv_blocking(&mut self) -> io::Result<Frame> {
        self.clear_read_timeout()?;
        let mut header = [0; 5];
        let first = loop {
            match self.0.read(&mut header) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        };
        let deadline = Instant::now() + TIMEOUT;
        self.read(&mut header[first..], deadline)?;
        self.finish_frame(header, deadline)
    }

    /// Only an idle channel may yield None. A partial frame has to finish
    /// within the same deadline, or the entire connection is discarded.
    pub(super) fn until(&mut self, deadline: Instant, idle: Duration) -> io::Result<Option<Frame>> {
        let mut header = [0; 5];
        self.read_timeout(remaining(deadline)?.min(idle))?;
        match self.0.read(&mut header) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => self.read(&mut header[n..], deadline)?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(None);
            },
            Err(e) => return Err(e),
        }
        self.finish_frame(header, deadline).map(Some)
    }

    fn finish_frame(&mut self, header: [u8; 5], deadline: Instant) -> io::Result<Frame> {
        let [a, b, c, d, kind] = header;
        let size = u32::from_be_bytes([a, b, c, d]) as usize;
        if !(2..=CHUNK + 1).contains(&size) || !matches!(kind, JSON | DATA) {
            return Err(invalid());
        }
        let mut payload = vec![0; size - 1];
        self.read(&mut payload, deadline)?;
        match kind {
            JSON => Ok(Frame::Control(
                serde_json::from_slice(&payload).map_err(|_| invalid())?,
            )),
            DATA => Ok(Frame::Data(payload)),
            _ => Err(invalid()),
        }
    }

    fn clear_read_timeout(&self) -> io::Result<()> {
        match self.0.set_read_timeout(None) {
            #[cfg(target_os = "macos")]
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => self.0.set_nonblocking(true),
            result => result,
        }
    }

    // Darwin rejects SO_RCVTIMEO after a Unix peer has closed, even
    // with a final message still queued. Drain those bytes without waiting.
    fn read_timeout(&self, duration: Duration) -> io::Result<()> {
        match self.0.set_read_timeout(Some(duration)) {
            #[cfg(target_os = "macos")]
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => self.0.set_nonblocking(true),
            result => result,
        }
    }

    fn read(&mut self, mut dest: &mut [u8], deadline: Instant) -> io::Result<()> {
        while !dest.is_empty() {
            self.read_timeout(remaining(deadline)?)?;
            match self.0.read(dest) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => dest = &mut dest[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_status_omits_the_opt_in_ack() -> io::Result<()> {
        let wire = r#"{"type":"status","playing":true,"position":1,"total":2,"sample_rate":48000}"#;
        let status: Control = serde_json::from_str(wire)?;
        assert!(matches!(status, Control::Status {
            seek_ack: false,
            ..
        }));
        assert_eq!(serde_json::to_string(&status)?, wire);
        Ok(())
    }

    #[test]
    fn encode_kind_and_length_in_network_order() -> io::Result<()> {
        let (mut raw, peer) = UnixStream::pair()?;
        let mut channel = Channel::new(peer);
        channel.bytes(&[0xff, 0x00])?;
        let mut bytes = [0; 7];
        raw.read_exact(&mut bytes)?;
        assert_eq!(bytes, [0, 0, 0, 3, DATA, 0xff, 0x00]);
        assert!(channel.bytes(&[]).is_err());
        assert!(channel.bytes(&vec![0; CHUNK + 1]).is_err());
        Ok(())
    }

    #[test]
    fn reject_lengths_and_kinds_before_reading_payload() -> io::Result<()> {
        for (size, kind) in [
            (0u32, DATA),
            (1, JSON),
            ((CHUNK + 2) as u32, DATA),
            (u32::MAX, JSON),
            (2, 3),
        ] {
            let (mut raw, peer) = UnixStream::pair()?;
            raw.write_all(&size.to_be_bytes())?;
            raw.write_all(&[kind])?;
            drop(raw);
            assert_eq!(
                Channel::new(peer)
                    .recv()
                    .err()
                    .ok_or_else(|| io::Error::other("expected rejection"))?
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
        Ok(())
    }

    #[test]
    fn reject_non_json_unknown_commands_and_extra_fields() -> io::Result<()> {
        for bad in [
            b"\xff".as_slice(),
            br#"{"type":"run"}"#,
            br#"{"type":"hello","version":1,"app":"player"}"#,
            br#"{"type":"start","path":"/tmp/file"}"#,
            br#"{"type":"end","operation":"a","operation":"b"}"#,
        ] {
            let (source, target) = UnixStream::pair()?;
            Channel::new(source).write(JSON, bad)?;
            assert_eq!(
                Channel::new(target)
                    .recv()
                    .err()
                    .ok_or_else(|| io::Error::other("expected rejection"))?
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
        Ok(())
    }

    #[test]
    fn a_partial_frame_cannot_become_an_idle_channel() -> io::Result<()> {
        for bytes in [b"\0\0".as_slice(), b"\0\0\0\x03\x02\x0a"] {
            let (mut raw, peer) = UnixStream::pair()?;
            raw.write_all(bytes)?;
            let short = Duration::from_millis(50);
            let err = Channel::new(peer)
                .until(Instant::now() + short, short)
                .err()
                .ok_or_else(|| io::Error::other("expected rejection"))?;
            assert!(matches!(
                err.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ));
        }
        Ok(())
    }

    #[test]
    fn reject_eof_inside_a_frame() -> io::Result<()> {
        for bytes in [b"\0\0".as_slice(), b"\0\0\0\x03\x02\x0a"] {
            let (mut raw, peer) = UnixStream::pair()?;
            raw.write_all(bytes)?;
            drop(raw);
            assert_eq!(
                Channel::new(peer)
                    .recv()
                    .err()
                    .ok_or_else(|| io::Error::other("expected rejection"))?
                    .kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
        Ok(())
    }
}
