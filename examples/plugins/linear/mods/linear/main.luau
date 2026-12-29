-- The user's Linear issues, as an app of Simple's activity bar: a list or a
-- board, one issue open, and a chat beside them whose agent may propose
-- changes. `provider:accounts` keeps the key, asks the user once whether this
-- app may use it, and makes the requests (`apps` in its provider.toml).
--
-- The shell mounts it as `linear#shown`; `linear` itself draws nothing, and is
-- the one agents ask, so it hands their calls on to the one shown, and the
-- answers back.

local issues_fields = use "issues-fields"
local issues_rows = use "issues-rows"
local linear_here = use "linear-here"
local linear_page = use "linear-page"
local linear_work = use "linear-work"
local fields: any = issues_fields {}
local rows: any = issues_rows {}
local worker: any = linear_work {}

type State = any

local SHOWN = "linear#shown"
-- While the user is in it, and in no field.
local KEYS: any = { j = "next", k = "previous", down = "next", up = "previous", enter = "enter", x = "check", c = "new", escape = "back" }
-- What the issues hold stays out of the state, which is saved to disk.
local work: any = worker.new(0)

-- Whether the user signed in to Linear and allowed this app: "in", "ask",
-- "out", "denied" or "none".
local function standing(accounts: any): string
	if type(accounts) ~= "table" or type(accounts.services) ~= "table" then
		return "none"
	end
	local function among(list: any): boolean
		for _, one in list or {} do
			if one.party == "linear" and one.account == "linear" then
				return true
			end
		end
		return false
	end
	local service = fields.find(accounts.services, "linear")
	if not service then
		return "none"
	elseif among(accounts.denied) then
		return "denied"
	elseif not service.auth or service.auth.status ~= "signed_in" then
		return "out"
	end
	return if among(accounts.grants) then "in" else "ask"
end

local function account(state: State, accounts: any): { any }
	local now = standing(accounts)
	if now == state.account then
		return {}
	end
	state.account = now
	if now == "in" then
		worker.begin(state, work)
		return {}
	else
		-- Signed out, or no longer allowed: nothing of Linear's stays.
		local sends = worker.dropped(work)
		state.life += 1
		work = worker.new(state.life)
		state.open, state.draft, state.proposed, state.checked, state.comments = nil, nil, {}, {}, {}
		return sends
	end
end

local function close_menus(state: State)
	state.pick, state.menu, state.query, state.highlighted = nil, nil, "", nil
end

-- Leaves the open description, whose words wait until it is opened again.
local function park()
	local writing = work.writing
	local detail = writing and work.details[writing.key]
	if detail and writing.text ~= detail.text then
		work.unsaved[writing.key] = writing.text
	end
	work.writing = nil
end

local function open(state: State, key: any)
	close_menus(state)
	park()
	state.open, state.cursor = key, key
	local unsaved = work.unsaved[key]
	work.writing = if unsaved then { key = key, text = unsaved } else nil
	worker.read(work, key)
end

-- Moves the highlight by `step` in what shows.
local function move(state: State, step: number)
	if not work.team then
		return
	end
	local keys: { string } = {}
	for _, one in rows.rows(work, state) do
		if one.issue then
			table.insert(keys, one.issue.key)
		end
	end
	local at = table.find(keys, state.cursor)
	local to = if at then math.clamp(at + step, 1, #keys) else 1
	state.cursor, state.steps = keys[to], state.steps + 1
	if state.open and keys[to] and keys[to] ~= state.open then
		open(state, keys[to])
	end
end

local function start(state: State, column: string?)
	if work.team then
		close_menus(state)
		park()
		state.open = nil
		local made = worker.draft(state, work, column)
		made.column = made.state
		-- What was being written stays, and goes where it was asked for; what
		-- is on its way to Linear is another.
		if state.draft and state.draft.id ~= work.creating then
			made.title, made.text = state.draft.title, state.draft.text
		end
		-- What Linear answers about one is not about the next.
		state.drafts = (state.drafts or 0) + 1
		made.id = state.drafts
		state.draft = made
	end
end

-- A pick in the open picker: for a new issue, for those checked, or for one.
local function set(state: State, id: string)
	local pick = state.pick
	if not pick or not work.team then
		return
	elseif pick.of == fields.NEW then
		if not state.draft or state.draft.id == work.creating then
			return
		end
		fields.set(work.team, state.draft, pick.field, id)
	elseif pick.of == fields.CHECKED then
		worker.change_all(state, work, pick.field, id)
	else
		local issue = worker.issue_of(work, pick.of)
		if issue then
			worker.change(work, issue, pick.field, id)
		end
	end
	if pick.field ~= "labels" then
		close_menus(state)
	end
end

local function choose(state: State, id: string)
	local menu = state.menu
	close_menus(state)
	if menu == "team" and id ~= state.team then
		worker.switch(state, work, id)
	elseif menu == "scope" then
		state.scope = id
	elseif menu and menu ~= "team" then
		-- What is selected is what shows.
		state.filter[menu], state.checked = id, {}
	end
end

-- Asks the shell for its chat panel, with which issue it is about in the box:
-- the user sends it, or not.
local function chat(state: State, msg: any): any
	local context: any = nil
	if msg.chat and state.open then
		context = { title = state.open, text = `About {state.open} in Linear (read it with \`read_issue\`): ` }
	end
	return { to = "topic:simple/app-chat", msg = { n = (state.heard or 0) + 1, app = "linear", key = msg.key, show = msg.chat, context = context } }
end

local function clicked(state: State, msg: string)
	if msg == "refresh" or msg == "connect" then
		worker.begin(state, work)
	elseif msg == "dismiss" then
		close_menus(state)
	elseif msg == "close" or msg == "back" then
		if state.draft and not state.open then
			state.draft = nil
		end
		park()
		state.open = nil
		close_menus(state)
	elseif msg == "discard" then
		state.draft = nil
		close_menus(state)
	elseif msg == "new" then
		start(state)
	elseif msg == "create" then
		worker.create(state, work)
	elseif msg == "uncheck" then
		state.checked = {}
		close_menus(state)
	elseif msg == "next" or msg == "previous" then
		move(state, if msg == "next" then 1 else -1)
	elseif msg == "enter" and work.team and state.cursor and not state.open then
		open(state, state.cursor)
	elseif msg == "check" and state.cursor and not state.open and state.view == "list" then
		state.checked[state.cursor] = if state.checked[state.cursor] then nil else true
	elseif msg == "heard" then
		work.said = nil
	elseif msg == "unfind" then
		state.find, state.checked = "", {}
	elseif msg == "write-text" and state.open then
		local detail = work.details[state.open]
		work.writing = detail and detail.text and { key = state.open, text = detail.text }
	elseif msg == "leave-text" and work.writing then
		work.unsaved[work.writing.key] = nil
		work.writing = nil
	elseif msg == "save-text" and work.writing then
		work.unsaved[work.writing.key] = nil
		worker.describe(work, work.writing.key, work.writing.text)
		work.writing = nil
	elseif msg == "say" and state.open then
		local text = state.comments[state.open]
		if text and string.match(text, "%S") then
			worker.comment(work, state.open, text)
			state.comments[state.open] = nil
		end
	elseif msg == "apply-all" then
		for key in table.clone(state.proposed) do
			worker.apply(state, work, key)
		end
	elseif msg == "drop-all" then
		state.proposed = {}
	end
end

-- What was typed, which comes as { msg, value }.
local function typed(state: State, name: string, value: string)
	if name == "query" then
		state.query, state.highlighted = value, nil
	elseif name == "find" then
		state.find, state.checked = value, {}
	elseif name == "draft-title" and state.draft then
		state.draft.title = value
	elseif name == "draft-text" and state.draft then
		state.draft.text = value
	elseif name == "comment" and state.open then
		state.comments[state.open] = if value ~= "" then value else nil
	elseif name == "text" and work.writing then
		work.writing.text = value
	else
		-- Sent from its field, with the text along.
		clicked(state, name)
	end
end

local function told(state: State, msg: any): { any }
	if msg.pick then
		local pick = state.pick
		local same = pick and pick.of == msg.of and pick.field == msg.pick
		close_menus(state)
		state.pick = if same then nil else { of = msg.of, field = msg.pick, month = 0 }
	elseif msg.set then
		set(state, msg.set)
	elseif msg.highlight then
		state.highlighted = msg.highlight
	elseif msg.month and state.pick then
		state.pick.month = (state.pick.month or 0) + msg.month
	elseif msg.menu then
		local same = state.menu == msg.menu
		close_menus(state)
		state.menu = if same then nil else msg.menu
	elseif msg.choose then
		choose(state, msg.choose)
	elseif msg.clear then
		state.filter[msg.clear], state.checked = nil, {}
	elseif msg.view then
		state.view = if msg.view == "board" then "board" else "list"
		state.checked = {}
		close_menus(state)
	elseif msg.scope then
		state.scope, state.checked = msg.scope, {}
	elseif msg.fold then
		state.folded[msg.fold] = if state.folded[msg.fold] then nil else true
	elseif msg.more then
		state.more[msg.more] = msg.most
	elseif msg.open then
		open(state, msg.open)
	elseif msg.check then
		state.checked[msg.check] = if state.checked[msg.check] then nil else true
	elseif msg.new then
		start(state, msg.new)
	elseif msg.title then
		worker.rename(work, msg.title, msg.value or "")
	elseif msg.over then
		-- Only a card of its own: another window may carry anything.
		local own = msg.from == nil or msg.from == SHOWN
		local issue = own and type(msg.carry) == "table" and worker.issue_of(work, msg.carry.issue)
		if msg.phase == "over" then
			state.over = if issue then msg.over else nil
		else
			state.over = if state.over == msg.over then nil else state.over
			if msg.phase == "drop" and issue then
				worker.change(work, issue, "state", msg.over)
			end
		end
	elseif msg.apply then
		worker.apply(state, work, msg.apply)
	elseif msg.drop then
		state.proposed[msg.drop] = nil
	elseif msg.chat ~= nil and msg.key then
		return { chat(state, msg) }
	elseif msg.url and string.match(msg.url, "^https://") then
		return { { to = "app:open", msg = msg.url } }
	elseif msg.msg then
		typed(state, msg.msg, msg.value or "")
	end
	return {}
end

-- The mod itself: agents ask it, and it hands on what they ask and are told.
local function handed(state: State, msg: any): (State?, { any }?)
	if type(msg) ~= "table" then
		return nil, nil
	elseif msg.here ~= nil then
		state.here = msg.here
		-- One that left, or started over, has forgotten what it was asked.
		local sends: { any } = {}
		for call in state.calls do
			table.insert(sends, { to = "app:answer", msg = { call = call, error = "The Linear app was closed before Linear answered. Try again." } })
		end
		state.calls = {}
		return state, sends
	elseif msg.answered then
		state.calls[msg.answered.call] = nil
		return state, { { to = "app:answer", msg = msg.answered } }
	elseif not msg.tool then
		return nil, nil
	elseif not state.here then
		return state, { { to = "app:answer", msg = { call = msg.call, error = "The Linear app is not open. Ask the user to open Linear in the bar on the left, then try again." } } }
	end
	state.calls[msg.call] = true
	return state, { { to = SHOWN, msg = { asked = { tool = msg.tool, args = msg.args, call = msg.call } } } }
end

return mod<<State>> {
	title = "Linear",
	region = "activity",
	tab = { title = "Linear", icon = "square-kanban" },
	-- It changes issues on a click: no other mod may send it one.
	guarded = "package",
	subscribe = { "provider/accounts", "simple/app-chat-shown" },

	agents = {
		tools = {
			{
				name = "issues",
				about = "The issues in the user's Linear app, a line each, with the team's statuses, people and projects. Use it before `propose`.",
				reads = true,
				takes = { find = { about = "Words of a title or a key, to have only those", optional = true } },
			},
			{
				name = "read_issue",
				about = "One Linear issue in full: description, sub-issues and comments.",
				reads = true,
				takes = { issue = "Its key, such as APP-12" },
			},
			{
				name = "propose",
				about = "Proposes changes to one Linear issue. Nothing changes until the user applies it in the Linear app. Name only what should change; `none` clears a field.",
				takes = {
					issue = "Its key, such as APP-12",
					assignee = { about = "A person's name", optional = true },
					status = { about = "A status of the team", optional = true },
					priority = { about = "urgent, high, medium, low or none", optional = true },
					due = { about = "A day as 2027-01-31", optional = true },
					estimate = { about = "As the team counts: 3, or M", optional = true },
					project = { about = "A project's name", optional = true },
					cycle = { about = "now, or none", optional = true },
				},
			},
		},
	},

	init = function(previous: State?, props: any): (State, { any }?)
		if not (props and props.shown) then
			return { here = false, calls = {} }, nil
		end
		local was: any = previous or {}
		local state: State = {
			-- Answers to what was asked before are told apart by it.
			life = (was.life or 0) + 1,
			drafts = was.drafts, view = if was.view == "board" then "board" else "list",
			team = was.team, scope = was.scope or "all", filter = was.filter or {}, folded = was.folded or {},
			open = was.open, draft = was.draft, comments = was.comments or {}, proposed = was.proposed or {},
			checked = {}, more = {}, query = "", find = "", steps = 0, drawn = 0, heard = was.heard, account = nil,
		}
		work = worker.new(state.life)
		return state, nil
	end,

	update = function(state: State, msg: any, props: any): (State?, { any }?)
		if not (props and props.shown) then
			return handed(state, msg)
		end
		local sends: { any } = {}
		if type(msg) == "string" then
			clicked(state, msg)
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.topic == "provider/accounts" then
			sends = account(state, msg.value)
		elseif msg.topic == "simple/app-chat-shown" then
			local shown = msg.value or {}
			state.heard = shown.heard
			state.panel = if shown.app == "linear" then shown.show or nil else nil
		elseif msg.reply then
			sends = worker.hear(state, work, msg)
		elseif msg.asked then
			sends = worker.asked(state, work, msg.asked)
		else
			sends = told(state, msg)
		end
		-- What changed may be in `work` alone.
		state.drawn += 1
		table.move(worker.pump(work), 1, 100, #sends + 1, sends)
		return state, sends
	end,

	view = function(state: State, app: any, props: any): Element
		if not (props and props.shown) then
			return ui.column {}
		end
		local window, clock = app.window, app.clock
		return ui.column {
			grow = true, gap = "none", keys = KEYS,
			linear_here { id = "here" },
			linear_page {
				state = state, work = work, today = clock and clock.day, width = window and window.width or 1200,
				account = state.account or standing(app.accounts), chat_key = props.chat_key,
			},
		}
	end,
}
