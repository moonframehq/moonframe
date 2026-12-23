//! Asking the user, on behalf of a service that waits for the answer.

use {
    crate::{
        Connections, Who,
        service::{Inner, lock},
    },
    serde::{Deserialize, Serialize},
    std::sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// Whether `who` may read a connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub service: String,
    /// The connection's id, title, icon and color, as [`crate::Connection`]
    /// has them.
    pub id: String,
    pub kind: String,
    pub title: String,
    pub icon: String,
    pub color: Option<String>,
    /// What is read, in a sentence: "your calendars".
    pub what: String,
    /// What stays true whatever the answer: "It can't change your events."
    pub promise: String,
    pub who: Who,
}

type Dialog = dyn Fn(&Question) -> Result<bool, String> + Send + Sync;

/// A question a card shows.
#[derive(Clone, Debug)]
pub struct Open {
    pub number: u64,
    pub question: Question,
}

#[derive(Default)]
pub(crate) struct Asking {
    dialog: Option<Arc<Dialog>>,
    /// How many show cards.
    cards: usize,
    open: Vec<(Open, mpsc::Sender<bool>)>,
}

impl Connections {
    /// How the app asks where no card does. It waits for the answer; without
    /// it nobody gets to read anything.
    pub fn ask_through(
        &self,
        dialog: impl Fn(&Question) -> Result<bool, String> + Send + Sync + 'static,
    ) {
        lock(&self.0.asking).dialog = Some(Arc::new(dialog));
    }

    /// Asks the user, and waits: never on the main thread. The app's agents
    /// are asked about on a card if anything shows those, as the user is
    /// talking with them there; a part of the app always in the dialog.
    pub fn ask(&self, question: &Question) -> Result<bool, String> {
        self.ask_unless(question, &AtomicBool::new(false))
    }

    /// [`Self::ask`], unless `settled` is set by the time the user would see
    /// the question. A service that may take one back sets it, then calls
    /// [`Self::withdraw`]: the card is then gone, or never comes.
    pub fn ask_unless(&self, question: &Question, settled: &AtomicBool) -> Result<bool, String> {
        let told = {
            let mut asking = lock(&self.0.asking);
            // Under the lock `withdraw` takes, so one of the two sees it.
            if settled.load(Ordering::SeqCst) {
                return Err("this is not asked any more".to_owned());
            }
            if question.who == Who::Agents && asking.cards > 0 {
                let (answer, told) = mpsc::channel();
                let open = Open {
                    number: self.0.number(),
                    question: question.clone(),
                };
                asking.open.push((open, answer));
                Ok(told)
            } else {
                Err(asking.dialog.clone())
            }
        };
        match told {
            Ok(told) => {
                self.0.changed();
                told.recv()
                    .map_err(|_| "nothing is left to ask the user with".to_owned())
            },
            Err(Some(dialog)) => dialog(question),
            Err(None) => Err("this app has no way to ask its user".to_owned()),
        }
    }

    /// Says that something shows [`Self::open`] and answers it, for as long
    /// as what it returns is kept.
    #[must_use = "no card is shown once this is dropped"]
    pub fn cards(&self) -> Cards {
        lock(&self.0.asking).cards += 1;
        Cards(Arc::downgrade(&self.0))
    }

    /// The questions that wait for a card's answer, the oldest first.
    pub fn open(&self) -> Vec<Open> {
        lock(&self.0.asking)
            .open
            .iter()
            .map(|(open, _)| open.clone())
            .collect()
    }

    /// Takes back the cards of `service` about `who`, or about anyone, once
    /// their answer would no longer count: each [`Self::ask`] fails.
    pub fn withdraw(&self, service: &str, who: Option<&Who>) {
        let gone: Vec<_> = lock(&self.0.asking)
            .open
            .extract_if(.., |(open, _)| {
                open.question.service == service && who.is_none_or(|who| open.question.who == *who)
            })
            .collect();
        if !gone.is_empty() {
            self.0.changed();
        }
    }

    /// Answers one of [`Self::open`]; false if it no longer waits.
    pub fn answer(&self, number: u64, yes: bool) -> bool {
        let answered = {
            let mut asking = lock(&self.0.asking);
            let at = asking
                .open
                .iter()
                .position(|(open, _)| open.number == number);
            at.map(|at| asking.open.remove(at).1)
        };
        let Some(answer) = answered else {
            return false;
        };
        let _ = answer.send(yes);
        self.0.changed();
        true
    }
}

/// Something shows cards.
pub struct Cards(Weak<Inner>);

impl Drop for Cards {
    fn drop(&mut self) {
        let Some(inner) = self.0.upgrade() else {
            return;
        };
        let mut asking = lock(&inner.asking);
        asking.cards = asking.cards.saturating_sub(1);
        if asking.cards == 0 {
            // Whoever waits hears that nobody will answer.
            asking.open.clear();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{thread, time::Duration},
    };

    fn question(who: Who) -> Question {
        Question {
            service: "mail".to_owned(),
            id: "work".to_owned(),
            kind: "mail".to_owned(),
            title: "Work mail".to_owned(),
            icon: "mail".to_owned(),
            color: None,
            what: "your mail".to_owned(),
            promise: "It can't send any.".to_owned(),
            who,
        }
    }

    /// Asks from another thread, once the card has the question.
    fn asked(
        connections: &Connections,
        who: Who,
    ) -> (thread::JoinHandle<Result<bool, String>>, u64) {
        let own = connections.clone();
        let waits = thread::spawn(move || own.ask(&question(who)));
        for _ in 0..500 {
            if let Some(open) = connections.open().first() {
                return (waits, open.number);
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("no card");
    }

    #[test]
    fn agents_are_asked_about_on_a_card_and_parts_in_the_dialog() {
        let connections = Connections::default();
        assert!(connections.ask(&question(Who::Agents)).is_err());
        connections.ask_through(|question| Ok(question.who != Who::Agents));
        assert_eq!(connections.ask(&question(Who::Agents)), Ok(false));

        let _cards = connections.cards();
        for yes in [true, false] {
            let (waits, number) = asked(&connections, Who::Agents);
            assert!(connections.answer(number, yes));
            assert_eq!(waits.join().unwrap(), Ok(yes));
            assert!(!connections.answer(number, true), "answered once");
        }
        let part = Who::Part("window-7".to_owned());
        assert_eq!(connections.ask(&question(part)), Ok(true));
    }

    #[test]
    fn a_card_taken_back_can_not_be_answered() {
        let connections = Connections::default();
        let _cards = connections.cards();
        let (waits, number) = asked(&connections, Who::Agents);
        connections.withdraw("calendars", None);
        connections.withdraw("mail", Some(&Who::Part("window-7".to_owned())));
        assert_eq!(connections.open().len(), 1, "neither is this one");
        connections.withdraw("mail", Some(&Who::Agents));
        assert!(!connections.answer(number, true));
        assert!(waits.join().unwrap().is_err());
        // Taken back before it came, it never does.
        let settled = AtomicBool::new(true);
        let late = connections.ask_unless(&question(Who::Agents), &settled);
        assert!(late.is_err() && connections.open().is_empty());
    }

    #[test]
    fn a_question_does_not_wait_for_a_card_that_is_gone() {
        let connections = Connections::default();
        let cards = connections.cards();
        let (waits, _) = asked(&connections, Who::Agents);
        drop(cards);
        assert!(waits.join().unwrap().is_err());
        assert!(connections.open().is_empty());
    }
}
