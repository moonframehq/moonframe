-- Each mounted browser has its own VM. Keep listings, history, other tabs,
-- queries and pending edits here, out of saved state and out of the window
-- that mounted us. Only the active tab asks for listings and thumbnails.

type Props = { id: string, path: string, mode: string? }
type State = { asked: string?, at: string?, root: string?, hidden: boolean, mode: string, heard: number }

local MODES: { [string]: boolean } = { columns = true, grid = true, list = true }
local SORTS: { [string]: boolean } = { kind = true, modified = true, name = true, size = true }
local MAX_TABS, MAX_HISTORY, MAX_SELECTION = 12, 64, 128
local fs: any
local tabs: { any } = {}
local active = 1
local t: any
local width = 760
local session = 0
local missing, closed, sorting = false, false, false
local edit: any
local problem: string?
local editable = false
local undo_at: string?
local original = ""

local BRIEF = [==[- `use "folder-window"`: { id, path = "~/Downloads", mode? = "columns" | "list" | "grid" }. Any folder of theirs, live, as the Finder's columns: they walk through it, see a preview of the file they pick, and open it in its own app. `path` may be a file: its folder shows, with it picked. When they say "open ..." and name a folder or a file, write this window straight away with your best guess of the path (`~/Downloads`, `~/Desktop`, `~/Documents`), with no command first: it says so itself when nothing is there. What is in it stays between the app and them: you can't see it, not with `look` either, so don't say what is there; if you need to know, ask, or list the folder yourself, which asks them. On Linux and macOS, only they can confirm a new folder, rename or undo in the browser. Elsewhere it is read-only. Use `tab = { title = "Downloads", icon = "folder", props = { chat = "right", width = 360 } }`. For a coding project use `project-window`.]==]

local function send(msg: any): { any }
	return { { to = "provider:folders", msg = msg } }
end

local function parent(path: string): string
	local over = string.match(path, "^(.*)/[^/]+$")
	return if over and over ~= "" then over else "/"
end

local function within(path: string, root: string): boolean
	return path == root or root == "/" or string.sub(path, 1, #root + 1) == `{root}/`
end

local function chain(): { string }
	local out: { string } = {}
	local path = t.at
	while #out < 6 do
		table.insert(out, 1, path)
		if path == t.root or path == "/" then break end
		path = parent(path)
	end
	return out
end

local function directory(path: string): any
	return fs and fs.directories[path]
end

local function available(): boolean
	local dir = directory(t.at)
	return editable and within(t.at, original) and fs.path == t.at and dir ~= nil
		and dir.entries ~= nil and not dir.partial and not dir.error and not dir.loading
end

local function pane_width(): number
	local split = t.inspect and t.count == 1 and fs.preview and fs.preview.path == t.file
	return if split then width - 274 else width
end

local function columns(): number
	return math.clamp(math.floor(pane_width() / 116), 1, 16)
end

local function look(state: State): { any }
	session += 1
	fs, edit, problem = nil, nil, nil
	closed, missing, undo_at = false, false, nil
	return send { look = state.asked }
end

local function tab(path: string, root: string, prefs: any): any
	return {
		at = path, root = root, mode = prefs.mode, sort = prefs.sort or "name",
		descending = prefs.descending == true, hidden = prefs.hidden, inspect = prefs.inspect ~= false,
		query = "", history = { path }, position = 1, selected = {}, count = 0,
	}
end

local function clear()
	t.file, t.row, t.anchor, t.revision, t.directory = nil, nil, nil, nil, nil
	t.selected, t.count, t.seeking = {}, 0, false
end

local function request(): { any }
	local watch = if t.mode == "columns" then chain() else {}
	table.remove(watch)
	t.tiles = nil
	return send {
		open_dir = t.at, watch = watch, preview = if t.inspect and t.count <= 1 then t.file or false else false,
		filter = t.query, show_hidden = t.hidden, sort = t.sort, descending = t.descending,
		clear_error = true,
	}
end

local function navigate(path: string, file: string?, position: number?): { any }
	if position then
		t.position = position
	elseif path ~= t.at then
		while #t.history > t.position do table.remove(t.history) end
		table.insert(t.history, path)
		if #t.history > MAX_HISTORY then table.remove(t.history, 1) end
		t.position = #t.history
	end
	if not within(path, t.root) then t.root = path end
	if path ~= t.at then t.query = "" end
	clear()
	t.at, t.file, t.seeking = path, file, file ~= nil
	return request()
end

local function switch(index: number): { any }
	active, t = index, tabs[index]
	t.seeking = t.file ~= nil
	return request()
end

-- No scan of a long native list on a frame. A new revision is usually still
-- at the same index. When it moved beyond this small prefix, ask the worker.
local function row_of(entries: any, path: string, guess: number?): number?
	if guess and entries[guess] and entries[guess].path == path then return guess end
	for i = 1, math.min(#entries, 48) do
		if entries[i].path == path then return i end
	end
	return nil
end

local function preview(): { any }
	if not t.inspect or t.count ~= 1 then return send { preview = false } end
	return {
		{ to = "provider:folders", msg = { preview = t.file, stepping = true } },
		{ to = "provider:folders", msg = { thumbs = { selected = t.row, revision = t.revision } } },
	}
end

local function pick(index: number, msg: any?): { any }
	local dir = directory(t.at)
	local entries = dir and dir.entries
	local entry = entries and entries[index]
	if not entry then return {} end
	local toggle = msg and (msg.secondary or msg.cmd or msg.ctrl or msg.meta)
	local range = msg and msg.shift and t.anchor and dir.revision == t.revision
	if range then
		local first, last = math.min(index, t.anchor), math.max(index, t.anchor)
		if last - first >= MAX_SELECTION then
			problem = `Select up to {MAX_SELECTION} items at once.`
			return {}
		end
		t.selected, t.count = {}, last - first + 1
		for i = first, last do t.selected[entries[i].path] = i end
	elseif toggle and t.revision == dir.revision then
		if t.selected[entry.path] then
			t.selected[entry.path] = nil
			t.count -= 1
			if t.count == 0 then
				clear()
				return send { preview = false }
			end
			local _, remaining = next(t.selected)
			index, entry = remaining :: number, entries[remaining]
		elseif t.count >= MAX_SELECTION then
			problem = `Select up to {MAX_SELECTION} items at once.`
			return {}
		else
			t.selected[entry.path] = index
			t.count += 1
		end
		t.anchor = index
	else
		t.selected, t.count, t.anchor = { [entry.path] = index }, 1, index
	end
	t.directory, t.file, t.row = entry.dir, entry.path, index
	t.revision, t.seeking = dir.revision, false
	return preview()
end

local function step(by: number): { any }
	local at = t.at
	local siblings = t.mode == "columns" and not t.file and at ~= t.root
	local folder = if siblings then parent(at) else at
	local dir = directory(folder)
	local entries = dir and dir.entries
	if not entries or #entries == 0 then return {} end
	local current = if not siblings and not t.file then 0 else row_of(entries, t.file or at, t.row)
	if not current and #entries > 48 then return send { find = t.file or at, by = by } end
	local index = if current == 0 then 1 else math.clamp((current or 0) + by, 1, #entries)
	local entry = entries[index]
	if t.mode == "columns" and entry.dir then
		local sends = navigate(entry.path)
		t.row = index
		return sends
	end
	if folder ~= at then return navigate(folder, entry.path) end
	return pick(index)
end

local function lost(): { any }
	clear()
	return send { preview = false }
end

local function found(msg: any): { any }
	if msg.found ~= (t.file or t.at) then return {} end
	local dir = directory(parent(msg.found))
	local entry = msg.index and dir and dir.entries and dir.entries[msg.index]
	if msg.by then
		if not entry or entry.path ~= msg.found then return {} end
		t.row = msg.index
		return step(msg.by)
	end
	if not t.seeking then return {} end
	if not msg.index then return lost() end
	if entry and entry.path == msg.found then return pick(msg.index) end
	return send { find = msg.found }
end

local function tiles(dir: any, sends: { any })
	local area = t.tiles
	if t.mode ~= "grid" or not area or not dir or not dir.entries then return end
	if area.revision == dir.revision then return end
	area.revision = dir.revision
	table.insert(sends, { to = "provider:folders", msg = { thumbs = {
		first = (area.first - 1) * area.cols + 1, last = area.last * area.cols,
		size = 80, revision = dir.revision,
	} } })
end

local function heard(state: State, msg: any): { any }
	if msg.missing then
		missing = true
		return {}
	elseif msg.folder == false then
		closed, fs, edit = true, nil, nil
		return {}
	end
	local first = fs == nil
	fs, missing = msg.folder, false
	if first then
		original, editable = msg.root, msg.editable == true
		if not t then
			t = tab(state.at or original, state.root or original, state)
			t.file = if not state.at or state.at == original then msg.file else nil
			tabs = { t }
		end
		t.seeking = t.file ~= nil
		return request()
	end
	if fs.error and fs.path ~= t.at then
		-- The starting folder may itself have vanished during navigation.
		-- Stop there until the user asks again.
		if t.at == original then
			missing, edit = true, nil
			return {}
		end
		problem = tostring(fs.error)
		t.root = original
		return navigate(original)
	end
	if fs.path ~= t.at or (fs.filter and fs.filter ~= t.query) then return {} end
	local dir = directory(t.at)
	if not dir or not dir.entries or dir.partial then return {} end
	local sends: { any } = {}
	if t.count > 1 and dir.revision == t.revision then t.seeking = false end
	if t.file and (t.seeking or dir.revision ~= t.revision) then
		t.seeking = true
		local index = row_of(dir.entries, t.file, t.row)
		if index then
			sends = pick(index)
		elseif #dir.entries > 48 then
			sends = send { find = t.file }
		else
			sends = lost()
		end
	end
	tiles(dir, sends)
	return sends
end

-- No path in the mutation protocol. The provider resolves a live row, then
-- returns the names to display. Only the final review button sends a ticket.
local function change(msg: any): { any }
	if msg == "cancel" then
		if edit and edit.confirming then return {} end
		edit = nil
		return send { cancel_change = true }
	elseif type(msg) == "table" and msg.change_error then
		edit, problem = nil, msg.change_error
		return {}
	elseif type(msg) == "table" and msg.changed then
		if not msg.undoable then
			undo_at = nil
		elseif edit and edit.action == "rename" then
			undo_at = edit.path
		end
		edit = nil
		return lost()
	elseif edit and edit.confirming then
		return {}
	elseif not available() then
		edit = nil
		return {}
	end
	local dir = directory(t.at)
	if msg == "undo" then
		if undo_at ~= t.at then return {} end
		edit = { action = "undo", waiting = true, name = "", revision = dir.revision }
		return send { prepare = "undo", revision = dir.revision }
	elseif msg == "folder" or msg == "rename" then
		local entry = t.row and dir.entries[t.row]
		if msg == "rename" and (t.count ~= 1 or not entry or entry.path ~= t.file or t.revision ~= dir.revision) then return {} end
		edit = {
			action = msg, path = t.at, name = if msg == "rename" then entry.name else "",
			index = if msg == "rename" then t.row else nil, revision = dir.revision,
		}
		return {}
	elseif not edit then
		return {}
	elseif edit.revision ~= dir.revision then
		edit, problem = nil, "The listing changed. Try again."
		return send { cancel_change = true }
	elseif type(msg) == "table" and msg.review then
		if edit.waiting and msg.directory == t.at and msg.action == edit.action then
			edit.review, edit.waiting = msg, false
		end
	elseif type(msg) == "table" and msg.confirm then
		if edit.review and msg.confirm == edit.review.review then
			edit.review, edit.confirming = nil, true
			return send { confirm = msg.confirm }
		end
	elseif not edit.review and not edit.waiting then
		if type(msg) == "table" and msg.msg == "name" then
			edit.name = msg.value
		elseif (msg == "prepare" or (type(msg) == "table" and msg.msg == "prepare")) and edit.name ~= "" then
			edit.waiting = true
			return send { prepare = edit.action, name = edit.name, revision = edit.revision, index = edit.index }
		end
	end
	return {}
end

local function clicked(msg: any): { any }
	local dir = directory(msg.parent)
	local entry = dir and dir.entries and dir.entries[msg.index]
	if not entry or entry.path ~= msg.pick then return {} end
	local extend = msg.shift or msg.secondary or msg.cmd or msg.ctrl or msg.meta
	if not extend and entry.dir and (t.mode == "columns" or (t.file == entry.path and t.count == 1)) then
		local sends = navigate(entry.path)
		if t.mode == "columns" then t.row = msg.index end
		return sends
	end
	if msg.parent ~= t.at then return navigate(msg.parent, entry.path) end
	return pick(msg.index, msg)
end

local function command(msg: any): { any }
	if msg == "sorting" then
		sorting = not sorting
		return {}
	end
	sorting = false
	if msg == "dismiss" then
		problem = nil
		return send { clear_error = true }
	elseif msg == "new-tab" and #tabs < MAX_TABS then
		table.insert(tabs, tab(t.at, t.root, t))
		return switch(#tabs)
	elseif msg == "back" or msg == "forward" then
		local index = t.position + (if msg == "back" then -1 else 1)
		if t.history[index] then return navigate(t.history[index], nil, index) end
	elseif msg == "up" and t.at ~= "/" then
		return navigate(parent(t.at))
	elseif msg == "previous" or msg == "next" then
		return step((if msg == "previous" then -1 else 1) * (if t.mode == "grid" then columns() else 1))
	elseif msg == "out" then
		if t.mode == "grid" then return step(-1) end
		if t.file and t.mode == "columns" then return navigate(t.at) end
		if t.at ~= t.root or t.mode ~= "columns" then return navigate(parent(t.at)) end
	elseif msg == "into" then
		if t.mode == "grid" then return step(1) end
		if t.directory and t.file then return navigate(t.file) end
		local dir = directory(t.at)
		local entry = not t.file and dir and dir.entries and dir.entries[1]
		if entry then return if entry.dir then navigate(entry.path) else pick(1) end
	elseif msg == "open" and t.file and t.count == 1 then
		if t.directory then return navigate(t.file) end
		return send { open = t.file }
	elseif msg == "hidden" then
		t.hidden = not t.hidden
		return send { show_hidden = t.hidden }
	elseif msg == "inspect" then
		t.inspect = not t.inspect
		return preview()
	elseif msg == "refresh" then
		return send { refresh = true, clear_error = true }
	elseif msg == "reveal" then
		return send { reveal = t.at }
	elseif msg == "reverse" then
		t.descending = not t.descending
		return send { descending = t.descending }
	elseif msg == "clear" or (type(msg) == "table" and msg.msg == "filter") then
		t.query = if msg == "clear" then "" else msg.value
		return send { filter = t.query }
	elseif type(msg) ~= "table" then
		return {}
	elseif msg.mode and MODES[msg.mode] and msg.mode ~= t.mode then
		t.mode = msg.mode
		if not t.file then t.row = nil end
		t.seeking = t.file ~= nil
		return request()
	elseif msg.sort and SORTS[msg.sort] then
		t.descending = msg.sort == t.sort and not t.descending
		t.sort = msg.sort
		return send { sort = t.sort, descending = t.descending }
	elseif msg.tab and tabs[msg.tab] and msg.tab ~= active then
		return switch(msg.tab)
	elseif msg.close and #tabs > 1 and tabs[msg.close] then
		table.remove(tabs, msg.close)
		if msg.close == active then return switch(math.min(active, #tabs)) end
		if msg.close < active then active -= 1 end
	elseif msg.go and table.find(chain(), msg.go) then
		return navigate(msg.go)
	elseif msg.pick then
		return clicked(msg)
	elseif msg.tiles and t.mode == "grid" then
		local dir, last = directory(t.at), t.tiles
		if not dir or (msg.revision and msg.revision ~= dir.revision) then return {} end
		if last and last.cols == msg.tiles and last.first == msg.first and last.last == msg.last
			and last.revision == dir.revision then return {} end
		if msg.first == 0 then
			t.tiles = nil
			return send { thumbs = false }
		end
		local sends: { any } = {}
		t.tiles = { first = msg.first, last = msg.last, cols = msg.tiles }
		tiles(dir, sends)
		return sends
	end
	return {}
end

local function update(state: State, msg: any): { any }
	if msg == "look" then
		return look(state)
	elseif type(msg) == "table" and (msg.folder ~= nil or msg.missing) then
		return heard(state, msg)
	elseif not fs or not t then
		return {}
	elseif type(msg) == "table" and msg.measured then
		width = math.floor(msg.width)
		return {}
	elseif type(msg) == "table" and msg.found then
		return found(msg)
	elseif msg == "dismiss" then
		return command(msg)
	elseif not edit and type(msg) == "table" and (msg.msg == "clear" or msg.msg == "previous" or msg.msg == "next") then
		return command(msg.msg)
	elseif type(msg) == "table" and msg.msg == "cancel" and edit then
		return change("cancel")
	elseif edit or msg == "folder" or msg == "rename" or msg == "undo"
		or (type(msg) == "table" and (msg.changed or msg.change_error)) then
		return change(msg)
	end
	return command(msg)
end

local function status(): Element
	local icon_button = use "icon-button"
	local dir = directory(t.at)
	local count = dir and dir.entries and #dir.entries or 0
	local items = if count == 1 then "1 item" else `{count} items`
	local text = if t.count > 0 then `{t.count} selected · {items}` else items
	local paths: { string } = {}
	for path in t.selected do table.insert(paths, path) end
	table.sort(paths)
	local manage = available() and not edit
	return ui.row {
		height = 34, shrink = false, gap = "small", border = "top", align = "center", style = { padding = { 0, 10 } },
		ui.text { text, tone = "muted", size = "small", truncate = true }, ui.spacer(),
		t.directory and t.count == 1 and ui.button { "Open Folder", small = true, variant = "ghost", msg = "open" },
		t.count > 0 and ui.button {
			if t.count > 1 then "Copy Paths" else "Copy Path", small = true, variant = "ghost", copy = table.concat(paths, "\n"),
		},
		manage and icon_button { icon = "folder-plus", size = "small", tooltip = "New Folder", msg = "folder" },
		manage and icon_button { icon = "pencil", size = "small", tooltip = "Rename", disabled = t.count ~= 1, msg = "rename" },
		manage and undo_at == t.at and icon_button { icon = "undo-2", size = "small", tooltip = "Undo Last Rename", msg = "undo" },
	}
end

local function notice(icon: string, title: string, message: string, action: string): Element
	local empty_state = use "empty-state"
	return ui.column {
		grow = true, align = "center", justify = "center",
		empty_state { icon = icon :: any, title = title, message = message, action = action, msg = "look" },
	}
end

return mod<<State>> {
	title = "Folder",
	guarded = true,

	init = function(previous: any, props: Props?)
		local old = if previous and props and previous.asked == props.path then previous else {}
		local mode = old.mode or (props and props.mode) or "columns"
		local state: State = {
			asked = props and props.path, root = old.root, at = old.at, hidden = old.hidden == true,
			mode = if MODES[mode] then mode else "columns", heard = 0,
		}
		if props == nil then
			return state, { { to = "app:brief", msg = { text = BRIEF, window = true } } }
		end
		if not state.asked then return state end
		return state, look(state)
	end,

	update = function(state, msg)
		local sends = update(state, msg)
		if t then
			state.at, state.root, state.hidden, state.mode = t.at, t.root, t.hidden, t.mode
		end
		state.heard += 1
		return state, sends
	end,

	view = function(state, _, props: Props?)
		if not props then return ui.column { grow = true } end
		if missing then
			return notice("folder-x", "It is not there", `{props.path} is not on this computer, or can't be read.`, "Look Again")
		elseif closed then
			return notice("folder", "This folder was not looked at for a while", "Others were opened since.", "Show It Again")
		end
		if not fs or not t then return ui.column { grow = true } end
		local contents = use "folder-contents"
		local controls = use "folder-controls"
		local folders = chain()
		return ui.column {
			grow = true, gap = "none",
			keys = if edit then { escape = "cancel" } else {
				up = "previous", down = "next", left = "out", right = "into", enter = "open",
				["secondary-o"] = "open", ["secondary-down"] = "open", ["secondary-up"] = "up",
				["secondary-t"] = "new-tab", ["secondary-["] = "back", ["secondary-]"] = "forward",
			},
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			controls {
				tab = t, tabs = tabs, active = active, folders = folders, full = #tabs >= MAX_TABS,
				edit = edit, sorting = sorting, error = problem or fs.error,
			},
			contents { tab = t, session = session, folders = folders, fs = fs, cols = columns(), width = pane_width() },
			status(),
		}
	end,
}
