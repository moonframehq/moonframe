//! Copy a live invitation on the native UI thread. Never fall back to a
//! history-enabled write if the platform rejects a private one.
use gpui_kit::App;

#[cfg(target_os = "macos")]
pub(super) fn write(_: &mut App, text: &str) -> bool {
    put(&objc2_app_kit::NSPasteboard::generalPasteboard(), text)
}

#[cfg(target_os = "macos")]
fn put(board: &objc2_app_kit::NSPasteboard, text: &str) -> bool {
    use {
        objc2::runtime::ProtocolObject,
        objc2_app_kit::{NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardWriting},
        objc2_foundation::{NSArray, NSString},
    };
    let item = NSPasteboardItem::new();
    for (kind, value) in [
        ("public.utf8-plain-text", text),
        ("org.nspasteboard.ConcealedType", ""),
        ("org.nspasteboard.TransientType", ""),
    ] {
        if !item.setString_forType(&NSString::from_str(value), &NSString::from_str(kind)) {
            return false;
        }
    }
    let item = ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item);
    board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    board.writeObjects(&NSArray::from_retained_slice(&[item]))
}

#[cfg(windows)]
pub(super) fn write(_: &mut App, text: &str) -> bool {
    use windows::{
        ApplicationModel::DataTransfer::{Clipboard, ClipboardContentOptions, DataPackage},
        core::HSTRING,
    };
    let put = || -> windows::core::Result<bool> {
        let options = ClipboardContentOptions::new()?;
        options.SetIsRoamable(false)?;
        options.SetIsAllowedInHistory(false)?;
        let item = DataPackage::new()?;
        item.SetText(&HSTRING::from(text))?;
        Clipboard::SetContentWithOptions(&item, &options)
    };
    put().unwrap_or(false)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn write(cx: &mut App, text: &str) -> bool {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.to_owned()));
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .as_deref()
        == Some(text)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use {
        crate::signing_dialog::clipboard::put, objc2_app_kit::NSPasteboard,
        objc2_foundation::NSString,
    };

    #[test]
    fn invitations_are_marked_on_the_same_pasteboard_item() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        assert!(put(&board, "private invitation"));
        assert_eq!(
            board
                .stringForType(&NSString::from_str("public.utf8-plain-text"))
                .map(|s| s.to_string())
                .as_deref(),
            Some("private invitation")
        );
        for marker in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
        ] {
            assert!(board.dataForType(&NSString::from_str(marker)).is_some());
        }
        board.clearContents();
    }
}
