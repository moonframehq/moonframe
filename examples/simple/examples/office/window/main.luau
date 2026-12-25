-- An office for the agents that work on Crumb, a made-up recipe app: what
-- waits on you, how the goals go, who works on what, and where it all runs.
-- 1: what to decide, the goals and the work. 2: the map too.
local STEP = 2

local activity_timeline = use "activity-timeline"
local answer_row = use "answer-row"
local chips = use "chips"
local cluster_map = use "cluster-map"
local decision_card = use "decision-card"
local goal_row = use "goal-row"
local side_nav = use "side-nav"
local system_map = use "system-map"

-- Every figure here is an example. What is answered is kept by these ids.
local ASKED = {
	{
		id = "photos", from = "Support", age = "12 min ago", question = "Pay for more photo storage?",
		why = "It is 91% full, and people add about 2% a week. The next size is $18 a month more.",
		after = "It is switched tonight. Nobody has to sign in again.",
	},
	{
		id = "reply", from = "Growth", age = "1 h ago", question = "Answer the magazine that wants an interview?",
		why = "They ask for twenty minutes next week, about cooking with what is left in the fridge.",
		after = "Growth writes back with two times you are free.",
	},
}
local ANSWERED = {
	{ id = "old", question = "Stop selling the yearly plan until the price is right", answer = "Yes", age = "44 min ago", result = "Off since 10:20. Twelve people had it open; three took the monthly plan instead. Nobody wrote in." },
	{ id = "beta", question = "Let the beta group try the shopping list", answer = "Yes: the first fifty", age = "Yesterday", result = "Fifty have it. Thirty-one made a list, and two found the same bug." },
}

local GOALS = {
	{ title = "Get Crumb into kitchens", goals = {
		{ id = "app", title = "People cook with it", detail = "1 of 3 finish lines", status = "Slipping", tone = "warning", value = "410", of = "of 1,000", progress = 0.41, measure = "Cooked twice in the last week", note = "Further away than last time", effort = { 40, 34, 30 }, effort_note = "52 hours, 25% of all", who = "Nobody working", ask = "1 for you" },
		{ id = "growth", title = "Be easy to find", detail = "0 of 2 finish lines", status = "On track", value = "18%", of = "of 30%", progress = 0.6, measure = "New people who came from a search", note = "First reading", effort = { 0, 26, 20 }, effort_note = "20 hours, 10% of all", who = "1 working now", ask = "1 for you" },
	} },
	{ title = "Be the calmest recipe app", goals = {
		{ id = "speed", title = "Opens at once", detail = "3 of 4 finish lines", status = "On track", value = "0.8 s", of = "aim 0.5 s", measure = "From a tap to the recipe, on an old phone", note = "Was 1.4 s a month ago", effort = { 18, 40, 37 }, effort_note = "96 hours, 46% of all", who = "2 working now" },
		{ id = "support", title = "Nobody waits for help", detail = "1 of 2 finish lines", status = "On track", value = "3 h", of = "aim 1 h", measure = "Until a person has an answer", effort = { 12, 14, 22 }, effort_note = "41 hours, 20% of all", who = "Nobody working" },
	} },
}

-- What was worked on, by goal: how many pieces, and what goes on now.
local WORK = {
	{ id = "app", label = "People cook with it", color = "#e8747c", count = 34, names = { "Shopping list", "Bigger steps", "Timer sounds" } },
	{ id = "growth", label = "Be easy to find", color = "#e8b445", count = 22, names = { "Recipe pages", "Seasonal lists" }, live = { [1] = true } },
	{ id = "speed", label = "Opens at once", color = "#5fb4ee", count = 58, names = { "Smaller pictures", "Load the first step first", "Old phones" }, live = { [1] = true, [2] = true } },
	{ id = "support", label = "Nobody waits for help", color = "#62c896", count = 27, names = { "Lost sign-ins", "Answers to common questions" } },
}
local HOURS = 48
local LABELS = { { index = 7, text = "6 AM" }, { index = 13, text = "Noon" }, { index = 19, text = "6 PM" }, { index = 25, text = "Thu", strong = true }, { index = 31, text = "6 AM" }, { index = 37, text = "Noon" }, { index = 43, text = "6 PM" } }

local PIECES, SERIES, BUCKETS = {}, {}, {}
for hour = 1, HOURS do
	BUCKETS[hour] = { values = {} }
end
for g, work in WORK do
	SERIES[g] = { name = work.label, color = work.color }
	PIECES[g] = {}
	for hour = 1, HOURS do
		BUCKETS[hour].values[g] = 0
	end
	for n = 1, work.count do
		-- Spread over the two days, in sizes that vary, the same each time.
		local seed = (n * 37 + g * 101) % 97
		local live = work.live ~= nil and work.live[n] == true
		local size = if live then 9 else 1 + (seed * seed) % 11
		local ended = if live then HOURS else 2 + (seed * 13 + n * 7) % (HOURS - 3)
		PIECES[g][n] = { id = `{work.id}-{n}`, label = work.names[n] or `Task {n}`, size = size, ended = ended, live = live }
		for hour = math.max(1, ended - math.ceil(size / 4)), ended do
			BUCKETS[hour].values[g] += size / 4
		end
	end
end
local TIES = {
	{ from = "speed", to = "app", weight = 0.9 }, { from = "speed-1", to = "growth-1", weight = 0.6 },
	{ from = "support-1", to = "app-1", weight = 0.4 }, { from = "growth", to = "app-2", weight = 0.3 }, { from = "speed-2", to = "support", weight = 0.2 },
}

local PLACES = {
	{ id = "laptop", title = "Laptop", note = "23 GB free", column = 0, sections = { { items = {
		{ id = "agents", title = "Agents", detail = "3 working", tone = "success", points = { 2, 3, 3, 1, 2, 4, 3, 5, 2, 3, 3 } },
		{ id = "you", title = "You, in the office", detail = "Tells agents your answers", icon = "user" },
		{ id = "checks", title = "Regular checks", detail = "Every hour" },
		{ id = "files", title = "Working files", detail = "Saved just now", store = true },
	} } } },
	{ id = "server", title = "Home server", note = "26% busy", column = 0, sections = { { items = {
		{ id = "load", title = "Load", detail = "33% of its CPU", wide = true, points = { 3, 4, 3, 5, 4, 6, 3, 4, 5, 4, 3, 5, 6, 4, 3, 4 } },
		{ id = "runner", title = "Test runner", detail = "Running the tests", tone = "success" },
		{ id = "backup", title = "Backups", detail = "Last one 9 days ago", tone = "warning", store = true },
	} } } },
	{ id = "github", title = "GitHub", column = 1, sections = {
		{ title = "How we work", items = {
			{ id = "plans", title = "Plans", detail = "12 open", store = true, icon = "file-text" },
			{ id = "questions", title = "Questions for you", detail = "2 waiting", store = true, icon = "file-text" },
		} },
		{ title = "The app", items = {
			{ id = "code", title = "Code", detail = "Changed 8 min ago", store = true, icon = "git-branch" },
			{ id = "tests", title = "Full tests", detail = "Last run passed", tone = "success" },
			{ id = "releases", title = "Releases", detail = "Live for 22 h" },
		} },
	} },
	{ id = "outside", title = "Outside services", column = 1, sections = { { items = {
		{ id = "pay", title = "Payments", detail = "Working" },
		{ id = "errors", title = "Error reports", detail = "Sorted 1 h ago", store = true },
	} } } },
	{ id = "cloud", title = "Cloud", column = 2, sections = {
		{ title = "What people use", items = {
			{ id = "site", title = "crumb.example", detail = "Answers in 80 ms", tone = "success", wide = true, points = { 5, 5, 6, 5, 7, 6, 5, 6, 8, 6, 5, 5, 6 } },
			{ id = "east", title = "East", detail = "Fine" },
			{ id = "west", title = "West", detail = "Works harder than it should", tone = "warning" },
		} },
		{ title = "What it keeps", items = {
			{ id = "recipes", title = "Recipes", detail = "Read just now", store = true },
			{ id = "pictures", title = "Pictures", detail = "91% full", tone = "warning", store = true },
		} },
	} },
}
local LINES = {
	{ from = "agents", to = "code", kind = "main", note = "Gets code from the agents" },
	{ from = "agents", to = "files", note = "Written by the agents" },
	{ from = "agents", to = "plans", note = "Kept current by the agents" },
	{ from = "agents", to = "questions", kind = "dotted", note = "Asked by the agents" },
	{ from = "questions", to = "you", kind = "dotted", note = "Answers them" },
	{ from = "you", to = "agents", kind = "dotted", note = "Tells agents your answers" },
	{ from = "checks", to = "agents", kind = "dashed", note = "Wakes the agents" },
	{ from = "code", to = "tests", kind = "main", note = "Tries each change" },
	{ from = "code", to = "releases", kind = "main", note = "Made from the code" },
	{ from = "tests", to = "runner", kind = "dotted", note = "Runs them" },
	{ from = "releases", to = "site", kind = "main", note = "Put live by a release" },
	{ from = "site", to = "recipes", note = "Read by the site" },
	{ from = "site", to = "pay", kind = "dotted", note = "Asked at checkout" },
	{ from = "west", to = "errors", kind = "dashed", note = "Hears what fails" },
	{ from = "errors", to = "agents", kind = "dashed", note = "Sent to the agents" },
	{ from = "recipes", to = "backup", note = "Copied each night" },
}
local LOOPS = {
	{ id = "live", label = "Going live", items = { "agents", "code", "tests", "releases", "site" } },
	{ id = "trouble", label = "Errors", items = { "west", "errors", "agents", "code" } },
	{ id = "ask", label = "Questions for you", items = { "agents", "questions", "you" } },
}

local function page(title, about, ...)
	return ui.column { grow = true, scroll = true, measure = { measured = true }, align = "center", style = { padding = { 32, 28 } },
		ui.column { max_width = 820, self_align = "stretch", style = { gap = 22 },
			ui.column { gap = "small", ui.text { title, size = "headline", weight = "semibold" }, ui.text { about, tone = "muted" } },
			...,
		},
	}
end

local function waiting(state)
	local open = {}
	for _, asked in ASKED do
		if not state.answers[asked.id] then
			table.insert(open, asked)
		end
	end
	return open
end

local function decide(state)
	local open, cards, rows = waiting(state), {}, {}
	for _, asked in open do
		table.insert(cards, decision_card {
			id = asked.id, question = asked.question, from = asked.from, age = asked.age, why = asked.why, after = asked.after,
			note = state.notes[asked.id], change = { note = asked.id },
		})
	end
	for _, asked in ASKED do
		local answer = state.answers[asked.id]
		if answer then
			local note = state.notes[asked.id] or ""
			table.insert(rows, answer_row {
				question = asked.question, answer = (if answer == "yes" then "Yes" else "No") .. (if note ~= "" then `: {note}` else ""),
				result = `With {asked.from}, no result yet`, age = "Just now", undo = { back = asked.id },
			})
		end
	end
	for _, done in ANSWERED do
		table.insert(rows, answer_row { question = done.question, answer = done.answer, result = done.result, age = done.age })
	end
	return page(
		if #open == 0 then "Nothing to decide" elseif #open == 1 then "1 thing to decide" else `{#open} things to decide`,
		if #open == 0 then "New ones show up here, and as a count at the left." else "Each waits for you. Everything else goes on.",
		ui.column { style = { gap = 14 }, table.unpack(cards) },
		ui.column { gap = "none", ui.text { "Your answers", weight = "semibold" }, table.unpack(rows) }
	)
end

local function goals(state)
	local sections = {}
	for _, section in GOALS do
		local rows = {}
		for _, goal in section.goals do
			table.insert(rows, goal_row {
				-- The page has 28 of padding at each side.
				narrow = (state.width or 1000) - 56 < 720,
				title = goal.title, detail = goal.detail, status = goal.status, tone = goal.tone, value = goal.value, of = goal.of,
				progress = goal.progress, measure = goal.measure, note = goal.note, effort = goal.effort, effort_note = goal.effort_note,
				who = goal.who, ask = goal.ask, ask_msg = { page = "decide" },
			})
		end
		table.insert(sections, ui.column { gap = "none",
			ui.row { style = { padding = { bottom = 8 }, border = "bottom", border_color = "border" }, ui.text { section.title, size = "large", weight = "semibold" } },
			table.unpack(rows),
		})
	end
	return page("Goals", "5 of 11 finish lines met. 209 agent hours in the last 7 days.", table.unpack(sections))
end

local function activity(state)
	local at = state.at or HOURS
	local groups, rows = {}, {}
	for g, work in WORK do
		local bubbles, busy = {}, 0
		for n, piece in PIECES[g] do
			local since = at - piece.ended
			local live = since <= 0 and since > -math.ceil(piece.size / 4) - 1
			busy += if live then 1 else 0
			-- All are there at any time, so the map holds still as time moves.
			bubbles[n] = { id = piece.id, label = piece.label, size = piece.size, live = live, heat = if since < 0 then 0 else math.max(0.1, 1 - since / 16) }
			if live and #rows < 8 then
				table.insert(rows, ui.row { gap = "normal", align = "start", msg = { pick = piece.id }, style = { padding = { 6, 0 } },
					ui.row { width = 8, height = 8, shrink = false, style = { background = work.color, radius = 999, margin = { top = 6 } } },
					ui.column { gap = "none", grow = true, width = 0, ui.text { piece.label, truncate = true }, ui.text { work.label, size = "small", tone = "muted", truncate = true } },
				})
			end
		end
		groups[g] = { id = work.id, label = work.label, color = work.color, note = if busy > 0 then tostring(busy) else nil, bubbles = bubbles }
	end
	return ui.column { grow = true, gap = "none",
		ui.row { grow = true, gap = "none",
			cluster_map { id = "work", groups = groups, links = TIES, selected = state.piece, event = "pick" },
			ui.column { width = 200, shrink = false, scroll = true, gap = "none", style = { padding = 16, border = "left", border_color = "border" },
				ui.text { if at == HOURS then "Working now" else "Working then", size = "small", weight = "semibold", tone = "muted" },
				#rows == 0 and ui.text { "Nobody", tone = "muted" },
				table.unpack(rows),
			},
		},
		ui.row { shrink = false, style = { border = "top", border_color = "border" },
			ui.column { grow = true, activity_timeline { id = "hours", series = SERIES, buckets = BUCKETS, labels = LABELS, at = state.at } },
		},
	}
end

local function map(state)
	local loop = nil
	for _, each in LOOPS do
		loop = if each.id == state.part then each.id else loop
	end
	return ui.column { grow = true, gap = "none",
		ui.column { shrink = false, style = { padding = { 24, 28, 16, 28 }, gap = 12, border = "bottom", border_color = "border" },
			ui.row { align = "center", gap = "large", wrap = true,
				ui.text { "3 things need a look", size = "title", weight = "semibold" },
				ui.text { "Pictures are 91% full, West works too hard, backups are late", tone = "warning" },
			},
			ui.row { align = "center", gap = "normal", ui.text { "Follow", tone = "muted" }, chips { chips = LOOPS, selected = { loop }, event = "part" } },
		},
		system_map { id = "system", places = PLACES, links = LINES, loops = LOOPS, selected = state.part, event = "part", legend = { main = "Code", line = "Data", dashed = "Signals", dotted = "Requests" } },
	}
end

return mod {
	tab = { title = "Crumb office", icon = "building-2", props = { app = true, chat = "right", width = 340 } },
	agents = true,
	styles = { [".side-nav:full"] = { width = 176 } },
	init = function(previous)
		local state = previous or {}
		state.answers = state.answers or {}
		state.notes = state.notes or {}
		state.page = state.page or "activity"
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.measured then
			state.width = msg.width
		elseif msg.page then
			state.page = msg.page
		elseif msg.answer then
			state.answers[msg.decision] = msg.answer
		elseif msg.back then
			state.answers[msg.back] = nil
		elseif msg.note then
			state.notes[msg.note] = msg.value
		elseif msg.pick then
			state.piece = if state.piece == msg.pick then nil else msg.pick
		elseif msg.part then
			state.part = if state.part == msg.part then nil else msg.part
		elseif msg.at then
			-- The last hour is now, and stays now.
			state.at = if msg.at < HOURS then msg.at else nil
		end
	end,
	view = function(state)
		local open = #waiting(state)
		local shown = if state.page == "decide" then decide(state) elseif state.page == "goals" then goals(state) elseif state.page == "map" then map(state) else activity(state)
		return ui.row { grow = true, gap = "none",
			side_nav {
				selected = state.page, event = "page",
				header = ui.column { gap = "none", style = { padding = { 14, 16, 6, 16 } }, ui.text { "Crumb", weight = "semibold" }, ui.text { "Example figures", size = "small", tone = "muted" } },
				sections = {
					{ items = { { id = "decide", icon = "circle-help", label = "Decide", count = if open > 0 then open else nil }, { id = "goals", icon = "target", label = "Goals" } } },
					{ items = { { id = "activity", icon = "orbit", label = "Activity" }, if STEP == 2 then { id = "map", icon = "waypoints", label = "Map" } else nil } },
				},
			},
			ui.column { grow = true, width = 0, gap = "none", shown },
		}
	end,
}
