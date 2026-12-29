-- Every repository's worktrees in Simple's sidebar, each with the chat at work
-- in it: by repository, where rows stay in place, or by status, what needs
-- you first.
--
-- It reads `app.projects` and the list of chats, never what is said in them,
-- and asks Simple's shell for the rest on `simple/open`: to show a chat, a
-- new one in a worktree, or its question about a new worktree. Only the
-- shell starts chats and adds worktrees.

local context_menu = use "context-menu"
local diff_counts = use "diff-counts"
local empty_state = use "empty-state"
local group_header = use "group-header"
local icon_button = use "icon-button"
local loading = use "loading"
local pr_badge = use "pr-badge"
local relative_time = use "relative-time"
local search_field = use "search-field"
local segmented = use "segmented"
local worktree_list = use "worktree-list"
local worktree_mark = use "worktree-mark"

type Look = { set: string, still: boolean, rail: boolean, counts: boolean, pulls: boolean }
type Shell = { current: string?, folder: string?, titles: { [string]: string }, heard: number }
type State = {
	group: string,
	look: Look,
	folded: { [string]: boolean },
	shell: Shell,
	-- The worktree whose menu is open, and its repository.
	menu: string?,
	root: string?,
	-- What is searched for, while the field shows.
	query: string?,
}
-- `alone`: its repository has no heading.
type Row = { key: string, height: number, heading: any, tree: any, alone: boolean? }

local LOOK: Look = { set = "dots", still = false, rail = false, counts = true, pulls = true }
local SETS = { "dots", "solid", "outline", "tiles" }

-- By status, in the order they are shown.
local GROUPS = {
	{ status = "blocked", title = "Needs you" },
	{ status = "working", title = "Working" },
	{ status = "done", title = "Finished" },
	{ status = "idle", title = "Quiet" },
}
-- The repositories with only their main checkout, and no chat in it.
local OTHERS = "others"

-- Heights, in pixels.
local HEADING, TREE, MAIN = 32, 52, 34

-- Asks the shell, which counts what it heard.
local function ask(state: State, what: any): { any }
	what.n = state.shell.heard + 1
	return { { to = "topic:simple/open", msg = what } }
end

local function told(state: State): any
	return { to = "topic:worktrees/look", msg = state.look }
end

local function name_of(tree: any): string
	return if tree.chats[1] then tree.chats[1].title else tree.branch
end

local function matches(tree: any, query: string): boolean
	local words = string.lower(`{tree.repo} {tree.branch} {name_of(tree)}`)
	return string.find(words, string.lower(query), 1, true) ~= nil
end

-- A folder as a row's key, which has no signs and at most 64 letters: what
-- tells worktrees apart is at its end.
local function key_of(kind: string, id: string): string
	return `{kind}-{string.sub((string.gsub(id, "[^%w]", "_")), -56)}`
end

local function row_of(tree: any): Row
	local short = tree.primary and #tree.chats == 0
	return { key = key_of("tree", tree.path), height = if short then MAIN else TREE, heading = nil, tree = tree }
end

local function heading_of(state: State, id: string, title: string, count: number, add: any?): (Row, boolean)
	local folded = state.folded[id] == true
	return { key = key_of("group", id), height = HEADING, tree = nil, heading = { title = title, count = count, collapsed = folded, toggle = { fold = id }, add = add, add_tooltip = "New worktree" } }, folded
end

-- A group's heading, and its rows unless it is folded away.
local function put(state: State, rows: { Row }, id: string, title: string, trees: { any }, add: any?)
	local heading, folded = heading_of(state, id, title, #trees, add)
	table.insert(rows, heading)
	-- A search shows what it found wherever it is.
	if folded and not state.query then
		return
	end
	for _, tree in trees do
		local row = row_of(tree)
		row.alone = id == OTHERS
		table.insert(rows, row)
	end
end

local function by_repository(state: State, trees: { any }): { Row }
	-- Each repository's worktrees, its main checkout after the others.
	local order: { string }, linked: { [string]: { any } }, mains: { [string]: any } = {}, {}, {}
	for _, tree in trees do
		if not linked[tree.root] then
			linked[tree.root] = {}
			table.insert(order, tree.root)
		end
		if tree.primary then
			mains[tree.root] = tree
		else
			table.insert(linked[tree.root], tree)
		end
	end
	local rows: { Row }, others: { any } = {}, {}
	for _, root in order do
		local list, main = linked[root], mains[root]
		if #list == 0 and #main.chats == 0 then
			table.insert(others, main)
			continue
		end
		table.insert(list, main)
		put(state, rows, root, list[1].repo, list, { add = root })
	end
	if #others > 0 then
		put(state, rows, OTHERS, "Other repositories", others)
	end
	return rows
end

local function by_status(state: State, trees: { any }): { Row }
	local rows: { Row } = {}
	for _, group in GROUPS do
		local list: { any } = {}
		for _, tree in trees do
			-- A main checkout nobody talks in has nothing to say here.
			if tree.status == group.status and (#tree.chats > 0 or not tree.primary) then
				table.insert(list, tree)
			end
		end
		if #list > 0 then
			put(state, rows, group.status, group.title, list)
		end
	end
	return rows
end

local function pull(request: any): Element
	local tone = if request.state == "Merged" then "merged" elseif request.state == "Closed" then "closed" else "draft"
	return pr_badge {
		number = request.number,
		tone = tone,
		icon = if tone == "draft" then "git-pull-request" else nil,
		tooltip = `{request.repo}#{request.number}`,
		msg = { link = request.url },
	}
end

-- What a row says at the end of its second line: its pull request, else the
-- lines it changed.
local function change(state: State, tree: any): Element?
	local chat = tree.chats[1]
	if state.look.pulls and chat and #chat.pulls > 0 then
		return pull(chat.pulls[#chat.pulls])
	elseif state.look.counts and ((tree.added or 0) > 0 or (tree.deleted or 0) > 0) then
		return diff_counts { added = tree.added, removed = tree.deleted }
	end
	return nil
end

-- The menu of a row, built only while it is open.
local function menu_items(tree: any): { any }
	local items: { any } = { { id = "new", label = "New Chat Here", icon = "square-pen" }, { id = "worktree", label = "New Worktree…", icon = "git-branch" } }
	if #tree.chats > 0 then
		table.insert(items, "separator")
	end
	for _, chat in tree.chats do
		table.insert(items, { id = chat.id, label = chat.title, icon = "message-square" })
	end
	return items
end

local function selected(state: State, tree: any): boolean
	if state.shell.folder then
		return state.shell.folder == tree.path
	end
	for _, chat in tree.chats do
		if chat.id == state.shell.current then
			return true
		end
	end
	return false
end

-- How long ago a worktree last changed, only as fine as a row says it: a row
-- is drawn again once its words differ, not each second.
local function age_of(tree: any, now: number): number?
	if not tree.time or tree.time <= 0 then
		return nil
	end
	local age = math.max(0, now - tree.time)
	local step = if age < 3600 then 60 elseif age < 86400 then 3600 else 86400
	return age // step * step
end

local function draw_row(state: State, tree: any, alone: boolean, age: number?): Element
	local look = state.look
	local chat = tree.chats[1]
	local short = tree.primary and not chat
	-- Under a heading that is not its repository's.
	local apart = state.group == "status" or alone
	local first = ui.row {
		grow = short,
		align = "center",
		gap = "small",
		ui.row { grow = true, ui.text { if short and apart then tree.repo else name_of(tree), truncate = true, weight = if tree.status == "done" then "medium" else nil } },
		if tree.word
			then ui.text { tree.word, class = "worktree-word", size = "small" }
			else age and relative_time { seconds = age, compact = true },
	}
	local row = ui.row {
		class = "worktree",
		height = if short then MAIN - 2 else TREE - 2,
		align = "center",
		shrink = false,
		selected = selected(state, tree),
		tooltip = tree.path,
		msg = if chat then { open = chat.id, window = chat.window, title = chat.title } else { new_in = tree.path },
		look.rail and tree.status ~= "idle" and ui.row { class = { "worktree-rail", `worktree-rail-{tree.status}` }, float = { top = 6, left = 0 }, width = 3, height = (if short then MAIN else TREE) - 14 },
		worktree_mark { set = look.set, status = tree.status, still = look.still },
		if short
			then ui.row { grow = true, align = "center", gap = "small", ui.icon { name = "house", size = "small", tone = "muted" }, first }
			else ui.column {
				grow = true,
				gap = "none",
				first,
				ui.row {
					height = 20,
					align = "center",
					gap = "small",
					ui.icon { name = "git-branch", size = "small", tone = "muted" },
					ui.row { grow = true, ui.text { if apart then `{tree.repo} / {tree.branch}` elseif chat then tree.branch else tree.subject or tree.branch, size = "small", tone = "muted", truncate = true } },
					change(state, tree),
				},
			},
		ui.row { class = "worktree-actions", float = { top = 4, right = 4 }, chat and icon_button { icon = "square-pen", size = "small", tooltip = "New chat here", msg = { new_in = tree.path } },
			-- No heading of its repository's has one.
			alone and icon_button { icon = "plus", size = "small", tooltip = "New worktree", msg = { add = tree.root } } },
	}
	local open = state.menu == tree.path
	return context_menu {
		open = open,
		context = { menu = tree.path, root = tree.root },
		dismiss = { menu = false },
		event = "act",
		width = 240,
		items = if open then menu_items(tree) else {},
		row,
	}
end

-- A row as it was drawn last while nothing it shows has changed: the chats
-- have news many times a second as agents work, and few rows show any of it.
local function tree_row(state: State, tree: any, alone: boolean, now: number): Element
	local age = age_of(tree, now)
	if state.menu == tree.path then
		return draw_row(state, tree, alone, age)
	end
	local chat = tree.chats[1]
	local request = chat and chat.pulls[#chat.pulls]
	local shows = {
		state.look, state.group, alone, selected(state, tree), age or false,
		tree.repo, tree.branch, tree.subject or false, tree.status, tree.word or false, tree.added or 0, tree.deleted or 0,
		chat and chat.id or false, chat and chat.title or false,
		request and `{request.repo}#{request.number} {request.state} {request.url}` or false,
	}
	return ui.memo(`tree-{tree.path}`, shows, function()
		return draw_row(state, tree, alone, age)
	end)
end

-- `look` with what this version draws of `had`, saved or asked for.
local function looks(look: Look, had: any): Look
	look = table.clone(look)
	for key, value in if type(had) == "table" then had else {} do
		local known = (LOOK :: any)[key]
		if type(value) == type(known) and (key ~= "set" or table.find(SETS, value)) then
			(look :: any)[key] = value
		end
	end
	return look
end

return mod<<State>> {
	region = "sidebar",
	title = "Worktrees",
	subscribe = { "simple/chats" },

	styles = {
		[".worktree"] = { padding = { 0, 8, 0, 6 }, gap = 8, radius = 8 },
		[".worktree:hover"] = { background = "list-hover" },
		[".worktree:selected"] = { background = "accent/14" },
		[".worktree-word"] = { color = "danger" },
		[".worktree-actions"] = { opacity = 0, background = "secondary", radius = 6 },
		[".worktree:hover .worktree-actions"] = { opacity = 1 },
		[".worktree-rail"] = { radius = 2 },
		[".worktree-rail-working"] = { background = "warning" },
		[".worktree-rail-blocked"] = { background = "danger" },
		[".worktree-rail-done"] = { background = "success" },
		[".worktrees-head"] = { padding = { 0, 8, 0, 16 } },
		[".worktrees-switch"] = { padding = { 2, 12, 8, 12 } },
		[".worktrees-row"] = { padding = { 0, 8 } },
	},

	init = function(previous: any)
		local state = previous or {}
		state.group = if state.group == "status" then "status" else "repository"
		state.look = looks(LOOK, state.look)
		state.folded = state.folded or { idle = true, [OTHERS] = true }
		state.shell = state.shell or { titles = {}, heard = 0 }
		state.menu, state.query = nil, nil
		return state, { told(state) }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "simple/chats" then
			local shell = msg.value or {}
			state.shell = { current = shell.current, folder = shell.folder, titles = shell.titles or {}, heard = shell.heard or 0 }
		elseif msg.open then
			return state, ask(state, { chat = msg.open, window = msg.window, title = msg.title })
		elseif msg.new_in then
			state.menu = nil
			return state, ask(state, { new = true, folder = msg.new_in })
		elseif msg.add then
			return state, ask(state, { worktree = msg.add })
		elseif msg.menu ~= nil then
			state.menu, state.root = msg.menu or nil, msg.root
		elseif msg.act and state.menu then
			local path = state.menu
			state.menu = nil
			if msg.act == "worktree" then
				return state, ask(state, { worktree = state.root })
			end
			return state, ask(state, if msg.act == "new" then { new = true, folder = path } else { chat = msg.act, window = 0, title = state.shell.titles[msg.act] })
		elseif msg.group then
			state.group = if msg.group == "status" then "status" else "repository"
		elseif msg.fold then
			state.folded[msg.fold] = not state.folded[msg.fold]
		elseif msg.search ~= nil then
			state.query = if msg.search then "" else nil
		elseif msg.msg == "query" then
			state.query = msg.value or ""
		elseif msg.look then
			state.look = looks(state.look, msg.look)
			return state, { told(state) }
		elseif msg.link and string.match(msg.link, "^https://") then
			return state, { { to = "app:open", msg = msg.link } }
		end
	end,

	view = function(state, app)
		local projects: any = app.projects
		local trees: { any } = worktree_list { projects = projects and projects.projects, chats = app.chat and app.chat.chats, titles = state.shell.titles } :: any
		local waiting = 0
		for _, tree in trees do
			waiting += if tree.status == "blocked" then 1 else 0
		end
		local query = state.query
		if query and query ~= "" then
			local kept: { any } = {}
			for _, tree in trees do
				if matches(tree, query) then
					table.insert(kept, tree)
				end
			end
			trees = kept
		end
		local rows = if state.group == "status" then by_status(state, trees) else by_repository(state, trees)
		local seen: { [string]: boolean } = {}
		for index, row in rows do
			-- Two folders may differ only by a sign.
			row.key = if seen[row.key] then `row-{index}` else row.key
			seen[row.key] = true
		end
		local now = (projects and projects.now) or 0
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "worktrees-head",
				height = 34,
				shrink = false,
				align = "center",
				if query
					then search_field { id = "worktrees-query", value = query, placeholder = "Find a worktree", focus = true, grow = true, change = "query", cancel = { search = false } }
					else ui.text { "Worktrees", weight = "semibold" },
				not query and ui.spacer(),
				icon_button { icon = if query then "x" else "search", size = "small", tooltip = if query then "Close" else "Find a worktree", msg = { search = query == nil } },
			},
			ui.row {
				class = "worktrees-switch",
				shrink = false,
				segmented { grow = true, small = true, event = "group", selected = state.group, options = { { id = "repository", label = "Repository" }, { id = "status", label = "Status", count = if waiting > 0 then waiting else nil } } },
			},
			projects == nil and loading { text = "Looking for repositories…", block = true },
			projects ~= nil and #rows == 0 and (if query and query ~= ""
				then empty_state { icon = "search", title = "Nothing found", message = "No worktree has that in its name." }
				elseif state.group == "status" and #trees > 0 then empty_state { icon = "git-branch", title = "No worktrees yet", message = "Add one under Repository." }
				else empty_state { icon = "folder-git-2", title = "No repositories", message = "Those in ~/code, ~/dev, ~/src, ~/Projects and ~/work show here." }),
			#rows > 0 and ui.list {
				id = "worktrees",
				grow = true,
				count = #rows,
				row_height = function(index)
					return rows[index].height
				end,
				row = function(index)
					local shown = rows[index]
					return ui.column {
						key = shown.key,
						class = "worktrees-row",
						gap = "none",
						if shown.tree then tree_row(state, shown.tree, shown.alone == true, now) else group_header(shown.heading),
					}
				end,
			},
		}
	end,
}
