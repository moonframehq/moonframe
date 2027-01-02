-- The events of every stream, newest first, with search, and the open one
-- whole: what it says, which plugin it came from and who heard it.
--
-- `provider:events` answers `show` for the app's own pages only, from `init`
-- until `leave`. What it tells may be private, so it stays out of the state,
-- which is saved to disk.

local empty_state = use "empty-state"
local filter_dropdown = use "filter-dropdown"
local icon_button = use "icon-button"
local search_field = use "search-field"
local segmented = use "segmented"

type Props = { width: number?, flow: boolean? }
type Shown = {
	stream: string,
	seq: number,
	-- The mod that published it, and its package: "" for the app's or the
	-- user's own.
	by: string,
	package: string,
	-- "2026-12-24" and "09:30:00", where the user is.
	day: string,
	time: string,
	preview: string,
}
type State = {
	find: string,
	stream: string?,
	open: { stream: string, seq: number }?,
	limit: number,
	-- There are more, and no more are told.
	full: boolean?,
	-- Who sent to whom over the last `days`, instead of the list.
	flow: boolean?,
	days: number?,
	picking: boolean?,
	-- Counts what `log` was given, so that it is drawn.
	told: number,
}

local log: any = nil

local STEP = 200
-- The open event stands beside the list from this width on, else over it.
local WIDE, BESIDE = 860, 400
local ROW = 52
local DAYS = 1
local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }

local function note(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

local function ask(state: State): { any }
	local show: any = { find = state.find, stream = state.stream }
	if state.flow then
		show.flow = state.days or DAYS
	else
		show.limit, show.open = state.limit, state.open
	end
	return { { to = "provider:events", msg = { show = show } } }
end

local function when(event: any, whole: boolean?): string
	if event.day == log.today and not whole then
		return event.time
	end
	local year, month, day = string.match(event.day, "^(%d+)-(%d+)-(%d+)$")
	local name = MONTHS[tonumber(month) or 0] or month
	return if whole then `{name} {tonumber(day)}, {year}, {event.time}` else `{name} {tonumber(day)}, {string.sub(event.time, 1, 5)}`
end

-- `packages/github.com/ada/weather` is Weather's package.
local function plugin(package: string): string
	return string.match(package, "([^/]+)/*$") or package
end

local function row(event: Shown, open: boolean): Element
	return ui.row {
		class = "event-row", height = ROW, align = "center", selected = open,
		msg = { open = { stream = event.stream, seq = event.seq } },
		ui.icon { name = "radio", tone = "muted" },
		ui.column {
			grow = true, gap = "none",
			ui.row {
				align = "center",
				ui.text { event.stream, weight = "medium", truncate = true },
				ui.text { `#{event.seq}`, size = "small", tone = "muted", wrap = false },
				event.package ~= "" and ui.text { `from {plugin(event.package)}`, size = "small", tone = "muted", truncate = true },
			},
			ui.text { event.preview, class = "event-preview", truncate = true },
		},
		ui.text { when(event), size = "small", tone = "muted", wrap = false },
	}
end

local function field(label: string, value: string, detail: string?): Element
	return ui.column {
		shrink = false, gap = "none",
		note(label),
		ui.text { value, wrap = true },
		detail and note(detail),
	}
end

local function follower(one: any): Element
	local icon, says = "clock", "Not told of it yet"
	if one.past then
		icon, says = "check", "Nothing left to hear of it"
	elseif one.attempts > 0 then
		says = `Told, not acknowledged: {one.attempts} of {one.of} tries`
	end
	if one.aside > 0 then
		says ..= ` · {one.aside} set aside in this stream so far`
	end
	-- "day-log (packages/day-log)": the mod, and its package.
	local name, package = string.match(one.name, "^(%S+) %((.*)%)$")
	return ui.row {
		shrink = false,
		ui.icon { name = icon, tone = "muted" },
		ui.column { grow = true, gap = "none", ui.text { name or one.name, wrap = true }, package and note(package), note(says) },
	}
end

local function detail(event: any, width: number?): Element
	local body: { any } = {}
	if event.gone then
		body = { note "The stream no longer keeps this event." }
	else
		local mine = event.package == ""
		local heard: { Element } = {}
		for _, one in event.followers do
			table.insert(heard, follower(one))
		end
		if event.others and event.others > 0 then
			table.insert(heard, note(`And {event.others} more that are not listed`))
		end
		body = {
			field("Published", when(event, true)),
			field("From", if mine then event.by else plugin(event.package), if mine then "This app's own, or one of yours" else `The mod {event.by}, installed at {event.package}`),
			event.key and field("Key", event.key),
			ui.column {
				shrink = false, gap = "small",
				ui.row { shrink = false, align = "center", note "What it says", ui.spacer(), ui.button { "Copy", small = true, variant = "ghost", copy = event.text } },
				ui.column { class = "event-data", shrink = false, ui.text { event.text, class = "event-text", wrap = true } },
				event.cut and note "The rest is too long to show here.",
			},
			ui.column {
				shrink = false, gap = "small",
				note(if #heard == 0 then "No plugin follows this stream" else "Followed by"),
				table.unpack(heard),
			},
		}
	end
	return ui.column {
		key = "open", class = "event-open", width = width, grow = width == nil, shrink = false,
		ui.row {
			shrink = false, align = "center",
			ui.column { grow = true, ui.text { `{event.stream} #{event.seq}`, weight = "semibold", truncate = true } },
			icon_button { icon = "x", tooltip = "Close", msg = "close" },
		},
		ui.column { grow = true, scroll = true, gap = "large", table.unpack(body) },
	}
end

local function nothing(state: State): Element
	local empty = if state.find ~= "" or state.stream
		then empty_state { icon = "search", title = "No event matches", message = "Search looks in what events say, their stream and their plugin.", action = "Show all", msg = "all" }
		else empty_state { icon = "radio", title = "No events yet", message = "They show here as plugins publish them." }
	return ui.column { grow = true, align = "center", justify = "center", empty }
end

local function streams(state: State): Element
	local options: { any } = {}
	for _, stream in log.streams do
		table.insert(options, { id = stream.name, label = stream.name, detail = tostring(stream.kept) })
	end
	return filter_dropdown {
		icon = "radio", placeholder = "Every stream", any = "Every stream", options = options, selected = state.stream,
		open = state.picking, toggle = "pick", dismiss = "picked", event = "stream", width = 300,
	}
end

-- Drawn and played in Rust: no Luau runs while it moves.
local function flowing(): Element
	return ui.column {
		class = "event-flow", grow = true,
		ui.agent_map { id = "flow", show = "flow", flow = log.flow },
	}
end

return component {
	title = "Event Log Page",
	category = "Data",
	icon = "radio",
	description = "Every event plugins publish, with search and the open one whole, or who sent how many to whom over time.",
	when = "Only in the Event Log plugin's page.",
	props = {
		["width"] = "the pixels it has: the open event stands beside the list when they are enough",
		["flow"] = "this build can draw the flow (`app.capabilities[\"agent-map\"]`)",
	},
	example = {},
	-- Only the provider tells it of events, not another mod in its name.
	guarded = "alone",
	styles = {
		[".event-log"] = { padding = { 22, 28 }, gap = 14 },
		[".event-row"] = { padding = { 6, 10 }, gap = 12, radius = 8 },
		[".event-row:hover"] = { background = "list-hover" },
		[".event-row:selected"] = { background = "accent/12" },
		[".event-flow"] = { border = "all", border_color = "border", radius = 12, clip = true },
		[".event-open"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 16, gap = 14, clip = true },
		[".event-preview"] = { font = "mono", size = "small", color = "muted-foreground" },
		[".event-text"] = { font = "mono", size = "small" },
		[".event-data"] = { background = "list-hover", radius = 8, padding = 10 },
	},

	init = function()
		local state: State = { find = "", limit = STEP, told = 0 }
		return state, ask(state)
	end,

	leave = function(): { any }
		log = nil
		return { { to = "provider:events", msg = { show = false } } }
	end,

	update = function(state: State, msg: any): (any, any)
		if msg == "pick" then
			state.picking = not state.picking
			return state, nil
		elseif msg == "picked" then
			state.picking = nil
			return state, nil
		elseif msg == "close" then
			state.open = nil
		elseif msg == "all" then
			state.find, state.stream, state.limit = "", nil, STEP
		elseif msg == "older" then
			-- Asked for more than it was told: there are no more to have.
			if not (log and log.more and #log.events >= state.limit) then
				return nil, nil
			end
			state.limit += STEP
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.log then
			-- One that failed leaves what is there.
			local before = log
			log = table.clone(if msg.log.error and before then before else msg.log)
			log.error = msg.log.error
			if before then
				-- It is told of one view at a time; the other shows until its own comes.
				log.flow = log.flow or before.flow
				if not log.events then
					log.events, log.more = before.events, before.more
				end
			end
			if msg.log.events then
				state.full = if log.more and #log.events < state.limit then true else nil
			end
			state.told += 1
			return state, nil
		elseif msg.events == "show" then
			-- Refused: installed by the user, it is not a part of the app.
			log = { error = msg.error }
			state.told += 1
			return state, nil
		elseif msg.msg == "find" then
			state.find, state.limit = msg.value or "", STEP
		elseif msg.show then
			state.flow = if msg.show == "flow" then true else nil
			state.open = nil
		elseif msg.days then
			state.days = tonumber(msg.days)
		elseif msg.stream then
			state.stream, state.picking, state.limit = if msg.stream == "" then nil else msg.stream, nil, STEP
		elseif msg.open then
			local same = state.open and state.open.stream == msg.open.stream and state.open.seq == msg.open.seq
			state.open = if same then nil else msg.open
		else
			return nil, nil
		end
		return state, ask(state)
	end,

	build = function(props: Props, state: State): Element
		local flow = props.flow and state.flow
		if not log or not (if flow then log.flow else log.events) then
			local error = log and log.error
			return ui.column { grow = true, align = "center", justify = "center", if error then note(error, "danger") else note "Reading the events…" }
		end
		local wide = (props.width or WIDE) >= WIDE
		local open = state.open
		-- Told with the list: nothing until then, or it would show the one before.
		local whole = log.open
		if not (open and whole and whole.stream == open.stream and whole.seq == open.seq) then
			whole = nil
		end
		local events: { Shown } = log.events or {}
		local list = if flow
			then flowing()
			elseif #events == 0
			then nothing(state)
			else ui.list {
				id = "events", count = #events, row_height = ROW, reach_end = "older",
				row = function(index: number): Element
					local event = events[index]
					return row(event, open ~= nil and open.stream == event.stream and open.seq == event.seq)
				end,
			}
		return ui.column {
			class = "event-log", grow = true,
			ui.row {
				shrink = false, align = "center",
				ui.column {
					grow = true, style = { gap = 2 },
					ui.text { "Event Log", size = "title", weight = "semibold" },
					note(if flow then "Who tells whom, and how often" else "What your plugins tell each other, newest first"),
				},
				props.flow and segmented {
					event = "show", selected = if flow then "flow" else "list",
					options = {
						{ id = "list", label = "List", icon = "list" },
						{ id = "flow", label = "Flow", icon = "workflow" },
					},
				},
			},
			ui.row {
				shrink = false, align = "center",
				search_field { id = "find", icon = true, grow = true, value = state.find, placeholder = "Search what events say, streams and plugins", change = "find", cancel = "all" },
				streams(state),
				flow and segmented {
					event = "days", selected = tostring(state.days or DAYS),
					options = { { id = "1", label = "Day" }, { id = "7", label = "Week" }, { id = "30", label = "Month" } },
				},
			},
			log.error and note(log.error, "danger"),
			not flow and state.full and note(`The newest {#events} are listed. Search or pick a stream for older ones.`),
			ui.row {
				grow = true, align = "stretch", style = { gap = 14 },
				(wide or not whole) and ui.column { grow = true, list },
				whole and detail(whole, if wide then BESIDE else nil),
			},
		}
	end,
}
