-- Every agent session over the last days, on this computer and the others
-- Sheprd knows, as a map: who worked, on what, and who started whom.
-- `ui.agent_map` lays it out, draws and plays it in Rust; this draws what is
-- beside it, out of the few rows the map tells as its playhead moves
-- (`AgentMapNow`).
--
-- A search finds sessions by title and project in the map itself, and by what
-- was said in them through `provider:past`, as `chats-window` does; the map
-- keeps those bright.
--
-- `provider:runs` reads the logs, once the map is on screen and asks (`look`).
-- The board and the rows stay out of the state, which is saved to disk: they
-- hold titles, and are read again anyway.

local agents_found = use "agents-found"
local empty_state = use "empty-state"
local icon_button = use "icon-button"
local menu = use "menu"
local progress = use "progress"
local search_field = use "search-field"
local segmented = use "segmented"

local WEEK = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }
local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }

local function date_parts(date: string): (number, number, number)
	local year, month, day = string.match(date, "^(%d+)-(%d+)-(%d+)")
	return tonumber(year or "") or 1970, tonumber(month or "") or 1, tonumber(day or "") or 1
end

local function day_number(date: string): number
	local year, month, day = date_parts(date)
	if month <= 2 then year -= 1 end
	local era = year // 400
	local of_era = year - era * 400
	local of_year = (153 * ((month + 9) % 12) + 2) // 5 + day - 1
	return era * 146097 + of_era * 365 + of_era // 4 - of_era // 100 + of_year - 719468
end

local function when_of(at: string, today: string?): string
	local date, time = string.sub(at, 1, 10), string.sub(at, 12, 16)
	if not today or date == today then
		return time
	elseif day_number(today) - day_number(date) < 7 then
		return `{string.sub(WEEK[(day_number(date) + 3) % 7 + 1], 1, 2)} {time}`
	end
	local year, month, day = date_parts(date)
	return if string.sub(today, 1, 4) == string.sub(date, 1, 4) then `{MONTHS[month]} {day}` else `{MONTHS[month]} {year}`
end

local function key_of(id: string): string
	return string.sub((string.gsub(id, "[^%w_-]", "-")), -60)
end

local DAYS = 7
-- Under these widths of the window the lists beside the map give it their room.
local BOTH, ONE = 1080, 760
-- How many times faster it plays: a click on the button goes to the next.
local SPEEDS = { 1, 2, 5, 10 }
-- The fewest letters looked for, and the most older chats listed.
local SHORT, OLDER = 2, 100

-- A video of the days shown, for as long as the note about it is there.
type Film = {
	-- The map makes one for each new number.
	seq: number,
	-- The file the user named, and whether the video says what is what.
	to: string,
	names: boolean,
	-- From 0 to 1, until it is made.
	progress: number,
	done: boolean?,
	problem: string?,
}

type State = {
	group: "project" | "app" | "host",
	-- How many computers the sessions ran on.
	hosts: number,
	days: number,
	only: string?,
	selected: string?,
	-- While it searches: the one picked shows up close, instead of the list.
	open: boolean?,
	-- The search field takes the keyboard as this turns true.
	focus: boolean?,
	playing: boolean,
	-- One of `SPEEDS`.
	speed: number,
	camera: any,
	-- The share button's menu is open.
	sharing: boolean?,
	film: Film?,
	films: number,
	-- What `runs` last said is newer; the map asks for it while it is drawn.
	stale: any,
	error: string?,
	-- Counts what the locals below were given, so the view draws them.
	told: number,
	loaded: boolean,
}

local board: any = nil
local now: AgentMapNow? = nil

-- What is searched for and found. Not in the state either: it holds what was
-- said in chats.
type Search = {
	words: string,
	-- Numbers the questions, so an answer to an older one is dropped.
	seq: number,
	-- The sessions the words were said in, as the map calls them, and what was
	-- said around them.
	ids: { string },
	said: { [string]: any },
	-- Chats older than the days shown, once asked for.
	older: { any }?,
	looking: boolean,
	looked: number,
	total: number,
	-- What was said in the one that is open.
	page: any,
	reading: boolean?,
	problem: string?,
}

local function blank(words: string, seq: number): Search
	return { words = words, seq = seq, ids = {}, said = {}, looking = false, looked = 0, total = 0 }
end

local search: Search = blank("", 0)

local function searching(): boolean
	return (utf8.len(search.words) or 0) >= SHORT
end

local function spent(seconds: number): string
	if seconds < 60 then return "<1m" end
	local minutes = seconds // 60
	if minutes < 60 then return `{minutes}m` end
	local hours = minutes // 60
	if hours < 10 then return `{hours}h {minutes % 60}m` end
	return if hours < 48 then `{hours}h` else `{hours // 24}d {hours % 24}h`
end

local function small(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", truncate = true }
end

local function heading(text: string, count: number?): Element
	return ui.row {
		class = "agents-heading", shrink = false, align = "center",
		ui.text { text, size = "small", weight = "semibold" },
		count and small(tostring(count)),
	}
end

local function dot(color: string?, working: boolean): Element
	return ui.row { width = 8, height = 8, shrink = false, style = { background = color or "muted-foreground", radius = 999, opacity = if working then 1 else 0.45 } }
end

local function session(row: AgentMapRow): Element
	local about = if row.working then `{row.project} · {spent(row.since)}` else `{row.project} · {spent(row.since)} ago`
	return ui.row {
		class = "agents-row", shrink = false, align = "center",
		msg = { selected = row.id }, tooltip = row.title,
		dot(row.color, row.working),
		ui.column {
			grow = true, gap = "none",
			ui.text { row.title, truncate = true },
			small(if row.count then `{about} · {row.count} messages` else about),
		},
	}
end

local function add(list: { Element }, title: string, rows: { AgentMapRow }, count: number?)
	if #rows == 0 then return end
	table.insert(list, heading(title, count))
	for _, row in rows do
		table.insert(list, session(row))
	end
	if count and count > #rows then
		table.insert(list, small(`and {count - #rows} more`))
	end
end

-- Where the time went, those that worked most first. A click keeps one bright.
local function groups(state: State, told: AgentMapNow): Element
	local rows: { Element } = {}
	local most = math.max(1, told.groups[1] and told.groups[1].seconds or 1)
	for _, group in told.groups do
		local on = state.only == group.key
		table.insert(rows, ui.column {
			class = "agents-row", shrink = false, gap = "small", selected = on, tooltip = group.key,
			msg = { only = if on then false else group.key },
			ui.row {
				align = "center",
				ui.row { grow = true, ui.text { group.key, truncate = true } },
				group.working > 0 and ui.text { tostring(group.working), size = "small", tone = "accent" },
				small(spent(group.seconds)),
			},
			ui.row {
				class = "agents-share", height = 3,
				ui.row { height = 3, width = math.max(2, group.seconds / most * 164), style = { background = group.color or "accent", radius = 999 } },
			},
		})
	end
	return ui.column {
		class = "agents-side", width = 200, shrink = false, scroll = true, gap = "none",
		heading(`{spent(told.seconds)} of work`),
		table.unpack(rows),
	}
end

local function lists(told: AgentMapNow): { Element }
	local rows: { Element } = {}
	add(rows, "Working", told.working, told.working_count)
	add(rows, "Recent", told.recent)
	if #rows == 0 then
		table.insert(rows, small "Nothing had worked yet by then.")
	end
	return rows
end

-- The chat app and session of one `provider:past` can carry on.
local function past(id: string): (string?, string?)
	return string.match(id, "^past:([^:]+):(.+)$")
end

-- Looks for the words in what was said in the days shown, or in every chat.
local function look_for(state: State, everywhere: boolean?): { any }
	search.seq += 1
	search.looking, search.looked, search.total, search.problem = true, 0, 0, nil
	return { { to = "provider:past", msg = {
		find = true, words = search.words, id = `{if everywhere then "older" else "found"}:{search.seq}`,
		-- By the calendar, where the map goes back by the hour.
		days = if everywhere then nil else state.days + 1,
	} } }
end

local function stop_looking(): { any }
	local was = search.looking
	search.looking = false
	return if was then { { to = "provider:past", msg = { stop = true } } } else {}
end

local function look_again(state: State, words: string): { any }
	local before = searching()
	local stopped = stop_looking()
	search = blank(words, search.seq + 1)
	state.told += 1
	if before or searching() then
		state.selected, state.open = nil, false
	end
	return if searching() then look_for(state) else stopped
end

-- Reads where the words were said in the session `id`, if that can be.
local function read(id: string): { any }
	search.page, search.reading = nil, false
	local app, session = past(id)
	if not (searching() and app) then
		return {}
	end
	search.reading = true
	return { { to = "provider:past", msg = { read = { app = app, session = session }, words = search.words, id = `read:{id}` } } }
end

-- The chats listed over the older ones, or counted there where that list has
-- no room for them: they take no place among those.
local function listed_above(): { [string]: boolean }
	local listed: { [string]: boolean } = {}
	local found = now and now.found
	if not found then
		return listed
	end
	for _, rows in { found.titled, found.said } do
		for _, row in rows do
			listed[row.id] = true
		end
	end
	for _, id in found.unlisted do
		listed[id] = true
	end
	return listed
end

-- An answer of `provider:past`; nil when it is to nothing asked here.
local function answered(state: State, msg: any): { any }?
	local kind, rest = string.match(msg.reply, "^(%a+):(.+)$")
	if kind == "read" then
		if state.open and state.selected == rest then
			search.reading = false
			search.page = if msg.ok then { messages = msg.messages or {} } else nil
			state.told += 1
		end
		return {}
	elseif kind ~= "found" and kind ~= "older" then
		return nil
	elseif tonumber(rest) ~= search.seq then
		return {}
	end
	state.told += 1
	if not msg.ok then
		search.looking, search.problem = false, msg.error or "The search did not work."
		return {}
	end
	search.looked, search.total = msg.looked or 0, msg.total or 0
	search.looking = not msg.done
	local ids = table.clone(search.ids)
	local listed = if kind == "older" then listed_above() else {}
	for _, row in msg.rows or {} do
		-- What was copied from another computer is another session here.
		if row.computer then continue end
		local id = `past:{row.app}:{row.session}`
		if kind == "found" then
			-- The map leaves out the start for what can't be carried on.
			table.insert(ids, id)
			table.insert(ids, `{row.app}:{row.session}`)
		elseif search.older and #search.older < OLDER and not listed[id] then
			table.insert(search.older, { id = id, title = row.title, project = row.project, app = row.name, when = when_of(row.at, msg.today), can = not row.gone })
		end
		if row.found then
			local said = { before = row.before, found = row.found, after = row.after }
			search.said[id], search.said[`{row.app}:{row.session}`] = said, said
		end
	end
	-- Another table, so the map is told.
	search.ids = ids
	return if search.older and #search.older >= OLDER then stop_looking() else {}
end

-- The rows of the search as they are listed, and those not on the map.
local function results(told: AgentMapNow): ({ any }, { any })
	local shown: { [string]: boolean } = {}
	local groups: { any } = {}
	local found = told.found
	local function group(title: string, rows: { AgentMapRow }, count: number)
		local list: { any } = {}
		for _, row in rows do
			shown[row.id] = true
			table.insert(list, {
				id = row.id, title = row.title, project = row.project, host = row.host, color = row.color, can = past(row.id) ~= nil,
				when = if row.working then `working for {spent(row.since)}` else `{spent(row.since)} ago`,
			})
		end
		table.insert(groups, { title = title, rows = list, count = count })
	end
	if found then
		group("In titles and projects", found.titled, found.titled_count)
		group("In what was said", found.said, found.said_count)
	end
	local older: { any } = {}
	for _, row in search.older or {} do
		if not shown[row.id] then
			table.insert(older, row)
		end
	end
	table.insert(groups, { title = "Older chats", rows = older, count = #older })
	return groups, older
end

local function step(state: State, by: number)
	local ids: { string } = {}
	if now then
		for _, group in (results(now)) do
			for _, row in group.rows do
				table.insert(ids, row.id)
			end
		end
	end
	local at = (state.selected and table.find(ids, state.selected)) or (if by > 0 then 0 else 2)
	state.selected, state.open = ids[math.clamp(at + by, 1, math.max(#ids, 1))], false
end

local function carry_on(id: string): { any }
	-- The provider asks the shell, which opens it as a chat of its own.
	local app, session = past(id)
	return { { to = "provider:past", msg = { carry_on = { app = app, session = session } } } }
end

-- What `msg` does to the search, and what to send; nil when it is not about it.
local function searched(state: State, msg: any): { any }?
	if msg.query and not msg.topic then
		local words = msg.value or ""
		return if words == search.words then {} else look_again(state, words)
	elseif msg.open then
		state.selected, state.open = msg.open, true
		return read(msg.open)
	elseif msg.selected and searching() then
		-- A bubble, or one of those listed with the open one.
		state.selected, state.open = msg.selected, true
		return read(msg.selected)
	elseif msg.back then
		state.open = false
	elseif msg.older then
		search.older = {}
		state.told += 1
		return look_for(state, true)
	elseif type(msg.reply) == "string" then
		return answered(state, msg)
	elseif msg.topic then
		-- ⌘F, which the shell hears.
		local value = msg.value
		state.focus = state.focus or (msg.topic == "shell/find" and type(value) == "table" and value.app == "agents")
	elseif msg.find == "left" then
		state.focus = false
	elseif msg.find == "clear" then
		if state.open and searching() then
			state.open = false
			return {}
		end
		return look_again(state, "")
	elseif not msg.find or not searching() then
		return if msg.find then {} else nil
	elseif msg.find == "go" and state.selected then
		if past(state.selected) then
			return carry_on(state.selected)
		end
		state.open = true
	else
		step(state, if msg.find == "up" then -1 else 1)
	end
	return {}
end

local function found_list(state: State, told: AgentMapNow): { Element }
	local groups = results(told)
	local none = true
	for _, group in groups do
		none = none and #group.rows == 0
	end
	local rows: { Element } = {
		agents_found { groups = groups, words = search.words, said = search.said, selected = state.selected, hosts = state.hosts > 1 },
	}
	if search.problem then
		table.insert(rows, ui.row { class = "agents-heading", shrink = false, ui.text { search.problem, size = "small", tone = "danger", wrap = true } })
	elseif search.looking then
		table.insert(rows, ui.row { class = "agents-heading", shrink = false, small(if search.total > 0 then `Looking in what was said: {search.looked} of {search.total}` else "Looking in what was said…") })
	elseif none then
		table.insert(rows, ui.row { class = "agents-heading", shrink = false, small(if search.older then "No chat has these words." else `Nothing in {if state.days == 1 then "this day" else `these {state.days} days`}.`) })
	end
	if not search.older and not search.looking then
		table.insert(rows, ui.row { class = "agents-heading", shrink = false, ui.button { "Search Older Chats", small = true, variant = "ghost", icon = "history", msg = { older = true } } })
	end
	return rows
end

-- What was said around the words in the open one.
local function said_there(name: string): Element?
	if search.page then
		return agents_found { page = search.page, name = name }
	end
	return if search.reading then ui.row { class = "agents-heading", shrink = false, small "Reading the chat…" } else nil
end

-- An older chat, which the map knows nothing of.
local function older_detail(row: any): { Element }
	local rows: { Element } = {
		ui.row {
			class = "agents-heading", shrink = false, align = "center",
			icon_button { icon = "arrow-left", size = "small", tooltip = "All results", msg = { back = true } },
			small(row.when),
		},
		ui.column {
			class = "agents-detail", shrink = false,
			ui.text { row.title, weight = "semibold", wrap = true },
			small(`{row.project} · {row.app}`),
			if row.can then ui.row { ui.button { "Carry On Here", small = true, variant = "outline", icon = "message-square", tooltip = "Go on with it as a chat in Simple", msg = { carry_on = row.id } } } else small "Its folder is gone",
		},
	}
	local excerpt = said_there(row.app)
	if excerpt then
		table.insert(rows, excerpt)
	end
	return rows
end

local function detail(state: State, told: any): { Element }
	local row = told.row
	local app = past(row.id)
	local rows: { Element } = {
		ui.row {
			class = "agents-heading", shrink = false, align = "center",
			icon_button { icon = "arrow-left", size = "small", tooltip = if searching() then "All results" else "All sessions", msg = if searching() then { back = true } else { selected = false } },
			small(if row.working then `Working for {spent(row.since)}` else `Idle for {spent(row.since)}`, if row.working then "accent" else nil),
		},
		ui.column {
			class = "agents-detail", shrink = false,
			ui.row { align = "center", dot(row.color, row.working), ui.column { grow = true, ui.text { row.title, weight = "semibold", wrap = true } } },
			small(`{row.project} · {row.app}{if state.hosts > 1 then ` · {row.host}` else ""}`),
			small(`{spent(told.seconds)} of work since {told.started}`),
			app and ui.row { ui.button { "Carry On Here", small = true, variant = "outline", icon = "message-square", tooltip = "Go on with it as a chat in Simple", msg = { carry_on = row.id } } },
		},
	}
	local excerpt = searching() and said_there(row.app)
	if excerpt then
		table.insert(rows, excerpt)
	end
	if told.parent then
		add(rows, "Started by", { told.parent })
	end
	add(rows, "Started", told.children, told.children_count)
	add(rows, "Wrote with", told.with)
	return rows
end

-- What is beside the map: the search, and under it what it found, one session
-- up close, or what worked lately.
local function beside(state: State, told: AgentMapNow): Element
	local rows: { Element }? = nil
	if searching() then
		local one = told.detail
		if state.open and one and one.row.id == state.selected then
			rows = detail(state, one)
		elseif state.open then
			for _, row in search.older or {} do
				rows = if row.id == state.selected then older_detail(row) else rows
			end
		end
		rows = rows or found_list(state, told)
	end
	return ui.column {
		width = 290, shrink = false, gap = "none",
		ui.row {
			class = "agents-search", shrink = false,
			search_field {
				id = "search", value = search.words, placeholder = "Search sessions", icon = true, grow = true,
				shortcut = if search.words == "" then "secondary-f" else nil, focus = state.focus == true,
				change = { query = true }, submit = { find = "go" }, cancel = { find = "clear" },
				previous = { find = "up" }, next = { find = "down" }, blur = { find = "left" },
			},
		},
		ui.column {
			class = "agents-side", grow = true, scroll = true, gap = "none",
			-- The arrows keep the one picked in sight.
			scroll_to = if searching() and not state.open and state.selected then key_of(state.selected) else nil,
			table.unpack(rows or (if told.detail then detail(state, told.detail) else lists(told))),
		},
	}
end

-- The one after `speed`, and the first after the last.
local function faster(speed: number): number
	return SPEEDS[(table.find(SPEEDS, speed) or 0) % #SPEEDS + 1]
end

-- What `msg` does to the video, and what to send; nil when it is not about it.
local function filmed(state: State, msg: any): { any }?
	local film = state.film
	if msg.share ~= nil then
		state.sharing = msg.share
	elseif msg.save_film then
		state.sharing = false
		local names = msg.save_film == "names"
		return { { to = "app:pick", msg = { kind = "save", name = "Agents.mp4", folder = "~/Movies", reply = { film_to = true, names = names } } } }
	elseif msg.film_to then
		local path: string? = msg.path
		if path then
			state.films += 1
			local made: Film = { seq = state.films, to = path, names = msg.names == true, progress = 0 }
			state.film = made
		end
	elseif msg.drop_film then
		-- One still being made stops.
		state.film = nil
	elseif msg.film then
		if film and film.seq == msg.film.seq then
			film.progress = msg.film.progress or film.progress
			film.done = msg.film.path ~= nil
			film.problem = msg.film.error
		end
	else
		return nil
	end
	return {}
end

local function share(state: State): Element
	local making = state.film ~= nil and not state.film.done and not state.film.problem
	return ui.popover {
		class = "agents-share-menu", open = state.sharing == true, dismiss = { share = false },
		side = "bottom", align = "end", width = 270,
		content = menu {
			event = "save_film",
			items = {
				{ id = "names", label = "Save Video…", icon = "film", subtitle = "Shows sessions and projects" },
				{ id = "nameless", label = "Save Video Without Names…", icon = "eye-off", subtitle = "Hides what they are called" },
			},
		},
		icon_button { icon = "share", size = "small", tooltip = "Share as a video", disabled = making, msg = { share = not state.sharing } },
	}
end

-- The map's `film`.
local function asked(film: Film?): { to: string, seq: any, names: boolean? }?
	return if film then { to = film.to, seq = film.seq, names = film.names } else nil
end

-- How far the video is, then where it went.
local function film_note(film: Film, app: any): Element
	local name = string.match(film.to, "([^/]+)$") or film.to
	local said: { any }
	if film.problem then
		said = { ui.row { grow = true, ui.text { `The video was not saved: {film.problem}`, size = "small", tone = "danger", wrap = true } } }
	elseif film.done then
		said = {
			ui.icon { name = "circle-check", size = "small", tone = "success" },
			ui.row { grow = true, ui.text { `{name} is saved`, size = "small", truncate = true } },
			(app.capabilities or {}).share and ui.button { "Share…", small = true, variant = "outline", to = "app:share", msg = { files = { film.to } } },
		}
	else
		said = { ui.row { grow = true, progress { value = film.progress, label = `Making {name}`, width = 320 } } }
	end
	table.insert(said, icon_button { icon = "x", size = "small", tooltip = if film.done or film.problem then "Dismiss" else "Cancel", msg = { drop_film = true } })
	return ui.row { class = "agents-film", shrink = false, align = "center", table.unpack(said) }
end

local function toolbar(state: State, told: AgentMapNow?, width: number, films: boolean): Element
	local by = { { id = "project", label = "Projects" }, { id = "app", label = "Agents" } }
	-- With one computer there is nothing to tell apart.
	if state.hosts > 1 or state.group == "host" then
		table.insert(by, { id = "host", label = "Computers" })
	end
	return ui.row {
		class = "agents-bar", shrink = false, align = "center",
		segmented { small = true, event = "group", selected = state.group, options = by },
		ui.spacer(),
		-- As wide whatever it says, so nothing beside it moves as it plays.
		told and ui.row { class = "agents-clock", shrink = false, justify = "end", ui.text { told.clock, size = "small", tone = if told.live then "muted" else "normal", weight = "medium" } },
		icon_button { icon = if state.playing then "pause" else "play", size = "small", tooltip = if state.playing then "Pause" else `Play the last {if state.days == 1 then "day" else `{state.days} days`}`, msg = { playing = not state.playing } },
		ui.button { `{state.speed}×`, class = "agents-speed", small = true, variant = if state.speed == 1 then "ghost" else "outline", tooltip = `Plays at {state.speed}×. Click for {faster(state.speed)}×`, msg = { speed = faster(state.speed) } },
		ui.button { "Live", small = true, variant = if told and not told.live then "outline" else "ghost", disabled = told ~= nil and told.live, msg = { camera = "live" } },
		ui.spacer(),
		segmented { small = true, event = "days", selected = tostring(state.days), options = { { id = "1", label = "1 day" }, { id = "2", label = "2 days" }, { id = "7", label = "7 days" } } },
		-- A pinch zooms too, where there is no room.
		width >= ONE and icon_button { icon = "minus", size = "small", tooltip = "Zoom out", msg = { camera = "out" } },
		width >= ONE and icon_button { icon = "plus", size = "small", tooltip = "Zoom in", msg = { camera = "in" } },
		icon_button { icon = "maximize", size = "small", tooltip = "Show all of it", msg = { camera = "fit" } },
		films and share(state),
	}
end

local CAMERAS: { [string]: any } = {
	live = { live = true }, fit = { fit = true }, ["in"] = { zoom_by = 1.4 }, out = { zoom_by = 1 / 1.4 },
}

return mod {
	title = "Agents",
	region = "activity",
	tab = { title = "Agents", icon = "waypoints" },
	guarded = true,
	subscribe = { "shell/find" },
	styles = {
		[".agents-bar"] = { padding = { 8, 12 }, gap = 8, border = "bottom", border_color = "border" },
		[".agents-clock"] = { width = 88 },
		[".agents-speed"] = { width = 48 },
		[".agents-film"] = { padding = { 8, 12 }, gap = 8, border = "bottom", border_color = "border" },
		[".agents-share-menu"] = { padding = 0, radius = 10 },
		[".agents-note"] = { padding = { 8, 12 } },
		[".agents-side"] = { padding = 8 },
		[".agents-search"] = { padding = { 10, 12, 2, 12 } },
		[".agents-heading"] = { padding = { 8, 8, 4, 8 }, gap = 6 },
		[".agents-row"] = { padding = { 6, 8 }, gap = 8, radius = 8 },
		[".agents-row:hover"] = { background = "list-hover" },
		[".agents-row:selected"] = { background = "accent/12" },
		[".agents-share"] = { background = "muted-foreground/15", radius = 999 },
		[".agents-detail"] = { padding = { 4, 8, 8, 8 }, gap = 8 },
	},

	init = function(previous: State?): State
		local was: any = previous or {}
		return {
			group = if was.group == "app" or was.group == "host" then was.group else "project",
			hosts = 1,
			days = if was.days == 1 or was.days == 7 then was.days else 2,
			playing = false,
			films = 0,
			speed = if table.find(SPEEDS, was.speed) then was.speed else 1,
			-- Anything new makes the map ask, once it is drawn.
			stale = "first",
			told = 0,
			loaded = false,
		}
	end,

	update = function(state: State, msg: any): (any, any)
		if type(msg) ~= "table" then
			return nil, nil
		end
		local sent = filmed(state, msg) or searched(state, msg)
		if sent then
			return state, sent
		elseif msg.now then
			now = msg.now
			state.told += 1
		elseif msg.look ~= nil then
			return state, { { to = "provider:runs", msg = { look = true, days = DAYS } } }
		elseif msg.runs then
			state.error = msg.runs.error
			if msg.runs.board then
				board = msg.runs.board
				state.hosts = msg.runs.hosts or 1
				state.loaded = true
			end
			state.told += 1
		elseif msg.runs_stale then
			state.stale = msg.runs_stale
		elseif msg.group then
			state.group, state.only = msg.group, nil
		elseif msg.days then
			state.days = tonumber(msg.days) or 2
			if searching() then
				return state, look_again(state, search.words)
			end
		elseif msg.only ~= nil then
			state.only = msg.only or nil
		elseif msg.selected ~= nil then
			state.selected = msg.selected or nil
		elseif msg.playing ~= nil then
			state.playing = msg.playing
		elseif msg.speed then
			state.speed = if table.find(SPEEDS, msg.speed) then msg.speed else 1
		elseif msg.camera then
			local camera = table.clone(CAMERAS[msg.camera])
			camera.seq = ((state.camera and state.camera.seq) or 0) + 1
			state.camera = camera
		elseif msg.carry_on then
			return state, carry_on(msg.carry_on)
		elseif msg.error then
			state.error = msg.error
		end
		return state, nil
	end,

	view = function(state: State, app: any, props: any): Element
		-- Only the one the shell shows.
		if not (props and props.shown) then
			return ui.column {}
		elseif not ((app.capabilities or {})["agent-map"] and app.runs) then
			return empty_state { icon = "waypoints", title = "No map here", hint = "This build of Simple cannot draw it." }
		end
		local told = if state.loaded and state.told > 0 then now else nil
		local width = app.window.width or 0
		return ui.column {
			grow = true, gap = "none",
			-- The system encodes it, on a Mac only so far.
			toolbar(state, told, width, told ~= nil and app.window.platform == "macos"),
			state.film and film_note(state.film, app),
			state.error and ui.row { class = "agents-note", shrink = false, ui.text { state.error, size = "small", tone = "danger", wrap = true } },
			ui.row {
				grow = true, gap = "none", align = "stretch",
				told and width >= BOTH and groups(state, told),
				ui.column {
					grow = true, gap = "none",
					not state.loaded and not state.error and ui.row { class = "agents-note", shrink = false, small "Reading what your agents did…" },
					ui.agent_map {
						id = "map", data = board, group = state.group, days = state.days, only = state.only,
						find = if searching() then { words = search.words, said = search.ids } else nil,
						selected = state.selected, playing = state.playing, speed = state.speed, camera = state.camera, stale = state.stale,
						film = asked(state.film),
					},
				},
				told and (width >= ONE or state.focus or searching()) and beside(state, told),
			},
		}
	end,
}
