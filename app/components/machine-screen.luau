-- A Sheprd virtual machine's screen, live, under a strip that names it: its
-- state (Live, Connecting, Stopped), its size from `app.machines`, and the
-- buttons to take control of it, to start or suspend it, and the mod's own
-- (`expand`). The screen is a `ui.machine`, which draws only while it shows:
-- a hidden tab or a closed panel costs nothing. Until Take control, clicks
-- and keys stay out of the machine, so an agent driving it is never fought;
-- with it, they go to the machine, and the frame says so. It needs the
-- machines provider (the VMs plugin): in an app where that is off, it shows
-- no screen and takes no screenshots.

type Stream = { state: string?, reason: string?, width: number?, height: number? }

type State = {
	-- The user drives the machine: clicks and keys go to it.
	control: boolean,
	-- What `ui.machine` said last.
	stream: Stream?,
	-- The machine both are about: a new one drops them.
	target: string?,
}

type Props = {
	-- Keeps one machine's screen apart from another's in the same mod.
	id: string?,
	-- The machine, as `sheprd machine list` names it.
	name: string?,
	-- Another computer's machine: its Sheprd host id or label.
	host: string?,
	-- A smaller strip, for a tab, a card or a list (about 320 wide).
	compact: boolean?,
	-- A button to show it larger, sending this to the mod (no button without).
	expand: any,
	-- The title over it, when not the machine's name.
	title: string?,
	-- Start with the user driving it.
	control: boolean?,
	-- Frames a second at most (default 10): 1 for a thumbnail in a list.
	fps: number?,
	-- Sent to the mod as the screen's state changes, with `state`, `reason`,
	-- `width` and `height` (as `ui.machine` says) and `control` added.
	change: any,
	width: number?,
	height: number?,
}

-- Which machine `props` show, host and name.
local function target_of(props: Props): string
	return `{props.host or ""}/{props.name or "default"}`
end

local function machine_of(app: any, name: string): any?
	local machines = app.machines
	if type(machines) ~= "table" or type(machines.machines) ~= "table" then
		return nil
	end
	for _, machine in machines.machines do
		if machine.name == name then
			return machine
		end
	end
	return nil
end

-- "2560x1600 · 4 CPU · 4 GB", from what the provider knows.
local function size_of(machine: any?): string?
	if not machine then
		return nil
	end
	local parts = {}
	if machine.display and machine.display ~= "" then
		table.insert(parts, machine.display)
	end
	if machine.cpus then
		table.insert(parts, `{machine.cpus} CPU`)
	end
	if machine.memory then
		table.insert(parts, `{machine.memory} GB`)
	end
	return if #parts > 0 then table.concat(parts, " · ") else nil
end

-- The pill after the name: what the screen is doing now.
local function pill(stream: Stream?, machine: any?, busy: boolean): any
	local running = machine == nil or machine.state == "running"
	local label, class = "Connecting", "machine-screen-pill"
	if busy then
		label = "Starting"
	elseif not running then
		label = if machine and machine.state ~= "" then string.upper(string.sub(machine.state, 1, 1)) .. string.sub(machine.state, 2) else "Stopped"
	elseif stream and stream.state == "live" then
		label, class = "Live", "machine-screen-pill machine-screen-live"
	elseif stream and stream.state == "unavailable" then
		label = "No picture"
	end
	return ui.row {
		class = class,
		align = "center",
		tooltip = if stream and stream.reason then stream.reason else nil,
		label == "Live" and ui.row { class = "machine-screen-dot" },
		ui.text { label, size = "small" },
	}
end

return component {
	title = "Machine Screen",
	category = "Content",
	icon = "monitor",
	description = "A Sheprd virtual machine's screen, live, under a strip with its name, a Live pill, its size, Take control, Start or Suspend, and an optional button to show it larger. Clicks and keys reach the machine only after Take control.",
	when = "Watching a virtual machine an agent works in (an install, a test in a fresh system, an app on another OS), as a window, a tab, a card in a chat or an app listing them. `app.machines` (the machines provider, from the VMs plugin) lists the machines; give its `name`. Without that provider it shows no screen. For the bare picture without a strip use `ui.machine`.",
	props = {
		["id"] = "keeps one machine's screen apart from another's in the same mod (default \"main\")",
		["name"] = "the machine, as `sheprd machine list` and `app.machines` name it (default \"default\")",
		["host"] = "another computer's machine: its Sheprd host id or label",
		["compact"] = "a smaller strip for a tab, a card or a list, about 320 wide",
		["expand"] = "a message the Show larger button sends to the mod; no button without it",
		["title"] = "the name shown over it, when not the machine's",
		["control"] = "start with the user driving it (default false: only watching)",
		["fps"] = "frames a second at most (default 10); 1 for a thumbnail in a list",
		["change"] = "message sent as the screen's state changes, with `state` (connecting, live, unavailable), `reason`, `width`, `height` and `control` added",
		["width"] = "pixels; fills its parent when unset",
		["height"] = "pixels; fills its parent when unset",
	},
	styles = {
		[".machine-screen"] = { clip = true },
		[".machine-screen-bar"] = { padding = { 0, 6, 0, 12 }, gap = 8, border = "bottom", border_color = "border" },
		[".machine-screen-bar-compact"] = { padding = { 0, 4, 0, 8 }, gap = 6 },
		[".machine-screen-name"] = { weight = "medium", size = "small" },
		[".machine-screen-size"] = { size = "small", color = "muted-foreground" },
		[".machine-screen-pill"] = { radius = 999, padding = { 1, 8 }, gap = 5, background = "secondary", color = "muted-foreground" },
		[".machine-screen-live"] = { background = "danger/12", color = "danger" },
		[".machine-screen-dot"] = { width = 7, height = 7, radius = 999, background = "danger" },
		-- Around the picture is the page's own colour: the screen keeps the
		-- machine's shape, and no band shows where the box is wider.
		[".machine-screen-stage"] = { padding = 10 },
		[".machine-screen-stage-compact"] = { padding = 6 },
		[".machine-screen-frame"] = { padding = 2, border = "all", border_color = "background", radius = 8 },
		[".machine-screen-frame:selected"] = { border_color = "accent" },
		[".machine-screen-picture"] = { background = "background" },
		[".machine-screen-hint"] = { size = "small", color = "muted-foreground", padding = { 6, 0, 0, 0 } },
	},

	example = { id = "example", name = "default" },

	init = function(previous: State?, props: Props, restored: boolean): State
		local state: State = previous or { control = props.control == true, target = target_of(props) }
		-- Control ends with the app: after a restart the user takes it again,
		-- so no click or key reaches a machine they forgot they were driving.
		state.control = state.control == true and not restored
		return state
	end,

	update = function(state: State, msg: any, props: Props)
		if type(msg) ~= "table" then
			return state
		end
		local target = target_of(props)
		if state.target ~= target then
			-- Another machine now: control and what was said were the last one's.
			state.target, state.control, state.stream = target, false, nil
		end
		local tell = false
		if msg.stream and msg.target ~= target then
			return state -- said of the machine shown before
		elseif msg.stream then
			state.stream = { state = msg.state, reason = msg.reason, width = msg.width, height = msg.height }
			tell = true
		elseif msg.control ~= nil then
			state.control = msg.control == true
			tell = true
		elseif msg.expand then
			return state, { { to = "parent", msg = props.expand } }
		end
		if tell and props.change ~= nil and type(props.change) == "table" then
			local out: { [string]: any } = table.clone(props.change :: { [string]: any })
			local stream: Stream = state.stream or {}
			out.state, out.reason, out.width, out.height = stream.state, stream.reason, stream.width, stream.height
			out.control = state.control
			return state, { { to = "parent", msg = out } }
		end
		return state
	end,

	build = function(props: Props, state: State, app: any)
		-- The machines provider is off (the VMs plugin): no screenshots. The
		-- gallery's preview draws it without the app.
		local off = app ~= nil and app.machines == nil
		app = app or {}
		local name = props.name or "default"
		-- `app.machines` and its actions are this computer's: a machine on
		-- another host is only watched and driven here, never started or
		-- suspended, nor taken for a local one of the same name.
		local machine = if props.host then nil else machine_of(app, name)
		local machines = app.machines
		local busy = props.host == nil and type(machines) == "table" and machines.busy == `start {name}`
		local running = not off and (machine == nil or machine.state == "running")
		local compact = props.compact == true
		-- Control and the stream's state hold for the machine they came with.
		local fresh = state.target == target_of(props)
		local driving = fresh and state.control and running

		local actions: { any } = {}
		if off then
			-- Nothing to start or drive.
		elseif not running then
			table.insert(actions, ui.button {
				"Start",
				icon = "play",
				small = true,
				variant = "outline",
				disabled = busy,
				to = "provider:machines",
				msg = { start = name },
			})
		elseif driving then
			table.insert(actions, ui.button { if compact then "Give back" else "Give back to agent", icon = "bot", small = true, variant = "outline", msg = { control = false } })
		else
			table.insert(actions, ui.button { "Take control", icon = "mouse-pointer-2", small = true, variant = "outline", msg = { control = true } })
		end
		if props.expand ~= nil then
			table.insert(actions, ui.button { icon = "maximize-2", small = true, variant = "ghost", tooltip = "Show larger", msg = { expand = true } })
		end
		if running and machine then
			table.insert(actions, ui.button { icon = "pause", small = true, variant = "ghost", tooltip = "Suspend the machine", to = "provider:machines", msg = { suspend = name } })
		end

		local size = not compact and size_of(machine)
		local screen = if running
			then ui.machine {
				class = "machine-screen-picture",
				name = name,
				host = props.host,
				control = driving,
				fps = props.fps,
				status = { stream = true, target = target_of(props) },
				grow = true,
			}
			else ui.column {
				grow = true,
				align = "center",
				justify = "center",
				gap = "small",
				ui.icon { name = "monitor-off", tone = "muted" },
				ui.text {
					if off then `Turn on the VMs plugin in Settings to see {name}`
						elseif machine then `{name} is {machine.state}`
						else `{name} is not running`,
					size = "small",
					tone = "muted",
				},
			}

		return ui.column {
			class = "machine-screen",
			grow = props.width == nil and props.height == nil,
			width = props.width,
			height = props.height,
			gap = "none",
			ui.row {
				class = if compact then "machine-screen-bar machine-screen-bar-compact" else "machine-screen-bar",
				height = if compact then 32 else 36,
				shrink = false,
				align = "center",
				ui.icon { name = "monitor", size = "small", tone = "muted" },
				ui.text { props.title or name, class = "machine-screen-name", truncate = true },
				not off and pill(if fresh then state.stream else nil, machine, busy),
				size and ui.text { size, class = "machine-screen-size", truncate = true },
				ui.spacer(),
				table.unpack(actions),
			},
			ui.column {
				class = if compact then "machine-screen-stage machine-screen-stage-compact" else "machine-screen-stage",
				grow = true,
				gap = "none",
				ui.column { class = "machine-screen-frame", selected = driving, grow = true, gap = "none", screen },
				driving and ui.text { "Your clicks and keys go to the machine", class = "machine-screen-hint", truncate = true },
				props.host == nil and machines and machines.error and ui.text { machines.error, class = "machine-screen-hint", tone = "danger", truncate = true },
			},
		}
	end,
}
