-- Mockups for plans/simple-sharing.md: sharing a Simple chat, live.
-- Draw them with Simple's look: copy examples/simple/style.luau into an empty
-- folder DIR, then `moonframe --user DIR mockup render FILE --light`.
-- The map is a plain fill here: a headless render draws no web map.
local avatar = use "avatar"
local chat_box = use "chat-box"
local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"
local chat_waiting = use "chat-waiting"
local icon_button = use "icon-button"
local segmented = use "segmented"
local switch = use "switch"

local FABIEN = { name = "Fabien Penso", color = "#5b8def" }
local MAYA = { name = "Maya Chen", color = "#d9649a" }
local LEO = { name = "Leo Martin", color = "#22a99a" }

local function face(who: any, size: string?): any
	return avatar { name = who.name, color = who.color, letters = if size == "small" then 1 else 2, shape = "circle", size = size or "large" }
end
local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end
local function line(): any
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end

-- Sheets -------------------------------------------------------------------
local function sheet(title: string, ...: any): any
	return ui.column {
		width = 330, gap = "normal", shrink = false,
		style = { background = "card", border = "all", border_color = "border", radius = 14, padding = 16, shadow = "0 8px 30px #0000001f" },
		ui.text { title, weight = "semibold" },
		...,
	}
end
local function field(label: string, value: any): any
	return ui.row { align = "center", gap = "small", shrink = false, ui.text { label, size = "small" }, ui.spacer(), value }
end
local function choice(text: string): any
	return ui.button { text, small = true, variant = "outline", msg = "x" }
end
local function person(who: any, detail: string, right: any): any
	return ui.row { align = "center", gap = "small", shrink = false, face(who), ui.column { grow = true, gap = "none", ui.text { who.name, weight = "medium", truncate = true }, ui.text { detail, size = "small", tone = "muted", truncate = true } }, right }
end
local function tabs(on: string): any
	return segmented { grow = true, small = true, selected = on, options = { { id = "live", label = "Live link" }, { id = "copy", label = "Send a copy" } } }
end
local function has(icon: string, text: string, tone: string?): any
	return ui.row { gap = "small", align = "center", shrink = false, ui.icon { name = icon, size = "small", tone = tone or "success" }, ui.text { text, size = "small" } }
end

local function share_new(): any
	return sheet("Share this chat",
		tabs "live",
		person(FABIEN, "How others see you · GitHub", choice "Change"),
		line(),
		field("People with the link can", choice "Suggest"),
		field("Link ends after", choice "12 hours"),
		switch { on = true, small = true, label = "Include earlier messages", msg = "x" },
		small "They see the chat and its window. What they ask Claude waits for your OK. Your files stay private.",
		ui.button { "Copy Invite Link", icon = "link", variant = "primary", msg = "x" },
		small "Works while this Mac is on.")
end
local function share_live(): any
	return sheet("Sharing live",
		ui.row { gap = "small", align = "center", shrink = false,
			ui.row { grow = true, style = { background = "secondary", radius = 8, padding = { 6, 10 } }, ui.text { "relay.example/share/#k7Qm…", size = "small", tone = "muted", truncate = true } },
			ui.button { "Copy", small = true, variant = "outline", msg = "x" } },
		person(FABIEN, "You · this Mac", ui.text { "Owner", size = "small", tone = "muted" }),
		person(MAYA, "GitHub · in a browser", choice "Can suggest"),
		person(LEO, "Typed this name · in Simple", choice "Can suggest"),
		line(),
		field("Link ends", ui.text { "in 11 h 42 min", size = "small", tone = "muted" }),
		ui.button { "Stop Sharing", variant = "outline", style = { color = "danger" }, msg = "x" })
end
local function share_copy(): any
	return sheet("Share this chat",
		tabs "copy",
		ui.row { gap = "normal", align = "center", shrink = false, style = { background = "secondary", radius = 10, padding = 12 },
			ui.icon { name = "map", size = "large" },
			ui.column { grow = true, gap = "none", ui.text { "Lisbon to Barcelona.simple", weight = "medium", truncate = true }, small "Opens in Simple as their own chat" } },
		has("check", "The conversation"),
		has("check", "The window, as it looks now"),
		has("x", "Your files, keys and home path", "muted"),
		small "They carry on with their own agent. Nothing they do comes back here.",
		ui.row { gap = "small", shrink = false, ui.spacer(), ui.button { "Save…", variant = "outline", msg = "x" }, ui.button { "Share…", icon = "share", variant = "primary", msg = "x" } },
		small "Put it in iCloud, Dropbox, Messages, anywhere.")
end
local function join(): any
	return sheet("Fabien invites you to a chat",
		ui.row { justify = "center", shrink = false, style = { padding = { 6, 0 } }, avatar { name = "Fabien Penso", color = FABIEN.color, letters = 2, shape = "circle", size = "xlarge" } },
		small "You can read it live, use its window, and suggest what to ask. Who are you?",
		ui.button { "Continue with GitHub", icon = "github", variant = "primary", msg = "x" },
		ui.row { gap = "small", align = "center", shrink = false, style = { border = "all", border_color = "border", radius = 10, padding = { 8, 10 } }, face(MAYA), ui.column { grow = true, gap = "none", ui.text { "Maya Chen", weight = "medium" }, small "From this Mac, in Simple" }, ui.icon { name = "chevron-right", size = "small", tone = "muted" } },
		ui.input { id = "mockup-name", placeholder = "Or type a name" },
		small "Only a GitHub name is checked. Others are shown as typed.")
end

-- The app ------------------------------------------------------------------
local STOPS = {
	{ "Lisbon", "Start" }, { "Évora", "1 night · Roman temple", "1 h 38" }, { "Seville", "2 nights · Alcázar, tapas", "3 h 49" },
	{ "Córdoba", "Lunch · Mezquita", "1 h 39" }, { "Granada", "2 nights · Alhambra", "2 h 14" }, { "Valencia", "2 nights · Paella, beach", "5 h 29" }, { "Barcelona", "Finish", "3 h 57" },
}
local function trip(...: any): any
	local rows: { any } = {}
	for index, stop in STOPS do
		local booked = index == 3 or index == 2
		table.insert(rows, ui.row { gap = "small", align = "center", shrink = false,
			style = { padding = { 7, 8 }, radius = 7, background = if index == 5 then "secondary" else nil },
			ui.row { width = 16, shrink = false, ui.text { tostring(index), size = "small", tone = "muted" } },
			ui.column { grow = true, gap = "none",
				ui.row { gap = "small", align = "center", ui.text { stop[1] }, booked and ui.icon { name = "circle-check", size = "small", tone = "success" }, index == 5 and face(MAYA, "small") },
				ui.text { stop[2], size = "small", tone = "muted", truncate = true } },
			stop[3] and ui.text { stop[3], size = "small", tone = "muted" } })
	end
	return ui.column { width = 820, height = 720, shrink = false, gap = "none",
		ui.row { width = 820, height = 720, style = { background = "secondary" } },
		ui.column { width = 272, height = 502, gap = "none", float = { top = 13, left = 13 },
			style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 8, shadow = "0 4px 16px #0000001f" },
			ui.text { "Lisbon to Barcelona", weight = "semibold", style = { padding = { 6, 8 } } },
			ui.column { grow = true, justify = "between", gap = "none", table.unpack(rows) },
			ui.row { shrink = false, style = { padding = { 8, 8, 4, 8 } }, small "On the way", ui.spacer(), ui.text { "18 h 46", size = "small", weight = "medium" } } },
		... }
end
local function toast(who: any, text: string, undo: boolean): any
	return ui.row { float = { bottom = 16, left = 14 }, hug = true, gap = "small", align = "center",
		style = { background = "card", border = "all", border_color = "border", radius = 999, padding = { 6, 12, 6, 8 }, shadow = "0 4px 16px #0000001f" },
		face(who, "small"), ui.text { text, size = "small" }, undo and ui.text { "Undo", size = "small", weight = "medium", style = { color = "accent" } } }
end
local function said(who: any, text: string, right: any): any
	return ui.row { gap = "small", align = "start", shrink = false, face(who, "normal"),
		ui.column { grow = true, gap = "none", ui.text { who.name, size = "small", weight = "medium" }, ui.text { text, wrap = true }, right } }
end
local function claude(text: string): any
	return chat_markdown { text = text }
end
local function worked(text: string): any
	return ui.row { gap = "small", align = "center", shrink = false, ui.icon { name = "check", size = "small", tone = "muted" }, small(text) }
end
local function talk(children: { any }, bottom: { any }, width: number?): any
	return ui.column { width = width or 360, height = 720, shrink = false, gap = "none", style = { border = "left", border_color = "border", background = "background" },
		ui.column { grow = true, justify = "end", style = { padding = { 16, 20 }, gap = 14 }, table.unpack(children) },
		ui.column { shrink = false, style = { padding = { 0, 16, 14, 16 }, gap = 8 }, table.unpack(bottom) } }
end
local function quiet(text: string): any
	return ui.text { text, size = "small", tone = "muted", style = { padding = { 2, 5 } } }
end
local AGENT = { quiet "Claude", quiet "Ask First", quiet "Opus 5.6" }
local function bar(lights: boolean, ...: any): any
	return ui.row { height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		lights and ui.row { gap = "small", width = 100, shrink = false,
			ui.row { width = 12, height = 12, style = { background = "#ff5f57", radius = 6 } }, ui.row { width = 12, height = 12, style = { background = "#febc2e", radius = 6 } }, ui.row { width = 12, height = 12, style = { background = "#28c840", radius = 6 } } },
		... }
end
local function live(): any
	return ui.row { hug = true, gap = "small", align = "center", shrink = false, style = { background = "secondary", radius = 999, padding = { 3, 10, 3, 6 } },
		ui.row { width = 44, height = 18, shrink = false, ui.row { float = { top = 0, left = 0 }, face(FABIEN, "small") }, ui.row { float = { top = 0, left = 13 }, face(MAYA, "small") }, ui.row { float = { top = 0, left = 26 }, face(LEO, "small") } }, ui.text { "Live", size = "small", weight = "medium", tone = "success" } }
end
local function owner(right: any, ...: any): any
	return ui.column { width = 1180, height = 760, gap = "none", style = { background = "background" },
		bar(true, ui.spacer(), ui.text { "Lisbon to Barcelona", size = "small", tone = "muted" }, ui.spacer(), live(), icon_button { icon = "history", size = "small" }, icon_button { icon = "square-pen", size = "small" }),
		ui.row { gap = "none", trip(...), right } }
end
local ANSWER = "Granada first. **Alhambra tickets** often sell out well ahead, so fix those two nights, then book around them."

local function chip(who: string, open: boolean?): any
	local all = who == "all"
	return ui.row { hug = true, shrink = false, align = "center",
		style = { background = if all then "#22a99a22" else "accent/12", color = if all then "#14796e" else "accent", radius = 7, padding = { 3, 6, 3, 7 }, gap = 5 },
		ui.icon { name = if all then "users" else "agent-claude", size = "small" },
		ui.text { if all then "Everyone" else "Claude", size = "small", weight = "medium" },
		ui.icon { name = if open then "chevron-up" else "chevron-down", size = "small" } }
end
local function box(id: string, who: string, text: any, settings: { any }, open: boolean?): any
	return chat_box { typed = type(text) ~= "string", settings = settings, field = ui.row { grow = true, gap = "small", align = "center", chip(who, open),
		if type(text) == "string" then ui.input { id = id, placeholder = text, grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } } else text } }
end

local function guest(): any
	return ui.column { width = 1180, height = 800, gap = "none", style = { background = "background" },
		ui.row { height = 40, shrink = false, align = "center", gap = "small", style = { background = "secondary", padding = { 0, 14 } },
			ui.row { gap = "small", width = 100, shrink = false,
				ui.row { width = 12, height = 12, style = { background = "#ff5f57", radius = 6 } }, ui.row { width = 12, height = 12, style = { background = "#febc2e", radius = 6 } }, ui.row { width = 12, height = 12, style = { background = "#28c840", radius = 6 } } },
			ui.spacer(),
			ui.row { width = 460, justify = "center", align = "center", gap = "small", style = { background = "background", radius = 8, padding = { 4, 10 } }, ui.icon { name = "lock", size = "small", tone = "muted" }, ui.text { "relay.example/share", size = "small" } },
			ui.spacer(), ui.row { width = 100 } },
		bar(false, face(FABIEN, "normal"), ui.text { "Lisbon to Barcelona", weight = "medium" }, small "Fabien's chat", ui.spacer(), live(), ui.button { "Open in Simple", small = true, variant = "outline", msg = "x" }),
		ui.row { gap = "none", trip(toast(MAYA, "You marked Seville as booked", true)),
			talk({
				said(MAYA, "I've wanted to see the Alhambra forever!"),
				said(LEO, "Same. Can we get tickets?"),
				chat_prompt { text = "What do we need to book first?", guest = "Maya Chen" },
				claude(ANSWER),
				worked "Worked 9s",
			}, {
				ui.column { shrink = false, gap = "small", style = { border = "all", border_color = "border", radius = 12, padding = { 10, 12 } },
					ui.row { gap = "small", align = "center", ui.icon { name = "clock", size = "small", tone = "muted" }, ui.text { "Waiting for Fabien", size = "small", weight = "medium" }, ui.spacer(), ui.text { "Take back", size = "small", tone = "muted" } },
					ui.text { "Add a stop in Ronda between Seville and Granada, and show the new driving times.", size = "small", wrap = true } },
				box("mockup-g", "claude", "Suggest something", { quiet "Fabien OKs it first" }),
			}) } }
end


local PEOPLE_LINE = { quiet "Claude reads it with the next message" }

local function trusted_prompt(text: string): any
	return chat_prompt { text = text, guest = "Maya Chen" }
end
local function window(): any
	return owner(talk({
		said(LEO, "Can we get Alhambra tickets?"),
		trusted_prompt "What do we need to book first?",
		claude(ANSWER),
		worked "Worked 9s",
		said(MAYA, "I'll book the hotel tonight"),
	}, {
		chat_waiting { chat = "mockup", view = { status = "idle", permissions = { { id = 1, guest = "Leo Martin", guest_text = "Find somewhere with a pool in Valencia.", options = {
			{ id = "y", name = "Send", kind = "allow_once", allows = true }, { id = "a", name = "Always Allow Leo", kind = "allow_always", allows = true }, { id = "n", name = "Decline", kind = "reject_once", allows = false } } } } } },
		box("mockup-w", "claude", "Ask anything", AGENT),
	}), toast(MAYA, "Maya marked Seville as booked", true))
end

local function titled(title: string, detail: string, ...: any): any
	return ui.column { width = 400, shrink = false, gap = "small", ui.text { title, weight = "semibold" }, small(detail), ui.column { gap = "small", style = { padding = { 4, 0, 0, 0 } }, ... } }
end
local function option(icon: string, name: string, detail: string, on: boolean, key: string?): any
	return ui.row { gap = "small", align = "center", shrink = false, style = { padding = { 7, 9 }, radius = 7, background = if on then "secondary" else nil },
		ui.icon { name = icon, size = "small" }, ui.column { grow = true, gap = "none", ui.text { name, size = "small", weight = "medium" }, ui.text { detail, size = "small", tone = "muted" } },
		key and ui.text { key, size = "small", tone = "muted" }, on and ui.icon { name = "check", size = "small" } }
end
local function popup(...: any): any
	return ui.column { shrink = false, gap = "none", style = { background = "card", border = "all", border_color = "border", radius = 11, padding = 5, shadow = "0 8px 24px #00000024" }, ... }
end
local function typed(at: string?, text: string, color: string?): any
	return ui.row { grow = true, gap = "small", align = "center", at and ui.text { at, weight = "medium", style = { color = color or "accent", background = "accent/10", radius = 5, padding = { 1, 5 } } }, ui.text { text } }
end
local function composers(): any
	return ui.column { style = { padding = 28, gap = 34, background = "background" },
		ui.row { align = "start", style = { gap = 40 },
			titled("Talking to Claude", "Stays on Claude, message after message.", box("mockup-1", "claude", "Ask anything", AGENT)),
			titled("Talking to everyone", "Stays on people until you switch back.", box("mockup-2", "all", "Message Maya and Leo", PEOPLE_LINE)) },
		ui.row { align = "start", style = { gap = 40 },
			titled("Switch", "Click it, or press Shift-Tab while you type.",
				popup(option("agent-claude", "Claude", "Answers, and can change the window", true), option("users", "Everyone", "Claude reads it, but doesn't answer", false)),
				box("mockup-3", "claude", "Ask anything", AGENT, true)),
			titled("Just this once", "Start with @claude. The box goes back to Everyone after.",
				box("mockup-4", "all", typed("@claude", "how far is Ronda?"), { quiet "This one goes to Claude" })) } }
end

local function access(open: boolean): any
	return sheet("Sharing live",
		person(FABIEN, "You · this Mac", ui.text { "Owner", size = "small", tone = "muted" }),
		person(MAYA, "GitHub · in a browser", choice "Asks Claude freely"),
		person(LEO, "Typed name · in Simple", choice "Needs your OK"),
		if open then popup(
			option("eye", "Can view", "Reads along and chats with people", false),
			option("shield", "Needs your OK", "You approve each message to Claude", true),
			option("zap", "Asks Claude freely", "Uses your Claude account, until sharing stops", false),
			line(),
			ui.row { shrink = false, style = { padding = { 7, 9 } }, ui.text { "Remove Leo", size = "small", style = { color = "danger" } } }) else nil,
		ui.button { "Stop Sharing", variant = "outline", style = { color = "danger" }, msg = "x" })
end
return {
	ask = "sharing a Simple chat with other people",
	width = 1180,
	variants = {
		{ name = "Share and join", note = "The share panel, and what a guest sees first.", width = 1440,
			body = ui.row { align = "start", style = { gap = 20, padding = 24, background = "secondary" }, share_new(), share_live(), share_copy(), join() } },
		{ name = "Picked: one conversation", note = "People and Claude in one chat; the switch is in the box.", height = 760, body = window() },
		{ name = "Picked: the box", note = "Sticky switch, and @claude for one message.", width = 896, body = composers() },
		{ name = "Picked: who can ask", note = "Set per person, changed any time.", width = 390, body = ui.row { style = { padding = 24, background = "secondary" }, access(true) } },
		{ name = "Guest in a browser", note = "The same chat and window for a guest.", height = 800, body = guest() },
	},
}
