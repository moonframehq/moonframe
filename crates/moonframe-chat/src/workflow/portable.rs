//! Explicit, data-only transfer of one workflow. An incoming copy can only
//! create a fresh, unlinked library entry after the recipient reviews it.
use {
    super::{PAGE, Spec, library},
    anyhow::{Context, Result},
    serde_json::{Value, json},
    std::path::Path,
};

pub(in crate::workflow) fn allows(from: &str, request: &Value) -> bool {
    let op = request["op"].as_str().unwrap_or_default();
    if from == PAGE {
        return op != "receive";
    }
    if from == "shell/open-copy#open" {
        return op == "receive";
    }
    matches!(op, "list" | "share") && sharing(from)
}

pub(crate) fn sharing(from: &str) -> bool {
    from.strip_prefix("shell/apps-page#apps/saved-uis#saved/share-ui#saved-")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn validate(text: &str) -> Result<(), String> {
    Spec::parse(text)
        .map(drop)
        .map_err(|err| format!("Invalid workflow. {err:#}"))
}

pub(super) fn receive(dir: &Path, request: &Value) -> Result<Value> {
    let text = request["text"]
        .as_str()
        .context("No workflow in this copy")?;
    let spec = Spec::parse(text)?;
    library::change(dir, &json!({"op":"save", "spec":spec}))?;
    Ok(json!({"saved":true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_specific_to_the_dialog_and_direction() {
        let sender = "shell/apps-page#apps/saved-uis#saved/share-ui#saved-3";
        let recipient = "shell/open-copy#open";
        for (from, op, allowed) in [
            (sender, "share", true),
            (sender, "list", true),
            (sender, "save", false),
            (sender, "receive", false),
            (recipient, "receive", true),
            (recipient, "share", false),
            ("shell#other/open-copy#open", "receive", false),
            ("window-2/open-copy#open", "receive", false),
        ] {
            assert_eq!(allows(from, &json!({"op":op})), allowed);
        }
    }

    #[test]
    fn no_local_identifiers_or_permissions_cross_the_boundary() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let text = json!({"version":1,"title":"Release","instructions":"Review {{project}}"});
        let request = json!({"text":text.to_string(),"id":"someone-else","seed":{"id":"saved-1"}});
        receive(dir.path(), &request)?;
        let items = library::read(dir.path())?;
        assert_ne!(items[0].id, "someone-else");
        assert!(items[0].seed.is_none());
        let mut bad = text;
        bad["approve"] = json!(true);
        assert!(receive(dir.path(), &json!({"text":bad.to_string()})).is_err());
        Ok(())
    }
}
