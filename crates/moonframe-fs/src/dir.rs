//! Directory reading, metadata formatting, and sorting for `moonframe-fs`.

use {
    chrono::{DateTime, Local},
    moonframe_core::Data,
    std::{
        cmp::Ordering,
        path::{Path, PathBuf},
        time::SystemTime,
    },
};

/// Sort field requested by the UI.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SortBy {
    #[default]
    Name,
    Modified,
    Size,
    Kind,
}

impl SortBy {
    pub(crate) fn parse(raw: Option<&str>) -> Self {
        match raw {
            Some("modified") => Self::Modified,
            Some("size") => Self::Size,
            Some("kind") => Self::Kind,
            _ => Self::Name,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Modified => "modified",
            Self::Size => "size",
            Self::Kind => "kind",
        }
    }
}

#[path = "discover.rs"]
pub(crate) mod discover;
#[cfg(test)]
use discover::discover as discover_dir;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    /// Stable file identity across rename and metadata changes, and the same
    /// for provisional and complete rows. 0 = unknown.
    pub(crate) id: u64,
    /// Tells a file from a later one that got the same inode. 0 = not known:
    /// the row is provisional, or its volume records no creation times.
    pub(crate) born: u64,
    /// Identity and version of a regular WAV file, checked again by an offer.
    #[cfg(all(feature = "desktop", unix))]
    pub(crate) stamp: Option<Box<crate::offer::Stamp>>,
    /// Name and file type are known; size, date and hidden flags are not yet.
    pub(crate) provisional: bool,
    pub(crate) name: String,
    pub(crate) folded: String,
    pub(crate) path: String,
    pub(crate) dir: bool,
    pub(crate) package: bool,
    pub(crate) symlink: bool,
    pub(crate) hidden: bool,
    pub(crate) extension: Option<String>,
    pub(crate) kind: String,
    pub(crate) size: Option<u64>,
    pub(crate) modified: Option<SystemTime>,
}

impl Entry {
    // Format human-readable labels for visible rows only.
    pub(super) fn row(&self) -> Data {
        let mut row = Data::map([
            ("id", format!("{:016x}", self.id).into()),
            ("provisional", self.provisional.into()),
            ("name", self.name.clone().into()),
            ("path", self.path.clone().into()),
            ("dir", self.dir.into()),
            ("symlink", self.symlink.into()),
            ("hidden", self.hidden.into()),
            (
                "extension",
                self.extension.clone().map_or(Data::Nil, Data::String),
            ),
            ("kind", self.kind.clone().into()),
            (
                "size_label",
                self.size
                    .map(format_size)
                    .unwrap_or_else(|| "--".into())
                    .into(),
            ),
            (
                "modified",
                self.modified.map(epoch_seconds).unwrap_or(0).into(),
            ),
            (
                "modified_label",
                self.modified
                    .map(format_time)
                    .unwrap_or_else(|| "—".into())
                    .into(),
            ),
        ]);
        if self.born != 0
            && let Data::Map(fields) = &mut row
        {
            // A number, not a string: every visible row pays for this.
            fields.insert("born".into(), (self.born as i64).into());
        }
        if self.package
            && let Data::Map(fields) = &mut row
        {
            fields.insert("package".into(), true.into());
        }
        row
    }
}

#[cfg(target_os = "macos")]
pub(super) fn has_hidden_flag(meta: Option<&std::fs::Metadata>) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    const UF_HIDDEN: u32 = 0x8000;
    meta.is_some_and(|m| m.st_flags() & UF_HIDDEN != 0)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn has_hidden_flag(_meta: Option<&std::fs::Metadata>) -> bool {
    false
}

/// Scan once, retaining hidden entries for instant changes of display options.
#[cfg(test)]
pub(super) fn scan(path: &Path, cancelled: impl Fn() -> bool) -> std::io::Result<Vec<Entry>> {
    discover_dir(path, cancelled, |_, _| {}).map(|(entries, _)| entries)
}

pub(super) fn compare(a: &Entry, b: &Entry, sort: SortBy) -> Ordering {
    match sort {
        SortBy::Name => b.dir.cmp(&a.dir),
        SortBy::Modified => a.modified.cmp(&b.modified),
        SortBy::Size => a.size.cmp(&b.size),
        SortBy::Kind => a.kind.cmp(&b.kind),
    }
    .then_with(|| natural(a.folded.as_bytes(), b.folded.as_bytes()))
    .then_with(|| a.name.cmp(&b.name))
}

// Compare digit runs by magnitude without integer overflow or per-comparison allocations.
fn natural(mut a: &[u8], mut b: &[u8]) -> Ordering {
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (left, right) = (digits(a), digits(b));
            let significant = |s: &[u8]| s.iter().take_while(|&&c| c == b'0').count();
            let l = &a[significant(&a[..left])..left];
            let r = &b[significant(&b[..right])..right];
            let order = l
                .len()
                .cmp(&r.len())
                .then_with(|| l.cmp(r))
                .then_with(|| left.cmp(&right));
            if !order.is_eq() {
                return order;
            }
            a = &a[left..];
            b = &b[right..];
        } else if x == y {
            a = &a[1..];
            b = &b[1..];
        } else {
            return x.cmp(y);
        }
    }
    a.len().cmp(&b.len())
}

pub(crate) fn expand_path(raw: &str, home: &Path) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home.join(rest);
    }
    PathBuf::from(trimmed)
}

pub(crate) fn epoch_seconds(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn format_time(time: SystemTime) -> String {
    let dt: DateTime<Local> = DateTime::from(time);
    let now = Local::now();
    let today = now.date_naive();
    let date = dt.date_naive();
    if date == today {
        dt.format("Today at %H:%M").to_string()
    } else if Some(date) == today.pred_opt() {
        dt.format("Yesterday at %H:%M").to_string()
    } else {
        dt.format("%-d %b %Y at %H:%M").to_string()
    }
}

pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub(crate) fn kind_label(dir: bool, symlink: bool, ext: Option<&str>) -> String {
    if symlink && dir {
        return "Alias Folder".to_owned();
    }
    if symlink {
        return "Alias".to_owned();
    }
    if dir {
        return "Folder".to_owned();
    }
    match ext {
        Some("md" | "markdown") => "Markdown Document".to_owned(),
        Some("txt") => "Plain Text".to_owned(),
        Some("rs") => "Rust Source".to_owned(),
        Some("luau" | "lua") => "Luau Script".to_owned(),
        Some("py") => "Python Script".to_owned(),
        Some("js" | "mjs" | "cjs") => "JavaScript".to_owned(),
        Some("ts" | "tsx") => "TypeScript".to_owned(),
        Some("json") => "JSON Document".to_owned(),
        Some("toml") => "TOML Document".to_owned(),
        Some("yaml" | "yml") => "YAML Document".to_owned(),
        Some("html" | "htm") => "HTML Document".to_owned(),
        Some("css") => "CSS Stylesheet".to_owned(),
        Some("sh" | "zsh" | "bash") => "Shell Script".to_owned(),
        Some("swift") => "Swift Source".to_owned(),
        Some("png") => "PNG Image".to_owned(),
        Some("jpg" | "jpeg") => "JPEG Image".to_owned(),
        Some("gif") => "GIF Image".to_owned(),
        Some("webp") => "WebP Image".to_owned(),
        Some("svg") => "SVG Image".to_owned(),
        Some("pdf") => "PDF Document".to_owned(),
        Some("mov" | "mp4" | "mkv" | "webm") => "Movie".to_owned(),
        Some("mp3" | "wav" | "m4a" | "flac" | "aac") => "Audio".to_owned(),
        Some("zip" | "tar" | "gz" | "xz" | "7z" | "dmg") => "Archive".to_owned(),
        Some("csv") => "CSV Document".to_owned(),
        Some("app") => "Application".to_owned(),
        Some(other) if !other.is_empty() => format!("{} File", other.to_ascii_uppercase()),
        _ => "Document".to_owned(),
    }
}
