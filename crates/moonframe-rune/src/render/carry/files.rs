//! On macOS, hold Option and Command before dragging to offer a native copy.
//! Plain drags and Option alone retain Cabinet's local move and copy gestures.
//! Rune disables on_drag when drag_out is present, even if it returns None.
use {
    crate::Ui,
    moonframe_core::{Data, Workspace, file_drag_paths},
    rune::{DragItem, El},
};

/// Avoid suppressing local carry for ordinary elements or untrusted owners.
/// Full validation, including the live grant and selection, runs at lift.
pub(super) fn eligible(ws: &Workspace, owner: &str, carry: &Data) -> bool {
    carry.get("file_drag").and_then(Data::as_bool) == Some(true)
        && ws
            .host_value("fs")
            .and_then(|fs| fs.get("file_exchange"))
            .and_then(Data::as_str)
            == Some(owner)
}

pub(super) fn source(element: El, owner: String, carry: Data) -> El {
    element.drag_out(move |ui: &Ui| item(&ui.workspace(), &owner, &carry))
}

fn item(ws: &Workspace, owner: &str, carry: &Data) -> Option<DragItem> {
    let paths = file_drag_paths(ws, owner, carry)?;
    // The host only ever offers a copy. It never deletes a source in
    // response to a destination reporting a move or a drop into the Trash.
    Some(
        paths
            .into_iter()
            .fold(DragItem::new(), |item, (path, _)| item.file(path)),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::view,
        moonframe_core::SHELL,
        rune::{DragOperation, Env, Mods, Runtime},
        std::{fs, path::PathBuf},
    };

    const BOARD: &str = r#"
        return mod {
            init = function() return { selection = {}, dropped = false } end,
            update = function(state, msg)
                if msg.select then state.selection = { ["/tmp/a"] = false, ["/tmp/folder"] = true } end
                if msg.got and msg.phase == "drop" then state.dropped = true end
            end,
            view = function()
                return ui.column {
                    ui.row {
                        height = 40, width = 200, shrink = false,
                        carry = { file_drag = true, directory = false, move_path = "/tmp/a" },
                        ui.text "source",
                    },
                    ui.row { height = 60, width = 200, shrink = false,
                        accept = { got = true }, ui.text "target" },
                }
            end,
        }
    "#;

    fn settle(window: &mut Runtime<Ui>) {
        for _ in 0..12 {
            window.frame(1. / 60.);
        }
    }

    fn board() -> (tempfile::TempDir, Runtime<Ui>) {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.luau"), BOARD).unwrap();
        let ui = Ui::open(root.path().to_owned(), None);
        ui.workspace_mut()
            .set_host("fs", Data::map([("file_exchange", SHELL.into())]));
        let mut window = Runtime::new(ui, view, (600., 400.), Env::new(true, 2.));
        settle(&mut window);
        (root, window)
    }

    fn center(window: &Runtime<Ui>, text: &str) -> (f32, f32) {
        let [x, y, w, h] = window
            .elements()
            .iter()
            .find(|e| e.text.as_deref() == Some(text))
            .unwrap()
            .rect;
        (x + w / 2., y + h / 2.)
    }

    #[test]
    fn option_command_starts_a_native_drag_instead_of_a_local_drop() {
        for (alt, logo) in [(false, false), (true, false), (false, true), (true, true)] {
            let (_dir, mut window) = board();
            window.update(|ui, _| {
                ui.sync_modifiers(Mods {
                    alt,
                    logo,
                    ..Mods::default()
                })
            });
            settle(&mut window);
            let native = alt && logo;
            assert_eq!(window.elements().iter().any(|e| e.drag_out), native);
            let (x, y) = center(&window, "source");
            let (tx, ty) = center(&window, "target");
            window.pointer_move(x, y);
            window.pointer_down(x, y);
            window.pointer_move(tx, ty);
            assert_eq!(
                window.events.iter().any(|e| e.starts_with("drag-out ")),
                native
            );
            window.pointer_up(tx, ty);
            settle(&mut window);
            assert_eq!(
                window
                    .state
                    .workspace()
                    .slot(SHELL)
                    .unwrap()
                    .state_field("dropped"),
                Some(Data::Bool(!native))
            );
        }
    }

    #[test]
    fn native_drag_rechecks_selection_and_permission_and_offers_copy_only() {
        let (_dir, window) = board();
        let mut ws = window.state.workspace_mut();
        let carry = Data::map([
            ("file_drag", true.into()),
            ("directory", false.into()),
            ("move_path", "/tmp/a".into()),
        ]);
        assert!(eligible(&ws, SHELL, &carry));
        assert!(!eligible(&ws, "other", &carry));
        assert!(!eligible(&ws, SHELL, &Data::Nil));
        assert_eq!(item(&ws, SHELL, &carry).unwrap().paths(), &[PathBuf::from(
            "/tmp/a"
        )]);
        ws.send(SHELL, SHELL, Data::map([("select", true.into())]));
        let native = item(&ws, SHELL, &carry).unwrap();
        assert_eq!(native.paths(), &[
            PathBuf::from("/tmp/a"),
            PathBuf::from("/tmp/folder")
        ]);
        assert!(native.offers(DragOperation::Copy));
        assert!(!native.offers(DragOperation::Link));
        assert!(!native.allows_move());
        ws.set_host("fs", Data::map([("file_exchange", Data::Nil)]));
        assert!(item(&ws, SHELL, &carry).is_none());
    }
}
