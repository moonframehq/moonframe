//! One bounded request in, one complete, flushed scene out.
// keep-sorted start
mod scene;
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
}

impl Host {
    fn open(root: &Path) -> io::Result<Self> {
        let app = Workspace::open(root, true);
        let scene = Scene::project(&app, 0).ok_or(io::ErrorKind::InvalidData)?;
        Ok(Self {
            app: Some(app),
            scene,
            revision: 0,
        })
    }

    fn request(&mut self, line: &[u8]) -> Option<()> {
        let request: Value = serde_json::from_slice(line).ok()?;
        let fields = request.as_object()?.len();
        if fields != field_count(line) || request["revision"].as_u64()? != self.revision {
            return None;
        }
        let target = request["target"].as_str()?;
        let value = match (request["event"].as_str()?, fields) {
            ("click", 3) => None,
            ("change", 4) => Some(request["value"].as_str().filter(|v| valid_value(v))?),
            _ => return None,
        };
        let action = self.scene.action(target, value)?;
        let next = self.revision.checked_add(1)?;
        // An update can mutate arbitrary Luau state. If its view cannot be
        // published, retire this VM so old targets can never reach new state.
        let mut app = self.app.take()?;
        app.dispatch(SHELL, &action);
        self.scene = Scene::project(&app, next)?;
        self.app = Some(app);
        self.revision = next;
        Some(())
    }
}

pub(super) fn serve(
    root: &Path,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let mut host = Host::open(root)?;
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
