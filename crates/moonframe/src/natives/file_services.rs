//! Native Cabinet file actions. No UI objects cross the worker boundary.
use {
    moonframe_fs::FileServices,
    objc2::rc::autoreleasepool,
    objc2_app_kit::NSWorkspace,
    objc2_foundation::{
        NSFileManager, NSNumber, NSString, NSURL, NSURLBookmarkResolutionOptions,
        NSURLIsAliasFileKey,
    },
    std::path::{Path, PathBuf},
};

pub(super) const SERVICES: FileServices = FileServices {
    package,
    resolve,
    applications,
    trash,
};

fn package(path: &Path) -> bool {
    autoreleasepool(|_| {
        path.to_str().is_some_and(|name| {
            NSWorkspace::sharedWorkspace().isFilePackageAtPath(&NSString::from_str(name))
        })
    })
}

#[allow(unsafe_code, reason = "NSURL resource key and object out parameter")]
fn resolve(path: &Path) -> Result<PathBuf, String> {
    autoreleasepool(|_| {
        let mut target = path.to_path_buf();
        for _ in 0..32 {
            if target.is_symlink() {
                target = target
                    .canonicalize()
                    .map_err(|e| format!("Broken link: {e}"))?;
            }
            let url = NSURL::from_file_path(&target).ok_or("Invalid file path")?;
            let mut value = None;
            // SAFETY: The key is Apple's boolean resource property. The
            // returned object is type-checked before reading the number.
            unsafe { url.getResourceValue_forKey_error(&mut value, NSURLIsAliasFileKey) }
                .map_err(|e| e.to_string())?;
            if !value
                .and_then(|v| v.downcast::<NSNumber>().ok())
                .is_some_and(|n| n.boolValue())
            {
                return Ok(target);
            }
            let resolved = NSURL::URLByResolvingAliasFileAtURL_options_error(
                &url,
                NSURLBookmarkResolutionOptions::WithoutUI
                    | NSURLBookmarkResolutionOptions::WithoutMounting,
            )
            .map_err(|e| e.to_string())?;
            target = resolved.to_file_path().ok_or("Alias has no local target")?;
        }
        Err("Alias cycle or too many links".into())
    })
}

fn applications(path: &Path) -> Result<Vec<PathBuf>, String> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path).ok_or("Invalid file path")?;
        let workspace = NSWorkspace::sharedWorkspace();
        let mut apps = Vec::new();
        if let Some(default) = workspace
            .URLForApplicationToOpenURL(&url)
            .and_then(|u| u.to_file_path())
        {
            apps.push(default);
        }
        for app in workspace.URLsForApplicationsToOpenURL(&url).iter() {
            if let Some(path) = app.to_file_path()
                && !apps.contains(&path)
            {
                apps.push(path);
            }
        }
        Ok(apps)
    })
}

fn trash(path: &Path) -> Result<PathBuf, String> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path).ok_or("Invalid file path")?;
        let mut result = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut result))
            .map_err(|e| e.to_string())?;
        result
            .and_then(|url| url.to_file_path())
            .ok_or_else(|| "Item went to Trash but macOS returned no recovery path".into())
    })
}

#[cfg(test)]
mod tests {
    use {
        crate::natives::file_services::{applications, package, resolve},
        std::{fs, os::unix::fs::symlink, path::Path},
    };
    #[test]
    fn cabinet_system_alias_resolves_without_touching_original()
    -> Result<(), Box<dyn std::error::Error>> {
        use objc2_foundation::{NSURL, NSURLBookmarkCreationOptions};
        let root = tempfile::tempdir()?;
        let target = root.path().join("original.txt");
        fs::write(&target, b"untouched")?;
        let alias = root.path().join("alias");
        let url = NSURL::from_file_path(&target).ok_or("target URL")?;
        let data = url
            .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
                NSURLBookmarkCreationOptions::SuitableForBookmarkFile,
                None,
                None,
            )
            .map_err(|e| e.to_string())?;
        let shortcut = NSURL::from_file_path(&alias).ok_or("alias URL")?;
        NSURL::writeBookmarkData_toURL_options_error(&data, &shortcut, 0)
            .map_err(|e| e.to_string())?;
        assert_eq!(resolve(&alias)?.canonicalize()?, target.canonicalize()?);
        fs::remove_file(alias)?;
        assert_eq!(fs::read(target)?, b"untouched");
        Ok(())
    }

    #[test]
    fn cabinet_system_file_services() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        assert!(package(Path::new(
            "/System/Library/CoreServices/Finder.app"
        )));
        assert!(!package(dir.path()));
        let file = dir.path().join("a #1.txt");
        fs::write(&file, "text")?;
        let link = dir.path().join("link");
        symlink(&file, &link)?;
        assert_eq!(resolve(&link)?, file.canonicalize()?);
        assert!(!applications(&file)?.is_empty());
        fs::remove_file(file)?;
        assert!(resolve(&link).is_err());
        Ok(())
    }
    #[test]
    fn cabinet_system_browser_opens_chooser_and_reveals_original()
    -> Result<(), Box<dyn std::error::Error>> {
        use {
            crate::natives::file_services::SERVICES,
            moonframe_core::{AppLayer, Data, Roots, Workspace},
            moonframe_providers::{Event, Handle},
            std::{
                sync::{Arc, mpsc},
                time::{Duration, Instant},
            },
        };
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let target = root.join("b.txt");
        fs::write(&target, b"text")?;
        symlink(&target, root.join("a"))?;
        let bundle = root.join("c.app");
        fs::create_dir(&bundle)?;
        let images = tempfile::tempdir()?;
        let mut provider = moonframe_fs::with_services(
            images.path().into(),
            None,
            Some(SERVICES),
            Default::default(),
        );
        let (tx, rx) = mpsc::channel();
        let key = root.to_str().ok_or("root")?;
        let host = Handle::new(
            "fs",
            &root,
            Data::map([
                ("start", key.into()),
                ("writers", Data::List(vec!["browser".into()])),
                ("file_exchange", "browser".into()),
            ]),
            Arc::new(move |event| {
                let _ = tx.send(event);
            }),
        );
        provider.start(&host)?;
        let receive = |done: &dyn Fn(&Data) -> bool| -> Result<Data, Box<dyn std::error::Error>> {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Event::Published { data, .. } =
                    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?
                {
                    if done(&data) {
                        return Ok(data);
                    }
                    if let Some(error) = data.get("error").and_then(Data::as_str) {
                        return Err(error.to_owned().into());
                    }
                }
            }
        };
        let initial = receive(
            &|fs| matches!(fs.get("directories").and_then(|d|d.get(key)).and_then(|d|d.get("entries")),Some(Data::VirtualList(list)) if list.len()==3),
        )?;
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut app = Workspace::open_with(
            Roots::bundled(repo.join("app"), vec![], AppLayer {
                path: repo.join("apps/cabinet"),
                keep: vec![],
            }),
            false,
            None,
        );
        let request = |app: &mut Workspace, key: &str| -> Result<Data, String> {
            assert!(app.problems().is_empty(), "{:?}", app.problems());
            app.take_outbox()
                .into_iter()
                .find(|(to, _, msg)| to == "fs" && msg.get(key).is_some())
                .map(|(_, _, msg)| msg)
                .ok_or_else(|| format!("Missing {key}"))
        };
        app.set_host("fs", initial);
        app.take_outbox();
        app.send("browser", "browser", "move-down".into());
        app.send("browser", "browser", "show-original".into());
        provider.receive(&host, "browser", request(&mut app, "desktop")?);
        app.set_host(
            "fs",
            receive(&|fs| matches!(fs.get("reveal"), Some(Data::Map(_))))?,
        );
        provider.receive(&host, "browser", request(&mut app, "open_dir")?);
        app.set_host("fs", receive(&|fs| fs.get("reveal") == Some(&Data::Nil))?);
        app.send("browser", "browser", "open-with".into());
        let choose = request(&mut app, "desktop")?;
        assert_eq!(
            choose
                .get("desktop")
                .and_then(|d| d.get("path"))
                .and_then(Data::as_str),
            target.to_str()
        );
        provider.receive(&host, "browser", choose);
        let choice = receive(&|fs| matches!(fs.get("chooser"), Some(Data::Map(_))))?;
        let id = choice
            .get("chooser")
            .and_then(|c| c.get("id"))
            .ok_or("chooser id")?
            .clone();
        app.set_host("fs", choice);
        assert!(app.problems().is_empty(), "{:?}", app.problems());
        app.send(
            "browser",
            "browser",
            Data::map([("desktop", Data::map([("id", id)]))]),
        );
        provider.receive(&host, "browser", request(&mut app, "desktop")?);
        app.set_host("fs", receive(&|fs| fs.get("chooser") == Some(&Data::Nil))?);
        app.send("browser", "browser", "move-down".into());
        app.send("browser", "browser", "open-selected".into());
        assert_eq!(
            request(&mut app, "desktop")?
                .get("desktop")
                .and_then(|d| d.get("path"))
                .and_then(Data::as_str),
            bundle.to_str()
        );
        app.send("browser", "browser", "package-contents".into());
        assert_eq!(
            request(&mut app, "open_dir")?
                .get("open_dir")
                .and_then(Data::as_str),
            bundle.to_str()
        );
        Ok(())
    }
}
