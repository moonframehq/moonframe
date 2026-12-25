-- The chats `chats-window` found, a row each: dense lines, or two lines with
-- more air. It sends { open = id } for a click.

local chats_data = use "chats-data"
local chats: any = chats_data {}

type Props = {
	id: string,
	rows: { any },
	today: string?,
	selected: string?,
	look: string?,
	narrow: boolean?,
	reveal: any,
}

local function mono(text: string, tone: any, weight: any): any
	return ui.text { text, size = 11.5, tone = tone, weight = weight, truncate = true, style = { font = "mono" } }
end

local function cell(width: number, text: string, tone: any, right: boolean?): any
	return ui.row { width = width, shrink = false, justify = if right then "end" else nil, mono(text, tone) }
end

local function dot(app: string): any
	return ui.row { width = 8, height = 8, shrink = false, style = { background = chats.color(app), radius = 4 } }
end

-- What was said around the words found, unless the title says it already.
local function detail(chat: any): string?
	local said = if chat.found then `{chat.before}{chat.found}{chat.after}` else nil
	return if said and string.sub(chat.title, 1, #said) ~= said then said else nil
end

local function dense(props: Props, chat: any, index: number): any
	local on = chat.id == props.selected
	return ui.row {
		key = chats.key_of(chat.id),
		height = 24,
		shrink = false,
		align = "center",
		msg = { open = chat.id },
		tooltip = detail(chat) or `{chat.title} · {chat.name}`,
		accessibility_label = `{chat.title}, {chat.name}`,
		style = { gap = 10, padding = { 0, 16 }, background = if on then "accent/20" elseif index % 2 == 0 then "muted-foreground/5" else nil },
		cell(62, chats.when(chat.at, props.today), "muted"),
		ui.row { width = if props.narrow then 8 else 98, shrink = false, align = "center", style = { gap = 6 }, dot(chat.app), not props.narrow and mono(chat.name) },
		not props.narrow and cell(96, chat.project or "-", "muted"),
		ui.row { grow = true, style = { clip = true, gap = 8 }, mono(chat.title, nil, "bold"), not props.narrow and detail(chat) and mono(detail(chat) :: string, "muted") },
		not props.narrow and cell(40, if chat.messages then tostring(chat.messages) else "", "muted", true),
	}
end

local function airy(props: Props, chat: any): any
	local about: { string } = { chat.name }
	if chat.project then
		table.insert(about, chat.project)
	end
	if chat.messages and not props.narrow then
		local count: string = chats.plural(chat.messages, "message")
		table.insert(about, count)
	end
	return ui.row {
		key = chats.key_of(chat.id),
		class = "chats-window-row",
		height = 58,
		shrink = false,
		align = "start",
		selected = chat.id == props.selected,
		msg = { open = chat.id },
		tooltip = detail(chat),
		accessibility_label = `{chat.title}, {chat.name}`,
		ui.row { height = 22, shrink = false, align = "center", dot(chat.app) },
		ui.column {
			grow = true,
			gap = "none",
			ui.row {
				height = 22,
				align = "center",
				gap = "small",
				ui.text { chat.title, weight = if chat.unread then "semibold" else "medium", truncate = true },
				ui.spacer(),
				ui.text { chats.when(chat.at, props.today), size = "small", tone = "muted" },
			},
			ui.text { detail(chat) or table.concat(about, " · "), size = "small", tone = "muted", truncate = true },
		},
	}
end

return component {
	title = "Chats Table",
	category = "Simple",
	icon = "list",
	description = "The rows of `chats-window`: when, which app, the project, the title and how many messages.",
	when = "Inside `chats-window` only.",
	props = {
		["id"] = "tells this list from another",
		["rows"] = "the chats, as `chats-data` holds them. A click sends { open = id }, and { msg = \"rows\", first, last } says which show",
		["today"] = "today's date, for how a row says when",
		["selected"] = "the id of the one open",
		["look"] = "\"console\" (default) for dense lines, or \"comfortable\"",
		["narrow"] = "leave out what has no room",
		["reveal"] = "{ row, seq } scrolls to a row",
	},
	styles = {
		[".chats-window-row"] = { padding = { 7, 10 }, margin = { 0, 8 }, radius = 8, gap = 10 },
		[".chats-window-row:hover"] = { background = "list-hover" },
		[".chats-window-row:selected"] = { background = "accent/15" },
	},
	example = {
		id = "example",
		today = "2026-12-24",
		rows = {
			{ id = "a", app = "claude", name = "Claude Code", title = "Fix the login redirect", project = "shop", at = "2026-12-24T11:02:00", updated = 2, messages = 86 },
			{ id = "b", app = "simple", name = "Simple", title = "A weekend in Lisbon", at = "2026-12-23T09:41:00", updated = 1, messages = 14 },
		},
	},

	build = function(props: Props)
		local rows, comfortable = props.rows, props.look == "comfortable"
		return ui.column {
			grow = true,
			gap = "none",
			not comfortable and ui.row {
				height = 20,
				shrink = false,
				align = "center",
				style = { gap = 10, padding = { 0, 16 }, background = "secondary" },
				cell(62, "DATE", "muted"),
				if props.narrow then ui.row { width = 8, shrink = false } else cell(98, "APP", "muted"),
				not props.narrow and cell(96, "PROJECT", "muted"),
				ui.row { grow = true, mono("TITLE", "muted") },
				not props.narrow and cell(40, "MSGS", "muted", true),
			},
			ui.list {
				id = `{props.id}-{if comfortable then "airy" else "dense"}`,
				grow = true,
				count = #rows,
				row_height = if comfortable then 58 else 24,
				range = "rows",
				scroll_to = props.reveal,
				row = function(index: number)
					local chat = rows[index]
					return if comfortable then airy(props, chat) else dense(props, chat, index)
				end,
			},
		}
	end,
}
