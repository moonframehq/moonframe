-- What Simple's shell does about worktrees: opens a new chat to work in one,
-- and has the question for a new one asked (components/new-worktree) and its
-- answer sent on. The shell keeps the state: `folder`, for components/tree-chat,
-- and `adding`. Only the shell and what it draws can send it these.

type Shell = { fresh: (any) -> (), size: { width: number, height: number } }

-- What a sidebar asks for on `simple/open`: a new chat, to work in the worktree
-- `folder` if it names one, or a new worktree of a repository.
local function ask(state: any, wanted: any, shell: Shell): { any }?
	if not wanted.new then
		state.adding = { repo = wanted.worktree, n = wanted.n }
		return nil
	end
	shell.fresh(state)
	state.history = false
	state.folder = if type(wanted.folder) == "string" then { path = wanted.folder } else nil
	return if state.folder then { { to = "app:grow", msg = shell.size } } else nil
end

local function hears(msg: any): boolean
	return msg.add_worktree ~= nil or msg.worktree ~= nil or msg.no_folder ~= nil
end

local function hear(state: any, msg: any, shell: Shell): { any }?
	if msg.add_worktree then
		return { { to = "provider:projects", msg = { worktree = msg.add_worktree, repo = msg.repo, id = msg.id } } }
	elseif msg.no_folder then
		state.folder = nil
		return nil
	end
	-- The one just added, for a new chat, or false as the question closes.
	state.adding = nil
	if not msg.worktree then
		return nil
	end
	shell.fresh(state)
	state.history, state.roomy, state.folder = false, true, { path = msg.worktree, sure = true }
	return { { to = "app:grow", msg = shell.size } }
end

return component {
	title = "Tree Asks",
	category = "Simple",
	icon = "git-branch",
	description = "What Simple's shell does about worktrees, as functions; it draws nothing.",
	when = "Simple's shell only.",
	props = {
		["data"] = "true for the functions, as the shell takes them",
	},
	example = {},

	build = function(props: { data: boolean? }): any
		if not props.data then
			return ui.text { "Opens chats in worktrees", tone = "muted" }
		end
		return { ask = ask, hears = hears, hear = hear }
	end,
}
