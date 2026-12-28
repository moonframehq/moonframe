-- What Simple's shell does for its command palette (components/simple-palette):
-- opens and closes it, hands it the chats it asked for, and does what was
-- picked with the shell's own ways to do it.
--
-- `palette_asks { data = true }` gives `hear(state, msg, shell)`, which takes
-- every message of the shell's before its own `step`; the shell's
-- `state.palette` says that it shows, and
-- `state.picks` how often each entry was chosen.

type Sends = { any }
type Shell = {
	step: (state: any, msg: any) -> (any, Sends?),
	-- The launcher's room back, once nothing needs it.
	back: (state: any) -> Sends?,
	-- Leaves what shows for Earlier Chats.
	history: (state: any) -> Sends,
	room: { width: number, height: number },
}

-- How many chats it finds by name; a search finds what is older.
local CHATS = 200

local palette_entries = use "palette-entries"
local simple_commands = use "simple-commands"
local entries: any = palette_entries { data = true }
local OFFERS: any = simple_commands { data = true }

-- What the menus send: their shortcuts work over the palette, and close it.
local MENU: { [string]: boolean } = {}
for _, menu in OFFERS.menus do
	for _, item in menu.items do
		if type(item.msg) == "string" then
			MENU[item.msg] = true
		end
	end
end

local function pick(state: any, picked: any, shell: Shell): Sends
	local sends: Sends = {}
	if type(picked) ~= "table" then
		sends = {}
	elseif picked.start then
		-- As from Home: never with what is drafted for a new chat.
		state.home, state.roomy = true, true
		sends = select(2, shell.step(state, { start_from = picked.start })) or {}
		table.insert(sends, { to = "app:grow", msg = shell.room })
	elseif picked.search then
		local listed = state.history
		sends = shell.history(state)
		if listed then
			-- Saved UIs may show in it, which have a search of their own.
			table.insert(sends, { to = "chat-history#list", msg = "show-chats" })
			table.insert(sends, { to = "chat-history#list", msg = { msg = "query", value = picked.search } })
		else
			state.words = picked.search
		end
	elseif picked.command then
		sends = { { to = "app:command", msg = picked.command } }
	elseif picked.settings then
		sends = { { to = "app:window", msg = { open = picked.settings } } }
	elseif picked.msg ~= nil then
		sends = select(2, shell.step(state, picked.msg)) or {}
	end
	-- An app took the room it needs.
	for _, send in if state.app then {} else shell.back(state) or {} do
		table.insert(sends, send)
	end
	return sends
end

local function hear(state: any, msg: any, shell: Shell): (any, Sends?)
	if msg == "palette" then
		state.palette = not state.palette or nil
		if not state.palette then
			return state, pick(state, nil, shell)
		end
		-- Only the shell may ask the provider.
		return state, { { to = "app:grow", msg = shell.room }, { to = "provider:chat", msg = { history = "recent", limit = CHATS, id = "palette:chats" } } }
	elseif type(msg) == "table" and msg.reply == "palette:chats" then
		return state, if state.palette then { { to = "simple-palette#palette", msg = msg } } else nil
	elseif type(msg) == "table" and msg.palette ~= nil then
		state.palette = nil
		if type(msg.id) == "string" and not string.match(msg.id, "^words:") then
			state.picks = state.picks or {}
			entries.choose(state.picks, msg.id)
		end
		return state, pick(state, msg.palette, shell)
	elseif state.palette and (MENU[msg] or type(msg) == "table" and msg.activity ~= nil) then
		state.palette = nil
	end
	return shell.step(state, msg)
end

return component {
	title = "Palette Asks",
	category = "Simple",
	icon = "command",
	description = "Opens Simple's command palette and does what is picked in it; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the function" },
	example = {},

	build = function(props: any): any
		return if props.data then { hear = hear } else ui.text { "What the command palette does", tone = "muted" }
	end,
}
