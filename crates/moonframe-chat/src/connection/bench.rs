//! What sending a command costs the provider's thread, which holds every chat
//! while it does: compares direct writes (before) against [`super::Line`]
//! (after) for normal writes and a stalled reader.

use {
    super::{pair, raw_pair},
    herdr_chat_protocol::{ClientMessage, CommandId, read_frame, write_frame},
    std::{
        io::Write,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    },
};

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-chat write_cost -- --ignored --nocapture"]
fn write_cost() {
    for (what, size, rounds) in [("1 KB", 1_000, 5_000), ("1 MB", 1_000_000, 200)] {
        let (client, server) = raw_pair();
        let (_near, writer, closer) = client.split().unwrap();
        let (reader, _far, _server_closer) = server.split().unwrap();
        measure(
            &format!("direct {what}"),
            writer,
            reader,
            size,
            rounds,
            |_| closer.close(),
        );

        let ((_near, writer), (reader, _far)) = pair();
        measure(
            &format!("queued {what}"),
            writer,
            reader,
            size,
            rounds,
            super::Line::close,
        );
    }

    stalled("direct 1 MB stalled", || {
        let (client, server) = raw_pair();
        let (_near, mut writer, _closer) = client.split().unwrap();
        let message = prompt(1_000_000);
        let started = Instant::now();
        write_frame(&mut writer, &message).unwrap();
        let took = started.elapsed();
        drop((_near, server));
        took
    });

    stalled("queued 1 MB stalled", || {
        let ((_near, mut writer), _stalled) = pair();
        let message = prompt(1_000_000);
        let started = Instant::now();
        write_frame(&mut writer, &message).unwrap();
        let took = started.elapsed();
        writer.close();
        took
    });
}

fn measure<W: Write>(
    label: &str,
    mut writer: W,
    mut reader: sheprd_client::private_endpoint::Reader,
    size: usize,
    rounds: usize,
    close: impl FnOnce(W),
) {
    let (tell, told) = mpsc::channel();
    let reading = thread::spawn(move || {
        while let Ok(Some(_)) = read_frame::<_, ClientMessage>(&mut reader) {
            if tell.send(Instant::now()).is_err() {
                return;
            }
        }
    });
    let message = prompt(size);
    let (mut writes, mut arrivals) = (Vec::with_capacity(rounds), Vec::with_capacity(rounds));
    for _ in 0..rounds {
        let started = Instant::now();
        write_frame(&mut writer, &message).unwrap();
        writes.push(started.elapsed());
        arrivals.push(told.recv().unwrap() - started);
    }
    report(&format!("{label} written"), writes);
    report(&format!("{label} arrived"), arrivals);
    close(writer);
    reading.join().unwrap();
}

fn stalled(label: &str, run: impl FnOnce() -> Duration + Send + 'static) {
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let took = run();
        let _ = tell.send(took);
    });
    match told.recv_timeout(Duration::from_secs(2)) {
        Ok(took) => eprintln!("{label}: {took:?}"),
        Err(_) => eprintln!("{label}: still blocked after 2 s"),
    }
}

/// A prompt of `size` bytes: 1 MB is one with a picture.
fn prompt(size: usize) -> ClientMessage {
    ClientMessage::Command {
        command: crate::commands::typed("a".repeat(size), Vec::new()),
        id: CommandId::random(),
    }
}

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |part: usize| times[(times.len() - 1) * part / 100];
    eprintln!("{what}: median {:?}, p99 {:?}", at(50), at(99));
}
