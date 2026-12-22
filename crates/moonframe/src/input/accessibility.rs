use {
    crate::input::Editor,
    gpui_kit::{base::input::InputAccessibility, *},
    moonframe_core::Input,
};

impl Editor {
    /// Keep the single focus owner and its accessible role, name and value in
    /// sync across single-line, multiline, code and prose inputs.
    pub(super) fn sync_accessibility(
        &self,
        input: &Input,
        changed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let label = || {
            input
                .placeholder
                .clone()
                .filter(|p| !p.is_empty())
                .map(SharedString::from)
        };
        let config = |role| {
            let label = label();
            InputAccessibility::new(Some(role))
                .with_label(label.clone())
                .with_placeholder(label)
                .with_value_exposed(!input.secret)
        };
        match self {
            Self::Line(state) => {
                let mask_changed = state.read(cx).presentation().is_masked() != input.secret;
                if changed || mask_changed {
                    let role = if input.secret {
                        Role::PasswordInput
                    } else {
                        Role::TextInput
                    };
                    state.update(cx, |state, cx| {
                        state.set_accessibility(config(role));
                        if mask_changed {
                            state.set_masked(input.secret, window, cx);
                        }
                    });
                }
            },
            Self::Lines(state) => {
                if changed {
                    state.update(cx, |state, _| {
                        state.set_accessibility(config(Role::MultilineTextInput));
                    });
                }
            },
            Self::Code(state, _) => {
                if changed {
                    state.update(cx, |state, _| {
                        state.set_accessibility(config(Role::MultilineTextInput));
                    });
                }
            },
            #[cfg(feature = "prose")]
            Self::Prose(state, _) => {
                if changed {
                    state.update(cx, |state, _| {
                        state.set_accessibility(config(Role::MultilineTextInput));
                    });
                }
            },
        }
    }
}

/// Ensures macOS Accessibility focus queries on the active `GPUIView` first
/// responder resolve through the window's AccessKit-subclassed `contentView`.
pub(crate) fn install_focus_forwarder() {
    #[cfg(target_os = "macos")]
    macos::install_focus_forwarder();
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "forwarding NSAccessibility focus on GPUIView; see SAFETY notes"
)]
mod macos {
    use {
        objc2::{
            class,
            ffi::{class_addMethod, object_getClassName},
            msg_send,
            runtime::{AnyClass, AnyObject, Imp, Sel},
            sel,
        },
        objc2_app_kit::NSView,
        std::{
            ffi::{CStr, c_char},
            ptr,
            sync::Once,
        },
    };

    const ACCESSKIT_PREFIX: &[u8] = b"AccessKitSubclassOf";
    // Objective-C type encoding for `-(id)accessibilityFocusedUIElement`:
    // return `id` (`@`), `self` (`@`), `_cmd` (`:`).
    const FOCUS_METHOD_TYPES: &CStr = c"@:@";

    /// Installs `accessibilityFocusedUIElement` on `GPUIView` once per process.
    ///
    /// `gpui_platform_macos` adds `GPUIView` as a subview of `NSWindow.contentView`
    /// and makes `GPUIView` the window's `firstResponder`, while
    /// `accesskit_macos::SubclassingAdapter::for_window` subclasses `contentView`.
    /// When macOS queries `AXFocusedUIElement` on the app or system-wide element,
    /// AppKit asks `[firstResponder accessibilityFocusedUIElement]` on `GPUIView`;
    /// forwarding to the AccessKit-subclassed `contentView` returns the focused
    /// GPUI control (e.g. `AXTextField` / `AXTextArea`) instead of falling back
    /// to `AXWindow`, while leaving native embedded first responders untouched.
    pub(super) fn install_focus_forwarder() {
        static INSTALLED: Once = Once::new();
        INSTALLED.call_once(|| {
            let Some(gpui_view) = AnyClass::get(c"GPUIView") else {
                return;
            };
            // SAFETY: `gpui_view` is GPUI's live `NSView` subclass and
            // `focus_forwarder` matches the `@:@` signature of
            // `-[NSObject accessibilityFocusedUIElement]`. `class_addMethod`
            // is a no-op if a future GPUI version already implements it.
            unsafe {
                let imp: Imp = std::mem::transmute::<
                    unsafe extern "C" fn(&NSView, Sel) -> *mut AnyObject,
                    Imp,
                >(focus_forwarder);
                let _ = class_addMethod(
                    (gpui_view as *const AnyClass).cast_mut(),
                    sel!(accessibilityFocusedUIElement),
                    imp,
                    FOCUS_METHOD_TYPES.as_ptr(),
                );
            }
        });
    }

    unsafe extern "C" fn focus_forwarder(this: &NSView, _cmd: Sel) -> *mut AnyObject {
        // SAFETY: Called by AppKit on the main thread on a live `GPUIView`.
        unsafe {
            if let Some(window) = this.window()
                && let Some(content_view) = window.contentView()
                && !ptr::eq(
                    (this as *const NSView).cast::<AnyObject>(),
                    (&*content_view as *const NSView).cast::<AnyObject>(),
                )
            {
                let class_name =
                    object_getClassName((&*content_view as *const NSView).cast::<AnyObject>());
                if !class_name.is_null()
                    && CStr::from_ptr(class_name as *const c_char)
                        .to_bytes()
                        .starts_with(ACCESSKIT_PREFIX)
                {
                    let focused: *mut AnyObject =
                        msg_send![&*content_view, accessibilityFocusedUIElement];
                    if !focused.is_null() {
                        return focused;
                    }
                }
            }
            msg_send![super(this, class!(NSView)), accessibilityFocusedUIElement]
        }
    }
}
