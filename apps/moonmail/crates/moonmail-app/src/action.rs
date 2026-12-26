//! What the window's mods can ask the mail provider to do. A message names one
//! in its `action`; it is read once, where the message arrives.

use std::fmt;

macro_rules! actions {
    ($($action:ident = $word:literal,)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Action {
            $($action,)+
        }

        impl Action {
            /// The action `word` names, if there is one.
            pub(crate) fn parse(word: &str) -> Option<Self> {
                match word {
                    $($word => Some(Self::$action),)+
                    _ => None,
                }
            }

            pub(crate) fn as_str(self) -> &'static str {
                match self {
                    $(Self::$action => $word,)+
                }
            }
        }
    };
}

actions! {
    // keep-sorted start
    Account = "account",
    AccountCheck = "account_check",
    AccountDiscover = "account_discover",
    AccountOffline = "account_offline",
    AccountPassword = "account_password",
    AccountReadOnly = "account_read_only",
    AccountUpdate = "account_update",
    AgentAccessToggle = "agent_access_toggle",
    AgentKeyCreate = "agent_key_create",
    AgentKeyDelete = "agent_key_delete",
    AgentKeyDismiss = "agent_key_dismiss",
    AgentKeyRevoke = "agent_key_revoke",
    AgentKeyRotate = "agent_key_rotate",
    AgentPermToggle = "agent_perm_toggle",
    AgentPresetApply = "agent_preset_apply",
    AgentRequest = "agent_request",
    AgentUndo = "agent_undo",
    ArchiveMessages = "archive_messages",
    AttachmentPreview = "attachment_preview",
    Attachments = "attachments",
    AttachmentSave = "attachment_save",
    CalendarAccept = "calendar_accept",
    CalendarAttach = "calendar_attach",
    CalendarConnect = "calendar_connect",
    CalendarFolder = "calendar_folder",
    CalendarInvite = "calendar_invite",
    CalendarJump = "calendar_jump",
    CalendarLeave = "calendar_leave",
    CalendarLoad = "calendar_load",
    CalendarMailAccept = "calendar_mail_accept",
    CalendarOpen = "calendar_open",
    CancelMove = "cancel_move",
    CancelSync = "cancel_sync",
    CertificateCancel = "certificate_cancel",
    CertificateForget = "certificate_forget",
    CertificateProbe = "certificate_probe",
    CertificateTrust = "certificate_trust",
    ChooseCopy = "choose_copy",
    ChooseMove = "choose_move",
    ClearSelection = "clear_selection",
    ColumnsEdit = "columns_edit",
    Compose = "compose",
    ConfirmDeleteMessage = "confirm_delete_message",
    ConfirmEmptyFolder = "confirm_empty_folder",
    ConfirmEmptyMailbox = "confirm_empty_mailbox",
    CopyMessages = "copy_messages",
    CopySafetyReport = "copy_safety_report",
    Disconnect = "disconnect",
    DismissMove = "dismiss_move",
    Draft = "draft",
    DraftAccount = "draft_account",
    DraftAttach = "draft_attach",
    DraftClose = "draft_close",
    DraftDetach = "draft_detach",
    DraftDiscard = "draft_discard",
    DraftIdentity = "draft_identity",
    DraftMarkdown = "draft_markdown",
    DraftOpen = "draft_open",
    DraftProtection = "draft_protection",
    DraftsFirst = "drafts_first",
    DraftSignature = "draft_signature",
    DraftsNext = "drafts_next",
    DryRunClear = "dry_run_clear",
    Expand = "expand",
    ExpungeDismiss = "expunge_dismiss",
    ExpungeRetry = "expunge_retry",
    Filter = "filter",
    First = "first",
    Folder = "folder",
    FolderCancel = "folder_cancel",
    FolderCreate = "folder_create",
    FolderDelete = "folder_delete",
    FolderDismiss = "folder_dismiss",
    FolderRename = "folder_rename",
    FolderRole = "folder_role",
    FolderSpacing = "folder_spacing",
    FolderSync = "folder_sync",
    FontPreview = "font_preview",
    FontsLoad = "fonts_load",
    Forward = "forward",
    ForwardAttachment = "forward_attachment",
    ForwardText = "forward_text",
    GmailLabelSet = "gmail_label_set",
    HistoryBack = "history_back",
    HistoryForward = "history_forward",
    HookDelete = "hook_delete",
    HookOpen = "hook_open",
    HookPause = "hook_pause",
    HookPreview = "hook_preview",
    HookRetry = "hook_retry",
    HookSave = "hook_save",
    HookTest = "hook_test",
    IdentityAccount = "identity_account",
    IdentityDefault = "identity_default",
    IdentityDelete = "identity_delete",
    IdentitySave = "identity_save",
    Inbox = "inbox",
    JunkMessages = "junk_messages",
    JunkReportFolder = "junk_report_folder",
    KeywordAccount = "keyword_account",
    KeywordDiscard = "keyword_discard",
    KeywordFirst = "keyword_first",
    KeywordLabel = "keyword_label",
    KeywordNext = "keyword_next",
    KeywordRetry = "keyword_retry",
    KeywordSet = "keyword_set",
    Layout = "layout",
    ListPosition = "list_position",
    Login = "login",
    MailboxSchedule = "mailbox_schedule",
    MailboxStyle = "mailbox_style",
    MaildirAttach = "maildir_attach",
    MailImport = "mail_import",
    MailingLists = "mailing_lists",
    MarkMailboxRead = "mark_mailbox_read",
    MessageSave = "message_save",
    MessagesSave = "messages_save",
    Move = "move",
    MoveMessages = "move_messages",
    MsgvaultRemove = "msgvault_remove",
    MsgvaultRestore = "msgvault_restore",
    MuteArchive = "mute_archive",
    MuteThread = "mute_thread",
    Next = "next",
    NotJunkMessages = "not_junk_messages",
    OauthClientImport = "oauth_client_import",
    OutboxCancel = "outbox_cancel",
    OutboxEdit = "outbox_edit",
    OutboxFirst = "outbox_first",
    OutboxHistory = "outbox_history",
    OutboxMove = "outbox_move",
    OutboxNext = "outbox_next",
    OutboxOpen = "outbox_open",
    OutboxPrevious = "outbox_previous",
    OutboxRetry = "outbox_retry",
    OutboxSelect = "outbox_select",
    OutboxSent = "outbox_sent",
    OutboxVerify = "outbox_verify",
    PartitionChoose = "partition_choose",
    PartitionClose = "partition_close",
    PartitionField = "partition_field",
    PartitionFirst = "partition_first",
    PartitionNext = "partition_next",
    PartitionOpen = "partition_open",
    People = "people",
    Previous = "previous",
    Queue = "queue",
    QueueOnly = "queue_only",
    ReaderDecrypt = "reader_decrypt",
    ReaderImages = "reader_images",
    ReaderLink = "reader_link",
    ReaderRemoteImages = "reader_remote_images",
    ReaderSource = "reader_source",
    ReaderUnsubscribe = "reader_unsubscribe",
    ReaderZoom = "reader_zoom",
    Redirect = "redirect",
    Reindex = "reindex",
    Related = "related",
    RelatedFirst = "related_first",
    RelatedMode = "related_mode",
    RelatedNext = "related_next",
    RelatedSort = "related_sort",
    Reply = "reply",
    ReplyAll = "reply_all",
    ReplyList = "reply_list",
    RetryDraftUpload = "retry_draft_upload",
    RuleApply = "rule_apply",
    RuleDelete = "rule_delete",
    RuleFirst = "rule_first",
    RuleNext = "rule_next",
    RulePreview = "rule_preview",
    RuleSave = "rule_save",
    Search = "search",
    SearchDelete = "search_delete",
    SearchOpen = "search_open",
    SearchSave = "search_save",
    SecurityClearSearch = "security_clear_search",
    SecurityDetails = "security_details",
    SecurityIndex = "security_index",
    SecurityLookup = "security_lookup",
    SecurityRemember = "security_remember",
    SecurityUnlockSearch = "security_unlock_search",
    SeekThread = "seek_thread",
    SeekUnread = "seek_unread",
    Select = "select",
    SelectAll = "select_all",
    SelectionFlag = "selection_flag",
    Send = "send",
    SettingsSave = "settings_save",
    Sort = "sort",
    SpamsieveEvaluate = "spamsieve_evaluate",
    SpamsieveRescore = "spamsieve_rescore",
    SpamsieveSettings = "spamsieve_settings",
    Star = "star",
    Sync = "sync",
    ThreadBranch = "thread_branch",
    Threaded = "threaded",
    ThreadFirst = "thread_first",
    ThreadNext = "thread_next",
    ThreadRead = "thread_read",
    ThreadUnread = "thread_unread",
    ToggleScramble = "toggle_scramble",
    ToggleSelection = "toggle_selection",
    ToolbarEdit = "toolbar_edit",
    TrashMessages = "trash_messages",
    UndoMove = "undo_move",
    UnmuteThread = "unmute_thread",
    Unread = "unread",
    UnreadBadges = "unread_badges",
    // keep-sorted end
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::Action;

    #[test]
    fn a_word_names_its_action_and_nothing_else_does() {
        assert_eq!(Action::parse("reply_all"), Some(Action::ReplyAll));
        assert_eq!(Action::ReplyAll.as_str(), "reply_all");
        for unknown in ["", "Reply_All", "reply_all "] {
            assert_eq!(Action::parse(unknown), None);
        }
    }
}
