//! `app:privacy`: whether the app is allowed what a pane of System
//! Settings' Privacy & Security guards, read without asking unless the mod
//! says `prompt`, and opening System Settings at that pane. macOS only:
//! elsewhere nothing is guarded this way, so nothing is allowed by it and
//! nothing opens.

use {
    crate::app::MoonframeApp,
    gpui_kit::{AppContext as _, Context},
    moonframe_core::{PrivacyPane, PrivacyRequest},
};

impl MoonframeApp {
    /// Does what the mod `from` asked with `app:privacy`.
    pub(crate) fn privacy_request(
        &mut self,
        from: &str,
        request: PrivacyRequest,
        cx: &mut Context<Self>,
    ) {
        match request {
            // Off the window's thread: with `prompt`, macOS may wait for the
            // user to answer its dialog.
            PrivacyRequest::Check {
                pane,
                prompt,
                reply,
            } => {
                let from = from.to_owned();
                cx.spawn(async move |this, cx| {
                    let allowed = cx
                        .background_spawn(async move { allowed(pane, prompt) })
                        .await;
                    let answer = PrivacyRequest::answer(pane, &reply, allowed);
                    let _ = this.update(cx, |app, cx| app.deliver(&from, answer, cx));
                })
                .detach();
            },
            // Brings System Settings forward, so held to `app:open`'s pace.
            PrivacyRequest::Open(_) if !self.may_open() => {
                tracing::warn!("{from}: `app:privacy` asked to open too often; not opened");
            },
            PrivacyRequest::Open(pane) => {
                if let Err(problem) = open(pane) {
                    tracing::warn!("{from}: `app:privacy`: {problem}");
                }
            },
        }
    }
}

/// Whether the app is allowed what `pane` guards; with `prompt`, macOS asks
/// the user (once allowed, the app may need opening again).
fn allowed(pane: PrivacyPane, prompt: bool) -> bool {
    match pane {
        PrivacyPane::Accessibility => crate::front_selection::trusted(prompt),
        PrivacyPane::ScreenRecording => screen_recording(prompt),
    }
}

/// System Settings' address for `pane`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn address(pane: PrivacyPane) -> &'static str {
    match pane {
        PrivacyPane::Accessibility => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        },
        PrivacyPane::ScreenRecording => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        },
    }
}

#[cfg(target_os = "macos")]
fn screen_recording(prompt: bool) -> bool {
    use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
    if prompt {
        CGRequestScreenCaptureAccess()
    } else {
        CGPreflightScreenCaptureAccess()
    }
}

#[cfg(not(target_os = "macos"))]
fn screen_recording(_: bool) -> bool {
    false
}

/// Opens System Settings at `pane`: only the app's own addresses, never one
/// a mod wrote.
#[cfg(target_os = "macos")]
fn open(pane: PrivacyPane) -> Result<(), String> {
    use {
        objc2_app_kit::NSWorkspace,
        objc2_foundation::{NSString, NSURL},
    };
    let url = NSURL::URLWithString(&NSString::from_str(address(pane)))
        .ok_or("not an address macOS reads")?;
    if NSWorkspace::sharedWorkspace().openURL(&url) {
        Ok(())
    } else {
        Err("System Settings did not open".to_owned())
    }
}

#[cfg(not(target_os = "macos"))]
fn open(_: PrivacyPane) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pane_opens_at_its_own_privacy_settings() {
        for pane in [PrivacyPane::Accessibility, PrivacyPane::ScreenRecording] {
            let address = address(pane);
            assert!(
                address.starts_with(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_"
                ),
                "{address}"
            );
        }
        assert!(address(PrivacyPane::ScreenRecording).ends_with("Privacy_ScreenCapture"));
        assert!(address(PrivacyPane::Accessibility).ends_with("Privacy_Accessibility"));
    }
}
