-- Commonplace's shell. The window shows one of three layouts over the same
-- vault, picked in View: Library (places, list, page, links), Journal
-- (today's outline and the inbox) or Workspace (tree, tabs, wiki agent).
-- The choice is kept across launches. Each layout is a mod of its own. The
-- agent chat (mods/chat) opens beside whichever is shown, with ⌘J.

local empty_state = use "empty-state"
local notice = use "notice"

local LAYOUTS = {
	{ id = "library", label = "Library Layout", shortcut = "secondary-alt-1" },
	{ id = "journal", label = "Journal Layout", shortcut = "secondary-alt-2" },
	{ id = "workspace", label = "Workspace Layout", shortcut = "secondary-alt-3" },
}

local function view_menu(): { any }
	local items: { any } = {}
	for _, layout in LAYOUTS do
		table.insert(items, {
			label = layout.label,
			msg = { layout = layout.id },
			shortcut = layout.shortcut,
			-- Ticked while it is the layout shown.
			checked = { layout = layout.id },
		})
	end
	table.insert(items, "-")
	table.insert(items, { label = "Agent Chat", msg = "chat", shortcut = "secondary-j", checked = { chat = true } })
	return items
end

local MENUS: { { title: string, items: { any } } } = {
	{ title = "File", items = {
		{ label = "New Note", msg = "new", to = "library", shortcut = "secondary-n" },
		"-",
		{ label = "Choose Vault Folder…", msg = "choose-vault" },
		"-",
		{ label = "Import from Notes.app…", msg = "import", to = "library" },
		{ label = "Import from Notes.app with Its Markdown Export…", msg = "import-export", to = "library" },
	} },
	{ title = "View", items = view_menu() },
	{ title = "Window", items = {
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
}

-- `problem`: why the folder last chosen is not the vault.
type State = { layout: string, chat: boolean, problem: string? }

local CHAT_WIDTH = 380

-- Tells the layout shown how much of the window the chat takes, so it can
-- fold columns rather than squeeze its editor.
local function beside(state: State): { any }
	return { { to = state.layout, msg = { beside = if state.chat then CHAT_WIDTH else 0 } } }
end

local function known(id: any): boolean
	for _, layout in LAYOUTS do
		if layout.id == id then
			return true
		end
	end
	return false
end

-- In place of a layout while the chosen vault can't be opened, such as when
-- its folder is not there. It opens by itself once it can.
local function no_vault(reason: string): any
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		drag = true,
		empty_state {
			icon = "folder-x",
			title = "Your vault can't be opened",
			message = `{reason}. It opens by itself once it can.`,
			action = "Choose Vault Folder…",
			msg = "choose-vault",
		},
	}
end

return mod {
	window = { titlebar = "hidden", traffic_lights = { x = 18, y = 18 }, size = { width = 1320, height = 820 } },

	about = {
		version = "0.1",
		description = "A second brain: your notes, your sources and an LLM-kept wiki, as markdown files.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = MENUS,

	init = function(previous: State?): (State, { any })
		local state: State = { layout = "library", chat = false }
		if previous and known(previous.layout) then
			state = previous
			state.chat = previous.chat == true
		end
		state.problem = nil
		return state, beside(state)
	end,

	update = function(state: State, msg)
		if msg == "chat" then
			state.chat = not state.chat
			return state, beside(state)
		elseif msg == "choose-vault" then
			state.problem = nil
			return state, { { to = "app:pick", msg = { kind = "folder", prompt = "Use as Vault", reply = { picked_vault = true } } } }
		elseif msg == "dismiss" then
			state.problem = nil
			return state
		elseif type(msg) ~= "table" then
			return
		elseif msg.picked_vault then
			if msg.paths and msg.paths[1] then
				return state, { { to = "provider:notes", msg = { open_vault = msg.paths[1], id = "vault" } } }
			end
			return
		elseif msg.action == "open_vault" then
			state.problem = if msg.ok then nil else msg.error or "it did not open"
			return state
		elseif known(msg.layout) then
			state.layout = msg.layout
			return state, beside(state)
		elseif msg.chat ~= nil then
			state.chat = msg.chat == true
			return state, beside(state)
		elseif msg.link then
			-- A note the agent named: the layout shown opens it.
			return state, { { to = state.layout, msg = msg.link } }
		end
	end,

	view = function(state: State, app)
		local missing = app.notes and app.notes.missing and (app.notes.reason or `Nothing at {app.notes.missing}`)
		return ui.column {
			grow = true,
			gap = "none",
			class = "frame",
			ui.row {
				grow = true,
				gap = "none",
				ui.column {
					grow = true,
					gap = "none",
					state.problem and ui.column {
						shrink = false,
						style = { padding = { 40, 20, 8, 20 } },
						notice { id = "vault-problem", tone = "danger", title = "Vault folder", text = state.problem, dismiss = "dismiss" },
					},
					if missing then no_vault(missing) else ui.mount(state.layout),
				},
				state.chat and ui.column { width = CHAT_WIDTH, shrink = false, ui.mount "chat" },
			},
			ui.row {
				float = { at = "bottom-right", inset = 20 },
				gap = "small",
				align = "center",
				not state.chat and ui.row {
					class = "chat-toggle",
					msg = "chat",
					tooltip = "Agent chat (⌘J)",
					align = "center",
					justify = "center",
					width = 32,
					height = 32,
					ui.icon "message-square",
				},
				ui.mount "feedback",
			},
		}
	end,
}
