//! The connection to a chat's program: a socket on Unix, a named pipe on
//! Windows. Both are `sheprd-client`'s private endpoint, the one Sheprd's own
//! clients use, which reaches only a program of this same user on Windows.

use {
    sheprd_client::private_endpoint::{Closer, Connection, Reader, Writer},
    std::{
        io::{self, Write},
        path::Path,
        sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
        thread,
        time::Duration,
    },
};

/// How long a pipe may stay busy; a socket answers at once.
const BUSY: Duration = Duration::from_secs(1);
/// How long closing waits for what was written to go out. A program that
/// reads takes it at once.
const LAST: Duration = Duration::from_millis(250);

/// The side that commands are written to. A thread of its own passes them on,
/// so writing never waits: a pipe holds little, and a program that stopped
/// reading would keep whoever writes, and the chats they hold, for good.
pub(crate) struct Line {
    closer: Closer,
    /// Says nothing: it ends when the thread does.
    done: Receiver<()>,
    queue: Sender<Vec<u8>>,
}

impl Line {
    fn new(mut writer: Writer, closer: Closer) -> io::Result<Self> {
        let (queue, queued) = mpsc::channel::<Vec<u8>>();
        let (running, done) = mpsc::channel::<()>();
        let broken = closer.try_clone()?;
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
                }
            })?;
        Ok(Self {
            closer,
            done,
            queue,
        })
    }

    /// Ends the connection both ways, for the thread that reads it too, once
    /// what was written is out or has taken too long.
    pub(crate) fn close(self) {
        drop(self.queue);
        if self.done.recv_timeout(LAST) == Err(RecvTimeoutError::Timeout) {
            tracing::debug!("chat: a program stopped reading what it is sent");
        }
        self.closer.close();
    }
}

impl Write for Line {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.queue
            .send(bytes.to_vec())
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Connects to the program that listens at `address`.
pub(crate) fn connect(address: &Path) -> io::Result<(Reader, Line)> {
    split(Connection::connect(address, BUSY)?)
}

fn split(connection: Connection) -> io::Result<(Reader, Line)> {
    let (reader, writer, closer) = connection.split()?;
    Ok((reader, Line::new(writer, closer)?))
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
    use {herdr_chat_protocol::EndpointId, sheprd_client::private_endpoint::Listener};
    // Short, as a socket's path must be.
    let dir = tempfile::tempdir().unwrap();
    let address = if cfg!(windows) {
        herdr_chat_protocol::endpoint_address(&EndpointId::random()).unwrap()
    } else {
        dir.path().join("a.sock")
    };
    let listener = Listener::bind(&address).unwrap();
    let client = thread::spawn(move || connect(&address).unwrap());
    let server = split(listener.accept().unwrap()).unwrap();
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
    fn what_was_written_before_closing_arrives() {
        let ((_, mut client), (mut from_client, _server)) = pair();
        let told = vec![7; 100_000];
        let reading = thread::spawn(move || {
            let mut read = Vec::new();
            // How a closed connection ends differs; what came before doesn't.
            let _ = from_client.read_to_end(&mut read);
            read
        });
        client.write_all(&told).unwrap();
        client.close();
        assert_eq!(reading.join().unwrap(), told);
    }

    #[test]
    fn a_program_that_reads_nothing_holds_up_no_one() {
        let ((_, mut client), _stalled) = pair();
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            for _ in 0..10 {
                client.write_all(&vec![7; 1_000_000]).unwrap();
            }
            client.close();
            tell.send(()).unwrap();
        });
        assert!(told.recv_timeout(Duration::from_secs(20)).is_ok());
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
