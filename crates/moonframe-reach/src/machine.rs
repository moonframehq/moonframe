//! A script run on another computer of the user's: over the SSH login that
//! Sheprd's own client keeps for it, or by a command the settings name.
//! Everything here waits on the network, so it runs on threads of its own.

use {
    sheprd_client::{Error, ScriptLimits, SshChannel, SshLane, shell_quote},
    std::{
        fmt,
        io::{self, Read, Write},
        process::Command,
        sync::atomic::AtomicBool,
        time::Duration,
    },
};

/// What every answer starts with, on a line of its own: a login shell may
/// print anything before a script runs.
pub const MARK: &str = "moonframe-chat 1";
/// A script that says nothing for this long has lost its host. Starting a
/// chat waits the longest, 20 s, for its program to listen.
const IDLE: Duration = Duration::from_secs(40);
/// What `ssh` exits with when it failed itself.
const SSH_FAILED: i32 = 255;
/// What a script exits with where Sheprd's chat program is not installed.
pub const NO_PROGRAM: i32 = 127;

/// Another computer, and how it is reached now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub id: String,
    pub name: String,
    pub(crate) reach: Reach,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// `[settings] machines`: a command that takes a script as one more
    /// argument, as `ssh box` does.
    Command(Vec<String>),
    /// An address of Sheprd's, `[user@]host`.
    Ssh(String),
}

/// Why something could not be done there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    // keep-sorted start
    /// It can't be reached now; it may be later.
    Away,
    /// It was reached, and this went wrong.
    Failed(String),
    /// Sheprd is not on it.
    Missing,
    /// It turned this computer away, which the user has to see to.
    Refused,
    /// No such computer is known here any more.
    Unknown,
    // keep-sorted end
}

impl Fault {
    /// Whether trying again changes nothing until the user did something.
    pub fn needs_user(&self) -> bool {
        !matches!(self, Self::Away)
    }

    /// What the user is told, of the computer they call `name`.
    pub fn told(&self, name: &str) -> String {
        match self {
            Self::Away => format!("{name} can't be reached. It may be off, asleep or offline."),
            Self::Failed(why) => format!("{name}: {why}"),
            Self::Missing => {
                format!("Sheprd is not installed on {name}. Install it there to chat on it.")
            },
            Self::Refused => format!(
                "{name} refused the sign-in. Connect to it once in Sheprd or a terminal, then try \
                 again."
            ),
            Self::Unknown => format!("{name} is no longer one of Sheprd's hosts."),
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.told("The computer"))
    }
}

impl From<Error> for Fault {
    fn from(error: Error) -> Self {
        match &error {
            Error::ScriptExit { status, stderr } => failed(status.code(), stderr),
            Error::Ssh(sheprd_client::ssh::Error::Refused(why)) if why.needs_user() => {
                Self::Refused
            },
            Error::ScriptOutputLimit => Self::Failed("it answered with too much".to_owned()),
            _ if error.kind() == io::ErrorKind::PermissionDenied => Self::Refused,
            _ if error.kind() == io::ErrorKind::InvalidInput => Self::Unknown,
            _ => {
                tracing::debug!("chat: a computer is not reached: {error}");
                Self::Away
            },
        }
    }
}

/// What it means that a script ended with `code`, having said `stderr`.
fn failed(code: Option<i32>, stderr: &str) -> Fault {
    const REFUSALS: &[&str] = &[
        "Host key verification failed",
        "Permission denied",
        "REMOTE HOST IDENTIFICATION HAS CHANGED",
        "Too many authentication failures",
    ];
    match code {
        Some(NO_PROGRAM) => Fault::Missing,
        Some(SSH_FAILED) if REFUSALS.iter().any(|said| stderr.contains(said)) => Fault::Refused,
        Some(SSH_FAILED) | None => Fault::Away,
        Some(code) => {
            let last = stderr.lines().rev().find(|line| !line.trim().is_empty());
            let why = last.map_or_else(|| format!("it ended with {code}"), str::to_owned);
            Fault::Failed(why.chars().take(300).collect())
        },
    }
}

impl Machine {
    /// One reached by the command `words`, which takes a script as one more
    /// argument.
    pub fn by_command(id: &str, name: &str, words: Vec<String>) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            reach: Reach::Command(words),
        }
    }

    /// Runs `script` there and answers what it printed after [`MARK`], at most
    /// `most` bytes.
    pub fn run(&self, script: &str, most: u64) -> Result<Vec<u8>, Fault> {
        self.feed(script, io::empty(), most)
    }

    /// [`Self::run`], with `input` for the script to read.
    pub fn feed(&self, script: &str, input: impl Read + Send, most: u64) -> Result<Vec<u8>, Fault> {
        let marked = format!("printf '%s\\n' '{MARK}'\n{script}");
        // The channel is free again once the script has ended.
        let (command, _channel) = self.command(&marked, SshLane::Quick)?;
        let limits = ScriptLimits {
            // And what a login shell says before.
            output: most.saturating_add(64 << 10),
            idle: IDLE,
        };
        let mut said = Vec::new();
        let never = AtomicBool::new(false);
        sheprd_client::run_script_command(command, input, &mut said, limits, &never)?;
        after_mark(said).ok_or_else(|| Fault::Failed("it gave no answer".to_owned()))
    }

    /// Runs `script` there with `input` to read, and writes what it says to
    /// `output` as it comes: first what a login shell says, and [`MARK`] on a
    /// line of its own. `cancelled` ends it at once.
    pub fn exchange(
        &self,
        script: &str,
        input: impl Read + Send,
        output: impl Write + Send,
        limits: ScriptLimits,
        cancelled: &AtomicBool,
    ) -> Result<(), Fault> {
        let marked = format!("printf '%s\\n' '{MARK}'\n{script}");
        let (command, _channel) = self.command(&marked, SshLane::Bulk)?;
        sheprd_client::run_script_command(command, input, output, limits, cancelled)?;
        Ok(())
    }

    /// Runs `script` there for as long as it says something at least each
    /// `idle`, and writes all that comes to `output`: first what a login shell
    /// says, which [`after_mark`] passes over.
    pub fn stream(
        &self,
        script: &str,
        output: impl Write + Send,
        limits: ScriptLimits,
        cancelled: &AtomicBool,
    ) -> Result<(), Fault> {
        let marked = format!("printf '%s\\n' '{MARK}'\n{script}");
        let (command, _channel) = self.command(&marked, SshLane::Bulk)?;
        sheprd_client::run_script_command(command, io::empty(), output, limits, cancelled)?;
        Ok(())
    }

    /// A dedicated connection for a sleeping filesystem watcher. It must
    /// neither occupy a shared transfer slot nor poll the script runner.
    pub fn watch_command(&self, script: &str) -> Result<Command, Fault> {
        match &self.reach {
            Reach::Ssh(target) => Ok(sheprd_client::ssh::script_command(target, script)?),
            Reach::Command(_) => self
                .command(script, SshLane::Bulk)
                .map(|(command, _)| command),
        }
    }

    /// What runs `script` there. The channel is to be kept until it ended.
    pub fn command(
        &self,
        script: &str,
        lane: SshLane,
    ) -> Result<(Command, Option<SshChannel>), Fault> {
        match &self.reach {
            Reach::Command(words) => {
                let (program, rest) = words.split_first().ok_or(Fault::Unknown)?;
                let mut command = Command::new(program);
                // `ssh` gives it to the login shell there, which may be another
                // than the one it is written for: zsh on a Mac.
                command
                    .args(rest)
                    .arg(format!("/bin/sh -c {}", shell_quote(script)));
                Ok((command, None))
            },
            Reach::Ssh(target) => Ok(sheprd_client::shared_script_command(target, script, lane)?),
        }
    }

    /// Lets a host that failed be tried at once: Sheprd's client waits longer
    /// each time, up to half an hour, and this has a pace of its own.
    pub fn try_anew(&self) {
        if let Reach::Ssh(target) = &self.reach {
            sheprd_client::forget_ssh_failures(target);
        }
    }

    /// Changes when the login to it was given up for a new one.
    pub fn generation(&self) -> u64 {
        match &self.reach {
            Reach::Ssh(target) => sheprd_client::shared_generation(target),
            Reach::Command(_) => 0,
        }
    }
}

/// What follows the line [`MARK`] in `said`.
pub fn after_mark(mut said: Vec<u8>) -> Option<Vec<u8>> {
    let mark = format!("{MARK}\n").into_bytes();
    let at = said
        .windows(mark.len())
        .position(|part| part == mark.as_slice())?;
    Some(said.split_off(at + mark.len()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_a_login_shell_says_first_is_no_answer() {
        let said = format!("Welcome!\n{MARK}\nsame\n");
        assert_eq!(after_mark(said.into_bytes()).unwrap(), b"same\n");
        assert_eq!(after_mark(b"Welcome!\n".to_vec()), None);
    }

    #[test]
    fn a_computer_that_is_off_is_not_one_that_refuses() {
        let off = "ssh: connect to host box port 22: Operation timed out";
        assert_eq!(failed(Some(255), off), Fault::Away);
        let refuses = "me@box: Permission denied (publickey).";
        assert_eq!(failed(Some(255), refuses), Fault::Refused);
        // The same words from the script are about a file there.
        assert_eq!(
            failed(Some(1), "mkdir: x: Permission denied\n"),
            Fault::Failed("mkdir: x: Permission denied".to_owned())
        );
        assert_eq!(failed(Some(127), ""), Fault::Missing);
        assert!(Fault::Refused.needs_user() && !Fault::Away.needs_user());
    }

    #[cfg(unix)]
    #[test]
    fn a_script_answers_and_a_command_that_is_not_there_is_away() {
        let machine = |words: &[&str]| Machine {
            id: "box".to_owned(),
            name: "Box".to_owned(),
            reach: Reach::Command(words.iter().map(|word| (*word).to_owned()).collect()),
        };
        let here = machine(&["/bin/sh", "-c"]);
        assert_eq!(here.run("echo \"it's me\"", 100).unwrap(), b"it's me\n");
        assert_eq!(here.run("exit 127", 100), Err(Fault::Missing));
        let gone = machine(&["/nowhere/ssh", "box"]);
        assert_eq!(gone.run("echo", 100), Err(Fault::Away));
    }
}
