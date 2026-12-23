-- The bar over a chat, or over Earlier Chats: what shows, and the buttons
-- that act on it.

local chat_export = use "chat-export"
local chat_share = use "chat-share"
local history_button = use "history-button"
local icon_button = use "icon-button"
local mcp_servers = use "mcp-servers"
local simple_ideas = use "simple-ideas"

type Props = {
	app: any,
	left: any,
	title: string?,
	joined: boolean?,
	hidden: boolean?,
	star: { id: string, on: boolean }?,
	chat: { n: number, id: string, title: string, mod: string? }?,
	listed: boolean?,
	topics: { any }?,
	panel: { width: number, lit: boolean }?,
}

return component {
	title = "Simple Bar",
	category = "Simple",
	icon = "panel-top",
	description = "The title of what shows, and the buttons for its window, sharing, tools, Earlier Chats, a new chat and the panel.",
	when = "Simple's shell only: it hears `alone`, `history`, `new`, `{ favorite = id, on }`, `{ panel = true, width }` and what the buttons' own panels send.",
	props = {
		["app"] = "the shell's `app`",
		["left"] = "what comes before the title: room for the window's buttons, the sidebar's",
		["title"] = "the chat's, or the list's",
		["joined"] = "a window shows beside the chat: a line under the bar",
		["hidden"] = "the chat's window is there and hidden",
		["star"] = "the chat to mark as a favorite, and whether it is one",
		["chat"] = "the chat shown, to send a copy of or export",
		["listed"] = "Earlier Chats shows",
		["topics"] = "the user's chats, for new ideas",
		["panel"] = "the panel on the right is closed: how wide the window has to be for it, and whether an agent's tabs are in it",
	},
	example = { app = { window = {} }, title = "Three days in Lisbon" },

	build = function(props: Props)
		local app, chat, star, panel = props.app or {}, props.chat, props.star, props.panel
		local service = app.chat
		local history = service and service.history
		local mac = app.window ~= nil and app.window.platform == "macos"
		return ui.row {
			class = "simple-bar",
			state = if props.joined then "joined" else nil,
			drag = true,
			height = 40,
			shrink = false,
			align = "center",
			props.left,
			ui.spacer(),
			props.title and ui.text { props.title, size = "small", tone = "muted", truncate = true },
			ui.spacer(),
			props.hidden and icon_button { icon = "app-window", size = "small", tooltip = "Show the window again (⌘\\)", msg = "alone" },
			star and icon_button {
				icon = "star",
				size = "small",
				tooltip = if star.on then "Remove from favorites" else "Add to favorites",
				active = star.on,
				msg = { favorite = star.id, on = not star.on },
			},
			simple_ideas { id = "ideas", app = app, found = "ideas", topics = props.topics or {} },
			-- Drawn in Earlier Chats too, to hear an agent open them from there.
			chat and chat_share { id = `share-{chat.n}`, hidden = props.listed, chat = chat.id, title = chat.title, mod = chat.mod, mac = mac },
			chat and chat_export { id = `export-{chat.n}`, hidden = props.listed, chat = chat.id, title = chat.title, mac = mac },
			mcp_servers { id = "tools", mcp = app.mcp },
			history_button { open = props.listed, unread = history and history.unread, examples = service and service.examples },
			icon_button { icon = "square-pen", size = "small", tooltip = "New chat (⌘N)", msg = "new" },
			panel and icon_button {
				icon = "panel-right",
				size = "small",
				tooltip = "Show the panel",
				active = panel.lit,
				msg = { panel = true, width = panel.width },
			},
		}
	end,
}
