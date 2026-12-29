//! Where a chat's programs log in with the SSH key made for agents: a socket
//! `ssh` asks as it would an SSH agent, opened when the chat asks for the key
//! and closed once it has not been used for a while. Only a program the chat
//! started is answered, and only with a signature.

// Nothing opens one there: see `Listens::start`.
#![cfg_attr(not(unix), allow(dead_code))]

use {
    crate::agents::Asker,
    moonframe_providers::mcp::socket::Listening,
    std::{
        path::Path,
        time::{Duration, Instant},
    },
};
#[cfg(unix)]
use {
    crate::{agents::Ask, chats, key::blob_of, wire::Talk},
    moonframe_providers::mcp::socket,
    std::{
        io::{Read as _, Write as _},
        os::unix::net::UnixStream,
        sync::atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

/// How long it stays open unused.
pub(crate) const IDLE: Duration = Duration::from_secs(10 * 60);
/// Bound the entire session, even if a client sends valid requests forever.
#[cfg(unix)]
const SESSION: Duration = Duration::from_secs(120);
/// Longest question.
#[cfg(unix)]
const MAX_ASKED: u32 = 256 * 1024;

/// One chat's, until it is dropped.
pub(crate) struct Open {
    /// The chat's program.
    pub pid: u32,
    /// The key it signs with.
    pub public: String,
    pub used: Instant,
    listening: Listening,
}

impl Open {
    #[cfg(not(unix))]
    pub(crate) fn start(_pid: u32, _public: &str, _asker: Asker) -> Result<Self, String> {
        Err("agents log in through a Unix socket so far".to_owned())
    }

    /// Signs with the key `public` for the chat whose program is `pid`; each
    /// signature is asked of the provider, which has the key.
    #[cfg(unix)]
    pub(crate) fn start(pid: u32, public: &str, asker: Asker) -> Result<Self, String> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = socket::address(&format!("key-{}-{serial}.sock", std::process::id()));
        let blob = blob_of(public).ok_or("the key can't be read")?;
        let key = public.to_owned();
        let listening = socket::serve_limited(&path, "ssh-signer", 16, move |stream, stop| {
            if !chats::peer(&stream).is_some_and(|peer| chats::descends(peer, pid)) {
                tracing::warn!("env: a program outside the chat asked for its SSH key: refused");
                return;
            }
            let sign = |data: &[u8]| {
                let (data, public) = (data.to_vec(), key.clone());
                asker.ask(|tell| Ask::Sign {
                    pid,
                    public,
                    data,
                    tell,
                })
            };
            // It went, or said what is no question.
            let _ = talk(stream, stop, &blob, Duration::from_secs(5), sign);
        })?;
        Ok(Self {
            pid,
            public: public.to_owned(),
            used: Instant::now(),
            listening,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.listening.path()
    }

    /// How long until it closes, unless it is used.
    pub(crate) fn left(&self) -> Duration {
        IDLE.saturating_sub(self.used.elapsed())
    }
}

#[cfg(unix)]
fn talk(
    stream: UnixStream,
    stop: &AtomicBool,
    blob: &[u8],
    frame: Duration,
    sign: impl Fn(&[u8]) -> Result<Vec<u8>, String>,
) -> std::io::Result<()> {
    let started = Instant::now();
    let left = || SESSION.saturating_sub(started.elapsed());
    let mut talk = Talk::default();
    let mut first = true;
    loop {
        let mut length = [0; 4];
        // OpenSSH can wait on the remote host between listing the key and
        // asking for a signature. Only that gap gets the session budget.
        let header = if first {
            &mut length[..]
        } else {
            socket::Deadline::new(&stream, left()).read_exact(&mut length[..1])?;
            &mut length[1..]
        };
        let mut request = socket::Deadline::new(&stream, left().min(frame));
        request.read_exact(header)?;
        let length = u32::from_be_bytes(length);
        if length == 0 || length > MAX_ASKED {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut asked = vec![0; length as usize];
        request.read_exact(&mut asked)?;
        // Closed meanwhile.
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let answer = talk.answer(&asked, blob, |data| {
            sign(data)
                .inspect_err(|error| tracing::warn!("env: no SSH login: {error}"))
                .ok()
        });
        let mut told = Vec::new();
        crate::wire::string(&mut told, &answer);
        socket::Deadline::new(&stream, left().min(frame)).write_all(&told)?;
        first = false;
    }
}

#[cfg(all(unix, test))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn ssh_can_pause_between_requests_but_not_in_a_partial_header() {
        let (server, mut client) = UnixStream::pair().unwrap();
        let frame = Duration::from_millis(200);
        let worker = std::thread::spawn(move || {
            talk(
                server,
                &AtomicBool::new(false),
                b"key",
                frame,
                |_| unreachable!(),
            )
        });
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        for attempt in 0..2 {
            if attempt == 1 {
                std::thread::sleep(frame * 2);
            }
            client.write_all(&[0, 0, 0, 1, 11]).unwrap();
            let mut length = [0; 4];
            client.read_exact(&mut length).unwrap();
            let mut answer = vec![0; u32::from_be_bytes(length) as usize];
            client.read_exact(&mut answer).unwrap();
            assert_eq!(answer[0], 12);
        }
        client.write_all(&[0]).unwrap();
        assert_eq!(client.read(&mut [0]).unwrap(), 0);
        assert!(matches!(
            worker.join().unwrap().unwrap_err().kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ));
    }
}
