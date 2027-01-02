//! Ephemeral group discussion. The host stamps every author and request.
//! Only a local command can change roles or forward a specific question.
use {
    crate::editing::note::model::{Person, valid_name},
    serde::{Deserialize, Serialize},
    std::collections::VecDeque,
};

const MAX_MESSAGES: usize = 32;
const MAX_HISTORY: usize = 8192;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    // keep-sorted start
    Ask,
    Chat,
    View,
    // keep-sorted end
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    // keep-sorted start
    Agent,
    Everyone,
    // keep-sorted end
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    // keep-sorted start
    Declined,
    Discussion,
    Pending,
    Submitted,
    Unavailable,
    // keep-sorted end
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub id: u32,
    pub author: u32,
    pub name: String,
    pub text: String,
    pub delivery: Delivery,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct History(VecDeque<Message>);

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Manage {
    // keep-sorted start
    Decline { message: u32 },
    Remove { person: u32 },
    SetRole { person: u32, role: Role },
    // keep-sorted end
}

pub type Submit = Box<dyn FnOnce(&Message) -> bool + Send>;

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 2048
        && !text.contains("/share/#")
        && !text.chars().any(|c| {
            (c.is_control() && c != '\n' && c != '\t')
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl History {
    pub fn messages(&self) -> impl DoubleEndedIterator<Item = &Message> {
        self.0.iter()
    }

    pub(super) fn valid(&self) -> bool {
        let mut last = 0;
        self.0.len() <= MAX_MESSAGES
            && self.size() <= MAX_HISTORY
            && self.messages().all(|m| {
                let ok = m.id > last && valid_name(&m.name) && valid_text(&m.text);
                last = m.id;
                ok
            })
    }

    fn size(&self) -> usize {
        self.messages().map(|m| m.text.len()).sum()
    }

    pub(super) fn post(&mut self, author: &Person, to: Target, text: String) -> bool {
        if !valid_text(&text) {
            return false;
        }
        let delivery = match (author.role, to) {
            (Some(Role::Chat | Role::Ask), Target::Everyone) => Delivery::Discussion,
            (Some(Role::Ask), Target::Agent) => Delivery::Pending,
            _ => return false,
        };
        let Some(id) = self.0.back().map_or(0, |m| m.id).checked_add(1) else {
            return false;
        };
        let mut bytes = self.size() + text.len();
        while bytes > MAX_HISTORY || self.0.len() >= MAX_MESSAGES {
            let Some(old) = self.0.pop_front() else {
                return false;
            };
            bytes -= old.text.len();
        }
        self.0.push_back(Message {
            id,
            author: author.id,
            name: author.name.clone(),
            text,
            delivery,
        });
        true
    }

    pub(super) fn cancel(&mut self, person: u32) {
        for message in &mut self.0 {
            if message.author == person && message.delivery == Delivery::Pending {
                message.delivery = Delivery::Declined;
            }
        }
    }

    pub(super) fn decide(&mut self, id: u32, submit: Option<Submit>) -> bool {
        let Some(message) = self
            .0
            .iter_mut()
            .find(|m| m.id == id && m.delivery == Delivery::Pending)
        else {
            return false;
        };
        message.delivery = match submit {
            None => Delivery::Declined,
            Some(send) => {
                if send(message) {
                    Delivery::Submitted
                } else {
                    Delivery::Unavailable
                }
            },
        };
        true
    }
}
