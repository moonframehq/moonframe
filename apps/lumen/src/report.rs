//! `/report` fills in the repository's own issue form through a link. Lumen
//! sends nothing itself: the user reviews the link here and submits on GitHub.
use {
    crate::{Message, Preview, catalog::THEMES},
    ratatui::crossterm::{
        event::{KeyCode, KeyEvent, KeyModifiers},
        terminal,
    },
    std::{
        borrow::Cow,
        env,
        io::{self, Write},
        process::{Command, Stdio},
        sync::mpsc::SyncSender,
        thread,
    },
    unicode_segmentation::UnicodeSegmentation,
};

// keep-sorted start
#[cfg(test)]
mod tests;
#[cfg(feature = "headless")]
pub mod tool;
// keep-sorted end

pub const COMMAND: &str = "/report";
const FORM: &str = "https://github.com/moonframehq/moonframe/issues/new?template=";
/// Signing in on GitHub encodes the address again, so stay well below the
/// 8 KiB that servers commonly accept.
const LONGEST: usize = 4000;
/// More than any link holds, so text beyond it is always reported as cut.
const TEXT_LIMIT: usize = 2 * LONGEST;

/// The words after `/report`, or None for any other text.
pub fn command(text: &str) -> Option<&str> {
    let text = text.trim();
    let (name, words) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    name.eq_ignore_ascii_case(COMMAND).then_some(words.trim())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    // keep-sorted start
    Bug,
    Idea,
    // keep-sorted end
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    // keep-sorted start
    Copied,
    Failed,
    Opening,
    Reviewing,
    // keep-sorted end
}

/// Words kept for the next `/report`: written by the agent, or by the user
/// before closing the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub kind: Kind,
    pub text: String,
    pub by_agent: bool,
}

/// Exactly what the link holds.
pub struct Review {
    pub link: String,
    pub text: String,
    pub cut: bool,
    /// Form field, label and value. Only the bug form asks for these.
    pub details: Vec<(&'static str, &'static str, String)>,
    pub status: Status,
    /// The bare link, for copying it by hand.
    pub show_link: bool,
}

pub struct Report {
    pub kind: Kind,
    /// The third choice, offered when the agent can write a draft.
    pub ask: bool,
    pub can_ask: bool,
    pub by_agent: bool,
    pub text: String,
    pub review: Option<Review>,
    /// A browser can open on the machine the user sits at.
    pub browser: bool,
}

#[derive(Debug, PartialEq)]
enum Step {
    // keep-sorted start
    Ask,
    Close,
    Copy,
    Draw,
    Ignore,
    Open,
    // keep-sorted end
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The start of `text` that takes at most `room` bytes once encoded.
fn fit(text: &str, mut room: usize) -> &str {
    for (at, glyph) in text.grapheme_indices(true) {
        let Some(left) = room.checked_sub(encode(glyph).len()) else {
            return &text[..at];
        };
        room = left;
    }
    text
}

/// Line breaks survive. Other control codes never reach the form.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|ch| match ch {
            '\r' => '\n',
            '\t' => ' ',
            _ => ch,
        })
        .filter(|ch| *ch == '\n' || !ch.is_control())
        .collect()
}

fn system(theme: &str) -> String {
    let os = match env::consts::OS {
        "linux" => "Linux",
        "macos" => "macOS",
        "windows" => "Windows",
        other => other,
    };
    let terminal: String = if env::var_os("TMUX").is_some() {
        "tmux".into()
    } else {
        env::var("TERM_PROGRAM")
            .or_else(|_| env::var("TERM"))
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_graphic)
            .take(32)
            .collect()
    };
    let mut system = format!("{os} {} · {theme} theme", env::consts::ARCH);
    if let Ok((width, height)) = terminal::size() {
        system.push_str(&format!(" · {width}×{height}"));
    }
    if !terminal.is_empty() {
        system.push_str(" · ");
        system.push_str(&terminal);
    }
    system
}

/// Over SSH a browser would open on the wrong machine. Without a display,
/// xdg-open could start a text browser inside this terminal.
fn has_browser() -> bool {
    let set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    if set("SSH_CONNECTION") || set("SSH_TTY") {
        return false;
    }
    cfg!(any(target_os = "macos", windows)) || set("DISPLAY") || set("WAYLAND_DISPLAY")
}

impl Review {
    fn new(kind: Kind, text: &str, system: String) -> Self {
        let (form, field, details) = match kind {
            Kind::Bug => ("bug_report.yml", "what", vec![
                ("version", "Version", env!("CARGO_PKG_VERSION").to_owned()),
                ("system", "System", system),
            ]),
            Kind::Idea => ("feature_request.yml", "idea", vec![]),
        };
        let mut link = format!("{FORM}{form}&app=Lumen");
        for (id, _, value) in &details {
            link.push_str(&format!("&{id}={}", encode(value)));
        }
        let text = text.trim();
        let mut shared = "";
        if !text.is_empty() {
            link.push_str(&format!("&{field}="));
            shared = fit(text, LONGEST.saturating_sub(link.len()));
            link.push_str(&encode(shared));
        }
        Self {
            link,
            text: shared.to_owned(),
            cut: shared.len() < text.len(),
            details,
            status: Status::Reviewing,
            show_link: false,
        }
    }
}

impl Report {
    pub fn new(text: &str) -> Self {
        let mut report = Self {
            kind: Kind::Bug,
            ask: false,
            can_ask: false,
            by_agent: false,
            text: String::new(),
            review: None,
            browser: has_browser(),
        };
        report.edit(Some(text));
        report
    }

    fn choose(&mut self, back: bool) {
        let count = 2 + usize::from(self.can_ask);
        let now = match self.kind {
            _ if self.ask => 2,
            Kind::Bug => 0,
            Kind::Idea => 1,
        };
        let next =
            (now + if back {
                count - 1
            } else {
                1
            }) % count;
        self.ask = next == 2;
        self.kind = if next == 1 {
            Kind::Idea
        } else {
            Kind::Bug
        };
    }

    fn sent(&self) -> bool {
        let status = self.review.as_ref().map(|review| review.status);
        matches!(status, Some(Status::Copied | Status::Opening))
    }

    pub fn edit(&mut self, text: Option<&str>) -> bool {
        if self.review.is_some() {
            return false;
        }
        let before = self.text.len();
        if let Some(text) = text {
            for glyph in clean(text).graphemes(true) {
                if self.text.len() + glyph.len() > TEXT_LIMIT {
                    break;
                }
                self.text.push_str(glyph);
            }
        } else if let Some((at, _)) = self.text.grapheme_indices(true).next_back() {
            self.text.truncate(at);
        }
        self.by_agent &= !self.text.is_empty();
        self.text.len() != before
    }

    fn key(&mut self, key: KeyEvent, system: impl FnOnce() -> String) -> Step {
        use KeyCode::*;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code != Char('u') || self.review.is_some() || self.text.is_empty() {
                return Step::Ignore;
            }
            self.text.clear();
            self.by_agent = false;
            return Step::Draw;
        }
        let sent = self.sent();
        let Some(review) = &mut self.review else {
            match key.code {
                Esc => return Step::Close,
                Enter if self.ask => return Step::Ask,
                Enter => self.review = Some(Review::new(self.kind, &self.text, system())),
                Up | BackTab => self.choose(true),
                Down | Tab => self.choose(false),
                Backspace if self.edit(None) => {},
                Char(ch) if self.edit(Some(ch.encode_utf8(&mut [0; 4]))) => {},
                _ => return Step::Ignore,
            }
            return Step::Draw;
        };
        match key.code {
            Char('c' | 'C') => {
                review.status = Status::Copied;
                Step::Copy
            },
            Esc if review.show_link => {
                review.show_link = false;
                Step::Draw
            },
            Esc if sent => Step::Close,
            Esc => {
                self.review = None;
                Step::Draw
            },
            Enter if review.show_link || review.status == Status::Opening => Step::Ignore,
            Enter if self.browser => {
                review.status = Status::Opening;
                Step::Open
            },
            Enter => {
                review.show_link = true;
                Step::Draw
            },
            _ => Step::Ignore,
        }
    }

    /// No browser took the link, so Enter shows it from now on.
    pub fn failed(&mut self) -> bool {
        let Some(review) = &mut self.review else {
            return false;
        };
        if review.status != Status::Opening {
            return false;
        }
        review.status = Status::Failed;
        self.browser = false;
        true
    }
}

impl Preview {
    /// Words typed now win over a kept draft, which stays for another time.
    pub fn open_report(&mut self, words: &str) {
        let mut report = Report::new(words);
        if words.is_empty()
            && let Some(draft) = self.report_draft.take()
        {
            report.kind = draft.kind;
            report.by_agent = draft.by_agent;
            report.text = draft.text;
            // The text field shows one line. Start where all of it is visible.
            if report.by_agent {
                let system = system(THEMES[self.state.theme].name);
                report.review = Some(Review::new(report.kind, &report.text, system));
            }
        }
        #[cfg(feature = "headless")]
        if let Some(chat) = &self.live {
            report.can_ask = chat.can_draft_report();
        }
        self.report = Some(report);
    }

    /// Handle a key while a report is open, and say whether to redraw.
    pub fn report_key(
        &mut self,
        key: KeyEvent,
        tx: &SyncSender<Message>,
    ) -> io::Result<Option<bool>> {
        let Some(report) = &mut self.report else {
            return Ok(None);
        };
        let step = report.key(key, || system(THEMES[self.state.theme].name));
        let link = report.review.as_ref().map(|review| review.link.as_str());
        match (&step, link) {
            (Step::Close, _) => {
                if let Some(report) = self.report.take()
                    && !report.sent()
                    && !report.text.trim().is_empty()
                {
                    self.report_draft = Some(Draft {
                        kind: report.kind,
                        text: report.text,
                        by_agent: report.by_agent,
                    });
                }
            },
            #[cfg(feature = "headless")]
            (Step::Ask, _) => {
                let mut prompt = tool::prompt(&report.text);
                self.report = None;
                if let Some(chat) = &mut self.live {
                    chat.submit(&mut prompt);
                }
            },
            (Step::Copy, Some(link)) => copy(link, &mut io::stdout())?,
            (Step::Open, Some(link)) => open(link.to_owned(), tx.clone()),
            _ => {},
        }
        Ok(Some(step != Step::Ignore))
    }
}

/// Only a failure needs a message. Some openers live as long as the browser.
fn open(link: String, tx: SyncSender<Message>) {
    thread::spawn(move || {
        let mut command = if cfg!(target_os = "macos") {
            Command::new("open")
        } else if cfg!(windows) {
            let mut command = Command::new("rundll32");
            command.arg("url.dll,FileProtocolHandler");
            command
        } else {
            Command::new("xdg-open")
        };
        // Closing this terminal must not close the browser.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let status = command
            .arg(link)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !status.is_ok_and(|status| status.success()) {
            let _ = tx.send(Message::ReportFailed);
        }
    });
}

/// OSC 52 reaches the clipboard of the user's own terminal, also over SSH.
/// Terminals do not confirm it and some ignore it.
fn copy(link: &str, out: &mut impl Write) -> io::Result<()> {
    let sequence = format!("\x1b]52;c;{}\x07", base64(link.as_bytes()));
    out.write_all(sequence.as_bytes())?;
    if env::var_os("TMUX").is_some() {
        // tmux takes the plain form with `set-clipboard on`, and passes
        // this one through with `allow-passthrough on`.
        let inner = sequence.replace('\x1b', "\x1b\x1b");
        write!(out, "\x1bPtmux;{inner}\x1b\\")?;
    }
    out.flush()
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |i| u32::from(chunk.get(i).copied().unwrap_or_default());
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                DIGITS[(bits >> (18 - 6 * i) & 63) as usize].into()
            } else {
                '='
            });
        }
    }
    out
}

/// One line for the text field.
pub fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains('\n') {
        Cow::Owned(text.replace('\n', "↵"))
    } else {
        Cow::Borrowed(text)
    }
}
