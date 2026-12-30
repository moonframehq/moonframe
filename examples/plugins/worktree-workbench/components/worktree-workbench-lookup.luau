-- Resolves whether Simple's active chat is a local worktree chat without a
-- numbered window of its own (`chat-<id>`) whose folder belongs to a git
-- worktree in `app.projects`. Pure data helper shared by the stage mod and
-- the status-bar toggle button; it draws nothing when called with `data = true`.

export type Target = {
	window: string,
	chat_id: string,
	path: string,
	root: string,
	repo: string,
	branch: string,
	primary: boolean,
	added: number,
	deleted: number,
	files: number,
}

type Entry = {
	path: string,
	root: string,
	repo: string,
	branch: string,
	primary: boolean,
	added: number,
	deleted: number,
	files: number,
}

local function normalize(path: string): string
	if path == "/" then
		return "/"
	end
	return (string.gsub(path, "/+$", ""))
end

local function last_part(path: string): string
	return string.match(path, "([^/]+)/*$") or path
end

local function branch_label(branch: any, path: string): string
	if type(branch) == "string" and branch ~= "" and branch ~= "HEAD" then
		return branch
	end
	return last_part(path)
end

-- Only chats without a numbered window (`chat-<id>`) qualify as worktree chats.
local function worktree_chat_id(window: any): string?
	if type(window) ~= "string" then
		return nil
	end
	local id = string.match(window, "^chat%-(.+)$")
	if not id or id == "" then
		return nil
	end
	return id
end

local function find_chat(chat_data: any, chat_id: string): any
	if type(chat_data) ~= "table" or type(chat_data.chats) ~= "table" then
		return nil
	end
	for _, chat in chat_data.chats do
		if type(chat) == "table" and chat.id == chat_id then
			return chat
		end
	end
	return nil
end

local function primary_root(project: any): string
	local listed = project.worktrees
	if type(listed) == "table" then
		for _, tree in listed do
			if type(tree) == "table" and tree.primary == true and type(tree.path) == "string" and tree.path ~= "" then
				return normalize(tree.path)
			end
		end
		if type(listed[1]) == "table" and type(listed[1].path) == "string" and listed[1].path ~= "" then
			return normalize(listed[1].path)
		end
	end
	return normalize(project.path)
end

local function index_worktrees(projects_data: any): { [string]: Entry }?
	if type(projects_data) ~= "table" or type(projects_data.projects) ~= "table" then
		return nil
	end
	local by_path: { [string]: Entry } = {}
	local listed_roots: { [string]: boolean } = {}

	local function add(raw_path: any, branch: any, root: string, primary: boolean?)
		if type(raw_path) ~= "string" or raw_path == "" then
			return
		end
		local path = normalize(raw_path)
		if by_path[path] then
			return
		end
		by_path[path] = {
			path = path,
			root = root,
			repo = last_part(root),
			branch = branch_label(branch, path),
			primary = if primary ~= nil then primary else path == root,
			added = 0,
			deleted = 0,
			files = 0,
		}
	end

	for _, project in projects_data.projects do
		if type(project) ~= "table" or type(project.path) ~= "string" or project.path == "" then
			continue
		end
		local root = primary_root(project)
		add(project.path, project.branch, root, nil)
		if listed_roots[root] then
			continue
		end
		listed_roots[root] = true
		if type(project.worktrees) == "table" then
			for _, tree in project.worktrees do
				if type(tree) == "table" then
					add(tree.path, tree.branch, root, tree.primary == true)
				end
			end
		end
	end

	-- Attach live diff counts and branch info from each scanned project row.
	for _, project in projects_data.projects do
		if type(project) ~= "table" or type(project.path) ~= "string" or project.path == "" then
			continue
		end
		local entry = by_path[normalize(project.path)]
		if not entry then
			continue
		end
		if type(project.added) == "number" then
			entry.added = project.added
		end
		if type(project.deleted) == "number" then
			entry.deleted = project.deleted
		end
		if type(project.files) == "number" then
			entry.files = project.files
		end
		if type(project.branch) == "string" and project.branch ~= "" then
			entry.branch = branch_label(project.branch, entry.path)
		end
	end

	return by_path
end

-- Nearest worktree matching `cwd`, walking up parent directories for chats
-- running in a subdirectory of a worktree.
local function home_of(by_path: { [string]: Entry }, cwd: string): Entry?
	local path = normalize(cwd)
	while path ~= "" do
		local found = by_path[path]
		if found then
			return found
		end
		local parent = string.match(path, "^(.*)/[^/]+$") or ""
		if parent == path then
			break
		end
		path = parent
	end
	return nil
end

local function resolve(window: any, chat_data: any, projects_data: any): Target?
	local chat_id = worktree_chat_id(window)
	if not chat_id then
		return nil
	end
	local chat = find_chat(chat_data, chat_id)
	if not chat or chat.host ~= nil then
		return nil
	end
	if chat.owner ~= nil and chat.owner ~= "shell" then
		return nil
	end
	if type(chat.cwd) ~= "string" or chat.cwd == "" then
		return nil
	end
	local by_path = index_worktrees(projects_data)
	if not by_path then
		return nil
	end
	local entry = home_of(by_path, chat.cwd)
	if not entry then
		return nil
	end
	return {
		window = window :: string,
		chat_id = chat_id,
		path = entry.path,
		root = entry.root,
		repo = entry.repo,
		branch = entry.branch,
		primary = entry.primary,
		added = entry.added,
		deleted = entry.deleted,
		files = entry.files,
	}
end

local api = {
	resolve = resolve,
	worktree_chat_id = worktree_chat_id,
}

return component {
	title = "Worktree Workbench Lookup",
	category = "Git",
	icon = "git-branch",
	description = "Matches a Simple worktree chat to its repository worktree from app.chat and app.projects; draws nothing with data = true.",
	when = "Internal helper for the Worktree Workbench plugin.",
	props = {
		["data"] = "when true, returns the lookup functions instead of an element",
	},
	example = {},

	build = function(props: any): any
		if type(props) == "table" and props.data then
			return api
		end
		return ui.text { "Resolves active worktree chats", tone = "muted" }
	end,
}
