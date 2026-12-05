//! An item that takes drops (`drop`): its menu bar window, registered for
//! files and text, hands the drag to a delegate of the mod's, as
//! `NSWindow` does when none of its views takes it. The delegate reads the
//! drag's pasteboard and hands what it carried to `status_item::drop`.

use {
    moonframe_core::{Data, MAX_DROPPED},
    objc2::{
        DefinedClass as _, MainThreadMarker, MainThreadOnly as _, define_class, msg_send,
        rc::Retained,
        runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject},
    },
    objc2_app_kit::{
        NSDragOperation, NSDraggingInfo, NSPasteboard, NSPasteboardTypeFileURL,
        NSPasteboardTypeHTML, NSPasteboardTypeString, NSStatusItem, NSWindowDelegate,
    },
    objc2_foundation::{NSArray, NSURL},
    std::{cell::RefCell, collections::BTreeMap},
};

thread_local! {
    /// The drop delegate of each mod's item that takes drops: a window
    /// holds its delegate weakly.
    static DROPS: RefCell<BTreeMap<String, Retained<Dropping>>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// Forgets the mod `owner`'s drop delegate, its item gone.
pub(super) fn forget(owner: &str) {
    DROPS.with_borrow_mut(|drops| drops.remove(owner));
}

/// Lets `item` take files and text dropped on it, telling the mod `owner`
/// `drop`; or no longer, without one.
#[allow(unsafe_code, reason = "AppKit's pasteboard type names; see SAFETY")]
pub(super) fn takes_drops(
    item: &NSStatusItem,
    owner: &str,
    drop: Option<Data>,
    main: MainThreadMarker,
) {
    let Some(window) = item.button(main).and_then(|button| button.window()) else {
        return;
    };
    match drop {
        Some(msg) => {
            let dropping = Dropping::new(owner.to_owned(), msg, main);
            // SAFETY: AppKit's own pasteboard type names.
            let types = unsafe {
                NSArray::from_slice(&[
                    NSPasteboardTypeFileURL,
                    NSPasteboardTypeString,
                    NSPasteboardTypeHTML,
                ])
            };
            window.registerForDraggedTypes(&types);
            window.setDelegate(Some(ProtocolObject::from_ref(&*dropping)));
            DROPS.with_borrow_mut(|drops| drops.insert(owner.to_owned(), dropping));
        },
        None => {
            if DROPS.with_borrow_mut(|drops| drops.remove(owner)).is_some() {
                window.unregisterDraggedTypes();
                window.setDelegate(None);
            }
        },
    }
}

/// What was dropped, read from the drag's pasteboard: the first
/// [`MAX_DROPPED`] files' paths, else (none being files) its text and HTML.
#[allow(unsafe_code, reason = "AppKit's pasteboard type names; see SAFETY")]
fn read_drop(pasteboard: &NSPasteboard) -> (Vec<String>, Option<String>, Option<String>) {
    let items = pasteboard.pasteboardItems().unwrap_or_default();
    // SAFETY: AppKit's own pasteboard type names.
    let (file, string, html) = unsafe {
        (
            NSPasteboardTypeFileURL,
            NSPasteboardTypeString,
            NSPasteboardTypeHTML,
        )
    };
    let files: Vec<String> = items
        .iter()
        .filter_map(|item| item.stringForType(file))
        .filter_map(|url| NSURL::URLWithString(&url))
        .filter_map(|url| url.path())
        .map(|path| path.to_string())
        .take(MAX_DROPPED)
        .collect();
    if !files.is_empty() {
        return (files, None, None);
    }
    // Bytes, and no more of them than a mod is handed: the drag's source
    // says how much it offers.
    let text = |kind| {
        let data = items.iter().find_map(|item| item.dataForType(kind))?;
        // SAFETY: the pasteboard's own copy, which nothing changes as it is read.
        Some(super::super::drop::text_of(unsafe {
            data.as_bytes_unchecked()
        }))
    };
    (files, text(string), text(html))
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the delegate
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = objc2::MainThreadOnly]
    #[name = "MoonframeStatusItemDrop"]
    #[ivars = (String, Data)]
    struct Dropping;

    unsafe impl NSObjectProtocol for Dropping {}

    unsafe impl NSWindowDelegate for Dropping {}

    impl Dropping {
        /// Files or text came over the item: it would copy them.
        #[unsafe(method(draggingEntered:))]
        fn entered(&self, _: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingUpdated:))]
        fn updated(&self, _: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            NSDragOperation::Copy
        }

        /// They were dropped on it: its mod hears what they were.
        #[unsafe(method(performDragOperation:))]
        fn perform(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> Bool {
            let (files, text, html) = read_drop(&sender.draggingPasteboard());
            let (owner, msg) = self.ivars();
            let paths: Vec<std::path::PathBuf> = files.iter().map(Into::into).collect();
            let Some(fields) = super::super::drop::dropped(files, text, html) else {
                return Bool::NO;
            };
            let (owner, msg) = (owner.clone(), moonframe_core::with_fields(msg, fields));
            // The files the user dropped are the mod's to show and hand
            // on, as those dropped on its window are: found on the disk off
            // this thread (a network drive can be slow), granted where the
            // message is delivered.
            let sent = std::thread::Builder::new()
                .name("status-item-drop".into())
                .spawn(move || {
                    let grant = crate::render::images::find_grants(&paths);
                    super::super::drop::dropped_on(owner, msg, grant);
                });
            Bool::new(sent.is_ok())
        }
    }
);

impl Dropping {
    /// The drop delegate of the mod `owner`'s item, telling it `msg`.
    #[allow(unsafe_code, reason = "NSObject's init; see SAFETY")]
    fn new(owner: String, msg: Data, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars((owner, msg));
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}
