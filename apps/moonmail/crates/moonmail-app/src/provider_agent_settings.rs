//! Settings → Agents & MCP actions and UI-triggered Undo for reversible
//! agent mutations. None of these actions are in `AGENT_ACTIONS`: only a real
//! click in Moonmail can manage agent keys or permissions.

use {
    crate::provider::*,
    moonmail_store::{AgentPreset, Capability},
    secrecy::ExposeSecret,
};

impl Mail {
    pub(super) fn handle_agent_settings(&mut self, action: Action, message: &Data) -> Result<()> {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        match action {
            Action::AgentAccessToggle => {
                let current = self.archive()?.agent_access_enabled()?;
                let enabled = message
                    .get("enabled")
                    .and_then(Data::as_bool)
                    .unwrap_or(!current);
                self.write_high("agent_access_toggle", move |archive| {
                    archive.set_agent_access_enabled(enabled)
                })?;
                self.status = if enabled {
                    "Agent access enabled".into()
                } else {
                    "Agent access disabled".into()
                };
            },
            Action::AgentKeyCreate => {
                let name = text("name");
                let preset_raw = text("preset");
                let preset = if preset_raw.is_empty() {
                    AgentPreset::ReadOnly
                } else {
                    AgentPreset::parse(&preset_raw)
                        .context("Preset must be read_only, read_and_organize, or full")?
                };
                let accounts = crate::agent::access::known_accounts(&self.root, self.archive()?)?;
                let name_for_write = name.clone();
                let (record, secret) = self.write_high("agent_key_create", move |archive| {
                    archive.create_agent(&name_for_write, preset, &accounts)
                })?;
                self.outside.revealed_key = Some((record.name.clone(), secret));
                self.status = format!("Created agent key for {}", record.name);
            },
            Action::AgentKeyRotate => {
                let id = text("id");
                let id_for_write = id.clone();
                let (record, secret) = self.write_high("agent_key_rotate", move |archive| {
                    archive.rotate_agent_key(&id_for_write)
                })?;
                if record.name == crate::agent::workspace::BUILTIN_ASSISTANT_NAME {
                    crate::agent::workspace::write_assistant_key_file(&self.root, &secret)?;
                }
                self.outside.revealed_key = Some((record.name.clone(), secret));
                self.status = format!("Rotated key for {} (previous key invalidated)", record.name);
            },
            Action::AgentKeyRevoke => {
                let id = text("id");
                let id_for_write = id.clone();
                let record = self.write_high("agent_key_revoke", move |archive| {
                    archive.revoke_agent(&id_for_write)
                })?;
                if record.name == crate::agent::workspace::BUILTIN_ASSISTANT_NAME {
                    crate::agent::workspace::remove_assistant_key_file(&self.root);
                }
                if self
                    .outside
                    .revealed_key
                    .as_ref()
                    .is_some_and(|(name, _)| name == &record.name)
                {
                    self.outside.revealed_key = None;
                }
                self.status = format!("Revoked agent {}", record.name);
            },
            Action::AgentKeyDelete => {
                let id = text("id");
                let existing = self.archive()?.agent_by_id_or_name(&id)?;
                let id_for_write = id.clone();
                self.write_high("agent_key_delete", move |archive| {
                    archive.delete_agent(&id_for_write)
                })?;
                if existing.as_ref().is_some_and(|record| {
                    record.name == crate::agent::workspace::BUILTIN_ASSISTANT_NAME
                }) {
                    crate::agent::workspace::remove_assistant_key_file(&self.root);
                }
                self.outside.revealed_key = None;
                self.status = "Removed agent".into();
            },
            Action::AgentKeyDismiss => {
                self.outside.revealed_key = None;
            },
            Action::AgentPermToggle => {
                let id = text("id");
                let account = text("account");
                let cap_raw = text("capability");
                let cap = Capability::parse(&cap_raw)
                    .with_context(|| format!("Unknown capability `{cap_raw}`"))?;
                let enabled = message
                    .get("enabled")
                    .and_then(Data::as_bool)
                    .context("Missing `enabled`")?;
                let id_for_write = id.clone();
                let account_for_write = account.clone();
                let record = self.write_high("agent_perm_toggle", move |archive| {
                    archive.set_agent_account_capability(
                        &id_for_write,
                        &account_for_write,
                        cap,
                        enabled,
                    )
                })?;
                self.status = format!(
                    "{} `{}` for {} on {account}",
                    if enabled { "Granted" } else { "Revoked" },
                    cap.as_str(),
                    record.name
                );
            },
            Action::AgentPresetApply => {
                let id = text("id");
                let preset_raw = text("preset");
                let preset = AgentPreset::parse(&preset_raw)
                    .context("Preset must be read_only, read_and_organize, or full")?;
                let accounts = crate::agent::access::known_accounts(&self.root, self.archive()?)?;
                let id_for_write = id.clone();
                let record = self.write_high("agent_preset_apply", move |archive| {
                    archive.apply_agent_preset(&id_for_write, preset, &accounts, true)
                })?;
                self.status = format!("Updated {} preset to {}", record.name, preset.as_str());
            },
            Action::AgentUndo => {
                let action_id = text("action_id");
                anyhow::ensure!(!action_id.is_empty(), "Missing action_id");
                let (_, summary) = crate::agent::undo::execute(
                    &self.root,
                    &crate::agent::access::AccessContext::trusted_local(),
                    &action_id,
                    "ui:user",
                )?;
                let summary_for_log = summary.clone();
                self.write_high("agent_undo_log", move |archive| {
                    archive.record_activity(&moonmail_store::Call {
                        source: "ui:user",
                        tool: "undo",
                        writes: true,
                        ok: true,
                        summary: &summary_for_log,
                    })
                })?;
                // Refresh recent activity and visible mail rows immediately.
                let archive = self.archive()?;
                let seen = archive.latest_activity()?;
                self.outside.recent = archive.activity_after(seen.saturating_sub(50), 50)?;
                self.refresh()?;
                self.status = summary;
            },
            _ => bail!("Unknown agent settings action `{action}`"),
        }
        self.outside.settings_cache.borrow_mut().take();
        Ok(())
    }

    pub(super) fn agent_settings_snapshot(
        &self,
        agent_obj: &mut serde_json::Value,
        configured_accounts: &[Account],
        mailboxes: &[moonmail_core::Mailbox],
    ) -> Result<()> {
        static CAPABILITIES_JSON: std::sync::OnceLock<serde_json::Value> =
            std::sync::OnceLock::new();
        static MCP_BINARY: std::sync::OnceLock<String> = std::sync::OnceLock::new();

        let exe = MCP_BINARY.get_or_init(|| {
            std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "moonmail".to_owned())
        });
        let capabilities = CAPABILITIES_JSON.get_or_init(|| {
            let list: Vec<_> = Capability::ALL
                .iter()
                .map(|cap| {
                    json!({
                        "id": cap.as_str(),
                        "label": capability_label(*cap),
                        "base": cap.base().map(Capability::as_str),
                    })
                })
                .collect();
            json!(list)
        });

        let mut account_set = std::collections::BTreeSet::new();
        for account in configured_accounts {
            if !account.email.trim().is_empty() {
                account_set.insert(account.email.clone());
            }
        }
        for mailbox in mailboxes {
            if !mailbox.account.trim().is_empty() {
                account_set.insert(mailbox.account.clone());
            }
        }
        let accounts: Vec<String> = account_set.into_iter().collect();

        let version = self.outside.version;
        let cached = {
            let mut slot = self.outside.settings_cache.borrow_mut();
            let hit = slot
                .as_ref()
                .is_some_and(|(ver, accs, _)| *ver == version && *accs == accounts);
            if !hit {
                let archive = self.archive()?;
                let keys: Vec<_> = archive
                    .list_agents()?
                    .into_iter()
                    .map(|record| {
                        let has_wildcard = record
                            .permissions
                            .get("*")
                            .is_some_and(|caps| caps.bits() != 0);
                        let mut perms = serde_json::Map::new();
                        for account in &accounts {
                            let stored = record.stored_capabilities_for(account);
                            let effective = record.capabilities_for(account);
                            let inherited =
                                has_wildcard && !record.permissions.contains_key(account);
                            let mut flags = serde_json::Map::new();
                            for &cap in Capability::ALL {
                                flags.insert(
                                    cap.as_str().to_owned(),
                                    json!({
                                        "stored": stored.raw_has(cap),
                                        "effective": effective.has(cap),
                                        "inherited": inherited,
                                    }),
                                );
                            }
                            perms.insert(account.clone(), serde_json::Value::Object(flags));
                        }
                        if let Some(&wildcard) = record.permissions.get("*")
                            && wildcard.bits() != 0
                        {
                            let effective = wildcard.effective();
                            let mut flags = serde_json::Map::new();
                            for &cap in Capability::ALL {
                                flags.insert(
                                    cap.as_str().to_owned(),
                                    json!({
                                        "stored": wildcard.raw_has(cap),
                                        "effective": effective.has(cap),
                                        "inherited": false,
                                    }),
                                );
                            }
                            perms.insert("*".to_owned(), serde_json::Value::Object(flags));
                        }
                        json!({
                            "id": record.id,
                            "name": record.name,
                            "fingerprint": record.key_fingerprint,
                            "preset": record.preset,
                            "active": record.is_active(),
                            "has_wildcard": has_wildcard,
                            "created_at": record.created_at,
                            "rotated_at": record.rotated_at,
                            "last_used_at": record.last_used_at,
                            "revoked_at": record.revoked_at,
                            "permissions": perms,
                        })
                    })
                    .collect();
                *slot = Some((
                    version,
                    accounts.clone(),
                    outside::AgentSettingsCache {
                        access_enabled: archive.agent_access_enabled()?,
                        accounts: json!(accounts),
                        keys: json!(keys),
                    },
                ));
            }
            slot.as_ref().map(|(_, _, entry)| entry.clone())
        };

        let revealed = self.outside.revealed_key.as_ref().map(|(name, secret)| {
            json!({
                "name": name,
                "api_key": secret.expose_secret(),
                "mcp_command": format!("MOONMAIL_AGENT_KEY={} {exe} mcp", secret.expose_secret()),
                "mcp_env_var": "MOONMAIL_AGENT_KEY",
            })
        });
        if let Some(cached) = cached {
            agent_obj["access_enabled"] = json!(cached.access_enabled);
            agent_obj["accounts"] = cached.accounts;
            agent_obj["keys"] = cached.keys;
        }
        agent_obj["capabilities"] = capabilities.clone();
        agent_obj["mcp_binary"] = json!(exe);
        agent_obj["revealed"] = json!(revealed);
        Ok(())
    }
}

const fn capability_label(cap: Capability) -> &'static str {
    match cap {
        Capability::Read => "Read mail",
        Capability::Flags => "Flags & tags",
        Capability::Move => "Move & archive",
        Capability::Trash => "Move to Trash",
        Capability::Draft => "Write drafts",
        Capability::Send => "Send (with approval)",
        Capability::Rules => "Rules & searches",
        Capability::Folders => "Manage folders",
        Capability::CalendarRead => "Calendar read",
        Capability::CalendarWrite => "Calendar write",
    }
}

#[cfg(test)]
mod tests {
    use {
        super::{
            super::tests::{bundled_workspace, data},
            *,
        },
        moonmail_store::IncomingMessage,
        secrecy::SecretString,
    };

    #[test]
    fn settings_agents_lifecycle_undo_and_shortcuts_sheet_render_cleanly() -> Result<()> {
        let dir = tempfile::tempdir()?;
        moonmail_store::seed_demo(&mut Archive::open(dir.path())?, &FileBlobs::new(dir.path()))?;
        let mut mail = Mail::new(dir.path().to_owned(), true)
            .with_font_config(dir.path().join("ui/style.luau"));
        mail.initialize()?;

        // Create key via Settings action; key is revealed once in snapshot until dismissed.
        mail.handle(data(json!({
            "action": "agent_key_create",
            "name": "Claude Code",
            "preset": "read_only"
        })))?;
        let snap = mail.snapshot()?;
        let api_key = snap["agent"]["revealed"]["api_key"]
            .as_str()
            .context("revealed api_key")?
            .to_owned();
        assert!(api_key.starts_with("mmk_"));
        let agent_id = snap["agent"]["keys"]
            .as_array()
            .context("agent keys")?
            .iter()
            .find(|entry| entry["name"].as_str() == Some("Claude Code"))
            .and_then(|entry| entry["id"].as_str())
            .context("Claude Code agent id")?
            .to_owned();
        let account = snap["agent"]["accounts"][0]
            .as_str()
            .context("account")?
            .to_owned();

        // Render Settings → Agents & MCP AND the Shortcuts Sheet in Moonframe.
        let mut workspace = bundled_workspace()?;
        workspace.set_host("mail", data(snap));
        workspace.send("settings", "settings", data(json!({ "page": "agents" })));
        workspace.send("shell", "shell", data(json!("help-shortcuts")));
        assert!(
            workspace.problems().is_empty(),
            "Luau problems: {:?}",
            workspace.problems()
        );
        let settings_view = format!(
            "{:?}",
            workspace.slot("settings").context("settings slot")?.view()
        );
        assert!(settings_view.contains("Claude Code"));
        assert!(settings_view.contains("Rotate key"));
        let shell_node = workspace
            .slot("shell")
            .context("shell slot")?
            .view()
            .context("shell view")?;
        fn find_shortcuts_overlay(
            node: &moonframe::moonframe_core::Node,
        ) -> Option<&moonframe::moonframe_core::Overlay> {
            use moonframe::moonframe_core::{Data, Node};
            match node {
                Node::Overlay(overlay)
                    if overlay.open
                        && overlay.dismiss.as_ref()
                            == Some(&Data::String("shortcuts-close".into())) =>
                {
                    Some(overlay)
                },
                Node::Overlay(overlay) => find_shortcuts_overlay(&overlay.content),
                Node::Stack(stack) => stack.children.iter().find_map(find_shortcuts_overlay),
                Node::Panel(panel) => panel.children.iter().find_map(find_shortcuts_overlay),
                Node::Split(split) => split
                    .panes
                    .iter()
                    .flat_map(|p| &p.children)
                    .find_map(find_shortcuts_overlay),
                Node::Popover(popover) => popover
                    .anchor
                    .iter()
                    .find_map(find_shortcuts_overlay)
                    .or_else(|| find_shortcuts_overlay(&popover.content)),
                _ => None,
            }
        }
        let shortcuts_overlay =
            find_shortcuts_overlay(shell_node).context("Missing open shortcuts-sheet overlay")?;
        assert_eq!(shortcuts_overlay.width, Some(620.0));
        assert_eq!(shortcuts_overlay.look.style.padding.top, Some(0.0));
        assert_eq!(shortcuts_overlay.look.style.padding.left, Some(0.0));
        let moonframe::moonframe_core::Node::Stack(shortcuts_content) =
            shortcuts_overlay.content.as_ref()
        else {
            anyhow::bail!("shortcuts-sheet overlay content must be a column stack");
        };
        assert!(
            shortcuts_content.look.style.border.is_none()
                && shortcuts_content.look.style.background.is_none(),
            "shortcuts-sheet content must not nest a duplicate bordered card inside ui.overlay"
        );
        let shortcuts_debug = format!("{shortcuts_content:?}");
        assert!(shortcuts_debug.contains("Keyboard Shortcuts"));
        assert!(shortcuts_debug.contains("Archive"));

        // Dismissing removes the one-time key from RAM & snapshots.
        mail.handle(data(json!({ "action": "agent_key_dismiss" })))?;
        assert!(mail.snapshot()?["agent"]["revealed"].is_null());

        // Grant `flags` on the account, mutate a message via authenticated agent call, then undo via UI.
        mail.handle(data(json!({
            "action": "agent_perm_toggle",
            "id": agent_id,
            "account": account,
            "capability": "flags",
            "enabled": true
        })))?;
        let first = mail.page.rows.first().context("row")?.clone();
        let initial_unread = first.unread;
        let auth = crate::agent::access::AgentAuth::Key(SecretString::from(api_key.clone()));
        let args = json!({ "ids": [first.id.0], "flag": "seen", "value": initial_unread });
        let res = crate::agent::tools::call_with_auth(
            dir.path(),
            "mcp",
            &auth,
            "set_flag",
            args.as_object().context("args")?,
        )?;
        let action_id = res["action_id"].as_str().context("action_id")?;
        assert!(action_id.starts_with("act_"));
        assert!(mail.outside_changes()?);

        // UI Undo reverses the mutation and marks it undone in activity.
        mail.handle(data(
            json!({ "action": "agent_undo", "action_id": action_id }),
        ))?;
        assert_eq!(
            mail.archive()?.detail(first.id)?.summary.unread,
            initial_unread
        );

        // Rotate and revoke immediately invalidate old keys.
        mail.handle(data(
            json!({ "action": "agent_key_rotate", "id": agent_id }),
        ))?;
        let rotated_key = mail.snapshot()?["agent"]["revealed"]["api_key"]
            .as_str()
            .context("rotated key")?
            .to_owned();
        assert_ne!(rotated_key, api_key);
        assert!(
            crate::agent::tools::call_with_auth(
                dir.path(),
                "mcp",
                &auth,
                "mailboxes",
                &serde_json::Map::new(),
            )
            .is_err(),
            "old key must fail immediately after rotation"
        );
        mail.handle(data(
            json!({ "action": "agent_key_revoke", "id": agent_id }),
        ))?;
        let new_auth = crate::agent::access::AgentAuth::Key(SecretString::from(rotated_key));
        assert!(
            crate::agent::tools::call_with_auth(
                dir.path(),
                "mcp",
                &new_auth,
                "mailboxes",
                &serde_json::Map::new(),
            )
            .is_err(),
            "revoked key must fail immediately"
        );
        Ok(())
    }

    #[test]
    fn per_account_permissions_isolate_accounts_and_keep_send_approval_card() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let parser = moonmail_mime::StalwartParser::default();
        let mut archive = Archive::open(dir.path())?;
        let box_a = archive.mailbox("a@example.com", "INBOX")?;
        let box_b = archive.mailbox("b@example.com", "INBOX")?;
        let msg_a = archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "a@example.com",
                mailbox: box_a,
                origin: "test",
                epoch: 1,
                uid: Some(1),
                seen: false,
                starred: false,
                received_at: 1_700_000_000,
                raw: b"From: alice@example.com\r\nTo: a@example.com\r\nSubject: A\r\n\r\nhello A",
            },
        )?;
        let msg_b = archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: "b@example.com",
                mailbox: box_b,
                origin: "test",
                epoch: 1,
                uid: Some(1),
                seen: false,
                starred: false,
                received_at: 1_700_000_001,
                raw: b"From: bob@example.com\r\nTo: b@example.com\r\nSubject: B\r\n\r\nhello B",
            },
        )?;

        // Grant Read + Flags + Draft on account A ONLY; zero access on account B.
        let (agent, key) = archive.create_agent(
            "ScopedBot",
            AgentPreset::ReadOnly,
            &["a@example.com".to_owned()],
        )?;
        archive.set_agent_account_capability(
            &agent.id,
            "a@example.com",
            Capability::Flags,
            true,
        )?;
        archive.set_agent_account_capability(
            &agent.id,
            "a@example.com",
            Capability::Draft,
            true,
        )?;
        drop(archive);

        let auth = crate::agent::access::AgentAuth::Key(key.clone());
        // Account A flag mutation succeeds.
        let ok_args = json!({ "ids": [msg_a.0], "flag": "seen", "value": true });
        assert!(
            crate::agent::tools::call_with_auth(
                dir.path(),
                "mcp",
                &auth,
                "set_flag",
                ok_args.as_object().context("args")?,
            )
            .is_ok()
        );
        // Account B read and flag mutation are both denied server-side.
        let read_b = json!({ "id": msg_b.0 });
        assert!(
            crate::agent::tools::call_with_auth(
                dir.path(),
                "mcp",
                &auth,
                "message",
                read_b.as_object().context("args")?,
            )
            .is_err()
        );
        let flag_b = json!({ "ids": [msg_b.0], "flag": "seen", "value": true });
        assert!(
            crate::agent::tools::call_with_auth(
                dir.path(),
                "mcp",
                &auth,
                "set_flag",
                flag_b.as_object().context("args")?,
            )
            .is_err()
        );

        // Create draft on account A, then try send_draft WITHOUT Send capability -> denied!
        let draft_args = json!({
            "account": "a@example.com",
            "to": "alice@example.com",
            "subject": "Hi",
            "body": "Body",
            "open": false
        });
        let draft_id = crate::agent::tools::call_with_auth(
            dir.path(),
            "mcp",
            &auth,
            "create_draft",
            draft_args.as_object().context("args")?,
        )?["id"]
            .as_str()
            .context("draft id")?
            .to_owned();
        let send_args = json!({ "id": draft_id, "wait": 0 });
        assert!(
            crate::agent::tools::call_with_auth(
                dir.path(),
                "mcp",
                &auth,
                "send_draft",
                send_args.as_object().context("args")?,
            )
            .is_err(),
            "send_draft must be denied without Capability::Send"
        );

        // Grant Capability::Send -> send_draft enters pending approval card (never auto-sends!).
        Archive::open(dir.path())?.set_agent_account_capability(
            &agent.id,
            "a@example.com",
            Capability::Send,
            true,
        )?;
        let pending = crate::agent::tools::call_with_auth(
            dir.path(),
            "mcp",
            &auth,
            "send_draft",
            send_args.as_object().context("args")?,
        )?;
        assert_eq!(pending["state"], "pending");
        assert_eq!(Archive::open(dir.path())?.outbox_count()?, 0);
        Ok(())
    }

    #[test]
    fn wildcard_grants_display_effective_access_and_allow_revoking_inherited_cells() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        archive.mailbox("a@example.com", "INBOX")?;
        archive.mailbox("b@example.com", "INBOX")?;
        let (agent, _) = archive.create_agent("WildcardUI", AgentPreset::ReadOnly, &[])?;
        archive.set_agent_account_capability(&agent.id, "*", Capability::Read, true)?;
        archive.set_agent_account_capability(&agent.id, "*", Capability::Flags, true)?;
        drop(archive);

        let mut mail = Mail::new(dir.path().to_owned(), false)
            .with_font_config(dir.path().join("ui/style.luau"));
        mail.initialize()?;
        let snap = mail.snapshot()?;
        let entry = snap["agent"]["keys"]
            .as_array()
            .context("keys")?
            .iter()
            .find(|k| k["id"] == agent.id)
            .context("wildcard agent in snapshot")?;
        assert_eq!(entry["has_wildcard"], true);
        assert_eq!(
            entry["permissions"]["a@example.com"]["read"]["effective"],
            true
        );
        assert_eq!(
            entry["permissions"]["a@example.com"]["read"]["inherited"],
            true
        );
        assert_eq!(
            entry["permissions"]["a@example.com"]["flags"]["effective"],
            true
        );
        assert_eq!(
            entry["permissions"]["b@example.com"]["flags"]["effective"],
            true
        );
        assert_eq!(entry["permissions"]["*"]["flags"]["effective"], true);

        // Revoking one inherited capability on a@example.com keeps Read on A and
        // leaves B untouched.
        mail.handle(data(json!({
            "action": "agent_perm_toggle",
            "id": agent.id,
            "account": "a@example.com",
            "capability": "flags",
            "enabled": false,
        })))?;
        let snap2 = mail.snapshot()?;
        let entry2 = snap2["agent"]["keys"]
            .as_array()
            .context("keys")?
            .iter()
            .find(|k| k["id"] == agent.id)
            .context("agent after revoke")?;
        assert_eq!(
            entry2["permissions"]["a@example.com"]["read"]["effective"],
            true
        );
        assert_eq!(
            entry2["permissions"]["a@example.com"]["read"]["inherited"],
            false
        );
        assert_eq!(
            entry2["permissions"]["a@example.com"]["flags"]["effective"],
            false
        );
        assert_eq!(
            entry2["permissions"]["b@example.com"]["flags"]["effective"],
            true
        );
        assert_eq!(
            entry2["permissions"]["b@example.com"]["flags"]["inherited"],
            true
        );

        // Revoking Read on `*` revokes inherited access on B too.
        mail.handle(data(json!({
            "action": "agent_perm_toggle",
            "id": agent.id,
            "account": "*",
            "capability": "read",
            "enabled": false,
        })))?;
        let snap3 = mail.snapshot()?;
        let entry3 = snap3["agent"]["keys"]
            .as_array()
            .context("keys")?
            .iter()
            .find(|k| k["id"] == agent.id)
            .context("agent after wildcard revoke")?;
        assert_eq!(
            entry3["permissions"]["b@example.com"]["read"]["effective"],
            false
        );
        assert_eq!(
            entry3["permissions"]["b@example.com"]["flags"]["effective"],
            false
        );
        assert_eq!(
            entry3["permissions"]["a@example.com"]["read"]["effective"],
            true
        );
        Ok(())
    }
}
