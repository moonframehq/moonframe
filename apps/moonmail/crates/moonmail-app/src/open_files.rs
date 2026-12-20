//! Every connected account keeps a socket and its own SQLite files open.
//! macOS starts apps with a limit of 256 open files, which a few dozen accounts use up.
#[cfg(unix)]
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// macOS refuses a higher soft limit (`OPEN_MAX`), even when the hard one is unlimited.
#[cfg(unix)]
const WANTED: u64 = 10_240;

/// Raise the soft limit as far as the hard one allows; never lower it.
#[cfg(unix)]
pub fn raise_limit() {
    let limit = getrlimit(Resource::Nofile);
    let wanted = limit.maximum.map_or(WANTED, |hard| hard.min(WANTED));
    if limit.current.is_none_or(|soft| soft >= wanted) {
        return;
    }
    if let Err(error) = setrlimit(
        Resource::Nofile,
        Rlimit {
            current: Some(wanted),
            maximum: limit.maximum,
        },
    ) {
        eprintln!("Moonmail: the open file limit was not raised: {error}");
    }
}

/// Windows does not use POSIX `RLIMIT_NOFILE`.
#[cfg(not(unix))]
pub fn raise_limit() {}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const CHILD: &str = "MOONMAIL_TEST_OPEN_FILES";

    /// The limit belongs to the whole process, so a child process lowers its
    /// own and raises it again; other tests keep theirs.
    #[test]
    fn raises_a_low_soft_limit_and_keeps_the_hard_one() -> anyhow::Result<()> {
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "open_files::tests::raises_a_low_soft_limit_and_keeps_the_hard_one",
                ])
                .env(CHILD, "1")
                .status()?;
            anyhow::ensure!(status.success(), "the child process failed");
            return Ok(());
        }
        let maximum = getrlimit(Resource::Nofile).maximum;
        let wanted = maximum.map_or(WANTED, |hard| hard.min(WANTED));
        let low = 128;
        anyhow::ensure!(low < wanted, "the hard limit leaves nothing to raise");
        setrlimit(
            Resource::Nofile,
            Rlimit {
                current: Some(low),
                maximum,
            },
        )?;
        raise_limit();
        let after = getrlimit(Resource::Nofile);
        assert_eq!(after.current, Some(wanted));
        assert_eq!(after.maximum, maximum);
        Ok(())
    }
}
