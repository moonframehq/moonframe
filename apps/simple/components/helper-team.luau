-- Only the guarded shell can redeem a proposal. Send both ids so a click
-- on an old card cannot start a replacement.
type State = { selected: string?, draft: string, folded: boolean, remember: boolean }
type Props = { id: string, team: any }

local function send(team: any, action: string, id: string?, text: string?): any
	return { to = "provider:chat", msg = { helper = { chat = team.chat, batch = team.id, action = action, id = id, text = text } } }
end

local function caption(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

return component {
	title = "Window helpers",
	category = "Simple",
	icon = "bot",
	description = "Review a split, follow each helper and give it further instructions.",
	props = { id = "One per proposal", team = "The chat's group of helpers" },
	example = { id = "preview", team = { id = "example", chat = "a", pending = true, rows = {
		{ id = "review", name = "Reviewer", task = "Check the totals.", controls = {}, status = "Ready", log = {} },
		{ id = "editor", name = "Editor", task = "Write a summary.", controls = { "Fill summary" }, status = "Ready", log = {} },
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
		local rows: any = { gap = "small", scroll = true, max_height = 230 }
		local active = 0
		for _, row in team.rows do
			local working = row.status == "Working"
			local selected = state.selected == row.id
			if working then active += 1 end
			table.insert(rows, ui.column { gap = "small", shrink = false,
				ui.row { align = "center", gap = "small",
					ui.row { grow = true, align = "center", gap = "small", msg = { select = row.id },
						ui.icon { if selected then "chevron-down" else "chevron-right", size = "small" },
						ui.text { row.name, weight = "semibold", size = "small" },
						ui.spacer(),
						if not team.pending then ui.text { row.status, size = "small", tone = if working then "accent" elseif row.status == "Failed" then "danger" elseif row.status == "Review" then "warning" else "muted" } else nil },
					if working then ui.button { "Stop", small = true, variant = "ghost", to = "provider:chat", msg = send(team, "stop", row.id).msg } else nil },
				if team.pending or selected then ui.text { row.task, wrap = true, size = "small" } else nil,
				if selected then caption(if #row.controls > 0 then table.concat(row.controls, " · ") else "Read only") else nil,
				if row.detail and not selected then ui.text { row.detail, size = "small", tone = "muted", truncate = true } else nil,
				if selected and #row.log > 0 then caption(table.concat(row.log, "\n", 1, if working then #row.log else #row.log - 1)) else nil,
				if selected and row.detail and not working then ui.text { row.detail, size = "small", wrap = true } else nil,
				if selected and row.status == "Review" then caption(`Unused · {table.concat(row.remaining, " · ")}`) else nil,
				if selected and row.guidance then caption(`You · {row.guidance}`) else nil,
				if selected and working then ui.row { gap = "small",
					ui.input { id = `guide-{row.id}`, grow = true, value = state.draft, change = "draft", submit = "steer", placeholder = "Change direction…" },
					ui.button { "Send", small = true, msg = "steer" } } else nil,
			})
		end
		local count = #team.rows
		local title = if team.pending then `Start {count} {if count == 1 then "helper" else "helpers"}?` elseif active > 0 then `Helpers · {active} working` else "Helper reports"
		return ui.column { gap = "small", shrink = false, style = { border = "all", radius = 12, padding = 10, background = "card" },
			ui.row { align = "center", gap = "small", msg = if not team.pending then "fold" else nil,
				ui.icon { "bot", size = "small", tone = "accent" }, ui.text { title, weight = "semibold" }, ui.spacer(),
				if team.pending then caption("Claude Haiku") else ui.icon { if state.folded then "chevron-down" else "chevron-up", size = "small" } },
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
