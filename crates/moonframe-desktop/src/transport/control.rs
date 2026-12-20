//! Opt-in interactive transport controls (pause, resume, seek, status) over
//! the same private Unix socket pair. Backward compatible with `serve` and
//! `Peer::play`: callers that do not opt in use the original v1 sequence.
//!
//! While paused, both sides block cleanly on socket `read()` with zero idle
//! wakeups or polling timers. Either side exiting delivers kernel EOF right away.
use {
    super::{
        ACTIVE_STEP, MAX_BYTES, TIMEOUT, VERSION, WINDOW,
        frame::{CHUNK, Channel, Control, Frame},
        invalid,
        peer::{Outcome, Peer},
        stream::{Playback, public_code},
        valid_id,
    },
    crate::lock,
    std::{
        io,
        os::{fd::AsFd, unix::net::UnixStream},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    },
};

const STATUS_INTERVAL: Duration = Duration::from_millis(100);

/// Public playhead snapshot sent from the playback child to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportStatus {
    pub playing: bool,
    pub position: u64,
    pub total: u64,
    pub sample_rate: u32,
}

/// Opt-in interactive playback session. Dropping it must stop audio.
pub trait ControlledPlayback: Playback {
    fn status(&self) -> TransportStatus;
    fn pause(&mut self) -> Result<TransportStatus, String>;
    fn resume(&mut self) -> Result<TransportStatus, String>;
    fn seek(&mut self, frame: u64) -> Result<TransportStatus, String>;
}

/// Thread-safe handle for sending live pause/resume/seek/cancel commands to a
/// running controlled peer. All calls belong on a worker, never the UI thread.
#[derive(Clone)]
pub struct PeerControl {
    writer: Arc<Mutex<Option<Channel>>>,
    cancelled: Arc<AtomicBool>,
}

impl PeerControl {
    fn new(channel: Channel, cancelled: Arc<AtomicBool>) -> Self {
        Self {
            writer: Arc::new(Mutex::new(Some(channel))),
            cancelled,
        }
    }

    fn close(&self) {
        *lock(&self.writer) = None;
    }

    fn send(&self, msg: Control) -> io::Result<()> {
        let mut guard = lock(&self.writer);
        let Some(channel) = guard.as_mut() else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        channel.send(msg)
    }

    pub fn pause(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.send(Control::Pause {})
    }

    pub fn resume(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.send(Control::Resume {})
    }

    pub fn seek(&self, frame: u64) -> io::Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.send(Control::Seek { frame })
    }

    /// Wake even a paused child immediately without polling.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.send(Control::Cancel {});
    }
}

impl Peer {
    /// Interactive playback over the private socket pair. Runs on a worker.
    /// `on_start` receives a [`PeerControl`] once the child confirms Running.
    /// `on_status` receives every status change (initial, progress, pause, seek).
    pub fn play_controlled(
        self,
        operation: &str,
        wav: &[u8],
        cancelled: &AtomicBool,
        on_start: impl FnOnce(PeerControl),
        mut on_status: impl FnMut(TransportStatus),
    ) -> io::Result<Outcome> {
        self.play_interactive(
            operation,
            wav,
            cancelled,
            on_start,
            Control::Start {},
            |s, _| on_status(s),
        )
    }

    /// Like [`Self::play_controlled`], with a matching [`serve_controlled`] child.
    /// The callback's second argument is true only for a successful seek result,
    /// once per seek in socket order, even when the playhead did not move.
    /// A failed seek terminates playback without acknowledging that command.
    pub fn play_controlled_with_seek_acks(
        self,
        operation: &str,
        wav: &[u8],
        cancelled: &AtomicBool,
        on_start: impl FnOnce(PeerControl),
        on_status: impl FnMut(TransportStatus, bool),
    ) -> io::Result<Outcome> {
        self.play_interactive(
            operation,
            wav,
            cancelled,
            on_start,
            Control::StartWithSeekAcks {},
            on_status,
        )
    }

    fn play_interactive(
        mut self,
        operation: &str,
        wav: &[u8],
        cancelled: &AtomicBool,
        on_start: impl FnOnce(PeerControl),
        start: Control,
        on_status: impl FnMut(TransportStatus, bool),
    ) -> io::Result<Outcome> {
        if !valid_id(operation) || !(1..=MAX_BYTES).contains(&wav.len()) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if cancelled.load(Ordering::Acquire) {
            return Ok(Outcome::Cancelled);
        }
        self.channel.send(Control::Begin {
            operation: operation.to_owned(),
            size: wav.len(),
        })?;
        self.channel.expect(Control::Accepted {})?;
        Ok(self
            .transfer_controlled(operation, wav, cancelled, on_start, start, on_status)
            .unwrap_or(Outcome::Unknown))
    }

    fn transfer_controlled(
        &mut self,
        operation: &str,
        wav: &[u8],
        cancelled: &AtomicBool,
        on_start: impl FnOnce(PeerControl),
        start: Control,
        mut on_status: impl FnMut(TransportStatus, bool),
    ) -> io::Result<Outcome> {
        let mut sent = 0;
        for group in wav.chunks(CHUNK * WINDOW) {
            for chunk in group.chunks(CHUNK) {
                if cancelled.load(Ordering::Acquire) {
                    return self.cancel_before_run();
                }
                self.channel.bytes(chunk)?;
                sent += chunk.len();
            }
            self.channel.expect(Control::Received { size: sent })?;
        }
        if cancelled.load(Ordering::Acquire) {
            return self.cancel_before_run();
        }
        self.channel.send(Control::End {
            operation: operation.to_owned(),
        })?;
        self.channel.expect(Control::Ready {})?;
        if cancelled.load(Ordering::Acquire) {
            return self.cancel_before_run();
        }
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let control = PeerControl::new(self.channel.try_clone()?, cancel_flag.clone());
        self.channel.send(start)?;

        let result =
            self.monitor_controlled(cancelled, &cancel_flag, &control, on_start, &mut on_status);
        control.close();
        result
    }

    fn monitor_controlled(
        &mut self,
        cancelled: &AtomicBool,
        cancel_flag: &AtomicBool,
        control: &PeerControl,
        on_start: impl FnOnce(PeerControl),
        on_status: &mut impl FnMut(TransportStatus, bool),
    ) -> io::Result<Outcome> {
        let mut start = Some(on_start);
        let mut stopping = false;
        let mut paused = false;
        let mut deadline = Instant::now() + TIMEOUT;
        loop {
            let want_cancel =
                cancelled.load(Ordering::Acquire) || cancel_flag.load(Ordering::Acquire);
            if !stopping && want_cancel {
                control.cancel();
                stopping = true;
                paused = false;
                deadline = Instant::now() + TIMEOUT;
            }
            let frame = if paused && !stopping && start.is_none() {
                // Zero idle wakeups while paused: block on kernel read until
                // a command response arrives or the child exits (EOF).
                Some(self.channel.recv_blocking()?)
            } else {
                self.channel.until(deadline, ACTIVE_STEP)?
            };
            match frame {
                None => continue,
                Some(Frame::Control(Control::Running {})) => {
                    let notify = start.take().ok_or_else(invalid)?;
                    notify(control.clone());
                },
                Some(Frame::Control(Control::Status {
                    playing,
                    position,
                    total,
                    sample_rate,
                    seek_ack,
                })) if start.is_none() => {
                    paused = !playing;
                    on_status(
                        TransportStatus {
                            playing,
                            position: position.min(total),
                            total,
                            sample_rate,
                        },
                        seek_ack,
                    );
                },
                Some(Frame::Control(Control::Alive {})) if start.is_none() => {},
                Some(Frame::Control(Control::Completed {})) if start.is_none() => {
                    return Ok(Outcome::Completed);
                },
                Some(Frame::Control(Control::Failed { code })) if public_code(&code) == code => {
                    return Ok(Outcome::Failed(code));
                },
                Some(Frame::Control(Control::Cancelled {}))
                    if stopping || cancel_flag.load(Ordering::Acquire) =>
                {
                    return Ok(Outcome::Cancelled);
                },
                _ => return Err(invalid()),
            }
            if !stopping {
                deadline = Instant::now() + TIMEOUT;
            }
        }
    }

    fn cancel_before_run(&mut self) -> io::Result<Outcome> {
        self.channel.send(Control::Cancel {})?;
        self.channel.expect(Control::Cancelled {})?;
        Ok(Outcome::Cancelled)
    }
}

/// Child entry point for interactive playback. Backward compatible with `serve`.
pub fn serve_controlled<P: ControlledPlayback>(
    start: impl FnOnce(&[u8]) -> Result<P, String>,
) -> io::Result<()> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    socket.peer_addr()?;
    serve_controlled_socket(socket, start)
}

fn serve_controlled_socket<P: ControlledPlayback>(
    socket: UnixStream,
    start: impl FnOnce(&[u8]) -> Result<P, String>,
) -> io::Result<()> {
    let mut channel = Channel::new(socket);
    channel.expect(Control::Hello { version: VERSION })?;
    channel.send(Control::Hello { version: VERSION })?;
    let Frame::Control(Control::Begin { operation, size }) = channel.recv()? else {
        return Err(invalid());
    };
    if !valid_id(&operation) || !(1..=MAX_BYTES).contains(&size) {
        return Err(invalid());
    }
    let mut wav = Vec::new();
    wav.try_reserve_exact(size).map_err(io::Error::other)?;
    channel.send(Control::Accepted {})?;
    let mut chunks = 0;
    loop {
        match channel.recv()? {
            Frame::Control(Control::Cancel {}) => return channel.send(Control::Cancelled {}),
            Frame::Data(data) if data.len() <= size - wav.len() => {
                wav.extend_from_slice(&data);
                chunks += 1;
                if chunks == WINDOW || wav.len() == size {
                    channel.send(Control::Received { size: wav.len() })?;
                    chunks = 0;
                }
            },
            Frame::Control(Control::End { operation: id })
                if id == operation && wav.len() == size =>
            {
                break;
            },
            _ => return Err(invalid()),
        }
    }
    channel.send(Control::Ready {})?;
    let seek_acks = match channel.recv()? {
        Frame::Control(Control::Start {}) => false,
        Frame::Control(Control::StartWithSeekAcks {}) => true,
        Frame::Control(Control::Cancel {}) => return channel.send(Control::Cancelled {}),
        _ => return Err(invalid()),
    };
    let result = start(&wav);
    drop(wav);
    let response = match result {
        Ok(mut player) => {
            channel.send(Control::Running {})?;
            monitor_child(&mut channel, &mut player, seek_acks)?
        },
        Err(code) => failed(&code),
    };
    channel.send(response)
}

fn failed(code: &str) -> Control {
    Control::Failed {
        code: public_code(code).into(),
    }
}

fn status_frame(status: TransportStatus, seek_ack: bool) -> Control {
    Control::Status {
        playing: status.playing,
        position: status.position.min(status.total),
        total: status.total,
        sample_rate: status.sample_rate,
        seek_ack,
    }
}

fn monitor_child(
    channel: &mut Channel,
    player: &mut impl ControlledPlayback,
    seek_acks: bool,
) -> io::Result<Control> {
    let mut last_status = player.status();
    channel.send(status_frame(last_status, false))?;
    let mut last_sent = Instant::now();
    let mut last_alive = Instant::now();

    loop {
        // Check completion even when paused/stopped: seeking to the duration
        // leaves PreviewPlayer without a stream (`playing == false`) while
        // `finished()` is already true, so we must finish instead of parking.
        match player.finished() {
            Ok(true) => {
                let done = player.status();
                if done != last_status {
                    channel.send(status_frame(done, false))?;
                }
                return Ok(Control::Completed {});
            },
            Err(code) => return Ok(failed(&code)),
            Ok(false) => {},
        }

        let incoming = if last_status.playing {
            channel.until(Instant::now() + TIMEOUT, ACTIVE_STEP)?
        } else {
            // Paused: zero idle polling. Sleep in kernel read until a command
            // arrives or the parent closes the socket (EOF).
            Some(channel.recv_blocking()?)
        };

        if let Some(frame) = incoming {
            match frame {
                Frame::Control(Control::Cancel {}) => return Ok(Control::Cancelled {}),
                Frame::Control(Control::Pause {}) => match player.pause() {
                    Ok(status) => {
                        last_status = status;
                        channel.send(status_frame(status, false))?;
                        last_sent = Instant::now();
                        last_alive = last_sent;
                    },
                    Err(code) => return Ok(failed(&code)),
                },
                Frame::Control(Control::Resume {}) => match player.resume() {
                    Ok(status) => {
                        last_status = status;
                        channel.send(status_frame(status, false))?;
                        last_sent = Instant::now();
                        last_alive = last_sent;
                    },
                    Err(code) => return Ok(failed(&code)),
                },
                Frame::Control(Control::Seek { frame }) => match player.seek(frame) {
                    Ok(status) => {
                        last_status = status;
                        channel.send(status_frame(status, seek_acks))?;
                        last_sent = Instant::now();
                        last_alive = last_sent;
                    },
                    Err(code) => return Ok(failed(&code)),
                },
                _ => return Err(invalid()),
            }
            continue;
        }

        // Only reachable while actively playing.
        let current = player.status();
        if current != last_status && last_sent.elapsed() >= STATUS_INTERVAL {
            last_status = current;
            channel.send(status_frame(current, false))?;
            last_sent = Instant::now();
            last_alive = last_sent;
        } else if last_alive.elapsed() >= Duration::from_secs(1) {
            channel.send(Control::Alive {})?;
            last_alive = Instant::now();
        }
    }
}
