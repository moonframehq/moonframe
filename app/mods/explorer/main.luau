-- The project's files as a tree in the left sidebar, as in an editor:
-- folders first, chevrons and folder icons, file icons by type, and
-- git-ignored entries dimmed. The `files` provider lists the root and each
-- open folder; opening one tells it which to list. Choosing a file tells the
-- editor and the inspector, by returning sends from `update`.

local file_icon = use "file-icon"

-- Blue folders stand apart from the file type icons.
local FOLDER = "#519de3"
-- Pixels each level of the tree steps in.
local INDENT = 12
-- Each row's height: the tree is a `ui.list`, which builds only the rows
-- that show, so a large project costs what a screenful does.
local ROW_HEIGHT = 24
local SIZE_MIN_WIDTH = 240

-- One declaration for folding/unfolding the workspace root drives the root row
-- click, the shell View menu item, and WindowAgent semantic dispatch.
local toggle_root = ui.declare_action {
	action = "explorer.toggle_root",
	id = "root",
	effects = {},
	available = function(ready: boolean): (boolean, "available" | "unavailable")
		if not ready then
			return false, "unavailable"
		end
		return true, "available"
	end,
}

type State = {
	-- Open folders, by path from the root.
	open: { [string]: boolean? },
	-- The root folded away.
	collapsed: boolean,
	-- The chosen file, by path.
	selected: string?,
	selectedRoot: string?,
	query: string,
	cursor: number?,
	paneWidth: number?,
}

-- Read the immutable decision's flags once, outside the virtual row loop.
type SizeColumn = { decision: WidthDecision, shown: boolean, fixed: boolean }

-- The explorer's box: a panel in the sidebar; in a tab, which frames it
-- already (`props.framed`), a bare column, so no second border. The list
-- in it scrolls itself.
local function frame(column: SizeColumn?, children: { any })
	if column then
		if not column.fixed then
			-- Include padding, but stop measuring at the size threshold so a
			-- wider pane can resize without rebuilding rows. Only the empty
			-- strip needs scroll for measure, so the list keeps the wheel.
			table.insert(children, ui.row {
				float = { left = 0, right = 0, top = 0 },
				height = 0,
				max_width = SIZE_MIN_WIDTH,
				scroll = true,
				scrollbar = false,
				measure = { pane = true },
			})
		end
		return ui.column { grow = true, gap = "none", padding = "small", table.unpack(children) }
	end
	return ui.panel {
		title = "Explorer",
		grow = true,
		gap = "none",
		padding = "small",
		table.unpack(children),
	}
end

-- One line of the tree, as data: a file or folder at a depth, or a folder
-- the provider has not listed yet.
type Line = {
	path: string,
	depth: number,
	entry: FileEntry?,
	open: boolean?,
}

-- The built-in editor opens Markdown. Other files still support selection.
local function editable(path: string): boolean
	local ext = string.match(string.lower(path), "%.([^.]+)$")
	return ext == "md" or ext == "markdown" or ext == "mdx"
end

local function activate(at: Line, root: string): Data
	if at.entry and at.entry.dir then
		return { toggle = at.path, root = root }
	end
	if editable(at.path) then
		return { open = at.path, root = root }
	end
	return { select = at.path, root = root }
end

-- A run references the provider array directly. Only expanded folders split
-- runs. A closed tree costs one run even when the directory is huge.
type Run = {
	last: number,
	offset: number,
	dir: string,
	depth: number,
	entries: { FileEntry }?,
}

-- Native providers search on a worker and return another virtual list.
-- Keep the table path for recordings and apps supplying ordinary lists.
local function rows(files: Files, state: State, owner: string)
	if files.filters and state.query ~= "" then
		local result = files.filters[owner]
		if not result or result.query ~= state.query then
			return 0, function(_index: number): Line
				return { path = "", depth = 0 }
			end, true
		end
		local function match(index: number): Line
			local entry = result.rows[index]
			local parent = entry.parent or ""
			local path = if parent == "" then entry.name else `{parent}/{entry.name}`
			return { path = path, depth = 0, entry = entry, open = state.open[path] }
		end
		return #result.rows, match, false
	end
	local runs: { Run } = {}
	local count = 0
	local query = string.lower(state.query)
	local function add(dir: string, depth: number)
		local entries = files.dirs[dir]
		local function append(first: number, last: number)
			if first > last then
				return
			end
			local offset = first - count - 1
			count += last - first + 1
			table.insert(runs, { last = count, offset = offset, dir = dir, depth = depth, entries = entries })
		end
		if not entries then
			if query == "" then
				append(1, 1)
			end
			return
		end
		local first = 1
		if files.expanded then
			for _, i in files.expanded[dir] or {} do
				local name = entries[i].name
				local path = if dir == "" then name else `{dir}/{name}`
				if state.open[path] then
					append(first, i)
					first = i + 1
					add(path, depth + 1)
				end
			end
		elseif query ~= "" or next(state.open) then
			for i, entry in entries do
				-- The provider always sorts directories before files.
				if not entry.dir and query == "" then
					break
				end
				local path = if dir == "" then entry.name else `{dir}/{entry.name}`
				local expanded = entry.dir and state.open[path]
				local hidden = query ~= "" and not string.find(string.lower(entry.name), query, 1, true)
				if hidden or expanded then
					append(first, if hidden then i - 1 else i)
					first = i + 1
					if expanded then
						add(path, depth + 1)
					end
				end
			end
		end
		append(first, #entries)
	end
	add("", 0)

	local function at(index: number): Line
		local lo, hi = 1, #runs
		while lo < hi do
			local mid = math.floor((lo + hi) / 2)
			if runs[mid].last < index then
				lo = mid + 1
			else
				hi = mid
			end
		end
		local run = runs[lo]
		local entry = run.entries and run.entries[index + run.offset]
		local path = run.dir
		if entry then
			path = if path == "" then entry.name else `{path}/{entry.name}`
		end
		return { path = path, depth = if query == "" then run.depth else 0, entry = entry, open = state.open[path] }
	end
	return count, at, false
end

local function sizeLabel(bytes: number): string
	if bytes < 1000 then
		return `{bytes} B`
	end
	for _, unit in { "KB", "MB", "GB", "TB" } do
		bytes /= 1000
		if bytes < 1000 or unit == "TB" then
			return string.format(if bytes < 10 then "%.1f %s" else "%.0f %s", bytes, unit)
		end
	end
	return ""
end

local function sizeCell(bytes: number, column: SizeColumn)
	local label = if column.shown then ui.text { sizeLabel(bytes), size = "small", tone = "muted" } else nil
	if not column.fixed then
		return label
	end
	-- Keep one full-height slot. Replacing its text with flexible space
	-- avoids both an outgoing label and a new label growing from zero.
	return ui.row {
		self_align = "stretch",
		align = "stretch",
		grow = not column.shown,
		shrink = false,
		label or ui.spacer(),
	}
end

local function line(
	state: State,
	at: Line,
	root: string,
	cursor: boolean,
	framed: boolean,
	indexed: boolean,
	column: SizeColumn?
)
	local entry = at.entry
	if not entry then
		return ui.row {
			class = "tree-row",
			ui.row { width = INDENT * at.depth + 16 },
			ui.text { if indexed then "Folder unavailable" else "…", tone = "muted", size = "small" },
		}
	end
	local icon, lead
	if entry.dir then
		icon = ui.icon { name = if at.open then "folder-open" else "folder", style = { color = FOLDER } }
		lead = ui.icon {
			name = if at.open then "chevron-down" else "chevron-right",
			class = "tree-chevron",
			size = "small",
		}
	else
		icon = file_icon { name = entry.name }
		-- Where a folder's chevron goes, so names line up.
		lead = ui.row { width = 14 }
	end
	local classes = { "tree-row" }
	local selection = if state.cursor
		then ui.selection("keyboard_cursor", cursor)
		else ui.selection("selected_item", at.path == state.selected and state.selectedRoot == root)
	if selection.selected then
		table.insert(classes, "tree-selected")
	end
	if entry.ignored then
		table.insert(classes, "tree-ignored")
	end
	local canOpen = not entry.dir and editable(at.path)
	local selectFile = not entry.dir and (framed or not canOpen)
	local action = if entry.dir then (if at.open then "collapse" else "expand") elseif selectFile then "select" else "open"
	local bytes = entry.size
	local size = if bytes and column and (column.shown or column.fixed) then sizeCell(bytes, column) else nil
	return ui.row {
		class = classes,
		selection = selection,
		layout = if bytes and column then column.decision else nil,
		accessibility_label = at.path,
		semantic = { action = "explorer." .. action, id = root .. "/" .. at.path },
		tooltip = at.path,
		align = "center",
		msg = if selectFile then { select = at.path, root = root } else activate(at, root),
		pointer = if framed and canOpen then { activate = at.path, root = root } else nil,
		ui.row { width = INDENT * at.depth },
		lead,
		icon,
		ui.text { if state.query ~= "" then at.path else entry.name, truncate = true },
		if size then ui.spacer() else nil,
		size,
	}
end

-- Matches the verified sender key the native files provider uses for this
-- explorer instance (`explorer` in the sidebar, `explorer#<id>` in a tab).
local function view_key(props: any): string
	local id = props and props.id
	return if id and id ~= "" then `explorer#{id}` else "explorer"
end

-- Tells the provider which folders this explorer has open, one path per
-- line. The provider keys each explorer view by its verified window and
-- sender, so each sidebar or tab explorer keeps its own folders and filter.
local function list_open(state: State, props: any): { any }
	local paths = {}
	for path in state.open do
		table.insert(paths, path)
	end
	table.sort(paths)
	local request = {
		open = table.concat(paths, "\n"),
		query = state.query,
		sizes = props and props.framed or false,
	}
	return { { to = "provider:files", msg = request } }
end

return mod {
	region = "left",
	title = "Explorer",
	-- Offered by tab bars' + menu: each tab is an explorer of its own.
	tab = { title = "Files", icon = "folder", props = { sizeMinWidth = SIZE_MIN_WIDTH } },

	styles = {
		[".tree-row"] = { padding = { 2, 6 }, radius = 4, gap = 4 },
		[".tree-row:hover"] = { background = "list-hover" },
		[".tree-selected"] = { background = "accent/15" },
		[".tree-selected:hover"] = { background = "accent/20" },
		[".tree-ignored"] = { opacity = 0.5 },
		[".tree-root"] = { padding = { 4, 6 }, radius = 4, gap = 4 },
		[".tree-root:hover"] = { background = "list-hover" },
		[".tree-root-label"] = { size = "small", weight = "bold" },
		[".tree-chevron"] = { color = "muted-foreground" },
	},

	init = function(previous: State?, props): (State, { any }?)
		local state: State = {
			open = previous and previous.open or {},
			collapsed = previous and previous.collapsed or false,
			selected = previous and previous.selected,
			selectedRoot = previous and previous.selectedRoot,
			query = previous and previous.query or "",
			cursor = previous and previous.cursor,
			paneWidth = previous and previous.paneWidth,
		}
		-- Folders open before a reload or a relaunch are listed again: a
		-- new provider lists only the root.
		local needs = next(state.open) or state.query ~= "" or (props and props.framed)
		return state, if needs then list_open(state, props) else nil
	end,

	update = function(state: State, msg, props)
		if type(msg) ~= "table" then
			return
		end
		if msg.pane and type(msg.width) == "number" then
			state.paneWidth = msg.width
			return
		elseif msg.filter or msg.clear then
			state.query = if msg.clear then "" else msg.value or ""
			state.cursor = if state.query ~= "" then 1 else nil
			state.collapsed = false
			return state, list_open(state, props)
		elseif msg.move then
			state.cursor = msg.move
			return
		elseif msg.activate then
			if msg.phase ~= "down" or msg.clicks ~= 2 or msg.button ~= "left" then
				return
			end
			msg = { open = msg.activate, root = msg.root }
		end
		if msg.toggle then
			state.open[msg.toggle] = if state.open[msg.toggle] then nil else true
			return state, list_open(state, props)
		elseif msg.collapse ~= nil or toggle_root.matches(msg) then
			state.collapsed = not state.collapsed
		elseif msg.select then
			state.cursor = nil
			state.selected = msg.select
			state.selectedRoot = msg.root
		elseif msg.open then
			state.cursor = nil
			state.selected = msg.open
			state.selectedRoot = msg.root
			-- With the project it is in: the project follows the terminal,
			-- and a tab keeps the file it opened.
			return state, { { to = "editor", msg = { open = msg.open, root = msg.root } } }
		end
	end,

	view = function(state: State, app, props)
		local framed = props and props.framed or false
		-- Decide once for the pane, including when no label will be built.
		local decision = if framed then ui.width_decision {
			feature = "file_size",
			public = true,
			minimum = SIZE_MIN_WIDTH,
			constant = "SIZE_MIN_WIDTH",
			prop = props.paneWidth,
			band = props.showSizes,
			measured = state.paneWidth,
		} else nil
		local column = if decision then { decision = decision, shown = decision.shown, fixed = decision.fixed } else nil
		local files = app.files
		if not files then
			return frame(column, { ui.text { "Loading files…", tone = "muted" } })
		end
		if not files.available then
			return frame(column, { ui.text { files.reason or "No files to show.", tone = "muted" } })
		end

		local root = toggle_root.row(files.available, ui.row {
			class = "tree-root",
			align = "center",
			ui.icon {
				name = if state.collapsed then "chevron-right" else "chevron-down",
				class = "tree-chevron",
				size = "small",
			},
			ui.text { string.upper(files.root), class = "tree-root-label", truncate = true },
			if files.partial then ui.text { "Partial listing", size = "small", tone = "muted" } else nil,
		})
		if state.collapsed then
			return frame(column, { root })
		end
		local count, at, pending = rows(files, state, view_key(props))
		local cursor = math.min(state.cursor or 0, count)
		local current = if cursor > 0 then at(cursor) else nil
		local previous = { move = math.max(1, cursor - 1) }
		local following = { move = math.max(1, math.min(count, cursor + 1)) }
		local choose = if current and current.entry then activate(current, files.path) else nil
		local search = ui.input {
			id = "filter",
			value = state.query,
			placeholder = "Filter visible files",
			change = { filter = true },
			keys = { escape = { clear = true }, up = previous, down = following },
			submit = choose,
		}
		if count == 0 then
			return frame(column, {
				root,
				search,
				ui.text { if pending then "Filtering…" elseif state.query == "" then "Empty folder" else "No matching files", tone = "muted" },
			})
		end
		return frame(column, {
			root,
			search,
			ui.list {
				id = "tree",
				count = count,
				row_height = ROW_HEIGHT,
				scroll_to = if cursor > 0 then cursor else nil,
				row = function(index)
					return line(state, at(index), files.path, index == cursor, framed, files.expanded ~= nil, column)
				end,
			},
		})
	end,
}
