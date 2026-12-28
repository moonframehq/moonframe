//! Hot keys with Windows' `RegisterHotKey`, on a thread of their own: presses
//! come to the thread that asked, as messages, and GPUI's own loop would drop
//! them. The thread sleeps until one comes.

#![allow(unsafe_code, reason = "Win32 hot keys; each call says why it is sound")]

use {
    moonframe_core::Chord,
    std::{
        collections::HashMap,
        sync::{Mutex, OnceLock, PoisonError, mpsc},
        thread,
        time::Duration,
    },
    windows::Win32::{
        Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, LPARAM, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
                RegisterHotKey, UnregisterHotKey, VkKeyScanW,
            },
            WindowsAndMessaging::{
                GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY,
            },
        },
    },
};

/// How long the thread may take to answer: it does nothing else.
const PATIENCE: Duration = Duration::from_secs(1);

enum Ask {
    Hold {
        id: i32,
        keys: String,
        modifiers: HOT_KEY_MODIFIERS,
        code: u32,
        answer: mpsc::Sender<windows::core::Result<()>>,
    },
    Release(i32),
}

struct Thread {
    id: u32,
    asks: Mutex<mpsc::Sender<Ask>>,
}

static THREAD: OnceLock<Result<Thread, String>> = OnceLock::new();
static NEXT_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

/// Keys Windows holds for the app, until dropped.
pub(super) struct Registered(i32);

impl Drop for Registered {
    fn drop(&mut self) {
        if let Some(Ok(thread)) = THREAD.get() {
            let _ = thread.ask(Ask::Release(self.0));
        }
    }
}

/// Every desktop of Windows' lets an app hold keys.
pub(super) fn possible() -> bool {
    true
}

/// Registers `chord` as `keys`: `None` when another app has it.
pub(super) fn register(keys: &str, chord: &Chord) -> Result<Option<Registered>, String> {
    let (code, shifted) =
        code(&chord.key).ok_or_else(|| format!("`{}` is not a key on this keyboard", chord.key))?;
    let thread = THREAD.get_or_init(start).as_ref().map_err(Clone::clone)?;
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (answer, answered) = mpsc::channel();
    thread.ask(Ask::Hold {
        id,
        keys: keys.to_owned(),
        modifiers: modifiers(chord, shifted),
        code,
        answer,
    })?;
    match answered.recv_timeout(PATIENCE) {
        Ok(Ok(())) => Ok(Some(Registered(id))),
        Ok(Err(error)) if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() => Ok(None),
        Ok(Err(error)) => Err(format!("Windows refused it: {error}")),
        Err(_) => Err("the shortcuts' thread does not answer".to_owned()),
    }
}

impl Thread {
    fn ask(&self, ask: Ask) -> Result<(), String> {
        self.asks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(ask)
            .map_err(|_| "the shortcuts' thread is gone".to_owned())?;
        // SAFETY: plain values, to a thread that has a message queue.
        unsafe { PostThreadMessageW(self.id, WM_APP, WPARAM(0), LPARAM(0)) }
            .map_err(|error| error.to_string())
    }
}

fn start() -> Result<Thread, String> {
    let (asks, asked) = mpsc::channel();
    let (ready, started) = mpsc::channel();
    thread::Builder::new()
        .name("hotkeys".to_owned())
        .spawn(move || {
            let mut message = MSG::default();
            // SAFETY: a structure of this thread's own; looking at the queue
            // makes it, so messages posted from now on are kept.
            let id = unsafe {
                let _ = PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE);
                GetCurrentThreadId()
            };
            if ready.send(id).is_ok() {
                listen(&asked);
            }
        })
        .map_err(|error| error.to_string())?;
    let id = started
        .recv_timeout(PATIENCE)
        .map_err(|_| "the shortcuts' thread did not start")?;
    Ok(Thread {
        id,
        asks: Mutex::new(asks),
    })
}

fn listen(asked: &mpsc::Receiver<Ask>) {
    let mut held: HashMap<i32, String> = HashMap::new();
    let mut message = MSG::default();
    // SAFETY: a structure of this thread's own. -1 is an error, 0 is quit.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        if message.message == WM_HOTKEY {
            let id = i32::try_from(message.wParam.0).unwrap_or_default();
            if let Some(keys) = held.get(&id) {
                super::heard(keys);
            }
            continue;
        }
        for ask in asked.try_iter() {
            match ask {
                Ask::Hold {
                    id,
                    keys,
                    modifiers,
                    code,
                    answer,
                } => {
                    // SAFETY: plain values; no window, so this thread hears it.
                    let done = unsafe { RegisterHotKey(None, id, modifiers, code) };
                    if done.is_ok() {
                        held.insert(id, keys);
                    }
                    let _ = answer.send(done);
                },
                Ask::Release(id) => {
                    held.remove(&id);
                    // SAFETY: an id this thread registered, or did not, which
                    // only fails.
                    let _ = unsafe { UnregisterHotKey(None, id) };
                },
            }
        }
    }
}

fn modifiers(chord: &Chord, shifted: bool) -> HOT_KEY_MODIFIERS {
    [
        (chord.shift || shifted, MOD_SHIFT),
        (chord.ctrl, MOD_CONTROL),
        (chord.alt, MOD_ALT),
        (chord.cmd, MOD_WIN),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(MOD_NOREPEAT, |all, (_, mask)| all | mask)
}

/// The virtual key of GPUI's `name` for a key, and whether it takes Shift.
fn code(name: &str) -> Option<(u32, bool)> {
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&number).then(|| (0x6f + number, false));
    }
    let code = match name {
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" => 0x0d,
        "escape" => 0x1b,
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2d,
        "delete" => 0x2e,
        _ => return typed(name),
    };
    Some((code, false))
}

/// The key that types `name` on this keyboard.
fn typed(name: &str) -> Option<(u32, bool)> {
    let mut letters = name.encode_utf16();
    let letter = letters.next().filter(|_| letters.next().is_none())?;
    // SAFETY: a plain value.
    let found = unsafe { VkKeyScanW(letter) };
    let [code, shift] = found.to_le_bytes();
    (found != -1).then_some((u32::from(code), shift & 1 == 1))
}
