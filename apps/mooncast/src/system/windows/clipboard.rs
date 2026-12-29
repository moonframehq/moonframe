//! The clipboard: a number tells when it changes, so it is opened only then.

use {
    super::program_of,
    std::path::Path,
    windows::{
        Win32::{
            Foundation::{CloseHandle, HGLOBAL},
            System::{
                DataExchange::{
                    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber,
                    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
                },
                Memory::{GlobalLock, GlobalSize, GlobalUnlock},
                Ole::CF_UNICODETEXT,
                Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
            },
            UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
        },
        core::{PCWSTR, w},
    },
};

/// Set on what clipboard histories are to leave alone, as passwords are.
const PRIVATE: [PCWSTR; 2] = [
    w!("ExcludeClipboardContentFromMonitorProcessing"),
    w!("Clipboard Viewer Ignore"),
];
/// The same, when the number it holds is zero.
const ALLOWED: PCWSTR = w!("CanIncludeInClipboardHistory");

pub(crate) fn copy(text: &str) {
    let done = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text));
    if let Err(error) = done {
        tracing::warn!("cannot copy: {error}");
    }
}

#[derive(Default)]
pub(crate) struct Board {
    seen: Option<u32>,
}

/// The clipboard, open until dropped.
struct Open;

impl Open {
    fn now() -> Option<Self> {
        // SAFETY: closed when dropped.
        unsafe { OpenClipboard(None) }.ok().map(|()| Self)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened by `now`.
        let _ = unsafe { CloseClipboard() };
    }
}

impl Board {
    pub(crate) fn read(&mut self) -> Option<(String, Option<String>)> {
        // SAFETY: takes nothing.
        let number = unsafe { GetClipboardSequenceNumber() };
        if self.seen.is_none() {
            self.seen = Some(number);
        }
        if self.seen == Some(number) {
            return None;
        }
        // Another app has it open: looked at again at the next call.
        let _open = Open::now()?;
        self.seen = Some(number);
        if private() {
            return None;
        }
        let bytes = held(u32::from(CF_UNICODETEXT.0))?;
        let text: Vec<u16> = bytes
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0)
            .collect();
        Some((String::from_utf16_lossy(&text), in_front()))
    }
}

/// Whether what is on the open clipboard is marked to be left alone.
fn private() -> bool {
    // SAFETY: names that end in a zero; the clipboard is open.
    unsafe {
        PRIVATE
            .iter()
            .any(|name| IsClipboardFormatAvailable(RegisterClipboardFormatW(*name)).is_ok())
            || held(RegisterClipboardFormatW(ALLOWED))
                .is_some_and(|bytes| bytes.iter().take(4).all(|byte| *byte == 0))
    }
}

/// What the open clipboard holds as `format`.
fn held(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open and owns the memory, which is locked while
    // its own size of it is copied.
    unsafe {
        IsClipboardFormatAvailable(format).ok()?;
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let at = GlobalLock(memory).cast::<u8>();
        if at.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(at, GlobalSize(memory)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// The app of the window in front, by its program's name.
fn in_front() -> Option<String> {
    let mut id = 0;
    // SAFETY: a window that is gone makes the calls fail; the handle is ours
    // and closed.
    let program = unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&raw mut id));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let program = program_of(process);
        let _ = CloseHandle(process);
        program?
    };
    Some(Path::new(&program).file_stem()?.to_str()?.to_owned())
}
