-- The user's pull requests, with this demo playing GitHub. In an app, leave
-- out `to`: the `accounts` provider asks the real one, and asks the user
-- before it merges.
local account_work = use "account-work"
local segmented = use "segmented"

-- number, title, state of its checks, how it stands, review, author, updated.
local PULLS: { any } = {
	{ 482, "Keep the draft when a chat is closed", "SUCCESS", "CLEAN", "APPROVED", "you", "2026-12-25", "desk" },
	{ 479, "Read calendars in the user's own time zone", "SUCCESS", "BLOCKED", "REVIEW_REQUIRED", "mina", "2026-12-25", "desk" },
	{ 118, "Retry an upload that lost its connection", "FAILURE", "UNSTABLE", nil, "you", "2026-12-24", "sync" },
	{ 485, "Search inside attachments", "PENDING", "UNSTABLE", nil, "you", "2026-12-25", "desk" },
	{ 466, "Dark icons on the welcome page", "SUCCESS", "BLOCKED", "REVIEW_REQUIRED", "you", "2026-12-22", "site" },
	{ 460, "Update the French translation", "SUCCESS", "DIRTY", nil, "you", "2026-12-19", "desk" },
}

local function node(pull: any, issue: boolean): any
	local number, author = pull[1], pull[6]
	return {
		kind = if issue then "Issue" else "PullRequest",
		id = `n{number}`,
		number = number,
		title = pull[2],
		url = `https://github.com/harbor/{pull[8]}/pull/{number}`,
		state = "OPEN",
		isDraft = false,
		updatedAt = `{pull[7]}T09:00:00Z`,
		headRefOid = `head{number}`,
		baseRefName = "main",
		reviewDecision = pull[5],
		author = { login = author },
		repository = { nameWithOwner = `harbor/{pull[8]}`, viewerPermission = "WRITE", viewerDefaultMergeMethod = "SQUASH" },
		reviewRequests = { nodes = if pull[5] == "REVIEW_REQUIRED" then { { requestedReviewer = { login = if author == "you" then "mina" else "you" } } } else {} },
		labels = { nodes = { { name = "bug" } } },
		assignees = { nodes = { { login = author } } },
	}
end

local function respond(request: any, merged: { [string]: boolean }): any
	local variables = request.body and request.body.variables
	if request.path ~= "/graphql" then
		merged[request.path] = true
		return { merged = true }
	end
	local nodes: { any } = {}
	if variables.q then
		local issues = string.find(variables.q, "is:issue", 1, true) ~= nil
		local asked = string.find(variables.q, "review-requested", 1, true) ~= nil
		for _, pull in PULLS do
			local gone = merged[`/repos/harbor/{pull[8]}/pulls/{pull[1]}/merge`]
			if (issues or asked == (pull[6] ~= "you")) and not gone then
				table.insert(nodes, node(pull, issues))
			end
		end
		return { data = { viewer = { login = "you" }, search = { issueCount = #nodes, pageInfo = { hasNextPage = false }, nodes = nodes } } }
	end
	for _, pull in PULLS do
		local id = `n{pull[1]}`
		local rollup: any = { state = pull[3] }
		if variables.ids and table.find(variables.ids, id) then
			table.insert(nodes, { id = id, headRefOid = `head{pull[1]}`, mergeable = if pull[4] == "DIRTY" then "CONFLICTING" else "MERGEABLE", mergeStateStatus = pull[4], commits = { nodes = { { commit = { statusCheckRollup = rollup } } } } })
		elseif variables.id == id then
			rollup.contexts = {
				totalCount = 3,
				nodes = {
					{ name = "Tests, Mac", status = "COMPLETED", conclusion = "SUCCESS" },
					{ name = "Tests, Linux", status = if pull[3] == "PENDING" then "IN_PROGRESS" else "COMPLETED", conclusion = pull[3] },
					{ context = "Style", state = "SUCCESS" },
				},
			}
			return { data = { node = {
				id = id,
				headRefOid = `head{pull[1]}`,
				bodyText = "Closing a chat dropped what was typed in it.\n\nWhat was typed is now kept with the chat, and shows when it is opened again.",
				additions = 184,
				deletions = 62,
				changedFiles = 7,
				latestOpinionatedReviews = { nodes = if pull[5] == "APPROVED" then { { state = "APPROVED", author = { login = "mina" } } } else {} },
				closingIssuesReferences = { nodes = { { number = 455, title = "Lost my message" } } },
				commits = { nodes = { { commit = { statusCheckRollup = rollup } } } },
			} } }
		end
	end
	return { data = { nodes = nodes } }
end

type State = { show: string, merged: { [string]: boolean } }

return mod<<State>> {
	init = function(previous)
		return previous or { show = "pulls", merged = {} }
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.request then
			local answer = { reply = msg.id, ok = true, status = 200, body = respond(msg.request, state.merged) }
			return state, { { to = `account-work#{state.show}`, msg = answer } }
		elseif type(msg) == "table" and msg.select then
			state.show = msg.select
		end
		return state
	end,

	view = function(state)
		return ui.column {
			grow = true,
			height = 600,
			gap = "normal",
			ui.row { segmented { options = { { id = "pulls", label = "Pull requests" }, { id = "issues", label = "Issues" } }, selected = state.show } },
			account_work { id = state.show, to = "parent", show = state.show },
		}
	end,
}
