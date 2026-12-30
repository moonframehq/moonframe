-- Earlier Chats: the places on the left, their chats by date on the right,
-- and a search through all that was said.
--
-- There may be thousands of chats, so the provider gives them in pages, and
-- `ui.list` builds the rows in sight. The rows are kept beside the state, in
-- this file's own Luau, so none are saved, and each as one string: a component
-- has 8 MB, and as tables a few thousand would fill it. The pages
-- are read again when the provider's `revision` changes, as far down as the
-- user had come, and take the old ones' place all at once, so the list never
-- jumps or flickers.
--
-- Only the shell may ask the provider, so this asks through it, with
-- `{ ask = <message> }`, and hears the answers to ids that begin `history:`.

local confirm = use "confirm"
local copy_row = use "copy-row"
local example_gallery = use "example-gallery"
local recipe_picker = use "recipe-picker"
local history_lines = use "history-lines"
local history_menu = use "history-menu"
local history_picked = use "history-picked"
local history_picks = use "history-picks"
local history_rail = use "history-rail"
local history_row = use "history-row"
local history_watch = use "history-watch"
local icon_button = use "icon-button"
local learn_offer = use "learn-offer"
local saved_uis = use "saved-uis"
local picks: any = history_picks { data = true }
local lines: any = history_lines { data = true }
local menu_of: any = history_menu { data = true }
local pack: (Row) -> string = lines.pack
local unpack_row: (string) -> Row = lines.unpack_row
local id_of: (Item) -> string? = lines.id_of

type Row = { [string]: any }
-- A line of the list: a chat as `pack` made it, or a table with a day's
-- heading, a chat a search found, or a copy.
type Item = any
-- `at` is where each chat is in `items`, and `count` how many there are.
type Pages = { place: any, items: { Item }, at: { [string]: number }, count: number, day: string?, next: any, want: number }

type State = {
	-- The place shown; until the user picks one, what `start` says.
	place: any,
	recipes: boolean?,
	query: string,
	-- Numbers the searches, so an answer to an older one is dropped.
	seq: number,
	-- Numbers the pages asked for, on from the last time the list was open: an
	-- answer that comes after it closed is for none of its requests.
	asked: number,
	-- Return was pressed before the answer: open the first one found.
	eager: boolean,
	-- The search field takes the keyboard as this turns true.
	focus: boolean,
	-- What the arrows are on: a chat's or a copy's id.
	at: string?,
	-- Counts the times the list was asked to show it.
	reveal: number,
	-- The rail shows over the list, where there is no room beside it.
	rail: boolean,
	over: any,
	-- The chat, or the folder, whose menu is open.
	menu: string?,
	folder_menu: any,
	expanded: string?,
	naming: { id: any, value: string, chat: string? }?,
	-- What the user is asked before it is deleted.
	asks: { chat: string?, cwd: string?, folder: any, name: string, picked: boolean? }?,
	-- The user ticks chats, to delete them together: a click ticks one.
	picking: boolean?,
	-- The one ticked last, from where a Shift-click goes on.
	anchor: string?,
	-- All are to be ticked, and older ones are still being read.
	all: boolean?,
	problem: string?,
	-- The user sent the offer to learn from other apps' chats away.
	unoffered: boolean?,
	-- How learning from them goes, as `learn-year` tells.
	learning: any,
}

type Props = {
	id: string?,
	history: any,
	examples: any,
	copies: { any }?,
	shown: string?,
	start: string?,
	saved: { any }?,
	opens: string?,
	width: number?,
	words: string?,
	narrow: boolean?,
	mac: boolean?,
}

-- Rows asked for at a time: more in one answer would hold up a frame.
local PAGE = 100
-- As far down as the list goes; a search finds what is older.
local DEPTH = 5000
local HITS = 50
local ROW, DAY = 60, 30
local RAIL = 176

-- What shows, what is being read to replace it, and the request under way.
local pages: Pages? = nil
local coming: Pages? = nil
local waiting: { id: string, more: boolean }? = nil
-- The provider changed something while a request was under way.
local again = false
local hits: { seq: number, rows: { Row }, more: boolean }? = nil
-- The chats ticked.
local picked = picks.new()
-- Those being deleted, which show no more though a page may still have them.
local gone: { [string]: boolean } = {}

local function ask(msg: any, id: string): any
	msg.id = id
	return { to = "parent", msg = { ask = msg } }
end

local function act(msg: any): any
	return ask(msg, "history:act")
end

local function place_of(state: State, props: Props): any
	if state.place ~= nil then
		return state.place
	elseif props.start then
		return props.start
	end
	-- With no chat yet, there are the examples to see.
	local none = props.history and props.history.total == 0 and #(props.copies or {}) == 0
	local examples = props.examples
	return if none and examples and not examples.hidden then "examples" else "recent"
end

-- Whether the provider has the chats of a place.
local function paged(place: any): boolean
	return place ~= "examples" and place ~= "received" and place ~= "saved"
end

local function fresh(place: any, want: number): Pages
	return { place = place, items = {}, at = {}, count = 0, day = nil, next = nil, want = want }
end

-- A ticked chat is asked about as it is now: it may have begun to work since.
local function seen(row: Row)
	if picked.rows[row.chat] then
		picks.tick(picked, row.chat, pack(row))
	end
end

local function add(to: Pages, rows: { Row }, next: any)
	for _, row in rows do
		seen(row)
		-- One that moved up while the pages were read is in both.
		if not to.at[row.chat] and not gone[row.chat] then
			if row.day ~= to.day then
				to.day = row.day
				table.insert(to.items, { day = row.day })
			end
			table.insert(to.items, pack(row))
			to.at[row.chat] = #to.items
			to.count += 1
		end
	end
	to.next = if to.count < DEPTH then next else nil
end

-- Leaves out those in `gone`, and the days with none left.
local function without(from: Pages?): Pages?
	if not from then
		return nil
	end
	local to = fresh(from.place, from.want)
	local day: Item = nil
	for _, item in from.items do
		if type(item) == "table" then
			day = item
			continue
		end
		local id = id_of(item) :: string
		if gone[id] then
			continue
		elseif day then
			to.day = day.day
			table.insert(to.items, day)
			day = nil
		end
		table.insert(to.items, item)
		to.at[id] = #to.items
		to.count += 1
	end
	to.next = from.next
	return to
end

local function request(state: State, place: any, after: any, more: boolean): any
	state.asked += 1
	local id = `history:page:{state.asked}`
	waiting = { id = id, more = more }
	return ask({ history = place, after = after, limit = PAGE }, id)
end

-- Reads the place shown again, as far as it was read before.
local function refresh(state: State, props: Props): { any }
	local place = place_of(state, props)
	again = false
	if not paged(place) then
		waiting, coming = nil, nil
		return {}
	end
	local want = if pages and pages.place == place then pages.count else 0
	coming = fresh(place, want)
	return { request(state, place, nil, false) }
end

local function search(state: State): { any }
	state.seq += 1
	return { ask({ search = state.query, limit = HITS, seq = state.seq }, "history:search") }
end

-- Ticks the chats in `items` from `first` to `last`; copies are not the user's.
local function tick_all(items: { Item }, first: number, last: number)
	for index = first, last do
		local item = items[index]
		if type(item) == "string" then
			picks.tick(picked, id_of(item), item)
		elseif item.row then
			picks.tick(picked, item.row.chat, pack(item.row))
		end
	end
end

local function pick_none(state: State)
	picked = picks.new()
	state.anchor, state.all = nil, nil
end

-- Ticks all of `items`, and reads on while the place has more.
local function pick_all(state: State, items: { Item }): { any }
	tick_all(items, 1, #items)
	local read = pages
	state.all = nil
	if state.query ~= "" or not read or read.next == nil then
		return {}
	end
	state.all = true
	return if waiting then {} else { request(state, read.place, read.next, true) }
end

local function paged_in(state: State, msg: any, props: Props): { any }
	local more = waiting ~= nil and waiting.more
	waiting = nil
	if not msg.ok then
		coming, state.all = nil, nil
		state.problem = msg.error or "The chats could not be read."
		return {}
	end
	local to = if more then pages else coming
	if not to then
		return {}
	end
	local before = to.count
	add(to, msg.rows or {}, msg.next)
	-- A page may hold only chats being deleted: on to one with some to show.
	if to.next ~= nil and (if more then to.count == before else to.count < math.max(to.want, 1)) then
		return { request(state, to.place, to.next, more) }
	end
	pages, coming = to, nil
	if again then
		return refresh(state, props)
	end
	return if state.all then pick_all(state, to.items) else {}
end

local function copies_for(state: State, props: Props): { Item }
	local found: { Item } = {}
	if state.picking then
		return found
	end
	local query = string.lower(state.query)
	for _, copy in props.copies or {} do
		if query == "" or string.find(string.lower(`{copy.title} {copy.from or ""}`), query, 1, true) then
			table.insert(found, { copy = copy })
		end
	end
	return found
end

local function with(items: { Item }, copies: { Item }): { Item }
	if #copies == 0 then
		return items
	end
	local all = table.clone(items)
	table.insert(all, { day = "Received" })
	table.move(copies, 1, #copies, #all + 1, all)
	return all
end

-- What the list shows, and whether that is what a search found.
local function items_of(state: State, props: Props): ({ Item }?, boolean)
	if state.query ~= "" and hits then
		local items: { Item } = {}
		for _, row in hits.rows do
			table.insert(items, { row = row })
		end
		return with(items, copies_for(state, props)), true
	end
	-- As a search begins, the chats stay until its first answer.
	local place = place_of(state, props)
	if place == "received" then
		return copies_for(state, props), false
	end
	local read = pages
	if not paged(place) or not read then
		return nil, false
	elseif read.place == "recent" and read.next == nil and state.query == "" then
		return with(read.items, copies_for(state, props)), false
	end
	return read.items, false
end

-- Where `id` is in `items`, those the list shows.
local function index_of(items: { Item }, id: string?): number?
	if id == nil then
		return nil
	end
	local read = pages
	local at = read and read.at[id]
	if at and type(items[at]) == "string" then
		return at
	end
	for index, item in items do
		if type(item) == "table" and id_of(item) == id then
			return index
		end
	end
	return nil
end

local function row_of(id: string?): Row?
	local found, read = hits, pages
	for _, row in if found then found.rows else {} do
		if row.chat == id then
			return row
		end
	end
	local at = read and id and read.at[id]
	return if read and at then unpack_row(read.items[at]) else nil
end

-- Shows a change at once; the provider's next answer has it too.
local function change(id: string, fields: Row)
	local function set(row: Row)
		for key, value in fields do
			row[key] = value
		end
	end
	local found, read = hits, pages
	for _, row in if found then found.rows else {} do
		if row.chat == id then
			set(row)
		end
	end
	local at = read and read.at[id]
	if read and at then
		local row = unpack_row(read.items[at])
		set(row)
		read.items[at] = pack(row)
	end
end

local function open(id: string, props: Props): { any }
	for _, copy in props.copies or {} do
		if copy.id == id then
			return { { to = "parent", msg = { copy = id } } }
		end
	end
	local row = row_of(id)
	return if row then { { to = "parent", msg = { open = row } } } else {}
end

-- Ticks a chat or takes its tick away; with `through`, ticks all from the one
-- ticked last to it.
local function toggle(state: State, props: Props, id: string, through: boolean?)
	local items = items_of(state, props) or {}
	local at = index_of(items, id)
	if not at then
		return
	end
	state.picking, state.all, state.at = true, nil, nil
	local from = if through then index_of(items, state.anchor) else nil
	if from then
		tick_all(items, math.min(from, at), math.max(from, at))
	elseif picked.rows[id] and not through then
		picks.untick(picked, id)
	else
		tick_all(items, at, at)
	end
	state.anchor = id
end

local function choose(state: State, props: Props, id: string): { any }
	if not state.picking then
		return open(id, props)
	end
	toggle(state, props, id)
	state.at = id
	return {}
end

local function move(state: State, props: Props, by: number)
	local items = items_of(state, props) or {}
	local at = index_of(items, state.at)
	local index = if at then at + by else (if by > 0 then 1 else #items)
	while items[index] and not id_of(items[index]) do
		index += by
	end
	if items[index] then
		state.at = id_of(items[index])
		state.reveal += 1
	end
end

local function folder_named(props: Props, id: any): any
	for _, folder in (props.history and props.history.folders) or {} do
		if folder.id == id then
			return folder
		end
	end
	return nil
end

local function close_menus(state: State)
	state.menu, state.folder_menu, state.expanded = nil, nil, nil
end

local function go(state: State, props: Props, place: any): { any }
	state.place = place
	state.recipes = nil
	state.rail = false
	state.at = nil
	state.query = ""
	state.all, state.anchor = nil, nil
	if not paged(place) then
		state.picking = nil
		pick_none(state)
	end
	hits = nil
	return refresh(state, props)
end

local function file(chat: string, folder: any): any
	change(chat, { folder = folder })
	return act { move = chat, folder = folder }
end

local function pick(state: State, id: string, props: Props): { any }
	local chat = state.menu
	local folder: any = folder_named(props, state.folder_menu)
	close_menus(state)
	if folder then
		if id == "rename-folder" then
			state.naming = { id = folder.id, value = folder.name } :: any
		elseif id == "delete-folder" then
			state.asks = { folder = folder.id, name = folder.name } :: any
		end
		return {}
	end
	local row = row_of(chat)
	if not chat or not row then
		return {}
	elseif id == "select" then
		toggle(state, props, chat)
	elseif id == "read" then
		local read = row.unread == true
		change(chat, { unread = not read })
		return { act { read = chat, on = read } }
	elseif id == "favorite" then
		local on = not row.favorite
		change(chat, { favorite = on })
		return { act { favorite = chat, on = on } }
	elseif id == "new-folder" then
		state.naming = { id = nil, value = "", chat = chat }
		state.rail = true
	elseif id == "no-folder" then
		return { file(chat, false) }
	elseif id == "delete" then
		state.asks = { chat = chat, cwd = row.cwd, name = row.title }
	elseif string.sub(id, 1, 3) == "to:" then
		for _, each in (props.history and props.history.folders) or {} do
			if `to:{each.id}` == id then
				return { file(chat, each.id) }
			end
		end
	end
	return {}
end

-- The folder's name is typed: makes it, or gives it to the one renamed.
local function named(state: State): { any }
	local naming = state.naming
	state.naming = nil
	local name = naming and string.match(naming.value, "^%s*(.-)%s*$") or ""
	if not naming or name == "" then
		return {}
	elseif naming.id ~= nil then
		return { act { rename_folder = naming.id, name = name } }
	end
	-- The answer says which chat it was made for.
	return { ask({ new_folder = name }, `history:folder:{naming.chat or ""}`) }
end

local function still(rows: { Row }): { Row }
	local kept: { Row } = {}
	for _, row in rows do
		if not gone[row.chat] then
			table.insert(kept, row)
		end
	end
	return kept
end

local function delete(state: State, props: Props): { any }
	local asks = state.asks
	state.asks = nil
	if not asks then
		return {}
	elseif asks.picked then
		local chats: { string } = {}
		for _, id in picked.order do
			local parts = string.split(picked.rows[id], lines.MARK)
			table.insert(chats, `{id} {string.match(parts[2], "window%-(%d+)$") or ""}`)
			gone[id] = true
		end
		state.picking, state.at = nil, nil
		pick_none(state)
		pages, coming = without(pages), without(coming)
		if hits then
			hits.rows = still(hits.rows)
		end
		return if #chats > 0 then { { to = "parent", msg = { forget_all = table.concat(chats, "\n") } } } else {}
	elseif asks.chat then
		return { { to = "parent", msg = { forget = asks.chat, cwd = asks.cwd } } }
	end
	local sends = if place_of(state, props) == asks.folder then go(state, props, "recent") else {}
	table.insert(sends, act { delete_folder = asks.folder })
	return sends
end

local function answered(state: State, msg: any, props: Props): { any }
	local id = msg.reply
	if waiting and id == waiting.id then
		return paged_in(state, msg, props)
	elseif id == "history:search" then
		if msg.seq ~= nil and msg.seq ~= state.seq or state.query == "" then
			return {}
		elseif not msg.ok then
			state.problem = msg.error or "The search did not work."
			return {}
		end
		for _, row in msg.hits or {} do
			seen(row)
		end
		hits = { seq = state.seq, rows = still(msg.hits or {}), more = msg.more == true }
		local items = items_of(state, props) or {}
		if not index_of(items, state.at) then
			state.at = nil
			move(state, props, 1)
		end
		if state.eager and state.at then
			state.eager = false
			return choose(state, props, state.at)
		end
	elseif not msg.ok and string.sub(id, 1, 13) ~= "history:page:" then
		-- What was shown at once did not happen.
		state.problem = msg.error or "That did not work."
		return refresh(state, props)
	else
		local chat = string.match(id, "^history:folder:(.+)$")
		if chat and msg.folder ~= nil then
			return { file(chat, msg.folder) }
		end
	end
	return {}
end

local function step(state: State, msg: any, props: Props): { any }
	if type(msg) == "table" and type(msg.reply) == "string" then
		return answered(state, msg, props)
	end
	if type(msg) == "table" and msg.stale ~= nil then
		local sends = {}
		if waiting then
			again = true
		else
			sends = refresh(state, props)
		end
		if state.query ~= "" then
			table.insert(sends, search(state)[1])
		end
		return sends
	end
	if type(msg) == "table" and msg.not_gone then
		gone[msg.not_gone] = nil
		state.problem = msg.error or "Some chats could not be deleted."
		local sends = refresh(state, props)
		if state.query ~= "" then
			table.insert(sends, search(state)[1])
		end
		return sends
	end
	state.problem = nil
	local kind = if type(msg) == "table" then msg.msg else msg
	if type(msg) == "table" and msg.topic == "simple/learn" then
		state.learning = msg.value
	elseif kind == "learn" or kind == "learn-pause" or kind == "learn-stop" then
		return { { to = "parent", msg = kind } }
	elseif kind == "learn-dismissed" then
		state.unoffered = true
	elseif kind == "more" then
		if pages and pages.next ~= nil and not waiting and pages.place == place_of(state, props) then
			return { request(state, pages.place, pages.next, true) }
		end
	elseif kind == "query" then
		state.query = msg.value or ""
		state.eager = false
		state.at, state.anchor, state.all = nil, nil, nil
		if string.match(state.query, "^%s*$") then
			state.query = ""
			state.seq += 1
			hits = nil
		else
			return search(state)
		end
	elseif kind == "choose" then
		if state.query ~= "" and (not hits or hits.seq ~= state.seq) then
			state.eager = true
		elseif state.at then
			return choose(state, props, state.at)
		end
	elseif kind == "up" or kind == "down" then
		move(state, props, if kind == "up" then -1 else 1)
	elseif kind == "escape" then
		if state.query == "" and state.picking then
			state.picking = nil
			pick_none(state)
			return {}
		elseif state.query == "" then
			return { { to = "parent", msg = "history" } }
		end
		state.query = ""
		state.seq += 1
		state.at = nil
		hits = nil
	elseif kind == "picking" then
		state.picking = not state.picking
		pick_none(state)
	elseif kind == "pick-none" then
		pick_none(state)
	elseif kind == "pick-all" then
		-- What shows until a search answers is not what it finds.
		if state.query ~= "" and (not hits or hits.seq ~= state.seq) then
			return {}
		end
		return pick_all(state, items_of(state, props) or {})
	elseif kind == "delete-picked" then
		state.asks = if #picked.order > 0 then { picked = true, name = "" } :: any else nil
	elseif kind == "recipes" then
		state.recipes = not state.recipes
	elseif kind == "find" then
		if state.recipes then
			return { { to = "recipe-picker#ideas", msg = "find" } }
		end
		if place_of(state, props) == "saved" then
			return { { to = "saved-uis#saved", msg = "find" } }
		end
		state.focus = true
	elseif kind == "show-chats" then
		return if place_of(state, props) == "saved" then go(state, props, "recent") else {}
	elseif kind == "left" then
		state.focus = false
	elseif kind == "settings" then
		return { { to = "parent", msg = "settings" } }
	elseif kind == "read-all" then
		return { act { read = true } }
	elseif kind == "read-examples" then
		return { act { read_examples = true } }
	elseif kind == "rail" then
		state.rail = not state.rail
	elseif kind == "rail-away" then
		state.rail = state.naming ~= nil
	elseif kind == "new-folder" then
		state.naming = { id = nil, value = "" }
	elseif kind == "naming" then
		if state.naming then
			state.naming.value = msg.value or ""
		end
	elseif kind == "named" then
		return named(state)
	elseif kind == "not-named" then
		state.naming = nil
	elseif kind == "close-menu" then
		close_menus(state)
	elseif kind == "delete" then
		return delete(state, props)
	elseif kind == "keep" then
		state.asks = nil
	elseif type(msg) ~= "table" then
		return {}
	elseif msg.go ~= nil then
		return go(state, props, msg.go)
	elseif msg.open and (state.picking or msg.secondary or msg.shift) then
		toggle(state, props, msg.open, msg.shift)
	elseif msg.open then
		return open(msg.open, props)
	elseif msg.menu then
		close_menus(state)
		state.menu = msg.menu
	elseif msg.folder_menu ~= nil then
		close_menus(state)
		state.folder_menu = msg.folder_menu
	elseif msg.expand then
		state.expanded = if state.expanded == msg.expand then nil else msg.expand
	elseif msg.pick then
		return pick(state, msg.pick, props)
	elseif msg.onto ~= nil then
		local chat = type(msg.carry) == "table" and msg.carry.chat
		if msg.phase == "over" then
			state.over = if chat then msg.onto else nil
		elseif msg.phase == "leave" then
			if state.over == msg.onto then
				state.over = nil
			end
		elseif msg.phase == "drop" then
			state.over = nil
			if chat and msg.onto == "favorites" then
				change(chat, { favorite = true })
				return { act { favorite = chat, on = true } }
			elseif chat then
				return { file(chat, msg.onto) }
			end
		end
	elseif msg.hide_examples then
		local sends = go(state, props, "recent")
		table.insert(sends, act { hide_examples = true })
		return sends
	elseif msg.action == "delete_ui" then
		if place_of(state, props) == "saved" then
			return { { to = "saved-uis#saved", msg = msg } }
		end
		state.problem = if msg.ok then nil else msg.error
	elseif msg.recipe or msg.example or msg.copy or msg.delete_copy or msg.open_ui or msg.seed or msg.start_with or msg.ask then
		return { { to = "parent", msg = msg } }
	end
	return {}
end

local function count_of(count: number, more: boolean): string
	return if count == 1 and not more then "1 chat" else `{count}{if more then "+" else ""} chats, newest first`
end

local function empty(state: State, place: any, found: boolean): string
	if found then
		return "No chat matches"
	elseif place == "favorites" then
		return "No favorites yet"
	elseif place == "recent" then
		return "No chats yet"
	end
	return "No chats here"
end

return component<<Props>> {
	title = "Chat History",
	category = "Simple",
	icon = "history",
	description = "Earlier Chats: folders and saved UIs on the left, chats by date, unread ones marked, and a search in all that was said.",
	when = "Simple's shell only. It asks the chat provider through the shell with `{ ask = <message> }`, and tells it `{ open = row }`, `{ example = id }`, `{ copy = id }`, `{ delete_copy = id }`, `{ forget = id, cwd }`, `{ forget_all = <a line each: id, window> }`, `learn`, `learn-pause`, `learn-stop`, `settings`, what `saved-uis` sends and `history` to close.",
	props = {
		["history"] = "`app.chat.history`: { revision, total, unread, folders, keep }",
		["examples"] = "`app.chat.examples`",
		["copies"] = "the chats someone sent, { id, title, from? }",
		["shown"] = "the id of the chat or copy open behind it",
		["saved"] = "`app.chat.saved`, the saved UIs",
		["opens"] = "what Simple opens with, as `saved-uis` has it",
		["width"] = "what it all has to fill",
		["start"] = "the place to open on; Recent, or Examples while there is no chat",
		["words"] = "what to open on a search for",
		["narrow"] = "no room for the places beside the list: they fold away behind a button",
		["mac"] = "name the search's shortcut as a Mac does",
	},
	styles = {
		[".history-side"] = { border = "right", border_color = "border" },
		[".history-over"] = { background = "background", border = "right", border_color = "border", shadow = "0 8px 30px #00000026" },
		[".history-search"] = { background = "card", border = "all", border_color = "border", radius = 10, padding = { 0, 10 }, gap = 8 },
		[".history-search:searching"] = { border_color = "accent" },
		[".history-field"] = { background = "#00000000", border = "none", padding = { 4, 0 } },
		[".history-list"] = { padding = { 0, 10, 10, 10 } },
		[".history-day"] = { padding = { 8, 10, 0, 10 } },
		[".history-found"] = { padding = { 0, 20, 6, 20 } },
		[".history-problem"] = { padding = { 0, 20, 6, 20 } },
	},
	example = { id = "example", history = { revision = 1, total = 0, unread = 0, folders = {} } },

	subscribe = { "simple/learn" },

	init = function(previous: any, props: Props)
		-- Each time it opens it starts from the top.
		local kept = previous or {}
		picked, gone = picks.new(), {}
		local state = {
			place = nil,
			query = props.words or "",
			seq = kept.seq or 0,
			asked = kept.asked or 0,
			eager = false,
			focus = true,
			at = nil,
			reveal = kept.reveal or 0,
			rail = false,
			unoffered = kept.unoffered == true,
		} :: State
		return state, if state.query ~= "" then search(state) else nil
	end,

	update = function(state: State, msg: any, props: Props)
		return state, step(state, msg, props)
	end,

	build = function(props: Props, state: State, app: any)
		local history = props.history or {}
		local folders = history.folders or {}
		local place = place_of(state, props)
		local items, found = items_of(state, props)
		local names: { [any]: string } = {}
		for _, folder in folders do
			names[folder.id] = folder.name
		end
		local windows: { [string]: any } = {}
		for _, kind in (app and app.kinds) or {} do
			windows[kind.kind] = kind
		end
		local rail = history_rail {
			place = if found then nil else place,
			unread = history.unread,
			saved = #(props.saved or {}),
			folders = folders,
			received = #(props.copies or {}) > 0,
			examples = props.examples,
			over = state.over,
			menu = state.folder_menu,
			naming = state.naming,
		}

		local function draw(item: Item): any
			local row: any = if type(item) == "string" then unpack_row(item) else item.row
			if type(item) == "table" and item.day then
				return ui.row { key = `day-{(string.gsub(item.day, "[^%w]", "-"))}`, class = "history-day", ui.text { item.day, size = "small", tone = "muted" } }
			elseif type(item) == "table" and item.copy then
				return copy_row { copy = item.copy, selected = item.copy.id == (state.at or props.shown) }
			elseif not row then
				return nil
			end
			local window = windows[`mod:{string.match(row.cwd or "", "([^/\\]+)$") or ""}`]
			return ui.column {
				-- On the row itself, so the list keeps its place as chats arrive.
				key = `chat-{row.chat}`,
				gap = "none",
				history_row {
					chat = row,
					icon = window and window.icon,
					window = window ~= nil,
					folder = if row.folder then (names[row.folder] or tostring(row.folder)) else nil,
					found = found,
					selected = row.chat == (if found or state.at then state.at else props.shown),
					picked = if state.picking then picked.rows[row.chat] ~= nil else nil,
					menu = if state.menu == row.chat then menu_of(row, folders) else nil,
					expanded = state.expanded,
				},
			}
		end

		-- They have a search of their own.
		local shelf = not found and place == "saved"
		local body: any = ui.column { grow = true }
		if state.recipes then
			body = recipe_picker { id = "ideas", narrow = props.narrow }
		elseif not found and place == "examples" then
			body = ui.column { grow = true, gap = "none", example_gallery { examples = (props.examples and props.examples.list) or {} } }
		elseif shelf then
			body = saved_uis { id = "saved", start = props.opens or "last", kinds = app and app.kinds, width = (props.width or 680) - (if props.narrow then 0 else RAIL), narrow = props.narrow, folded = not state.rail, mac = props.mac }
		elseif items and #items == 0 and (found or not pages or pages.next == nil) then
			body = ui.row { grow = true, justify = "center", style = { padding = { 40, 0 } }, ui.text { empty(state, place, found), tone = "muted" } }
		elseif items then
			local at = index_of(items, state.at)
			local shows = if found then "found" elseif place == "received" or not pages then "received" else tostring(pages.place)
			body = ui.list {
				-- Another place starts from its top.
				id = `history-{(string.gsub(shows, "[^%w_-]", "-"))}`,
				class = "history-list",
				grow = true,
				count = #items,
				row_height = function(index)
					local item = items[index]
					return if type(item) == "table" and item.day then DAY else ROW
				end,
				scroll_to = if at then { row = at, seq = state.reveal } else nil,
				reach_end = if found then nil else "more",
				row = function(index)
					return draw(items[index])
				end,
			}
		end

		local asks = state.asks
		local title, message, going = "", "", nil
		if asks and asks.picked then
			title, message, going = picks.question(picked, unpack_row)
		elseif asks and asks.chat then
			title, message = `Delete “{asks.name}”?`, "What was said is deleted too. This can't be undone."
		elseif asks then
			title, message = `Delete the folder “{asks.name}”?`, "Its chats stay, in Recent."
		end
		-- The provider can't open what it keeps.
		local problem = state.problem or history.error
		return ui.row {
			grow = true,
			gap = "none",
			-- A few ids, taken in turn: each is kept as saved state.
			history.revision ~= nil and history_watch { id = `revision-{history.revision % 97}`, msg = { stale = history.revision } },
			not props.narrow and ui.column { class = "history-side", width = RAIL, shrink = false, gap = "none", rail },
			ui.column {
				grow = true,
				gap = "none",
				not shelf and not state.recipes and ui.row {
					shrink = false,
					align = "center",
					gap = "small",
					style = { padding = { 6, 16, 8, 16 } },
					props.narrow and icon_button { icon = "panel-left", tooltip = "Folders", active = state.rail, msg = "rail" },
					ui.row {
						class = "history-search",
						state = if state.query ~= "" then "searching" else nil,
						grow = true,
						height = 34,
						align = "center",
						ui.icon { name = "search", size = "small", tone = "muted" },
						ui.input {
							id = "past",
							class = "history-field",
							grow = true,
							focus = state.focus,
							blur = "left",
							value = state.query,
							placeholder = "Search all chats",
							change = "query",
							submit = "choose",
							keys = { up = "up", down = "down", escape = "escape" },
						},
						ui.text { if state.query ~= "" then "esc" elseif props.mac then "⌘F" else "Ctrl F", size = "small", tone = "muted" },
					},
					(found or paged(place)) and icon_button { icon = "list-checks", tooltip = if state.picking then "Stop selecting" else "Select chats to delete", active = state.picking == true, disabled = not state.picking and (history.total or 0) == 0, msg = "picking" },
					-- The examples have one of their own, for them alone.
					(found or place ~= "examples") and icon_button { icon = "check-check", tooltip = "Mark all as read", disabled = (history.unread or 0) == 0 and ((props.examples and props.examples.unread) or 0) == 0, msg = "read-all" },
				},
				problem and ui.row { class = "history-problem", shrink = false, ui.text { problem, size = "small", tone = "warning", wrap = true } },
				found and hits and ui.row {
					class = "history-found",
					shrink = false,
					align = "center",
					ui.text { count_of(#hits.rows, hits.more), size = "small", tone = "muted" },
					ui.spacer(),
					ui.text { if state.picking then "↑↓ to move, ↩ to tick" else "↑↓ to move, ↩ to open", size = "small", tone = "muted" },
				},
				not found and place == "recent" and learn_offer { apps = app and app.past and app.past.apps, elsewhere = app and app.past and app.past.elsewhere, memories = app and app.memories, learning = state.learning, unoffered = state.unoffered },
				body,
				state.picking and history_picked { count = #picked.order, some = found and hits ~= nil and hits.more, busy = state.all },
			},
			props.narrow and state.rail and ui.column { class = "history-over", width = RAIL + 24, gap = "none", float = { top = 0, left = 0, bottom = 0 }, outside = "rail-away", rail },
			confirm {
				open = asks ~= nil,
				danger = true,
				title = title,
				message = message,
				items = going,
				confirm_label = "Delete",
				confirm = "delete",
				cancel = "keep",
			},
		}
	end,
}
