//! Hot keys on X11: keys grabbed on the root window, over a connection of
//! their own. A thread waits for the presses, asleep until one comes.
//!
//! On a Wayland desktop XWayland takes the grab but only hears keys while an
//! X11 window has the keyboard, so there none is claimed.

use {
    moonframe_core::Chord,
    std::{
        collections::HashMap,
        sync::{Arc, Mutex, OnceLock, PoisonError},
        thread,
    },
    x11rb::{
        connection::Connection as _,
        errors::ReplyError,
        protocol::{
            ErrorKind, Event,
            xproto::{ConnectionExt as _, GrabMode, ModMask},
        },
        rust_connection::RustConnection,
    },
};

/// A key and the modifiers held with it.
type Grab = (u8, u16);

struct Keys {
    x11: RustConnection,
    root: u32,
    /// What each grab was asked as.
    held: Mutex<HashMap<Grab, String>>,
}

/// Caps Lock and Num Lock, held or not: X11 tells such presses apart.
const LOCKS: [ModMask; 2] = [ModMask::LOCK, ModMask::M2];

static KEYS: OnceLock<Result<Arc<Keys>, String>> = OnceLock::new();

/// Keys the X server holds for the app, until dropped.
pub(super) struct Registered(Grab);

impl Drop for Registered {
    fn drop(&mut self) {
        let Some(Ok(keys)) = KEYS.get() else {
            return;
        };
        keys.held().remove(&self.0);
        keys.ungrab(self.0);
    }
}

/// Whether this desktop lets an app hold keys.
pub(super) fn possible() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    set("DISPLAY") && !set("WAYLAND_DISPLAY")
}

/// Grabs `chord` as `keys`: `None` when another app has it.
pub(super) fn register(keys: &str, chord: &Chord) -> Result<Option<Registered>, String> {
    let held = KEYS.get_or_init(connect).as_ref().map_err(Clone::clone)?;
    let (code, shifted) = held.code(&chord.key)?;
    let shift = if shifted {
        u16::from(ModMask::SHIFT)
    } else {
        0
    };
    let grab = (code, modifiers(chord) | shift);
    // The server grants this app its own keys again, written another way
    // (`?` for `shift-/`): whoever has them keeps them.
    if held.held().contains_key(&grab) {
        return Ok(None);
    }
    for locks in locks() {
        let asked = held
            .x11
            .grab_key(
                false,
                held.root,
                ModMask::from(grab.1 | locks),
                code,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )
            .map_err(|error| error.to_string())?;
        match asked.check() {
            Ok(()) => {},
            Err(ReplyError::X11Error(error)) if error.error_kind == ErrorKind::Access => {
                held.ungrab(grab);
                return Ok(None);
            },
            Err(error) => {
                held.ungrab(grab);
                return Err(format!("the X server refused it: {error}"));
            },
        }
    }
    held.held().insert(grab, keys.to_owned());
    Ok(Some(Registered(grab)))
}

fn connect() -> Result<Arc<Keys>, String> {
    let (x11, screen) =
        x11rb::connect(None).map_err(|error| format!("cannot reach the X server: {error}"))?;
    let root = x11.setup().roots.get(screen).ok_or("no screen")?.root;
    let keys = Arc::new(Keys {
        x11,
        root,
        held: Mutex::default(),
    });
    let heard = Arc::clone(&keys);
    thread::Builder::new()
        .name("hotkeys".to_owned())
        .spawn(move || heard.listen())
        .map_err(|error| error.to_string())?;
    Ok(keys)
}

impl Keys {
    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<Grab, String>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn listen(&self) {
        // A key held down comes as a release and a press at one time, again
        // and again: only the first press counts.
        let mut released = None;
        loop {
            match self.x11.wait_for_event() {
                Ok(Event::KeyRelease(key)) => released = Some((key.detail, key.time)),
                Ok(Event::KeyPress(key)) => {
                    if released == Some((key.detail, key.time)) {
                        continue;
                    }
                    let locks = LOCKS.iter().fold(0, |all, lock| all | u16::from(*lock));
                    let grab = (key.detail, u16::from(key.state) & MODIFIERS & !locks);
                    if let Some(keys) = self.held().get(&grab) {
                        super::heard(keys);
                    }
                },
                Ok(_) => {},
                Err(error) => {
                    tracing::warn!("shortcuts: lost the X server: {error}");
                    return;
                },
            }
        }
    }

    fn ungrab(&self, (code, modifiers): Grab) {
        for locks in locks() {
            let _ = self
                .x11
                .ungrab_key(code, self.root, ModMask::from(modifiers | locks));
        }
        let _ = self.x11.flush();
    }

    /// The key that types `name` on this keyboard, and whether it takes Shift.
    fn code(&self, name: &str) -> Result<(u8, bool), String> {
        let missing = || format!("`{name}` is not a key on this keyboard");
        let wanted = symbol(name).ok_or_else(missing)?;
        let setup = self.x11.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = self
            .x11
            .get_keyboard_mapping(first, last - first + 1)
            .map_err(|error| error.to_string())?
            .reply()
            .map_err(|error| error.to_string())?;
        let each = usize::from(map.keysyms_per_keycode).max(1);
        typing(wanted, &map.keysyms, each)
            .and_then(|(at, shifted)| Some((first.checked_add(u8::try_from(at).ok()?)?, shifted)))
            .ok_or_else(missing)
    }
}

/// The key that types `wanted`, of a keyboard with `each` symbols a key, and
/// whether with Shift, as a digit is on a French one. A key's first symbol is
/// what it types alone, the second with Shift.
fn typing(wanted: u32, keyboard: &[u32], each: usize) -> Option<(usize, bool)> {
    [false, true].into_iter().find_map(|shifted| {
        let at = keyboard
            .chunks(each)
            .position(|key| key.get(usize::from(shifted)) == Some(&wanted))?;
        Some((at, shifted))
    })
}

/// Every mix of [`LOCKS`].
fn locks() -> [u16; 4] {
    let [caps, num] = LOCKS.map(u16::from);
    [0, caps, num, caps | num]
}

/// The modifiers a press is told apart by; the rest are pointer buttons.
const MODIFIERS: u16 = 0xff;

fn modifiers(chord: &Chord) -> u16 {
    [
        (chord.shift, ModMask::SHIFT),
        (chord.ctrl, ModMask::CONTROL),
        (chord.alt, ModMask::M1),
        (chord.cmd, ModMask::M4),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(0, |all, (_, mask)| all | u16::from(mask))
}

/// The X11 symbol of GPUI's `name` for a key.
fn symbol(name: &str) -> Option<u32> {
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&number).then(|| 0xffbd + number);
    }
    Some(match name {
        "escape" => 0xff1b,
        "enter" => 0xff0d,
        "tab" => 0xff09,
        "space" => 0x20,
        "backspace" => 0xff08,
        "delete" => 0xffff,
        "insert" => 0xff63,
        "up" => 0xff52,
        "down" => 0xff54,
        "left" => 0xff51,
        "right" => 0xff53,
        "home" => 0xff50,
        "end" => 0xff57,
        "pageup" => 0xff55,
        "pagedown" => 0xff56,
        _ => {
            let mut letters = name.chars();
            let letter = letters.next().filter(|_| letters.next().is_none())?;
            // Latin-1's symbols are its characters.
            letter.is_ascii_graphic().then_some(u32::from(letter))?
        },
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_x11s_symbols() {
        assert_eq!(symbol("space"), Some(0x20));
        assert_eq!(symbol("k"), Some(0x6b));
        assert_eq!(symbol("f"), Some(0x66));
        assert_eq!(symbol("f1"), Some(0xffbe));
        assert_eq!(symbol("f25"), None);
        assert_eq!(symbol("nonsense"), None);
    }

    #[test]
    fn a_key_that_takes_shift_is_found_with_it() {
        let [and, one, slash, question] = ['&', '1', '/', '?'].map(u32::from);
        // A French keyboard's 1 is over &.
        assert_eq!(
            typing(one, &[and, one, slash, question], 2),
            Some((0, true))
        );
        // One a key types alone comes first.
        assert_eq!(typing(one, &[and, one, one, 0], 2), Some((1, false)));
        assert_eq!(
            typing(question, &[one, 0, slash, question], 2),
            Some((1, true))
        );
        assert_eq!(typing(question, &[one, slash], 1), None);
    }

    /// Needs an X server, whose keyboard is a US one as they start.
    #[test]
    #[ignore = "needs an X server"]
    fn keys_written_another_way_stay_with_their_owner() {
        let claim = |keys: &str| register(keys, &Chord::parse(keys).unwrap()).unwrap();
        let first = claim("ctrl-alt-shift-/");
        assert!(first.is_some());
        assert!(claim("ctrl-alt-?").is_none());
        let owner = |keys: &Keys| keys.held().values().cloned().collect::<Vec<_>>();
        let keys = KEYS.get().unwrap().as_ref().unwrap();
        assert_eq!(owner(keys), ["ctrl-alt-shift-/"]);
        drop(first);
        assert!(claim("ctrl-alt-?").is_some());
    }

    #[test]
    fn modifiers_are_x11s() {
        let chord = Chord::parse("ctrl-alt-k").unwrap();
        assert_eq!(modifiers(&chord), 0b1100);
        assert_eq!(locks().len(), 4);
    }
}
