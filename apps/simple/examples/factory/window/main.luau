-- A factory of coding agents, made up: what is planned, built, reviewed and
-- shipped, and who works on it. 1: to follow. 2: to approve and start from
-- too. 3: to watch a day of it go by.
local STEP = 3

local STATIONS = {
	{ id = "plan", title = "Plan", icon = "clipboard-list", color = "#94a3b8" },
	{ id = "build", title = "Build", icon = "hammer", color = "#f59e0b" },
	{ id = "review", title = "Review", icon = "eye", color = "#a78bfa" },
	{ id = "ship", title = "Ship", icon = "rocket", color = "#34d399" },
}
-- What a button takes a piece of work to, and what it is called.
local NEXT = {
	plan = { to = "build", label = "Start" },
	review = { to = "ship", label = "Approve" },
}
local CREW = {
	{ name = "Mika", color = "#38bdf8", corners = 999 },
	{ name = "Juno", color = "#f472b6", corners = { 999, 999, 7, 7 } },
	{ name = "Otto", color = "#fbbf24", corners = 8 },
	{ name = "Remy", color = "#4ade80", corners = { 5, 999, 999, 999 } },
	{ name = "Vera", color = "#a78bfa", corners = { 999, 5, 999, 5 } },
	{ name = "Pico", color = "#fb7185", corners = { 7, 7, 999, 999 } },
}
-- `takes`: how much of it an agent does in an hour, on the day that plays.
local WORK = {
	{ id = "dark", title = "Dark mode", agent = "Mika", at = "plan", takes = 0.5, lines = "+61 −22" },
	{ id = "import", title = "Import from CSV", agent = "Juno", at = "plan", takes = 0.4, lines = "+134 −8" },
	{ id = "keys", title = "Keyboard shortcuts", agent = "Remy", at = "plan", takes = 0.5, lines = "+77 −15" },
	{ id = "refund", title = "Refund button", agent = "Pico", at = "plan", takes = 0.35, lines = "+52 −4" },
	{ id = "undo", title = "Undo a delete", agent = "Vera", at = "plan", takes = 0.5, lines = "+96 −31" },
	{ id = "status", title = "Status page", agent = "Otto", at = "plan", takes = 0.4, lines = "+45 −32" },
	{ id = "audit", title = "Audit log", agent = "Mika", at = "plan", takes = 0.35, lines = "+118 −9" },
	{ id = "zones", title = "Time zone bug", agent = "Remy", at = "plan", takes = 0.5, lines = "+6 −11" },
	{ id = "sync", title = "Offline sync", agent = "Otto", at = "build", takes = 0.4, done = 0.6, says = "Editing store.rs", lines = "+43 −10" },
	{ id = "photos", title = "Photo upload", agent = "Juno", at = "build", takes = 0.4, done = 0.3, says = "Running 214 tests", lines = "+88 −27" },
	{ id = "invites", title = "Team invites", agent = "Vera", at = "build", takes = 0.3, done = 0.15, says = "Writing the email", lines = "+70 −5" },
	{ id = "login", title = "Login fix", agent = "Remy", at = "review", says = "+48 −12, tests pass", lines = "+48 −12" },
	{ id = "search", title = "Faster search", agent = "Mika", at = "review", says = "3× faster, tests pass", lines = "+19 −40" },
	{ id = "emails", title = "Weekly email", agent = "Remy", at = "ship", says = "Live since 9:12" },
	{ id = "launch", title = "Quicker start", agent = "Otto", at = "ship", says = "Live since 8:40" },
}
local OPENS = 9
-- How many cards a station shows, how many are built at once, and how long
-- after one card the next sets out.
local MOST, BENCHES, APART = 4, 4, 90

local ITEM, AGENT = {}, {}
for _, item in WORK do
	ITEM[item.id] = item
end
for _, agent in CREW do
	AGENT[agent.name] = agent
end

-- Before anything moves. `came` orders a station, the last to come first;
-- `goes` is what is under way, by the order it sets out in.
local function morning()
	local state = { at = {}, who = {}, done = {}, says = {}, came = {}, count = 0, goes = {}, reach = {}, round = 0, hour = OPENS, playing = false }
	for index, item in WORK do
		state.at[item.id] = item.at
		state.who[item.id] = item.agent
		state.done[item.id] = item.done or if item.at == "plan" then 0 else 1
		state.says[item.id] = item.says or "Ready to start"
		state.came[item.id] = -index
	end
	return state
end

-- The card each agent is at: one it builds, or one it just went to pick up.
local function busy(state)
	local on = {}
	for _, item in WORK do
		local who = state.who[item.id]
		if (state.at[item.id] == "build" or state.reach[item.id]) and not on[who] then
			on[who] = item.id
		end
	end
	return on
end

-- `what`, a card's id or an agent's name, sets out after the ones before it.
-- The last to land says so: `landed` starts what comes next.
local function goes(state, what)
	state.order = (state.order or 0) + 1
	state.goes[what] = state.order
	state.last = what
end

local function move(state, id, to)
	state.at[id] = to
	state.count += 1
	state.came[id] = state.count
	state.reach[id] = nil
	if to == "build" then
		state.done[id] = 0.1
		state.says[id] = "Reading the code"
	elseif to == "review" then
		state.done[id] = 1
		state.says[id] = `{ITEM[id].lines}, tests pass`
	else
		state.done[id] = 1
		state.says[id] = if state.playing then `Live since {state.hour}:00` else "Live just now"
	end
	goes(state, id)
end

local function begin(state)
	state.round += 1
	state.goes, state.order, state.last = {}, 0, nil
end

-- What is at a station, the first in line first.
local function line(state, at)
	local ids = {}
	for _, item in WORK do
		if state.at[item.id] == at then
			table.insert(ids, item.id)
		end
	end
	table.sort(ids, function(a, b)
		return state.came[a] > state.came[b]
	end)
	return ids
end

-- An hour: what is done goes to review and its agent home, the oldest review
-- is approved, and free agents walk up to the next cards in line.
local function work(state)
	state.hour += 1
	local on, waiting = busy(state), line(state, "review")
	for _, id in line(state, "build") do
		state.done[id] = math.min(1, state.done[id] + (ITEM[id].takes or 0.4))
		state.says[id] = if state.done[id] < 0.6 then "Writing the change" else "Running the tests"
		if state.done[id] >= 1 then
			move(state, id, "review")
			goes(state, state.who[id])
		end
	end
	for index = #waiting, math.max(1, #waiting - 1), -1 do
		move(state, waiting[index], "ship")
	end
	local room = BENCHES - #line(state, "build")
	local free = {}
	for _, agent in CREW do
		if not on[agent.name] then
			table.insert(free, agent.name)
		end
	end
	for index, id in line(state, "plan") do
		if index > math.min(room, #free, MOST) then
			break
		end
		state.who[id] = free[index]
		state.reach[id] = true
		state.says[id] = `{free[index]} takes it`
		goes(state, free[index])
	end
end

-- What comes next in the day that plays, until everything is shipped.
local function advance(state)
	begin(state)
	if next(state.reach) then
		for _, id in line(state, "plan") do
			if state.reach[id] then
				move(state, id, "build")
			end
		end
		return
	end
	while not state.last do
		if #line(state, "ship") == #WORK then
			state.playing, state.over = false, true
			return
		end
		work(state)
	end
end

-- An agent: two eyes in its own shape and colour. With `flies` it is the one
-- there is, and travels wherever it is drawn next; the others only sign.
local function face(state, name, size, flies)
	local agent = AGENT[name]
	local eye = { width = math.max(2, math.floor(size * 0.13)), height = math.max(4, math.floor(size * 0.26)), style = { background = "#ffffff", radius = 3 } }
	return ui.row { class = "factory-face", width = size, height = size, shrink = false, align = "center", justify = "center",
		fly = if flies then `agent-{string.lower(name)}` else nil,
		landed = if flies and state.last == name then { next = state.round } else nil,
		tooltip = name,
		style = { background = agent.color, radius = agent.corners, gap = math.max(2, math.floor(size * 0.14)), delay = (state.goes[name] or 0) * APART },
		ui.row(eye), ui.row(table.clone(eye)) }
end

local function card(state, id, on)
	local item, at, who = ITEM[id], state.at[id], state.who[id]
	local color, moving = AGENT[who].color, state.goes[id]
	local go = if STEP >= 2 and not state.playing then NEXT[at] else nil
	local held = on[who] == id
	return ui.column { class = "factory-card", fly = `card-{id}`, state = if moving then "moving" else "still",
		landed = if state.last == id then { next = state.round } else nil,
		style = if moving then { delay = moving * APART, border_color = color, shadow = `0 14px 32px -10px {color}99, 0 2px 8px #00000022` } else nil,
		ui.row { align = "center", gap = "small", height = 24,
			ui.column { grow = true, width = 0, ui.text { item.title, weight = "semibold", truncate = true } },
			(at ~= "plan" or state.reach[id]) and face(state, who, 22, held) },
		ui.text { state.says[id], size = "small", tone = "muted", truncate = true },
		at == "build" and ui.row { class = "factory-track", height = 4,
			ui.row { class = "factory-fill", style = { background = color }, area = { left = 0, top = 0, width = state.done[id], height = 1 } } },
		go and ui.button { go.label, small = true, variant = "primary", msg = { move = id, from = at }, tooltip = `{go.label} {item.title}` },
	}
end

-- Who is free, and an empty seat for who is not.
local function crew(state, on)
	local seats: { any } = { class = "factory-crew", align = "center", justify = "between" }
	for _, agent in CREW do
		local away = on[agent.name] ~= nil
		table.insert(seats, ui.column { align = "center", gap = "small",
			ui.row { class = "factory-seat", width = 38, height = 38, align = "center", justify = "center",
				style = { border_color = `{agent.color}/{if away then 70 else 0}`, background = `{agent.color}/{if away then 8 else 0}` },
				if away then ui.icon { "hammer", size = 13, style = { color = `{agent.color}/80` } } else face(state, agent.name, 32, true) },
			ui.text { agent.name, size = "small", tone = if away then "muted" else nil } })
	end
	return ui.row(seats)
end

return mod {
	tab = { title = "Factory", icon = "factory", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".factory"] = { padding = { 28, 24 }, gap = 20 },
		[".factory-crew"] = { background = "secondary/60", radius = 16, padding = { 12, 20 } },
		[".factory-seat"] = { radius = 999, border = "all" },
		[".factory-face"] = { transition = "620ms cubic-bezier(0.45, 0, 0.15, 1)" },
		[".factory-lanes"] = { gap = 14 },
		[".factory-lane"] = { gap = 10 },
		[".factory-card"] = { background = "card", radius = 12, border = "all", padding = 12, gap = 7, transition = "620ms cubic-bezier(0.3, 1.15, 0.45, 1)" },
		[".factory-card:still"] = { border_color = "border" },
		[".factory-track"] = { background = "muted-foreground/15", radius = 3, clip = true },
		[".factory-fill"] = { radius = 3 },
		[".factory-station"] = { radius = 999, border = "all" },
	},
	init = function(previous)
		if not (previous and previous.at) then
			return morning()
		end
		-- Nothing is under way in a window that opens.
		previous.goes, previous.last, previous.playing = {}, nil, false
		return previous
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		local go = NEXT[msg.from]
		if msg.move and go and ITEM[msg.move] then
			begin(state)
			local on, id = busy(state), msg.move
			if go.to == "build" and on[state.who[id]] and on[state.who[id]] ~= id then
				-- Its own agent is at another card: the first who is free.
				for _, agent in CREW do
					if not on[agent.name] then
						state.who[id] = agent.name
						break
					end
				end
			end
			if go.to == "build" then
				goes(state, state.who[id])
			end
			move(state, id, go.to)
		elseif msg.play ~= nil then
			if msg.play and state.over then
				-- Every card goes back to where the day began, then it plays.
				local round, count = state.round, state.count
				for key, value in morning() do
					state[key] = value
				end
				state.round, state.count, state.over = round, count, false
				begin(state)
				for _, item in WORK do
					if item.at ~= "ship" then
						goes(state, item.id)
					end
				end
				state.playing = true
			else
				state.playing = msg.play
				if msg.play then
					advance(state)
				end
			end
		elseif msg.next == state.round then
			if state.playing then
				advance(state)
			else
				begin(state)
			end
		end
	end,
	view = function(state)
		local lanes: { any } = { class = "factory-lanes", align = "start" }
		local count, on = {}, busy(state)
		for index, station in STATIONS do
			local cards: { any } = {}
			local ids = line(state, station.id)
			for place, id in ids do
				if place <= MOST then
					table.insert(cards, card(state, id, on))
				end
			end
			if #ids > MOST then
				table.insert(cards, ui.text { `and {#ids - MOST} more`, size = "small", tone = "muted" })
			end
			count[station.id] = #ids
			table.insert(lanes, ui.column { class = "factory-lane", grow = true, width = 0,
				ui.row { align = "center", gap = "normal",
					ui.row { class = "factory-station", width = 34, height = 34, shrink = false, align = "center", justify = "center",
						style = { background = `{station.color}/16`, border_color = `{station.color}/60` },
						ui.icon { station.icon, size = 16, style = { color = station.color } } },
					ui.text { station.title, size = "large", weight = "semibold" },
					ui.text { tostring(#ids), tone = "muted" },
					index < #STATIONS and ui.row { grow = true, height = 2, style = { background = `{station.color}/45` } } },
				table.unpack(cards) })
		end
		local label = if state.playing then "Pause" elseif state.over then "Play it again" else "Play the day"
		return ui.column { class = "factory", grow = true, scroll = true,
			ui.row { align = "center", gap = "large",
				ui.column { grow = true, gap = "none",
					ui.text { "Factory", size = "headline", weight = "semibold" },
					ui.text { `{count.build} in the works, {count.ship} shipped today`, tone = "muted" } },
				STEP >= 3 and ui.row { width = 72, justify = "end", align = "center", gap = "small",
					ui.icon { if state.hour < 18 then "sun" else "moon", size = 15, style = { color = if state.hour < 18 then "#f59e0b" else "#818cf8" } },
					ui.text { `{state.hour}:00`, weight = "medium" } },
				STEP >= 3 and ui.button { label, icon = if state.playing then "pause" else "play", msg = { play = not state.playing } } },
			crew(state, on),
			ui.row(lanes),
		}
	end,
}
