-- Settings → Agents & MCP: per-agent API keys (mmk_*), per-account x
-- per-action capability matrix, and recent reversible agent activity with Undo.

local layout_button = use "layout-button"
local layout_segmented = use "layout-segmented"

local function hairline()
	return ui.row { class = "mm-hairline", height = 1, shrink = false }
end

local function group(...)
	return ui.column { class = "mm-group", shrink = false, ... }
end

local function switch(on, msg, to)
	return ui.row {
		class = "mm-switch",
		selected = on,
		width = 38,
		height = 22,
		shrink = false,
		align = "center",
		justify = if on then "end" else "start",
		msg = msg,
		to = to,
		ui.row { class = "mm-switch-knob", width = 18, height = 18, shrink = false },
	}
end

local function perm_matrix(agent, accounts, capabilities, layout)
	local columns = {}
	for _, account in accounts do
		table.insert(columns, { key = account, label = account })
	end
	if agent.has_wildcard == true then
		table.insert(columns, { key = "*", label = "All accounts (*)" })
	end
	if #columns == 0 then
		return ui.text { "Connect an account (or open demo mail) to configure per-account agent permissions.", size = "small", tone = "muted", style = { padding = { 8, 14 } } }
	end
	local header_cells = {
		ui.column { width = 160, shrink = false, ui.text { "Capability", size = "small", weight = "semibold", tone = "muted" } },
	}
	for _, col in columns do
		table.insert(header_cells, ui.column {
			grow = true,
			align = "center",
			ui.text { col.label, size = "small", weight = "semibold", truncate = true },
		})
	end
	local rows = {
		ui.row {
			shrink = false,
			align = "center",
			style = { padding = { 6, 14 }, background = "foreground/4", border = "bottom", border_color = "foreground/8" },
			table.unpack(header_cells),
		},
	}
	for _, cap in capabilities do
		local cells = {
			ui.column {
				width = 160,
				shrink = false,
				gap = "none",
				ui.text { cap.label or cap.id, size = "small", weight = if cap.base == nil then "semibold" else "normal" },
				if cap.base then ui.text { "requires " .. cap.base, size = "small", tone = "muted" } else nil,
			},
		}
		for _, col in columns do
			local account = col.key
			local acct_perms = (agent.permissions and agent.permissions[account]) or {}
			local entry = acct_perms[cap.id] or {}
			local stored = entry.stored == true
			local effective = entry.effective == true
			local inherited = entry.inherited == true
			local base_off = cap.base ~= nil and not ((acct_perms[cap.base] or {}).effective == true)
			table.insert(cells, ui.row {
				grow = true,
				justify = "center",
				align = "center",
				layout_button {
					layout = layout,
					compact = true,
					label = if effective then (if inherited then "Allow (*)" else "Allow") elseif stored and base_off then "Off (base)" else "Deny",
					variant = if effective then "accent" else "ghost",
					disabled = not agent.active,
					msg = {
						action = "agent_perm_toggle",
						id = agent.id,
						account = account,
						capability = cap.id,
						enabled = not stored,
					},
					to = "provider:mail",
				},
			})
		end
		table.insert(rows, ui.row {
			shrink = false,
			align = "center",
			style = { padding = { 5, 14 }, border = "bottom", border_color = "foreground/6" },
			table.unpack(cells),
		})
	end
	return ui.column { shrink = false, gap = "none", table.unpack(rows) }
end

local function agent_card(agent, accounts, capabilities, layout)
	local status_text = if agent.active then "Active" else "Revoked"
	local preset_options = {
		{ id = "read_only", label = "Read only", msg = { action = "agent_preset_apply", id = agent.id, preset = "read_only" } },
		{ id = "read_and_organize", label = "Organize", msg = { action = "agent_preset_apply", id = agent.id, preset = "read_and_organize" } },
		{ id = "full", label = "Everything", msg = { action = "agent_preset_apply", id = agent.id, preset = "full" } },
	}
	return group(
		ui.row {
			class = "mm-setting-row",
			align = "center",
			shrink = false,
			ui.column {
				grow = true,
				gap = "none",
				ui.row {
					align = "center",
					gap = "small",
					ui.text { agent.name, weight = "semibold" },
					ui.text { status_text, size = "small", tone = if agent.active then "accent" else "danger" },
				},
				ui.text { "ID: " .. (agent.id or "") .. " · Key fp: " .. (agent.fingerprint or ""), size = "small", tone = "muted" },
			},
			if agent.active then
				layout_segmented {
					layout = layout,
					compact = true,
					selected = agent.preset or "custom",
					item_width = 76,
					to = "provider:mail",
					options = preset_options,
				}
			else nil,
			if agent.active then
				layout_button { layout = layout, compact = true, label = "Rotate key", msg = { action = "agent_key_rotate", id = agent.id }, to = "provider:mail" }
			else nil,
			if agent.active then
				layout_button { layout = layout, compact = true, label = "Revoke", variant = "danger", msg = { action = "agent_key_revoke", id = agent.id }, to = "provider:mail" }
			else nil,
			layout_button { layout = layout, compact = true, label = "Remove", variant = "ghost", msg = { action = "agent_key_delete", id = agent.id }, to = "provider:mail" },
		},
		hairline(),
		perm_matrix(agent, accounts, capabilities, layout)
	)
end

local function build(props)
	local state, mail = props.state or {}, props.mail or {}
	local layout = props.layout or (mail.preferences or {}).layout or "mail"
	local agent_data = mail.agent or {}
	local enabled = agent_data.access_enabled ~= false
	local accounts = agent_data.accounts or {}
	local capabilities = agent_data.capabilities or {}
	local keys = agent_data.keys or {}
	local revealed = agent_data.revealed
	local activity = agent_data.activity or {}

	local sections = {
		group(
			ui.row {
				class = "mm-setting-row",
				align = "center",
				shrink = false,
				ui.column {
					grow = true,
					gap = "none",
					ui.text { "Allow agents to connect via MCP & CLI" },
					ui.text { "Server-side enforcement: every agent needs its own mmk_* key (stored only as a SHA-256 hash). Sends always require your click on the Send approval card.", size = "small", tone = "muted" },
				},
				switch(enabled, { action = "agent_access_toggle", enabled = not enabled }, "provider:mail"),
			}
		),
	}

	if revealed then
		table.insert(sections, ui.column {
			shrink = false,
			gap = "small",
			style = {
				padding = 14,
				radius = 12,
				background = "warning/10",
				border = "all",
				border_color = "warning/60",
			},
			ui.row {
				align = "center",
				ui.icon { name = "key", size = "small", tone = "warning" },
				ui.text { "New API key for " .. (revealed.name or "agent") .. " (shown once)", weight = "semibold" },
				ui.spacer {},
				layout_button { layout = layout, compact = true, label = "Done", msg = { action = "agent_key_dismiss" }, to = "provider:mail" },
			},
			ui.text { "Copy this key now. Moonmail stores only its SHA-256 hash and will not show it again. Pass it via MOONMAIL_AGENT_KEY (not --key) so it stays out of process arguments.", size = "small", tone = "muted", wrap = true },
			ui.text { revealed.api_key or "", size = "small", weight = "semibold" },
			ui.text { "MCP env command: " .. (revealed.mcp_command or ""), size = "small", tone = "muted", wrap = true },
		})
	end

	local new_name = state.new_agent_name or ""
	local new_preset = state.new_agent_preset or "read_only"
	table.insert(sections, ui.text { "Create agent key", class = "mm-section-title" })
	table.insert(sections, group(
		ui.row {
			class = "mm-setting-row",
			align = "center",
			shrink = false,
			ui.input {
				id = "new-agent-name",
				value = new_name,
				grow = true,
				placeholder = "Agent name (e.g. Claude Code, Codex, Cursor)",
				change = "agent-name",
			},
			layout_segmented {
				layout = layout,
				compact = true,
				selected = new_preset,
				item_width = 76,
				options = {
					{ id = "read_only", label = "Read only", msg = { agent_preset = "read_only" } },
					{ id = "read_and_organize", label = "Organize", msg = { agent_preset = "read_and_organize" } },
					{ id = "full", label = "Everything", msg = { agent_preset = "full" } },
				},
			},
			layout_button {
				layout = layout,
				compact = true,
				label = "Create key",
				variant = "primary",
				disabled = string.match(new_name, "^%s*$") ~= nil,
				msg = { action = "agent_key_create", name = new_name, preset = new_preset },
				to = "provider:mail",
			},
		}
	))

	table.insert(sections, ui.text { "Registered agents", class = "mm-section-title" })
	if #keys == 0 then
		table.insert(sections, ui.text { "No agent keys yet. Create one above or run `moonmail agent keys create <name>`.", class = "mm-caption" })
	else
		for _, agent in keys do
			table.insert(sections, agent_card(agent, accounts, capabilities, layout))
		end
	end

	local undo_rows = {}
	for idx = #activity, 1, -1 do
		local entry = activity[idx]
		if entry.writes and entry.action_id then
			if #undo_rows > 0 then table.insert(undo_rows, hairline()) end
			table.insert(undo_rows, ui.row {
				class = "mm-setting-row",
				align = "center",
				shrink = false,
				ui.column {
					grow = true,
					gap = "none",
					ui.text { entry.summary or "", size = "small", truncate = true },
					ui.text { (entry.action_id or "") .. " · " .. (entry.tool or "") .. " · " .. (entry.source or ""), size = "small", tone = "muted" },
				},
				if entry.undone then
					ui.text { "Undone", size = "small", tone = "muted" }
				elseif entry.reversible then
					layout_button { layout = layout, compact = true, label = "Undo", msg = { action = "agent_undo", action_id = entry.action_id }, to = "provider:mail" }
				else
					ui.text { "Not reversible", size = "small", tone = "muted" },
			})
			if #undo_rows >= 20 then break end
		end
	end
	if #undo_rows > 0 then
		table.insert(sections, ui.text { "Recent agent mutations", class = "mm-section-title" })
		table.insert(sections, group(table.unpack(undo_rows)))
	end

	return ui.column { class = "mm-settings-content", grow = true, scroll = true, table.unpack(sections) }
end

return component {
	title = "Agents & MCP Settings",
	example = { state = {}, mail = { agent = { access_enabled = true, accounts = { "you@example.com" }, keys = {} } } },
	build = build,
}
