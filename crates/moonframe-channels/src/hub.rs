//! What a channel asks of the app's chats, and what it is told.

use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak},
};

/// Most that waits for the chats: more is refused.
const MOST: usize = 32;

/// Where a prompt goes: the user's messages between two `/new` are one thread,
/// and one chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// Its number, from [`Hub::fresh`]: messages sent before its chat is known
    /// stay together by it.
    pub thread: u64,
    /// Its chat, one of the channel's own, once known.
    pub chat: Option<String>,
}

/// What a channel asks for its user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    // keep-sorted start
    /// Its user is gone: what it asked before is dropped, and nothing more is
    /// told of it.
    Leave,
    /// Sends `text` to the chat of `place`, or to a new one.
    Prompt { place: Place, text: String },
    /// Stops what the agent does there.
    Stop { place: Place },
    // keep-sorted end
}

/// What a channel is told of the chat it asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    // keep-sorted start
    /// The agent's answer; with `more`, another is to come, in this chat or in
    /// another of the channel's.
    Answer { text: String, more: bool },
    /// The agent waits for the user, in the app: to allow `what`, or to
    /// answer it where it is a `question`.
    Asks {
        agent: String,
        what: String,
        question: bool,
    },
    /// Chats take what is asked again, after a launch or a reload, and know of
    /// nothing asked before.
    Back,
    /// The chats stopped, perhaps to start again.
    Gone,
    /// Why nothing came of it, for the user; `more` as above.
    Problem { why: String, more: bool },
    /// The chat the prompts of `thread` go to.
    Started { thread: u64, chat: String },
    /// What the agent waited for was answered.
    Working,
    // keep-sorted end
}

type Wake = Arc<dyn Fn() + Send + Sync>;
type Heard = Arc<dyn Fn(Told) + Send + Sync>;

#[derive(Default)]
struct Inner {
    asks: VecDeque<(String, Ask)>,
    /// The app's chats, while they run.
    chats: Option<(u64, Wake)>,
    channels: Vec<(u64, String, Heard)>,
    next: u64,
}

/// Where the channels and the chats of an app meet. Clones are the same.
#[derive(Clone, Default)]
pub struct Hub(Arc<Mutex<Inner>>);

/// That of the app this process runs.
pub fn shared() -> &'static Hub {
    static SHARED: LazyLock<Hub> = LazyLock::new(Hub::default);
    &SHARED
}

fn lock(held: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells every channel, with no lock held: one may ask at once.
fn tell_all(held: &Mutex<Inner>, told: &Told) {
    let channels: Vec<Heard> = (lock(held).channels.iter())
        .map(|(_, _, heard)| Arc::clone(heard))
        .collect();
    for heard in channels {
        heard(told.clone());
    }
}

impl Hub {
    /// A number this hub gave nobody yet.
    pub fn fresh(&self) -> u64 {
        let mut inner = lock(&self.0);
        inner.next += 1;
        inner.next
    }

    /// Hands `ask` to the app's chats; false when there are none, or too much
    /// waits already. A [`Leave`](Ask::Leave) is always taken, in place of all
    /// the channel asked that still waits.
    pub fn ask(&self, channel: &str, ask: Ask) -> bool {
        let wake = {
            let mut inner = lock(&self.0);
            let Some((_, wake)) = &inner.chats else {
                return false;
            };
            let wake = Arc::clone(wake);
            if ask == Ask::Leave {
                inner.asks.retain(|(name, _)| name != channel);
            } else if inner.asks.len() >= MOST {
                return false;
            }
            inner.asks.push_back((channel.to_owned(), ask));
            wake
        };
        wake();
        true
    }

    /// The app's chats take what is asked from now on; `wake` is called, on
    /// any thread, as something is.
    #[must_use = "nothing is taken once this is dropped"]
    pub fn serve(&self, wake: impl Fn() + Send + Sync + 'static) -> Serving {
        let mut inner = lock(&self.0);
        inner.next += 1;
        let number = inner.next;
        inner.chats = Some((number, Arc::new(wake)));
        drop(inner);
        tell_all(&self.0, &Told::Back);
        Serving {
            number,
            inner: Arc::downgrade(&self.0),
        }
    }

    /// What was asked since, by which channel, the oldest first.
    pub fn take(&self) -> Vec<(String, Ask)> {
        lock(&self.0).asks.drain(..).collect()
    }

    /// `heard` is told what comes of what `channel` asks, on the chats'
    /// thread: it must not wait.
    #[must_use = "it hears nothing once this is dropped"]
    pub fn hear(&self, channel: &str, heard: impl Fn(Told) + Send + Sync + 'static) -> Hearing {
        let mut inner = lock(&self.0);
        inner.next += 1;
        let number = inner.next;
        inner.channels.retain(|(_, name, _)| name != channel);
        inner
            .channels
            .push((number, channel.to_owned(), Arc::new(heard)));
        Hearing {
            number,
            inner: Arc::downgrade(&self.0),
        }
    }

    pub fn tell(&self, channel: &str, told: Told) {
        // Called with no lock held: it may ask at once.
        let heard = lock(&self.0)
            .channels
            .iter()
            .find(|(_, name, _)| name == channel)
            .map(|(_, _, heard)| Arc::clone(heard));
        if let Some(heard) = heard {
            heard(told);
        }
    }
}

/// Keeps the app's chats taking what is asked.
pub struct Serving {
    number: u64,
    inner: Weak<Mutex<Inner>>,
}

impl Drop for Serving {
    fn drop(&mut self) {
        let Some(held) = self.inner.upgrade() else {
            return;
        };
        let mut inner = lock(&held);
        let number = self.number;
        // Not one that took its place meanwhile, as at a reload.
        if inner.chats.take_if(|(at, _)| *at == number).is_none() {
            return;
        }
        inner.asks.clear();
        drop(inner);
        tell_all(&held, &Told::Gone);
    }
}

/// Keeps a channel hearing.
pub struct Hearing {
    number: u64,
    inner: Weak<Mutex<Inner>>,
}

impl Drop for Hearing {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            lock(&inner).channels.retain(|(at, ..)| *at != self.number);
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        std::sync::atomic::{AtomicUsize, Ordering},
    };

    fn prompt(text: &str) -> Ask {
        Ask::Prompt {
            place: Place::default(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn what_is_asked_reaches_the_chats_in_order_and_wakes_them() {
        let hub = Hub::default();
        assert!(!hub.ask("telegram", prompt("nobody serves")));
        let woken = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&woken);
        let serving = hub.serve(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        assert!(hub.ask("telegram", prompt("one")));
        assert!(hub.ask("other", prompt("two")));
        assert_eq!(woken.load(Ordering::Relaxed), 2);
        assert_eq!(hub.take(), [
            ("telegram".to_owned(), prompt("one")),
            ("other".to_owned(), prompt("two")),
        ]);
        assert!(hub.take().is_empty());
        for _ in 0..MOST {
            assert!(hub.ask("telegram", prompt("again")));
        }
        assert!(!hub.ask("telegram", prompt("too many")));
        // One that took over stays as the first leaves.
        let next = hub.serve(|| {});
        drop(serving);
        assert_eq!(hub.take().len(), MOST);
        // Leaving gets through a full queue, and takes only its own along.
        assert!(hub.ask("other", prompt("stays")));
        for _ in 1..MOST {
            assert!(hub.ask("telegram", prompt("dropped")));
        }
        assert!(hub.ask("telegram", Ask::Leave));
        assert_eq!(hub.take(), [
            ("other".to_owned(), prompt("stays")),
            ("telegram".to_owned(), Ask::Leave),
        ]);
        drop(next);
        assert!(!hub.ask("telegram", prompt("gone")));
    }

    #[test]
    fn a_channel_hears_only_what_is_its_own_while_it_listens() {
        let hub = Hub::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&heard);
        let hearing = hub.hear("telegram", move |told| {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(told);
        });
        hub.tell("telegram", Told::Working);
        hub.tell("other", Told::Working);
        drop(hearing);
        hub.tell("telegram", Told::Working);
        let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(*heard, [Told::Working]);
    }

    #[test]
    fn a_channel_hears_that_the_chats_stop_and_are_back() {
        let hub = Hub::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&heard);
        let _hearing = hub.hear("telegram", move |told| {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(told);
        });
        let first = hub.serve(|| {});
        // At a reload the next may be there before the first left.
        let next = hub.serve(|| {});
        drop(first);
        drop(next);
        let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(*heard, [Told::Back, Told::Back, Told::Gone]);
    }
}
