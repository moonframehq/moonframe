-- A to-do list for each of Simple's chats, in the panel on the right: yours
-- to write and tick. It is this mod's own state, kept on this machine; the
-- chat's agent does not see it.

local empty_state = use "empty-state"
local icon_button = use "icon-button"
local task_check = use "task-check"

type Item = { id: number, text: string, done: boolean }

type List = { items: { Item }, last: number }

type State = {
	lists: { [string]: List },
	chat: string?,
	draft: string,
}

local function find(list: List?, id: any): number?
	for index, item in (list and list.items) or {} do
		if item.id == id then
			return index
		end
	end
	return nil
end

local function row(item: Item): Element
	return ui.row {
		class = "checklist-row",
		key = `item-{item.id}`,
		align = "start",
		shrink = false,
		msg = { toggle = item.id },
		task_check {
			state = if item.done then "done" else "open",
			msg = { toggle = item.id },
			tooltip = if item.done then "Not done" else "Done",
		},
		ui.column { grow = true, ui.text { item.text, class = if item.done then "checklist-done" else nil } },
		ui.row {
			class = "checklist-remove",
			shrink = false,
			icon_button { icon = "x", size = "small", tooltip = "Remove", msg = { remove = item.id } },
		},
	}
end

return mod<<State>> {
	region = "right",
	title = "Checklist",
	tab = { title = "Checklist", icon = "list-checks" },
	subscribe = { "simple/chats" },

	styles = {
		[".task-check-done"] = { radius = 11 },
		[".checklist-add"] = { padding = { 10, 12, 6, 12 } },
		[".checklist-row"] = { padding = { 6, 6, 6, 8 }, gap = 8, radius = 8 },
		[".checklist-row:hover"] = { background = "list-hover" },
		[".checklist-done"] = { color = "muted-foreground" },
		[".checklist-remove"] = { opacity = 0 },
		[".checklist-row:hover .checklist-remove"] = { opacity = 1 },
		[".checklist-foot"] = { padding = { 6, 12, 10, 16 }, color = "muted-foreground" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.lists = state.lists or {}
		state.draft = state.draft or ""
		return state
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "simple/chats" then
			local chat = msg.value and msg.value.current
			if chat ~= state.chat then
				state.chat = chat
				state.draft = ""
			end
			return
		end
		local chat = state.chat
		if not chat then
			return
		end
		local list = state.lists[chat]
		if msg.draft and type(msg.value) == "string" then
			state.draft = msg.value
		elseif msg.add and type(msg.value) == "string" then
			local text = string.match(msg.value, "^%s*(.-)%s*$")
			if text and text ~= "" then
				local into: List = list or { items = {}, last = 0 }
				into.last += 1
				table.insert(into.items, { id = into.last, text = text, done = false })
				state.lists[chat] = into
			end
			state.draft = ""
		elseif list and msg.toggle then
			local index = find(list, msg.toggle)
			if index then
				list.items[index].done = not list.items[index].done
			end
		elseif list and msg.remove then
			local index = find(list, msg.remove)
			if index then
				table.remove(list.items, index)
			end
		elseif list and msg.clear then
			local open: { Item } = {}
			for _, item in list.items do
				if not item.done then
					table.insert(open, item)
				end
			end
			list.items = open
		end
		if list and #list.items == 0 then
			state.lists[chat] = nil
		end
	end,

	view = function(state)
		if not state.chat then
			return empty_state { icon = "list-checks", title = "No chat yet", message = "Each chat has a list of its own, once it starts." }
		end
		local list = state.lists[state.chat]
		-- What is left first, each part in the order it was written.
		local rows: { Item } = {}
		local done = 0
		for _, finished in { false, true } do
			for _, item in (list and list.items) or {} do
				if item.done == finished then
					table.insert(rows, item)
					done += if finished then 1 else 0
				end
			end
		end
		local drawn: { Element } = {}
		for _, item in rows do
			table.insert(drawn, row(item))
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "checklist-add",
				shrink = false,
				ui.input {
					id = "add",
					grow = true,
					value = state.draft,
					placeholder = "Add a to-do…",
					change = { draft = true },
					submit = { add = true },
				},
			},
			if #rows == 0
				then empty_state { icon = "list-checks", title = "Nothing to do", message = "What you add stays with this chat." }
				else ui.column { grow = true, scroll = true, gap = "none", style = { padding = { 0, 6 } }, table.unpack(drawn) },
			#rows > 0 and ui.row {
				class = "checklist-foot",
				shrink = false,
				align = "center",
				ui.text { `{done} of {#rows} done`, size = "small" },
				ui.spacer(),
				done > 0 and ui.button { "Clear done", small = true, variant = "ghost", msg = { clear = true } },
			},
		}
	end,
}
