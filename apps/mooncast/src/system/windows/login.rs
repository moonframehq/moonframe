//! The user's `Run` key, which Windows lists in Settings > Apps > Startup.

use {
    std::{
        io,
        path::{Path, PathBuf},
    },
    windows::{
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
        },
        core::{HSTRING, PCWSTR, w},
    },
};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("Mooncast");
/// The longest path Windows has, and the quotes around it.
const LONGEST: usize = 32_800;

pub(crate) fn read() -> Option<String> {
    let mut text = vec![0u16; LONGEST];
    let mut size = (text.len() * 2) as u32;
    // SAFETY: a buffer of ours and its size in bytes.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    }
    .ok()
    .ok()?;
    let text = text.split(|unit| *unit == 0).next()?;
    String::from_utf16(text).ok()
}

pub(crate) fn write(entry: &str) -> io::Result<()> {
    let text = HSTRING::from(entry);
    // SAFETY: the text and its zero, two bytes a unit.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ.0,
            Some(text.as_ptr().cast()),
            ((text.len() + 1) * 2) as u32,
        )
    }
    .ok()
    .map_err(io::Error::other)
}

pub(crate) fn remove() -> io::Result<()> {
    // SAFETY: names that end in a zero.
    let done = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
    if done == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    done.ok().map_err(io::Error::other)
}

pub(crate) fn entry(program: &Path, keys: Option<&str>) -> Option<String> {
    if keys.is_some() {
        // The key holds a command, which cannot set a variable by itself.
        tracing::warn!("opened at login, Mooncast has its usual shortcut: set MOONCAST_KEYS");
    }
    Some(format!("\"{}\"", program.to_str()?))
}

/// The executable the command `text` starts.
pub(crate) fn named(text: &str) -> Option<PathBuf> {
    let (program, _) = text.strip_prefix('"')?.split_once('"')?;
    Some(PathBuf::from(program))
}
