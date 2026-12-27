//! Give Rune a continuing path only when the checked buffer names one row.
use {
    super::{Painter, Place},
    moonframe_core::{Direction, List, Node, RowTransitionKey},
    rune::{El, Transition, col},
};

// Rune joins ancestry with '/', and Place uses ':' and '>' for keyed
// children and mounts. Keep arbitrary user strings inside one component.
fn component(path: &mut String, value: &str) {
    path.push(':');
    for ch in value.chars() {
        match ch {
            '%' => path.push_str("%25"),
            '/' => path.push_str("%2F"),
            ':' => path.push_str("%3A"),
            '>' => path.push_str("%3E"),
            _ => path.push(ch),
        }
    }
}

fn segment(scope: &str, node: &Node, key: RowTransitionKey<'_>) -> String {
    let mut path = String::with_capacity(scope.len() + 32);
    path.push_str(scope);
    // Don't carry a stack's paint to a button with the same action.
    path.push(match node {
        Node::Stack(stack) if stack.direction == Direction::Row => 'r',
        Node::Stack(_) => 'c',
        Node::Button(_) => 'b',
        Node::Item(_) => 'i',
        _ => unreachable!("only stacks, buttons and items have row keys"),
    });
    match key {
        RowTransitionKey::Explicit { key, .. } => {
            path.push('k');
            component(&mut path, key);
        },
        RowTransitionKey::Semantic(action) => {
            path.push('s');
            component(&mut path, &action.action);
            component(&mut path, &action.id);
        },
    }
    path
}

impl<'w> Painter<'w> {
    pub(super) fn list_rows(&self, list: &'w List, place: &Place<'w>) -> Vec<El> {
        // Place already supplies the window's mount path. A list can be
        // replaced in place, and different owners may use the same IDs.
        let scope = place.descend(|path| {
            let mut scope = format!("{path}/:list");
            component(&mut scope, place.owner);
            component(&mut scope, &list.id);
            scope.push(':');
            scope
        });
        list.rows
            .iter()
            .zip(list.transition_keys())
            .enumerate()
            .map(|(offset, (node, key))| {
                let height = list.row_height.height(list.start + offset);
                let sized = |row: El| match list.row_height.measured() {
                    true => row.w_full(),
                    false => row.h(height).w_full(),
                };
                let row = if let Some(key) = key {
                    // Rebuild handlers from the current node even on a match.
                    let mut row = scope.descend(|path| segment(path, node, key));
                    if let RowTransitionKey::Explicit {
                        semantic: Some(action),
                        ..
                    } = key
                    {
                        // Preserve the explicit key for editors before adding
                        // the motion-only target. Nested rows may already have
                        // a storage path independent of their parent's action.
                        row.field_path.get_or_insert_with(|| row.path.clone());
                        component(&mut row.path, &action.action);
                        component(&mut row.path, &action.id);
                    }
                    self.node(node, &row)
                } else {
                    // A fresh native parent resets even explicitly animated
                    // descendants. Keep the underlying Place for field storage,
                    // inspector hits and scroll handles. A renderer-only repaint
                    // of the same checked tree need not remount anything.
                    let child = sized(self.node(node, &place.child(offset)));
                    col()
                        .key(format!(
                            "{}?{}:{}:{offset}",
                            scope.path,
                            self.ws.views_run(),
                            list.start
                        ))
                        .instant_changes()
                        .child(child)
                };
                // Removal from a buffer isn't deletion. Don't leave a ghost
                // over the replacement or revive it on a quick return.
                sized(row.transition(Transition::none()))
            })
            .collect()
    }
}

#[test]
fn ordinary_stack_keys_are_opaque_to_unnamed_fields() {
    // Luau currently restricts stack keys to plain IDs. Exercise Place
    // directly so arbitrary native keys cannot masquerade as list metadata.
    let root = Place {
        owner: "owner",
        path: "root".into(),
        field_path: None,
        parent: Direction::Column,
        ink: crate::style::Ink {
            color: rune::Color::WHITE,
            base: 14.,
            size: 14.,
            weight: 400.,
            mono: false,
            line_height: None,
        },
        mounts: 0,
        picked_action: None,
        parent_box: None,
    };
    for field_path in [None, Some("drafts".to_owned())] {
        let place = Place {
            field_path,
            ..root.clone()
        };
        let field = |key| place.keyed(key).child(0).field_key(None);
        assert_ne!(field("list:x~a"), field("list:x~b"));
        assert_ne!(
            field("list:x~a"),
            place.keyed("list:x~a").child(1).field_key(None)
        );
    }
}
