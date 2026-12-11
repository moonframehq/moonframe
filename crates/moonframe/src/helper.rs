//! Reads that run another app's code or a framework that can hang or crash
//! (the front app's selection through Accessibility and ⌘C, Vision's text
//! recognition) run in a helper: this same program, started again with
//! [`JOB`] naming the job, which prints its answer as JSON and exits. The
//! app waits for it no longer than a deadline and kills it then, so a hang
//! or a crash ends the helper, never the app. macOS holds the helper to
//! the app's own permissions (Accessibility, Screen Recording): it is the
//! app's child, and macOS answers for the app that is responsible for it.
//! A helper also serves only when its parent runs this same program, so
//! running the program as a helper from a terminal or a script does
//! nothing. That check is no boundary of its own (a process can start a
//! helper and then become this program): what guards the permissions is
//! macOS, which grants them only to processes the app is responsible for,
//! and those can use them directly anyway.
//!
//! The helper prints a line of JSON per thing it says: for a selection,
//! first the clipboard it found (right before it sends ⌘C, see
//! `front_selection::Before`), then its answer.

use {
    crate::front_selection::Before,
    moonframe_core::{FrontApp, FrontSelection},
    serde::{Deserialize, Serialize, de::DeserializeOwned},
    std::{
        io::{BufRead as _, Read as _, Write as _},
        path::{Path, PathBuf},
        process::{Command, ExitCode, Stdio},
        time::{Duration, Instant},
    },
};

/// The variable naming the helper's job: `selection`, or `text` (with
/// [`PICTURE`]).
const JOB: &str = "MOONFRAME_HELPER";
/// The picture a `text` job reads.
const PICTURE: &str = "MOONFRAME_HELPER_PICTURE";
/// The most a helper may print: the clipboard it hands over (base64), then
/// a selection's text, HTML and RTF.
const MOST_OUTPUT: usize = 96 * 1024 * 1024;
/// How long the app still listens once the helper ended: what it said is
/// in the pipe by then, unless something it started holds the pipe open.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// A job for the helper.
pub(crate) enum Job<'a> {
    /// The front app's selection (`front_selection`).
    Selection,
    /// The words Vision reads in the picture at this path.
    Text(&'a Path),
}

/// A line the helper prints: the clipboard before its copy, its answer,
/// or why there is none.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Answer<T> {
    Copying(Before),
    Ok(T),
    Error(String),
}

/// A selection as the helper prints it.
#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
struct Selection {
    app: String,
    bundle: Option<String>,
    pid: i64,
    title: Option<String>,
    url: Option<String>,
    text: Option<String>,
    html: Option<String>,
    rtf: Option<String>,
    via: Option<String>,
}

impl From<FrontSelection> for Selection {
    fn from(found: FrontSelection) -> Self {
        Self {
            app: found.app.name,
            bundle: found.app.bundle,
            pid: found.app.pid,
            title: found.title,
            url: found.url,
            text: found.text,
            html: found.html,
            rtf: found.rtf,
            via: found.via.map(str::to_owned),
        }
    }
}

impl From<Selection> for FrontSelection {
    fn from(read: Selection) -> Self {
        Self {
            app: FrontApp {
                name: read.app,
                bundle: read.bundle,
                pid: read.pid,
            },
            title: read.title,
            url: read.url,
            text: read.text,
            html: read.html,
            rtf: read.rtf,
            // Only the two ways a selection is read.
            via: match read.via.as_deref() {
                Some("copy") => Some("copy"),
                Some("accessibility") => Some("accessibility"),
                _ => None,
            },
        }
    }
}

/// In the helper: does the job [`JOB`] names, prints its answer and says
/// how to exit; `None` in the app itself, which goes on.
/// Whether this process was started as a helper, which [`serve`] runs.
pub(crate) fn asked() -> bool {
    std::env::var_os(JOB).is_some()
}

pub(crate) fn serve() -> Option<ExitCode> {
    let job = std::env::var(JOB).ok()?;
    let Some(host) = parent() else {
        eprintln!("a helper serves only the app that started it");
        return Some(ExitCode::from(2));
    };
    let printed = match job.as_str() {
        "selection" => {
            let copying = |before| {
                print_line(&Answer::<Selection>::Copying(before));
            };
            let found = crate::front_selection::read_here(host, &copying);
            print(found.map(Selection::from))
        },
        "text" => {
            let picture = std::env::var_os(PICTURE).map(PathBuf::from);
            let read = match picture {
                Some(picture) => crate::screen_capture::read_here(&picture),
                None => Err(format!("{PICTURE} names no picture")),
            };
            print(read)
        },
        other => {
            eprintln!("no helper job `{other}`");
            return Some(ExitCode::from(2));
        },
    };
    Some(if printed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn print<T: Serialize>(found: Result<T, String>) -> bool {
    print_line(&match found {
        Ok(found) => Answer::Ok(found),
        Err(error) => Answer::Error(error),
    })
}

/// Prints `answer` as a line, at once.
fn print_line<T: Serialize>(answer: &Answer<T>) -> bool {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, answer).is_ok() && writeln!(out).is_ok() && out.flush().is_ok()
}

/// The process that started this one, when it is this same program, as
/// the app starts its helpers; `None` when another started it.
#[cfg(target_os = "macos")]
fn parent() -> Option<u32> {
    let parent = std::os::unix::process::parent_id();
    let real = |path: &Path| path.canonicalize().ok();
    (real(&program_of(parent)?)? == real(&std::env::current_exe().ok()?)?).then_some(parent)
}

/// The program the process `pid` runs.
#[cfg(target_os = "macos")]
fn program_of(pid: u32) -> Option<PathBuf> {
    let mut path = vec![0_u8; usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?];
    let size = u32::try_from(path.len()).ok()?;
    let pid = i32::try_from(pid).ok()?;
    #[expect(
        unsafe_code,
        reason = "proc_pidpath fills the buffer it is given, at most its size"
    )]
    // SAFETY: `path` is writable for `size` bytes.
    let written = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    path.truncate(
        usize::try_from(written)
            .ok()
            .filter(|written| *written > 0)?,
    );
    String::from_utf8(path).ok().map(PathBuf::from)
}

/// Elsewhere nothing a helper reads is guarded by the app's permissions.
#[cfg(not(target_os = "macos"))]
fn parent() -> Option<u32> {
    #[cfg(unix)]
    return Some(std::os::unix::process::parent_id());
    #[cfg(not(unix))]
    Some(0)
}

/// The front app's selection, read in a helper given `deadline`, and the
/// clipboard the helper handed over before it copied, if it got that far
/// (macOS: elsewhere `front_selection` answers without a helper).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn selection(deadline: Duration) -> (Result<FrontSelection, String>, Option<Before>) {
    match helper(&Job::Selection) {
        Ok(command) => {
            let (found, before) = run::<Selection>(command, deadline);
            (found.map(FrontSelection::from), before)
        },
        Err(error) => (Err(error), None),
    }
}

/// The words in the picture at `picture`, read in a helper given `deadline`.
pub(crate) fn text(picture: &Path, deadline: Duration) -> Result<String, String> {
    run::<String>(helper(&Job::Text(picture))?, deadline).0
}

/// This program, started as a helper for `job`. Never in a test, where
/// this program is the tests themselves.
fn helper(job: &Job<'_>) -> Result<Command, String> {
    if cfg!(test) {
        return Err("no helper runs in a test".to_owned());
    }
    let program =
        std::env::current_exe().map_err(|error| format!("cannot find this program: {error}"))?;
    let mut command = Command::new(program);
    match job {
        Job::Selection => command.env(JOB, "selection"),
        Job::Text(picture) => command.env(JOB, "text").env(PICTURE, picture),
    };
    Ok(command)
}

/// Runs `command`, a helper, and reads its answer, and the clipboard it
/// handed over if any (heard even when it then failed); kills it once
/// `deadline` passes.
fn run<T: DeserializeOwned>(
    mut command: Command,
    deadline: Duration,
) -> (Result<T, String>, Option<Before>) {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => return (Err(format!("cannot start the helper: {error}")), None),
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return (Err("the helper has no output".to_owned()), None);
    };
    // Read as it is written, so a full pipe never holds the helper up.
    let (said, lines) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut stdout = std::io::BufReader::new((&mut stdout).take(MOST_OUTPUT as u64 + 1));
        loop {
            let mut line = Vec::new();
            match stdout.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if said.send(line).is_err() => break,
                Ok(_) => {},
            }
        }
    });
    let started = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if started.elapsed() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!(
                    "the helper took longer than {}s and was stopped",
                    deadline.as_secs_f32()
                ));
            },
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("cannot wait for the helper: {error}"));
            },
        }
    };
    // What it said, line by line, until the pipe closes: never waiting
    // past a moment for one that something it started holds open.
    let mut output = Vec::new();
    let listened = Instant::now();
    while let Ok(line) = lines.recv_timeout(LAST_WORDS.saturating_sub(listened.elapsed())) {
        output.extend(line);
    }
    let heard = hear::<T>(&output);
    let answer = match (ended, heard.answer) {
        (Err(why), _) => Err(why),
        _ if output.len() > MOST_OUTPUT => Err("the helper said too much".to_owned()),
        (Ok(_), Some(answer)) => answer,
        (Ok(status), None) if !status.success() => Err(format!("the helper failed ({status})")),
        (Ok(_), None) => Err(format!(
            "the helper's answer is unreadable: {}",
            heard
                .garbled
                .unwrap_or_else(|| "it said nothing".to_owned())
        )),
    };
    (answer, heard.before)
}

/// What a helper printed, line by line.
struct Heard<T> {
    answer: Option<Result<T, String>>,
    before: Option<Before>,
    /// Why a line did not read.
    garbled: Option<String>,
}

fn hear<T: DeserializeOwned>(output: &[u8]) -> Heard<T> {
    let mut heard = Heard {
        answer: None,
        before: None,
        garbled: None,
    };
    for line in output
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        match serde_json::from_slice::<Answer<T>>(line) {
            Ok(Answer::Copying(before)) => heard.before = Some(before),
            Ok(Answer::Ok(found)) => heard.answer = Some(Ok(found)),
            Ok(Answer::Error(error)) => heard.answer = Some(Err(error)),
            Err(error) => heard.garbled = Some(error.to_string()),
        }
    }
    heard
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    #[cfg(unix)]
    fn a_helper_that_answers_is_heard() {
        let said = run::<String>(
            shell(r#"printf '{"ok":"Ship it"}\n'"#),
            Duration::from_secs(5),
        );
        assert_eq!(said, (Ok("Ship it".to_owned()), None));
        let said = run::<String>(
            shell(r#"printf '{"error":"no permission"}'"#),
            Duration::from_secs(5),
        );
        assert_eq!(said, (Err("no permission".to_owned()), None));
    }

    #[test]
    #[cfg(unix)]
    fn the_clipboard_handed_over_is_heard_even_when_the_helper_then_fails() {
        let before = Before {
            count: 41,
            items: vec![vec![(
                "public.utf8-plain-text".to_owned(),
                "YWNtZQ==".to_owned(),
            )]],
        };
        let line = serde_json::to_string(&Answer::<Selection>::Copying(before.clone())).unwrap();
        // It hangs after the handover: stopped, and the clipboard is known.
        let said = run::<Selection>(
            shell(&format!("printf '%s\\n' '{line}'; sleep 30")),
            Duration::from_millis(300),
        );
        assert!(said.0.unwrap_err().contains("was stopped"));
        assert_eq!(said.1, Some(before.clone()));
        // It crashes after it.
        let said = run::<Selection>(
            shell(&format!("printf '%s\\n' '{line}'; kill -SEGV $$")),
            Duration::from_secs(5),
        );
        assert!(said.0.unwrap_err().contains("the helper failed"));
        assert_eq!(said.1, Some(before));
    }

    #[test]
    #[cfg(unix)]
    fn a_helper_that_hangs_or_dies_never_holds_the_app() {
        let started = Instant::now();
        let said = run::<String>(shell("sleep 30"), Duration::from_millis(300));
        assert!(said.0.unwrap_err().contains("was stopped"));
        assert!(started.elapsed() < Duration::from_secs(5));
        // Something the helper started still holds the pipe once it is
        // stopped (as `sh` leaves its command on Linux): not waited for.
        let started = Instant::now();
        let said = run::<String>(shell("(sleep 30); true"), Duration::from_millis(300));
        assert!(said.0.unwrap_err().contains("was stopped"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let said = run::<String>(shell("kill -SEGV $$"), Duration::from_secs(5));
        assert!(said.0.unwrap_err().contains("the helper failed"), "a crash");
        let said = run::<String>(shell("printf 'garbage'"), Duration::from_secs(5));
        assert!(said.0.unwrap_err().contains("unreadable"));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_helper_knows_its_parents_program() {
        let real = |path: PathBuf| path.canonicalize().unwrap();
        let own = real(std::env::current_exe().unwrap());
        assert_eq!(real(program_of(std::process::id()).unwrap()), own);
        // These tests' parent is another program (cargo, a shell): a helper
        // started so would refuse.
        assert!(parent().is_none());
    }

    #[test]
    fn a_selection_crosses_whole() {
        let found = FrontSelection {
            app: FrontApp {
                name: "Notes".into(),
                bundle: Some("com.apple.Notes".into()),
                pid: 42,
            },
            title: Some("acme".into()),
            url: None,
            text: Some("Ship the acme release".into()),
            html: Some("<b>Ship</b>".into()),
            rtf: None,
            via: Some("copy"),
        };
        let json = serde_json::to_vec(&Answer::Ok(Selection::from(found.clone()))).unwrap();
        let Answer::Ok(read) = serde_json::from_slice::<Answer<Selection>>(&json).unwrap() else {
            panic!("an answer");
        };
        assert_eq!(FrontSelection::from(read), found);
    }
}
