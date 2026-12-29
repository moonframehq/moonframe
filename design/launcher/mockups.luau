-- Mockups for: a keyboard launcher on Moonframe, opened with a global
-- shortcut over whatever app is in front. Demo data; no provider yet.

local kbd = use "kbd"

type Row = { icon: string, name: string, kind: string, tint: string, detail: string?, running: boolean?, key: string? }

local WALLPAPER = { light = "160deg, #c9d6f2, #e9d5e3", dark = "160deg, #1b2440, #3a2140" }

-- An app's or command's icon: a coloured tile, standing in for real icons.
local function tile(icon: string, tint: string, size: number?)
	local side = size or 26
	return ui.row {
		width = side, height = side, align = "center", justify = "center",
		style = { background = tint, radius = side * 0.26, color = "#ffffff", shadow = "0 1 2 #00000033" },
		ui.icon { icon, size = if side > 36 then "large" else "small" },
	}
end

local function line(row: Row, selected: boolean?, bare: boolean?)
	return ui.row {
		height = 40, align = "center",
		style = {
			padding = { 0, 10 }, margin = { 0, 8 }, gap = 12, radius = 9,
			background = if selected then "foreground/10" else "foreground/0",
		},
		tile(row.icon, row.tint),
		ui.text { row.name, weight = "medium" },
		if row.detail then ui.text { row.detail, tone = "muted", size = "small", truncate = true } else nil,
		if row.running then ui.row { width = 5, height = 5, style = { background = "success", radius = 9 } } else nil,
		ui.spacer {},
		if row.key then kbd { keys = row.key } else nil,
		if bare then nil else ui.text { row.kind, tone = "muted", size = "small" },
	}
end

local function heading(text: string)
	return ui.row { style = { padding = { 8, 18, 4, 18 } }, ui.text { text, tone = "muted", size = "small", weight = "semibold" } }
end

local function caret()
	return ui.row { width = 2, height = 22, style = { background = "accent" } }
end

-- The search field: what was typed, or the hint after the caret.
local function field(typed: string?, hint: string, right: any)
	return ui.row {
		height = 58, align = "center", style = { padding = { 0, 18 }, gap = 10 },
		ui.icon { "search", tone = "muted" },
		ui.row {
			align = "center", style = { gap = 2 },
			if typed then ui.text { typed, size = 20 } else caret(),
			if typed then caret() else ui.text { hint, size = 20, tone = "muted" },
		},
		ui.spacer {},
		right,
	}
end

local function hint(label: string, keys: string)
	return ui.row { align = "center", style = { gap = 6 }, ui.text { label, size = "small", tone = "muted" }, kbd { keys = keys } }
end

local function footer(left: any, actions: { any })
	return ui.row {
		height = 40, align = "center",
		style = { padding = { 0, 16 }, gap = 16, border = "top", border_color = "border" },
		left, ui.spacer {}, ui.row { style = { gap = 16 }, align = "center", table.unpack(actions) },
	}
end

local function window(width: number, children: { any })
	return ui.column {
		width = width, gap = "none",
		style = {
			background = "card", radius = 16, border = "all", border_color = "foreground/12",
			clip = true, shadow = "0 24px 56px -12px #00000066",
		},
		table.unpack(children),
	}
end

local function desk(children: { any })
	return function(app)
		return ui.column {
			align = "center",
			style = { gap = 28, padding = { 44, 40 }, gradient = if app.dark then WALLPAPER.dark else WALLPAPER.light },
			table.unpack(children),
		}
	end
end

local GHOSTTY: Row = { icon = "terminal", name = "Ghostty", kind = "Application", tint = "#2f4bd8", running = true }
local SAFARI: Row = { icon = "globe", name = "Safari", kind = "Application", tint = "#1d8fe8", running = true }
local XCODE: Row = { icon = "hammer", name = "Xcode", kind = "Application", tint = "#3b6fb5" }
local MAIL: Row = { icon = "mail", name = "Mail", kind = "Application", tint = "#2a9df4", running = true }
local MUSIC: Row = { icon = "music", name = "Music", kind = "Application", tint = "#e8405a" }
local CLIPS: Row = { icon = "clipboard", name = "Clipboard History", kind = "Command", tint = "#d9822b" }
local SNIPPETS: Row = { icon = "braces", name = "Search Snippets", kind = "Command", tint = "#8a6d3b" }
local MIC: Row = { icon = "mic-off", name = "Toggle Microphone", kind = "System", tint = "#c23b3b" }

------------------------------------------------------------------------
-- A. One list

local list = window(720, {
	field(nil, "Search apps and commands…", hint("Ask AI", "tab")),
	heading "Favorites",
	line(GHOSTTY, true), line(SAFARI), line(XCODE),
	heading "Suggestions",
	line(CLIPS), line(SNIPPETS), line(MIC), line(MUSIC),
	ui.row { height = 8 },
	footer(ui.text { "Ghostty", size = "small", tone = "muted" }, { hint("Open", "enter"), hint("Actions", "cmd-k") }),
})

------------------------------------------------------------------------
-- B. Just a bar, that grows as you type

local function dock(row: Row, key: string)
	return ui.row { align = "center", style = { gap = 5 }, tile(row.icon, row.tint, 24), ui.text { key, size = "small", tone = "muted" } }
end

local bar_rest = window(620, {
	field(nil, "Search…", ui.row { style = { gap = 14 }, align = "center", dock(GHOSTTY, "⌘1"), dock(SAFARI, "⌘2"), dock(XCODE, "⌘3"), dock(MAIL, "⌘4") }),
})
local bar_typed = window(620, {
	field("saf", "", ui.text { "Open", tone = "muted", size = "small" }),
	ui.divider {},
	ui.row { height = 8 },
	line(SAFARI, true, true),
	line({ icon = "settings", name = "Safari Settings", kind = "", tint = "#7a7f87" }, false, true),
	line({ icon = "folder", name = "safari-export", kind = "", tint = "#4a90d9", detail = "~/Downloads" }, false, true),
	ui.row { height = 8 },
})

------------------------------------------------------------------------
-- C. Results beside a preview

local function clip(icon: string, text: string, when: string, selected: boolean?)
	return ui.row {
		height = 40, align = "center",
		style = { padding = { 0, 10 }, margin = { 0, 8 }, gap = 10, radius = 9, background = if selected then "foreground/10" else "foreground/0" },
		ui.icon { icon, tone = "muted" },
		ui.row { grow = true, ui.text { text, truncate = true } },
		ui.text { when, tone = "muted", size = "small" },
	}
end

local function fact(name: string, value: string)
	return ui.row { ui.text { name, tone = "muted", size = "small" }, ui.spacer {}, ui.text { value, size = "small" } }
end

local preview = window(820, {
	field(nil, "Search clipboard history…", ui.badge "All types"),
	ui.divider {},
	ui.row {
		height = 344, align = "stretch", gap = "none",
		ui.column {
			width = 340, gap = "none", style = { border = "right", border_color = "border" },
			heading "Today",
			clip("code", "cargo test -p moonframe-core", "now", true),
			clip("link", "https://gpui.rs", "4m"),
			clip("image", "Screenshot 1280×800", "12m"),
			clip("file-text", "Ship the launcher first", "1h"),
			heading "Yesterday",
			clip("code", "fn for_every_app(&self)", "18:02"),
			clip("mail", "hello@example.com", "15:40"),
		},
		ui.column {
			grow = true, style = { padding = 18, gap = 10 },
			ui.column {
				grow = true, style = { background = "foreground/5", radius = 10, padding = 14 },
				ui.text { "cargo test -p moonframe-core", style = { font = "mono" } },
			},
			fact("Copied from", "Ghostty"), fact("Type", "Text · 28 characters"), fact("Copied", "Today, 14:02"),
		},
	},
	footer(ui.row { style = { gap = 8 }, align = "center", tile("clipboard", "#d9822b", 20), ui.text { "Clipboard History", size = "small", tone = "muted" } },
		{ hint("Paste to Ghostty", "enter"), hint("Copy", "cmd-enter"), hint("Actions", "cmd-k") }),
})

------------------------------------------------------------------------
-- D. A small home: what matters now, then the list

local function card(icon: string, title: string, big: string, small: string, tint: string)
	return ui.column {
		width = 173,
		style = { gap = 5, background = "foreground/5", radius = 12, padding = 12 },
		ui.row { style = { gap = 6 }, align = "center", ui.icon { icon, size = "small", style = { color = tint } }, ui.text { title, size = "small", tone = "muted" } },
		ui.text { big, weight = "semibold", truncate = true },
		ui.text { small, size = "small", tone = "muted", truncate = true },
	}
end

local home = window(760, {
	field(nil, "Search, calculate or ask…", hint("Ask AI", "tab")),
	ui.row {
		style = { gap = 10, padding = { 2, 16, 6, 16 } },
		card("video", "In 12 min", "Design review", "Join with ⌘J", "#2f9e6e"),
		card("bot", "Agents", "2 working", "1 waits for you", "#8b5cf6"),
		card("clipboard", "Last copied", "cargo test -p moon…", "Ghostty, just now", "#d9822b"),
		card("music", "Playing", "Teardrop", "Massive Attack", "#e8405a"),
	},
	heading "Favorites",
	line(GHOSTTY, true), line(SAFARI), line(XCODE),
	heading "Suggestions",
	line(CLIPS), line(MIC),
	ui.row { height = 8 },
	footer(ui.text { "Ghostty", size = "small", tone = "muted" }, { hint("Open", "enter"), hint("Actions", "cmd-k") }),
})

return {
	ask = "a keyboard launcher on Moonframe",
	width = 900,
	variants = {
		{ name = "One list", note = "Closest to Tinycast: favorites, suggestions, one action line. Familiar; always tall.", body = desk { list } },
		{ name = "Just a bar", note = "One line with your top apps on ⌘1 to ⌘4; grows only as you type. Calmest; shows least.", body = desk { bar_rest, bar_typed } },
		{ name = "List and preview", note = "Results left, the thing itself right. Best for clipboard and files; heavy for opening an app.", body = desk { preview } },
		{ name = "Small home", note = "Next meeting, agents, clipboard and music above the list. Most useful at rest; busiest.", body = desk { home } },
	},
}
