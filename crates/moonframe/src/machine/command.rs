//! The `sheprd machine` command lines a `ui.machine` runs, built apart from
//! running them so tests need no Sheprd.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant, SystemTime},
};

/// The longest one `sheprd` command may take: past it, the command is
/// stopped, so a stalled guest frees its worker and its capture slot.
const DEADLINE: Duration = Duration::from_secs(15);
/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(10);

/// What overrides where `sheprd` is looked for.
const OVERRIDE: &str = "SHEPRD_BIN";
/// Where the Mac app keeps it, when it is not on `PATH`.
const MAC_APP: &str = "/Applications/Sheprd.app/Contents/MacOS/sheprd";
/// Where the Linux package puts it.
const LINUX: &str = "/usr/bin/sheprd";
/// The most notches one `scroll` command turns, each way.
pub(super) const MOST_NOTCHES: i32 = 100;
/// The most text one `type` command takes.
pub(super) const MOST_TYPED: usize = 4096;

/// A machine, on this computer or another one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Target {
    pub(crate) name: String,
    pub(crate) host: Option<String>,
}

/// One thing to do in the guest, in its screen's pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Act {
    // keep-sorted start
    Click {
        x: u32,
        y: u32,
        right: bool,
        double: bool,
    },
    Drag {
        from: (u32, u32),
        to: (u32, u32),
        right: bool,
    },
    Key(String),
    Move {
        x: u32,
        y: u32,
    },
    Scroll {
        x: u32,
        y: u32,
        dx: i32,
        dy: i32,
    },
    Type(String),
    // keep-sorted end
}

impl Act {
    /// Folds `next` into this one when doing both comes to doing it alone or
    /// together: typing in a row, the pointer moving on, or the wheel
    /// turning on the same way at one place.
    pub(super) fn absorb(&mut self, next: &Act) -> bool {
        match (self, next) {
            (Act::Type(text), Act::Type(more))
                if text.chars().count() + more.chars().count() <= MOST_TYPED =>
            {
                text.push_str(more);
                true
            },
            (this @ Act::Move { .. }, Act::Move { .. }) => {
                *this = next.clone();
                true
            },
            (
                Act::Scroll { x, y, dx, dy },
                Act::Scroll {
                    x: next_x,
                    y: next_y,
                    dx: more_x,
                    dy: more_y,
                },
            ) if (&*x, &*y) == (next_x, next_y) => {
                // Turned back, it is not the sum: a page at its top stays
                // there for the turn up, and moves for the one down.
                if *dx * more_x < 0 || *dy * more_y < 0 {
                    return false;
                }
                let (across, down) = (*dx + more_x, *dy + more_y);
                if across.abs().max(down.abs()) > MOST_NOTCHES {
                    return false;
                }
                (*dx, *dy) = (across, down);
                true
            },
            _ => false,
        }
    }
}

impl Act {
    /// This act as any `sheprd` takes it: one that reads no text on stdin
    /// (see [`perform`]) would read text starting with a dash as an option,
    /// so its leading dashes are pressed as keys.
    pub(super) fn spelled(self) -> Vec<Act> {
        let Act::Type(text) = &self else {
            return vec![self];
        };
        let rest = text.trim_start_matches('-');
        let dashes = text.len() - rest.len();
        if dashes == 0 {
            return vec![self];
        }
        let mut acts = vec![Act::Key("-".to_owned()); dashes];
        if !rest.is_empty() {
            acts.push(Act::Type(rest.to_owned()));
        }
        acts
    }
}

/// The arguments after `sheprd` that take `target`'s screenshot into `path`.
pub(super) fn screenshot(target: &Target, path: &Path) -> Vec<String> {
    let mut args = prefix(target, "screenshot");
    args.push(path.to_string_lossy().into_owned());
    args
}

/// The arguments after `sheprd` that do `act` in `target`.
pub(super) fn act(target: &Target, act: &Act) -> Vec<String> {
    let number = |value: u32| value.to_string();
    match act {
        Act::Click {
            x,
            y,
            right,
            double,
        } => {
            let mut args = prefix(target, "click");
            args.extend([number(*x), number(*y)]);
            if *right {
                args.push("--right".to_owned());
            }
            if *double {
                args.push("--double".to_owned());
            }
            args
        },
        Act::Drag { from, to, right } => {
            let mut args = prefix(target, "drag");
            args.extend([number(from.0), number(from.1), number(to.0), number(to.1)]);
            if *right {
                args.push("--right".to_owned());
            }
            args
        },
        Act::Move { x, y } => {
            let mut args = prefix(target, "move");
            args.extend([number(*x), number(*y)]);
            args
        },
        Act::Scroll { x, y, dx, dy } => {
            let mut args = prefix(target, "scroll");
            args.extend([number(*x), number(*y), dx.to_string(), dy.to_string()]);
            args
        },
        Act::Type(text) => {
            let mut args = prefix(target, "type");
            args.push(text.chars().take(MOST_TYPED).collect());
            args
        },
        Act::Key(key) => {
            let mut args = prefix(target, "key");
            args.push(key.clone());
            args
        },
    }
}

/// Does `act` in `target`. Text goes in on stdin, as a command line shows in
/// the process list; only a Sheprd from before `machine type --stdin` still
/// gets it as an argument.
pub(super) fn perform(binary: &Path, target: &Target, act: &Act) -> Result<(), Failed> {
    let Act::Type(text) = act else {
        return run(binary, &self::act(target, act));
    };
    let version = Version::of(binary);
    if version.is_none() || *without_stdin() != version {
        let mut args = prefix(target, "type");
        args.push("--stdin".to_owned());
        let text: String = text.chars().take(MOST_TYPED).collect();
        match run_within(binary, &args, Some(text), DEADLINE) {
            // It typed nothing. No other failure puts the text on a command
            // line: a Sheprd that reads stdin may refuse the host, say.
            Err(Failed::NoStdin(_)) => *without_stdin() = version,
            done => return done,
        }
    }
    run(binary, &self::act(target, act))
}

/// One installed `sheprd`: an update changes when its file was written.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Version(PathBuf, SystemTime);

impl Version {
    fn of(binary: &Path) -> Option<Self> {
        let written = binary.metadata().ok()?.modified().ok()?;
        Some(Self(binary.to_owned(), written))
    }
}

/// The `sheprd` found to take no text on stdin, so each word typed does not
/// ask it again; an updated one is asked anew.
fn without_stdin() -> std::sync::MutexGuard<'static, Option<Version>> {
    static KNOWN: Mutex<Option<Version>> = Mutex::new(None);
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `machine [--host HOST] VERB NAME`.
fn prefix(target: &Target, verb: &str) -> Vec<String> {
    let mut args = vec!["machine".to_owned()];
    if let Some(host) = &target.host {
        args.extend(["--host".to_owned(), host.clone()]);
    }
    args.extend([verb.to_owned(), target.name.clone()]);
    args
}

/// Where `sheprd` is: `SHEPRD_BIN`, else on `PATH`, else where the Mac app,
/// the Linux package or a user's install keeps it, the folders the
/// `machines` provider looks in too (an app opened from a launcher gets a
/// short `PATH`).
pub(super) fn binary() -> Result<PathBuf, String> {
    if !cfg!(unix) {
        return Err("virtual machines show on Linux and macOS only".to_owned());
    }
    if let Some(path) = std::env::var_os(OVERRIDE).filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .map(|folder| folder.join("sheprd"));
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".local/bin/sheprd"));
    on_path
        .chain([
            PathBuf::from(LINUX),
            PathBuf::from("/usr/local/bin/sheprd"),
            PathBuf::from("/opt/homebrew/bin/sheprd"),
        ])
        .chain(home)
        .chain([PathBuf::from(MAC_APP)])
        .find(|path| path.is_file())
        .ok_or_else(|| "Sheprd is not installed (no `sheprd` found)".to_owned())
}

/// Why a `sheprd` command did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failed {
    // keep-sorted start
    /// Sheprd had too many requests waiting and never took this one in:
    /// the same command can run again without doing it twice.
    Busy(String),
    /// Sheprd is from before `machine type --stdin`, and did nothing.
    NoStdin(String),
    Other(String),
    // keep-sorted end
}

impl From<String> for Failed {
    fn from(reason: String) -> Self {
        Self::Other(reason)
    }
}

impl From<Failed> for String {
    fn from(failed: Failed) -> Self {
        let (Failed::Busy(reason) | Failed::NoStdin(reason) | Failed::Other(reason)) = failed;
        reason
    }
}

/// How `sheprd` exits when it is [`Failed::Busy`].
const BUSY: i32 = 6;
/// How it exits when it does not take the command line.
const USAGE: i32 = 2;
/// What it then says when it is [`Failed::NoStdin`], in every language: one
/// that knows `--stdin` never asks for TEXT beside it.
const WANTS_TEXT: &str = "machine requires TEXT";

/// Runs `sheprd` with `args`, stopping it after [`DEADLINE`]; on failure,
/// the last line it wrote to stderr.
pub(super) fn run(binary: &Path, args: &[String]) -> Result<(), Failed> {
    run_within(binary, args, None, DEADLINE)
}

/// [`run`], with `input` on the command's stdin.
fn run_within(
    binary: &Path,
    args: &[String],
    input: Option<String>,
    deadline: Duration,
) -> Result<(), Failed> {
    let mut child = Command::new(binary)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run sheprd: {error}"))?;
    // Written apart, so one that reads nothing is still stopped in time;
    // one that left without reading says why itself.
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        thread::spawn(move || {
            let _ = pipe.write_all(input.as_bytes());
        });
    }
    // Read as it writes, so a full pipe never holds it up.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if started.elapsed() < deadline => thread::sleep(POLL),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!(
                    "sheprd did not answer within {} s",
                    deadline.as_secs()
                ));
            },
            Err(error) => break Err(format!("cannot wait for sheprd: {error}")),
        }
    };
    // Past the deadline, what it left running may hold its pipes open:
    // the readers end on their own.
    let status = status?;
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    let reason = last_line(&stderr)
        .or_else(|| last_line(&stdout))
        .unwrap_or_else(|| format!("sheprd failed ({status})"));
    Err(match status.code() {
        Some(BUSY) => Failed::Busy(reason),
        Some(USAGE) if says(&stderr, WANTS_TEXT) => Failed::NoStdin(reason),
        _ => Failed::Other(reason),
    })
}

/// Whether one of the lines is `line`.
fn says(bytes: &[u8], line: &str) -> bool {
    String::from_utf8_lossy(bytes)
        .lines()
        .any(|said| said.trim() == line)
}

/// The last line with something on it.
fn last_line(bytes: &[u8]) -> Option<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(200).collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn here() -> Target {
        Target {
            name: "default".to_owned(),
            host: None,
        }
    }

    fn line(args: Vec<String>) -> String {
        args.join(" ")
    }

    #[cfg(unix)]
    #[test]
    fn a_command_past_its_deadline_is_stopped_and_a_failure_says_why() {
        let shell = Path::new("/bin/sh");
        let args = |script: &str| vec!["-c".to_owned(), script.to_owned()];
        let started = Instant::now();
        let stalled = run_within(shell, &args("sleep 5"), None, Duration::from_millis(100));
        assert!(String::from(stalled.unwrap_err()).contains("did not answer"));
        assert!(started.elapsed() < Duration::from_secs(4));
        let failed = run(shell, &args("echo no such machine >&2; exit 3"));
        assert_eq!(failed, Err(Failed::Other("no such machine".to_owned())));
        let busy = run(shell, &args("echo later >&2; exit 6"));
        assert_eq!(busy, Err(Failed::Busy("later".to_owned())));
        assert_eq!(run(shell, &args("true")), Ok(()));
    }

    /// A `sheprd` in `dir` that runs `script`. A shell writes it: a file this
    /// process has open for writing may not run while another test forks.
    #[cfg(unix)]
    fn fake(dir: &Path, script: &str) -> PathBuf {
        let script = format!("#!/bin/sh\ncd '{}'\n{script}\n", dir.display());
        let written = Command::new("/bin/sh")
            .args([
                "-c",
                "printf %s \"$1\" > new && chmod +x new && mv new sheprd",
            ])
            .args(["sh", &script])
            .current_dir(dir)
            .status();
        assert!(written.unwrap().success());
        dir.join("sheprd")
    }

    #[cfg(unix)]
    #[test]
    fn text_goes_in_on_stdin_unless_sheprd_is_too_old_to_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let said = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap_or_default();
        let reads = "echo \"$*\" >> args; cat > text";
        let binary = fake(dir.path(), reads);
        let text = Act::Type("it's a secret\n".to_owned());
        assert_eq!(perform(&binary, &here(), &text), Ok(()));
        assert_eq!(said("args"), "machine type default --stdin\n");
        assert_eq!(said("text"), "it's a secret\n");

        // An older one is asked once, then given the text as it takes it.
        std::fs::remove_file(dir.path().join("args")).unwrap();
        let old = "echo \"$*\" >> args; case \"$*\" in *--stdin) echo machine requires TEXT >&2; echo Usage >&2; exit 2;; esac";
        let binary = fake(dir.path(), old);
        for word in ["one", "two"] {
            let typed = perform(&binary, &here(), &Act::Type(word.to_owned()));
            assert_eq!(typed, Ok(()));
        }
        assert_eq!(
            said("args"),
            "machine type default --stdin\nmachine type default one\nmachine type default two\n"
        );

        // Nothing else that fails is a reason to show the text, the first
        // time or the next: a busy Sheprd, nor one refusing something else.
        for (code, why) in [(6, "busy"), (2, "machine --host is not valid")] {
            std::fs::remove_file(dir.path().join("args")).unwrap();
            thread::sleep(Duration::from_millis(20));
            let script = format!("echo \"$*\" >> args; echo {why} >&2; exit {code}");
            let binary = fake(dir.path(), &script);
            for _ in 0..2 {
                let failed = perform(&binary, &here(), &text).unwrap_err();
                assert_eq!(matches!(failed, Failed::Busy(_)), code == 6);
                assert_eq!(String::from(failed), why);
            }
            assert_eq!(said("args"), "machine type default --stdin\n".repeat(2));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_command_that_never_reads_its_input_is_still_stopped() {
        let args = ["-c".to_owned(), "sleep 5".to_owned()];
        let started = Instant::now();
        let input = Some("x".repeat(1 << 20));
        let stalled = run_within(
            Path::new("/bin/sh"),
            &args,
            input,
            Duration::from_millis(100),
        );
        assert!(String::from(stalled.unwrap_err()).contains("did not answer"));
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn each_act_is_one_sheprd_machine_command() {
        let target = here();
        let cases = [
            (
                Act::Click {
                    x: 10,
                    y: 20,
                    right: false,
                    double: false,
                },
                "machine click default 10 20",
            ),
            (
                Act::Click {
                    x: 1,
                    y: 2,
                    right: true,
                    double: true,
                },
                "machine click default 1 2 --right --double",
            ),
            (
                Act::Drag {
                    from: (1, 2),
                    to: (30, 40),
                    right: false,
                },
                "machine drag default 1 2 30 40",
            ),
            (Act::Move { x: 5, y: 6 }, "machine move default 5 6"),
            (
                Act::Scroll {
                    x: 5,
                    y: 6,
                    dx: 0,
                    dy: -3,
                },
                "machine scroll default 5 6 0 -3",
            ),
            (Act::Key("cmd+q".to_owned()), "machine key default cmd+q"),
        ];
        for (act, expected) in cases {
            assert_eq!(line(super::act(&target, &act)), expected);
        }
        assert_eq!(act(&target, &Act::Type("rf me".to_owned())), [
            "machine", "type", "default", "rf me"
        ]);
    }

    #[test]
    fn another_computer_is_named_before_the_verb() {
        let target = Target {
            name: "dev".to_owned(),
            host: Some("studio".to_owned()),
        };
        assert_eq!(
            line(screenshot(&target, Path::new("/tmp/x.png"))),
            "machine --host studio screenshot dev /tmp/x.png"
        );
        assert_eq!(
            line(act(&target, &Act::Key("escape".to_owned()))),
            "machine --host studio key dev escape"
        );
    }

    #[test]
    fn typing_in_a_row_and_moves_fold_together() {
        let mut typed = Act::Type("he".to_owned());
        assert!(typed.absorb(&Act::Type("llo".to_owned())));
        assert_eq!(typed, Act::Type("hello".to_owned()));
        assert!(!typed.absorb(&Act::Key("return".to_owned())));
        let mut moved = Act::Move { x: 1, y: 1 };
        assert!(moved.absorb(&Act::Move { x: 9, y: 8 }));
        assert_eq!(moved, Act::Move { x: 9, y: 8 });
        let turn = |x, dy| Act::Scroll { x, y: 1, dx: 0, dy };
        let mut turned = turn(1, 60);
        assert!(turned.absorb(&turn(1, 20)));
        assert_eq!(turned, turn(1, 80));
        // Elsewhere, or past what one command takes, it is one of its own.
        assert!(!turned.absorb(&turn(2, 1)));
        assert!(!turned.absorb(&turn(1, 21)));
        // Turned back, it is too: at a page's top the turn up does nothing.
        assert!(!turned.absorb(&turn(1, -1)));
        assert_eq!(turned, turn(1, 80));
        let mut long = Act::Type("a".repeat(MOST_TYPED));
        assert!(!long.absorb(&Act::Type("b".to_owned())));
    }

    #[test]
    fn leading_dashes_are_pressed_not_typed() {
        assert_eq!(Act::Type("--x-y".into()).spelled(), vec![
            Act::Key("-".into()),
            Act::Key("-".into()),
            Act::Type("x-y".into()),
        ]);
        assert_eq!(Act::Type("-".into()).spelled(), vec![Act::Key("-".into())]);
        assert_eq!(Act::Type("a-".into()).spelled(), vec![Act::Type(
            "a-".into()
        )]);
        assert_eq!(Act::Key("escape".into()).spelled(), vec![Act::Key(
            "escape".into()
        )]);
    }

    #[test]
    fn a_failure_says_its_last_line() {
        assert_eq!(
            last_line(b"starting\nmachine default is not running\n\n").as_deref(),
            Some("machine default is not running")
        );
        assert_eq!(last_line(b"  \n"), None);
    }
}
