//! Resolve the live selection only when GPUI promotes a local drag.
use {
    gpui_kit::{ExternalDragPayload, FileDragPaths},
    moonframe_core::{Data, Workspace, file_drag_paths},
};

pub(super) fn payload(
    workspace: &Workspace,
    owner: &str,
    carry: &Data,
) -> Option<ExternalDragPayload> {
    let paths = file_drag_paths(workspace, owner, carry)?;
    Some(ExternalDragPayload::Files(FileDragPaths::new(paths)))
}

#[cfg(test)]
mod tests {
    use {
        crate::render::carry::files::payload,
        gpui_kit::ExternalDragPayload,
        moonframe_core::{Data, SHELL, Workspace},
        std::{fs, path::PathBuf},
    };

    #[test]
    fn file_drag_follows_live_selection_and_the_configured_owner() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = if cfg!(windows) {
            "C:/tmp"
        } else {
            "/tmp"
        };
        let file = PathBuf::from(root).join("a");
        fs::write(
            dir.path().join("main.luau"),
            r#"
            return mod {
                init = function() return { selection = { ["/tmp/folder"] = true, ["/tmp/a"] = false } } end,
                update = function() return { selection = { ["/tmp/b"] = false } } end,
                view = function() return ui.column {} end,
            }
        "#.replace("/tmp", root),
        )?;
        let mut app = Workspace::open(dir.path(), false);
        let carry = Data::map([
            ("move_path", format!("{root}/a").into()),
            ("directory", false.into()),
            ("file_drag", true.into()),
        ]);
        assert!(payload(&app, SHELL, &carry).is_none());
        app.set_host("fs", Data::map([("file_exchange", SHELL.into())]));
        assert!(payload(&app, "other", &carry).is_none());
        let files = |app: &Workspace| {
            let Some(ExternalDragPayload::Files(files)) = payload(app, SHELL, &carry) else {
                panic!("file payload missing")
            };
            files
        };
        assert_eq!(files(&app).entries(), &[
            (file.clone(), false),
            (PathBuf::from(root).join("folder"), true)
        ]);
        app.send(SHELL, SHELL, "clear".into());
        assert_eq!(files(&app).entries(), &[(file, false)]);
        Ok(())
    }
}
