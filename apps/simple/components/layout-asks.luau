-- What Simple's shell keeps of the chats open together, and what it asks the
-- layout plugin that shows (components/simple-layout says which).
--
-- The plugin hears `simple/layout`, `{ layout, width, height, whole, chats }`, and
-- answers on `simple/arranged` with columns, left to right:
--
--   { layout, columns = { { chats = { 3 }, width = 420, full = 640?, strip = 38? } } }
--
-- Chats are numbers. It draws nothing and is told nothing said in them, so it
-- can neither read one nor cover what an agent asks. `layout_asks { data =
-- true }` gives the functions; each takes the shell's state, whose `layout`
-- they keep.

-- The most chats open at once: the one opened first goes, and is still in the
-- list of chats.
local OPEN = 6
-- The most shown whole at once, as the chat provider shares no more so
-- (crates/moonframe-chat/src/shown.rs).
local WHOLE = 4
-- The least the current chat gets: with less, it shows alone.
local LEAST = 280
-- The narrowest a column is, and how wide a strip may be.
local NARROWEST, STRIP = 24, 64
local BAR = 40 -- the bar over the chats

local function kept(state: any): any
	local layout = state.layout or {}
	layout.open, layout.picked = layout.open or {}, layout.picked or {}
	state.layout = layout
	return layout
end

-- Something else than a chat of the user's shows.
local function covered(state: any): boolean
	return state.home or state.history or state.copy ~= nil or state.example ~= nil or state.opened ~= nil
end

-- What the plugin is asked, once the size of the app's window is known.
local function asks(layout: any): any
	local ask = layout.ask
	if not ask or ask.layout == "single" or not layout.width then
		return nil
	end
	return { to = "topic:simple/layout", msg = { layout = ask.layout, chats = ask.chats, whole = WHOLE, width = math.max(layout.width - ask.width, 0), height = math.max((layout.height or 0) - ask.height - BAR, 0) } }
end

local function whole(value: any, least: number, most: number): number?
	return if type(value) == "number" and value == value then math.clamp(math.floor(value), least, most) else nil
end

-- The columns that show: those last answered for the layout that is on, while
-- the current chat is in one and has room left beside the others. Nil shows it
-- alone. Which one is current is told here, as it may be another than when the
-- plugin answered; it is laid out as wide as it shows, so nothing an agent asks
-- in it is cut off.
local function shown(state: any): { any }?
	local layout = state.layout or {}
	local ask, arranged = layout.ask, layout.arranged
	if not ask or not arranged or arranged.layout ~= ask.layout or not layout.width then
		return nil
	end
	local current = state.current or state.last + 1
	local left = layout.width - ask.width
	local has_current = false
	local columns: { any } = {}
	for _, column in arranged.columns do
		if table.find(column.chats, current) and not column.shut then
			has_current = true
			left -= column.strip or 0
			column = table.clone(column)
			column.current, column.full = true, nil
		else
			left -= column.width
		end
		table.insert(columns, column)
	end
	return if has_current and left >= LEAST then columns else nil
end

-- What the plugin asked answered, kept to what can show; nil when nothing can.
local function read(state: any, answer: any): any
	local layout = kept(state)
	if type(answer.columns) ~= "table" then
		return nil
	end
	local there: { [number]: boolean } = {}
	for _, chat in layout.ask.chats do
		there[chat.chat] = true
	end
	local current = state.current or state.last + 1
	local columns: { any } = {}
	-- One place is the current chat's, wherever it comes.
	local count = 1
	for _, column in answer.columns do
		local width = type(column) == "table" and whole(column.width, NARROWEST, 10000)
		if not width or type(column.chats) ~= "table" then
			continue
		end
		local strip = whole(column.strip, NARROWEST, STRIP)
		local chats: { number } = {}
		local has_current = false
		for _, n in column.chats do
			if there[n] then
				there[n] = nil -- each once
				table.insert(chats, n)
				has_current = has_current or n == current
			end
		end
		if #chats == 0 then
			continue
		end
		local shut = strip ~= nil and width <= strip
		if has_current then
			if shut or width - (strip or 0) < LEAST then
				return nil
			end
			-- Those that share its column show as far as there are places.
			for index = #chats, 1, -1 do
				if count + #chats - 1 > WHOLE and chats[index] ~= current then
					table.remove(chats, index)
				end
			end
			count += #chats - 1
		elseif not shut then
			if count + #chats <= WHOLE then
				count += #chats
			elseif strip then
				width, shut = strip, true
			else
				continue
			end
		end
		table.insert(columns, { chats = chats, width = width, full = if shut then nil else whole(column.full, width, 10000), strip = strip, shut = shut })
	end
	return { layout = answer.layout, columns = columns }
end

-- What of a message is about the chats open together: the click on one, the
-- plugin's answer, or what was picked. `open` and `fresh` are the shell's.
local function hears(msg: any): boolean
	return type(msg) == "table" and (msg.sheet ~= nil or msg.shut ~= nil or msg.arrange ~= nil or msg.pick_layout ~= nil or msg.layout_everywhere ~= nil or msg.topic == "simple/arranged")
end

-- Those the user did not send: the view's ask, and the plugin's answer to it.
local function own(msg: any): boolean
	return type(msg) == "table" and (msg.arrange ~= nil or msg.topic == "simple/arranged")
end

local function hear(state: any, msg: any, open: (state: any, chat: any, wake: boolean) -> { any }): { any }?
	local layout = kept(state)
	local current = state.current or state.last + 1
	if msg.topic then
		-- One that is no use goes with the last one, which was for another
		-- room or other chats. Another layout's is not an answer.
		local answer = msg.value
		if type(answer) == "table" and layout.ask and answer.layout == layout.ask.layout then
			layout.arranged = read(state, answer)
		end
	elseif msg.arrange then
		layout.ask = msg.arrange
		-- Home has no chat, so no layout picked for one: what was open behind
		-- it still is, unless the last plugin is gone, which asks for no chats.
		if not covered(state) or #msg.arrange.chats == 0 then
			layout.several = msg.arrange.several == true
		end
		if msg.arrange.layout == "single" then
			layout.arranged = nil
			return nil
		end
		return { asks(layout) }
	elseif msg.pick_layout then
		layout.picked[tostring(current)] = msg.pick_layout
	elseif msg.layout_everywhere then
		return { { to = "provider:chat", msg = { interface = { layout = msg.layout_everywhere } } } }
	elseif msg.shut then
		-- A tab names itself in words.
		local shut = tonumber(msg.shut)
		local at = table.find(layout.open, shut)
		if at then
			table.remove(layout.open, at)
		end
		if shut ~= current then
			return nil
		end
		-- The one beside it takes its place.
		local beside = layout.open[math.min(at or 1, #layout.open)]
		return if beside then hear(state, { sheet = beside }, open) else nil
	elseif msg.sheet and msg.sheet ~= current and (msg.phase == nil or msg.phase == "up") then
		-- A press ends before its chat gets the room of the current one: what is
		-- under the pointer would move, and an answer pressed be lost.
		for _, chat in state.chats do
			if chat.n == msg.sheet then
				layout.stays = true
				return open(state, chat, true)
			end
		end
	end
	return nil
end

-- The app's window has another size.
local function sized(state: any, window: any): { any }?
	local layout = kept(state)
	if window.width == layout.width and window.height == layout.height then
		return nil
	end
	layout.width, layout.height = window.width, window.height
	local ask = asks(layout)
	return if ask then { ask } else nil
end

-- After each message: the chat that shows is an open one, and those deleted
-- are not. One picked in a layout, or a new one, stays in it.
local function follow(state: any)
	local layout = kept(state)
	if covered(state) then
		return
	end
	local current = state.current or state.last + 1
	-- Only another than the user's own is held: theirs may change.
	local ask = layout.ask
	local other = ask and ask.other and ask.layout ~= "single" and ask.layout
	if layout.current ~= current then
		layout.current = current
		layout.held = if other and (layout.stays or not state.current) then other else nil
	elseif ask and not ask.other then
		layout.held = nil
	end
	layout.stays = nil
	local there = {}
	for _, chat in state.chats do
		there[chat.n] = true
	end
	for index = #layout.open, 1, -1 do
		if not there[layout.open[index]] then
			table.remove(layout.open, index)
		end
	end
	for n in table.clone(layout.picked) do
		local number = tonumber(n)
		if not number or (not there[number] and number ~= current) then
			layout.picked[n] = nil
		end
	end
	if state.current and not table.find(layout.open, current) then
		table.insert(layout.open, current)
		if #layout.open > OPEN then
			table.remove(layout.open, 1)
		end
	end
end

-- The chats that show whole beside the current one, by id: the user sees those
-- too, so what they answer is read.
local function beside(state: any): { string }
	local ids: { string } = {}
	if covered(state) then
		return ids
	end
	for _, column in shown(state) or {} do
		for _, chat in if column.shut then {} else state.chats do
			if chat.n ~= state.current and table.find(column.chats, chat.n) then
				table.insert(ids, chat.chat)
			end
		end
	end
	return ids
end

-- What the chat provider is told of the chats in this window: `viewing` and
-- `beside`, those the user sees while they are `visible`, those same ones as
-- `open`, seen or not, and as `tabs` the others open in a layout, which show a
-- tab or a strip at most. With it, a word for these, to tell a change.
local function told(state: any, visible: boolean, current: string | boolean): (any, string)
	local ids = beside(state)
	local open: any = current
	if #ids > 0 then
		open = table.clone(ids)
		if current then
			table.insert(open, 1, current)
		end
	end
	local layout = state.layout or {}
	local tabs: { string } = {}
	for _, chat in if layout.several then state.chats else {} do
		if chat.n ~= state.current and table.find(layout.open or {}, chat.n) and not table.find(ids, chat.chat) then
			table.insert(tabs, chat.chat)
		end
	end
	local msg = { viewing = if visible then current else false, open = open, beside = if visible and #ids > 0 then ids else nil, tabs = if #tabs > 0 then tabs else nil }
	return msg, if #ids + #tabs > 0 then `{visible} {table.concat(ids, " ")} / {table.concat(tabs, " ")}` else ""
end

local all = { beside = beside, covered = covered, follow = follow, hear = hear, hears = hears, own = own, shown = shown, sized = sized, told = told }

return component {
	title = "Layout Asks",
	category = "Simple",
	icon = "columns-2",
	description = "Keeps which chats are open together, and asks a layout plugin where each goes; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "Where the open chats go", tone = "muted" }
	end,
}
