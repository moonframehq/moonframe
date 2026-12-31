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

local apps_asks = use "apps-asks"
local chat_lookup = use "chat-lookup"
local plugin_show = use "plugin-show"
local look: any = chat_lookup {}
local pages: any = apps_asks { data = true }
local shows: any = plugin_show { data = true }

-- Simple's places. `list` is Earlier Chats, `apps` the Apps page.
type Kind = "app" | "apps" | "chat" | "copy" | "example" | "home" | "list" | "new" | "saved"

type Stop = {
	n: number,
	kind: Kind,
	-- Which of those; for `list`, the place picked in it, if one was, and for
	-- `apps`, the page's place.
	id: string?,
	-- The place the list opened on by itself, while none was picked.
	usual: string?,
	-- What of the shell's state shows it, and what the list was to search for.
	was: any,
	words: string?,
	title: string,
	icon: string,
	-- What it is part of, beside its title.
	of: string?,
	-- It has its title: from being drawn, or looked up since.
	named: boolean?,
	gone: boolean?,
	-- Who said so, and what for, when a plugin did.
	from: string?,
	data: any,
	said: { title: string, icon: string? }?,
}

-- The most kept, and the most listed each way.
local KEPT, LISTED = 50, 10

local PLACES: { [string]: { title: string, icon: string } } = {
	-- keep-sorted start
	favorites = { title = "Favorites", icon = "star" },
	received = { title = "Received", icon = "inbox" },
	recent = { title = "Recent", icon = "clock" },
	-- keep-sorted end
}

-- The Apps page's places (components/apps-asks).
local APPS: { [string]: { title: string, icon: string } } = {
	-- keep-sorted start
	apps = { title = "Apps", icon = "blocks" },
	examples = { title = "Examples", icon = "sparkles" },
	improve = { title = "Improve an app", icon = "wand-sparkles" },
	new = { title = "App ideas", icon = "layout-template" },
	saved = { title = "Saved UIs", icon = "bookmark" },
	-- keep-sorted end
}

local stops: { Stop } = {}
local at, last = 0, 0
-- As last told by the shell's view: the mods that draw it, all there are, and
-- the folders of Earlier Chats, once the provider said.
local drawn: { string } = {}
local mods: { string } = {}
local folders: { any }? = nil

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

local function showing_now(state: any): (Kind, string?)
	local chat = look.current(state)
	if state.app then
		return "app", state.app
	elseif state.history then
		return if pages.shown(state) then "apps" else "list", state.place
	elseif state.home then
		return "home", nil
	elseif chat then
		return "chat", chat.chat
	elseif state.copy then
		return "copy", state.copy
	elseif state.example then
		return "example", state.example
	elseif state.opened then
		return "saved", state.opened
	end
	return "new", nil
end

local function set_of(list: { any }, key: string?): { [string]: boolean }
	local found = {}
	for _, one in list do
		found[if key then one[key] else one] = true
	end
	return found
end

-- Drops the stops there is nothing left of, and then one of two alike that
-- come next to each other, as a step between them would lead nowhere. Never
-- the current one: the shell moves on from it by itself.
local function prune(state: any)
	local chats, apps = set_of(state.chats, "chat"), set_of(mods)
	local places = folders and set_of(folders, "id")
	local function there(stop: Stop): boolean
		local kind, id = stop.kind, stop.id
		if stop.gone then
			return false
		elseif kind == "app" or kind == "saved" then
			return apps[id :: string] == true
		elseif kind == "chat" then
			return chats[id :: string] == true
		elseif kind == "list" and id and places then
			return PLACES[id] ~= nil or places[id] == true
		end
		return true
	end
	local here, kept = stops[at], {}
	for _, stop in stops do
		if stop == here or there(stop) then
			table.insert(kept, stop)
		end
	end
	if #kept == #stops then
		return
	end
	stops, at = {}, 0
	for _, stop in kept do
		local before = stops[#stops]
		if before and before.kind == stop.kind and before.id == stop.id and before.from == stop.from and same(before.data, stop.data) then
			if stop == here then
				stops[#stops] = stop
			end
		else
			table.insert(stops, stop)
		end
		if stop == here then
			at = #stops
		end
	end
end

local function add(state: any, kind: Kind, id: string?)
	-- A place picked in the list, open already, is on no search.
	local here = stops[at]
	local within = here and here.kind == "list"
	for index = #stops, at + 1, -1 do
		table.remove(stops, index)
	end
	last += 1
	local usual = if kind == "list" and not id then state.listed else nil
	local words = if state.history and not within then state.words else nil
	table.insert(stops, { n = last, kind = kind, id = id, usual = usual, was = shows.place(state), words = words, title = "", icon = "app-window" })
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
		stop.gone = stop.gone or stop.kind == "copy" and stop.id == deleted
	end
	local kind, id = showing_now(state)
	local here = stops[at]
	if here and here.kind == kind and here.id == id then
		if kind == "list" and not id then
			here.usual = state.listed
		end
		return
	end
	-- What a new chat becomes, and picking the place the list is on already,
	-- are no move.
	local started = type(msg) == "table" and msg.started and here and here.kind == "new"
	local picked = here and kind == "list" and here.kind == "list" and not here.id and here.usual == id
	if started or picked then
		here.kind, here.id, here.was = kind, id, shows.place(state)
		return
	end
	add(state, kind, id)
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
	local chat = look.current(state)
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
		add(state, here.kind, here.id)
		here = stops[at]
	end
	here.from, here.data = said.from, said.data
	here.said, here.named = { title = said.title, icon = said.icon }, nil
	return true
end

-- Where `msg` asks to go, if there is such a stop.
local function target(msg: any): number?
	if msg.n then
		for index, stop in stops do
			if stop.n == msg.n and index ~= at then
				return index
			end
		end
		return nil
	end
	local index = at + (if msg.by == 1 then 1 else -1)
	return if stops[index] then index else nil
end

-- Goes to a stop, as the plugin's buttons (`app/go`) or the menu (`trail`) ask.
-- Whether `msg` was that, and what the shell is to send.
local function hear(state: any, msg: any, shell: any): (boolean, { any }?)
	local ask = if type(msg) ~= "table" then nil elseif msg.topic == "app/go" then msg.value elseif msg.trail then { by = msg.trail } else nil
	if not ask then
		return false, nil
	end
	-- As what the shell itself does: over the palette, which it closes, and
	-- away from what went wrong before.
	local over = state.palette
	state.palette, state.refused = nil, nil
	if #drawn > 0 then
		prune(state)
	end
	local index = if #drawn > 0 then target(ask) else nil
	if not index then
		return true, if over then shell.give_back(state) else nil
	end
	local stop, listed, paged = stops[index], state.history and not state.app, pages.shown(state)
	-- What is beside a chat stays as it is.
	local was = table.clone(stop.was)
	for _, key in shows.BESIDE do
		was[key] = state[key]
	end
	local sends = shows.back(state, was, shell)
	state.words = stop.words
	if state.app then
		-- The shell makes room for its navigation beside it.
		table.insert(sends, { to = "app:grow", msg = shell.chat })
	elseif state.history then
		table.insert(sends, { to = "app:grow", msg = shell.list })
		-- Told where to go when it shows already; else it opens there.
		if pages.shown(state) and paged then
			table.insert(sends, { to = pages.PAGE, msg = { go = state.place } })
		elseif listed and not paged and not pages.shown(state) then
			table.insert(sends, { to = "chat-history#list", msg = { go = state.place or "", words = stop.words } })
		end
	elseif state.home then
		table.insert(sends, { to = "app:grow", msg = shell.home })
	else
		for _, send in shell.give_back(state) or {} do
			table.insert(sends, send)
		end
	end
	at = index
	stop.kind, stop.id = showing_now(state)
	if stop.from then
		table.insert(sends, { to = "app:return", msg = { to = stop.from, data = stop.data } })
	end
	return true, sends
end

-- What the shell would draw `stop` with, for one that never was: several
-- moves may come before the window draws again.
local function looked_up(state: any, app: any, stop: Stop): any
	local kind, id, service = stop.kind, stop.id, app.chat
	if kind == "app" or kind == "saved" then
		return look.kind_of(app, id) or {}
	elseif kind == "copy" then
		return look.entry(service and service.copies, id) or {}
	elseif kind == "example" then
		return look.entry((look.examples(service, app) or {}).list, id) or {}
	elseif kind == "chat" then
		for _, chat in state.chats do
			if chat.chat == id then
				local window = look.window_of(app, chat.window)
				return { title = look.title_of(look.record(app, id), chat), icon = window and window.icon }
			end
		end
	end
	return {}
end

-- The title and the icon of a stop. `shown`: what the shell draws there,
-- `{ title?, icon? }`.
local function name(stop: Stop, shown: any)
	local kind, said = stop.kind, stop.said
	stop.named, stop.of = true, nil
	if said then
		stop.title, stop.icon, stop.of = said.title, said.icon or shown.icon or "app-window", shown.title
	elseif kind == "apps" then
		local place = APPS[stop.id or ""] or APPS.apps
		stop.title, stop.icon = place.title, place.icon
		stop.of = if place ~= APPS.apps then "Apps" else nil
	elseif kind == "list" then
		local place = stop.id or stop.usual
		local known = place and PLACES[place]
		for _, folder in if known then {} else folders or {} do
			if folder.id == place then
				known = { title = folder.name, icon = "folder" }
			end
		end
		stop.title, stop.icon = if known then known.title else "Earlier Chats", if known then known.icon else "history"
		stop.of = if known then "Earlier Chats" else nil
	elseif kind == "home" then
		stop.title, stop.icon = "Home", "house"
	elseif kind == "app" or kind == "saved" then
		stop.title, stop.icon = shown.title or stop.id or "", shown.icon or "app-window"
	else
		stop.title = shown.title or "New chat"
		stop.icon = shown.icon or (if kind == "new" then "square-pen" else "message-circle")
	end
end

-- What the mods of the region draw, or nil without one. A title is read as
-- its place shows, and looked up only for a stop that never did.
local function told(state: any, app: any, shown: any): any
	local history = app.chat and app.chat.history
	drawn, mods = (app.regions and app.regions["header-start"]) or {}, app.mods or {}
	folders = history and history.folders
	if #drawn == 0 then
		return nil
	elseif #stops == 0 then
		add(state, showing_now(state))
	end
	prune(state)
	for index, stop in stops do
		if index == at then
			name(stop, shown)
		elseif not stop.named then
			name(stop, looked_up(state, app, stop))
		end
	end
	local function list(by: number): { any }
		local found: { any } = {}
		for index = at + by, at + by * LISTED, by do
			local stop = stops[index]
			if not stop then
				break
			end
			table.insert(found, { n = stop.n, title = stop.title, icon = stop.icon, of = stop.of })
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
