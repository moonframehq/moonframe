-- Mockups for what agents and sub-agents say to each other, in Simple's
-- Agents tab, with a replay of the last 24 hours. Every view is a function of
-- the playhead, so a run of them is a film. The day is made up.
-- Draw with Simple's look: copy apps/simple/{style.luau,components} into an
-- empty folder DIR, then
--   moonframe --user DIR mockup render design/simple-agent-talk/mockups.luau
local icon_button = use "icon-button"
local segmented = use "segmented"
local switch = use "switch"

-- film.sh sets this to draw one still per frame.
local FILM: { from: number, to: number }? = nil

local W, H = 960, 680
local BODY = 492 -- between the toolbar and the replay bar
local FEED = 290
local DAY = 1440

type Agent = { id: string, name: string, icon: string, x: number, y: number, chat: string?, color: string }
type Said = { t: number, from: string, to: string, kind: string, text: string }

local VIOLET, TEAL, PINK, BROWN, GRAY = "#7c6cf0", "#12a594", "#e54d8a", "#a0714f", "#8a8a92"
local KINDS: { [string]: any } = {
	task = { label = "Task", color = "#3b82f6", icon = "arrow-right" },
	answer = { label = "Answer", color = "#22a06b", icon = "check" },
	question = { label = "Question", color = "#e0900f", icon = "message-circle" },
}

-- `chat` is the agent that started it; those without one are your chats.
local AGENTS: { Agent } = {
	{ id = "you", name = "You", icon = "user", x = 335, y = 246, color = GRAY },
	{ id = "mail", name = "Moonmail", icon = "agent-claude", x = 190, y = 160, color = VIOLET },
	{ id = "explorer", name = "Explorer", icon = "search", x = 62, y = 86, chat = "mail", color = VIOLET },
	{ id = "tester", name = "Tester", icon = "flask-conical", x = 200, y = 48, chat = "mail", color = VIOLET },
	{ id = "reviewer", name = "Reviewer", icon = "eye", x = 56, y = 200, chat = "mail", color = VIOLET },
	{ id = "crew", name = "Crew plugin", icon = "agent-claude", x = 190, y = 335, color = TEAL },
	{ id = "artist", name = "Artist", icon = "palette", x = 62, y = 318, chat = "crew", color = TEAL },
	{ id = "builder", name = "Builder", icon = "hammer", x = 110, y = 430, chat = "crew", color = TEAL },
	{ id = "film", name = "Simple film", icon = "agent-claude", x = 480, y = 335, color = PINK },
	{ id = "editor", name = "Editor", icon = "scissors", x = 605, y = 318, chat = "film", color = PINK },
	{ id = "captions", name = "Captions", icon = "type", x = 555, y = 430, chat = "film", color = PINK },
	{ id = "notes", name = "Release notes", icon = "agent-codex", x = 480, y = 160, color = BROWN },
	{ id = "writer", name = "Writer", icon = "pencil", x = 510, y = 48, chat = "notes", color = BROWN },
	{ id = "checker", name = "Checker", icon = "list-checks", x = 606, y = 118, chat = "notes", color = BROWN },
}

-- Minutes since the replay's start, yesterday at 10:20 AM.
local SAID: { Said } = {
	{ t = 35, from = "you", to = "mail", kind = "task", text = "Search misses old mail. Find out why." },
	{ t = 37, from = "mail", to = "explorer", kind = "task", text = "Where is the search index built?" },
	{ t = 44, from = "explorer", to = "mail", kind = "answer", text = "It skips mail older than 90 days." },
	{ t = 46, from = "mail", to = "tester", kind = "task", text = "Write a test with a 2-year-old mail." },
	{ t = 58, from = "tester", to = "mail", kind = "answer", text = "Added. It fails, as it should." },
	{ t = 66, from = "mail", to = "reviewer", kind = "task", text = "Check my fix before I say it's done." },
	{ t = 74, from = "reviewer", to = "mail", kind = "question", text = "Does this index all mail again?" },
	{ t = 76, from = "mail", to = "reviewer", kind = "answer", text = "Only what is missing." },
	{ t = 80, from = "reviewer", to = "mail", kind = "answer", text = "Then it looks right to me." },
	{ t = 83, from = "mail", to = "you", kind = "answer", text = "Fixed. Search finds old mail again." },
	{ t = 190, from = "you", to = "crew", kind = "task", text = "Give each helper a face." },
	{ t = 192, from = "crew", to = "artist", kind = "task", text = "Draw five faces, light and dark." },
	{ t = 194, from = "crew", to = "builder", kind = "task", text = "Make room for five on Home." },
	{ t = 215, from = "builder", to = "artist", kind = "question", text = "Can they be 44 px, not 64?" },
	{ t = 221, from = "artist", to = "builder", kind = "answer", text = "Yes, drawn again at 44." },
	{ t = 224, from = "artist", to = "crew", kind = "answer", text = "Five faces are ready." },
	{ t = 240, from = "builder", to = "crew", kind = "answer", text = "They fit, on small windows too." },
	{ t = 247, from = "crew", to = "you", kind = "answer", text = "Your crew is on Home." },
	{ t = 480, from = "you", to = "film", kind = "task", text = "Cut a 30 second tour of Simple." },
	{ t = 484, from = "film", to = "editor", kind = "task", text = "Start on Home, then open a chat." },
	{ t = 486, from = "film", to = "captions", kind = "task", text = "Short lines, plain words." },
	{ t = 505, from = "film", to = "crew", kind = "question", text = "Is the new Home ready to film?" },
	{ t = 508, from = "crew", to = "film", kind = "answer", text = "Yes, with five sample faces." },
	{ t = 530, from = "captions", to = "film", kind = "answer", text = "Eight captions written." },
	{ t = 540, from = "editor", to = "film", kind = "answer", text = "First cut runs 34 seconds." },
	{ t = 548, from = "film", to = "you", kind = "question", text = "Too long. Drop the intro?" },
	{ t = 1290, from = "you", to = "film", kind = "answer", text = "Yes, drop it." },
	{ t = 1302, from = "film", to = "you", kind = "answer", text = "Done: 30 seconds." },
	{ t = 1330, from = "you", to = "notes", kind = "task", text = "Write this week's release notes." },
	{ t = 1333, from = "notes", to = "mail", kind = "question", text = "What changed in search?" },
	{ t = 1335, from = "mail", to = "notes", kind = "answer", text = "It finds old mail again." },
	{ t = 1338, from = "notes", to = "writer", kind = "task", text = "Draft it from these six changes." },
	{ t = 1352, from = "writer", to = "notes", kind = "answer", text = "Draft ready, 140 words." },
	{ t = 1356, from = "notes", to = "checker", kind = "task", text = "Check each claim against the code." },
	{ t = 1372, from = "checker", to = "notes", kind = "question", text = "Faces are off at first. Say so?" },
	{ t = 1374, from = "notes", to = "checker", kind = "answer", text = "Yes, good catch." },
}

local BY: { [string]: Agent } = {}
local LANE: { [string]: number } = {}
for index, agent in AGENTS do
	BY[agent.id], LANE[agent.id] = agent, index
end

-- The playhead `p` counts messages: message i leaves at p = i and lands at
-- i + 0.6. So quiet hours pass in a moment, and the clock runs through them.
local FLIGHT = 0.6

local function ease(x: number): number
	x = math.clamp(x, 0, 1)
	return x * x * (3 - 2 * x)
end

local function minute(p: number): number
	local i = math.floor(p)
	local from = if i < 1 then 0 else SAID[math.min(i, #SAID)].t
	local to = if i >= #SAID then DAY else SAID[i + 1].t
	return from + (to - from) * ease((p - i - 0.35) / 0.65)
end

local function clock(t: number): string
	local at = math.floor(t + 620) % DAY
	local hour = at // 60
	return string.format("%d:%02d %s", (hour + 11) % 12 + 1, at % 60, if hour < 12 then "AM" else "PM")
end

local function day(t: number): string
	return if t + 620 < DAY then "Fri" else "Sat"
end

-- Has it been asked something it has not answered yet?
local function working(id: string, p: number): boolean
	local owes: { [string]: boolean } = {}
	for i, said in SAID do
		if said.to == id and p >= i + FLIGHT and said.kind ~= "answer" then
			owes[said.from] = true
		elseif said.from == id and p >= i and said.kind == "answer" then
			owes[said.to] = nil
		end
	end
	return next(owes) ~= nil
end

-- 0 before it was started, 1 while it matters, less once it is done.
local function presence(agent: Agent, p: number): number
	if agent.id == "you" then return 1 end
	local first, last = math.huge, 0
	for i, said in SAID do
		if said.from == agent.id or said.to == agent.id then
			first, last = math.min(first, i), i
		end
	end
	if not agent.chat then
		return 0.45 + 0.55 * ease((p - first) * 2) - 0.3 * ease((p - last - 1.5) / 1.5)
	end
	return ease((p - first + 0.1) * 4) * (1 - 0.6 * ease((p - last - 1.2) / 1.5))
end

local function at(x: number, y: number, element: any): any
	return ui.row { float = { left = x, top = y }, element }
end

local function small(text: string, tone: string?, weight: string?): any
	return ui.text { text, size = 12, tone = tone, weight = weight, truncate = true }
end

local function dot(color: string, size: number): any
	return ui.row { width = size, height = size, shrink = false, style = { background = color, radius = 999 } }
end

local function face(agent: Agent, size: number): any
	return ui.row {
		width = size, height = size, shrink = false, align = "center", justify = "center",
		style = { radius = 999, background = agent.color, color = "#ffffff" },
		ui.icon { name = agent.icon, size = math.floor(size * 0.5) },
	}
end

-- Who said it to whom, and the words.
local function bubble(said: Said, width: number): any
	local kind = KINDS[said.kind]
	return ui.column {
		width = width,
		style = { background = "card", border = "all", border_color = `{kind.color}99`, radius = 12, padding = { 7, 11, 8, 11 }, gap = 2, shadow = "0 6px 20px #00000029" },
		ui.row {
			align = "center", style = { gap = 5, color = kind.color },
			ui.icon { name = kind.icon, size = 11 },
			ui.text { `{BY[said.from].name} to {BY[said.to].name}`, size = 11, weight = "medium", truncate = true },
		},
		ui.text { said.text, size = 13, wrap = true },
	}
end

-- Points along the curve between two agents, from `a` to `b` of the way.
local function curve(from: Agent, to: Agent, a: number, b: number): { number }
	-- Bent the same way whichever of the two speaks.
	local side = if LANE[from.id] < LANE[to.id] then 1 else -1
	local dx, dy = to.x - from.x, to.y - from.y
	local mx, my = (from.x + to.x) / 2 - dy * 0.12 * side, (from.y + to.y) / 2 + dx * 0.12 * side
	local points: { number } = {}
	for step = 0, 16 do
		local s = a + (b - a) * step / 16
		local r = 1 - s
		table.insert(points, r * r * from.x + 2 * r * s * mx + s * s * to.x)
		table.insert(points, r * r * from.y + 2 * r * s * my + s * s * to.y)
	end
	return points
end

local function percent(x: number): number
	return math.floor(math.clamp(x, 0, 1) * 100 + 0.5)
end

local function map(p: number): any
	local width = W - FEED
	local now = math.clamp(math.floor(p), 0, #SAID)
	local lines: { any }, out: { any } = {}, {}
	-- A soft circle around each chat and what it started.
	for _, spot in { { 122, 128, VIOLET, "mail" }, { 128, 362, TEAL, "crew" }, { 540, 362, PINK, "film" }, { 540, 116, BROWN, "notes" } } do
		local shown = presence(BY[spot[4]], p)
		table.insert(out, at(spot[1] - 122, spot[2] - 116, ui.row { width = 244, height = 232, style = { radius = 116, background = `{spot[3]}/{math.floor(4 + 7 * shown)}` } }))
	end
	-- What was ever joined, thicker with each message.
	local pairs_seen: { [string]: number } = {}
	for i = 1, now do
		local said = SAID[i]
		local key = if LANE[said.from] < LANE[said.to] then `{said.from}|{said.to}` else `{said.to}|{said.from}`
		pairs_seen[key] = (pairs_seen[key] or 0) + 1
	end
	for key, count in pairs_seen do
		local a, b = string.match(key, "^(%w+)|(%w+)$")
		local one, two = BY[a :: string], BY[b :: string]
		local shown = math.min(presence(one, p), presence(two, p))
		local same = one.chat == b or two.chat == a or one.chat == two.chat
		table.insert(lines, {
			points = curve(one, two, 0, 1), stroke = 1 + 0.5 * math.min(count, 4),
			color = `{if same and a ~= "you" then two.color else GRAY}/{percent(0.15 + 0.4 * shown)}`,
			dash = if a == "you" or same then nil else { 4, 4 },
		})
	end
	local said, far = SAID[now], (p - now) / FLIGHT
	if said and far < 1.15 then
		local head = ease(far)
		table.insert(lines, {
			points = curve(BY[said.from], BY[said.to], math.max(0, head - 0.35), head),
			stroke = 3.5, color = KINDS[said.kind].color,
		})
	end
	table.insert(out, ui.row { float = "fill", ui.paths { width = width, height = BODY, paths = lines } })

	for _, agent in AGENTS do
		local shown = presence(agent, p)
		if shown > 0.02 then
			local base = if agent.id == "you" then 50 elseif agent.chat then 32 else 46
			local size = math.floor(base * (0.5 + 0.5 * math.min(1, shown * 2.2)))
			-- A ring breathes while it works, and spreads as a message lands.
			if working(agent.id, p) then
				local breath = 0.5 + 0.5 * math.sin(p * 7)
				local ring = size + 8 + 5 * breath
				table.insert(out, at(agent.x - ring / 2, agent.y - ring / 2, ui.row { width = ring, height = ring, style = { radius = 999, background = `{agent.color}/{math.floor(34 - 14 * breath)}` } }))
			end
			if said and said.to == agent.id and far > 0.95 and far < 1.6 then
				local spread = (far - 0.95) / 0.65
				local ring = size + 34 * spread
				table.insert(out, at(agent.x - ring / 2, agent.y - ring / 2, ui.row { width = ring, height = ring, style = { radius = 999, background = `{KINDS[said.kind].color}/{math.floor(45 * (1 - spread))}` } }))
			end
			-- Opaque under a faded face, so that no line shows through it.
			table.insert(out, at(agent.x - size / 2, agent.y - size / 2, ui.row { width = size, height = size, style = { radius = 999, background = "background" } }))
			table.insert(out, at(agent.x - size / 2, agent.y - size / 2, ui.row { style = { opacity = math.min(1, shown) }, face(agent, size) }))
			table.insert(out, at(agent.x - 60, agent.y + base / 2 + 4, ui.row {
				width = 120, justify = "center", style = { opacity = math.min(1, shown) },
				ui.text { agent.name, size = if agent.chat then 11 else 13, weight = if agent.chat then "medium" else "semibold" },
			}))
		end
	end
	if said and far < 1 then
		local x, y = curve(BY[said.from], BY[said.to], ease(far), 1)[1], curve(BY[said.from], BY[said.to], ease(far), 1)[2]
		table.insert(out, at(x - 7, y - 7, ui.row { width = 14, height = 14, style = { radius = 999, background = KINDS[said.kind].color, border = "all", border_color = "#ffffff" } }))
	end
	-- The words, in the open middle beside the circle they come from, so that
	-- they never cover who is talking.
	if said and p < #SAID + 1 then
		local from = BY[said.from]
		local life = p - now
		local shown = ease(life * 7) * (1 - ease((life - 0.86) * 7))
		local low = from.y > 246 or (from.id == "you" and BY[said.to].y > 246)
		table.insert(out, at(width / 2 - 97, (if low then 396 else 48) + 6 * (1 - ease(life * 7)), ui.row { style = { opacity = shown }, bubble(said, 194) }))
	end
	return ui.row { width = width, height = BODY, shrink = false, gap = "none", table.unpack(out) }
end

-- Newest first, beside the map.
local function feed(p: number): any
	local now = math.clamp(math.floor(p), 0, #SAID)
	local rows: { any } = {}
	for i = now, math.max(1, now - 6), -1 do
		local said = SAID[i]
		local kind = KINDS[said.kind]
		table.insert(rows, ui.column {
			shrink = false,
			style = { padding = { 7, 10 }, radius = 8, gap = 2, background = if i == now then `{kind.color}1c` else nil, opacity = if i == now then ease((p - i) * 6) else 1 },
			ui.row {
				align = "center", style = { gap = 5 },
				dot(BY[said.from].color, 7), small(BY[said.from].name, nil, "medium"),
				ui.icon { name = "arrow-right", size = 11, tone = "muted" },
				dot(BY[said.to].color, 7), small(BY[said.to].name, nil, "medium"),
				ui.spacer(), ui.text { clock(said.t), size = 11, tone = "muted" },
			},
			ui.text { said.text, size = 12, tone = if i == now then nil else "muted", truncate = true },
		})
	end
	return ui.column {
		width = FEED, height = BODY, shrink = false, style = { padding = 10, gap = 2, border = "left", border_color = "border" },
		ui.row { height = 30, shrink = false, align = "center", style = { padding = { 0, 10 } }, ui.text { "Messages", weight = "semibold" }, ui.spacer(), small(`{now} of {#SAID}`, "muted") },
		table.unpack(rows),
	}
end

-- Where each message stands across the lanes: side by side, with long quiet
-- times folded to a gap that says how long.
local LEFT, TOP, LANE_H = 142, 30, 32
local SPOT: { number } = {}
local QUIET: { { x: number, t: number, hours: number } } = {}
do
	local x = LEFT + 14
	for i, said in SAID do
		if i > 1 then
			local gap = said.t - SAID[i - 1].t
			if gap >= 60 then
				table.insert(QUIET, { x = x + 11, t = said.t, hours = math.floor(gap / 60 + 0.5) })
				x += 48
			else
				x += 18.4
			end
		end
		SPOT[i] = x
	end
end

local function lane_y(id: string): number
	return TOP + (LANE[id] - 0.5) * LANE_H
end

local function lanes(p: number): any
	local now = math.clamp(math.floor(p), 0, #SAID)
	local lines: { any }, out: { any } = {}, {}
	for index, agent in AGENTS do
		local y = TOP + (index - 1) * LANE_H
		if not agent.chat and index > 1 then
			table.insert(lines, { points = { 0, y, W, y }, stroke = 1, color = `{GRAY}/25` })
		end
		table.insert(out, at(if agent.chat then 30 else 12, y, ui.row {
			height = LANE_H, align = "center", style = { gap = 7, opacity = if agent.chat and presence(agent, p) < 0.02 then 0.35 else 1 },
			face(agent, if agent.chat then 18 else 22), ui.text { agent.name, size = 12, weight = if agent.chat then nil else "semibold" },
		}))
		table.insert(lines, { points = { LEFT, y + LANE_H / 2, W - 10, y + LANE_H / 2 }, stroke = 1, color = `{GRAY}/18` })
	end
	-- Bars while each had something to answer.
	for _, agent in AGENTS do
		if agent.id ~= "you" then
			local since: number? = nil
			for i = 1, #SAID + 1 do
				local busy = i <= #SAID and working(agent.id, i + 0.7)
				if busy and not since then
					since = i
				elseif not busy and since then
					local from, to = SPOT[since], SPOT[math.min(i, #SAID)]
					local y = lane_y(agent.id)
					local reach = if p >= i then to else math.min(to, SPOT[math.max(1, now)] + (p - now) * 18)
					table.insert(lines, { points = { from, y, to, y }, stroke = 12, color = `{agent.color}/12` })
					if reach > from and now >= since then
						table.insert(lines, { points = { from, y, reach, y }, stroke = 12, color = `{agent.color}/50` })
					end
					since = nil
				end
			end
		end
	end
	for _, quiet in QUIET do
		table.insert(out, at(quiet.x, TOP, ui.row { width = 26, height = #AGENTS * LANE_H, style = { background = "secondary/70" } }))
		table.insert(out, at(quiet.x - 22, 8, ui.row { width = 70, justify = "center", ui.text { `{quiet.hours} h quiet`, size = 11, tone = "muted" } }))
	end
	for i, said in SAID do
		local a, b = lane_y(said.from), lane_y(said.to)
		local color = KINDS[said.kind].color
		local far = if i < now then 1 elseif i == now then ease((p - i) / FLIGHT) else 0
		local way = if b > a then 1 else -1
		if i > now then
			table.insert(lines, { points = { SPOT[i], a, SPOT[i], b }, stroke = 1, color = `{color}/16` })
		elseif far > 0.03 then
			local tip = a + (b - a) * far
			table.insert(lines, { points = { SPOT[i], a, SPOT[i], tip - (if far == 1 then 2 * way else 0) }, stroke = if i == now then 3 else 1.75, color = color, arrow = "end" })
			table.insert(out, at(SPOT[i] - 3, a - 3, dot(color, 6)))
		end
	end
	table.insert(out, 1, ui.row { float = "fill", ui.paths { width = W, height = BODY, paths = lines } })
	local spot = if now < 1 then LEFT + 4 else SPOT[now] + (if now < #SAID then (SPOT[now + 1] - SPOT[now]) else 14) * ease((p - now - 0.6) / 0.4)
	table.insert(out, at(spot - 0.75, 24, ui.row { width = 1.5, height = BODY - 32, style = { background = "foreground/55" } }))
	table.insert(out, at(math.clamp(spot - 36, LEFT, W - 80), 4, ui.row {
		width = 72, height = 20, align = "center", justify = "center", style = { radius = 999, background = "foreground", color = "background" },
		ui.text { clock(minute(p)), size = 11, weight = "medium" },
	}))
	local said = SAID[now]
	if said and p < #SAID + 1 then
		local x = if SPOT[now] > W - 250 then SPOT[now] - 224 else SPOT[now] + 14
		local y = math.clamp((lane_y(said.from) + lane_y(said.to)) / 2 - 26, 34, BODY - 70)
		table.insert(out, at(x, y, ui.row { style = { opacity = ease((p - now) * 7) }, bubble(said, 210) }))
	end
	return ui.row { width = W, height = BODY, shrink = false, gap = "none", table.unpack(out) }
end

-- Who a message belongs to: the chat whose sub-agent speaks or hears it, or
-- between two chats the one that asked.
local function chat_of(said: Said): string
	local from, to = BY[said.from], BY[said.to]
	if from.chat or to.chat then return (from.chat or to.chat) :: string end
	if said.from == "you" then return said.to end
	return if said.kind == "answer" and said.to ~= "you" then said.to else said.from
end

-- One chat as a sequence: a column each, a line per message, growing down.
local SIDE = 372
local function sequence(chat: string, p: number): any
	local who: { string } = { "you", chat }
	for _, agent in AGENTS do
		if agent.chat == chat then table.insert(who, agent.id) end
	end
	-- Another chat gets a column once the two have spoken.
	for i, said in SAID do
		local other = if said.from == chat then said.to elseif said.to == chat then said.from else nil
		if other and p >= i and not table.find(who, other) then table.insert(who, other) end
	end
	local gap = (SIDE - 24) / #who
	local column: { [string]: number } = {}
	local lines: { any }, out: { any } = {}, {}
	for index, id in who do
		column[id] = 12 + (index - 0.5) * gap
		table.insert(out, at(column[id] - 45, 48, ui.column { width = 90, align = "center", style = { gap = 3 }, face(BY[id], 26), ui.text { BY[id].name, size = 11, weight = "medium" } }))
		table.insert(lines, { points = { column[id], 98, column[id], BODY - 12 }, stroke = 1, color = `{GRAY}/30`, dash = { 3, 4 } })
	end
	local y = 124
	for i, said in SAID do
		-- What the other chat said to anyone else is not this one's.
		local own = said.from == chat or said.to == chat or BY[said.from].chat == chat
		if own and column[said.from] and column[said.to] and p >= i then
			local a, b = column[said.from], column[said.to]
			local far = ease((p - i) / FLIGHT)
			local way = if b > a then 1 else -1
			local color = KINDS[said.kind].color
			table.insert(lines, { points = { a, y, a + (b - a) * math.max(far, 0.08) - 3 * way, y }, stroke = if p < i + 1 then 2.5 else 1.5, color = color, arrow = "end" })
			local left = math.clamp((a + b) / 2 - 90, 6, SIDE - 186)
			table.insert(out, at(left, y - 23, ui.row {
				width = 180, justify = "center", style = { opacity = ease((p - i) * 5) },
				ui.row { style = { background = "background", padding = { 0, 4 }, radius = 4 }, ui.text { said.text, size = 11, truncate = true, weight = if p < i + 1 then "medium" else nil } },
			}))
			y += 34
		end
	end
	table.insert(out, 1, ui.row { float = "fill", ui.paths { width = SIDE, height = BODY, paths = lines } })
	return ui.row {
		width = SIDE, height = BODY, shrink = false, gap = "none", style = { border = "left", border_color = "border" },
		at(16, 12, ui.text { BY[chat].name, weight = "semibold" }),
		table.unpack(out),
	}
end

local function list(p: number): any
	local now = math.clamp(math.floor(p), 1, #SAID)
	local function cells(when: any, from: any, to: any, kind: any, text: any, style: any): any
		return ui.row {
			height = 34, shrink = false, align = "center", style = style,
			ui.row { width = 62, shrink = false, when }, ui.row { width = 108, shrink = false, from }, ui.row { width = 108, shrink = false, to },
			ui.row { width = 74, shrink = false, kind }, ui.row { grow = true, width = 0, text },
		}
	end
	local function name(id: string): any
		return ui.row { align = "center", style = { gap = 6 }, face(BY[id], 18), small(BY[id].name) }
	end
	local rows: { any } = {}
	for i = now, math.max(1, now - 12), -1 do
		local said = SAID[i]
		local kind = KINDS[said.kind]
		table.insert(rows, cells(
			ui.text { clock(said.t), size = 11, tone = "muted" }, name(said.from), name(said.to),
			ui.row { align = "center", style = { gap = 5, color = kind.color }, ui.icon { name = kind.icon, size = 12 }, ui.text { kind.label, size = 12 } },
			small(said.text),
			{ gap = 6, padding = { 0, 10 }, radius = 8, background = if i == now then `{kind.color}1c` else nil, opacity = if i == now then ease((p - i) * 6) else 1 }
		))
	end
	local function title(text: string): any
		return small(text, "muted", "medium")
	end
	return ui.row {
		gap = "none", align = "start", shrink = false, height = BODY,
		ui.column {
			width = W - SIDE, height = BODY, shrink = false, style = { padding = 8, gap = 0 },
			cells(title "Time", title "From", title "To", title "Kind", title "Message", { gap = 6, padding = { 0, 10 } }),
			table.unpack(rows),
		},
		sequence(chat_of(SAID[now]), p),
	}
end

local function bar(): any
	return ui.row {
		height = 40, shrink = false, align = "center", style = { gap = 8, padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		dot("#ff5f57", 12), dot("#febc2e", 12), dot("#28c840", 12),
		ui.spacer(), small("Agents", nil, "semibold"), ui.spacer(),
		icon_button { icon = "history", size = "small", tooltip = "Earlier Chats", msg = "x" },
		icon_button { icon = "square-pen", size = "small", tooltip = "New Chat", msg = "x" },
	}
end

local function toolbar(view: string): any
	local keys: { any } = {}
	for _, id in { "task", "answer", "question" } do
		table.insert(keys, ui.row { align = "center", style = { gap = 5 }, dot(KINDS[id].color, 8), small(KINDS[id].label, "muted") })
	end
	return ui.row {
		height = 48, shrink = false, align = "center", style = { gap = 14, padding = { 0, 12 }, border = "bottom", border_color = "border" },
		segmented { small = true, selected = view, options = { { id = "map", label = "Map", icon = "waypoints" }, { id = "lanes", label = "Lanes", icon = "chart-gantt" }, { id = "list", label = "List", icon = "list" } } },
		ui.spacer(), table.unpack(keys),
	}
end

-- Play, the moment shown, and the 24 hours to drag along.
local function replay(p: number): any
	local t = minute(p)
	local live = p >= #SAID + 1
	local wide = 520
	local bars: { any }, out: { any } = {}, {}
	local counts: { [number]: number } = {}
	for _, said in SAID do
		local slot = math.floor(said.t / 15)
		local under = counts[slot] or 0
		counts[slot] = under + 1
		local x = slot * 15 / DAY * wide
		local foot = 40 - under * 6
		table.insert(bars, { points = { x, foot - 2.5, x + 4.5, foot - 2.5 }, stroke = 5, color = `{BY[chat_of(said)].color}/{if said.t <= t then 100 else 30}` })
	end
	table.insert(bars, { points = { 0, 42, wide, 42 }, stroke = 2, color = `{GRAY}/30` })
	table.insert(bars, { points = { 0, 42, math.max(1, t / DAY * wide), 42 }, stroke = 2, color = "accent" })
	table.insert(out, ui.row { float = "fill", ui.paths { width = wide, height = 48, paths = bars } })
	for _, mark in { { 100, "Noon" }, { 460, "6 PM" }, { 820, "Sat" }, { 1180, "6 AM" } } do
		table.insert(out, at((mark[1] :: number) / DAY * wide - 25, 48, ui.row { width = 50, justify = "center", ui.text { mark[2], size = 11, tone = "muted" } }))
	end
	table.insert(out, at(t / DAY * wide - 0.75, 2, ui.row { width = 1.5, height = 40, style = { background = "foreground" } }))
	table.insert(out, at(t / DAY * wide - 6, 36, ui.row { width = 12, height = 12, style = { background = "accent", radius = 999, border = "all", border_color = "background" } }))
	return ui.row {
		height = 100, shrink = false, align = "center", style = { gap = 14, padding = { 0, 16 }, border = "top", border_color = "border", background = "secondary/40" },
		ui.row {
			width = 40, height = 40, shrink = false, align = "center", justify = "center", style = { radius = 999, background = "accent", color = "#ffffff" },
			ui.icon { name = if live then "play" else "pause", size = 18 },
		},
		ui.column {
			width = 92, shrink = false, style = { gap = 0 },
			ui.text { clock(t), size = 17, weight = "semibold" },
			small(if live then "Now" else `{day(t)}, replay`, "muted"),
		},
		ui.row { width = wide, height = 66, shrink = false, gap = "none", table.unpack(out) },
		ui.column {
			grow = true, align = "end", style = { gap = 8 },
			ui.row {
				align = "center", style = { gap = 8 },
				segmented { small = true, selected = "1", options = { { id = "1", label = "1×" }, { id = "2", label = "2×" }, { id = "4", label = "4×" } } },
				ui.button { "Live", small = true, variant = if live then "ghost" else "outline", msg = "x" },
			},
			switch { small = true, label = "Skip quiet hours", on = true, msg = "x" },
		},
	}
end

local function window(view: string, p: number): any
	local body = if view == "lanes" then lanes(p) elseif view == "list" then list(p) else ui.row { gap = "none", shrink = false, height = BODY, map(p), feed(p) }
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		bar(), toolbar(view), body, replay(p),
	}
end

-- As a plugin: an icon in the activity bar, over the whole window as
-- components/app-rail and simple-frame draw it.
local function plugin(view: string, p: number): any
	local function tile(icon: string, on: boolean?): any
		return ui.row {
			width = 36, height = 36, shrink = false, align = "center", justify = "center",
			style = { radius = 8, background = if on then "accent/15" else nil, color = if on then "accent" else "muted-foreground" },
			ui.icon { name = icon, size = 18 },
		}
	end
	local body = if view == "lanes" then lanes(p) else ui.row { gap = "none", shrink = false, height = BODY, map(p), feed(p) }
	return ui.column {
		width = W + 58, gap = "none", style = { background = "secondary" },
		bar(),
		ui.row {
			gap = "none", align = "start", style = { padding = { 6, 8, 8, 0 } },
			ui.column { width = 48, shrink = false, align = "center", style = { gap = 6 }, tile "message-circle", tile "book-open", tile("waypoints", true), tile "calendar-clock" },
			ui.column { width = W + 2, gap = "none", style = { background = "background", radius = 10, border = "all", border_color = "border" }, toolbar(view), body, replay(p) },
		},
	}
end

local variants: { any } = {}
if FILM then
	local count = FILM.to - FILM.from + 1
	for index = 1, count do
		local p = (FILM.from + index - 1) / 14 -- 14 frames a message
		table.insert(variants, { name = `F{FILM.from + index - 1}`, note = "A frame.", body = window(if p < 18.9 then "map" elseif p < 28.9 then "lanes" else "list", p) })
	end
else
	variants = {
		{ name = "Map", note = "Your chats, what they started, and each message on its way.", body = window("map", 14.4) },
		{ name = "Lanes", note = "The whole day at once: a lane each, an arrow for each message.", body = window("lanes", 23.5) },
		{ name = "List", note = "Every message in a table, and its chat as a sequence.", body = window("list", 9.7) },
		{ name = "Plugin", note = "The same, from its icon in Simple's activity bar.", width = W + 58, body = plugin("map", 14.4) },
	}
end

return { ask = "agents and sub-agents talking to each other, with a replay of the last 24 hours", width = W, height = H, variants = variants }
