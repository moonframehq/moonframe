//! The apps on a Mac: the bundles in the application folders, each with the
//! name Finder shows, in the user's language, and the names it also goes by.

#![allow(unsafe_code, reason = "Foundation; see the SAFETY note")]

use {
    crate::apps::Found,
    objc2::{rc::autoreleasepool, runtime::AnyObject},
    objc2_foundation::{NSDictionary, NSFileManager, NSString},
    std::{
        collections::HashMap,
        fs,
        path::{Path, PathBuf},
        time::UNIX_EPOCH,
    },
};

/// How far down an application folder apps are looked for.
const DEEP: usize = 3;
/// Apps outside the folders people install in.
const FINDER: &str = "/System/Library/CoreServices/Finder.app";

pub(crate) fn folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = [
        "/Applications",
        "/System/Applications",
        "/System/Library/CoreServices/Applications",
    ]
    .map(PathBuf::from)
    .to_vec();
    if let Some(home) = std::env::home_dir() {
        folders.push(home.join("Applications"));
    }
    folders
}

pub(crate) fn apps(known: &HashMap<String, Found>) -> Option<Vec<Found>> {
    let mut paths = scan(&folders())?;
    paths.push(PathBuf::from(FINDER));
    Some(
        paths
            .into_iter()
            .filter_map(|path| autoreleasepool(|_| found(&path, known)))
            .collect(),
    )
}

/// The bundles in `folders`: `None` when none can be read.
fn scan(folders: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut all = Vec::new();
    let read = folders
        .iter()
        .filter(|folder| add(folder, DEEP, &mut all))
        .count();
    (read > 0).then_some(all)
}

fn add(folder: &Path, deep: usize, all: &mut Vec<PathBuf>) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        if path.extension().is_some_and(|kind| kind == "app") {
            all.push(path);
        } else if deep > 1 && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            add(&path, deep - 1, all);
        }
    }
    true
}

fn found(path: &Path, known: &HashMap<String, Found>) -> Option<Found> {
    let stem = path.file_stem()?.to_str()?;
    // Safari is a link to where the system keeps it, and a link's icon has a
    // badge.
    let path = fs::canonicalize(path).ok()?;
    let id = path.to_str()?;
    let changed = fs::metadata(&path)
        .and_then(|found| found.modified())
        .ok()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    if let Some(known) = known.get(id).filter(|known| known.changed == changed) {
        return Some(known.clone());
    }
    let shown = NSFileManager::defaultManager()
        .displayNameAtPath(&NSString::from_str(id))
        .to_string();
    // Finder can be set to show the ending too.
    let name = shown.strip_suffix(".app").unwrap_or(&shown).to_owned();
    let mut words = vec![stem.to_owned()];
    words.extend(named(&path));
    words.retain(|word| *word != name && !word.trim().is_empty());
    words.dedup();
    Some(Found {
        id: id.to_owned(),
        name,
        words,
        program: String::new(),
        picture: String::new(),
        changed,
    })
}

/// What the bundle at `path` calls itself: its names, and the end of its
/// identifier, `VSCode` for Visual Studio Code.
fn named(path: &Path) -> Vec<String> {
    let file = path.join("Contents/Info.plist");
    let Some(info) = file.to_str().and_then(|file| {
        // SAFETY: a property list's keys are strings, and its values are only
        // taken as objects, whose class is asked before use.
        #[allow(deprecated, reason = "the one that takes a path; it reads the same")]
        unsafe {
            NSDictionary::<NSString, AnyObject>::dictionaryWithContentsOfFile(&NSString::from_str(
                file,
            ))
        }
    }) else {
        return Vec::new();
    };
    let text = |key: &str| {
        let value = info.objectForKey(&NSString::from_str(key))?;
        Some(value.downcast::<NSString>().ok()?.to_string())
    };
    let identifier = text("CFBundleIdentifier")
        .and_then(|id| Some(id.rsplit_once('.')?.1.to_owned()))
        .filter(|end| {
            !matches!(
                end.to_lowercase().as_str(),
                "app" | "mac" | "macos" | "desktop"
            )
        });
    ["CFBundleDisplayName", "CFBundleName"]
        .into_iter()
        .filter_map(text)
        .chain(identifier)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_found_in_folders_and_below() {
        let root = tempfile::tempdir().unwrap();
        let made = [
            "One.app/Contents/Inner.app",
            "Utilities/Two.app",
            "a/b/c/Deep.app",
            "Plain",
            ".Hidden.app",
        ];
        for made in made {
            fs::create_dir_all(root.path().join(made)).unwrap();
        }
        let mut names: Vec<String> = scan(&[root.path().to_owned()])
            .unwrap()
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["One.app", "Two.app"]);
        assert_eq!(scan(&[root.path().join("gone")]), None);
    }

    #[test]
    fn an_app_goes_by_its_other_names_too() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("Visual Studio Code.app");
        fs::create_dir_all(app.join("Contents")).unwrap();
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleName</key><string>Code</string>
<key>CFBundleIdentifier</key><string>com.microsoft.VSCode</string></dict></plist>"#;
        fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        let one = found(&app, &HashMap::new()).unwrap();
        assert_eq!(one.name, "Visual Studio Code");
        assert_eq!(one.words, ["Code", "VSCode"]);

        // Not read again until it changes.
        let mut kept = one.clone();
        "Kept".clone_into(&mut kept.name);
        let known = HashMap::from([(one.id.clone(), kept)]);
        assert_eq!(found(&app, &known).unwrap().name, "Kept");
    }

    #[test]
    fn this_mac_has_finder() {
        let all = apps(&HashMap::new()).unwrap();
        assert!(all.iter().any(|app| app.id == FINDER));
    }
}
