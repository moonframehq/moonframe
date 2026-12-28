//! The scheduler as a program of its own for another computer: the one released
//! with this very version, checked against the release's own checksums. It is
//! fetched here and sent there, so that computer needs no internet.

use {
    sha2::{Digest, Sha256},
    std::{fmt::Write, fs, io::Read, path::PathBuf, time::Duration},
    ureq::Agent,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/moonframehq/moonframe/releases/download";
/// A folder with programs to send instead, named as [`Target::file`] says,
/// while working on them.
const FOLDER: &str = "MOONFRAME_SCHEDULER_BUILDS";
const TIMEOUT: Duration = Duration::from_secs(300);
/// The most a program and the list of checksums may be, in bytes.
const MOST: u64 = 64 << 20;
const MOST_SUMS: u64 = 1 << 20;

/// What a program is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    // keep-sorted start
    LinuxArm,
    LinuxIntel,
    MacArm,
    MacIntel,
    // keep-sorted end
}

impl Target {
    /// For what `uname -s` and `uname -m` say.
    pub(super) fn of(system: &str, machine: &str) -> Option<Self> {
        Some(match (system, machine) {
            ("Linux", "aarch64" | "arm64") => Self::LinuxArm,
            ("Linux", "x86_64" | "amd64") => Self::LinuxIntel,
            ("Darwin", "arm64") => Self::MacArm,
            ("Darwin", "x86_64") => Self::MacIntel,
            _ => return None,
        })
    }

    pub(super) fn is_mac(self) -> bool {
        matches!(self, Self::MacArm | Self::MacIntel)
    }

    /// For the user.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::LinuxArm => "Linux · ARM64",
            Self::LinuxIntel => "Linux · x86_64",
            Self::MacArm => "macOS · Apple silicon",
            Self::MacIntel => "macOS · Intel",
        }
    }

    /// Linux's need nothing of the system they run on.
    fn triple(self) -> &'static str {
        match self {
            Self::LinuxArm => "aarch64-unknown-linux-musl",
            Self::LinuxIntel => "x86_64-unknown-linux-musl",
            Self::MacArm => "aarch64-apple-darwin",
            Self::MacIntel => "x86_64-apple-darwin",
        }
    }

    /// As .github/workflows/package.yml names it.
    fn file(self) -> String {
        format!("moonframe-schedulerd-{VERSION}-{}", self.triple())
    }
}

pub(super) struct Program {
    pub(super) bytes: Vec<u8>,
    pub(super) sum: String,
}

impl Program {
    pub(super) fn new(bytes: Vec<u8>) -> Self {
        let sum = hash(&bytes);
        Self { bytes, sum }
    }
}

/// The program for `target`; it waits on the network.
pub(super) fn fetch(target: Target) -> Result<Program, String> {
    let file = target.file();
    if let Some(folder) = std::env::var_os(FOLDER) {
        let path = PathBuf::from(folder).join(&file);
        let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        return Ok(Program::new(bytes));
    }
    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .https_only(true)
        .user_agent("Moonframe")
        .build()
        .into();
    let get = |name: &str, most: u64| -> Result<Vec<u8>, String> {
        let url = format!("{RELEASES}/v{VERSION}/{name}");
        let mut reply = agent.get(&url).call().map_err(told)?;
        let mut bytes = Vec::new();
        let mut body = reply.body_mut().as_reader().take(most + 1);
        body.read_to_end(&mut bytes)
            .map_err(|error| format!("The download stopped: {error}"))?;
        if bytes.len() as u64 > most {
            return Err("The download is larger than expected".to_owned());
        }
        Ok(bytes)
    };
    let sums = get("SHA256SUMS", MOST_SUMS)?;
    let sums = String::from_utf8_lossy(&sums);
    let expected = sum_of(&sums, &file).ok_or("This release has no scheduler for that computer")?;
    let program = Program::new(get(&file, MOST)?);
    if program.sum != expected {
        return Err("The download does not match its checksum".to_owned());
    }
    Ok(program)
}

fn told(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(404) => {
            "This version of the app was not released with a scheduler to install".to_owned()
        },
        ureq::Error::HostNotFound => {
            "The scheduler can't be downloaded: this computer is offline".to_owned()
        },
        other => format!("The scheduler can't be downloaded: {other}"),
    }
}

/// The checksum `sums`, as `sha256sum` prints them, has for `file`.
fn sum_of<'a>(sums: &'a str, file: &str) -> Option<&'a str> {
    let mut lines = sums.lines().filter_map(|line| line.split_once(' '));
    let (sum, _) = lines.find(|(_, name)| name.trim_start_matches([' ', '*']) == file)?;
    (sum.len() == 64 && sum.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(sum)
}

fn hash(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_checksum_is_taken_for_the_exact_file_only() {
        let sum = hash(b"x");
        let sums = format!("{sum}  a-1.0-x\n{sum} *b\nshort  c\n");
        assert_eq!(sum_of(&sums, "a-1.0-x"), Some(sum.as_str()));
        assert_eq!(sum_of(&sums, "b"), Some(sum.as_str()));
        assert_eq!(sum_of(&sums, "a-1.0"), None);
        assert_eq!(sum_of(&sums, "c"), None);
    }

    #[test]
    fn a_computer_there_is_no_program_for_is_told_apart() {
        assert_eq!(Target::of("Linux", "x86_64"), Some(Target::LinuxIntel));
        assert_eq!(Target::of("Darwin", "arm64"), Some(Target::MacArm));
        assert_eq!(Target::of("Linux", "armv7l"), None);
        assert_eq!(Target::of("FreeBSD", "amd64"), None);
    }

    #[test]
    fn the_release_packages_a_program_for_each_target() {
        let workflow = include_str!("../../../../../.github/workflows/package.yml");
        for target in [
            Target::LinuxArm,
            Target::LinuxIntel,
            Target::MacArm,
            Target::MacIntel,
        ] {
            let line = format!("target: {}\n", target.triple());
            assert!(workflow.contains(&line), "{line}");
        }
    }
}
