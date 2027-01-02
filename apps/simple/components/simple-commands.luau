-- What Simple's menus offer, and what a chat's agent can do for the user
-- besides its own window (the brief in components/simple-chat says how). How
-- much an agent may do unasked, and the answers to its questions, are not
-- here: those stay the user's. It returns both and draws nothing.

local MENUS: { { title: string, items: { any } } } = {
	{ title = "File", items = {
		{ label = "New Chat", msg = "new", shortcut = "secondary-n" },
		{ label = "New Window", command = "new-window", shortcut = "secondary-shift-n" },
		{ label = "Open a Copy…", msg = "open-copy", shortcut = "secondary-o" },
		{ label = "Save as Workflow…", msg = "save-workflow" },
		{ label = "Send a Copy…", msg = "send-copy" },
	} },
	{ title = "View", items = {
		{ label = "Back", msg = { trail = -1 }, shortcut = "secondary-[", region = "header-start" },
		{ label = "Forward", msg = { trail = 1 }, shortcut = "secondary-]", region = "header-start" },
		{ label = "Command Palette…", msg = "palette", shortcut = "secondary-k" },
		-- The header has their icons: only the keys are kept.
		{ label = "Earlier Chats", msg = "history", shortcut = "secondary-y", hidden = true },
		{ label = "Saved UIs", msg = "show-saved", shortcut = "secondary-shift-y", hidden = true },
		{ label = "Apps", msg = "apps" },
		{ label = "Workflows", msg = "workflows" },
		{ label = "Agents", msg = { activity = "agents" }, mod = "agents" },
		{ label = "Schedules", msg = { activity = "schedules" }, mod = "schedules" },
		{ label = "Mute Agent Popups", msg = "mute-popups", checked = { mute_popups = true } },
		{ label = "Show Only the Chat", msg = "alone", shortcut = "secondary-\\", checked = { alone = true } },
		{ label = "Switch to My Usual Navigation and Back", msg = "usual-navigation" },
	} },
	{ title = "Window", items = {
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
}

-- Only what cannot be taken back asks the user (`asks`): what deletes for good,
-- lets something new into every chat, or may cost more with each message. The rest is done as the agent runs it.
local COMMANDS: { AgentCommand } = {
	{ name = "new_chat", about = "Show a new, empty chat. This one goes on in the list.", msg = "new" },
	{ name = "show_chat", about = "Show another chat.", msg = "show-chat", value = "a chat's `id` in `chats`" },
	{ name = "show_chats", about = "Show the list of earlier chats.", msg = "show-chats" },
	{ name = "show_app", about = "Open an existing activity without starting a chat or changing its settings.", msg = "show-app", value = "an `id` in `apps`" },
	{ name = "hide_window", about = "Show only the chat, without its window.", msg = "hide-window" },
	{ name = "show_window", about = "Show the chat's window beside it again.", msg = "show-window" },
	{ name = "open_in_window", about = "Move one of this chat's views out to a window of its own, as it is, or raise that window.", msg = "place-window", value = "a view's `id` in `views`" },
	{ name = "put_beside", about = "Put a view that is in a window of its own, or hidden, back beside the chat.", msg = "place-beside", value = "a view's `id` in `views`" },
	{ name = "make_room", about = "Make the app's window larger, if it is smaller than a chat's window needs.", msg = "make-room" },
	{ name = "send_copy", about = "Open the panel where the user makes a copy of the chat shown, a file someone else opens in their own Simple.", msg = "send-copy" },
	{ name = "show_accounts", about = "Open the panel where the user signs in to services, such as their mail.", msg = "show-accounts" },
	{ name = "show_saved_uis", about = "Show the UIs the user saved from their chats.", msg = "show-saved" },
	{ name = "save_ui", about = "Save the window of the chat shown, as it is now, as a UI to start other chats from.", msg = "save-ui", value = "a short name for it" },
	{ name = "use_version", about = "Put the window of the chat shown back to an earlier version. What it is now stays as a version.", msg = "use-version", value = "an `id` in `versions`" },
	{ name = "open_saved_ui", about = "Show a new chat with a saved UI beside it.", msg = "open-saved", value = "an `id` in `saved_uis`" },
	{ name = "open_simple_with", about = "Pick what Simple shows when it opens.", msg = { start_with = true }, value = "last (where they left off), new (a new chat), home (the dashboard), or an `id` in `saved_uis` (custom home)" },
	{ name = "export_debug", about = "Open the panel where the user exports the chat shown for debugging: a zip with all in it, to find what went wrong. Simple cannot open it again.", msg = "export-debug" },
	{ name = "delete_chat", about = "End a chat and take it off the list, for good.", msg = "delete-chat", value = "a chat's `id` in `chats`", asks = true },
	{ name = "add_favorite", about = "Mark a chat as a favorite, offered with each new chat and never dropped for being old.", msg = "add-favorite", value = "a chat's `id` in `chats`" },
	{ name = "remove_favorite", about = "Make a chat no longer a favorite.", msg = "remove-favorite", value = "a chat's `id` in `chats`" },
	{ name = "move_chat", about = "Put a chat in one of the user's folders, or in none.", msg = "move-chat", value = "a chat's `id` in `chats`, a space, and a folder's `id` in `folders`, or `none`" },
	{ name = "new_folder", about = "Make a folder for chats, in Earlier Chats.", msg = "new-folder", value = "its name, one or two words" },
	{ name = "set_model", about = "Change the model a chat runs on. Only when the user asks for it.", msg = "set-model", value = "a chat's `id`, a space, and a choice's `id` in `model.choices`", asks = true },
	{ name = "set_effort", about = "Change how hard a chat's model thinks. Only when the user asks for it.", msg = "set-effort", value = "a chat's `id`, a space, and a choice's `id` in `effort.choices`", asks = true },
	{ name = "keep_app", about = "Keep a window as an app in the activity bar, on the left of the app's window. Only when the user asks for it.", msg = "keep-app", value = "a chat's `window` in `chats`, such as window-3, or an app's `id` in `apps`" },
	{ name = "remove_app", about = "Take an app off the activity bar. Its files stay. Only when the user asks for it.", msg = "remove-app", value = "an app's `id` in `apps`" },
	{ name = "set_navigation", about = "Make a navigation the user's own everywhere: what shows on the left in every chat. For this chat alone, set `navigation` in its window's `props` instead. Only when the user asks for it.", msg = "set-navigation", value = "an `id` in `navigation.styles`, or a chat's `window` that draws its own, such as window-3" },
	{ name = "set_layout", about = "Make a layout the user's own everywhere: how the chats they have open show together. For this chat alone, set `layout` in its window's `props` instead. Only when the user asks for it.", msg = "set-layout", value = "an `id` in `layout.styles`" },
	{ name = "show_tools", about = "Open the panel of the user's MCP servers under the message box, to sign in or turn one on or off for the chat shown, or, on Home, the page of Settings that lists them. Not for a chat on another computer, which has its own.", msg = "show-tools" },
	{ name = "add_mcp_server", about = "Add an MCP server that every chat gets from now on (chats started before may need starting again). Never one the user did not ask for.", msg = "add-mcp", value = "a preset's `id` in `mcp.presets`, or the server's https URL. Not one with `user_adds_in_settings`: tell them to add it in Settings, Connections", asks = true },
}

return component {
	title = "Simple Commands",
	category = "Simple",
	icon = "terminal",
	description = "Simple's menus, and what a chat's agent may run.",
	when = "Simple's shell only.",
	props = {
		["data"] = "the shell passes true; a preview draws an empty row",
	},
	example = {},

	build = function(props: { data: boolean? }): any
		if not props.data then
			return ui.row {}
		end
		return { menus = MENUS, commands = COMMANDS }
	end,
}
