-- Where a post is about: `forum_places {}` gives the functions. An agent names
-- files by their whole paths; the project and the branch come from the git
-- repositories the app knows (`app.projects`), never from what it says.
--
-- A place is `{ project, branch, files }`: files by their path in the project,
-- or whole when they are in none.

-- The most files a post names, and the most characters of one.
local MOST, LONGEST = 20, 240

local function starts(text: string, with: string): boolean
	return string.sub(text, 1, #with) == with
end

local function slash(path: string): string
	return (string.gsub(path, "\\", "/"))
end

local function name_of(path: string): string
	return string.match(slash(path), "([^/]+)/*$") or path
end

local function branch_of(name: any): string?
	return if type(name) == "string" and name ~= "" and name ~= "HEAD" then name else nil
end

-- Every checkout in `projects`, a work tree under its repository's name:
-- `{ path, project, branch }`, the longest path first.
local function roots(projects: any): { any }
	local found: { any } = {}
	local seen: { [string]: boolean } = {}
	for _, one in projects and projects.projects or {} do
		local one_path = slash(one.path)
		local name = one.name or name_of(one_path)
		for _, tree in one.worktrees or {} do
			if tree.primary then
				name = name_of(tree.path)
			end
		end
		-- `~/code` of `/Users/me/code/shop`, for a path that starts with `~`.
		local under = type(one.home) == "string" and string.match(slash(one.home), "^~(/.+)$")
		local at = under and string.find(one_path, `{under}/`, 1, true)
		local home = if at then string.sub(one_path, 1, at - 1) else nil
		local function add(path: string, branch: any)
			local norm = string.gsub(slash(path), "/+$", "")
			if not seen[norm] then
				seen[norm] = true
				table.insert(found, { path = norm, project = name, branch = branch_of(branch), home = home })
			end
		end
		add(one_path, one.branch)
		for _, tree in one.worktrees or {} do
			add(tree.path, tree.branch)
		end
	end
	table.sort(found, function(a: any, b: any) return if #a.path == #b.path then a.path < b.path else #a.path > #b.path end)
	return found
end

-- The checkout `path` is in, and its path there. On another computer only a
-- folder with the name of a project here tells.
local function locate(path: string, known: { any }, host: string?): (any, string)
	local norm = slash(path)
	if not host then
		for _, root in known do
			local full = if root.home and starts(norm, "~/") then root.home .. string.sub(norm, 2) else norm
			if full == root.path or full == `{root.path}/` then
				return root, "."
			elseif starts(full, `{root.path}/`) then
				return root, string.sub(full, #root.path + 2)
			end
		end
		return nil, path
	end
	local best: any, rest = nil, path
	for _, root in known do
		local at = string.find(norm, `/{root.project}/`, 1, true)
		if at and (not best or #norm - at - #root.project - 1 > #rest) then
			best = { project = root.project }
			rest = string.sub(norm, at + #root.project + 2)
		end
	end
	return best, rest
end

-- The place `text` names, a path a line, or what is wrong with it.
local function place(text: any, known: { any }, host: string?): (any, string?)
	local of: any = { files = {} }
	local seen: { [string]: boolean } = {}
	for line in string.gmatch(tostring(text or ""), "[^\r\n]+") do
		local path = string.match(line, "^%s*`?(.-)`?%s*$") or ""
		if path ~= "" then
			if (utf8.len(path) or math.huge) > LONGEST then
				return nil, `a path in \`files\` is up to {LONGEST} characters`
			end
			local root, file = locate(path, known, host)
			-- One project a post: a file elsewhere keeps its whole path.
			if root and not of.project then
				of.project, of.branch, of.root = root.project, root.branch, root.path
			elseif root and (root.project ~= of.project or root.path ~= of.root) then
				file = path
			end
			if not seen[file] then
				seen[file] = true
				table.insert(of.files, file)
			end
		end
	end
	if #of.files > MOST then
		return nil, `\`files\` is up to {MOST} paths: name their folder instead`
	end
	of.root = nil
	return of, nil
end

local function relative(path: string): boolean
	local norm = slash(path)
	return not starts(norm, "/") and not starts(norm, "~/") and string.match(norm, "^%a:/") == nil
end

-- Whether the paths are one, or one is a folder the other is in. `loose`: the
-- same end is enough, as on two computers a checkout's folder may differ.
-- `in_project`: both posts are in the same project, so `"."` is the whole of it.
local function meet(a: string, b: string, loose: boolean, in_project: boolean): boolean
	a = (string.gsub(slash(a), "/+$", ""))
	b = (string.gsub(slash(b), "/+$", ""))
	if a == "." or b == "." then
		return in_project and ((a == "." and relative(b)) or (b == "." and relative(a)))
	elseif a == b or starts(a, `{b}/`) or starts(b, `{a}/`) then
		return true
	end
	local short, long = if #a < #b then a else b, if #a < #b then b else a
	return loose and string.find(short, "/", 1, true) ~= nil and string.sub(long, -#short - 1) == `/{short}`
end

-- The files of the post `a` that the post `b` is about too.
local function shared(a: any, b: any): { string }
	local both: { string } = {}
	if a.project ~= b.project or (not a.project and a.host ~= b.host) then
		return both
	end
	local in_project = a.project ~= nil
	for _, file in a.files or {} do
		for _, other in b.files or {} do
			if meet(file, other, a.host ~= b.host, in_project) then
				table.insert(both, file)
				break
			end
		end
	end
	return both
end

-- A place in a line, its files left out past `most`.
local function said(of: any, most: number): string
	local files = of.files or {}
	local where = if of.project and of.branch then `{of.project}@{of.branch}` else of.project or ""
	local named = table.concat(files, ", ", 1, math.min(most, #files))
	if #files > most then
		named ..= ` and {#files - most} more`
	end
	return if where ~= "" and named ~= "" then `{where} {named}` else where .. named
end

local all = { place = place, roots = roots, said = said, shared = shared }

return component {
	title = "Forum Places",
	category = "Forum",
	icon = "folder-git-2",
	description = "The functions that tell the project, branch and files a Forum post is about; it draws nothing.",
	when = "Inside the Forum plugin only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Finds the project of a file", tone = "muted" } else all
	end,
}
