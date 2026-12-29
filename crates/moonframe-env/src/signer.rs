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
/// How long a program may say nothing: a login takes less.
#[cfg(unix)]
const QUIET: Duration = Duration::from_secs(120);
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
        let listening = socket::serve_streams(&path, "ssh-signer", move |stream, stop| {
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
            let _ = talk(stream, stop, &blob, sign);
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
    mut stream: UnixStream,
    stop: &AtomicBool,
    blob: &[u8],
    sign: impl Fn(&[u8]) -> Result<Vec<u8>, String>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(QUIET))?;
    let mut talk = Talk::default();
    loop {
        let mut length = [0; 4];
        stream.read_exact(&mut length)?;
        let length = u32::from_be_bytes(length);
        if length == 0 || length > MAX_ASKED {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut asked = Vec::new();
        (&mut stream)
            .take(u64::from(length))
            .read_to_end(&mut asked)?;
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
        stream.write_all(&told)?;
    }
}
