// keep-sorted start
#[path = "../ui/storage/disk.rs"]
mod disk;
mod store;
#[cfg(test)]
mod tests;
mod view;
// keep-sorted end

use {
    self::{
        store::Store,
        view::{App, View},
    },
    serde_json::Value,
    std::{
        io::{self, BufRead, Read, Write},
        path::Path,
    },
};

const INPUT: u64 = 1024;
const OUTPUT: usize = 32768;
const INVALID: &str = "Invalid request";
const UNAVAILABLE: &str = "Tasks storage unavailable";
const DISABLED: &str = "Action unavailable";
type Rows = Vec<(String, bool)>;

fn valid_text(text: &str) -> bool {
    text.len() <= 120
        && !text.trim().is_empty()
        && !text
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
}

fn valid_rows(rows: &[(String, bool)]) -> bool {
    rows.len() <= 24 && rows.iter().all(|(label, _)| valid_text(label))
}

// Value collapses duplicate keys. Our wire format is flat, so every colon
// outside a JSON string must correspond to exactly one distinct field.
fn fields(line: &[u8]) -> usize {
    let mut quoted = false;
    let mut bytes = line.iter();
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
    app: App,
    view: View,
    store: Option<Store>,
    revision: u64,
}

impl Host {
    fn open(root: &Path, home: &Path) -> io::Result<Self> {
        let store = Store::open(home).ok();
        let rows = store.as_ref().map_or_else(Vec::new, Store::rows);
        let mut app = App::open(root);
        let view = app.restore(&rows).ok_or(io::ErrorKind::InvalidData)?;
        Ok(Self {
            app,
            view,
            store,
            revision: 0,
        })
    }

    fn request(&mut self, line: &[u8]) -> Result<(), &'static str> {
        let parsed: Value = serde_json::from_slice(line).map_err(|_| INVALID)?;
        let object = parsed.as_object().ok_or(INVALID)?;
        let key = parsed["action"].as_str().ok_or(INVALID)?;
        if object.len() != fields(line) || parsed["revision"].as_u64() != Some(self.revision) {
            return Err(INVALID);
        }
        let text = match (key, object.len()) {
            ("add", 3) => Some(
                parsed["text"]
                    .as_str()
                    .filter(|s| valid_text(s))
                    .ok_or(INVALID)?,
            ),
            ("clear", 2) => None,
            (_, 2) if key.starts_with("toggle:") => None,
            _ => return Err(INVALID),
        };
        let next = self.revision.checked_add(1).ok_or(INVALID)?;
        let store = self.store.as_mut().ok_or(UNAVAILABLE)?;
        let result = self
            .app
            .apply(key, text)
            .filter(|view| view.rows != self.view.rows)
            .ok_or(DISABLED)
            .and_then(|view| {
                store.save(&view.rows).map_err(|_| "Could not save tasks")?;
                Ok(view)
            });
        match result {
            Ok(view) => {
                self.view = view;
                self.revision = next;
                Ok(())
            },
            Err(error) => {
                if self.app.restore(&self.view.rows).is_none() {
                    self.store = None;
                }
                Err(error)
            },
        }
    }

    fn reply(&self, output: &mut impl Write, error: &str) -> io::Result<()> {
        let error = if self.store.is_none() {
            UNAVAILABLE
        } else {
            error
        };
        let mut bytes = serde_json::to_vec(&self.view.reply(self.revision, error))?;
        bytes.push(b'\n');
        if bytes.len() > OUTPUT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        output.write_all(&bytes)?;
        output.flush()
    }
}

pub(super) fn serve(
    root: &Path,
    home: &Path,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let mut host = Host::open(root, home)?;
    host.reply(&mut output, "")?;
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.by_ref().take(INPUT).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let error = if line.last() == Some(&b'\n') {
            host.request(&line).err().unwrap_or("")
        } else {
            // Drain one overlong frame without buffering its tail or treating
            // a valid-looking suffix as a second action. Reject partial EOF.
            input.skip_until(b'\n')?;
            INVALID
        };
        host.reply(&mut output, error)?;
    }
}
