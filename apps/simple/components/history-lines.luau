-- How Earlier Chats keeps a chat it lists: as one string, as a component has
-- 8 MB, and a few thousand tables would fill it.
--
-- `history_lines { data = true }` gives the functions.

type Row = { [string]: any }

-- What of a chat its row shows, between marks no text has.
local MARK = "\31"

local function pack(row: Row): string
	local function said(text: any, most: number): string
		local line = string.gsub(tostring(text or ""), "[%c]", " ")
		local cut = utf8.offset(line, most + 1)
		return if cut and cut <= #line then string.sub(line, 1, cut - 1) .. "…" else line
	end
	local flags = `{if row.favorite then 1 else 0}{if row.unread then 1 else 0}{if row.working then 1 else 0}`
	return table.concat({ row.chat, row.cwd or "", said(row.title, 160), said(row.reply, 200), tostring(row.folder or ""), flags, row.time or "" }, MARK)
end

local function unpack_row(packed: string): Row
	local parts = string.split(packed, MARK)
	local flags = parts[6]
	return {
		chat = parts[1],
		cwd = parts[2],
		title = parts[3],
		reply = if parts[4] ~= "" then parts[4] else nil,
		folder = if parts[5] ~= "" then parts[5] else nil,
		favorite = string.sub(flags, 1, 1) == "1",
		unread = string.sub(flags, 2, 2) == "1",
		working = string.sub(flags, 3, 3) == "1",
		time = parts[7],
	}
end

-- The chat's or the copy's id, of a line of the list; a day has none.
local function id_of(item: any): string?
	if type(item) == "string" then
		return string.sub(item, 1, (string.find(item, MARK, 1, true) or 1) - 1)
	end
	return if item.row then item.row.chat elseif item.copy then item.copy.id else nil
end

local function place_of(state: any, props: any): any
	if state.place ~= nil then
		return state.place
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

-- `sends`, and for the shell which place shows (`listed`) and which was asked
-- for (`picked`: none while it shows the usual one), when that is another now.
local function told(state: any, props: any, sends: { any }): { any }
	local place, ideas = place_of(state, props), state.recipes == true
	local now = `{place}\n{state.place ~= nil}\n{ideas}`
	if state.told ~= now then
		state.told = now
		table.insert(sends, { to = "parent", msg = { listed = place, picked = state.place, ideas = ideas } })
	end
	return sends
end

local all = { told = told, place_of = place_of, paged = paged, MARK = MARK, pack = pack, unpack_row = unpack_row, id_of = id_of }

return component {
	title = "History Lines",
	category = "Simple",
	icon = "list",
	description = "How Earlier Chats keeps each chat of its list; it draws nothing.",
	when = "Simple's `chat-history` only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "How a listed chat is kept", tone = "muted" }
	end,
}
