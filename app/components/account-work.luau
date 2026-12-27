-- The user's pull requests or issues on GitHub, as a `work-list`: what needs
-- them first, then what waits on others. It asks the `accounts` provider,
-- which adds the credentials and asks the user before a chat's first use, and
-- again before each merge or approval. The list comes first and how each
-- pull request stands after it: GitHub gives up on both at once.

local account_work_rows = use "account-work-rows"
local account_work_watch = use "account-work-watch"
local work_list = use "work-list"
local rows: any = account_work_rows {}

type Props = {
	id: string?,
	account: string?,
	show: string?,
	search: string?,
	repos: { string }?,
	title: string?,
	look: string?,
	limit: number?,
	to: string?,
}

type State = {
	id: string,
	-- Which reading this is: answers to an earlier one are dropped.
	run: number,
	-- What the last answer changed, so that it draws.
	heard: number,
}

type Work = {
	asked: string?,
	login: string?,
	-- What GitHub said of each, by its node id, in the order it came.
	nodes: { any },
	known: { [string]: any },
	details: { [string]: any },
	total: number,
	-- Requests of this reading still to be answered.
	left: number,
	loading: boolean,
	problem: string?,
	-- What came of a choice, by item, and the item open.
	said: { [string]: any },
	opened: string?,
	-- The reading whose answers are in `nodes`, and what was there before.
	fresh: number?,
	before: { [string]: any }?,
	items: { any }?,
	today: string?,
}

-- How many are asked for at once, and are listed at most.
local PAGE, MOST = 50, 200

-- By the component's id: what is private there is never in the state, which
-- is saved to disk.
local held: { [string]: Work } = {}

local function fresh(): Work
	return { nodes = {}, known = {}, details = {}, total = 0, left = 0, loading = true, said = {} }
end

local function work_of(state: State): Work
	local work = held[state.id] or fresh()
	held[state.id] = work
	return work
end

local function issues(props: Props): boolean
	return props.show == "issues"
end

-- Words that say whether what is looked for is open. `is:draft` or
-- `is:private` doesn't, so it is looked for among the open ones.
local STATES = { "is:open", "is:closed", "is:merged", "is:unmerged", "state:%a+", "closed:%S+", "merged:%S+" }

local function states(words: string): boolean
	for word in string.gmatch(string.lower(words), "%S+") do
		for _, state in STATES do
			if string.match(word, `^%-?{state}$`) then
				return true
			end
		end
	end
	return false
end

-- Whether all a search finds waits for the user's review: it asks for that,
-- and nothing in it is turned around or one of several.
local function owes(text: string): boolean
	local all = ` {string.lower(text)} `
	return string.find(all, " review-requested:@me ", 1, true) ~= nil and not string.find(all, " or ", 1, true) and not string.find(all, " not ", 1, true) and not string.find(all, "(", 1, true)
end

-- How many are listed at most, over all the searches.
local function most(props: Props): number
	return math.clamp(props.limit or MOST, 1, MOST)
end

-- The searches that find them: the user's own and those that ask for their
-- review, or all that pass `search` and are in `repos`.
local function searches(props: Props): { string }
	local kind = if issues(props) then "is:issue" else "is:pr"
	local base = `{kind} archived:false sort:updated-desc`
	local words = props.search or ""
	for _, repo in props.repos or {} do
		words ..= ` repo:{repo}`
	end
	if string.match(words, "%S") then
		return { `{base}{if states(words) then "" else " is:open"} {words}` }
	elseif issues(props) then
		return { `{base} is:open assignee:@me` }
	end
	return { `{base} is:open author:@me`, `{base} is:open review-requested:@me` }
end

local function asked(props: Props): string
	return `{props.account or "github"}\n{props.limit or 0}\n{table.concat(searches(props), "\n")}`
end

local function send(state: State, props: Props, step: any, request: any): any
	step.run = state.run
	request.account = props.account or "github"
	return { to = props.to or "provider:accounts", msg = { id = step, request = request } }
end

local function query(state: State, props: Props, step: any, text: string, variables: any): any
	return send(state, props, step, { method = "POST", path = "/graphql", body = { query = text, variables = variables } })
end

local function find(state: State, props: Props, text: string, after: string?, got: number): any
	local many = math.min(PAGE, most(props) - got)
	return query(state, props, { step = "found", text = text, got = got }, rows.FIND, { q = text, n = many, after = after })
end

-- Reads all anew. What is there stays until the answers come.
local function begin(state: State, props: Props): (State, { any })
	state.run += 1
	local before = work_of(state)
	local work = fresh()
	if before.asked == asked(props) then
		work.nodes, work.known, work.details, work.said, work.login, work.total, work.opened = before.nodes, before.known, before.details, before.said, before.login, before.total, before.opened
	end
	for item, said in work.said do
		-- What failed may be tried again.
		work.said[item] = if said.busy or said.done then said else nil
	end
	work.asked = asked(props)
	held[state.id] = work
	local sends: { any } = {}
	for _, text in searches(props) do
		table.insert(sends, find(state, props, text, nil, 0))
	end
	work.left = #sends
	return state, sends
end

-- Why an answer is of no use, if so.
local function problem_of(msg: any): string?
	local body = msg.body
	if msg.error then
		return msg.error
	elseif type(msg.status) == "number" and msg.status >= 400 then
		return if type(body) == "table" and type(body.message) == "string" then body.message else `GitHub answered {msg.status}`
	elseif type(body) ~= "table" then
		return "GitHub gave no answer"
	end
	return nil
end

-- What a query found, or why nothing. GitHub answers in part where an
-- organization keeps a token out: what is there is of use.
local function data_of(msg: any): (any, string?)
	local problem = problem_of(msg)
	if problem then
		return nil, problem
	elseif type(msg.body.data) == "table" then
		return msg.body.data, nil
	end
	local first = type(msg.body.errors) == "table" and msg.body.errors[1]
	return nil, first and tostring(first.message) or "GitHub gave no answer"
end

-- Leaves the latest `limit` of what all the searches found.
local function trim(work: Work, props: Props)
	table.sort(work.nodes, function(a: any, b: any)
		local first, second = a.updatedAt or "", b.updatedAt or ""
		return if first == second then a.id < b.id else first > second
	end)
	for index = #work.nodes, most(props) + 1, -1 do
		work.known[work.nodes[index].id] = nil
		work.nodes[index] = nil
	end
end

local function read_one(state: State, props: Props, node: any): any
	return query(state, props, { step = "one", node = node.id }, rows.ONE, { id = node.id })
end

-- Takes a search's answer; what is to be asked next.
local function found(state: State, props: Props, step: any, data: any): { any }
	local work = work_of(state)
	local sends: { any } = {}
	local search = data.search or {}
	if work.fresh ~= state.run then
		-- The first answer of this reading takes the place of what was there.
		work.fresh = state.run
		work.before, work.nodes, work.known, work.total = work.known, {}, {}, 0
	end
	work.login = data.viewer and data.viewer.login or work.login
	if step.got == 0 then
		work.total += search.issueCount or 0
	end
	local new: { any } = {}
	-- GitHub knows best whose review is asked for: only the first of those
	-- asked are read, and the user may be in a team that is.
	local owed = owes(step.text)
	for _, node in search.nodes or {} do
		if owed and type(node) == "table" then
			node.owed = true
			local known = node.id and work.known[node.id]
			if known then
				known.owed = true
			end
		end
		if type(node) == "table" and node.id and not work.known[node.id] then
			local old = work.before and work.before[node.id]
			-- As it stood, until it is told anew.
			node.stood = if old and old.headRefOid == node.headRefOid then old.stood else nil
			work.known[node.id] = node
			table.insert(work.nodes, node)
			table.insert(new, node)
		end
	end
	trim(work, props)
	local ids: { string } = {}
	for _, node in new do
		if work.known[node.id] then
			table.insert(ids, node.id)
			-- The one open is read again too: what shows is of this reading.
			if rows.key(node) == work.opened then
				table.insert(sends, read_one(state, props, node))
			end
		end
	end
	if #ids > 0 and not issues(props) then
		table.insert(sends, query(state, props, { step = "stand" }, rows.STAND, { ids = ids }))
	end
	local got = step.got + #(search.nodes or {})
	local page = search.pageInfo
	if page and page.hasNextPage and #(search.nodes or {}) > 0 and got < most(props) then
		table.insert(sends, find(state, props, step.text, page.endCursor, got))
	end
	return sends
end

local function node_of(work: Work, item: any): any
	for _, node in work.nodes do
		if rows.key(node) == item then
			return node
		end
	end
	return nil
end

-- What a choice asks of GitHub. The app shows the request, and asks first.
local function choose(state: State, props: Props, choice: string, item: string): { any }
	local work = work_of(state)
	local node = node_of(work, item)
	local said = work.said[item]
	if not node or (said and said.busy) then
		return {}
	elseif choice == "open" then
		return if string.match(node.url or "", "^https://github%.com/") then { { to = "app:open", msg = node.url } } else {}
	end
	local path = `/repos/{node.repository.nameWithOwner}/pulls/{node.number}`
	local step, request: any = { step = "done", node = node.id, item = item, choice = choice }, nil
	-- Only the commit whose checks and changes show is merged or approved: not
	-- what was pushed since.
	if not rows.told(node, work.details[node.id]) then
		return {}
	elseif choice == "merge" then
		request = { method = "PUT", path = `{path}/merge`, body = { sha = node.headRefOid, merge_method = string.lower(node.repository.viewerDefaultMergeMethod or "merge") } }
	elseif choice == "approve" then
		request = { method = "POST", path = `{path}/reviews`, body = { event = "APPROVE", commit_id = node.headRefOid } }
	else
		return {}
	end
	work.said[item] = { said = "The app asks you before it does this.", busy = true }
	return { send(state, props, step, request) }
end

local DONE = { merge = "Merged.", approve = "Approved." }

local function hear(state: State, msg: any, props: Props): (State, { any })
	local work, step = work_of(state), msg.reply
	if type(step) ~= "table" then
		return state, {}
	end
	state.heard += 1
	work.items = nil
	if step.step == "done" then
		-- Told whichever reading it is of: it was done.
		local problem = problem_of(msg)
		work.said[step.item] = if problem then { said = problem, said_tone = "danger" } else { said = DONE[step.choice], said_tone = "success", done = true }
		if problem then
			return state, {}
		end
		return begin(state, props)
	elseif step.run ~= state.run then
		return state, {}
	end
	local data, problem = data_of(msg)
	if step.step == "one" then
		local one = data and data.node
		work.details[step.node] = if one then one else { error = problem or "It is gone, or this token may not read it." }
		local node = work.known[step.node]
		if not (one and node and one.headRefOid and one.headRefOid ~= node.headRefOid) then
			return state, {}
		end
		-- Pushed to since the list was read: how it stood is of the old commit.
		node.headRefOid, node.stood, node.moved = one.headRefOid, nil, nil
		return state, { query(state, props, { step = "stand" }, rows.STAND, { ids = { node.id } }) }
	elseif step.step == "stand" then
		-- Without it the list is still of use.
		for _, node in (data and data.nodes) or {} do
			local known = type(node) == "table" and work.known[node.id]
			if known then
				known.moved = node.headRefOid ~= known.headRefOid
				known.stood = if known.moved then nil else node
			end
		end
		for _, node in work.nodes do
			node.unknown = problem
		end
		return state, {}
	end
	local sends: { any } = {}
	if data then
		sends = found(state, props, step, data)
	else
		work.problem = problem
	end
	work.left -= 1
	for _, one in sends do
		work.left += if one.msg.id.step == "found" then 1 else 0
	end
	work.loading = work.left > 0
	return state, sends
end

return component {
	title = "Account Work",
	category = "Accounts",
	icon = "git-pull-request",
	description = "The user's own pull requests or issues on GitHub, over all their repositories, as a `work-list`: what needs them, what waits on others, each with its checks, and merging or approving once they say yes.",
	when = "Showing the user's pull requests, reviews or issues from the account they signed in to in the `accounts` provider. It asks for them, holds them and draws them: write no requests of your own for that. For things from anywhere else (Linear, a spreadsheet) fill a `work-list`; for the repository the app itself is in use `pr-row` with `app.github`.",
	props = {
		["id"] = "an id of its own",
		["account"] = "the account's id in `accounts` (default \"github\")",
		["show"] = "\"pulls\" (default) or \"issues\"",
		["repos"] = "only these repositories, \"owner/name\" each, and everyone's in them",
		["search"] = "GitHub's own search words instead of the user's own: \"label:bug\", \"org:acme author:alice\", \"is:closed\"",
		["title"] = "what the list is, over it",
		["look"] = "\"comfortable\" (default) or \"compact\"",
		["limit"] = "how many at most (default and most 200)",
		["to"] = "where its requests go (default \"provider:accounts\"; \"parent\" sends them to the mod, as a demo does)",
	},
	example = { id = "example", to = "parent" },
	usage = [[
local account_work = use "account-work"
account_work { id = "pulls" }

-- The issues assigned to them, or everyone's in a repository:
account_work { id = "issues", show = "issues" }
account_work { id = "bugs", show = "issues", repos = { "acme/app" }, search = "label:bug" }
]],
	-- It reads and merges as its mod: no other mod may drive it.
	guarded = true,

	init = function(previous: State?, props: Props)
		local state: State = previous or { id = props.id or "work", run = 0, heard = 0 }
		return begin(state, props)
	end,

	update = function(state: State, msg: any, props: Props)
		local work = work_of(state)
		if msg == "refresh" then
			return begin(state, props)
		elseif type(msg) ~= "table" then
			return state
		elseif msg.reply then
			return hear(state, msg, props)
		elseif msg.again and work.asked ~= asked(props) then
			return begin(state, props)
		elseif msg.open then
			local node = node_of(work, msg.open)
			work.opened, work.items = msg.open, nil
			state.heard += 1
			return state, if node then { read_one(state, props, node) } else {}
		elseif msg.choose then
			work.items = nil
			local sends = choose(state, props, msg.choose, msg.item)
			state.heard += 1
			return state, sends
		end
		return state
	end,

	build = function(props: Props, state: State, app: any)
		local work = work_of(state)
		local today = app and app.clock and app.clock.day
		if not work.items or work.today ~= today then
			work.items, work.today = rows.items(work, today, issues(props)), today
		end
		local items: { any } = work.items :: any
		local noun = if issues(props) then "issue" else "pull request"
		local empty = if work.problem then { title = `No {noun}s to show`, message = work.problem, icon = "circle-alert" }
			elseif work.loading then { title = `Reading your {noun}s`, message = "If the app asks whether this may use your account, answer there.", icon = "brand-github", busy = true }
			else { title = `No open {noun}s`, message = "Nothing waits for you.", icon = "circle-check" }
		local note = if work.problem then work.problem elseif work.total > #items and not work.loading then `The latest {#items} of {work.total}` else nil
		-- Another request makes another watch, which says so: that is how a
		-- change of the props is heard.
		local sum = 0
		for _, byte in { string.byte(string.sub(asked(props), 1, 2000), 1, -1) } do
			sum = (sum * 31 + byte) % 4294967296
		end
		local list = work_list {
			id = "list",
			-- The same pull request has one chat, whichever window lists it.
			scope = "github",
			title = props.title or (if issues(props) then "Issues" else "Pull requests"),
			note = note,
			words = { one = noun },
			stages = rows.stages(issues(props)),
			items = items,
			look = props.look,
			empty = empty,
			refresh = true,
			busy = work.loading,
		}
		return ui.column { grow = true, gap = "none", list, account_work_watch { id = `w{string.format("%x", sum)}` } }
	end,
}
