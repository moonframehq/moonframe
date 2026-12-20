//! Gmail label <-> Moonmail `MailboxRole` SPECIAL-USE mapping and multi-label
//! folder membership resolution without duplicating stored message bodies.
use {
    moonmail_core::MailboxRole, moonmail_store::GmailRestLabel, serde::Deserialize,
    std::collections::HashMap,
};

/// Synthetic local folder ID representing Gmail's All Mail archive view so
/// archived messages (which have no `INBOX` or user labels) remain live.
pub const ALL_MAIL_ID: &str = "ALL_MAIL";

/// Gmail system label IDs that map to flags rather than mailbox folders.
pub(crate) const LABEL_UNREAD: &str = "UNREAD";
pub(crate) const LABEL_STARRED: &str = "STARRED";
pub(crate) const LABEL_INBOX: &str = "INBOX";
pub(crate) const LABEL_SENT: &str = "SENT";
pub(crate) const LABEL_DRAFT: &str = "DRAFT";
pub(crate) const LABEL_SPAM: &str = "SPAM";
pub(crate) const LABEL_TRASH: &str = "TRASH";
pub(crate) const LABEL_IMPORTANT: &str = "IMPORTANT";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmailLabel {
    pub id: String,
    pub name: String,
    #[serde(default, rename = "type")]
    pub label_type: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelKind {
    Mailbox(Option<MailboxRole>),
    FlagOnly,
    Ignored,
}

/// Map a Gmail label ID to its Moonmail SPECIAL-USE `MailboxRole`, if any.
pub fn label_role(label_id: &str) -> Option<MailboxRole> {
    match label_id {
        LABEL_INBOX => Some(MailboxRole::Inbox),
        LABEL_SENT => Some(MailboxRole::Sent),
        LABEL_DRAFT => Some(MailboxRole::Drafts),
        LABEL_SPAM => Some(MailboxRole::Junk),
        LABEL_TRASH => Some(MailboxRole::Trash),
        LABEL_STARRED => Some(MailboxRole::Flagged),
        LABEL_IMPORTANT => Some(MailboxRole::Important),
        ALL_MAIL_ID => Some(MailboxRole::Archive),
        _ => None,
    }
}

/// Classify whether a Gmail label becomes a Moonmail mailbox folder, a message
/// flag (`UNREAD`), or an ignored internal category (`CATEGORY_*`, `CHAT`).
pub fn classify_label(label: &GmailLabel) -> LabelKind {
    if label.id == LABEL_UNREAD {
        return LabelKind::FlagOnly;
    }
    if label.id == "CHAT" || label.id.starts_with("CATEGORY_") {
        return LabelKind::Ignored;
    }
    if let Some(role) = label_role(&label.id) {
        return LabelKind::Mailbox(Some(role));
    }
    if label.label_type.as_deref() == Some("system") {
        return LabelKind::Ignored;
    }
    LabelKind::Mailbox(None)
}

/// Human-readable display path for a Gmail label in Moonmail's sidebar.
fn display_path(label: &GmailLabel) -> String {
    match label.id.as_str() {
        LABEL_INBOX => "INBOX".into(),
        LABEL_SENT => "Sent".into(),
        LABEL_DRAFT => "Drafts".into(),
        LABEL_SPAM => "Spam".into(),
        LABEL_TRASH => "Trash".into(),
        LABEL_STARRED => "Starred".into(),
        LABEL_IMPORTANT => "Important".into(),
        ALL_MAIL_ID => "All Mail".into(),
        _ => label.name.clone(),
    }
}

/// Whether `label_id` is a Gmail system label (cannot be renamed/deleted via `users.labels.*`).
pub(crate) fn is_system_label(label_id: &str) -> bool {
    matches!(
        label_id,
        LABEL_INBOX
            | LABEL_SENT
            | LABEL_DRAFT
            | LABEL_SPAM
            | LABEL_TRASH
            | LABEL_STARRED
            | LABEL_UNREAD
            | LABEL_IMPORTANT
            | ALL_MAIL_ID
            | "CHAT"
    ) || label_id.starts_with("CATEGORY_")
}

/// Whether `label_id` intentionally does not map to a local mailbox folder
/// (flags and ignored internal categories).
pub(crate) fn is_non_mailbox_label(label_id: &str) -> bool {
    matches!(label_id, LABEL_UNREAD | ALL_MAIL_ID | "CHAT") || label_id.starts_with("CATEGORY_")
}

/// Translate Moonmail's IMAP/X-GM-LABELS system label names (such as `\\Inbox`
/// queued by Archive) to Gmail REST v1 system label IDs.
pub(crate) fn translate_gmail_keyword(keyword: &str) -> Option<&'static str> {
    match keyword.to_ascii_lowercase().as_str() {
        "\\inbox" | "inbox" => Some(LABEL_INBOX),
        "\\sent" => Some(LABEL_SENT),
        "\\draft" | "\\drafts" => Some(LABEL_DRAFT),
        "\\junk" | "\\spam" => Some(LABEL_SPAM),
        "\\trash" => Some(LABEL_TRASH),
        "\\starred" | "\\flagged" => Some(LABEL_STARRED),
        "\\important" => Some(LABEL_IMPORTANT),
        _ => None,
    }
}

/// Convert `users.labels.list` output into Moonmail's stored folder rows,
/// always including the synthetic `All Mail` (`MailboxRole::Archive`) folder.
pub(crate) fn to_store_labels(labels: &[GmailLabel]) -> Vec<GmailRestLabel> {
    let mut rows = Vec::with_capacity(labels.len() + 1);
    let mut has_all_mail = false;
    for label in labels {
        if label.id == ALL_MAIL_ID {
            has_all_mail = true;
        }
        if let LabelKind::Mailbox(role) = classify_label(label) {
            rows.push(GmailRestLabel {
                remote: label.id.clone(),
                path: display_path(label),
                role,
                label_type: label
                    .label_type
                    .clone()
                    .unwrap_or_else(|| "user".to_owned()),
            });
        }
    }
    if !has_all_mail {
        rows.push(GmailRestLabel {
            remote: ALL_MAIL_ID.to_owned(),
            path: "All Mail".to_owned(),
            role: Some(MailboxRole::Archive),
            label_type: "system".to_owned(),
        });
    }
    rows
}

/// Resolve a Gmail message's `labelIds` into `(folder_ids, seen, flagged)`.
/// Any message not in `TRASH` or `SPAM` is also linked into `All Mail` so
/// archived messages remain visible without duplicating the message body.
pub fn resolve_message_labels(
    label_ids: &[String],
    folder_map: &HashMap<String, i64>,
) -> (Vec<i64>, bool, bool) {
    let mut seen = true;
    let mut flagged = false;
    let mut in_trash_or_spam = false;
    let mut folders = Vec::new();
    for id in label_ids {
        if id == LABEL_UNREAD {
            seen = false;
            continue;
        }
        if id == LABEL_STARRED {
            flagged = true;
        }
        if id == LABEL_TRASH || id == LABEL_SPAM {
            in_trash_or_spam = true;
        }
        if let Some(&mailbox_id) = folder_map.get(id)
            && !folders.contains(&mailbox_id)
        {
            folders.push(mailbox_id);
        }
    }
    if !in_trash_or_spam
        && let Some(&all_mail) = folder_map.get(ALL_MAIL_ID)
        && !folders.contains(&all_mail)
    {
        folders.push(all_mail);
    }
    (folders, seen, flagged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_all_gmail_special_use_and_user_labels() {
        assert_eq!(label_role("INBOX"), Some(MailboxRole::Inbox));
        assert_eq!(label_role("SENT"), Some(MailboxRole::Sent));
        assert_eq!(label_role("DRAFT"), Some(MailboxRole::Drafts));
        assert_eq!(label_role("SPAM"), Some(MailboxRole::Junk));
        assert_eq!(label_role("TRASH"), Some(MailboxRole::Trash));
        assert_eq!(label_role("STARRED"), Some(MailboxRole::Flagged));
        assert_eq!(label_role("IMPORTANT"), Some(MailboxRole::Important));
        assert_eq!(label_role("ALL_MAIL"), Some(MailboxRole::Archive));
        assert_eq!(label_role("UNREAD"), None);
        assert_eq!(label_role("Label_42"), None);

        let unread = GmailLabel {
            id: "UNREAD".into(),
            name: "UNREAD".into(),
            label_type: Some("system".into()),
        };
        assert_eq!(classify_label(&unread), LabelKind::FlagOnly);

        let category = GmailLabel {
            id: "CATEGORY_PROMOTIONS".into(),
            name: "CATEGORY_PROMOTIONS".into(),
            label_type: Some("system".into()),
        };
        assert_eq!(classify_label(&category), LabelKind::Ignored);

        let user = GmailLabel {
            id: "Label_7".into(),
            name: "Work/Projects".into(),
            label_type: Some("user".into()),
        };
        assert_eq!(classify_label(&user), LabelKind::Mailbox(None));
    }

    #[test]
    fn resolves_multi_label_and_archived_membership() {
        let map = HashMap::from([
            ("INBOX".to_owned(), 1),
            ("STARRED".to_owned(), 2),
            ("Label_1".to_owned(), 3),
            ("TRASH".to_owned(), 4),
            ("ALL_MAIL".to_owned(), 5),
        ]);
        let (folders, seen, flagged) =
            resolve_message_labels(&["INBOX".into(), "STARRED".into(), "Label_1".into()], &map);
        assert!(seen);
        assert!(flagged);
        assert_eq!(folders, vec![1, 2, 3, 5]);

        let (archived, seen_archived, flagged_archived) =
            resolve_message_labels(&["UNREAD".into()], &map);
        assert!(!seen_archived);
        assert!(!flagged_archived);
        assert_eq!(archived, vec![5]);

        let (trashed, ..) = resolve_message_labels(&["TRASH".into()], &map);
        assert_eq!(trashed, vec![4]);
    }
}
