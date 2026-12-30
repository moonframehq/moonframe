-- Which issues an issue app shows, in which order, grouped by status: the
-- same for the list, the board and the keys. `issues_rows {}` gives them.

local issues_fields = use "issues-fields"
local fields: any = issues_fields {}

export type Group = { state: any, issues: { any } }

-- Urgent first, and those without a priority last.
local function weight(issue: any): number
	return if issue.priority == 0 then 5 else issue.priority
end

-- What kind each status is, by its id.
local function kinds_of(team: any): { [string]: string }
	local kinds: { [string]: string } = {}
	for _, one in team.states do
		kinds[one.id] = one.type
	end
	return kinds
end

-- Whether an issue is in `scope`, for any issue: worked out once for a list.
local function scoped(work: any, scope: string, kinds: { [string]: string }): (issue: any) -> boolean
	local me, cycle = work.me and work.me.id, work.team.cycle and work.team.cycle.id
	local project = string.match(scope, "^project:(.+)$")
	return function(issue: any): boolean
		if scope == "mine" then
			return issue.assignee ~= nil and issue.assignee.id == me
		elseif scope == "cycle" then
			return issue.cycle ~= nil and issue.cycle.id == cycle
		elseif scope == "backlog" or scope == "triage" then
			return kinds[issue.state] == scope
		end
		return project == nil or (issue.project ~= nil and issue.project.id == project)
	end
end

local function passes(issue: any, filter: any): boolean
	if filter.priority and tostring(issue.priority) ~= filter.priority then
		return false
	elseif filter.assignee and (if issue.assignee then issue.assignee.id else "none") ~= filter.assignee then
		return false
	elseif filter.project and (if issue.project then issue.project.id else "none") ~= filter.project then
		return false
	end
	return filter.labels == nil or fields.find(issue.labels, filter.labels) ~= nil
end

local function matches(issue: any, needle: string): boolean
	return needle == "" or string.find(string.lower(`{issue.key} {issue.title}`), needle, 1, true) ~= nil
end

-- How many are in each scope, leaving out what is over: in one pass, as each
-- is shown beside its name.
local function counts(work: any): { [string]: number }
	local kinds = kinds_of(work.team)
	local me, cycle = work.me and work.me.id, work.team.cycle and work.team.cycle.id
	local found: { [string]: number } = { all = 0, mine = 0, cycle = 0, backlog = 0, triage = 0 }
	for _, issue in work.issues do
		local kind = kinds[issue.state]
		if kind == "completed" or kind == "canceled" then
			continue
		end
		found.all += 1
		found.mine += if issue.assignee and issue.assignee.id == me then 1 else 0
		found.cycle += if issue.cycle and issue.cycle.id == cycle then 1 else 0
		if kind == "backlog" or kind == "triage" then
			found[kind] += 1
		end
		if issue.project then
			local scope = `project:{issue.project.id}`
			found[scope] = (found[scope] or 0) + 1
		end
	end
	return found
end

-- Every status with its issues, also the empty ones, for the board.
local function groups(work: any, state: any): { Group }
	local needle = string.lower(string.match(state.find or "", "^%s*(.-)%s*$") or "")
	local shown = scoped(work, state.scope, kinds_of(work.team))
	local by_state: { [string]: { any } } = {}
	for _, issue in work.issues do
		if shown(issue) and passes(issue, state.filter) and matches(issue, needle) then
			local list = by_state[issue.state] or {}
			by_state[issue.state] = list
			table.insert(list, issue)
		end
	end
	local found: { Group } = {}
	for _, one in work.team.states do
		local issues = by_state[one.id] or {}
		-- Alike ones keep the order they came in.
		for index, issue in issues do
			issue.at = index
		end
		table.sort(issues, function(a: any, b: any)
			local first, second = weight(a), weight(b)
			return if first ~= second then first < second else a.at < b.at
		end)
		table.insert(found, { state = one, issues = issues })
	end
	return found
end

-- The rows of the list: a heading for each status with any, then its issues.
local function rows(work: any, state: any): { any }
	local out: { any } = {}
	for _, group in groups(work, state) do
		if #group.issues > 0 then
			table.insert(out, { group = group.state, count = #group.issues })
			if not state.folded[group.state.id] then
				for _, issue in group.issues do
					table.insert(out, { issue = issue })
				end
			end
		end
	end
	return out
end

local all = { groups = groups, rows = rows, counts = counts, matches = matches }

return component {
	title = "Issues Rows",
	category = "Simple",
	icon = "list-filter",
	description = "Which issues an issue app shows, by status and in order; it draws nothing.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Sorts issues", tone = "muted" } else all
	end,
}
