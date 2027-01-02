//! The `telegram` native provider: the user writes to a bot of their own in
//! Telegram, and the app's chats answer.
//!
//! The bot is one they make with @BotFather. The provider asks Telegram what
//! was written, over HTTPS (long polling), so nothing listens on this computer
//! and no server of anyone's is in between. It works while the app is open.
//!
//! **Who may write** is one account, by its number: names on Telegram change
//! hands. It is paired by a link that works once, for ten minutes, and then by
//! the user's yes in the app. All else that reaches the bot is passed over
//! without an answer, groups too.
//!
//! What is written goes to the chats through the [`Hub`], not through a mod.
//! Bot chats are not end-to-end encrypted, which the app says as it connects.
//!
//! From the mods in provider.toml's `[settings] keepers` (Simple's page of
//! what can be connected):
//! - `{ look = true }`: how it stands, now and at each change, to the sender,
//!   as `{ telegram = { step = "bot" | "pair" | "confirm" | "done", busy,
//!   unread, error?, trouble?, bot?, link?, expired?, person? = { id, name, username? } } }`;
//! - `{ connect = "<the bot's token>" }`, `{ pair = true }` for a new link,
//!   `{ confirm = "<person's id>" }`, `{ refuse = true }`, `{ forget = true }`;
//! - while what was saved can't be read (`unread`), `{ read = true }` tries
//!   again, as `look` does, and `forget` deletes it.
//!
//! `app.telegram = { available = true, connected }`: the rest is one page's.
//! Once paired it is one of the app's connections.

// keep-sorted start
mod api;
mod connected;
mod format;
mod listen;
mod record;
mod speak;
// keep-sorted end

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use {
    self::{
        api::{Call, Fault},
        listen::Listening,
        record::{Bot, Keep, Person, Record, Secrets},
        speak::Voice,
    },
    crate::{Ask, Hearing, Hub, Place, Told, shared},
    moonframe_connections::{Act, Added, Connection},
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, Origin, from_json, to_json},
    secrecy::SecretString,
    serde_json::{Value, json},
    std::{
        sync::mpsc::{Receiver, Sender, channel},
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

const CHANNEL: &str = "telegram";
/// How long a link pairs.
const PAIRS: Duration = Duration::from_secs(600);
/// What was written longer ago, while the app was closed, is not acted on.
const FRESH: u64 = 600;

pub fn native() -> Box<dyn Native> {
    Box::new(Telegram::new(api::network(), shared().clone(), None))
}

enum Event {
    // keep-sorted start
    /// What the user did in the app's Settings.
    Act {
        act: Act,
        reply: Sender<Result<(), String>>,
    },
    /// A token, tried.
    Checked {
        attempt: u64,
        token: SecretString,
        result: Result<Bot, String>,
    },
    /// What came to the bot, to the listener of that number.
    Heard {
        listener: u64,
        news: listen::News,
    },
    Listed(Sender<Result<Vec<Connection>, String>>),
    /// What came of what the user paired as that number asked.
    Told {
        pairing: u64,
        told: Told,
    },
    // keep-sorted end
}

struct Pairing {
    code: String,
    until: Instant,
    /// Who pressed Start with it.
    person: Option<Person>,
}

struct Telegram {
    call: Call,
    hub: Hub,
    keep: Option<Box<dyn Keep>>,
    record: Record,
    /// Why the record could not be read: it is then never written over.
    unread: Option<String>,
    /// What the app is called, in what the bot says.
    title: String,
    /// The token being tried.
    checking: Option<u64>,
    attempts: u64,
    error: Option<String>,
    /// Why nothing is heard, while that is so.
    trouble: Option<String>,
    /// Telegram refuses the token it took before.
    revoked: bool,
    pairing: Option<Pairing>,
    /// The last link ran out unused.
    expired: bool,
    listening: Option<Listening>,
    listeners: u64,
    voice: Option<Voice>,
    keepers: Mods,
    /// The page that shows how it stands.
    viewer: Option<(Origin, String)>,
    shown: Value,
    published: Option<bool>,
    /// What Settings was last told to list.
    listed: Option<Result<Vec<Connection>, String>>,
    sender: Sender<Event>,
    events: Receiver<Event>,
    hearing: Option<Hearing>,
    /// Which bot and account this is, of those connected since the launch: an
    /// answer for one before is not for the one there now.
    paired: u64,
    /// Which chat the user is in, counted on by `/new`.
    thread: u64,
    added: Option<Added>,
}

impl Telegram {
    /// `keep` stands in for the provider's own secrets.
    fn new(call: Call, hub: Hub, keep: Option<Box<dyn Keep>>) -> Self {
        let (sender, events) = channel();
        Self {
            call,
            paired: hub.fresh(),
            thread: hub.fresh(),
            hub,
            keep,
            record: Record::default(),
            unread: None,
            title: "the app".to_owned(),
            checking: None,
            attempts: 0,
            error: None,
            trouble: None,
            revoked: false,
            pairing: None,
            expired: false,
            listening: None,
            listeners: 0,
            voice: None,
            keepers: Mods::default(),
            viewer: None,
            shown: Value::Null,
            published: None,
            listed: None,
            sender,
            events,
            hearing: None,
            added: None,
        }
    }

    /// Reads what the last launch kept.
    fn load(&mut self) {
        let Some(keep) = &self.keep else {
            return;
        };
        match Record::load(keep.as_ref()) {
            Ok(record) => {
                self.record = record;
                self.unread = None;
            },
            Err(error) => self.unread = Some(error),
        }
    }

    /// Reads it again, where it could not be: the Keychain may have been
    /// locked.
    fn load_again(&mut self) {
        if self.unread.is_none() {
            return;
        }
        self.load();
        self.owed("was closed");
    }

    /// Says that the answer the user waits for, if any, is not to come, for
    /// what the app did.
    fn owed(&mut self, why: &str) {
        if !std::mem::take(&mut self.record.busy) {
            return;
        }
        self.note();
        self.typing(false);
        self.reply(&format!(
            "{} {why} before I could send you the last answer. It is in the chat, in the app.",
            self.title
        ));
    }

    fn save(&self) -> Result<(), String> {
        if let Some(unread) = &self.unread {
            return Err(unread.clone());
        }
        self.keep
            .as_ref()
            .map_or(Ok(()), |keep| self.record.save(keep.as_ref()))
    }

    /// Saves what only spares the user a word at the next launch.
    fn note(&self) {
        if let Err(error) = self.save() {
            tracing::warn!("telegram: not saved: {error}");
        }
    }

    /// Hears what comes to the bot, or no longer: while a link waits for its
    /// Start, and while someone paired may write.
    fn listen(&mut self, host: &Handle) {
        let wanted = self.pairing.as_ref().is_some_and(|p| p.person.is_none())
            || (self.record.person.is_some() && self.record.on && !self.revoked);
        let Some(token) = self.record.token.as_ref().filter(|_| wanted) else {
            self.listening = None;
            self.trouble = None;
            return;
        };
        if self.listening.is_some() {
            return;
        }
        self.listeners += 1;
        let (listener, sender, host) = (self.listeners, self.sender.clone(), host.clone());
        self.listening = Listening::start(self.call.clone(), token.clone(), move |news| {
            let _ = sender.send(Event::Heard { listener, news });
            host.wake();
        });
        if self.listening.is_none() {
            self.trouble = Some("This computer has no room for another task.".to_owned());
        }
    }

    /// The name the chats know the one paired by.
    fn channel(&self) -> String {
        format!("{CHANNEL}-{}", self.paired)
    }

    fn hear(&mut self, host: &Handle) {
        if self.hearing.is_some() {
            return;
        }
        let (pairing, sender, waker) = (self.paired, self.sender.clone(), host.clone());
        self.hearing = Some(self.hub.hear(&self.channel(), move |told| {
            let _ = sender.send(Event::Told { pairing, told });
            waker.wake();
        }));
    }

    /// Where what the user writes goes now.
    fn place(&self) -> Place {
        Place {
            thread: self.thread,
            chat: self.record.chat.clone(),
        }
    }

    fn say(&self, to: i64, text: &str) {
        if let (Some(voice), Some(token)) = (&self.voice, &self.record.token) {
            voice.say(token, to, text);
        }
    }

    /// Says `text` to the one paired.
    fn reply(&self, text: &str) {
        if let Some(person) = &self.record.person {
            self.say(person.id, text);
        }
    }

    /// Shows that the agent works, in Telegram's own way, or no longer.
    fn typing(&self, on: bool) {
        if let (Some(voice), Some(token), Some(person)) =
            (&self.voice, &self.record.token, &self.record.person)
        {
            voice.typing(token, person.id, on);
        }
    }

    fn connect(&mut self, host: &Handle, token: &str) {
        self.error = None;
        let token = token.trim();
        if self.record.person.is_some() {
            self.error = Some("Disconnect the bot you have first.".to_owned());
            return;
        }
        if !api::is_token(token) {
            self.error = Some(
                "That is not a bot's token. It looks like 123456789:AAH…, in BotFather's message."
                    .to_owned(),
            );
            return;
        }
        self.attempts += 1;
        let attempt = self.attempts;
        let token = SecretString::from(token.to_owned());
        let (call, sender, host) = (self.call.clone(), self.sender.clone(), host.clone());
        let spawned = thread::Builder::new()
            .name("telegram-check".to_owned())
            .spawn(move || {
                let result = api::check(&call, &token);
                let _ = sender.send(Event::Checked {
                    attempt,
                    token,
                    result,
                });
                host.wake();
            });
        match spawned {
            Ok(_) => self.checking = Some(attempt),
            Err(error) => self.error = Some(format!("The token was not tried: {error}")),
        }
    }

    fn checked(&mut self, attempt: u64, token: SecretString, result: Result<Bot, String>) {
        // One given up since says nothing.
        if self.checking.take_if(|now| *now == attempt).is_none() {
            return;
        }
        let bot = match result {
            Ok(bot) => bot,
            Err(error) => {
                self.error = Some(error);
                return;
            },
        };
        self.record = Record {
            token: Some(token),
            bot: Some(bot),
            on: true,
            ..Record::default()
        };
        self.revoked = false;
        if let Err(error) = self.save() {
            self.record = Record::default();
            self.error = Some(format!("The token was not kept: {error}"));
            return;
        }
        self.pair();
    }

    /// A new link, in place of one before it.
    fn pair(&mut self) {
        self.pairing = None;
        self.expired = false;
        // It would go on with what came for the link before.
        self.listening = None;
        if self.record.token.is_none() || self.record.person.is_some() {
            return;
        }
        let mut bytes = [0; 16];
        if let Err(error) = getrandom::fill(&mut bytes) {
            self.error = Some(format!("No link could be made: {error}"));
            return;
        }
        self.pairing = Some(Pairing {
            code: bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
            until: Instant::now() + PAIRS,
            person: None,
        });
    }

    fn confirm(&mut self, id: &str) {
        self.error = None;
        // The one shown as they said yes, and no other.
        let person = (self.pairing.as_ref())
            .and_then(|pairing| pairing.person.clone())
            .filter(|person| person.id.to_string() == id);
        let Some(person) = person else {
            return;
        };
        self.record.person = Some(person);
        self.record.on = true;
        if let Err(error) = self.save() {
            self.record.person = None;
            self.error = Some(format!("This was not saved: {error}"));
            return;
        }
        self.pairing = None;
        self.reply(&format!(
            "Connected to {}. Write to start a chat, /new for another one, /stop to stop the agent.",
            self.title
        ));
    }

    /// Drops what was asked and what is still to be said: nothing that comes of
    /// it is sent any more.
    fn hush(&mut self) {
        self.hub.ask(&self.channel(), Ask::Leave);
        self.hearing = None;
        self.paired = self.hub.fresh();
        self.voice = Voice::start(self.call.clone());
    }

    /// Forgets the bot, its token and who may write.
    fn forget(&mut self) -> Result<(), String> {
        let before = std::mem::take(&mut self.record);
        // Also one that can't be read, which nothing else writes over.
        let deleted = (self.keep.as_ref()).map_or(Ok(()), |keep| self.record.save(keep.as_ref()));
        if let Err(error) = deleted {
            self.record = before;
            return Err(format!("The token could not be deleted: {error}"));
        }
        self.unread = None;
        // An answer on its way is not for who connects next.
        self.hush();
        self.thread = self.hub.fresh();
        self.checking = None;
        self.pairing = None;
        self.expired = false;
        self.listening = None;
        self.error = None;
        self.trouble = None;
        self.revoked = false;
        Ok(())
    }

    fn heard(&mut self, news: listen::News) {
        match news {
            listen::News::Messages(messages) => {
                let mut late = false;
                for message in messages {
                    late |= self.message(&message);
                }
                if late {
                    self.reply(&format!(
                        "{} was closed, or Telegram turned off in it, when you wrote. Send it again if you still want it.",
                        self.title
                    ));
                }
            },
            listen::News::Trouble(trouble) => self.trouble = trouble,
            listen::News::Revoked => {
                self.listening = None;
                self.pairing = None;
                self.revoked = true;
                if self.record.person.is_none() {
                    self.record = Record::default();
                    self.note();
                    self.revoked = false;
                    self.error = Some("Telegram does not take this token any more.".to_owned());
                }
            },
        }
    }

    /// Takes one message; whether it came too late to act on.
    fn message(&mut self, message: &Value) -> bool {
        let Some(from) = Person::who_wrote(message) else {
            return false;
        };
        let text = message["text"].as_str().map(str::trim);
        let Some(person) = &self.record.person else {
            self.started(from, text.unwrap_or_default());
            return false;
        };
        if person.id != from.id {
            return false;
        }
        let sent = message["date"].as_u64().unwrap_or_default();
        if sent < self.record.since || now().saturating_sub(sent) > FRESH {
            return true;
        }
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            self.reply("I can only read text for now.");
            return false;
        };
        if !own_words(message) {
            self.reply("I don't take forwarded messages: they are someone else's words. Write what you want in your own.");
            return false;
        }
        if text.starts_with('/') {
            let word = text.split_whitespace().next().unwrap_or_default();
            // `/new@the_bot`, as Telegram writes it at times.
            self.command(word.split('@').next().unwrap_or(word));
            return false;
        }
        let asked = self.hub.ask(&self.channel(), Ask::Prompt {
            place: self.place(),
            text: text.to_owned(),
        });
        if !asked {
            self.reply("The chats take nothing right now. Try again in a moment.");
            return false;
        }
        self.typing(true);
        if !self.record.busy {
            self.record.busy = true;
            self.note();
        }
        false
    }

    fn command(&mut self, command: &str) {
        match command {
            "/new" => {
                self.record.chat = None;
                self.thread = self.hub.fresh();
                self.note();
                self.reply("Your next message starts a new chat.");
            },
            "/stop" => {
                let place = self.place();
                if !self.hub.ask(&self.channel(), Ask::Stop { place }) {
                    self.reply("Nothing is running.");
                }
            },
            "/start" | "/help" => self.reply(&format!(
                "Write to talk with {}. /new starts another chat, /stop stops the agent. What needs your permission waits for you in the app.",
                self.title
            )),
            _ => self.reply("I know /new, /stop and /help."),
        }
    }

    /// Someone wrote while nobody is paired: only a Start with the link's code
    /// means anything.
    fn started(&mut self, from: Person, text: &str) {
        let now = Instant::now();
        let Some(pairing) = (self.pairing.as_mut())
            .filter(|pairing| pairing.person.is_none() && now < pairing.until)
        else {
            return;
        };
        if text.strip_prefix("/start ") != Some(pairing.code.as_str()) {
            return;
        }
        let id = from.id;
        pairing.person = Some(from);
        // The rest of the ten minutes is for the yes.
        self.say(
            id,
            &format!(
                "Now confirm this account in {}, on your computer.",
                self.title
            ),
        );
    }

    fn told(&mut self, told: Told) {
        let more = match &told {
            Told::Answer { more, .. } | Told::Problem { more, .. } => Some(*more),
            _ => None,
        };
        if let Some(more) = more {
            self.typing(more);
            if self.record.busy != more {
                self.record.busy = more;
                self.note();
            }
        }
        match told {
            Told::Answer { text, .. } => self.reply(&text),
            Told::Problem { why, .. } => self.reply(&why),
            Told::Started { thread, chat } => {
                // After a `/new`, the next message is for another.
                if thread == self.thread {
                    self.record.chat = Some(chat);
                    self.note();
                }
            },
            Told::Working => self.typing(true),
            Told::Gone => self.typing(false),
            Told::Back => self.owed("had to start its chats again"),
            Told::Asks {
                agent,
                what,
                question,
            } => {
                self.typing(false);
                let title = &self.title;
                self.reply(&if question {
                    format!("{agent} has a question: {what}\n\nAnswer it in {title} on your computer.")
                } else {
                    format!("{agent} asks for your permission: {what}\n\nAllow or refuse it in {title} on your computer.")
                });
            },
        }
    }

    fn drain(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Act { act, reply } => drop(reply.send(self.act(act))),
                Event::Checked {
                    attempt,
                    token,
                    result,
                } => self.checked(attempt, token, result),
                Event::Heard { listener, news } => {
                    // One stopped since may still have had something.
                    if self.listening.is_some() && listener == self.listeners {
                        self.heard(news);
                    }
                },
                Event::Listed(reply) => drop(reply.send(self.connected())),
                Event::Told { pairing, told } => {
                    if pairing == self.paired {
                        self.told(told);
                    }
                },
            }
        }
    }

    /// How it stands, for the page that connects it.
    fn stands(&self) -> Value {
        let person = |person: &Person| {
            json!({
                "id": person.id.to_string(), "name": person.name, "username": person.username,
            })
        };
        let waiting = self.pairing.as_ref().and_then(|p| p.person.as_ref());
        let step = if self.record.person.is_some() {
            "done"
        } else if waiting.is_some() {
            "confirm"
        } else if self.record.token.is_some() {
            "pair"
        } else {
            "bot"
        };
        let bot = self.record.bot.as_ref();
        let link = (self.pairing.as_ref())
            .filter(|_| step == "pair")
            .zip(bot)
            .map(|(pairing, bot)| format!("https://t.me/{}?start={}", bot.username, pairing.code));
        json!({
            "step": step,
            "busy": self.checking.is_some(),
            "unread": self.unread.is_some(),
            "error": self.error.as_ref().or(self.unread.as_ref()),
            "trouble": self.trouble,
            "bot": bot.map(|bot| format!("@{}", bot.username)),
            "link": link,
            "expired": self.expired,
            "person": waiting.map(person),
        })
    }

    /// Tells the page, the mods and Settings what changed.
    fn publish(&mut self, host: &Handle) {
        let stands = self.stands();
        if stands != self.shown {
            self.shown = stands;
            self.show(host);
        }
        if self.relisted() && self.added.is_some() {
            moonframe_connections::shared().changed();
        }
        let connected = self.record.person.is_some();
        if self.published != Some(connected) {
            self.published = Some(connected);
            host.publish_json(&json!({ "available": true, "connected": connected }));
        }
    }

    fn show(&self, host: &Handle) {
        let Some((origin, to)) = &self.viewer else {
            return;
        };
        if let Ok(data) = from_json(&json!({ "telegram": self.shown })) {
            host.send_to_origin(*origin, to, data);
        }
    }

    fn after(&mut self, host: &Handle) {
        if self
            .pairing
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.until)
        {
            self.pairing = None;
            self.expired = true;
        }
        self.hear(host);
        self.listen(host);
        self.publish(host);
    }
}

/// One that takes its place has another name with the chats, and could not take
/// back what this one asked.
impl Drop for Telegram {
    fn drop(&mut self) {
        self.hub.ask(&self.channel(), Ask::Leave);
    }
}

/// Whether its sender wrote `message`, and not someone whose words they passed
/// on, or a bot they wrote through.
fn own_words(message: &Value) -> bool {
    // The later ones are from before `forward_origin`.
    ["forward_origin", "forward_date", "via_bot"]
        .iter()
        .all(|key| message[key].is_null())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl Native for Telegram {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.keepers = Mods::from_settings(host.settings(), "keepers");
        if let Some(title) = to_json(host.settings())["title"].as_str() {
            title.clone_into(&mut self.title);
        }
        if self.keep.is_none() {
            self.keep = Some(Box::new(Secrets(host.clone())));
        }
        self.load();
        self.voice = Voice::start(self.call.clone());
        self.added = Some(connected::add(self.sender.clone(), host.clone()));
        // Its answer was for an app that is gone.
        self.owed("was closed");
        self.after(host);
        Ok(())
    }

    /// Only a link runs out by the clock.
    fn needs_tick(&self) -> bool {
        self.pairing.is_some()
    }

    fn tick(&mut self, host: &Handle) {
        self.drain();
        self.after(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // A view reading `app.telegram` is no message of the user's.
        if !self.keepers.allows(from) {
            return;
        }
        self.drain();
        let message = to_json(&message);
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let on = |key: &str| message.get(key) == Some(&Value::Bool(true));
        if on("look") {
            self.viewer = Some((host.origin(), from.to_owned()));
            self.load_again();
            // One closed midway goes on where it was.
            let unpaired = self.record.token.is_some() && self.record.person.is_none();
            if unpaired && self.pairing.is_none() && !self.expired {
                self.pair();
            }
            self.shown = Value::Null;
        } else if on("read") {
            self.error = None;
            self.load_again();
        } else if let Some(token) = text("connect") {
            self.connect(host, token);
        } else if on("pair") || on("refuse") {
            self.error = None;
            self.pair();
        } else if let Some(id) = text("confirm") {
            self.confirm(id);
        } else if on("forget")
            && self.record.person.is_none()
            && let Err(error) = self.forget()
        {
            self.error = Some(error);
        }
        self.after(host);
    }
}

/// What Telegram said, as the user reads it.
fn trouble(fault: &Fault) -> Option<String> {
    match fault {
        Fault::Busy => Some(
            "Another app reads this bot's messages. Use a bot of its own for each app.".to_owned(),
        ),
        Fault::Unreachable => Some("Telegram can't be reached. Trying again.".to_owned()),
        Fault::Bad(_) | Fault::Later(_) | Fault::Refused => None,
    }
}
