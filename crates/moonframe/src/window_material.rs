//! A mod window's `material`: what shows behind its layout wherever the
//! layout paints no background. macOS draws it with a visual effect view
//! under GPUI's; elsewhere the window keeps the theme's background.

#[cfg(target_os = "macos")]
mod macos;

use {gpui_kit::Window, moonframe_core::Material};

/// Whether this system draws `material`, so the window opens transparent.
pub(crate) fn drawn(material: Option<Material>) -> bool {
    cfg!(target_os = "macos") && material.is_some()
}

/// The material behind a window's layout, light or dark as the app is.
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "only macOS draws a material")
)]
pub(crate) struct Backdrop {
    #[cfg(target_os = "macos")]
    view: objc2::rc::Retained<objc2_app_kit::NSVisualEffectView>,
    dark: bool,
}

impl Backdrop {
    /// Puts `material` behind `window`'s layout, where [`drawn`] says it
    /// is, as dark as `dark` says.
    pub(crate) fn attach(window: &Window, material: Material, dark: bool) -> Option<Self> {
        #[cfg(target_os = "macos")]
        {
            let view = macos::attach(window, material)?;
            macos::appearance(&view, dark);
            Some(Self { view, dark })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, material, dark);
            None
        }
    }

    /// Follows the app as it turns light or dark.
    pub(crate) fn set_dark(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            #[cfg(target_os = "macos")]
            macos::appearance(&self.view, dark);
        }
    }
}
