-- The worktrees there are, from what `app.projects` found and the chats in
-- `app.chat`, as plain data: `worktree_list { projects, chats, titles }`. A
-- component with no look, so the sidebar's mod holds only what it draws.

export type Talk = { id: string, title: string, window: number, status: string, word: string?, pulls: { any } }
export type Tree = {
	path: string,
	branch: string,
	-- The repository's name, and the folder of its main checkout.
	repo: string,
	root: string,
	primary: boolean,
	-- Lines not committed yet, and when it last changed, where known.
	added: number?,
	deleted: number?,
	subject: string?,
	time: number?,
	-- Its chats, the one that matters most first and then the newest, and how
	-- that first one stands: a row names it, and opens it.
	chats: { Talk },
	status: string,
	word: string?,
}
type Props = { projects: any, chats: { any }?, titles: { [string]: string }?, shows: boolean? }

-- What needs the user most comes first.
local RANK: { [string]: number } = { blocked = 1, working = 2, done = 3, idle = 4 }

local function last_part(path: string): string
	return string.match(path, "([^/]+)/*$") or path
end

-- How a chat stands, and the word for what it waits on.
local function standing(chat: any): (string, string?)
	local view = chat.view
	-- An ended chat keeps its last view, which may say a turn runs.
	if chat.status == "live" and view then
		if chat.waiting then
			return "blocked", if chat.asks == "question" then "Question" elseif chat.asks == "permission" then "Permission" else "Asks you"
		elseif view.status == "working" then
			return "working", nil
		end
	end
	if chat.status == "starting" then
		return "working", nil
	elseif chat.status == "failed" or (view and view.status == "failed") then
		return "blocked", "Failed"
	end
	return if chat.unread then "done" else "idle", nil
end

-- Every worktree once, by folder, in the order the repositories were last
-- worked in. A linked one is listed by its repository, and as a project of
-- its own when it is in a project folder, which is what knows its changes.
local function scan(projects: { any }): { Tree }
	local trees: { Tree }, by_path: { [string]: Tree } = {}, {}
	local listed_once: { [string]: boolean } = {}
	local function add(path: string, branch: string, root: string)
		if by_path[path] then
			return
		end
		local tree: Tree = { path = path, branch = if branch == "HEAD" then last_part(path) else branch, repo = last_part(root), root = root, primary = path == root, chats = {}, status = "idle" }
		by_path[path] = tree
		table.insert(trees, tree)
	end
	for _, project in projects do
		local listed: { any } = project.worktrees or {}
		local root = if listed[1] then listed[1].path else project.path
		add(project.path, project.branch, root)
		-- Each of a repository's worktrees comes with the whole list again.
		if listed_once[root] then
			continue
		end
		listed_once[root] = true
		for _, tree in listed do
			add(tree.path, tree.branch, root)
		end
	end
	for _, project in projects do
		local tree = by_path[project.path]
		tree.added, tree.deleted, tree.subject, tree.time = project.added, project.deleted, project.subject, project.time
	end
	return trees
end

-- Those worktrees with no chats yet. They are looked for again only as the
-- repositories change: the chats change many times a second.
local function found(projects: { any }): ({ Tree }, { [string]: Tree })
	local trees: { Tree }, by_path: { [string]: Tree } = {}, {}
	local kept: any = ui.memo("worktrees-found", { projects }, function(): any
		return scan(projects)
	end)
	for index, was in kept :: { Tree } do
		local tree: Tree = table.clone(was)
		tree.chats = {}
		trees[index], by_path[tree.path] = tree, tree
	end
	return trees, by_path
end

-- The worktree a chat's folder is in: itself, or the nearest above it.
local function home_of(by_path: { [string]: Tree }, cwd: string): Tree?
	local path = cwd
	while path ~= "" do
		if by_path[path] then
			return by_path[path]
		end
		path = string.match(path, "^(.*)/[^/]*$") or ""
	end
	return nil
end

return component {
	title = "Worktree List",
	category = "Git",
	icon = "git-branch",
	description = "The worktrees of the repositories found, each with its chats, as data; it draws nothing.",
	when = "The Worktrees plugin's sidebar only.",
	props = {
		["projects"] = "`app.projects.projects`",
		["chats"] = "`app.chat.chats`",
		["titles"] = "how the chats began, by id, until they have a title",
	},
	example = { shows = true },

	build = function(props: Props): any
		if props.shows then
			return ui.text { "Finds worktrees and their chats", tone = "muted" }
		end
		local titles: { [string]: string } = props.titles or {}
		local trees, by_path = found(props.projects or {})
		for _, chat in props.chats or {} do
			local tree = if chat.owner == "shell" and chat.host == nil then home_of(by_path, chat.cwd or "") else nil
			if not tree then
				continue
			end
			local view: any = chat.view or {}
			local status, word = standing(chat)
			local first = #tree.chats == 0 or RANK[status] < RANK[tree.status]
			table.insert(tree.chats, if first then 1 else #tree.chats + 1, {
				id = chat.id,
				title = view.title or titles[chat.id] or "New chat",
				-- Its agent works in the worktree, and has no window of its own.
				window = 0,
				status = status,
				word = word,
				pulls = view.pull_requests or {},
			})
			if first then
				tree.status, tree.word = status, word
			end
		end
		return trees
	end,
}
