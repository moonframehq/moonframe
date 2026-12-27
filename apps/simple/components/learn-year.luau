-- Learns from a year of the user's chats with their agents in other apps,
-- without asking them to pick memories: they say what is off limits, and one
-- button keeps all that came up in several chats. Nothing is saved before:
-- what they typed may hold text they pasted, which is not theirs to remember.
--
-- The `past` provider picks out, on this computer, the lines the user typed
-- that sound like how they want things (crates/moonframe-past/src/gather.rs).
-- Only those go to the agent, in a few requests, in chats nobody sees that may
-- use no tool (components/quiet-chat). It works while the dialog is closed,
-- and goes on after the app was quit: the state holds which chats were done
-- and what was suggested, never what was said in a chat, which is read again.
-- With `weekly` it looks at the chats had since, once a week.
--
-- It tells `simple/learn` how it goes, for Earlier Chats (components/
-- learn-offer).

local checkbox = use "checkbox"
local dialog = use "dialog"
local icon_button = use "icon-button"
local learn_computers = use "learn-computers"
local learn_data = use "learn-data"
local progress = use "progress"
local quiet_chat = use "quiet-chat"
local simple_once = use "simple-once"
local data: any = learn_data {}
local quiet: any = quiet_chat {}

-- What is learned from, by whom, and how far it got.
type Job = {
	projects: { string },
	apps: { string },
	agent: string,
	name: string,
	-- Only chats since: a weekly look's.
	after: number?,
	-- Only chats older than those done.
	before: number?,
	-- Those done that were last changed just then, as others may have been.
	skip: { string },
	step: "read" | "merge",
	-- The requests done, and how many there are.
	done: number,
	of: number,
	chats: number,
	now: number,
	candidates: { any },
	tries: number,
	-- Why it waits for the user; "" when they asked it to.
	paused: string?,
}

-- One learned, and how it ended: "kept" once it is a memory, or "dropped".
type Row = { text: string, topic: string, chats: number, seen: number, private: boolean?, old: { id: string, text: string }?, sent: boolean?, ended: string?, problem: string? }
-- `partial`: there were more memories than it could be compared with.
type Result = { found: { Row }, asks: { Row }, chats: number, now: number, partial: boolean? }
type Weekly = { projects: { string }, apps: { string }, agent: string, name: string, after: number }

type State = {
	open: boolean,
	-- Numbers the looks, so an answer to an older one is dropped.
	seq: number,
	-- Numbers the requests, each asked for once by the view.
	turn: number,
	starting: boolean,
	-- The chat asked, until it answers.
	run: string?,
	job: Job?,
	result: Result?,
	weekly: Weekly?,
	-- What was picked last: whose the two lists under it are.
	last: { projects: { string }, apps: { string } }?,
	-- What came up in too few chats yet, and what the user refused.
	waiting: { any },
	refused: { string },
	ran: boolean,
	-- The start screen: all projects, not only the biggest, and the box.
	all: boolean,
	keeps: boolean,
	problem: string?,
}

type Project = { key: string, name: string, shared: boolean?, counts: { [string]: number }, on: boolean }

type Props = { id: string? }

local DAYS = 365
-- A weekly look comes this many days after the last.
local EVERY = 7
local CWD = "user:learn"
-- Projects shown before the user asks for all.
local FEW = 6
local REFUSED = 100

-- Not saved: what was found and said.
local held = {
	projects = {} :: { Project },
	apps = {} :: { { id: string, name: string, on: boolean } },
	-- What was unticked before chats of another computer came.
	off = {} :: { [string]: boolean },
	looking = false,
	more = false,
	now = 0,
	chats = {} :: { any },
	batches = {} :: { any },
	known = {} :: { any },
	-- What it is putting together, in the order it was asked about.
	notes = {} :: { any },
	partial = false,
	looked = 0,
	total = 0,
	told = "",
	active = false,
}

local function clear()
	held.chats, held.batches, held.known, held.notes = {}, {}, {}, {}
	held.partial, held.looked, held.total = false, 0, 0
end

local function has(list: { string }, one: string): boolean
	return table.find(list, one) ~= nil
end

-- Ends the chat asked, if there is one.
local function close(state: State): { any }
	local run = state.run
	state.run, state.starting = nil, false
	return if run then { { to = "provider:chat", msg = { close = run } } } else {}
end

-- The chats of `project` with the agents that are on.
local function count(project: Project): number
	local sum = 0
	for _, app in held.apps do
		if app.on then
			sum += project.counts[app.id] or 0
		end
	end
	return sum
end

local function picked(): (number, { string }, { string })
	local sum = 0
	local keys: { string }, apps: { string } = {}, {}
	for _, project in held.projects do
		local chats = count(project)
		if project.on and chats > 0 then
			sum += chats
			table.insert(keys, project.key)
		end
	end
	for _, app in held.apps do
		if app.on then
			table.insert(apps, app.id)
		end
	end
	return sum, keys, apps
end

local function look(state: State): { any }
	state.seq += 1
	state.problem = nil
	held.projects, held.apps, held.looking, held.more = {}, {}, true, false
	return { { to = "provider:past", msg = { find = true, folders = true, days = DAYS, id = `learn-find:{state.seq}` } } }
end

-- Whether `id` is on: as the user left it, else `default`.
local function ticked(id: string, default: boolean): boolean
	local off = held.off[id]
	return if off == nil then default else not off
end

local function take(state: State, rows: { any })
	local weekly = state.weekly
	for _, row in rows do
		if type(row.repo) ~= "string" then
			-- Whose it is can't be told, so the user could not refuse it.
			continue
		end
		local app: any = nil
		for _, one in held.apps do
			app = if one.id == row.app then one else app
		end
		if not app then
			table.insert(held.apps, { id = row.app, name = row.name or row.app, on = ticked(row.app, weekly == nil or has(weekly.apps, row.app)) })
		end
		local project: Project? = nil
		for _, one in held.projects do
			project = if one.key == row.repo then one else project
		end
		if not project then
			-- One of no project may be about anything: off until ticked.
			local on = if weekly then has(weekly.projects, row.repo) else row.repo ~= ""
			local new: Project = { key = row.repo, name = if row.repo == "" then "No project" else row.repo_name, counts = {}, on = ticked(row.repo, on) }
			for _, one in held.projects do
				if one.name == new.name then
					one.shared, new.shared = true, true
				end
			end
			table.insert(held.projects, new)
			project = new
		end
		local counts = (project :: Project).counts
		counts[row.app] = (counts[row.app] or 0) + 1
	end
	table.sort(held.projects, function(a: Project, b: Project): boolean
		if (a.key == "") ~= (b.key == "") then
			return b.key == ""
		end
		local first, second = count(a), count(b)
		return if first == second then a.key < b.key else first > second
	end)
end

local function gather(job: Job, id: string, every: number?): any
	return {
		to = "provider:past",
		msg = {
			gather = { projects = job.projects, apps = job.apps },
			days = if job.after then nil else DAYS,
			after = job.after,
			before = job.before,
			skip = job.skip,
			every = every,
			most = data.MOST - job.done * data.BATCH,
			id = id,
		},
	}
end

-- Starts the job, or goes on with it: what it was reading is read again.
local function go(state: State): { any }
	local job = state.job :: Job
	state.seq += 1
	state.turn += 1
	job.paused, job.tries = nil, 0
	clear()
	if job.step == "read" and job.done * data.BATCH < data.MOST then
		return { gather(job, `learn-gather:{state.seq}`) }
	elseif job.step == "read" then
		job.step = "merge"
	end
	return {}
end

local function new_job(from: any): Job
	return { projects = from.projects, apps = from.apps, agent = from.agent, name = from.name, after = from.after, skip = {}, step = "read", done = 0, of = 0, chats = 0, now = 0, candidates = {}, tries = 0 }
end

-- Asks for the weekly look, which says at once whether it is time.
local function week(state: State): { any }
	local weekly = state.weekly
	-- What was found last waits for the user first: the two might not agree.
	if not weekly or state.job or state.result or state.open then
		return {}
	end
	state.seq += 1
	clear()
	return { gather(new_job(weekly), `learn-weekly:{state.seq}`, EVERY) }
end

local function finish(state: State, found: { Row }, asks: { Row }, partial: boolean)
	local job = state.job :: Job
	if state.weekly then
		state.weekly.after = job.now
	else
		state.waiting = {}
	end
	-- A weekly look that found nothing is not worth a word.
	if not job.after or #found + #asks > 0 then
		state.result = { found = found, asks = asks, chats = job.chats, now = job.now, partial = partial }
	end
	state.job, state.ran = nil, true
	clear()
end

-- Forgets what waits and was refused once a project or an agent they may be
-- from was unticked: both are told to the agent.
local function pick(state: State, projects: { string }, apps: { string })
	local last = state.last
	for _, project in (last and last.projects) or {} do
		if not has(projects, project) then
			state.waiting, state.refused = {}, {}
		end
	end
	for _, app in (last and last.apps) or {} do
		if not has(apps, app) then
			state.waiting, state.refused = {}, {}
		end
	end
	state.last = { projects = projects, apps = apps }
end

-- Saves `row`, as the user asked. Asked for twice it is still one memory.
local function save(state: State, list: string, index: number, row: Row): any
	row.sent, row.problem = true, nil
	local id = `learn-{list}:{state.seq}:{index}`
	if row.old then
		return { to = "provider:memories", msg = { change = row.old.id, text = row.text, id = id } }
	end
	return { to = "provider:memories", msg = { add = { text = row.text, past = true }, id = id } }
end

local function keep(state: State): { any }
	local sends: { any } = {}
	for index, row in (state.result :: Result).found do
		if not row.ended and not row.sent then
			table.insert(sends, save(state, "found", index, row))
		end
	end
	return sends
end

local function pause(state: State, why: string): { any }
	local job = state.job :: Job
	job.paused = why
	state.seq += 1
	local sends = close(state)
	clear()
	table.insert(sends, { to = "provider:past", msg = { stop = "gather" } })
	return sends
end

local function fail(state: State, why: string): { any }
	local job = state.job :: Job
	job.tries += 1
	if job.tries > 1 then
		return pause(state, why)
	end
	-- Once more, in a chat of its own.
	state.turn += 1
	return close(state)
end

local function gathered(state: State, msg: any): (State?, { any }?)
	local job = state.job :: Job
	if not msg.ok then
		return state, pause(state, msg.error or "Your chats could not be read.")
	end
	for _, chat in msg.chats or {} do
		table.insert(held.chats, chat)
	end
	local before = held.total > 0 and math.floor(100 * held.looked / held.total)
	held.looked, held.total = msg.looked or 0, msg.total or 0
	if not msg.done then
		-- Drawn again only where it shows.
		local now = held.total > 0 and math.floor(100 * held.looked / held.total)
		return if now ~= before then state else nil, nil
	end
	-- As of when it began, so that no chat had meanwhile is missed.
	job.now = if job.now == 0 then msg.now or 0 else job.now
	job.chats = math.max(job.chats, msg.within or 0)
	held.batches = data.batches(held.chats)
	held.chats = {}
	job.of = job.done + #held.batches
	if #held.batches == 0 then
		job.step = "merge"
	end
	state.turn += 1
	return state, nil
end

-- The view saw that the next request can be asked.
local function begin(state: State, msg: any): { any }
	local job = state.job
	if not job or job.paused or state.starting or state.run or msg.ask ~= state.turn then
		return {}
	end
	if msg.plan.agent ~= job.agent then
		-- The user was told of another.
		return pause(state, `New chats now start with {msg.plan.name}, not {job.name}.`)
	end
	if job.step == "merge" then
		if #job.candidates + #state.waiting == 0 then
			finish(state, {}, {}, false)
			return {}
		end
		held.known, held.partial = msg.known, msg.partial == true
		held.notes = table.clone(job.candidates)
		for _, one in state.waiting do
			table.insert(held.notes, one)
		end
	end
	state.starting = true
	return { quiet.start(msg.plan, CWD, data.BRIEF, `learn-start:{state.seq}:{state.turn}`) }
end

local function answered(state: State, text: any): { any }
	local job = state.job :: Job
	if not text then
		return fail(state, "Your agent did not answer. You may have reached your plan's limit.")
	end
	if job.step == "read" then
		local batch = held.batches[1]
		local found = batch and data.suggested(text, batch)
		if not found then
			return fail(state, "Your agent's answer could not be read.")
		end
		for _, one in found do
			table.insert(job.candidates, one)
		end
		table.remove(held.batches, 1)
		-- Others may have been changed at that same moment.
		if job.before ~= batch.oldest + 1 then
			job.skip = {}
		end
		for _, chat in batch.chats do
			if chat.updated == batch.oldest then
				table.insert(job.skip, chat.id)
			end
		end
		job.done, job.before, job.tries = job.done + 1, batch.oldest + 1, 0
		if #held.batches == 0 then
			job.step = "merge"
		end
		state.turn += 1
		return close(state)
	end
	local merged = data.merged(text, held.notes, held.known, job.now)
	if not merged then
		return fail(state, "Your agent's answer could not be read.")
	end
	state.waiting = merged.waiting
	finish(state, merged.found, merged.asks, held.partial)
	return close(state)
end

-- A memory was kept, or not.
local function saved(state: State, list: string, index: number, msg: any)
	local row: Row? = state.result and (state.result :: any)[list][index]
	if not row then
		return
	end
	row.sent = nil
	if msg.ok then
		row.ended = "kept"
	else
		row.problem = msg.error or "It could not be kept."
	end
end

local function refuse(state: State, row: Row)
	table.insert(state.refused, row.text)
	if #state.refused > REFUSED then
		table.remove(state.refused, 1)
	end
end

local function saving(result: Result): boolean
	for _, list in { result.found, result.asks } do
		for _, row in list do
			if row.sent then
				return true
			end
		end
	end
	return false
end

-- Drops all that was not kept.
local function discard(state: State)
	local result = state.result :: Result
	for _, list in { result.found, result.asks } do
		for _, row in list do
			if not row.ended then
				refuse(state, row)
			end
		end
	end
	state.result = nil
end

local function drop(state: State, row: Row?)
	if row and not row.sent and not row.ended then
		row.ended = "dropped"
		refuse(state, row)
	end
end

local function ended(rows: { Row }, how: string): number
	local sum = 0
	for _, row in rows do
		sum += if row.ended == how then 1 else 0
	end
	return sum
end

local function left(rows: { Row }): number
	local sum = 0
	for _, row in rows do
		if not row.ended then
			sum += 1
		end
	end
	return sum
end

-- How it goes, for the dialog and for Earlier Chats.
local function news(state: State): any
	local job, result = state.job, state.result
	if job and job.paused then
		return { state = "paused", why = if job.paused == "" then "Paused" else job.paused }
	elseif job then
		local reading = job.of == 0 and job.step == "read"
		return {
			state = "working",
			value = if reading then (if held.total > 0 then held.looked / held.total * 0.1 else 0) else 0.1 + 0.9 * job.done / (job.of + 1),
			detail = if reading
				then (if held.total > 0 then `Looked through {data.number(held.looked)} of {data.plural(held.total, "chat", "chats")}` else "Looking through your chats")
				elseif job.step == "read" then `Asking {job.name}: {job.done + 1} of {job.of + 1}`
				else "Putting it together",
		}
	elseif result then
		local found, asks = left(result.found), left(result.asks)
		if found + asks > 0 then
			return { state = "done", title = `Found {data.plural(found + asks, "thing", "things")} to remember`, detail = `Nothing is saved yet · From {data.plural(result.chats, "chat", "chats")}` }
		end
	end
	return { state = if state.ran then "ran" else "new" }
end

-- `sends`, and the news for others if there are any.
local function tell(state: State, sends: { any }?): { any }?
	local now = news(state)
	-- By the percent: more often shows nothing new.
	local value = if now.value then math.floor(now.value * 100) else 0
	local told = `{now.state}|{value}|{now.title}|{if now.state == "working" and value < 10 then "" else now.detail}|{now.why}`
	if told == held.told then
		return sends
	end
	held.told = told
	local all: { any } = sends or {}
	table.insert(all, { to = "topic:simple/learn", msg = now })
	return all
end

local function reply(state: State, msg: any): (State?, { any }?)
	local kind, seq, rest = string.match(msg.reply, "^learn%-(%l+):(%d+):?(.*)$")
	local job = state.job
	local current = tonumber(seq) == state.seq
	if kind == "start" then
		if not (job and current and state.starting and rest == tostring(state.turn)) then
			-- It started after it was given up.
			return state, if msg.ok and msg.chat then { { to = "provider:chat", msg = { close = msg.chat } } } else nil
		end
		state.starting = false
		if not (msg.ok and msg.chat) then
			return state, fail(state, msg.error or "Your agent could not be started.")
		end
		state.run = msg.chat
		local ask, cut
		if job.step == "merge" then
			ask, cut = data.merge(held.notes, held.known, state.refused)
			held.partial = held.partial or cut
		else
			ask = data.ask(held.batches[1])
		end
		return state, { { to = "provider:chat", msg = { prompt = ask, chat = msg.chat, id = `learn-prompt:{state.seq}:{state.turn}` } } }
	elseif kind == "found" or kind == "asks" then
		saved(state, kind, tonumber(rest) or 0, msg)
		return state, nil
	elseif not current then
		return nil, nil
	elseif kind == "find" then
		if msg.ok then
			take(state, msg.rows or {})
			held.more = msg.more == true
		else
			state.problem = msg.error or "Your chats could not be read."
		end
		held.looking = msg.ok == true and not msg.done
		return state, nil
	elseif kind == "weekly" and state.weekly and not job and not state.result then
		if msg.early or not msg.ok then
			return nil, nil
		end
		state.job = new_job(state.weekly)
		return gathered(state, msg)
	elseif (kind == "gather" or kind == "weekly") and job and not job.paused then
		return gathered(state, msg)
	elseif kind == "prompt" and not msg.ok and state.run and rest == tostring(state.turn) then
		return state, fail(state, msg.error or "Your agent could not be asked.")
	end
	return nil, nil
end

local function step(state: State, msg: any): (State?, { any }?)
	if type(msg) == "table" and msg.topic == "simple/learn-open" then
		if msg.value ~= true then
			return nil, nil
		end
		-- A topic keeps its value: cleared, the next launch does not hear it.
		local changed, sends = step(state, "learn")
		table.insert(sends :: { any }, { to = "topic:simple/learn-open", msg = false })
		return changed, sends
	elseif msg == "learn" then
		state.open, held.off = true, {}
		local sends = {}
		if not state.job and not state.result then
			state.all, state.keeps = false, state.weekly ~= nil
			sends = look(state)
		end
		table.insert(sends, { to = "app:grow", msg = { width = 680, height = 700 } })
		return state, sends
	elseif msg == "computers-changed" then
		if not state.open or state.job or state.result then
			return nil, nil
		end
		for _, list in { held.projects, held.apps } :: { { any } } do
			for _, one in list do
				held.off[one.key or one.id] = not one.on
			end
		end
		return state, look(state)
	elseif msg == "close" then
		-- What it is at goes on, and shows when it is opened again.
		state.open = false
		local result = state.result
		if result and left(result.found) + left(result.asks) == 0 then
			state.result = nil
		end
		return state, if state.job then nil else { { to = "provider:past", msg = { stop = true } } }
	elseif msg == "myself" then
		state.open = false
		return state, { { to = "provider:past", msg = { stop = true } }, { to = "parent", msg = "learn-myself" } }
	elseif msg == "learn-pause" and state.job and not state.job.paused then
		return state, pause(state, "")
	elseif msg == "learn-stop" and state.job then
		local sends = pause(state, "")
		-- Nothing was kept yet, and no weekly look may begin the year again.
		local weekly = state.weekly
		if weekly then
			weekly.after = math.max(weekly.after, (state.job :: Job).now)
			state.weekly = if weekly.after > 0 then weekly else nil
		end
		state.job, state.open = nil, false
		return state, sends
	elseif msg == "keep" and state.result then
		return state, keep(state)
	elseif msg == "done" and state.result then
		-- One that can't be saved has yet to say so.
		if saving(state.result) then
			return nil, nil
		end
		state.open = false
		discard(state)
		return state, nil
	elseif msg == "all" then
		state.all = true
		return state, nil
	elseif msg == "keeps" then
		state.keeps = not state.keeps
		return state, nil
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.topic == "app/window" then
		local active = type(msg.value) == "table" and msg.value.active == true
		local came = active and not held.active
		held.active = active
		return nil, if came then week(state) else nil
	elseif type(msg.reply) == "string" then
		return reply(state, msg)
	elseif msg.ask then
		return state, begin(state, msg)
	elseif msg.answered then
		return state, if state.job and msg.answered == state.run then answered(state, msg.text) else nil
	elseif msg.go and not state.job then
		local chats, projects, apps = picked()
		if chats == 0 then
			return nil, nil
		end
		local from = { projects = projects, apps = apps, agent = msg.go.agent, name = msg.go.name, after = 0 }
		state.weekly = if state.keeps then from else nil
		local job = new_job(from)
		job.after = nil
		pick(state, projects, apps)
		-- Everything is read again, so what waited is found again.
		state.job, state.result, state.waiting = job, nil, {}
		local sends = go(state)
		table.insert(sends, 1, { to = "provider:past", msg = { stop = true } })
		return state, sends
	elseif msg.settle and state.weekly then
		local _, projects, apps = picked()
		local weekly = state.weekly
		pick(state, projects, apps)
		state.weekly = if state.keeps and #projects > 0 then { projects = projects, apps = apps, agent = msg.settle.agent, name = msg.settle.name, after = weekly.after } else nil
		state.waiting = if state.weekly then state.waiting else {}
		state.open = false
		return state, { { to = "provider:past", msg = { stop = true } } }
	elseif msg.stuck and state.job and not state.job.paused and msg.turn == state.turn then
		return state, pause(state, msg.stuck)
	elseif msg.resume and state.job and state.job.paused then
		-- The user was shown who goes on with it.
		state.job.agent, state.job.name = msg.resume.agent, msg.resume.name
		if state.weekly then
			state.weekly.agent, state.weekly.name = msg.resume.agent, msg.resume.name
		end
		return state, go(state)
	elseif msg.project then
		local project = held.projects[msg.project]
		if project then
			project.on = not project.on
		end
		return state, nil
	elseif msg.app then
		local app = held.apps[msg.app]
		if app then
			app.on = not app.on
		end
		return state, nil
	elseif msg.drop and state.result then
		drop(state, (state.result :: any)[msg.of or "found"][msg.drop])
		return state, nil
	elseif msg.save and state.result then
		local row = (state.result :: Result).asks[msg.save]
		return state, if row and not row.sent and not row.ended then { save(state, "asks", msg.save, row) } else nil
	end
	return nil, nil
end

local function small(text: string, tone: any): any
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

local function starting(state: State, planned: any): { any }
	if #held.projects == 0 then
		return { small(if held.looking then "Looking for your chats…" else "No chats in the last year."), learn_computers { id = "computers" } }
	elseif not planned then
		return { small("The agent new chats start with can't do this without acting on its own. Pick another one for new chats, and try again.", "warning") }
	end
	local rows: { any } = {}
	local shown = 0
	for index, project in held.projects do
		local chats = count(project)
		if chats == 0 then
			continue
		end
		shown += 1
		-- One that is not ticked is never left unseen.
		if not state.all and shown > FEW and project.key ~= "" then
			continue
		end
		table.insert(rows, ui.row {
			key = `project-{index}`,
			align = "center",
			shrink = false,
			gap = "small",
			checkbox { checked = project.on, label = if project.shared and project.key ~= "" then project.key else project.name, msg = { project = index } },
			ui.spacer(),
			ui.text { data.plural(chats, "chat", "chats"), size = "small", tone = "muted" },
		})
	end
	local apps: { any } = {}
	for index, app in held.apps do
		local chats = 0
		for _, project in held.projects do
			chats += project.counts[app.id] or 0
		end
		table.insert(apps, checkbox { checked = app.on, label = `{app.name} · {data.number(chats)}`, msg = { app = index } })
	end
	return {
		small "Everything from the last year is included. Untick what is off limits.",
		#apps > 1 and ui.row { wrap = true, shrink = false, gap = "large", table.unpack(apps) },
		ui.column { scroll = true, max_height = 250, shrink = false, table.unpack(rows) },
		not state.all and shown > FEW and ui.row { ui.button { `Show All {data.number(shown)} Projects`, small = true, variant = "ghost", msg = "all" } },
		learn_computers { id = "computers" },
		held.more and small "There are more chats than can be listed: the projects of the oldest are left out.",
		small(`Your computer first picks out lines you typed that sound like a preference. Only those go to {planned.name}, in at most {data.REQUESTS} requests that count toward your plan. Lines that look like passwords or keys are left out, but they may include private things.`),
		small(`What comes up in {data.LEAST} or more chats is put together for you. One button keeps it all, and nothing is saved until you press it.`),
		checkbox { checked = state.keeps, label = "Keep learning from new chats in these projects, once a week", msg = "keeps" },
	}
end

local function row_of(row: Row, index: number, result: Result, buttons: { any }?): any
	local from = `{data.plural(row.chats, "chat", "chats")} · {data.ago(row.seen, result.now)}`
	if row.old then
		from = `You have: “{row.old.text}”`
	elseif row.private then
		from = `Private · {data.plural(row.chats, "chat", "chats")}`
	end
	return ui.row {
		key = `{if buttons then "ask" else "found"}-{index}`,
		align = "start",
		shrink = false,
		gap = "small",
		ui.column { grow = true, gap = "none", ui.text { row.text, wrap = true }, small(from), row.problem and small(row.problem, "danger") },
		if buttons
			then ui.row { shrink = false, gap = "small", table.unpack(buttons) }
			else not row.sent and icon_button { icon = "x", size = "small", tooltip = "Leave this out", msg = { drop = index } },
	}
end

local function heading(text: string, detail: string): any
	return ui.row {
		shrink = false,
		align = "center",
		style = { padding = { 6, 0, 0, 0 } },
		ui.text { text, size = "small", tone = "muted", weight = "medium" },
		ui.spacer(),
		ui.text { detail, size = "small", tone = "muted" },
	}
end

local function summary(state: State, result: Result): { any }
	local kept = ended(result.found, "kept") + ended(result.asks, "kept")
	if left(result.found) + left(result.asks) == 0 and kept > 0 then
		return { small(`Kept {data.plural(kept, "memory", "memories")}. Change or forget them any time under the brain in the bar.`) }
	elseif #result.found + #result.asks == 0 then
		return { small(`Nothing came up in {data.LEAST} or more of your {data.plural(result.chats, "chat", "chats")}.`) }
	end
	local rows: { any } = {}
	local asks = left(result.asks)
	for index, row in result.asks do
		if row.ended then
			continue
		end
		if #rows == 0 then
			table.insert(rows, heading(`{data.number(asks)} to decide one by one`, "Private, or not what you have"))
		end
		table.insert(rows, row_of(row, index, result, {
			ui.button { if row.old then "Keep Old" else "Drop", small = true, variant = "ghost", msg = { drop = index, of = "asks" } },
			ui.button { if row.old then "Replace" else "Keep", small = true, variant = "outline", disabled = row.sent, msg = { save = index } },
		}))
	end
	local topics: { string } = {}
	local by: { [string]: { number } } = {}
	for index, row in result.found do
		if row.ended then
			continue
		end
		if not by[row.topic] then
			by[row.topic] = {}
			table.insert(topics, row.topic)
		end
		table.insert(by[row.topic], index)
	end
	table.sort(topics, function(a: string, b: string): boolean
		return if #by[a] == #by[b] then a < b else #by[a] > #by[b]
	end)
	for _, topic in topics do
		local all = by[topic]
		table.insert(rows, heading(data.topic(topic), data.number(#all)))
		-- Each is shown: none may be kept that was not there to read.
		for _, index in all do
			table.insert(rows, row_of(result.found[index], index, result))
		end
	end
	return {
		small(`From {data.plural(result.chats, "chat", "chats")}. Read through these: text you pasted may be among them.`),
		result.partial and small("You have more memories than these could be compared with, so some may not agree with them.", "warning"),
		ui.column { scroll = true, max_height = 420, shrink = false, table.unpack(rows) },
	}
end

return component {
	title = "Learn Year",
	category = "Simple",
	icon = "brain",
	description = "A dialog that learns from a year of the user's chats with Claude Code, Codex and other agents: they say what is off limits, and one button keeps what comes up in several chats.",
	when = "Simple's shell only, always drawn: it shows once sent `learn`, works while it is closed, hears `learn-pause` and `learn-stop`, and tells the shell `learn-myself` for `learn-chats`. The topic `simple/learn` says how it goes.",
	props = {},
	example = {},

	-- What the user typed elsewhere, and a button that sends it to an agent.
	guarded = true,

	-- A weekly look is due as the window comes to the front, not on a timer.
	subscribe = { "app/window", "simple/learn-open" },

	init = function(previous: State?): (State, { any }?)
		held.told = ""
		if not previous then
			local state: State = { open = false, seq = 0, turn = 0, starting = false, waiting = {}, refused = {}, ran = false, all = false, keeps = false }
			return state, tell(state)
		end
		local state = previous
		-- Its chats went with the last launch, or this file's last version.
		local sends = close(state)
		state.open = false
		clear()
		local job = state.job
		local more: { any } = {}
		-- What was being saved may not have been: it can be asked for again.
		for _, list in (if state.result then { state.result.found, state.result.asks } else {}) :: { { Row } } do
			for _, row in list do
				row.sent = nil
			end
		end
		if job and not job.paused then
			more = go(state)
		elseif not job then
			more = week(state)
		end
		for _, send in more do
			table.insert(sends, send)
		end
		return state, tell(state, sends)
	end,

	-- Its chat would wait for nobody.
	leave = function(state: State): { any }
		return close(state)
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		local changed, sends = step(state, msg)
		if not changed then
			return nil, sends
		end
		return changed, tell(state, sends)
	end,

	build = function(_: Props, state: State, app: any): any
		local service = app and app.chat
		local job, result = state.job, state.result
		local planned = quiet.plan(service)
		local watch: any = false
		if state.run then
			local text = quiet.answer(service, state.run)
			watch = text ~= nil and simple_once { id = `answered-{state.run}`, msg = { answered = state.run, text = text or nil } }
		elseif job and not job.paused and not state.starting and (job.step == "merge" or #held.batches > 0) then
			local known: { any } = {}
			for _, one in (job.step == "merge" and app.memories and app.memories.list) or {} do
				table.insert(known, { id = one.id, text = one.text })
			end
			local stuck = quiet.why_not(service)
			if planned then
				watch = simple_once { id = `ask-{state.turn}`, msg = { ask = state.turn, plan = planned, known = known, partial = app.memories ~= nil and (app.memories.count or 0) > #known } }
			elseif stuck then
				watch = simple_once { id = `stuck-{state.seq}-{state.turn}`, msg = { stuck = stuck, turn = state.turn } }
			end
		end
		-- Floats, open or not: the bar would put a gap around it.
		if not state.open then
			return ui.row { float = "top-left", width = 0, shrink = false, watch }
		end
		local title, icon = "Learn from my past chats", "brain"
		local body: { any }, buttons: { any } = {}, {}
		if job and job.paused then
			title = "Paused"
			body = {
				small(if job.paused == "" then "Nothing is lost: it goes on from where it got." else job.paused),
				planned and small(`What is left goes to {planned.name}.`),
			}
			buttons = { { label = "Stop", msg = "learn-stop", variant = "ghost" }, { label = "Continue", msg = { resume = planned }, variant = "primary", disabled = not planned } }
		elseif job then
			local now = news(state)
			title = "Learning from your past chats"
			body = {
				progress { value = now.value, width = 520, label = now.detail },
				small "Keep working: this goes on by itself, and picks up again after you quit.",
			}
			buttons = { { label = "Stop", msg = "learn-stop", variant = "ghost" }, { label = "Pause", msg = "learn-pause", variant = "ghost" }, { label = "Close", msg = "close" } }
		elseif result then
			local found, asks = left(result.found), left(result.asks)
			title = if found + asks > 0 then `Found {data.plural(found + asks, "thing", "things")}` else "Learn from my past chats"
			icon = if found + asks > 0 then "brain" else "circle-check"
			body = summary(state, result)
			if found + asks == 0 then
				buttons = { { label = "Done", msg = "done", variant = "primary" } }
			else
				buttons = { { label = "Discard", msg = "done", variant = "ghost", disabled = saving(result) }, { label = if found > 0 then `Keep {data.number(found)}` else "Keep", msg = "keep", variant = "primary", disabled = found == 0 or saving(result) } }
			end
		else
			body = starting(state, planned)
			local chats = picked()
			local ready = planned ~= nil and chats > 0 and not held.looking
			local save: any = { label = "Save", msg = { settle = planned }, variant = "outline", disabled = not planned or held.looking }
			local learn: any = { label = if chats > 0 then `Learn from {data.plural(chats, "Chat", "Chats")}` else "Learn", msg = { go = planned }, variant = "primary", disabled = not ready }
			buttons = { { label = "Choose Myself", msg = "myself", variant = "ghost" }, { label = "Cancel", msg = "close", variant = "ghost" }, learn }
			if state.weekly then
				table.insert(buttons, 3, save)
			end
		end
		if state.problem then
			table.insert(body, small(state.problem, "warning"))
		end
		return ui.row {
			float = "top-left",
			width = 0,
			shrink = false,
			watch,
			dialog { open = true, dismiss = "close", title = title, icon = icon, width = 560, buttons = buttons, table.unpack(body) },
		}
	end,
}
