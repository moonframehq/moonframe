use {
    super::{
        access::{AccessContext, AgentAuth},
        args::Args,
        read, requests,
        undo::UndoPayload,
        write,
    },
    anyhow::{Result, bail},
    moonmail_store::Capability,
    serde_json::{Map, Value, json},
    std::path::Path,
};

/// What a parameter holds, for the JSON Schema and command-line parsing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Integer,
    Boolean,
    /// Message IDs: a JSON list, or `1,2,3` on the command line.
    Ids,
    /// A folder ID or a role name such as `archive`.
    Folder,
    /// A JSON object; `--name '{"key":1}'` on the command line.
    Object,
}

/// What a tool does, which decides how it runs and whether agents ask first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Only looks at mail.
    Read,
    /// Changes mail (and, through the outbox, the server).
    Write,
    /// Asks the open app to show something or tell what it shows; changes
    /// no mail.
    Show,
    /// Asks the open app to act as a click would.
    Act,
}

impl Tool {
    /// May change mail or the app: agents ask the user first.
    pub fn writes(&self) -> bool {
        matches!(self.effect, Effect::Write | Effect::Act)
    }
}

pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub about: &'static str,
}

pub struct Tool {
    pub name: &'static str,
    pub about: &'static str,
    pub effect: Effect,
    /// Primary capability gate for `tools/list` filtering (some tools like
    /// `move`, `undo`, `app_action`, and `add_account` apply additional rules).
    pub capability: Option<Capability>,
    pub params: &'static [Param],
}

const fn p(name: &'static str, kind: Kind, required: bool, about: &'static str) -> Param {
    Param {
        name,
        kind,
        required,
        about,
    }
}

const QUERY: &str = "Moonmail search: words, \"phrases\", subject: body: from: to: cc: filename: account: in:FOLDER is:unread|read|starred keyword: tag: sender-address: recipient-address: after:YYYY-MM-DD before:YYYY-MM-DD, AND/OR/NOT and parentheses";
const APP_ACTION: &str = "Do what a click in Moonmail's window does, by its UI action: navigation (inbox for all accounts, folder, account, filter, search, select, next, previous, sort, threaded, thread_branch, layout, list_position, calendar_open, calendar_jump, calendar_folder, calendar_load), selection (toggle_selection, selection_flag, star, unread, thread_read), filing (archive_messages, trash_messages, move_messages, copy_messages, keyword_set), writing (compose, reply, reply_all, forward, draft with field recipients|cc|bcc|subject|body and value, draft_open, draft_discard, queue_only), queue (send the open draft: asks the user like send_draft), rules (rule_save, rule_apply, rule_delete), folders (folder_create, folder_rename, folder_delete, folder_role, folder_sync) and sync. Actions that open files, change accounts, credentials or settings, delete permanently, or send are the user's own. Check the result with app_state.";
const LIMIT: Param = p("limit", Kind::Integer, false, "Most rows returned");
const ID: Param = p("id", Kind::Integer, true, "Local message ID");
const IDS: Param = p("ids", Kind::Ids, true, "Local message IDs, at most 100");

pub const TOOLS: &[Tool] = &[
    Tool {
        name: "accounts",
        about: "List connected mail accounts.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[],
    },
    Tool {
        name: "mailboxes",
        about: "List folders with their IDs, roles, and message and unread counts.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[p("account", Kind::Text, false, "Only this account")],
    },
    Tool {
        name: "search",
        about: "Find messages, newest first: metadata and a snippet, never bodies. Without a query, lists a folder or account.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[
            p("query", Kind::Text, false, QUERY),
            p("mailbox", Kind::Integer, false, "Only this folder ID"),
            p("account", Kind::Text, false, "Only this account"),
            p("unread", Kind::Boolean, false, "Only unread messages"),
            LIMIT,
        ],
    },
    Tool {
        name: "message",
        about: "Read one message: headers, plain-text body, keywords and folders.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[
            ID,
            p(
                "max_chars",
                Kind::Integer,
                false,
                "Body characters returned (default 20000)",
            ),
        ],
    },
    Tool {
        name: "thread",
        about: "Messages in the same reply thread as a message.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[ID, LIMIT],
    },
    Tool {
        name: "correspondence",
        about: "Messages exchanged with the same people as a message, in either direction.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[ID, LIMIT],
    },
    Tool {
        name: "rules",
        about: "List folder-entry rules: each sets or clears a keyword on messages entering its folder.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[],
    },
    Tool {
        name: "rule_preview",
        about: "Dry run: which messages now in a folder match a rule condition. Changes nothing.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[
            p("mailbox", Kind::Integer, true, "Folder ID the rule watches"),
            p(
                "query",
                Kind::Text,
                false,
                "Subject or metadata condition; empty matches all",
            ),
            LIMIT,
        ],
    },
    Tool {
        name: "saved_searches",
        about: "List saved searches.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[],
    },
    Tool {
        name: "drafts",
        about: "List drafts, newest first.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[LIMIT],
    },
    Tool {
        name: "activity",
        about: "Changes made through this interface, oldest first.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[
            p("after", Kind::Integer, false, "Only entries after this ID"),
            LIMIT,
        ],
    },
    Tool {
        name: "set_flag",
        about: "Mark messages read or unread, flagged or unflagged.",
        effect: Effect::Write,
        capability: Some(Capability::Flags),
        params: &[
            IDS,
            p("flag", Kind::Text, true, "`seen` or `flagged`"),
            p(
                "value",
                Kind::Boolean,
                true,
                "true sets the flag, false clears it",
            ),
        ],
    },
    Tool {
        name: "set_keyword",
        about: "Add or remove a keyword (tag) on messages.",
        effect: Effect::Write,
        capability: Some(Capability::Flags),
        params: &[
            IDS,
            p(
                "keyword",
                Kind::Text,
                true,
                "IMAP keyword, such as `followup`",
            ),
            p(
                "value",
                Kind::Boolean,
                false,
                "false removes it (default true)",
            ),
        ],
    },
    Tool {
        name: "move",
        about: "Move messages to a folder or role; the server follows when the app syncs.",
        effect: Effect::Write,
        capability: Some(Capability::Move),
        params: &[
            IDS,
            p(
                "to",
                Kind::Folder,
                true,
                "Folder ID, or a role: archive, trash, inbox, junk",
            ),
            p(
                "from",
                Kind::Integer,
                false,
                "Source folder ID; default all of the message's folders",
            ),
        ],
    },
    Tool {
        name: "undo",
        about: "Reverse a previous reversible agent action by its `act_*` action ID (flags, tags, moves, drafts).",
        effect: Effect::Write,
        capability: None,
        params: &[p(
            "action_id",
            Kind::Text,
            true,
            "Typed action ID (`act_*`) returned by a mutating tool",
        )],
    },
    Tool {
        name: "rule_save",
        about: "Create a folder-entry rule, or replace one by id and revision. Applies to future arrivals only; use rule_apply for current messages.",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[
            p("mailbox", Kind::Integer, true, "Folder ID the rule watches"),
            p("name", Kind::Text, true, "Rule name, unique in its folder"),
            p(
                "query",
                Kind::Text,
                false,
                "Subject or metadata condition; empty matches all",
            ),
            p(
                "keyword",
                Kind::Text,
                false,
                "Keyword the rule sets or clears",
            ),
            p(
                "value",
                Kind::Boolean,
                false,
                "false clears the keyword (default true)",
            ),
            p(
                "destination",
                Kind::Integer,
                false,
                "Move into this folder instead of editing keywords",
            ),
            p("enabled", Kind::Boolean, false, "Default true"),
            p("id", Kind::Integer, false, "Rule to replace"),
            p("revision", Kind::Integer, false, "Its current revision"),
        ],
    },
    Tool {
        name: "rule_delete",
        about: "Delete a folder-entry rule.",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[
            p("id", Kind::Integer, true, "Rule ID"),
            p("revision", Kind::Integer, true, "Its current revision"),
        ],
    },
    Tool {
        name: "rule_apply",
        about: "Run a rule now on the messages already in its folder (at most 5000).",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[p("id", Kind::Integer, true, "Rule ID")],
    },
    Tool {
        name: "save_search",
        about: "Save a search by name; an existing name is replaced.",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[
            p("name", Kind::Text, true, "Name shown in the sidebar"),
            p("query", Kind::Text, true, QUERY),
        ],
    },
    Tool {
        name: "delete_search",
        about: "Delete a saved search.",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[p("id", Kind::Integer, true, "Saved search ID")],
    },
    Tool {
        name: "create_draft",
        about: "Save a draft for the user to review and send. Never sends.",
        effect: Effect::Write,
        capability: Some(Capability::Draft),
        params: &[
            p(
                "to",
                Kind::Text,
                false,
                "Recipients, comma-separated; a reply fills them",
            ),
            p("cc", Kind::Text, false, "Cc recipients"),
            p("subject", Kind::Text, false, "Subject; a reply fills it"),
            p(
                "body",
                Kind::Text,
                true,
                "Plain-text body, above any quote and signature",
            ),
            p("reply_to", Kind::Integer, false, "Message ID to reply to"),
            p("reply_all", Kind::Boolean, false, "Reply to everyone"),
            p(
                "account",
                Kind::Text,
                false,
                "Sending account; default the first",
            ),
            p("bcc", Kind::Text, false, "Bcc recipients"),
            p(
                "forward_of",
                Kind::Integer,
                false,
                "Message ID to forward, with its attachments",
            ),
            p(
                "open",
                Kind::Boolean,
                false,
                "Open it in the composer window (default true)",
            ),
        ],
    },
    Tool {
        name: "update_draft",
        about: "Change a draft's fields; the open composer follows.",
        effect: Effect::Write,
        capability: Some(Capability::Draft),
        params: &[
            p("id", Kind::Text, true, "Draft ID"),
            p("to", Kind::Text, false, "Recipients"),
            p("cc", Kind::Text, false, "Cc recipients"),
            p("bcc", Kind::Text, false, "Bcc recipients"),
            p("subject", Kind::Text, false, "Subject"),
            p(
                "body",
                Kind::Text,
                false,
                "Whole new body, replacing the old one",
            ),
            p(
                "append",
                Kind::Text,
                false,
                "Text added at the end of the body",
            ),
        ],
    },
    Tool {
        name: "delete_draft",
        about: "Discard a draft.",
        effect: Effect::Write,
        capability: Some(Capability::Draft),
        params: &[p("id", Kind::Text, true, "Draft ID")],
    },
    Tool {
        name: "copy",
        about: "Copy messages to a folder; the originals stay.",
        effect: Effect::Write,
        capability: Some(Capability::Move),
        params: &[
            IDS,
            p(
                "to",
                Kind::Folder,
                true,
                "Folder ID, or a role: archive, inbox",
            ),
            p("from", Kind::Integer, false, "Source folder ID"),
        ],
    },
    Tool {
        name: "mark_thread",
        about: "Mark a message's whole thread read or unread, across folders.",
        effect: Effect::Write,
        capability: Some(Capability::Flags),
        params: &[ID, p("read", Kind::Boolean, true, "true marks read")],
    },
    Tool {
        name: "create_folder",
        about: "Create a folder in an account.",
        effect: Effect::Write,
        capability: Some(Capability::Folders),
        params: &[
            p("account", Kind::Text, true, "Account email, or `local`"),
            p(
                "name",
                Kind::Text,
                true,
                "Full folder name, using the server's separator for nesting",
            ),
        ],
    },
    Tool {
        name: "rename_folder",
        about: "Rename a folder.",
        effect: Effect::Write,
        capability: Some(Capability::Folders),
        params: &[
            p("id", Kind::Integer, true, "Folder ID"),
            p("name", Kind::Text, true, "New full name"),
        ],
    },
    Tool {
        name: "open_draft",
        about: "Show a draft in Moonmail's composer window.",
        effect: Effect::Show,
        capability: Some(Capability::Read),
        params: &[p("id", Kind::Text, true, "Draft ID")],
    },
    Tool {
        name: "show_message",
        about: "Select a message in the Moonmail window so the user sees it.",
        effect: Effect::Show,
        capability: Some(Capability::Read),
        params: &[ID],
    },
    Tool {
        name: "show_search",
        about: "Run a search in the Moonmail window so the user sees the results.",
        effect: Effect::Show,
        capability: Some(Capability::Read),
        params: &[p("query", Kind::Text, true, QUERY)],
    },
    Tool {
        name: "sync",
        about: "Ask Moonmail to sync every account now.",
        effect: Effect::Act,
        capability: Some(Capability::Folders),
        params: &[],
    },
    Tool {
        name: "send_draft",
        about: "Send a draft. Moonmail shows it to the user in the assistant panel with Send and Deny, and sends only when they press Send; this waits for their answer. If it is still pending, tell the user and check later with request_status.",
        effect: Effect::Act,
        capability: Some(Capability::Send),
        params: &[
            p("id", Kind::Text, true, "Draft ID"),
            p(
                "wait",
                Kind::Integer,
                false,
                "Seconds to wait for the user's answer (default 300)",
            ),
        ],
    },
    Tool {
        name: "delete_folder",
        about: "Delete a folder and the messages in it.",
        effect: Effect::Write,
        capability: Some(Capability::Folders),
        params: &[p("id", Kind::Integer, true, "Folder ID")],
    },
    Tool {
        name: "app_state",
        about: "What the open Moonmail window shows: the view, folder, search, listed rows, selected and checked messages, the pinned Correspondence or Reply Thread anchor and current page of related messages, the open draft, status and errors. Use it to see the effect of app_action.",
        effect: Effect::Show,
        capability: Some(Capability::Read),
        params: &[],
    },
    Tool {
        name: "app_action",
        about: APP_ACTION,
        effect: Effect::Act,
        capability: None,
        params: &[
            p("action", Kind::Text, true, "The action's name"),
            p(
                "args",
                Kind::Object,
                false,
                "Its other fields, as the UI sends them",
            ),
            p(
                "wait",
                Kind::Integer,
                false,
                "For queue: seconds to wait for the user's answer (default 300)",
            ),
        ],
    },
    Tool {
        name: "request_status",
        about: "The state of an earlier request such as send_draft: pending (waiting for the user), done, denied, failed or expired.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[
            p("id", Kind::Integer, true, "Request ID"),
            p(
                "wait",
                Kind::Integer,
                false,
                "Seconds to wait while it is pending (default 0)",
            ),
        ],
    },
    Tool {
        name: "draft",
        about: "Read one draft in full.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[p("id", Kind::Text, true, "Draft ID")],
    },
    Tool {
        name: "outbox",
        about: "Messages queued or sent from Moonmail, newest first, with their delivery state.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[LIMIT],
    },
    Tool {
        name: "add_account",
        about: "Connect an account with browser sign-in (OAuth). The user finishes it in their browser; passwords never pass through here.",
        effect: Effect::Write,
        capability: None,
        params: &[
            p("email", Kind::Text, true, "Address to connect"),
            p(
                "provider",
                Kind::Text,
                false,
                "fastmail, google, microsoft; default from the domain",
            ),
        ],
    },
    Tool {
        name: "events",
        about: "List durable mail arrival events after a cursor ID, oldest first.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[
            p("after", Kind::Integer, false, "Only events after this ID"),
            p("mailbox", Kind::Integer, false, "Only this folder ID"),
            p("account", Kind::Text, false, "Only this account"),
            p(
                "include_initial",
                Kind::Boolean,
                false,
                "Include older messages ingested during initial sync (default false)",
            ),
            LIMIT,
        ],
    },
    Tool {
        name: "hooks",
        about: "List event-triggered AI hooks and available runners.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[],
    },
    Tool {
        name: "hook_runs",
        about: "List recent AI hook runs, newest first.",
        effect: Effect::Read,
        capability: Some(Capability::Read),
        params: &[
            p("hook", Kind::Integer, false, "Only runs for this hook ID"),
            p(
                "message",
                Kind::Integer,
                false,
                "Only runs for this message ID",
            ),
            LIMIT,
        ],
    },
    Tool {
        name: "hook_save",
        about: "Create or update an event-triggered AI hook. New hooks apply only to future arrivals; use hook_test for an existing message.",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[
            p("name", Kind::Text, true, "Unique hook name"),
            p("prompt", Kind::Text, true, "Instructions for the AI agent"),
            p(
                "mailbox",
                Kind::Integer,
                false,
                "Folder ID to watch; omit for all Inboxes",
            ),
            p(
                "smart_mailbox",
                Kind::Integer,
                false,
                "Saved search ID to scope this hook",
            ),
            p(
                "query",
                Kind::Text,
                false,
                "Metadata/subject condition; empty matches all",
            ),
            p(
                "runner",
                Kind::Text,
                false,
                "auto, opencode, claude, codex, herdr, tmux, or command (default auto)",
            ),
            p(
                "model",
                Kind::Text,
                false,
                "Optional model override for the runner",
            ),
            p(
                "command",
                Kind::Text,
                false,
                "Executable command when runner is `command`",
            ),
            p(
                "profile",
                Kind::Text,
                false,
                "Capability ceiling: read_only (default), triage, or draft",
            ),
            p(
                "mail_scope",
                Kind::Text,
                false,
                "Readable scope: message (default), thread, correspondence, or archive",
            ),
            p(
                "unread_only",
                Kind::Boolean,
                false,
                "Only trigger on unread arrivals (default true)",
            ),
            p(
                "timeout_secs",
                Kind::Integer,
                false,
                "Per-run timeout in seconds (5–600, default 90)",
            ),
            p(
                "max_per_hour",
                Kind::Integer,
                false,
                "Maximum automatic runs per hour (1–500, default 30)",
            ),
            p(
                "enabled",
                Kind::Boolean,
                false,
                "Whether automatic runs are enabled (default false)",
            ),
            p("id", Kind::Integer, false, "Hook ID to update"),
            p(
                "revision",
                Kind::Integer,
                false,
                "Current revision when updating",
            ),
        ],
    },
    Tool {
        name: "hook_delete",
        about: "Delete an event-triggered AI hook.",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[
            p("id", Kind::Integer, true, "Hook ID"),
            p("revision", Kind::Integer, true, "Current revision"),
        ],
    },
    Tool {
        name: "hook_test",
        about: "Queue a manual run of an AI hook on a specific message (works even if the hook is disabled).",
        effect: Effect::Write,
        capability: Some(Capability::Rules),
        params: &[
            p("hook", Kind::Integer, true, "Hook ID"),
            p("message", Kind::Integer, true, "Local message ID"),
        ],
    },
    Tool {
        name: "hook_summary",
        about: "Record a concise summary for the currently executing AI hook run (shown on the message in Moonmail).",
        effect: Effect::Write,
        capability: None,
        params: &[p(
            "summary",
            Kind::Text,
            true,
            "Concise 1–2 sentence summary",
        )],
    },
];

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

/// Tools visible to `access`, filtered dynamically to its granted capabilities.
pub fn visible_tools(access: &AccessContext) -> Vec<&'static Tool> {
    TOOLS
        .iter()
        .filter(|tool| access.tool_visible(tool))
        .collect()
}

impl Tool {
    /// The parameters as a JSON Schema object.
    pub fn schema(&self) -> Value {
        let mut properties = Map::new();
        for param in self.params {
            let kind = match param.kind {
                Kind::Text => json!({ "type": "string" }),
                Kind::Integer => json!({ "type": "integer" }),
                Kind::Boolean => json!({ "type": "boolean" }),
                Kind::Ids => {
                    json!({ "type": "array", "items": { "type": "integer" }, "maxItems": 100 })
                },
                Kind::Folder => json!({ "type": ["integer", "string"] }),
                Kind::Object => json!({ "type": "object" }),
            };
            let mut kind = kind;
            kind["description"] = json!(param.about);
            properties.insert(param.name.into(), kind);
        }
        let required: Vec<_> = self
            .params
            .iter()
            .filter(|param| param.required)
            .map(|param| param.name)
            .collect();
        json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
    }
}

/// Internal trusted tool runner (used by in-process tests).
#[cfg(test)]
pub fn call(root: &Path, source: &str, name: &str, args: &Map<String, Value>) -> Result<Value> {
    call_with_auth(root, source, &AgentAuth::TrustedLocal, name, args)
}

/// Authenticate, enforce per-account permissions, run a tool, log the call,
/// and record a typed `act_*` action ID (with undo payload if reversible).
pub fn call_with_auth(
    root: &Path,
    source: &str,
    auth: &AgentAuth,
    name: &str,
    args: &Map<String, Value>,
) -> Result<Value> {
    let Some(tool) = find(name) else {
        bail!("Unknown tool `{name}`; run `moonmail agent tools`");
    };
    let access = AccessContext::resolve(root, auth)?;
    let source_label = access.source_label(source);
    let result = if !access.tool_visible(tool) {
        Err(anyhow::anyhow!(
            "Permission denied: tool `{name}` is not granted to this agent key. Update permissions in Settings → Agents & MCP."
        ))
    } else {
        run(root, &source_label, &access, tool, args)
    };
    let summary = match &result {
        Ok(outcome) => outcome.summary.clone(),
        Err(error) => format!("{error:#}"),
    };
    let mut archive = moonmail_store::Archive::open(root)?;
    let call = moonmail_store::Call {
        source: &source_label,
        tool: name,
        writes: tool.writes(),
        ok: result.is_ok(),
        summary: &summary,
    };
    match result {
        Ok(mut outcome) => {
            if tool.writes() && name != "undo" {
                let undo_json = outcome
                    .undo
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;
                let reversible = undo_json.is_some();
                let (_, action_id) = archive.record_activity_and_action(
                    &call,
                    access.agent_id(),
                    &outcome.account,
                    undo_json.as_deref(),
                )?;
                if let Some(obj) = outcome.value.as_object_mut() {
                    obj.insert("action_id".into(), json!(action_id));
                    obj.insert("reversible".into(), json!(reversible));
                }
            } else {
                archive.record_activity_for(&call, access.agent_id())?;
            }
            Ok(outcome.value)
        },
        Err(error) => {
            archive.record_activity_for(&call, access.agent_id())?;
            Err(error)
        },
    }
}

struct RunOutcome {
    value: Value,
    summary: String,
    account: String,
    undo: Option<UndoPayload>,
}

/// Run a tool under a verified autonomous hook grant, enforcing profile/scope
/// limits server-side and recording actions on the active hook run.
pub fn call_scoped(
    root: &Path,
    grant: &moonmail_store::HookTokenGrant,
    name: &str,
    args: &Map<String, Value>,
) -> Result<Value> {
    let prepared = super::scope::authorize_and_prepare(root, grant, name, args)?;
    let source = format!("hook:{}", grant.hook_id);
    if name == "hook_summary" {
        let summary = prepared
            .get("summary")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("`hook_summary` needs `--summary`"))?;
        let mut archive = moonmail_store::Archive::open(root)?;
        archive.record_hook_summary(grant.run_id, summary)?;
        archive.record_activity(&moonmail_store::Call {
            source: &source,
            tool: name,
            writes: true,
            ok: true,
            summary: &format!("Hook summary: {summary}"),
        })?;
        return Ok(json!({ "recorded": true }));
    }
    // Under non-archive mail scopes, apply `mark_thread` strictly to the
    // verified member IDs in one atomic transaction (never uncapped `set_thread_seen`).
    if name == "mark_thread" && grant.mail_scope != moonmail_store::HookMailScope::Archive {
        let read = prepared
            .get("read")
            .and_then(Value::as_bool)
            .ok_or_else(|| anyhow::anyhow!("`mark_thread` needs `--read`"))?;
        let ids = super::scope::verified_thread_ids(root, grant)?;
        let mut archive = moonmail_store::Archive::open(root)?;
        let updated = archive.set_seen_for_ids(&ids, read)?;
        let what = if read { "read" } else { "unread" };
        let summary = format!("Marked {updated} verified thread message(s) {what}");
        archive.record_activity(&moonmail_store::Call {
            source: &source,
            tool: name,
            writes: true,
            ok: true,
            summary: &summary,
        })?;
        archive.append_hook_action(grant.run_id, &summary)?;
        return Ok(json!({ "updated": updated }));
    }
    let value = call_with_auth(root, &source, &AgentAuth::TrustedLocal, name, &prepared)?;
    let value = super::scope::filter_scoped_result(root, grant, name, value)?;
    let mut archive = moonmail_store::Archive::open(root)?;
    if name == "create_draft"
        && let Some(draft_id) = value.get("id").and_then(Value::as_str)
    {
        archive.record_hook_draft(grant.run_id, draft_id)?;
    }
    let detail: String = format!("{name} {}", Value::Object(prepared))
        .chars()
        .take(200)
        .collect();
    archive.append_hook_action(grant.run_id, &detail)?;
    Ok(value)
}

fn run(
    root: &Path,
    source: &str,
    access: &AccessContext,
    tool: &Tool,
    args: &Map<String, Value>,
) -> Result<RunOutcome> {
    if let Some(key) = args
        .keys()
        .find(|key| !tool.params.iter().any(|param| param.name == key.as_str()))
    {
        bail!("`{}` takes no `{key}`", tool.name);
    }
    let summary = || {
        let shown = Value::Object(args.clone()).to_string();
        let shown: String = shown.chars().take(200).collect();
        format!("{} {shown}", tool.name)
    };
    let args = Args(args);
    match tool.effect {
        Effect::Read => read::call(root, access, tool.name, &args).map(|value| RunOutcome {
            value,
            summary: summary(),
            account: String::new(),
            undo: None,
        }),
        Effect::Show | Effect::Act => requests::call(root, source, access, tool.name, &args).map(
            |(value, summary, account)| RunOutcome {
                value,
                summary,
                account,
                undo: None,
            },
        ),
        Effect::Write => {
            write::call(root, source, access, tool.name, &args).map(|outcome| RunOutcome {
                value: outcome.value,
                summary: outcome.summary,
                account: outcome.account,
                undo: outcome.undo,
            })
        },
    }
}
