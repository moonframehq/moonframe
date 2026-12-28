-- Only the guarded shell can redeem a proposal. Send both ids so a click
-- on an old card cannot start a replacement.
local pieces = use "progress-pieces"

type State = { selected: string?, draft: string, folded: boolean, remember: boolean }
type Props = { id: string, team: any }

local function send(team: any, action: string, id: string?, text: string?): any
	return { to = "provider:chat", msg = { helper = { chat = team.chat, batch = team.id, action = action, id = id, text = text } } }
end

local function caption(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function tone(status: string): any
	if status == "Done" then return "success" end
	if status == "Working" then return "accent" end
	if status == "Failed" then return "danger" end
	if status == "Review" then return "warning" end
	return "muted"
end

local function actionLabel(control: string, used: boolean): string
	local action, label = string.match(control, "^(%a+) (.+) %[[^%]]+%]$")
	if action == "click" then return if used then `Clicked “{label}”` else `Click “{label}”` end
	if action == "fill" then return if used then `Filled “{label}”` else `Fill “{label}”` end
	return control
end

-- A helper can skip controls or use them out of order. Only a successful
-- action removes a grant. A full bar can still be waiting on the final report.
local function progress(row: any, pending: boolean, selected: boolean)
	local steps, checklist = {}, {}
	local done = 0
	for _, control in row.controls do
		local used = not pending and row.remaining ~= nil and not table.find(row.remaining, control)
		if used then done += 1 end
		table.insert(steps, { state = if used then "checked" else "next" })
		if selected then
			local label = if pending then control else actionLabel(control, used)
			table.insert(checklist, ui.row { align = "center", gap = "small",
				ui.icon { if used then "circle-check" else "circle", size = "small", tone = if used then "success" else "muted" },
				ui.column { grow = true, width = 0, ui.text { label, size = "small", wrap = true, tooltip = control } },
				if not used and not pending and row.status ~= "Working" then caption("Unused") else nil,
			})
		end
	end
	return steps, done, checklist
end

local function helper(team: any, row: any, state: State): Element
	local selected = state.selected == row.id
	local working = row.status == "Working"
	local steps, done, checklist = progress(row, team.pending, selected)
	local detail = row.detail or row.task
	if row.status == "Review" then
		-- The action count is already next to the report.
		detail = string.gsub(detail, "^%d+ of %d+ controls used%. ", "")
	elseif row.status == "Stopped" then
		detail = "Stopped before reporting"
	elseif working and table.find(row.controls, detail) then
		detail = actionLabel(detail, true)
	end
	local report = selected and not working and not team.pending
	return ui.column { shrink = false, style = { gap = 5 },
		ui.row { align = "center", gap = "small",
			ui.row { grow = true, width = 0, align = "center", gap = "small", msg = { select = row.id },
				ui.icon { if selected then "chevron-down" else "chevron-right", size = "small", tone = "muted" },
				ui.column { grow = true, width = 0, ui.text { row.name, weight = "semibold", size = "small", truncate = true, tooltip = row.name } },
				if not team.pending then ui.text { row.status, size = "small", weight = "medium", tone = tone(row.status) } else nil,
			},
			if working then ui.button { "Stop", small = true, variant = "ghost", to = "provider:chat", msg = send(team, "stop", row.id).msg } else nil,
		},
		if report then ui.text { detail, size = "small", wrap = true } else nil,
		if team.pending then ui.text { row.task, wrap = true, size = "small" } elseif selected then caption(row.task) else nil,
		if selected and row.guidance then caption(`You · {row.guidance}`) else nil,
		if not team.pending and not report then ui.row { align = "center", gap = "small", msg = { select = row.id },
			ui.column { grow = true, width = 0,
				ui.text { string.match(detail, "[^\r\n]+") or detail, size = "small", tone = "muted", truncate = true, tooltip = detail } },
			if #steps > 0 then caption(`{done} of {#steps}`) else caption("Read only"),
		} elseif report and #steps > 0 then caption(`{done} of {#steps} {if #steps == 1 then "action" else "actions"}`)
		elseif selected and #steps == 0 then caption("Read only") else nil,
		if not team.pending and #steps > 0 then pieces { steps = steps } else nil,
		if selected and #steps > 0 then ui.column { gap = "small", table.unpack(checklist) } else nil,
		if selected and working then ui.row { gap = "small",
			ui.input { id = `guide-{row.id}`, grow = true, value = state.draft, change = "draft", submit = "steer", placeholder = "Change direction…" },
			ui.button { "Send", small = true, msg = "steer" } } else nil,
	}
end

return component {
	title = "Window helpers",
	category = "Simple",
	icon = "bot",
	description = "Review a split, follow each helper and give it further instructions.",
	props = { id = "One per proposal", team = "The chat's group of helpers" },
	example = { id = "preview", team = { id = "example", chat = "a", pending = false, rows = {
		{ id = "review", name = "Reviewer", task = "Check the totals.", controls = {}, remaining = {}, status = "Done", detail = "The totals match." },
		{ id = "editor", name = "Editor", task = "Write a summary.", controls = { "fill Title [e1]", "fill Summary [e2]" }, remaining = { "fill Summary [e2]" }, status = "Working", detail = "fill Title [e1]" },
	} } },
	init = function(): State
		return { draft = "", remember = false, folded = false }
	end,
	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "remember" then
			state.remember = not state.remember
		elseif msg == "start" then
			local request = send(props.team, "start")
			request.msg.helper.remember = state.remember
			return state, { request }
		elseif msg == "fold" then
			state.folded = not state.folded
		elseif type(msg) == "table" and msg.select then
			state.selected = if state.selected == msg.select then nil else msg.select
			state.draft = ""
		elseif type(msg) == "table" and msg.msg == "draft" then
			state.draft = msg.value
		elseif msg == "steer" or (type(msg) == "table" and msg.msg == "steer") then
			local text = if type(msg) == "table" then msg.value else state.draft
			state.draft = ""
			return state, { send(props.team, "steer", state.selected, text) }
		end
		return state, nil
	end,
	build = function(props: Props, state: State)
		local team = props.team
		local rows: any = { style = { gap = 12 }, scroll = true, max_height = 240 }
		local active, done = 0, 0
		for _, row in team.rows do
			if row.status == "Working" then active += 1 end
			if row.status == "Done" then done += 1 end
			if team.pending or not state.folded then table.insert(rows, helper(team, row, state)) end
		end
		local count = #team.rows
		local title = if team.pending then `Start {count} {if count == 1 then "helper" else "helpers"}?` elseif active > 0 then "Helpers" else "Helper reports"
		local attention = count - active - done
		local summary = if attention == 0 then `{done} of {count} done`
			elseif active > 0 then `{active} working · {attention} to review`
			else `{attention} to review`
		return ui.column { gap = "small", shrink = false, style = { border = "all", radius = 12, padding = 10, background = "card" },
			ui.row { align = "center", gap = "small", msg = if not team.pending then "fold" else nil,
				ui.icon { "bot", size = "small", tone = "accent" }, ui.text { title, weight = "semibold" }, ui.spacer(),
				if team.pending then caption("Claude Haiku") else ui.text { summary, size = "small", tone = if attention > 0 then "warning" elseif active == 0 then "success" else "muted" },
				if not team.pending then ui.icon { if state.folded then "chevron-down" else "chevron-up", size = "small" } else nil },
			if team.pending then caption("Each sees this window and its own task. Expand a name to review its controls.") else nil,
			if team.remember then ui.button { "Ask again next time", small = true, variant = "ghost", to = "provider:chat", msg = send(team, "forget").msg } else nil,
			if team.pending or not state.folded then ui.column(rows) else nil,
			if team.pending then ui.row { align = "center", gap = "small", msg = "remember",
				ui.icon { if state.remember then "square-check" else "square", size = "small" },
				caption("Remember these controls in this chat") } else nil,
			if team.pending or active == 0 then ui.row { justify = "end", gap = "small",
				ui.button { if team.pending then "Decline" else "Dismiss", small = true, variant = "ghost", to = "provider:chat", msg = send(team, "dismiss").msg },
				if team.pending then ui.button { "Start helpers", variant = "primary", small = true, msg = "start" } else nil } else nil,
		}
	end,
}
