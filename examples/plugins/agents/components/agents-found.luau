-- What a search in the Agents map found, as the list beside the map, and where
-- the words were said in the one picked. It only draws: the mod asks
-- `provider:past`, and the map tells which sessions of its own match.

local kbd = use "kbd"

local function key_of(id: string): string
	return string.sub((string.gsub(id, "[^%w_-]", "-")), -60)
end

-- Around the first word marked, in letters: enough to see what it was about.
local LEAD, REST = 140, 280

export type Said = { before: string?, found: string?, after: string? }
export type Message = { user: boolean, text: string, marks: { { number } }?, cut: boolean? }
type Group = { title: string, rows: { any }, count: number }
type Props = {
	groups: { Group }?,
	words: string?,
	said: { [string]: Said }?,
	selected: string?,
	hosts: boolean?,
	page: { messages: { Message } }?,
	name: string?,
}

-- Where the words are in `text`, as `ui.text` counts them.
local function marks_of(text: string, words: string): { { number } }?
	local lower = string.lower(text)
	local marks = {}
	for word in string.gmatch(string.lower(words), "%S+") do
		local from, to = string.find(lower, word, 1, true)
		local first = from and utf8.len(text, 1, from)
		local last = to and utf8.len(text, 1, to)
		if first and last then
			table.insert(marks, { first, last })
		end
	end
	return if #marks > 0 then marks else nil
end

local function snippet(said: Said?): Element?
	if not (said and said.found) then
		return nil
	end
	local before, found = said.before or "", said.found or ""
	local from = (utf8.len(before) or 0) + 1
	return ui.text {
		`{before}{found}{said.after or ""}`, size = "small", lines = 2,
		marks = { { from, from + math.max(utf8.len(found) or 1, 1) - 1 } },
	}
end

local function dot(row: any): Element
	return ui.row { width = 8, height = 8, shrink = false, style = { background = row.color or "muted-foreground", radius = 999 } }
end

local function result(props: Props, row: any): Element
	local on = row.id == props.selected
	local about = `{row.project} · {row.when}`
	return ui.column {
		class = "agents-found", shrink = false, selected = on, key = key_of(row.id), msg = { open = row.id }, tooltip = row.title,
		ui.row {
			align = "center", class = "agents-found-line",
			dot(row),
			ui.row { grow = true, ui.text { row.title, truncate = true, marks = marks_of(row.title, props.words or "") } },
		},
		ui.column {
			class = "agents-found-about",
			ui.text { if props.hosts and row.host then `{about} · {row.host}` else about, size = "small", tone = "muted", truncate = true, marks = marks_of(about, props.words or "") },
			snippet((props.said or {})[row.id]),
			on and row.can and ui.row {
				align = "center", class = "agents-found-line",
				ui.button { "Carry On Here", small = true, variant = "outline", icon = "message-square", tooltip = "Go on with it as a chat in Simple", msg = { carry_on = row.id } },
				kbd { keys = "enter", small = true, plain = true },
			},
		},
	}
end

-- A message as far as it is worth here, its marks moved along.
local function part(message: Message): (string, { { number } }?)
	local text = message.text
	local length = utf8.len(text)
	if not length then
		return text, nil
	end
	local marks = message.marks
	local at = if marks and marks[1] then marks[1][1] else 1
	local from = if at > LEAD then at - LEAD else 1
	local to = math.min(length, at + REST)
	local first, past = utf8.offset(text, from), utf8.offset(text, to + 1)
	local shown = string.sub(text, first or 1, (past or #text + 1) - 1)
	local moved = if from > 1 then from - 2 else 0
	local kept = {}
	for _, mark in marks or {} do
		if mark[1] <= to then
			table.insert(kept, { mark[1] - moved, math.min(mark[2], to) - moved })
		end
	end
	return `{if from > 1 then "…" else ""}{shown}{if to < length or message.cut then "…" else ""}`, if #kept > 0 then kept else nil
end

-- The first message with the words between the ones around it, or the last two.
local function excerpt(props: Props, messages: { Message }): Element
	local found: number? = nil
	for index, message in messages do
		if message.marks then
			found = index
			break
		end
	end
	local from = if found then found - 1 else #messages - 1
	local to = if found then found + 1 else #messages
	local rows: { Element } = {}
	for index = math.max(from, 1), math.min(to, #messages) do
		local message = messages[index]
		local text, marks = part(message)
		table.insert(rows, ui.column {
			class = "agents-said", shrink = false,
			ui.text { if message.user then "You" else props.name or "Agent", size = "small", tone = "muted" },
			ui.text { text, size = "small", wrap = true, marks = marks },
		})
	end
	return ui.column {
		shrink = false, gap = "none",
		ui.row { class = "agents-heading", shrink = false, ui.text { if found then "Where it was said" else "Last messages", size = "small", weight = "semibold" } },
		ui.column { class = "agents-excerpt", shrink = false, table.unpack(rows) },
	}
end

return component {
	title = "Agents Found",
	category = "Simple",
	icon = "search",
	description = "What a search in the Agents map found, or where the words were said in one session.",
	when = "Inside the app Agents only.",
	props = {
		["groups"] = "lists of { title, rows, count }; a row is { id, title, project, when, color?, host?, can? }, `can` when it can be carried on here. Its messages are { open = id } and { carry_on = id }",
		["words"] = "the words looked for, marked in titles and projects",
		["said"] = "by a row's id, { before, found, after }: what was said around the words",
		["selected"] = "the id of the row picked",
		["hosts"] = "rows say which computer they ran on",
		["page"] = "instead of the lists: { messages } of one session, each { user, text, marks? }",
		["name"] = "with `page`, what the agent is called",
	},
	styles = {
		[".agents-found"] = { padding = { 7, 8 }, gap = 4, radius = 8 },
		[".agents-found:hover"] = { background = "list-hover" },
		[".agents-found:selected"] = { background = "accent/12" },
		[".agents-found-line"] = { gap = 8 },
		[".agents-found-about"] = { gap = 5, padding = { 0, 0, 0, 16 } },
		[".agents-excerpt"] = { gap = 6, padding = { 2, 8 } },
		[".agents-said"] = { gap = 3, padding = { 8, 10 }, radius = 8, background = "secondary/60" },
	},
	example = {
		words = "elevation", selected = "b",
		said = { b = { before = "The ", found = "elevation", after = " line jumps at the tunnel" } },
		groups = {
			{ title = "In titles", count = 1, rows = { { id = "a", title = "Draw the elevation profile", project = "trail-maps", when = "working for 1h", color = "#5fb4ee", can = true } } },
			{ title = "In what was said", count = 1, rows = { { id = "b", title = "Try another way", project = "trail-maps", when = "20m ago", color = "#5fb4ee", can = true } } },
		},
	},

	build = function(props: Props)
		if props.page then
			return if #props.page.messages > 0 then excerpt(props, props.page.messages) else ui.column {}
		end
		local rows: { Element } = {}
		for _, group in props.groups or {} do
			if #group.rows > 0 then
				table.insert(rows, ui.row {
					class = "agents-heading", shrink = false, align = "center",
					ui.text { group.title, size = "small", weight = "semibold" },
					ui.text { tostring(group.count), size = "small", tone = "muted" },
				})
				for _, row in group.rows do
					table.insert(rows, result(props, row))
				end
				if group.count > #group.rows then
					table.insert(rows, ui.text { `and {group.count - #group.rows} more`, size = "small", tone = "muted" })
				end
			end
		end
		return ui.column { shrink = false, gap = "none", table.unpack(rows) }
	end,
}
