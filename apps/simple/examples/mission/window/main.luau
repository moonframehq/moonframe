-- Every agent at work, made up: what each is doing, what it costs, and who
-- started whom. 1: a screen for each. 2: the map too.
local STEP = 2

local icon_button = use "icon-button"
local segmented = use "segmented"

local AGENTS = {
	{ id = "otto", name = "Otto", on = "Offline sync", with = "Claude Code", color = "#fbbf24", minutes = 42, cost = 3.18, icon = "refresh-cw",
		log = { "read src/store.rs", "edit src/store.rs +31 −8", "cargo check", "ok in 4.1s", "edit src/queue.rs +12 −2", "cargo test sync", "38 passed" } },
	{ id = "juno", name = "Juno", on = "Photo upload", with = "Codex", color = "#f472b6", minutes = 17, cost = 1.04, icon = "image",
		log = { "npm test", "214 passed, 1 failed", "read upload.ts", "edit upload.ts +6 −3", "npm test upload", "12 passed", "npm test" } },
	{ id = "mika", name = "Mika", on = "Dark mode", with = "Claude Code", color = "#38bdf8", minutes = 6, cost = 0.37, icon = "moon",
		log = { "read theme.css", "grep -r '#fff' src", "61 matches", "edit theme.css +44 −9", "edit button.css +8 −8", "edit card.css +5 −5", "open preview" } },
	{ id = "remy", name = "Remy", on = "Weekly email", with = "OpenCode", color = "#4ade80", minutes = 28, cost = 0.92, icon = "mail",
		log = { "read digest.py", "edit digest.py +19 −4", "pytest digest", "9 passed", "send test to myself", "looks right", "write notes.md" } },
	{ id = "vera", name = "Vera", on = "Security check", with = "Codex", color = "#a78bfa", minutes = 51, cost = 4.6, icon = "shield",
		log = { "audit packages", "0 critical, 2 low", "read session.rs", "read cookies.rs", "note: token never expires", "read login.rs", "write report.md" } },
	{ id = "pico", name = "Pico", on = "Slow start", with = "Pi", color = "#fb7185", minutes = 12, cost = 0.21, icon = "gauge",
		log = { "trace launch", "820 ms", "read main.rs", "edit main.rs +9 −14", "trace launch", "410 ms", "edit fonts.rs +3 −1" } },
}
local PER_ROW, LINES, BARS = 3, 4, 24

local WIDE, HIGH = 740, 530
local NODES = {
	{ id = "you", x = 56, y = 262, r = 32, name = "You", on = "Version 2", icon = "user", color = "#94a3b8" },
	{ id = "lead", x = 232, y = 262, r = 38, name = "Lead", on = "Splits the work", icon = "git-fork", color = "#818cf8" },
	{ id = "otto", x = 448, y = 66, r = 28, name = "Otto", on = "Offline sync", icon = "refresh-cw", color = "#fbbf24" },
	{ id = "mika", x = 448, y = 196, r = 28, name = "Mika", on = "Dark mode", icon = "moon", color = "#38bdf8" },
	{ id = "juno", x = 448, y = 326, r = 28, name = "Juno", on = "Photo upload", icon = "image", color = "#f472b6" },
	{ id = "vera", x = 448, y = 456, r = 28, name = "Vera", on = "Security check", icon = "shield", color = "#a78bfa" },
	{ id = "tester", x = 664, y = 66, r = 22, name = "Tester", on = "38 tests", icon = "flask-conical", color = "#fbbf24" },
	{ id = "looker", x = 664, y = 196, r = 22, name = "Looker", on = "12 screenshots", icon = "camera", color = "#38bdf8" },
	{ id = "fixer", x = 664, y = 326, r = 22, name = "Fixer", on = "1 failed test", icon = "wrench", color = "#f472b6" },
	{ id = "reader", x = 664, y = 456, r = 22, name = "Reader", on = "61 files", icon = "book-open", color = "#a78bfa" },
}
local LINKS = {
	{ "you", "lead" }, { "lead", "otto" }, { "lead", "mika" }, { "lead", "juno" }, { "lead", "vera" },
	{ "otto", "tester" }, { "mika", "looker" }, { "juno", "fixer" }, { "vera", "reader" },
}
-- What was said, in order: from, to and the words.
local SAID = {
	{ "tester", "otto", "all 38 pass" },
	{ "otto", "lead", "sync is ready to review" },
	{ "juno", "fixer", "one upload test fails" },
	{ "lead", "mika", "start with the buttons" },
	{ "reader", "vera", "a token never expires" },
	{ "lead", "you", "approve the login fix?" },
}

local BY_ID = {}
for _, node in NODES do
	BY_ID[node.id] = node
end

local function money(value: number): string
	return string.format("$%.2f", value)
end

local function screen(index, agent, open)
	local lines: { any } = { gap = "none" }
	for at = if open then 1 else #agent.log - LINES + 1, #agent.log do
		local last = at == #agent.log
		table.insert(lines, ui.text { agent.log[at], class = "mission-line", truncate = true,
			style = { color = if last then agent.color else "#c9d1d9", opacity = if last or open then 1 else 1 - (#agent.log - at) * 0.2 } })
	end
	local bars: { any } = { height = 24, align = "end", style = { gap = 3 } }
	for n = 1, BARS do
		local wave = 0.5 + 0.5 * math.sin(n * 0.9 + index * 1.7) * math.cos(n * 0.37)
		table.insert(bars, ui.row { grow = true, height = 3 + math.floor(21 * wave), style = { background = `{agent.color}/{28 + n * 3}`, radius = 2 } })
	end
	return ui.column { key = agent.id, class = "mission-screen", grow = true, width = 0, msg = { open = agent.id },
		style = { border_color = `{agent.color}/{if open then 100 else 45}` },
		ui.row { align = "center", gap = "normal",
			ui.row { width = 30, height = 30, shrink = false, align = "center", justify = "center", style = { background = `{agent.color}/18`, radius = 9 },
				ui.icon { agent.icon, size = 16, style = { color = agent.color } } },
			ui.column { gap = "none", grow = true, width = 0,
				ui.text { agent.on, weight = "semibold", truncate = true, style = { color = "#ffffff" } },
				ui.text { `{agent.name} · {agent.with}`, class = "mission-quiet", truncate = true } } },
		ui.column(lines),
		ui.row(bars),
		ui.row { ui.text { `{agent.minutes} min`, class = "mission-quiet" }, ui.spacer(),
			ui.text { money(agent.cost), weight = "semibold", style = { color = "#ffffff" } } } }
end

local function screens(state)
	local rows: { any } = { class = "mission-rows" }
	for first = 1, #AGENTS, PER_ROW do
		local row: { any } = { class = "mission-rows", align = "stretch" }
		for index = first, first + PER_ROW - 1 do
			local agent = AGENTS[index]
			table.insert(row, screen(index, agent, state.open == agent.id))
		end
		table.insert(rows, ui.row(row))
	end
	return ui.column(rows)
end

local function curve(from, to)
	local points = {}
	local left, right = from.x + from.r + 6, to.x - to.r - 6
	for step = 0, 24 do
		local along = step / 24
		table.insert(points, left + (right - left) * along)
		table.insert(points, from.y + (to.y - from.y) * along * along * (3 - 2 * along))
	end
	return points
end

local function map(state)
	local said = SAID[state.said]
	local paths = {}
	for _, link in LINKS do
		local to = BY_ID[link[2]]
		local lit = table.find(said, link[1]) ~= nil and table.find(said, link[2]) ~= nil
		table.insert(paths, { points = curve(BY_ID[link[1]], to), stroke = if lit then 4 else 2, color = if lit then to.color else `{to.color}40`, dashed = not lit })
	end
	local drawn: { any } = { width = WIDE, height = HIGH, shrink = false, ui.paths { paths = paths, width = WIDE, height = HIGH } }
	for _, node in NODES do
		local lit = said[1] == node.id or said[2] == node.id
		table.insert(drawn, ui.row { class = "mission-node", float = { left = node.x - node.r, top = node.y - node.r }, width = node.r * 2, height = node.r * 2,
			align = "center", justify = "center", style = { background = `{node.color}/{if lit then 34 else 14}`, border_color = `{node.color}/{if lit then 100 else 55}` },
			ui.icon { node.icon, size = math.floor(node.r * 0.72), style = { color = node.color } } })
		table.insert(drawn, ui.column { float = { left = node.x - 56, top = node.y + node.r + 4 }, width = 112, align = "center", gap = "none",
			ui.text { node.name, weight = "semibold" },
			ui.text { node.on, size = "small", tone = "muted" } })
	end
	return ui.column { gap = "normal",
		-- In the middle of a wide pane; from its left edge, to scroll, in a
		-- narrow one.
		ui.row { key = "map", shrink = false, scroll = "x", gap = "none", ui.spacer(), ui.column(drawn), ui.spacer() },
		ui.row { align = "center", justify = "center", gap = "small",
			icon_button { icon = "chevron-left", tooltip = "The message before", disabled = state.said == 1, msg = { said = state.said - 1 } },
			ui.row { class = "mission-said", grow = true, width = 0, max_width = 330, align = "center", justify = "center", gap = "small",
				ui.icon { "message-circle", size = 16, style = { color = BY_ID[said[1]].color } },
				ui.text { `{BY_ID[said[1]].name} to {if said[2] == "you" then "you" else BY_ID[said[2]].name}: {said[3]}`, truncate = true } },
			icon_button { icon = "chevron-right", tooltip = "The next message", disabled = state.said == #SAID, msg = { said = state.said + 1 } } } }
end

return mod {
	tab = { title = "Mission control", icon = "radar", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".mission"] = { padding = { 28, 24 }, gap = 20 },
		[".mission-rows"] = { gap = 14 },
		-- A screen is dark in both looks, as a terminal is.
		[".mission-screen"] = { background = "#0b0d10", radius = 14, border = "all", padding = 14, gap = 10 },
		[".mission-line"] = { font = "mono", size = 11, line_height = 1.7 },
		[".mission-quiet"] = { size = "small", color = "#8b949e" },
		[".mission-node"] = { radius = 999, border = "all" },
		[".mission-said"] = { radius = 999, padding = { 8, 16 }, border = "all", background = "card" },
	},
	init = function(previous)
		return previous or { view = "screens", said = 1 }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.view then
			state.view = msg.view
		elseif msg.open then
			state.open = if state.open == msg.open then nil else msg.open
		elseif msg.said then
			state.said = math.clamp(msg.said, 1, #SAID)
		end
	end,
	view = function(state)
		local total = 0
		for _, agent in AGENTS do
			total += agent.cost
		end
		return ui.column { class = "mission", grow = true, scroll = true,
			ui.row { align = "center", gap = "large",
				ui.column { grow = true, gap = "none",
					ui.text { `{#AGENTS} agents at work`, size = "headline", weight = "semibold" },
					ui.text { `{money(total)} today`, tone = "muted" } },
				STEP == 2 and segmented { small = true, event = "view", selected = state.view, options = { { id = "screens", label = "Screens" }, { id = "map", label = "Map" } } } },
			if state.view == "map" then map(state) else screens(state),
		}
	end,
}
