//! Single-source-of-truth keymap for Moonmail.
//!
//! Every keyboard shortcut in Moonmail — menus, tooltips, triage keys, and the
//! in-app shortcuts sheet — is declared once in [`ACTIONS`]. Platform-aware
//! clash detection and OS-reserved key guards run over all desktop targets so
//! conflicts and unsafe bindings are caught at test time.

use {
    serde::{Deserialize, Serialize},
    std::{collections::BTreeMap, fmt},
};

mod actions;
pub use actions::ACTIONS;

/// Desktop platform for resolving `secondary` and OS-reserved shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    MacOs,
    Linux,
    Windows,
}

impl Platform {
    pub const ALL: &[Self] = &[Self::MacOs, Self::Linux, Self::Windows];

    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
        }
    }
}

/// UI context where a shortcut is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Active across the app (main window and secondary windows).
    Global,
    /// Active in the message list pane.
    MailList,
    /// Active in the message reader pane (visible beside the message list).
    Reader,
    /// Active in the composer window (typing scope).
    Composer,
    /// Active in the calendar view.
    Calendar,
}

impl Scope {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::MailList => "mail_list",
            Self::Reader => "reader",
            Self::Composer => "composer",
            Self::Calendar => "calendar",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::MailList => "Mail list",
            Self::Reader => "Reader",
            Self::Composer => "Composer",
            Self::Calendar => "Calendar",
        }
    }

    /// Two scopes overlap when both can receive keystrokes at the same time.
    /// Mail list and reader share the split workspace; calendar and composer
    /// are separate views/windows.
    pub const fn overlaps(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Global, _)
                | (_, Self::Global)
                | (Self::MailList | Self::Reader, Self::MailList | Self::Reader)
                | (Self::Composer, Self::Composer)
                | (Self::Calendar, Self::Calendar)
        )
    }

    /// True when bare printable keys belong to text entry in this scope.
    pub const fn is_typing(self) -> bool {
        matches!(self, Self::Composer)
    }
}

/// Named non-character keys supported by Moonframe.
const NAMED_KEYS: &[&str] = &[
    "escape",
    "enter",
    "tab",
    "space",
    "backspace",
    "delete",
    "insert",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
];

/// Control keys reserved for list/editor navigation that user custom bindings
/// may not steal.
const RESERVED_NAVIGATION_KEYS: &[&str] = &[
    "escape", "tab", "enter", "space", "up", "down", "left", "right", "home", "end",
];

/// Errors produced when parsing or validating a shortcut chord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeymapError {
    Empty,
    UnknownModifier(String),
    DuplicateModifier(String),
    UnknownKey(String),
    UppercaseKey(String),
    UnknownAction(String),
    OsReserved {
        chord: String,
        platform: Platform,
        reason: &'static str,
    },
    TypingKeyInTypingScope {
        chord: String,
        scope: Scope,
    },
    ReservedControlKey(String),
    Conflict {
        chord: String,
        existing_action: String,
        scope: Scope,
    },
}

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "shortcut cannot be empty"),
            Self::UnknownModifier(m) => write!(f, "unknown modifier `{m}`"),
            Self::DuplicateModifier(m) => write!(f, "duplicate modifier `{m}`"),
            Self::UnknownKey(k) => write!(f, "unknown key `{k}`"),
            Self::UppercaseKey(k) => write!(f, "key `{k}` must be lowercase"),
            Self::UnknownAction(id) => write!(f, "unknown keymap action `{id}`"),
            Self::OsReserved {
                chord,
                platform,
                reason,
            } => write!(
                f,
                "shortcut `{chord}` is reserved by {} ({reason})",
                platform.name()
            ),
            Self::TypingKeyInTypingScope { chord, scope } => write!(
                f,
                "shortcut `{chord}` types text and cannot be bound in {}",
                scope.label()
            ),
            Self::ReservedControlKey(chord) => {
                write!(f, "shortcut `{chord}` is reserved for standard controls")
            },
            Self::Conflict {
                chord,
                existing_action,
                scope,
            } => write!(
                f,
                "shortcut `{chord}` conflicts with `{existing_action}` in {}",
                scope.label()
            ),
        }
    }
}

impl std::error::Error for KeymapError {}

/// A parsed keyboard shortcut chord in Moonframe syntax.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    /// `cmd` on macOS, `ctrl` on Linux and Windows.
    pub secondary: bool,
    pub key: String,
}

/// Platform-resolved modifiers and key used for exact conflict comparison.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanonicalChord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    pub key: String,
}

impl KeyChord {
    /// Parse Moonframe chord syntax (e.g. `secondary-shift-a`, `secondary--`, `j`, `?`).
    pub fn parse(raw: &str) -> Result<Self, KeymapError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(KeymapError::Empty);
        }
        let (modifiers, key) = match trimmed.strip_suffix("--") {
            Some(modifiers) => (modifiers, "-"),
            None if trimmed == "-" => ("", "-"),
            None => match trimmed.rsplit_once('-') {
                Some((modifiers, key)) => (modifiers, key),
                None => ("", trimmed),
            },
        };
        let mut chord = Self {
            ctrl: false,
            alt: false,
            shift: false,
            cmd: false,
            secondary: false,
            key: key.to_owned(),
        };
        for modifier in modifiers.split('-').filter(|part| !part.is_empty()) {
            let slot = match modifier {
                "ctrl" => &mut chord.ctrl,
                "alt" => &mut chord.alt,
                "shift" => &mut chord.shift,
                "cmd" => &mut chord.cmd,
                "secondary" => &mut chord.secondary,
                other => return Err(KeymapError::UnknownModifier(other.to_owned())),
            };
            if *slot {
                return Err(KeymapError::DuplicateModifier(modifier.to_owned()));
            }
            *slot = true;
        }
        validate_key(key)?;
        Ok(chord)
    }

    /// Resolve `secondary` for `platform`.
    pub fn canonical_for(&self, platform: Platform) -> CanonicalChord {
        let mac = platform == Platform::MacOs;
        CanonicalChord {
            ctrl: self.ctrl || (self.secondary && !mac),
            alt: self.alt,
            shift: self.shift,
            cmd: self.cmd || (self.secondary && mac),
            key: self.key.clone(),
        }
    }

    /// True if pressing this chord types a character into an input field.
    /// On macOS, Option+printable also types accented/special characters.
    pub fn is_typing_key(&self, platform: Platform) -> bool {
        let printable = self.key == "space" || self.key.chars().count() == 1;
        if !printable {
            return false;
        }
        let c = self.canonical_for(platform);
        if platform == Platform::MacOs {
            !(c.ctrl || c.cmd)
        } else {
            !(c.ctrl || c.alt || c.cmd)
        }
    }

    /// True if this chord belongs to standard navigation or text-editing controls.
    pub fn is_reserved_control_key(&self, platform: Platform) -> bool {
        let c = self.canonical_for(platform);
        if !c.ctrl && !c.alt && !c.cmd && RESERVED_NAVIGATION_KEYS.contains(&c.key.as_str()) {
            return true;
        }
        let primary = if platform == Platform::MacOs {
            c.cmd && !c.ctrl && !c.alt
        } else {
            c.ctrl && !c.cmd && !c.alt
        };
        primary && matches!(c.key.as_str(), "c" | "x" | "v" | "z" | "y" | "a")
    }

    /// Returns a human-readable reason if the OS intercepts or reserves this chord.
    pub fn os_reserved_reason(&self, platform: Platform) -> Option<&'static str> {
        let c = self.canonical_for(platform);
        match platform {
            Platform::MacOs => match (c.ctrl, c.alt, c.shift, c.cmd, c.key.as_str()) {
                (false, false, true, true, "q") => Some("macOS Log Out"),
                (true, false, false, true, "q") => Some("macOS Lock Screen"),
                (false, true, false, true, "escape") => Some("macOS Force Quit"),
                (false, false, _, true, "tab") => Some("macOS App Switcher"),
                (false, false, _, true, "`") => Some("macOS Window Switcher"),
                (false, _, false, true, "h") => Some("macOS Hide Application"),
                (false, false, false, true, "q") => Some("macOS Quit Application"),
                (false, _, false, true, "space") => Some("macOS Spotlight"),
                (true, _, false, false, "space") => Some("macOS Input Source"),
                (false, false, true, true, "3" | "4" | "5" | "6") => Some("macOS Screenshot"),
                (true, false, false, false, "up" | "down" | "left" | "right") => {
                    Some("macOS Mission Control")
                },
                _ => None,
            },
            Platform::Linux => {
                if c.cmd {
                    return Some("Linux desktop Super key");
                }
                match (c.ctrl, c.alt, c.shift, c.key.as_str()) {
                    (false, true, _, "tab") => Some("Linux window switcher"),
                    (false, true, false, "f4") => Some("Linux close window"),
                    (false, true, false, "space") => Some("Linux window menu"),
                    (true, true, false, "delete") => Some("Linux session menu"),
                    (true, true, false, "l") => Some("Linux lock screen"),
                    _ => None,
                }
            },
            Platform::Windows => {
                if c.cmd {
                    return Some("Windows shell Win key");
                }
                match (c.ctrl, c.alt, c.shift, c.key.as_str()) {
                    (false, true, _, "tab") => Some("Windows task switcher"),
                    (false, true, false, "f4") => Some("Windows close window"),
                    (false, true, false, "space") => Some("Windows system menu"),
                    (true, true, false, "delete") => Some("Windows security screen"),
                    (true, false, true, "escape") => Some("Windows Task Manager"),
                    _ => None,
                }
            },
        }
    }

    /// Format this chord for tooltips, menu labels, and the shortcuts sheet.
    pub fn display(&self, platform: Platform) -> String {
        let c = self.canonical_for(platform);
        if platform == Platform::MacOs {
            let mut out = String::new();
            if c.ctrl {
                out.push('⌃');
            }
            if c.alt {
                out.push('⌥');
            }
            if c.shift {
                out.push('⇧');
            }
            if c.cmd {
                out.push('⌘');
            }
            out.push_str(&mac_key_glyph(&c.key));
            out
        } else {
            let mut parts = Vec::new();
            if c.ctrl {
                parts.push("Ctrl".to_owned());
            }
            if c.alt {
                parts.push("Alt".to_owned());
            }
            if c.shift {
                parts.push("Shift".to_owned());
            }
            if c.cmd {
                parts.push(if platform == Platform::Windows {
                    "Win".to_owned()
                } else {
                    "Super".to_owned()
                });
            }
            parts.push(desktop_key_label(&c.key));
            parts.join("+")
        }
    }
}

fn validate_key(key: &str) -> Result<(), KeymapError> {
    if key.is_empty() {
        return Err(KeymapError::Empty);
    }
    let mut chars = key.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        if ch.is_ascii_uppercase() {
            return Err(KeymapError::UppercaseKey(key.to_owned()));
        }
        if ch.is_ascii_graphic() {
            return Ok(());
        }
        return Err(KeymapError::UnknownKey(key.to_owned()));
    }
    let is_fn = key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    if is_fn || NAMED_KEYS.contains(&key) {
        Ok(())
    } else {
        Err(KeymapError::UnknownKey(key.to_owned()))
    }
}

fn mac_key_glyph(key: &str) -> String {
    match key {
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "backspace" => "⌫".to_owned(),
        "delete" => "⌦".to_owned(),
        "enter" => "↩".to_owned(),
        "escape" => "⎋".to_owned(),
        "tab" => "⇥".to_owned(),
        "space" => "Space".to_owned(),
        "pageup" => "⇞".to_owned(),
        "pagedown" => "⇟".to_owned(),
        "home" => "↖".to_owned(),
        "end" => "↘".to_owned(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other if other.starts_with('f') => other.to_ascii_uppercase(),
        other => other.to_owned(),
    }
}

fn desktop_key_label(key: &str) -> String {
    match key {
        "up" => "Up".to_owned(),
        "down" => "Down".to_owned(),
        "left" => "Left".to_owned(),
        "right" => "Right".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "delete" => "Del".to_owned(),
        "enter" => "Enter".to_owned(),
        "escape" => "Esc".to_owned(),
        "tab" => "Tab".to_owned(),
        "space" => "Space".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other if other.starts_with('f') => other.to_ascii_uppercase(),
        other => other.to_owned(),
    }
}

/// One action registered in Moonmail's keymap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyAction {
    /// Stable identifier (`<area>.<action>`, e.g. `mail.archive`).
    pub id: &'static str,
    /// Human-readable label shown in menus and the shortcuts sheet.
    pub label: &'static str,
    /// Section heading in the shortcuts help sheet.
    pub category: &'static str,
    /// Scopes where this action can receive its shortcuts.
    pub scopes: &'static [Scope],
    /// Built-in shortcuts in Moonframe chord syntax. The first key is the
    /// primary (menu) binding; additional keys are triage/alternate bindings.
    pub keys: &'static [&'static str],
    /// Optional override for non-macOS platforms when a macOS `secondary-ctrl-*`
    /// chord would collapse onto `ctrl-*` on Linux/Windows.
    pub desktop_keys: Option<&'static [&'static str]>,
}

impl KeyAction {
    /// Effective built-in chords on `platform`.
    pub const fn keys_for(&self, platform: Platform) -> &'static [&'static str] {
        match (platform, self.desktop_keys) {
            (Platform::Linux | Platform::Windows, Some(keys)) => keys,
            _ => self.keys,
        }
    }
}

/// Serializable keymap entry published to Luau for hints and the shortcuts sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeymapEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub scopes: Vec<&'static str>,
    pub keys: Vec<&'static str>,
    pub hints: Vec<String>,
}

/// Serializable keymap payload for UI snapshots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeymapSnapshot {
    pub platform: &'static str,
    pub hints: BTreeMap<&'static str, String>,
    pub all_hints: BTreeMap<&'static str, Vec<String>>,
    pub actions: Vec<KeymapEntry>,
}

/// A validation problem found in the keymap table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyViolation {
    pub platform: Platform,
    pub action: String,
    pub detail: String,
}

impl fmt::Display for KeyViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] {}: {}",
            self.platform.name(),
            self.action,
            self.detail
        )
    }
}

pub const fn actions() -> &'static [KeyAction] {
    ACTIONS
}

pub fn find(id: &str) -> Option<&'static KeyAction> {
    ACTIONS.iter().find(|action| action.id == id)
}

pub fn primary_key(id: &str) -> Option<&'static str> {
    find(id).and_then(|action| action.keys.first().copied())
}

pub fn hint(id: &str, platform: Platform) -> Option<String> {
    let raw = find(id)?.keys_for(platform).first().copied()?;
    let chord = KeyChord::parse(raw).ok()?;
    Some(chord.display(platform))
}

pub fn all_hints(id: &str, platform: Platform) -> Vec<String> {
    find(id)
        .map(|action| {
            action
                .keys_for(platform)
                .iter()
                .filter_map(|raw| {
                    KeyChord::parse(raw)
                        .ok()
                        .map(|chord| chord.display(platform))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Build the full keymap snapshot published to the UI for `platform`.
pub fn snapshot(platform: Platform) -> KeymapSnapshot {
    let mut hints = BTreeMap::new();
    let mut all = BTreeMap::new();
    let mut entries = Vec::with_capacity(ACTIONS.len());
    for action in ACTIONS {
        let rendered = all_hints(action.id, platform);
        if let Some(first) = rendered.first() {
            hints.insert(action.id, first.clone());
        }
        all.insert(action.id, rendered.clone());
        entries.push(KeymapEntry {
            id: action.id,
            label: action.label,
            category: action.category,
            scopes: action.scopes.iter().map(|s| s.id()).collect(),
            keys: action.keys_for(platform).to_vec(),
            hints: rendered,
        });
    }
    KeymapSnapshot {
        platform: platform.name(),
        hints,
        all_hints: all,
        actions: entries,
    }
}

/// Validate a proposed user custom binding against OS guards, typing rules,
/// reserved control keys, and built-in clashes on `platform`.
pub fn validate_user_binding(
    action_id: &str,
    raw_chord: &str,
    platform: Platform,
) -> Result<KeyChord, KeymapError> {
    let action = find(action_id).ok_or_else(|| KeymapError::UnknownAction(action_id.to_owned()))?;
    let chord = KeyChord::parse(raw_chord)?;
    if let Some(reason) = chord.os_reserved_reason(platform) {
        return Err(KeymapError::OsReserved {
            chord: raw_chord.to_owned(),
            platform,
            reason,
        });
    }
    if chord.is_reserved_control_key(platform) {
        return Err(KeymapError::ReservedControlKey(raw_chord.to_owned()));
    }
    for &scope in action.scopes {
        if scope.is_typing() && chord.is_typing_key(platform) {
            return Err(KeymapError::TypingKeyInTypingScope {
                chord: raw_chord.to_owned(),
                scope,
            });
        }
    }
    let canonical = chord.canonical_for(platform);
    for existing in ACTIONS {
        if existing.id == action.id {
            continue;
        }
        let overlapping = action
            .scopes
            .iter()
            .copied()
            .find(|s| existing.scopes.iter().any(|other| s.overlaps(*other)));
        let Some(scope) = overlapping else {
            continue;
        };
        for &raw in existing.keys_for(platform) {
            if let Ok(parsed) = KeyChord::parse(raw)
                && parsed.canonical_for(platform) == canonical
            {
                return Err(KeymapError::Conflict {
                    chord: raw_chord.to_owned(),
                    existing_action: existing.id.to_owned(),
                    scope,
                });
            }
        }
    }
    Ok(chord)
}

/// Verify built-in keymap integrity on `platform`.
pub fn validate_keymap(platform: Platform) -> Vec<KeyViolation> {
    let mut violations = Vec::new();
    let mut seen_ids = BTreeMap::<&str, usize>::new();
    let mut seen_bindings: Vec<(&'static str, &'static [Scope], CanonicalChord, &'static str)> =
        Vec::new();

    for action in ACTIONS {
        let count = seen_ids.entry(action.id).or_insert(0);
        *count += 1;
        if *count > 1 {
            violations.push(KeyViolation {
                platform,
                action: action.id.to_owned(),
                detail: "duplicate action ID".to_owned(),
            });
        }
        if !action.id.contains('.') || action.id.starts_with('.') || action.id.ends_with('.') {
            violations.push(KeyViolation {
                platform,
                action: action.id.to_owned(),
                detail: "action ID must use `<area>.<name>` format".to_owned(),
            });
        }
        if action.scopes.is_empty() {
            violations.push(KeyViolation {
                platform,
                action: action.id.to_owned(),
                detail: "action must declare at least one scope".to_owned(),
            });
        }
        for &raw in action.keys_for(platform) {
            let chord = match KeyChord::parse(raw) {
                Ok(chord) => chord,
                Err(error) => {
                    violations.push(KeyViolation {
                        platform,
                        action: action.id.to_owned(),
                        detail: format!("invalid chord `{raw}`: {error}"),
                    });
                    continue;
                },
            };
            if let Some(reason) = chord.os_reserved_reason(platform) {
                violations.push(KeyViolation {
                    platform,
                    action: action.id.to_owned(),
                    detail: format!("chord `{raw}` is OS-reserved ({reason})"),
                });
            }
            for &scope in action.scopes {
                if scope.is_typing() && chord.is_typing_key(platform) {
                    violations.push(KeyViolation {
                        platform,
                        action: action.id.to_owned(),
                        detail: format!("typing key `{raw}` cannot be bound in {}", scope.label()),
                    });
                }
            }
            let canonical = chord.canonical_for(platform);
            for &(other_id, other_scopes, ref other_canonical, other_raw) in &seen_bindings {
                if other_canonical != &canonical {
                    continue;
                }
                if other_id == action.id {
                    violations.push(KeyViolation {
                        platform,
                        action: action.id.to_owned(),
                        detail: format!("duplicate key `{raw}` on same action"),
                    });
                    continue;
                }
                if let Some(scope) = action
                    .scopes
                    .iter()
                    .copied()
                    .find(|s| other_scopes.iter().any(|o| s.overlaps(*o)))
                {
                    violations.push(KeyViolation {
                        platform,
                        action: action.id.to_owned(),
                        detail: format!(
                            "key `{raw}` clashes with `{other_id}` (`{other_raw}`) in overlapping scope {}",
                            scope.label()
                        ),
                    });
                }
            }
            seen_bindings.push((action.id, action.scopes, canonical, raw));
        }
    }
    violations
}

/// Run [`validate_keymap`] across macOS, Linux, and Windows.
pub fn validate_all_platforms() -> Vec<KeyViolation> {
    let mut violations = Vec::new();
    for &platform in Platform::ALL {
        violations.extend(validate_keymap(platform));
    }
    violations
}

/// Render the authoritative Luau key table embedded in `app/components/keymap.luau`.
/// Tested byte-for-byte by `moonmail-app` so Luau menus never drift from Rust.
pub fn render_luau_table() -> String {
    let mut out = String::from(
        "-- BEGIN GENERATED KEYMAP (moonmail-core/src/keymap.rs)\nlocal ACTIONS = {\n",
    );
    for action in ACTIONS {
        let keys = action
            .keys
            .iter()
            .map(|k| format!("\"{}\"", escape_luau(k)))
            .collect::<Vec<_>>()
            .join(", ");
        let mac_hints = all_hints(action.id, Platform::MacOs)
            .into_iter()
            .map(|h| format!("\"{}\"", escape_luau(&h)))
            .collect::<Vec<_>>()
            .join(", ");
        let desktop_hints = all_hints(action.id, Platform::Linux)
            .into_iter()
            .map(|h| format!("\"{}\"", escape_luau(&h)))
            .collect::<Vec<_>>()
            .join(", ");
        let scopes = action
            .scopes
            .iter()
            .map(|s| format!("\"{}\"", s.id()))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "\t[\"{id}\"] = {{ label = \"{label}\", category = \"{cat}\", scopes = {{ {scopes} }}, keys = {{ {keys} }}, mac = {{ {mac_hints} }}, desktop = {{ {desktop_hints} }} }},\n",
            id = escape_luau(action.id),
            label = escape_luau(action.label),
            cat = escape_luau(action.category),
        ));
    }
    out.push_str("}\n-- END GENERATED KEYMAP\n");
    out
}

fn escape_luau(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_keymap_has_zero_violations_on_every_platform() {
        let violations = validate_all_platforms();
        assert!(
            violations.is_empty(),
            "keymap violations:\n{}",
            violations
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn os_reserved_guards_block_dangerous_shortcuts() {
        let mac_logout = KeyChord::parse("cmd-shift-q");
        assert!(mac_logout.is_ok());
        if let Ok(chord) = mac_logout {
            assert!(chord.os_reserved_reason(Platform::MacOs).is_some());
        }
        assert!(matches!(
            validate_user_binding("mail.archive", "cmd-shift-q", Platform::MacOs),
            Err(KeymapError::OsReserved { .. })
        ));
        assert!(matches!(
            validate_user_binding("mail.archive", "alt-f4", Platform::Windows),
            Err(KeymapError::OsReserved { .. })
        ));
        assert!(matches!(
            validate_user_binding("mail.archive", "cmd-k", Platform::Linux),
            Err(KeymapError::OsReserved { .. })
        ));
    }

    #[test]
    fn typing_and_reserved_control_guards_reject_unsafe_user_keys() {
        assert!(matches!(
            validate_user_binding("composer.send", "e", Platform::MacOs),
            Err(KeymapError::TypingKeyInTypingScope { .. })
        ));
        assert!(matches!(
            validate_user_binding("composer.send", "alt-s", Platform::MacOs),
            Err(KeymapError::TypingKeyInTypingScope { .. })
        ));
        assert!(matches!(
            validate_user_binding("mail.archive", "secondary-c", Platform::MacOs),
            Err(KeymapError::ReservedControlKey(_))
        ));
        assert!(matches!(
            validate_user_binding("mail.archive", "j", Platform::MacOs),
            Err(KeymapError::Conflict { .. })
        ));
    }

    #[test]
    fn non_overlapping_scopes_allow_reusing_keys() {
        // Calendar does not overlap MailList/Reader, so `e` is valid in Calendar.
        assert!(validate_user_binding("calendar.today", "e", Platform::MacOs).is_ok());
        // MailList overlaps Reader, so `e` (mail.archive) conflicts with reader.zoom_actual.
        assert!(matches!(
            validate_user_binding("reader.zoom_actual", "e", Platform::MacOs),
            Err(KeymapError::Conflict { .. })
        ));
    }

    #[test]
    fn display_formats_platform_hints_cleanly() {
        assert_eq!(
            hint("mail.archive", Platform::MacOs).as_deref(),
            Some("⇧⌘A")
        );
        assert_eq!(
            hint("mail.archive", Platform::Linux).as_deref(),
            Some("Ctrl+Shift+A")
        );
        assert_eq!(
            all_hints("mail.next", Platform::MacOs),
            vec!["⌘↓".to_owned(), "J".to_owned()]
        );
        assert_eq!(
            all_hints("help.shortcuts", Platform::MacOs),
            vec!["?".to_owned()]
        );
    }
}
