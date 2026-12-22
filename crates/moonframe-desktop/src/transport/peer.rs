use {
    super::{
        ACTIVE_STEP, MAX_BYTES, TIMEOUT, VERSION, WINDOW,
        frame::{CHUNK, Channel, Control, Frame},
        invalid, valid_id,
    },
    std::{
        io,
        os::{fd::OwnedFd, unix::net::UnixStream},
        process::{Child, Command, Stdio},
        sync::atomic::{AtomicBool, Ordering},
        time::Instant,
    },
};

/// Confirmed terminal states and the outcome of losing an admitted peer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    // keep-sorted start
    Cancelled,
    Completed,
    Failed(String),
    /// The helper disappeared or stopped following the protocol after
    /// acceptance. The host must not automatically restart the operation.
    Unknown,
    // keep-sorted end
}

/// A single operation consumes its own process and channel.
pub struct Peer {
    child: Child,
    pub(super) channel: Channel,
}

impl Peer {
    /// Set the child's stdin to a private full-duplex socket. Always release
    /// the Command's copy immediately or peer exit would not deliver EOF.
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        let (local, remote) = UnixStream::pair()?;
        let child = command.stdin(OwnedFd::from(remote)).spawn();
        command.stdin(Stdio::null());
        let mut peer = Self {
            child: child?,
            channel: Channel::new(local),
        };
        peer.channel.send(Control::Hello { version: VERSION })?;
        peer.channel.expect(Control::Hello { version: VERSION })?;
        Ok(peer)
    }

    /// OS process ID for the supervisor's diagnostics, never a credential.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn play(
        self,
        operation: &str,
        wav: &[u8],
        cancelled: &AtomicBool,
        started: impl FnOnce(),
    ) -> io::Result<Outcome> {
        self.play_while(
            operation,
            wav,
            || cancelled.load(Ordering::Acquire),
            started,
        )
    }

    /// Synchronous worker call. Both callbacks run on this worker and
    /// should return promptly. Only the first Running triggers started.
    pub fn play_while(
        mut self,
        operation: &str,
        wav: &[u8],
        mut cancelled: impl FnMut() -> bool,
        started: impl FnOnce(),
    ) -> io::Result<Outcome> {
        if !valid_id(operation) || !(1..=MAX_BYTES).contains(&wav.len()) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if cancelled() {
            return Ok(Outcome::Cancelled);
        }
        self.channel.send(Control::Begin {
            operation: operation.to_owned(),
            size: wav.len(),
        })?;
        self.channel.expect(Control::Accepted {})?;
        Ok(self
            .transfer(operation, wav, cancelled, started)
            .unwrap_or(Outcome::Unknown))
    }

    fn transfer(
        &mut self,
        operation: &str,
        wav: &[u8],
        mut cancelled: impl FnMut() -> bool,
        started: impl FnOnce(),
    ) -> io::Result<Outcome> {
        let mut sent = 0;
        for group in wav.chunks(CHUNK * WINDOW) {
            for chunk in group.chunks(CHUNK) {
                if cancelled() {
                    return self.cancel_transfer();
                }
                self.channel.bytes(chunk)?;
                sent += chunk.len();
            }
            self.channel.expect(Control::Received { size: sent })?;
        }
        if cancelled() {
            return self.cancel_transfer();
        }
        self.channel.send(Control::End {
            operation: operation.to_owned(),
        })?;
        self.channel.expect(Control::Ready {})?;
        if cancelled() {
            return self.cancel_transfer();
        }
        self.channel.send(Control::Start {})?;
        let mut start = Some(started);
        let mut stopping = false;
        let mut deadline = Instant::now() + TIMEOUT;
        loop {
            if !stopping && cancelled() {
                // The helper may have just finished and exited, so the write
                // can fail with its result still queued. The read decides.
                let _ = self.channel.send(Control::Cancel {});
                stopping = true;
                deadline = Instant::now() + TIMEOUT;
            }
            match self.channel.until(deadline, ACTIVE_STEP)? {
                None => continue,
                Some(Frame::Control(Control::Running {})) => {
                    let notify = start.take().ok_or_else(invalid)?;
                    notify();
                },
                Some(Frame::Control(Control::Alive {})) if start.is_none() => {},
                Some(Frame::Control(Control::Completed {})) if start.is_none() => {
                    return Ok(Outcome::Completed);
                },
                Some(Frame::Control(Control::Failed { code }))
                    if super::stream::public_code(&code) == code =>
                {
                    return Ok(Outcome::Failed(code));
                },
                Some(Frame::Control(Control::Cancelled {})) if stopping => {
                    return Ok(Outcome::Cancelled);
                },
                _ => return Err(invalid()),
            }
            if !stopping {
                deadline = Instant::now() + TIMEOUT;
            }
        }
    }

    fn cancel_transfer(&mut self) -> io::Result<Outcome> {
        self.channel.send(Control::Cancel {})?;
        self.channel.expect(Control::Cancelled {})?;
        Ok(Outcome::Cancelled)
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        // The helper owns no state to persist. For a confirmed result it
        // has already released its audio stream before sending the reply.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
