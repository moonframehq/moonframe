-- Developer tools Activity & Tailor tab: inspects the local interaction log
-- (with pause, forget today, forget all), distilled Tailor memories, explicit
-- agent-run consent (naming agent & model + exact input audit log), and
-- improvement suggestions (Keep / Undo / Never).
--
-- Privacy: communicates directly with the host via `app:devtools` (restricted
-- to trusted built-in devtools mods); never publishes raw activity on topics.
local tabs = use "tabs"
local empty_state = use "empty-state"

local APP = "app:devtools"

type State = {
	loaded: boolean,
	section: string,
	via_filter: string?,
	show_example: boolean,
	expanded_runs: { [string]: boolean },
	status: string?,
	error: string?,
	snapshot: any?,
}

-- The initial and loaded Log views offer the same read-only operation.
-- Keep consent, logging changes and other mutations on their own controls.
local refresh = ui.declare_action {
	action = "devtools_activity.refresh",
	id = "log",
	effects = { "send" },
	available = function(state: State): (boolean, "available" | "unavailable")
		if state.loaded and state.snapshot ~= nil and state.section ~= "log" then
			return false, "unavailable"
		end
		return true, "available"
	end,
}

local function ask(action: string, data: any?): Send
	return {
		to = APP,
		msg = {
			activity = action,
			data = data,
			reply = { activity_snapshot = true },
		},
	}
end

local function snapshot(state: State): Send
	return ask("snapshot", if state.via_filter then { via = state.via_filter } else nil)
end

local function fmt_time(ms: number?): string
	if ms == nil then
		return ""
	end
	local secs = math.floor(ms / 1000) % 86400
	local h = math.floor(secs / 3600)
	local m = math.floor((secs % 3600) / 60)
	local s = secs % 60
	return string.format("%02d:%02d:%02d", h, m, s)
end

local function cask_banner(settings: any): any
	if not (settings and settings.logging_needs_ask) then
		return nil
	end
	return ui.column {
		class = "ta-banner",
		gap = "small",
		ui.text { "Activity log is off for this installed app", weight = "semibold" },
		ui.text {
			"Turn it on to record action names locally (never typed text or values) for Tailor memories.",
			class = "ta-muted",
			wrap = true,
		},
		ui.row {
			gap = "small",
			ui.button { "Allow local log", icon = "check", small = true, variant = "primary", msg = { act = "enable" } },
			ui.button { "Keep off", small = true, variant = "ghost", msg = { act = "disable" } },
		},
	}
end

local function log_view(state: State, snap: any): any
	local settings = snap.settings or {}
	local paused = settings.logging_paused == true
	local enabled = settings.logging_enabled == true
	local events: { any } = snap.events or {}
	local filters = { "all", "click", "key", "menu", "drag", "type", "window", "system" }
	local chips: { any } = {}
	for _, via in filters do
		local active = (via == "all" and state.via_filter == nil) or state.via_filter == via
		table.insert(
			chips,
			ui.button {
				via,
				small = true,
				variant = if active then "primary" else "ghost",
				msg = { via = if via == "all" then "" else via },
			}
		)
	end

	local rows: { any } = {}
	for _, ev in events do
		local detail = ev.module .. " · " .. ev.msg
		if ev.instance then
			detail ..= " #" .. ev.instance
		end
		if ev.fields and ev.fields ~= "" then
			detail ..= " (" .. ev.fields .. ")"
		end
		local badges: { any } = {}
		if ev.shortcut then
			table.insert(badges, ui.badge { ev.shortcut })
		end
		if ev.count and ev.count > 1 then
			table.insert(badges, ui.badge { `×{ev.count}` })
		end
		if ev.frame_ms then
			table.insert(badges, ui.badge { string.format("%.1f ms", ev.frame_ms), tone = "danger" })
		end
		table.insert(
			rows,
			ui.row {
				class = "ta-row",
				align = "center",
				gap = "small",
				ui.row { width = 62, shrink = false, ui.text { fmt_time(ev.time_ms), class = "ta-mono ta-muted" } },
				ui.badge { ev.via },
				ui.row { grow = true, ui.text { detail, class = "ta-mono", truncate = true, tooltip = detail } },
				table.unpack(badges),
			}
		)
	end

	local status_label = if not enabled then "Off" elseif paused then "Paused" else "Recording"
	return ui.column {
		gap = "small",
		grow = true,
		cask_banner(settings),
		ui.row {
			align = "center",
			gap = "small",
			wrap = true,
			ui.badge { status_label },
			ui.text {
				`{snap.total_events or 0} events · {snap.slow_events or 0} slow`,
				class = "ta-muted",
			},
			ui.spacer(),
			ui.button {
				if paused then "Resume" else "Pause",
				icon = if paused then "play" else "pause",
				small = true,
				variant = "outline",
				msg = { act = if paused then "resume" else "pause" },
				disabled = not enabled,
			},
			ui.button { "Forget today", icon = "clock", small = true, variant = "ghost", msg = { act = "forget_today" } },
			ui.button { "Forget all", icon = "trash", small = true, variant = "ghost", msg = { act = "forget_all" } },
			refresh.button(state, ui.button {
				icon = "refresh-cw",
				small = true,
				variant = "ghost",
				tooltip = "Refresh",
			}),
		},
		ui.row { gap = "small", wrap = true, table.unpack(chips) },
		if #rows == 0
			then empty_state {
				icon = "activity",
				title = "No activity recorded yet",
				message = "Clicks, shortcuts, menus, and window events appear here locally (names only, never values).",
			}
			else ui.column { class = "ta-list", gap = "none", grow = true, scroll = true, table.unpack(rows) },
	}
end

local function memory_card(mem: any, allow_actions: boolean): any
	local pct = math.floor((mem.confidence or 0) * 100 + 0.5)
	return ui.column {
		class = "ta-card",
		gap = "small",
		ui.row {
			align = "center",
			gap = "small",
			ui.text { mem.name, weight = "semibold", class = "ta-mono", truncate = true },
			ui.badge { mem.type or "habit" },
			ui.badge { `{pct}%` },
			ui.spacer(),
			if allow_actions and mem.type ~= "rejected"
				then ui.button { "Never", small = true, variant = "ghost", msg = { reject_mem = mem.name } }
				else nil,
			if allow_actions
				then ui.button { icon = "trash", small = true, variant = "ghost", msg = { delete_mem = mem.name }, tooltip = "Delete memory" }
				else nil,
		},
		ui.text { mem.description or "", wrap = true },
		if mem.suggest
			then ui.text { "Suggest: " .. mem.suggest, class = "ta-muted", wrap = true }
			else nil,
		ui.text {
			`Seen {mem.seen or 0} of {mem.of or 0} · since {mem.since or ""}`,
			class = "ta-muted",
		},
	}
end

local function memories_view(snap: any): any
	local memories: { any } = snap.memories or {}
	local user_memories: { any } = snap.user_memories or {}
	local cards: { any } = {}
	for _, mem in memories do
		table.insert(cards, memory_card(mem, true))
	end
	if #user_memories > 0 then
		table.insert(cards, ui.text { "Shared across apps", weight = "semibold", class = "ta-section-head" })
		for _, mem in user_memories do
			table.insert(cards, memory_card(mem, false))
		end
	end
	return ui.column {
		gap = "small",
		grow = true,
		ui.row {
			align = "center",
			gap = "small",
			ui.text { `{#memories} app memories · {#user_memories} shared`, class = "ta-muted" },
			ui.spacer(),
			ui.button { "Mine now", icon = "brain", small = true, variant = "outline", msg = { act = "mine" } },
		},
		if #cards == 0
			then empty_state {
				icon = "brain",
				title = "No memories distilled yet",
				message = "Miners run automatically after 60 s idle, or click Mine now to scan local activity.",
			}
			else ui.column { gap = "small", grow = true, scroll = true, table.unpack(cards) },
	}
end

local function suggestion_card(sug: any, authorized: boolean): any
	local has_run = sug.acp_run_id ~= nil
	local is_pending = sug.status == "pending" and not has_run
	local is_applied = (sug.status == "applied" or sug.status == "offer_undo") and has_run
	local actions = if is_pending
		then ui.row {
			gap = "small",
			ui.button {
				"Apply",
				icon = "sparkles",
				small = true,
				variant = "primary",
				msg = { apply_sug = sug.id },
				disabled = not authorized,
			},
			ui.button { "Never", small = true, variant = "ghost", msg = { never_sug = sug.id } },
		}
		elseif is_applied then ui.row {
			gap = "small",
			ui.button { "Keep", icon = "check", small = true, variant = "primary", msg = { keep_sug = sug.id } },
			ui.button { "Undo", icon = "undo", small = true, variant = "outline", msg = { undo_sug = sug.id } },
			ui.button { "Never", small = true, variant = "ghost", msg = { never_sug = sug.id } },
		}
		else nil
	return ui.column {
		class = "ta-card",
		gap = "small",
		ui.row {
			align = "center",
			gap = "small",
			ui.row { grow = true, ui.text { sug.title or sug.memory, weight = "semibold", truncate = true } },
			ui.badge { sug.size or "small" },
			ui.badge { sug.status or "pending" },
		},
		ui.text { "Observed: " .. (sug.observed or ""), class = "ta-muted", wrap = true },
		ui.text { "Change: " .. (sug.change or ""), wrap = true },
		if sug.outcome then ui.text { "Outcome: " .. sug.outcome, class = "ta-muted", wrap = true } else nil,
		actions,
	}
end

local function run_audit_card(state: State, run: any): any
	local open = state.expanded_runs[run.id] == true
	return ui.column {
		class = "ta-card",
		gap = "small",
		ui.row {
			align = "center",
			gap = "small",
			ui.badge { run.kind or "writer" },
			ui.row { grow = true, ui.text { `{run.agent or ""} ({run.model or ""})`, class = "ta-mono", truncate = true } },
			ui.badge { run.status or "done" },
			ui.button {
				if open then "Hide input" else "Exact input",
				icon = "eye",
				small = true,
				variant = "ghost",
				msg = { toggle_run = run.id },
			},
		},
		if run.summary then ui.text { run.summary, class = "ta-muted", wrap = true } else nil,
		if open
			then ui.input {
				id = "ta-input-" .. run.id,
				value = run.exact_input or "",
				multiline = true,
				disabled = true,
				height = 120,
				class = "ta-code",
			}
			else nil,
	}
end

local function tailor_view(state: State, snap: any): any
	local settings = snap.settings or {}
	local authorized = settings.agent_authorized == true
	local stale = settings.consent_stale == true
	local agent = snap.active_agent or "claude"
	local model = snap.active_model or "default"
	local level = settings.level or "off"
	local suggestions: { any } = snap.suggestions or {}
	local runs: { any } = snap.agent_runs or {}

	local children: { any } = {}

	-- Section 1.5: explicit consent naming agent and model + example payload.
	table.insert(
		children,
		ui.column {
			class = "ta-card",
			gap = "small",
			ui.row {
				align = "center",
				gap = "small",
				ui.icon { name = "shield", size = "small" },
				ui.text { "Agent runs consent", weight = "semibold" },
				ui.spacer(),
				ui.badge { if authorized then "Allowed" elseif stale then "Re-confirm" else "Off" },
			},
			ui.text {
				`Writer runs send aggregated usage counts to {agent} ({model}) with zero file access. Suggester/proposer runs also include the app brief and file index and may read (or, when applying, edit) the app's own folder. Changing agent or model asks again.`,
				class = "ta-muted",
				wrap = true,
			},
			ui.row {
				gap = "small",
				wrap = true,
				if not authorized
					then ui.button {
						`Allow {agent} ({model})`,
						icon = "check",
						small = true,
						variant = "primary",
						msg = { grant = "suggest" },
					}
					else ui.button {
						"Turn off agent runs",
						small = true,
						variant = "outline",
						msg = { act = "revoke_consent" },
					},
				ui.button {
					if state.show_example then "Hide example" else "Example payload",
					icon = "eye",
					small = true,
					variant = "ghost",
					msg = "toggle_example",
				},
			},
			if state.show_example
				then ui.input {
					id = "ta-example",
					value = snap.example_input or "",
					multiline = true,
					disabled = true,
					height = 110,
					class = "ta-code",
				}
				else nil,
		}
	)

	-- Section 3.1: per-app automation level.
	table.insert(
		children,
		ui.row {
			align = "center",
			gap = "small",
			wrap = true,
			ui.text { "Level:", class = "ta-muted" },
			ui.button { "Off", small = true, variant = if level == "off" then "primary" else "outline", msg = { level = "off" } },
			ui.button {
				"Suggest",
				small = true,
				variant = if level == "suggest" then "primary" else "outline",
				msg = { level = "suggest" },
				disabled = not authorized,
			},
			ui.button {
				"Apply small",
				small = true,
				variant = if level == "apply_small" then "primary" else "outline",
				msg = { level = "apply_small" },
				disabled = not authorized,
			},
			ui.spacer(),
			ui.button {
				"Write memories",
				icon = "brain",
				small = true,
				variant = "ghost",
				msg = { act = "run_writer" },
				disabled = not authorized,
			},
			ui.button {
				"Propose now",
				icon = "sparkles",
				small = true,
				variant = "ghost",
				msg = { act = "run_proposer" },
				disabled = not authorized,
			},
		}
	)

	table.insert(children, ui.text { `Suggestions ({#suggestions})`, weight = "semibold", class = "ta-section-head" })
	if #suggestions == 0 then
		table.insert(
			children,
			ui.text { "No suggestions yet. High-confidence memories surface here (at most one per day).", class = "ta-muted", wrap = true }
		)
	else
		for _, sug in suggestions do
			table.insert(children, suggestion_card(sug, authorized))
		end
	end

	table.insert(children, ui.text { `Agent run audit log ({#runs})`, weight = "semibold", class = "ta-section-head" })
	if #runs == 0 then
		table.insert(
			children,
			ui.text { "No Tailor agent runs have been sent for this app.", class = "ta-muted", wrap = true }
		)
	else
		for _, run in runs do
			table.insert(children, run_audit_card(state, run))
		end
	end

	return ui.column { gap = "small", grow = true, scroll = true, table.unpack(children) }
end

return mod {
	title = "Activity",

	init = function(previous: State?): State
		local state: State = previous or {
			loaded = false,
			section = "log",
			via_filter = nil,
			show_example = false,
			expanded_runs = {},
			status = nil,
			error = nil,
			snapshot = nil,
		} :: State
		state.expanded_runs = state.expanded_runs or {}
		return state
	end,

	update = function(state: State, msg)
		-- The parent is allowed to send exactly "refresh", including
		-- when reopening Activity on Memories or Tailor.
		if msg == "refresh" then
			return state, { snapshot(state) }
		elseif type(msg) == "table" and msg.action ~= nil then
			if refresh.matches(msg) and refresh.available(state) then
				return state, { snapshot(state) }
			end
			return nil
		elseif msg == "toggle_example" then
			state.show_example = not state.show_example
			return state
		elseif type(msg) ~= "table" then
			return nil
		end
		if msg.activity_snapshot then
			state.loaded = true
			state.snapshot = msg
			state.status = msg.status
			state.error = msg.error
			return state
		elseif msg.select_section then
			state.section = msg.select_section
			return state, { snapshot(state) }
		elseif msg.via ~= nil then
			state.via_filter = if msg.via == "" then nil else msg.via
			return state, { snapshot(state) }
		elseif msg.act then
			local payload = if state.via_filter then { via = state.via_filter } else nil
			return state, { ask(msg.act, payload) }
		elseif msg.grant then
			return state, { ask("grant_consent", { level = msg.grant }) }
		elseif msg.level then
			return state, { ask("set_level", { level = msg.level }) }
		elseif msg.apply_sug then
			return state, { ask("apply_suggestion", { id = msg.apply_sug }) }
		elseif msg.keep_sug then
			return state, { ask("keep_suggestion", { id = msg.keep_sug }) }
		elseif msg.undo_sug then
			return state, { ask("undo_suggestion", { id = msg.undo_sug }) }
		elseif msg.never_sug then
			return state, { ask("never_suggestion", { id = msg.never_sug }) }
		elseif msg.reject_mem then
			return state, { ask("reject_memory", { name = msg.reject_mem }) }
		elseif msg.delete_mem then
			return state, { ask("delete_memory", { name = msg.delete_mem }) }
		elseif msg.toggle_run then
			state.expanded_runs[msg.toggle_run] = not state.expanded_runs[msg.toggle_run]
			return state
		end
		return nil
	end,

	view = function(state: State)
		local snap = state.snapshot
		if not state.loaded or snap == nil then
			return ui.column {
				gap = "small",
				grow = true,
				ui.text { "Loading activity log…", class = "ta-muted" },
				refresh.button(state, ui.button {
					"Refresh",
					icon = "refresh-cw",
					small = true,
					variant = "ghost",
				}),
			}
		end
		local sug_count = if snap.suggestions then #snap.suggestions else 0
		local mem_count = if snap.memories then #snap.memories else 0
		local strip = tabs {
			variant = "segmented",
			selected = state.section,
			event = "select_section",
			tabs = {
				{ id = "log", label = "Log", icon = "activity", closable = false },
				{ id = "memories", label = `Memories ({mem_count})`, icon = "brain", closable = false },
				{ id = "tailor", label = `Tailor ({sug_count})`, icon = "sparkles", closable = false },
			},
		}
		local body = if state.section == "memories"
			then memories_view(snap)
			elseif state.section == "tailor" then tailor_view(state, snap)
			else log_view(state, snap)
		return ui.column {
			gap = "small",
			grow = true,
			strip,
			if state.error then ui.text { state.error, class = "ta-error", wrap = true } else nil,
			if state.status then ui.text { state.status, class = "ta-ok", wrap = true } else nil,
			body,
		}
	end,

	styles = {
		[".ta-mono"] = { size = "small", font = "mono" },
		[".ta-muted"] = { size = "small", color = "muted-foreground" },
		[".ta-ok"] = { size = "small", color = "success" },
		[".ta-error"] = { size = "small", color = "danger" },
		[".ta-section-head"] = { padding = { 6, 0, 2, 0 }, size = "small", color = "muted-foreground" },
		[".ta-row"] = { padding = { 4, 6 }, border = "bottom", border_color = "border" },
		[".ta-list"] = { border = true, border_color = "border", radius = 8 },
		[".ta-card"] = { padding = { 8, 10 }, border = true, border_color = "border", radius = 8 },
		[".ta-banner"] = { padding = { 8, 10 }, border = true, border_color = "accent/30", background = "accent/6", radius = 8 },
		[".ta-code"] = { padding = 0, radius = 6 },
	},
}
