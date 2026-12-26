//! Keyword rules and saved searches.

use super::*;

/// The most messages `rule_apply` touches in one call.
const RULE_APPLY_MAX: usize = 5000;

pub(super) fn save_rule(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    let mailbox = args.required_integer("mailbox")?;
    let mailboxes = archive.mailboxes()?;
    let folder = mailboxes
        .iter()
        .find(|folder| folder.id == mailbox)
        .cloned()
        .context("No folder with that ID")?;
    access.require(&folder.account, Capability::Rules)?;
    let destination = args.integer("destination")?;
    if let Some(dest_id) = destination {
        let dest = mailboxes
            .iter()
            .find(|folder| folder.id == dest_id)
            .context("No destination folder with that ID")?;
        access.require(&dest.account, Capability::Rules)?;
    }
    let rule_id = args.integer("id")?.unwrap_or(0);
    if rule_id > 0 {
        let existing = archive
            .keyword_rules()?
            .into_iter()
            .find(|rule| rule.id == rule_id)
            .context("No rule with that ID")?;
        let existing_folder = mailboxes
            .iter()
            .find(|folder| folder.id == existing.mailbox)
            .context("No folder for that existing rule")?;
        access.require(&existing_folder.account, Capability::Rules)?;
    }
    let account = folder.account.clone();
    let source = args.text("query").unwrap_or_default();
    let predicate = if source.trim().is_empty() {
        moonmail_core::MailPredicate::Account(folder.account)
    } else {
        moonmail_search::parse_query(source)?
    };
    let rule = KeywordRule {
        id: rule_id,
        revision: args.integer("revision")?.unwrap_or(0),
        mailbox,
        name: args.required("name")?.trim().into(),
        source: source.into(),
        predicate,
        destination,
        keyword: args.text("keyword").unwrap_or_default().into(),
        value: args.boolean("value")?.unwrap_or(true),
        enabled: args.boolean("enabled")?.unwrap_or(true),
    };
    let id = archive.save_keyword_rule(&rule)?;
    Ok(WriteOutcome {
        value: json!({ "id": id, "note": "Applies to messages entering the folder from now on; rule_apply runs it on current ones" }),
        summary: format!("Saved rule “{}” on {}", rule.name, folder.name),
        account,
        undo: None,
    })
}

pub(super) fn delete_rule(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    let id = args.required_integer("id")?;
    let rule = archive
        .keyword_rules()?
        .into_iter()
        .find(|rule| rule.id == id)
        .context("No rule with that ID")?;
    let folder = archive
        .mailboxes()?
        .into_iter()
        .find(|folder| folder.id == rule.mailbox)
        .context("No folder for that rule")?;
    access.require(&folder.account, Capability::Rules)?;
    archive.delete_keyword_rule(id, args.required_integer("revision")?)?;
    Ok(WriteOutcome {
        value: json!({ "deleted": id }),
        summary: format!("Deleted rule {id}"),
        account: folder.account,
        undo: None,
    })
}

pub(super) fn apply_rule(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        mut archive,
        ..
    } = call;
    let id = args.required_integer("id")?;
    let rule = archive
        .keyword_rules()?
        .into_iter()
        .find(|rule| rule.id == id)
        .context("No rule with that ID")?;
    let folder = archive
        .mailboxes()?
        .into_iter()
        .find(|folder| folder.id == rule.mailbox)
        .context("No folder for that rule")?;
    access.require(&folder.account, Capability::Rules)?;
    let ids = folder_matches(root, &mut archive, &rule)?;
    let mut applied = 0;
    for chunk in ids.chunks(100) {
        applied += archive.apply_keyword_rule(rule.id, rule.revision, chunk)?;
    }
    Ok(WriteOutcome {
        value: json!({ "matched": ids.len(), "applied": applied, "capped": ids.len() == RULE_APPLY_MAX }),
        summary: format!("Ran rule “{}” on {applied} message(s)", rule.name),
        account: folder.account,
        undo: None,
    })
}

pub(super) fn save_search(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        mut archive,
        ..
    } = call;
    access.require_all_known(root, &archive, Capability::Rules)?;
    let name = args.required("name")?.trim();
    let source = args.required("query")?;
    let predicate = moonmail_search::parse_query(source)?;
    let id = archive.save_search(name, source, &predicate)?;
    Ok(WriteOutcome {
        value: json!({ "id": id }),
        summary: format!("Saved search “{name}”"),
        account: String::new(),
        undo: None,
    })
}

pub(super) fn delete_search(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        archive,
        ..
    } = call;
    access.require_all_known(root, &archive, Capability::Rules)?;
    let id = args.required_integer("id")?;
    let name = archive.saved_search(id)?.name;
    archive.delete_search(id)?;
    Ok(WriteOutcome {
        value: json!({ "deleted": id }),
        summary: format!("Deleted saved search “{name}”"),
        account: String::new(),
        undo: None,
    })
}

/// Messages now in the rule's folder that match it, up to the cap.
fn folder_matches(
    root: &Path,
    archive: &mut Archive,
    rule: &KeywordRule,
) -> Result<Vec<MessageId>> {
    let mut query = MailQuery {
        mailbox: Some(rule.mailbox),
        ..MailQuery::default()
    };
    let mut ids = Vec::new();
    loop {
        let found = page(root, archive, &rule.source, query.clone(), 100)?;
        ids.extend(found.rows.iter().map(|row| row.id));
        match found.next {
            Some(next) if ids.len() < RULE_APPLY_MAX => query.before = Some(next),
            _ => break,
        }
    }
    ids.truncate(RULE_APPLY_MAX);
    Ok(ids)
}
