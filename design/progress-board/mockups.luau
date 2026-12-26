-- Mockups for a progress board in Simple: what the helpers of a chat are at,
-- each writing its own part. All data here is made up. Draw with Simple's look
-- (copy apps/simple/style.luau into an empty folder DIR):
--   moonframe --user DIR mockup page design/progress-board/mockups.luau
local pill = use "pill"

-- "checked": the chat's agent or a test confirmed it. "said": its helper says so.
type Step = { text: string, state: string }
type Job = { title: string, state: string, line: string, age: string, steps: { Step } }

local JOBS: { Job } = {
	{ title = "Import old invoices", state = "blocked", line = "Two invoices have the same number. Keep both?", age = "2 min ago", steps = {
		{ text = "Read the 214 files", state = "checked" },
		{ text = "Match customers", state = "said" },
		{ text = "Settle duplicates", state = "now" },
		{ text = "Write the ledger", state = "next" },
	} },
	{ title = "Search page", state = "working", line = "9 of 11 tests pass", age = "just now", steps = {
		{ text = "Index titles and text", state = "checked" },
		{ text = "Results as you type", state = "checked" },
		{ text = "Keyboard and empty states", state = "now" },
		{ text = "Try it on the real data", state = "next" },
		{ text = "Report", state = "next" },
	} },
	{ title = "PDF export", state = "quiet", line = "Building the renderer", age = "34 min ago", steps = {
		{ text = "Pick a renderer", state = "said" },
		{ text = "Build it", state = "now" },
		{ text = "Page breaks", state = "next" },
		{ text = "Report", state = "next" },
	} },
	{ title = "Dark theme", state = "done", line = "All 14 screens drawn in both", age = "12 min ago", steps = {
		{ text = "Colors", state = "checked" },
		{ text = "Charts", state = "checked" },
		{ text = "Pictures of each screen", state = "said" },
	} },
}

local TONE = { blocked = "warning", working = "accent", quiet = "muted-foreground", done = "success" }

local function small(text: string, tone: any?): any
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end
local function line(text: string, tone: any?): any
	return ui.text { text, size = "small", tone = tone or "muted", truncate = true }
end
local function rule(): any
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end

local function finished(job: Job): number
	local count = 0
	for _, step in job.steps do
		if step.state == "checked" or step.state == "said" then
			count += 1
		end
	end
	return count
end
local function current(job: Job): string
	for _, step in job.steps do
		if step.state == "now" then
			return step.text
		end
	end
	return "Finished"
end

-- A solid mark is checked, a hollow one only said.
local function mark(state: string): any
	if state == "now" then
		return ui.row { width = 16, height = 16, shrink = false, align = "center", justify = "center", ui.row { width = 8, height = 8, style = { background = "accent", radius = 999 } } }
	end
	local on = state == "checked"
	return ui.row {
		width = 16, height = 16, shrink = false, align = "center", justify = "center",
		ui.row {
			width = 14, height = 14, align = "center", justify = "center",
			style = { radius = 999, background = if on then "success" else nil, border = if on then nil else "all", border_color = if state == "said" then "success" else "border", color = if on then "background" else "success" },
			state ~= "next" and ui.icon { name = "check", style = { size = 9 } },
		},
	}
end

local function age(job: Job): any
	if job.state == "quiet" then
		return line(`No word for 34 min`, "warning")
	end
	return line(job.age)
end

-- One piece a step, so its length says how many there are.
local function pieces(job: Job, height: number): any
	local out = {}
	for _, step in job.steps do
		local color = if step.state == "checked" then "success" elseif step.state == "said" then "success/45" elseif step.state == "now" then TONE[job.state] else "muted-foreground/20"
		table.insert(out, ui.row { grow = true, width = 0, height = height, style = { background = color, radius = 2 } })
	end
	return ui.row { style = { gap = 3 }, shrink = false, table.unpack(out) }
end

local function answers(): any
	return ui.row { gap = "small", ui.button { "Keep both", small = true, variant = "primary", msg = "x" }, ui.button { "Keep the newest", small = true, msg = "x" } }
end

local function frame(width: number, ...: any): any
	return ui.column { width = width, gap = "none", style = { background = "background", border = "all", border_color = "border", radius = 12, clip = true }, ... }
end

local function key(): any
	return ui.row { gap = "small", align = "center", mark "said", line "helper says done", mark "checked", line "checked" }
end

-- A: a card for each job, all steps in sight.
local function cards(): any
	local out = {}
	for _, job in JOBS do
		local steps = {}
		for _, step in job.steps do
			table.insert(steps, ui.row { gap = "small", align = "center", mark(step.state), ui.text { step.text, size = "small", tone = if step.state == "now" then nil else "muted", weight = if step.state == "now" then "medium" else nil } })
		end
		table.insert(out, ui.column {
			style = { background = "card", border = "all", border_color = if job.state == "blocked" then "warning" else "border", radius = 10, padding = 12, gap = 8 },
			ui.row { align = "center", gap = "small", ui.text { job.title, weight = "semibold" }, ui.spacer(),
				job.state == "blocked" and pill { label = "Needs you", tone = "warning" } or age(job) },
			if job.state == "blocked" then ui.text { job.line, size = "small", wrap = true } else small(job.line),
			job.state == "blocked" and answers(),
			pieces(job, 4),
			ui.column { style = { gap = 5 }, table.unpack(steps) },
		})
	end
	return frame(360, ui.column { style = { padding = 12, gap = 10 }, key(), table.unpack(out) })
end

-- B: a line for each job; only the one that needs you is open.
local function rows(): any
	local out = {}
	for _, job in JOBS do
		if job.state ~= "blocked" then
			table.insert(out, rule())
			table.insert(out, ui.column {
				style = { padding = { 10, 14 }, gap = 6 },
				ui.row { gap = "small", align = "center", ui.text { job.title, size = "small", weight = "medium" }, ui.spacer(), age(job) },
				ui.row { gap = "small", align = "center", line(current(job)), ui.spacer(), line(`{finished(job)} of {#job.steps}`) },
				pieces(job, 3),
			})
		end
	end
	local first = JOBS[1]
	return frame(340,
		ui.column {
			style = { padding = 12, margin = 8, radius = 8, gap = 8, background = "warning/10" },
			ui.row { gap = "small", align = "center", ui.icon { name = "hand", size = "small", tone = "warning" }, ui.text { "Needs you", size = "small", weight = "semibold", tone = "warning" }, ui.spacer(), age(first) },
			ui.text { first.line, wrap = true, weight = "medium" },
			line(first.title),
			answers(),
		},
		table.unpack(out))
end

-- C: time across, so a silence and a long step show by themselves.
local SPANS = {
	{ { 90, "checked" }, { 150, "said" }, { 200, "now" }, { 0, "ask" } },
	{ { 120, "checked" }, { 170, "checked" }, { 150, "now" } },
	{ { 70, "said" }, { 110, "now" }, { 260, "quiet" } },
	{ { 110, "checked" }, { 130, "checked" }, { 90, "said" } },
}
local function lanes(): any
	local out = {}
	for index, job in JOBS do
		local spans, at = {}, 0
		for _, span in SPANS[index] do
			local wide, state = span[1] :: number, span[2] :: string
			if state == "ask" then
				table.insert(spans, ui.row { width = 22, height = 22, shrink = false, align = "center", justify = "center", style = { background = "warning", radius = 999, color = "background" }, ui.icon { name = "hand", size = "small" } })
			elseif state == "quiet" then
				table.insert(spans, ui.row { width = wide, height = 22, shrink = false, align = "center", style = { padding = { 0, 8 }, border = "all", border_color = "warning/50", radius = 5 }, line("No word for 34 min", "warning") })
			else
				at += 1
				local color = if state == "checked" then "success/30" elseif state == "said" then "success/12" else "accent/25"
				table.insert(spans, ui.row { width = wide, height = 22, shrink = false, align = "center", style = { padding = { 0, 8 }, background = color, radius = 5, clip = true }, ui.text { job.steps[at].text, size = "small", truncate = true } })
			end
		end
		table.insert(out, rule())
		table.insert(out, ui.row {
			align = "center", style = { padding = { 12, 16 }, gap = 14 },
			ui.column { width = 220, shrink = false, style = { gap = 2 }, ui.text { job.title, size = "small", weight = "medium" }, line(job.line, if job.state == "blocked" then "warning" else nil) },
			ui.row { width = 470, shrink = false, align = "center", style = { gap = 3 }, table.unpack(spans) },
			ui.spacer(), line(`{finished(job)} of {#job.steps}`),
		})
	end
	local hours = ui.row { style = { padding = { 10, 16 }, gap = 14 },
		ui.row { width = 220, shrink = false, line "4 jobs, 1 needs you" },
		ui.row { width = 470, shrink = false, line "14:00", ui.spacer(), line "14:30", ui.spacer(), line "15:00", ui.spacer(), line "now" } }
	return frame(820, hours, table.unpack(out))
end

-- D: no panel: over the message box, where the count of helpers is today.
local function in_chat(): any
	local out = {}
	for _, job in JOBS do
		table.insert(out, ui.row {
			align = "center", gap = "small", style = { padding = { 6, 12 } },
			ui.row { width = 8, height = 8, shrink = false, style = { background = TONE[job.state], radius = 999 } },
			ui.row { width = 140, shrink = false, ui.text { job.title, size = "small", truncate = true } },
			ui.row { grow = true, width = 0, if job.state == "blocked" then line("Needs you", "warning") elseif job.state == "quiet" then age(job) else line(current(job)) },
			ui.column { width = 70, shrink = false, pieces(job, 4) },
		})
	end
	return frame(460, ui.column {
		style = { padding = 14, gap = 10 },
		ui.text { "I split it in four. Each helper keeps its own line below; I check what they say before I call it finished.", size = "small", wrap = true },
		ui.column {
			style = { border = "all", border_color = "border", radius = 12, background = "card", gap = 0, padding = { 6, 0 } },
			ui.row { align = "center", gap = "small", style = { padding = { 4, 12, 6, 12 } }, ui.text { "4 helpers", size = "small", weight = "semibold" }, pill { label = "1 needs you", tone = "warning" }, ui.spacer(), ui.icon { name = "panel-right", size = "small", tone = "muted" }, ui.icon { name = "chevron-down", size = "small", tone = "muted" } },
			table.unpack(out),
		},
		ui.row { align = "center", style = { border = "all", border_color = "border", radius = 14, padding = { 10, 12 } }, line "Ask anything, or change this window", ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" } },
	})
end

-- E: the pick, B and D. With B open the chat keeps D's first line only.
local function both(): any
	return ui.row { gap = "normal", align = "end",
		frame(400, ui.column {
			style = { padding = 14, gap = 10 },
			ui.text { "I split it in four. Each helper keeps its own line; I check what they say before I call it finished.", size = "small", wrap = true },
			ui.row { align = "center", gap = "small", style = { border = "all", border_color = "border", radius = 12, background = "card", padding = { 8, 12 } },
				ui.text { "4 helpers", size = "small", weight = "semibold" }, pill { label = "1 needs you", tone = "warning" }, ui.spacer(),
				ui.icon { name = "panel-right", size = "small", tone = "accent" } },
			ui.row { align = "center", style = { border = "all", border_color = "border", radius = 14, padding = { 10, 12 } }, line "Ask anything, or change this window", ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" } },
		}),
		rows(),
	}
end

return {
	ask = "a progress board the helpers of a chat update themselves",
	width = 400,
	variants = {
		{ name = "Cards", width = 400, note = "Every step of every job in sight, as in Pi Roam. Tall: four jobs need a scroll.", body = cards() },
		{ name = "Needs you first", width = 380, note = "What waits on you is open on top, the rest two lines each. Fits a side tab; steps are a click away.", body = rows() },
		{ name = "Lanes", width = 860, note = "Time across: a silence or a slow step shows by itself. Needs the whole window.", body = lanes() },
		{ name = "In the chat", width = 500, note = "Takes the place of the helper count over the message box; no panel to open. Least detail.", body = in_chat() },
		{ name = "B with D", width = 800, note = "The pick. The chat shows D; its panel button opens B beside it, and D folds to one line.", body = both() },
	},
}
