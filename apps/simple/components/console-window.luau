-- What the user's services report, live: a console of CI runs, alerts and
-- messages, as a page, a narrow panel or a board. It asks the `events`
-- provider, which asks the user before a window's first look, so this says
-- where that stands too. It is made of the `console-*` components: for one of
-- your own, copy this file and change what it draws.

local console_board = use "console-board"
local console_format = use "console-format"
local console_lines = use "console-lines"
local console_log = use "console-log"
local console_problem = use "console-problem"
local console_problems = use "console-problems"
local console_sources = use "console-sources"
local empty_state = use "empty-state"
local format: any = console_format {}
local lines: any = console_lines {}
local mono = lines.mono

type Props = { id: string?, look: string?, only: string?, title: string?, clock: any? }

type State = {
	id: string,
	-- The cursor: on a line of the log, or on a problem. Nil follows the tail.
	at: string?,
	moves: number,
	-- The problem opened, in place of the log.
	open: string?,
	board: boolean,
	finding: boolean,
	words: string,
	-- Only this source's.
	source: string?,
	-- Changes to go back to the tail.
	bottom: number,
	tail: boolean,
	-- Counts what was heard, so each draws.
	heard: number,
}

-- What the provider last said, and the time, by the component's id. Not in the
-- state, which Moonframe saves to disk: it is asked again at each launch.
local logs: { [string]: any } = {}
local times: { [string]: number } = {}

local KEYS: any = {
	j = "down", down = "down", k = "up", up = "up", enter = "enter", escape = "escape",
	o = "web", z = "snooze", b = "board", s = "source", r = "refresh", g = "tail", ["/"] = "find",
}
for index = 1, 9 do
	KEYS[tostring(index)] = { nth = index }
end

local SNOOZE = 24

local function ask(msg: any): any
	return { to = "provider:events", msg = msg }
end

local function show(state: State, again: boolean?): any
	return ask { show = { words = state.words }, again = again }
end

-- A mod has no clock: in a minute, what time it is, for how long a problem has
-- lasted. It runs only while one does and this is on screen.
local function minute(state: State): { any }
	local log = logs[state.id]
	if not log or #(log.problems or {}) == 0 then
		return {}
	end
	return { { to = "provider:clock", msg = { start = `console-{state.id}`, seconds = 60 } } }
end

local function names(log: any): { [string]: string }
	local found: { [string]: string } = { ["local"] = "here" }
	for _, one in log.sources or {} do
		found[one.id] = one.title
	end
	return found
end

-- Of a list, what this console is about: one source, and with `only` the
-- things with that in their name.
local function shown(state: State, props: Props, list: { any }?): { any }
	local found: { any } = {}
	for _, one in list or {} do
		local wanted = state.source == nil or one.source == state.source
		if wanted and props.only and not string.find(`{one.thing} {one.title}`, props.only, 1, true) then
			wanted = false
		end
		if wanted then
			table.insert(found, one)
		end
	end
	return found
end

local function find(list: { any }?, id: any): (any, number?)
	for index, one in list or {} do
		if one.id == id then
			return one, index
		end
	end
	return nil, nil
end

-- What the cursor goes through, from the top down: the log's lines, the newest
-- last, then the problems.
local function move(state: State, props: Props, log: any, step: number)
	local list: { any } = {}
	local problems = shown(state, props, log.problems)
	local told = if state.board then {} else shown(state, props, log.lines)
	for index = #told, 1, -1 do
		table.insert(list, told[index])
	end
	table.move(problems, 1, #problems, #list + 1, list)
	local _, at = find(list, state.at)
	local to = if at then at + step elseif step > 0 then #list - #problems + 1 else #list
	local one = list[math.clamp(to, 1, math.max(#list, 1))]
	if one then
		state.at = one.id
		state.moves += 1
	end
end

-- The problem under the cursor, or the one a line of the log is of.
local function problem(state: State, log: any): any
	local id = state.open or state.at
	local found = find(log.problems, id)
	if found then
		return found
	end
	local line = find(log.lines, id)
	for _, one in log.problems or {} do
		if line and one.source == line.source and one.thing == line.thing then
			return one
		end
	end
	return nil
end

local function browse(one: any): { any }?
	return if one and one.url then { { to = "app:open", msg = one.url } } else nil
end

-- Opens the problem a line or a click stands for, else its page on the web.
local function opened(state: State, log: any, id: any): { any }?
	state.at, state.open, state.moves = id, nil, state.moves + 1
	local one = problem(state, log)
	if one then
		state.open = one.id
		return nil
	end
	return browse(find(log.lines, id))
end

local function pressed(state: State, props: Props, log: any, msg: string): { any }?
	if msg == "down" or msg == "up" then
		local step = if msg == "down" then 1 else -1
		if not state.open then
			move(state, props, log, step)
			return nil
		end
		-- Goes through the problems while one is open.
		local list = shown(state, props, log.problems)
		local _, at = find(list, state.open)
		local one = list[(at or 0) + step]
		state.open = if one then one.id else state.open
		state.at = state.open
	elseif msg == "enter" then
		return state.at and opened(state, log, state.at) or nil
	elseif msg == "web" then
		return browse(find(log.lines, state.at) or problem(state, log))
	elseif msg == "snooze" then
		local one = problem(state, log)
		return one and { ask { snooze = { id = one.id, hours = if one.snoozed then 0 else SNOOZE } } } or nil
	elseif msg == "board" then
		state.board, state.open = not state.board, nil
	elseif msg == "source" then
		local _, at = find(log.sources, state.source)
		local one = (log.sources or {})[(at or 0) + 1]
		state.source, state.at = one and one.id, nil
	elseif msg == "refresh" then
		return { ask { refresh = true } }
	elseif msg == "tail" then
		state.at, state.open = nil, nil
		state.bottom += 1
	elseif msg == "find" then
		state.finding, state.open, state.board = true, nil, false
	elseif msg == "escape" then
		if state.open then
			state.open = nil
		elseif state.finding or state.words ~= "" then
			state.finding, state.words = false, ""
			return { show(state) }
		elseif state.at then
			state.at = nil
			state.bottom += 1
		else
			state.source, state.board = nil, false
		end
	end
	return nil
end

-- Why there is no log to draw, and what would change that.
local function instead(log: any): any
	local title, message = "No events to show", log.error
	local action: string? = "Try Again"
	if log.state == "asking" then
		title, message, action = "May this window read your events?", "Answer the question the app shows.", nil
	elseif log.state == "refused" then
		title, message, action = "Your events are not shared", "This window can't read them until you allow it.", "Allow…"
	elseif log.state == "off" then
		title, message, action = "Your events are not shared", "You turned this window off. Turn it on in Settings, Connections.", nil
	elseif log.state == "empty" then
		title = "Nothing is connected yet"
		message = "GitHub Actions, Grafana, Cloudflare, an ntfy topic or any webhook: add one in Settings, Connections, Add."
		action = nil
	end
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		if log.state == "loading" then ui.text { "Reading your events…", tone = "muted" } else empty_state { icon = "activity", title = title, message = message, action = action, msg = "again" },
	}
end

local function side(state: State, props: Props, log: any, clock: any): any
	local problems: { any } = {}
	for _, one in shown(state, props, log.problems) do
		if not one.snoozed then
			table.insert(problems, one)
		end
	end
	return ui.column {
		grow = true,
		gap = "none",
		lines.strip(mono(props.title or "CONSOLE", nil, "bold"), ui.spacer(), console_sources { sources = log.sources or {}, look = "count" }),
		console_problems { problems = problems, now = times[state.id], look = "pairs", event = "web" },
		lines.rule(mono(if #problems == 0 then "ALL CLEAR" else "LOG", "muted", "bold")),
		console_log {
			id = `{state.id}-log`, lines = shown(state, props, log.lines), narrow = true,
			zone = clock.zone, today = clock.day, event = "web", empty = "Quiet so far.",
		},
	}
end

local function page(state: State, props: Props, log: any, clock: any): any
	local problems = shown(state, props, log.problems)
	local awake = 0
	for _, one in problems do
		awake += if one.snoozed then 0 else 1
	end
	local named = names(log)
	local one = state.open and problem(state, log)
	local count = if awake == 0 then "all clear" elseif awake == 1 then "1 problem" else `{awake} problems`

	local body: any
	if one then
		body = console_problem {
			problem = one,
			now = times[state.id],
			zone = clock.zone,
			today = clock.day,
			facts = { { "From", named[one.source] or one.source } },
			actions = {
				{ "o", "open in the browser", "web" },
				{ "z", if one.snoozed then "wake" else "snooze a day", "snooze" },
				{ "esc", "back", "escape" },
			},
		}
	elseif state.board then
		body = console_board { things = format.things(shown(state, props, log.lines)), names = named, zone = clock.zone, event = "thing" }
	else
		body = console_log {
			id = `{state.id}-log`,
			lines = shown(state, props, log.lines),
			names = named,
			zone = clock.zone,
			today = clock.day,
			follow = true,
			bottom = state.bottom,
			at_end = "tailed",
			event = "line",
			selected = state.at,
			reveal = if state.at then state.moves else nil,
			empty = if state.words ~= "" then "Nothing with those words." else "Quiet so far.",
		}
	end

	return ui.column {
		grow = true,
		gap = "none",
		keys = KEYS,
		lines.strip(
			mono(props.title or "CONSOLE", nil, "bold"),
			mono(count),
			if state.source then mono(`only {named[state.source] or state.source}`) else false,
			if not state.tail and not one and not state.board then ui.row { hug = true, shrink = false, msg = "tail", mono("↓ g, newest") } else false,
			ui.spacer(),
			console_sources { sources = log.sources or {} }
		),
		console_sources { sources = log.sources or {}, look = "trouble", zone = clock.zone, event = "seen" },
		body,
		if state.finding or state.words ~= ""
			then ui.row {
				height = 26,
				shrink = false,
				align = "center",
				style = { gap = 8, padding = { 0, 8 } },
				mono("/", "muted"),
				ui.input { id = `{state.id}-find`, value = state.words, focus = state.finding, change = "words", submit = "found", placeholder = "words to find" },
			}
			else false,
		not one and console_problems { problems = problems, now = times[state.id], event = "problem", selected = state.at, numbered = true },
		lines.keys {
			{ "j/k", "move" },
			{ "enter", "open", "enter" },
			{ "o", "browser", "web" },
			{ "z", "snooze", "snooze" },
			{ "b", if state.board then "log" else "board", "board" },
			{ "s", "source", "source" },
			{ "/", "search", "find" },
			{ "r", "refresh", "refresh" },
		},
	}
end

return component {
	title = "Console Window",
	category = "Simple",
	icon = "square-terminal",
	description = "What the user's services report, live: CI runs, alerts and messages as a console's log, with what is wrong now.",
	when = "Seeing builds, alerts and webhooks of the services the user connected (GitHub Actions, Grafana, Cloudflare, ntfy). It fetches them itself: write none in the file. To draw lines of your own use `console-log`.",
	props = {
		["id"] = "an id of its own",
		["look"] = "\"page\" (default), the log with keys and details, \"board\", the same opened on everything watched, or \"side\", a narrow panel",
		["only"] = "only what has this in its name, such as \"acme/shop\" or \"/main\"",
		["title"] = "what its title bar says, if not CONSOLE",
		["clock"] = "`app.clock`, for the user's own hours",
	},
	example = { id = "example", look = "page" },

	init = function(previous: State?, props: Props)
		local was: any = previous or {}
		local state: State = {
			id = props.id or "console", at = nil, moves = 0, open = nil, finding = false, words = "",
			board = if previous then was.board == true else props.look == "board",
			source = was.source, bottom = was.bottom or 0, tail = true, heard = was.heard or 0,
		}
		return state, { show(state) }
	end,

	leave = function(state: State): { any }
		return { ask { leave = true }, { to = "provider:clock", msg = { stop = `console-{state.id}` } } }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local log = logs[state.id] or {}
		if msg == "again" then
			return state, { show(state, true) }
		elseif type(msg) == "string" then
			return state, pressed(state, props, log, msg)
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.events then
			logs[state.id] = msg.events
			times[state.id] = msg.events.now
			state.heard += 1
			return state, minute(state)
		elseif msg.clock then
			if not msg.done then
				return nil, nil
			end
			return state, { { to = "provider:clock", msg = { stamp = state.heard } } }
		elseif msg.stamp then
			times[state.id] = msg.at
			state.heard += 1
			return state, minute(state)
		elseif msg.nth then
			local one = shown(state, props, log.problems)[msg.nth]
			if one then
				state.open, state.at = one.id, one.id
			end
		elseif msg.web then
			return state, browse(find(log.lines, msg.web) or find(log.problems, msg.web))
		elseif msg.line then
			-- A click picks a line; on the one picked, it opens.
			if state.at == msg.line then
				return state, opened(state, log, msg.line)
			end
			state.at, state.moves = msg.line, state.moves + 1
		elseif msg.problem then
			state.at, state.open = msg.problem, msg.problem
		elseif msg.thing then
			for _, list in { log.problems or {}, log.lines or {} } do
				for _, one in list do
					if `{one.source}/{one.thing}` == msg.thing then
						return state, opened(state, log, one.id)
					end
				end
			end
		elseif msg.seen then
			return state, { ask { seen = msg.seen } }
		elseif msg.msg == "words" then
			state.at, state.words = nil, msg.value or ""
			return state, { show(state) }
		elseif msg.msg == "found" then
			state.finding = false
		elseif msg.msg == "tailed" then
			state.tail = msg.at_end ~= false
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		local log = logs[state.id] or { state = "loading" }
		if log.state ~= "ready" then
			return instead(log)
		end
		local clock = props.clock or {}
		return if props.look == "side" then side(state, props, log, clock) else page(state, props, log, clock)
	end,
}
