-- Every agent session on this computer over the last days, as a map: who
-- worked, on what, and who started whom. `ui.agent_map` lays it out, draws and
-- plays it in Rust; this draws what is beside it, out of the few rows the map
-- tells as its playhead moves (`AgentMapNow`).
--
-- `provider:runs` reads the logs, once the map is on screen and asks (`look`).
-- The board and the rows stay out of the state, which is saved to disk: they
-- hold titles, and are read again anyway.

local empty_state = use "empty-state"
local icon_button = use "icon-button"
local segmented = use "segmented"

local DAYS = 7
-- Under these widths of the window the lists beside the map give it their room.
local BOTH, ONE = 1080, 760

type State = {
	group: "project" | "app" | "host",
	days: number,
	only: string?,
	selected: string?,
	playing: boolean,
	camera: any,
	-- What `runs` last said is newer; the map asks for it while it is drawn.
	stale: any,
	error: string?,
	-- Counts what the locals below were given, so the view draws them.
	told: number,
	loaded: boolean,
}

local board: any = nil
local now: AgentMapNow? = nil

local function spent(seconds: number): string
	if seconds < 60 then return "<1m" end
	local minutes = seconds // 60
	if minutes < 60 then return `{minutes}m` end
	local hours = minutes // 60
	if hours < 10 then return `{hours}h {minutes % 60}m` end
	return if hours < 48 then `{hours}h` else `{hours // 24}d {hours % 24}h`
end

local function small(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", truncate = true }
end

local function heading(text: string, count: number?): Element
	return ui.row {
		class = "agents-heading", shrink = false, align = "center",
		ui.text { text, size = "small", weight = "semibold" },
		count and small(tostring(count)),
	}
end

local function dot(color: string?, working: boolean): Element
	return ui.row { width = 8, height = 8, shrink = false, style = { background = color or "muted-foreground", radius = 999, opacity = if working then 1 else 0.45 } }
end

local function session(row: AgentMapRow): Element
	local about = if row.working then `{row.project} · {spent(row.since)}` else `{row.project} · {spent(row.since)} ago`
	return ui.row {
		class = "agents-row", shrink = false, align = "center",
		msg = { selected = row.id }, tooltip = row.title,
		dot(row.color, row.working),
		ui.column {
			grow = true, gap = "none",
			ui.text { row.title, truncate = true },
			small(if row.count then `{about} · {row.count} messages` else about),
		},
	}
end

local function add(list: { Element }, title: string, rows: { AgentMapRow }, count: number?)
	if #rows == 0 then return end
	table.insert(list, heading(title, count))
	for _, row in rows do
		table.insert(list, session(row))
	end
	if count and count > #rows then
		table.insert(list, small(`and {count - #rows} more`))
	end
end

-- Where the time went, those that worked most first. A click keeps one bright.
local function groups(state: State, told: AgentMapNow): Element
	local rows: { Element } = {}
	local most = math.max(1, told.groups[1] and told.groups[1].seconds or 1)
	for _, group in told.groups do
		local on = state.only == group.key
		table.insert(rows, ui.column {
			class = "agents-row", shrink = false, gap = "small", selected = on, tooltip = group.key,
			msg = { only = if on then false else group.key },
			ui.row {
				align = "center",
				ui.row { grow = true, ui.text { group.key, truncate = true } },
				group.working > 0 and ui.text { tostring(group.working), size = "small", tone = "accent" },
				small(spent(group.seconds)),
			},
			ui.row {
				class = "agents-share", height = 3,
				ui.row { height = 3, width = math.max(2, group.seconds / most * 164), style = { background = group.color or "accent", radius = 999 } },
			},
		})
	end
	return ui.column {
		class = "agents-side", width = 200, shrink = false, scroll = true, gap = "none",
		heading(`{spent(told.seconds)} of work`),
		table.unpack(rows),
	}
end

local function lists(told: AgentMapNow): { Element }
	local rows: { Element } = {}
	add(rows, "Working", told.working, told.working_count)
	add(rows, "Recent", told.recent)
	if #rows == 0 then
		table.insert(rows, small "Nothing had worked yet by then.")
	end
	return rows
end

-- The chat app and session of one `provider:past` can carry on.
local function past(id: string): (string?, string?)
	return string.match(id, "^past:([^:]+):(.+)$")
end

local function detail(told: any): { Element }
	local row = told.row
	local app = past(row.id)
	local rows: { Element } = {
		ui.row {
			class = "agents-heading", shrink = false, align = "center",
			icon_button { icon = "arrow-left", size = "small", tooltip = "All sessions", msg = { selected = false } },
			small(if row.working then `Working for {spent(row.since)}` else `Idle for {spent(row.since)}`, if row.working then "accent" else nil),
		},
		ui.column {
			class = "agents-detail", shrink = false,
			ui.row { align = "center", dot(row.color, row.working), ui.column { grow = true, ui.text { row.title, weight = "semibold", wrap = true } } },
			small(`{row.project} · {row.app}`),
			small(`{spent(told.seconds)} of work since {told.started}`),
			app and ui.row { ui.button { "Carry On Here", small = true, variant = "outline", icon = "message-square", tooltip = "Go on with it as a chat in Simple", msg = { carry_on = row.id } } },
		},
	}
	if told.parent then
		add(rows, "Started by", { told.parent })
	end
	add(rows, "Started", told.children, told.children_count)
	add(rows, "Wrote with", told.with)
	return rows
end

local function toolbar(state: State, told: AgentMapNow?): Element
	local by = { { id = "project", label = "Projects" }, { id = "app", label = "Agents" } }
	return ui.row {
		class = "agents-bar", shrink = false, align = "center",
		segmented { small = true, event = "group", selected = state.group, options = by },
		ui.spacer(),
		told and ui.text { told.clock, size = "small", tone = if told.live then "muted" else "normal", weight = "medium" },
		icon_button { icon = if state.playing then "pause" else "play", size = "small", tooltip = if state.playing then "Pause" else `Play the last {if state.days == 1 then "day" else `{state.days} days`}`, msg = { playing = not state.playing } },
		ui.button { "Live", small = true, variant = if told and not told.live then "outline" else "ghost", disabled = told ~= nil and told.live, msg = { camera = "live" } },
		ui.spacer(),
		segmented { small = true, event = "days", selected = tostring(state.days), options = { { id = "1", label = "1 day" }, { id = "2", label = "2 days" }, { id = "7", label = "7 days" } } },
		icon_button { icon = "minus", size = "small", tooltip = "Zoom out", msg = { camera = "out" } },
		icon_button { icon = "plus", size = "small", tooltip = "Zoom in", msg = { camera = "in" } },
		icon_button { icon = "maximize", size = "small", tooltip = "Show all of it", msg = { camera = "fit" } },
	}
end

local CAMERAS: { [string]: any } = {
	live = { live = true }, fit = { fit = true }, ["in"] = { zoom_by = 1.4 }, out = { zoom_by = 1 / 1.4 },
}

return mod {
	title = "Agents",
	region = "activity",
	tab = { title = "Agents", icon = "waypoints" },
	guarded = true,
	styles = {
		[".agents-bar"] = { padding = { 8, 12 }, gap = 8, border = "bottom", border_color = "border" },
		[".agents-note"] = { padding = { 8, 12 } },
		[".agents-side"] = { padding = 8 },
		[".agents-heading"] = { padding = { 8, 8, 4, 8 }, gap = 6 },
		[".agents-row"] = { padding = { 6, 8 }, gap = 8, radius = 8 },
		[".agents-row:hover"] = { background = "list-hover" },
		[".agents-row:selected"] = { background = "accent/12" },
		[".agents-share"] = { background = "muted-foreground/15", radius = 999 },
		[".agents-detail"] = { padding = { 4, 8, 8, 8 }, gap = 8 },
	},

	init = function(previous: State?): State
		local was: any = previous or {}
		return {
			group = if was.group == "app" then "app" else "project",
			days = if was.days == 1 or was.days == 7 then was.days else 2,
			playing = false,
			-- Anything new makes the map ask, once it is drawn.
			stale = "first",
			told = 0,
			loaded = false,
		}
	end,

	update = function(state: State, msg: any): (any, any)
		if type(msg) ~= "table" then
			return nil, nil
		elseif msg.now then
			now = msg.now
			state.told += 1
		elseif msg.look ~= nil then
			return state, { { to = "provider:runs", msg = { look = true, days = DAYS } } }
		elseif msg.runs then
			state.error = msg.runs.error
			if msg.runs.board then
				board = msg.runs.board
				state.loaded = true
			end
			state.told += 1
		elseif msg.runs_stale then
			state.stale = msg.runs_stale
		elseif msg.group then
			state.group, state.only = msg.group, nil
		elseif msg.days then
			state.days = tonumber(msg.days) or 2
		elseif msg.only ~= nil then
			state.only = msg.only or nil
		elseif msg.selected ~= nil then
			state.selected = msg.selected or nil
		elseif msg.playing ~= nil then
			state.playing = msg.playing
		elseif msg.camera then
			local camera = table.clone(CAMERAS[msg.camera])
			camera.seq = ((state.camera and state.camera.seq) or 0) + 1
			state.camera = camera
		elseif msg.carry_on then
			-- The provider asks the shell, which opens it as a chat of its own.
			local app, id = past(msg.carry_on)
			return state, { { to = "provider:past", msg = { carry_on = { app = app, session = id } } } }
		elseif msg.error then
			state.error = msg.error
		end
		return state, nil
	end,

	view = function(state: State, app: any, props: any): Element
		-- Only the one the shell shows.
		if not (props and props.shown) then
			return ui.column {}
		elseif not ((app.capabilities or {})["agent-map"] and app.runs) then
			return empty_state { icon = "waypoints", title = "No map here", hint = "This build of Simple cannot draw it." }
		end
		local told = if state.loaded and state.told > 0 then now else nil
		local width = app.window.width or 0
		return ui.column {
			grow = true, gap = "none",
			toolbar(state, told),
			state.error and ui.row { class = "agents-note", shrink = false, ui.text { state.error, size = "small", tone = "danger", wrap = true } },
			ui.row {
				grow = true, gap = "none", align = "stretch",
				told and width >= BOTH and groups(state, told),
				ui.column {
					grow = true, gap = "none",
					not state.loaded and not state.error and ui.row { class = "agents-note", shrink = false, small "Reading what your agents did…" },
					ui.agent_map {
						id = "map", data = board, group = state.group, days = state.days, only = state.only,
						selected = state.selected, playing = state.playing, camera = state.camera, stale = state.stale,
					},
				},
				told and width >= ONE and ui.column {
					class = "agents-side", width = 270, shrink = false, scroll = true, gap = "none",
					table.unpack(if told.detail then detail(told.detail) else lists(told)),
				},
			},
		}
	end,
}
