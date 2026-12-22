//! Choose a fixed-width Nerd Font when installed, otherwise keep the
//! toolkit's installed, platform-specific monospace default.

use {
    gpui_kit::{App, SharedString, TextSystem},
    std::{
        sync::{Mutex, OnceLock},
        thread::{self, JoinHandle},
    },
};

/// The preferred fixed-width Nerd Font checked before scanning every installed family.
const PREFERRED_MONO: &str = "JetBrainsMono Nerd Font Mono";

/// Cached result of the Nerd Font lookup (`Some(family)` or `None` to use the fallback).
static RESOLVED: OnceLock<Option<String>> = OnceLock::new();

/// The font lookup under way, for the first window to take.
static LISTING: Mutex<Option<JoinHandle<Option<String>>>> = Mutex::new(None);

/// Starts looking up the preferred fixed-width Nerd Font on the side, for the
/// first window, while the toolkit starts up.
pub(crate) fn list_ahead(cx: &App) {
    moonframe_core::perf::startup::mark("gpui_app_ready");
    if RESOLVED.get().is_some() {
        return;
    }
    let text = cx.text_system().clone();
    let listing = thread::Builder::new()
        .name("list-fonts".to_owned())
        .spawn(move || detect_mono(&text));
    match listing {
        Ok(listing) => {
            *LISTING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(listing);
        },
        Err(error) => tracing::debug!("no thread to list fonts on: {error}"),
    }
}

pub(super) fn default_mono(cx: &App, fallback: &SharedString) -> SharedString {
    moonframe_core::perf::startup::mark("gpui_fonts_mono_start");
    let resolved = RESOLVED.get_or_init(|| {
        let listing = LISTING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        listing
            .and_then(|listing| listing.join().ok())
            .unwrap_or_else(|| detect_mono(cx.text_system()))
    });
    let chosen = resolved
        .as_ref()
        .map_or_else(|| fallback.clone(), |name| name.clone().into());
    moonframe_core::perf::startup::mark("gpui_fonts_mono_done");
    chosen
}

fn detect_mono(text: &TextSystem) -> Option<String> {
    #[cfg(target_os = "macos")]
    if has_family_macos(PREFERRED_MONO) {
        return Some(PREFERRED_MONO.to_owned());
    }
    let mut names = families(text);
    choose_mono_family(&mut names)
}

/// Checks whether a single CoreText font family is installed without
/// enumerating all installed families (~4 ms vs ~45 ms with hundreds of fonts).
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "CoreText descriptor lookup; see SAFETY")]
fn has_family_macos(target: &str) -> bool {
    use {
        objc2::rc::Retained,
        objc2_foundation::NSString,
        std::{ffi::c_void, ptr},
    };
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        static kCTFontFamilyNameAttribute: *const c_void;
        fn CTFontDescriptorCreateWithNameAndSize(name: *const NSString, size: f64)
        -> *const c_void;
        fn CTFontDescriptorCreateMatchingFontDescriptor(
            descriptor: *const c_void,
            mandatory_attributes: *const c_void,
        ) -> *const c_void;
        fn CTFontDescriptorCopyAttribute(
            descriptor: *const c_void,
            attribute: *const c_void,
        ) -> *mut NSString;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    let query = NSString::from_str(target);
    // SAFETY: `query` is a valid NSString (toll-free bridged to CFStringRef)
    // and CoreText descriptor functions are thread-safe. Every returned
    // Create/Copy object is released before returning.
    unsafe {
        let desc = CTFontDescriptorCreateWithNameAndSize(Retained::as_ptr(&query), 0.0);
        if desc.is_null() {
            return false;
        }
        let matched = CTFontDescriptorCreateMatchingFontDescriptor(desc, ptr::null());
        CFRelease(desc);
        if matched.is_null() {
            return false;
        }
        let family = Retained::from_raw(CTFontDescriptorCopyAttribute(
            matched,
            kCTFontFamilyNameAttribute,
        ));
        CFRelease(matched);
        family.is_some_and(|name| name.to_string() == target)
    }
}

/// The installed font families. GPUI's list weeds out duplicate faces, which
/// on a Mac with many fonts takes the better part of a second, under a lock
/// its toolkit is holding for its own list at launch; the family names alone
/// take a tenth of that.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "one CoreText call; see SAFETY")]
fn families(text: &TextSystem) -> Vec<String> {
    use {
        objc2::rc::Retained,
        objc2_foundation::{NSArray, NSString},
    };
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerCopyAvailableFontFamilyNames() -> *mut NSArray<NSString>;
    }
    // SAFETY: the function takes nothing and may be called from any thread.
    // It returns a CFArray of CFStrings, toll-free bridged to these types,
    // which by the Create Rule is ours to release, as `Retained` does.
    let names = unsafe { Retained::from_raw(CTFontManagerCopyAvailableFontFamilyNames()) };
    match names {
        Some(names) => names.iter().map(|name| name.to_string()).collect(),
        None => text.all_font_names(),
    }
}

#[cfg(not(target_os = "macos"))]
fn families(text: &TextSystem) -> Vec<String> {
    text.all_font_names()
}

fn choose_mono_family(families: &mut [String]) -> Option<String> {
    // Font enumeration order varies by platform. Prefer JetBrains Mono,
    // then another patched, fixed-width family (not the symbols-only font).
    families.sort();
    families
        .iter()
        .find(|name| name.as_str() == PREFERRED_MONO)
        .or_else(|| {
            families
                .iter()
                .find(|name| name.ends_with(" Nerd Font Mono") && !name.starts_with("Symbols "))
        })
        .cloned()
}

#[cfg(test)]
fn choose_mono(families: &mut [String], fallback: &SharedString) -> SharedString {
    choose_mono_family(families).map_or_else(|| fallback.clone(), SharedString::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choose(installed: &[&str], fallback: &'static str) -> SharedString {
        let mut families: Vec<String> = installed.iter().map(|name| (*name).to_owned()).collect();
        choose_mono(&mut families, &fallback.into())
    }

    #[test]
    fn keeps_platform_monospace_without_a_patched_text_font() {
        // Symbols are a glyph fallback, not a primary text face. In
        // particular, a stock Mac must continue to use Menlo.
        for family in ["Menlo", "DejaVu Sans Mono", "Consolas"] {
            assert_eq!(
                choose(&[family, "Symbols Nerd Font Mono", "Noto Sans"], family).as_ref(),
                family
            );
        }
    }

    #[test]
    fn prefers_jetbrains_nerd_mono_on_every_platform() {
        let installed = [
            "FiraCode Nerd Font Mono",
            "Menlo",
            "JetBrainsMono Nerd Font Propo",
            "JetBrainsMono Nerd Font Mono",
        ];
        for fallback in ["Menlo", "DejaVu Sans Mono", "Consolas"] {
            assert_eq!(
                choose(&installed, fallback).as_ref(),
                "JetBrainsMono Nerd Font Mono"
            );
        }
    }

    #[test]
    fn another_nerd_mono_is_stable_across_font_enumeration_orders() {
        let mut installed = [
            "Symbols Nerd Font Mono",
            "JetBrainsMono Nerd Font Propo",
            "Hack Nerd Font Mono",
            "FiraCode Nerd Font Mono",
        ];
        assert_eq!(
            choose(&installed, "Menlo").as_ref(),
            "FiraCode Nerd Font Mono"
        );
        installed.reverse();
        assert_eq!(
            choose(&installed, "Menlo").as_ref(),
            "FiraCode Nerd Font Mono"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_single_family_lookup_distinguishes_installed_from_missing() {
        assert!(has_family_macos("Menlo"));
        assert!(!has_family_macos("DefinitelyNotInstalled Nerd Font Mono"));
    }
}
