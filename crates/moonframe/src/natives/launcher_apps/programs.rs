//! Application bundles on macOS and installed Start menu shortcuts on Windows.
use {
    super::App,
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

#[cfg(target_os = "macos")]
const EXTENSION: &str = "app";
#[cfg(windows)]
const EXTENSION: &str = "lnk";

#[cfg(target_os = "macos")]
fn roots() -> Vec<PathBuf> {
    let mut roots = [
        "/Applications",
        "/System/Applications",
        "/System/Library/CoreServices/Applications",
    ]
    .map(PathBuf::from)
    .to_vec();
    if let Some(home) = std::env::home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

#[cfg(windows)]
fn roots() -> Vec<PathBuf> {
    ["APPDATA", "ProgramData"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|path| PathBuf::from(path).join(r"Microsoft\Windows\Start Menu\Programs"))
        .filter(|path| path.is_absolute())
        .collect()
}

pub(super) fn discover() -> Result<Vec<App>, &'static str> {
    let mut apps = Vec::new();
    let mut read = false;
    for root in roots() {
        read |= scan(&root, 4, &mut apps);
    }
    if !read {
        return Err("Cannot read the installed application folders.");
    }
    #[cfg(target_os = "macos")]
    apps.extend(found(Path::new("/System/Library/CoreServices/Finder.app")));
    apps.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    apps.dedup_by(|a, b| a.id == b.id);
    Ok(apps)
}

fn scan(folder: &Path, depth: usize, apps: &mut Vec<App>) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    for entry in entries.flatten() {
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = entry.path();
        if application(&path) {
            apps.extend(found(&path));
        } else if depth > 1 && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            scan(&path, depth - 1, apps);
        }
    }
    true
}

fn application(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(EXTENSION))
}

fn found(path: &Path) -> Option<App> {
    let path = path.canonicalize().ok()?;
    if !application(&path) {
        return None;
    }
    #[cfg(target_os = "macos")]
    if !path.join("Contents/Info.plist").is_file() {
        return None;
    }
    #[cfg(windows)]
    if !path.is_file() {
        return None;
    }
    App::new(path.to_str()?.into(), path.file_stem()?.to_str()?.into())
}

pub(super) fn launch(app: &App) -> bool {
    let path = Path::new(&app.id);
    if !found(path).is_some_and(|current| current.id == app.id && current.name == app.name) {
        return false;
    }
    open(path)
}

#[cfg(target_os = "macos")]
fn open(path: &Path) -> bool {
    use {
        objc2::rc::autoreleasepool,
        objc2_app_kit::NSWorkspace,
        objc2_foundation::{NSString, NSURL},
    };
    autoreleasepool(|_| {
        let url =
            NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&path.to_string_lossy()), true);
        NSWorkspace::sharedWorkspace().openURL(&url)
    })
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "ShellExecuteW opens the discovered Start menu item"
)]
fn open(path: &Path) -> bool {
    use std::{os::windows::ffi::OsStrExt as _, ptr};
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: isize,
            operation: *const u16,
            file: *const u16,
            params: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the terminated path lives across the call. Default verb,
    // no parameters or working directory, SW_SHOWNORMAL.
    unsafe { ShellExecuteW(0, ptr::null(), file.as_ptr(), ptr::null(), ptr::null(), 1) > 32 }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn discovers_nested_installs_and_ignores_documents_and_hidden_folders() {
        let root = tempfile::tempdir().unwrap();
        for folder in ["Utilities", ".hidden"] {
            let folder = root.path().join(folder);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("Notes.txt"), "fixture").unwrap();
            let app = folder.join(format!("Editor.{EXTENSION}"));
            #[cfg(target_os = "macos")]
            {
                fs::create_dir_all(app.join("Contents")).unwrap();
                fs::write(app.join("Contents/Info.plist"), "<plist><dict/></plist>").unwrap();
                fs::create_dir(folder.join("Empty.app")).unwrap();
            }
            #[cfg(windows)]
            fs::write(app, "fixture shortcut").unwrap();
        }
        let mut apps = Vec::new();
        assert!(scan(root.path(), 4, &mut apps));
        let names: Vec<_> = apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["Editor"]);
    }
}
