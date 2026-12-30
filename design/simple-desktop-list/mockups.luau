-- Mockups for Simple's chats on the macOS desktop, as Adium's contact list
-- was: a small window under every other one, on every Space. The wallpaper,
-- menu bar and front window are only there to place it. Draw with Simple's
-- look (copy apps/simple/style.luau into an empty folder DIR):
--   moonframe --user DIR mockup page design/simple-desktop-list/mockups.luau

local W, H = 1100, 700
local GLASS = "card/85"
local EDGE = "border"
local SHADE = "0 10px 34px #00000040"
local NEEDS, WORKING, DONE = "#f59e0b", "#22c55e", "#3b82f6"
local QUIET = "muted-foreground/60"

local CHATS: { any } = {
	{ title = "Release notes 1.4", agent = "agent-claude", state = "needs", line = "Publish to GitHub?", time = "2m" },
	{ title = "Fix login on iPad", agent = "agent-codex", state = "working", line = "Running tests, 41 of 58", time = "6:12", bots = 2 },
	{ title = "Lisbon in March", agent = "agent-claude", state = "working", line = "Comparing flights", time = "0:48" },
	{ title = "Tax folder cleanup", agent = "agent-claude", state = "done", line = "Sorted 212 files", time = "14:20" },
	{ title = "Weekly training plan", agent = "agent-gemini", state = "quiet", line = "Moved long run to Sunday", time = "11:05" },
	{ title = "Kitchen paint colors", agent = "agent-claude", state = "quiet", line = "Three greens to try", time = "Sun" },
}
local COLORS: any = { needs = NEEDS, working = WORKING, done = DONE, quiet = QUIET }

local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end
local function dot(state: string, size: number?): any
	return ui.row { width = size or 9, height = size or 9, shrink = false, style = { background = COLORS[state], radius = 999 } }
end
local function avatar(chat: any, size: number): any
	return ui.row {
		width = size, height = size, shrink = false,
		-- The tile is a box of its own: its border would draw over the dot.
		ui.row {
			width = size, height = size, align = "center", justify = "center",
			style = { background = "card", radius = size / 3.4, border = "all", border_color = "border" },
			ui.icon { name = chat.agent, size = if size > 34 then "large" else "normal" },
		},
		ui.row { float = { right = -3, bottom = -3 }, style = { background = "card", radius = 999, padding = 2 }, dot(chat.state) },
	}
end
local function status(chat: any): any
	local color = if chat.state == "needs" then "#d97706" else nil
	return ui.text { chat.line, size = "small", tone = if color then nil else "muted", style = { color = color }, truncate = true }
end

-- The Mac around it.
-- `behind` is drawn under the front window, which then passes over it.
local function desktop(note: string, front: any, behind: any?): any
	local function file(name: string, icon: any): any
		return ui.column {
			width = 76, align = "center", style = { gap = 4 }, 
			ui.icon { name = icon, size = 38, style = { color = "#ffffffe6" } },
			ui.text { name, size = 11, style = { color = "#ffffff" } },
		}
	end
	local function light(color: string): any
		return ui.row { width = 11, height = 11, style = { background = color, radius = 999 } }
	end
	local function bar(width: number): any
		return ui.row { width = width, height = 9, shrink = false, style = { background = "secondary", radius = 5 } }
	end
	return ui.column {
		width = W, height = H, gap = "none",
		style = { gradient = "155deg, #5f8fc4, #c98a86", clip = true },
		ui.row {
			height = 26, shrink = false, align = "center", style = { gap = 16, background = "#00000033", padding = { 0, 14 }, color = "#ffffff" },
			ui.text { "Finder", size = 12, weight = "semibold" }, ui.text { "File", size = 12 }, ui.text { "Edit", size = 12 }, ui.text { "View", size = 12 },
			ui.spacer(),
			ui.icon { name = "message-circle", size = "small" }, ui.icon { name = "wifi", size = "small" }, ui.text { "Mon 28 Dec  15:42", size = 12 },
		},
		ui.column { float = { left = 26, top = 54 }, style = { gap = 26 }, file("Projects", "folder"), file("Trip", "folder"), file("notes.md", "file-text") },
		behind,
		-- Any app in front: the list never covers it.
		ui.column {
			float = if behind then { left = 400, top = 172 } else { left = 150, top = 96 }, width = 560, height = 440, gap = "none",
			style = { background = "background", radius = 12, shadow = "0 18px 50px #00000059", clip = true },
			ui.row { height = 38, shrink = false, align = "center", style = { gap = 8, padding = { 0, 14 }, border = "bottom", border_color = "border" }, light "#ff5f57", light "#febc2e", light "#28c840", ui.spacer(), muted "Your editor, browser…", ui.spacer(), ui.row { width = 49 } },
			ui.column { style = { gap = 16, padding = 24 }, bar(320), bar(460), bar(410), bar(250), bar(440), bar(380) },
		},
		ui.row {
			float = { left = 150, bottom = 34 }, style = { background = "#00000059", radius = 999, padding = { 6, 14 } },
			ui.text { note, size = 12, style = { color = "#ffffff" } },
		},
		front,
	}
end

local function group(name: string, count: number): any
	return ui.row {
		align = "center", style = { gap = 5, padding = { 8, 10, 3, 10 } },
		ui.icon { name = "chevron-down", size = 12, tone = "muted" },
		ui.text { name, size = 11, weight = "semibold", tone = "muted" }, ui.spacer(), ui.text { tostring(count), size = 11, tone = "muted" },
	}
end

-- A: Adium's own shape: groups, a dot, a name, a status line.
local function contact(chat: any): any
	return ui.row {
		align = "center", msg = "x", style = { gap = 10, padding = { 5, 12 }, radius = 7 },
		avatar(chat, 28),
		ui.column { grow = true, width = 0, style = { gap = 1 }, ui.text { chat.title, size = 13, weight = if chat.state == "quiet" then nil else "medium", truncate = true }, status(chat) },
		ui.row { shrink = false, ui.text { chat.time, size = 11, tone = "muted" } },
	}
end
local function list(): any
	return ui.column {
		float = { right = 24, top = 50 }, width = 290,
		style = { gap = 1, background = GLASS, radius = 14, border = "all", border_color = EDGE, shadow = SHADE, padding = { 4, 0, 8, 0 } },
		group("Needs you", 1), contact(CHATS[1]),
		group("Working", 2), contact(CHATS[2]), contact(CHATS[3]),
		group("Recent", 3), contact(CHATS[4]), contact(CHATS[5]), contact(CHATS[6]),
		ui.row {
			align = "center", msg = "x", style = { gap = 8, margin = { 8, 10, 2, 10 }, padding = { 7, 10 }, radius = 9, background = "foreground/6" },
			ui.icon { name = "plus", size = "small", tone = "muted" }, muted "New chat",
		},
	}
end

-- B: no window at all, one bubble a chat.
local function bubbles(flat: boolean?): any
	local out: { any } = {}
	for index, chat in CHATS do
		if index > 5 then break end
		table.insert(out, ui.row {
			align = "center", msg = "x",
			style = { gap = 9,
				background = if chat.state == "needs" then "card/95" elseif flat then "card/70" else GLASS,
				radius = 999, padding = { 6, 14, 6, 11 }, border = "all", border_color = if chat.state == "needs" then NEEDS else EDGE, shadow = if flat then nil else "0 3px 12px #00000033",
				opacity = if chat.state == "quiet" then 0.8 else 1,
			},
			dot(chat.state), ui.text { chat.title, size = 13, weight = "medium" }, chat.state ~= "quiet" and muted(chat.time),
		})
	end
	return ui.column { float = { right = 24, top = 52 }, style = { gap = 8 }, align = "end", table.unpack(out) }
end

-- F: the same on the desktop, each saying what it is doing or asks.
local function told(): any
	local out: { any } = {}
	for index, chat in CHATS do
		if index > 5 then break end
		table.insert(out, ui.row {
			align = "center", msg = "x",
			style = {
				gap = 10, background = if chat.state == "needs" then "card/95" else "card/70",
				radius = 16, padding = { 7, 15, 7, 13 }, border = "all", border_color = if chat.state == "needs" then NEEDS else EDGE,
				opacity = if chat.state == "quiet" then 0.8 else 1,
			},
			dot(chat.state),
			ui.column {
				style = { gap = 1 },
				ui.row { align = "center", style = { gap = 8 }, ui.text { chat.title, size = 13, weight = "medium" }, chat.state ~= "quiet" and ui.text { chat.time, size = 11, tone = "muted" } },
				status(chat),
			},
		})
	end
	return ui.column { float = { right = 24, top = 52 }, style = { gap = 8 }, align = "end", table.unpack(out) }
end

-- C: fewer chats, each enough to answer from.
local function card(chat: any, ...: any): any
	return ui.column {
		style = { gap = 9, background = GLASS, radius = 14, border = "all", border_color = EDGE, shadow = SHADE, padding = 13 },
		ui.row {
			align = "center", style = { gap = 10 }, avatar(chat, 30),
			ui.column { grow = true, width = 0, style = { gap = 1 }, ui.text { chat.title, size = 13, weight = "semibold", truncate = true }, status(chat) },
			ui.row { shrink = false, ui.text { chat.time, size = 11, tone = "muted" } },
		},
		...,
	}
end
local function progress(share: number): any
	return ui.row { height = 4, style = { background = "foreground/12", radius = 4 }, ui.row { width = math.floor(284 * share), height = 4, style = { background = WORKING, radius = 4 } } }
end
local function cards(): any
	return ui.column {
		float = { right = 24, top = 50 }, width = 312, style = { gap = 11 }, 
		card(CHATS[1],
			ui.text { "The notes are ready: 14 changes, 3 of them fixes. Shall I publish them?", size = "small", wrap = true },
			ui.row { style = { gap = 7 }, ui.button { "Publish", variant = "primary", small = true, msg = "x" }, ui.button { "Not yet", small = true, msg = "x" }, ui.spacer(), ui.button { "Reply…", variant = "ghost", small = true, msg = "x" } }
		),
		card(CHATS[2], progress(0.7), ui.row { style = { gap = 5 }, align = "center", ui.icon { name = "bot", size = "small", tone = "muted" }, muted "2 sub-agents running" }),
		card(CHATS[3]),
		card(CHATS[4]),
	}
end

-- D: only faces at the edge; the one under the pointer says more.
local function strip(): any
	local faces: { any } = {}
	for _, chat in CHATS do
		table.insert(faces, avatar(chat, 40))
	end
	table.insert(faces, ui.row { width = 40, height = 40, align = "center", justify = "center", ui.icon { name = "plus", tone = "muted" } })
	return ui.row {
		float = { right = 0, top = 130 }, style = { gap = 10 }, align = "start",
		ui.column {
			width = 236, style = { gap = 3, margin = { 62, 0, 0, 0 }, background = GLASS, radius = 12, border = "all", border_color = EDGE, shadow = SHADE, padding = { 10, 13 } },
			ui.text { CHATS[2].title, size = 13, weight = "semibold" }, muted(CHATS[2].line), muted "6:12, 2 sub-agents",
		},
		ui.column { style = { gap = 13, background = GLASS, radius = { 16, 0, 0, 16 }, border = "all", border_color = EDGE, shadow = SHADE, padding = { 12, 11 } }, table.unpack(faces) },
	}
end

return {
	ask = "Simple's chats on the macOS desktop, as Adium's contact list was",
	width = W,
	height = H,
	variants = {
		{ name = "Contact list", note = "Adium's shape: groups, a face with a status dot, a status line.", body = desktop("Sits on the desktop, under every window", list()) },
		{ name = "Bubbles", note = "No window at all, one bubble a chat. Lightest; no status line.", body = desktop("No panel, just the chats", bubbles()) },
		{ name = "Cards", note = "Answer from the desktop, and see progress. Room for about four chats.", body = desktop("Answer without opening Simple", cards()) },
		{ name = "Edge strip", note = "Faces along the screen's edge; pointing at one says more. Smallest.", body = desktop("Pointing at the second chat", strip()) },
		{ name = "Bubbles, on the desktop", note = "B, flatter, with a window passing over them: they belong to the wallpaper.", body = desktop("Every window passes over the bubbles", nil, bubbles(true)) },
		{ name = "Bubbles with a status line", note = "The same, each saying what it is doing or asks. Taller, so fewer fit.", body = desktop("What each chat is doing, or asks", nil, told()) },
	},
}
