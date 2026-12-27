-- What GitHub says of a pull request or an issue, as an item of a `work-list`:
-- the queries `account-work` asks with, and which stage each goes in.
-- `account-work-rows {}` gives the functions.

-- What a row shows without how it stands: the rest in one query with this is
-- more than GitHub answers in its ten seconds.
local FIND = [[query($q: String!, $n: Int!, $after: String) {
  viewer { login }
  search(type: ISSUE, query: $q, first: $n, after: $after) {
    issueCount
    pageInfo { hasNextPage endCursor }
    nodes {
      ... on PullRequest {
        kind: __typename id number title url state isDraft updatedAt headRefOid baseRefName reviewDecision
        author { login }
        repository { nameWithOwner viewerPermission viewerDefaultMergeMethod }
        reviewRequests(first: 10) { nodes { requestedReviewer { ... on User { login } ... on Team { name } } } }
      }
      ... on Issue {
        kind: __typename id number title url state updatedAt
        author { login }
        repository { nameWithOwner }
        labels(first: 4) { nodes { name } }
        assignees(first: 5) { nodes { login } }
        comments { totalCount }
      }
    }
  }
}]]

local STAND = [[query($ids: [ID!]!) {
  nodes(ids: $ids) {
    ... on PullRequest { id headRefOid mergeable mergeStateStatus commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } }
  }
}]]

local ONE = [[query($id: ID!) {
  node(id: $id) {
    ... on PullRequest {
      id headRefOid bodyText additions deletions changedFiles
      latestOpinionatedReviews(first: 10) { nodes { state author { login } } }
      closingIssuesReferences(first: 5) { nodes { number title } }
      commits(last: 1) { nodes { commit { statusCheckRollup { contexts(first: 50) { totalCount nodes {
        ... on CheckRun { name status conclusion }
        ... on StatusContext { context state }
      } } } } } }
    }
    ... on Issue {
      id bodyText
      comments(last: 3) { totalCount nodes { author { login } bodyText } }
    }
  }
}]]

-- The longest text shown of one.
local LONGEST = 6000

local PULLS = {
	{ id = "you", title = "Needs you", tone = "accent" },
	{ id = "failing", title = "Failing", tone = "danger", filter = true },
	{ id = "working", title = "In progress", label = "Working", tone = "warning", working = true },
	{ id = "waiting", title = "Waiting on others", label = "Waiting" },
	{ id = "closed", title = "Closed" },
}
local ISSUES = {
	{ id = "you", title = "Assigned to you", tone = "accent" },
	{ id = "working", title = "In progress", label = "Working", tone = "warning", working = true },
	{ id = "waiting", title = "Everyone else's", label = "Others" },
	{ id = "closed", title = "Closed" },
}

local function stages(issues: boolean): any
	return if issues then ISSUES else PULLS
end

-- An item's id, kept for good: it is what a chat is remembered by.
local function key(node: any): string
	return `{node.repository.nameWithOwner}#{node.number}`
end

local function login(person: any): string
	return person and (person.login or person.name) or "someone"
end

-- Days from 1970-01-01 to a day such as "2026-12-25T10:00:00Z".
local function day_of(at: string?): number?
	local y, m, d = string.match(at or "", "^(%d+)-(%d+)-(%d+)")
	local year, month, day = tonumber(y), tonumber(m), tonumber(d)
	if not (year and month and day) then
		return nil
	end
	-- Years from March, so that a leap day is a year's last.
	local from = if month > 2 then year else year - 1
	local era = from // 400
	local of_era = from - era * 400
	local of_year = (153 * (month + (if month > 2 then -3 else 9)) + 2) // 5 + day - 1
	return era * 146097 + of_era * 365 + of_era // 4 - of_era // 100 + of_year - 719468
end

local function age(at: string?, today: number?): string?
	local day = day_of(at)
	if not (day and today) then
		return nil
	end
	local days = math.max(0, today - day)
	return if days == 0 then "today" elseif days < 7 then `{days}d` elseif days < 365 then `{days // 7}w` else `{days // 365}y`
end

local function rollup(node: any): string?
	local commit = node.stood and node.stood.commits and node.stood.commits.nodes[1]
	local state = commit and commit.commit.statusCheckRollup and commit.commit.statusCheckRollup.state
	return if state == "FAILURE" or state == "ERROR" then "failed" elseif state == "PENDING" or state == "EXPECTED" then "pending" elseif state == "SUCCESS" then "passed" else nil
end

-- The people and teams a review is asked of, and whether one is the user.
local function reviewers(node: any, me: string?): (string, boolean)
	local names: { string } = {}
	local mine = node.owed == true
	for _, request in (node.reviewRequests and node.reviewRequests.nodes) or {} do
		local name = login(request.requestedReviewer)
		mine = mine or name == me
		table.insert(names, name)
	end
	return table.concat(names, ", "), mine
end

local MERGE = { merge = "With a merge commit", squash = "As one commit", rebase = "Its commits on top" }

-- Where a pull request stands: its stage, and what a row says of it.
local function stand(node: any, me: string?): any
	local who, asks_me = reviewers(node, me)
	local mine = login(node.author) == me
	local checks = rollup(node)
	local merge = node.stood and node.stood.mergeStateStatus
	if node.state ~= "OPEN" then
		return { stage = "closed", why = if node.state == "MERGED" then "Merged" else "Closed", tone = if node.state == "MERGED" then "success" else nil }
	elseif not mine then
		if asks_me then
			return { stage = "you", why = `{login(node.author)} asked for your review`, tone = "accent", act = "Review", state = "Review" }
		end
		local why = if node.isDraft then "Draft" elseif checks == "failed" then "Checks failed" elseif node.reviewDecision == "APPROVED" then "Approved" else "Open"
		return { stage = "waiting", also = if checks == "failed" then "failing" else nil, why = `{why}, by {login(node.author)}`, tone = if checks == "failed" then "danger" else nil }
	elseif node.stood and node.stood.mergeable == "CONFLICTING" then
		return { stage = "you", why = `Conflicts with {node.baseRefName}`, tone = "danger", act = "Look", state = "Conflicts" }
	elseif checks == "failed" then
		return { stage = "you", also = "failing", why = "Checks failed", tone = "danger", act = "Look", state = "Checks failed" }
	elseif node.reviewDecision == "CHANGES_REQUESTED" then
		return { stage = "you", why = "Changes were asked for", tone = "accent", act = "Look", state = "Changes asked" }
	elseif node.isDraft then
		return { stage = "waiting", why = "Draft", state = "Draft" }
	elseif checks == "pending" then
		return { stage = "working", why = "Checks are running", tone = "warning" }
	elseif merge == "CLEAN" or merge == "HAS_HOOKS" or merge == "UNSTABLE" then
		local how = if node.reviewDecision == "APPROVED" then "Approved" else "No review needed"
		return { stage = "you", why = `{how}, {if checks == "passed" then "checks passed" else "no checks"}`, tone = "success", act = "Merge", state = "Ready to merge", ready = true }
	elseif merge == "BEHIND" then
		return { stage = "you", why = `Behind {node.baseRefName}`, tone = "accent", act = "Look", state = "Behind" }
	elseif node.reviewDecision == "REVIEW_REQUIRED" or who ~= "" then
		return { stage = "waiting", why = if who ~= "" then `Waiting for {who}` else "Waiting for a review" }
	elseif not node.stood or merge == "UNKNOWN" then
		return { stage = "waiting", why = if node.moved then "It was pushed to just now: refresh" elseif node.unknown then "GitHub did not say how it stands" else "Reading its checks…" }
	end
	return { stage = "waiting", why = "Not ready to merge" }
end

-- What there is to decide, and what helps to.
local function decide(item: any, node: any, ready: boolean?)
	local see = { id = "open", title = "Look at it on GitHub", act = "Open" }
	local permission = node.repository.viewerPermission
	if ready and (permission == "ADMIN" or permission == "MAINTAIN" or permission == "WRITE") then
		local how = string.lower(node.repository.viewerDefaultMergeMethod or "merge")
		item.ask = `Merge it into {node.baseRefName}?`
		item.choices = { { id = "merge", title = "Merge it", text = `{MERGE[how] or MERGE.merge}, as you did last there. The app asks you once more.`, act = "Merge", primary = true }, see }
	elseif item.stage == "you" and item.act == "Review" then
		item.ask = "Is it good to go in?"
		item.choices = { { id = "open", title = "Read it on GitHub", text = "The changes, and a place to comment on them.", act = "Open", primary = true }, { id = "approve", title = "Approve it", text = "As it is now. The app asks you once more.", act = "Approve" } }
	else
		item.choices = { see }
	end
end

local CHECK = { SUCCESS = "passed", NEUTRAL = "passed", SKIPPED = "skipped", CANCELLED = "cancelled", FAILURE = "failed", ERROR = "failed", TIMED_OUT = "failed", ACTION_REQUIRED = "failed", STARTUP_FAILURE = "failed", STALE = "cancelled" }
local ORDER: { [string]: number } = { failed = 1, pending = 2, passed = 3, cancelled = 4, skipped = 5 }
-- How many checks are named; those that failed come first.
local NAMED = 12

local function checks_of(one: any): ({ any }?, string?)
	local commit = one.commits and one.commits.nodes[1]
	local contexts = commit and commit.commit.statusCheckRollup and commit.commit.statusCheckRollup.contexts
	if not contexts then
		return nil, nil
	end
	local list: { any } = {}
	for place, check in contexts.nodes or {} do
		local state = if check.context then CHECK[check.state] or "pending" elseif check.status == "COMPLETED" then CHECK[check.conclusion or ""] or "cancelled" else "pending"
		table.insert(list, { id = place, name = check.context or check.name, state = state })
	end
	table.sort(list, function(a: any, b: any)
		local first, second = ORDER[a.state] or 9, ORDER[b.state] or 9
		return if first == second then (a.id :: number) < (b.id :: number) else first < second
	end)
	local cut = #list > NAMED
	for index = #list, NAMED + 1, -1 do
		list[index] = nil
	end
	return list, if cut then `First {NAMED} of {contexts.totalCount}` else nil
end

local function cut(text: string?, most: number): string?
	local whole = text or ""
	if whole == "" then
		return nil
	end
	local stop = utf8.offset(whole, most + 1)
	return if stop and stop <= #whole then string.sub(whole, 1, stop - 1) .. "…" else whole
end

-- Whether what was read of it is of the commit the list has.
local function told(node: any, one: any): boolean
	return one ~= nil and one.error == nil and one.headRefOid == node.headRefOid
end

-- What is left to pick where nothing may change.
local function only_open(choices: { any }): { any }
	for _, choice in choices do
		if choice.id == "open" then
			return { choice }
		end
	end
	return {}
end

-- What was read of the one opened, laid over its item. Nothing is to be
-- decided before it is there.
local function detail(item: any, node: any, one: any)
	if not one or (not one.error and not told(node, one)) then
		item.loading, item.busy = true, #item.choices > 1
		return
	elseif one.error then
		item.choices = only_open(item.choices)
		item.said, item.said_tone = one.error, "danger"
		return
	end
	local facts: { any } = {}
	local approved: { string } = {}
	for _, review in (one.latestOpinionatedReviews and one.latestOpinionatedReviews.nodes) or {} do
		if review.state == "APPROVED" then
			table.insert(approved, login(review.author))
		end
	end
	if #approved > 0 then
		table.insert(facts, { label = "Approved by", value = table.concat(approved, ", ") })
	end
	if one.changedFiles then
		table.insert(facts, { label = "Changes", value = `+{one.additions} −{one.deletions} in {one.changedFiles} file{if one.changedFiles == 1 then "" else "s"}` })
	end
	for _, issue in (one.closingIssuesReferences and one.closingIssuesReferences.nodes) or {} do
		table.insert(facts, { label = "Closes", value = `#{issue.number} {issue.title}` })
	end
	for _, comment in (one.comments and one.comments.nodes) or {} do
		table.insert(facts, { label = `{login(comment.author)} said`, value = cut(comment.bodyText, 280) or "" })
	end
	item.checks, item.checks_title = checks_of(one)
	item.facts = facts
	item.text = cut(one.bodyText, LONGEST) or "No description."
end

-- The items of what was found; `today` in days from 1970.
local function items(work: any, today: number?, issues: boolean): { any }
	local list: { any } = {}
	-- A number says which one it is only while all are of one repository.
	local only: string?, several = nil, false
	for _, node in work.nodes do
		several = several or (only ~= nil and only ~= node.repository.nameWithOwner)
		only = node.repository.nameWithOwner
	end
	for _, node in work.nodes do
		local item: any
		local ready = false
		if issues or node.kind == "Issue" then
			local mine = false
			for _, person in (node.assignees and node.assignees.nodes) or {} do
				mine = mine or login(person) == work.login
			end
			local labels: { string } = {}
			for _, label in (node.labels and node.labels.nodes) or {} do
				table.insert(labels, label.name)
			end
			local open = node.state == "OPEN"
			item = { stage = if not open then "closed" elseif mine then "you" else "waiting", why = if #labels > 0 then table.concat(labels, ", ") else `By {login(node.author)}`, tone = if open and mine then "accent" else nil, state = if open then "Open" else "Closed", prompt = `Look into this issue with me: {node.title}\n{node.url}` }
		else
			item = stand(node, work.login)
			ready, item.ready = item.ready == true, nil
			item.prompt = if item.act == "Review" then `Review this pull request with me: {node.title}\n{node.url}` elseif ready then `Help me with this pull request: {node.title}\n{node.url}` else `{item.why}: find out what this pull request needs, and fix it.\n{node.title}\n{node.url}`
		end
		item.id = key(node)
		item.title = node.title
		item.ref = if several then `{string.match(node.repository.nameWithOwner, "/(.+)$")}#{node.number}` else `#{node.number}`
		item.meta = node.repository.nameWithOwner
		item.url = node.url
		item.age = age(node.updatedAt, today)
		decide(item, node, ready)
		local said = work.said[item.id]
		if said then
			item.said, item.said_tone, item.busy = said.said, said.said_tone, said.busy
			if said.done then
				item.choices = only_open(item.choices)
			end
		end
		if work.opened == item.id then
			detail(item, node, work.details[node.id])
		end
		table.insert(list, item)
	end
	return list
end

local all = { FIND = FIND, STAND = STAND, ONE = ONE, stages = stages, key = key, told = told, items = items, day_of = day_of }

return component {
	title = "Account Work Rows",
	category = "Accounts",
	icon = "git-pull-request",
	description = "The queries `account-work` asks GitHub with, and how it reads the answers; it draws nothing.",
	when = "Inside `account-work` only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Reads pull requests and issues", tone = "muted" } else all
	end,
}
