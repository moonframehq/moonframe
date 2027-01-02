-- A factory of agents, as the film asks for it: work moves from Plan to Ship.
-- The agents, the work and the figures are examples.
local avatar = use "avatar"
local pill = use "pill"

local STATIONS = {
	{ id = "plan", title = "Plan", icon = "clipboard-list", color = "#94a3b8" },
	{ id = "build", title = "Build", icon = "hammer", color = "#f59e0b" },
	{ id = "review", title = "Review", icon = "eye", color = "#a78bfa" },
	{ id = "ship", title = "Ship", icon = "rocket", color = "#34d399" },
}
local WORK = {
	{ id = "dark", title = "Dark mode", agent = "Mika", at = "plan", steps = 6, done = 0, says = "Ready to start" },
	{ id = "import", title = "Import from CSV", agent = "Juno", at = "plan", steps = 8, done = 0, says = "Writing the plan" },
	{ id = "sync", title = "Offline sync", agent = "Otto", at = "build", steps = 9, done = 5, says = "Editing store.rs" },
	{ id = "photos", title = "Photo upload", agent = "Juno", at = "build", steps = 7, done = 2, says = "Running 214 tests" },
	{ id = "invites", title = "Team invites", agent = "Otto", at = "build", steps = 6, done = 1, says = "Writing the email" },
	{ id = "login", title = "Login fix", agent = "Remy", at = "review", steps = 4, done = 4, says = "+48 −12, tests pass" },
	{ id = "search", title = "Faster search", agent = "Mika", at = "review", steps = 5, done = 5, says = "3× faster, tests pass" },
	{ id = "emails", title = "Weekly email", agent = "Remy", at = "ship", steps = 5, done = 5, says = "Live since 9:12" },
	{ id = "launch", title = "Quicker start", agent = "Otto", at = "ship", steps = 5, done = 5, says = "Live since 8:40" },
}
local COLORS = { Mika = "#38bdf8", Juno = "#f472b6", Otto = "#fbbf24", Remy = "#4ade80" }
local WIDE = 184

local function bar(item, color)
	local wide = math.floor((WIDE - 28) * item.done / item.steps)
	return ui.row { class = "factory-track", width = WIDE - 28, height = 5,
		ui.row { class = "factory-fill", key = item.id, state = `at-{item.done}`, width = wide, height = 5,
			style = { background = color, width = wide } } }
end

local STYLES: { [string]: any } = {
	[".factory-card"] = { background = "card", radius = 12, border = "all", padding = 13, gap = 9 },
	[".factory-track"] = { background = "muted-foreground/15", radius = 3 },
	[".factory-fill"] = { radius = 3, transition = "900ms ease-out" },
	[".factory-station"] = { radius = 999, border = "all" },
	[".factory-action"] = { radius = 8, padding = { 5, 0 }, background = "accent", color = "accent-foreground", weight = "medium", size = "small" },
	[".factory-action:hover"] = { background = "accent/85" },
}
-- A bar's length is its state, so that it glides to the next one.
for done = 0, 9 do
	STYLES[`.factory-fill:at-{done}`] = { opacity = 1 }
end

return mod {
	tab = { title = "Factory", icon = "factory", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = STYLES,
	init = function(previous)
		return previous or { at = {}, done = {}, says = {}, tick = 0 }, { { to = "provider:clock", msg = { start = "factory", seconds = 3600 } } }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.clock == "factory" then
			state.tick += 1
			for index, item in WORK do
				local at = state.at[item.id] or item.at
				local done = state.done[item.id] or item.done
				if at == "build" and (state.tick + index) % 4 == 0 and done < item.steps - 1 then
					state.done[item.id] = done + 1
				end
			end
		elseif msg.approve then
			state.at[msg.approve] = "ship"
			state.says[msg.approve] = "Live just now"
		elseif msg.start then
			state.at[msg.start] = "build"
			state.done[msg.start] = 1
			state.says[msg.start] = "Reading the styles"
		end
	end,
	view = function(state)
		local lanes = { style = { gap = 14 }, align = "start" }
		local belt = { style = { gap = 14 }, align = "center" }
		local building, shipped = 0, 0
		for index, station in STATIONS do
			local cards = { width = WIDE, style = { gap = 10 } }
			local count = 0
			for _, item in WORK do
				local at = state.at[item.id] or item.at
				if at == station.id then
					count += 1
					building += if at == "build" then 1 else 0
					shipped += if at == "ship" then 1 else 0
					local now = { id = item.id, steps = item.steps, done = state.done[item.id] or item.done }
					table.insert(cards, ui.column { key = `{item.id}-{at}`, class = "factory-card", width = WIDE,
						ui.text { item.title, weight = "semibold", truncate = true },
						ui.row { align = "center", gap = "small",
							avatar { name = item.agent, size = "small", shape = "circle", color = COLORS[item.agent] },
							ui.text { state.says[item.id] or item.says, size = "small", tone = "muted", truncate = true } },
						if at ~= "plan" then bar(now, station.color) else nil,
						if at == "review" then ui.row { class = "factory-action", justify = "center", msg = { approve = item.id }, tooltip = `Approve {item.title}`, "Approve" } else nil,
						if item.id == "dark" and at == "plan" then ui.row { class = "factory-action", justify = "center", msg = { start = item.id }, tooltip = `Start {item.title}`, "Start" } else nil,
					})
				end
			end
			table.insert(lanes, ui.column(cards))
			table.insert(belt, ui.row { width = WIDE, align = "center", style = { gap = 10 },
				ui.row { class = "factory-station", width = 38, height = 38, align = "center", justify = "center",
					style = { background = `{station.color}/16`, border_color = `{station.color}/60` },
					ui.icon { station.icon, size = 18, style = { color = station.color } } },
				ui.text { station.title, size = "large", weight = "semibold" },
				ui.text { tostring(count), tone = "muted" },
				if index < #STATIONS then ui.row { grow = true, height = 2, style = { background = `{station.color}/45`, radius = 1 } } else nil })
		end
		return ui.column { grow = true, scroll = true, align = "center", style = { padding = { 34, 16 } },
			ui.column { width = 4 * WIDE + 42, style = { gap = 22 },
				ui.row { align = "center",
					ui.column { gap = "none",
						ui.text { "Factory", size = "headline", weight = "semibold" },
						ui.text { `{building} in the works, {shipped} shipped today`, tone = "muted" } },
					ui.spacer(),
					pill { label = "4 agents at work", icon = "bot", tone = "success", size = "normal" } },
				ui.row(belt),
				ui.row(lanes) },
		}
	end,
}
