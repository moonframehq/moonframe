//! Creating, renaming and deleting folders.

use super::*;

pub(super) fn delete_folder(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        mut archive,
        ..
    } = call;
    let id = args.required_integer("id")?;
    let folder = archive
        .mailboxes()?
        .into_iter()
        .find(|folder| folder.id == id)
        .context("No folder with that ID")?;
    access.require(&folder.account, Capability::Folders)?;
    folder_edit(
        root,
        &mut archive,
        &folder.account,
        moonmail_store::FolderEdit::Delete(id),
    )?;
    Ok(WriteOutcome {
        value: json!({ "deleted": id, "note": "Local folders go at once; server folders on the next sync" }),
        summary: format!("Deleted folder {} ({} messages)", folder.name, folder.total),
        account: folder.account,
        undo: None,
    })
}

pub(super) fn edit_folder(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        access,
        args,
        mut archive,
        ..
    } = call;
    let name = args.required("name")?.to_owned();
    let (account, edit, summary) = if let Some(id) = args.integer("id")? {
        let folder = archive
            .mailboxes()?
            .into_iter()
            .find(|folder| folder.id == id)
            .context("No folder with that ID")?;
        access.require(&folder.account, Capability::Folders)?;
        let summary = format!("Renamed folder {} to {name}", folder.name);
        (
            folder.account,
            moonmail_store::FolderEdit::Rename { id, name },
            summary,
        )
    } else {
        let account = args.required("account")?.to_owned();
        access.require(&account, Capability::Folders)?;
        let summary = format!("Created folder {name}");
        (account, moonmail_store::FolderEdit::Create(name), summary)
    };
    folder_edit(root, &mut archive, &account, edit)?;
    Ok(WriteOutcome {
        value: json!({ "account": account, "note": "Local folders change at once; server folders on the next sync" }),
        summary,
        account,
        undo: None,
    })
}

/// As the folder editor does it: local folders change now, server folders
/// queue for the account's worker.
pub fn folder_edit(
    root: &Path,
    archive: &mut Archive,
    account: &str,
    edit: moonmail_store::FolderEdit,
) -> Result<()> {
    let demo = std::env::var_os("MOONMAIL_DEMO").is_some();
    if demo || account == "local" {
        archive.edit_local_folder(account, edit)?;
    } else {
        anyhow::ensure!(
            Account::load_for(root, account)?.is_some(),
            "Connect this account before changing its server folders"
        );
        archive.queue_folder_edit(account, edit)?;
    }
    Ok(())
}
