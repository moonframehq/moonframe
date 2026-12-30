//! Durable local archive and rebuildable projections.
// keep-sorted start
mod activity;
mod agents;
mod archive;
mod blobs;
mod correspondents;
mod counts;
mod demo;
mod drafts;
mod dry_run;
mod encrypted_search;
mod error;
mod expunge;
mod external_blobs;
mod folder_operations;
mod gmail;
mod gmail_rest;
mod gmail_rest_drafts;
mod graph;
mod graph_drafts;
mod hooks;
mod hooks_runs;
mod identities;
mod jmap;
mod jmap_deletions;
mod jmap_emails;
mod jmap_flags;
mod junk;
mod keywords;
mod lists;
mod mailbox_commands;
mod mailboxes;
mod maildir;
mod moves;
mod msgvault;
mod mute;
mod operations;
mod outbox;
mod partitions;
mod paths;
mod predicates;
mod purge;
mod queries;
mod reader_metadata;
mod recipient_suggestions;
mod relationships;
mod remote_drafts;
mod replies;
mod requests;
mod rules;
mod saved_searches;
mod search;
mod search_sources;
mod sent;
mod sent_copy;
mod spamsieve;
mod spamsieve_scope;
mod states;
mod sync_inventory;
mod thread_graph;
mod thread_outline;
mod writer;
// keep-sorted end

// keep-sorted start
pub mod meeting_briefs;
pub mod reply_zero;
pub mod subscriptions;
// keep-sorted end

pub use {
    activity::{Activity, Call},
    agents::{
        ACTION_ID_PREFIX, AGENT_KEY_PREFIX, AgentActionRecord, AgentPreset, AgentRecord,
        Capability, CapabilitySet, StoreUndoOp, generate_agent_key, hash_agent_key,
        valid_action_id, valid_key_shape,
    },
    archive::{
        Archive, IncomingMessage, IndexWork, SCHEMA_VERSION, StoredMime, WalCheckpoint,
        display_text,
    },
    blobs::{BlobError, FileBlobs, content_digest},
    correspondents::Correspondent,
    counts::ScopeCount,
    demo::seed_demo,
    drafts::{
        Draft, DraftAttachment, DraftCursor, DraftPage, DraftSummary, MAX_ATTACHMENT_BYTES,
        MAX_DRAFT_ATTACHMENTS, RedirectSource,
    },
    dry_run::DryRun,
    encrypted_search::MAX_ENCRYPTED_SEARCH_MESSAGES,
    error::{Error, IngestError, Result, SearchError},
    expunge::{DeletionTarget, RemoteOperation},
    folder_operations::{FolderEdit, FolderMember, FolderOperation, FolderOperationSummary},
    gmail::valid_gmail_label,
    gmail_rest::{
        GmailRestDeletion, GmailRestFlag, GmailRestLabel, GmailRestMessageHandle, GmailRestMetadata,
    },
    gmail_rest_drafts::GmailRestDraftBinding,
    graph::{
        GraphDeletion, GraphDraftCleanup, GraphEmailHandle, GraphFlag, GraphFolder,
        GraphFolderState, GraphObservation,
    },
    hooks::{AiHook, AiHookJob, AiHookRun, HookMailScope, HookProfile, HookTokenGrant, MailEvent},
    identities::Identity,
    jmap::{JmapFolder, JmapObservation},
    jmap_deletions::JmapDeletion,
    jmap_emails::JmapEmailHandle,
    jmap_flags::JmapFlag,
    junk::{JUNK_KEYWORD, JunkOutcome, NOT_JUNK_KEYWORD},
    keywords::{KeywordLabel, KeywordOperation},
    lists::{ListId, MailingList, canonical_id as canonical_list_id, extract as extract_list_id},
    mailbox_commands::MarkedRead,
    maildir::{MaildirAccount, MaildirFile, MaildirLocation},
    moves::{MoveOperation, MoveRecord, MoveTarget},
    msgvault::{MsgvaultAccount, MsgvaultChange, MsgvaultState},
    mute::MuteOutcome,
    operations::{PendingFlag, ReadChange},
    outbox::{FrozenDelivery, OutboxItem, OutboxPage},
    partitions::{PartitionBucket, PartitionField, PartitionPage},
    paths::{config_dir, data_dir, home_dir},
    recipient_suggestions::{RecipientSuggestion, SUGGESTION_WINDOW},
    remote_drafts::RemoteDraftSource,
    requests::AgentRequest,
    rules::{KeywordRule, KeywordRuleRun},
    saved_searches::SavedSearch,
    spamsieve::{SpamSieveJob, SpamSieveSettings},
    spamsieve_scope::SpamSieveScope,
    states::{
        DeletionState, HookRunState, KeywordState, OperationState, OutboxState, RequestState,
        RuleRunState, SentCopyState, SentStatus, TransferKind,
    },
    sync_inventory::{GmailMetadata, InventoryKind, SyncCheckpoint, SyncFlags, SyncMessage},
    writer::{ArchiveWriter, ArchiveWriterHandle},
};
