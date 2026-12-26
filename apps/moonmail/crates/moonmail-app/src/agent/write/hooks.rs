//! AI hooks. An agent may neither touch one that runs a shell command nor
//! save or run one with more access than it holds itself.

use super::*;

pub(super) fn save_hook(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        mut archive,
        ..
    } = call;
    let mailboxes = archive.mailboxes()?;
    let mailbox = args.integer("mailbox")?;
    let account = require_hook_mailbox_access(
        root,
        &archive,
        access,
        &mailboxes,
        mailbox,
        Capability::Rules,
    )?;
    let runner = args.text("runner").unwrap_or("auto").trim();
    let command = args.text("command").unwrap_or_default().trim();
    if access.agent().is_some() && (runner.eq_ignore_ascii_case("command") || !command.is_empty()) {
        bail!(
            "Agents cannot create or modify shell command hooks; configure command hooks directly in Moonmail"
        );
    }
    let hook_id = args.integer("id")?.unwrap_or(0);
    if hook_id > 0 {
        let existing = archive
            .ai_hooks()?
            .into_iter()
            .find(|hook| hook.id == hook_id)
            .context("No AI hook with that ID")?;
        if access.agent().is_some() && is_command_hook(&existing) {
            bail!(
                "Agents cannot modify shell command hooks; configure command hooks directly in Moonmail"
            );
        }
        require_hook_mailbox_access(
            root,
            &archive,
            access,
            &mailboxes,
            existing.mailbox,
            Capability::Rules,
        )?;
    }
    let source = args.text("query").unwrap_or_default();
    let predicate = if source.trim().is_empty() {
        None
    } else {
        Some(moonmail_search::parse_query(source)?)
    };
    let (profile, mail_scope) =
        crate::hooks::parse_profile_and_scope(args.text("profile"), args.text("mail_scope"))?;
    require_hook_execution_grants(
        root, &archive, access, &mailboxes, mailbox, profile, mail_scope,
    )?;
    let hook = moonmail_store::AiHook {
        id: hook_id,
        revision: args.integer("revision")?.unwrap_or(0),
        name: args.required("name")?.trim().into(),
        enabled: args.boolean("enabled")?.unwrap_or(false),
        armed_at: 0,
        mailbox,
        smart_mailbox: args.integer("smart_mailbox")?,
        source: source.into(),
        predicate,
        runner: runner.into(),
        model: args.text("model").unwrap_or_default().trim().into(),
        command: command.into(),
        prompt: args.required("prompt")?.trim().into(),
        profile,
        mail_scope,
        unread_only: args.boolean("unread_only")?.unwrap_or(true),
        timeout_secs: u32::try_from(args.integer("timeout_secs")?.unwrap_or(90).clamp(5, 600))
            .unwrap_or(90),
        max_per_hour: u32::try_from(args.integer("max_per_hour")?.unwrap_or(30).clamp(1, 500))
            .unwrap_or(30),
    };
    let id = archive.save_ai_hook(&hook)?;
    Ok(WriteOutcome {
        value: json!({ "id": id, "enabled": hook.enabled, "profile": hook.profile, "mail_scope": hook.mail_scope }),
        summary: format!("Saved AI hook “{}”", hook.name),
        account,
        undo: None,
    })
}

pub(super) fn delete_hook(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        archive,
        ..
    } = call;
    let id = args.required_integer("id")?;
    let existing = archive
        .ai_hooks()?
        .into_iter()
        .find(|hook| hook.id == id)
        .context("No AI hook with that ID")?;
    if access.agent().is_some() && is_command_hook(&existing) {
        bail!(
            "Agents cannot delete shell command hooks; manage command hooks directly in Moonmail"
        );
    }
    let mailboxes = archive.mailboxes()?;
    let account = require_hook_mailbox_access(
        root,
        &archive,
        access,
        &mailboxes,
        existing.mailbox,
        Capability::Rules,
    )?;
    archive.delete_ai_hook(id, args.required_integer("revision")?)?;
    Ok(WriteOutcome {
        value: json!({ "deleted": id }),
        summary: format!("Deleted AI hook {id}"),
        account,
        undo: None,
    })
}

pub(super) fn test_hook(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        mut archive,
        ..
    } = call;
    let hook_id = args.required_integer("hook")?;
    let existing = archive
        .ai_hooks()?
        .into_iter()
        .find(|hook| hook.id == hook_id)
        .context("No AI hook with that ID")?;
    if access.agent().is_some() && is_command_hook(&existing) {
        bail!("Agents cannot run shell command hooks; run command hooks directly in Moonmail");
    }
    let mailboxes = archive.mailboxes()?;
    require_hook_mailbox_access(
        root,
        &archive,
        access,
        &mailboxes,
        existing.mailbox,
        Capability::Rules,
    )?;
    require_hook_execution_grants(
        root,
        &archive,
        access,
        &mailboxes,
        existing.mailbox,
        existing.profile,
        existing.mail_scope,
    )?;
    let msg_id = args.message("message")?;
    let account = archive.message_account(msg_id)?;
    access.require(&account, Capability::Rules)?;
    for cap in hook_profile_capabilities(existing.profile) {
        access.require(&account, *cap)?;
    }
    let queue_id = archive.enqueue_manual_hook(hook_id, msg_id)?;
    Ok(WriteOutcome {
        value: json!({ "queued": queue_id, "hook": hook_id, "message": msg_id }),
        summary: format!(
            "Queued manual test for AI hook {hook_id} on message {}",
            msg_id.0
        ),
        account,
        undo: None,
    })
}

fn is_command_hook(hook: &moonmail_store::AiHook) -> bool {
    hook.runner.eq_ignore_ascii_case("command") || !hook.command.trim().is_empty()
}

fn hook_profile_capabilities(profile: moonmail_store::HookProfile) -> &'static [Capability] {
    // Matches `agent::scope::allowed_tool_names`: Draft includes all Triage
    // tools (`set_flag`, `set_keyword`, `move` including Trash, `mark_thread`)
    // plus `create_draft`/`update_draft`.
    match profile {
        moonmail_store::HookProfile::ReadOnly => &[Capability::Read],
        moonmail_store::HookProfile::Triage => {
            &[Capability::Flags, Capability::Move, Capability::Trash]
        },
        moonmail_store::HookProfile::Draft => &[
            Capability::Flags,
            Capability::Move,
            Capability::Trash,
            Capability::Draft,
        ],
    }
}

/// Prevent an agent from escalating its own capabilities by saving or running
/// an AI hook whose profile/mail_scope grants broader access than the caller holds.
fn require_hook_execution_grants(
    root: &Path,
    archive: &Archive,
    access: &AccessContext,
    mailboxes: &[moonmail_core::Mailbox],
    mailbox: Option<i64>,
    profile: moonmail_store::HookProfile,
    mail_scope: moonmail_store::HookMailScope,
) -> Result<()> {
    if access.agent().is_none() {
        return Ok(());
    }
    let cross_account = mailbox.is_none()
        || matches!(
            mail_scope,
            moonmail_store::HookMailScope::Archive | moonmail_store::HookMailScope::Correspondence
        );
    let required_caps = hook_profile_capabilities(profile);
    if cross_account {
        access.require_all_known(root, archive, Capability::Read)?;
        for &cap in required_caps {
            access.require_all_known(root, archive, cap)?;
        }
    } else {
        for &cap in required_caps {
            require_hook_mailbox_access(root, archive, access, mailboxes, mailbox, cap)?;
        }
    }
    Ok(())
}

/// Verify `cap` for an AI hook's optional mailbox scope (global hooks require
/// `cap` on every known account in the archive).
fn require_hook_mailbox_access(
    root: &Path,
    archive: &Archive,
    access: &AccessContext,
    mailboxes: &[moonmail_core::Mailbox],
    mailbox: Option<i64>,
    cap: Capability,
) -> Result<String> {
    if let Some(mailbox_id) = mailbox {
        let folder = mailboxes
            .iter()
            .find(|folder| folder.id == mailbox_id)
            .context("No folder with that ID")?;
        access.require(&folder.account, cap)?;
        Ok(folder.account.clone())
    } else {
        access.require_all_known(root, archive, cap)?;
        Ok(String::new())
    }
}
