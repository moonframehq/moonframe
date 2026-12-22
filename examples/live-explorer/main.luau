local icon = use "file-icon"

type State = { width: number, goal: string, pending: boolean?, reply: any }

local function update(state: State, msg: any): ...any
	if msg.topic == "provider/review" then
		state.pending, state.reply = nil, msg.value
		if msg.value and msg.value.initialGoal then
			state.goal = msg.value.initialGoal
		end
	elseif msg.edit then
		state.goal = msg.value
	elseif state.pending then
		return
	elseif msg.width then
		state.width = msg.width
		state.reply = { phase = "ready", canUndo = state.reply.canUndo, connected = state.reply.connected }
	elseif msg.op then
		state.pending = true
		return state, { { to = "provider:review", msg = {
			op = msg.op, goal = state.goal, minimum = msg.minimum,
			request = state.reply.request, ticket = state.reply.ticket,
		} } }
	end
end

local function button(label: string, op: string, state: State, primary: boolean?, minimum: number?)
	return ui.button {
		label, variant = if primary then "primary" else "outline", disabled = state.pending == true,
		msg = { op = op, minimum = minimum },
		semantic = { action = "review." .. op, id = if minimum then tostring(minimum) else "selection" },
	}
end

local function hint(text: string)
	return ui.text { text, size = "small", tone = "muted" }
end

local function diagnosis(state: State)
	local r = state.reply
	local choices: { Element } = {}
	for _, width in r.choices or {} do
		table.insert(choices, button(`{width} pt`, "preview", state, false, width))
	end
	return ui.column {
		gap = "small",
		ui.text { if r.shown then "Size is visible" else "The pane is too narrow", weight = "semibold" },
		ui.text { `{r.name} has a size. The pane is {r.width} pt wide. Sizes appear from {r.minimum} pt.` },
		if r.phase == "explain" then hint("The layout is unchanged.")
		elseif r.shown then hint("No layout change needed.")
		elseif #choices == 0 then hint("No further change is available. Try a wider pane or undo the edit.")
		else ui.column {
			hint(if r.sent then "Waiting for a suggestion. You can also choose a minimum." else "Choose a minimum width to preview."),
			ui.row { gap = "small", table.unpack(choices) },
		},
	}
end

local function sample(row: any, width: number, active: boolean)
	return ui.column {
		width = width, padding = "small",
		style = { background = if active then "accent/10" else "list-hover", radius = 6 },
		ui.row {
			align = "center", style = { gap = 4, padding = { 2, 6 }, clip = true },
			ui.row { width = row.indent }, ui.row { width = 14 }, icon { name = row.name },
			ui.text { row.name, truncate = true }, ui.spacer(),
			if row.detail then hint(row.detail) else nil,
		},
	}
end

local function preview(state: State)
	local r = state.reply
	local comparisons: { Element } = {}
	for _, pair in r.sample do
		local current = pair.width == r.width
		table.insert(comparisons, ui.row {
			gap = "small", align = "center",
			ui.column { width = 60, gap = "none",
				ui.text { `{pair.width} pt`, tone = if current then "accent" else "muted", size = "small" },
				if current then hint("Current") else nil,
			},
			ui.row { width = 280, sample(pair.before, pair.width, false) },
			sample(pair.after, pair.width, current),
		})
	end
	return ui.column {
		style = { gap = 10 },
		ui.text { if r.reverse then "Review undo" else "Review file sizes", weight = "semibold" },
		ui.text { if r.reverse then `Restore the {r.next} pt minimum across Files tabs.`
			else `At {r.width} pt, the {r.minimum} pt rule hides the size. Show it from {r.next} pt in all Files tabs?` },
		ui.row { scroll = "x", ui.column { gap = "small",
			ui.row { gap = "small", ui.row { width = 60, hint("Pane") },
				ui.row { width = 280, hint("Before") }, hint("After"),
			},
			table.unpack(comparisons),
		} },
		hint(if r.reverse then "This restores the previous rule. Your selection and open folders stay."
			else "Long filenames may be shortened to make room for the size."),
		ui.row {
			button(if r.reverse then "Restore layout" else "Apply layout", "approve", state, true),
			button("Reject", "reject", state),
		},
	}
end

local function agent_note(state: State)
	local r = state.reply
	local heading = if not r.hasLayout then "No file size available"
		elseif r.shown then "Size is visible"
		else "The pane is too narrow"
	local facts = if r.hasLayout
		then `{r.name} has a size. The pane is {r.width} pt wide. Sizes appear from {r.minimum} pt.`
		else `{r.name} has no file size value.`
	return ui.column {
		gap = "small",
		ui.text { heading, weight = "semibold" },
		ui.text { facts },
		ui.text { r.summary },
		hint("No layout change proposed."),
	}
end

local function result(state: State)
	local r = state.reply
	if r.phase == "preview" then return preview(state) end
	if r.phase == "agent_note" then return agent_note(state) end
	if r.phase == "inspect" or r.phase == "explain" then return diagnosis(state) end
	local text = {
		ready = "Select a file on the left, then inspect its size rule.",
		applied = "Layout saved. Try opening folders and selecting another file before undoing.",
		undone = "Original layout restored. Your later work stays in the tree.",
		rejected = "Preview discarded. The source is unchanged.",
	}
	return ui.text { r.message or text[r.phase] or "Loading…", tone = "muted" }
end

return mod<<State>> {
	window = { size = { width = 920, height = 540 } },
	subscribe = { "provider/review" },
	init = function(previous: State?)
		return previous or {
			width = 239, goal = "Why did my file sizes disappear? Keep them visible without widening this pane.",
			reply = { phase = "loading" }, pending = true,
		}
	end,
	update = update,
	view = function(state)
		local widths: { Element } = {}
		for _, width in { 210, 239, 280 } do
			table.insert(widths, ui.button {
				tostring(width), small = true, variant = if width == state.width then "primary" else "ghost",
				msg = { width = width }, disabled = state.pending == true or state.reply.phase == "preview",
				semantic = { action = "review.width", id = tostring(width) },
			})
		end
		return ui.row {
			grow = true, gap = "none",
			ui.column {
				width = state.width, shrink = false, gap = "none", surface = "sidebar", border = "right",
				ui.row { align = "center", padding = "small", ui.icon { name = "folder" }, ui.text { "Files", weight = "semibold" } },
				ui.mount { "explorer", id = "files", props = { framed = true, id = "files", paneWidth = state.width } },
			},
			ui.column {
				grow = true, scroll = true, style = { padding = 24, gap = 18 },
				ui.row {
					align = "center", ui.text { "Layout review", size = "large", weight = "semibold" },
					ui.spacer(), hint("Pane width (pt)"), table.unpack(widths),
				},
				if state.reply.connected then ui.input {
					id = "question", value = state.goal, change = { edit = true }, placeholder = "Ask about this file",
				} else hint("Local session   /   Sample files   /   Changes last until this window closes"),
				ui.row {
					button(if state.reply.connected then "Ask for a change" else "Inspect selection", "inspect", state, true),
					if state.reply.canUndo and state.reply.phase ~= "preview" then button("Undo layout", "undo", state) else nil,
					button("Explain only", "explain", state),
				},
				ui.divider(),
				if state.pending then hint("Checking the live view…") else result(state),
			},
		}
	end,
}
