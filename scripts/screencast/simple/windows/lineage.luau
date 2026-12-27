-- The same agents as a map: who started whom, and what they pass on. The
-- agents and what they say are examples.
local W, H = 800, 560
local NODES = {
	you = { x = 66, y = 280, name = "You", on = "Ship version 2", icon = "user", color = "#e5e7eb", r = 34 },
	lead = { x = 262, y = 280, name = "Lead", on = "Splits the work", icon = "git-fork", color = "#818cf8", r = 40 },
	otto = { x = 486, y = 82, name = "Otto", on = "Offline sync", icon = "refresh-cw", color = "#fbbf24", r = 30 },
	mika = { x = 486, y = 214, name = "Mika", on = "Dark mode", icon = "moon", color = "#38bdf8", r = 30 },
	juno = { x = 486, y = 346, name = "Juno", on = "Photo upload", icon = "image", color = "#f472b6", r = 30 },
	vera = { x = 486, y = 478, name = "Vera", on = "Security check", icon = "shield", color = "#a78bfa", r = 30 },
	tests = { x = 706, y = 82, name = "Tester", on = "38 tests", icon = "flask-conical", color = "#fbbf24", r = 22 },
	shots = { x = 706, y = 214, name = "Looker", on = "12 screenshots", icon = "camera", color = "#38bdf8", r = 22 },
	fix = { x = 706, y = 346, name = "Fixer", on = "1 failed test", icon = "wrench", color = "#f472b6", r = 22 },
	read = { x = 706, y = 478, name = "Reader", on = "61 files", icon = "book-open", color = "#a78bfa", r = 22 },
}
local ORDER = { "you", "lead", "otto", "mika", "juno", "vera", "tests", "shots", "fix", "read" }
local LINKS = {
	{ "you", "lead" }, { "lead", "otto" }, { "lead", "mika" }, { "lead", "juno" }, { "lead", "vera" },
	{ "otto", "tests" }, { "mika", "shots" }, { "juno", "fix" }, { "vera", "read" },
}
local SAID = {
	{ 6, "Tester to Otto: all 38 pass" }, { 2, "Otto to Lead: sync is ready to review" }, { 8, "Juno to Fixer: one upload test fails" },
	{ 3, "Lead to Mika: start with the buttons" }, { 9, "Reader to Vera: a token never expires" }, { 1, "Lead to you: approve the login fix?" },
}

local function curve(from, to)
	local points = {}
	local x1, x2 = from.x + from.r + 6, to.x - to.r - 6
	for step = 0, 24 do
		local t = step / 24
		local ease = t * t * (3 - 2 * t)
		table.insert(points, x1 + (x2 - x1) * t)
		table.insert(points, from.y + (to.y - from.y) * ease)
	end
	return points
end

return mod {
	tab = { title = "Mission control", icon = "network", props = { chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".lineage-node"] = { radius = 999, border = "all" },
		[".lineage-said"] = { radius = 999, padding = { 9, 18 }, border = "all", background = "card" },
	},
	init = function(previous)
		return { tick = if previous then previous.tick or 0 else 0 }, { { to = "provider:clock", msg = { start = "mission", seconds = 3600 } } }
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.clock == "mission" then
			state.tick += 1
		end
	end,
	view = function(state)
		local said = SAID[state.tick // 2 % #SAID + 1]
		local paths = {}
		for index, link in LINKS do
			local from, to = NODES[link[1]], NODES[link[2]]
			local lit = index == said[1]
			table.insert(paths, { points = curve(from, to), stroke = if lit then 4 else 2, color = if lit then to.color else `{to.color}40`, dashed = not lit })
		end
		local map = { width = W, height = H, ui.paths { paths = paths, width = W, height = H } }
		local live = LINKS[said[1]]
		for _, id in ORDER do
			local node = NODES[id]
			local lit = live[1] == id or live[2] == id
			table.insert(map, ui.row { class = "lineage-node", float = { left = node.x - node.r, top = node.y - node.r }, width = node.r * 2, height = node.r * 2,
				align = "center", justify = "center",
				style = { background = `{node.color}/{if lit then 34 else 14}`, border_color = `{node.color}/{if lit then 100 else 55}` },
				ui.icon { node.icon, size = math.floor(node.r * 0.72), style = { color = node.color } } })
			table.insert(map, ui.column { float = { left = node.x - 70, top = node.y + node.r + 5 }, width = 140, align = "center", gap = "none",
				ui.text { node.name, weight = "semibold" },
				ui.text { node.on, size = "small", tone = "muted" } })
		end
		return ui.column { grow = true, scroll = true, align = "center", justify = "center", style = { padding = { 24, 8 }, gap = 14 },
			ui.column(map),
			ui.row { width = W, justify = "center", ui.row { key = `said-{said[1]}`, class = "lineage-said", hug = true, align = "center", gap = "small",
				ui.icon { "message-circle", size = 16, style = { color = NODES[live[2]].color } }, ui.text { said[2] } } },
		}
	end,
}
