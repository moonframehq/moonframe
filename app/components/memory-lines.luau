-- What an agent did with its memory tools (`moonframe mcp memories`), as
-- quiet lines in the chat: "Recalled 2 memories", which opens, and
-- "Remembered: ...", with Edit and Undo. A tool's answer ends with a line
-- naming the memories it is about (`[memories 3 7]`); their words are read
-- from `app.memories`, so a line follows what was changed since.

type Props = { id: string?, calls: { any }, memories: any?, to: string? }

type State = {
	open: boolean,
	-- The memory being changed, and what is typed.
	editing: string?,
	draft: string,
	seq: number,
	-- Forgotten from here, by id.
	undone: { [string]: boolean },
	problem: string?,
}

local function ids_of(call: any): { string }
	local ids: { string } = {}
	local named = string.match(call.detail or "", "%[memories ([%d ]+)%]%s*$")
	for id in string.gmatch(named or "", "%d+") do
		table.insert(ids, id)
	end
	return ids
end

local function tell(props: Props, msg: any): any
	return { to = props.to or "provider:memories", msg = msg }
end

local function line(icon: string, text: string, ...: any): Element
	return ui.row {
		class = "memory-line",
		align = "center",
		ui.icon { name = icon :: any, size = "small", spin = icon == "loader-circle" },
		ui.text { text, size = "small", truncate = true },
		...,
	}
end

return component {
	title = "Memory Lines",
	category = "Agents",
	icon = "brain",
	description = "What an agent recalled and remembered, as quiet lines in its chat, with Edit and Undo.",
	when = "`tool-group` draws it for the `memory_*` calls in it, given `memories = app.memories`; for the whole list use `memories`.",
	props = {
		["id"] = "names it: the chat's and the group's",
		["calls"] = "the `memory_*` calls, items of a tool group: { id, title, status, detail? }",
		["memories"] = "`app.memories`, for their words as they are now",
		["to"] = "where changes go (default \"provider:memories\"), whose `managers` the drawing mod must be in",
	},
	styles = {
		[".memory-line"] = { gap = 6, color = "muted-foreground" },
		[".memory-line-found"] = { padding = { 4, 0, 0, 20 }, gap = 4 },
	},
	example = {
		id = "example",
		calls = {
			{ id = "a", title = "memory_search", status = "done", detail = "[memories 1]" },
			{ id = "b", title = "memory_add", status = "done", detail = "[memories 2]" },
		},
		memories = {
			list = {
				{ id = "1", text = "Takes the train rather than a flight.", every = false, pinned = false },
				{ id = "2", text = "Prefers small hotels near the station.", every = false, pinned = false },
			},
		},
		to = "demo",
	},

	init = function(): State
		return { open = false, draft = "", seq = 0, undone = {} }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local kind = if type(msg) == "table" then msg.msg else msg
		if kind == "fold" then
			state.open = not state.open
		elseif kind == "draft" then
			state.draft = msg.value or ""
		elseif kind == "cancel" then
			state.editing, state.problem = nil, nil
		elseif kind == "save" then
			local text = if type(msg) == "table" and msg.value then msg.value else state.draft
			if state.editing and string.match(text, "%S") then
				return state, { tell(props, { change = state.editing, text = text }) }
			end
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.edit then
			state.editing, state.draft = msg.edit, msg.text
			state.seq += 1
		elseif msg.undo then
			state.undone[msg.undo] = true
			return state, { tell(props, { forget = msg.undo }) }
		elseif msg.redo then
			state.undone[msg.redo] = nil
			return state, { tell(props, { restore = msg.redo }) }
		elseif msg.reply ~= nil then
			state.problem = if msg.ok then nil else msg.error
			if msg.ok and msg.action == "change" then
				state.editing = nil
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		local texts: { [string]: string } = {}
		for _, memory in (props.memories and props.memories.list) or {} do
			texts[memory.id] = memory.text
		end
		local lines: { any } = {}
		-- Searches one after the other are one line.
		local found: { string } = {}
		local searching, searched = false, false
		for _, call in props.calls do
			local running = call.status == "running" or call.status == "pending"
			if string.find(call.title or "", "memory_search", 1, true) then
				searched = true
				searching = searching or running
				for _, id in ids_of(call) do
					if texts[id] and not table.find(found, id) then
						table.insert(found, id)
					end
				end
			end
		end
		if searching then
			table.insert(lines, line("loader-circle", "Looking through memories…"))
		elseif #found > 0 then
			table.insert(lines, ui.row {
				class = "memory-line",
				align = "center",
				msg = "fold",
				ui.icon { name = "brain", size = "small" },
				ui.text { `Recalled {#found} {if #found == 1 then "memory" else "memories"}`, size = "small" },
				ui.icon { name = if state.open then "chevron-down" else "chevron-right", size = "small" },
			})
			if state.open then
				local words: { any } = {}
				for _, id in found do
					table.insert(words, ui.text { texts[id], size = "small", wrap = true })
				end
				table.insert(lines, ui.column { class = "memory-line-found", table.unpack(words) })
			end
		elseif searched then
			table.insert(lines, line("brain", "Nothing remembered about this"))
		end
		for _, call in props.calls do
			local title = call.title or ""
			local id = ids_of(call)[1]
			local added = string.find(title, "memory_add", 1, true) ~= nil
			if id and call.status == "done" and (added or string.find(title, "memory_update", 1, true)) then
				local text = texts[id]
				if text and state.editing == id then
					table.insert(lines, ui.row {
						align = "center",
						gap = "small",
						ui.input { id = `memory-line-{id}-{state.seq}`, value = state.draft, grow = true, focus = true, change = "draft", submit = "save", keys = { escape = "cancel" } },
						ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
						ui.button { "Save", small = true, variant = "primary", msg = "save" },
					})
				elseif text then
					table.insert(lines, line(
						"brain",
						`{if added then "Remembered" else "Corrected"}: {text}`,
						ui.spacer(),
						ui.button { "Edit", small = true, variant = "ghost", msg = { edit = id, text = text } },
						added and ui.button { "Undo", small = true, variant = "ghost", msg = { undo = id } }
					))
				else
					table.insert(lines, line("brain", "Forgotten", state.undone[id] and ui.button { "Remember it again", small = true, variant = "ghost", msg = { redo = id } }))
				end
			elseif id and call.status == "done" and string.find(title, "memory_forget", 1, true) then
				table.insert(lines, line("brain", if texts[id] then `Remembered again: {texts[id]}` else "Forgot a memory", not texts[id] and ui.button { "Undo", small = true, variant = "ghost", msg = { redo = id } }))
			elseif call.status == "running" or call.status == "pending" then
				if not string.find(title, "memory_search", 1, true) then
					table.insert(lines, line("loader-circle", "Remembering…"))
				end
			end
		end
		if state.problem then
			table.insert(lines, ui.text { state.problem, size = "small", tone = "danger", wrap = true })
		end
		return ui.column { gap = "small", table.unpack(lines) }
	end,
}
