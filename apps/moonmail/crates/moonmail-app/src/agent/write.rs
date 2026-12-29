// keep-sorted start
mod drafts;
mod folders;
mod hooks;
mod mail;
mod reply_zero;
mod rules;
mod subscriptions;
// keep-sorted end

use {
    super::{
        access::AccessContext,
        args::Args,
        read::page,
        undo::{MoveUndoEntry, OccurrenceFlagUndo, UndoPayload},
    },
    anyhow::{Context, Result, bail},
    drafts::*,
    folders::*,
    hooks::*,
    mail::*,
    moonmail_core::{
        BlobStore, MailQuery, MailRepository, MailboxRole, MessageId, canonical_keyword,
    },
    moonmail_network::{Account, Auth, Keychain},
    moonmail_store::{Archive, Capability, Draft, FileBlobs, KeywordRule, MoveTarget},
    reply_zero::*,
    rules::*,
    serde_json::{Value, json},
    std::{collections::BTreeSet, path::Path},
    subscriptions::*,
};

/// Result of a write tool: JSON result, activity summary, primary account, and
/// optional structured undo payload.
pub struct WriteOutcome {
    pub value: Value,
    pub summary: String,
    pub account: String,
    pub undo: Option<UndoPayload>,
}

/// What a tool is called with.
struct Call<'a> {
    root: &'a Path,
    /// Who the activity log says asked.
    source: &'a str,
    access: &'a AccessContext,
    args: &'a Args<'a>,
    archive: Archive,
}

/// Runs a write after checking per-account capabilities and capturing undo
/// metadata for reversible mutations.
pub fn call(
    root: &Path,
    source: &str,
    access: &AccessContext,
    name: &str,
    args: &Args<'_>,
) -> Result<WriteOutcome> {
    if name == "undo" {
        let action_id = args.required("action_id")?;
        let (value, summary) = super::undo::execute(root, access, action_id, source)?;
        return Ok(WriteOutcome {
            value,
            summary,
            account: String::new(),
            undo: None,
        });
    }
    let call = Call {
        root,
        source,
        access,
        args,
        archive: Archive::open(root)?,
    };
    match name {
        "set_flag" => set_flag(call),
        "set_keyword" => set_keyword(call),
        "move" => move_messages(call),
        "rule_save" => save_rule(call),
        "rule_delete" => delete_rule(call),
        "rule_apply" => apply_rule(call),
        "save_search" => save_search(call),
        "delete_search" => delete_search(call),
        "create_draft" => create_draft(call),
        "update_draft" => update_draft(call),
        "delete_draft" => delete_draft(call),
        "delete_folder" => delete_folder(call),
        "copy" => copy_messages(call),
        "mark_thread" => mark_thread(call),
        "create_folder" | "rename_folder" => edit_folder(call),
        "add_account" => add_account(call),
        "hook_save" => save_hook(call),
        "hook_delete" => delete_hook(call),
        "hook_test" => test_hook(call),
        "hook_summary" => {
            bail!("`hook_summary` is only available inside an active scoped AI hook run")
        },
        "reply_zero_mark_done" => reply_zero_mark_done(call),
        "reply_zero_set_state" => reply_zero_set_state(call),
        "reply_zero_snooze" => reply_zero_snooze(call),
        "subscription_decide" => decide_subscription(call),
        _ => bail!("Unknown tool `{name}`"),
    }
}

fn add_account(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root, access, args, ..
    } = call;
    if access.agent().is_some() {
        bail!(
            "Agents cannot connect or remove accounts; add accounts in Settings → Internet Accounts"
        );
    }
    let email = args.required("email")?;
    let provider = args
        .text("provider")
        .or_else(|| {
            email
                .rsplit_once('@')
                .and_then(|(_, domain)| crate::account_setup::domain_provider(domain))
        })
        .unwrap_or("fastmail");
    let account = Account::preset(crate::account_setup::provider(provider)?, email)?;
    account.check_registration(root)?;
    let auth = Auth::new(Keychain);
    auth.authorize_provider(account.provider, email)
        .context("Browser sign-in did not finish")?;
    moonmail_network::check_account(&account, &auth.credentials_for(&account)?)?;
    account.save(root)?;
    Ok(WriteOutcome {
        value: json!({ "connected": email, "note": "Moonmail starts syncing it" }),
        summary: format!("Connected {email}"),
        account: email.to_owned(),
        undo: None,
    })
}

/// Verify `cap` on EVERY message's account BEFORE mutating anything.
/// Returns the first message's account (or empty string if mixed).
fn require_messages(
    archive: &Archive,
    access: &AccessContext,
    ids: &[MessageId],
    cap: Capability,
) -> Result<String> {
    let mut accounts = BTreeSet::new();
    for &id in ids {
        let account = archive.message_account(id)?;
        access.require(&account, cap)?;
        accounts.insert(account);
    }
    Ok(if accounts.len() == 1 {
        accounts.into_iter().next().unwrap_or_default()
    } else {
        String::new()
    })
}
