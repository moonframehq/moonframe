//! The chat program as a process: started apart from the app, told apart from
//! a later one of the same number, and ended with all it started.

use {
    serde_json::{Value, json},
    std::process::{Child, Command},
};

/// Has `command` start in a process group of its own, so it outlives the app
/// and ends whole, and with no console window on Windows.
pub(crate) fn apart(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW
            | windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP,
    );
}

/// A process, told apart from a later one of the same number by when it began.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Process {
    pub(crate) pid: u32,
    pub(crate) born: String,
}

impl Process {
    /// The process `pid`, if it runs and the system says when it began.
    pub(crate) fn of(pid: u32) -> Option<Self> {
        born(pid).map(|born| Self { pid, born })
    }

    /// What a later launch needs to know it again.
    pub(crate) fn record(&self) -> Value {
        json!({ "pid": self.pid, "born": self.born })
    }

    pub(crate) fn restore(saved: &Value) -> Option<Self> {
        let pid = saved.get("pid")?.as_u64()?;
        Some(Self {
            pid: u32::try_from(pid).ok()?,
            born: saved.get("born")?.as_str()?.to_owned(),
        })
    }

    pub(crate) fn runs(&self) -> bool {
        Self::of(self.pid).as_ref() == Some(self)
    }

    /// Ends it as [`end`] does, unless its number is another process's by now.
    pub(crate) fn end(&self) {
        if self.runs() {
            end(self.pid);
        }
    }
}

#[cfg(unix)]
fn born(pid: u32) -> Option<String> {
    let output = Command::new("ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        // Read the same wherever the Mac is by the next launch.
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let born = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!born.is_empty()).then_some(born)
}

/// When `pid` began, in Windows' own count (100 ns since 1601).
#[cfg(windows)]
#[allow(unsafe_code)]
fn born(pid: u32) -> Option<String> {
    use {
        std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
        windows_sys::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };
    let count =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let mut times = [FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    }; 4];
    let [began, ended, kernel, user] = &mut times;
    // SAFETY: OpenProcess borrows nothing; a handle it returns is ours alone
    // and OwnedHandle closes it. The four times outlive the call.
    let known = unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle::from_raw_handle(handle);
        GetProcessTimes(handle.as_raw_handle(), began, ended, kernel, user) != 0
    };
    // One that ended is still found while anything holds a handle to it.
    (known && count(*ended) == 0).then(|| count(*began).to_string())
}

/// Ends the chat program `pid` leads and the agent under it.
#[cfg(unix)]
pub(crate) fn end(pid: u32) {
    use rustix::process::{Pid, Signal, kill_process_group};
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return;
    };
    if let Err(error) = kill_process_group(pid, Signal::TERM) {
        tracing::debug!("chat: cannot end {pid:?}: {error}");
    }
}

#[cfg(windows)]
pub(crate) fn end(pid: u32) {
    let mut command = Command::new("taskkill");
    apart(&mut command);
    let ended = command
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    if let Err(error) = ended {
        tracing::debug!("chat: cannot end {pid}: {error}");
    }
}

/// Forcefully ends a spawned child, with all it started, and reaps it.
pub(crate) fn kill_and_reap(child: &mut Child) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        if let Some(pid) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
            let _ = kill_process_group(pid, Signal::KILL);
        }
    }
    #[cfg(windows)]
    end(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_known_by_when_it_began_until_it_ends() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("ping");
            command.args(["-n", "60", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("sleep");
            command.arg("60");
            command
        };
        command.stdout(std::process::Stdio::null());
        apart(&mut command);
        let mut child = command.spawn().unwrap();
        let running = Process::of(child.id());
        assert!(running.is_some());
        assert_eq!(Process::of(child.id()), running);
        end(child.id());
        assert!(!child.wait().unwrap().success());
        assert_eq!(Process::of(child.id()), None);
    }
}
