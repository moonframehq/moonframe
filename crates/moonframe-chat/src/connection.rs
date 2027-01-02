//! The connection to a chat's program: a socket on Unix, a named pipe on
//! Windows. Both are `sheprd-client`'s private endpoint, the one Sheprd's own
//! clients use, which reaches only a program of this same user on Windows.

use {
    herdr_chat_protocol::{MAX_FRAME_SIZE, PermissionId, mux::Stream},
    sheprd_client::private_endpoint::{Closer, Connection, Reader},
    std::{
        io::{self, Write},
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc::{self, Receiver, RecvTimeoutError, Sender},
        },
        thread,
        time::{Duration, Instant},
    },
};

/// How long a pipe may stay busy; a socket answers at once.
const BUSY: Duration = Duration::from_secs(1);
/// How long [`finish`] waits for what was written to go out. A program that
/// reads takes it at once.
const LAST: Duration = Duration::from_millis(250);
/// The bytes that may wait for a program to read them, before more is
/// refused: the longest message, and as much again.
const MOST: usize = 2 * MAX_FRAME_SIZE;

/// The side that commands are written to. A thread of its own passes them on,
/// so writing never waits: a pipe holds little, and a program that stopped
/// reading would keep whoever writes, and the chats they hold, for good.
pub(crate) struct Line {
    /// A surviving local worker can outlive the helper that offered it.
    pub(crate) moltis_paused: bool,
    /// Permissions answered on this connection and still open on the server.
    pub(crate) answered: Vec<PermissionId>,
    closer: End,
    /// Says nothing: it ends when the thread does.
    done: Receiver<()>,
    queue: Sender<Vec<u8>>,
    /// The bytes written that the program has yet to take.
    waiting: Arc<AtomicUsize>,
}

/// What ends a connection, both ways.
enum End {
    Here(Closer),
    /// To a chat on another computer (see `remote`).
    There(Stream),
}

impl End {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::Here(closer) => Self::Here(closer.try_clone()?),
            Self::There(stream) => Self::There(stream.clone()),
        })
    }

    fn close(&self) {
        match self {
            Self::Here(closer) => closer.close(),
            Self::There(stream) => stream.close(),
        }
    }
}

impl Line {
    /// The side to write to of `stream`, whose other side its clones read.
    pub(crate) fn there(stream: Stream) -> io::Result<Self> {
        Self::new(stream.clone(), End::There(stream))
    }

    fn new(mut writer: impl Write + Send + 'static, closer: End) -> io::Result<Self> {
        let (queue, queued) = mpsc::channel::<Vec<u8>>();
        let (running, done) = mpsc::channel::<()>();
        let broken = closer.try_clone()?;
        let waiting = Arc::new(AtomicUsize::new(0));
        let taken = Arc::clone(&waiting);
        thread::Builder::new()
            .name("chat-writer".to_owned())
            .spawn(move || {
                let _running = running;
                for bytes in queued {
                    if writer.write_all(&bytes).is_err() {
                        // The thread that reads finds out and connects again.
                        broken.close();
                        return;
                    }
                    taken.fetch_sub(bytes.len(), Ordering::Release);
                }
            })?;
        Ok(Self {
            moltis_paused: false,
            answered: Vec::new(),
            closer,
            done,
            queue,
            waiting,
        })
    }

    /// Ends the connection both ways, for the thread that reads it too. What
    /// the program has yet to take may be lost.
    pub(crate) fn close(self) {
        self.closer.close();
    }
}

/// Ends every line once what was written to it is out, or has taken too long.
/// It waits, all of them together at most [`LAST`]: never with a lock held.
pub(crate) fn finish(lines: Vec<Line>) {
    let deadline = Instant::now() + LAST;
    let ending: Vec<_> = lines
        .into_iter()
        // Without its queue, a thread ends after what is in it.
        .map(|line| (line.done, line.closer))
        .collect();
    for (done, closer) in ending {
        let left = deadline.saturating_duration_since(Instant::now());
        if done.recv_timeout(left) == Err(RecvTimeoutError::Timeout) {
            tracing::debug!("chat: a program stopped reading what it is sent");
        }
        closer.close();
    }
}

impl Write for Line {
    /// Takes all of `bytes` or, past [`MOST`], none.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // Only this adds to it, so it can't grow between the two.
        if self
            .waiting
            .load(Ordering::Acquire)
            .checked_add(bytes.len())
            .is_none_or(|total| total > MOST)
        {
            return Err(io::ErrorKind::QuotaExceeded.into());
        }
        self.waiting.fetch_add(bytes.len(), Ordering::Release);
        if self.queue.send(bytes.to_vec()).is_err() {
            self.waiting.fetch_sub(bytes.len(), Ordering::Release);
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Connects to the program that listens at `address`. Every user of a Windows
/// computer can make a pipe of any name, one a chat had too, so
/// `sheprd-client`'s `Connection::connect` opens the pipe with
/// `SECURITY_IDENTIFICATION` and checks `owner_sid == user_sid`, failing with
/// `PermissionDenied` and nothing sent unless this same user owns the pipe it
/// reached.
pub(crate) fn connect(address: &Path) -> io::Result<(Reader, Line)> {
    split(Connection::connect(address, BUSY)?)
}

fn split(connection: Connection) -> io::Result<(Reader, Line)> {
    let (reader, writer, closer) = connection.split()?;
    Ok((reader, Line::new(writer, End::Here(closer))?))
}

/// Whether a program may listen at `address`: its socket is there.
#[cfg(unix)]
pub(crate) fn listens(address: &Path) -> bool {
    address.exists()
}

/// Whether a program listens at `address`. Asked by its name, as opening the
/// pipe would connect to the program.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn listens(address: &Path) -> bool {
    use {
        std::os::windows::ffi::OsStrExt as _,
        windows_sys::Win32::{
            Foundation::ERROR_SEM_TIMEOUT,
            System::Pipes::{NMPWAIT_NOWAIT, WaitNamedPipeW},
        },
    };
    let name: Vec<u16> = address.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `name` ends in a zero and outlives the call.
    let free = unsafe { WaitNamedPipeW(name.as_ptr(), NMPWAIT_NOWAIT) } != 0;
    // One with every connection taken is there too.
    free || io::Error::last_os_error()
        .raw_os_error()
        .is_some_and(|code| code.cast_unsigned() == ERROR_SEM_TIMEOUT)
}

/// Two ends of one connection, for tests.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) fn pair() -> ((Reader, Line), (Reader, Line)) {
    let (client, server) = raw_pair();
    (split(client).unwrap(), split(server).unwrap())
}

/// Two raw private-endpoint ends of one connection, for tests and benchmarks.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) fn raw_pair() -> (Connection, Connection) {
    use {herdr_chat_protocol::EndpointId, sheprd_client::private_endpoint::Listener};
    // Short, as a socket's path must be.
    let dir = tempfile::tempdir().unwrap();
    let address = if cfg!(windows) {
        herdr_chat_protocol::endpoint_address(&EndpointId::random()).unwrap()
    } else {
        dir.path().join("a.sock")
    };
    let listener = Listener::bind(&address).unwrap();
    let client = thread::spawn(move || Connection::connect(&address, BUSY).unwrap());
    let server = listener.accept().unwrap();
    (client.join().unwrap(), server)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::io::Read as _};

    #[test]
    fn what_one_end_writes_the_other_reads_until_it_closes() {
        let ((mut from_server, client), (mut from_client, mut server)) = pair();
        server.write_all(b"hello").unwrap();
        let mut read = [0; 5];
        from_server.read_exact(&mut read).unwrap();
        assert_eq!(&read, b"hello");
        // A thread waiting to read sees the end once the line is closed.
        let waiting = thread::spawn(move || from_server.read(&mut [0]).unwrap());
        client.close();
        assert_eq!(waiting.join().unwrap(), 0);
        assert_eq!(from_client.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn what_was_written_before_finishing_arrives() {
        let ((_, mut client), (mut from_client, _server)) = pair();
        let told = vec![7; 100_000];
        let reading = thread::spawn(move || {
            let mut read = Vec::new();
            // How a closed connection ends differs; what came before doesn't.
            let _ = from_client.read_to_end(&mut read);
            read
        });
        client.write_all(&told).unwrap();
        finish(vec![client]);
        assert_eq!(reading.join().unwrap(), told);
    }

    #[test]
    fn programs_that_read_nothing_hold_up_no_one() {
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            let (mut lines, _stalled): (Vec<_>, Vec<_>) = (0..4)
                .map(|_| {
                    let ((_, line), stalled) = pair();
                    (line, stalled)
                })
                .unzip();
            for line in &mut lines {
                line.write_all(&vec![7; 1_000_000]).unwrap();
            }
            let started = Instant::now();
            lines.pop().unwrap().close();
            let closing = started.elapsed();
            finish(lines);
            tell.send((closing, started.elapsed())).unwrap();
        });
        let (closing, all) = told.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(closing < LAST, "closing waited {closing:?}");
        // Together, not one after another.
        assert!(all < LAST * 3, "they waited {all:?}");
    }

    #[test]
    fn a_program_that_reads_nothing_is_sent_only_so_much() {
        let ((_, mut line), (mut reader, _server)) = pair();
        let message = vec![7; MAX_FRAME_SIZE];
        let mut taken = 0;
        while line.write_all(&message).is_ok() {
            taken += message.len();
            assert!(taken <= MOST, "it never refuses");
        }
        assert!(taken > 0, "the longest message fits");
        // Once it reads again, there is room again.
        let mut read = vec![0; taken];
        reader.read_exact(&mut read).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while line.write_all(&message).is_err() {
            assert!(Instant::now() < deadline, "it never takes more");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_program_listens_only_while_it_is_there() {
        use {herdr_chat_protocol::EndpointId, sheprd_client::private_endpoint::Listener};
        let dir = tempfile::tempdir().unwrap();
        let address = if cfg!(windows) {
            herdr_chat_protocol::endpoint_address(&EndpointId::random()).unwrap()
        } else {
            dir.path().join("b.sock")
        };
        assert!(!listens(&address));
        assert!(connect(&address).is_err());
        let listener = Listener::bind(&address).unwrap();
        assert!(listens(&address));
        // Asking took no connection: the next one is still answered.
        let client = thread::spawn({
            let address = address.clone();
            move || connect(&address).unwrap()
        });
        let served = listener.accept().unwrap();
        drop((client.join().unwrap(), served, listener));
        sheprd_client::private_endpoint::release(&address);
        assert!(!listens(&address));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::print_stderr)]
mod bench;
