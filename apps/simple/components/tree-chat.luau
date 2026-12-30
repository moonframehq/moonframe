-- A new chat that works in a git worktree rather than on a window of its own:
-- what it is told, and the chip over its box that says where it will work.
-- Plain data for components/simple-chat. A worktree a sidebar named must be
-- one `app.projects` found; until it is, the message waits.

local chat_colors: any = use "chat-colors"
local tree_looking = use "tree-looking"

type Props = { folder: { path: string, sure: boolean? }?, projects: any }

local BRIEF = [==[
You are the agent in Simple, a small desktop chat app. This chat is about code: you work in the git worktree {path}, on the branch {branch} of {repo}. Read the project's own instructions there first, if it has any.
Stay in this worktree: the others, and the main checkout, may have someone else's work under way. Don't switch its branch. Commit, push or open a pull request when they ask.
There is no window for you to write beside this chat, and nothing in Simple's own folder to change. Say what you did in a few plain words; they see the files you changed.
{colors}]==]

local function last_part(path: string): string
	return string.match(path, "([^/]+)/*$") or path
end

-- The repository and branch of the worktree at `path`, if there is one.
local function find(projects: any, path: string): (string?, string?)
	for _, project in (projects and projects.projects) or {} do
		local trees = project.worktrees or {}
		local root = if trees[1] then trees[1].path else project.path
		if project.path == path then
			return last_part(root), project.branch
		end
		for _, tree in trees do
			if tree.path == path then
				return last_part(root), tree.branch
			end
		end
	end
	return nil, nil
end

return component {
	title = "Tree Chat",
	category = "Simple",
	icon = "git-branch",
	description = "What a new chat in a git worktree is told and shows over its box, as data.",
	when = "Simple's chat only.",
	props = {
		["folder"] = "the worktree: { path, sure }, `sure` for one Simple just added",
		["projects"] = "`app.projects`, which knows the worktrees there are",
	},
	example = {},

	build = function(props: Props): any
		local folder = props.folder
		if not folder then
			return ui.text { "What a chat in a worktree is told", tone = "muted" }
		end
		local repo, branch = find(props.projects, folder.path)
		local found = repo ~= nil or folder.sure == true
		local on = if branch and branch ~= "HEAD" then branch else last_part(folder.path)
		local name = if repo then `{repo} / {on}` else on
		local told = { path = folder.path, branch = on, repo = repo or "its repository", colors = chat_colors {} }
		return {
			path = folder.path,
			name = name,
			brief = (string.gsub(BRIEF, "{(%a+)}", told :: any)),
			chip = { icon = "git-branch", label = name, msg = { no_folder = true } },
			setup = if found
				then nil
				else {
					card = tree_looking { id = "looking", name = on },
					waits = "Your message is kept until the worktree is found. Close its name over the box to chat without it.",
				},
		}
	end,
}
