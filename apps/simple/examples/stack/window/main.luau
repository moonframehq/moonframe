local STEP = 2
local chips = use "chips"
local code_view = use "code-view"
local segmented = use "segmented"
local system_map = use "system-map"

-- What Simple itself is made of. Each `path` is a file of the repository and
-- each `code` is lines of it, which a test holds them to
-- (crates/moonframe-core/src/tests/simple_stack.rs).
local PARTS = {
	["shell"] = { title = "Shell", detail = "Window and chats", icon = "layout-grid", about = "Lays out the window and holds the chats. It is Luau, as everything you see is.", path = "apps/simple/main.luau", code = [[
	-- It may start agents (providers/chat), and the windows they write may
	-- not: those can't message it or its chat.
	guarded = true,]] },
	["agent-chat"] = { title = "Message box", detail = "And what was said", icon = "message-square", about = "Draws a conversation and takes what you type. It sends that on, and runs nothing itself.", path = "app/components/agent-chat.luau", code = [[
-- A message for the chat provider (or, in a demo, the mod).
local function tell(props: Props, msg: any): any
	return { to = props.to or "provider:chat", msg = msg }
end]] },
	["window"] = { title = "A chat's window", detail = "This one, for example", icon = "sparkles", about = "What the agent writes: one file for each chat, drawn again as it is saved.", path = "apps/simple/examples/stack/window/main.luau", code = [[
local chips = use "chips"
local code_view = use "code-view"
local segmented = use "segmented"
local system_map = use "system-map"]] },
	["system-map"] = { title = "Components", detail = "This map is one", icon = "component", about = "Ready-made parts for any window: maps, tables, calendars, editors.", path = "app/components/system-map.luau", code = [[
-- The least zoom at which a card reads well.
local READ = 0.62]] },

	["moonframe-chat"] = { title = "Chat", detail = "Runs chats, keeps them", icon = "package", about = "Starts each chat's agent, hears what it does, and keeps what was said.", path = "crates/moonframe-chat/src/history/db.rs", code = [[
CREATE TABLE messages (
    chat INTEGER NOT NULL REFERENCES chats (n) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    user INTEGER NOT NULL,]] },
	["moonframe-scheduler"] = { title = "Schedules", detail = "Wakes a chat on time", icon = "package", about = "Keeps time and queues work, also while Simple is closed.", path = "crates/moonframe-scheduler/src/lib.rs", code = [[
//! One durable, user-owned scheduler. Only the store thread touches SQLite.]] },
	["moonframe-memories"] = { title = "Memories", detail = "What to remember", icon = "package", about = "What you and your agents asked to remember, for all your Moonframe apps.", path = "crates/moonframe-memories/src/lib.rs", code = [[
//! What the user pins goes before the first prompt of each new chat
//! ([`words`], which the `chat` provider asks for).]] },
	["moonframe-feeds"] = { title = "Feeds", detail = "News and blogs", icon = "package", about = "Fetches the feeds you follow, once for every chat.", path = "crates/moonframe-feeds/src/lib.rs", code = [[
//! The `feeds` native provider: the RSS, Atom and JSON feeds the user
//! follows, for `use "feed-reader"` or a reader of an app's own.]] },
	["places"] = { title = "Places", detail = "Photos for a trip", icon = "plug", about = "Looks up photos and a few words about a place. It is sandboxed: it reaches two sites and no more.", path = "examples/plugins/trip-map/providers/places/provider.toml", code = [=[
[http]
hosts = ["*.wikimedia.org", "en.wikipedia.org"]]=] },

	["moonframe-core"] = { title = "Core", detail = "Runs the Luau", icon = "package", about = "Runs each module on its own in a sandbox, and reads a file again when it changes.", path = "crates/moonframe-core/src/vm.rs", code = [[
//! The sandboxed Luau state each module runs in: `moonkit-luau`'s, with only
//! the safe standard libraries, a memory limit, and an instruction budget per]] },
	["moonframe-providers"] = { title = "Providers", detail = "Runs what is behind", icon = "package", about = "Runs the parts that reach files, the network or other programs, away from the window.", path = "crates/moonframe-providers/src/wasm.rs", code = [[
//! Wasm providers: prebuilt or built with Cargo, then run with wasmtime in
//! a sandbox with no files, network, or environment, one memory cap for the]] },
	["moonframe"] = { title = "App", detail = "Windows and drawing", icon = "package", about = "The window itself. It turns what the Luau says into what you see.", path = "crates/moonframe/src/lib.rs", code = [[
//! Moonframe: a window whose whole layout comes from Luau modules, the
//! app's own folder with the user's over it, reloaded as they change.]] },

	["gpui"] = { title = "GPUI", detail = "Draws each frame", icon = "box", about = "The Rust library that draws, on the graphics chip." },
	["luau"] = { title = "Luau", detail = "The language of the UI", icon = "box", about = "A small, fast language made for sandboxes. Rust runs it with mlua." },
	["sqlite"] = { title = "SQLite", detail = "Chats, feeds, memories", store = true, about = "One file each for chats, feeds and memories, on your computer." },
	["wasmtime"] = { title = "Wasmtime", detail = "Sandboxes providers", icon = "box", about = "Runs providers built to WebAssembly, such as Places." },
	["acp"] = { title = "sheprd-acp", detail = "Runs one chat's agent", icon = "terminal", about = "A program of its own for each chat, so a chat goes on when Simple closes.", path = "crates/moonframe-chat/src/program.rs", code = [[
/// The program's file names, newest first: Sheprd still bundles it under
/// its old name too, and older installs have only that.
pub(crate) const PROGRAMS: &[&str] = &["sheprd-acp", "herdr-acp"];]] },
	["agent"] = { title = "Your agent", detail = "Claude Code, Codex…", icon = "sparkles", about = "The agent you already have, with your own account." },

	["agents"] = { title = "Agents", detail = "A map of sessions", icon = "layout-grid", about = "Every agent session of the last days, and who started whom.", path = "examples/plugins/agents/mods/agents/main.luau", code = [[
-- Every agent session over the last days, on this computer and the others
-- Sheprd knows, as a map: who worked, on what, and who started whom.]] },
	["schedules"] = { title = "Schedules", detail = "Review and run", icon = "layout-grid", about = "Where you approve a schedule before it runs.", path = "examples/plugins/schedules/mods/schedules/main.luau", code = [[
-- Only this guarded activity sends decisions to the native chat provider.
-- Approval always names an immutable daemon review and the identity on screen.]] },
	["project-editor"] = { title = "Project editor", detail = "Files and changes", icon = "layout-grid", about = "The files of a project, to read and edit.", path = "examples/plugins/project-editor/mods/project-editor/main.luau" },
	["settings-connections"] = { title = "Settings", detail = "What it can connect to", icon = "layout-grid", about = "Each page of Settings is a small module of its own. This is the one for what it can connect to.", path = "apps/simple/mods/settings-connections/main.luau" },
	["simple-chat"] = { title = "Simple chat", detail = "What an agent is told", icon = "component", about = "One chat, and the brief that tells its agent how to build a window.", path = "apps/simple/components/simple-chat.luau" },
	["chats-window"] = { title = "Chats window", detail = "Every chat, to search", icon = "component", about = "A table of every chat you had, here and in other apps.", path = "examples/plugins/past-chats/components/chats-window.luau", code = [[
-- Every chat the user had with an agent: Simple's, and those of the apps on
-- this computer that keep theirs (Claude Code, Codex and others), read where]] },
	["trip-map"] = { title = "Trip map", detail = "Stops on a real map", icon = "component", about = "A trip with its stops, the road between them and a card for each.", path = "examples/plugins/trip-map/components/trip-map.luau", code = [[
-- A trip over the whole space: the stops on a street map joined by road, and
-- a list of them with the real driving time of each leg, as the map finds it.]] },
	["mcp-servers"] = { title = "MCP servers", detail = "Your tools", icon = "component", about = "The list of MCP servers every chat gets.", path = "apps/simple/components/mcp-servers.luau" },
	["connection-catalogue"] = { title = "Connection catalogue", detail = "What to connect", icon = "component", about = "What Simple can connect to, to search and add.", path = "apps/simple/components/connection-catalogue.luau" },
	["place-card"] = { title = "Place card", detail = "Photos of a stop", icon = "component", about = "Photos, words and what to know about one stop.", path = "examples/plugins/trip-map/components/place-card.luau" },
	["chat"] = { title = "chat", detail = "Conversations", icon = "plug", about = "Its settings say who may start an agent: only the shell.", path = "apps/simple/providers/chat/provider.toml", code = [=[
# Only the shell may start agents. It is `guarded` (main.luau): a window an
# agent wrote can neither start one nor have the shell's chat do it.
starters = ["shell"]]=] },
	["past"] = { title = "past", detail = "Chats in other apps", icon = "plug", about = "Reads the chats other agents keep here, and changes none.", path = "examples/plugins/past-chats/providers/past/provider.toml" },
	["runs"] = { title = "runs", detail = "When agents worked", icon = "plug", about = "Reads when each session worked, only while the map is on screen.", path = "examples/plugins/agents/providers/runs/provider.toml" },
	["location"] = { title = "location", detail = "Where this Mac is", icon = "plug", about = "Asks macOS for one position when you click. Nothing is followed or kept.", path = "examples/plugins/location/providers/location/provider.toml" },
	["mcp"] = { title = "mcp", detail = "Your MCP servers", icon = "plug", about = "Lists your servers. Only the shell and Settings may change them.", path = "apps/simple/providers/mcp/provider.toml" },
	["projects"] = { title = "projects", detail = "Folders with Git", icon = "plug", about = "Reads your projects. Only the editor may save a file.", path = "apps/simple/providers/projects/provider.toml" },

	["moonframe-chat-view"] = { title = "chat-view", detail = "What a chat draws", icon = "package", about = "Turns what an agent did into rows to draw.", path = "crates/moonframe-chat-view/src/lib.rs", code = [[
//! What a chat view draws, prepared from herdr's chat [`Transcript`]: no
//! GUI, no framework, only data a view walks top to bottom.]] },
	["moonframe-packages"] = { title = "packages", detail = "Apps and plugins", icon = "package", about = "Installs and updates apps and plugins, with no window.", path = "crates/moonframe-packages/src/lib.rs", code = [[
//! What Moonframe does without a window: installs, links and updates
//! packages (`moonframe mod`), finds the app's folders and profiles, checks]] },
	["moonframe-past"] = { title = "past", detail = "Chats in other apps", icon = "package", about = "Reads what other agents keep on this computer.", path = "crates/moonframe-past/src/lib.rs" },
	["moonframe-runs"] = { title = "runs", detail = "When agents worked", icon = "package", about = "Reads the logs of your agents for the map of sessions.", path = "crates/moonframe-runs/src/lib.rs" },
	["moonframe-sync"] = { title = "sync", detail = "Documents that merge", icon = "package", about = "Lets several people change one document at once.", path = "crates/moonframe-sync/src/lib.rs", code = [[
//! A [`Document`] is a CRDT (Loro): each participant keeps a copy, edits it
//! at once, and copies that have seen the same changes hold the same value,]] },
	["commonplace"] = { title = "Commonplace", detail = "Your notes", icon = "puzzle", about = "A plugin with your notes.", path = "examples/plugins/commonplace/moonframe.toml" },
	["checklist"] = { title = "Checklist", detail = "Things to do", icon = "puzzle", about = "A plugin with a list to tick.", path = "examples/plugins/checklist/moonframe.toml" },
	["usage"] = { title = "Usage", detail = "What agents used", icon = "puzzle", about = "A plugin that shows how much of your plans your agents used.", path = "examples/plugins/usage/moonframe.toml" },
	["weather"] = { title = "Weather", detail = "The next days", icon = "puzzle", about = "A plugin with the weather.", path = "examples/plugins/weather/moonframe.toml" },
}

local function place(id, title, note, column, ids)
	local items = {}
	for n, name in ids do
		local part = PARTS[name]
		items[n] = { id = name, title = part.title, detail = part.detail, icon = part.icon, store = part.store }
	end
	return { id = id, title = title, note = note, column = column, sections = { { items = items } } }
end

local VIEWS = {
	stack = {
		places = {
			place("see", "What you see", "Luau", 0, { "shell", "agent-chat", "window", "system-map" }),
			place("frame", "Moonframe", "Rust", 0, { "moonframe-core", "moonframe-providers", "moonframe" }),
			place("outside", "Programs of their own", nil, 0, { "acp", "agent" }),
			place("behind", "Behind it", "Providers", 1, { "moonframe-chat", "moonframe-scheduler", "moonframe-memories", "moonframe-feeds", "places" }),
			place("built", "Built on", "Open source", 1, { "sqlite", "wasmtime", "luau", "gpui" }),
		},
		links = {
			{ from = "shell", to = "agent-chat", kind = "main", note = "Drawn by the shell" },
			{ from = "window", to = "system-map", kind = "main", note = "Drawn by the window" },
			{ from = "agent-chat", to = "moonframe-chat", kind = "dashed", note = "Gets your message" },
			{ from = "moonframe-chat", to = "acp", kind = "dashed", note = "Started by Chat" },
			{ from = "acp", to = "agent", kind = "dashed", note = "Runs in it" },
			{ from = "agent", to = "window", kind = "main", note = "Written by the agent" },
			{ from = "window", to = "moonframe-core", note = "Read again as it is saved" },
			{ from = "moonframe-core", to = "luau", note = "Runs the UI" },
			{ from = "moonframe", to = "gpui", note = "Draws the window" },
			{ from = "moonframe-providers", to = "wasmtime", note = "Runs the sandboxed ones" },
			{ from = "moonframe-chat", to = "moonframe-scheduler", note = "Asked by Chat" },
			{ from = "moonframe-chat", to = "sqlite", note = "Keeps what was said" },
			{ from = "moonframe-memories", to = "sqlite", note = "Keeps memories" },
			{ from = "moonframe-feeds", to = "sqlite", note = "Keeps articles" },
		},
		legend = { main = "Draws or writes", line = "Uses", dashed = "Messages" },
	},
	modules = {
		places = {
			place("screens", "Screens", "Modules", 0, { "shell", "agents", "schedules", "project-editor", "settings-connections" }),
			place("providers", "Providers", "What they may ask", 0, { "chat", "past", "runs", "projects", "mcp", "location" }),
			place("parts", "Parts", "Components", 1, { "simple-chat", "chats-window", "trip-map", "place-card", "connection-catalogue", "mcp-servers", "agent-chat" }),
		},
		links = {
			{ from = "settings-connections", to = "connection-catalogue", kind = "main", note = "Drawn in Settings" },
			{ from = "simple-chat", to = "agent-chat", kind = "main", note = "Drawn by Simple chat" },
			{ from = "trip-map", to = "place-card", kind = "main", note = "Drawn by the map" },
			{ from = "shell", to = "chat", note = "Asked by the shell" },
			{ from = "agents", to = "runs", note = "Asked by Agents" },
			{ from = "agents", to = "past", note = "Carries a session on" },
			{ from = "schedules", to = "chat", note = "Asked by Schedules" },
			{ from = "project-editor", to = "projects", note = "Asked by the editor" },
			{ from = "chats-window", to = "chat", note = "Asked by the table" },
			{ from = "chats-window", to = "past", note = "Asked by the table" },
			{ from = "trip-map", to = "location", note = "Asked on a click" },
			{ from = "connection-catalogue", to = "mcp", note = "Asked as you add one" },
			{ from = "mcp-servers", to = "mcp", note = "Asked by the list" },
		},
		legend = { main = "Draws", line = "Asks" },
	},
	packages = {
		places = {
			place("plugins", "Plugins it comes with", "Luau", 0, { "commonplace", "checklist", "usage", "weather" }),
			place("frame", "Moonframe", "Rust", 0, { "moonframe-core", "moonframe-providers" }),
			place("crates", "Behind the screens", "Rust crates", 1, { "moonframe-chat", "moonframe-chat-view", "moonframe-scheduler", "moonframe-packages", "moonframe-memories", "moonframe-feeds", "moonframe-past", "moonframe-runs", "moonframe-sync" }),
		},
		links = {
			{ from = "moonframe-chat", to = "moonframe-chat-view" },
			{ from = "moonframe-chat", to = "moonframe-scheduler" },
			{ from = "moonframe-chat", to = "moonframe-packages" },
			{ from = "moonframe-memories", to = "moonframe-packages" },
			{ from = "moonframe-feeds", to = "moonframe-packages" },
			{ from = "moonframe-sync", to = "moonframe-packages" },
			{ from = "moonframe-runs", to = "moonframe-past" },
			{ from = "moonframe-providers", to = "moonframe-core" },
			{ from = "moonframe-chat", to = "moonframe-providers" },
		},
		legend = { line = "Needs" },
	},
}
local LOOPS = {
	{ id = "message", label = "Sending a message", items = { "agent-chat", "moonframe-chat", "acp", "agent", "window", "moonframe-core" } },
	{ id = "kept", label = "What is kept", items = { "moonframe-chat", "moonframe-memories", "moonframe-feeds", "sqlite" } },
}
-- The chat says the same, by number.
local NOTES = {
	{ id = "agent-chat", text = "Takes your message and passes it on." },
	{ id = "moonframe-chat", text = "Keeps it, and hands it to the chat's program." },
	{ id = "acp", text = "Goes on when Simple closes." },
	{ id = "agent", text = "Answers, and writes the window's file." },
	{ id = "moonframe-core", text = "Reads the saved file and draws it." },
}

local function about(part)
	return ui.row { class = "stack-about", height = 176, shrink = false, gap = "none", align = "stretch",
		ui.column { class = "stack-words", width = 268, shrink = false, scroll = true,
			ui.text { part.title, weight = "semibold", size = "large" },
			ui.text { part.about, tone = "muted", wrap = true },
		},
		ui.column { grow = true, width = 0, gap = "none",
			if part.code
				then code_view { id = "code", path = part.path, text = part.code, numbers = false, grow = true }
				else ui.column { class = "stack-words", ui.text { part.path or "A library, or a program of its own", tone = "muted", size = "small" } },
		},
	}
end

return mod {
	tab = { title = "Simple's stack", icon = "waypoints", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".stack-bar"] = { padding = { 12, 16 }, gap = 12, border = "bottom", border_color = "border" },
		[".stack-about"] = { border = "top", border_color = "border" },
		[".stack-words"] = { padding = 16, gap = 6 },
		[".code-view-line"] = { padding = { 0, 14 } },
	},
	init = function(previous)
		local state = previous or { picked = if STEP == 2 then "message" else nil }
		state.view = if VIEWS[state.view] then state.view else "stack"
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.view then
			state.view, state.picked = msg.view, nil
		elseif msg.pick then
			state.picked = if state.picked == msg.pick then nil else msg.pick
		end
	end,
	view = function(state, _, props)
		local view = VIEWS[state.view]
		local stack = state.view == "stack"
		local part = PARTS[state.picked]
		return ui.column { grow = true, gap = "none",
			ui.row { class = "stack-bar", shrink = false, align = "center", wrap = true,
				segmented { small = true, event = "view", selected = state.view, options = { { id = "stack", label = "Stack" }, { id = "modules", label = "Modules" }, { id = "packages", label = "Packages" } } },
				stack and chips { chips = LOOPS, selected = { state.picked }, event = "pick" },
			},
			system_map {
				id = `map-{state.view}`, places = view.places, links = view.links, legend = view.legend, columns = 2,
				loops = if stack then LOOPS else nil, selected = state.picked, event = "pick",
				notes = if STEP == 2 and stack and state.picked == "message" then NOTES else nil,
				open_notes = props and props.alone,
			},
			part and about(part),
		}
	end,
}
