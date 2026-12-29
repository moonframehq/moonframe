-- The user's folders as columns side by side, and a look at the file picked.
-- The `folder-window` component mounts it in the windows agents write.
--
-- It is a mod of Simple's own, `guarded` and offering agents nothing, so what
-- is on the user's disk stays between it and them: the `folders` provider
-- (providers/folders) answers it alone, and neither the window that places it
-- nor an agent hears, sees or clicks any of it. It changes no file.
--
-- What it shows is `root`, the folder it was asked for, down to `at`, the
-- last one opened, and `file`, the one picked there.

local file_columns = use "file-columns"
local file_preview = use "file-preview"
local empty_state = use "empty-state"
local file_icon = use "file-icon"
local icon_button = use "icon-button"

type Props = { id: string, path: string }

type State = {
	-- As the window asked, to know when it asks for another.
	asked: string?,
	root: string?,
	at: string?,
	file: string?,
	-- Set as `file` was picked by its path, and is not found among the rows yet.
	seeking: boolean?,
	hidden: boolean,
	missing: boolean?,
	closed: boolean?,
	id: string,
	-- Counts what was heard, so each draws.
	heard: number,
}

local FOLDERS = "provider:folders"

local BRIEF = [==[- `use "folder-window"`: { id, path = "~/Downloads" }. Any folder of theirs, live, as the Finder's columns: they walk through it, see a preview of the file they pick, and open it in its own app. `path` may be a file: its folder shows, with it picked. When they say "open ..." and name a folder or a file, write this window straight away with your best guess of the path (`~/Downloads`, `~/Desktop`, `~/Documents`), with no command first: it says so itself when nothing is there. What is in it stays between the app and them: you can't see it, not with `look` either, so don't say what is there; if you need to know, ask, or list the folder yourself, which asks them. It moves, renames and deletes nothing. Use `tab = { title = "Downloads", icon = "folder", props = { chat = "right", width = 360 } }`. For a coding project use `project-window`.]==]

-- Folders over the last that are listed too; the provider takes six more.
local MOST_OVER = 5

-- What the provider last said, and the row picked, by instance. Not in the
-- state, which Moonframe saves to disk: it is asked again at each launch.
local shown: { [string]: any } = {}
local rows: { [string]: number } = {}
-- The revision of the list the file was picked in: its picture is asked for by
-- both, and let go of when the list changes.
local picked_in: { [string]: any } = {}

local function parent(path: string): string
	local over = string.match(path, "^(.*)/[^/]+$")
	return if over and over ~= "" then over else "/"
end

local function name(path: string): string
	return string.match(path, "([^/]+)$") or path
end

local function within(path: string, root: string): boolean
	return path == root or root == "/" or string.sub(path, 1, #root + 1) == `{root}/`
end

-- The folders shown, from `root` down to `at`, the deepest few.
local function chain(state: State): { string }
	local out: { string } = {}
	local path = state.at
	while path and #out <= MOST_OVER do
		table.insert(out, 1, path)
		if path == state.root or path == "/" then
			break
		end
		path = parent(path)
	end
	return out
end

local function directory(state: State, path: string?): any
	local fs = shown[state.id]
	return if fs and path then fs.directories[path] else nil
end

local function look(state: State): { any }
	shown[state.id] = nil
	state.closed = nil
	state.missing = nil
	return { { to = FOLDERS, msg = { look = state.asked } } }
end

-- Asks for what the folders shown are now, and the file picked.
local function open(state: State, path: string, file: string?): { any }
	if not within(path, state.root or path) then
		state.root = path
	end
	state.at = path
	state.file = file
	rows[state.id] = nil :: any
	state.seeking = file ~= nil
	local over = chain(state)
	table.remove(over)
	return { { to = FOLDERS, msg = { open_dir = path, watch = over, preview = file or false } } }
end

-- Lists can be very long, so only this many rows are looked through here.
local MOST_ROWS = 4000

-- The row of `path` in a folder; `guess` when that is right. Past `MOST_ROWS`
-- it is `find` that says.
local function row_of(entries: any, path: string, guess: number?): number?
	if guess and entries[guess] and entries[guess].path == path then
		return guess
	end
	for index = 1, math.min(#entries, MOST_ROWS) do
		if entries[index].path == path then
			return index
		end
	end
	return nil
end

-- Has the provider look through all of a list: it answers `found`, with `by`.
local function find(path: string, by: number?): { any }
	return { { to = FOLDERS, msg = { find = path, by = by } } }
end

-- Picks the file at `index` of the last folder.
local function pick(state: State, index: number): { any }
	local dir = directory(state, state.at)
	local entry = dir and dir.entries and dir.entries[index]
	if not entry then
		return {}
	end
	state.file = entry.path
	state.seeking = nil
	rows[state.id] = index
	picked_in[state.id] = dir.revision
	return {
		{ to = FOLDERS, msg = { preview = entry.path, stepping = true } },
		-- By row and revision: what the picture of it is made from.
		{ to = FOLDERS, msg = { thumbs = { selected = index, revision = dir.revision } } },
	}
end

-- The arrows, as in the Finder: up and down among what is beside the one
-- picked, right into it, left out of it. A folder picked is the one open.
local function step(state: State, by: number): { any }
	local at = state.at :: string
	local inside = state.file ~= nil
	local folder = if inside then at else parent(at)
	if not inside and at == state.root then
		-- Nothing picked yet: the first there is.
		folder = at
		by = 1
	end
	local dir = directory(state, folder)
	local entries = dir and dir.entries
	if not entries or #entries == 0 then
		return {}
	end
	local current = if folder == at and not inside then 0 else row_of(entries, (state.file or at), rows[state.id])
	if not current and #entries > MOST_ROWS then
		return find(state.file or at, by)
	end
	local index = math.clamp((current or 0) + by, 1, #entries)
	local entry = entries[index]
	local sends
	if entry.dir then
		sends = open(state, entry.path)
	elseif folder == at then
		sends = pick(state, index)
	else
		sends = open(state, folder, entry.path)
	end
	rows[state.id] = index
	return sends
end

-- The file is gone, or hidden: the folder is what is left to show.
local function lost(state: State): { any }
	state.seeking = nil
	state.file = nil
	return { { to = FOLDERS, msg = { preview = false } } }
end

-- Where the provider found what `find` asked for, unless another was picked.
local function found(state: State, msg: any): { any }
	if msg.found ~= (state.file or state.at) then
		return {}
	end
	local dir = directory(state, parent(msg.found))
	local entry = msg.index and dir and dir.entries and dir.entries[msg.index]
	if msg.by then
		if not entry or entry.path ~= msg.found then
			return {}
		end
		rows[state.id] = msg.index
		return step(state, msg.by)
	elseif not state.seeking then
		return {}
	elseif not msg.index then
		return lost(state)
	elseif entry and entry.path == msg.found then
		return pick(state, msg.index)
	end
	-- The list changed meanwhile.
	return find(msg.found)
end

local function heard(state: State, msg: any): { any }
	state.heard += 1
	if msg.missing then
		state.missing = true
		return {}
	elseif msg.folder == false then
		state.closed = true
		shown[state.id] = nil
		return {}
	end
	local fs = msg.folder
	local first = shown[state.id] == nil
	shown[state.id] = fs
	state.missing = nil
	if fs.error and fs.path ~= state.at and not first then
		-- The folder it was in is gone: back to the one asked for.
		state.root = msg.root
		local sends = open(state, msg.root)
		table.insert(sends, 1, { to = FOLDERS, msg = { clear_error = true } })
		return sends
	end
	if first then
		-- Back where the user was, if that is in what was asked for.
		if not state.root or not state.at then
			state.root = msg.root
			state.at = msg.root
			state.file = msg.file
		end
		local sends = open(state, state.at :: string, state.file)
		if state.hidden then
			table.insert(sends, { to = FOLDERS, msg = { show_hidden = true } })
		end
		return sends
	end
	local dir = directory(state, state.at)
	if state.file and fs.path == state.at and dir and dir.entries and not dir.partial then
		if not state.seeking and dir.revision == picked_in[state.id] then
			return {}
		end
		state.seeking = true
		local index = row_of(dir.entries, state.file)
		if index then
			return pick(state, index)
		end
		return if #dir.entries > MOST_ROWS then find(state.file) else lost(state)
	end
	return {}
end

local function notice(icon: string, title: string, message: string, action: string): Element
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		empty_state { icon = icon :: any, title = title, message = message, action = action, msg = "look" },
	}
end

-- Folders are the Finder's blue, to tell them from files at a glance.
local function icon(entry: any, lit: boolean): Element
	if lit then
		return ui.icon { name = if entry.dir then "folder" else "file" }
	elseif entry.dir then
		return ui.icon { name = "folder", class = "folder-icon" }
	end
	return file_icon { name = entry.name }
end

-- Where this is: each folder a click away, and the ones over the first.
local function bar(state: State, folders: { string }): Element
	local crumbs: { any } = {}
	for at, path in folders do
		if at > 1 then
			table.insert(crumbs, ui.icon { name = "chevron-right", size = "small", tone = "muted" })
		end
		table.insert(crumbs, ui.row {
			class = "folder-crumb",
			msg = { go = path },
			tooltip = path,
			ui.text { name(path), size = "small", truncate = true, tone = if at < #folders then "muted" else nil },
		})
	end
	return ui.row {
		class = "folder-bar",
		height = 34,
		shrink = false,
		align = "center",
		gap = "small",
		icon_button { icon = "arrow-up", size = "small", tooltip = "Enclosing Folder", disabled = folders[1] == "/" and #folders == 1, msg = "up" },
		ui.row { grow = true, gap = "none", align = "center", scroll = "x", scrollbar = false, table.unpack(crumbs) },
		icon_button { icon = if state.hidden then "eye" else "eye-off", size = "small", tooltip = if state.hidden then "Hide Hidden Files" else "Show Hidden Files", active = state.hidden, msg = "hidden" },
		icon_button { icon = "external-link", size = "small", tooltip = "Show in the System's File Browser", msg = "reveal" },
	}
end

return mod<<State>> {
	title = "Folder",
	guarded = true,

	styles = {
		[".folder-bar"] = { padding = { 0, 8 }, border = "bottom", border_color = "border" },
		[".folder-problem"] = { padding = { 4, 8, 4, 14 }, border = "bottom", border_color = "border" },
		[".folder-icon"] = { color = "#3b9cf2" },
		[".folder-crumb"] = { padding = { 2, 6 }, radius = 6 },
		[".folder-crumb:hover"] = { background = "list-hover" },
	},

	init = function(previous: any, props: Props?)
		local state = previous or {}
		state.id = if props then props.id else ""
		state.hidden = state.hidden == true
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
			state.root = nil
			state.at = nil
			state.file = nil
		end
		return state, look(state)
	end,

	update = function(state, msg)
		if msg == "look" then
			return state, look(state)
		elseif type(msg) == "table" and (msg.folder ~= nil or msg.missing) then
			return state, heard(state, msg)
		elseif type(msg) == "table" and msg.found then
			return state, if shown[state.id] then found(state, msg) else nil
		elseif not state.at or not shown[state.id] then
			return
		elseif msg == "up" then
			local over = parent(state.root or state.at)
			if state.at ~= state.root then
				return state, open(state, parent(state.at))
			end
			return state, open(state, over)
		elseif msg == "previous" then
			return state, step(state, -1)
		elseif msg == "next" then
			return state, step(state, 1)
		elseif msg == "out" then
			if state.file then
				return state, open(state, state.at)
			elseif state.at ~= state.root then
				return state, open(state, parent(state.at))
			end
		elseif msg == "into" then
			local dir = directory(state, state.at)
			local entry = not state.file and dir and dir.entries and dir.entries[1]
			if entry then
				return state, if entry.dir then open(state, entry.path) else pick(state, 1)
			end
		elseif msg == "hidden" then
			state.hidden = not state.hidden
			return state, { { to = FOLDERS, msg = { show_hidden = state.hidden } } }
		elseif msg == "reveal" then
			return state, { { to = FOLDERS, msg = { reveal = state.at } } }
		elseif msg == "open" then
			return state, if state.file then { { to = FOLDERS, msg = { open = state.file } } } else nil
		elseif msg == "dismiss" then
			return state, { { to = FOLDERS, msg = { clear_error = true } } }
		elseif type(msg) ~= "table" then
			return
		elseif msg.go then
			return state, open(state, msg.go)
		elseif msg.pick then
			local sends
			if msg.dir then
				sends = open(state, msg.pick)
			elseif msg.parent == state.at then
				sends = pick(state, msg.index)
			else
				sends = open(state, msg.parent, msg.pick)
			end
			return state, sends
		end
	end,

	view = function(state, _, props: Props?)
		if props == nil then
			return ui.column { grow = true }
		elseif state.missing then
			return notice("folder-x", "It is not there", `{props.path} is not on this computer, or can't be read.`, "Look Again")
		elseif state.closed then
			return notice("folder", "This folder was not looked at for a while", "Others were opened since.", "Show It Again")
		end
		local fs = shown[state.id]
		if not fs or not state.at then
			return ui.column { grow = true }
		end

		local folders = chain(state)
		local columns: { any } = {}
		for at, path in folders do
			local dir = fs.directories[path]
			local last = at == #folders
			table.insert(columns, {
				path = path,
				entries = dir and dir.entries,
				loading = dir == nil or dir.loading == true,
				error = dir and dir.error and "This folder can't be read",
				child = if last then state.file else folders[at + 1],
				-- The arrows are where the last pick was made.
				active = if state.file then last else at == #folders - 1,
			})
		end
		local preview = fs.preview
		if not state.file or (preview and preview.path ~= state.file) then
			preview = nil
		end
		return ui.column {
			grow = true,
			gap = "none",
			keys = {
				up = "previous",
				down = "next",
				left = "out",
				right = "into",
				enter = "open",
				["secondary-o"] = "open",
				["secondary-down"] = "open",
				["secondary-up"] = "up",
			},
			bar(state, folders),
			fs.error and ui.row {
				class = "folder-problem",
				shrink = false,
				align = "center",
				ui.text { tostring(fs.error), size = "small", tone = "danger", truncate = true, tooltip = tostring(fs.error) },
				ui.spacer(),
				icon_button { icon = "x", size = "small", tooltip = "Dismiss", msg = "dismiss" },
			},
			file_columns {
				columns = columns,
				width = 210,
				reveal = rows[state.id],
				icon = icon,
				after = preview and file_preview {
					file = preview,
					image = preview and fs.thumbnails and fs.thumbnails[preview.path],
					actions = {
						ui.button { "Open", icon = "external-link", small = true, variant = "outline", msg = "open" },
						ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", copy = preview.path },
					},
				},
			},
		}
	end,
}
