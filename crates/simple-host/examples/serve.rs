//! Serves one window to a phone on this computer's own network interface, to
//! try the phone app in a simulator: one JSON message a line, no encryption
//! and no pairing, so it listens on 127.0.0.1 alone.
//!
//!   cargo run -p simple-host --example serve -- [PORT] [FOLDER]
//!
//! It loads Moonframe's components, Simple's over them, and FOLDER over both
//! (`examples/trip` here), and draws the computer's own view of the window as
//! Simple would, saying how long each draw took. A line typed here is sent to
//! the window as a click on the computer would be, as Luau's `{ book = "madrid" }`
//! is typed `book madrid`.

use {
    moonframe_core::{Data, Roots, WindowState, Workspace},
    simple_host::{MAX_MESSAGE, Session},
    std::{
        error::Error,
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        path::{Path, PathBuf},
        sync::mpsc::{Sender, channel},
        thread,
        time::Instant,
    },
};

const WINDOW: &str = "window-1";

enum Event {
    Client(TcpStream),
    Line(Vec<u8>),
    Gone,
    Typed(String),
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let port: u16 = arguments.next().map_or(Ok(7373), |port| port.parse())?;
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = arguments
        .next()
        .map_or_else(|| here.join("examples/trip"), PathBuf::from);

    // The components of all three; only the last has a `main.luau` to run.
    let merged = tempfile::tempdir()?;
    for layer in ["../../app", "../../apps/simple"] {
        copy(
            &here.join(layer).join("components"),
            &merged.path().join("components"),
        )?;
    }
    std::fs::copy(
        here.join("../../apps/simple/style.luau"),
        merged.path().join("style.luau"),
    )?;
    copy(&folder, merged.path())?;
    let mut workspace = Workspace::open(Roots::from(merged.path().to_path_buf()), false);
    workspace.set_window(WindowState {
        size: Some((1100, 760)),
        ..WindowState::default()
    });
    for (name, problem) in workspace.problems() {
        eprintln!("{name}: {problem}");
    }

    let (events, received) = channel();
    listen(port, events.clone())?;
    thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if events.send(Event::Typed(line)).is_err() {
                return;
            }
        }
    });
    println!("serving {} on 127.0.0.1:{port}", folder.display());

    let mut session = Session::new(|name| name == WINDOW);
    let mut client: Option<TcpStream> = None;
    for event in received {
        let started = Instant::now();
        let news = match event {
            Event::Client(stream) => {
                session.close(&mut workspace);
                client = Some(stream);
                Vec::new()
            },
            Event::Gone => {
                session.close(&mut workspace);
                Vec::new()
            },
            Event::Line(line) => match session.receive(&mut workspace, &line) {
                Ok(news) => news,
                Err(error) => {
                    eprintln!("{error}");
                    client = None;
                    Vec::new()
                },
            },
            Event::Typed(line) => {
                let (key, value) = line.split_once(' ').unwrap_or((&line, ""));
                workspace.send(WINDOW, WINDOW, Data::map([(key, value.into())]));
                session.refresh(&mut workspace)
            },
        };
        let took = started.elapsed();
        for message in news {
            let line = format!("{message}\n");
            println!("sent {} bytes after {took:.1?}", line.len());
            // One that left mid-answer is heard of as `Gone` too.
            if let Some(stream) = &mut client
                && stream.write_all(line.as_bytes()).is_err()
            {
                client = None;
            }
        }
        let state = workspace.slot(WINDOW).and_then(|slot| slot.state());
        println!("the window here: {state:?}");
    }
    Ok(())
}

fn listen(port: u16, events: Sender<Event>) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let Ok(reading) = stream.try_clone() else {
                continue;
            };
            if events.send(Event::Client(stream)).is_err() {
                return;
            }
            let mut reading = BufReader::new(reading);
            loop {
                let mut line = Vec::new();
                let most = MAX_MESSAGE as u64 + 1;
                match reading.by_ref().take(most).read_until(b'\n', &mut line) {
                    Ok(read) if read > 0 && events.send(Event::Line(line)).is_ok() => {},
                    _ => break,
                }
            }
            if events.send(Event::Gone).is_err() {
                return;
            }
        }
    });
    Ok(())
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
