-- A scratchpad beside your work: one note for each chat in Simple, one for
-- each project in the starter app, and one that is there everywhere. Notes
-- are this mod's own state, kept on this machine; no agent sees them.

local segmented = use "segmented"

-- The note that is there everywhere.
local EVERYWHERE = "everywhere"

type State = {
	-- What was written, by chat or project folder.
	notes: { [string]: string },
	-- The chat Simple shows; nil in an app that has not told of any.
	chat: string?,
	simple: boolean,
	everywhere: boolean,
}

-- What the note in front belongs to, and what to call it.
local function place(state: State, app: any): (string?, string)
	if state.simple then
		return if state.chat then `chat:{state.chat}` else nil, "This chat"
	end
	local root = app.docs and app.docs.root
	return if root then `project:{root}` else nil, "This project"
end

-- A field's name takes only letters, digits and `-`, and a folder has more.
local function field(key: string): string
	local hash = 5381
	for index = 1, #key do
		hash = (hash * 33 + string.byte(key, index)) % 4294967296
	end
	return `note-{hash}`
end

return mod<<State>> {
	region = "right",
	title = "Notes",
	tab = { title = "Notes", icon = "notebook-pen" },
	subscribe = { "simple/chats" },

	styles = {
		[".notes-bar"] = { padding = { 8, 12 } },
		[".notes-text"] = { border = "none", background = "background/0", padding = { 4, 14, 14, 14 } },
	},

	init = function(previous: any)
		local state = previous or {}
		state.notes = state.notes or {}
		state.everywhere = state.everywhere == true
		-- Told again as it loads, by Simple alone.
		state.simple = false
		state.chat = nil
		return state
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "simple/chats" then
			state.simple = true
			state.chat = msg.value and msg.value.current
		elseif msg.show then
			state.everywhere = msg.show == EVERYWHERE
		elseif msg.write and type(msg.value) == "string" then
			state.notes[msg.write] = if msg.value ~= "" then msg.value else nil
		end
	end,

	view = function(state, app)
		local here, name = place(state, app)
		local key = if state.everywhere or not here then EVERYWHERE else here
		local body = {
			here and ui.row {
				class = "notes-bar",
				shrink = false,
				segmented {
					options = { { id = "here", label = name }, { id = EVERYWHERE, label = "Everywhere" } },
					selected = if key == EVERYWHERE then EVERYWHERE else "here",
					event = "show",
				},
			},
			ui.input {
				-- One field for each note, so undo stays in its own.
				id = field(key),
				class = "notes-text",
				grow = true,
				multiline = true,
				prose = true,
				value = state.notes[key] or "",
				placeholder = "Write anything…",
				change = { write = key },
			},
		}
		if state.simple then
			return ui.column { grow = true, gap = "none", table.unpack(body, 1, 2) }
		end
		return ui.panel { title = "Notes", grow = true, table.unpack(body, 1, 2) }
	end,
}
