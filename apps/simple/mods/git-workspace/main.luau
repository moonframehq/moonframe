-- The window gets no callback, commands or view access. Only this mod's
-- own controls can ask, confirm or supply a message. Never restore pending
-- actions, repository data or a draft from saved state.
type Props = { path: string }
type State = {
	path: string,
	request: number,
	waiting: string?,
	repo: any,
	rows: { any },
	staged: { string },
	page: string,
	branch: string?,
	history: any,
	picked: any,
	patch: any,
	message: string,
	question: any,
	serial: number,
	error: string?,
	notice: string?,
	narrow: boolean?,
}

local DONE: { [string]: string } = {
	commit = "Committed staged changes",
	pull = "Pull complete",
	push = "Push complete",
	stage = "File staged",
	unstage = "File unstaged",
}

local function request(state: State, op: string, fields: any?): { any }
	local msg = fields or {}
	state.request += 1
	state.waiting = op
	state.error = nil
	state.question = nil
	msg.git = op
	msg.project = state.path
	msg.request = state.request
	msg.revision = state.repo and state.repo.revision
	return { { to = "provider:projects", msg = msg } }
end

local function clear(state: State)
	state.picked = nil
	state.patch = nil
	state.notice = nil
	state.error = nil
end

local function status(state: State, data: any)
	state.repo = data
	state.rows = {}
	state.staged = {}
	state.history = nil
	state.page = "Changes"
	for _, file in data.files do
		if file.index ~= "." then
			table.insert(state.staged, file.path)
			table.insert(state.rows, { file = file.path, staged = true, mark = file.index })
		end
	end
	for _, file in data.files do
		if file.work ~= "." then
			table.insert(state.rows, { file = file.path, staged = false, mark = file.work })
		end
	end
end

local function answer(state: State, msg: any): { any }?
	local op = msg.git_reply
	if msg.project ~= state.path or state.waiting ~= op or msg.request ~= state.request then
		return nil
	end
	state.waiting = nil
	if msg.error then
		state.error = msg.error
		return nil
	end
	if op == "status" then
		status(state, msg.data)
	elseif op == "history" then
		state.history = msg.data
	elseif op == "diff" or op == "show" then
		state.patch = msg.data
	elseif DONE[op] then
		clear(state)
		state.notice = DONE[op]
		if op == "commit" then
			state.message = ""
		end
		return request(state, "status")
	end
	return nil
end

-- Freeze the exact operation while the review replaces every other control.
local function ask(state: State, op: string)
	local title, detail, fields
	local branch = state.repo.branch
	if (op == "pull" or op == "push") and state.repo.sync then
		title = if op == "pull" then "Pull" else "Push"
		detail = if op == "pull" then `Fast-forward {branch} from origin/{branch}` else `Push {branch} to origin/{branch}`
	elseif op == "commit" and state.repo.can_commit and #state.message <= 4096 and string.find(state.message, "%S") then
		title = "Commit"
		detail = `Commit only the staged changes on {branch}\n\n{state.message}`
		fields = { message = state.message }
	elseif state.patch and state.picked and state.picked.file then
		local item = state.picked
		if op ~= (if item.staged then "unstage" else "stage") then
			return
		end
		title = if item.staged then "Unstage" else "Stage"
		detail = if item.staged then `Remove {item.file} from the index on {branch}. Keep the working copy.`
			else `Stage all changes in {item.file} on {branch}.`
		fields = { file = item.file, staged = item.staged, version = state.patch.version }
	else
		return
	end
	state.serial += 1
	state.question = { op = op, title = title, detail = detail, fields = fields }
end

local function question(state: State): Element
	local q = state.question
	local names: { Element } = {}
	if q.op == "commit" then
		for _, name in state.staged do
			table.insert(names, ui.text { name, wrap = true, size = "small" })
		end
	end
	return ui.column {
		grow = true, style = { padding = 18 },
		ui.text { `{q.title} in this repository?`, weight = "bold" },
		ui.column {
			scroll = true, grow = true,
			ui.text { state.path, style = { font = "mono" }, wrap = true },
			ui.text { q.detail, wrap = true },
			table.unpack(names),
		},
		ui.row {
			justify = "end", shrink = false,
			ui.button { "Cancel", variant = "outline", msg = { cancel = true } },
			ui.button { `Confirm {q.title}`, variant = "primary", msg = { confirm = state.serial, path = state.path, revision = state.repo.revision, op = q.op } },
		},
	}
end

local function hint(text: string): Element
	return ui.column {
		grow = true, align = "center", justify = "center", style = { padding = 12 },
		ui.text { text, tone = "muted", wrap = true },
	}
end

-- Source lists are replaced on every reply. While typing, the same
-- immutable items and diff lines let the host reuse its checked rows.
local function cached(key: string, source: any, picked: any, build: (number) -> Element): (number) -> Element
	local rows: { Element } = ui.memo(key, { source, picked or false }, function(): { Element } return {} end)
	return function(i: number)
		if not rows[i] then
			local row: any = build(i)
			if row.msg then
				table.freeze(row.msg)
			end
			rows[i] = table.freeze(row)
		end
		return rows[i]
	end
end

local function sidebar(state: State): Element
	local page = state.page
	local rows = if page == "History" then state.history or {} elseif page == "Branches" then state.repo.branches else state.rows
	if #rows == 0 then
		return hint(if page == "Changes" then "Working tree clean" elseif state.waiting then "Loading…" else "No commits yet")
	end
	return ui.list {
		id = `git-{page}`, grow = true, count = #rows, row_height = 44,
		row = cached("git-files", rows, state.picked, function(i: number)
			local row = rows[i]
			if page == "Branches" then
				return ui.item { label = row, badge = if row == state.repo.branch then "Current" else nil, msg = { branch = row } }
			elseif page == "History" then
				return ui.item {
					label = row.subject, detail = `{string.sub(row.sha, 1, 8)} · {row.date} · {row.author}`,
					selected = state.picked == row, msg = { commit = i },
				}
			end
			return ui.item {
				label = row.file, badge = row.mark, tooltip = row.file,
				detail = if row.staged then "Staged" elseif row.mark == "?" then "Untracked" elseif row.mark == "U" then "Conflict" else "Unstaged",
				selected = state.picked == row, msg = { file = i },
			}
		end),
	}
end

local function review(state: State): Element
	local item, patch = state.picked, state.patch
	if not patch or not item then
		if state.waiting then
			return hint("Loading…")
		end
		if state.page == "Branches" then
			return hint("Select a local branch to browse its history")
		end
		return hint(if state.page == "Changes" then "Select a file to review changes" else "Select a commit to view its patch")
	end
	local lines: { string } = patch.lines
	local label: string = item.file or item.subject
	return ui.column {
		grow = true, gap = "none",
		ui.row {
			class = "git-bar", align = "center", shrink = false,
			ui.text { label, weight = "semibold", truncate = true, tooltip = label },
			ui.spacer(),
			item.file and ui.button {
				if item.staged then "Unstage" else "Stage", small = true, variant = "outline",
				msg = { ask = if item.staged then "unstage" else "stage" },
			},
		},
		patch.truncated and ui.text { "Partial diff shown", tone = "warning", size = "small" },
		if #lines == 0 then hint("No text changes") else ui.list {
			id = "git-patch", grow = true, count = #lines, row_height = 21,
			scroll_to = { row = 1, seq = state.request },
			row = cached("git-lines", lines, nil, function(i: number)
				local line = lines[i]
				local sign = string.sub(line, 1, 1)
				local tone: Tone = if sign == "+" then "success" elseif sign == "-" then "danger" elseif sign == "@" then "accent" else "normal"
				return ui.text { line, tone = tone, class = "git-line", truncate = true, tooltip = line }
			end),
		},
	}
end

local function tab(state: State, page: string): Element
	return ui.button {
		page, small = true, variant = if state.page == page then "normal" else "ghost",
		msg = { page = page }, disabled = state.waiting ~= nil,
	}
end

-- In a project-workspace side pane the patch takes the list's place.
local function files(state: State): Element
	if state.narrow then
		if state.patch then
			return ui.column {
				grow = true, gap = "none",
				ui.row { ui.button { "Back", icon = "chevron-left", small = true, variant = "ghost", msg = { back = true } } },
				review(state),
			}
		end
		return sidebar(state)
	end
	return ui.hsplit {
		id = "git-review",
		ui.pane { size = 245, min = 140, fixed = true, sidebar(state) },
		ui.pane { min = 180, review(state) },
	}
end

local function body(state: State): Element
	local repo = state.repo
	if not repo then
		return hint(if state.waiting then "Reading repository…" else "Refresh to try again")
	end
	local changes = state.page == "Changes"
	local busy = state.waiting ~= nil
	local tracking = if repo.upstream ~= "" then ` · {repo.upstream}  ↑{repo.ahead} ↓{repo.behind}` else ""
	return ui.column {
		grow = true, gap = "none",
		ui.row {
			class = "git-bar", align = "center", shrink = false, gap = "small",
			ui.icon { name = "git-branch", size = "small" },
			ui.text { repo.branch .. tracking, truncate = true, size = "small" },
			ui.spacer(),
			changes and ui.button { "Pull", small = true, variant = "outline", disabled = busy or not repo.sync, msg = { ask = "pull" } },
			changes and ui.button { "Push", small = true, variant = "outline", disabled = busy or not repo.sync, msg = { ask = "push" } },
		},
		ui.row {
			class = "git-bar", shrink = false, align = "center", gap = "small",
			tab(state, "Changes"), tab(state, "History"), tab(state, "Branches"),
			if changes and not state.narrow then ui.text { `{#state.staged} staged`, tone = "muted", size = "small" }
				elseif state.page == "History" then ui.text { state.branch or repo.branch, tone = "muted", truncate = true } else nil,
		},
		changes and repo.truncated and ui.text { "Only the first 300 paths are shown. Commit disabled.", tone = "warning" },
		files(state),
		changes and ui.row {
			class = "git-bar", shrink = false, align = "center",
			ui.input { id = "commit-message", value = state.message, grow = true, placeholder = "Commit message", change = { draft = true } },
			ui.button {
				"Commit staged", small = true, variant = "primary", msg = { ask = "commit" },
				disabled = busy or not repo.can_commit or #state.message > 4096 or not string.find(state.message, "%S"),
			},
		},
	}
end

return mod<<State>> {
	title = "Git",
	guarded = true,
	saved = false,
	styles = {
		[".git-bar"] = { padding = { 6, 10 }, border = "bottom", border_color = "border" },
		[".git-line"] = { font = "mono", size = "small", padding = { 0, 8 } },
	},

	init = function(_, props: Props?)
		local state: State = {
			path = if props then props.path else "", request = 0, serial = 0,
			message = "", rows = {}, staged = {}, page = "Changes",
		}
		if state.path == "" then
			return state
		end
		return state, request(state, "status")
	end,

	update = function(state, msg, props: Props?)
		if not props or props.path ~= state.path or type(msg) ~= "table" then
			return
		end
		if msg.measured then
			state.narrow = msg.width < 520
			return
		end
		if msg.git_reply then
			return state, answer(state, msg)
		end
		if state.waiting and (not msg.refresh or DONE[state.waiting]) then
			return
		end
		local q = state.question
		if q then
			if msg.cancel then
				state.question = nil
			elseif msg.confirm == state.serial and msg.op == q.op and msg.path == state.path and msg.revision == state.repo.revision then
				return state, request(state, q.op, q.fields)
			end
			return
		end
		if msg.refresh then
			clear(state)
			state.repo = nil
			return state, request(state, "status")
		end
		if not state.repo then
			return
		end
		if msg.back then
			clear(state)
		elseif msg.draft then
			state.message = msg.value
		elseif msg.ask then
			ask(state, msg.ask)
		elseif msg.page or msg.branch then
			clear(state)
			state.page = msg.page or "History"
			state.branch = msg.branch
			if state.page == "History" then
				state.history = nil
				return state, request(state, "history", { branch = state.branch })
			end
		elseif msg.file and state.page == "Changes" and state.rows[msg.file] then
			clear(state)
			local item = state.rows[msg.file]
			state.picked = item
			return state, request(state, "diff", { file = item.file, staged = item.staged })
		elseif msg.commit and state.page == "History" and state.history and state.history[msg.commit] then
			clear(state)
			state.picked = state.history[msg.commit]
			return state, request(state, "show", { branch = state.branch, sha = state.picked.sha })
		end
	end,

	view = function(state, _, props: Props?)
		if not props or props.path ~= state.path or state.path == "" then
			return hint("Choose a repository with its own pane id")
		end
		if state.question then
			return question(state)
		end
		return ui.column {
			grow = true, gap = "none",
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			ui.row {
				class = "git-bar", align = "center", shrink = false,
				ui.text { state.path, weight = "semibold", truncate = true, tooltip = state.path },
				ui.spacer(),
				ui.button { "Refresh", icon = "refresh-cw", small = true, variant = "ghost", msg = { refresh = true }, disabled = state.waiting ~= nil and DONE[state.waiting] ~= nil },
			},
			state.error and ui.text { state.error, tone = "danger", wrap = true },
			state.notice and ui.text { state.notice, tone = "success", size = "small" },
			state.waiting and DONE[state.waiting] and ui.text { `Running git {state.waiting}…`, tone = "muted" },
			body(state),
		}
	end,
}
