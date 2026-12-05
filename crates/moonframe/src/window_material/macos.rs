//! The material as an `NSVisualEffectView`, added to the window's content
//! view under GPUI's own, as GPUI adds its blur: GPUI's view draws over it
//! and shows it wherever nothing is painted.

#![allow(unsafe_code, reason = "AppKit through objc2; see the SAFETY notes")]

use {
    gpui_kit::Window,
    moonframe_core::Material,
    objc2::{MainThreadMarker, MainThreadOnly as _, rc::Retained},
    objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameAqua,
        NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions, NSView, NSVisualEffectBlendingMode,
        NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowOrderingMode,
    },
    raw_window_handle::RawWindowHandle,
};

pub(super) fn attach(window: &Window, material: Material) -> Option<Retained<NSVisualEffectView>> {
    let main = MainThreadMarker::new()?;
    // Window has an inherent `window_handle` of its own.
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the handle holds the window's live view, read on the main
    // thread, where this runs.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let content = view.window()?.contentView()?;
    let backdrop =
        NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(main), content.bounds());
    backdrop.setMaterial(match material {
        Material::Sidebar => NSVisualEffectMaterial::Sidebar,
    });
    backdrop.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    // Greyed while another window is in front, as a sidebar is.
    backdrop.setState(NSVisualEffectState::FollowsWindowActiveState);
    backdrop.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    content.addSubview_positioned_relativeTo(&backdrop, NSWindowOrderingMode::Below, None);
    Some(backdrop)
}

/// The app's look, not the system's: the app may be dark on a light
/// system.
pub(super) fn appearance(backdrop: &NSVisualEffectView, dark: bool) {
    // SAFETY: AppKit's own appearance names.
    let name = unsafe {
        if dark {
            NSAppearanceNameDarkAqua
        } else {
            NSAppearanceNameAqua
        }
    };
    backdrop.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
}
