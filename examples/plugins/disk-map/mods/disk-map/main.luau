-- What takes the space in a folder: a bar for the whole of it, a box for each
-- folder and file as large as the room it takes on the disk (or the same as a
-- list), and what could be freed. The `disk-window` component mounts it in the
-- windows agents write.
--
-- It is a mod of Simple's own, `guarded` and offering agents nothing, so what
-- is on the user's disk stays between it and them: the `diskmap` provider
-- (providers/diskmap) answers it alone, and neither the window that places it
-- nor an agent hears, sees or clicks any of it. It changes no file.

local disk_boxes = use "disk-boxes"
local look_of: any = disk_boxes { data = true }

type Props = { id: string, path: string }

type State = {
	-- As the window asked, to know when it asks for another.
	asked: string?,
	-- The folder gone into.
	at: string?,
	list: boolean,
	width: number?,
	height: number?,
	missing: boolean?,
	closed: boolean?,
	id: string,
	-- Counts what was heard and picked, so each draws.
	heard: number,
}

local DISK = "provider:diskmap"

local BRIEF = [==[- `use "disk-window"`: { id, path? = "~" }. What takes the space in a folder of theirs, measured live, as boxes as large as what they hold: they click one to go into it, switch to a list, and see what could be freed. For "what's taking the most space", "why is my disk full", "how big is my Downloads", write this window straight away, with no command first (`du` and the like): it measures by itself, and shows how far it is. Never draw such a chart of your own. You can't see what it shows, not with `look` either, so don't say what is large; if you need to know, ask, or measure one folder yourself. It deletes nothing. Use `tab = { title = "Disk", icon = "hard-drive", props = { chat = "right", width = 360 } }`.]==]

-- How much the map's size changes before its boxes are laid out again: between
-- those they stretch, being fractions of it.
local STEP = 12
-- How many things that could be freed show, and in a window narrower than
-- `NARROW` one less.
local FINDINGS = 3
local NARROW = 620
-- How many folders have a part of the bar, as many as there are colors, and how
-- many of them are named under it, on a line.
local PARTS = 8
local NAMED = 5

-- Why something could be freed, for people who don't know the words.
local REASONS: { [string]: { text: string, icon: string } } = {
	-- keep-sorted start
	["build_output"] = { text = "Made again by a build", icon = "hammer" },
	["package_store"] = { text = "Downloaded packages", icon = "package" },
	["regenerable"] = { text = "Made again when needed", icon = "refresh-cw" },
	["reinstallable"] = { text = "Can be installed again", icon = "package" },
	["snapshots"] = { text = "Old snapshots", icon = "history" },
	["temporary"] = { text = "Temporary files", icon = "clock" },
	["trash"] = { text = "In the trash", icon = "trash-2" },
	-- keep-sorted end
}

-- What the provider last said, and the path picked, by instance. Not in the
-- state, which Moonframe saves to disk: it is asked again at each launch.
local shown: { [string]: any } = {}
local picked: { [string]: string } = {}

local function viewport(state: State): any
	return if state.width and state.height then { width = state.width, height = state.height } else nil
end

local function look(state: State): { any }
	shown[state.id] = nil
	picked[state.id] = nil :: any
	state.closed = nil
	state.missing = nil
	return { { to = DISK, msg = { look = state.asked, focus = state.at, groups = true, reclaimable = true, viewport = viewport(state) } } }
end

-- What is at `path`, among the rows or the boxes, which go deeper.
local function entry_at(map: any, path: string?): any
	if not path then
		return nil
	end
	for _, list in { map.nodes or {}, map.tiles or {} } do
		for _, entry in list do
			if entry.path == path then
				return entry
			end
		end
	end
	return nil
end

local function go(state: State, path: string): { any }
	picked[state.id] = nil :: any
	return { { to = DISK, msg = { focus = path } } }
end

-- Up and down among what is in the folder shown, the largest first.
local function step(state: State, map: any, by: number)
	local nodes = map.nodes or {}
	if #nodes == 0 then
		return
	end
	local at = if by > 0 then 0 else #nodes + 1
	for index, node in nodes do
		if node.path == picked[state.id] then
			at = index
			break
		end
	end
	picked[state.id] = nodes[math.clamp(at + by, 1, #nodes)].path
	state.heard += 1
end

local function out(state: State, map: any): { any }?
	local crumbs = map.breadcrumbs or {}
	return if #crumbs > 1 then go(state, crumbs[#crumbs - 1].path) else nil
end

local function into(state: State, map: any): { any }?
	local entry = entry_at(map, picked[state.id])
	return if entry and entry.dir then go(state, entry.path) else nil
end

local function root_name(state: State, map: any): string
	return if state.asked == "~" then "Home folder" else map.root_name
end

local function notice(icon: string, title: string, message: string, action: string): Element
	local empty_state = use "empty-state"
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		empty_state { icon = icon, title = title, message = message, action = action, msg = "look" },
	}
end

local function top(state: State, map: any): Element
	local breadcrumbs = use "breadcrumbs"
	local icon_button = use "icon-button"
	local segmented = use "segmented"
	local crumbs: { any } = {}
	for index, crumb in map.breadcrumbs or {} do
		table.insert(crumbs, { label = if index == 1 then root_name(state, map) else crumb.name, id = crumb.path })
	end
	return ui.row {
		class = "disk-bar",
		height = 34,
		shrink = false,
		align = "center",
		gap = "small",
		ui.row { grow = true, gap = "none", scroll = "x", scrollbar = false, breadcrumbs { crumbs = crumbs, event = "go" } },
		segmented {
			small = true,
			selected = if state.list then "list" else "boxes",
			event = "show",
			options = {
				{ id = "boxes", icon = "layout-grid", tooltip = "Boxes" },
				{ id = "list", icon = "list", tooltip = "List" },
			},
		},
		if map.scanning
			then icon_button { icon = "x", size = "small", tooltip = "Stop Measuring", msg = "stop" }
			else icon_button { icon = "refresh-cw", size = "small", tooltip = "Measure Again", msg = "again" },
	}
end

-- A number of files, to read: "412,318".
local function count(number: number): string
	local text = string.format("%d", number)
	local grouped = string.gsub(string.reverse(text), "(%d%d%d)", "%1,")
	return (string.gsub(string.reverse(grouped), "^,", ""))
end

local function files(number: number): string
	return if number == 1 then "1 file" else `{count(number)} files`
end

local UNITS = { "B", "KiB", "MiB", "GiB", "TiB" }

-- A size as the provider writes them, for a sum it does not give.
local function size(bytes: number): string
	local unit = 1
	while bytes >= 1023.5 and unit < #UNITS do
		bytes /= 1024
		unit += 1
	end
	return string.format(if bytes < 9.95 and unit > 1 then "%.1f %s" else "%.0f %s", bytes, UNITS[unit])
end

local function at_root(map: any): boolean
	return #(map.breadcrumbs or {}) < 2
end

-- How much there is, and how full the disk is.
local function summary(state: State, map: any): Element
	local title, detail
	if map.total then
		title = map.total.allocated_label
		detail = `used in {if at_root(map) and state.asked == "~" then "your home folder" else "this folder"}, {files(map.total.files)}`
		if map.scanning then
			detail ..= ", measuring again…"
		elseif map.scanned_label then
			detail ..= `, measured {map.scanned_label}`
		end
	elseif map.progress then
		title = map.progress.bytes_label
		detail = `so far, {files(map.progress.files)}…`
	else
		title = if map.scanning then "Measuring…" else "Not measured"
		detail = if map.scanning then "" else "It was stopped before the end."
	end
	local volume = map.volume
	return ui.row {
		shrink = false,
		align = "end",
		ui.column {
			grow = true,
			gap = "none",
			ui.text { title, size = "headline", weight = "bold", truncate = true },
			ui.text { detail, size = "small", tone = "muted", truncate = true },
		},
		volume and ui.row {
			shrink = false,
			ui.text { `{volume.headline_label} free of {volume.total_label}`, size = "small", tone = "muted" },
		},
	}
end

-- Why what shows may not be what is there now.
local function trouble(map: any): string?
	if map.state == "error" then
		return "That folder can't be opened. It may be gone since this was measured."
	elseif map.freshness == "error" then
		return "It could not be measured again: these are the sizes from before."
	end
	return nil
end

-- The folder as one bar, by what is in it; at the top, the whole disk it is on.
local function bar(state: State, map: any): Element
	local parts: { any } = {}
	local names: { any } = {}
	local volume = map.volume
	local whole = if map.total then map.total.allocated else 0
	local used = whole
	if volume and at_root(map) then
		-- What is purgeable counts as free where the summary says so.
		used = math.max(whole, volume.total - volume.headline)
		whole = math.max(used, volume.total)
	end
	local left = 0
	local function add(bytes: number, color: string?, name: string, label: string, named: boolean)
		local width = if whole > 0 then bytes / whole else 0
		if width > 0.002 then
			table.insert(parts, ui.column {
				area = { left = left, top = 0, width = math.max(0.001, width - 0.0025), height = 1 },
				class = if color then "disk-part" else "disk-part disk-part-rest",
				tooltip = `{name}, {label}`,
				style = if color then { background = color :: any } else nil,
			})
		end
		left += width
		if named then
			table.insert(names, ui.row {
				gap = "small",
				align = "center",
				shrink = false,
				ui.column { class = if color then "disk-dot" else "disk-dot disk-part-rest", width = 8, height = 8, style = if color then { background = color :: any } else nil },
				ui.text { name, size = "small" },
				ui.text { label, size = "small", tone = "muted" },
			})
		end
	end
	local rest = if map.total then map.total.allocated else 0
	if map.total then
		for row, node in map.nodes or {} do
			if row > PARTS or node.allocated <= 0 then
				break
			end
			add(node.allocated, look_of.color(row), node.name, node.allocated_label, row <= NAMED)
			rest -= node.allocated
		end
		if rest > 0 and rest / math.max(1, map.total.allocated) > 0.002 then
			add(rest, look_of.color(nil), "Others", size(rest), false)
		end
	end
	local elsewhere = used - (if map.total then map.total.allocated else 0)
	if map.total and elsewhere > 0 then
		add(elsewhere, nil, "Rest of the disk", size(elsewhere), true)
	end
	return ui.column {
		shrink = false,
		style = { gap = 10 },
		ui.column { class = "disk-whole", height = 24, gap = "none", table.unpack(parts) },
		#names > 0 and ui.row { class = "disk-names", wrap = true, table.unpack(names) },
	}
end

local function rows(state: State, map: any): Element
	local nodes = map.nodes or {}
	-- The provider lists the largest; the rest is one row, to say it is there.
	local other = map.other
	local largest = if nodes[1] then math.max(1, nodes[1].allocated) else 1
	local at: number? = nil
	for index, node in nodes do
		if node.path == picked[state.id] then
			at = index
			break
		end
	end
	return ui.list {
		id = "disk-list",
		grow = true,
		count = #nodes + (if other then 1 else 0),
		row_height = 36,
		scroll_to = at,
		row = function(index: number)
			local node = nodes[index]
			if not node then
				return ui.row {
					key = "row-other",
					class = "disk-row-other",
					align = "center",
					ui.icon { name = "ellipsis", size = "small", tone = "muted" },
					ui.row { grow = true, ui.text { `{count(other.count)} smaller ones`, tone = "muted", truncate = true } },
					ui.row { width = 76, shrink = false, justify = "end", ui.text { other.allocated_label, size = "small", tone = "muted" } },
				}
			end
			local share = math.clamp(node.allocated / largest, 0, 1)
			local color: any = look_of.color(index)
			return ui.row {
				key = `row-{index}`,
				class = "disk-row",
				align = "center",
				selected = node.path == picked[state.id],
				msg = { diskmap_pick = node.path },
				ui.icon { name = look_of.icon(node), size = "small", style = { color = color } },
				ui.row { grow = true, ui.text { node.name, truncate = true } },
				node.reclaimable and ui.icon { name = "sparkles", size = "small", tone = "warning" },
				ui.row {
					width = 160,
					height = 6,
					shrink = false,
					ui.column { width = math.max(3, math.floor(share * 160)), height = 6, style = { background = color, radius = 3 } },
				},
				ui.row { width = 76, shrink = false, justify = "end", ui.text { node.allocated_label, size = "small", weight = "medium" } },
			}
		end,
	}
end

-- The folder it is in and its name, as many are called `target`; its name alone
-- right in the folder shown.
local function place(path: string, shown_in: string): string
	-- On Windows both separate; elsewhere a name may have a backslash in it.
	local cut = if string.sub(path, 1, 1) == "/" then "/" else "/\\"
	local name = string.match(path, `([^{cut}]+)$`) or path
	if string.sub(path, 1, -#name - 2) == shown_in then
		return name
	end
	return string.match(path, `([^{cut}]+[{cut}][^{cut}]+)$`) or path
end

-- The one picked, and what to do with it.
local function chosen(state: State, map: any, entry: any): Element
	local detail = entry.allocated_label
	local whole = map.total and map.total.allocated or 0
	if whole > 0 then
		detail ..= `, {math.floor(entry.allocated / whole * 100 + 0.5)}% of what is here`
	end
	if entry.dir then
		detail ..= `, {files(entry.files)}`
	end
	local row = entry.group
	for index, node in map.nodes or {} do
		if node.path == entry.path then
			row = index
		end
	end
	return ui.row {
		class = "disk-card",
		grow = true,
		align = "center",
		ui.column {
			class = "disk-badge",
			width = 32,
			height = 32,
			shrink = false,
			align = "center",
			justify = "center",
			style = { background = look_of.color(row) },
			ui.icon { name = look_of.icon(entry), style = { color = "#ffffff" } },
		},
		ui.column {
			grow = true,
			gap = "none",
			ui.text { entry.name, weight = "medium", truncate = true },
			ui.text { detail, size = "small", tone = "muted", truncate = true },
		},
		ui.button { "Show in Folder", small = true, variant = "ghost", msg = "reveal" },
		entry.dir and ui.button { "Look Inside", small = true, variant = "primary", msg = "into" },
	}
end

-- What could be freed, or the one picked. Always as high, or a click would move
-- the boxes from under the next one.
local function foot(state: State, map: any): Element
	local entry = entry_at(map, picked[state.id])
	local findings = map.findings or {}
	local title = if entry then "Picked" elseif #findings > 0 then "Could be freed" else ""
	local cards: { any } = {}
	if entry then
		cards = { chosen(state, map, entry) }
	else
		local most = if (state.width or NARROW) < NARROW then FINDINGS - 1 else FINDINGS
		for index = 1, math.min(#findings, most) do
			local found = findings[index]
			local why = REASONS[found.kind] or { text = found.reason, icon = "sparkles" }
			table.insert(cards, ui.row {
				class = "disk-card disk-finding",
				grow = true,
				align = "center",
				msg = { go = found.path },
				tooltip = found.path,
				ui.column {
					class = "disk-badge disk-badge-free",
					width = 32,
					height = 32,
					shrink = false,
					align = "center",
					justify = "center",
					ui.icon { name = why.icon :: any, size = "small", tone = "warning" },
				},
				ui.column {
					grow = true,
					gap = "none",
					ui.text { place(found.path, map.focus), weight = "medium", truncate = true },
					ui.text { why.text, size = "small", tone = "muted", truncate = true },
				},
				ui.row { shrink = false, ui.text { found.bytes_label, weight = "bold" } },
			})
		end
	end
	if #cards == 0 then
		cards = { ui.text { "Click a box to see what it is, and again to go into it.", size = "small", tone = "muted", truncate = true } }
	end
	return ui.column {
		height = 84,
		shrink = false,
		gap = "small",
		ui.text { title, size = "small", weight = "medium" },
		ui.row { grow = true, gap = "small", align = "center", table.unpack(cards) },
	}
end

return mod<<State>> {
	title = "Disk",
	guarded = true,

	styles = {
		[".disk-bar"] = { padding = { 0, 8 }, border = "bottom", border_color = "border" },
		[".disk-body"] = { padding = { 16, 11, 14, 11 }, gap = 10 },
		-- As far from the edge as the boxes, which keep a gap around them.
		[".disk-inset"] = { padding = { 0, 7 } },
		[".disk-whole"] = { background = "muted", radius = 6 },
		[".disk-part"] = { radius = 5 },
		[".disk-part-rest"] = { background = "muted-foreground/35" },
		[".disk-dot"] = { radius = 4 },
		[".disk-names"] = { gap = 14 },
		[".disk-card"] = { padding = { 9, 12 }, gap = 10, radius = 10, background = "card", border = "all", border_color = "border" },
		[".disk-finding:hover"] = { background = "list-hover" },
		[".disk-badge"] = { radius = 8 },
		[".disk-badge-free"] = { background = "#f59e0b/18" },
		[".disk-row"] = { padding = { 0, 8 }, radius = 6, gap = 10 },
		[".disk-row-other"] = { padding = { 0, 8 }, gap = 10 },
		[".disk-row:hover"] = { background = "list-hover" },
		[".disk-row:selected"] = { background = "accent/15" },
	},

	init = function(previous: any, props: Props?)
		local state = previous or {}
		state.id = if props then props.id else ""
		state.list = state.list == true
		state.heard = state.heard or 0
		-- Loaded, not mounted: nothing to show; tell new chats how to place it.
		if props == nil then
			return state, { { to = "app:brief", msg = { text = BRIEF, window = true } } }
		end
		if props.path == nil then
			return state
		end
		if state.asked ~= props.path then
			state.asked = props.path
			state.at = nil
		end
		return state, look(state)
	end,

	update = function(state, msg)
		if msg == "look" then
			return state, look(state)
		elseif type(msg) == "table" and msg.missing then
			state.missing = true
			return state
		elseif type(msg) == "table" and msg.map ~= nil then
			state.heard += 1
			state.closed = msg.map == false
			state.missing = nil
			shown[state.id] = if msg.map then msg.map else nil
			if msg.map and msg.map.total then
				state.at = msg.map.focus
			end
			return state
		elseif type(msg) == "table" and msg.measured then
			local wide, high = math.abs(msg.width - (state.width or 0)), math.abs(msg.height - (state.height or 0))
			if msg.width <= 0 or msg.height <= 0 or (wide < STEP and high < STEP) then
				return
			end
			state.width, state.height = msg.width, msg.height
			return state, if state.closed or state.missing then nil else { { to = DISK, msg = { viewport = viewport(state) } } }
		end
		local map = shown[state.id]
		if not map then
			return
		elseif msg == "again" then
			picked[state.id] = nil :: any
			return state, { { to = DISK, msg = { rescan = map.root, focus = state.at or map.focus } } }
		elseif msg == "stop" then
			return state, { { to = DISK, msg = { cancel = true } } }
		elseif msg == "previous" or msg == "next" then
			step(state, map, if msg == "next" then 1 else -1)
			return state
		elseif msg == "out" then
			return state, out(state, map)
		elseif msg == "into" then
			return state, into(state, map)
		elseif msg == "reveal" then
			local path = picked[state.id]
			return state, if path then { { to = DISK, msg = { reveal = path } } } else nil
		elseif type(msg) ~= "table" then
			return
		elseif msg.show then
			state.list = msg.show == "list"
			return state
		elseif msg.go then
			return state, go(state, msg.go)
		elseif msg.diskmap_pick then
			-- A second click on a folder goes into it.
			if picked[state.id] == msg.diskmap_pick then
				return state, into(state, map)
			end
			picked[state.id] = msg.diskmap_pick
			state.heard += 1
			return state
		end
	end,

	view = function(state, _, props: Props?)
		if props == nil then
			return ui.column { grow = true }
		elseif state.missing then
			return notice("folder-x", "It is not there", `{props.path} is not on this computer, or can't be read.`, "Look Again")
		elseif state.closed then
			return notice("hard-drive", "This map was not looked at for a while", "Others were opened since.", "Show It Again")
		end
		local map = shown[state.id]
		if not map then
			return ui.column { grow = true }
		elseif map.state == "error" and not map.total then
			return notice("folder-x", "It could not be measured", tostring(map.error or ""), "Try Again")
		end
		local why = if map.total then trouble(map) else nil
		return ui.column {
			grow = true,
			gap = "none",
			keys = {
				up = "previous",
				down = "next",
				left = "out",
				right = "into",
				enter = "into",
				["secondary-up"] = "out",
			},
			top(state, map),
			ui.column {
				class = "disk-body",
				grow = true,
				ui.column { class = "disk-inset", shrink = false, style = { gap = 14 }, summary(state, map), bar(state, map) },
				why and ui.row {
					class = "disk-inset",
					shrink = false,
					gap = "small",
					align = "center",
					ui.icon { name = "triangle-alert", size = "small", tone = "warning" },
					ui.text { why, size = "small", truncate = true },
				},
				if state.list and map.total
					then ui.column { class = "disk-inset", grow = true, rows(state, map) }
					else disk_boxes { tiles = map.tiles or {}, selected = picked[state.id], measure = { measured = true } },
				(map.errors or 0) > 0 and not map.scanning and ui.text {
					class = "disk-inset",
					`{count(map.errors)} folders or files could not be read, and are not counted.`,
					size = "small",
					tone = "muted",
				},
				ui.column { class = "disk-inset", shrink = false, foot(state, map) },
			},
		}
	end,
}
