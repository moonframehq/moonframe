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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{app::hub::settings_writer::Writer, settings},
        futures::channel::oneshot,
        gpui_kit::TestAppContext,
    };

    #[gpui_kit::test]
    fn settings_updates_wait_for_earlier_work_in_confirmation_order(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let bg = cx.update(|cx| cx.background_executor().clone());
        let (release, waiting) = oneshot::channel();
        let mut writer = Writer {
            pending: Some(bg.spawn(async move { waiting.await.unwrap() })),
        };
        for value in [1.25, 1.5] {
            let file = path.clone();
            writer.enqueue(&bg, move || {
                settings::save_number(&file, settings::ZOOM, value)
            });
        }
        cx.run_until_parked();
        assert!(!path.exists());
        release.send(()).unwrap();
        cx.run_until_parked();
        assert_eq!(settings::number(&path, settings::ZOOM), Some(1.5));
    }
}
