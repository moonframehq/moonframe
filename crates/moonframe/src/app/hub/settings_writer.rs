use gpui_kit::{BackgroundExecutor, Task};

/// All windows share one queue. Even when a configuration install owns
/// the file lock, a settings action can return to the next frame immediately.
#[derive(Default)]
pub(crate) struct Writer {
    pending: Option<Task<()>>,
}

impl Writer {
    pub(crate) fn enqueue(
        &mut self,
        bg: &BackgroundExecutor,
        write: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        let earlier = self.pending.take();
        self.pending = Some(bg.spawn(async move {
            if let Some(task) = earlier {
                task.await;
            }
            if let Err(problem) = write() {
                tracing::warn!("cannot save settings: {problem}");
            }
        }));
    }

    pub(crate) fn drain(&mut self) -> Option<Task<()>> {
        self.pending.take()
    }
}
