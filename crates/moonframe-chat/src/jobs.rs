//! The `jobs` native provider: messages the app sends plugins at the times
//! they asked for. The scheduler service (`moonframe-scheduler`) keeps the
//! times and the runs, across launches; this tells the plugins, and the
//! service how it went.
//!
//! A plugin's mod sends:
//! - `{ schedule = "<name>", every = <seconds> | daily = "09:00", days?,
//!   zone? | at = <unix seconds>, data?, missed? = "once" | "skip" }`
//! - `{ cancel = "<name>" }`
//! - `{ done = "<run>" }` or `{ failed = "<run>", attempt, error? }`, for each
//!   `{ job = { name, run, due, attempt, late?, data } }` it hears.
//!
//! Each is answered `{ jobs = "<action>", id?, ok, error? }`. The app itself
//! says who asks (moonframe-core's `workspace/jobs.rs`), as `{ by = { plugin,
//! mod }, msg }`, and which plugins may, as `{ plugins }` from no mod. What
//! says neither is not heard. A plugin is named by its package. A run goes back
//! as `{ plugin, msg }`, for the app to see that the mod is still that plugin's.
//!
//! The mods in `[settings] managers`, the app's own, send `{ show = true }` to
//! hear every plugin's jobs, `{ plugin_jobs = { jobs = {...} } }`, now and as
//! they change, and `{ pause | resume | delete = { plugin, mod, name } }`.

// keep-sorted start
#[cfg(unix)]
mod plan;
#[cfg(unix)]
mod rate;
#[cfg(all(test, unix))]
mod tests;
#[cfg(unix)]
mod worker;
// keep-sorted end

use moonframe_providers::Native;
#[cfg(not(unix))]
use {moonframe_core::Data, moonframe_providers::Handle};

/// Makes the provider, for the app's registry.
pub fn jobs() -> Box<dyn Native> {
    #[cfg(unix)]
    return Box::new(worker::Jobs::default());
    #[cfg(not(unix))]
    Box::new(Missing)
}

/// The service needs a Unix system for now.
#[cfg(not(unix))]
struct Missing;

#[cfg(not(unix))]
impl Native for Missing {
    fn start(&mut self, _host: &Handle) -> Result<(), String> {
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if from.is_empty() {
            return;
        }
        let message = moonframe_providers::to_json(&message);
        let id = &message["msg"]["id"];
        let answer = serde_json::json!({
            "jobs": "refused", "ok": false, "id": id,
            "error": "jobs need macOS or Linux for now",
        });
        crate::send(host, from, &answer);
    }
}
