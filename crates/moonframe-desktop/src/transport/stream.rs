use {
    super::{
        ACTIVE_STEP, MAX_BYTES, TIMEOUT, VERSION, WINDOW,
        frame::{Channel, Control, Frame},
        invalid, valid_id,
    },
    std::{
        io,
        os::{fd::AsFd, unix::net::UnixStream},
        time::{Duration, Instant},
    },
};

/// The child owns one live session. Dropping it must stop audio. Errors are
/// mapped to public codes so neither file names nor device details cross IPC.
pub trait Playback {
    fn finished(&mut self) -> Result<bool, String>;
}

pub(super) fn public_code(code: &str) -> &'static str {
    match code {
        "invalid" => "invalid",
        "too_large" => "too_large",
        "unsupported" => "unsupported",
        "busy" => "busy",
        "disabled" => "disabled",
        "conflict" => "conflict",
        "stale" => "stale",
        "denied" => "denied",
        "unavailable" => "unavailable",
        _ => "device_failed",
    }
}

/// Child entry point. Call before starting the UI and before consuming stdin.
/// The callback receives only complete bytes admitted by the host. The audio
/// decoder must independently enforce its decoded sample limit.
pub fn serve<P: Playback>(start: impl FnOnce(&[u8]) -> Result<P, String>) -> io::Result<()> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    socket.peer_addr()?;
    serve_socket(socket, start)
}

fn serve_socket<P: Playback>(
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
    // Give the sender a final cancellation point before the first side effect.
    channel.send(Control::Ready {})?;
    match channel.recv()? {
        Frame::Control(Control::Start {}) => {},
        Frame::Control(Control::Cancel {}) => return channel.send(Control::Cancelled {}),
        _ => return Err(invalid()),
    }
    let result = start(&wav);
    drop(wav);
    let response = match result {
        Ok(mut player) => {
            channel.send(Control::Running {})?;
            monitor(&mut channel, &mut player)?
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

// Only active playback needs a stream status check. Waiting for input wakes
// immediately on cancellation or parent exit. A lost parent drops the player.
fn monitor(channel: &mut Channel, player: &mut impl Playback) -> io::Result<Control> {
    let mut last = Instant::now();
    loop {
        match player.finished() {
            Ok(true) => return Ok(Control::Completed {}),
            Err(code) => return Ok(failed(&code)),
            Ok(false) => {},
        }
        match channel.until(Instant::now() + TIMEOUT, ACTIVE_STEP)? {
            Some(Frame::Control(Control::Cancel {})) => return Ok(Control::Cancelled {}),
            Some(_) => return Err(invalid()),
            None => {},
        }
        if last.elapsed() >= Duration::from_secs(1) {
            channel.send(Control::Alive {})?;
            last = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests;
