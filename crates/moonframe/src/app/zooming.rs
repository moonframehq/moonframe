//! `app:zoom`: the page zoom, one for every window, kept in `settings.toml`
//! and shared as `app.zoom` (see `crate::zoom`).
//!
//! Mod requests are rate-limited (at most [`BURST`] changes in [`WINDOW`]),
//! and writing `settings.toml` settles for [`SAVE_SETTLE`] (and flushes on
//! quit), so a mod cannot freeze every window or hammer the disk.

use {
    crate::{
        app::{Hub, MoonframeApp, hub},
        settings,
        zoom::{MAX_ZOOM, MIN_ZOOM},
    },
    futures::channel::oneshot,
    gpui_kit::{App, BackgroundExecutor, Context, Window},
    std::{
        collections::VecDeque,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

/// At most this many zoom changes from mods in [`WINDOW`].
const BURST: usize = 5;
const WINDOW: Duration = Duration::from_secs(1);
/// Wait this long after a zoom change before writing `settings.toml`.
const SAVE_SETTLE: Duration = Duration::from_millis(500);

/// App-wide state for `app:zoom` on [`Hub`]: rate-limiting mod requests and
/// coalescing `settings.toml` writes across every window.
#[derive(Default)]
pub(super) struct Zoom {
    /// Whether the first window already read `settings.toml`.
    loaded: bool,
    /// When the recent mod zoom changes happened, oldest first.
    recent: VecDeque<Instant>,
    /// Whether we already warned about exceeding [`BURST`] since the last
    /// admitted change, so a flood does not spam the log.
    warned: bool,
    /// Pending write to `settings.toml`, if a change has not been saved yet.
    pending: Option<(PathBuf, f64)>,
    /// Whether a [`SAVE_SETTLE`] timer is already waiting to flush `pending`.
    settling: bool,
    /// At most one write is outstanding. Further choices coalesce in pending.
    in_flight: Option<f32>,
    /// The zoom last read from or successfully written to `settings.toml`.
    last_saved: Option<f32>,
    /// An import preceding the next user choice can change the file in between.
    after_import: bool,
    /// A watcher can see unrelated writes before an import reaches the file.
    imports: usize,
}

impl Hub {
    fn save_settled_zoom(&mut self, cx: &mut Context<Self>) {
        let Some((path, saved)) = self.zoom.begin_save() else {
            return;
        };
        let (done, completed) = oneshot::channel();
        self.settings_writer
            .enqueue(cx.background_executor(), move || {
                let result = settings::save_number(&path, settings::ZOOM, saved);
                let _ = done.send(result.is_ok());
                result
            });
        cx.spawn(async move |hub, cx| {
            let saved = matches!(completed.await, Ok(true));
            let _ = hub.update(cx, |hub, cx| {
                hub.zoom.finish_save(saved);
                hub.save_settled_zoom(cx);
            });
        })
        .detach();
    }

    /// At quit there may be no further UI callbacks. Queue the final choice
    /// behind any outstanding save before the settings writer is drained.
    pub(super) fn flush_zoom(&mut self, bg: &BackgroundExecutor) {
        let Some((path, saved)) = self.zoom.take_pending() else {
            return;
        };
        self.settings_writer.enqueue(bg, move || {
            settings::save_number(&path, settings::ZOOM, saved)
        });
    }
}

impl Zoom {
    /// Admits a mod zoom change at `now`, unless [`BURST`] already happened in
    /// [`WINDOW`]. On refusal, the `bool` is true once per burst so callers
    /// log one warning instead of flooding.
    fn admit(&mut self, now: Instant) -> Result<(), bool> {
        while self
            .recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= WINDOW)
        {
            self.recent.pop_front();
        }
        if self.recent.len() >= BURST {
            let warn = !std::mem::replace(&mut self.warned, true);
            return Err(warn);
        }
        self.recent.push_back(now);
        self.warned = false;
        Ok(())
    }

    /// Schedules `saved` to be written to `path` after [`SAVE_SETTLE`],
    /// coalescing repeated changes into one write.
    fn schedule(&mut self, path: PathBuf, saved: f64, cx: &mut Context<Hub>) {
        self.pending = Some((path, saved));
        if self.settling {
            return;
        }
        self.settling = true;
        cx.spawn(async move |hub, cx| {
            cx.background_executor().timer(SAVE_SETTLE).await;
            let _ = hub.update(cx, |hub, cx| {
                hub.zoom.settling = false;
                hub.save_settled_zoom(cx);
            });
        })
        .detach();
    }

    #[cfg(feature = "mcp-servers")]
    pub(in crate::app) fn import_boundary(&mut self) {
        self.after_import = true;
        self.imports += 1;
    }

    #[cfg(feature = "mcp-servers")]
    pub(in crate::app) fn import_finished(&mut self) {
        self.imports = self.imports.saturating_sub(1);
    }

    fn take_pending(&mut self) -> Option<(PathBuf, f64)> {
        let (path, saved) = self.pending.take()?;
        (self.after_import || self.in_flight.or(self.last_saved) != Some(saved as f32))
            .then_some((path, saved))
    }

    fn begin_save(&mut self) -> Option<(PathBuf, f64)> {
        if self.settling || self.in_flight.is_some() {
            return None;
        }
        let (path, saved) = self.take_pending()?;
        self.in_flight = Some(saved as f32);
        Some((path, saved))
    }

    fn finish_save(&mut self, succeeded: bool) {
        let written = self.in_flight.take();
        if succeeded {
            self.last_saved = written;
        }
    }

    /// Records what `settings.toml` had on startup.
    fn note_loaded(&mut self, scale: Option<f32>) {
        self.loaded = true;
        self.last_saved = scale;
    }

    /// Takes up what `settings.toml` says on a live reload: returns `true`
    /// when the file holds a zoom different from what we last saw on disk.
    fn note_reloaded(&mut self, scale: Option<f32>) -> bool {
        // The watcher can see the atomic rename before the UI receives the
        // completion, or see the previous file while its successor waits.
        if self.after_import {
            if self.imports != 0 || self.pending.is_some() || self.in_flight.is_some() {
                return false;
            }
            self.after_import = false;
            self.last_saved = scale;
            return scale.is_some();
        }
        if scale == self.last_saved || (scale.is_some() && scale == self.in_flight) {
            return false;
        }
        self.last_saved = scale;
        if scale.is_some() {
            self.pending = None;
            true
        } else {
            false
        }
    }
}

fn rounded(scale: f32) -> f64 {
    (f64::from(scale) * 100.).round() / 100.
}

impl MoonframeApp {
    /// The zoom saved last time, if any: the first window opens at it, and
    /// later windows keep the live zoom (saved or not).
    pub(super) fn load_zoom(&mut self, cx: &mut Context<Self>) {
        let already_loaded = self.hub.read(cx).zoom.loaded;
        if !already_loaded {
            // A variant run keeps the zoom it was placed at, not the user's.
            let saved = if crate::variants::running() {
                None
            } else {
                self.saved_zoom()
            };
            if let Some(scale) = saved {
                crate::zoom::set_scale(scale);
            }
            self.hub.update(cx, |hub, _| hub.zoom.note_loaded(saved));
        }
        self.workspace.set_zoom(crate::zoom::scale());
    }

    /// Takes up a zoom `settings.toml` now says, ignoring our own writes and
    /// edits to other keys.
    pub(super) fn reload_zoom(&mut self, saved: Option<f32>, cx: &mut Context<Self>) {
        if crate::variants::running() {
            return;
        }
        let saved = saved.filter(|scale| (MIN_ZOOM..=MAX_ZOOM).contains(scale));
        let changed = self.hub.update(cx, |hub, _| hub.zoom.note_reloaded(saved));
        if changed && let Some(scale) = saved {
            self.apply_zoom(scale, cx);
        }
    }

    fn saved_zoom(&self) -> Option<f32> {
        let scale = self
            .folders
            .settings()
            .iter()
            .find_map(|path| settings::number(path, settings::ZOOM))? as f32;
        if (MIN_ZOOM..=MAX_ZOOM).contains(&scale) {
            Some(scale)
        } else {
            tracing::warn!("zoom {scale} is not within 0.8 to 2; left as it is");
            None
        }
    }

    /// Zooms every window to `scale`, and saves it once changes settle.
    pub(super) fn set_zoom(&mut self, from: &str, scale: f32, cx: &mut Context<Self>) {
        if crate::zoom::clamp(scale) == crate::zoom::scale() {
            return;
        }
        let admitted = self.hub.update(cx, |hub, _| hub.zoom.admit(Instant::now()));
        if let Err(warn) = admitted {
            if warn {
                tracing::warn!(
                    "{from}: `app:zoom` asked more than {BURST} times in {} s; later ones are ignored",
                    WINDOW.as_secs()
                );
            }
            return;
        }
        if !self.apply_zoom(scale, cx) {
            return;
        }
        let saved = rounded(crate::zoom::scale());
        if let Some(path) = self.settings.clone() {
            self.hub
                .update(cx, |hub, cx| hub.zoom.schedule(path, saved, cx));
        }
    }

    /// A zoom key in a live variant window (`moonframe variants show`):
    /// this window's zoom, every window's of its folder, its cell's fit, or
    /// the whole screen at 100% and back. Never saved.
    pub(crate) fn variant_zoom(
        &mut self,
        step: crate::variants::Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::variants::Step;
        let mut scale = crate::variants::next_zoom(step, crate::zoom::scale());
        match step {
            Step::AllIn | Step::AllOut => {
                crate::variants::share_zoom(crate::zoom::clamp(scale));
            },
            Step::Full => {
                // Back into its cell at its fit, or out to the whole screen.
                if window.is_maximized() {
                    scale = crate::variants::next_zoom(Step::Fit, scale);
                }
                window.zoom_window();
            },
            _ => {},
        }
        self.apply_zoom(scale, cx);
    }

    /// Zooms every window to `scale`; whether it changed.
    fn apply_zoom(&mut self, scale: f32, cx: &mut Context<Self>) -> bool {
        if !crate::zoom::set_scale(scale) {
            return false;
        }
        let scale = crate::zoom::scale();
        // The theme's text sizes and corners are scaled with it.
        self.apply_theme(cx);
        self.workspace.set_zoom(scale);
        // This one is being updated: read only the others.
        let this = cx.entity_id();
        for app in hub::every(cx) {
            if app.entity_id() != this {
                app.update(cx, |app, cx| {
                    app.workspace.set_zoom(scale);
                    cx.notify();
                });
            }
        }
        cx.refresh_windows();
        cx.notify();
        true
    }
}

/// Zooms every window of this run to `scale`, unsaved: the zoom the live
/// variant windows of one folder share.
pub(crate) fn zoom_every(scale: f32, cx: &mut App) {
    if let Some(app) = hub::every(cx).into_iter().next() {
        app.update(cx, |app, cx| {
            app.apply_zoom(scale, cx);
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            app::zooming::{BURST, WINDOW, Zoom},
            settings,
        },
        std::time::Instant,
    };

    #[test]
    fn zoom_changes_from_mods_are_rate_limited() {
        let start = Instant::now();
        let mut zoom = Zoom::default();
        for _ in 0..BURST {
            assert_eq!(zoom.admit(start), Ok(()));
        }
        // First refusal warns once; further ones in the same burst stay quiet.
        assert_eq!(zoom.admit(start), Err(true));
        assert_eq!(zoom.admit(start), Err(false));
        // Once the window passes, changes are admitted again.
        assert_eq!(zoom.admit(start + WINDOW), Ok(()));
        assert_eq!(zoom.recent.len(), 1, "the old ones were forgotten");
    }

    #[cfg(feature = "mcp-servers")]
    #[test]
    fn later_zoom_overrides_an_import_even_when_returning_to_the_previous_value() {
        let mut zoom = Zoom::default();
        zoom.note_loaded(Some(1.0));
        zoom.import_boundary();
        assert!(!zoom.note_reloaded(Some(1.0)));
        zoom.pending = Some(("settings.toml".into(), 1.0));
        zoom.import_finished();
        assert!(!zoom.note_reloaded(Some(1.5)));
        assert_eq!(zoom.begin_save().unwrap().1, 1.0);
        assert!(!zoom.note_reloaded(Some(1.5)));
        zoom.finish_save(true);
        assert!(zoom.note_reloaded(Some(1.0)));
        assert!(!zoom.note_reloaded(Some(1.0)));
    }

    #[test]
    fn delayed_zoom_saves_cannot_undo_the_latest_choice() {
        let mut zoom = Zoom::default();
        zoom.note_loaded(Some(1.0));
        let choice = |scale| Some(("settings.toml".into(), scale));
        zoom.pending = choice(1.25);
        assert_eq!(zoom.begin_save(), choice(1.25));
        assert_eq!(zoom.last_saved, Some(1.0));

        // A second timer fires while the writer is blocked. The watcher
        // sees both the old file and the rename before completion arrives.
        zoom.pending = choice(1.5);
        assert!(zoom.begin_save().is_none());
        assert!(!zoom.note_reloaded(Some(1.0)));
        assert!(!zoom.note_reloaded(Some(1.25)));
        zoom.finish_save(true);
        assert_eq!(zoom.begin_save(), choice(1.5));

        zoom.pending = choice(1.75);
        assert!(!zoom.note_reloaded(Some(1.25)));
        assert_eq!(zoom.pending, choice(1.75));
        zoom.settling = true;
        zoom.finish_save(true);
        assert!(zoom.begin_save().is_none());
        zoom.settling = false;
        assert_eq!(zoom.begin_save(), choice(1.75));
        zoom.finish_save(false);
        assert_eq!(zoom.last_saved, Some(1.5));
        zoom.pending = choice(1.75);
        assert_eq!(zoom.begin_save(), choice(1.75));

        // Quit before it completes, having gone back to the old disk value.
        zoom.pending = choice(1.5);
        assert_eq!(zoom.take_pending(), choice(1.5));
    }

    #[test]
    fn pending_zoom_writes_coalesce_and_skip_unchanged_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut zoom = Zoom::default();
        zoom.note_loaded(None);

        zoom.pending = Some((path.clone(), 1.25));
        zoom.pending = Some((path.clone(), 1.5));
        let (file, value) = zoom.begin_save().unwrap();
        settings::save_number(&file, settings::ZOOM, value).unwrap();
        zoom.finish_save(true);
        assert_eq!(settings::number(&path, settings::ZOOM), Some(1.5));
        assert_eq!(zoom.last_saved, Some(1.5));

        // Our own write coming back through the watcher does not look external,
        // even if a newer save is already pending.
        zoom.pending = Some((path.clone(), 1.75));
        assert!(!zoom.note_reloaded(Some(1.5)));
        assert_eq!(zoom.pending, Some((path.clone(), 1.75)));

        // An external edit to a different zoom wins and drops the pending save.
        assert!(zoom.note_reloaded(Some(1.1)));
        assert!(zoom.pending.is_none());
        assert_eq!(zoom.last_saved, Some(1.1));

        // Flushing a pending value that matches what is already saved skips disk.
        std::fs::remove_file(&path).unwrap();
        zoom.pending = Some((path.clone(), 1.1));
        assert!(zoom.begin_save().is_none());
        assert!(!path.exists(), "unchanged value was not rewritten");
    }
}
