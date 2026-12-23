use {
    crate::view_access::{NAME, View, WAIT, within},
    moonframe_core::{ActionError, ActionPermission, ActionScope, SemanticAction},
    moonframe_providers::{Caller, to_json},
    serde::Deserialize,
    serde_json::json,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Discover {
    owner: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invoke {
    owner: String,
    action: String,
    id: String,
    revision: String,
}

fn failure(code: &str) -> String {
    json!({"error": {"code": code}}).to_string()
}

impl View {
    pub(super) fn semantic(
        &self,
        caller: &Caller,
        method: &str,
        args: &str,
    ) -> Result<String, String> {
        // The loader grants moonframe.view (including legacy act). No guest
        // field can upgrade a read or choose its namespace.
        if !caller.capabilities.iter().any(|cap| cap == NAME) {
            return Ok(failure("unauthorized"));
        }
        let (owner, request) = if method == "actions" {
            let Ok(look) = serde_json::from_str::<Discover>(args) else {
                return Ok(failure("invalid_request"));
            };
            (look.owner, None)
        } else {
            let Ok(Invoke {
                owner,
                action,
                id,
                revision,
            }) = serde_json::from_str(args)
            else {
                return Ok(failure("invalid_request"));
            };
            (owner, Some((SemanticAction { action, id }, revision)))
        };
        let namespace = caller.namespace.clone();
        if !within(namespace.as_deref(), &owner) {
            return Ok(failure("unauthorized"));
        }
        let folder = caller.folder.clone();
        let (result, _) = self
            .0
            .on(crate::app::Which::Front, WAIT, move |app, window, cx| {
                if app.workspace.kept_from_provider(&folder).contains(&owner) {
                    return Ok(Err(ActionError::Unauthorized));
                }
                let scope = ActionScope {
                    namespace: namespace.as_deref(),
                    permission: ActionPermission::Operate,
                };
                // A different front window can have the same owner name.
                let prefix = format!("{}.", window.window_handle().window_id().as_u64());
                let Some((target, revision)) = request else {
                    return Ok(app
                        .workspace
                        .view_actions(&owner, scope)
                        .map(|mut catalog| {
                            catalog.revision.insert_str(0, &prefix);
                            Some(catalog)
                        }));
                };
                let result = revision
                    .strip_prefix(&prefix)
                    .ok_or(ActionError::Stale)
                    .and_then(|stamp| {
                        app.workspace
                            .checked_action_reference(&owner, scope, &target, stamp)
                    })
                    .and_then(|reference| {
                        app.act_on_view(
                            &owner,
                            &|name| name == owner,
                            &reference,
                            &moonframe_core::ViewAct::Click,
                            window,
                            cx,
                        )
                        .map_err(|_| ActionError::Stale)
                    });
                Ok(result.map(|()| None))
            })?;
        Ok(match result {
            Ok(Some(catalog)) => to_json(&catalog.data()).to_string(),
            Ok(None) => json!({"dispatched": true}).to_string(),
            Err(error) => failure(error.code()),
        })
    }
}

#[cfg(test)]
mod tests {
    use {
        crate::view_access::{NAME, View},
        moonframe_providers::{Caller, HostCapability},
    };

    #[test]
    fn rejects_missing_grant_namespace_escape_and_injected_scope_before_window_lookup() {
        let view = View(Default::default());
        let mut caller = Caller {
            provider: "test".into(),
            folder: "/p".into(),
            root: "/".into(),
            namespace: Some("acme".into()),
            capabilities: vec![],
        };
        let denied = Ok(r#"{"error":{"code":"unauthorized"}}"#.to_owned());
        assert_eq!(
            view.call(&caller, "actions", r#"{"owner":"acme:m"}"#),
            denied
        );
        caller.capabilities.push(NAME.into());
        assert_eq!(
            view.call(&caller, "actions", r#"{"owner":"acmex:m"}"#),
            denied
        );
        assert_eq!(
            view.call(
                &caller,
                "invoke",
                r#"{"owner":"m","action":"go","id":"a","revision":"1"}"#
            ),
            denied
        );
        assert_eq!(
            view.call(&caller, "actions", r#"{"owner":"acme:m","namespace":null}"#),
            Ok(r#"{"error":{"code":"invalid_request"}}"#.to_owned())
        );
    }
}
