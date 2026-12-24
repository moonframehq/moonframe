//! A mod's view reduced to an icon: its icons, colors and rhythm, with text
//! as bars, for a place too small to draw the view itself. It is data, with
//! theme colors by name, so it can be published and drawn in any theme.

use {
    crate::{
        Color, Direction, IconName, Instance, Look, Node, Paint, Part, Resolved, Rules, Shade,
        Stack, States, Text, Token, Tone, Variant, Workspace,
    },
    serde::{Deserialize, Serialize},
};

/// Lines a page has room for.
const LINES: usize = 5;
/// Pieces a line has room for.
const PIECES: usize = 4;
/// Characters of a word small enough to read: `14:22`, `68%`.
const WORD: usize = 5;
/// The characters a full bar stands for.
const FULL: f32 = 26.0;
/// How far down a view is read.
const DEPTH: usize = 48;

/// A color, written as in a stylesheet: `accent/16`, `#fde68a`, or
/// `#light #dark` when they differ.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Ink(pub Color);

impl Ink {
    pub(crate) const FOREGROUND: Self = Self::token(Token::Foreground);
    pub(crate) const MUTED: Self = Self::token(Token::MutedForeground);

    pub(crate) const fn token(token: Token) -> Self {
        Self(Color {
            paint: Paint::Token(token),
            alpha: 1.0,
        })
    }

    pub(crate) fn faded(self, by: f32) -> Self {
        Self(Color {
            alpha: self.0.alpha * by,
            ..self.0
        })
    }

    /// Whether it shows at all.
    pub(crate) fn shows(self) -> bool {
        self.0.alpha > 0.02
            && !matches!(self.0.paint, Paint::Fixed(shade) if shade.light & 0xff == 0)
    }
}

impl From<Ink> for String {
    fn from(Ink(color): Ink) -> Self {
        let mut text = match color.paint {
            Paint::Token(token) => token.name().to_owned(),
            Paint::Fixed(Shade { light, dark }) if light == dark => format!("#{light:08x}"),
            Paint::Fixed(Shade { light, dark }) => format!("#{light:08x} #{dark:08x}"),
        };
        let percent = (color.alpha.clamp(0.0, 1.0) * 100.0).round();
        if percent < 100.0 {
            text.push_str(&format!("/{percent}"));
        }
        text
    }
}

impl TryFrom<String> for Ink {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let wrong = || format!("`{text}` is not a color");
        let hex = |part: &str| {
            let digits = part.strip_prefix('#')?;
            let known = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
            match digits.len() {
                6 if known => u32::from_str_radix(&format!("{digits}ff"), 16).ok(),
                8 if known => u32::from_str_radix(digits, 16).ok(),
                _ => None,
            }
        };
        let (name, alpha) = match text.split_once('/') {
            None => (text.as_str(), 1.0),
            Some((name, percent)) => {
                let percent = percent.parse::<u8>().ok().filter(|percent| *percent <= 100);
                (name, f32::from(percent.ok_or_else(wrong)?) / 100.0)
            },
        };
        let paint = if let Some(token) = Token::parse(name) {
            Paint::Token(token)
        } else {
            let (light, dark) = name.split_once(' ').unwrap_or((name, name));
            Paint::Fixed(Shade {
                light: hex(light).ok_or_else(wrong)?,
                dark: hex(dark).ok_or_else(wrong)?,
            })
        };
        Ok(Self(Color { paint, alpha }))
    }
}

/// One thing on a line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Piece {
    // keep-sorted start
    /// Text, as long as `width` says, from 0 to 1.
    Bar { width: f32, ink: Ink },
    /// A small round mark, such as a status.
    Dot { ink: Ink },
    /// An icon by the name `ui.icon` takes.
    Icon { name: String, ink: Ink },
    /// A bar filled to `full`, from 0 to 1.
    Meter { full: f32, ink: Ink },
    /// Text short enough to read.
    Word { text: String, ink: Ink },
    // keep-sorted end
}

/// Lines on a background of their own, or on the page's when it has none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<Ink>,
    pub lines: Vec<Vec<Piece>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Miniature {
    /// A view of one line, such as a status bar's: its one or two telling
    /// pieces, large.
    Mark(Vec<Piece>),
    /// A view of several: its first lines, top to bottom.
    Page(Vec<Card>),
}

impl Miniature {
    /// The mod `name`'s view as `workspace` last drew it; none when it
    /// draws nothing, or only its plugin's settings.
    pub fn of(workspace: &Workspace, name: &str) -> Option<Self> {
        let slot = workspace.slot(name)?;
        if slot.meta()?.region.as_deref() == Some("settings") {
            return None;
        }
        let mut reader = Reader {
            workspace,
            cards: Vec::new(),
        };
        let at = At {
            owner: name,
            rules: slot.rules(),
            ink: Ink::FOREGROUND,
            depth: 0,
        };
        reader.block(slot.view()?, at, true);
        Self::from_cards(reader.cards)
    }

    fn from_cards(mut cards: Vec<Card>) -> Option<Self> {
        cards.retain(|card| !card.lines.is_empty());
        if let [card] = cards.as_mut_slice()
            && let [line] = card.lines.as_mut_slice()
        {
            return Some(Self::Mark(telling(std::mem::take(line))));
        }
        (!cards.is_empty()).then_some(Self::Page(cards))
    }

    /// Whether it is one [`Miniature::of`] could have made: a published
    /// one may be anything.
    pub fn sound(&self) -> bool {
        let share = |value: f32| (0.0..=1.0).contains(&value);
        let piece = |piece: &Piece| match piece {
            Piece::Bar { width, .. } => share(*width),
            Piece::Dot { .. } => true,
            Piece::Icon { name, .. } => IconName::new(name).is_some(),
            Piece::Meter { full, .. } => share(*full),
            Piece::Word { text, .. } => text.chars().count() <= WORD && text.chars().all(plain),
        };
        let line = |line: &Vec<Piece>| (1..=PIECES).contains(&line.len()) && line.iter().all(piece);
        match self {
            Self::Mark(pieces) => line(pieces),
            Self::Page(cards) => {
                let lines = cards.iter().map(|card| card.lines.len()).sum();
                (1..=LINES).contains(&lines)
                    && cards.iter().all(|card| !card.lines.is_empty())
                    && cards.iter().flat_map(|card| &card.lines).all(line)
            },
        }
    }
}

/// The pieces of a one-line view worth drawing large: its icon, then what
/// it measures or says.
fn telling(line: Vec<Piece>) -> Vec<Piece> {
    let find = |wanted: fn(&Piece) -> bool| line.iter().find(|piece| wanted(piece)).cloned();
    let icon = find(|piece| matches!(piece, Piece::Icon { .. }))
        .or_else(|| find(|piece| matches!(piece, Piece::Dot { .. })));
    let says = find(|piece| matches!(piece, Piece::Meter { .. }))
        .or_else(|| find(|piece| matches!(piece, Piece::Word { .. })))
        .or_else(|| find(|piece| matches!(piece, Piece::Bar { .. })));
    icon.into_iter().chain(says).collect()
}

/// Where in a view the reader is.
#[derive(Clone, Copy)]
struct At<'a> {
    owner: &'a str,
    rules: &'a Rules,
    /// The color text inherits here.
    ink: Ink,
    depth: usize,
}

struct Reader<'a> {
    workspace: &'a Workspace,
    cards: Vec<Card>,
}

impl<'a> Reader<'a> {
    fn full(&self) -> bool {
        self.cards
            .iter()
            .map(|card| card.lines.len())
            .sum::<usize>()
            >= LINES
    }

    fn look(&self, part: Part, look: &Look, selected: bool, at: At) -> Resolved {
        let states = States {
            selected,
            ..States::default()
        };
        self.workspace
            .stylesheet()
            .resolve_in(part, look, states, at.rules)
    }

    fn stack(&self, stack: &Stack, at: At<'a>) -> (Resolved, At<'a>) {
        let part = match stack.direction {
            Direction::Row => Part::Row,
            Direction::Column => Part::Column,
        };
        let look = self.look(part, &stack.look, stack.selected, at);
        let ink = look.base.color.map_or(at.ink, Ink);
        (look, At {
            ink,
            depth: at.depth + 1,
            ..at
        })
    }

    /// What `node` stands for, when another view is drawn in its place.
    fn mounted(&self, node: &Node, at: At<'a>) -> Option<(&'a Node, At<'a>)> {
        let workspace = self.workspace;
        let (owner, slot) = match node {
            Node::Mount(name) => workspace
                .mod_names()
                .find(|known| known == name)
                .and_then(|known| Some((known, workspace.slot(known)?)))?,
            Node::Instance(instance) => self.instance(at.owner, instance)?,
            _ => return None,
        };
        let at = At {
            owner,
            rules: slot.rules(),
            depth: at.depth + 1,
            ..at
        };
        Some((slot.view()?, at))
    }

    fn instance(&self, owner: &str, instance: &Instance) -> Option<(&'a str, &'a crate::Slot)> {
        self.workspace.instance(owner, instance)
    }

    /// Adds the lines of `node`, which may hold several. The `root`'s own
    /// background is the page's.
    fn block(&mut self, node: &Node, at: At<'a>, root: bool) {
        if self.full() || at.depth > DEPTH {
            return;
        }
        if let Some((view, at)) = self.mounted(node, at) {
            return self.block(view, at, root);
        }
        match node {
            Node::Stack(stack) => {
                let (look, inside) = self.stack(stack, at);
                if look.base.opacity.is_some_and(|opacity| opacity < 0.1) {
                    return;
                }
                let tall = self.tall(node, at);
                let card = look.base.background.map(Ink).filter(|ink| ink.shows());
                if tall <= 1 || (stack.direction == Direction::Row && tall <= 3) {
                    self.line(node, at, card.filter(|_| !root || tall > 1));
                } else if let Some(ink) = card.filter(|_| !root && tall <= 3) {
                    let mut own = Reader {
                        workspace: self.workspace,
                        cards: Vec::new(),
                    };
                    for child in &stack.children {
                        own.block(child, inside, false);
                    }
                    let mut lines: Vec<_> =
                        own.cards.into_iter().flat_map(|card| card.lines).collect();
                    let used: usize = self.cards.iter().map(|card| card.lines.len()).sum();
                    lines.truncate(LINES.saturating_sub(used));
                    self.cards.push(Card {
                        ink: Some(ink),
                        lines,
                    });
                } else {
                    self.blocks(&stack.children, inside);
                }
            },
            Node::Panel(panel) => {
                if let Some(title) = &panel.title {
                    self.push(None, vec![bar(title, at.ink)]);
                }
                self.blocks(&panel.children, at);
            },
            Node::Split(split) => {
                for pane in split.panes.iter().filter(|pane| pane.visible) {
                    self.blocks(&pane.children, at);
                }
            },
            Node::List(list) => self.blocks(&list.rows, at),
            Node::Popover(popover) => self.blocks(&popover.anchor, at),
            Node::Markdown(markdown) => {
                for text in markdown.text.lines().filter(|line| !line.trim().is_empty()) {
                    if self.full() {
                        break;
                    }
                    self.push(None, vec![bar(text, at.ink)]);
                }
            },
            Node::Input(_) => self.push(Some(Ink::MUTED.faded(0.16)), vec![Piece::Bar {
                width: 0.5,
                ink: Ink::MUTED.faded(0.5),
            }]),
            _ => self.line(node, at, None),
        }
    }

    fn blocks(&mut self, nodes: &[Node], at: At<'a>) {
        for node in nodes {
            self.block(node, at, false);
        }
    }

    fn line(&mut self, node: &Node, at: At<'a>, card: Option<Ink>) {
        let mut pieces = Vec::new();
        self.pieces(node, at, &mut pieces);
        self.push(card, pieces);
    }

    fn push(&mut self, card: Option<Ink>, line: Vec<Piece>) {
        if !line.is_empty() && !self.full() {
            self.cards.push(Card {
                ink: card,
                lines: vec![line],
            });
        }
    }

    /// Lines of text stacked in `node`, counted up to four: more is more.
    fn tall(&self, node: &Node, at: At<'a>) -> usize {
        const MORE: usize = 4;
        if at.depth > DEPTH {
            return 0;
        }
        if let Some((view, at)) = self.mounted(node, at) {
            return self.tall(view, at);
        }
        let at = At {
            depth: at.depth + 1,
            ..at
        };
        let sum = |nodes: &[Node]| {
            let mut sum = 0;
            for node in nodes {
                sum += self.tall(node, at);
                if sum >= MORE {
                    break;
                }
            }
            sum
        };
        match node {
            Node::Stack(stack) if stack.children.is_empty() => {
                usize::from(stack.look != Look::default())
            },
            Node::Stack(stack) if meter(stack).is_some() => 1,
            Node::Stack(stack) if stack.direction == Direction::Column => sum(&stack.children),
            Node::Stack(stack) => {
                let tall = stack.children.iter().map(|child| self.tall(child, at));
                tall.max().unwrap_or(0)
            },
            Node::Panel(_) | Node::Split(_) => MORE,
            Node::List(list) => sum(&list.rows),
            Node::Popover(popover) => sum(&popover.anchor),
            Node::Markdown(markdown) => markdown.text.lines().take(MORE).count(),
            Node::Divider | Node::Spacer | Node::Overlay(_) | Node::Problem(_) => 0,
            _ => 1,
        }
    }

    /// Adds what `node` draws on one line: of a column, its first line.
    fn pieces(&self, node: &Node, at: At<'a>, line: &mut Vec<Piece>) {
        if line.len() >= PIECES || at.depth > DEPTH {
            return;
        }
        if let Some((view, at)) = self.mounted(node, at) {
            return self.pieces(view, at, line);
        }
        let stands = |name: &str| Piece::Icon {
            name: name.to_owned(),
            ink: at.ink,
        };
        match node {
            Node::Stack(stack) => self.stacked(stack, at, line),
            Node::Text(text) if !text.text.trim().is_empty() => {
                line.push(self.text(text, at));
            },
            Node::Icon(icon) => {
                let look = self.look(Part::Icon, &icon.look, false, at);
                line.push(Piece::Icon {
                    name: icon.name.name().to_owned(),
                    ink: icon
                        .tone
                        .map(toned)
                        .or(look.base.color.map(Ink))
                        .unwrap_or(at.ink),
                });
            },
            Node::Badge(badge) => {
                let look = self.look(Part::Badge, &badge.look, false, at);
                let ink = badge.tone.map(toned).or(look.base.color.map(Ink));
                line.push(said(&badge.text, ink.unwrap_or(at.ink)));
            },
            Node::Button(button) => {
                let ink = match button.variant {
                    Variant::Primary => Ink::token(Token::Accent),
                    _ => at.ink,
                };
                match &button.icon {
                    Some(icon) => line.push(Piece::Icon {
                        name: icon.name().to_owned(),
                        ink,
                    }),
                    None => line.push(said(&button.label, ink)),
                }
            },
            Node::Item(item) => {
                let look = self.look(Part::Item, &item.look, item.selected, at);
                line.push(bar(&item.label, look.base.color.map_or(at.ink, Ink)));
            },
            Node::Popover(popover) => {
                for node in &popover.anchor {
                    self.pieces(node, at, line);
                }
            },
            Node::Browser(_) => line.push(stands("globe")),
            Node::Document(_) | Node::View(_) => line.push(stands("file-text")),
            Node::Image(_) => line.push(stands("image")),
            Node::Line(_) => line.push(stands("chart-line")),
            Node::Map(_) => line.push(stands("map")),
            Node::Terminal(_) => line.push(stands("terminal")),
            Node::Video(_) => line.push(stands("video")),
            Node::Machine(_) => line.push(stands("monitor")),
            _ => {},
        }
    }

    fn stacked(&self, stack: &Stack, at: At<'a>, line: &mut Vec<Piece>) {
        let (look, inside) = self.stack(stack, at);
        if look.base.opacity.is_some_and(|opacity| opacity < 0.1) {
            return;
        }
        let background = look.base.background.map(Ink).filter(|ink| ink.shows());
        if let Some((full, fill)) = meter(stack) {
            let fill = self.stack(fill, inside).0.base.background.map(Ink);
            if let Some(ink) = fill.filter(|ink| ink.shows()) {
                line.push(Piece::Meter { full, ink });
            }
            return;
        }
        if stack.children.is_empty() {
            let width = stack.frame.width.or(look.base.width);
            if let (Some(ink), Some(width)) = (background, width) {
                line.push(if width <= 14.0 {
                    Piece::Dot { ink }
                } else {
                    Piece::Bar {
                        width: (width / 160.0).clamp(0.15, 1.0),
                        ink,
                    }
                });
            }
            return;
        }
        let from = line.len();
        for child in &stack.children {
            // Of a column, the first line that draws something.
            if stack.direction == Direction::Column && line.len() > from {
                break;
            }
            self.pieces(child, inside, line);
        }
    }

    fn text(&self, text: &Text, at: At<'a>) -> Piece {
        let look = self.look(Part::Text, &text.look, false, at);
        let ink = text.tone.map(toned).or(look.base.color.map(Ink));
        said(&text.text, ink.unwrap_or(at.ink))
    }
}

/// How full the meter `stack` is, and its filled part: a low box that holds
/// one empty box, no wider than itself.
fn meter(stack: &Stack) -> Option<(f32, &Stack)> {
    let [Node::Stack(fill)] = stack.children.as_slice() else {
        return None;
    };
    let height = stack.frame.height.or(stack.look.style.height)?;
    let width = |stack: &Stack| stack.frame.width.or(stack.look.style.width);
    let (whole, part) = (width(stack)?, width(fill)?);
    (fill.children.is_empty() && height <= 16.0 && whole > 0.0 && (0.0..=whole).contains(&part))
        .then_some((part / whole, fill))
}

pub(crate) fn toned(tone: Tone) -> Ink {
    Ink::token(match tone {
        Tone::Normal => Token::Foreground,
        Tone::Muted => Token::MutedForeground,
        Tone::Accent => Token::Accent,
        Tone::Success => Token::Success,
        Tone::Warning => Token::Warning,
        Tone::Danger => Token::Danger,
    })
}

/// Whether it shows as itself, unlike a control or a direction mark.
fn plain(char: char) -> bool {
    char.is_alphanumeric() || matches!(char, ' '..='~' | '°' | '€' | '£')
}

/// `text` itself when it is short and holds a digit, as a reading does;
/// else a bar.
fn said(text: &str, ink: Ink) -> Piece {
    let text = text.trim();
    let reads = text.chars().count() <= WORD
        && text.contains(|c: char| c.is_ascii_digit())
        && text.chars().all(plain);
    if reads {
        Piece::Word {
            text: text.to_owned(),
            ink,
        }
    } else {
        bar(text, ink)
    }
}

fn bar(text: &str, ink: Ink) -> Piece {
    let length = text.trim().chars().take(FULL as usize).count() as f32;
    let width = (length / FULL).clamp(0.2, 1.0);
    // Two decimals: it is published as text.
    let width = (width * 100.0).round() / 100.0;
    // A bar is heavier than the text it stands for.
    let ink = if ink == Ink::FOREGROUND {
        Ink::MUTED.faded(0.7)
    } else if ink == Ink::MUTED {
        ink.faded(0.4)
    } else {
        ink
    };
    Piece::Bar { width, ink }
}
