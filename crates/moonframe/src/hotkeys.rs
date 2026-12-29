//! System-wide shortcuts mods claim (`app:hotkey`), kept app-wide: each
//! keys belongs to one mod, whatever their spelling (`secondary` is ⌘ on
//! macOS), and a press is queued for the app, which hands the claim's
//! `msg` to the front main window's mod; see `app::menu_bar`. macOS
//! registers them with Carbon's hot keys, Windows with `RegisterHotKey` and
//! X11 grabs them, none of which needs a permission; elsewhere, a Wayland
//! desktop included, a claim stands as `"unsupported"`. Which are claimed shows as
//! `app.hotkeys`: `{ ["ctrl-shift-space"] = "claimed" | "taken" |
//! "unsupported" | "asked" }`, `"taken"` when the system refused them because
//! another app holds them for itself alone. An app that shares them, and
//! the system's own shortcuts, go unreported. Windows and X11 answer on a
//! thread of their own ([`worker`]), so the window never waits for them:
//! `"asked"` until then.

#[cfg(all(feature = "hotkey", target_os = "macos"))]
#[path = "hotkeys/macos.rs"]
mod system;
#[cfg(all(feature = "hotkey", windows))]
#[path = "hotkeys/windows.rs"]
mod system;
#[cfg(all(feature = "hotkey", target_os = "linux"))]
#[path = "hotkeys/x11.rs"]
mod system;
#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
mod worker;

use {
    futures::channel::mpsc,
    moonframe_core::{Chord, Data},
    std::{cell::RefCell, collections::BTreeMap, sync::OnceLock},
};

/// How a claim stands with the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// The system has not answered yet.
    #[cfg_attr(
        not(all(feature = "hotkey", any(target_os = "linux", windows))),
        allow(dead_code)
    )]
    Asked,
    #[cfg_attr(
        not(all(
            feature = "hotkey",
            any(target_os = "linux", target_os = "macos", windows)
        )),
        allow(dead_code)
    )]
    Claimed,
    /// Another app holds them for itself alone: asking again tries again.
    #[cfg_attr(
        not(all(
            feature = "hotkey",
            any(target_os = "linux", target_os = "macos", windows)
        )),
        allow(dead_code)
    )]
    Taken,
    /// Not on this platform, or not on this keyboard.
    #[cfg_attr(all(feature = "hotkey", target_os = "macos"), allow(dead_code))]
    Unsupported,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::Claimed => "claimed",
            Self::Taken => "taken",
            Self::Unsupported => "unsupported",
        }
    }
}

/// A press, for the app to deliver: `msg` for the mod `to`.
pub(crate) struct Pressed {
    pub(crate) to: String,
    pub(crate) msg: Data,
}

struct Claim {
    owner: String,
    /// As the system takes it: [`canonical`].
    chord: Chord,
    to: String,
    msg: Data,
    state: State,
    /// The system's registration, which lasts until dropped.
    _registered: Option<Registered>,
}

#[cfg(all(feature = "hotkey", target_os = "macos"))]
type Registered = system::Registered;
#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
type Registered = worker::Registered;
#[cfg(not(all(
    feature = "hotkey",
    any(target_os = "linux", target_os = "macos", windows)
)))]
type Registered = ();

thread_local! {
    /// Every claim, by the keys as the mod wrote them.
    static CLAIMS: RefCell<BTreeMap<String, Claim>> = const { RefCell::new(BTreeMap::new()) };
}

/// A shortcut the host itself holds, which runs at the press rather than
/// through a mod's message: see [`hold`].
struct Held {
    keys: String,
    chord: Chord,
    run: fn(),
    /// Hears a later answer, which macOS has none of.
    #[cfg_attr(
        not(all(feature = "hotkey", any(target_os = "linux", windows))),
        allow(dead_code)
    )]
    stands: fn(&str, State),
    _registered: Option<Registered>,
}

thread_local! {
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
}

/// Holds `keys` for the app itself, for as long as it runs: a press runs
/// `run` at once, on the main thread. `stands` hears how the system took
/// them, now or once it answers. Any chord is taken, one a mod may not claim
/// included: the app chose it. No mod can claim it then, however it is spelt.
#[cfg_attr(not(feature = "launcher"), allow(dead_code))]
pub(crate) fn hold(
    keys: &str,
    chord: &Chord,
    run: fn(),
    stands: fn(&str, State),
) -> Result<(), String> {
    let chord = canonical(chord);
    let (state, registered) = register(keys, &chord)?;
    HELD.with_borrow_mut(|held| {
        held.push(Held {
            keys: keys.to_owned(),
            chord,
            run,
            stands,
            _registered: registered,
        });
    });
    if state != State::Asked {
        stands(keys, state);
    }
    Ok(())
}

/// Whether the host itself holds `chord`, as [`canonical`] has it.
fn is_held(chord: &Chord) -> bool {
    HELD.with_borrow(|held| held.iter().any(|held| held.chord == *chord))
}

static PRESSES: OnceLock<mpsc::UnboundedSender<Pressed>> = OnceLock::new();

/// Hears the presses of every claimed hotkey from now on.
pub(crate) fn listen() -> Option<mpsc::UnboundedReceiver<Pressed>> {
    let (sender, presses) = mpsc::unbounded();
    PRESSES.set(sender).ok()?;
    Some(presses)
}

/// What a thread of the system's shortcuts has to say.
#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
enum Heard {
    Pressed(String),
    /// How the claim registered as this number stands.
    Stands(u64, State),
}

#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
static HEARD: OnceLock<mpsc::UnboundedSender<Heard>> = OnceLock::new();

/// Takes the presses, and how claims stand, to the main thread from now on,
/// where the system tells another of them. macOS tells the main thread itself.
#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
pub(crate) fn serve(cx: &gpui_kit::App) {
    use futures::StreamExt as _;

    let (sender, mut heard) = mpsc::unbounded();
    if HEARD.set(sender).is_err() {
        return;
    }
    cx.spawn(async move |cx| {
        while let Some(heard) = heard.next().await {
            cx.update(|cx| match heard {
                Heard::Pressed(keys) => pressed(&keys),
                Heard::Stands(id, state) => {
                    if stands(id, state) {
                        crate::app::menu_bar::share_hotkeys(cx);
                    }
                },
            });
        }
    })
    .detach();
}

#[cfg(not(all(feature = "hotkey", any(target_os = "linux", windows))))]
pub(crate) fn serve(_: &gpui_kit::App) {}

/// `keys` were pressed, as the system tells a thread of its own.
#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
fn heard(keys: &str) {
    tell(Heard::Pressed(keys.to_owned()));
}

#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
fn tell(heard: Heard) {
    if let Some(sender) = HEARD.get() {
        let _ = sender.unbounded_send(heard);
    }
}

/// The system answered the registration `id`: whether a mod's claim changed.
/// One given back meanwhile is nobody's.
#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
fn stands(id: u64, state: State) -> bool {
    let is = |registered: &Option<Registered>| registered.as_ref().is_some_and(|it| it.id() == id);
    let own = HELD.with_borrow(|held| {
        held.iter()
            .find(|held| is(&held._registered))
            .map(|held| (held.keys.clone(), held.stands))
    });
    if let Some((keys, stands)) = own {
        stands(&keys, state);
        return false;
    }
    CLAIMS.with_borrow_mut(|claims| {
        let Some(claim) = claims.values_mut().find(|claim| is(&claim._registered)) else {
            return false;
        };
        claim.state = state;
        true
    })
}

/// The claim on `keys` was pressed.
#[cfg_attr(
    not(all(
        feature = "hotkey",
        any(target_os = "linux", target_os = "macos", windows)
    )),
    allow(dead_code)
)]
fn pressed(keys: &str) {
    let own = HELD.with_borrow(|held| {
        held.iter()
            .find(|held| held.keys == keys)
            .map(|held| held.run)
    });
    if let Some(run) = own {
        run();
        return;
    }
    let press = CLAIMS.with_borrow(|claims| {
        claims.get(keys).map(|claim| Pressed {
            to: claim.to.clone(),
            msg: claim.msg.clone(),
        })
    });
    if let (Some(press), Some(presses)) = (press, PRESSES.get()) {
        let _ = presses.unbounded_send(press);
    }
}

/// Claims `keys` for the mod `owner`: a press sends `msg` to `to`. Asking
/// again changes what it sends, and tries the system again when they
/// were [`State::Taken`]. Keys held here under another spelling, by the app,
/// another mod or this one, are refused; another app's stand as
/// [`State::Taken`].
pub(crate) fn claim(
    owner: &str,
    keys: &str,
    chord: Chord,
    to: String,
    msg: Data,
) -> Result<(), String> {
    claim_with(owner, keys, chord, to, msg, register)
}

fn claim_with(
    owner: &str,
    keys: &str,
    chord: Chord,
    to: String,
    msg: Data,
    register: impl FnOnce(&str, &Chord) -> Result<(State, Option<Registered>), String>,
) -> Result<(), String> {
    let chord = canonical(&chord);
    if is_held(&chord) {
        return Err(format!("`{keys}` is held already, by the app itself"));
    }
    CLAIMS.with_borrow_mut(|claims| {
        if let Some((held, other)) = claims
            .iter()
            .find(|(held, claim)| claim.chord == chord && (claim.owner != owner || *held != keys))
        {
            return Err(format!(
                "`{keys}` is held already, as `{held}` by {}",
                other.owner
            ));
        }
        if let Some(claim) = claims.get_mut(keys) {
            claim.to = to;
            claim.msg = msg;
            if claim.state == State::Taken {
                (claim.state, claim._registered) = register(keys, &claim.chord)?;
            }
            return Ok(());
        }
        let (state, registered) = register(keys, &chord)?;
        claims.insert(keys.to_owned(), Claim {
            owner: owner.to_owned(),
            chord,
            to,
            msg,
            state,
            _registered: registered,
        });
        Ok(())
    })
}

/// Gives `chord` back, as the mod `owner` spelt it in `keys` or not, if
/// that mod holds it.
pub(crate) fn release(owner: &str, keys: &str, chord: &Chord) -> Result<(), String> {
    let chord = canonical(chord);
    CLAIMS.with_borrow_mut(|claims| {
        let Some((held, holder)) = claims
            .iter()
            .find(|(_, claim)| claim.chord == chord)
            .map(|(held, claim)| (held.clone(), claim.owner.clone()))
        else {
            return Ok(());
        };
        if holder != owner {
            return Err(format!("`{keys}` is held by {holder}"));
        }
        claims.remove(&held);
        Ok(())
    })
}

/// Gives back each claim `stale` names, by its mod and its keys as
/// written: whether there was any.
pub(crate) fn forget(stale: impl Fn(&str, &str) -> bool) -> bool {
    CLAIMS.with_borrow_mut(|claims| {
        let before = claims.len();
        claims.retain(|keys, claim| !stale(&claim.owner, keys));
        claims.len() != before
    })
}

/// The mods holding any.
pub(crate) fn owners() -> Vec<String> {
    CLAIMS.with_borrow(|claims| claims.values().map(|claim| claim.owner.clone()).collect())
}

/// `app.hotkeys`.
pub(crate) fn data() -> Data {
    CLAIMS.with_borrow(|claims| {
        Data::Map(
            claims
                .iter()
                .map(|(keys, claim)| (keys.clone(), Data::from(claim.state.name())))
                .collect(),
        )
    })
}

/// `chord` as the system takes it: `secondary` is ⌘ on macOS, Ctrl
/// elsewhere, so `cmd-alt-k` and `secondary-alt-k` are the same keys.
fn canonical(chord: &Chord) -> Chord {
    let mut chord = chord.clone();
    if std::mem::take(&mut chord.secondary) {
        if cfg!(target_os = "macos") {
            chord.cmd = true;
        } else {
            chord.ctrl = true;
        }
    }
    chord
}

#[cfg(all(feature = "hotkey", any(target_os = "linux", windows)))]
fn register(keys: &str, chord: &Chord) -> Result<(State, Option<Registered>), String> {
    if !system::possible() {
        return Ok((State::Unsupported, None));
    }
    Ok((State::Asked, Some(worker::register(keys, chord)?)))
}

#[cfg(all(feature = "hotkey", target_os = "macos"))]
fn register(keys: &str, chord: &Chord) -> Result<(State, Option<Registered>), String> {
    Ok(match system::register(keys, chord)? {
        Some(registered) => (State::Claimed, Some(registered)),
        None => (State::Taken, None),
    })
}

#[cfg(not(all(
    feature = "hotkey",
    any(target_os = "linux", target_os = "macos", windows)
)))]
fn register(_: &str, _: &Chord) -> Result<(State, Option<Registered>), String> {
    Ok((State::Unsupported, None))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn chord(name: &str) -> Chord {
        Chord::parse(name).unwrap_or_else(|problem| panic!("{problem}"))
    }

    fn fake(
        state: State,
    ) -> impl FnOnce(&str, &Chord) -> Result<(State, Option<Registered>), String> {
        move |_, _| Ok((state, None))
    }

    fn claim(owner: &str, keys: &str, state: State) -> Result<(), String> {
        claim_with(
            owner,
            keys,
            chord(keys),
            owner.to_owned(),
            Data::from("go"),
            fake(state),
        )
    }

    fn state(keys: &str) -> State {
        CLAIMS.with_borrow(|claims| claims[keys].state)
    }

    #[test]
    fn each_keys_belong_to_one_mod() {
        assert!(claim("capture", "ctrl-shift-space", State::Claimed).is_ok());
        assert!(claim("other", "f5", State::Taken).is_ok());
        assert_eq!(
            data(),
            Data::Map(BTreeMap::from([
                ("ctrl-shift-space".to_owned(), Data::from("claimed")),
                ("f5".to_owned(), Data::from("taken")),
            ]))
        );
        // The same keys, another mod or another spelling: refused.
        let problem = claim("other", "ctrl-shift-space", State::Claimed).unwrap_err();
        assert!(problem.contains("held already"), "{problem}");
        let problem = claim("capture", "shift-ctrl-space", State::Claimed).unwrap_err();
        assert!(problem.contains("as `ctrl-shift-space`"), "{problem}");
        // Asked again, it only changes what a press sends.
        assert!(claim("capture", "ctrl-shift-space", State::Taken).is_ok());
        assert_eq!(state("ctrl-shift-space"), State::Claimed);
        assert!(release("other", "ctrl-shift-space", &chord("ctrl-shift-space")).is_err());
        // Given back under another spelling.
        assert!(release("capture", "shift-ctrl-space", &chord("shift-ctrl-space")).is_ok());
        assert!(forget(|owner, _| owner == "other"));
        assert!(!forget(|owner, _| owner == "other"));
        assert_eq!(data(), Data::Map(BTreeMap::new()));
        assert!(owners().is_empty());
    }

    #[test]
    fn secondary_is_the_key_it_stands_for() {
        let same = if cfg!(target_os = "macos") {
            "cmd-alt-k"
        } else {
            "ctrl-alt-k"
        };
        assert!(claim("capture", "secondary-alt-k", State::Claimed).is_ok());
        let problem = claim("other", same, State::Claimed).unwrap_err();
        assert!(
            problem.contains("as `secondary-alt-k` by capture"),
            "{problem}"
        );
        assert!(release("capture", same, &chord(same)).is_ok());
        assert!(owners().is_empty());
    }

    #[test]
    fn a_shortcut_of_the_apps_own_is_no_mods() {
        HELD.with_borrow_mut(|held| {
            held.push(Held {
                keys: "secondary-alt-space".to_owned(),
                chord: canonical(&chord("secondary-alt-space")),
                run: || {},
                stands: |_, _| {},
                _registered: None,
            });
        });
        let same = if cfg!(target_os = "macos") {
            "alt-cmd-space"
        } else {
            "alt-ctrl-space"
        };
        for keys in ["secondary-alt-space", same] {
            let problem = claim("capture", keys, State::Claimed).unwrap_err();
            assert!(problem.contains("by the app itself"), "{problem}");
            // Nor can a mod give it back.
            assert!(release("capture", keys, &chord(keys)).is_ok());
            assert!(is_held(&canonical(&chord(keys))));
        }
        assert!(owners().is_empty());
    }

    #[test]
    fn keys_another_app_held_are_tried_again() {
        assert!(claim("capture", "ctrl-alt-k", State::Taken).is_ok());
        assert_eq!(state("ctrl-alt-k"), State::Taken);
        assert!(claim("capture", "ctrl-alt-k", State::Claimed).is_ok());
        assert_eq!(state("ctrl-alt-k"), State::Claimed);
    }

    #[test]
    fn only_the_claims_named_are_forgotten() {
        assert!(claim("capture", "ctrl-alt-k", State::Claimed).is_ok());
        assert!(claim("capture", "ctrl-alt-j", State::Claimed).is_ok());
        assert!(claim("other", "ctrl-alt-l", State::Claimed).is_ok());
        // `capture` loaded again asking for ctrl-alt-j alone.
        assert!(forget(
            |owner, keys| owner == "capture" && keys != "ctrl-alt-j"
        ));
        assert_eq!(
            data(),
            Data::Map(BTreeMap::from([
                ("ctrl-alt-j".to_owned(), Data::from("claimed")),
                ("ctrl-alt-l".to_owned(), Data::from("claimed")),
            ]))
        );
    }
}
