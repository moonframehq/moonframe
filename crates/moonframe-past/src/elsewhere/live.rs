//! One blocking watch per enabled computer. A new watch checks the last
//! export's metadata after arming, covering restarts and edits during a copy.
use {
    super::{ABOUT, Elsewhere, consent, place, script},
    crate::Heard,
    std::{
        fs,
        process::{ChildStdin, Stdio},
        sync::{Arc, OnceLock, Weak, mpsc::Sender},
        thread,
    },
};

const WATCH: &str = include_str!("watch.py");
const CHANGED: i32 = 42;

type Pipe = OnceLock<ChildStdin>;

/// Dropping the last strong reference closes stdin, waking select/kevent.
pub(super) type Watch = Arc<Pipe>;

pub(crate) struct Notice {
    id: String,
    watch: Weak<Pipe>,
    result: Result<(), String>,
}

impl Elsewhere {
    pub(crate) fn listen(&mut self, id: &str, inbox: Sender<Heard>) -> Result<(), String> {
        let id = id.to_owned();
        let folder = self.folder.clone();
        let computers = self.computers.clone();
        let pipe = Arc::new(OnceLock::new());
        let watch = Arc::downgrade(&pipe);
        let key = id.clone();
        thread::Builder::new()
            .name("past-live".into())
            .spawn(move || {
                let run = || -> Result<(), String> {
                    let copy = place(&folder, &id);
                    let stamp = fs::read_to_string(copy.join("stamp")).unwrap_or_default();
                    let machine = computers.machine(&id).map_err(|fault| fault.told(&id))?;
                    let mut command = machine
                        .watch_command(&script(WATCH, &stamp))
                        .map_err(|fault| fault.told(&id))?;
                    let Some(pipe) = watch.upgrade() else {
                        return Ok(());
                    };
                    if !copy.join(ABOUT).is_file() || !consent(&folder, &computers, &id) {
                        return Err("Sync needs permission for this computer.".into());
                    }
                    let mut child = command
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .map_err(|e| e.to_string())?;
                    if let Some(input) = child.stdin.take() {
                        let _ = pipe.set(input);
                    }
                    drop(pipe);
                    let status = child.wait().map_err(|e| e.to_string())?;
                    if status.code() != Some(CHANGED) {
                        return Err("Live sync disconnected. Retrying in a minute.".into());
                    }
                    Ok(())
                };
                let result = run();
                let _ = inbox.send(Heard::Remote(Notice { id, watch, result }));
            })
            .map_err(|e| e.to_string())?;
        // A new attempt supersedes the previous connection error. If it
        // fails, the exit notice reports the new failure and schedules retry.
        self.failed.remove(&key);
        self.watches.insert(key, pipe);
        Ok(())
    }

    /// Ignore a late exit from a stopped watch, even if sync was re-enabled.
    pub(crate) fn notice(&mut self, notice: Notice) -> Option<(String, Result<(), String>)> {
        let current = self.watches.get(&notice.id)?;
        if !Weak::ptr_eq(&notice.watch, &Arc::downgrade(current)) {
            return None;
        }
        self.watches.remove(&notice.id);
        Some((notice.id, notice.result))
    }

    pub(crate) fn version(&self, id: &str) -> Option<i64> {
        self.versions.get(id).copied()
    }
}
