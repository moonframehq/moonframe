local layout_button = use "layout-button"

local PROFILES = {
	{ id = "read_only", label = "Read & Note" },
	{ id = "triage", label = "Triage (tags/flags/move)" },
	{ id = "draft", label = "Draft Reply (never sends)" },
}

local SCOPES = {
	{ id = "message", label = "This email only" },
	{ id = "thread", label = "Reply thread" },
	{ id = "correspondence", label = "Correspondence" },
	{ id = "archive", label = "Whole archive" },
}

local function build(props)
	local state, mail = props.state, props.mail
	local layout = props.layout or (mail.preferences or {}).layout or "mail"
	local function btn(opts)
		local p = table.clone(opts)
		p.layout = layout
		if p.compact == nil then p.compact = true end
		return layout_button(p)
	end
	local folders = {}
	for _, folder in mail.mailboxes or {} do folders[folder.id] = folder end
	local paused = mail.ai_hooks_paused == true
	local selected_id = mail.selected and mail.selected.summary and mail.selected.summary.id

	local items = {
		ui.text { "AI Hooks", class = "title" },
		ui.text { "Trigger an AI agent automatically when new mail arrives. Runs in the background under a server-enforced capability ceiling (never auto-sends; never replays historical mail).", tone = "muted" },
		ui.row {
			btn { label = "Back to mail", msg = "mail" },
			btn { label = "Folder-entry rules", msg = "rules" },
			btn {
				label = if paused then "Resume all hooks" else "Pause all hooks",
				variant = if paused then "accent" else "default",
				msg = { action = "hook_pause", paused = not paused },
				to = "provider:mail",
			},
			btn {
				label = "New AI hook",
				variant = "primary",
				msg = {
					hook_edit = {
						id = 0, revision = 0, name = "", source = "", prompt = "",
						runner = "auto", model = "", command = "",
						profile = "read_only", mail_scope = "message",
						unread_only = true, enabled = false,
						mailbox = nil, smart_mailbox = nil,
						timeout_secs = 90, max_per_hour = 30,
					},
				},
			},
		},
	}

	if mail.ai_hooks_error and mail.ai_hooks_error ~= "" then
		table.insert(items, ui.row { gap = "small", align = "center",
			ui.text { "Hooks paused: " .. mail.ai_hooks_error, tone = "danger", wrap = true },
			btn { label = "Retry", variant = "primary", msg = { action = "hook_retry" }, to = "provider:mail" },
		})
	end

	local edit = state.hook_edit
	if edit then
		table.insert(items, ui.text { if edit.id == 0 then "New AI hook" else "Edit " .. (edit.name or ""), weight = "semibold" })
		for _, field in {
			{ "name", "Hook name (e.g. Invoice triage)" },
			{ "source", "Condition (empty matches every arrival; e.g. subject:invoice from:billing)" },
			{ "prompt", "Instructions for the AI agent (e.g. Summarize and tag followup)" },
			{ "model", "Optional model override (blank uses runner default)" },
		} do
			table.insert(items, ui.input {
				id = "hook-" .. tostring(edit.id) .. "-" .. field[1],
				value = edit[field[1]] or "",
				placeholder = field[2],
				change = { hook_field = field[1] },
			})
		end
		if edit.runner == "command" or edit.runner == "tmux" then
			table.insert(items, ui.input {
				id = "hook-" .. tostring(edit.id) .. "-command",
				value = edit.command or "",
				placeholder = "Executable or shell command (receives event JSON on stdin)",
				change = { hook_field = "command" },
			})
		end

		-- Scope folder picker
		local folder_choices = {
			btn {
				label = "All Inboxes",
				variant = if not edit.mailbox and not edit.smart_mailbox then "primary" else "ghost",
				msg = { hook_scope_folder = 0 },
			},
		}
		for _, folder in mail.mailboxes or {} do
			if folder.selectable then
				table.insert(folder_choices, btn {
					label = folder.account .. " · " .. folder.name,
					variant = if edit.mailbox == folder.id then "primary" else "ghost",
					msg = { hook_scope_folder = folder.id },
				})
			end
		end
		for _, saved in mail.saved_searches or {} do
			table.insert(folder_choices, btn {
				label = "Smart: " .. saved.name,
				variant = if edit.smart_mailbox == saved.id then "primary" else "ghost",
				msg = { hook_scope_smart = saved.id },
			})
		end
		table.insert(items, ui.text { "Watch folder or smart mailbox", size = "small", tone = "muted" })
		table.insert(items, ui.column { height = 84, scroll = true, gap = "small", table.unpack(folder_choices) })

		-- Runner picker
		local runner_btns = {}
		for _, r in mail.ai_hook_runners or {} do
			local suffix = if r.available then "" else " (unavailable)"
			table.insert(runner_btns, btn {
				label = r.label .. suffix,
				variant = if (edit.runner or "auto") == r.id then "primary" else "ghost",
				msg = { hook_choice = "runner", value = r.id },
			})
		end
		table.insert(items, ui.text { "Runner", size = "small", tone = "muted" })
		table.insert(items, ui.row { gap = "small", table.unpack(runner_btns) })

		-- Capability profile picker
		local profile_btns = {}
		for _, p in PROFILES do
			table.insert(profile_btns, btn {
				label = p.label,
				variant = if (edit.profile or "read_only") == p.id then "primary" else "ghost",
				msg = { hook_choice = "profile", value = p.id },
			})
		end
		table.insert(items, ui.text { "Capability ceiling (enforced by Moonmail MCP)", size = "small", tone = "muted" })
		table.insert(items, ui.row { gap = "small", table.unpack(profile_btns) })

		-- Mail scope picker
		local scope_btns = {}
		for _, s in SCOPES do
			table.insert(scope_btns, btn {
				label = s.label,
				variant = if (edit.mail_scope or "message") == s.id then "primary" else "ghost",
				msg = { hook_choice = "mail_scope", value = s.id },
			})
		end
		table.insert(items, ui.text { "Readable mail context", size = "small", tone = "muted" })
		table.insert(items, ui.row { gap = "small", table.unpack(scope_btns) })

		table.insert(items, ui.row {
			btn {
				label = if edit.enabled then "Automatic: Enabled" else "Automatic: Disabled",
				variant = if edit.enabled then "accent" else "default",
				msg = { hook_toggle = "enabled" },
			},
			btn {
				label = if edit.unread_only ~= false then "Unread arrivals only" else "Read and unread",
				msg = { hook_toggle = "unread_only" },
			},
			btn {
				label = "Preview matches",
				msg = {
					action = "hook_preview",
					mailbox = edit.mailbox or 0,
					smart_mailbox = edit.smart_mailbox or 0,
					source = edit.source or "",
					unread_only = edit.unread_only ~= false,
				},
				to = "provider:mail",
			},
			btn {
				label = "Save hook",
				variant = "primary",
				msg = {
					action = "hook_save",
					id = edit.id or 0, revision = edit.revision or 0,
					name = edit.name or "", source = edit.source or "",
					prompt = edit.prompt or "", runner = edit.runner or "auto",
					model = edit.model or "", command = edit.command or "",
					profile = edit.profile or "read_only", mail_scope = edit.mail_scope or "message",
					mailbox = edit.mailbox or 0, smart_mailbox = edit.smart_mailbox or 0,
					unread_only = edit.unread_only ~= false, enabled = edit.enabled == true,
					timeout_secs = edit.timeout_secs or 90, max_per_hour = edit.max_per_hour or 30,
				},
				to = "provider:mail",
			},
		})
		local preview = mail.ai_hook_preview
		if preview
			and preview.mailbox == (edit.mailbox or 0)
			and preview.smart_mailbox == (edit.smart_mailbox or 0)
			and preview.source == (edit.source or "")
			and preview.unread_only == (edit.unread_only ~= false)
		then
			table.insert(items, ui.text { tostring(#preview.subjects) .. (if preview.more then "+ matches" else " matches"), weight = "semibold" })
			for _, subject in preview.subjects do table.insert(items, ui.text { subject, truncate = true }) end
		end
	end

	for _, hook in mail.ai_hooks or {} do
		local where = if hook.smart_mailbox then "Smart mailbox #" .. tostring(hook.smart_mailbox)
			elseif hook.mailbox and folders[hook.mailbox] then folders[hook.mailbox].account .. " · " .. folders[hook.mailbox].name
			else "All Inboxes"
		table.insert(items, ui.column { gap = "small", padding = "small", shrink = false,
			ui.text { hook.name .. " · " .. (if hook.enabled then "enabled" else "disabled") .. " · " .. hook.runner .. " · " .. hook.profile, weight = "semibold" },
			ui.text { where .. " · scope: " .. hook.mail_scope .. (if hook.source ~= "" then " · " .. hook.source else " · all arrivals"), tone = "muted" },
			ui.text { hook.prompt, tone = "muted", wrap = true },
			ui.row {
				btn { label = "Edit", msg = { hook_edit = hook } },
				btn { label = "Test on selected", disabled = not selected_id, msg = { action = "hook_test", id = hook.id, message = selected_id or 0 }, to = "provider:mail" },
				btn { label = "Delete", variant = "danger", msg = { action = "hook_delete", id = hook.id, revision = hook.revision }, to = "provider:mail" },
			},
		})
	end

	table.insert(items, ui.text { "Recent AI hook runs · newest first", weight = "semibold" })
	for _, run in mail.ai_hook_runs or {} do
		local detail = if run.summary ~= "" then run.summary elseif run.error ~= "" then run.error else run.state
		table.insert(items, ui.column { gap = "none", shrink = false,
			ui.row { gap = "small", align = "center",
				ui.text { run.hook_name .. " · msg " .. tostring(run.message_id) .. " · " .. run.runner .. " · " .. run.state, weight = "medium" },
				if run.draft_id then btn { label = "Open Draft", variant = "ghost", msg = { action = "draft_open", id = run.draft_id }, to = "provider:mail" } else nil,
			},
			ui.text { detail, size = "small", tone = if run.state == "failed" or run.state == "timed_out" then "danger" else "muted", wrap = true },
		})
	end
	return ui.column { class = "form", grow = true, scroll = true, table.unpack(items) }
end

return component { title = "AI Hooks", example = { state = {}, mail = {} }, build = build }
