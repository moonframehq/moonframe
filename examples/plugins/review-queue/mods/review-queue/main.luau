-- The pull requests that wait for you, in the starter app's right panel:
-- those you were asked to review, then your own, each with how its checks
-- stand. It reads the app's own GitHub provider (`app.github`), signed in
-- once for the whole app, and a click opens the page in your browser.

local empty_state = use "empty-state"
local group_header = use "group-header"
local icon_button = use "icon-button"

type State = { folded: { [string]: boolean } }

local GROUPS = {
	{ id = "review", title = "Waiting for your review" },
	{ id = "mine", title = "Yours" },
}

-- Whether the viewer was asked to review it. An app that does not tell who
-- was asked says only that a review is needed.
local function waits(pull: any, login: string): boolean
	if pull.draft then
		return false
	elseif type(pull.reviewers) == "table" then
		return table.find(pull.reviewers, login) ~= nil
	end
	return pull.review_decision == "review_required"
end

local function group_of(pull: any, login: string): string?
	if pull.author and pull.author.login == login then
		return "mine"
	end
	return if waits(pull, login) then "review" else nil
end

-- How its checks stand: an icon, its tone, and the words for it.
local function checks(counted: any): (string?, string, string)
	if not counted or (counted.total or 0) == 0 then
		return nil, "muted", ""
	elseif counted.failed > 0 then
		return "circle-x", "danger", `{counted.failed} of {counted.total} checks failed`
	elseif counted.pending > 0 then
		return "circle-dot", "warning", `{counted.pending} of {counted.total} checks running`
	end
	return "circle-check", "success", "Checks passed"
end

-- Two lines, as the panel is narrow: the title has the first to itself.
local function row(pull: any): Element
	local icon, tone, words = checks(pull.checks)
	local author = pull.author and pull.author.login
	return ui.row {
		class = "review",
		align = "center",
		shrink = false,
		msg = { link = pull.url },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { pull.title, truncate = true, tooltip = pull.title },
			ui.text {
				`#{pull.number}{if author then ` · {author}` else ""}{if pull.draft then " · draft" else ""}`,
				class = "review-under",
				truncate = true,
			},
		},
		icon and ui.icon { name = icon :: any, tone = tone :: any, size = "small", tooltip = words },
	}
end

-- What to show before there are pull requests to show.
local function missing(github: any): Element?
	local auth = github and github.auth
	if github and github.available then
		return nil
	elseif auth and (auth.status == "signed_out" or auth.status == "pending" or auth.status == "verifying") then
		return empty_state {
			icon = "git-pull-request",
			title = "Not signed in",
			message = "Sign in to GitHub to see what waits for you.",
			action = "Sign in",
			-- The app's own dialog: only it may sign in.
			msg = { account = "github" },
			to = "forge",
		}
	elseif not github or (auth and auth.status == "checking") then
		return empty_state { icon = "git-pull-request", title = "Reading GitHub…" }
	end
	return empty_state { icon = "git-pull-request", title = "No pull requests", message = github.reason or "This project is not on GitHub." }
end

return mod<<State>> {
	region = "right",
	title = "Review Queue",
	order = 40,

	styles = {
		[".review"] = { padding = { 5, 8 }, gap = 8, radius = 6 },
		[".review:hover"] = { background = "list-hover" },
		[".review-under"] = { size = "small", color = "muted-foreground" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.folded = state.folded or {}
		return state
	end,

	update = function(state, msg)
		if msg == "refresh" then
			return state, { { to = "provider:github", msg = { refresh = true } } }
		elseif type(msg) ~= "table" then
			return
		elseif msg.fold then
			state.folded[msg.fold] = not state.folded[msg.fold]
		elseif type(msg.link) == "string" and string.match(msg.link, "^https://") then
			return state, { { to = "app:open", msg = msg.link } }
		end
	end,

	view = function(state, app)
		local github: any = app.github
		local rows: { Element } = {}
		local none = missing(github)
		if not none then
			local login = (github.viewer and github.viewer.login) or ""
			for _, group in GROUPS do
				local found: { Element } = {}
				for _, pull in github.prs or {} do
					if group_of(pull, login) == group.id then
						table.insert(found, row(pull))
					end
				end
				if #found > 0 then
					local folded = state.folded[group.id] == true
					table.insert(rows, group_header { title = group.title, count = #found, collapsed = folded, toggle = { fold = group.id } })
					if not folded then
						table.move(found, 1, #found, #rows + 1, rows)
					end
				end
			end
			if #rows == 0 then
				none = empty_state { icon = "circle-check", title = "Nothing waits for you", message = "No review is asked of you here, and none of yours is open." }
			end
		end
		return ui.panel {
			title = "Review Queue",
			grow = true,
			actions = { icon_button { icon = "refresh-cw", size = "small", tooltip = "Read GitHub again", msg = "refresh" } },
			none or ui.column { grow = true, scroll = true, gap = "none", table.unpack(rows) },
		}
	end,
}
