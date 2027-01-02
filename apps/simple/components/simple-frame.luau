-- Simple's window around the chats. With a navigation on the left (the activity
-- bar once it has an app, or another: components/simple-navigation), it, the top
-- bar and the status line are one frame, and the chats or the app show inside
-- it. With none there is only the chats, as they were.

local agent_popups = use "agent-popups"
local app_chat = use "app-chat"
local app_gone = use "app-gone"
local app_go = use "app-go"
local app_rail = use "app-rail"
local apps_asks = use "apps-asks"
local make_room = use "make-room"
local plugin_note = use "plugin-note"
local simple_ideas = use "simple-ideas"
local simple_links = use "simple-links"
local status_line = use "status-line"
local workflow_library = use "workflow-library"

local pages: any = apps_asks { data = true }

type Props = {
	framed: boolean,
	-- The top bar, drawn here only in the frame.
	bar: any,
	chats: any,
	apps: any,
	-- What shows on the left: `shown` of components/simple-navigation, and what
	-- it is told of the chats.
	navigation: any,
	current: string?,
	heard: number?,
	-- The app shown, one of `apps`.
	open: any,
	-- The shell's: the app picked, and those opened once.
	-- `note`: what components/plugin-note says. `chats`: the user's, for new
	-- ideas. `barred`: the window was asked for with room for the bar.
	state: { workflow: any?, app: string?, seen: { [string]: boolean }, note: any?, chats: { any }?, barred: boolean? },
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
-- The least a navigation leaves the chat.
local CHAT = 440

-- One that is not the icons: a mod's own view, told what it may show. It asks
-- on the topics `simple/open` and `simple/go`, as any window does.
local function drawn(props: any): any
	local navigation = props.navigation
	local function flat(list: { any }?): { any }
		local out: { any } = {}
		for _, app in list or {} do
			table.insert(out, { id = app.id, title = app.title, icon = app.icon, kept = app.kept, dot = app.dot == true or (not app.kept and not props.state.seen[app.id]) })
		end
		return out
	end
	return ui.column {
		class = "simple-navigation",
		width = navigation.width,
		shrink = false,
		gap = "none",
		ui.mount {
			navigation.mod,
			id = "navigation",
			props = {
				navigation = true,
				width = navigation.width,
				apps = flat(props.apps.kept),
				recent = flat(props.apps.recent),
				app = props.open and props.open.id,
				chat = props.current,
				heard = props.heard,
			},
		},
	}
end

-- The manager lists destinations the shell can open. Keep saved state,
-- chat records and bar preferences out of the activity's props.
local function directory(props: Props): any
	if not props.open or props.open.id ~= "window-manager" then return nil end
	local apps, saved = {}, {}
	for _, list in { props.apps.kept, props.apps.recent } do
		for _, entry in list do
			table.insert(apps, { id = entry.id, title = entry.title })
		end
	end
	local loaded: { [string]: boolean } = {}
	for _, id in props.mods or {} do loaded[id] = true end
	for _, entry in props.saved or {} do
		if loaded[entry.id] and string.match(entry.id, "^saved%-%d+$") then
			table.insert(saved, { id = entry.id, name = entry.name })
		end
	end
	return { apps = apps, saved_uis = saved }
end

return component {
	title = "Simple Frame",
	category = "Simple",
	icon = "app-window",
	description = "Simple's window: the chats, or an app of the activity bar, in a frame once there is one.",
	when = "Simple's shell only.",
	props = {
		["framed"] = "a navigation or an app shows, and the window has room for it",
		["chats"] = "the chats' splits",
		["apps"] = "what `simple-apps` returned",
		["navigation"] = "`shown` of what `simple-navigation` returned",
		["current"] = "the chat shown, for a navigation",
		["heard"] = "the `n` of the last ask on `simple/open`, for a navigation",
		["palette"] = "the command palette, over all of it",
		["window"] = "`app.window`",
		["saved"] = "`app.chat.saved`, for opening a saved UI when a window asks",
		["mods"] = "`app.mods`, the same",
		["popups"] = "what agents show over it all, from `popup-desk`",
		["ready"] = "`app.chat` is there: a link that came first waits for it",
	},
	example = { framed = false, chats = "The chats", apps = { kept = {}, recent = {}, all = {} }, state = { seen = {} }, window = {} },

	build = function(props: Props)
		local framed, open, navigation = props.framed, props.open, props.navigation
		local icons = framed and navigation.id == "icons" and props.apps.any
		local mod = framed and navigation.mod
		return ui.column {
			class = if framed then "simple-frame" else nil,
			grow = true,
			gap = "none",
			framed and props.bar,
			ui.row {
				grow = true,
				gap = "none",
				align = "stretch",
				icons and app_rail { id = "rail", apps = props.apps, selected = if open then open.id else nil, page = open == nil and pages.shown(props.state), seen = props.state.seen },
				mod and drawn(props),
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
						ui.pane { class = "activity-pane", visible = open ~= nil, gap = "none", app_chat { id = "app-chat", open = open, directory = directory(props) } },
					},
				},
			},
			framed and props.status and status_line(props.status),
			props.palette,
			props.state.workflow and workflow_library {
				id = "library", source = props.state.workflow, current = props.current, window = props.window,
				saved = props.saved, schedules = table.find(props.mods or {}, "schedules") ~= nil,
				scheduling = open and open.id == "schedules",
			},
			-- What a window, the back button or a link asks to open.
			app_go { id = "go", apps = props.apps, saved = props.saved, mods = props.mods, ready = props.ready, state = props.state },
			-- A `simple://` link asks app-go too, through the shell.
			simple_links { id = "links" },
			-- Here, not in the top bar, which an app takes the place of: drawn
			-- again, it would ask an agent again.
			simple_ideas { id = "ideas", found = "ideas", topics = props.state.chats or {} },
			props.popups and agent_popups(props.popups),
			props.state.app and not props.apps.all[props.state.app] and app_gone { id = `gone-{props.state.app}` },
			props.state.note and plugin_note { note = props.state.note },
			-- Once, as the bar first shows in a window from before it: the rest
			-- keeps its width. Any the shell asked for has the bar's in it, and one
			-- whose size isn't known yet may be the launcher.
			icons and props.window.width and not props.state.barred and make_room { id = "rail-room", width = props.window.width + RAIL, height = props.window.height or 480 },
			-- As wide as it needs, whichever came before: opening one chat after
			-- another never adds up.
			mod and make_room { id = `room-{mod}`, width = CHAT + navigation.width, height = 480 },
		}
	end,
}
