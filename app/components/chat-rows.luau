-- What `agent-chat` works out about the rows of a conversation before it
-- draws them: `chat_rows {}` gives the functions.

-- The group that draws each diagram's card among `rows`: the first to
-- show it as it stands now (by the run that last wrote it), so a diagram
-- the agent shows, explains and then patches draws once, and one a
-- resumed chat's new session shows again draws where it showed it.
-- `older` are the groups with diagrams from before `rows`.
local function card_owners(rows: { any }, first: number, diagrams: { any }?, older: { any }): { [string]: string }
	local runs: { [string]: string | boolean } = {}
	for _, d in diagrams or {} do
		if d.from == "agent" and d.id then
			runs[d.id] = d.run or true
		end
	end
	local owners: { [string]: string } = {}
	local function own(row: any)
		if row.type ~= "tools" then
			return
		end
		for _, shown in row.diagrams or {} do
			local run = runs[shown.id]
			local current = run ~= nil and (shown.run == nil or shown.run == run)
			if current and not owners[shown.id] then
				owners[shown.id] = row.key
			end
		end
	end
	for _, row in older do
		own(row)
	end
	for index = first, #rows do
		own(rows[index])
	end
	return owners
end

-- How many rows came before this chat, from a continued session.
local function continued(rows: { any }, view: any): number
	local key = view and view.continued
	if key == nil then
		return 0
	end
	for index, row in rows do
		if row.key == key then
			return index
		end
	end
	return 0
end

-- The kinds of rows that `agent-chat` draws; another draws nothing.
local DRAWN: { [string]: boolean } = {
	-- keep-sorted start
	answer = true,
	handoff = true,
	image = true,
	notice = true,
	shell = true,
	thought = true,
	tools = true,
	turn = true,
	user = true,
	-- keep-sorted end
}

local function draws(kind: string): boolean
	return DRAWN[kind] == true
end

local all = {
	card_owners = card_owners,
	continued = continued,
	draws = draws,
}

return component {
	title = "Chat Rows",
	category = "Data",
	icon = "list",
	description = "The functions that read the rows of a conversation: which draws a diagram's card and which came before; it draws nothing.",
	when = "Inside `agent-chat` only, or a transcript of your own look.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Reads a conversation's rows", tone = "muted" } else all
	end,
}
