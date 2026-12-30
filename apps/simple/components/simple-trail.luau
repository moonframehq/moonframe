-- The way back and forward in Simple's shell: a stop for each place the user
-- was in, Simple's own and those that plugins say they show (`app:stop`).
--
-- `simple_trail { data = true }` gives the functions, on the shell's state.
-- The stops are kept in this file's own Luau, not in the state: they are of
-- this window alone, and gone with it. With no mod in the region
-- `header-start` to draw them, none are kept.
--
-- What a plugin keeps in a stop (`data`) goes back to that plugin alone
-- (`app:return`); the mod that draws the buttons gets only titles and icons.

local plugin_show = use "plugin-show"
local shows: any = plugin_show { data = true }

type Stop = {
	n: number,
	-- Which of Simple's places it is in, and what of the state shows it.
	key: string,
	was: any,
	title: string,
	icon: string,
	-- What it is part of, beside its title.
	of: string?,
	-- Who said so, and what for, when a plugin did.
	from: string?,
	data: any,
	named: boolean?,
	gone: boolean?,
	given: string?, -- the icon it gave
}

-- The most kept, and the most listed each way.
local KEPT, LISTED = 50, 10

local PLACES: { [string]: { title: string, icon: string } } = {
	-- keep-sorted start
	examples = { title = "Examples", icon = "sparkles" },
	favorites = { title = "Favorites", icon = "star" },
	received = { title = "Received", icon = "inbox" },
	recent = { title = "Recent", icon = "clock" },
	saved = { title = "Saved UIs", icon = "bookmark" },
	-- keep-sorted end
}
local LIST, IDEAS = "history", "history:ideas"

local stops: { Stop } = {}
local at, last = 0, 0
-- The mods that draw it, and all there are, as last told by the shell's view.
local drawn: { string } = {}
local mods: { string } = {}

local function same(one: any, other: any): boolean
	if type(one) ~= "table" or type(other) ~= "table" then
		return one == other
	end
	for key, value in one do
		if not same(value, other[key]) then
			return false
		end
	end
	for key in other do
		if one[key] == nil then
			return false
		end
	end
	return true
end

local function current(state: any): any
	for _, chat in if state.current then state.chats else {} do
		if chat.n == state.current then
			return chat
		end
	end
	return nil
end

local function key_of(state: any): string
	local chat = current(state)
	if state.app then
		return `app:{state.app}`
	elseif state.history then
		return if state.ideas_open then IDEAS elseif state.place ~= nil then `{LIST}:{state.place}` else LIST
	elseif state.home then
		return "home"
	elseif chat then
		return `chat:{chat.chat}`
	elseif state.copy then
		return `copy:{state.copy}`
	elseif state.example then
		return `example:{state.example}`
	end
	return if state.opened then `saved:{state.opened}` else "new"
end

-- Whether there is still something to go to.
local function there(state: any, stop: Stop): boolean
	local kind, id = string.match(stop.key, "^(%l+):(.*)$")
	if stop.gone then
		return false
	elseif kind == "app" or kind == "saved" then
		return table.find(mods, id :: string) ~= nil
	elseif kind == "chat" then
		for _, chat in state.chats do
			if chat.chat == id then
				return true
			end
		end
		return false
	end
	return true
end

local function add(state: any, key: string, more: any?)
	for index = #stops, at + 1, -1 do
		table.remove(stops, index)
	end
	last += 1
	local stop: any = { n = last, key = key, was = shows.place(state), title = "", icon = "app-window" }
	for name, value in more or {} do
		stop[name] = value
	end
	table.insert(stops, stop)
	if #stops > KEPT then
		table.remove(stops, 1)
	end
	at = #stops
end

-- After each message: another place showing is another stop.
local function follow(state: any, msg: any)
	if #drawn == 0 then
		stops, at = {}, 0
		return
	end
	local deleted = type(msg) == "table" and msg.delete_copy
	for _, stop in if deleted then stops else {} do
		stop.gone = stop.gone or stop.key == `copy:{deleted}`
	end
	local key, here = key_of(state), stops[at]
	if here and here.key == key then
		return
	end
	-- What a new chat becomes, and where Earlier Chats opened, are no move.
	local started = type(msg) == "table" and msg.started and here and here.key == "new"
	local placed = here and here.key == LIST and string.sub(key, 1, #LIST) == LIST
	if started or placed then
		here.key, here.was = key, shows.place(state)
	else
		add(state, key)
	end
end

-- Whether the mod that says so is what fills the window, not a panel, nor one
-- off screen.
local function showing(state: any, said: any): boolean
	local whole = `{said.mod}#shown`
	if said.from ~= whole and string.sub(said.from, 1, #whole + 1) ~= `{whole}/` then
		return false
	elseif state.app then
		return state.app == said.mod
	elseif state.history then
		return false
	elseif state.home then
		return state.start == said.mod
	end
	local chat = current(state)
	return if chat then said.mod == `window-{chat.window}` else said.mod == state.opened
end

-- A plugin says which of its screens the user is on. Whether `msg` was that.
local function stopped(state: any, msg: any): boolean
	if type(msg) ~= "table" or msg.topic ~= "app/stop" then
		return false
	end
	local said = msg.value
	if #drawn == 0 or not showing(state, said) then
		return true
	end
	follow(state, nil)
	local here = stops[at]
	-- Only what the user did takes them on; the rest says more of where they are.
	if said.acted and not (here.from == said.from and same(here.data, said.data)) then
		-- Its first screen may have said nothing of itself.
		here.from = here.from or said.from
		add(state, here.key, { of = here.of })
		here = stops[at]
	end
	here.from, here.data = said.from, said.data
	here.title, here.given, here.named = said.title, said.icon, true
	return true
end

-- Where `msg` asks to go, if it does and there is such a stop.
local function target(state: any, msg: any): number?
	if msg.n then
		for index, stop in stops do
			if stop.n == msg.n and index ~= at and there(state, stop) then
				return index
			end
		end
		return nil
	end
	local by = if msg.by == 1 then 1 else -1
	local index = at + by
	while stops[index] and not there(state, stops[index]) do
		index += by
	end
	return if stops[index] then index else nil
end

-- Goes to a stop, as the plugin's buttons (`app/go`) or the menu (`trail`) ask.
-- Whether `msg` was that, and what the shell is to send.
local function hear(state: any, msg: any, shell: any): (boolean, { any }?)
	local ask = if type(msg) ~= "table" then nil elseif msg.topic == "app/go" then msg.value elseif msg.trail then { by = msg.trail } else nil
	if not ask then
		return false, nil
	end
	local index = target(state, ask)
	if not index then
		return true, nil
	end
	local stop, listed = stops[index], state.history and not state.app
	-- What is beside a chat stays as it is.
	local was = table.clone(stop.was)
	for _, key in shows.BESIDE do
		was[key] = state[key]
	end
	local sends = shows.back(state, was, shell)
	if state.app then
		table.insert(sends, { to = "app:grow", msg = { width = shell.chat.width + shell.rail, height = shell.chat.height } })
	elseif state.history then
		table.insert(sends, { to = "app:grow", msg = shell.list })
		if listed then
			table.insert(sends, { to = "chat-history#list", msg = { go = state.place or "recent", ideas = state.ideas_open } })
		end
	elseif state.home then
		table.insert(sends, { to = "app:grow", msg = shell.home })
	else
		for _, send in shell.give_back(state) or {} do
			table.insert(sends, send)
		end
	end
	at = index
	stop.key = key_of(state)
	if stop.from then
		table.insert(sends, { to = "app:return", msg = { to = stop.from, data = stop.data } })
	end
	return true, sends
end

-- The title and the icon of the place that shows. `shown`: what the shell
-- draws there, `{ title?, icon? }`.
local function name(state: any, app: any, stop: Stop, shown: any)
	local kind = string.match(stop.key, "^%l+") or ""
	if stop.named then
		stop.of, stop.icon = shown.title, stop.given or shown.icon or "app-window"
	elseif stop.key == IDEAS then
		stop.title, stop.icon, stop.of = "App ideas", "layout-template", "Earlier Chats"
	elseif kind == LIST then
		local place: any = state.place
		local known = PLACES[place]
		if not known and place ~= nil then
			for _, folder in (app.chat and app.chat.history and app.chat.history.folders) or {} do
				if folder.id == place then
					known = { title = folder.name, icon = "folder" }
				end
			end
		end
		stop.title, stop.icon = if known then known.title else "Earlier Chats", if known then known.icon else "history"
		stop.of = if known then "Earlier Chats" else nil
	elseif kind == "home" then
		stop.title, stop.icon = "Home", "house"
	else
		stop.title = shown.title or "New chat"
		stop.icon = shown.icon or (if kind == "new" then "square-pen" else "message-circle")
	end
end

-- What the mods of the region draw, or nil without one. The titles are read
-- only of the place that shows, so an answer that streams costs no look-ups.
local function told(state: any, app: any, shown: any): any
	drawn, mods = (app.regions and app.regions["header-start"]) or {}, app.mods or {}
	if #drawn == 0 then
		return nil
	elseif #stops == 0 then
		add(state, key_of(state))
	end
	name(state, app, stops[at], shown)
	local function list(by: number): { any }
		local found: { any } = {}
		local index = at + by
		while stops[index] and #found < LISTED do
			local stop = stops[index]
			if there(state, stop) then
				table.insert(found, { n = stop.n, title = stop.title, icon = stop.icon, of = stop.of })
			end
			index += by
		end
		return found
	end
	return { mods = drawn, trail = { back = list(-1), forward = list(1) } }
end

-- A new launch, or a shell that starts over, has been nowhere yet.
local function clear()
	stops, at = {}, 0
end

local all = { clear = clear, follow = follow, hear = hear, stopped = stopped, told = told }

return component {
	title = "Simple Trail",
	category = "Simple",
	icon = "arrow-left-right",
	description = "Where the user has been in Simple's window, for the buttons that go back and forward.",
	when = "Simple's shell only.",
	props = {
		["data"] = "gives the functions",
		["trail"] = "what `told` returned: draws the mods of the region `header-start` with it",
	},
	example = {},

	build = function(props: any): any
		if props.data then
			return all
		elseif not props.trail then
			return ui.row {}
		end
		local buttons: { any } = {}
		for _, mod in props.trail.mods do
			table.insert(buttons, ui.mount { mod, id = "trail", props = { trail = props.trail.trail } })
		end
		return ui.row { gap = "small", align = "center", shrink = false, table.unpack(buttons) }
	end,
}
