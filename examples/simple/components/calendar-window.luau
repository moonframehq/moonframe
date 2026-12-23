-- The user's own calendar, for the windows agents write: a day, a week or a
-- month of it, live. It asks the `calendars` provider, which asks the user
-- before a window's first look, so this says where that stands too.

local empty_state = use "empty-state"
local week_calendar = use "week-calendar"

type Props = { id: string?, view: string? }

type State = {
	view: string,
	-- Days, weeks or months from now.
	at: number,
	-- The day to count from, once one is picked.
	day: string?,
	selected: string?,
	id: string,
	-- Counts what was heard, so each draws.
	heard: number,
}

-- What the provider last said, by the component's id. Not in the state,
-- which Moonframe saves to disk: it is asked again at each launch.
local calendars: { [string]: any } = {}

local HOURS = { from = 7, to = 21 }

local function show(state: State, again: boolean?): any
	return { to = "provider:calendars", msg = { show = { view = state.view, at = state.at, day = state.day }, again = again } }
end

local function dot(color: string?): any
	return ui.row { width = 8, height = 8, shrink = false, style = { background = color or "accent", radius = 4 } }
end

-- The hours to draw: the usual ones, and as far as any event reaches.
local function hours_of(events: { any }): { from: number, to: number }
	local from, to = HOURS.from, HOURS.to
	for _, event in events do
		from = math.min(from, math.floor(event.start))
		to = math.max(to, math.ceil(event.finish))
	end
	return { from = from, to = to }
end

local function details(event: any): any
	return ui.row {
		class = "calendar-window-details",
		shrink = false,
		align = "center",
		gap = "small",
		style = { padding = { 10, 16 } },
		dot(event.color),
		ui.text { event.title, weight = "semibold", truncate = true },
		ui.text { event.time, tone = "muted", size = "small" },
		event.place and ui.text { event.place, tone = "muted", size = "small", truncate = true },
		event.people and ui.text { table.concat(event.people, ", "), tone = "muted", size = "small", truncate = true },
		ui.spacer(),
		ui.text { event.calendar, tone = "muted", size = "small" },
	}
end

return component {
	title = "Calendar Window",
	category = "Simple",
	icon = "calendar",
	description = "The user's own calendar, live: a day, a week or a month, with their events from the calendars on this Mac.",
	when = "Seeing the user's schedule. For events you make up or work out yourself use `week-calendar`.",
	props = {
		["id"] = "an id of its own",
		["view"] = "what it opens on: \"day\", \"week\" (default) or \"month\"",
	},
	example = { id = "example", view = "week" },

	init = function(previous: State?, props: Props, restored: boolean)
		local state: State = previous or { view = props.view or "week", at = 0, id = props.id or "calendar", heard = 0 }
		if restored then
			state.at = 0
			state.day = nil
		end
		return state, { show(state) }
	end,

	update = function(state: State, msg: any)
		if msg == "again" then
			return state, { show(state, true) }
		elseif msg == "today" then
			state.at = 0
			state.day = nil
			return state, { show(state) }
		elseif type(msg) ~= "table" then
			return state
		elseif msg.calendar then
			calendars[state.id] = msg.calendar
			state.heard += 1
		elseif msg.select then
			state.selected = if state.selected == msg.select then nil else msg.select
		elseif msg.step then
			state.at += msg.step
			return state, { show(state) }
		elseif msg.view then
			state.view = msg.view
			state.at = 0
			return state, { show(state) }
		elseif msg.day then
			state.view = "day"
			state.at = 0
			state.day = msg.day
			return state, { show(state) }
		end
		return state
	end,

	build = function(_: Props, state: State)
		local now = calendars[state.id] or { state = "loading" }
		if now.state ~= "ready" then
			local asking = now.state == "asking"
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				now.state ~= "loading" and empty_state {
					icon = "calendar",
					title = if asking then "May this window read your calendars?" elseif now.state == "refused" or now.state == "off" then "Your calendars are not shared" else "No calendar to show",
					message = if asking then "Answer the question the app shows." elseif now.state == "refused" then "This window can't read them until you allow it." elseif now.state == "off" then "You turned this window off. Turn it on in Settings, Connections." else now.error,
					action = if asking or now.state == "off" then nil elseif now.state == "refused" then "Allow…" else "Try Again",
					msg = "again",
				},
			}
		end

		local timed: { any }, whole: { any } = {}, {}
		local picked: any = nil
		for _, event in now.events do
			if event.id == state.selected then
				picked = event
			end
			local drawn = table.clone(event)
			drawn.mark = dot(event.color)
			drawn.caption = event.place
			if event.all_day and now.days then
				table.insert(whole, event)
			else
				table.insert(timed, drawn)
			end
		end

		-- All-day events have no hour to stand at: they go over the hours.
		local labels: { [string]: string } = {}
		for _, day in now.days or {} do
			labels[day.id] = day.label
		end
		local chips: { any } = {}
		for _, event in whole do
			table.insert(chips, ui.row {
				class = "calendar-window-all-day",
				align = "center",
				shrink = false,
				msg = { select = event.id },
				style = { padding = { 3, 8 }, background = "secondary", radius = 6, gap = 6 },
				dot(event.color),
				ui.text { `{labels[event.day] or event.day} · {event.title}`, size = "small" },
			})
		end

		return ui.column {
			grow = true,
			gap = "none",
			-- Days with events left out must not pass for free.
			(now.more or 0) > 0 and ui.row {
				align = "center",
				gap = "small",
				shrink = false,
				style = { padding = { 10, 16, 0, 16 } },
				ui.icon { name = "triangle-alert", size = "small", tone = "warning" },
				ui.text { `{now.more} more events are not shown: too many for one view.`, size = "small", tone = "warning" },
			},
			#chips > 0 and ui.row { shrink = false, scroll = "x", gap = "small", style = { padding = { 10, 16, 0, 16 } }, table.unpack(chips) },
			week_calendar {
				view = state.view,
				title = now.title,
				today = "today",
				previous = { step = -1 },
				next = { step = 1 },
				days = now.days,
				weeks = now.weeks,
				weekdays = now.weekdays,
				events = timed,
				selected = state.selected,
				hours = hours_of(timed),
				hour_height = 56,
				column_width = 132,
				grow = true,
			},
			picked and details(picked),
		}
	end,
}
