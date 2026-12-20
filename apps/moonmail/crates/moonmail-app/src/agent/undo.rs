//! Reversible agent actions (`act_*`) and one-shot atomic undo execution.

use {
    super::access::AccessContext,
    anyhow::{Context, Result, bail},
    moonmail_core::MessageId,
    moonmail_store::{Archive, Capability, Draft, MoveTarget},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::path::Path,
};

/// One moved message's reversal coordinates.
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
        prior: Vec<(u64, bool)>,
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
}

/// Undo a previously recorded reversible agent action (`act_*`).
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

    // Atomically claim so concurrent undo attempts cannot run twice.
    if archive
        .claim_agent_action_undo(action_id, caller)?
        .is_none()
    {
        bail!("Action `{action_id}` was already undone");
    }

    let outcome = apply_undo(&mut archive, &payload);
    match outcome {
        Ok(summary) => Ok((
            json!({
                "undone": action_id,
                "tool": record.tool,
                "summary": summary,
            }),
            summary,
        )),
        Err(error) => {
            let _ = archive.unclaim_agent_action_undo(action_id);
            Err(error)
        },
    }
}

fn verify_payload_accounts(
    archive: &Archive,
    access: &AccessContext,
    payload: &UndoPayload,
    required: Capability,
) -> Result<()> {
    match payload {
        UndoPayload::Flags { prior, .. } | UndoPayload::Keyword { prior, .. } => {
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

fn apply_undo(archive: &mut Archive, payload: &UndoPayload) -> Result<String> {
    match payload {
        UndoPayload::Flags { flag, prior } => {
            let mut to_true = Vec::new();
            let mut to_false = Vec::new();
            for &(id, was) in prior {
                if was {
                    to_true.push(MessageId(id));
                } else {
                    to_false.push(MessageId(id));
                }
            }
            for chunk in to_true.chunks(100) {
                archive.set_flags(chunk, flag, true)?;
            }
            for chunk in to_false.chunks(100) {
                archive.set_flags(chunk, flag, false)?;
            }
            Ok(format!(
                "Undid `{flag}` flag change on {} message(s)",
                prior.len()
            ))
        },
        UndoPayload::Keyword { keyword, prior } => {
            let mut to_add = Vec::new();
            let mut to_remove = Vec::new();
            for &(id, had) in prior {
                if had {
                    to_add.push(MessageId(id));
                } else {
                    to_remove.push(MessageId(id));
                }
            }
            for chunk in to_add.chunks(100) {
                archive.set_keywords(chunk, keyword, true)?;
            }
            for chunk in to_remove.chunks(100) {
                archive.set_keywords(chunk, keyword, false)?;
            }
            Ok(format!(
                "Undid `{keyword}` tag change on {} message(s)",
                prior.len()
            ))
        },
        UndoPayload::Move { moves, .. } => {
            let mut undone = 0usize;
            for entry in moves {
                if let Some(op_id) = entry.operation_id {
                    match archive.move_operation_state(op_id)?.as_deref() {
                        Some("queued") => {
                            archive.cancel_move(op_id)?;
                            undone += 1;
                        },
                        Some("done") => {
                            archive.undo_move(op_id)?;
                            undone += 1;
                        },
                        Some("cancelled") => {
                            undone += 1;
                        },
                        Some(other) => {
                            bail!("Move operation {op_id} is `{other}` and cannot be undone");
                        },
                        None => {
                            bail!("Move operation {op_id} no longer exists");
                        },
                    }
                } else {
                    archive.queue_moves(
                        &[MessageId(entry.message_id)],
                        Some(entry.to_mailbox),
                        MoveTarget::Folder(entry.from_mailbox),
                    )?;
                    undone += 1;
                }
            }
            Ok(format!("Undid move of {undone} message(s)"))
        },
        UndoPayload::DraftCreated { draft_id } => {
            if archive.draft(draft_id)?.is_some() {
                archive.discard_draft(draft_id)?;
            }
            archive.expire_requests("open_draft", draft_id, "The draft creation was undone")?;
            archive.expire_requests("send", draft_id, "The draft creation was undone")?;
            Ok(format!("Undid creation of draft {draft_id}"))
        },
        UndoPayload::DraftUpdated { previous } => {
            archive.save_draft(previous)?;
            archive.expire_requests("send", &previous.id, "The draft edit was undone")?;
            Ok(format!("Restored draft “{}”", previous.subject))
        },
        UndoPayload::DraftDeleted { previous } => {
            archive.save_draft(previous)?;
            Ok(format!("Restored deleted draft “{}”", previous.subject))
        },
    }
}
