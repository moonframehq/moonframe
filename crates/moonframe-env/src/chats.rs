//! Which chat a program belongs to. What a program says of itself proves
//! nothing, so the system is asked which one connected, and what started it.

use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

/// A chat that runs here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chat {
    /// Its program, which started the agent and all it runs.
    pub pid: u32,
    /// Only set for a fresh, active chat given this server at launch.
    pub signing_birth: Option<u64>,
    pub agent: String,
    /// The folder it works in as it was before its agent first ran, with no
    /// link left in it: the agent may have put another in its place since.
    /// None when that is not known; it then gets no folder's key.
    pub folder: Option<PathBuf>,
}

/// Read on the chat launch thread and again on the signing worker. Never
/// restored from the session file. Without the provider no keys are offered.
pub fn signing_birth(pid: u32) -> Option<u64> {
    #[cfg(feature = "provider")]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let mut system = System::new().ok()?;
        let pid = Pid::from_u32(pid);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        let start = system.process(pid)?.start_time();
        (start != 0).then_some(start)
    }
    #[cfg(not(feature = "provider"))]
    {
        let _ = pid;
        None
    }
}

type Chats = Box<dyn Fn() -> Vec<Chat> + Send>;
static CHATS: Mutex<Option<Chats>> = Mutex::new(None);

/// Sets what lists the chats that run: the provider that has them, each time
/// it starts.
pub fn offer_chats(chats: impl Fn() -> Vec<Chat> + Send + 'static) {
    *CHATS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(chats));
}

/// The chat whose program is `pid`, while it runs.
#[cfg(feature = "provider")]
pub(crate) fn running(pid: u32) -> Option<Chat> {
    let chats = CHATS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut chats = chats.as_ref().map(|chats| chats())?.into_iter();
    chats.find(|chat| chat.pid == pid)
}

#[cfg(all(unix, feature = "provider"))]
pub(crate) use unix::{asks, descends, peer};

#[cfg(all(unix, feature = "provider"))]
mod unix {
    use {
        super::{CHATS, Chat},
        std::{os::unix::net::UnixStream, sync::PoisonError},
        sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System},
    };

    /// Most programs between a chat's and one it runs.
    const DEEPEST: usize = 64;

    /// The program at the other end of `stream`.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(crate) fn peer(stream: &UnixStream) -> Option<u32> {
        use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
        u32::try_from(getsockopt(stream, PeerCredentials).ok()?.pid()).ok()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn peer(stream: &UnixStream) -> Option<u32> {
        use nix::sys::socket::{getsockopt, sockopt::LocalPeerPid};
        u32::try_from(getsockopt(stream, LocalPeerPid).ok()?).ok()
    }

    /// Unknown there, so every program is refused.
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    pub(crate) fn peer(_stream: &UnixStream) -> Option<u32> {
        None
    }

    /// `pid`, then what started it, and so on up.
    fn line(pid: u32) -> impl Iterator<Item = u32> {
        let mut system = System::new().ok();
        std::iter::successors(Some(pid), move |pid| {
            let system = system.as_mut()?;
            let pid = Pid::from_u32(*pid);
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing(),
            );
            Some(system.process(pid)?.parent()?.as_u32())
        })
        .take_while(|pid| *pid > 1)
        .take(DEEPEST)
    }

    /// Whether `pid` is the program `root`, or one it started.
    pub(crate) fn descends(pid: u32, root: u32) -> bool {
        line(pid).any(|one| one == root)
    }

    /// The chat the program at the other end of `stream` runs in.
    pub(crate) fn asks(stream: &UnixStream) -> Option<Chat> {
        let peer = peer(stream)?;
        let chats = CHATS.lock().unwrap_or_else(PoisonError::into_inner);
        let chats = chats.as_ref().map(|chats| chats())?;
        line(peer).find_map(|pid| chats.iter().find(|chat| chat.pid == pid).cloned())
    }
}
