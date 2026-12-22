//! One bounded request in, one complete, flushed scene out.
// keep-sorted start
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
mod persistence;
mod scene;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
mod storage;
#[cfg(test)]
mod tests;
// keep-sorted end

use {
    self::scene::Scene,
    moonframe_core::{SHELL, Workspace},
    serde_json::Value,
    std::{
        io::{self, BufRead, Read, Write},
        path::Path,
    },
};

const INPUT: usize = 4096;
const OUTPUT: usize = 65536;
const ERROR: &str = "Action unavailable";

fn single_line(value: &str) -> bool {
    !value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

fn valid_value(value: &str) -> bool {
    value.len() <= 256 && single_line(value)
}

// serde_json::Value keeps only the last occurrence of a key. In a flat
// object each distinct field must account for exactly one unquoted colon,
// even when two spellings of the same key use different JSON escapes.
fn field_count(line: &[u8]) -> usize {
    let mut bytes = line.iter();
    let mut quoted = false;
    let mut count = 0;
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                bytes.next();
            },
            b'"' => quoted = !quoted,
            b':' if !quoted => count += 1,
            _ => {},
        }
    }
    count
}

struct Host {
    app: Option<Workspace>,
    scene: Scene,
    revision: u64,
    #[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
    persistence: Option<persistence::Persistence>,
}

impl Host {
    fn open(root: &Path) -> io::Result<Self> {
        let app = Workspace::open(root, true);
        let scene = Scene::project(&app, 0).ok_or(io::ErrorKind::InvalidData)?;
        Ok(Self {
            app: Some(app),
            scene,
            revision: 0,
            #[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
            persistence: None,
        })
    }

    fn request(&mut self, line: &[u8]) -> Option<()> {
        let request: Value = serde_json::from_slice(line).ok()?;
        let fields = request.as_object()?.len();
        if fields != field_count(line) || request["revision"].as_u64()? != self.revision {
            return None;
        }
        let target = request["target"].as_str()?;
        let event = request["event"].as_str()?;
        let (action, repeat) = match (event, fields) {
            ("click", 3) => (self.scene.action(target, None)?, 1),
            #[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
            ("click", 4) => {
                let action = self.scene.action(target, None)?;
                let repeat = request["repeat"].as_u64()?;
                if !(2..=32).contains(&repeat) || !self.persistence.as_ref()?.repeatable(&action) {
                    return None;
                }
                (action, repeat)
            },
            ("submit", 3) => (self.scene.submit(target)?, 1),
            ("change", 4) => {
                let value = request["value"].as_str().filter(|v| valid_value(v))?;
                (self.scene.action(target, Some(value))?, 1)
            },
            _ => return None,
        };
        let next = self.revision.checked_add(1)?;
        // An update can mutate arbitrary Luau state. If its view cannot be
        // published, retire this VM so old targets can never reach new state.
        let mut app = self.app.take()?;
        app.dispatch(SHELL, &action);
        // Keep every Luau update (including Undo history) private until
        // the final projection and checkpoint. Tally disables at its limits.
        for _ in 1..repeat {
            let scene = Scene::project(&app, next)?;
            if scene.disabled(target) {
                break;
            }
            let current = scene.action(target, None)?;
            if current != action {
                return None;
            }
            app.dispatch(SHELL, &current);
        }
        self.scene = self.project(&app, next, event)?;
        self.app = Some(app);
        self.revision = next;
        Some(())
    }

    fn project(&mut self, app: &Workspace, next: u64, _event: &str) -> Option<Scene> {
        #[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
        if _event != "change"
            && let Some(persistence) = &mut self.persistence
        {
            return persistence.commit(app, next);
        }
        Scene::project(app, next)
    }
}

pub(super) fn serve(root: &Path, input: impl BufRead, output: impl Write) -> io::Result<()> {
    run(Host::open(root)?, input, output)
}

#[cfg(target_os = "linux")]
pub(super) fn persistent(root: &Path, id: &str) -> io::Result<()> {
    let host = Host::persistent(root, Path::new("/home/meridian"), id)?;
    run(host, io::stdin().lock(), io::stdout().lock())
}

fn run(mut host: Host, mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    host.scene.reply(&mut output, true)?;
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = input
            .by_ref()
            .take(INPUT as u64)
            .read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(());
        }
        let accepted = if line.ends_with(b"\n") {
            host.request(&line).is_some()
        } else {
            // Discard the whole tail, including any apparent request in it.
            // A partial line at EOF also gets one rejection.
            input.skip_until(b'\n')?;
            false
        };
        host.scene.reply(&mut output, accepted)?;
    }
}
