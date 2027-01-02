//! The kernel's own word that a folder changed. `notify` would do, but its
//! thread for FSEvents wakes twice a second to see whether it should stop.

use {
    rustix::event::kqueue::{
        Event, EventFilter, EventFlags, UserDefinedFlags, UserFlags, VnodeEvents, kevent, kqueue,
    },
    std::{
        fs::File,
        io,
        os::fd::{AsRawFd as _, OwnedFd},
        path::Path,
        ptr,
        sync::Arc,
    },
};

/// Ends the wait when dropped.
pub(super) struct Stop(Arc<OwnedFd>);

pub(super) struct Changes {
    queue: Arc<OwnedFd>,
    /// Open for as long as the queue is asked about it.
    _folder: File,
}

/// What changes in `folder` from now on.
pub(super) fn of(folder: &Path) -> io::Result<(Stop, Changes)> {
    let folder = File::open(folder)?;
    let queue = Arc::new(kqueue()?);
    let changed = EventFilter::Vnode {
        vnode: folder.as_raw_fd(),
        flags: VnodeEvents::WRITE,
    };
    tell(&queue, &[
        Event::new(
            changed,
            EventFlags::ADD | EventFlags::CLEAR,
            ptr::null_mut(),
        ),
        Event::new(
            stopping(UserFlags::empty()),
            EventFlags::ADD,
            ptr::null_mut(),
        ),
    ])?;
    let changes = Changes {
        queue: queue.clone(),
        _folder: folder,
    };
    Ok((Stop(queue), changes))
}

fn stopping(flags: UserFlags) -> EventFilter {
    EventFilter::User {
        ident: 0,
        flags,
        user_flags: UserDefinedFlags::new(0),
    }
}

#[allow(unsafe_code, reason = "see SAFETY")]
fn tell(queue: &OwnedFd, events: &[Event]) -> io::Result<()> {
    let none: &mut [Event] = &mut [];
    // SAFETY: the one descriptor named, the folder's, is open here, and
    // `Changes` keeps it so for as long as it waits on the queue.
    unsafe { kevent(queue, events, none, None) }?;
    Ok(())
}

impl Changes {
    /// Sleeps until something changed; false once nobody listens.
    #[allow(unsafe_code, reason = "see SAFETY")]
    pub(super) fn wait(&self) -> bool {
        let mut events = Vec::with_capacity(2);
        loop {
            let buffer = rustix::buffer::spare_capacity(&mut events);
            // SAFETY: nothing is added to the queue, and the folder it was
            // given is open in `self`.
            match unsafe { kevent(&self.queue, &[], buffer, None) } {
                Ok(_) => break,
                Err(rustix::io::Errno::INTR) => {},
                Err(error) => {
                    tracing::error!("launches are no longer heard: {error}");
                    return false;
                },
            }
        }
        !(events.iter()).any(|event| matches!(event.filter(), EventFilter::User { .. }))
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        let stop = Event::new(
            stopping(UserFlags::TRIGGER),
            EventFlags::empty(),
            ptr::null_mut(),
        );
        if let Err(error) = tell(&self.0, &[stop]) {
            tracing::warn!("the wait for launches goes on: {error}");
        }
    }
}
