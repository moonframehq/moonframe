-- What fills Simple under its bar: Earlier Chats, or a chat with its window
-- beside it, be it the user's own, a new one, one someone sent or an example.

local apps_asks = use "apps-asks"
local chat_lookup = use "chat-lookup"
local chat_sheets = use "chat-sheets"
local chat_stage = use "chat-stage"
local example_chat = use "example-chat"
local received_chat = use "received-chat"
local side_panel = use "side-panel"
local simple_chat = use "simple-chat"
local simple_home = use "simple-home"
local look: any = chat_lookup {}
local pages: any = apps_asks { data = true }

type Size = { width: number, height: number }
type Props = {
	progress: any?,
	app: any,
	apps: any?,
	state: any,
	custom: any,
	n: number,
	chat: any,
	copy: any,
	example: any,
	seed: any,
	linked: boolean?,
	mod: string?,
	there: boolean,
	staged: boolean?,
	main: boolean?,
	panes: { any }?,
	shown: boolean,
	place: any,
	standalone: boolean?,
	primary_tabs: { any }?,
	launcher: boolean?,
	blank: boolean?,
	taken: { width: number, height: number, wanted: number },
	roomy: Size,
	size: Size,
	-- What components/simple-layout returned: with `columns`, several show.
	layout: any?,
}

-- Earlier Chats folds its folders away in less than this.
local NARROW = 600
-- A new chat with this much room offers to start or improve an app.
local DOORS = { width = 720, height = 560 }

-- The room of the current chat, of what all have: beside others it gets what
-- they leave, and those in one column share its height.
local function seat_room(columns: { any }?, width: number, height: number): (number, number)
	for _, column in columns or {} do
		if column.current then
			width -= column.strip or 0
			height /= #column.chats
		else
			width -= column.width
		end
	end
	return width, height
end

return component {
	title = "Simple Body",
	category = "Simple",
	icon = "app-window",
	description = "Earlier Chats, or the chat shown with its window beside it.",
	when = "Simple's shell only: it hears what those send.",
	props = {
		["progress"] = "the current chat’s progress and outstanding questions",
		["app"] = "the shell's `app`",
		["apps"] = "what `simple-apps` returned, for the Apps page",
		["custom"] = "the saved UI to show full width on Home",
		["state"] = "the shell's state",
		["n"] = "the place of the chat shown in the shell's list, or a new one's",
		["chat"] = "the chat shown, once started",
		["copy"] = "the chat someone sent that shows instead",
		["example"] = "the example that shows instead",
		["seed"] = "the saved UI a new chat starts from",
		["linked"] = "and it shows beside the chat",
		["mod"] = "the window's mod",
		["there"] = "the window is written",
		["staged"] = "a plugin shows in its place",
		["main"] = "false while its own view shows elsewhere (components/window-places)",
		["panes"] = "its panes that show here",
		["shown"] = "and shows",
		["standalone"] = "a received UI without a conversation",
		["primary_tabs"] = "tabs that make up the entire received UI",
		["place"] = "the window's `tab.props`",
		["launcher"] = "the app's window is only as high as the field",
		["blank"] = "the panel shows an empty tab, which its agent may fill",
		["taken"] = "what packages show around it takes, as `chat-stage` has it",
		["roomy"] = "what the app's window grows to for a chat's window",
		["size"] = "how large a chat alone is",
		["layout"] = "what `simple-layout` returned: with `columns`, the open chats show in them",
	},
	example = {
		app = { window = {}, kinds = {} },
		state = {},
		n = 1,
		there = false,
		shown = false,
		place = {},
		taken = { width = 0, height = 0, wanted = 0 },
		roomy = { width = 1180, height = 760 },
		size = { width = 680, height = 480 },
	},

	build = function(props: Props)
		local app, state, n = props.app, props.state, props.n
		local chat, copy, example, seed = props.chat, props.copy, props.example, props.seed
		local service = app.chat
		local width = (app.window.width or props.roomy.width) - props.taken.width
		local height = (app.window.height or props.roomy.height) - props.taken.height
		if pages.shown(state) then
			local apps_page = use "apps-page"
			return apps_page {
				id = "apps",
				start = state.place,
				apps = props.apps,
				saved = service and service.saved,
				examples = look.examples(service, app),
				kinds = app.kinds,
				opens = state.start,
				width = width,
				height = height,
				narrow = width < NARROW,
				mac = app.window.platform == "macos",
			}
		elseif state.history then
			local chat_history = use "chat-history"
			return chat_history {
				id = "list",
				history = service and service.history,
				copies = service and service.copies,
				shown = if chat then chat.chat elseif copy then copy.id else nil,
				start = state.place,
				words = state.words,
				narrow = width < NARROW,
				mac = app.window.platform == "macos",
			}
		elseif state.home and state.app then
			-- An activity covers Home. Stop watching the archive until it returns.
			return ui.row {}
		elseif props.custom then
			return ui.mount { props.custom.id, id = "shown", props = { shown = true, alone = true } }
		elseif state.home then
			return simple_home { id = "home", start = state.start, questions = state.questions, width = width, chats = state.chats, extras = #((app.regions or {}).home or {}) > 0 }
		end
		local layout = props.layout
		local columns: { any }? = layout and layout.columns
		local seat_width, seat_height = seat_room(columns, width, (app.window.height or 0) - props.taken.height)
		local seat: number | string, room: number?, talk: any = n, nil, nil
		if copy then
			-- A shared UI has no conversation. Keep the received sandbox and
			-- give the window the space its empty transcript would take.
			if props.primary_tabs then
				return side_panel { id = "received-tabs", plugins = {}, mod = props.mod, listed = props.primary_tabs }
			elseif props.standalone and props.shown and props.mod then
				return ui.mount { props.mod, id = "shown", props = { shown = true, alone = true } }
			end
			seat, talk = `copy-{copy.id}`, received_chat { copy = copy, link = "link" }
		elseif example then
			seat, talk = `example-{example.id}`, example_chat { id = `said-{example.id}`, example = example, link = "link" }
		else
			local suggested = state.suggested
			room = chat and chat.room
			talk = simple_chat {
				progress = props.progress, questions = state.questions,
				app = app,
				launcher = props.launcher,
				blank = props.blank,
				loading = chat ~= nil and state.loading == chat.chat,
				room = "room",
				seat = n,
				window = chat and chat.window,
				chat = chat and chat.chat,
				branch = if chat and state.branch and state.branch.chat == chat.chat then state.branch else nil,
				started = { started = n },
				link = "link",
				doors = if not chat and seat_width >= DOORS.width and seat_height >= DOORS.height then seat_width else nil,
				height = if app.window.height then seat_height else nil,
				welcome = state.welcome or {},
				tools = state.tools == n,
				ideas = state.ideas,
				launches = state.launches,
				suggested = if suggested and suggested.seat == n then suggested else nil,
				saved = service and service.saved,
				folder = if chat then nil else state.folder,
				aside = if chat then nil else state.aside,
				seed = if not chat and type(state.begin) == "table" then state.begin.seed else seed and { id = seed.id, name = seed.name, linked = props.linked == true } or nil,
				-- A saved UI a link or a window opened starts no agent before the user sends.
				warm = not (state.opened and state.from and state.from.asked),
			}
		end
		local function stage(taken: any): any
			return chat_stage { app = app, n = seat, change_chat = chat and chat.chat, room = room, mod = props.mod, talk = talk, there = props.there, staged = props.staged, main = props.main, panes = props.panes, shown = props.shown, place = props.place, taken = taken, roomy = props.roomy, chat = props.size }
		end
		if not columns then
			return stage(props.taken)
		end
		-- Several at once: the others with their chat alone, on the same stage,
		-- so one stays as it is as it becomes the current one.
		local talks: { [number]: any } = {}
		local by_n = {}
		for _, sheet in layout.sheets do
			by_n[sheet.n] = sheet
		end
		local around = { width = 0, height = 0, wanted = 0 }
		for _, column in columns do
			for _, at in if column.shut then {} else column.chats do
				local sheet = by_n[at]
				if at == n then
					local taken = table.clone(props.taken)
					taken.width = (app.window.width or props.roomy.width) - math.min(column.width - (column.strip or 0), width)
					talks[at] = stage(taken)
				elseif sheet and sheet.chat then
					local other = simple_chat { app = app, seat = at, window = sheet.chat.window, chat = sheet.chat.chat, room = "room", started = { started = at }, link = "link", beside = true }
					talks[at] = chat_stage { app = app, n = at, talk = other, there = false, shown = false, place = {}, taken = around, roomy = props.roomy, chat = props.size }
				end
			end
		end
		return chat_sheets { columns = columns, width = width, sheets = layout.sheets, talks = talks }
	end,
}
