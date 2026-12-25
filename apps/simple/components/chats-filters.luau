-- Every filter of `chats-window` in a sidebar, which a button of it shows.

local chats_data = use "chats-data"
local chats: any = chats_data {}

type Props = { apps: { any }, off: { [string]: boolean }, title: string, words: string, project: string, from: string?, to: string?, wrong: string? }

local function field(id: string, icon: string, value: string, hint: string, live: boolean): any
	return ui.row {
		class = "chats-window-field",
		height = 30,
		shrink = false,
		align = "center",
		ui.icon { name = icon :: any, size = "small", tone = "muted" },
		ui.input {
			id = `side-{id}`,
			class = "chats-window-input",
			grow = true,
			value = value,
			placeholder = hint,
			change = if live then { field = id } else nil,
			submit = { field = id },
			blur = if live then nil else { field = id },
		},
	}
end

local function fact(label: string, ...: any): any
	return ui.column { shrink = false, style = { gap = 6 }, ui.text { label, size = "small", tone = "muted" }, ... }
end

return component {
	title = "Chats Filters",
	category = "Simple",
	icon = "sliders-horizontal",
	description = "The sidebar of `chats-window`: a field for each thing the user may remember of a chat.",
	when = "Inside `chats-window` only.",
	props = {
		["apps"] = "{ id, name, count } of each app with chats; a click sends { tick = id }",
		["off"] = "the ids of those left out",
		["title"] = "what titles must have; each field sends { field = \"title\", value }",
		["words"] = "what was said",
		["project"] = "the project's name, or part of it",
		["from"] = "the first date",
		["to"] = "the last date",
		["wrong"] = "what is wrong with a date typed",
	},
	styles = {
		[".chats-window-side"] = { gap = 14, padding = { 14, 14 }, border = "right", border_color = "border" },
		[".chats-window-tick"] = { radius = 6, padding = { 0, 6 } },
		[".chats-window-tick:hover"] = { background = "list-hover" },
	},
	example = { apps = { { id = "simple", name = "Simple", count = 38 }, { id = "codex", name = "Codex", count = 12 } }, off = { codex = true }, title = "", words = "", project = "" },

	build = function(props: Props)
		local ticks: { any } = {}
		for _, app in props.apps do
			local on = not props.off[app.id]
			table.insert(ticks, ui.row {
				key = app.id,
				class = "chats-window-tick",
				height = 24,
				shrink = false,
				align = "center",
				gap = "small",
				msg = { tick = app.id },
				accessibility_label = `{app.name}, {if on then "shown" else "left out"}`,
				ui.icon { name = if on then "square-check" else "square", size = "small", tone = if on then "accent" else "muted" },
				ui.row { width = 8, height = 8, shrink = false, style = { background = chats.color(app.id), radius = 4 } },
				ui.text { app.name, size = "small", truncate = true },
				ui.spacer(),
				ui.text { tostring(app.count), size = "small", tone = "muted" },
			})
		end
		return ui.column {
			class = "chats-window-side",
			width = 210,
			shrink = false,
			scroll = true,
			fact("Title", field("title", "type", props.title, "Any title", true)),
			fact("What was said", field("words", "search", props.words, "Any words", true)),
			fact("Project", field("project", "folder", props.project, "Any project", true)),
			fact("From", field("from", "calendar", props.from or "", "YYYY-MM-DD", false)),
			fact("To", field("to", "calendar", props.to or "", "Today", false)),
			props.wrong and ui.text { props.wrong, size = "small", tone = "warning", wrap = true },
			fact("Apps", ui.column { gap = "none", table.unpack(ticks) }),
		}
	end,
}
