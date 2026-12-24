-- A cup that keeps the computer awake, like the one in Sheprd's status bar. A
-- click turns it on or off; a right-click offers to stop by itself, once no
-- chat works or after a time.
--
-- The app holds for this mod (`app:awake`) and lets go when it quits or the
-- mod is removed, so a hold never outlives what shows it.

local menu = use "menu"

type Mode = "off" | "on" | "chats" | "timer"

type State = {
	menu: boolean,
	mode: Mode,
	-- Whether the screen stays on too, or may sleep and lock.
	screen: boolean,
	-- Chats at work, by id.
	working: { [string]: boolean },
	-- Of a "timer": what was picked, what is left and its end (unix seconds).
	minutes: number?,
	-- Counts the timers started, to tell them apart.
	run: number,
	left: number?,
	ends: number?,
}

local TIMES = {
	{ minutes = 30, label = "For 30 minutes" },
	{ minutes = 60, label = "For an hour" },
	{ minutes = 120, label = "For 2 hours" },
}

local function hold(state: State): any
	return { to = "app:awake", msg = { hold = true, display = state.screen, reason = "Caffeine is on" } }
end

-- The timer's name at the clock: one for each run, as the end of the one
-- before may still be on its way when the next starts.
local function timer(state: State): string
	return `caffeine-{state.run}`
end

-- Moves to `mode`, with what the app and its clock must hear.
local function turn(state: State, mode: Mode, minutes: number?): (State, { any })
	local sends: { any } = {}
	if state.mode == "timer" then
		table.insert(sends, send "provider:clock" { stop = timer(state) })
	end
	state.mode = mode
	state.minutes = minutes
	state.left = if minutes then minutes * 60 else nil
	state.ends = nil
	if minutes then
		state.run += 1
		table.insert(sends, send "provider:clock" { start = timer(state), seconds = minutes * 60 })
	end
	table.insert(sends, if mode == "off" then { to = "app:awake", msg = { hold = false } } else hold(state))
	return state, sends
end

-- The chats at work in `service`. One that cannot be read just now, starting
-- or connecting again, stays as it was last seen.
local function at_work(service: any, before: { [string]: boolean }): { [string]: boolean }
	local working: { [string]: boolean } = {}
	for _, chat in (service and service.chats) or {} do
		-- One that asks waits for the user, who may be long.
		if chat.waiting then
			continue
		elseif chat.status == "live" and chat.view then
			if chat.view.status == "working" then
				working[chat.id] = true
			end
		elseif (chat.status == "live" or chat.status == "starting" or chat.status == "reconnecting") and before[chat.id] then
			working[chat.id] = true
		end
	end
	return working
end

local function time_left(state: State): string
	local minutes = math.ceil((state.left or 0) / 60)
	if minutes < 60 then
		return `{minutes} min`
	end
	return if minutes % 60 == 0 then `{minutes // 60} h` else `{minutes // 60} h {minutes % 60} min`
end

local function hint(state: State, problem: string?): string
	if state.mode == "off" then
		return "Keep awake (right-click for more)"
	elseif problem then
		return `Can't keep awake: {problem}`
	end
	local what = if state.screen then "Keeping the screen on" else "Keeping the computer awake"
	if state.mode == "chats" then
		return `{what} until your chats finish`
	elseif state.mode == "timer" then
		return `{what}, {time_left(state)} left`
	end
	return what
end

local function choices(state: State, clock: boolean): { any }
	local count = 0
	for _ in state.working do
		count += 1
	end
	local items: { any } = {
		{ id = "on", label = "Until I turn it off", checked = state.mode == "on" },
		{
			id = "chats",
			label = "Until my chats finish",
			detail = if count > 0 then `{count} working` else "None working",
			checked = state.mode == "chats",
			disabled = count == 0,
		},
	}
	if clock then
		for _, time in TIMES do
			table.insert(items, {
				label = time.label,
				msg = { minutes = time.minutes },
				checked = state.mode == "timer" and state.minutes == time.minutes,
			})
		end
	end
	table.insert(items, "separator")
	table.insert(items, { id = "screen", label = "Keep the screen on", checked = state.screen })
	if state.mode ~= "off" then
		table.insert(items, "separator")
		table.insert(items, { id = "off", label = "Turn off" })
	end
	return items
end

return mod<<State>> {
	region = "status-right",
	title = "Caffeine",
	order = 50,
	subscribe = { "provider/chat" },

	styles = {
		[".caffeine"] = { padding = { 2, 6 }, gap = 5, radius = 6, color = "muted-foreground" },
		[".caffeine:hover"] = { background = "list-hover" },
		[".caffeine-on"] = { color = "accent" },
		[".caffeine-failed"] = { color = "danger" },
		[".caffeine-dot"] = { background = "accent", radius = 999 },
		-- Not the status line's own color.
		[".caffeine-menu"] = { color = "foreground" },
	},

	init = function(previous: any, _props, restored: boolean?)
		local state = previous or {}
		state.menu = false
		state.mode = state.mode or "off"
		state.screen = state.screen ~= false
		state.working = state.working or {}
		state.run = state.run or 0
		if restored then
			state.working = {}
		end
		if state.mode == "off" then
			return state
		elseif restored then
			-- The hold ended with the app.
			return turn(state, "off")
		end
		-- A reload: asking again for what is held changes nothing.
		local sends = { hold(state) }
		if state.mode == "timer" and state.ends then
			table.insert(sends, send "provider:clock" { start = timer(state), ends = state.ends })
		elseif state.mode == "timer" then
			return turn(state, "timer", state.minutes)
		end
		return state, sends
	end,

	update = function(state, msg, _props)
		if msg == "toggle" then
			state.menu = false
			return turn(state, if state.mode == "off" then "on" else "off")
		elseif msg == "menu" then
			state.menu = not state.menu
		elseif msg == "close" then
			state.menu = false
		elseif type(msg) ~= "table" then
			return
		elseif msg.topic == "provider/chat" then
			state.working = at_work(msg.value, state.working)
			if state.mode == "chats" and next(state.working) == nil then
				return turn(state, "off")
			end
		elseif msg.clock then
			-- What it said before a stop reached it is old news, as is the
			-- end of an earlier timer.
			if state.mode ~= "timer" or msg.clock ~= timer(state) then
				return
			elseif msg.done or msg.error then
				return turn(state, "off")
			elseif msg.left and not msg.stopped then
				state.left = msg.left
				state.ends = msg.ends
			end
		elseif msg.minutes then
			local minutes = tonumber(msg.minutes)
			if minutes and minutes > 0 then
				state.menu = false
				return turn(state, "timer", minutes)
			end
		elseif msg.pick == "screen" then
			state.screen = not state.screen
			if state.mode ~= "off" then
				return state, { hold(state) }
			end
		elseif msg.pick == "on" or msg.pick == "off" then
			state.menu = false
			return turn(state, msg.pick)
		elseif msg.pick == "chats" and next(state.working) ~= nil then
			state.menu = false
			return turn(state, "chats")
		end
	end,

	view = function(state, app)
		local on = state.mode ~= "off"
		local problem = if on and app.awake then app.awake.problem else nil
		local class = { "caffeine" }
		if problem then
			table.insert(class, "caffeine-failed")
		elseif on then
			table.insert(class, "caffeine-on")
		end
		local tip = hint(state, problem)
		return ui.popover {
			open = state.menu,
			dismiss = "close",
			side = "top",
			align = "end",
			width = 320,
			ui.row {
				class = class,
				align = "center",
				msg = "toggle",
				context = "menu",
				tooltip = if state.menu then nil else tip,
				accessibility_label = tip,
				ui.icon { name = "coffee", size = "small" },
				state.mode == "chats" and ui.row {
					class = "caffeine-dot",
					width = 5,
					height = 5,
					float = { right = 3, bottom = 2 },
				},
				state.mode == "timer" and ui.text { time_left(state), size = "small" },
			},
			content = ui.column { class = "caffeine-menu", menu { items = choices(state, app.clock ~= nil) } },
		}
	end,
}
