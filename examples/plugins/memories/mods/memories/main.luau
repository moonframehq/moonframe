-- The memories behind the brain in Simple's header. The header draws the icon
-- and the popover (Simple's `header-plugins`) and mounts this mod in it; this
-- says on `simple/header/memories` whether there is something new, and draws
-- the panel, the toolbox's `memories`.

local NAME = "memories"

type State = {
	-- The header shows the panel.
	open: boolean,
	-- The newest memory there was as it last showed: ids only grow. None until
	-- the provider first says, as what is there then is no news.
	seen: number?,
	-- Counts the times the panel asked to close.
	closed: number,
	-- The user asked to learn from past chats: once the panel is closed.
	learn: boolean?,
	-- What the header was last told, not to repeat it.
	told: string?,
	-- The chats' titles the shell knows, by their id.
	titles: { [string]: string },
}

-- What the provider last published. Not in the state, which is saved: the
-- memories are in the provider's own file.
local latest: any = nil

-- The newest memory's number, how many agents saved after `seen`, and how
-- many wait for the user to keep them.
local function count(last: number?): (number?, number, number)
	if latest == nil then
		return last, 0, 0
	end
	local seen = last or math.huge
	local newest, fresh, waiting = last or 0, 0, 0
	for _, memory in latest.list or {} do
		local number = tonumber(memory.id) or 0
		newest = math.max(newest, number)
		if memory.agent ~= nil and number > seen then
			fresh += 1
		end
		if memory.waiting then
			waiting += 1
		end
	end
	return newest, fresh, waiting
end

-- Tells the header what changed, if anything did.
local function tell(state: State): { any }?
	local newest, fresh, waiting = count(state.seen)
	if state.open or state.seen == nil then
		state.seen, fresh = newest, 0
	end
	-- Nothing to open before the first memory: the icon waits for it.
	local quiet = latest == nil or ((latest.count or 0) == 0 and latest.error == nil)
	local text = if waiting > 0 then `{waiting} to review` elseif fresh > 0 then `{fresh} new` else nil
	local told = `{quiet} {fresh > 0} {text} {state.closed}`
	if told == state.told then
		return nil
	end
	state.told = told
	return { { to = `topic:simple/header/{NAME}`, msg = { quiet = quiet, dot = fresh > 0, text = text, close = state.closed } } }
end

-- The chats by the window each writes, for where a memory is from.
local function by_window(state: State, app: any): { [string]: string }
	local titles: { [string]: string } = {}
	for _, chat in (app.chat and app.chat.chats) or {} do
		local window = string.match(chat.cwd or "", "(window%-%d+)$")
		local title = state.titles[chat.id] or (chat.view and chat.view.title)
		if window and title then
			titles[window] = title
		end
	end
	return titles
end

return mod<<State>> {
	region = "header",
	title = "Memories",
	tab = { title = "Memories", icon = "brain", props = { width = 400, room = { width = 680, height = 640 } } },
	-- The provider trusts it to change what every chat is told.
	guarded = true,
	subscribe = { "provider/memories", "simple/chats", "simple/header-open" },

	init = function(previous: any)
		local state = previous or {}
		local fresh: State = { open = false, seen = state.seen, closed = state.closed or 0, told = state.told, titles = {} }
		-- The first time, before the provider says what there is.
		return fresh, (fresh.told == nil and tell(fresh)) or {}
	end,

	update = function(state, msg)
		if msg == "closed" then
			state.closed += 1
			return state, tell(state)
		elseif msg == "learn" then
			state.learn = true
		elseif type(msg) ~= "table" then
			return state, nil
		elseif msg.topic == "simple/chats" then
			state.titles = (msg.value and msg.value.titles) or {}
		elseif msg.topic == "simple/header-open" then
			local open = msg.value == NAME
			if open == state.open then
				return state, nil
			end
			-- On closing too, for what was saved while it showed.
			state.seen = count(state.seen)
			state.open = open
			local sends = tell(state) or {}
			-- Only now, as the window gives back the panel's room on closing,
			-- and the dialog asks for its own. `learn-year` hears and clears it.
			if state.learn and not open then
				table.insert(sends, { to = "topic:simple/learn-open", msg = true })
			end
			state.learn = nil
			return state, sends
		elseif msg.topic == "provider/memories" then
			latest = msg.value
			return state, tell(state)
		end
		return state, nil
	end,

	view = function(state, app)
		if not state.open then
			return ui.row { width = 0 }
		end
		-- Nothing to learn from without an agent that has chats.
		local memories = use "memories"
		local past = app.past and app.past.apps
		return memories { id = "panel", bare = true, memories = app.memories, titles = by_window(state, app), name = "Simple", closed = "closed", learn = if past and #past > 0 then "learn" else nil }
	end,
}
