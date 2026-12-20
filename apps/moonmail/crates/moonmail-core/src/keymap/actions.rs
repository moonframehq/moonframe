//! Authoritative table of Moonmail keyboard actions.
//!
//! Every menu shortcut, toolbar/settings hint, triage key, and shortcuts-sheet
//! row originates here.

use super::{KeyAction, Scope};

const MAIL_SCOPES: &[Scope] = &[Scope::MailList, Scope::Reader];
const MAIN_WINDOW_SCOPES: &[Scope] = &[Scope::MailList, Scope::Reader, Scope::Calendar];

const fn action(
    id: &'static str,
    label: &'static str,
    category: &'static str,
    scopes: &'static [Scope],
    keys: &'static [&'static str],
) -> KeyAction {
    KeyAction {
        id,
        label,
        category,
        scopes,
        keys,
        desktop_keys: None,
    }
}

/// Authoritative list of every keyboard shortcut in Moonmail.
pub const ACTIONS: &[KeyAction] = &[
    // --- Composing ---
    action(
        "mail.compose",
        "New Message",
        "Composing",
        &[Scope::Global],
        &["secondary-n"],
    ),
    action(
        "mail.forward",
        "Forward",
        "Composing",
        MAIL_SCOPES,
        &["secondary-shift-f"],
    ),
    action(
        "composer.send",
        "Send Message",
        "Composing",
        &[Scope::Composer],
        &["secondary-enter"],
    ),
    // --- Navigation ---
    action(
        "mail.next",
        "Next Message",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-down", "j"],
    ),
    action(
        "mail.prev",
        "Previous Message",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-up", "k"],
    ),
    action(
        "mail.next_unread",
        "Next Unread",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-alt-down"],
    ),
    action(
        "mail.prev_unread",
        "Previous Unread",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-alt-up"],
    ),
    action(
        "mail.next_thread",
        "Next Thread",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-shift-down"],
    ),
    action(
        "mail.prev_thread",
        "Previous Thread",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-shift-up"],
    ),
    action(
        "nav.history_back",
        "Back",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-["],
    ),
    action(
        "nav.history_forward",
        "Forward",
        "Navigation",
        MAIL_SCOPES,
        &["secondary-]"],
    ),
    action(
        "mailbox.go_to",
        "Go to Mailbox…",
        "Navigation",
        &[Scope::Global],
        &["secondary-l"],
    ),
    action(
        "mail.search",
        "Find…",
        "Navigation",
        MAIN_WINDOW_SCOPES,
        &["secondary-f", "/"],
    ),
    action(
        "view.command_palette",
        "Command Palette…",
        "Navigation",
        &[Scope::Global],
        &["secondary-k"],
    ),
    action(
        "calendar.today",
        "Jump to Today",
        "Navigation",
        &[Scope::Calendar],
        &["t"],
    ),
    // --- Triage & Filing ---
    action(
        "mail.archive",
        "Archive",
        "Triage & Filing",
        MAIL_SCOPES,
        &["secondary-shift-a", "e"],
    ),
    action(
        "mail.trash",
        "Move to Trash",
        "Triage & Filing",
        MAIL_SCOPES,
        &["backspace"],
    ),
    action(
        "mail.move_to",
        "Move to Mailbox…",
        "Triage & Filing",
        MAIL_SCOPES,
        &["secondary-shift-m"],
    ),
    action(
        "mail.copy_to",
        "Copy to Mailbox…",
        "Triage & Filing",
        MAIL_SCOPES,
        &["secondary-alt-m"],
    ),
    action(
        "mail.toggle_unread",
        "Mark as Unread",
        "Triage & Filing",
        MAIL_SCOPES,
        &["secondary-shift-u"],
    ),
    action(
        "mail.junk",
        "Report Junk",
        "Triage & Filing",
        MAIL_SCOPES,
        &["secondary-shift-j"],
    ),
    action(
        "mail.not_junk",
        "Mark as Not Junk (Move Out of Junk)",
        "Triage & Filing",
        MAIL_SCOPES,
        &["secondary-alt-shift-j"],
    ),
    KeyAction {
        id: "mail.mute_thread",
        label: "Mute Thread",
        category: "Triage & Filing",
        scopes: MAIL_SCOPES,
        keys: &["secondary-ctrl-m"],
        // On Linux/Windows `secondary` resolves to `ctrl`, so `secondary-ctrl-m`
        // would collapse onto `window.minimize` (`Ctrl+M`); use Ctrl+Alt+Shift+M there.
        desktop_keys: Some(&["secondary-alt-shift-m"]),
    },
    action(
        "mail.select_all",
        "Select All Messages",
        "Triage & Filing",
        &[Scope::MailList],
        &["secondary-a"],
    ),
    // --- View & Layout ---
    action(
        "view.toggle_list_position",
        "Toggle Message List Layout",
        "View & Layout",
        &[Scope::Global],
        &["secondary-shift-l"],
    ),
    action(
        "view.layout_mailmate",
        "MailMate Layout",
        "View & Layout",
        &[Scope::Global],
        &["secondary-1"],
    ),
    action(
        "view.layout_mail",
        "Mail.app Layout",
        "View & Layout",
        &[Scope::Global],
        &["secondary-2"],
    ),
    action(
        "view.layout_moonmail",
        "Moonmail Layout",
        "View & Layout",
        &[Scope::Global],
        &["secondary-3"],
    ),
    action(
        "view.layout_zen",
        "Zen Layout",
        "View & Layout",
        &[Scope::Global],
        &["secondary-4"],
    ),
    action(
        "view.toggle_sidebar",
        "Toggle Sidebar",
        "View & Layout",
        &[Scope::Global],
        &["secondary-alt-s"],
    ),
    action(
        "view.toggle_agent",
        "Toggle Assistant",
        "View & Layout",
        &[Scope::Global],
        &["secondary-j"],
    ),
    action(
        "reader.zoom_actual",
        "Actual Size",
        "View & Layout",
        &[Scope::Reader],
        &["secondary-0"],
    ),
    action(
        "reader.zoom_in",
        "Zoom In",
        "View & Layout",
        &[Scope::Reader],
        &["secondary-="],
    ),
    action(
        "reader.zoom_out",
        "Zoom Out",
        "View & Layout",
        &[Scope::Reader],
        &["secondary--"],
    ),
    action(
        "reader.show_raw",
        "Show Raw Message",
        "View & Layout",
        &[Scope::Reader],
        &["secondary-alt-u"],
    ),
    action(
        "reader.message_safety",
        "Message Safety…",
        "View & Layout",
        &[Scope::Reader],
        &["secondary-shift-i"],
    ),
    // --- Mailboxes & Sync ---
    action(
        "mailbox.sync",
        "Sync",
        "Mailboxes & Sync",
        &[Scope::Global],
        &["secondary-r"],
    ),
    // --- Window & Help ---
    action(
        "app.settings",
        "Settings…",
        "Window & Help",
        &[Scope::Global],
        &["secondary-,"],
    ),
    action(
        "window.minimize",
        "Minimize",
        "Window & Help",
        &[Scope::Global],
        &["secondary-m"],
    ),
    action(
        "help.shortcuts",
        "Keyboard Shortcuts",
        "Window & Help",
        MAIN_WINDOW_SCOPES,
        &["?"],
    ),
];
