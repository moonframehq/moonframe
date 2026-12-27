-- The Map and the Lanes at the size of a real day: hundreds of messages, a few
-- dozen chats, nearly all of them between one chat and the user. The day here
-- is made up; real-day.py puts one from the agents' logs in its place, in a
-- file that stays out of the repository.
local icon_button = use "icon-button"
local segmented = use "segmented"

type Person = { id: string, name: string, role: string, project: number?, app: string?, x: number, y: number, count: number }
type Said = { t: number, from: string, to: string, kind: string, group: string, text: string, helper: boolean? }
-- `from` is minutes after midnight, by the user's clock; all others follow it.
type Day = { at: number, from: number, projects: { string }, people: { Person }, said: { Said } }

local DAY: Day = { at = 130, from = 620, projects = { "mail", "notes" }, people = { { id = "you", name = "You", role = "you", x = 335, y = 240, count = 4 }, { id = "a", name = "Why is search slow", role = "chat", project = 1, x = 180, y = 130, count = 5 }, { id = "b", name = "Write the release notes", role = "chat", project = 2, x = 500, y = 330, count = 3 }, { id = "memory", name = "Memory", role = "thing", x = 390, y = 290, count = 2 } }, said = { { t = 10, from = "you", to = "a", kind = "prompt", group = "talk", text = "Why is search slow?" }, { t = 20, from = "a", to = "memory", kind = "shared", group = "shared", text = "" }, { t = 40, from = "a", to = "you", kind = "reply", group = "talk", text = "It skips old mail." }, { t = 100, from = "you", to = "b", kind = "prompt", group = "talk", text = "Write the notes." }, { t = 110, from = "b", to = "memory", kind = "shared", group = "shared", text = "" }, { t = 128, from = "a", to = "b", kind = "report", group = "chats", text = "Search is fixed." } } }

local W, FEED, BODY, LENGTH = 960, 290, 492, 1440
local GRAY = "#8a8a92"
local PROJECTS = { "#7c6cf0", "#12a594", "#e54d8a", "#e0900f", "#3b82f6", "#a0714f" }
local GROUPS: { [string]: any } = {
	talk = { label = "Talk", color = "#3b82f6" }, control = { label = "Control", color = "#d9472b" },
	chats = { label = "Chats", color = "#8b5cf6" }, shared = { label = "Shared", color = "#12a594" }, own = { label = "Wake-ups", color = GRAY },
}
local KINDS: { [string]: { any } } = {
	prompt = { "Prompt", "message-square" }, reply = { "Reply", "reply" }, task = { "Task", "arrow-right" }, answer = { "Answer", "check" },
	question = { "Question", "message-circle" }, message = { "Message", "send" }, stop = { "Stop", "octagon-x" }, start = { "Start", "rocket" },
	report = { "Report", "flag" }, typed = { "Typed", "terminal" }, shared = { "Memory", "layers" }, woken = { "Woken", "alarm-clock" },
	continued = { "Goes on", "corner-down-right" }, failure = { "Failure", "triangle-alert" }, plan = { "Plan", "clipboard-list" }, permission = { "Asks", "shield" },
}

local BY: { [string]: Person } = {}
for _, person in DAY.people do
	BY[person.id] = person
end
local now = 0
for index, said in DAY.said do
	if said.t <= DAY.at then now = index end
end

local function at(x: number, y: number, element: any): any
	return ui.row { float = { left = x, top = y }, element }
end

local function small(text: string, tone: string?, weight: string?): any
	return ui.text { text, size = 12, tone = tone, weight = weight, truncate = true }
end

local function clock(t: number): string
	local minute = math.floor(DAY.from + t) % LENGTH
	local hour = minute // 60
	return string.format("%d:%02d %s", (hour + 11) % 12 + 1, minute % 60, if hour < 12 then "AM" else "PM")
end

local function color(person: Person): string
	return if person.project then PROJECTS[(person.project - 1) % #PROJECTS + 1] else if person.role == "thing" then GROUPS.shared.color else GRAY
end

local function disc(size: number, fill: string, child: any?): any
	return ui.row { width = size, height = size, shrink = false, align = "center", justify = "center", style = { background = fill, radius = 999, color = "#ffffff" }, child }
end

local function face(person: Person, size: number): any
	if person.role == "you" then
		return disc(size, GRAY, ui.icon { name = "user", size = math.floor(size * 0.5) })
	elseif person.role == "thing" then
		return ui.row { width = size, height = size, shrink = false, align = "center", justify = "center", style = { background = color(person), radius = 6, color = "#ffffff" }, ui.icon { name = "layers", size = math.floor(size * 0.55) } }
	end
	return disc(size, color(person), if size >= 16 then ui.text { string.upper(string.sub(person.name, 1, 1)), size = math.floor(size * 0.5), weight = "bold" } else nil)
end

-- One picture takes 500 lines at most.
local function strokes(out: { any }, width: number, lines: { any })
	for first = 1, #lines, 500 do
		local part = table.move(lines, first, math.min(first + 499, #lines), 1, {})
		table.insert(out, ui.row { float = "fill", ui.paths { width = width, height = BODY, paths = part } })
	end
end

-- When each last said or heard something, and whether it owes the user a reply.
local last: { [string]: number }, busy: { [string]: boolean } = {}, {}
for index = 1, now do
	local said = DAY.said[index]
	last[said.from], last[said.to] = said.t, said.t
	if said.kind == "prompt" then
		busy[said.to] = true
	elseif said.kind == "reply" or said.kind == "stop" then
		busy[said.from], busy[said.to] = nil, nil
	end
end

local function map(): any
	local width = W - FEED
	local lines: { any }, out: { any } = {}, {}
	-- What is between you and one chat stays thin, however much of it there is;
	-- what agents say to each other, or do together, is what the eye should find.
	local joined: { [string]: { from: Person, to: Person, count: number, t: number, group: string } } = {}
	for index = 1, now do
		local said = DAY.said[index]
		if said.from ~= said.to and BY[said.from] and BY[said.to] then
			local one, two = said.from, said.to
			if two < one then one, two = two, one end
			local key = `{one}|{two}`
			local join = joined[key] or { from = BY[one], to = BY[two], count = 0, t = 0, group = said.group }
			join.count += 1
			join.t = said.t
			joined[key] = join
		end
	end
	for _, join in joined do
		local age = math.clamp((DAY.at - join.t) / 180, 0, 1)
		local you = join.from.role == "you" or join.to.role == "you"
		table.insert(lines, {
			points = { join.from.x, join.from.y, join.to.x, join.to.y },
			stroke = if you then 1 else 1.5 + math.min(join.count, 5) * 0.4,
			color = `{if you then GRAY else GROUPS[join.group].color}/{math.floor((if you then 50 else 75) * (1 - 0.8 * age))}`,
		})
	end
	-- The last messages before now, still on their way out.
	for index = math.max(1, now - 3), now do
		local said = DAY.said[index]
		local from, to = BY[said.from], BY[said.to]
		if from ~= to then
			table.insert(lines, { points = { from.x, from.y, to.x, to.y }, stroke = if index == now then 3 else 2, color = `{GROUPS[said.group].color}/{if index == now then 100 else 45}` })
		end
	end
	strokes(out, width, lines)
	local names: { any } = {}
	for _, person in DAY.people do
		local when = last[person.id]
		if when then
			local recent = 1 - math.clamp((DAY.at - when) / 180, 0, 1)
			local size = if person.role == "you" then 46 elseif person.role == "thing" then 26 else math.floor(14 + math.sqrt(person.count) * 2.6 * (0.45 + 0.55 * recent))
			if busy[person.id] then
				table.insert(out, at(person.x - size / 2 - 5, person.y - size / 2 - 5, disc(size + 10, `{color(person)}/28`)))
			end
			table.insert(out, at(person.x - size / 2, person.y - size / 2, disc(size, "background")))
			table.insert(out, at(person.x - size / 2, person.y - size / 2, ui.row { style = { opacity = 0.35 + 0.65 * recent }, face(person, size) }))
			-- Only those heard of lately have a name: thirty would cover the map.
			if recent > 0.35 or person.role ~= "chat" then
				local left = math.clamp(person.x - 62, 4, width - 128)
				table.insert(names, at(left, person.y + size / 2 + 2, ui.row { width = 124, justify = "center", ui.row { style = { background = "background/85", radius = 5, padding = { 0, 4 } }, ui.text { person.name, size = 11, weight = "medium", truncate = true } } }))
			end
		end
	end
	-- Over every disc and line.
	table.move(names, 1, #names, #out + 1, out)
	local x = 10
	for index, project in DAY.projects do
		if index <= 5 then
			table.insert(out, at(x, BODY - 24, ui.row { align = "center", style = { gap = 5 }, disc(8, PROJECTS[(index - 1) % #PROJECTS + 1]), ui.text { project, size = 11, tone = "muted" } }))
			x += 28 + #project * 6.4
		end
	end
	return ui.row { width = width, height = BODY, shrink = false, gap = "none", table.unpack(out) }
end

local function feed(): any
	local rows: { any } = {}
	local shown = 0
	for index = now, 1, -1 do
		local said = DAY.said[index]
		if shown < 8 and said.kind ~= "woken" then
			shown += 1
			local group, kind = GROUPS[said.group], KINDS[said.kind]
			table.insert(rows, ui.column {
				shrink = false, style = { padding = { 7, 10 }, radius = 8, gap = 2, background = if shown == 1 then `{group.color}1c` else nil },
				ui.row {
					align = "center", style = { gap = 5 }, face(BY[said.from], 12), small(BY[said.from].name, nil, "medium"), ui.icon { name = "arrow-right", size = 11, tone = "muted" },
					ui.row { width = 70, small(BY[said.to].name, nil, "medium") }, ui.spacer(), ui.text { clock(said.t), size = 11, tone = "muted" },
				},
				ui.text { if said.text == "" then kind[1] else said.text, size = 12, tone = "muted", truncate = true },
			})
		end
	end
	return ui.column {
		width = FEED, height = BODY, shrink = false, style = { padding = 10, gap = 2, border = "left", border_color = "border" },
		ui.row { height = 30, shrink = false, align = "center", style = { padding = { 0, 10 } }, ui.text { "Messages", weight = "semibold" }, ui.spacer(), small(`{now} of {#DAY.said}`, "muted") },
		table.unpack(rows),
	}
end

-- A lane for each chat that said most; hours with nothing in them are folded.
local function lanes(): any
	local LEFT, TOP = 186, 26
	local listed: { Person } = {}
	for _, person in DAY.people do
		if person.role ~= "you" and (person.role == "thing" or person.count > 2) then table.insert(listed, person) end
	end
	local high = math.min(28, (BODY - TOP - 8) / #listed)
	local row: { [string]: number } = {}
	for index, person in listed do
		row[person.id] = TOP + (index - 0.5) * high
	end
	local lines: { any }, out: { any } = {}, {}
	-- Real time, with any gap past forty minutes cut to that.
	local spots: { number }, gaps: { any } = {}, {}
	local x = 0
	for index, said in DAY.said do
		local gap = said.t - (if index > 1 then DAY.said[index - 1].t else said.t)
		if gap > 40 then table.insert(gaps, { at = x, hours = gap / 60 }) end
		x += math.min(gap, 40)
		spots[index] = x
	end
	local scale = (W - LEFT - 16) / math.max(1, x)
	local function spot(index: number): number
		return LEFT + spots[index] * scale
	end
	for _, person in listed do
		local y = row[person.id]
		table.insert(lines, { points = { LEFT, y, W - 10, y }, stroke = 1, color = `{GRAY}/16` })
		table.insert(out, at(10, y - 9, ui.row { width = LEFT - 18, height = 18, align = "center", style = { gap = 6 }, face(person, 14), ui.text { person.name, size = 11, truncate = true } }))
	end
	for _, gap in gaps do
		table.insert(out, 1, at(LEFT + gap.at * scale, TOP, ui.row { width = 40 * scale, height = BODY - TOP - 8, style = { background = "secondary/70" } }))
		if gap.hours >= 1.5 then
			table.insert(out, at(LEFT + (gap.at + 20) * scale - 40, 6, ui.row { width = 80, justify = "center", ui.text { `{math.floor(gap.hours + 0.5)} h quiet`, size = 10, tone = "muted" } }))
		end
	end
	-- At work from a prompt to its reply; only what goes to another agent, or
	-- to something shared, crosses the lanes.
	local since: { [string]: number } = {}
	for index, said in DAY.said do
		local from, to = row[said.from], row[said.to]
		local dim = if index > now then 0.25 else 1
		local here = spot(index)
		local function mark(y: number, shade: string, tall: number)
			table.insert(lines, { points = { here, y - tall / 2, here, y + tall / 2 }, stroke = 1.6, color = `{shade}/{math.floor(100 * dim)}` })
		end
		if said.kind == "prompt" and to then
			since[said.to] = since[said.to] or here
			mark(to, GROUPS.talk.color, high * 0.62)
		elseif (said.kind == "reply" or said.kind == "stop") and (from or to) then
			local who = if from then said.from else said.to
			local begun = since[who]
			if begun then
				table.insert(lines, 1, { points = { begun, row[who], math.max(here, begun + 1), row[who] }, stroke = high * 0.42, color = `{color(BY[who])}/{math.floor(45 * dim)}` })
			end
			since[who] = nil
			if said.kind == "stop" then mark(row[who], GROUPS.control.color, high * 0.62) end
		elseif said.kind == "woken" and from then
			mark(from, GRAY, high * 0.25)
		elseif from and to and from ~= to then
			table.insert(lines, { points = { here, from, here, to - (if to > from then 2 else -2) }, stroke = 1.6, color = `{GROUPS[said.group].color}/{math.floor(90 * dim)}`, arrow = "end" })
		elseif from then
			mark(from, GROUPS[said.group].color, high * 0.62)
		end
	end
	for who, begun in since do
		table.insert(lines, 1, { points = { begun, row[who], W - 12, row[who] }, stroke = high * 0.42, color = `{color(BY[who])}/12` })
	end
	strokes(out, W, lines)
	local head = spot(math.max(1, now))
	table.insert(out, at(head - 0.75, 20, ui.row { width = 1.5, height = BODY - 26, style = { background = "foreground/60" } }))
	table.insert(out, at(math.clamp(head - 34, LEFT, W - 74), 2, ui.row { width = 68, height = 19, align = "center", justify = "center", style = { radius = 999, background = "foreground", color = "background" }, ui.text { clock(DAY.at), size = 11, weight = "medium" } }))
	return ui.row { width = W, height = BODY, shrink = false, gap = "none", table.unpack(out) }
end

local function toolbar(view: string): any
	local counts: { [string]: number } = {}
	for _, said in DAY.said do
		counts[said.group] = (counts[said.group] or 0) + 1
	end
	local chips: { any } = {}
	for _, id in { "talk", "control", "chats", "shared", "own" } do
		table.insert(chips, ui.row { height = 26, align = "center", style = { gap = 6, padding = { 0, 9 }, radius = 8, background = "secondary" }, disc(8, GROUPS[id].color), small(GROUPS[id].label), small(tostring(counts[id] or 0), "muted") })
	end
	return ui.row {
		height = 48, shrink = false, align = "center", style = { gap = 5, padding = { 0, 12 }, border = "bottom", border_color = "border" },
		segmented { small = true, selected = view, options = { { id = "map", label = "Map", icon = "waypoints" }, { id = "lanes", label = "Lanes", icon = "chart-gantt" }, { id = "list", label = "List", icon = "list" } } },
		ui.spacer(), table.unpack(chips),
	}
end

local function replay(): any
	local wide = 640
	local bars: { any } = {}
	local tally: { [number]: { [string]: number } } = {}
	local most = 1
	for _, said in DAY.said do
		local slot = math.floor(said.t / 10)
		local bar = tally[slot] or {}
		bar[said.group] = (bar[said.group] or 0) + 1
		bar.all = (bar.all or 0) + 1
		most = math.max(most, bar.all)
		tally[slot] = bar
	end
	for slot, bar in tally do
		local foot = 40
		local tall = math.sqrt(bar.all / most) * 36
		for _, id in { "talk", "control", "chats", "shared", "own" } do
			if bar[id] then
				local part = math.max(1, tall * bar[id] / bar.all)
				local x = slot * 10 / LENGTH * wide + 2
				table.insert(bars, { points = { x, foot, x, foot - part }, stroke = 3.5, color = `{GROUPS[id].color}/{if slot * 10 <= DAY.at then 100 else 30}` })
				foot -= part
			end
		end
	end
	local head = DAY.at / LENGTH * wide
	table.insert(bars, { points = { 0, 42, wide, 42 }, stroke = 2, color = `{GRAY}/30` })
	table.insert(bars, { points = { 0, 42, math.max(1, head), 42 }, stroke = 2, color = "accent" })
	return ui.row {
		height = 84, shrink = false, align = "center", style = { gap = 14, padding = { 0, 16 }, border = "top", border_color = "border", background = "secondary/40" },
		ui.row { width = 38, height = 38, shrink = false, align = "center", justify = "center", style = { radius = 999, background = "accent", color = "#ffffff" }, ui.icon { name = "pause", size = 17 } },
		ui.column { width = 84, shrink = false, style = { gap = 0 }, ui.text { clock(DAY.at), size = 15, weight = "semibold" }, small("Replay", "muted") },
		ui.row {
			width = wide, height = 52, shrink = false, gap = "none", ui.row { float = "fill", ui.paths { width = wide, height = 52, paths = bars } },
			at(head - 0.75, 2, ui.row { width = 1.5, height = 40, style = { background = "foreground" } }), at(head - 5, 37, disc(10, "accent")),
		},
		ui.spacer(), icon_button { icon = "history", size = "small", tooltip = "Skip quiet hours", msg = "x" },
	}
end

local function window(view: string): any
	return ui.column {
		width = W, height = 624, gap = "none", style = { background = "background" },
		toolbar(view), if view == "lanes" then lanes() else ui.row { gap = "none", shrink = false, height = BODY, map(), feed() }, replay(),
	}
end

return {
	ask = "agents talking to each other, at the size of a real day", width = W, height = 624,
	variants = {
		{ name = "Map", note = "You in the middle, a chat each around, what they share between them.", body = window "map" },
		{ name = "Lanes", note = "A lane for each chat: at work from a prompt to its reply.", body = window "lanes" },
	},
}
