-- Simple's window around the chats. With an app in the activity bar, the top
-- bar, the bar and the status line are one frame, and the chats or the app
-- show inside it. With none there is only the chats, as they were.

local agent_popups = use "agent-popups"
local app_chat = use "app-chat"
local app_gone = use "app-gone"
local app_go = use "app-go"
local app_rail = use "app-rail"
local make_room = use "make-room"
local plugin_note = use "plugin-note"
local simple_links = use "simple-links"
local status_line = use "status-line"

type Props = {
	framed: boolean,
	-- The top bar, drawn here only in the frame.
	bar: any,
	chats: any,
	apps: any,
	-- The app shown, one of `apps`.
	open: any,
	-- The shell's: the app picked, and those opened once.
	-- `note`: what components/plugin-note says.
	state: { app: string?, seen: { [string]: boolean }, note: any? },
	-- What the status line is given, when one shows.
	status: any,
	-- The command palette, while it shows.
	palette: any,
	-- The app's window, for what it grows to as the bar first shows.
	window: any,
	-- `app.chat.saved` and `app.mods`, for components/app-go: not all of `app`,
	-- which changes with every word an answer streams.
	saved: { any }?,
	mods: { string }?,
	-- `app.chat` is there, for components/app-go.
	ready: boolean?,
	-- What components/agent-popups is given, while there is anything.
	popups: any?,
}

-- components/app-rail.
local RAIL = 48

return component {
	title = "Simple Frame",
	category = "Simple",
	icon = "app-window",
	description = "Simple's window: the chats, or an app of the activity bar, in a frame once there is one.",
	when = "Simple's shell only.",
	props = {
		["framed"] = "an app is in the bar, and the window has room for it",
		["chats"] = "the chats' splits",
		["apps"] = "what `simple-apps` returned",
		["palette"] = "the command palette, over all of it",
		["window"] = "`app.window`",
		["saved"] = "`app.chat.saved`, for opening a saved UI when a window asks",
		["mods"] = "`app.mods`, the same",
		["popups"] = "what agents show over it all, from `popup-desk`",
		["ready"] = "`app.chat` is there: a link that came first waits for it",
	},
	example = { framed = false, chats = "The chats", apps = { kept = {}, recent = {}, all = {} }, state = { seen = {} }, window = {} },

	build = function(props: Props)
		local framed, open = props.framed, props.open
		return ui.column {
			class = if framed then "simple-frame" else nil,
			grow = true,
			gap = "none",
			framed and props.bar,
			ui.row {
				grow = true,
				gap = "none",
				align = "stretch",
				framed and app_rail { id = "rail", apps = props.apps, selected = open and open.id, seen = props.state.seen },
				ui.column {
					class = if framed then "simple-card" else nil,
					grow = true,
					gap = "none",
					-- The chats stay as they are under an app, and each shows at once:
					-- a pane slides otherwise.
					ui.hsplit {
						id = "activity",
						ui.pane { class = "activity-pane", visible = open == nil, gap = "none", props.chats },
						-- Not lazy: the shell rekeys app-chat as each app shows, before it draws one.
						ui.pane { class = "activity-pane", visible = open ~= nil, gap = "none", app_chat { id = "app-chat", open = open } },
					},
				},
			},
			framed and props.status and status_line(props.status),
			props.palette,
			-- What a window, the back button or a link asks to open.
			app_go { id = "go", apps = props.apps, saved = props.saved, mods = props.mods, ready = props.ready, state = props.state },
			-- A `simple://` link asks app-go too, through the shell.
			simple_links { id = "links" },
			props.popups and agent_popups(props.popups),
			props.state.app and not props.apps.all[props.state.app] and app_gone { id = `gone-{props.state.app}` },
			props.state.note and plugin_note { note = props.state.note },
			-- Once, as the bar first shows: the rest keeps its width.
			framed and make_room { id = "rail-room", width = (props.window.width or 680) + RAIL, height = props.window.height or 480 },
		}
	end,
}
