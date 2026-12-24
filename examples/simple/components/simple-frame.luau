-- Simple's window around the chats. With an app in the activity bar, the top
-- bar, the bar and the status line are one frame, and the chats or the app
-- show inside it. With none there is only the chats, as they were.

local app_rail = use "app-rail"
local make_room = use "make-room"
local status_line = use "status-line"

type Props = {
	framed: boolean,
	-- The top bar, drawn here only in the frame.
	bar: any,
	chats: any,
	apps: any,
	-- The app shown, one of `apps`.
	open: any,
	seen: { [string]: boolean },
	-- The height of the status line, when one shows.
	status: number?,
	-- The app's window, for what it grows to as the bar first shows.
	window: any,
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
		["window"] = "`app.window`",
	},
	example = { framed = false, chats = "The chats", apps = { kept = {}, recent = {}, all = {} }, seen = {}, window = {} },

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
				framed and app_rail { id = "rail", apps = props.apps, selected = open and open.id, seen = props.seen },
				ui.column {
					class = if framed then "simple-card" else nil,
					grow = true,
					gap = "none",
					-- The chats stay as they are under an app.
					ui.hsplit {
						id = "activity",
						ui.pane { visible = open == nil, gap = "none", props.chats },
						ui.pane { visible = open ~= nil, lazy = true, gap = "none", open and ui.mount { open.id, id = "shown", props = { shown = true } } },
					},
				},
			},
			framed and props.status and status_line { height = props.status :: number },
			-- Once, as the bar first shows: the rest keeps its width.
			framed and make_room { id = "rail-room", width = (props.window.width or 680) + RAIL, height = props.window.height or 480 },
		}
	end,
}
