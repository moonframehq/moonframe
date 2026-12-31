-- Daybook in one guarded activity. Only the full instance asks the provider
-- for a private snapshot. Never publish it to a topic or save it as UI state.
local agenda = use "planner-agenda"
local calendar = use "planner-calendar"
local editor = use "planner-editor"
local habits = use "planner-habits"
local presence = use "planner-presence"
local segmented = use "segmented"

local PROVIDER = "provider:planner"

type State = {
	planner: any,
	page: string,
	mode: string,
	draft: any,
	query: string,
	quick: string,
	habit: string,
	over: string?,
	unsaved: boolean?,
	problem: string?,
}

local function send(message: any): any
	return { to = PROVIDER, msg = message }
end

local function find(planner: any, id: string): any
	for _, item in planner.items do
		if item.id == id then
			return item
		end
	end
	return nil
end

local function draft(state: State, kind: string, item: any): any
	local date = item.date or ""
	if not item.id and (state.page ~= "inbox" or kind == "event") and state.page ~= "notes" then
		date = state.planner.selected
	end
	return {
		id = item.id, kind = kind, title = item.title or "", body = item.body or "",
		date = date, original = state.planner.selected, time = item.time or "",
		duration = tostring(item.duration or 60), recurrence = item.recurrence or "none",
		goal = tostring(item.goal or 1), status = item.state or "open", done = item.done,
	}
end

local function save(state: State, d: any): (State, { any }?)
	local title = string.match(d.title, "^%s*(.-)%s*$") or ""
	if title == "" or (utf8.len(title) or 0) > 200 then
		d.problem = "Enter a title of 1 to 200 characters."
		return state, nil
	end
	if (utf8.len(d.body) or 0) > 20000 then
		d.problem = "Keep the text under 20,001 characters."
		return state, nil
	end
	local msg: any = { body = d.body }
	if d.id then
		msg.update, msg.title = d.id, title
	else
		msg.add, msg.kind = title, if d.kind == "habit" then "task" else d.kind
	end
	if d.kind == "habit" then
		local goal = tonumber(d.goal)
		if not goal or goal < 1 or goal > 10000 or goal % 1 ~= 0 then
			d.problem = "Choose a whole daily goal from 1 to 10,000."
			return state, nil
		end
		msg.habit, msg.goal, msg.date = true, goal, ""
		state.page = "habits"
	else
		msg.date = d.date
		if d.kind == "note" then
			state.page, state.query = "notes", ""
		else
			msg.time = ""
			if d.date ~= "" and d.time ~= "" then
				local h, m = string.match(d.time, "^(%d%d?):(%d%d)$")
				local hour, minute = tonumber(h), tonumber(m)
				if not hour or not minute or hour > 23 or minute > 59 then
					d.problem = "Use 24-hour time, for example 09:30."
					return state, nil
				end
				local duration = tonumber(d.duration)
				if not duration or duration < 15 or duration > 720 or duration % 1 ~= 0 then
					d.problem = "Choose a duration of 15 to 720 whole minutes."
					return state, nil
				end
				msg.time = string.format("%02d:%02d", hour, minute)
				msg.duration = duration
			end
			if d.kind == "task" and not d.done then
				msg.state = d.status
			end
			msg.recurrence = if d.date == "" then "none" else d.recurrence
			if d.date == "" then
				state.page = "inbox"
			elseif state.page ~= "calendar" then
				state.page = "agenda"
			end
		end
	end
	state.draft = nil
	local sends = { send(msg) }
	local target = if d.date ~= "" and d.kind ~= "habit" then d.date else d.original
	if target ~= state.planner.selected then
		table.insert(sends, send({ select = target }))
	end
	return state, sends
end

local function edit(state: State, msg: any): (State, { any }?)
	local d = state.draft
	d.problem = nil
	if msg == "cancel" or (msg == "delete" and d.confirm) then
		state.draft = nil
		local sends: { any } = {}
		if msg == "delete" then
			table.insert(sends, send({ remove = d.id }))
		end
		if d.original ~= state.planner.selected then
			table.insert(sends, send({ select = d.original }))
		end
		return state, sends
	elseif msg == "save" then
		return save(state, d)
	elseif msg == "delete" then
		d.confirm = true
	elseif msg == "keep" then
		d.confirm = false
	elseif msg == "pick" or msg == "dismiss" then
		d.picking = msg == "pick" and not d.picking
	elseif type(msg) == "table" then
		d.confirm = false
		if msg.month then
			return state, { send({ month = msg.month }) }
		elseif msg.save then
			d.title = msg.value
			return save(state, d)
		elseif msg.date ~= nil then
			d.date, d.picking = msg.date, false
		elseif msg.recurrence then
			d.recurrence = msg.recurrence
		elseif msg.status then
			d.status = msg.status
		elseif msg.field and type(msg.value) == "string" then
			d[msg.field] = msg.value
		end
	end
	return state, nil
end

-- As in Daybook, a drop on the hourly grid snaps to a half hour. Its
-- visible range expands to include early and late appointments.
local function drop_time(planner: any, mode: string, y: number): string
	local first, last = 7, 21
	local visible: { [string]: boolean } = {}
	local details = planner.day_details
	for i = 1, math.min(if mode == "week" then 7 else 3, #details) do
		visible[details[i].id] = true
	end
	for _, item in planner.items do
		if not item.habit and item.date and visible[item.date] and item.start_hour then
			first = math.min(first, math.floor(item.start_hour))
			last = math.max(last, math.ceil(item.end_hour))
		end
	end
	local slots = (last - first) * 2
	local half = math.clamp(math.floor(y * slots), 0, slots - 1)
	return string.format("%02d:%02d", first + half // 2, (half % 2) * 30)
end

local function move(state: State, msg: any): (State, { any }?)
	-- A drag from a generated window can carry arbitrary data.
	if msg.from ~= nil and msg.from ~= "planner#shown" then
		return state, nil
	end
	local item = type(msg.carry) == "table" and find(state.planner, msg.carry.event)
	if not item or item.habit then
		return state, nil
	end
	if msg.phase == "over" then
		state.over = msg.cal_move
	elseif msg.phase == "leave" and state.over == msg.cal_move then
		state.over = nil
	elseif msg.phase == "drop" then
		state.over = nil
		local patch: any = { update = item.id, date = msg.cal_move }
		if state.mode ~= "month" and type(msg.y) == "number" and item.kind ~= "note" then
			patch.time = drop_time(state.planner, state.mode, msg.y)
		end
		return state, { send(patch) }
	end
	return state, nil
end

local function content(state: State, app: any): Element
	local p = state.planner
	if state.draft then
		return editor { draft = state.draft, planner = p }
	elseif state.page == "calendar" then
		local height = app.window and app.window.height or 480
		return ui.memo("planner-calendar", { p, state.mode, height, state.over }, function()
			return calendar { planner = p, mode = state.mode, over_day = state.over, height = height }
		end)
	elseif state.page == "habits" then
		return habits { planner = p, new_habit = state.habit }
	end
	return agenda { planner = p, page = state.page, quick = state.quick, query = state.query }
end

local function toolbar(page: string): Element
	return ui.row {
		align = "center", wrap = true, gap = "small",
		segmented {
			selected = page, event = "page",
			options = {
				{ id = "agenda", label = "Agenda" },
				{ id = "calendar", label = "Calendar" },
				{ id = "inbox", label = "Inbox" },
				{ id = "notes", label = "Notes" },
				{ id = "habits", label = "Habits" },
			},
		},
		ui.spacer(),
		if page == "habits" then ui.button { "Habit", icon = "plus", variant = "primary", small = true, msg = { new = "habit" } }
			else ui.row {
				gap = "small",
				page ~= "notes" and ui.button { "Task", icon = "plus", variant = "primary", small = true, msg = { new = "task" } },
				page ~= "notes" and ui.button { "Event", icon = "calendar", variant = "outline", small = true, msg = { new = "event" } },
				ui.button { "Note", icon = "square-pen", variant = if page == "notes" then "primary" else "outline", small = true, msg = { new = "note" } },
			},
	}
end

return mod {
	region = "activity",
	tab = { title = "Planner", icon = "calendar-days" },
	guarded = true,
	saved = false,
	subscribe = { "app/turned-on" },
	styles = {
		[".plan-frame"] = { padding = { 16, 20 }, gap = 16, background = "background", color = "foreground" },
		[".plan-muted"] = { color = "muted-foreground" },
	},
	init = function(): (State, { any })
		local state: State = { planner = nil, draft = nil, page = "agenda", mode = "month", quick = "", habit = "", query = "" }
		return state, {}
	end,
	update = function(state: State, msg)
		if type(msg) == "table" and msg.topic == "app/turned-on" then
			return state, { { to = "app:show", msg = { text = "Add tasks, events and notes here. Your planner stays on this computer." } } }
		elseif msg == "retry" then
			return state, { send({ retry = true }) }
		elseif msg == "planner-shown" or msg == "reload" then
			return state, { send({ watch = true }) }
		elseif type(msg) == "table" and msg.planner then
			state.planner, state.unsaved, state.problem = msg.planner, msg.unsaved, nil
			return
		elseif type(msg) == "table" and msg.problem then
			state.problem = msg.problem
			return
		elseif not state.planner then
			return
		elseif state.draft then
			return edit(state, msg)
		elseif type(msg) ~= "table" then
			return
		end
		if msg.page then
			state.page = msg.page
			state.over = nil
		elseif msg.new then
			state.draft = draft(state, msg.new, {})
		elseif msg.inspect then
			local item = find(state.planner, msg.inspect)
			if item then
				state.draft = draft(state, if item.habit then "habit" else item.kind, item)
			end
		elseif msg.calendar_mode then
			state.mode = msg.calendar_mode
		elseif msg.cal_move then
			return move(state, msg)
		elseif msg.agenda then
			state.page = "agenda"
			return state, { send({ select = msg.agenda }) }
		elseif msg.schedule then
			return state, { send({ update = msg.schedule, date = msg.date }) }
		elseif msg.select or msg.shift or msg.toggle or msg.habit_checkin or msg.habit_step then
			return state, { send(msg) }
		elseif msg.quick then
			state.quick = msg.value
		elseif msg.search then
			state.query = msg.value
		elseif msg.msg == "habit-typing" then
			state.habit = msg.value
		elseif msg.capture or msg.msg == "habit-add" then
			local title = msg.value
			if not string.match(title, "%S") then
				return
			end
			local habit = msg.msg == "habit-add"
			if habit then
				state.habit = ""
			else
				state.quick = ""
			end
			if (utf8.len(title) or 0) > 200 then
				state.draft = draft(state, if habit then "habit" else "task", { title = title })
				state.draft.problem = "Shorten the title to 200 characters."
				return
			end
			if habit then
				return state, { send({ add = title, habit = true, goal = 1, date = "" }) }
			end
			return state, { send({ add = title, inbox = state.page == "inbox" }) }
		end
	end,
	view = function(state: State, app, props: any)
		if not (props and props.shown) or app.window.hidden then
			return ui.icon "calendar-days"
		end
		if not state.planner or state.problem then
			local run = app.providers and (app.providers :: any).planner
			return ui.column {
				presence { id = "screen" },
				grow = true, align = "center", justify = "center", class = "plan-frame",
				ui.text { state.problem or (run and run.reason) or "Opening Planner…", class = "plan-muted" },
				ui.button { "Reload", small = true, variant = "outline", msg = "reload" },
			}
		end
		return ui.column {
			presence { id = "screen" },
			grow = true, class = "plan-frame",
			state.unsaved and ui.row {
				align = "center",
				ui.text { "Changes are only in memory. Couldn’t write planner.json.", class = "plan-problem" },
				ui.button { "Retry save", small = true, variant = "outline", msg = "retry" },
			},
			not state.draft and toolbar(state.page),
			content(state, app),
		}
	end,
}
