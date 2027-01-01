//! One time budget for a catalog refresh, including lazy Git object downloads.
use {
    crate::packages::git::{answer, command},
    std::{
        ffi::OsStr,
        fs::File,
        io::{self, Read as _, Seek as _, Write as _},
        path::Path,
        process::{Command, Output, Stdio},
        thread,
        time::{Duration, Instant},
    },
};

pub(in crate::packages) struct Job<'a> {
    deadline: Instant,
    cancelled: &'a dyn Fn() -> bool,
}

impl<'a> Job<'a> {
    pub(in crate::packages) fn new(cancelled: &'a dyn Fn() -> bool) -> Self {
        Self {
            deadline: Instant::now() + Duration::from_secs(90),
            cancelled,
        }
    }

    pub(in crate::packages) fn check(&self) -> Result<(), String> {
        if (self.cancelled)() {
            return Err("Catalog refresh cancelled".into());
        }
        if Instant::now() >= self.deadline {
            return Err("Catalog refresh timed out".into());
        }
        Ok(())
    }

    pub(in crate::packages) fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        self.with(dir, &[], args)
    }

    pub(in crate::packages) fn with(
        &self,
        dir: &Path,
        env: &[(&str, &OsStr)],
        args: &[&str],
    ) -> Result<String, String> {
        let mut cmd = command(dir, args);
        cmd.stdin(Stdio::null()).envs(env.iter().copied());
        self.capture(cmd, args, 1024 * 1024)
    }

    pub(in crate::packages) fn fed(
        &self,
        dir: &Path,
        args: &[&str],
        input: &str,
    ) -> Result<String, String> {
        let mut file = tempfile::tempfile().map_err(failed)?;
        file.write_all(input.as_bytes()).map_err(failed)?;
        file.rewind().map_err(failed)?;
        let mut cmd = command(dir, args);
        cmd.stdin(file);
        self.capture(cmd, args, 1024 * 1024)
    }

    pub(in crate::packages) fn within(
        &self,
        dir: &Path,
        args: &[&str],
        most: u64,
    ) -> Result<String, String> {
        let mut cmd = command(dir, args);
        cmd.stdin(Stdio::null());
        self.capture(cmd, args, most)
    }

    fn capture(&self, mut cmd: Command, args: &[&str], most: u64) -> Result<String, String> {
        self.check()?;
        // A blocking pipe read could outlive the process and the window.
        let out = tempfile::tempfile().map_err(failed)?;
        let err = tempfile::tempfile().map_err(failed)?;
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd
            .env("SSH_ASKPASS_REQUIRE", "never")
            .stdout(Stdio::from(out.try_clone().map_err(failed)?))
            .stderr(Stdio::from(err.try_clone().map_err(failed)?))
            .spawn()
            .map_err(failed)?;
        let mut wait = || {
            let mut delay = Duration::from_millis(1);
            loop {
                self.check()?;
                let status = child.try_wait().map_err(failed)?;
                if out.metadata().map_err(failed)?.len() > most
                    || err.metadata().map_err(failed)?.len() > 1024 * 1024
                {
                    return Err("Git output is over the catalog size limit".to_owned());
                }
                if let Some(status) = status {
                    return Ok(status);
                }
                thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(50));
            }
        };
        let status = wait().inspect_err(|_| {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                moonframe_providers::program::stop_group(&mut child);
            }
        })?;
        answer(args, &Output {
            status,
            stdout: read(out, most)?,
            stderr: read(err, 1024 * 1024)?,
        })
    }
}

fn read(mut file: File, limit: u64) -> Result<Vec<u8>, String> {
    file.rewind().map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes).map_err(failed)?;
    Ok(bytes)
}

fn failed(error: io::Error) -> String {
    format!("cannot run git: {error}")
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::packages::git::runner::Job,
        std::{cell::Cell, process::Command, time::Instant},
    };

    #[test]
    fn cancelled_git_can_roll_back_its_prepared_transaction() {
        use {
            crate::packages::{git::command, tests::repo},
            std::{
                io::{Write as _, pipe},
                time::Duration,
            },
        };
        let dir = tempfile::tempdir().unwrap();
        let repo = repo(dir.path(), "source", &[("file", "one")]);
        let lock = repo.join(".git/refs/moonframe/at.lock");
        let (input, mut send) = pipe().unwrap();
        // Keep stdin open so Git stays in the prepared transaction until
        // the runner observes the real ref lock and cancels it.
        writeln!(send, "start\ncreate refs/moonframe/at HEAD\nprepare").unwrap();
        let args = ["update-ref", "--stdin"];
        let mut cmd = command(&repo, &args);
        cmd.stdin(input);
        let cancel = || lock.is_file();
        let job = Job {
            deadline: Instant::now() + Duration::from_secs(5),
            cancelled: &cancel,
        };
        let error = job.capture(cmd, &args, 1024).unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
        assert!(!lock.exists(), "Git did not roll back its prepared ref");
    }

    #[test]
    fn catalog_process_is_stopped_on_cancellation_or_deadline() {
        let started = Cell::new(false);
        let cancel = || started.replace(true);
        let job = Job::new(&cancel);
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        assert!(
            job.capture(cmd, &["fetch"], 10)
                .is_err_and(|e| e.contains("cancelled"))
        );
        let expired = Job {
            deadline: Instant::now(),
            cancelled: &|| false,
        };
        assert!(expired.check().is_err_and(|e| e.contains("timed out")));
    }
}
