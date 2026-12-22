//! Only an actual platform drop can enter this adapter. Never resolve a file
//! from a mod message, a hover notification or a browser selection ticket.
use {
    super::{DesktopHost, DesktopSession, Job, PLAY, Reply, Selection, SendReply, player_contract},
    moonframe_core::{SHELL, Workspace},
    moonframe_desktop::{Error, RequestId},
    std::{
        path::{Component, Path, PathBuf},
        sync::Arc,
    },
};

type CaptureDrop = fn(&Path) -> Result<Selection, Error>;

#[derive(Clone)]
pub(super) struct PlayerDrop {
    main: PathBuf,
    capture: CaptureDrop,
}

impl DesktopHost {
    /// Bind a trusted installed main file. The callback may only construct a
    /// deferred read. Metadata checks and file IO belong on the preview worker.
    pub fn with_player_drop(mut self, player_main: PathBuf, capture: CaptureDrop) -> Self {
        self.player_drop = Some(PlayerDrop {
            main: player_main,
            capture,
        });
        self
    }

    pub(super) fn player_source(&self, ws: &Workspace) -> bool {
        self.player_drop.as_ref().is_some_and(|binding| {
            ws.slot(SHELL).and_then(|slot| slot.source()) == Some(binding.main.as_path())
        })
    }
}

impl DesktopSession {
    /// Called by the trusted renderer only on a committed file drop. The
    /// original OS path is private to the capture callback. No path or
    /// redeemable token is returned to Luau, even for rejected drops.
    pub fn drop_files(
        &mut self,
        ws: &Workspace,
        owner: &str,
        generation: u64,
        command: &str,
        paths: &[PathBuf],
        send: impl Fn(Reply) + Send + Sync + 'static,
    ) {
        if ws.desktop_generation(owner) != Some(generation) {
            return;
        }
        let send: SendReply = Arc::new(send);
        let request = RequestId::random().as_str().to_owned();
        let job = Job::new(owner, generation, request, None);
        let reject = |error| job.emit(&send, 1, "failed", Some(error));
        let Some(binding) = self.host.player_drop.as_ref() else {
            return reject(Error::Denied);
        };
        if !self.player_window
            || owner != SHELL
            || command != PLAY
            || !self.host.player_source(ws)
            || !player_contract(ws)
        {
            return reject(Error::Denied);
        }
        let [path] = paths else {
            return reject(Error::Invalid);
        };
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            return reject(Error::Denied);
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
        {
            return reject(Error::Unsupported);
        }

        let capture = binding.capture;
        // An OS gesture is never retried by request ID. Keep only the latest
        // admitted job for cancellation and leave it intact on a busy drop.
        if self.start(ws, &job, &send, || capture(path)) {
            self.active_drop = Some(job);
        }
    }
}
