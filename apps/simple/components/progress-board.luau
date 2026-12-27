-- Mockup E. Both views use the same snapshot and the same job order.
local pill = use "pill"
local question = use "progress-question"

type Props = { id: string?, progress: any, expanded: boolean?, wanted: any? }
type State = { snapshot: any?, folded: boolean, heard: number, job: string? }

local function line(text: string, tone: any?): any
	return ui.text { text, size = "small", tone = tone or "muted", truncate = true, tooltip = text }
end

local function pieces(job: any, color: string): any
	local out: { Element } = {}
	for _, step in job.steps do
		local fill = if step.state == "checked" then "success" elseif step.state == "said" then "success/45" elseif step.state == "now" then color else "muted-foreground/20"
		table.insert(out, ui.row { grow = true, width = 0, height = 4, style = { background = fill, radius = 2 } })
	end
	return ui.row { style = { gap = 2 }, shrink = false, table.unpack(out) }
end

local function describe(job: any, now: number, agent: any, blocked: boolean): any
	local count, current, nextStep = 0, nil, nil
	for _, step in job.steps do
		if step.state == "now" then current = step.text
		elseif step.state == "next" then nextStep = nextStep or step.text
		else count += 1 end
	end
	local done = count == #job.steps
	local minutes = math.max(0, (now - job.at) // 60)
	local stopped = not done and agent and (agent.status == "done" or agent.status == "failed" or agent.status == "stopped")
	local quiet = not done and minutes >= 30
	local age = if stopped then "Stopped" elseif quiet then `No word for {minutes} min` elseif done then "Finished" elseif minutes == 0 then "Just now" else `{minutes} min ago`
	local text = current or nextStep or "Finished"
	return {
		age = age, text = text, count = `{count} of {#job.steps}`,
		summary = if blocked then "Needs you" elseif stopped or quiet then age else text,
		color = if blocked or stopped then "warning" elseif done then "success" elseif quiet then "muted-foreground" else "accent",
		warn = blocked or stopped or quiet,
	}
end

local function compact(p: any, job: any, info: any): any
	return ui.row {
		key = job.id, class = "progress-row", align = "center", gap = "small", shrink = false,
		to = "shell", msg = { subagents = p.chat, window = p.window, job = job.id },
		ui.row { width = 8, height = 8, shrink = false, style = { background = info.color, radius = 999 } },
		ui.row { width = 124, ui.text { job.title, size = "small", truncate = true } },
		ui.row { grow = true, width = 0, line(info.summary, if info.warn then "warning" else nil) },
		ui.column { width = 70, shrink = false, pieces(job, info.color) },
	}
end

local function expanded(p: any, job: any, info: any, agent: any, open: boolean): any
	local steps: { Element } = {}
	if open then
		for _, step in job.steps do
			local checked, said = step.state == "checked", step.state == "said"
			table.insert(steps, ui.row {
				align = "center", gap = "small",
				ui.icon { name = if checked then "circle-check" elseif said then "check" elseif step.state == "now" then "circle-dot" else "circle", size = "small", tone = if checked or said then "success" else "muted" },
				ui.column { grow = true, width = 0, ui.text { step.text, size = "small", wrap = true } },
				(checked or said) and line(if checked then "Checked" else "Reported"),
			})
		end
	end
	return ui.column {
		shrink = false, key = job.id, style = { border = "bottom", border_color = "border", padding = { 10, 12 }, gap = 6 },
		ui.column {
			msg = { toggle = job.id }, style = { gap = 6 },
			ui.row { align = "center", gap = "small",
				ui.icon { name = if open then "chevron-down" else "chevron-right", size = "small", tone = "muted" },
				ui.text { job.title, size = "small", weight = "medium", truncate = true },
				ui.spacer(), line(info.age, if info.warn then "warning" else nil),
			},
			ui.row { gap = "small", line(info.text), ui.spacer(), line(info.count) },
			pieces(job, info.color),
		},
		job.line ~= "" and ui.text { job.line, size = "small", wrap = true, tone = "muted" },
		open and ui.column { gap = "small", table.unpack(steps) },
		open and agent and ui.button { "View sub-agent", small = true, variant = "ghost", to = "shell", msg = { subagents = p.chat, window = p.window, pick = agent.call_id } },
	}
end

return component {
	title = "Progress Board",
	category = "Simple",
	icon = "list-checks",
	description = "Parallel jobs over the composer or expanded in the side panel.",
	when = "Simple's shell has a progress board for the chat.",
	props = { ["id"] = "one per view", ["progress"] = "board snapshot, agents and questions", ["expanded"] = "in the panel", ["wanted"] = "job to open" },
	styles = {
		[".progress-row"] = { padding = { 6, 12 }, radius = 6 },
		[".progress-row:hover"] = { background = "list-hover" },
	},
	example = { progress = { chat = "a", window = 1, data = { now = 0, board = { title = "Launch", jobs = {
		{ id = "search", title = "Search", at = 0, line = "", steps = { { text = "Index titles", state = "now" } } },
	} } } } },
	init = function(_: any, props: Props)
		local sends: { any } = { { to = "provider:boards", msg = { progress = { watch = props.progress.data.board.id or "" } } } }
		if props.expanded then table.insert(sends, { to = "shell", msg = { progress_front = true } }) end
		return { folded = false, heard = 0 }, sends
	end,
	leave = function(_: any, props: Props)
		local sends: { any } = { { to = "provider:boards", msg = { progress = { watch = "" } } } }
		if props.expanded then table.insert(sends, { to = "shell", msg = { progress_front = false } }) end
		return sends
	end,
	update = function(state: State, msg: any, props: Props)
		if type(msg) == "table" and msg.progress_snapshot then
			state.snapshot = msg.progress_snapshot
		elseif msg == "fold" then state.folded = not state.folded
		elseif type(msg) == "table" and msg.toggle then
			local wanted = props.wanted or {}
			local old = if (wanted.n or 0) > state.heard then wanted.job else state.job
			state.job = if old == msg.toggle then nil else msg.toggle
			state.heard = wanted.n or 0
		end
		return state
	end,
	build = function(props: Props, state: State)
		local p = props.progress
		local snapshot = p.data
		local latest = state.snapshot
		if latest and latest.board.id == snapshot.board.id and (latest.board.revision or 0) >= (snapshot.board.revision or 0) and latest.now >= snapshot.now then
			snapshot = latest
		end
		local board = snapshot.board
		local pending, agents, rows = {}, {}, {}
		local count = 0
		for _, q in p.questions or {} do
			if q.board == board.id then
				pending[q.job] = true
				count += 1
				if props.expanded then table.insert(rows, question { question = q }) end
			end
		end
		local folded = p.folded or state.folded
		if props.expanded or not folded then
			for _, agent in p.agents or {} do agents[agent.call_id] = agent end
			local wanted = props.wanted or {}
			local selected = if (wanted.n or 0) > state.heard then wanted.job else state.job
			for _, job in board.jobs do
				local agent = agents[job.owner]
				local info = describe(job, snapshot.now, agent, pending[job.id] == true)
				local row = if props.expanded then expanded(p, job, info, agent, selected == job.id) else compact(p, job, info)
				if props.expanded and selected == job.id then table.insert(rows, count + 1, row) else table.insert(rows, row) end
			end
		end
		if props.expanded then
			return ui.column { grow = true, scroll = true, gap = "none", table.unpack(rows) }
		end
		return ui.column {
			style = { border = "all", border_color = "border", radius = 12, background = "card", gap = 0, padding = { 5, 0 } },
			ui.row {
				align = "center", gap = "small", style = { padding = { 2, 10 } },
				ui.text { `{#board.jobs} {if #board.jobs == 1 then "job" else "jobs"}`, weight = "semibold", size = "small" },
				count > 0 and pill { label = if count == 1 then "1 needs you" else `{count} need you`, tone = "warning" },
				ui.spacer(),
				ui.button { icon = "panel-right", small = true, variant = "ghost", tooltip = board.title, to = "shell", msg = { subagents = p.chat, window = p.window, job = "" } },
				not p.folded and ui.button { icon = if folded then "chevron-down" else "chevron-up", small = true, variant = "ghost", tooltip = "Toggle jobs", msg = "fold" },
			},
			not folded and ui.column { gap = "none", max_height = 160, scroll = true, table.unpack(rows) },
		}
	end,
}
