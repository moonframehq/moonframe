//! Reversible agent actions (`act_*`) and single-transaction atomic undo execution.

use {
    super::access::AccessContext,
    anyhow::{Context, Result, bail},
    moonmail_core::MessageId,
    moonmail_store::{Archive, Capability, Draft, MoveRecord, StoreUndoOp},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::path::Path,
};

/// One occurrence's prior flag state `(mailbox_id, message_id, value)`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OccurrenceFlagUndo {
    pub mailbox_id: i64,
    pub message_id: u64,
    pub value: bool,
}

/// One moved message's reversal coordinates (server-backed or local).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoveUndoEntry {
    pub message_id: u64,
    pub operation_id: Option<i64>,
    pub from_mailbox: i64,
    pub to_mailbox: i64,
}

/// Structured reversal payload saved alongside an `act_*` record.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UndoPayload {
    Flags {
        flag: String,
        prior: Vec<OccurrenceFlagUndo>,
    },
    Keyword {
        keyword: String,
        prior: Vec<(u64, bool)>,
    },
    Move {
        moves: Vec<MoveUndoEntry>,
        #[serde(default)]
        was_trash: bool,
    },
    DraftCreated {
        draft_id: String,
    },
    DraftUpdated {
        previous: Box<Draft>,
    },
    DraftDeleted {
        previous: Box<Draft>,
    },
}

impl UndoPayload {
    pub fn required_capability(&self) -> Capability {
        match self {
            Self::Flags { .. } | Self::Keyword { .. } => Capability::Flags,
            Self::Move {
                was_trash: true, ..
            } => Capability::Trash,
            Self::Move {
                was_trash: false, ..
            } => Capability::Move,
            Self::DraftCreated { .. } | Self::DraftUpdated { .. } | Self::DraftDeleted { .. } => {
                Capability::Draft
            },
        }
    }

    fn to_store_op(&self) -> StoreUndoOp {
        match self {
            Self::Flags { flag, prior } => StoreUndoOp::OccurrenceFlags {
                flag: flag.clone(),
                prior: prior
                    .iter()
                    .map(|entry| (entry.mailbox_id, MessageId(entry.message_id), entry.value))
                    .collect(),
            },
            Self::Keyword { keyword, prior } => StoreUndoOp::Keywords {
                keyword: keyword.clone(),
                prior: prior
                    .iter()
                    .map(|&(id, had)| (MessageId(id), had))
                    .collect(),
            },
            Self::Move { moves, .. } => StoreUndoOp::Moves {
                entries: moves
                    .iter()
                    .map(|entry| MoveRecord {
                        message_id: MessageId(entry.message_id),
                        operation_id: entry.operation_id,
                        from_mailbox: entry.from_mailbox,
                        to_mailbox: entry.to_mailbox,
                    })
                    .collect(),
            },
            Self::DraftCreated { draft_id } => StoreUndoOp::DraftCreated {
                draft_id: draft_id.clone(),
            },
            Self::DraftUpdated { previous } => StoreUndoOp::DraftRestore {
                draft: previous.clone(),
                expire_send: true,
            },
            Self::DraftDeleted { previous } => StoreUndoOp::DraftRestore {
                draft: previous.clone(),
                expire_send: false,
            },
        }
    }
}

/// Undo a previously recorded reversible agent action (`act_*`) inside a single
/// atomic SQLite transaction (claim + full reversal commit or roll back together).
pub fn execute(
    root: &Path,
    access: &AccessContext,
    action_id: &str,
    caller: &str,
) -> Result<(Value, String)> {
    let mut archive = Archive::open(root)?;
    let record = archive
        .agent_action(action_id)?
        .with_context(|| format!("No agent action with ID `{action_id}`"))?;
    if !record.reversible {
        bail!("Action `{action_id}` (`{}`) is not reversible", record.tool);
    }
    if record.undone_at.is_some() {
        bail!("Action `{action_id}` was already undone");
    }
    let payload_raw = record
        .undo_payload
        .as_deref()
        .context("Action has no undo payload")?;
    let payload: UndoPayload =
        serde_json::from_str(payload_raw).context("Stored undo payload could not be parsed")?;

    // Scoped agents may only undo their own actions, and only while they still
    // hold the required capability on every affected account.
    if let Some(agent) = access.agent() {
        if record.agent_id.as_deref() != Some(agent.id.as_str()) {
            bail!("Permission denied: agents can only undo their own actions");
        }
        let required = payload.required_capability();
        if !record.account.is_empty() {
            access.require(&record.account, required)?;
        }
        verify_payload_accounts(&archive, access, &payload, required)?;
    }

    let summary = archive.execute_atomic_undo(action_id, caller, &payload.to_store_op())?;
    Ok((
        json!({
            "undone": action_id,
            "tool": record.tool,
            "summary": summary,
        }),
        summary,
    ))
}

fn verify_payload_accounts(
    archive: &Archive,
    access: &AccessContext,
    payload: &UndoPayload,
    required: Capability,
) -> Result<()> {
    match payload {
        UndoPayload::Flags { prior, .. } => {
            for entry in prior {
                let account = archive.message_account(MessageId(entry.message_id))?;
                access.require(&account, required)?;
            }
        },
        UndoPayload::Keyword { prior, .. } => {
            for &(id, _) in prior {
                let account = archive.message_account(MessageId(id))?;
                access.require(&account, required)?;
            }
        },
        UndoPayload::Move { moves, .. } => {
            for entry in moves {
                let account = archive.message_account(MessageId(entry.message_id))?;
                access.require(&account, required)?;
            }
        },
        UndoPayload::DraftCreated { draft_id } => {
            if let Some(draft) = archive.draft(draft_id)? {
                access.require(&draft.account, required)?;
            }
        },
        UndoPayload::DraftUpdated { previous } | UndoPayload::DraftDeleted { previous } => {
            access.require(&previous.account, required)?;
        },
    }
    Ok(())
}
