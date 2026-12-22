-- The right sidebar: what changed in the repository the app runs from, as
-- the built-in git provider (providers/git) sees it. Files sit in their
-- folders; choosing one asks git for its diff, shown under the list.
local change_tree = use "change-tree"
local diff_view = use "diff-view"
local empty_state = use "empty-state"

type State = {
	-- The file whose diff shows, if any.
	selected: string?,
	-- A public handle for this selection, independent of its private path.
	diff_generation: number,
	-- Folders folded shut, by path.
	folded: { [string]: boolean? },
	-- Asked git to look again, and waiting for what it publishes.
	looking: boolean,
}

local refresh = ui.declare_action {
	action = "changes.refresh",
	id = "sidebar",
	effects = { "send" },
	available = function(state: State): (boolean, "available" | "unavailable")
		if state.looking then
			return false, "unavailable"
		end
		return true, "available"
	end,
}

-- A queued click from an earlier selection must not close its replacement.
-- Only the counter travels in the target. The file stays in the mod.
local function close_diff(generation: number)
	return ui.declare_action {
		action = "changes.close_diff",
		id = `diff-{generation}`,
		effects = { "send" },
		available = function(state: State): (boolean, "available" | "unavailable")
			if state.selected == nil or state.diff_generation ~= generation then
				return false, "unavailable"
			end
			return true, "available"
		end,
	}
end

-- Git may retain an empty diff for a file that left the change list.
-- Match the view's visibility check before retaining a close target.
local function shows_diff(git: any, selected: string): boolean
	if not git or not git.available or not git.repository or git.changed == 0
		or not git.diff or git.diff.path ~= selected or not git.files then
		return false
	end
	for _, file in git.files do
		if file.path == selected then
			return file.status ~= nil
		end
	end
	return false
end

-- Asks git for `path`'s diff, or to stop sending one.
local function ask(path: string?): { any }
	return { { to = "provider:git", msg = { diff = if path then path else false } } }
end

return mod {
	region = "right",
	title = "Changes",
	-- Each time git publishes, even unchanged after a forced look: what
	-- ends a look again.
	subscribe = { "provider/git" },

	styles = {
		[".changes-summary"] = { padding = { 0, 8, 6, 8 } },
		[".changes-list"] = { padding = { 0, 4 } },
		[".changes-looking"] = { color = "muted-foreground" },
	},

	init = function(previous: any): (State, { any }?)
		local state: State = {
			selected = previous and previous.selected,
			diff_generation = (previous and previous.diff_generation or 0) + 1,
			folded = previous and previous.folded or {},
			looking = false,
		}
		-- A diff chosen before a reload or a relaunch is asked for again.
		return state, if state.selected then ask(state.selected) else nil
	end,

	update = function(state: State, msg)
		if msg == "refresh" or refresh.matches(msg) then
			if not refresh.available(state) then
				return nil
			end
			state.looking = true
			return state, { { to = "provider:git", msg = { refresh = true } } }
		elseif msg == "close" or (type(msg) == "table" and msg.action ~= nil) then
			local close = close_diff(state.diff_generation)
			if (msg == "close" or close.matches(msg)) and close.available(state) then
				state.selected = nil
				return state, ask(nil)
			end
			return nil
		elseif type(msg) ~= "table" then
			return nil
		end
		if msg.topic == "provider/git" then
			-- Invalidate a queued close when the provider withdraws the
			-- displayed diff, even if the selection itself is retained.
			if state.selected and not shows_diff(msg.value, state.selected) then
				state.diff_generation += 1
			end
			if not state.looking then
				return nil
			end
			state.looking = false
		elseif msg.pick then
			-- Choosing the open file again closes its diff.
			state.diff_generation += 1
			state.selected = if state.selected == msg.pick then nil else msg.pick
			return state, ask(state.selected)
		elseif msg.fold then
			state.folded[msg.fold] = if state.folded[msg.fold] then nil else true
		end
		return nil
	end,

	view = function(state: State, app)
		local git = app.git
		local body: any
		-- Spins, and takes no clicks, until git has looked again.
		local actions: { any } = {
			if not refresh.available(state)
				then refresh.row(state, ui.row {
					class = "changes-looking",
					width = 24,
					height = 24,
					align = "center",
					justify = "center",
					tooltip = "Looking…",
					ui.icon { name = "refresh-cw", spin = true },
				})
				else refresh.button(state, ui.button {
					icon = "refresh-cw",
					variant = "ghost",
					small = true,
					tooltip = "Look again",
				}),
		}
		if git == nil then
			body = ui.text { "Loading…", tone = "muted", size = "small" }
		elseif not git.available or not git.repository then
			body = empty_state {
				icon = "git-branch",
				title = "Not a git repository",
				message = git.reason or "Run the app from a repository to see its changes here.",
			}
		elseif git.changed == 0 then
			body = empty_state { icon = "circle-check", title = "Nothing changed", message = `{git.branch} is clean.` }
		else
			-- The lines change-tree reads, and each file's status for the diff.
			local lines: { string } = {}
			local status: { [string]: string } = {}
			for _, file in git.files do
				table.insert(lines, `{file.status}\t{file.added}\t{file.deleted}\t{file.path}`)
				status[file.path] = file.status
			end
			local more: any = if git.files_truncated then ui.text { "and more…", tone = "muted", size = "small" } else false
			local list = ui.column {
				gap = "none",
				ui.row {
					class = "changes-summary",
					gap = "small",
					align = "center",
					ui.text { `{git.changed} {if git.changed == 1 then "file" else "files"}`, size = "small", tone = "muted" },
					ui.text { `+{git.added}`, size = "small", tone = "success" },
					ui.text { `−{git.deleted}`, size = "small", tone = "danger" },
				},
				ui.column {
					class = "changes-list",
					gap = "none",
					change_tree { files = lines, selected = state.selected, folded = state.folded },
					more,
				},
			}
			local diff = git.diff
			if state.selected and status[state.selected] then
				local shown: any = if diff and diff.path == state.selected
					then diff_view {
						path = diff.path,
						status = status[diff.path],
						hunks = diff.hunks,
						grow = true,
						actions = {
							close_diff(state.diff_generation).button(state, ui.button {
								icon = "close",
								variant = "ghost",
								small = true,
								tooltip = "Close the diff",
							}),
						},
					}
					else ui.text { "Reading the diff…", tone = "muted", size = "small" }
				body = ui.vsplit {
					id = "changes",
					ui.pane { scroll = true, list },
					ui.pane { size = 360, min = 120, shown },
				}
			else
				body = ui.column { grow = true, scroll = true, gap = "none", list }
			end
		end
		return ui.panel { title = "Changes", grow = true, actions = actions, body }
	end,
}
