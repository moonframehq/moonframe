//! Which file a row stands for. A path can be given to another file and an
//! inode can be reused, so neither alone may carry a selection across listings.
use crate::dir::Entry;
#[cfg(not(windows))]
use std::fs::Metadata;

/// FNV-1a. Stable across launches and releases, which persisted IDs rely on.
fn hash(parts: &[&[u8]]) -> u64 {
    parts
        .iter()
        .flat_map(|part| part.iter().chain(&[0xff]))
        .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

#[cfg(unix)]
fn linked(meta: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    !meta.is_dir() && meta.nlink() > 1
}
#[cfg(not(any(unix, windows)))]
fn linked(_: &Metadata) -> bool {
    false
}

/// Largest integer a Luau number holds exactly.
const EXACT: u64 = (1 << 53) - 1;

/// From the creation time. 0 without one: the name and inode of a deleted file
/// can both come back for another, so nothing then tells the two apart.
#[cfg(not(windows))]
pub(crate) fn born(meta: &Metadata, name: &str) -> u64 {
    let time = meta
        .created()
        .ok()
        .and_then(|time| time.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |age| age.as_nanos() as u64);
    token(time, linked(meta).then_some(name))
}

#[cfg(any(windows, test))]
pub(crate) fn windows_id(volume: u64, index: u64) -> u64 {
    if index == 0 {
        0
    } else {
        hash(&[&volume.to_le_bytes(), &index.to_le_bytes()]) | 1
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RawDirEntry {
    pub(crate) name_utf16: Vec<u16>,
    pub(crate) attributes: u32,
    pub(crate) ea_size: u32,
    pub(crate) file_id: u64,
}

#[cfg(windows)]
const _: () = {
    use windows_sys::Win32::Storage::FileSystem::FILE_ID_BOTH_DIR_INFO;
    assert!(core::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, NextEntryOffset) == 0);
    assert!(core::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes) == 56);
    assert!(core::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength) == 60);
    assert!(core::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, EaSize) == 64);
    assert!(core::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileId) == 96);
    assert!(core::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName) == 104);
};

/// Parse one `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)` buffer.
/// Returns `None` on any malformed entry so callers can fall back safely.
#[cfg(any(windows, test))]
pub(crate) fn parse_file_id_both_dir_info(bytes: &[u8], out: &mut Vec<RawDirEntry>) -> Option<()> {
    const HEADER_SIZE: usize = 104;
    let mut offset = 0usize;
    loop {
        let header = bytes.get(offset..offset.checked_add(HEADER_SIZE)?)?;
        let next = u32::from_le_bytes(header[0..4].try_into().ok()?) as usize;
        let attributes = u32::from_le_bytes(header[56..60].try_into().ok()?);
        let name_len = u32::from_le_bytes(header[60..64].try_into().ok()?) as usize;
        let ea_size = u32::from_le_bytes(header[64..68].try_into().ok()?);
        let file_id = u64::from_le_bytes(header[96..104].try_into().ok()?);

        if name_len == 0 || !name_len.is_multiple_of(2) {
            return None;
        }
        let name_start = offset.checked_add(HEADER_SIZE)?;
        let name_end = name_start.checked_add(name_len)?;
        let bound = if next == 0 {
            bytes.len()
        } else {
            if next < HEADER_SIZE {
                return None;
            }
            offset.checked_add(next)?
        };
        if bound > bytes.len() || name_end > bound {
            return None;
        }
        let name_bytes = bytes.get(name_start..name_end)?;
        let name_utf16: Vec<u16> = name_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        if name_utf16
            .iter()
            .any(|&unit| unit == 0 || unit == u16::from(b'\\') || unit == u16::from(b'/'))
        {
            return None;
        }
        if name_utf16 != [u16::from(b'.')] && name_utf16 != [u16::from(b'.'), u16::from(b'.')] {
            out.push(RawDirEntry {
                name_utf16,
                attributes,
                ea_size,
                file_id,
            });
        }
        if next == 0 {
            return Some(());
        }
        offset = bound;
    }
}

/// Enumerate `path` with file IDs in phase one without opening child entries.
/// Returns `Ok(None)` when the volume does not support `FileIdBothDirectoryInfo`
/// or produces an unexpected buffer so discovery can fall back to `fs::read_dir`.
#[cfg(windows)]
pub(crate) fn windows_read_dir(
    path: &std::path::Path,
    cancelled: impl Fn() -> bool,
) -> std::io::Result<Option<(u64, Vec<RawDirEntry>)>> {
    use {
        std::{
            fs::File,
            os::windows::{fs::OpenOptionsExt as _, io::AsRawHandle as _},
        },
        windows_sys::Win32::{
            Foundation::{
                ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER,
                ERROR_MORE_DATA, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED,
            },
            Storage::FileSystem::{
                FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
                FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdBothDirectoryInfo,
                GetFileInformationByHandleEx,
            },
        },
    };

    let dir = File::options()
        .access_mode(FILE_LIST_DIRECTORY)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let Ok(dir_info) = winapi_util::file::information(&dir) else {
        return Ok(None);
    };
    if dir_info.file_attributes() & u64::from(FILE_ATTRIBUTE_DIRECTORY) == 0 {
        return Ok(None);
    }
    let volume = dir_info.volume_serial_number();
    // 64 KiB, 8-byte aligned as required for `FILE_ID_BOTH_DIR_INFO`.
    let mut words = vec![0u64; 8192];
    let buf_len = (words.len() * size_of::<u64>()) as u32;
    let mut entries = Vec::new();
    loop {
        if cancelled() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        // SAFETY: `dir` is an open directory handle and `words` is an 8-byte aligned
        // writable buffer of `buf_len` bytes valid for the duration of the call.
        #[allow(unsafe_code)]
        let ok = unsafe {
            GetFileInformationByHandleEx(
                dir.as_raw_handle(),
                FileIdBothDirectoryInfo,
                words.as_mut_ptr().cast(),
                buf_len,
            )
        };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            return match err.raw_os_error().map(|code| code as u32) {
                Some(ERROR_NO_MORE_FILES) => Ok(Some((volume, entries))),
                Some(
                    ERROR_INVALID_FUNCTION
                    | ERROR_NOT_SUPPORTED
                    | ERROR_INVALID_PARAMETER
                    | ERROR_INSUFFICIENT_BUFFER
                    | ERROR_MORE_DATA,
                ) => Ok(None),
                _ => Err(err),
            };
        }
        // SAFETY: `words` is fully initialized (`vec![0u64; 8192]`) and has `buf_len` bytes.
        #[allow(unsafe_code)]
        let bytes =
            unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), buf_len as usize) };
        if parse_file_id_both_dir_info(bytes, &mut entries).is_none() {
            return Ok(None);
        }
    }
}

#[cfg(windows)]
pub(crate) struct WindowsMeta {
    pub(crate) dir: bool,
    pub(crate) symlink: bool,
    pub(crate) size: u64,
    pub(crate) modified: Option<std::time::SystemTime>,
    pub(crate) id: u64,
    pub(crate) born: u64,
}

#[cfg(any(windows, test))]
fn filetime_to_system_time(ticks: u64) -> Option<std::time::SystemTime> {
    use std::time::{Duration, SystemTime};
    const WINDOWS_UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    const TICKS_PER_SEC: u64 = 10_000_000;
    let duration = |delta: u64| {
        Duration::new(
            delta / TICKS_PER_SEC,
            ((delta % TICKS_PER_SEC) * 100) as u32,
        )
    };
    if ticks >= WINDOWS_UNIX_EPOCH_TICKS {
        SystemTime::UNIX_EPOCH.checked_add(duration(ticks - WINDOWS_UNIX_EPOCH_TICKS))
    } else {
        SystemTime::UNIX_EPOCH.checked_sub(duration(WINDOWS_UNIX_EPOCH_TICKS - ticks))
    }
}

/// Query the link itself, even for directory junctions, and read identity,
/// attributes, size and timestamps from one `GetFileInformationByHandle` call,
/// only querying `File::metadata` for reparse points to distinguish symlinks
/// from other reparse tags.
#[cfg(windows)]
pub(crate) fn windows_metadata(path: &std::path::Path, name: &str) -> Option<WindowsMeta> {
    use std::{fs::File, os::windows::fs::OpenOptionsExt as _};

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ATTRIBUTE_DIRECTORY: u64 = 0x0000_0010;
    const FILE_ATTRIBUTE_REPARSE_POINT: u64 = 0x0000_0400;
    let file = File::options()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let info = winapi_util::file::information(&file).ok()?;
    let attrs = info.file_attributes();
    let dir = attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
    let symlink = attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0
        && file
            .metadata()
            .ok()
            .is_some_and(|meta| meta.file_type().is_symlink());
    let id = windows_id(info.volume_serial_number(), info.file_index());
    let linked = !dir && info.number_of_links() > 1;
    let born = token(info.creation_time().unwrap_or(0), linked.then_some(name));
    Some(WindowsMeta {
        dir,
        symlink,
        size: info.file_size(),
        modified: info.last_write_time().and_then(filetime_to_system_time),
        id,
        born,
    })
}

/// Where several names share the file, `name` takes part, so that each row is
/// an object of its own. A rename then loses the identity.
fn token(time: u64, name: Option<&str>) -> u64 {
    if time == 0 {
        return 0;
    }
    let bytes = time.to_le_bytes();
    let token = match name {
        Some(name) => hash(&[&bytes, name.as_bytes()]),
        None => hash(&[&bytes]),
    };
    (token & EXACT) | 1
}

/// A selected row, remembered without keeping its listing alive.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Anchor {
    id: u64,
    born: u64,
}

impl Anchor {
    /// From a row's `id` and `born`. Without `born` it matches no row.
    pub fn new(id: &str, born: Option<u64>) -> Option<Self> {
        let id = u64::from_str_radix(id, 16).ok().filter(|id| *id != 0)?;
        Some(Self {
            id,
            born: born.unwrap_or(0),
        })
    }

    fn matches(&self, entry: &Entry) -> bool {
        self.born != 0 && entry.id == self.id && entry.born == self.born
    }
}

/// `(id, born)` of [`Entry::item`].
#[cfg(all(feature = "desktop", unix))]
pub(crate) fn parse(item: &str) -> Option<(u64, u64)> {
    let (id, born) = item.split_once('-')?;
    Some((
        u64::from_str_radix(id, 16).ok()?,
        u64::from_str_radix(born, 16).ok()?,
    ))
}

pub(crate) fn only(mut found: impl Iterator<Item = usize>) -> Option<usize> {
    let index = found.next()?;
    found.next().is_none().then_some(index)
}

/// The one row that is this object. Two candidates are no answer.
pub(crate) fn locate<'a>(rows: impl Iterator<Item = &'a Entry>, anchor: &Anchor) -> Option<usize> {
    only(
        rows.enumerate()
            .filter(|(_, entry)| anchor.matches(entry))
            .map(|(index, _)| index),
    )
}

impl Entry {
    /// Opaque and the same until the file is replaced. `None` while unknown.
    #[cfg(all(feature = "desktop", unix))]
    pub(crate) fn item(&self) -> Option<String> {
        (self.id != 0 && self.born != 0).then(|| format!("{:016x}-{:016x}", self.id, self.born))
    }
}

#[cfg(test)]
mod tests {
    use {
        super::{
            RawDirEntry, filetime_to_system_time, parse_file_id_both_dir_info, token, windows_id,
        },
        std::time::{Duration, SystemTime},
    };

    fn dir_record(name: &str, attrs: u32, ea_size: u32, file_id: u64, next: u32) -> Vec<u8> {
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let name_len = (utf16.len() * 2) as u32;
        let size = if next == 0 {
            104 + name_len as usize
        } else {
            next as usize
        };
        let mut buf = vec![0u8; size];
        buf[0..4].copy_from_slice(&next.to_le_bytes());
        buf[56..60].copy_from_slice(&attrs.to_le_bytes());
        buf[60..64].copy_from_slice(&name_len.to_le_bytes());
        buf[64..68].copy_from_slice(&ea_size.to_le_bytes());
        buf[96..104].copy_from_slice(&file_id.to_le_bytes());
        for (i, unit) in utf16.into_iter().enumerate() {
            buf[104 + i * 2..104 + i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        buf
    }

    #[test]
    fn no_creation_time_is_no_identity() {
        assert_eq!(token(0, None), 0);
        assert_eq!(token(0, Some("linked")), 0);
        assert_ne!(token(1, None), 0);
        assert_ne!(token(1, None), token(2, None));
        assert_ne!(token(1, Some("a")), token(1, Some("b")));
    }

    #[test]
    fn filetime_converts_around_unix_epoch() {
        const EPOCH: u64 = 116_444_736_000_000_000;
        assert_eq!(filetime_to_system_time(EPOCH), Some(SystemTime::UNIX_EPOCH));
        assert_eq!(
            filetime_to_system_time(EPOCH + 10_000_005),
            Some(SystemTime::UNIX_EPOCH + Duration::new(1, 500))
        );
        assert_eq!(
            filetime_to_system_time(EPOCH - 10_000_005),
            SystemTime::UNIX_EPOCH.checked_sub(Duration::new(1, 500))
        );
    }

    #[test]
    fn windows_dir_info_parser_reads_entries_and_rejects_malformed_buffers() {
        let mut buf = Vec::new();
        buf.extend(dir_record(".", 0x10, 0, 1, 112));
        buf.extend(dir_record("..", 0x10, 0, 2, 112));
        buf.extend(dir_record("alpha.txt", 0x20, 0, 42, 128));
        buf.extend(dir_record("link", 0x400, 0xA000_000C, 99, 0));

        let mut parsed = Vec::new();
        assert_eq!(parse_file_id_both_dir_info(&buf, &mut parsed), Some(()));
        assert_eq!(parsed, [
            RawDirEntry {
                name_utf16: "alpha.txt".encode_utf16().collect(),
                attributes: 0x20,
                ea_size: 0,
                file_id: 42,
            },
            RawDirEntry {
                name_utf16: "link".encode_utf16().collect(),
                attributes: 0x400,
                ea_size: 0xA000_000C,
                file_id: 99,
            },
        ]);
        assert_eq!(windows_id(7, 0), 0);
        assert_ne!(windows_id(7, 42), 0);
        assert_ne!(windows_id(7, 42), windows_id(7, 99));

        // Truncated header, odd UTF-16 byte length, zero-length name,
        // backwards/small next offset, and path separators all fail closed.
        assert_eq!(
            parse_file_id_both_dir_info(&[0u8; 32], &mut Vec::new()),
            None
        );
        let mut odd_len = dir_record("a", 0, 0, 1, 0);
        odd_len[60..64].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(parse_file_id_both_dir_info(&odd_len, &mut Vec::new()), None);
        let zero_name = dir_record("", 0, 0, 1, 0);
        assert_eq!(
            parse_file_id_both_dir_info(&zero_name, &mut Vec::new()),
            None
        );
        let mut tiny_next = dir_record("a", 0, 0, 1, 0);
        tiny_next[0..4].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(
            parse_file_id_both_dir_info(&tiny_next, &mut Vec::new()),
            None
        );
        let sep_name = dir_record("..\\evil", 0, 0, 1, 0);
        assert_eq!(
            parse_file_id_both_dir_info(&sep_name, &mut Vec::new()),
            None
        );
        let nul_name = dir_record("a\0b", 0, 0, 1, 0);
        assert_eq!(
            parse_file_id_both_dir_info(&nul_name, &mut Vec::new()),
            None
        );
    }
}
