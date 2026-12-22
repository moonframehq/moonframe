//! Connections bound to one interface. With the VPN guard on, a search's
//! socket is tied to the VPN interface the route check approved before it
//! connects: if the VPN drops between the check and the connection, the
//! connection fails instead of leaving through the home connection.

use {
    std::{
        io::{self, Read, Write},
        net::{SocketAddr, TcpStream},
        time::Duration,
    },
    ureq::unversioned::transport::{
        Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport,
    },
};

/// Opens the TCP connection on `interface` alone. Comes before ureq's own
/// TCP connector in the chain, which then leaves it be.
#[derive(Debug)]
pub(super) struct Bound {
    pub(super) interface: String,
}

impl<In: Transport> Connector<In> for Bound {
    type Out = Either<In, Stream>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        if let Some(chained) = chained {
            return Ok(Some(Either::A(chained)));
        }
        let timeout = details.timeout.not_zero().map(|t| *t);
        let mut failed = None;
        for address in details.addrs.iter() {
            match open(&self.interface, *address, timeout) {
                Ok(stream) => {
                    let config = details.config;
                    let buffers =
                        LazyBuffers::new(config.input_buffer_size(), config.output_buffer_size());
                    return Ok(Some(Either::B(Stream { stream, buffers })));
                },
                Err(error) => failed = Some(error),
            }
        }
        Err(ureq::Error::Io(failed.unwrap_or_else(|| {
            io::Error::new(io::ErrorKind::ConnectionRefused, "no address to connect to")
        })))
    }
}

/// A TCP socket tied to `interface`, connected to `address`.
pub(super) fn open(
    interface: &str,
    address: SocketAddr,
    timeout: Option<Duration>,
) -> io::Result<TcpStream> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(
        Domain::for_address(address),
        Type::STREAM,
        Some(Protocol::TCP),
    )?;
    bind(&socket, interface, address.is_ipv4())?;
    match timeout {
        Some(timeout) => socket.connect_timeout(&address.into(), timeout)?,
        None => socket.connect(&address.into())?,
    }
    socket.set_tcp_nodelay(true)?;
    Ok(socket.into())
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn bind(socket: &socket2::Socket, interface: &str, ipv4: bool) -> io::Result<()> {
    let index = nix::net::if_::if_nametoindex(interface).map_err(io::Error::from)?;
    let index = std::num::NonZeroU32::new(index)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such interface"))?;
    if ipv4 {
        socket.bind_device_by_index_v4(Some(index))
    } else {
        socket.bind_device_by_index_v6(Some(index))
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn bind(socket: &socket2::Socket, interface: &str, _ipv4: bool) -> io::Result<()> {
    socket.bind_device(Some(interface.as_bytes()))
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "android"
)))]
fn bind(_socket: &socket2::Socket, _interface: &str, _ipv4: bool) -> io::Result<()> {
    Err(io::Error::other(
        "searches cannot be tied to the VPN on this system",
    ))
}

/// A connection made by [`Bound`]. Never reused: each search makes its own.
#[derive(Debug)]
pub(super) struct Stream {
    stream: TcpStream,
    buffers: LazyBuffers,
}

/// An I/O error as ureq reports it, a timeout as the reason it was given.
fn failed(error: io::Error, timeout: NextTimeout) -> ureq::Error {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ureq::Error::Timeout(timeout.reason),
        _ => ureq::Error::Io(error),
    }
}

impl Transport for Stream {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        let timeout = timeout.for_write();
        self.stream
            .set_write_timeout(timeout.not_zero().map(|t| *t))?;
        let output = &self.buffers.output()[..amount];
        self.stream
            .write_all(output)
            .map_err(|error| failed(error, timeout))
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let timeout = timeout.for_read();
        self.stream
            .set_read_timeout(timeout.not_zero().map(|t| *t))?;
        let amount = loop {
            match self.stream.read(self.buffers.input_append_buf()) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {},
                read => break read.map_err(|error| failed(error, timeout))?,
            }
        };
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const LOOPBACK: &str = if cfg!(target_os = "macos") {
        "lo0"
    } else {
        "lo"
    };

    #[test]
    fn a_bound_socket_connects_through_its_interface_only() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let timeout = Some(Duration::from_secs(2));
        assert!(open(LOOPBACK, address, timeout).is_ok());
        // An interface that is not there (a VPN gone) connects nowhere.
        assert!(open("riptide-gone9", address, timeout).is_err());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_socket_bound_elsewhere_cannot_reach_the_address() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        // en0 has no route to 127.0.0.1: bound to it, the connection fails.
        let Ok(_) = nix::net::if_::if_nametoindex("en0") else {
            return;
        };
        assert!(open("en0", address, Some(Duration::from_secs(2))).is_err());
    }
}
