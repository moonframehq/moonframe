-- Mockups for: finding and continuing chats from Claude Code and Codex in Simple.
-- Draw them with Simple's look: copy examples/simple/style.luau into an empty
-- folder DIR, then `moonframe --user DIR mockup render FILE`.
-- All chats, projects and counts are demo data.
local chat_box = use "chat-box"
local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"
local group_header = use "group-header"
local icon_button = use "icon-button"
local segmented = use "segmented"

type Past = { title: string, from: string, project: string, age: string, last: string }

local PAST: { Past } = {
	{ title = "Plan the Japan trip in April", from = "Claude Code", project = "notes", age = "2 h", last = "Kyoto first, then Naoshima: that saves a day of trains." },
	{ title = "Compare health insurance plans", from = "Claude Code", project = "notes", age = "Yesterday", last = "The second plan wins unless you see a specialist monthly." },
	{ title = "Fix the flaky login test", from = "Codex", project = "storefront", age = "Yesterday", last = "The test raced the redirect. It now waits for the session." },
	{ title = "Spending by month from a CSV", from = "Codex", project = "budget", age = "3 days", last = "Groceries rose 18% since June; everything else is flat." },
	{ title = "Redesign the checkout page", from = "Claude Code", project = "storefront", age = "5 days", last = "Two steps instead of four, with the total always in view." },
	{ title = "Outline for the team talk", from = "Claude Code", project = "notes", age = "1 week", last = "Open with the outage story, then the three lessons." },
}

local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end
local function quiet(text: string): any
	return ui.text { text, size = "small", tone = "muted", style = { padding = { 2, 5 } } }
end
local function light(color: string): any
	return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 6 } }
end

local function bar(title: string?, listed: boolean): any
	return ui.row {
		class = "simple-bar", height = 40, shrink = false, align = "center",
		ui.row { width = 76, shrink = false, style = { gap = 8 }, light "#ff5f57", light "#febc2e", light "#28c840" },
		ui.spacer(),
		title and ui.text { title, size = "small", tone = "muted", truncate = true },
		ui.spacer(),
		icon_button { icon = "plug", size = "small", tooltip = "Tools", msg = "x" },
		icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = listed, msg = "x" },
		icon_button { icon = "square-pen", size = "small", tooltip = "New chat (⌘N)", msg = "x" },
	}
end
local function frame(width: number, height: number, ...: any): any
	return ui.column {
		width = width, height = height, shrink = false, gap = "none",
		style = { clip = true, background = "background", border = "all", border_color = "border", radius = 12 },
		...,
	}
end
local function box(id: string, placeholder: string, settings: { any }): any
	return ui.column { shrink = false, style = { padding = { 0, 16, 12, 16 } },
		chat_box { field = ui.input { id = id, placeholder = placeholder, grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } }, settings = settings } }
end
local function idea(text: string): any
	return ui.button { text, small = true, variant = "outline", msg = "x" }
end

-- The launcher ----------------------------------------------------------------
local function launcher(kind: string): any
	local pill = kind == "pill"
	local line = kind == "line"
	return frame(680, if line then 218 else 184, bar(nil, false),
		ui.column { grow = true, justify = "end", style = { padding = { 0, 20, 14, 20 }, gap = 10 },
			line and ui.row { shrink = false, align = "center", gap = "small",
				ui.icon { name = "history", size = "small", tone = "muted" },
				ui.text { "Continue something from Claude Code or Codex", size = "small", tone = "accent" },
				ui.spacer(),
				icon_button { icon = "x", size = "small", tooltip = "Don't show this again", msg = "x" } },
			ui.row { gap = "small",
				pill and ui.button { "Continue from Claude Code", icon = "history", small = true, variant = "normal", msg = "x" },
				idea "Plan a weekend trip", idea "Start a coding project", idea "Make a checklist",
				not pill and idea "Compare two options" } },
		box(`mockup-launch-{kind}`, "What's the idea?", { quiet "Claude", quiet "Ask First", quiet "Opus 5.6" }))
end

-- Earlier Chats ---------------------------------------------------------------
local function place(icon: string, name: string, detail: string?, on: boolean?): any
	return ui.row { height = 30, shrink = false, align = "center", msg = "x", style = { padding = { 0, 8 }, radius = 7, gap = 8, background = if on then "secondary" else nil },
		ui.icon { name = icon :: any, size = "small", tone = if on then "accent" else "muted" },
		ui.text { name, truncate = true }, ui.spacer(),
		detail and ui.text { detail, size = "small", tone = "muted" } }
end
local function rail(): any
	return ui.column { width = 172, shrink = false, style = { padding = { 6, 8 }, gap = 2, border = "right", border_color = "border" },
		place("clock", "Recent"), place("star", "Favorites"),
		ui.row { height = 26, shrink = false, align = "end", style = { padding = { 0, 8 } }, small "Folders" },
		place("folder", "Work"), place("folder", "Home"), place("sparkles", "Examples"),
		ui.row { height = 26, shrink = false, align = "end", style = { padding = { 0, 8 } }, small "On this Mac" },
		place("download", "From other apps", nil, true),
		ui.spacer(),
		place("plus", "New folder") }
end
local function past(chat: Past, grouped: boolean?): any
	return ui.row { class = "past-row", shrink = false, align = "start", msg = "x",
		ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center",
			ui.icon { name = if chat.from == "Codex" then "square-terminal" else "sparkles", size = "small", tone = "muted" } },
		ui.column { grow = true, gap = "none",
			ui.row { height = 24, align = "center", gap = "small",
				ui.text { chat.title, truncate = true }, ui.spacer(),
				ui.text { chat.age, size = "small", tone = "muted" } },
			ui.text { if grouped then `{chat.from} · {chat.last}` else `{chat.from} · {chat.project} · {chat.last}`, class = "past-reply", size = "small", tone = "muted", lines = 1 } } }
end
local function listed(id: string, ...: any): any
	return frame(680, 480, bar("From other apps", true),
		ui.row { grow = true, gap = "none", rail(),
			ui.column { grow = true, gap = "none",
				ui.row { shrink = false, style = { padding = { 6, 16 } },
					segmented { small = true, selected = "all", options = { { id = "all", label = "All" }, { id = "claude", label = "Claude Code" }, { id = "codex", label = "Codex" } } } },
				ui.column { grow = true, gap = "none", style = { clip = true, padding = { 0, 10 } }, ... },
				ui.row { shrink = false, style = { padding = { 8, 16, 16, 16 } },
					ui.input { id = id, class = "past-search", grow = true, placeholder = "Search these chats" } } } })
end
local function recent(): any
	local rows: { any } = {}
	for _, chat in PAST do table.insert(rows, past(chat)) end
	return listed("mockup-recent", table.unpack(rows))
end
local function projects(): any
	local rows: { any } = {}
	for _, project in { "notes", "storefront", "budget" } do
		local count = 0
		for _, chat in PAST do if chat.project == project then count += 1 end end
		table.insert(rows, ui.row { shrink = false, style = { padding = { 4, 4, 0, 4 } },
			ui.column { grow = true, group_header { title = project, icon = "folder", collapsed = project == "budget", toggle = "x", detail = tostring(count) } } })
		if project ~= "budget" then
			for _, chat in PAST do if chat.project == project then table.insert(rows, past(chat, true)) end end
		end
	end
	return listed("mockup-projects", table.unpack(rows))
end
local function ask(): any
	return frame(680, 480, bar("From other apps", true),
		ui.row { grow = true, gap = "none", rail(),
			ui.column { grow = true, align = "center", justify = "center",
				ui.column { width = 330, align = "center", style = { gap = 14 },
					ui.icon { name = "history", size = "large", tone = "accent" },
					ui.text { "Pick up where you left off", size = "title", weight = "semibold" },
					ui.column { align = "center", gap = "none",
						ui.text { "Simple can list your chats from Claude Code", tone = "muted" },
						ui.text { "and Codex. Carry on with one, or turn it into", tone = "muted" },
						ui.text { "a window.", tone = "muted" } },
					ui.button { "Show My Chats", variant = "primary", msg = "x" },
					ui.column { align = "center", gap = "none",
						ui.text { "The list stays on this Mac. A chat goes to", size = "small", tone = "muted" },
						ui.text { "its agent only when you open it.", size = "small", tone = "muted" } } } } })
end

-- One opened ------------------------------------------------------------------
local function opened(): any
	return frame(680, 600, bar("Plan the Japan trip in April", false),
		ui.column { grow = true, style = { clip = true, padding = { 12, 24 }, gap = 14 },
			ui.row { shrink = false, align = "center", gap = "small",
				ui.icon { name = "history", size = "small", tone = "muted" },
				small "From Claude Code · notes · a copy, so the original stays as it was" },
			chat_prompt { text = "We have 10 days in Japan in April. Tokyo, Kyoto, and somewhere quiet by the sea. What order?" },
			chat_markdown { text = "Kyoto first, then Naoshima, and Tokyo last. That saves a day of trains.\n\n- **Days 1 to 4:** Kyoto, with a day in Nara\n- **Days 5 and 6:** Naoshima, for the sea and the museums\n- **Days 7 to 10:** Tokyo, close to your flight home" } },
		ui.column { shrink = false, style = { margin = { 0, 16, 12, 16 }, padding = 14, gap = 10, radius = 12, background = "accent/10" },
			ui.column { gap = "none", ui.text { "See it as a window", weight = "semibold" }, small "Simple can build one beside this chat, from what you already worked out." },
			ui.row { gap = "small",
				ui.button { "Make a window for this", icon = "sparkles", small = true, variant = "primary", msg = "x" },
				ui.button { "Just keep chatting", small = true, variant = "outline", msg = "x" } } },
		box("mockup-opened", "Carry on", { quiet "Claude", quiet "Ask First", quiet "notes" }))
end

return {
	ask = "Simple: continue chats from Claude Code and Codex",
	width = 700,
	variants = {
		{ name = "Launcher: now", note = "Today's new chat, for comparison.", height = 200, body = function() return launcher "now" end },
		{ name = "Launcher: a line", note = "Names both apps and can be dismissed for good. Clearest, but the launcher is 34 px taller while it shows.", height = 234, body = function() return launcher "line" end },
		{ name = "Launcher: a button", note = "First among the ideas, like the examples button you picked. No extra height; names one app and competes with the examples.", height = 200, body = function() return launcher "pill" end },
		{ name = "Folder: asks first", note = "The first time only: says what is listed and where it goes, before reading any titles. One more click.", body = ask },
		{ name = "Folder: by time", note = "Newest first, with the app and project on each row. Best for finding what you did lately.", body = recent },
		{ name = "Folder: by project", note = "Grouped by project folder. Suits people with many coding projects; buries a recent chat in a big group.", body = projects },
		{ name = "A chat, opened", note = "Carries on as a copy, shows where it came from, and offers the thing only Simple does: a window.", height = 620, body = opened },
	},
}
