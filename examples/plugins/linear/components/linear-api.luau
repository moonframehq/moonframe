-- What the Linear app asks Linear, and what it makes of the answers.
-- `linear_api {}` gives the functions; it draws nothing.
--
-- The three changes are taken by the `accounts` provider word for word
-- (crates/moonframe-accounts/src/service/linear.rs): keep both the same.

export type Person = { id: string, name: string }
export type Label = { id: string, name: string, color: string }
export type Issue = {
	-- "APP-12": what the user knows it by, and what changes name.
	key: string,
	title: string,
	url: string?,
	-- 0 none, 1 urgent, 2 high, 3 medium, 4 low.
	priority: number,
	estimate: number?,
	due: string?,
	state: string,
	assignee: Person?,
	labels: { Label },
	project: Person?,
	cycle: Person?,
	subs: { done: number, total: number }?,
	pull: { label: string, url: string }?,
}

local ISSUE = [[identifier title url priority estimate dueDate
  state { id }
  assignee { id displayName }
  labels(first: 6) { nodes { id name color } }
  project { id name }
  cycle { id number }
  children(first: 20) { nodes { state { type } } }
  attachments(first: 5) { nodes { url } }]]

local SETUP = [[query {
  viewer { id displayName }
  teams(first: 50) { nodes { id key name } }
}]]

local TEAM = [[query($id: String!, $team: ID!) {
  team(id: $id) {
    id name issueEstimationType issueEstimationExtended issueEstimationAllowZero
    activeCycle { id number endsAt progress }
    states(first: 50) { nodes { id name type color position } }
    members(first: 100) { nodes { id displayName active } }
    projects(first: 50) { nodes { id name } }
  }
  issueLabels(first: 100, filter: { isGroup: { eq: false }, or: [{ team: { null: true } }, { team: { id: { eq: $team } } }] }) {
    nodes { id name color }
  }
}]]

local FIND = [[query($filter: IssueFilter, $after: String) {
  issues(first: 50, after: $after, orderBy: updatedAt, filter: $filter) {
    pageInfo { hasNextPage endCursor }
    nodes { ]] .. ISSUE .. [[ }
  }
}]]

local ONE = [[query($id: String!) {
  issue(id: $id) {
    ]] .. ISSUE .. [[
    description branchName createdAt
    creator { displayName }
    parent { identifier title }
    subs: children(first: 50) { nodes { identifier title state { id name type color } assignee { id displayName } } }
    links: attachments(first: 20) { nodes { title url } }
    relations(first: 20) { nodes { type relatedIssue { identifier title } } }
    inverseRelations(first: 20) { nodes { type issue { identifier title } } }
    comments(first: 50) { nodes { id body createdAt user { displayName } botActor { name } } }
    history(first: 30) { nodes { id createdAt actor { displayName }
      fromState { name } toState { name } fromAssignee { displayName } toAssignee { displayName }
      fromPriority toPriority fromDueDate toDueDate } }
  }
}]]

local UPDATE = "mutation($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }"
local CREATE = "mutation($input: IssueCreateInput!) { issueCreate(input: $input) { success issue { identifier url } } }"
local COMMENT = "mutation($input: CommentCreateInput!) { commentCreate(input: $input) { success } }"

local PRIORITIES = {
	{ id = 1, key = "urgent", name = "Urgent" },
	{ id = 2, key = "high", name = "High" },
	{ id = 3, key = "medium", name = "Medium" },
	{ id = 4, key = "low", name = "Low" },
	{ id = 0, key = "none", name = "No priority" },
}

-- JSON ------------------------------------------------------------------

-- Written here, as clearing a field sends a null, which a table can't hold,
-- and an empty list is not told from an empty map.
local NULL = {}

local function quoted(text: string): string
	local safe = string.gsub(text, '[%c"\\\127]', function(char)
		return string.format("\\u%04x", string.byte(char))
	end)
	return `"{safe}"`
end

local function json(value: any): string
	if value == NULL then
		return "null"
	elseif type(value) == "string" then
		return quoted(value)
	elseif type(value) ~= "table" then
		return tostring(value)
	end
	local parts: { string } = {}
	if #value > 0 then
		for _, one in value do
			table.insert(parts, json(one))
		end
		return `[{table.concat(parts, ",")}]`
	end
	for key, one in value do
		table.insert(parts, `{quoted(tostring(key))}:{json(one)}`)
	end
	table.sort(parts)
	return `\{{table.concat(parts, ",")}}`
end

-- A request to the `accounts` provider, whose answer comes back with `step`.
local function ask(step: any, query: string, variables: any): any
	local body = json { query = query, variables = variables }
	return { to = "provider:accounts", msg = { id = step, request = { account = "linear", method = "POST", path = "/graphql", body = body } } }
end

-- The data of an answer, or why there is none. Linear tells users why in
-- `userPresentableMessage`.
local function data_of(msg: any): (any, string?)
	local body = msg.body
	if msg.error then
		return nil, tostring(msg.error)
	elseif type(body) ~= "table" then
		return nil, `Linear answered {msg.status or "nothing"}`
	end
	local first = type(body.errors) == "table" and body.errors[1]
	if first then
		local more = type(first.extensions) == "table" and first.extensions.userPresentableMessage
		return nil, tostring(more or first.message or "Linear refused")
	elseif type(body.data) ~= "table" then
		return nil, `Linear answered {msg.status or "nothing"}`
	end
	return body.data, nil
end

-- Days ------------------------------------------------------------------

local MONTHS = { "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December" }

-- Days from 1970-01-01, as `app.clock.day` counts, and back: Howard
-- Hinnant's days_from_civil.
local function to_day(year: number, month: number, date: number): number
	local y = if month <= 2 then year - 1 else year
	local era = y // 400
	local of_era = y - era * 400
	local of_year = (153 * (month + (if month > 2 then -3 else 9)) + 2) // 5 + date - 1
	return era * 146097 + of_era * 365 + of_era // 4 - of_era // 100 + of_year - 719468
end

local function from_day(day: number): (number, number, number)
	local z = day + 719468
	local era = z // 146097
	local of_era = z - era * 146097
	local year = (of_era - of_era // 1460 + of_era // 36524 - of_era // 146096) // 365
	local of_year = of_era - (365 * year + year // 4 - year // 100)
	local m = (5 * of_year + 2) // 153
	local month = if m < 10 then m + 3 else m - 9
	return year + era * 400 + (if month <= 2 then 1 else 0), month, of_year - (153 * m + 2) // 5 + 1
end

local function day_of(at: string?): number?
	local y, m, d = string.match(at or "", "^(%d+)-(%d+)-(%d+)")
	return if y and m and d then to_day(tonumber(y) :: number, tonumber(m) :: number, tonumber(d) :: number) else nil
end

local function iso(day: number): string
	local year, month, date = from_day(day)
	return string.format("%04d-%02d-%02d", year, month, date)
end

-- "Today", "Jan 6", and "Jan 6, 2028" when that could be another one.
local function short_day(at: string?, today: number?): string?
	local day = day_of(at)
	if not day then
		return nil
	elseif today and day - today >= -1 and day - today <= 1 then
		return if day == today then "Today" elseif day > today then "Tomorrow" else "Yesterday"
	end
	local year, month, date = from_day(day)
	local short = `{string.sub(MONTHS[month], 1, 3)} {date}`
	return if today and math.abs(day - today) < 180 then short else `{short}, {year}`
end

-- A month's name and its weeks, Monday first, as `date-picker` takes them.
local function month(today: number, offset: number): (string, { any })
	local year, now = from_day(today)
	local index = year * 12 + now - 1 + offset
	local shown_year, shown = index // 12, index % 12 + 1
	local first = to_day(shown_year, shown, 1)
	local after = to_day((index + 1) // 12, (index + 1) % 12 + 1, 1)
	-- 1970-01-01 was a Thursday.
	local day = first - (first + 3) % 7
	local weeks: { any } = {}
	while day < after do
		local week: { any } = {}
		for _ = 1, 7 do
			local _, _, date = from_day(day)
			table.insert(week, { id = iso(day), day = tostring(date), today = day == today, outside = day < first or day >= after })
			day += 1
		end
		table.insert(weeks, week)
	end
	return `{MONTHS[shown]} {shown_year}`, weeks
end

-- Issues ----------------------------------------------------------------

local function nodes(list: any): { any }
	return if type(list) == "table" and type(list.nodes) == "table" then list.nodes else {}
end

local function person(node: any): Person?
	return if type(node) == "table" and node.id then { id = node.id, name = node.displayName or node.name or "Someone" } else nil
end

local function pull_of(node: any): { label: string, url: string }?
	for _, one in nodes(node.attachments) do
		local url = tostring(one.url)
		local number = string.match(url, "^https://github%.com/[^/]+/[^/]+/pull/(%d+)")
		if number then
			return { label = `#{number}`, url = url }
		end
		number = string.match(url, "^https://[^?#]+/merge_requests/(%d+)")
		if number then
			return { label = `!{number}`, url = url }
		end
	end
	return nil
end

local function issue_of(node: any): Issue
	local labels: { Label } = {}
	for _, one in nodes(node.labels) do
		table.insert(labels, { id = one.id, name = one.name, color = one.color })
	end
	local children = nodes(node.children)
	local done = 0
	for _, child in children do
		done += if child.state and child.state.type == "completed" then 1 else 0
	end
	return {
		key = node.identifier,
		title = node.title or "",
		url = node.url,
		priority = node.priority or 0,
		estimate = node.estimate,
		due = node.dueDate,
		state = node.state and node.state.id or "",
		assignee = person(node.assignee),
		labels = labels,
		project = person(node.project),
		cycle = if node.cycle then { id = node.cycle.id, name = `Cycle {node.cycle.number}` } else nil,
		subs = if #children > 0 then { done = done, total = #children } else nil,
		pull = pull_of(node),
	}
end

-- In the order the work goes: what is under way first, what is over last.
local RANK = { started = 1, unstarted = 2, triage = 3, backlog = 4, completed = 5, canceled = 6, duplicate = 7 }

local function states_of(list: any): { any }
	local states: { any } = {}
	for _, one in nodes(list) do
		-- An issue is made a duplicate of another in Linear, not by its status.
		if one.type ~= "duplicate" then
			table.insert(states, one)
		end
	end
	table.sort(states, function(a: any, b: any)
		local first, second = RANK[a.type] or 9, RANK[b.type] or 9
		return if first ~= second then first < second else (a.position or 0) < (b.position or 0)
	end)
	return states
end

-- The glyph of a status, by Linear's kinds.
local function glyph(state: any): string
	local kind = state and state.type
	if kind == "started" then
		return if string.find(string.lower(state.name), "review", 1, true) then "review" else "progress"
	end
	return if kind == "completed" then "done" elseif kind == "canceled" or kind == "duplicate" then "cancelled" elseif kind == "backlog" or kind == "triage" then "backlog" else "todo"
end

local function priority_key(priority: number): string
	for _, one in PRIORITIES do
		if one.id == priority then
			return one.key
		end
	end
	return "none"
end

-- The estimates a team's scale has: { value, name }.
local SCALES = {
	exponential = { { 1, 2, 4, 8, 16 }, { 32, 64 } },
	fibonacci = { { 1, 2, 3, 5, 8 }, { 13, 21 } },
	linear = { { 1, 2, 3, 4, 5 }, { 6, 7 } },
	tShirt = { { 1, 2, 3, 5, 8 }, { 13, 21 } },
}
local SHIRTS = { [1] = "XS", [2] = "S", [3] = "M", [5] = "L", [8] = "XL", [13] = "XXL", [21] = "XXXL" }

local function estimate_name(team: any, value: number?): string?
	if value == nil then
		return nil
	end
	return if team and team.estimates == "tShirt" then SHIRTS[value] or tostring(value) else tostring(value)
end

local function estimates(team: any): { number }
	local scale = SCALES[team.estimates]
	if not scale then
		return {}
	end
	local values: { number } = if team.zero then { 0 } else {}
	table.move(scale[1], 1, #scale[1], #values + 1, values)
	if team.extended then
		table.move(scale[2], 1, #scale[2], #values + 1, values)
	end
	return values
end

local function team_of(data: any): any
	local team = data.team
	local members: { Person } = {}
	for _, one in nodes(team.members) do
		if one.active ~= false then
			table.insert(members, person(one) :: Person)
		end
	end
	table.sort(members, function(a, b)
		return string.lower(a.name) < string.lower(b.name)
	end)
	local labels = table.clone(nodes(data.issueLabels))
	table.sort(labels, function(a: any, b: any)
		return string.lower(a.name) < string.lower(b.name)
	end)
	local cycle = team.activeCycle
	return {
		id = team.id,
		name = team.name,
		states = states_of(team.states),
		members = members,
		labels = labels,
		projects = nodes(team.projects),
		cycle = if cycle then { id = cycle.id, name = `Cycle {cycle.number}`, ends = cycle.endsAt, progress = cycle.progress } else nil,
		estimates = team.issueEstimationType,
		extended = team.issueEstimationExtended,
		zero = team.issueEstimationAllowZero,
	}
end

-- The open issues of a team, and what was finished in the last week.
local function filter_of(team: string): any
	return {
		team = { id = { eq = team } },
		["or"] = {
			{ state = { type = { nin = { "completed", "canceled", "duplicate" } } } },
			{ completedAt = { gt = "-P1W" } },
		},
	}
end

local all = {
	SETUP = SETUP, TEAM = TEAM, FIND = FIND, ONE = ONE,
	UPDATE = UPDATE, CREATE = CREATE, COMMENT = COMMENT,
	PRIORITIES = PRIORITIES, NULL = NULL,
	json = json, ask = ask, data_of = data_of, nodes = nodes,
	day_of = day_of, short_day = short_day, month = month, iso = iso,
	issue_of = issue_of, team_of = team_of, filter_of = filter_of,
	glyph = glyph, priority_key = priority_key, estimates = estimates, estimate_name = estimate_name,
}

return component {
	title = "Linear API",
	category = "Linear",
	icon = "square-kanban",
	description = "What the Linear app asks Linear, and how it reads the answers; it draws nothing.",
	when = "Inside the Linear plugin only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Reads Linear", tone = "muted" } else all
	end,
}
