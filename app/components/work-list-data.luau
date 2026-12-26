-- What a `work-list` shows, worked out from its items: which stage each is
-- in, which pass the filters, how many each filter has, and the lines of the
-- list, headings and rows. `work-list-data {}` gives the functions.

export type Stage = { id: string, title: string, label: string?, tone: string?, filter: boolean?, working: boolean? }
export type Item = { [string]: any }
-- What a chat does for an item: `state` is working, waiting or there.
export type Doing = { [any]: { state: string, title: string? } }
-- A line of the list: a heading, or an item with its place in its group.
export type Line = { stage: Stage?, count: number?, item: Item?, first: boolean?, last: boolean?, place: number? }

local COLORS = { success = "success", danger = "danger", warning = "warning", accent = "accent" }

local function color(tone: string?): string
	return COLORS[tone or ""] or "muted-foreground"
end

-- The stages as given, or one for each `stage` the items name, as they come.
local function stages_of(stages: { Stage }?, items: { Item }): { Stage }
	local list: { Stage } = {}
	local known: { [string]: boolean } = {}
	for _, stage in stages or {} do
		table.insert(list, stage)
		known[stage.id] = true
	end
	-- An item in a stage nobody named still shows.
	for _, item in items do
		local id = item.stage
		if type(id) == "string" and not known[id] then
			known[id] = true
			table.insert(list, { id = id, title = string.upper(string.sub(id, 1, 1)) .. string.sub(id, 2) })
		end
	end
	return list
end

-- The stage an item shows in: where its chat works on it, the stage for that.
local function stage_of(item: Item, stages: { Stage }, doing: Doing): string?
	local chat = doing[item.id]
	if chat and chat.state == "working" then
		for _, stage in stages do
			if stage.working then
				return stage.id
			end
		end
	end
	return item.stage
end

local function also(item: Item, id: string): boolean
	return item.also == id or (type(item.also) == "table" and table.find(item.also, id) ~= nil)
end

local function has(item: Item, words: string): boolean
	for _, name in { "title", "ref", "why", "meta" } do
		if string.find(string.lower(tostring(item[name] or "")), words, 1, true) then
			return true
		end
	end
	return false
end

local function count(items: { Item }, stages: { Stage }, doing: Doing): { [string]: number }
	local counts: { [string]: number } = {}
	for _, stage in stages do
		counts[stage.id] = 0
	end
	for _, item in items do
		local at = stage_of(item, stages, doing)
		for _, stage in stages do
			if at == stage.id or also(item, stage.id) then
				counts[stage.id] += 1
			end
		end
	end
	return counts
end

-- The lines to show, in the order of the stages, and the items among them.
local function lines(items: { Item }, stages: { Stage }, doing: Doing, only: string?, text: string?): ({ Line }, { Item })
	local words = string.lower(text or "")
	local groups: { [string]: { Item } } = {}
	local loose: { Item } = {}
	for _, item in items do
		local at = stage_of(item, stages, doing)
		if (only == nil or at == only or also(item, only)) and (words == "" or has(item, words)) then
			local group = if at then groups[at] or {} else loose
			table.insert(group, item)
			if at then
				groups[at] = group
			end
		end
	end
	local drawn: { Line } = {}
	local shown: { Item } = {}
	local function add(group: { Item })
		for place, item in group do
			table.insert(shown, item)
			table.insert(drawn, { item = item, first = place == 1, last = place == #group, place = #shown })
		end
	end
	add(loose)
	for _, stage in stages do
		local group = groups[stage.id]
		if group then
			table.insert(drawn, { stage = stage, count = #group })
			add(group)
		end
	end
	return drawn, shown
end

-- Why an item is there, with what its chat does first.
local function why(item: Item, doing: Doing): (string?, string?)
	local chat = doing[item.id]
	if chat and chat.state == "working" then
		return "An agent is working on it", "warning"
	elseif chat and chat.state == "waiting" then
		return "Its chat needs your answer", "accent"
	end
	return item.why, item.tone
end

-- A short name for a text, however long.
local function sum(text: string): string
	local total = 0
	for index = 1, #text do
		total = (total * 31 + string.byte(text, index)) % 4294967296
	end
	return string.format("%x", total)
end

-- A key for an item's row, whatever its id is made of.
local function key(id: any): string
	local text = tostring(id)
	return `{string.gsub(string.sub(text, 1, 40), "[^%w%-_]", "-")}-{sum(string.sub(text, 1, 200))}`
end

local all = { key = key, sum = sum, color = color, stages_of = stages_of, count = count, lines = lines, why = why }

return component {
	title = "Work List Data",
	category = "Lists",
	icon = "list-checks",
	description = "The functions that group, filter and count what a `work-list` shows; it draws nothing.",
	when = "Inside `work-list` only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Groups the items of a list of work", tone = "muted" } else all
	end,
}
