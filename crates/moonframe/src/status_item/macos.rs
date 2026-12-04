//! Menu bar items with AppKit: an `NSStatusItem` per mod, its menu's lines
//! calling one shared target. Each line carries what it sends (its
//! represented object), so a menu still open while the mod replaces it
//! sends what it showed. An item with a `drop` message takes files and
//! text dropped on it: its menu bar window, registered for them, hands
//! the drag to a delegate of the mod's, as `NSWindow` does when none of
//! its views takes it.

use {
    super::{Icon, Line, Look},
    moonframe_core::{Chord, Data, MAX_DROPPED},
    objc2::{
        AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly as _, define_class,
        msg_send,
        rc::Retained,
        runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject},
        sel,
    },
    objc2_app_kit::{
        NSCellImagePosition, NSControlStateValueOff, NSControlStateValueOn, NSDragOperation,
        NSDraggingInfo, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSPasteboard,
        NSPasteboardTypeFileURL, NSPasteboardTypeHTML, NSPasteboardTypeString, NSStatusBar,
        NSStatusItem, NSVariableStatusItemLength, NSWindow, NSWindowDelegate,
    },
    objc2_foundation::{NSArray, NSData, NSPoint, NSSize, NSString, NSURL},
    std::{cell::RefCell, collections::BTreeMap},
};

/// How tall an icon stands in the menu bar, in points.
const ICON_HEIGHT: f64 = 18.0;

thread_local! {
    /// Each mod's item.
    static ITEMS: RefCell<BTreeMap<String, Retained<NSStatusItem>>> =
        const { RefCell::new(BTreeMap::new()) };
    static TARGET: RefCell<Option<Retained<Target>>> = const { RefCell::new(None) };
    /// The drop delegate of each mod's item that takes drops: a window
    /// holds its delegate weakly.
    static DROPS: RefCell<BTreeMap<String, Retained<Dropping>>> =
        const { RefCell::new(BTreeMap::new()) };
}

fn main_thread() -> Result<MainThreadMarker, String> {
    MainThreadMarker::new()
        .ok_or_else(|| "the menu bar is changed from the main thread only".to_owned())
}

pub(super) fn show(owner: &str, look: Look) -> Result<(), String> {
    let main = main_thread()?;
    let image = look
        .icon
        .as_ref()
        .map(|icon| image(icon, look.template))
        .transpose()?;
    let item = ITEMS.with_borrow(|items| items.get(owner).cloned());
    let item = item.unwrap_or_else(|| {
        NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength)
    });
    if let Some(button) = item.button(main) {
        button.setImage(image.as_deref());
        button.setTitle(&NSString::from_str(look.title.as_deref().unwrap_or("")));
        button.setImagePosition(if look.title.is_some() {
            NSCellImagePosition::ImageLeft
        } else {
            NSCellImagePosition::ImageOnly
        });
        button.setToolTip(look.tooltip.as_deref().map(NSString::from_str).as_deref());
    }
    let menu = (!look.menu.is_empty()).then(|| menu(&look.menu, main));
    item.setMenu(menu.as_deref());
    takes_drops(&item, owner, look.drop, main);
    ITEMS.with_borrow_mut(|items| items.insert(owner.to_owned(), item));
    Ok(())
}

/// Lets `item` take files and text dropped on it, telling the mod `owner`
/// `drop`; or no longer, without one.
#[allow(unsafe_code, reason = "AppKit's pasteboard type names; see SAFETY")]
fn takes_drops(item: &NSStatusItem, owner: &str, drop: Option<Data>, main: MainThreadMarker) {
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
        Some(super::text_of(unsafe { data.as_bytes_unchecked() }))
    };
    (files, text(string), text(html))
}

pub(super) fn popup(owner: &str, lines: Vec<Line>) -> Result<(), String> {
    let main = main_thread()?;
    let item = ITEMS
        .with_borrow(|items| items.get(owner).cloned())
        .ok_or("`popup` needs the mod's item shown first")?;
    let button = item
        .button(main)
        .ok_or("the item has no button to drop a menu from")?;
    let below = NSPoint::new(0.0, button.bounds().size.height + 4.0);
    // Tracks the menu until the user picks a line or closes it.
    menu(&lines, main).popUpMenuPositioningItem_atLocation_inView(None, below, Some(&button));
    Ok(())
}

pub(super) fn remove(owner: &str) {
    DROPS.with_borrow_mut(|drops| drops.remove(owner));
    let removed = ITEMS.with_borrow_mut(|items| items.remove(owner));
    if let Some(removed) = removed {
        NSStatusBar::systemStatusBar().removeStatusItem(&removed);
    }
}

pub(super) fn owners() -> Vec<String> {
    ITEMS.with_borrow(|items| items.keys().cloned().collect())
}

/// The menu bar window the mod `owner`'s item is drawn in: where a click on it
/// lands, and where its icon is on the screen.
pub(super) fn window(owner: &str) -> Option<Retained<NSWindow>> {
    let item = ITEMS.with_borrow(|items| items.get(owner).cloned())?;
    item.button(MainThreadMarker::new()?)?.window()
}

/// The icon as AppKit draws it, standing [`ICON_HEIGHT`] tall.
fn image(icon: &Icon, template: bool) -> Result<Retained<NSImage>, String> {
    let image = match icon {
        Icon::Symbol(name) => NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(name),
            None,
        )
        .ok_or_else(|| format!("no system symbol `{name}`"))?,
        Icon::Image(bytes) => {
            let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))
                .ok_or("not an image AppKit reads")?;
            let size = image.size();
            if size.height > 0.0 {
                image.setSize(NSSize::new(
                    size.width * ICON_HEIGHT / size.height,
                    ICON_HEIGHT,
                ));
            }
            image
        },
    };
    image.setTemplate(template);
    Ok(image)
}

/// The menu for `lines`.
#[allow(
    unsafe_code,
    reason = "AppKit's menu item initializer, target and object; see SAFETY"
)]
fn menu(lines: &[Line], main: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(main);
    menu.setAutoenablesItems(false);
    let target = target(main);
    for line in lines {
        let Line::Item {
            label,
            action,
            enabled,
            checked,
            shortcut,
        } = line
        else {
            menu.addItem(&NSMenuItem::separatorItem(main));
            continue;
        };
        let (key, modifiers) = shortcut.as_ref().map_or_else(
            || (String::new(), NSEventModifierFlags::empty()),
            key_equivalent,
        );
        // SAFETY: a fresh item, on the main thread; the action names the
        // target's own method, which takes the item as its sender.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(main),
                &NSString::from_str(label),
                action.as_ref().map(|_| sel!(clicked:)),
                &NSString::from_str(&key),
            )
        };
        item.setKeyEquivalentModifierMask(modifiers);
        item.setEnabled(*enabled && action.is_some());
        item.setState(if *checked {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        if let Some((to, msg)) = action {
            // SAFETY: the target lives as long as the app (`TARGET`), and
            // a menu item holds its target weakly. The object is only ever
            // read back as an `Action`, by the target.
            unsafe {
                item.setTarget(Some(&target));
                item.setRepresentedObject(Some(&Action::new(to.clone(), msg.clone())));
            }
        }
        menu.addItem(&item);
    }
    menu
}

/// What AppKit shows for `chord`: the key's character, and its modifiers.
fn key_equivalent(chord: &Chord) -> (String, NSEventModifierFlags) {
    let function = |code: u32| char::from_u32(code).map(String::from).unwrap_or_default();
    let key = match chord.key.as_str() {
        "space" => " ".to_owned(),
        "enter" => "\r".to_owned(),
        "tab" => "\t".to_owned(),
        "escape" => "\u{1b}".to_owned(),
        "backspace" => "\u{8}".to_owned(),
        "delete" => function(0xF728),
        "insert" => function(0xF727),
        "up" => function(0xF700),
        "down" => function(0xF701),
        "left" => function(0xF702),
        "right" => function(0xF703),
        "home" => function(0xF729),
        "end" => function(0xF72B),
        "pageup" => function(0xF72C),
        "pagedown" => function(0xF72D),
        key => match key.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
            Some(number) => function(0xF704 + number - 1),
            None => key.to_owned(),
        },
    };
    let mut modifiers = NSEventModifierFlags::empty();
    for (on, flag) in [
        (chord.ctrl, NSEventModifierFlags::Control),
        (chord.alt, NSEventModifierFlags::Option),
        (chord.shift, NSEventModifierFlags::Shift),
        (chord.cmd || chord.secondary, NSEventModifierFlags::Command),
    ] {
        if on {
            modifiers |= flag;
        }
    }
    (key, modifiers)
}

fn target(main: MainThreadMarker) -> Retained<Target> {
    TARGET.with_borrow_mut(|target| target.get_or_insert_with(|| Target::new(main)).clone())
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the target
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = objc2::MainThreadOnly]
    #[name = "MoonframeStatusItemTarget"]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        /// A line was picked: sends what it carries.
        #[unsafe(method(clicked:))]
        fn clicked(&self, sender: &NSMenuItem) {
            let object = sender.representedObject();
            let action = object
                .as_deref()
                .and_then(|object| object.downcast_ref::<Action>());
            if let Some(action) = action {
                let (to, msg) = action.ivars();
                super::clicked(to.clone(), msg.clone());
            }
        }
    }
);

impl Target {
    #[allow(unsafe_code, reason = "NSObject's init; see SAFETY")]
    fn new(main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(());
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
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
            let Some(fields) = super::dropped(files, text, html) else {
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
                    super::dropped_on(owner, msg, grant);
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

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the action
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "MoonframeStatusItemAction"]
    #[ivars = (String, Data)]
    struct Action;

    unsafe impl NSObjectProtocol for Action {}
);

impl Action {
    /// What a line sends: `msg` for the mod `to`.
    #[allow(unsafe_code, reason = "NSObject's init; see SAFETY")]
    fn new(to: String, msg: Data) -> Retained<Self> {
        let this = Self::alloc().set_ivars((to, msg));
        // SAFETY: NSObject's `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_shows_as_appkit_writes_it() {
        let chord = |name: &str| Chord::parse(name).unwrap_or_else(|problem| panic!("{problem}"));
        let (key, modifiers) = key_equivalent(&chord("ctrl-shift-space"));
        assert_eq!(key, " ");
        assert_eq!(
            modifiers,
            NSEventModifierFlags::Control | NSEventModifierFlags::Shift
        );
        let (key, modifiers) = key_equivalent(&chord("secondary-k"));
        assert_eq!(
            (key.as_str(), modifiers),
            ("k", NSEventModifierFlags::Command)
        );
        assert_eq!(key_equivalent(&chord("f5")).0, "\u{F708}");
        // A named key is the one character AppKit has for it.
        assert_eq!(key_equivalent(&chord("ctrl-insert")).0, "\u{F727}");
        assert_eq!(key_equivalent(&chord("ctrl-delete")).0, "\u{F728}");
        assert_eq!(key_equivalent(&chord("ctrl-backspace")).0, "\u{8}");
    }

    #[test]
    fn a_line_carries_what_it_sends() {
        let action = Action::new("capture".to_owned(), Data::from("go"));
        let object: &objc2::runtime::AnyObject = &action;
        let (to, msg) = object
            .downcast_ref::<Action>()
            .map(|action| action.ivars().clone())
            .unwrap_or_default();
        assert_eq!((to.as_str(), msg), ("capture", Data::from("go")));
    }
}
