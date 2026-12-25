//! One connection to each other computer, for all its chats: Sheprd's
//! `sheprd-acp multiplex`, run there over the one login. A channel for each
//! chat would soon be more than a host allows on one.

use {
    super::{
        scripts,
        shell::{Fault, MARK, Machine},
    },
    herdr_chat_protocol::{
        EndpointId,
        mux::{Mux, Stream},
    },
    sheprd_client::SshLane,
    std::{
        collections::HashMap,
        io::{self, Read},
        process::{Child, Stdio},
        sync::{Arc, Mutex, PoisonError},
        thread,
        time::{Duration, Instant},
    },
};

/// How long the program there has to answer. Its login may take 20 s.
const HELLO: Duration = Duration::from_secs(35);
/// One that carries no chat ends after this.
const IDLE: Duration = Duration::from_secs(300);
/// How long its `ssh` may take to end by itself.
const EXIT: Duration = Duration::from_secs(2);
/// How long a failure is every chat's of that computer. Shorter than the
/// first wait before another try, which is then a try of its own.
const AGAIN: Duration = Duration::from_millis(900);
/// The most a login shell may say before the program answers, in bytes.
const NOISE: u64 = 64 << 10;

/// The connections there are, by computer.
#[derive(Default)]
pub(crate) struct Lines(Mutex<HashMap<String, Arc<Mutex<Slot>>>>);

#[derive(Default)]
enum Slot {
    // keep-sorted start
    /// It could not be, and when: the chats that waited for it meanwhile need
    /// not each find out again.
    Failed(Fault, Instant),
    #[default]
    None,
    Up(Up),
    // keep-sorted end
}

struct Up {
    mux: Mux,
    machine: Machine,
    /// The login it was started on (`Machine::generation`).
    generation: u64,
}

impl Lines {
    /// A connection to the chat at `endpoint` on `machine`, on the line there
    /// is or a new one. Chats that ask at once wait for the same line.
    pub(super) fn open(&self, machine: &Machine, endpoint: &EndpointId) -> Result<Stream, Fault> {
        let line = {
            let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(lines.entry(machine.id.clone()).or_default())
        };
        let mut line = line.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = machine.generation();
        if let Slot::Failed(fault, at) = &*line
            && at.elapsed() < AGAIN
        {
            return Err(fault.clone());
        }
        if let Slot::Up(up) = &*line
            && up.machine == *machine
            && up.generation == generation
            && let Ok(stream) = up.mux.open(endpoint)
        {
            return Ok(stream);
        }
        *line = Slot::None;
        machine.try_anew();
        // Its own words for why it can't be: a line that never came up has none.
        let up = (machine.run(&scripts::probe(), 1024)).and_then(|_| start(machine));
        let mux = match up {
            Ok(mux) => mux,
            Err(fault) => {
                *line = Slot::Failed(fault.clone(), Instant::now());
                return Err(fault);
            },
        };
        let stream = mux.open(endpoint).map_err(|error| {
            tracing::debug!("chat: no connection on a new line: {error}");
            Fault::Away
        });
        *line = Slot::Up(Up {
            mux,
            machine: machine.clone(),
            generation: machine.generation(),
        });
        stream
    }

    /// Tries the computer `id` at once, whatever went wrong before.
    pub(super) fn forget_fault(&self, id: &str) {
        let lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(line) = lines.get(id)
            && let Ok(mut line) = line.try_lock()
            && matches!(&*line, Slot::Failed(..))
        {
            *line = Slot::None;
        }
    }

    /// Drops every line: the computer slept, or the network changed, and an
    /// old one would only be found dead after a while.
    pub(super) fn drop_all(&self) {
        let lines: Vec<_> = {
            let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            lines.drain().map(|(_, line)| line).collect()
        };
        for line in lines {
            // One that is held is starting now.
            if let Ok(line) = line.try_lock()
                && let Slot::Up(up) = &*line
            {
                up.mux.shutdown();
            }
        }
    }
}

fn start(machine: &Machine) -> Result<Mux, Fault> {
    let script = format!("printf '%s\\n' '{MARK}'\n{}", scripts::multiplex());
    let (mut command, channel) = machine.command(&script, SshLane::Stream)?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            tracing::debug!("chat: a line to another computer: {error}");
            Fault::Away
        })?;
    let mux = Mux::client();
    let pipes = child.stdout.take().zip(child.stdin.take());
    let ends = mux.clone();
    thread::Builder::new()
        .name("chat-line".to_owned())
        .spawn(move || {
            // Free again once the program has ended.
            let _channel = channel;
            ends.end_when_idle(IDLE);
            reap(child);
        })
        .map_err(|error| Fault::Failed(error.to_string()))?;
    let greeted = pipes
        .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))
        .and_then(|(mut stdout, stdin)| {
            let (receives, sends) = (mux.clone(), mux.clone());
            thread::Builder::new()
                .name("chat-line-in".to_owned())
                .spawn(move || {
                    skip_noise(&mut stdout);
                    let _ = receives.receive_loop(stdout);
                })?;
            thread::Builder::new()
                .name("chat-line-out".to_owned())
                .spawn(move || {
                    let _ = sends.send_loop(stdin);
                    sends.shutdown();
                })?;
            mux.wait_hello(HELLO).map_err(io::Error::other)
        });
    if let Err(error) = greeted {
        tracing::debug!("chat: a line to another computer: {error}");
        let ended = error.to_string();
        mux.shutdown();
        // It was reached just before, so it is its program that won't.
        return Err(match machine.run(&scripts::probe(), 1024) {
            Err(fault) => fault,
            Ok(_) => Fault::Failed(format!("its Sheprd can't carry chats; update it ({ended})")),
        });
    }
    Ok(mux)
}

fn reap(mut child: Child) {
    let deadline = Instant::now() + EXIT;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            _ => return,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads past what the login shell there says first, up to [`MARK`]'s line;
/// false where that never came.
pub(super) fn skip_noise(from: &mut impl Read) -> bool {
    let mark = format!("{MARK}\n").into_bytes();
    let mut last = Vec::new();
    let mut byte = [0];
    // One at a time: what follows the mark is the program's.
    for _ in 0..NOISE {
        if from.read_exact(&mut byte).is_err() {
            return false;
        }
        if last.len() == mark.len() {
            last.remove(0);
        }
        last.push(byte[0]);
        if last == mark {
            return true;
        }
    }
    false
}
