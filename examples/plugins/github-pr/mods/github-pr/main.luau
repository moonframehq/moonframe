-- Pull request status, CI checks, review state, merge flow, and other open
-- PRs for the active worktree in Simple's right panel.
--
-- Tracks the active worktree from `simple/chats`, `app.chat`, and `app.projects`
-- (falling back cleanly when a chat has no worktree), talks on demand to the
-- plugin's `github-pr` process provider (no idle polling), and uses
-- `app:suggest` (never auto-sending) for chat quick actions.

local checks_view = use "checks"
local diff_counts = use "diff-counts"
local empty_state = use "empty-state"
local group_header = use "group-header"
local icon_button = use "icon-button"
local loading = use "loading"
local notice = use "notice"
local pr_badge = use "pr-badge"
local segmented = use "segmented"

type Worktree = {
	path: string,
	branch: string,
	repo: string,
	root: string,
	primary: boolean,
}

type ChatMeta = {
	cwd: string?,
	host: string?,
	owner: string?,
}

type MergeMethod = "squash" | "merge" | "rebase"

type Check = {
	name: string,
	state: string,
	detail: string?,
	url: string?,
}

type CheckCounts = {
	total: number,
	passed: number,
	failed: number,
	pending: number,
	skipped: number,
	cancelled: number,
}

type PullRequest = {
	number: number,
	title: string,
	url: string,
	state: string,
	draft: boolean,
	base_ref: string,
	head_ref: string,
	head_oid: string?,
	mergeable: string,
	merge_state: string,
	review_decision: string,
	additions: number?,
	deletions: number?,
	checks: { Check },
	checks_summary: CheckCounts,
	can_merge: boolean,
}

type OpenPull = {
	number: number,
	title: string,
	url: string,
	draft: boolean,
	head_ref: string,
	base_ref: string,
	merge_state: string,
	review_decision: string,
	checks_summary: CheckCounts,
}

type Published = {
	available: boolean,
	reason: string?,
	error_kind: string?,
	path: string?,
	loading: boolean,
	pr: PullRequest?,
	other_prs: { OpenPull },
	busy: string?,
	notice: string?,
	error: string?,
	merge_fallback: boolean?,
}

type MergeRequest = {
	path: string,
	number: number,
	method: MergeMethod?,
	head_oid: string?,
}

type State = {
	chat: string?,
	folder: string?,
	worktree: Worktree?,
	inspected: string?,
	inspected_branch: string?,
	checks_collapsed: boolean,
	others_collapsed: boolean,
	confirm_merge: number?,
	merge_method: MergeMethod,
	suggest_note: string?,
	suggest_error: string?,
}

-- `app:suggest` allows up to 500 characters on 8 lines, no control characters.
local SUGGEST_LIMIT = 480

-- In-memory caches of the latest `provider/chat` and `provider/projects`
-- snapshots so `update` can resolve the active worktree without serializing
-- the workspace lists into mod state.
local chats_by_id: { [string]: ChatMeta } = {}
local trees_by_path: { [string]: Worktree } = {}

local function norm_path(path: string): string
	local unified = string.gsub(path, "\\", "/")
	if #unified > 1 then
		unified = string.gsub(unified, "/+$", "")
	end
	return unified
end

local function last_part(path: string): string
	return string.match(norm_path(path), "([^/]+)$") or path
end

local function index_chats(value: any)
	local next_map: { [string]: ChatMeta } = {}
	for _, chat in (type(value) == "table" and value.chats) or {} do
		if type(chat) == "table" and type(chat.id) == "string" then
			next_map[chat.id] = { cwd = chat.cwd, host = chat.host, owner = chat.owner }
		end
	end
	chats_by_id = next_map
end

local function index_projects(value: any)
	local next_map: { [string]: Worktree } = {}
	local function add(path: any, branch: any, root: string)
		if type(path) ~= "string" or path == "" then
			return
		end
		local key = norm_path(path)
		if next_map[key] then
			return
		end
		local resolved_branch = if type(branch) == "string" and branch ~= "" and branch ~= "HEAD" then branch else last_part(path)
		next_map[key] = {
			path = path,
			branch = resolved_branch,
			repo = last_part(root),
			root = root,
			primary = norm_path(path) == norm_path(root),
		}
	end
	for _, project in (type(value) == "table" and value.projects) or {} do
		if type(project) ~= "table" or type(project.path) ~= "string" then
			continue
		end
		local listed = if type(project.worktrees) == "table" then project.worktrees else {}
		local root = if listed[1] and type(listed[1].path) == "string" then listed[1].path else project.path
		add(project.path, project.branch, root)
		for _, tree in listed do
			if type(tree) == "table" then
				add(tree.path, tree.branch, root)
			end
		end
	end
	trees_by_path = next_map
end

local function home_of(cwd: string): Worktree?
	local path = norm_path(cwd)
	while path ~= "" do
		local found = trees_by_path[path]
		if found then
			return found
		end
		local parent = string.match(path, "^(.*)/[^/]+$")
		if not parent or parent == path then
			break
		end
		path = parent
	end
	return nil
end

local function resolve_worktree(folder: string?, chat_id: string?): Worktree?
	if folder and folder ~= "" then
		local known = home_of(folder)
		if known then
			return known
		end
		return { path = folder, branch = "", repo = last_part(folder), root = folder, primary = false }
	end
	if not chat_id then
		return nil
	end
	local chat = chats_by_id[chat_id]
	if not chat or chat.host ~= nil or not chat.cwd or chat.cwd == "" then
		return nil
	end
	return home_of(chat.cwd)
end

local function same_worktree(a: Worktree?, b: Worktree?): boolean
	if a == nil and b == nil then
		return true
	end
	if a == nil or b == nil then
		return false
	end
	return a.path == b.path and a.branch == b.branch and a.repo == b.repo
end

local function clamp_suggestion(text: string): string
	local clean = string.gsub(text, "[%c]", " ")
	clean = string.gsub(clean, "%s+", " ")
	clean = string.match(clean, "^%s*(.-)%s*$") or ""
	if #clean <= SUGGEST_LIMIT then
		return clean
	end
	return string.sub(clean, 1, SUGGEST_LIMIT - 3) .. "..."
end

local function open_pr_prompt(branch: string?): string
	if branch and branch ~= "" then
		return clamp_suggestion(`Commit the current changes on branch {branch}, push to origin, and open a GitHub pull request with a clear title and summary.`)
	end
	return "Commit the current changes, push to origin, and open a GitHub pull request with a clear title and summary."
end

local function fix_ci_prompt(number: number, failed: { string }): string
	local names: { string } = {}
	for index = 1, math.min(#failed, 4) do
		table.insert(names, failed[index])
	end
	local suffix = if #failed > 4 then ` (+{#failed - 4} more)` else ""
	local detail = if #names > 0 then ` ({table.concat(names, ", ")}{suffix})` else ""
	return clamp_suggestion(`CI failed on PR #{number}{detail}. Inspect the failing check logs with gh pr checks, fix the root cause, verify locally, and push.`)
end

local function merge_base_prompt(number: number, base: string, head: string, conflicted: boolean): string
	local target = if base ~= "" then base else "main"
	local current = if head ~= "" then head else "this branch"
	if conflicted then
		return clamp_suggestion(`PR #{number} has merge conflicts with {target}. Fetch origin, merge origin/{target} into {current}, resolve the conflicts carefully, run checks, and push.`)
	end
	return clamp_suggestion(`PR #{number} is behind {target}. Fetch origin, merge origin/{target} into {current}, verify checks pass, and push.`)
end

local function sync_worktree(state: State): (State?, { Send }?)
	local next_tree = resolve_worktree(state.folder, state.chat)
	local next_path = if next_tree then next_tree.path else nil
	local next_branch = if next_tree then next_tree.branch else nil
	if same_worktree(state.worktree, next_tree) and next_path == state.inspected then
		return nil, nil
	end
	local prev_branch = state.inspected_branch
	state.worktree = next_tree
	if next_path == state.inspected then
		-- Branch populated for the first time after an initial folder-only open.
		if not prev_branch or prev_branch == "" then
			state.inspected_branch = next_branch
			return state, nil
		end
		if next_branch == prev_branch then
			return state, nil
		end
		-- Branch changed at the same worktree path: clear stale PR state and re-inspect.
		state.inspected_branch = next_branch
		state.confirm_merge = nil
		state.suggest_note = nil
		state.suggest_error = nil
		if next_path then
			return state, { send "provider:github-pr" { inspect = next_path, force = true, reset = true } }
		end
		return state, nil
	end
	local had_inspected = state.inspected ~= nil
	state.inspected = next_path
	state.inspected_branch = next_branch
	state.confirm_merge = nil
	state.suggest_note = nil
	state.suggest_error = nil
	if next_path then
		return state, { send "provider:github-pr" { inspect = next_path } }
	end
	if had_inspected then
		return state, { send "provider:github-pr" { clear = true } }
	end
	return state, nil
end

-- View helpers -----------------------------------------------------------

local function pr_tone(pr: PullRequest): string
	if pr.state == "merged" then
		return "merged"
	elseif pr.state == "closed" then
		return "closed"
	elseif pr.draft or pr.state == "draft" then
		return "draft"
	elseif pr.checks_summary.failed > 0 or pr.mergeable == "conflicting" or pr.merge_state == "dirty" or pr.review_decision == "changes_requested" then
		return "attention"
	elseif pr.can_merge then
		return "ready"
	end
	return "waiting"
end

local function pr_state_label(pr: PullRequest): string
	if pr.state == "merged" then
		return "Merged"
	elseif pr.state == "closed" then
		return "Closed"
	elseif pr.draft or pr.state == "draft" then
		return "Draft"
	end
	return "Open"
end

local function checks_dot(summary: CheckCounts): string?
	if summary.failed > 0 then
		return "failed"
	elseif summary.pending > 0 then
		return "pending"
	elseif summary.passed > 0 then
		return "passed"
	end
	return nil
end

local function merge_status(pr: PullRequest): (string, string, string)
	if pr.state == "merged" then
		return "git-merge", "muted", "Merged"
	elseif pr.state == "closed" then
		return "git-pull-request-closed", "muted", "Closed"
	elseif pr.draft or pr.state == "draft" then
		return "git-pull-request-draft", "muted", "Draft PR"
	elseif pr.mergeable == "conflicting" or pr.merge_state == "dirty" then
		return "triangle-alert", "danger", "Merge conflicts"
	elseif pr.merge_state == "behind" then
		local base = if pr.base_ref ~= "" then pr.base_ref else "main"
		return "triangle-alert", "warning", `Behind {base}`
	elseif pr.checks_summary.failed > 0 or (pr.merge_state == "unstable" and pr.checks_summary.pending == 0) then
		return "circle-x", "danger", "Checks failing"
	elseif pr.checks_summary.pending > 0 then
		return "circle-dot", "warning", "Checks running"
	elseif pr.merge_state == "blocked" then
		return "triangle-alert", "warning", "Blocked by branch rules"
	elseif pr.can_merge then
		return "circle-check", "success", "Ready to merge"
	elseif pr.mergeable == "unknown" then
		return "circle-dot", "muted", "Checking mergeability…"
	end
	return "git-pull-request", "muted", "Open"
end

local function review_status(decision: string): (string, string, string)
	if decision == "approved" then
		return "circle-check", "success", "Approved"
	elseif decision == "changes_requested" then
		return "circle-x", "danger", "Changes requested"
	elseif decision == "review_required" then
		return "circle-dot", "warning", "Review required"
	end
	return "circle-dot", "muted", "No review required"
end

local function merge_tooltip(pr: PullRequest): string
	if pr.can_merge then
		return `Merge PR #{pr.number}`
	elseif pr.draft or pr.state == "draft" then
		return "Mark the PR ready for review before merging"
	elseif pr.mergeable == "conflicting" or pr.merge_state == "dirty" then
		return "Resolve merge conflicts before merging"
	elseif pr.merge_state == "behind" then
		return `Update with {if pr.base_ref ~= "" then pr.base_ref else "main"} before merging`
	elseif pr.checks_summary.failed > 0 then
		return "Fix failing CI checks before merging"
	elseif pr.checks_summary.pending > 0 then
		return "Wait for running CI checks to finish"
	elseif pr.review_decision == "changes_requested" then
		return "Address requested review changes before merging"
	elseif pr.review_decision == "review_required" then
		return "Approval is required before merging"
	end
	return "PR is not mergeable yet"
end

local function error_title(kind: string?): string
	if kind == "missing_gh" then
		return "GitHub CLI not found"
	elseif kind == "unauthenticated" then
		return "Not signed in to GitHub"
	elseif kind == "no_repo" then
		return "Not a GitHub repository"
	end
	return "Unable to read GitHub"
end

local function other_pr_row(pull: OpenPull): Element
	local summary = pull.checks_summary
	local icon_name: string? = nil
	local icon_tone = "muted"
	local icon_tip = ""
	if summary.failed > 0 then
		icon_name, icon_tone, icon_tip = "circle-x", "danger", `{summary.failed} of {summary.total} checks failed`
	elseif summary.pending > 0 then
		icon_name, icon_tone, icon_tip = "circle-dot", "warning", `{summary.pending} of {summary.total} checks running`
	elseif summary.passed > 0 then
		icon_name, icon_tone, icon_tip = "circle-check", "success", "Checks passed"
	end
	local sub = `#{pull.number}`
	if pull.head_ref ~= "" then
		sub ..= ` · {pull.head_ref}`
	end
	if pull.draft then
		sub ..= " · draft"
	end
	return ui.row {
		class = "ghpr-other",
		align = "center",
		shrink = false,
		msg = { link = pull.url },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { pull.title, truncate = true, tooltip = pull.title },
			ui.text { sub, size = "small", tone = "muted", truncate = true },
		},
		icon_name and ui.icon { name = icon_name :: any, tone = icon_tone :: any, size = "small", tooltip = icon_tip },
	}
end

local function other_prs_section(state: State, pulls: { OpenPull }): Element?
	if #pulls == 0 then
		return nil
	end
	local rows: { Element } = {}
	if not state.others_collapsed then
		for _, pull in pulls do
			table.insert(rows, other_pr_row(pull))
		end
	end
	return ui.column {
		class = "ghpr-section",
		gap = "none",
		group_header {
			title = "Your other open PRs",
			count = #pulls,
			collapsed = state.others_collapsed,
			toggle = "toggle_others",
		},
		table.unpack(rows),
	}
end

local function status_line(icon_name: string, tone: string, label: string, title: string): Element
	return ui.row {
		class = "ghpr-status-row",
		align = "center",
		gap = "small",
		ui.icon { name = icon_name :: any, tone = tone :: any, size = "small" },
		ui.text { title, size = "small", tone = "muted" },
		ui.spacer(),
		ui.text { label, size = "small", tone = tone :: any, weight = "medium" },
	}
end

local function draw_pr(state: State, worktree: Worktree, data: Published, pr: PullRequest): { Element }
	local failed_names: { string } = {}
	local check_rows: { any } = {}
	for index, check in pr.checks do
		if check.state == "failed" then
			table.insert(failed_names, check.name)
		end
		table.insert(check_rows, {
			id = `{index}-{check.name}`,
			name = check.name,
			state = check.state,
			detail = check.detail,
			msg = if check.url then { link = check.url } else nil,
		})
	end

	local has_failed = pr.checks_summary.failed > 0 or (pr.merge_state == "unstable" and pr.checks_summary.pending == 0)
	local is_conflicted = pr.mergeable == "conflicting" or pr.merge_state == "dirty"
	local needs_base = is_conflicted or pr.merge_state == "behind"
	local base_name = if pr.base_ref ~= "" then pr.base_ref else "main"
	local m_icon, m_tone, m_label = merge_status(pr)
	local r_icon, r_tone, r_label = review_status(pr.review_decision)
	local confirming = state.confirm_merge == pr.number and pr.can_merge and pr.state == "open"
	local busy = data.busy ~= nil

	local header_card = ui.column {
		class = "ghpr-card",
		gap = "small",
		ui.row {
			align = "center",
			gap = "small",
			pr_badge {
				number = pr.number,
				tone = pr_tone(pr),
				label = pr_state_label(pr),
				checks = checks_dot(pr.checks_summary),
				tooltip = `Open PR #{pr.number} on GitHub`,
				msg = { link = pr.url },
			},
			ui.spacer(),
			(pr.additions ~= nil or pr.deletions ~= nil) and diff_counts { added = pr.additions, removed = pr.deletions },
			icon_button { icon = "external-link", size = "small", tooltip = "Open on GitHub", msg = { link = pr.url } },
		},
		ui.text { pr.title, weight = "semibold", tooltip = pr.title },
		ui.row {
			align = "center",
			gap = "small",
			ui.icon { name = "git-branch", size = "small", tone = "muted" },
			ui.text {
				`{pr.head_ref} → {base_name}`,
				class = "ghpr-branch",
				truncate = true,
				tooltip = `{pr.head_ref} into {base_name}`,
			},
		},
	}

	local status_box = ui.column {
		class = "ghpr-box",
		gap = "none",
		status_line(m_icon, m_tone, m_label, "Merge"),
		ui.row { class = "ghpr-sep" },
		status_line(r_icon, r_tone, r_label, "Review"),
	}

	local actions: { Element } = {}
	if has_failed and pr.state ~= "merged" and pr.state ~= "closed" then
		table.insert(actions, ui.button {
			label = "Fix CI",
			icon = "wrench",
			small = true,
			variant = "primary",
			tooltip = "Suggest fixing the failing CI checks in the chat box",
			msg = { suggest_fix_ci = { number = pr.number, failed = failed_names } },
		})
	end
	if needs_base and pr.state ~= "merged" and pr.state ~= "closed" then
		table.insert(actions, ui.button {
			label = `Merge {base_name}`,
			icon = "git-merge",
			small = true,
			variant = "outline",
			tooltip = `Suggest merging {base_name} into {pr.head_ref} in the chat box`,
			msg = { suggest_merge_base = { number = pr.number, base = base_name, head = pr.head_ref, conflicted = is_conflicted } },
		})
	end
	if pr.state == "open" or pr.state == "draft" then
		if not confirming then
			table.insert(actions, ui.button {
				label = data.busy or "Merge PR",
				icon = "git-merge",
				small = true,
				variant = if pr.can_merge and not has_failed then "primary" else "outline",
				disabled = not pr.can_merge or busy or data.loading,
				tooltip = merge_tooltip(pr),
				msg = { ask_merge = pr.number },
			})
		end
	end
	table.insert(actions, ui.button {
		label = "Open on GitHub",
		icon = "external-link",
		small = true,
		variant = "ghost",
		msg = { link = pr.url },
	})

	local confirm_box: Element? = nil
	if confirming then
		confirm_box = ui.column {
			class = "ghpr-confirm",
			gap = "small",
			ui.text { `Merge #{pr.number} into {base_name}?`, size = "small", weight = "medium" },
			segmented {
				small = true,
				grow = true,
				event = "merge_method",
				selected = state.merge_method,
				options = {
					{ id = "squash", label = "Squash" },
					{ id = "merge", label = "Merge" },
					{ id = "rebase", label = "Rebase" },
				},
			},
			ui.row {
				gap = "small",
				align = "center",
				ui.spacer(),
				ui.button { label = "Cancel", small = true, variant = "ghost", msg = "cancel_merge" },
				ui.button {
					label = "Confirm merge",
					icon = "check",
					small = true,
					variant = "primary",
					disabled = busy,
					msg = { do_merge = { path = worktree.path, number = pr.number, head_oid = pr.head_oid } },
				},
			},
		}
	end

	local checks_block: Element = if #check_rows > 0
		then checks_view {
			title = "Checks",
			checks = check_rows,
			collapsed = state.checks_collapsed,
			toggle = "toggle_checks",
		}
		else ui.row {
			class = "ghpr-empty-checks",
			align = "center",
			gap = "small",
			ui.icon { name = "circle-dot", size = "small", tone = "muted" },
			ui.text { "No CI checks reported yet", size = "small", tone = "muted" },
		}

	local blocks: { Element } = { header_card, status_box }
	if data.notice then
		table.insert(blocks, notice { tone = "success", text = data.notice })
	end
	if data.error then
		table.insert(blocks, notice {
			tone = "danger",
			text = data.error,
			action = if data.merge_fallback then { label = "Open on GitHub", msg = { link = pr.url }, variant = "outline" } else nil,
		})
	end
	if state.suggest_error then
		table.insert(blocks, notice { tone = "warning", text = state.suggest_error })
	elseif state.suggest_note then
		table.insert(blocks, notice { tone = "info", text = state.suggest_note })
	end
	table.insert(blocks, ui.row { class = "ghpr-actions", wrap = true, gap = "small", table.unpack(actions) })
	if confirm_box then
		table.insert(blocks, confirm_box)
	end
	table.insert(blocks, checks_block)
	return blocks
end

return mod<<State>> {
	region = "right",
	title = "GitHub PR",
	tab = { title = "PR", icon = "git-pull-request" },
	guarded = true,
	subscribe = { "simple/chats", "provider/chat", "provider/projects" },

	styles = {
		[".ghpr-head"] = { padding = { 8, 10, 8, 12 }, border = "bottom", border_color = "border", gap = 6 },
		[".ghpr-body"] = { padding = 10, gap = 10 },
		[".ghpr-card"] = { background = "card", border = "all", border_color = "border", radius = 8, padding = 10 },
		[".ghpr-branch"] = { size = "small", color = "muted-foreground", font = "mono" },
		[".ghpr-box"] = { border = "all", border_color = "border", radius = 8 },
		[".ghpr-status-row"] = { padding = { 7, 10 } },
		[".ghpr-sep"] = { height = 1, background = "border/70" },
		[".ghpr-actions"] = { gap = 6 },
		[".ghpr-confirm"] = { background = "secondary/60", border = "all", border_color = "accent/40", radius = 8, padding = 10 },
		[".ghpr-empty-checks"] = { border = "all", border_color = "border", radius = 8, padding = { 8, 10 } },
		[".ghpr-section"] = { gap = 2 },
		[".ghpr-other"] = { padding = { 6, 8 }, gap = 8, radius = 6 },
		[".ghpr-other:hover"] = { background = "list-hover" },
	},

	init = function(previous: any): State
		local state = if type(previous) == "table" then previous else {}
		state.chat = nil
		state.folder = nil
		state.worktree = nil
		state.inspected = nil
		state.inspected_branch = nil
		state.checks_collapsed = state.checks_collapsed == true
		state.others_collapsed = state.others_collapsed == true
		state.confirm_merge = nil
		state.merge_method = if state.merge_method == "merge" or state.merge_method == "rebase" then state.merge_method else "squash"
		state.suggest_note = nil
		state.suggest_error = nil
		return state
	end,

	update = function(state: State, msg: any): (State?, { Send }?)
		if msg == "refresh" then
			if not state.worktree then
				return nil, nil
			end
			state.confirm_merge = nil
			state.suggest_note = nil
			state.suggest_error = nil
			state.inspected = state.worktree.path
			return state, { send "provider:github-pr" { inspect = state.worktree.path, force = true } }
		elseif msg == "toggle_checks" then
			state.checks_collapsed = not state.checks_collapsed
			return state, nil
		elseif msg == "toggle_others" then
			state.others_collapsed = not state.others_collapsed
			return state, nil
		elseif msg == "cancel_merge" then
			state.confirm_merge = nil
			return state, nil
		elseif type(msg) ~= "table" then
			return nil, nil
		end

		if msg.topic == "simple/chats" then
			local shell = if type(msg.value) == "table" then msg.value else {}
			state.chat = if type(shell.current) == "string" then shell.current else nil
			state.folder = if type(shell.folder) == "string" and shell.folder ~= "" then shell.folder else nil
			return sync_worktree(state)
		elseif msg.topic == "provider/chat" then
			index_chats(msg.value)
			return sync_worktree(state)
		elseif msg.topic == "provider/projects" then
			index_projects(msg.value)
			return sync_worktree(state)
		end

		if msg.suggested then
			state.suggest_note = if msg.ok then "Added suggestion to the chat box." else nil
			state.suggest_error = if not msg.ok then tostring(msg.error or "Could not add suggestion to the chat box.") else nil
			return state, nil
		end

		if type(msg.link) == "string" and string.match(msg.link, "^https://") then
			return state, { { to = "app:open", msg = msg.link } }
		end

		if msg.suggest_open_pr then
			local branch = if type(msg.suggest_open_pr) == "table" and type(msg.suggest_open_pr.branch) == "string"
				then msg.suggest_open_pr.branch
				elseif state.worktree then state.worktree.branch
				else nil
			state.suggest_note, state.suggest_error = nil, nil
			return state, { { to = "app:suggest", msg = { text = open_pr_prompt(branch), reply = { suggested = true } } } }
		end

		if type(msg.suggest_fix_ci) == "table" and type(msg.suggest_fix_ci.number) == "number" then
			local failed = if type(msg.suggest_fix_ci.failed) == "table" then msg.suggest_fix_ci.failed else {}
			state.suggest_note, state.suggest_error = nil, nil
			return state, { { to = "app:suggest", msg = { text = fix_ci_prompt(msg.suggest_fix_ci.number, failed), reply = { suggested = true } } } }
		end

		if type(msg.suggest_merge_base) == "table" and type(msg.suggest_merge_base.number) == "number" then
			local info = msg.suggest_merge_base
			local text = merge_base_prompt(info.number, tostring(info.base or "main"), tostring(info.head or ""), info.conflicted == true)
			state.suggest_note, state.suggest_error = nil, nil
			return state, { { to = "app:suggest", msg = { text = text, reply = { suggested = true } } } }
		end

		if type(msg.ask_merge) == "number" then
			state.confirm_merge = msg.ask_merge
			return state, nil
		end

		if msg.merge_method == "squash" or msg.merge_method == "merge" or msg.merge_method == "rebase" then
			state.merge_method = msg.merge_method
			return state, nil
		end

		if type(msg.do_merge) == "table" and type(msg.do_merge.path) == "string" and type(msg.do_merge.number) == "number" then
			state.confirm_merge = nil
			state.suggest_note = nil
			state.suggest_error = nil
			local req: MergeRequest = {
				path = msg.do_merge.path,
				number = msg.do_merge.number,
				method = state.merge_method,
				head_oid = if type(msg.do_merge.head_oid) == "string" then msg.do_merge.head_oid else nil,
			}
			return state, { send "provider:github-pr" { merge = req } }
		end

		return nil, nil
	end,

	view = function(state: State, app: App): Element
		local worktree = state.worktree
		if not worktree then
			return empty_state {
				icon = "folder-git-2",
				title = "No worktree active",
				message = "Open a chat in a git worktree to see its pull request, CI checks, and merge status.",
			}
		end

		local data = app["github-pr"]
		local matches = data ~= nil and data.path ~= nil and norm_path(data.path) == norm_path(worktree.path)
		local busy_or_loading = matches and data ~= nil and (data.loading or data.busy ~= nil)
		local label = if worktree.branch ~= "" then `{worktree.repo} · {worktree.branch}` else worktree.repo

		local head = ui.row {
			class = "ghpr-head",
			align = "center",
			shrink = false,
			ui.icon { name = "git-branch", size = "small", tone = "muted" },
			ui.row {
				grow = true,
				ui.text { label, size = "small", weight = "medium", truncate = true, tooltip = worktree.path },
			},
			icon_button {
				icon = "refresh-cw",
				size = "small",
				tooltip = "Refresh PR and checks",
				disabled = busy_or_loading,
				msg = "refresh",
			},
		}

		if not data or (not matches and data.available) or (data.loading and not data.pr and not data.error and data.available) then
			return ui.column {
				grow = true,
				gap = "none",
				head,
				loading { text = "Reading GitHub…", block = true },
			}
		end

		if not data.available then
			return ui.column {
				grow = true,
				gap = "none",
				head,
				empty_state {
					icon = "git-pull-request",
					title = error_title(data.error_kind),
					message = data.reason or "Unable to read GitHub.",
					action = "Try again",
					msg = "refresh",
				},
			}
		end

		local items: { Element } = {}
		if data.pr then
			for _, block in draw_pr(state, worktree, data, data.pr) do
				table.insert(items, block)
			end
		else
			local branch_desc = if worktree.branch ~= "" then `No pull request is open for {worktree.branch} yet.` else "No pull request is open for this branch yet."
			table.insert(items, empty_state {
				icon = "git-pull-request",
				title = "No pull request yet",
				message = branch_desc,
				action = "Open PR in chat",
				msg = { suggest_open_pr = { branch = worktree.branch } },
			})
			if state.suggest_error then
				table.insert(items, notice { tone = "warning", text = state.suggest_error })
			elseif state.suggest_note then
				table.insert(items, notice { tone = "info", text = state.suggest_note })
			end
		end

		local others = other_prs_section(state, data.other_prs or {})
		if others then
			table.insert(items, others)
		end

		return ui.column {
			grow = true,
			gap = "none",
			head,
			ui.column {
				class = "ghpr-body",
				grow = true,
				scroll = true,
				table.unpack(items),
			},
		}
	end,
}
