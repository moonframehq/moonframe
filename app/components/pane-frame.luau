-- A framed pane card, as terminal panes are framed: a header with the
-- program's icon, its name, the folder, the agent's status, and buttons to
-- split right, split down, zoom and close; the body under it. `focused`
-- draws the accent border. The header may sit at the bottom instead.

local status_dot = use "status-dot"
local icon_button = use "icon-button"

type Props = {
	title: string,
	icon: string?,
	subtitle: string?,
	status: string?,
	focused: boolean?,
	zoomed: boolean?,
	movable: boolean?,
	header: string?,
	focus: any,
	split_right: any,
	split_down: any,
	float_pane: any,
	zoom: any,
	close: any,
	carry: any,
	carry_on: string?,
	carry_label: string?,
	carry_end: any,
	accept: any,
	drop_zone: string?,
	actions: { any }?,
	leading: { any }?,
	menu: any,
	click_focus: boolean?,
	to: string?,
	height: number?,
	[number]: any,
}

local DROP_AREAS: { [string]: Area } = {
	left = { left = 0, top = 0, width = 0.5, height = 1 },
	right = { left = 0.5, top = 0, width = 0.5, height = 1 },
	top = { left = 0, top = 0, width = 1, height = 0.5 },
	bottom = { left = 0, top = 0.5, width = 1, height = 0.5 },
	center = { left = 0.04, top = 0.04, width = 0.92, height = 0.92 },
}

-- The children in order. `ipairs` and `#` stop at the first `nil`, which a
-- child such as `cond and ui.text "x"` leaves, and drop what follows it.
local function positional(props: any): { any }
	local keys = {}
	for key, child in props do
		if type(key) == "number" and child then
			table.insert(keys, key)
		end
	end
	table.sort(keys)
	local list = table.create(#keys)
	for _, key in keys do
		table.insert(list, props[key])
	end
	return list
end

return component {
	title = "Pane frame",
	category = "Layout",
	icon = "square-terminal",
	description = "A framed pane card: header with icon, title, folder, status and split/zoom/close buttons over its body; accent border when focused.",
	when = "Framing each pane of a tiled workspace (a terminal, an agent, a log) with its own header and controls. The panes' sizes come from `ui.hsplit`/`ui.vsplit` (see `split-view`); this only draws the frame inside one. For a titled box of content use `card`; for a sidebar panel use `ui.panel`.",
	props = {
		["title"] = "the program or agent's name",
		["icon"] = "icon before the title (agent-claude, terminal, git-branch...)",
		["subtitle"] = "muted text after the title: the folder, `~/code/app`",
		["status"] = "working (spinner), blocked (a \"Needs you\" chip), done or idle (a dot)",
		["focused"] = "accent border: the pane that takes keys",
		["zoomed"] = "the zoom button shows restore",
		["movable"] = "highlights the frame and shows a grip handle while a move modifier (such as Cmd) is held",
		["header"] = "\"top\" (default) or \"bottom\"",
		["focus"] = "msg sent when the header's title is clicked",
		["split_right"] = "msg for the split-right button (omit to hide it)",
		["split_down"] = "msg for the split-down button (omit to hide it)",
		["float_pane"] = "msg for a float/pop-out button (omit to hide it)",
		["zoom"] = "msg for the zoom button (omit to hide it)",
		["close"] = "msg for the close button (omit to hide it)",
		["carry"] = "data carried when dragging this pane (from the header, and from anywhere in the pane when `carry_on` is set)",
		["carry_on"] = "modifier key (`cmd`, `secondary`, `alt`, `ctrl`, `shift`) that lets the whole pane be dragged without fighting text selection",
		["carry_label"] = "compact chip text under the pointer while dragged (defaults to `title`)",
		["carry_end"] = "msg sent when a drag of this pane ends (`drop`, `outside` or `cancel`)",
		["accept"] = "msg sent when another carried pane moves over, leaves or drops on this pane",
		["drop_zone"] = "drop preview highlight over this pane: `left`, `right`, `top`, `bottom` or `center`",
		["actions"] = "more elements before the built-in buttons",
		["leading"] = "elements before the icon (a status dot)",
		["menu"] = "msg for a chevron after the title (a menu of what the pane shows); omit for none",
		["click_focus"] = "a click anywhere in the body that no control takes sends `focus` too",
		["to"] = "mod to send the msgs to, if not the drawing one",
		["height"] = "fixed height in pixels; leave unset to fill the parent",
		["[children]"] = "the body: a `ui.terminal`, a log, any content",
	},
	styles = {
		[".pane-frame"] = { background = "background", border = "all", border_color = "border", radius = 8, gap = 0 },
		[".pane-frame-focused"] = { border_color = "accent/70" },
		[".pane-frame-movable"] = { border_color = "accent/45" },
		[".pane-frame-drop"] = { background = "accent/16", border = "all", border_color = "accent", radius = 6 },
		[".pane-frame-header"] = { padding = { 3, 6, 3, 10 }, gap = 8, size = "small" },
		[".pane-frame-header-top"] = { border = "bottom", border_color = "border" },
		[".pane-frame-header-bottom"] = { border = "top", border_color = "border" },
		[".pane-frame-focus"] = { gap = 8 },
		[".pane-frame-icon"] = { color = "muted-foreground" },
		[".pane-frame-title"] = { weight = "medium" },
		[".pane-frame-subtitle"] = { color = "muted-foreground", font = "mono" },
		[".pane-frame-body"] = { padding = 8 },
		[".pane-frame-menu"] = { gap = 6, padding = { 2, 4 }, radius = 6 },
		[".pane-frame-menu:hover"] = { background = "list-hover" },
		[".pane-frame-chevron"] = { color = "muted-foreground" },
	},
	usage = [[local pane_frame = use "pane-frame"

pane_frame { title = "claude", icon = "agent-claude", subtitle = "~/code/ledger-api",
	status = "blocked", focused = state.focus == "agent",
	focus = { focus = "agent" }, split_right = { split = "right" }, split_down = { split = "down" },
	zoom = "zoom", close = { close = "agent" },
	ui.terminal { id = "agent", cwd = "~/code/ledger-api" },
}]],
	example = {
		title = "claude",
		icon = "agent-claude",
		subtitle = "~/code/ledger-api",
		status = "blocked",
		focused = true,
		focus = "focus",
		split_right = "split-right",
		split_down = "split-down",
		zoom = "zoom",
		close = "close",
		height = 180,
		ui.text { "running 2 tests", size = "small" },
		ui.text { "test result: ok. 2 passed; 0 failed; finished in 0.00s", size = "small" },
		ui.text { "ledger-api main ›", tone = "accent", size = "small" },
	},

	build = function(props: Props)
		local status = nil
		if props.status == "blocked" then
			status = status_dot { status = "blocked", chip = true }
		elseif props.status == "working" then
			status = status_dot { status = "working", spin = true }
		elseif props.status then
			status = status_dot { status = props.status, size = "small" }
		end

		local buttons = {}
		for _, action in ipairs(props.actions or {}) do
			buttons[#buttons + 1] = action
		end
		local function add(msg: any, icon: string, tooltip: string)
			if msg ~= nil then
				buttons[#buttons + 1] = icon_button { icon = icon, tooltip = tooltip, msg = msg, to = props.to, size = "small" }
			end
		end
		add(props.split_right, "square-split-horizontal", "Split right")
		add(props.split_down, "square-split-vertical", "Split down")
		add(props.float_pane, "picture-in-picture", "Float pane")
		add(props.zoom, if props.zoomed then "minimize-2" else "maximize-2", if props.zoomed then "Restore" else "Zoom")
		add(props.close, "close", "Close")

		local chip = if props.carry ~= nil then (props.carry_label or props.title) else nil
		local pane_carry = props.carry ~= nil and props.carry_on ~= nil
		local header_sends = props.focus ~= nil or (props.carry ~= nil and props.carry_end ~= nil)
		local outer_sends = props.accept ~= nil or (pane_carry and props.carry_end ~= nil)
		local bottom = props.header == "bottom"
		local header = ui.row {
			class = { "pane-frame-header", if bottom then "pane-frame-header-bottom" else "pane-frame-header-top" },
			align = "center",
			height = 32,
			shrink = false,
			ui.row {
				class = "pane-frame-focus",
				grow = true,
				align = "center",
				msg = props.focus,
				to = if header_sends then props.to else nil,
				carry = props.carry,
				carry_label = chip,
				carry_end = if props.carry ~= nil then props.carry_end else nil,
				cursor = if props.carry ~= nil then "grab" else nil,
				props.movable and ui.icon { name = "grip-vertical", class = "pane-frame-icon", size = "small" },
				props.leading ~= nil and ui.row { gap = "small", align = "center", shrink = false, table.unpack(props.leading) },
				props.icon ~= nil and ui.icon { name = props.icon :: any, class = "pane-frame-icon" },
				if props.menu ~= nil
					then ui.row {
						class = "pane-frame-menu",
						align = "center",
						msg = props.menu,
						to = props.to,
						ui.text { props.title, class = "pane-frame-title", truncate = true },
						ui.icon { name = "chevron-down", class = "pane-frame-chevron", size = "small" },
					}
					else ui.text { props.title, class = "pane-frame-title", truncate = true },
				props.subtitle ~= nil and ui.text { props.subtitle, class = "pane-frame-subtitle", truncate = true },
				ui.spacer(),
				status or false,
			},
			#buttons > 0 and ui.row { class = "pane-frame-actions", gap = "none", align = "center", table.unpack(buttons) },
		}
		local body = ui.column {
			class = "pane-frame-body",
			grow = true,
			msg = if props.click_focus then props.focus else nil,
			to = if props.click_focus then props.to else nil,
			table.unpack(positional(props)),
		}
		local drop_area = if props.drop_zone then DROP_AREAS[props.drop_zone] else nil
		local drop_overlay = drop_area and ui.row { class = "pane-frame-drop", area = drop_area }

		local classes = { "pane-frame" }
		if props.focused then
			classes[#classes + 1] = "pane-frame-focused"
		elseif props.movable then
			classes[#classes + 1] = "pane-frame-movable"
		end

		return ui.column {
			class = classes,
			grow = props.height == nil,
			height = props.height,
			carry = if pane_carry then props.carry else nil,
			carry_on = if pane_carry then props.carry_on :: any else nil,
			carry_label = if pane_carry then chip else nil,
			carry_end = if pane_carry then props.carry_end else nil,
			accept = props.accept,
			to = if outer_sends then props.to else nil,
			if bottom then body else header,
			if bottom then header else body,
			drop_overlay or false,
		}
	end,
}
