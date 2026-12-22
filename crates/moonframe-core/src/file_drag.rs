//! Outbound native file drags. This is a host capability of the configured
//! file-exchange writer. An ordinary Luau carry never confers that grant.
use {
    crate::{DEMO, Data, Workspace},
    std::path::{PathBuf, is_separator},
};

/// Resolve an explicit file drag at the native handoff. The dragged row
/// comes first, then any selected siblings. Each boolean marks a directory
/// (including app bundles). No filesystem calls or directory scans occur.
///
/// The host trusts the writer named by the filesystem provider. As with
/// file clipboard access, only trusted file managers should receive that
/// grant. A path here is an OS drag offer, never a read grant to another mod.
pub fn file_drag_paths(
    workspace: &Workspace,
    owner: &str,
    carry: &Data,
) -> Option<Vec<(PathBuf, bool)>> {
    if owner.is_empty()
        || owner.starts_with(DEMO)
        || workspace.host_value("fs")?.get("file_exchange")?.as_str()? != owner
        || !carry.get("file_drag")?.as_bool()?
    {
        return None;
    }
    let source = carry.get("move_path")?.as_str()?;
    let directory = carry.get("directory")?.as_bool()?;
    let first = entry(source.to_owned(), directory)?;
    let mut group = match workspace.slot(owner)?.state_field("selection")? {
        Data::Map(group) => group,
        Data::Nil => return Some(vec![first]),
        Data::List(items) if items.is_empty() => return Some(vec![first]),
        _ => return None,
    };
    let mut paths = vec![first];
    // Lifting an unselected row always drags that row alone.
    if let Some(selected) = group.remove(source) {
        if selected.as_bool()? != directory {
            return None;
        }
        for (name, dir) in group {
            let item = entry(name, dir.as_bool()?)?;
            if item.0.parent() != paths.first()?.0.parent() {
                return None;
            }
            paths.push(item);
        }
    }
    Some(paths)
}

fn entry(name: String, directory: bool) -> Option<(PathBuf, bool)> {
    if name.contains('\0')
        || name.ends_with(is_separator)
        || name
            .split(is_separator)
            .any(|part| matches!(part, "." | ".."))
    {
        return None;
    }
    let path = PathBuf::from(name);
    (path.is_absolute() && path.file_name().is_some()).then_some((path, directory))
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::SHELL,
        std::{fs, io},
    };

    const ROOT: &str = if cfg!(windows) {
        "C:/tmp"
    } else {
        "/tmp"
    };

    fn fixture() -> io::Result<(tempfile::TempDir, Workspace)> {
        let root = tempfile::tempdir()?;
        fs::write(
            root.path().join("main.luau"),
            r#"
            return mod {
                init = function() return { selection = {} } end,
                update = function(state, msg) state.selection = msg end,
                view = function() return ui.text "files" end,
            }
        "#,
        )?;
        let workspace = Workspace::open(root.path(), false);
        Ok((root, workspace))
    }

    fn carry(path: &str) -> Data {
        Data::map([
            ("move_path", path.into()),
            ("directory", false.into()),
            ("file_drag", true.into()),
        ])
    }

    fn select(ws: &mut Workspace, path: &str, sibling: &str, directory: Data) {
        ws.send(
            SHELL,
            SHELL,
            Data::map([(path, false.into()), (sibling, directory)]),
        );
    }

    #[test]
    fn requires_grant_loaded_writer_and_explicit_file_drag() -> io::Result<()> {
        let (_dir, mut ws) = fixture()?;
        let file = format!("{ROOT}/one");
        let data = carry(&file);
        assert!(file_drag_paths(&ws, SHELL, &data).is_none());
        ws.set_host("fs", Data::map([("file_exchange", "stranger".into())]));
        assert!(file_drag_paths(&ws, SHELL, &data).is_none());
        assert!(file_drag_paths(&ws, "stranger", &data).is_none());
        ws.set_host("fs", Data::map([("file_exchange", SHELL.into())]));
        let plain = Data::map([("move_path", file.into()), ("directory", false.into())]);
        assert!(file_drag_paths(&ws, SHELL, &plain).is_none());
        assert!(file_drag_paths(&ws, SHELL, &data).is_some());
        ws.set_host("fs", Data::map([("file_exchange", Data::Nil)]));
        assert!(file_drag_paths(&ws, SHELL, &data).is_none());
        Ok(())
    }

    #[test]
    fn live_selection_is_source_first_and_all_or_nothing() -> io::Result<()> {
        let (_dir, mut ws) = fixture()?;
        ws.set_host("fs", Data::map([("file_exchange", SHELL.into())]));
        let file = format!("{ROOT}/z");
        let sibling = format!("{ROOT}/a");
        let source = carry(&file);
        select(&mut ws, &file, &sibling, true.into());
        assert_eq!(
            file_drag_paths(&ws, SHELL, &source),
            Some(vec![
                (PathBuf::from(&file), false),
                (PathBuf::from(&sibling), true)
            ])
        );
        let other = format!("{ROOT}/other");
        assert_eq!(
            file_drag_paths(&ws, SHELL, &carry(&other)),
            Some(vec![(PathBuf::from(&other), false)])
        );
        for bad in [
            "relative".into(),
            format!("{ROOT}/../secret"),
            format!("{ROOT}/./a"),
            format!("{ROOT}/a/"),
            format!("{ROOT}/d/file"),
            format!("{ROOT}/a\0b"),
        ] {
            select(&mut ws, &file, &bad, false.into());
            assert!(file_drag_paths(&ws, SHELL, &source).is_none(), "{bad:?}");
        }
        ws.send(SHELL, SHELL, Data::List(vec![file.clone().into()]));
        assert!(file_drag_paths(&ws, SHELL, &source).is_none());
        select(&mut ws, &file, &sibling, "file".into());
        assert!(file_drag_paths(&ws, SHELL, &source).is_none());
        for bad in [
            "relative".into(),
            format!("{ROOT}/../secret"),
            format!("{ROOT}/a\0b"),
        ] {
            assert!(file_drag_paths(&ws, SHELL, &carry(&bad)).is_none());
        }
        Ok(())
    }
}
