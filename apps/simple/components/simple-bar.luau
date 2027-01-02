-- The bar over a chat, or over Earlier Chats: what shows, and the buttons
-- that act on it.

local account_asks = use "account-asks"
local app_pin = use "app-pin"
local chat_export = use "chat-export"
local chat_share = use "chat-share"
local favorite_pills = use "favorite-pills"
local header_plugins = use "header-plugins"
local history_button = use "history-button"
local icon_button = use "icon-button"
local layout_button = use "layout-button"
local record_button = use "record-button"
local shared_note = use "shared-note"
local simple_trail = use "simple-trail"
local tabs = use "tabs"
local ui_bookmark = use "ui-bookmark"
local update_button = use "update-button"
local window_places = use "window-places"

-- The plugins that come with Simple and have an icon from the start.
local PINNED = { ["agent-inbox"] = true, memories = true }
-- What the buttons take of the bar beside the open chats, or the title.
local BUTTONS = 540

type Props = {
	app: any,
	width: number,
	left: any,
	-- A saved UI opened from an app (components/app-go): the way back to it.
	back: any?,
	-- What components/simple-trail told, which leads back instead.
	trail: any?,
	home: boolean?,
	custom: string?,
	favorites: { any }?,
	title: string?,
	joined: boolean?,
	hidden: boolean?,
	places: any,
	star: { id: string, on: boolean }?,
	chat: { n: number, id: string, title: string, mod: string?, kept: boolean? }?,
	versions: { version: any, busy: boolean, icon: string? }?,
	listed: boolean?,
	apps: boolean?,
	topics: { any }?,
	muted: string?,
	panel: { open: boolean, width: number, lit: boolean }?,
	-- What components/simple-layout returned.
	layout: any?,
}

-- Takes no place until `shown`, then pops in. The seat is drawn before, so
-- that the first time animates; a new `key` draws what already shows at once.
-- The children stay while hidden, to hear what is sent to them.
local function popping(key: string, shown: any, ...: any): Element
	return ui.row {
		key = key,
		-- At the right, where a panel opened from here still shows well.
		float = if shown then nil else "top-right",
		gap = "none",
		shrink = false,
		ui.row { key = "seat", width = 0, shrink = false },
		ui.row {
			key = if shown then "shown" else "held",
			class = if shown then "bar-pop" else nil,
			gap = "none",
			shrink = false,
			align = "center",
			...,
		},
	}
end

-- Nothing until there is a schedule, or one to review or read.
local function schedules_button(schedules: any): Element
	local pending = (schedules.pending or 0) > 0
	local notify = pending or schedules.unread or schedules.attention
	local shown = (schedules.count or 0) > 0 or notify
	return popping("schedules", shown, shown and icon_button {
		icon = "calendar-clock",
		asks = false,
		size = "small",
		tooltip = if pending then "Review schedules" elseif schedules.unread then "New scheduled results" else "Schedules",
		msg = { activity = "schedules" },
	}, notify and ui.row { class = "schedules-dot", width = 8, height = 8, float = { top = 2, right = 2 } })
end

-- A live link can start before the first answer. A favorite needs a reply,
-- and a copy needs a reply or a failure.
local function progress(service: any, id: string): (boolean, boolean, boolean, boolean, boolean)
	for _, record in (service and service.chats) or {} do
		if record.id ~= id then
			continue
		end
		local view = record.view
		-- Not from `view.rows`, which drops the older ones of a long chat.
		-- The first turn may write between its tools: wait for it to end.
		-- An ended chat off screen has only its `reply` to say it was answered.
		local replied = view ~= nil and (view.answered == true or view.reply ~= nil)
		local kept = replied and (record.status ~= "live" or view.status ~= "working" or view.ended == true)
		local failed = record.status == "failed"
			or record.status == "ended"
			or (view ~= nil and (view.status == "failed" or view.status == "exited"))
		-- False there: a link can be made once waiting prompts are gone.
		local link = if type(service.live_links) == "table" then service.live_links[id] else nil
		local automated = (view ~= nil and (view.auto_accept == true or (view.mode ~= nil and view.mode.free == true)))
			or (type(service.auto) == "table" and service.auto[id] ~= nil)
		return kept, kept or failed or (view ~= nil and view.ended == true), link == true, link == false, automated
	end
	return false, false, false, false, false
end

-- The open chats by name, while a layout shows them together. Each is as wide
-- as leaves the buttons their room.
local function open_chats(sheets: { any }, width: number): Element
	local list: { any } = {}
	local selected: string? = nil
	for _, sheet in sheets do
		local id = tostring(sheet.n)
		selected = if sheet.current then id else selected
		table.insert(list, {
			id = id, label = sheet.title, icon = sheet.icon, tooltip = sheet.title,
			status = if sheet.waiting then "blocked" elseif sheet.busy then "working" else nil,
			closable = sheet.chat ~= nil, msg = { sheet = sheet.n },
		})
	end
	local each = math.clamp(math.floor((width - BUTTONS) / #sheets), 56, 180)
	return ui.row { key = "open-chats", class = "open-chats", align = "center", tabs { tabs = list, selected = selected, close = "shut", width = each, in_bar = true } }
end

return component {
	title = "Simple Bar",
	category = "Simple",
	icon = "panel-top",
	description = "The title of what shows, and the buttons for its window, sharing, tools, Earlier Chats, a new chat and the panel.",
	when = "Simple's shell only: it hears `alone`, `history`, `learn-myself`, `new`, `{ panel = true, width }`, `{ panel = false }` and what the buttons' own panels send.",
	props = {
		["app"] = "the shell's `app`",
		["width"] = "its own, in pixels: what the title and the open chats may take of it",
		["home"] = "Home is showing",
		["custom"] = "the saved UI filling Home, to edit beside a chat",
		["left"] = "what comes before the title: room for the window's buttons, the sidebar's",
		["trail"] = "where the user was, for the plugins at the left: those lead back in place of `back`",
		["back"] = "what showed before a saved UI opened from an app, with its `title`: a button leads back",
		["favorites"] = "the favorites offered over a new chat, one click away",
		["title"] = "the chat's",
		["joined"] = "a window shows beside the chat: or the panel: a line under the bar",
		["hidden"] = "the chat's window is there and hidden",
		["places"] = "what `window-places` draws: where the chat's views show",
		["star"] = "the chat to mark as a favorite, and whether it is one",
		["chat"] = "the chat shown, to send a copy of or export, and whether its window is kept in the activity bar",
		["versions"] = "the chat's window is kept in versions: what its title offers to go back to",
		["listed"] = "Earlier Chats shows, and names itself in place of the title",
		["apps"] = "or the Apps page, in its place",
		["muted"] = "the window of the chat shown, once the user muted its popups",
		["topics"] = "the user's chats, as who asks for an account",
		["layout"] = "which layout shows, those to pick from, and as `tabs` the open chats it shows together",
		["panel"] = "there is a panel on the right: whether it is open, how wide the window has to be for it, and whether an agent's tabs are in it",
	},
	styles = { [".schedules-dot"] = { background = "accent", radius = 4 } },
	example = { app = { window = {} }, title = "Three days in Lisbon" },

	build = function(props: Props)
		local app, chat, star, panel, versions = props.app or {}, props.chat, props.star, props.panel, props.versions
		local layout = if props.listed or props.home then nil else props.layout
		local open = layout and layout.tabs
		local bundled = app.bundled_components or {}
		local service = app.chat
		local history = service and service.history
		local unread = history and history.unread or 0
		local config = unread > 0 and app.config
		local schedules = service and service.scheduler
		local mac = app.window ~= nil and app.window.platform == "macos"
		local kept, sendable, live, waiting, automated = false, false, false, false, false
		if chat then
			kept, sendable, live, waiting, automated = progress(service, chat.id)
			sendable = sendable or live or waiting or (service and service.sharing and service.sharing.chat == chat.id) == true
		end
		-- Once there is a window to keep in the activity bar.
		local pinnable = chat ~= nil and chat.mod ~= nil and not props.listed
		-- Each with the icon of the window its agent wrote.
		local icons: { [string]: string? } = {}
		for _, kind in app.kinds or {} do
			icons[kind.kind] = kind.icon
		end
		local pills: { any } = {}
		for _, row in props.favorites or {} do
			local number = string.match(row.cwd or "", "window%-(%d+)$")
			table.insert(pills, { chat = row, title = row.title, icon = number and icons[`mod:window-{number}`] })
		end
		return ui.row {
			class = "simple-bar",
			state = if props.joined then "joined" else nil,
			drag = true,
			height = 40,
			shrink = false,
			align = "center",
			props.left,
			props.trail and simple_trail { trail = props.trail },
			props.back and props.back.title and not props.trail and ui.button { props.back.title, icon = "arrow-left", small = true, variant = "ghost", tooltip = `Back to {props.back.title}`, asks = false, msg = { go = { back = true } } },
			if props.favorites and #pills == 0
				then ui.button { "Home", icon = "house", asks = false, small = true, variant = "ghost", msg = "home" }
				else icon_button { icon = "house", asks = false, size = "small", tooltip = "Home", active = props.home, msg = "home" },
			#pills > 0 and favorite_pills { pills = pills },
			open and open_chats(open, props.width),
			ui.spacer(),
			props.listed and ui.text { if props.apps then "Apps" else "Earlier Chats", size = "small", tone = "muted" },
			chat and not props.custom and ui_bookmark {
				id = `versions-{chat.n}`,
				hidden = props.listed,
				compact = open ~= nil,
				width = math.max(90, props.width - BUTTONS),
				chat = chat.id,
				title = chat.title,
				mod = chat.mod,
				version = versions and versions.version,
				busy = versions and versions.busy,
				icon = versions and versions.icon,
				favorite = if star and (star.on or kept) then star.on else nil,
				folders = history and history.folders,
			},
			props.title and (not chat or props.custom) and not props.listed and not open and ui.text { props.title, size = "small", tone = "muted", truncate = true },
			ui.spacer(),
			-- Before the others, so that none moves as the time is told.
			app.recording and record_button { id = "record", recording = app.recording },
			popping("update", app.update ~= nil, update_button { id = "update", update = app.update }),
			props.custom and ui.button { "Edit in chat", small = true, icon = "pencil", variant = "ghost", msg = { open_ui = props.custom } },
			props.custom and icon_button { icon = "settings-2", size = "small", tooltip = "Change home", msg = "show-saved" },
			props.hidden and icon_button { icon = "eye", asks = false, size = "small", tooltip = "Show the window again (⌘\\)", msg = "alone" },
			props.places and window_places(props.places),
			props.muted and icon_button { icon = "bell-off", size = "small", tooltip = "Let this chat show popups again", msg = { unmute = props.muted } },
			chat and popping(`pin-{chat.n}`, pinnable, pinnable and app_pin { mod = chat.mod :: string, on = chat.kept }),
			service and service.shared_notes == true and shared_note { id = "live", window_height = app.window and app.window.height, groups = service.group_chat == true, alternate = service.alternate_relay == true, chat = if live and not automated and chat and not service.sharing then chat.id else nil, blocked = if live and automated and chat and not service.sharing then "Turn off Auto and automatic tool approval in this chat to forward." else nil, title = chat and chat.title },
			-- Drawn in Earlier Chats too, to hear an agent open them from there.
			-- One place for both: the export's panel has no button of its own.
			chat and popping(
				`sharing-{chat.n}`,
				not props.listed and sendable,
				chat_share { id = `share-{chat.n}`, hidden = props.listed, bare = not sendable, can_link = live, waiting = waiting, sharing = service and service.sharing, chat = chat.id, title = chat.title, mod = chat.mod, mac = mac },
				chat_export { id = `export-{chat.n}`, hidden = props.listed, chat = chat.id, title = chat.title, mac = mac }
			),
			app.accounts and account_asks { accounts = app.accounts, chats = props.topics or {}, live = (service and service.chats) or {} },
			header_plugins { id = "plugins", mods = (app.regions and app.regions.header) or {}, kinds = app.kinds, pinned = PINNED },
			-- Only the shell may read past chats and run the quiet chats.
			bundled["learn-chats"] and (use "learn-chats") { id = "learn" },
			bundled["learn-year"] and (use "learn-year") { id = "learn" },
			schedules and table.find(app.mods, "schedules") and schedules_button(schedules),
			layout and #layout.styles > 1 and (chat or open) and layout_button { id = "layout", styles = layout.styles, shown = layout.shown, usual = layout.usual, asked = layout.asked },
			history_button { open = props.listed and not props.apps, unread = unread, show_count = config and config.show_unread_count },
			icon_button { icon = "square-pen", asks = false, size = "small", tooltip = "New chat (⌘N)", msg = "new" },
			panel and icon_button {
				icon = "panel-right",
				asks = false,
				size = "small",
				tooltip = if panel.open then "Hide the panel" else "Show the panel",
				-- Lit while it shows, and when an agent's tabs are behind it.
				active = panel.open or panel.lit,
				msg = if panel.open then { panel = false } else { panel = true, width = panel.width },
			},
		}
	end,
}
