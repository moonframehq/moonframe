//! Backend-neutral contracts. Implementations choose their own typed errors.

// keep-sorted start
mod attachments;
pub mod keymap;
mod keywords;
mod mail;
mod mime;
mod predicate;
mod protection;
mod safety;
mod search;
// keep-sorted end

pub use {
    attachments::{Attachment, MimeAttachments},
    keywords::canonical_keyword,
    mail::{
        BlobStore, FolderChange, MailDetail, MailPage, MailQuery, MailRepository, MailSummary,
        Mailbox, MailboxRole, PageCursor, RelatedPage, RelatedQuery, Relationship, SortField,
        ViewFilter,
    },
    mime::{MailboxAddress, MimeParser, ParsedMessage, ReplyAddresses, ReplyHeaders},
    predicate::{MailPredicate, TextField, TextTerm},
    protection::{Protection, Protocol},
    safety::{
        HopChip, HopTransport, MessageSafety, RawSafetyHeader, RouteHop, SafetyCheck, SafetyGroup,
        SafetyPill, SafetyVerdict,
    },
    search::{IndexChange, MessageId, SearchDocument, SearchIndex, SearchQuery},
};
