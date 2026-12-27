//! Sheprd's own command, for what it knows and an app here does not. It runs
//! under Sheprd's signature, and without a shell.

use {
    crate::program,
    std::{
        io::Read,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    },
};

/// Where Sheprd installs it, after the search path.
const BUNDLED: &str = "Applications/Sheprd.app/Contents/MacOS/sheprd";

pub fn find() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    program::find("sheprd", &path).or_else(|| {
        if cfg!(windows) {
            return program::sheprd("sheprd");
        }
        [Some(PathBuf::from("/")), program::home()]
            .into_iter()
            .flatten()
            .map(|root| root.join(BUNDLED))
            .find(|candidate| candidate.is_file())
    })
}

/// What it answers to `args` within `wait`, at most `most` bytes of it. This
/// blocks: never call it on the main thread.
pub fn run(program: &Path, args: &[&str], wait: Duration, most: u64) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start sheprd: {error}"))?;
    // Read as it writes, so a long answer never fills the pipe and waits.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut text = String::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(most).read_to_string(&mut text);
            }
            text
        })
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = Instant::now() + wait;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("sheprd did not answer in time".to_owned());
            },
        }
    };
    let stdout = stdout.join().unwrap_or_default();
    if status.success() {
        return Ok(stdout);
    }
    let stderr = stderr.join().unwrap_or_default();
    let why = stderr.lines().map(str::trim).find(|line| !line.is_empty());
    Err(match why {
        Some(why) => format!("sheprd: {why}"),
        None => format!("sheprd refused ({status}); is Sheprd open?"),
    })
}
