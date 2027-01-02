-- What Simple's command palette (components/simple-palette) offers, and which
-- of it answers what the user types. Functions, as a component with no look:
-- `local entries: any = palette_entries { data = true }`.
--
-- An entry is `{ id, label, tag, icon, pick, ... }`; `pick` is what the shell
-- is told, as components/palette-asks reads it.

local chat_lookup = use "chat-lookup"
local simple_commands = use "simple-commands"
local look: any = chat_lookup {}
local OFFERS: any = simple_commands { data = true }

export type Entry = {
	id: string,
	label: string,
	tag: string,
	icon: string,
	pick: any,
	shortcut: string?,
	-- Words it is found by too.
	words: string?,
	-- Shows before anything is typed.
	first: boolean?,
	-- A chat's: what it last said or asks, when that was, and how it stands.
	chat: string?,
	said: string?,
	time: string?,
	working: boolean?,
	ask: any,
}

-- Icons for the menus' items, whose first ones show before anything is typed.
local ITEMS: { [string]: { icon: string, first: boolean?, words: string?, chat: boolean? } } = {
	-- keep-sorted start
	["Agents"] = { icon = "waypoints", words = "map sessions" },
	["Apps"] = { icon = "blocks", first = true, words = "ideas examples start improve build" },
	["Earlier Chats"] = { icon = "history", first = true, words = "past history" },
	["Minimize"] = { icon = "minus", words = "window" },
	["Mute Agent Popups"] = { icon = "bell-off", words = "notifications silence" },
	["New Chat"] = { icon = "square-pen", first = true },
	["New Window"] = { icon = "panel-top", first = true },
	["Open a Copy…"] = { icon = "folder-open", words = "file import" },
	["Save as Workflow…"] = { icon = "workflow", chat = true, words = "recipe reuse" },
	["Saved UIs"] = { icon = "bookmark" },
	["Schedules"] = { icon = "calendar-clock", first = true, words = "jobs automations" },
	["Send a Copy…"] = { icon = "share", words = "share export", chat = true },
	["Show Only the Chat"] = { icon = "panel-left", words = "hide window", chat = true },
	["Switch to My Usual Navigation and Back"] = { icon = "compass", words = "left side bar", chat = true },
	["Workflows"] = { icon = "workflow", words = "library recipes automation import" },
	["Zoom"] = { icon = "maximize", words = "window" },
	-- keep-sorted end
}

local SETTINGS: { { id: string?, mod: string, open: string?, label: string, words: string, shortcut: string?, first: boolean? } } = {
	{ id = "settings", mod = "settings-chats", label = "Settings…", words = "preferences shortcut menu bar chats", shortcut = "secondary-,", first = true },
	{ mod = "settings-chats", label = "Chats", words = "settings keep delete old shortcut menu bar" },
	{ mod = "settings-models", label = "Models", words = "settings lumen moltis providers endpoint API key" },
	{ mod = "settings-connections", open = "settings/connections", label = "Connections", words = "settings accounts tools mcp servers" },
	{ mod = "settings-environment", label = "Environment", words = "settings variables" },
	{ mod = "settings-interface", label = "Interface", words = "settings navigation left side bar sidebar layout open chats stacked beside" },
	{ mod = "settings-plugins", label = "Plugins", words = "settings agent skill extensions" },
	{ mod = "settings-security", label = "Security", words = "settings ssh gpg keys commit signing hosts" },
}

local function asked(chat: any): any
	local permissions = chat.view and chat.view.permissions
	return if chat.waiting and permissions then permissions[1] else nil
end

-- Every chat but the one shown, newest first: `rows` as the provider has them,
-- with how those loaded stand now. Until it answers, those loaded.
local function chats_of(app: any, rows: { any }?, shown: string?): { Entry }
	local out: { Entry } = {}
	local live: any = look.records(app)
	local listed: { [string]: boolean } = {}
	local function add(id: string, cwd: string?, title: string, row: any)
		if listed[id] or id == shown then
			return
		end
		listed[id] = true
		local chat = live[id]
		local view = chat and chat.view
		title = (chat and chat.name) or (view and view.title) or title
		table.insert(out, {
			id = `chat:{id}`, label = title, tag = "Chat", icon = "message-circle",
			chat = id, said = row and row.reply, time = row and row.time, words = row and row.folder_name,
			working = (view and view.status == "working") or (not chat and row and row.working) or false,
			ask = chat and asked(chat),
			pick = { msg = { open = { chat = id, cwd = cwd, title = title } } },
		})
	end
	-- One too new to be in the rows leads them; one too old for them, which
	-- is loaded all the same, comes last. Windows are numbered as they are made.
	local known: { [string]: boolean } = {}
	local newest = 0
	for _, row in rows or {} do
		known[row.chat] = true
		newest = math.max(newest, look.window_number(row.cwd) or 0)
	end
	local older: { any } = {}
	for _, chat in (app.chat and app.chat.chats) or {} do
		local number = look.window_number(chat.cwd)
		if chat.owner ~= "shell" or known[chat.id] or not number then
			continue
		elseif number > newest then
			add(chat.id, chat.cwd, "New chat", nil)
		else
			table.insert(older, chat)
		end
	end
	for _, row in rows or {} do
		add(row.chat, row.cwd, row.title, row)
	end
	for _, chat in older do
		add(chat.id, chat.cwd, "New chat", nil)
	end
	return out
end

-- All but the chats.
local function rest_of(app: any, apps: any, shown: string?, mute_popups: boolean?): { Entry }
	local out: { Entry } = {}
	for _, menu in OFFERS.menus do
		for _, item in menu.items do
			local known = ITEMS[item.label]
			if not known or (known.chat and not shown) or (item.mod and not table.find(app.mods, item.mod)) then
				continue
			end
			table.insert(out, {
				id = `do:{item.label}`, tag = "Action", shortcut = item.shortcut, first = known.first, words = known.words,
				label = if mute_popups and item.msg == "mute-popups" then "Unmute Agent Popups" else item.label,
				icon = if mute_popups and item.msg == "mute-popups" then "bell" else known.icon,
				pick = if item.command then { command = item.command } else { msg = item.msg },
			})
		end
	end
	-- The header's, in no menu.
	table.insert(out, { id = "do:Home", label = "Home", tag = "Action", icon = "house", words = "dashboard", pick = { msg = "home" } })
	if table.find(app.mods, "report-issue") then
		table.insert(out, { id = "do:Report Issue", label = "Report Issue", tag = "Action", icon = "circle-dot", words = "bug feedback feature github problem", pick = { msg = "report-issue" } })
	end
	for _, page in SETTINGS do
		if table.find(app.mods, page.mod) then
			table.insert(out, { id = `settings:{page.id or page.mod}`, label = page.label, tag = "Settings", icon = "settings", words = page.words, shortcut = page.shortcut, first = page.first, pick = { settings = page.open or page.mod } })
		end
	end
	for _, list in { apps.kept or {}, apps.recent or {} } do
		for _, found in list do
			-- The View menu has those already.
			if found.id ~= "schedules" and found.id ~= "agents" then
				table.insert(out, { id = `app:{found.id}`, label = found.title, tag = "App", icon = found.icon, pick = { msg = { activity = found.id } } })
			end
		end
	end
	for _, saved in (app.chat and app.chat.saved) or {} do
		if table.find(app.mods, saved.id) then
			table.insert(out, { id = `saved:{saved.id}`, label = saved.name, tag = "Saved UI", icon = "bookmark", pick = { msg = { open_ui = saved.id } } })
		end
	end
	return out
end

-- How well one word of what is typed fits a name: its beginning, then a word's,
-- then anywhere in it, then the first letters of its words.
local function fit(name: string, initials: string, word: string): number?
	local at = string.find(name, word, 1, true)
	if at == 1 then
		return 100
	end
	local inside = at ~= nil
	while at do
		if string.find(string.sub(name, at - 1, at - 1), "[%s%p]") then
			return 80
		end
		at = string.find(name, word, at + 1, true)
	end
	return if inside then 50 elseif #word > 1 and string.find(initials, word, 1, true) then 45 else nil
end

local function score(entry: Entry, words: { string }): number?
	local name = string.lower(entry.label)
	local letters: { string } = {}
	for letter in string.gmatch(name, "%f[%w](%w)") do
		table.insert(letters, letter)
	end
	local initials, also = table.concat(letters), string.lower(`{entry.words or ""} {entry.tag}`)
	local total = 0
	for _, word in words do
		local fits = fit(name, initials, word) or (if string.find(also, word, 1, true) then 25 else nil)
		if not fits then
			return nil
		end
		total += fits
	end
	-- A shorter name is more of what was typed.
	return total / #words - math.min(#name, 100) * 0.01
end

-- What a choice made before adds: enough to pass a like match, never to pass
-- a much better one.
local function boost(used: { [string]: number }, id: string): number
	return math.min(15, 8 * math.log(1 + (used[id] or 0)))
end

-- Counts a choice. Luau has no clock, so each one fades those before it: what
-- is chosen often and lately counts the most.
local function choose(used: { [string]: number }, id: string)
	for key, count in used do
		used[key] = if count < 0.1 then nil else count * 0.94
	end
	used[id] = (used[id] or 0) + 1
end

type Ranked = { entry: Entry, score: number, index: number }

-- The entries every word of `query` is in, best first, else in their order.
local function find(entries: { Entry }, query: string, used: { [string]: number }): { Entry }
	local words: { string } = {}
	for word in string.gmatch(string.lower(query), "%S+") do
		table.insert(words, word)
	end
	local ranked: { Ranked } = {}
	for index, entry in entries do
		local fits = if #words > 0 then score(entry, words) else nil
		if fits then
			table.insert(ranked, { entry = entry, score = fits + boost(used, entry.id), index = index })
		end
	end
	table.sort(ranked, function(a: Ranked, b: Ranked)
		return if a.score ~= b.score then a.score > b.score else a.index < b.index
	end)
	local out: { Entry } = {}
	for _, one in ranked do
		table.insert(out, one.entry)
	end
	return out
end

local all = { chats = chats_of, rest = rest_of, find = find, choose = choose, asked = asked }

return component {
	title = "Palette Entries",
	category = "Simple",
	icon = "list-filter",
	description = "What Simple's command palette offers, and how it ranks what is typed; it draws nothing.",
	when = "Simple's `simple-palette` only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "What the command palette finds", tone = "muted" }
	end,
}
