#![doc = include_str!("../README.md")]
//! Renderer-independent desktop objects and commands. All calls belong on a worker.
//! Only a trusted host constructs a registry, registers handlers and issues grants.
//! A transport receives a bound client and never chooses its own identity.

// keep-sorted start
mod app;
mod collection;
mod command;
mod component;
mod document;
mod export;
#[cfg(test)]
mod fake;
mod files;
mod object;
mod operation;
mod registry;
mod runtime;
mod search;
mod session;
mod shelf;
mod subscription;
#[cfg(unix)]
pub mod transport;
mod undo;
// keep-sorted end

pub use {
    app::{
        AppCandidate, AppDescriptor, AppDirectory, AppId, AppIdentity, AppLease, AppPolicy, Choice,
        Shortcut,
    },
    collection::{
        COLLECTION_ANCHOR_VERSION, CollectionAccess, CollectionAnchor, CollectionClient,
        CollectionEvent, CollectionGrant, CollectionHandle, CollectionId, CollectionItem,
        CollectionLease, CollectionPage, CollectionProjection, CollectionQuery, CollectionRegistry,
        CollectionScope, CollectionSnapshot, CollectionSort, CollectionSource, CollectionState,
        CollectionView, CollectionWatch, CollectionWatchCanceller, ItemId, MAX_COLLECTION_HANDLES,
        MAX_COLLECTION_PAGE, MAX_QUERY_BYTES,
    },
    command::{
        AdmittedInput, CommandHandler, CommandId, CommandRef, CommandSpec, Effect, InputSpec,
        InstanceId, Invocation, Offer, Scope,
    },
    component::{
        ComponentExport, ComponentId, ComponentRegistry, ComponentSpec, ExportId, LocalCommand,
        LocalComponent, LocalUpdate, LocalValue, MountBinding, MountId, MountedComponent,
        PLAYER_TRANSPORT_ID, PLAYER_TRANSPORT_VERSION, SizeConstraints, StateSchema,
        TransportCommand, TransportCommandKind, TransportController, TransportSnapshot,
        TransportState,
    },
    document::{
        ConflictChoice, Document, DocumentChange, DocumentHistory, DocumentSnapshot, DocumentState,
        DocumentStore, Documents, Draft, DraftStore, EditRevision, FileDocuments, FileDrafts,
        MAX_DOCUMENT_BYTES, Stored,
    },
    export::{
        ExportAdapter, ExportRegistry, ExportedPayload, PlainTextExportAdapter, WavExportAdapter,
        sanitize_name,
    },
    files::private_folder,
    object::{
        BoundedReader, BytesSource, DescribePermit, Description, HostId, Kind, MAX_BYTES, ObjectId,
        ObjectRef, ObjectSource, ProviderId, ReadOnce, Revision,
    },
    operation::{
        OperationId, Reporter, RequestId, Sequence, Snapshot, State, Subscription, WatchCanceller,
    },
    registry::{Client, Grant, Registration, Registry},
    runtime::DesktopRuntime,
    search::{
        DesktopSearch, MAX_SEARCH_ENTRIES, MAX_SEARCH_RESULTS, SearchEntry, SearchId, SearchKind,
        search_projection,
    },
    session::{
        AppSessions, Availability, Checkpoint, DocumentEntry, EntryId, FieldKind, Frame,
        MAIN_WINDOW_ID, MAX_SESSION_ENTRIES, Placement, ProviderEntry, RestoreHost,
        RestoredSession, SESSION_VERSION, SessionDisplay, SessionFile, SessionPolicy, ViewEntry,
        ViewSchema, ViewValue, WindowState, migrate,
    },
    shelf::{
        MAX_PAGE_SIZE, MAX_SHELF_ITEMS, OwnerLease, Resolution, ResolvedObject, Shelf, ShelfCursor,
        ShelfItem, ShelfItemId, ShelfOwner, ShelfPage, ShelfState,
    },
    subscription::TransportSubscription,
    undo::{
        Applied, Change, HistoryKind, Inverse, InverseEffect, ItemFailure, UndoCheck,
        UndoDirection, UndoHistory, UndoOutcome, UndoReceipt, UndoRefused, UndoTarget,
    },
};

use std::sync::{Mutex, MutexGuard, PoisonError};

/// A connection scoped by its creator. Never put the client in view state.
pub trait DesktopClient: Send + Sync {
    /// Approved commands for this exact selection.
    fn discover(&self, object: &ObjectRef) -> Result<Vec<Offer>, Error>;
    /// Approved commands that take no selection. Clients that only support
    /// object-bound commands expose no offers by default.
    fn discover_empty(&self) -> Result<Vec<Offer>, Error> {
        Ok(Vec::new())
    }
    fn invoke(&self, call: Invocation) -> Result<OperationId, Error>;
    fn status(&self, id: OperationId) -> Result<Snapshot, Error>;
    fn cancel(&self, id: OperationId) -> Result<Snapshot, Error>;
    fn watch(&self, id: OperationId, after: Sequence) -> Result<Subscription, Error>;
}

// One table supplies serialized names, Display and host error codes.
macro_rules! errors {
    ($($name:ident => $code:literal,)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error, serde::Serialize, serde::Deserialize)]
        pub enum Error {
            $(#[error($code)] #[serde(rename = $code)] $name,)+
        }

        impl Error {
            pub const fn code(self) -> &'static str {
                match self { $(Self::$name => $code,)+ }
            }
        }
    };
}

errors! {
    // keep-sorted start
    Busy => "busy",
    Conflict => "conflict",
    Denied => "denied",
    DeviceFailed => "device_failed",
    Disabled => "disabled",
    Invalid => "invalid",
    Stale => "stale",
    TooLarge => "too_large",
    Unavailable => "unavailable",
    Unsupported => "unsupported",
    // keep-sorted end
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type ChangeCallback = std::sync::Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub(crate) struct ChangeListeners {
    next_id: u64,
    entries: std::collections::BTreeMap<u64, ChangeCallback>,
}

impl ChangeListeners {
    pub(crate) fn subscribe(
        target: &std::sync::Arc<Mutex<Self>>,
        callback: ChangeCallback,
    ) -> ChangeGuard {
        let mut guard = lock(target);
        guard.next_id += 1;
        let id = guard.next_id;
        guard.entries.insert(id, callback);
        drop(guard);
        ChangeGuard {
            id,
            listeners: std::sync::Arc::downgrade(target),
        }
    }

    pub(crate) fn notify(target: &Mutex<Self>) {
        let callbacks: Vec<ChangeCallback> = lock(target).entries.values().cloned().collect();
        for callback in callbacks {
            callback();
        }
    }
}

/// Active subscription to host shelf or directory changes. Drop to unsubscribe.
pub struct ChangeGuard {
    id: u64,
    listeners: std::sync::Weak<Mutex<ChangeListeners>>,
}

impl Drop for ChangeGuard {
    fn drop(&mut self) {
        if let Some(listeners) = self.listeners.upgrade() {
            lock(&listeners).entries.remove(&self.id);
        }
    }
}

fn valid(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

fn valid_label(value: &str) -> bool {
    value.len() <= 128 && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn valid_media_type(value: &str) -> bool {
    let valid_part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-+._".contains(&b))
    };
    value.len() <= 128
        && value
            .split_once('/')
            .is_some_and(|(a, b)| valid_part(a) && valid_part(b))
}

mod decimal {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.parse::<u64>() {
            Ok(n) if value == n.to_string() => Ok(n),
            _ => Err(D::Error::custom("invalid counter")),
        }
    }
}

macro_rules! identifiers {
    ($($name:ident),+) => {
        $(
            #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
            #[serde(try_from = "String")]
            pub struct $name(String);

            impl $name {
                pub fn new(value: impl Into<String>) -> Result<Self, crate::Error> {
                    let value = value.into();
                    if !crate::valid(&value) { return Err(crate::Error::Invalid); }
                    Ok(Self(value))
                }

                pub fn random() -> Self {
                    Self(uuid::Uuid::new_v4().to_string())
                }

                pub fn as_str(&self) -> &str {
                    &self.0
                }
            }

            impl TryFrom<String> for $name {
                type Error = crate::Error;
                fn try_from(value: String) -> Result<Self, Self::Error> {
                    Self::new(value)
                }
            }

            impl std::fmt::Display for $name {
                fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str(&self.0)
                }
            }
        )+
    };
}
use identifiers;
