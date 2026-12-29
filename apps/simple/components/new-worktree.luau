-- Asks for a new worktree's branch, and adds it. A sidebar may ask for this
-- question, never answer it: only the shell may add a worktree
-- (providers/projects), and only as the user presses Create here.

local dialog = use "dialog"
local simple_once = use "simple-once"

type Props = { id: string?, repo: string, projects: any }
type State = { name: string, asked: string?, tries: number, problem: string? }

local function last_part(path: string): string
	return string.match(path, "([^/]+)/*$") or path
end

-- A branch the provider takes; it checks again.
local function fits(name: string): boolean
	return string.match(name, "^%w[%w%._/%-]*$") ~= nil and not string.find(name, "..", 1, true)
end

local function branch_of(projects: any, repo: string): string?
	for _, project in (projects and projects.projects) or {} do
		if project.path == repo then
			return project.branch
		end
	end
	return nil
end

return component {
	title = "New Worktree",
	category = "Simple",
	icon = "git-branch",
	description = "The question for a new worktree's branch, which adds it and starts a chat there.",
	when = "Simple's shell only: it hears `{ add_worktree, repo, id }`, then `{ worktree = <folder> }`, or `{ worktree = false }` as it closes.",
	props = {
		["repo"] = "the main checkout of the repository",
		["projects"] = "`app.projects`: the branch it starts from, and what came of it",
	},
	example = { id = "example", repo = "/code/app" },
	styles = {
		[".new-worktree"] = { gap = 8 },
		[".new-worktree-field"] = { background = "card", border = "all", border_color = "border", radius = 8, padding = { 8, 10 } },
	},

	init = function(previous: any)
		return previous or { name = "", tries = 0 }
	end,

	update = function(state: State, msg: any, props: Props): (State, { any }?)
		if msg == "close" then
			return state, { { to = "parent", msg = { worktree = false } } }
		elseif msg == "create" or (type(msg) == "table" and msg.msg == "create") then -- the button, or Enter in the field
			state.name = if type(msg) == "table" then msg.value or state.name else state.name
			local name = string.match(state.name, "^%s*(.-)%s*$") or ""
			if state.asked then
				return state, nil
			elseif not fits(name) then
				state.problem = "Use letters, digits and . _ / - for the branch, starting with a letter or digit."
				return state, nil
			end
			state.problem = nil
			state.tries += 1
			state.asked = `{props.id}:{state.tries}:{name}`
			return state, { { to = "parent", msg = { add_worktree = name, repo = props.repo, id = state.asked } } }
		elseif type(msg) ~= "table" then
			return state, nil
		elseif msg.msg == "name" then
			state.name, state.problem = msg.value or "", nil
		elseif msg.failed then
			state.asked, state.problem = nil, msg.failed
		elseif msg.made then
			return state, { { to = "parent", msg = { worktree = msg.made } } }
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local repo = last_part(props.repo)
		local action = props.projects and props.projects.action
		local done = if state.asked and action and action.id == state.asked then action else nil
		local from = branch_of(props.projects, props.repo)
		return dialog {
			open = true,
			dismiss = "close",
			submit = "create",
			size = "small",
			icon = "git-branch",
			title = `New worktree in {repo}`,
			subtitle = if from and from ~= "HEAD" then `A new branch from {from}` else "A new branch",
			buttons = {
				{ label = "Cancel", msg = "close", variant = "ghost" },
				{ label = if state.asked then "Creating…" else "Create", msg = "create", variant = "primary", disabled = state.asked ~= nil or not string.match(state.name, "%S") },
			},
			ui.column {
				class = "new-worktree",
				ui.input { id = "new-worktree-name", class = "new-worktree-field", value = state.name, placeholder = "Branch name, such as fix-login", focus = true, change = "name", submit = "create" },
				ui.text { `Its files go in ~/.moonframe/worktrees/{repo}, and a new chat opens there.`, size = "small", tone = "muted", wrap = true },
				state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
			},
			done and simple_once { id = `done-{state.tries}`, msg = if done.ok then { made = done.path } else { failed = done.error or "The worktree could not be added." } },
		}
	end,
}
