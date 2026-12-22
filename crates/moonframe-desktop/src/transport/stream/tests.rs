use {
    super::*,
    std::{sync::mpsc, thread},
};

const HELLO: Control = Control::Hello { version: VERSION };

fn begin(size: usize) -> Control {
    Control::Begin {
        operation: "one".into(),
        size,
    }
}

fn end() -> Control {
    Control::End {
        operation: "one".into(),
    }
}

struct Playing(mpsc::Sender<()>);

impl Playback for Playing {
    fn finished(&mut self) -> Result<bool, String> {
        Ok(false)
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

fn run_child(drive: impl FnOnce(&mut Channel) -> io::Result<()>, played: bool) -> io::Result<()> {
    let (sender, receiver) = UnixStream::pair()?;
    let (stopped, events) = mpsc::channel();
    let child = thread::spawn(move || serve_socket(receiver, |_| Ok(Playing(stopped))));
    let mut channel = Channel::new(sender);
    drive(&mut channel)?;
    drop(channel);
    let result = child
        .join()
        .map_err(|_| io::Error::other("child panicked"))?;
    assert!(result.is_err());
    assert_eq!(events.try_recv().is_ok(), played);
    Ok(())
}

fn negotiate(channel: &mut Channel) -> io::Result<()> {
    channel.send(HELLO)?;
    channel.expect(HELLO)
}

fn admit(channel: &mut Channel) -> io::Result<()> {
    negotiate(channel)?;
    channel.send(begin(2))?;
    channel.expect(Control::Accepted {})
}

fn ready(channel: &mut Channel) -> io::Result<()> {
    admit(channel)?;
    channel.bytes(b"ab")?;
    channel.expect(Control::Received { size: 2 })?;
    channel.send(end())?;
    channel.expect(Control::Ready {})
}

#[test]
fn no_implicit_negotiation_or_data_before_admission() -> io::Result<()> {
    run_child(|c| c.send(Control::Hello { version: 2 }), false)?;
    run_child(|c| c.send(begin(2)), false)?;
    run_child(|c| c.bytes(b"ab"), false)?;
    run_child(
        |c| {
            negotiate(c)?;
            c.bytes(b"ab")
        },
        false,
    )?;
    for size in [0, MAX_BYTES + 1] {
        run_child(
            |c| {
                negotiate(c)?;
                c.send(begin(size))
            },
            false,
        )?;
    }
    Ok(())
}

#[test]
fn only_the_exact_admitted_transfer_can_start() -> io::Result<()> {
    run_child(
        |c| {
            admit(c)?;
            c.send(begin(2))
        },
        false,
    )?;
    run_child(
        |c| {
            admit(c)?;
            c.bytes(b"abc")
        },
        false,
    )?;
    run_child(
        |c| {
            admit(c)?;
            c.send(end())
        },
        false,
    )?;
    run_child(
        |c| {
            admit(c)?;
            c.send(Control::Start {})
        },
        false,
    )?;
    run_child(
        |c| {
            admit(c)?;
            c.bytes(b"ab")?;
            c.expect(Control::Received { size: 2 })?;
            c.send(Control::End {
                operation: "two".into(),
            })
        },
        false,
    )?;
    run_child(
        |c| {
            ready(c)?;
            c.bytes(b"extra")
        },
        false,
    )?;
    Ok(())
}

#[test]
fn peer_loss_before_or_after_admission_never_starts_playback() -> io::Result<()> {
    run_child(negotiate, false)?;
    run_child(admit, false)?;
    run_child(
        |c| {
            admit(c)?;
            c.bytes(b"a")
        },
        false,
    )?;
    run_child(ready, false)
}

#[test]
fn disconnect_during_playback_releases_the_player() -> io::Result<()> {
    run_child(
        |c| {
            ready(c)?;
            c.send(Control::Start {})?;
            c.expect(Control::Running {})
        },
        true,
    )
}

#[test]
fn cancel_is_final_and_no_later_bytes_are_read() -> io::Result<()> {
    let (sender, receiver) = UnixStream::pair()?;
    let child = thread::spawn(move || {
        serve_socket::<Playing>(receiver, |_| panic!("started after cancel"))
    });
    let mut c = Channel::new(sender);
    admit(&mut c)?;
    c.bytes(b"a")?;
    c.send(Control::Cancel {})?;
    c.expect(Control::Cancelled {})?;
    child
        .join()
        .map_err(|_| io::Error::other("child panicked"))??;
    assert!(c.bytes(b"b").is_err());
    Ok(())
}
