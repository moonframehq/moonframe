-- What the top bar offers for the chat shown: its views' places, its versions,
-- keeping its window as an app, its star, sharing it, and what every chat has.

local account_asks = use "account-asks"
local chat_export = use "chat-export"
local chat_share = use "chat-share"
local chat_star = use "chat-star"
local icon_button = use "icon-button"
local mcp_servers = use "mcp-servers"
local simple_ideas = use "simple-ideas"
local ui_bookmark = use "ui-bookmark"
local window_places = use "window-places"

type Props = {
	app: any,
	-- The chat of this window shown, and its record.
	chat: any,
	live: any,
	-- Its window's `tab`, once written, and where its views go.
	shown: any,
	written: boolean,
	place: any,
	versions: any,
	working: boolean?,
	title: string?,
	history: boolean,
	chats: { any },
	taken: number,
	room: number,
	apps: any,
}

-- Keeps the chat's window in the activity bar, or takes it off.
local function pin(props: Props): any
	local chat = props.chat
	if not chat or not props.written or props.history then
		return false
	end
	local name = `window-{chat.window}`
	local found = props.apps.all[name]
	local kept = found ~= nil and found.kept
	return icon_button {
		icon = "pin",
		size = "small",
		tooltip = if kept then "Remove from the activity bar" else "Keep this window in the activity bar",
		active = kept,
		msg = if kept then { drop = name } else { keep = name },
	}
end

return component {
	title = "Chat Tools",
	category = "Simple",
	icon = "ellipsis",
	description = "The top bar's buttons for the chat shown.",
	when = "Simple's shell only.",
	props = {
		["app"] = "the shell's `app`",
		["chat"] = "this window's chat, once started",
		["apps"] = "what `simple-apps` returned",
	},
	example = {},

	build = function(props: Props): any
		local app = props.app
		if not app then
			return ui.row {}
		end
		local chat, shown, written = props.chat, props.shown, props.written
		local history, title = props.history, props.title or ""
		local mac = app.window.platform == "macos"
		return ui.row {
			shrink = false,
			align = "center",
			window_places { id = "places", chat = chat and chat.chat, mod = if shown and written and chat then `window-{chat.window}` else nil, title = shown and shown.title, place = props.place, taken = props.taken, room = props.room, width = app.window.width, hidden = history },
			chat and props.versions and ui_bookmark { id = `versions-{chat.n}`, hidden = history, chat = chat.chat, title = title, mod = `window-{chat.window}`, version = props.versions, busy = props.working, icon = shown and shown.icon },
			pin(props),
			props.live and not history and chat_star { chat = props.live.id, on = props.live.favorite },
			simple_ideas { id = "ideas", app = app, found = "ideas", topics = props.chats },
			-- Drawn in Earlier Chats too, to hear an agent open them from there.
			chat and chat_share { id = `share-{chat.n}`, hidden = history, chat = chat.chat, title = title, mod = if written then `window-{chat.window}` else nil, mac = mac },
			chat and chat_export { id = `export-{chat.n}`, hidden = history, chat = chat.chat, title = title, mac = mac },
			app.accounts and account_asks { accounts = app.accounts, chats = props.chats, live = (app.chat and app.chat.chats) or {} },
			mcp_servers { id = "tools", mcp = app.mcp },
		}
	end,
}
