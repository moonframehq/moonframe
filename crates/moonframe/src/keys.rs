//! Keys an open overlay or popover takes (`keys = { escape = ... }`). They
//! come first, before a focused terminal and the app's key bindings, but only
//! for the topmost open one in the window the key was typed in.

use {
    crate::app::MoonframeApp,
    gpui_kit::*,
    moonframe_core::{Action, KeyAnswer, Pressed},
};

/// What the topmost layer did with a keystroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Taken {
    /// It sent a message; nothing else sees the key.
    Sent,
    /// Not one of its keys, but it blocks the window behind (a backdrop):
    /// a terminal there must not get it; key bindings still may, and a
    /// terminal, divider or stack in the layer, of this paint priority, or above it.
    Blocked(usize),
    /// Nothing open takes it.
    Free,
}

/// `secondary` means ⌘ here, Ctrl elsewhere.
const MAC: bool = cfg!(target_os = "macos");

/// `keystroke` as keys match it.
fn pressed(keystroke: &Keystroke) -> Pressed<'_> {
    let modifiers = keystroke.modifiers;
    Pressed {
        key: &keystroke.key,
        text: keystroke.key_char.as_deref(),
        ctrl: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
        cmd: modifiers.platform,
    }
}

/// Shared key routing also runs in builds without a terminal: text fields,
/// overlays and mod shortcuts must keep working there.
pub(crate) fn intercept(cx: &mut Context<MoonframeApp>) -> Subscription {
    let app = cx.entity().downgrade();
    cx.intercept_keystrokes(move |event, window, cx| {
        // A question of the host's own over the window hears its keys itself.
        if window.has_active_prompt() {
            return;
        }
        if event.keystroke.key == "escape" && cx.has_active_drag() {
            crate::render::cancel_carry();
            if cx.stop_active_drag(window) {
                cx.stop_propagation();
                return;
            }
        }
        // GPUI synthesizes a bare modifier keystroke when a modifier key is
        // pressed and released alone; stopping propagation on it skips
        // `dispatch_modifiers_changed_event` and leaves `app.modifiers` stuck.
        if event.keystroke.is_modifier_key() {
            return;
        }
        let taken = app
            .update(cx, |app, cx| {
                // Each main window's app hears every keystroke: only the
                // one whose windows it was typed in takes it.
                if !app.owns(window.window_handle().window_id()) {
                    return false;
                }
                app.agents_yield(window, cx);
                // The repeats of a key that acted once go nowhere, even
                // once what took its press has closed.
                if crate::key_repeat::swallowed(&event.keystroke.key) {
                    return true;
                }
                match app.layer_keystroke(&event.keystroke, window, cx) {
                    Taken::Sent => true,
                    Taken::Blocked(layer) => {
                        app.input_keystroke(&event.keystroke, window, cx)
                            || (app.inputs.any_focused(window, cx)
                                && app.paste_keystroke(&event.keystroke, window, cx))
                            || app.terminal_keystroke(&event.keystroke, layer, window, cx)
                            || crate::machine::keystroke(&event.keystroke, layer, window)
                            || crate::render::divider_keystroke(&event.keystroke, layer, window, cx)
                            || app.focus_keystroke(&event.keystroke, layer, window, cx)
                    },
                    Taken::Free => {
                        app.input_keystroke(&event.keystroke, window, cx)
                            || app.paste_keystroke(&event.keystroke, window, cx)
                            || app.terminal_keystroke(&event.keystroke, 0, window, cx)
                            || crate::machine::keystroke(&event.keystroke, 0, window)
                            || crate::render::divider_keystroke(&event.keystroke, 0, window, cx)
                            || app.focus_keystroke(&event.keystroke, 0, window, cx)
                            || app.mod_keystroke(&event.keystroke, window, cx)
                            || app.menu_keystroke(&event.keystroke, window, cx)
                    },
                }
            })
            .unwrap_or(false);
        if taken {
            cx.stop_propagation();
        }
    })
}

impl MoonframeApp {
    /// Offers `keystroke` to the topmost open overlay or popover.
    pub(crate) fn layer_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Taken {
        if self.block_pick_keystroke(keystroke, window, cx) {
            return Taken::Sent;
        }
        // While picking, 1 to 5 choose how it measures.
        if self.measure_keystroke(keystroke, cx) {
            return Taken::Sent;
        }
        // Escape belongs to the inspector while it is picking or showing
        // its card, which sit above everything: before a focused terminal
        // or field, which would keep it from the app's key bindings.
        if keystroke.key == "escape"
            && (self.inspector.picking || self.inspector.selected.is_some())
        {
            self.dismiss(cx);
            return Taken::Sent;
        }
        if self.picking_keystroke(keystroke, window, cx) {
            return Taken::Sent;
        }
        // The highest priority in this window; of equals, the later in the
        // tree.
        let Some(top) = self
            .key_layers
            .get(&window.window_handle().window_id())
            .into_iter()
            .flatten()
            .filter(|layer| layer.shown.as_ref().is_none_or(|shown| shown.get()))
            .max_by_key(|layer| layer.priority)
            .cloned()
        else {
            return Taken::Free;
        };
        let modifiers = keystroke.modifiers;
        let pressed = Pressed {
            key: &keystroke.key,
            text: keystroke.key_char.as_deref(),
            ctrl: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            cmd: modifiers.platform,
        };
        let typing = self.typing(window, cx);
        let repeat = crate::key_repeat::repeating();
        match top
            .keys
            .answer(top.dismiss.as_ref(), &pressed, MAC, typing, repeat)
        {
            answer @ (KeyAnswer::Send(msg) | KeyAnswer::SendOnce(msg)) => {
                if matches!(answer, KeyAnswer::SendOnce(_)) {
                    crate::key_repeat::acted_once(&keystroke.key);
                }
                let action = Action::Send {
                    to: top.to.clone(),
                    msg: msg.clone(),
                };
                self.agents_yield_to(&top.owner, &action, cx);
                self.dispatch_via(
                    &top.owner,
                    &action,
                    moonframe_activity::Via::Key,
                    crate::app::shortcut_chord(keystroke),
                    window,
                    cx,
                );
                Taken::Sent
            },
            // A held key that acts once: taken, sending nothing.
            KeyAnswer::Held => Taken::Sent,
            KeyAnswer::Free if top.modal => Taken::Blocked(top.priority),
            KeyAnswer::Free => Taken::Free,
        }
    }

    /// Offers `keystroke` to the rows and columns with `keys` that focus is
    /// inside, innermost first, unless a text field has focus: its keys
    /// and editing come first.
    pub(crate) fn focus_keystroke(
        &mut self,
        keystroke: &Keystroke,
        above: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.inputs.any_focused(window, cx) {
            return false;
        }
        let pressed = pressed(keystroke);
        let typing = self.typing(window, cx);
        let repeat = crate::key_repeat::repeating();
        let taken = self
            .focus_keys
            .get(&window.window_handle().window_id())
            .into_iter()
            .flatten()
            .filter(|stack| stack.layer >= above && stack.holds_focus(window, cx))
            .find_map(
                |stack| match stack.keys.answer(None, &pressed, MAC, typing, repeat) {
                    KeyAnswer::Send(msg) => {
                        Some(Some((stack.owner.clone(), stack.to.clone(), msg.clone())))
                    },
                    KeyAnswer::SendOnce(msg) => {
                        crate::key_repeat::acted_once(&keystroke.key);
                        Some(Some((stack.owner.clone(), stack.to.clone(), msg.clone())))
                    },
                    KeyAnswer::Held => Some(None),
                    KeyAnswer::Free => None,
                },
            );
        match taken {
            Some(Some((owner, to, msg))) => {
                let action = Action::Send { to, msg };
                self.agents_yield_to(&owner, &action, cx);
                self.dispatch_via(
                    &owner,
                    &action,
                    moonframe_activity::Via::Key,
                    crate::app::shortcut_chord(keystroke),
                    window,
                    cx,
                );
                true
            },
            // A held key that acts once: taken, sending nothing.
            Some(None) => true,
            None => false,
        }
    }

    /// Whether a text field, terminal or controlled machine screen has the
    /// keyboard: the keys it types are the user's, never a layer's.
    fn typing(&self, window: &Window, cx: &mut Context<Self>) -> bool {
        if crate::machine::typing(window) {
            return true;
        }
        #[cfg(feature = "terminal")]
        if self.terminals.any_focused(window) {
            return true;
        }
        self.inputs.any_focused(window, cx)
    }

    /// Offers `keystroke` to the `keys` mods declare (`mod { keys = ... }`),
    /// once nothing nearer took it: every mod, and every mounted copy of
    /// one, whose keys take it hears it. A focused text field keeps all
    /// its keys (copy, select all, undo), so mods hear none while one has
    /// focus; and a shell menu item's shortcut stays the menu's.
    pub(crate) fn mod_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.inputs.focused(window, cx).is_some() {
            return false;
        }
        let modifiers = keystroke.modifiers;
        let pressed = Pressed {
            key: &keystroke.key,
            text: keystroke.key_char.as_deref(),
            ctrl: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            cmd: modifiers.platform,
        };
        // The shell's menus come first: their shortcuts are GPUI bindings,
        // which see the key only after this.
        let menu_takes = self.workspace.menus().iter().any(|menu| {
            menu.items.iter().any(|entry| match entry {
                moonframe_core::MenuEntry::Item(item) => item
                    .shortcut
                    .as_ref()
                    .is_some_and(|chord| chord.matches(&pressed, MAC)),
                moonframe_core::MenuEntry::Separator => false,
            })
        });
        if menu_takes {
            return false;
        }
        let repeat = crate::key_repeat::repeating();
        let mut held = false;
        let hearers: Vec<(String, moonframe_core::Data)> = self
            .workspace
            .mod_keys()
            .filter_map(
                |(owner, keys)| match keys.answer(None, &pressed, MAC, false, repeat) {
                    KeyAnswer::Send(msg) => Some((owner.to_owned(), msg.clone())),
                    KeyAnswer::SendOnce(msg) => {
                        crate::key_repeat::acted_once(&keystroke.key);
                        Some((owner.to_owned(), msg.clone()))
                    },
                    KeyAnswer::Held => {
                        held = true;
                        None
                    },
                    KeyAnswer::Free => None,
                },
            )
            .collect();
        let chord = crate::app::shortcut_chord(keystroke);
        for (owner, msg) in &hearers {
            let action = Action::Send {
                to: None,
                msg: msg.clone(),
            };
            self.agents_yield_to(owner, &action, cx);
            self.dispatch_via(
                owner,
                &action,
                moonframe_activity::Via::Key,
                chord.clone(),
                window,
                cx,
            );
        }
        // Cabinet opts into printable filename navigation. Editors, modal
        // layers, menus and existing shortcuts have already had first refusal.
        #[cfg(feature = "fs")]
        if !held
            && hearers.is_empty()
            && !self.typing(window, cx)
            && self.is_main(window)
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && let Some(text) = keystroke
                .key_char
                .as_deref()
                .or(Some(keystroke.key.as_str()))
            && text.chars().count() == 1
            && !text.chars().any(|c| c.is_control() || c.is_whitespace())
            && let Some(owner) = self
                .workspace
                .host_value("fs")
                .and_then(|fs| fs.get("file_exchange"))
                .and_then(moonframe_core::Data::as_str)
                .map(str::to_owned)
        {
            let action = Action::Send {
                to: None,
                msg: moonframe_core::Data::map([("typed", text.to_owned().into())]),
            };
            self.agents_yield_to(&owner, &action, cx);
            self.dispatch_via(
                &owner,
                &action,
                moonframe_activity::Via::Key,
                chord,
                window,
                cx,
            );
            return true;
        }
        // A held key that acts once for some mod is taken, even by none.
        held || !hearers.is_empty()
    }
}
