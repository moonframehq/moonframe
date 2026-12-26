-- A list of things to act on: pull requests, issues, invoices to approve,
-- people to answer. It is in groups by who has to act, each row says why it is
-- there, and one opened is a decision with the answers to pick. The rows are
-- `items` in its props, and all it does is tell what draws it what was picked.
--
-- An app that starts chats for its items publishes `work/chats`, `{ [key] =
-- chat id }`. Where it does, an item can be handed to a chat: the list
-- publishes `work/ask`, `{ key, title, text }`, and shows how that chat is. A
-- key is the item's id after the list's `scope`, as ids are only a list's own.

local empty_state = use "empty-state"
local work_list_data = use "work-list-data"
local work_list_item = use "work-list-item"
local work_list_rows = use "work-list-rows"
local work_list_watch = use "work-list-watch"
local data: any = work_list_data {}

type Props = {
	id: string?,
	title: string?,
	note: string?,
	items: { any }?,
	stages: { any }?,
	opened: any,
	words: { one: string?, many: string? }?,
	look: string?,
	empty: { title: string, message: string?, icon: string?, busy: boolean? }?,
	refresh: boolean?,
	busy: boolean?,
	prompt: string?,
	scope: string?,
}

type State = {
	-- One stage only, and words to find.
	only: string?,
	text: string?,
	finding: boolean?,
	selected: any,
	open: any,
	look: string?,
	width: number,
	-- Scrolls the list to a line.
	reveal: any,
	-- Tells this list's items from another's, where its props don't say.
	scope: string?,
	-- The app's chats by key, once it said it takes them.
	chats: { [string]: string }?,
	-- What those chats do, by item, as `work-list-watch` says.
	doing: { [string]: any }?,
}

local NONE: { any } = {}

local KEYS = {
	j = { move = 1 },
	k = { move = -1 },
	down = { move = 1 },
	up = { move = -1 },
	enter = { move = 0, enter = true },
	escape = "close",
	["/"] = "slash",
	a = "all",
	c = "look",
	r = "refresh",
	w = "work",
}

-- What an app remembers an item's chat by.
local function chat_key(state: State, props: Props, id: any): string
	return `{props.scope or state.scope}:{id}`
end

-- What the chat of each item does, as `work-list-watch` last said.
local function doing_of(state: State, props: Props): any
	local doing: { [any]: any } = {}
	local told = state.doing
	if not told or next(told) == nil then
		return doing
	end
	for _, item in props.items or NONE do
		doing[item.id] = told[tostring(item.id)]
	end
	return doing
end

-- The items an app has a chat for, for `work-list-watch`.
local function chats_of(state: State, props: Props): { [string]: string }?
	local all = state.chats
	if not all or next(all) == nil then
		return nil
	end
	local chats: { [string]: string } = {}
	for _, item in props.items or NONE do
		chats[tostring(item.id)] = all[chat_key(state, props, item.id)]
	end
	return if next(chats) == nil then nil else chats
end

-- What shows now: the stages, the lines and the items among them.
local function shown(state: State, props: Props): any
	local doing = doing_of(state, props)
	local items = props.items or NONE
	local stages = data.stages_of(props.stages, items)
	local lines, rows = data.lines(items, stages, doing, state.only, state.text)
	return { items = items, stages = stages, lines = lines, rows = rows, doing = doing }
end

local function item_of(props: Props, id: any): any
	for _, item in props.items or NONE do
		if item.id == id then
			return item
		end
	end
	return nil
end

-- Goes to an item, and to its line in the list.
local function select(state: State, id: any, lines: { any })
	state.selected = id
	for index, line in lines do
		if line.item and line.item.id == id then
			-- The first of a group brings its heading.
			state.reveal = { row = if line.first and index > 1 then index - 1 else index, seq = (if state.reveal then state.reveal.seq else 0) + 1 }
		end
	end
end

local function open(state: State, id: any, now: any): { any }
	select(state, id, now.lines)
	state.open = id
	return { { to = "parent", msg = { open = id } } }
end

local function move(state: State, by: number, now: any): { any }
	local at = 0
	for index, item in now.rows do
		at = if item.id == state.selected then index else at
	end
	local item = now.rows[if at == 0 then 1 else math.clamp(at + by, 1, math.max(#now.rows, 1))]
	if not item then
		return {}
	elseif state.open ~= nil then
		return open(state, item.id, now)
	end
	select(state, item.id, now.lines)
	return {}
end

-- The item selected, while the filters show it.
local function selected(state: State, now: any): any
	for _, item in now.rows do
		if item.id == state.selected then
			return item
		end
	end
	return nil
end

-- Hands an item to a chat: the app opens the one it has, or a new one with
-- these words in its box, for the user to send.
local function work(state: State, props: Props, now: any): { any }
	local item = if state.open ~= nil then item_of(props, state.open) else selected(state, now)
	if not item or not state.chats then
		return {}
	end
	local text = item.prompt
	if not text then
		text = `{props.prompt or "Work on this with me"}: {if item.ref then `{item.ref} ` else ""}{item.title}`
		text ..= (if item.why then `\n{item.why}` else "") .. (if item.url then `\n{item.url}` else "")
	end
	return { { to = "topic:work/ask", msg = { key = chat_key(state, props, item.id), title = item.title, text = text } } }
end

return component {
	title = "Work List",
	category = "Lists",
	icon = "list-checks",
	description = "Things to act on, in groups by who has to act: counts that filter it, rows that say why they are there with their next step, and one opened as a decision with the answers to pick, checks and facts. Comfortable, or compact with a line each.",
	when = "Whenever what is listed waits for someone to do something: pull requests, issues, invoices to approve, requests, applications, a queue. For the user's own pull requests and issues on GitHub use `account-work`, which fills one by itself. For things to read or look through by date (mail, receipts) use `listing`; for columns to drag cards between use `kanban-column`; for one decision use `decision-card`.",
	props = {
		["id"] = "an id of its own",
		["title"] = "what the list is, over it",
		["note"] = "a few words after the title: where it is from, how old",
		["items"] = "{ id (kept for good), title, ref? (\"#482\", \"€412\"), why? (why it is there, in a few words), stage? (the id of its group), also? (other stages whose count and filter take it too), tone? = success | danger | warning | accent, act? (its next step in a word: it opens the item, and does nothing else), more? (how many others go with it), age? (\"3h\"), meta?, url?, prompt? (what to ask a chat about it) }, and for the one opened: state?, steps? = { names }, at? (the step it is at), ask? (the question), know? = { sentences }, choices? = { { id, title, text?, act? (its button), best? (recommended), primary? } }, checks? and checks_title? as `checks` takes them, facts? = { { label, value } }, text?, said? (what came of a choice), said_tone?, busy?, loading?",
		["stages"] = "the groups, in order: { id, title, label? (a shorter name for its count), tone?, filter? = true (only a count that filters, no group), working? = true (where an item goes while a chat works on it) }; without them, one for each `stage` in the items",
		["opened"] = "more of the item that is open, once it is known: { id, ... }, laid over the item",
		["words"] = "what items are called: { one = \"invoice\", many? }",
		["look"] = "\"comfortable\" (default) or \"compact\", until the user picks one",
		["empty"] = "what to say while there are no items: { title, message?, icon?, busy? }",
		["refresh"] = "a button, and `r`, that send \"refresh\"",
		["busy"] = "it is being read again",
		["scope"] = "where the items are from, such as \"linear\", when other lists may show the same ones: an item then has one chat in all of them. Without it, ids are this list's own",
		["prompt"] = "how the message to a chat starts, where an item has no `prompt`",
	},
	example = {
		id = "example",
		title = "Invoices",
		words = { one = "invoice" },
		stages = { { id = "you", title = "Needs you", tone = "accent" }, { id = "late", title = "Late", tone = "danger", filter = true }, { id = "planned", title = "Scheduled" } },
		items = {
			{ id = "power", ref = "€412", title = "Harbour Power, November", why = "Matches the contract, due Friday", stage = "you", tone = "success", act = "Pay", age = "3h", ask = "Pay €412 on Friday?", choices = { { id = "plan", title = "Pay on the due date", text = "You can stop it until then.", best = true, act = "Schedule" }, { id = "ask", title = "Ask them about it", act = "Draft" } } },
			{ id = "phone", ref = "€96", title = "Northwind Phone, October", why = "Due 12 days ago", stage = "you", also = "late", tone = "danger", act = "Pay", age = "12d" },
			{ id = "rent", ref = "€1,200", title = "Office rent, January", why = "Leaves on 2 January", stage = "planned", age = "3d" },
		},
	},
	usage = [[
local work_list = use "work-list"
work_list {
	id = "invoices", title = "Invoices", words = { one = "invoice" },
	stages = { { id = "you", title = "Needs you", tone = "accent" }, { id = "done", title = "Paid", tone = "success" } },
	items = {
		{ id = "power-11", ref = "€412", title = "Harbour Power, November", why = "Due Friday", stage = if state.answers["power-11"] then "done" else "you", act = "Pay",
			ask = "Pay €412 on Friday?", choices = { { id = "plan", title = "Pay on the due date", act = "Schedule", best = true } } },
	},
}

-- `update` hears { choose = "plan", item = "power-11" }, and { open = id }
-- as one opens: answer with `opened` where there is more to read first.
if type(msg) == "table" and msg.choose then
	state.answers[msg.item] = msg.choose
end
]],
	-- What a choice does is its user's to say.
	guarded = true,

	subscribe = { "work/chats" },

	init = function(previous: State?, _: Props, restored: boolean)
		local state: State = previous or { width = 720 }
		-- Kept with the state, so it is the same at the next launch.
		state.scope = state.scope or string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
		if restored then
			state.open, state.only, state.text, state.finding, state.reveal, state.doing = nil, nil, nil, nil, nil, nil
		end
		return state
	end,

	update = function(state: State, msg: any, props: Props)
		if type(msg) == "table" and msg.topic then
			state.chats = if type(msg.value) == "table" then msg.value else nil
			state.doing = if state.chats then state.doing else nil
			return state
		elseif msg == "close" then
			if state.finding then
				state.finding, state.text = nil, nil
			elseif state.open ~= nil then
				state.open = nil
				select(state, state.selected, shown(state, props).lines)
			else
				state.only, state.text = nil, nil
			end
			return state
		elseif msg == "all" then
			state.only, state.text, state.finding = nil, nil, nil
			return state
		elseif msg == "slash" then
			state.finding = state.open == nil or nil
			return state
		elseif msg == "look" then
			state.look = if (state.look or props.look) == "compact" then "comfortable" else "compact"
			return state
		elseif msg == "refresh" then
			return state, if props.refresh and not props.busy then { { to = "parent", msg = "refresh" } } else {}
		elseif msg == "work" then
			return state, work(state, props, shown(state, props))
		elseif type(msg) == "table" and msg.doing then
			state.doing = msg.doing
			return state
		elseif type(msg) == "table" and msg.measured then
			state.width = math.floor(msg.width or state.width)
			return state
		elseif type(msg) == "table" and msg.msg == "find" then
			state.text = msg.value
			return state
		elseif type(msg) == "table" and msg.only then
			state.only = if state.only == msg.only then nil else msg.only
			return state
		elseif type(msg) == "table" and msg.choose ~= nil then
			return state, { { to = "parent", msg = { choose = msg.choose, item = msg.item } } }
		end
		-- The rest goes to an item among those shown.
		if type(msg) ~= "table" then
			return state
		end
		local now = shown(state, props)
		if msg.enter then
			return state, if state.open == nil and selected(state, now) then open(state, state.selected, now) else move(state, 0, now)
		elseif msg.msg == "found" then
			state.finding = (msg.value or "") ~= "" or nil
			return state, move(state, 0, now)
		elseif msg.move then
			return state, move(state, msg.move, now)
		elseif msg.open ~= nil then
			return state, open(state, msg.open, now)
		end
		return state
	end,

	build = function(props: Props, state: State)
		local now = shown(state, props)
		local doing = now.doing
		local one = props.words and props.words.one or "item"
		local many = props.words and props.words.many or `{one}s`
		if #now.items == 0 then
			local empty: any = props.empty or { title = `No {many}` }
			local again = props.refresh == true and not empty.busy and not props.busy
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				keys = if again then { r = "refresh" } else nil,
				once = if again then { "r" } else nil,
				empty_state { icon = empty.icon or "list-checks", title = empty.title, message = empty.message, action = if again then "Refresh" else nil, msg = "refresh" },
			}
		end
		local works = state.chats ~= nil
		local item = if state.open ~= nil then item_of(props, state.open) else nil
		local body: any
		if item then
			local more = props.opened
			if type(more) == "table" and more.id == item.id then
				item = table.clone(item)
				for name, value in more do
					item[name] = value
				end
			end
			local place: number? = nil
			for index, row in now.rows do
				place = if row.id == item.id then index else place
			end
			body = work_list_item { item = item, chat = doing[item.id], back = many, place = place, total = #now.rows, width = state.width, works = works }
		else
			local view = table.clone(state)
			view.look = state.look or props.look
			local headings = {}
			for _, stage in now.stages do
				table.insert(headings, stage)
			end
			body = work_list_rows {
				lines = now.lines,
				stages = headings,
				counts = data.count(now.items, now.stages, doing),
				doing = doing,
				state = view,
				title = props.title,
				note = props.note,
				refresh = props.refresh,
				busy = props.busy,
				works = works,
				empty = if state.text then `No {many} with those words` else `No {many} here`,
			}
		end
		return ui.column {
			grow = true,
			gap = "none",
			keys = KEYS,
			once = { "a", "c", "r", "w" },
			body,
			works and work_list_watch { id = "chats", chats = chats_of(state, props) },
			-- Only says how wide it is; it draws nothing.
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
		}
	end,
}
