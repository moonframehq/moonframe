//! Where a chat listens. A program too old to be told where (see `spawn`) is
//! found by the sockets of the process we started alone: a newly created
//! socket in the shared endpoint directory may belong to another launch.

#[cfg(unix)]
use std::{
    path::Path,
    process::{Command, Stdio},
};
use {herdr_chat_protocol::EndpointId, std::path::PathBuf};

/// The folders chat programs make their sockets in: today's Sheprd's, then
/// the one the protocol crate names, which Sheprd used before.
#[cfg(unix)]
pub(super) fn folders() -> Vec<PathBuf> {
    herdr_chat_protocol::endpoint_dir()
        .map(|before| {
            let state = before.parent().and_then(Path::parent);
            state
                .map(|state| state.join("sheprd").join("chats"))
                .into_iter()
                .chain([before.clone()])
                .collect()
        })
        .unwrap_or_default()
}

/// Where the chat at `endpoint` listens: a socket in whichever folder has it,
/// or a named pipe on Windows.
pub(crate) fn address(endpoint: &EndpointId) -> Option<PathBuf> {
    #[cfg(unix)]
    if let Some(found) = in_folders(endpoint, &folders()) {
        return Some(found);
    }
    herdr_chat_protocol::endpoint_address(endpoint)
}

#[cfg(unix)]
fn in_folders(endpoint: &EndpointId, folders: &[PathBuf]) -> Option<PathBuf> {
    folders
        .iter()
        .map(|folder| folder.join(format!("{endpoint}.sock")))
        .find(|address| address.exists())
}

#[cfg(unix)]
pub(super) fn listening(pid: u32, folders: &[PathBuf]) -> Option<EndpointId> {
    #[cfg(target_os = "linux")]
    if let Some(endpoint) = proc_endpoint(pid, folders) {
        return Some(endpoint);
    }
    let output = Command::new("lsof")
        .args(["-a", "-U", "-Fn", "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix('n'))
        .find_map(|path| endpoint_of(Path::new(path), folders))
}

#[cfg(unix)]
fn endpoint_of(path: &Path, folders: &[PathBuf]) -> Option<EndpointId> {
    if !folders.iter().any(|folder| path.parent() == Some(folder)) || path.extension()? != "sock" {
        return None;
    }
    path.file_stem()?.to_str()?.parse().ok()
}

#[cfg(target_os = "linux")]
fn proc_endpoint(pid: u32, folders: &[PathBuf]) -> Option<EndpointId> {
    let inodes: std::collections::HashSet<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .ok()?
        .flatten()
        .filter_map(|entry| std::fs::read_link(entry.path()).ok())
        .filter_map(|target| {
            target
                .to_str()?
                .strip_prefix("socket:[")?
                .strip_suffix(']')
                .map(str::to_owned)
        })
        .collect();
    let sockets = std::fs::read_to_string(format!("/proc/{pid}/net/unix")).ok()?;
    sockets.lines().skip(1).find_map(|line| {
        // The path may contain spaces; the first seven fields never do.
        let mut rest = line;
        let mut inode = "";
        for _ in 0..7 {
            rest = rest.trim_start();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            inode = &rest[..end];
            rest = &rest[end..];
        }
        inodes
            .contains(inode)
            .then(|| endpoint_of(Path::new(rest.trim_start()), folders))
            .flatten()
    })
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn another_process_socket_is_not_our_endpoint() {
        use std::os::unix::net::UnixListener;
        let dir = tempfile::tempdir().unwrap();
        let endpoint = EndpointId::random();
        // The second of two folders, as an older Sheprd's is.
        let folders = [dir.path().join("none"), dir.path().to_owned()];
        let address = dir.path().join(format!("{endpoint}.sock"));
        let _listener = UnixListener::bind(&address).unwrap();
        let mut other = Command::new("/bin/sleep").arg("10").spawn().unwrap();
        #[cfg(target_os = "linux")]
        wait_for_exec(other.id());
        let found = listening(other.id(), &folders);
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(found.is_none(), "claimed another process's socket");
        assert_eq!(in_folders(&endpoint, &folders), Some(address));
        assert_eq!(listening(std::process::id(), &folders), Some(endpoint));
    }

    /// Waits for `pid` to exec: until then, a forked child still holds
    /// this process's descriptors, the test's socket among them, and
    /// `/proc` shows it as the child's. Exec closes it (close-on-exec).
    /// Its program is then no longer this test's, whatever `sleep` resolves
    /// to (busybox and coreutils' single binary are not named `sleep`).
    #[cfg(target_os = "linux")]
    fn wait_for_exec(pid: u32) {
        let this = std::env::current_exe().unwrap();
        for _ in 0..500 {
            let exe = std::fs::read_link(format!("/proc/{pid}/exe"));
            if exe.is_ok_and(|exe| exe != this) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{pid} never exec'd");
    }
}
