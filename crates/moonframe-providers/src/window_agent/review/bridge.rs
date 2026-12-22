//! Reusable non-blocking wake-queue bridge built on [WindowAgent::local_host].
//! Lets native review providers run window-thread callbacks without duplicating
//! channel setup or ever blocking the UI thread.

use {
    crate::window_agent::WindowAgent,
    moonframe_core::Workspace,
    std::{
        sync::{
            Arc,
            mpsc::{self, Receiver, SyncSender},
        },
        time::Duration,
    },
};

type Wake = Arc<dyn Fn() + Send + Sync>;
type Task<S> = Box<dyn FnOnce(&Workspace, &mut S) + Send>;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// Off-thread handle to a window-local review state `S`.
pub struct ReviewBridge<S> {
    bind: Receiver<Wake>,
    wake: Option<Wake>,
    queue: SyncSender<Task<S>>,
    timeout: Duration,
}

impl<S: Default + 'static> ReviewBridge<S> {
    /// Pair a [WindowAgent] installed on the window with an off-thread bridge.
    pub fn connect() -> (WindowAgent, Self) {
        Self::connect_with(S::default())
    }
}

impl<S: 'static> ReviewBridge<S> {
    pub fn connect_with(mut state: S) -> (WindowAgent, Self) {
        let (install, bind) = mpsc::sync_channel(1);
        let (queue, tasks) = mpsc::sync_channel::<Task<S>>(1);
        let agent = WindowAgent::local_host(
            move |wake| {
                let _ = install.try_send(wake);
            },
            move |ws| {
                if let Ok(task) = tasks.try_recv() {
                    task(ws, &mut state);
                }
            },
        );
        (agent, Self {
            bind,
            wake: None,
            queue,
            timeout: DEFAULT_TIMEOUT,
        })
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Execute one non-blocking closure on the window thread and wait for its result.
    /// Call only from a background worker or provider thread, never the UI thread.
    pub fn call<T: Send + 'static>(
        &mut self,
        run: impl FnOnce(&Workspace, &mut S) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        if self.wake.is_none() {
            self.wake = Some(
                self.bind
                    .recv_timeout(self.timeout)
                    .map_err(|_| "Window not connected.")?,
            );
        }
        let wake = self.wake.as_ref().ok_or("Window closed.")?;
        let (send, recv) = mpsc::sync_channel(1);
        self.queue
            .try_send(Box::new(move |ws, state| {
                let _ = send.try_send(run(ws, state));
            }))
            .map_err(|_| "Window busy.")?;
        wake();
        recv.recv_timeout(self.timeout)
            .map_err(|_| "Window did not answer.")?
    }
}
