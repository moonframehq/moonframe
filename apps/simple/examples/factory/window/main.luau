-- A factory of coding agents, made up: what is planned, built, reviewed and
-- shipped, and who works on it. 1: to follow. 2: to approve and start from too.
local STEP = 2

local avatar = use "avatar"
local pill = use "pill"

local STATIONS = {
	{ id = "plan", title = "Plan", icon = "clipboard-list", color = "#94a3b8" },
	{ id = "build", title = "Build", icon = "hammer", color = "#f59e0b" },
	{ id = "review", title = "Review", icon = "eye", color = "#a78bfa" },
	{ id = "ship", title = "Ship", icon = "rocket", color = "#34d399" },
}
-- What a button takes a piece of work to, what it is called, and what the
-- agent says then.
local NEXT = {
	plan = { to = "build", label = "Start", says = "Reading the code" },
	review = { to = "ship", label = "Approve", says = "Live just now" },
}
local WORK = {
	{ id = "dark", title = "Dark mode", agent = "Mika", at = "plan", done = 0, says = "Ready to start" },
	{ id = "import", title = "Import from CSV", agent = "Juno", at = "plan", done = 0, says = "Ready to start" },
	{ id = "sync", title = "Offline sync", agent = "Otto", at = "build", done = 0.6, says = "Editing store.rs" },
	{ id = "photos", title = "Photo upload", agent = "Juno", at = "build", done = 0.3, says = "Running 214 tests" },
	{ id = "invites", title = "Team invites", agent = "Otto", at = "build", done = 0.15, says = "Writing the email" },
	{ id = "login", title = "Login fix", agent = "Remy", at = "review", done = 1, says = "+48 −12, tests pass" },
	{ id = "search", title = "Faster search", agent = "Mika", at = "review", done = 1, says = "3× faster, tests pass" },
	{ id = "emails", title = "Weekly email", agent = "Remy", at = "ship", done = 1, says = "Live since 9:12" },
	{ id = "launch", title = "Quicker start", agent = "Otto", at = "ship", done = 1, says = "Live since 8:40" },
}
local COLORS = { Mika = "#38bdf8", Juno = "#f472b6", Otto = "#fbbf24", Remy = "#4ade80" }

local function card(item, at, moved, color)
	local go = if STEP == 2 then NEXT[at] else nil
	return ui.column { key = item.id, class = "factory-card",
		ui.text { item.title, weight = "semibold", truncate = true },
		ui.row { align = "center", gap = "small",
			avatar { name = item.agent, size = "small", shape = "circle", color = COLORS[item.agent] },
			ui.text { if moved then moved.says else item.says, size = "small", tone = "muted", truncate = true } },
		at ~= "plan" and ui.row { class = "factory-track", height = 5,
			ui.row { class = "factory-fill", style = { background = color }, area = { left = 0, top = 0, width = if moved and at == "build" then 0.1 else item.done, height = 1 } } },
		go and ui.button { go.label, small = true, variant = "primary", msg = { move = item.id, from = at }, tooltip = `{go.label} {item.title}` },
	}
end

return mod {
	tab = { title = "Factory", icon = "factory", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".factory"] = { padding = { 28, 24 }, gap = 22 },
		[".factory-lanes"] = { gap = 14 },
		[".factory-lane"] = { gap = 10 },
		[".factory-card"] = { background = "card", radius = 12, border = "all", padding = 13, gap = 9 },
		[".factory-track"] = { background = "muted-foreground/15", radius = 3, clip = true },
		[".factory-fill"] = { radius = 3 },
		[".factory-station"] = { radius = 999, border = "all" },
	},
	init = function(previous)
		return previous or { moved = {} }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		local go = NEXT[msg.from]
		if msg.move and go then
			state.moved[msg.move] = { at = go.to, says = go.says }
		end
	end,
	view = function(state)
		local lanes: { any } = { class = "factory-lanes", align = "start" }
		local count = {}
		for index, station in STATIONS do
			local cards: { any } = {}
			for _, item in WORK do
				local moved = state.moved[item.id]
				local at = if moved then moved.at else item.at
				if at == station.id then
					table.insert(cards, card(item, at, moved, station.color))
				end
			end
			count[station.id] = #cards
			table.insert(lanes, ui.column { class = "factory-lane", grow = true, width = 0,
				ui.row { align = "center", gap = "normal",
					ui.row { class = "factory-station", width = 38, height = 38, shrink = false, align = "center", justify = "center",
						style = { background = `{station.color}/16`, border_color = `{station.color}/60` },
						ui.icon { station.icon, size = 18, style = { color = station.color } } },
					ui.text { station.title, size = "large", weight = "semibold" },
					ui.text { tostring(#cards), tone = "muted" },
					index < #STATIONS and ui.row { grow = true, height = 2, style = { background = `{station.color}/45` } } },
				table.unpack(cards) })
		end
		return ui.column { class = "factory", grow = true, scroll = true,
			ui.row { align = "center",
				ui.column { grow = true, gap = "none",
					ui.text { "Factory", size = "headline", weight = "semibold" },
					ui.text { `{count.build} in the works, {count.ship} shipped today`, tone = "muted" } },
				pill { label = "4 agents at work", icon = "bot", tone = "success", size = "normal" } },
			ui.row(lanes),
		}
	end,
}
