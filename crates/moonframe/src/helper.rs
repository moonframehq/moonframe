//! Reads that run another app's code or a framework that can hang or crash
//! (the front app's selection through Accessibility and ⌘C, Vision's text
//! recognition) run in a helper: this same program, started again with
//! [`JOB`] naming the job, which prints its answer as JSON and exits. The
//! app waits for it no longer than a deadline and kills it then, so a hang
//! or a crash ends the helper, never the app. macOS holds the helper to
//! the app's own permissions (Accessibility, Screen Recording): it is the
//! app's child.

use {
    moonframe_core::{FrontApp, FrontSelection},
    serde::{Deserialize, Serialize},
    std::{
        io::Read as _,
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
/// The most a helper may print: a selection's text, HTML and RTF.
const MOST_OUTPUT: usize = 16 * 1024 * 1024;

/// A job for the helper.
pub(crate) enum Job<'a> {
    /// The front app's selection (`front_selection`).
    Selection,
    /// The words Vision reads in the picture at this path.
    Text(&'a Path),
}

/// What the helper prints: its answer, or why there is none.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Answer<T> {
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
pub(crate) fn serve() -> Option<ExitCode> {
    let job = std::env::var(JOB).ok()?;
    let printed = match job.as_str() {
        "selection" => print(crate::front_selection::read_here().map(Selection::from)),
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
    let answer = match found {
        Ok(found) => Answer::Ok(found),
        Err(error) => Answer::Error(error),
    };
    serde_json::to_writer(std::io::stdout().lock(), &answer).is_ok()
}

/// The front app's selection, read in a helper given `deadline`.
pub(crate) fn selection(deadline: Duration) -> Result<FrontSelection, String> {
    run::<Selection>(helper(&Job::Selection)?, deadline).map(FrontSelection::from)
}

/// The words in the picture at `picture`, read in a helper given `deadline`.
pub(crate) fn text(picture: &Path, deadline: Duration) -> Result<String, String> {
    run::<String>(helper(&Job::Text(picture))?, deadline)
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

/// Runs `command`, a helper, and reads its answer; kills it once
/// `deadline` passes.
fn run<T: for<'de> Deserialize<'de>>(
    mut command: Command,
    deadline: Duration,
) -> Result<T, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("cannot start the helper: {error}"))?;
    let mut stdout = child.stdout.take().ok_or("the helper has no output")?;
    // Read as it is written, so a full pipe never holds the helper up.
    let reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        let _ = (&mut stdout)
            .take(MOST_OUTPUT as u64 + 1)
            .read_to_end(&mut output);
        output
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "the helper took longer than {}s and was stopped",
                    deadline.as_secs()
                ));
            },
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => return Err(format!("cannot wait for the helper: {error}")),
        }
    };
    let output = reader.join().map_err(|_| "the helper's output was lost")?;
    if output.len() > MOST_OUTPUT {
        return Err("the helper said too much".to_owned());
    }
    match serde_json::from_slice::<Answer<T>>(&output) {
        Ok(Answer::Ok(found)) => Ok(found),
        Ok(Answer::Error(error)) => Err(error),
        Err(_) if !status.success() => Err(format!("the helper failed ({status})")),
        Err(error) => Err(format!("the helper's answer is unreadable: {error}")),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn a_helper_that_answers_is_heard() {
        let said = run::<String>(
            shell(r#"printf '{"ok":"Ship it"}'"#),
            Duration::from_secs(5),
        );
        assert_eq!(said, Ok("Ship it".to_owned()));
        let said = run::<String>(
            shell(r#"printf '{"error":"no permission"}'"#),
            Duration::from_secs(5),
        );
        assert_eq!(said, Err("no permission".to_owned()));
    }

    #[test]
    fn a_helper_that_hangs_or_dies_never_holds_the_app() {
        let started = Instant::now();
        let said = run::<String>(shell("sleep 30"), Duration::from_millis(300));
        assert!(said.unwrap_err().contains("was stopped"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let said = run::<String>(shell("kill -SEGV $$"), Duration::from_secs(5));
        assert!(said.unwrap_err().contains("the helper failed"), "a crash");
        let said = run::<String>(shell("printf 'garbage'"), Duration::from_secs(5));
        assert!(said.unwrap_err().contains("unreadable"));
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
