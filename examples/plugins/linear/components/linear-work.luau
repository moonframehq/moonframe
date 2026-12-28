-- What the Linear app does: it loads a team's issues, makes a change at once
-- and takes it back when Linear refuses, and answers agents. `linear_work {}`
-- gives the functions; the mod keeps the `state`, which is saved to disk, and
-- the `work`, which holds the issues and is not.

local issues_days = use "issues-days"
local issues_fields = use "issues-fields"
local issues_rows = use "issues-rows"
local linear_api = use "linear-api"
local api: any = linear_api {}
local days: any = issues_days {}
local fields: any = issues_fields {}
local rows: any = issues_rows {}

-- Issues shown at most, and requests on their way at once: the provider
-- refuses more than 16.
local MOST, AT_ONCE = 250, 8
-- What an agent hears at most.
local LISTED = 100
local NO_ISSUE = "Linear has no such issue, or your key may not read it."
-- What a read says of an issue that may have changed since.
local PARTS = { "title", "priority", "estimate", "due", "state", "status", "team", "assignee", "labels", "project", "cycle", "subs", "pull" }

local function new(life: number): any
	return {
		-- Answers to an app that was closed since are not of this one.
		life = life, run = 0, busy = 0, queue = {}, loading = false,
		issues = {}, by = {}, next = {}, details = {}, teams = nil, team = nil, me = nil,
		-- By issue: changes on their way, in line by field, those refused, and
		-- descriptions Linear has not taken.
		pending = {}, lines = {}, doubt = {}, unsaved = {},
		-- What requests and changes are ordered by, and by issue and field the
		-- last change made here: its value, and when it was made or answered.
		clock = 0, edited = {},
		-- Agents' calls that wait for Linear.
		calls = {},
	}
end

local function tick(work: any): number
	work.clock += 1
	return work.clock
end

local function push(work: any, step: any, query: string, variables: any)
	step.life, step.at = work.life, tick(work)
	table.insert(work.queue, (api.ask(step, query, variables)))
end

-- The requests that may go now; `hear` sends the next as each is answered.
local function pump(work: any): { any }
	local sends: { any } = {}
	while work.busy < AT_ONCE and #work.queue > 0 do
		work.busy += 1
		table.insert(sends, table.remove(work.queue, 1))
	end
	return sends
end

local function find(work: any, team: string, after: string?)
	push(work, { step = "found", run = work.run, first = after == nil }, api.FIND, { filter = api.filter_of(team), after = after })
end

local function read(work: any, key: string, call: string?)
	push(work, { step = "one", key = key, call = call }, api.ONE, { id = key })
end

-- Reads all anew. What is there stays until the answers come.
local function begin(state: any, work: any)
	work.run += 1
	work.loading, work.problem = true, nil
	push(work, { step = "setup", run = work.run }, api.SETUP, {})
	if state.team then
		push(work, { step = "team", run = work.run }, api.TEAM, { id = state.team, team = state.team })
		find(work, state.team)
	end
	if state.open then
		read(work, state.open)
	end
end

local function switch(state: any, work: any, team: string)
	state.team, state.scope, state.filter, state.folded = team, "all", {}, {}
	state.open, state.draft, state.cursor, state.checked = nil, nil, nil, {}
	work.team, work.issues, work.by, work.details = nil, {}, {}, {}
	work.run += 1
	work.loading, work.problem = true, nil
	push(work, { step = "team", run = work.run }, api.TEAM, { id = team, team = team })
	find(work, team)
end

local function issue_of(work: any, key: any): any
	local detail = work.details[key]
	return work.by[key] or (detail and detail.issue)
end

-- Makes what a read says as new as what is known: a read asked later may have
-- been answered first, and Linear may have answered this one before it had a
-- change made here. `asked` is when what an issue or a detail holds was asked.
local function renew(work: any, issue: any, detail: any?)
	local known = issue_of(work, issue.key)
	if known and known.asked > issue.asked then
		for _, part in PARTS do
			issue[part] = known[part]
		end
		issue.asked = known.asked
	end
	for name, one in work.edited[issue.key] or {} do
		local on = if name == "text" then detail else issue
		if on and (one.at > on.asked or work.lines[`{issue.key} {name}`]) then
			on[name] = one.value
		end
	end
end

-- One table for the list and the issue open, so a change shows in both.
local function place(work: any, issue: any)
	work.by[issue.key] = issue
	local detail = work.details[issue.key]
	if detail and detail.issue then
		detail.issue = issue
	end
end

-- Changes -----------------------------------------------------------------

-- Changes of one field go one at a time, in the order they were made: what
-- Linear holds, and what a refusal goes back to, is then never in doubt.
local function send_next(work: any, line: any)
	local one = line[1]
	push(work, { step = "set", key = one.key, name = one.name }, api.UPDATE, { id = one.key, input = one.input })
end

local function update(work: any, issue: any, name: string, was: any, now: any, input: any)
	work.edited[issue.key] = work.edited[issue.key] or {}
	work.edited[issue.key][name] = { at = tick(work), value = now }
	work.pending[issue.key] = (work.pending[issue.key] or 0) + 1
	local slot = `{issue.key} {name}`
	local line = work.lines[slot] or {}
	work.lines[slot] = line
	table.insert(line, { key = issue.key, name = name, was = was, input = input })
	if #line == 1 then
		send_next(work, line)
	end
end

-- Sets `field` of an issue to `id` here, and asks Linear for the same.
local function change(work: any, issue: any, field: string, id: string)
	local was = if field == "labels" then table.clone(issue.labels) else issue[field]
	local pick = fields.set(work.team, issue, field, id)
	if pick then
		update(work, issue, field, was, issue[field], api.input_of(pick))
	end
end

-- The same for all those checked. A label is added to those without it, and
-- taken off once all have it.
local function change_all(state: any, work: any, field: string, id: string)
	local issues: { any } = {}
	local all = true
	for _, issue in work.issues do
		if state.checked[issue.key] then
			table.insert(issues, issue)
			all = all and fields.find(issue.labels, id) ~= nil
		end
	end
	for _, issue in issues do
		if field ~= "labels" or (fields.find(issue.labels, id) ~= nil) == all then
			change(work, issue, field, id)
		end
	end
end

local function rename(work: any, key: string, title: string)
	local issue = issue_of(work, key)
	local text = string.match(string.gsub(title, "%s+", " "), "^%s*(.-)%s*$") or ""
	if issue and text ~= "" and text ~= issue.title then
		local was = issue.title
		issue.title = text
		update(work, issue, "title", was, text, { title = text })
	end
end

local function describe(work: any, key: string, text: string)
	local detail = work.details[key]
	if detail and detail.issue and text ~= detail.text then
		local was = detail.text
		detail.text = text
		update(work, detail.issue, "text", was, text, { description = text })
	end
end

local function comment(work: any, key: string, text: string)
	push(work, { step = "said", key = key, text = text }, api.COMMENT, { input = { issueId = key, body = text } })
end

-- A new issue, with what the list shown is of.
local function draft(state: any, work: any, column: string?): any
	local team = work.team
	local status = column
	for _, one in team.states do
		status = status or (if one.type == "unstarted" then one.id else nil)
	end
	local made: any = { title = "", text = "", state = status or team.states[1].id, priority = 0, labels = {} }
	if state.scope == "mine" then
		made.assignee = work.me
	elseif state.scope == "cycle" and team.cycle then
		made.cycle = { id = team.cycle.id, name = team.cycle.name }
	else
		made.project = fields.find(team.projects, string.match(state.scope, "^project:(.+)$"))
	end
	return made
end

local function create(state: any, work: any)
	local made = state.draft
	local title = made and string.match(made.title, "^%s*(.-)%s*$")
	if not title or title == "" or work.creating then
		return
	end
	local labels: { string } = {}
	for _, one in made.labels do
		table.insert(labels, one.id)
	end
	work.creating = made.id
	push(work, { step = "created", draft = made.id }, api.CREATE, {
		input = {
			teamId = work.team.id,
			title = title,
			description = if string.match(made.text, "%S") then made.text else nil,
			stateId = made.state,
			priority = made.priority,
			estimate = made.estimate,
			dueDate = made.due,
			labelIds = if #labels > 0 then labels else nil,
			assigneeId = made.assignee and made.assignee.id,
			projectId = made.project and made.project.id,
			cycleId = made.cycle and made.cycle.id,
		},
	})
end

-- Agents --------------------------------------------------------------------

-- Said by the mod itself: only the one an agent asked may answer it.
local function answer(call: string, text: string?, error: string?): any
	return { to = "linear", msg = { answered = { call = call, text = text, error = error } } }
end

local function name_of(value: any): string
	return if value then value.name else "none"
end

local function told(work: any, issue: any): string
	local names: { string } = {}
	for _, one in issue.labels do
		table.insert(names, one.name)
	end
	local team = if fields.foreign(work.team, issue) then ` | team: {issue.team.name}` else ""
	return table.concat({
		issue.key, issue.title, name_of(fields.state_of(work.team, issue)), `priority: {fields.priority_key(issue.priority)}`,
		`assignee: {name_of(issue.assignee)}`, `due: {issue.due or "none"}`, `estimate: {issue.estimate or "none"}`,
		`project: {name_of(issue.project)}`, `cycle: {name_of(issue.cycle)}`, `labels: {if #names > 0 then table.concat(names, ", ") else "none"}`,
	}, " | ") .. team
end

local function names(list: { any }): string
	local out: { string } = {}
	for index, one in list do
		if index > 30 then
			table.insert(out, "…")
			break
		end
		table.insert(out, one.name)
	end
	return table.concat(out, ", ")
end

local function told_all(state: any, work: any, words: string): string
	local team = work.team
	local lines: { string } = {
		`Team {team.name}. Statuses: {names(team.states)}. People: {names(team.members)}. Projects: {names(team.projects)}. {if team.cycle then `Now: {team.cycle.name}, ends {string.sub(tostring(team.cycle.ends), 1, 10)}.` else "No cycle is under way."} The user is {name_of(work.me)}.`,
	}
	local needle, total = string.lower(words), 0
	for _, issue in work.issues do
		if rows.matches(issue, needle) then
			total += 1
			if total <= LISTED then
				table.insert(lines, told(work, issue))
			end
		end
	end
	if total > LISTED then
		table.insert(lines, `… and {total - LISTED} more: narrow it with \`find\`.`)
	elseif total == 0 then
		table.insert(lines, "No issue has these words.")
	end
	return table.concat(lines, "\n")
end

local function told_one(work: any, key: string): string
	local detail = work.details[key]
	local lines = { told(work, detail.issue), "", if detail.text == "" then "No description." else detail.text }
	for _, sub in detail.subs do
		table.insert(lines, `Sub-issue {sub.key} | {sub.title} | {name_of(sub.state)} | {name_of(sub.assignee)}`)
	end
	for _, one in detail.activity do
		if one.body then
			table.insert(lines, `\n{one.who}, {string.sub(one.at, 1, 10)}: {one.body}`)
		end
	end
	local text = table.concat(lines, "\n")
	-- An answer is 32 KB at most, cut between two characters.
	if #text > 30000 then
		local cut = 30000
		while cut > 0 and bit32.band(string.byte(text, cut + 1), 0xC0) == 0x80 do
			cut -= 1
		end
		text = `{string.sub(text, 1, cut)}\n… cut here: it is longer.`
	end
	return text
end

-- What an agent calls it, as the option it is: the name itself, or the only
-- one with these words.
local function resolve(team: any, field: string, said: string): (string?, string?)
	local needle = string.lower(said)
	if field == "priority" and needle == "none" then
		return "0", nil
	elseif field == "due" then
		if needle == "none" or (string.match(said, "^%d%d%d%d%-%d%d%-%d%d$") and days.day_of(said) and days.iso(days.day_of(said)) == said) then
			return if needle == "none" then "none" else said, nil
		end
		return nil, `\`due\` is a day as 2027-01-31, or none, not "{said}"`
	end
	local found: { string } = {}
	local list = fields.options(team, field)
	for _, one in list do
		local name = string.lower(one.label)
		if one.id == needle or name == needle or (field == "cycle" and needle == "now" and one.id ~= "none") then
			return one.id, nil
		elseif string.find(name, needle, 1, true) then
			table.insert(found, one.id)
		end
	end
	if #found == 1 then
		return found[1], nil
	end
	local out: { any } = {}
	for _, one in list do
		table.insert(out, { name = one.label })
	end
	return nil, `{if #found == 0 then "no" else "more than one"} {field} is "{said}"; there are: {names(out)}`
end

-- What `propose` takes, and the field it is.
local PROPOSED: { [string]: string } = { status = "state", assignee = "assignee", priority = "priority", due = "due", estimate = "estimate", project = "project", cycle = "cycle" }

-- One change of a proposal, or nil where the issue is like that already.
local function proposed(team: any, issue: any, field: string, said: any): (any, string?)
	local id, wrong = resolve(team, field, tostring(said))
	if not id then
		return nil, wrong
	end
	local now = fields.chosen(issue, field)
	return if now == id then nil else { field = field, id = id }, nil
end

local function propose(state: any, work: any, args: any): (string?, string?)
	local key = string.upper(args.issue)
	local issue = work.by[key]
	if not issue then
		return nil, `{key} is not in the list the user has open; \`issues\` gives those that are`
	end
	local changes: { any }, problem: string? = {}, nil
	local named: { [string]: boolean } = {}
	for name: string, field: string in PROPOSED do
		local said: any = args[name]
		if said ~= nil and problem == nil then
			local one: any, wrong: string? = proposed(work.team, issue, field, said)
			problem, named[field] = wrong, true
			if one then
				table.insert(changes, one)
			end
		end
	end
	if problem then
		return nil, problem
	end
	if next(named) == nil then
		return nil, "no change was named"
	end
	-- What was proposed of other fields still waits for the user.
	for _, one in state.proposed[key] or {} do
		if not named[one.field] then
			table.insert(changes, one)
		end
	end
	if #changes == 0 then
		state.proposed[key] = nil
		return nil, `{key} is like that already, so nothing is proposed for it`
	end
	table.sort(changes, function(a: any, b: any)
		return a.field < b.field
	end)
	state.proposed[key] = changes
	local list: { string } = {}
	for _, one in changes do
		table.insert(list, string.lower(fields.NAMES[one.field]))
	end
	return `Proposed for {key}: {table.concat(list, ", ")}. Nothing has changed: the user sees it in the Linear app, and applies it or not.`, nil
end

-- Answers an agent now, or once Linear has: what the base mod handed on.
local function asked(state: any, work: any, msg: any): { any }
	local tool, args, call = msg.tool, msg.args or {}, msg.call
	if not work.team then
		return { answer(call, nil, "Linear is not loaded: ask the user to connect it in the Linear app, or try again shortly") }
	elseif tool == "issues" then
		return { answer(call, told_all(state, work, args.find or "")) }
	elseif tool == "propose" then
		local text, wrong = propose(state, work, args)
		return { answer(call, text, wrong) }
	elseif tool == "read_issue" then
		local key = string.upper(args.issue)
		if not string.match(key, "^%w+%-%d+$") then
			return { answer(call, nil, "`issue` is an identifier such as APP-12") }
		end
		work.calls[call] = true
		read(work, key, call)
		return {}
	end
	return { answer(call, nil, `no tool {tool}`) }
end

-- Answers those that wait, as nothing of `work` will be heard any more.
local function dropped(work: any): { any }
	local sends: { any } = {}
	for call in work.calls do
		table.insert(sends, answer(call, nil, "The user is no longer signed in to Linear, or no longer lets this app use it"))
	end
	return sends
end

local function apply(state: any, work: any, key: string)
	local issue = work.by[key]
	for _, one in (issue and state.proposed[key]) or {} do
		change(work, issue, one.field, one.id)
	end
	state.proposed[key] = nil
end

-- Answers ---------------------------------------------------------------------

local function who(node: any): string
	return node and (node.displayName or node.name) or "Linear"
end

-- What a line of the history says, or nil for what isn't told.
local function event(node: any): (string?, string?)
	if node.toState then
		return "circle-dot", `moved it from {if node.fromState then node.fromState.name else "nowhere"} to {node.toState.name}`
	elseif node.toAssignee then
		return "user", `gave it to {node.toAssignee.displayName}`
	elseif node.fromAssignee then
		return "user", `took it from {node.fromAssignee.displayName}`
	elseif node.toPriority ~= nil then
		local one = fields.find(fields.PRIORITIES, node.toPriority)
		return "signal-high", `set the priority to {if one then one.name else "none"}`
	elseif node.toDueDate then
		return "calendar", `set the due date to {days.short_day(node.toDueDate) or node.toDueDate}`
	elseif node.fromDueDate then
		return "calendar", "took off the due date"
	end
	return nil, nil
end

local function detail_of(node: any): any
	local subs: { any } = {}
	for _, one in api.nodes(node.subs) do
		table.insert(subs, { key = one.identifier, title = one.title, state = one.state, assignee = one.assignee and { id = one.assignee.id, name = one.assignee.displayName } })
	end
	local activity: { any } = {}
	for _, one in api.nodes(node.comments) do
		table.insert(activity, { id = one.id, at = one.createdAt, who = who(one.user or one.botActor), body = one.body })
	end
	for _, one in api.nodes(node.history) do
		local icon, text = event(one)
		if icon then
			table.insert(activity, { id = one.id, at = one.createdAt, who = who(one.actor), icon = icon, text = text })
		end
	end
	table.sort(activity, function(a: any, b: any)
		return if a.at ~= b.at then a.at < b.at else a.id < b.id
	end)
	local relations: { any } = {}
	for _, one in api.nodes(node.relations) do
		if one.relatedIssue then
			table.insert(relations, { name = if one.type == "blocks" then "Blocks" elseif one.type == "duplicate" then "Same as" else "Related", key = one.relatedIssue.identifier, title = one.relatedIssue.title })
		end
	end
	for _, one in api.nodes(node.inverseRelations) do
		if one.issue then
			table.insert(relations, { name = if one.type == "blocks" then "Blocked by" elseif one.type == "duplicate" then "Same as" else "Related", key = one.issue.identifier, title = one.issue.title })
		end
	end
	return {
		issue = api.issue_of(node), text = node.description or "", branch = node.branchName, created = node.createdAt, creator = who(node.creator),
		parent = node.parent and { key = node.parent.identifier, title = node.parent.title }, subs = subs, links = api.nodes(node.links), relations = relations, activity = activity,
	}
end

local function found(state: any, work: any, step: any, data: any)
	if step.first then
		work.next = {}
		-- With nothing there yet, each page shows as it comes.
		if #work.issues == 0 then
			work.issues, work.by = work.next, {}
		end
	end
	local list = work.next
	for _, node in api.nodes(data.issues) do
		local issue = api.issue_of(node)
		issue.asked = step.at
		table.insert(list, issue)
		if work.issues == list then
			renew(work, issue)
			place(work, issue)
		end
	end
	local page = data.issues and data.issues.pageInfo or {}
	work.more = page.hasNextPage == true
	if work.more and #list < MOST then
		return find(work, state.team, page.endCursor)
	end
	-- Changes made and issues read while the pages came are not in them.
	for _, issue in list do
		renew(work, issue)
	end
	work.issues, work.by, work.loading = list, {}, false
	for _, issue in list do
		place(work, issue)
	end
	for key in state.checked do
		state.checked[key] = if work.by[key] then true else nil
	end
	-- One that is gone from the list has nothing to approve.
	for key in state.proposed do
		state.proposed[key] = if work.by[key] then state.proposed[key] else nil
	end
end

-- Takes back what Linear refused, unless it was changed again since: that
-- one then goes back to what this one would have.
local function revert(state: any, work: any, one: any, later: any)
	if later then
		later.was = one.was
		return
	end
	work.edited[one.key][one.name].value = one.was
	local detail = work.details[one.key]
	if one.name == "text" then
		if detail then
			detail.text = one.was
		end
		-- The words are the user's: they wait in the editor.
		work.unsaved[one.key] = one.input.description
		if state.open == one.key and not work.writing then
			work.writing = { key = one.key, text = one.input.description }
		end
		return
	end
	local issue = issue_of(work, one.key)
	if issue then
		issue[one.name] = one.was
	end
end

-- What came of a change; the next of that field goes.
local function settled(state: any, work: any, step: any, wrong: string?)
	local slot = `{step.key} {step.name}`
	local line = work.lines[slot]
	local one = table.remove(line, 1)
	local left = (work.pending[step.key] or 1) - 1
	work.pending[step.key] = if left > 0 then left else nil
	work.edited[step.key][step.name].at = tick(work)
	if wrong then
		revert(state, work, one, line[1])
		work.said = { text = `{step.key} was not changed: {wrong}`, tone = "danger" }
		work.doubt[step.key] = true
	end
	if #line > 0 then
		send_next(work, line)
	else
		work.lines[slot] = nil
	end
	-- What changed is a line of its activity; and after a refusal only Linear
	-- knows how the issue stands.
	if left <= 0 and (state.open == step.key or work.doubt[step.key]) then
		work.doubt[step.key] = nil
		read(work, step.key)
	end
end

local function hear(state: any, work: any, msg: any): { any }
	local step = msg.reply
	if type(step) ~= "table" or step.life ~= work.life then
		return {}
	end
	work.busy = math.max(0, work.busy - 1)
	local data, wrong = api.data_of(msg)
	local name = step.step
	if step.run and step.run ~= work.run then
		return {}
	elseif step.run and wrong then
		work.loading, work.problem = false, wrong
	elseif name == "setup" then
		work.me = data.viewer and { id = data.viewer.id, name = data.viewer.displayName }
		work.teams = api.nodes(data.teams)
		table.sort(work.teams, function(a: any, b: any)
			return string.lower(a.name) < string.lower(b.name)
		end)
		if #work.teams == 0 then
			work.loading, work.problem = false, "This Linear key sees no team."
		elseif not fields.find(work.teams, state.team) then
			switch(state, work, work.teams[1].id)
		end
	elseif name == "team" then
		if not data.team then
			work.loading, work.problem = false, "Linear did not say what this team has."
			return {}
		end
		work.team = api.team_of(data)
	elseif name == "found" then
		found(state, work, step, data)
	elseif name == "one" then
		local before = work.details[step.key]
		if data and data.issue then
			-- One asked later may have been answered first.
			if not (before and before.issue and before.asked > step.at) then
				local detail = detail_of(data.issue)
				detail.asked, detail.issue.asked = step.at, step.at
				renew(work, detail.issue, detail)
				local listed = work.by[step.key]
				for _, part in if listed then PARTS else {} do
					listed[part], listed.asked = detail.issue[part], detail.issue.asked
				end
				detail.issue = listed or detail.issue
				work.details[step.key] = detail
			end
		elseif not before then
			work.details[step.key] = { problem = wrong or NO_ISSUE }
		end
		if step.call then
			work.calls[step.call] = nil
			-- What an earlier read said is not told as if it were how it is now.
			return { if data and data.issue then answer(step.call, told_one(work, step.key)) else answer(step.call, nil, wrong or NO_ISSUE) }
		end
	elseif name == "set" then
		if not wrong and not (data.issueUpdate and data.issueUpdate.success) then
			wrong = "Linear refused"
		end
		settled(state, work, step, wrong)
	elseif name == "created" then
		work.creating = nil
		local made = data and data.issueCreate and data.issueCreate.issue
		if not made then
			work.said = { text = `The issue was not created: {wrong or "Linear refused"}`, tone = "danger" }
			return {}
		end
		work.said = { text = `Created {made.identifier}.`, key = made.identifier }
		-- Another may be being written by now.
		if state.draft and state.draft.id == step.draft then
			state.draft = nil
		end
		begin(state, work)
	elseif name == "said" then
		if wrong or not (data.commentCreate and data.commentCreate.success) then
			-- The words come back, over those written since.
			local since = state.comments[step.key]
			state.comments[step.key] = if since then `{step.text}\n\n{since}` else step.text
			work.said = { text = `Your comment on {step.key} was not sent: {wrong or "Linear refused"}`, tone = "danger" }
		else
			read(work, step.key)
		end
	end
	return {}
end

local all = {
	new = new, pump = pump, begin = begin, switch = switch, read = read, issue_of = issue_of,
	change = change, change_all = change_all, rename = rename, describe = describe, comment = comment,
	draft = draft, create = create, asked = asked, dropped = dropped, apply = apply, hear = hear,
}

return component {
	title = "Linear Work",
	category = "Linear",
	icon = "square-kanban",
	description = "What the Linear app does: loading, changing and answering agents; it draws nothing.",
	when = "Inside the Linear plugin only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Works with Linear", tone = "muted" } else all
	end,
}
