-- What `agent-chat` reads from the prompt being written, and adds to it:
-- `chat_draft {}` gives the functions. `state` is the chat's own.

-- Something is typed or attached, so nothing else is to be sent.
local function composing(state: any): boolean
	return state.draft ~= "" or #state.files > 0
end

-- Whether more shows than the empty field on its line: a menu, files, an
-- error, or a prompt of more than a line or with commands to pick from.
local function needs_room(state: any): boolean
	local draft = state.draft
	return (state.open ~= "" and state.open ~= "no-complete")
		or #state.files > 0
		or state.error ~= nil
		or state.waiting ~= nil
		or state.offer ~= nil
		or state.from ~= nil
		or #draft > 70
		or string.find(draft, "^[/!]") ~= nil
		or string.find(draft, "\n") ~= nil
end

-- A package's words in the message box, after what is there; the user sends
-- them, or not.
local function add_suggested(state: any, suggested: any)
	state.draft = if state.draft == "" then suggested.text else `{state.draft}\n{suggested.text}`
	state.said = if state.from then state.said or {} else {}
	table.insert(state.said, suggested.text)
	state.borrowed = true
	state.from = if state.from and state.from ~= suggested.by then `{state.from} and {suggested.by}` else suggested.by
	-- One that starts with `/` is no command to complete.
	state.open = "no-complete"
	state.seq += 1
end

local all = { composing = composing, needs_room = needs_room, add_suggested = add_suggested }

return component {
	title = "Chat Draft",
	category = "Data",
	icon = "pencil",
	description = "The functions that say what is being written in `agent-chat`'s message box, and add a package's words to it; it draws nothing.",
	when = "Inside `agent-chat` only, or a composer of your own that keeps the same state.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Reads the prompt being written", tone = "muted" } else all
	end,
}
