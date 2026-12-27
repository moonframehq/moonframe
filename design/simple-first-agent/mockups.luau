-- Mockups for: Simple's card on a computer with no coding agent
-- (plans/simple-first-agent.md).
-- Draw them with Simple's look: copy apps/simple/style.luau into an empty
-- folder DIR, then `moonframe --user DIR mockup render FILE`.
-- Steps, codes and progress are demo data.
local chat_box = use "chat-box"
local icon_button = use "icon-button"
local loading = use "loading"

type Agent = { name: string, icon: string, maker: string, about: string, copy: boolean? }

local CLAUDE: Agent = { name = "Claude", icon = "agent-claude", maker = "Anthropic", about = "Uses your Claude account" }
-- Every agent Simple can chat with. `copy`: it can't install this one itself on
-- a Mac without Node.
local AGENTS: { Agent } = {
	CLAUDE,
	{ name = "Codex", icon = "agent-codex", maker = "OpenAI", about = "Uses your ChatGPT account" },
	{ name = "Antigravity", icon = "agent-antigravity", maker = "Google", about = "Uses your Google account" },
	{ name = "OpenCode", icon = "agent-opencode", maker = "Open source", about = "Works with many model providers" },
	{ name = "Copilot", icon = "agent-copilot", maker = "GitHub", about = "Uses your GitHub account", copy = true },
	{ name = "Kimi Code", icon = "agent-kimi", maker = "Moonshot AI", about = "Uses your Kimi account" },
	{ name = "Pi", icon = "agent-pi", maker = "Open source", about = "Works with many model providers", copy = true },
	{ name = "Gemini", icon = "agent-gemini", maker = "Google", about = "Uses your Google account", copy = true },
	{ name = "Muse Code", icon = "agent-muse", maker = "Meta", about = "Uses your Muse account", copy = true },
}

local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end
local function light(color: string): any
	return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 6 } }
end
local function link(text: string): any
	return ui.button { text, small = true, variant = "ghost", msg = "x" }
end
local function mark(agent: Agent, size: number): any
	return ui.row {
		width = size, height = size, shrink = false, align = "center", justify = "center",
		style = { background = "secondary", radius = size / 4 },
		ui.icon { name = agent.icon :: any, size = if size > 40 then "large" else nil },
	}
end

-- Simple's window with what goes over the message box.
local function window(id: string, height: number, ...: any): any
	return ui.column {
		width = 680, height = height, shrink = false, gap = "none",
		style = { clip = true, background = "background", border = "all", border_color = "border", radius = 12 },
		ui.row {
			class = "simple-bar", height = 40, shrink = false, align = "center",
			ui.row { width = 76, shrink = false, style = { gap = 8 }, light "#ff5f57", light "#febc2e", light "#28c840" },
			ui.spacer(),
			icon_button { icon = "history", size = "small", tooltip = "Earlier chats", msg = "x" },
			icon_button { icon = "square-pen", size = "small", tooltip = "New chat", msg = "x" },
		},
		ui.column { grow = true, justify = "end", style = { padding = { 0, 20, 14, 20 }, gap = 14 }, ... },
		ui.column { shrink = false, style = { padding = { 0, 16, 12, 16 } },
			chat_box {
				field = ui.input { id = id, placeholder = "What's the idea?", grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } },
				settings = { ui.text { "No agent yet", size = "small", tone = "muted", style = { padding = { 2, 5 } } } },
			} },
	}
end
local function heading(title: string, about: string): any
	return ui.column { shrink = false, style = { gap = 4 }, ui.text { title, size = "title", weight = "semibold" }, small(about) }
end
local function footer(): any
	return ui.row { shrink = false, align = "center", gap = "small", link "Install it myself", ui.spacer(), small "Already have one?", link "Look again" }
end

-- The list: every agent, scrolling in the height the window leaves it.
local function row(agent: Agent, first: boolean): any
	return ui.row {
		shrink = false, align = "center", style = { padding = { 7, 14 }, gap = 12, border = if first then nil else "top", border_color = "border" },
		mark(agent, 36),
		ui.column { grow = true, style = { gap = 2 },
			ui.text { agent.name, weight = "semibold" },
			small(`{agent.maker} · {agent.about}`) },
		if agent.copy then ui.button { "Copy command", icon = "copy", small = true, variant = "ghost", msg = "x" } else ui.button { "Install", small = true, variant = "outline", msg = "x" },
	}
end
local function list(id: string, height: number): any
	local rows: { any } = {}
	for index, agent in AGENTS do
		table.insert(rows, row(agent, index == 1))
	end
	return window(id, height,
		ui.row { height = 0, shrink = false },
		heading("Choose an agent to start", "Simple needs a coding agent on this computer to answer you."),
		ui.column { grow = true, gap = "none", scroll = true, style = { background = "card", border = "all", border_color = "border", radius = 12, clip = true }, table.unpack(rows) },
		footer())
end

-- After Install.
local function step(...: any): any
	return ui.column { shrink = false, style = { padding = 16, gap = 12, background = "card", border = "all", border_color = "border", radius = 12 }, ... }
end
local function titled(title: string, about: string, ...: any): any
	return ui.row { align = "center", style = { gap = 12 }, mark(CLAUDE, 36), ui.column { grow = true, style = { gap = 2 }, ui.text { title, weight = "semibold" }, small(about) }, ... }
end
local function after(): any
	return ui.column { width = 640, style = { gap = 10 },
		small "1. Installing",
		step(titled("Installing Claude", "Downloading and checking it", loading {}, ui.button { "Cancel", small = true, variant = "outline", msg = "x" })),
		small "2. Signing in",
		step(titled("Sign in to Claude", "Your browser opens. Come back here when you are done."),
			ui.row { gap = "small", ui.button { "Sign in with browser", icon = "globe", small = true, variant = "primary", msg = "x" }, ui.button { "Use an API key", icon = "key-round", small = true, variant = "outline", msg = "x" } }),
		small "If it fails",
		step(titled("Claude was not installed", "The download stopped. Check your connection.", ui.button { "Install it myself", small = true, variant = "ghost", msg = "x" }, ui.button { "Try again", small = true, variant = "primary", msg = "x" })),
	}
end

return {
	ask = "Simple's card on a computer with no coding agent",
	width = 720,
	variants = {
		{ name = "As it opens", note = "Every agent; a cut row shows the list scrolls.", body = list("mockup-list", 480) },
		{ name = "Window made taller", note = "The list takes the height it is given.", body = list("mockup-list-tall", 700) },
		{ name = "After Install", note = "What the card turns into.", body = after() },
	},
}
