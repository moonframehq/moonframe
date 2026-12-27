-- The chats the user ticked in Earlier Chats, to delete them together. They
-- stay ticked through a search, so some may not show.
--
-- `history_picks { data = true }` gives the functions; each takes what `new`
-- made. A row is kept as `chat-history` packs it, one string.

type Picks = { rows: { [string]: string }, order: { string } }

-- How many the question names.
local SOME = 5

local function new(): Picks
	return { rows = {}, order = {} }
end

local function tick(picks: Picks, id: string, row: string)
	if not picks.rows[id] then
		table.insert(picks.order, id)
	end
	picks.rows[id] = row
end

local function untick(picks: Picks, id: string)
	local at = if picks.rows[id] then table.find(picks.order, id) else nil
	if at then
		table.remove(picks.order, at)
	end
	picks.rows[id] = nil
end

-- What the user is asked before they go: a title, a message that says how many
-- still work, and the first few by name.
local function question(picks: Picks, unpack_row: (string) -> any): (string, string, { any }?)
	local count = #picks.order
	local items: { any } = {}
	local working = 0
	for index, id in picks.order do
		local row = unpack_row(picks.rows[id])
		working += if row.working then 1 else 0
		if index <= SOME then
			table.insert(items, { label = row.title, detail = row.time, icon = if row.favorite then "star" else "message-square" })
		end
	end
	if count > SOME then
		table.insert(items, { label = `and {count - SOME} more` })
	end
	local message = if count == 1 then "What was said is deleted too. This can't be undone." else "What was said in them is deleted too. This can't be undone."
	if working > 0 then
		message ..= if count == 1 then " It is still working, and will be stopped." elseif working == 1 then " One is still working, and will be stopped." else ` {working} are still working, and will be stopped.`
	end
	if count == 1 then
		return `Delete “{items[1].label}”?`, message, nil
	end
	return `Delete {count} chats?`, message, items
end

local all = { new = new, tick = tick, untick = untick, question = question }

return component {
	title = "History Picks",
	category = "Simple",
	icon = "list-checks",
	description = "Which chats of Earlier Chats are ticked, and what to ask before they are deleted; it draws nothing.",
	when = "Simple's `chat-history` only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "Which chats are ticked", tone = "muted" }
	end,
}
