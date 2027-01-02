-- The live meter belongs to the agent. The breakdown is a snapshot of
-- transcript lengths, requested directly from the provider only on open.
local meter = use "meter"

local function update(state: any, id: string?, msg: any, send: (any) -> ()): boolean
	if not id or type(msg) ~= "table" then
		return false
	end
	local panel = state.inspector
	if msg.inspect_context == id then
		state.open = "context"
		local request = (panel and panel.request or 0) + 1
		local expanded = if panel and panel.chat == id then panel.expanded else {}
		state.inspector = { chat = id, request = request, expanded = expanded }
		send({ inspect_context = true, id = { inspector = id, request = request } })
		return true
	end
	if msg.context_group and state.open == "context" and panel and panel.chat == id then
		local key = msg.context_group
		panel.expanded[key] = not panel.expanded[key]
		return true
	end
	if msg.compact_context == id and state.open == "context" and panel and panel.chat == id and panel.compact then
		state.open, state.inspector = "", nil
		send({ compact_context = true, id = { compacted_chat = id } })
		return true
	end
	local reply = msg.reply
	if type(reply) ~= "table" then
		return false
	end
	if reply.compacted_chat == id then
		state.error = if msg.ok then nil else msg.error or "Could not request compaction."
		return true
	end
	if reply.inspector ~= id or not panel or panel.chat ~= id or reply.request ~= panel.request or state.open ~= "context" then
		return false
	end
	if msg.ok and msg.chat == id and msg.estimates then
		panel.estimates, panel.partial, panel.compact = msg.estimates, msg.partial, msg.compact
	else
		panel.error = msg.error or "Could not load context. Try refreshing."
	end
	return true
end

local function note(text: string): any
	return ui.text { text, tone = "muted", size = "small", wrap = true }
end

local function capacity(usage: any): any
	if not usage or not usage.used then
		return note("The agent hasn’t reported context usage.")
	end
	if not usage.size or usage.size <= 0 then
		return note(`Agent reports {usage.used} tokens used. Limit unknown.`)
	end
	local free = math.max(0, usage.size - usage.used)
	return ui.column {
		gap = "small",
		ui.row {
			align = "center",
			ui.text { `{usage.used} / {usage.size} tokens`, weight = "medium" },
			ui.spacer(),
			note(`{usage.percent}%`),
		},
		meter { value = usage.used / usage.size, width = 284, percent = false },
		note(`Agent report · {free} remaining` .. (if usage.cost then ` · {usage.cost} this session` else "")),
	}
end

local function row(label: string, count: number, tip: string): any
	return ui.row {
		align = "center",
		tooltip = tip,
		ui.text { label, size = "small" },
		ui.spacer(),
		ui.text { if count > 0 then `≈ {count}` else "—", size = "small", weight = "medium" },
	}
end

local function group(panel: any, key: string, label: string, count: number, total: number, ...: any): any
	local expanded = panel.expanded[key] == true
	return ui.column {
		gap = "small",
		ui.row {
			class = "chat-context-inspector-group",
			align = "center",
			gap = "small",
			msg = { context_group = key },
			tooltip = "Show or hide details · bar shows share of estimated transcript text",
			ui.icon { name = if expanded then "chevron-down" else "chevron-right", size = "small" },
			ui.text { label, size = "small" },
			ui.spacer(),
			meter { value = count / math.max(1, total), width = 44, warn = 1, percent = false },
			ui.text { if count > 0 then `≈ {count}` else "—", size = "small", weight = "medium" },
		},
		expanded and ui.column { class = "chat-context-inspector-parts", ... },
	}
end

local function breakdown(panel: any): any
	local e = panel.estimates
	if not e then
		return note(panel.error or "Reading transcript…")
	end
	local instructions = e.instructions + e.notes
	local history = e.prompts + e.replies + e.reasoning
	local tools = e.titles + e.results + e.changes
	local total = instructions + history + tools
	return ui.column {
		gap = "small",
		ui.text { "Transcript snapshot · estimated tokens", size = "small", weight = "medium" },
		(panel.partial or e.limited) and note("Only part of the history is available here."),
		group(panel, "instructions", "Instructions", instructions, total,
			row("App instructions", e.instructions, "App context sent before prompts, including the opening brief"),
			row("Session notes", e.notes, "Notes and handoff context supplied by the chat program")),
		group(panel, "history", "History", history, total,
			row("Prompts", e.prompts, "Message text and attachment references"),
			row("Replies", e.replies, "Agent response text"),
			row("Reasoning", e.reasoning, "Only reasoning text present in the transcript")),
		group(panel, "tools", `Tool activity ({e.calls})`, tools, total,
			row("Call titles", e.titles, "Tool call titles in the transcript"),
			row("Text results", e.results, "Text returned by tools"),
			row("File changes", e.changes, "Before and after text reported by editing tools")),
		(e.images > 0 or e.files > 0) and note(`Excluded media and file contents · {e.images} images, {e.files} attachments`),
		note("Bars compare transcript text at about 4 bytes per token. Usage can differ after compaction or because hidden instructions and tool definitions are unavailable."),
	}
end

local function content(chat: any, panel: any): any
	local view = chat.view
	local ready = chat.status == "live" and view.status == "idle" and view.accepts and not view.read_only
		and #(view.queue or {}) == 0 and #(view.permissions or {}) == 0
	return ui.column {
		gap = "small",
		ui.row {
			align = "center",
			ui.text { "Context window", weight = "medium" },
			ui.spacer(),
			ui.button { icon = "refresh-cw", small = true, variant = "ghost", tooltip = "Refresh transcript estimates", msg = { inspect_context = chat.id } },
			ui.button { icon = "x", small = true, variant = "ghost", tooltip = "Close", msg = { open = "" } },
		},
		view.model and view.model.current_name and ui.text { view.model.current_name, size = "small", tone = "muted", truncate = true },
		capacity(view.usage),
		ui.divider(),
		ui.column { max_height = 264, scroll = true, breakdown(panel) },
		panel.estimates and (if panel.compact then ui.row {
			align = "center",
			gap = "small",
			ui.button {
				"Compact now", small = true, variant = "outline", disabled = not ready,
				tooltip = "Send /compact without changing your draft",
				msg = { compact_context = chat.id },
			},
			ui.column { grow = true, note(if ready then "Ask the agent to summarize older context." else "Wait for the chat to be idle.") },
		} else note("This session doesn’t offer /compact.")),
	}
end

local function indicator(state: any, chat: any, small: boolean): any
	local usage = chat.view.usage
	local label = "Context"
	if usage then
		label = if small or usage.size == 0 then string.match(usage.text, "^%S+") or usage.text else usage.text
		if usage.cost then
			label ..= " · " .. usage.cost
		end
	end
	local panel = state.inspector
	local open = state.open == "context" and panel ~= nil and panel.chat == chat.id
	local tip = if usage and usage.size ~= 0 then `Inspect context · {usage.text} tokens ({usage.percent}%)` else "Inspect context"
	local anchor = ui.row {
		class = "chat-context-inspector",
		msg = if open then { open = "" } else { inspect_context = chat.id },
		tooltip = tip,
		shrink = false,
		selected = open,
		ui.text { label, size = "small" },
	}
	if not open then
		return anchor
	end
	return ui.popover {
		open = true,
		dismiss = { open = "" },
		keys = { escape = { open = "" } },
		side = "top",
		align = "end",
		width = 340,
		content = content(chat, panel),
		anchor,
	}
end

local all = { indicator = indicator, update = update }

return component {
	title = "Chat Context Inspector",
	category = "Data",
	icon = "chart-pie",
	description = "A chat’s context meter and a private, on-demand breakdown of loaded history.",
	when = "Inside agent-chat, shared by both composer layouts.",
	props = {},
	styles = {
		[".chat-context-inspector-group"] = { padding = { 3, 2 }, radius = 4 },
		[".chat-context-inspector-group:hover"] = { background = "list-hover" },
		[".chat-context-inspector-parts"] = { padding = { 0, 6, 2, 22 }, gap = 3 },
		[".chat-context-inspector"] = { padding = { 2, 5 }, radius = 6, color = "muted-foreground" },
		[".chat-context-inspector:hover"] = { background = "list-hover", color = "foreground" },
		[".chat-context-inspector:selected"] = { background = "list-hover", color = "foreground" },
	},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Inspect context", tone = "muted" } else all
	end,
}
