//! Where the keyboard goes as the field that has it leaves the window (a
//! palette or a search that closes): to the field that had it before, while
//! that is still drawn, else to the window. Left on a field that is gone,
//! nothing typed goes anywhere, and no menu shortcut runs.

use {
    super::{Inputs, Registry},
    gpui_kit::{App, Entity, EntityId, Subscription, Window},
    std::{cell::RefCell, rc::Rc},
};

/// What a field keeps for it.
#[derive(Default)]
pub(super) struct Handback {
    /// The field that had the keyboard as this one took it.
    before: Option<String>,
    watched: Option<EntityId>,
    gone: Option<Subscription>,
}

impl Handback {
    /// Hands the keyboard back as `mounted`, which lives while the field at
    /// `key` is drawn, goes.
    pub(super) fn watch(
        &mut self,
        mounted: &Entity<()>,
        key: &str,
        registry: &Rc<RefCell<Registry>>,
        window: &Window,
        cx: &mut App,
    ) {
        if self.watched == Some(mounted.entity_id()) {
            return;
        }
        self.watched = Some(mounted.entity_id());
        // The registry holds the subscription, so this must not hold it.
        let registry = Rc::downgrade(registry);
        let (key, handle) = (key.to_owned(), window.window_handle());
        self.gone = Some(cx.observe_release(mounted, move |_, cx| {
            let Some(registry) = registry.upgrade() else {
                return;
            };
            // A window that closed has no keyboard to hand back.
            handle
                .update(cx, |_, window, cx| {
                    Inputs(registry).hand_back(&key, window, cx)
                })
                .ok();
        }));
    }
}

impl Inputs {
    /// The field at `key` is about to take the keyboard.
    pub(super) fn taking(&self, key: &str, window: &Window, cx: &App) {
        let mut registry = self.0.borrow_mut();
        let before = registry
            .fields
            .iter()
            .find(|(_, field)| {
                field.mounted.upgrade().is_some()
                    && field.editor.focus_handle(cx).is_focused(window)
            })
            .map(|(before, _)| before.clone())
            .filter(|before| before != key);
        if let Some(field) = registry.fields.get_mut(key) {
            field.handback.before = before;
        }
    }

    fn hand_back(&self, key: &str, window: &mut Window, cx: &mut App) {
        let before = {
            let registry = self.0.borrow();
            let Some(field) = registry.fields.get(key) else {
                return;
            };
            // Drawn elsewhere by now, or the keyboard has moved on.
            if field.mounted.upgrade().is_some()
                || !field.editor.focus_handle(cx).is_focused(window)
            {
                return;
            }
            field
                .handback
                .before
                .as_ref()
                .and_then(|before| registry.fields.get(before))
                .filter(|before| {
                    before.mounted.upgrade().is_some()
                        && before.window == window.window_handle().window_id()
                        && !before.wiring.disabled
                })
                .map(|before| before.editor.clone())
        };
        match before {
            Some(before) => before.focus(window, cx),
            // The window takes it as it draws.
            None => window.blur(cx),
        }
    }
}
