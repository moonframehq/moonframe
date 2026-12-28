-- Mockups for reporting an issue from Simple's status line, as Sheprd's
-- status bar does. Draw with Simple's look (copy apps/simple/style.luau into
-- an empty folder DIR):
--   moonframe --user DIR mockup page design/simple-report-issue/mockups.luau
local checkbox = use "checkbox"
local icon_button = use "icon-button"
local key_values = use "key-values"
local notice = use "notice"

local W, H = 760, 520

-- Made up, as what the plugin would read.
local VERSION = "20261227.1"
local SYSTEM = "macOS 26.2, M1 Pro, 32GB RAM"
local AGENT = "Claude Code 2.1"
local PROBLEM = "The agent stopped: exit status 1"

local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", style = { padding = { 0, 8, 0, 0 } }, dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end

local function bar(): any
	return ui.row {
		class = "simple-bar", height = 40, shrink = false, align = "center", gap = "small",
		lights(), icon_button { icon = "house", size = "small", tooltip = "Home", msg = "x" },
		ui.spacer(), ui.text { "Three days in Lisbon", size = "small", tone = "muted", truncate = true }, ui.spacer(),
		icon_button { icon = "star", size = "small", tooltip = "Favorite", msg = "x" },
		icon_button { icon = "brain", size = "small", tooltip = "Memories", msg = "x" },
		icon_button { icon = "history", size = "small", tooltip = "Earlier Chats", msg = "x" },
		icon_button { icon = "square-pen", size = "small", tooltip = "New chat", msg = "x" },
	}
end

local function widget(icon: string, label: string?, color: string?): any
	return ui.row {
		shrink = false, align = "center",
		style = { gap = 5, padding = { 2, 6 }, radius = 6, color = color or "muted-foreground" },
		ui.icon { name = icon :: any, size = 13 },
		label and ui.text { label, size = "small" },
	}
end

local function status(...: any): any
	return ui.row { class = "simple-status", height = 28, shrink = false, align = "center", gap = "none", ui.spacer(), ... }
end

local function frame(line: any, failed: boolean?): any
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		bar(),
		ui.column {
			grow = true, gap = "normal", style = { padding = 18 },
			ui.row { ui.row { shrink = false, style = { background = "secondary", radius = 12, padding = { 8, 12 } }, ui.text "Plan three days in Lisbon" } },
			ui.column { width = 330, ui.text { "Start in Alfama while it is quiet, then take tram 28 up to Graça for the view.", wrap = true } },
			failed and ui.row { shrink = false, align = "center", style = { gap = 8, color = "danger" }, ui.icon { name = "triangle-alert", size = 14 }, ui.text { PROBLEM, size = "small" } },
			ui.spacer(),
			ui.row {
				shrink = false, align = "center", style = { border = "all", border_color = "border", radius = 14, padding = { 10, 12 } },
				ui.text { "Ask anything", tone = "muted" }, ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" },
			},
		},
		line,
	}
end

local function opened(anchor: any, content: any): any
	return ui.popover { open = true, side = "top", align = "end", gap = 6, width = 360, content = content, anchor }
end

local function heading(text: string): any
	return ui.text { text, weight = "medium" }
end

local function quiet(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function go(label: string): any
	return ui.row {
		shrink = false, align = "center", gap = "small",
		ui.spacer(), ui.button { label, icon = "external-link", small = true, variant = "primary", msg = "x" },
	}
end

local function form(): any
	return ui.column {
		style = { padding = 2, gap = 10, color = "foreground" },
		heading "Report an issue",
		ui.input { id = "mockup-what", value = "", placeholder = "What went wrong?" },
		key_values { width = 70, rows = { { "Simple", VERSION }, { "System", SYSTEM }, { "Agent", AGENT } } },
		checkbox { checked = true, label = "Include the last error", description = PROBLEM, msg = "x" },
		quiet "Your chats are never included. GitHub opens with this filled in; nothing is posted until you submit it there.",
		go "Continue on GitHub",
	}
end

local function caught(): any
	return ui.column {
		style = { padding = 2, gap = 10, color = "foreground" },
		notice { tone = "danger", title = "Something went wrong", text = PROBLEM },
		quiet(`Goes with it: Simple {VERSION}, {SYSTEM}, {AGENT}. Never your chats.`),
		go "Report on GitHub",
	}
end

return {
	ask = "a plugin, on by default, to report issues from the bottom of Simple",
	width = W,
	height = H,
	variants = {
		{
			name = "Now",
			note = "Simple today: no way to report an issue, and no status line until a plugin adds to it.",
			body = frame(nil),
		},
		{
			name = "As in Sheprd",
			note = "A quiet link, bottom right. One click opens a GitHub issue with versions, system and last error filled in. You see what is shared only there.",
			body = frame(status(widget("circle-dot", "Report issue"))),
		},
		{
			name = "Look first",
			note = "The same link opens a small panel: say what happened, see what goes along, then GitHub. One click more, but no surprise.",
			body = frame(status(opened(widget("circle-dot", "Report issue", "foreground"), form()))),
		},
		{
			name = "Speaks up",
			note = "Only a small icon until something fails, then a red Report this problem with the error attached. Calmest; harder to find for other issues.",
			body = frame(status(opened(widget("circle-dot", "Report this problem", "danger"), caught())), true),
		},
	},
}
