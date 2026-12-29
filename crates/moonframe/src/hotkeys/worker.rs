//! Asks the system for shortcuts on a thread of its own: the X server and
//! Windows' own thread take their time to answer, and the window must not
//! wait. Asks are done in turn, so one given back and claimed again is.

use {
    super::{Heard, State, system},
    moonframe_core::Chord,
    std::{
        collections::HashMap,
        sync::{
            OnceLock,
            atomic::{AtomicU64, Ordering},
            mpsc::{Receiver, Sender, channel},
        },
        thread,
    },
};

enum Ask {
    Hold { id: u64, keys: String, chord: Chord },
    Release(u64),
}

static ASKS: OnceLock<Result<Sender<Ask>, String>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Keys asked of the system, and held if it agreed, until dropped.
pub(super) struct Registered(u64);

impl Registered {
    pub(super) fn id(&self) -> u64 {
        self.0
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        if let Some(Ok(asks)) = ASKS.get() {
            let _ = asks.send(Ask::Release(self.0));
        }
    }
}

/// Asks for `chord` as `keys`. How it stands comes as [`Heard::Stands`].
pub(super) fn register(keys: &str, chord: &Chord) -> Result<Registered, String> {
    let asks = ASKS.get_or_init(start).as_ref().map_err(Clone::clone)?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let ask = Ask::Hold {
        id,
        keys: keys.to_owned(),
        chord: chord.clone(),
    };
    asks.send(ask)
        .map_err(|_| "the shortcuts' thread is gone".to_owned())?;
    Ok(Registered(id))
}

fn start() -> Result<Sender<Ask>, String> {
    let (asks, asked) = channel();
    thread::Builder::new()
        .name("hotkey-asks".to_owned())
        .spawn(move || work(&asked))
        .map_err(|error| error.to_string())?;
    Ok(asks)
}

fn work(asked: &Receiver<Ask>) {
    let mut held = HashMap::new();
    for ask in asked {
        match ask {
            Ask::Hold { id, keys, chord } => {
                let state = match system::register(&keys, &chord) {
                    Ok(Some(registered)) => {
                        held.insert(id, registered);
                        State::Claimed
                    },
                    Ok(None) => State::Taken,
                    Err(problem) => {
                        tracing::warn!("shortcuts: cannot hold {keys}: {problem}");
                        State::Unsupported
                    },
                };
                super::tell(Heard::Stands(id, state));
            },
            Ask::Release(id) => {
                held.remove(&id);
            },
        }
    }
}
