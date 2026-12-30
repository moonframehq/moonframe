-- Build the desk from the same records that Simple can open. Only the
-- selected session needs its live tools. No provider calls or saved rows.
local chat_lookup = use "chat-lookup"
local lookup: any = chat_lookup {}

type Tree = { path: string, root: string, branch: string }
type Trees = { [string]: Tree }
type Props = { service: any, projects: any, state: any, example: boolean? }

-- Display order, also used by the status filter.
local STATUSES = {
	{ id = "waiting", label = "Needs you", dot = "blocked" },
	{ id = "failed", label = "Failed", dot = "blocked" },
	{ id = "working", label = "Working", dot = "working" },
	{ id = "unread", label = "Unread", dot = "done" },
	{ id = "idle", label = "Idle", dot = "idle" },
	{ id = "ended", label = "Ended", dot = "unknown" },
}

local function standing(chat: any): (string, string)
	local turn = chat.view and chat.view.status
	if chat.status == "starting" or chat.status == "reconnecting" then
		return "working", if chat.status == "starting" then "Starting" else "Reconnecting"
	end
	if chat.status == "live" and chat.waiting then
		return "waiting", if chat.asks == "question" then "Question" elseif chat.asks == "permission" then "Permission" else "Needs you"
	end
	if chat.status == "failed" or (chat.status == "live" and turn == "failed") then
		return "failed", "Failed"
	end
	-- A stopped program can still have a view from its last running turn.
	if chat.status == "live" and (turn == "working" or turn == "starting") then
		return "working", if turn == "starting" then "Starting" else "Working"
	end
	if chat.unread then
		return "unread", "Unread"
	end
	if chat.status == "ended" or turn == "exited" then
		return "ended", "Ended"
	end
	return "idle", if turn then "Idle" else "Live"
end

local function name(path: string): string
	return string.match(path, "([^/]+)/*$") or path
end

-- Linked checkouts often appear twice, as projects and under their repository.
local function index(projects: { any }): Trees
	local trees: Trees, seen: { [string]: boolean } = {}, {}
	local function add(tree: any, root: string)
		local branch = if tree.branch == "HEAD" then name(tree.path) else tree.branch
		trees[tree.path] = { path = tree.path, root = root, branch = branch or "" }
	end
	for _, project in projects do
		local listed = project.worktrees or {}
		local root = if listed[1] then listed[1].path else project.path
		add(project, root)
		if seen[root] then
			continue
		end
		seen[root] = true
		for _, tree in listed do
			add(tree, root)
		end
	end
	return trees
end

local function checkout(trees: Trees, path: string): Tree?
	while path ~= "" do
		if trees[path] then
			return trees[path]
		end
		path = string.match(path, "^(.*)/[^/]*$") or ""
	end
	return nil
end

-- As in the chat provider's history, the app's own jobs in the profile
-- outside mods (ideas, learn, ...) aren't user conversations.
local function session(chat: any, profile: string?, trees: Trees, titles: any): any
	if chat.owner ~= "shell" or chat.agent == "Mockup" or not chat.id then
		return nil
	end
	local path = chat.cwd or ""
	local window = lookup.window_number(path)
	if not window and (path == "" or (profile and string.sub(path, 1, #profile) == profile)) then
		return nil
	end
	local remote = string.match(path, "/moonframe/chats/([^/]+)/window%-%d+$")
	local tree = if window or chat.host then nil else checkout(trees, path)
	local root = if window then (if remote then "remote" else "simple") elseif tree then tree.root else path
	local project = if window then (if remote then "Remote windows" else "Simple windows") else name(root)
	local location = if window then `Window {window}` elseif tree then tree.branch else ""
	local view = chat.view or {}
	local pulls = view.pull_requests or {}
	local pr = pulls[#pulls]
	local status, word = standing(chat)
	return {
		id = chat.id, title = view.title or titles[chat.id] or "New chat", agent = chat.agent or "Agent",
		root = root, project = project, path = path, branch = location, folder = tree and tree.path,
		window = window or 0, status = status, word = word, favorite = chat.favorite == true,
		pull = pr and `{pr.repo}#{pr.number} · {pr.state}`,
	}
end

-- Activity labels and active tool titles only, even with permission. Never
-- read raw entries, outputs, thoughts, prompts or permission details.
local function running(chat: any): { string }
	local labels: { string } = {}
	if chat.status ~= "live" or not chat.view then
		return labels
	end
	local view = chat.view
	local seen: { [string]: boolean } = {}
	for _, job in view.activities or {} do
		if job.label then
			table.insert(labels, job.label)
			if job.call_id then
				seen[job.call_id] = true
			end
		end
	end
	if view.status ~= "working" then
		return labels
	end
	for _, row in view.rows or {} do
		if row.type ~= "tools" or row.status ~= "running" then
			continue
		end
		local found = false
		for _, tool in row.items or {} do
			if tool.type ~= "tool" or (tool.status ~= "running" and tool.status ~= "pending") then
				continue
			end
			found = true
			if tool.title and not seen[tool.id] then
				table.insert(labels, tool.title)
			end
		end
		-- The short view can retain the group's current call but omit its item.
		if not found and row.current then
			table.insert(labels, row.current)
		end
	end
	return labels
end

local function matches(item: any, query: string): boolean
	if query == "" then
		return true
	end
	local words = string.lower(`{item.title} {item.agent} {item.project} {item.branch} {item.path} {item.word} {item.pull or ""}`)
	return string.find(words, query, 1, true) ~= nil
end

local function rows(props: Props): any
	local state, service = props.state, props.service
	local projects = props.projects
	local trees: Trees = if projects then ui.memo("desk-projects", { projects }, function(): any
		return index(projects)
	end) :: any else {}
	local profile = string.match(service.cwd or "", "^(.+/)mods/*$")
	local query = string.lower(state.query)
	local groups: { [string]: any }, order: { any }, by_status: { [string]: any } = {}, {}, {}
	for _, status in STATUSES do
		local group = { id = status.id, title = status.label, dot = status.dot, items = {}, count = 0 }
		by_status[status.id] = group
		if state.group == "status" then
			table.insert(order, group)
		end
	end
	local selected: any = nil
	local count, total = 0, 0
	for _, chat in service.chats or {} do
		local item = session(chat, profile, trees, state.titles)
		if not item then
			continue
		end
		total += 1
		if (state.favorites and not item.favorite) or not matches(item, query) then
			continue
		end
		local group = by_status[item.status]
		group.count += 1
		if state.filter ~= "all" and state.filter ~= item.status then
			continue
		end
		count += 1
		item.dot = group.dot
		if state.group == "project" then
			group = groups[item.root]
			if not group then
				group = { id = `project-{item.root}`, title = item.project, items = {} }
				groups[item.root] = group
				table.insert(order, group)
			end
		end
		table.insert(group.items, item)
		if item.id == state.selected then
			selected = item
			if not service.list_only then
				selected.tools = running(chat)
			end
		end
	end
	local result: { any }, keys: { [string]: boolean } = {}, {}
	local function put(kind: string, item: any)
		local key = kind .. string.sub((string.gsub(item.id, "[^%w_-]", "-")), -56)
		if keys[key] then
			key = `other-{#result}`
		end
		keys[key] = true
		table.insert(result, { key = key, [kind] = item })
	end
	for _, group in order do
		if #group.items == 0 then
			continue
		end
		group.folded = state.folded[group.id] == true and query == ""
		put("heading", group)
		if group.folded then
			continue
		end
		for _, item in group.items do
			put("chat", item)
		end
	end
	local options: { any } = { { id = "all", label = "All statuses" } }
	for _, status in STATUSES do
		table.insert(options, { id = status.id, label = status.label, detail = tostring(by_status[status.id].count) })
	end
	return { rows = result, options = options, count = count, total = total, selected = selected }
end

return component {
	title = "Agent Desk Sessions",
	category = "Simple",
	icon = "messages-square",
	description = "Groups Simple sessions for Agent Desk and finds running tools for the selected session.",
	when = "Agent Desk only.",
	props = { service = "app.chat", projects = "app.projects.projects", state = "Desk filters and selection" },
	example = { example = true },
	build = function(props: Props): any
		return if props.example then ui.text "Session groups" else rows(props)
	end,
}
