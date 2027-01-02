-- What waits for the user in their chats, told once a day at a time they pick:
-- an example of a job (`provider:jobs`). The app keeps the time, also while it
-- is closed, and sends `{ job }` here when it is due.
--
-- Only the list of chats is read, which any plugin sees: how many ask
-- something, and how many finished unseen.

local BRIEF = "brief"

type State = {
	open: boolean,
	on: boolean,
	time: string,
	-- What the user types, until it is a time.
	typed: string,
	-- The chats as last heard; nil until they are, at launch.
	counts: { asks: number, unread: number }?,
	-- A run that waits for them.
	run: string?,
	-- What was told last.
	last: string?,
	problem: string?,
}

-- Sent from `init` too: asked for again unchanged, a job keeps its time.
local function ask(state: State): Send
	if not state.on then
		return send "provider:jobs" { cancel = BRIEF }
	end
	return send "provider:jobs" { schedule = BRIEF, daily = state.time }
end

local function several(count: number, one: string, more: string): string
	return if count == 1 then `1 chat {one}` else `{count} chats {more}`
end

local function brief(counts: { asks: number, unread: number }): string
	local parts: { string } = {}
	if counts.asks > 0 then
		table.insert(parts, several(counts.asks, "waits for your answer", "wait for your answer"))
	end
	if counts.unread > 0 then
		table.insert(parts, several(counts.unread, "finished", "finished"))
	end
	return if #parts > 0 then table.concat(parts, ", ") else "Nothing waits for you."
end

-- Tells the user, and that the run is over: without it, it would come again.
local function tell(state: State): { Send }?
	local run, counts = state.run, state.counts
	if not run or not counts then
		return nil
	end
	state.run = nil
	state.last = brief(counts)
	local done = send "provider:jobs" { done = run }
	return {
		{ to = "app:notify", msg = { id = "morning-brief", title = "Morning Brief", body = state.last } },
		done,
	}
end

return mod<<State>> {
	region = "status-right",
	title = "Morning Brief",
	order = 45,
	-- No other mod can have it ask for a job.
	guarded = true,
	subscribe = { "provider/chat" },

	styles = {
		[".morning-brief"] = { padding = { 2, 6 }, gap = 5, radius = 6, color = "muted-foreground" },
		[".morning-brief:hover"] = { background = "list-hover" },
		-- Not the status line's own color.
		[".morning-brief-sheet"] = { color = "foreground" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.open = false
		if state.on == nil then
			state.on = true
		end
		state.time = state.time or "09:00"
		state.typed = state.time
		state.counts = nil
		-- One from before comes again by itself.
		state.run = nil
		state.problem = nil
		return state, { ask(state) }
	end,

	update = function(state, msg)
		if msg == "toggle" then
			state.open = not state.open
		elseif msg == "close" then
			state.open = false
		elseif msg == "switch" then
			state.on = not state.on
			return state, { ask(state) }
		elseif type(msg) ~= "table" then
			return
		elseif msg.typed then
			state.typed = msg.value or ""
			local hours, minutes = string.match(state.typed, "^(%d%d):(%d%d)$")
			local time = (tonumber(hours) or 24) < 24 and (tonumber(minutes) or 60) < 60
			if time and state.typed ~= state.time then
				state.time = state.typed
				if state.on then
					return state, { ask(state) }
				end
			end
		elseif msg.job then
			state.run = msg.job.run
			-- At launch the chats may not be there yet: they come next.
			return state, tell(state)
		elseif msg.jobs then
			-- The user may not have allowed it, or paused or deleted it since.
			if msg.jobs == "schedule" then
				state.problem = if msg.ok then nil else msg.error
			end
		elseif msg.topic == "provider/chat" then
			local value = msg.value
			if type(value) ~= "table" or not value.available then
				return
			end
			local asks, unread = 0, 0
			for _, chat in value.chats or {} do
				if chat.waiting then
					asks += 1
				elseif chat.unread then
					unread += 1
				end
			end
			state.counts = { asks = asks, unread = unread }
			return state, tell(state)
		end
	end,

	view = function(state)
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "top",
			align = "end",
			width = 260,
			ui.row {
				class = "morning-brief",
				align = "center",
				msg = "toggle",
				tooltip = if state.open then nil else "Morning Brief",
				ui.icon { name = "sunrise", size = "small" },
				ui.text { if state.on then state.time else "Off", size = "small" },
			},
			content = ui.column {
				class = "morning-brief-sheet",
				gap = "normal",
				ui.row {
					align = "center",
					ui.text "Every day at",
					ui.spacer(),
					ui.input { id = "time", value = state.typed, placeholder = "09:00", width = 72, change = { typed = true } },
				},
				ui.text { state.last or "Tells you which chats wait for you.", size = "small", tone = "muted", wrap = true },
				state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
				ui.row {
					ui.spacer(),
					ui.button { if state.on then "Turn off" else "Turn on", small = true, variant = "outline", msg = "switch" },
				},
			},
		}
	end,
}
