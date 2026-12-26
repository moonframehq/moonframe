//! What `ui.diagram` hands out: the diagram as SVG or PNG, written to the
//! app's share folder (where `app:share` may take it from) or to the file
//! the user just named in a save panel (`app:pick`), and nowhere else a mod
//! names; or as Mermaid text, for a control the user copies it from.

use {
    gpui_kit::SvgRenderer,
    moonframe_core::Data,
    std::{
        io::Write as _,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// Where an export goes.
pub(super) enum Place {
    /// The share folder, in a file of its own named after the view.
    Shared(String),
    /// The file the user picked, which they agreed to replace.
    Picked(PathBuf),
}

/// Where the view `name` of the mod `owner` writes an export asked for with
/// `to`: that path only if the user just picked it for that mod, once, as a
/// path in a prop proves nothing.
pub(super) fn place(owner: &str, name: &str, to: Option<&str>) -> Result<Place, String> {
    let Some(to) = to.map(PathBuf::from) else {
        return Ok(Place::Shared(name.to_owned()));
    };
    if !to.is_absolute() || !moonframe_providers::take_save(owner, &to) {
        return Err("`to` is a file the user just picked to save to (`app:pick`)".to_owned());
    }
    Ok(Place::Picked(to))
}

/// `svg` as a file in `format` (`svg` or `png`), written to `place`. In the
/// share folder it is `diagram-<name>-<stamp>.<format>`: the stamp is this
/// export's alone (the process, the time and a count across every view), so
/// no other export, in this app or another instance of it, writes over a
/// file a share sheet may still be sending. Off the UI thread: a PNG is
/// drawn, encoded and written here.
pub(super) fn write(
    svg: &str,
    format: &str,
    place: Place,
    renderer: &SvgRenderer,
) -> Result<PathBuf, String> {
    // All of it first: a drawing that fails leaves the file there was.
    let bytes = match format {
        "svg" => svg.as_bytes().to_vec(),
        "png" => png(svg, renderer)?,
        _ => return Err(format!("no export as `{format}`: svg, png or mermaid")),
    };
    let path = match place {
        Place::Shared(name) => shared(&name, format)?,
        Place::Picked(path) => path,
    };
    replace(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// `bytes` as the file at `path`, whole or not at all: written beside it,
/// then renamed over it. A link there is replaced, not followed: the user
/// agreed to that name in that folder, not to where a link leads.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let before = std::fs::symlink_metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file);
    let mut made = tempfile::Builder::new();
    made.prefix(".moonframe-export-");
    // A new file is as open to others as any of the user's. One that takes
    // another's place is private until it has that one's permissions.
    #[cfg(unix)]
    if before.is_none() {
        made.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    }
    let mut file = made.tempfile_in(folder)?;
    file.write_all(bytes)?;
    if let Some(before) = before {
        file.as_file().set_permissions(before.permissions())?;
    }
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// A new file's path in the share folder.
fn shared(name: &str, format: &str) -> Result<PathBuf, String> {
    let dir = crate::paths::shared();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    Ok(dir.join(format!("diagram-{name}-{}.{format}", stamp())))
}

/// What tells one export's file from every other's: this process, the
/// time, and a count of the exports it made.
fn stamp() -> String {
    static EXPORTS: AtomicU64 = AtomicU64::new(0);
    let count = EXPORTS.fetch_add(1, Ordering::Relaxed);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    format!("{}-{millis}-{count}", std::process::id())
}

/// `svg` rasterized at twice its size, as a Retina screen shows it, as a PNG.
fn png(svg: &str, renderer: &SvgRenderer) -> Result<Vec<u8>, String> {
    let picture = renderer
        // GPUI's renderer doubles what it is asked for, to smooth it.
        .render_single_frame(svg.as_bytes(), 1.0)
        .map_err(|e| e.to_string())?;
    let size = picture.size(0);
    let mut pixels = picture.as_bytes(0).ok_or("nothing drawn")?.to_vec();
    // GPUI keeps BGRA for the GPU; a PNG wants RGBA.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let (w, h) = (size.width.0 as u32, size.height.0 as u32);
    let image =
        image::RgbaImage::from_raw(w, h, pixels).ok_or("the picture's size and pixels disagree")?;
    let mut encoded = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut encoded, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(encoded.into_inner())
}

/// What an export came to.
pub(super) enum Made {
    File(PathBuf),
    /// The diagram as text, which no file holds.
    Text(String),
}

/// What the mod hears of an export, with the `seq` it was asked with.
pub(super) fn told(result: Result<Made, String>, format: &str, seq: Data) -> Data {
    let outcome = match result {
        Ok(Made::File(path)) => ("path", Data::String(path.to_string_lossy().into_owned())),
        Ok(Made::Text(text)) => ("text", Data::String(text)),
        Err(error) => ("error", Data::String(error)),
    };
    let body = Data::map([
        outcome,
        ("format", Data::String(format.to_owned())),
        ("seq", seq),
    ]);
    Data::map([("exported", body)])
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::replace, std::os::unix::fs::PermissionsExt as _};

    #[test]
    fn a_file_is_replaced_whole_and_a_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let (kept, link) = (dir.path().join("kept"), dir.path().join("Plan.svg"));
        std::fs::write(&kept, "theirs").unwrap();
        std::os::unix::fs::symlink(&kept, &link).unwrap();
        replace(&link, b"one").unwrap();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "theirs");
        assert!(link.symlink_metadata().unwrap().is_file());
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "one");

        // What stood there keeps who may read it.
        let mode = |mode| std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&link, mode(0o640)).unwrap();
        replace(&link, b"two").unwrap();
        let now = link.metadata().unwrap().permissions().mode();
        assert_eq!(now & 0o777, 0o640);

        // One that fails leaves nothing behind.
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(replace(&folder, b"three").is_err());
        let left = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(left, 3);
    }
}
