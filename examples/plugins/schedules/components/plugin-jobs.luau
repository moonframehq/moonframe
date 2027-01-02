-- The jobs plugins asked for, in Schedules: what each does when, how its last
-- runs went, and pausing or deleting it, or allowing a deleted one again.
-- `provider:jobs` tells only this page, which is the shell's own and `guarded`.

type Run = { due: number, state: string, attempt: number, error: string? }
type Job = {
	-- Its package: two plugins may have one name.
	plugin: string,
	mod: string,
	name: string,
	state: string,
	paused: boolean,
	-- Its plugin is gone, or no longer allowed jobs.
	stopped: boolean,
	next: number?,
	trigger: any,
	runs: { Run },
}

-- One the user deleted.
type Gone = { plugin: string, mod: string, name: string }

type State = {
	jobs: { Job },
	gone: { Gone },
	error: string?,
	open: string?,
	-- The one whose Delete was clicked.
	sure: string?,
	-- Shows more than `FIRST` of them.
	all: boolean?,
	-- Shows those the user deleted, and more than `FIRST` of them.
	deleted: boolean?,
	all_deleted: boolean?,
}

-- Rows drawn until the user asks for all: 200, the most there can be, take a
-- frame's time (`schedules_cost`).
local FIRST = 40

local function note(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

-- Unix seconds in UTC, as Schedules shows times. Howard Hinnant's
-- civil_from_days.
local function stamp(time: number): string
	local z = time // 86400 + 719468
	local era = z // 146097
	local of_era = z - era * 146097
	local year = (of_era - of_era // 1460 + of_era // 36524 - of_era // 146096) // 365
	local of_year = of_era - (365 * year + year // 4 - year // 100)
	local shifted = (5 * of_year + 2) // 153
	local month = shifted + (if shifted < 10 then 3 else -9)
	local day = of_year - (153 * shifted + 2) // 5 + 1
	local full = year + era * 400 + (if month <= 2 then 1 else 0)
	local minutes = time % 86400 // 60
	return string.format("%04d-%02d-%02d  %02d:%02d UTC", full, month, day, minutes // 60, minutes % 60)
end

local UNITS = { { 86400, "day" }, { 3600, "hour" }, { 60, "minute" }, { 1, "second" } }

local function when(trigger: any): string
	if trigger.kind == "calendar" then
		local days = if type(trigger.days) == "table" then table.concat(trigger.days, ", ") else "Daily"
		return `{days} at {trigger.time} · {trigger.zone}`
	elseif trigger.kind == "every" then
		for _, unit in UNITS do
			local size, name = unit[1] :: number, unit[2] :: string
			if trigger.seconds % size == 0 then
				local count = trigger.seconds // size
				return if count == 1 then `Every {name}` else `Every {count} {name}s`
			end
		end
	end
	return "Once"
end

-- `packages/github.com/ada/weather` is Weather's package: its folder's name is
-- what the Plugins window shows.
local function called(job: Gone): string
	return string.match(job.plugin, "([^/]+)/*$") or job.plugin
end

local function key(job: Job): string
	return `{job.plugin}/{job.mod}/{job.name}`
end

-- A job for one time is `done` as its run begins: while that run is under way
-- or to be tried again, there is something to pause.
local function live(job: Job): boolean
	if job.state == "active" then
		return true
	end
	local last = job.runs[1]
	return last ~= nil and (last.state == "running" or last.state == "waiting")
end

local function standing(job: Job): string
	if job.stopped then
		return "Stopped · its plugin is off, or may not have jobs"
	elseif job.paused then
		return "Paused"
	end
	-- Its next time waits for the run before it to end.
	local last = job.runs[1]
	if last and last.state == "waiting" then
		return "The last run failed · tried again soon"
	elseif last and last.state == "running" then
		return "Running"
	elseif job.next then
		return `Next · {stamp(job.next)}`
	end
	return "Done"
end

-- One the user deleted: its plugin may not bring it back, only they may.
local function deleted(job: Gone): Element
	return ui.row {
		class = "plugin-job",
		shrink = false,
		align = "center",
		ui.icon { name = "trash-2", tone = "muted" },
		ui.column {
			grow = true,
			gap = "small",
			ui.text { `{called(job)} · {job.name}`, truncate = true, tone = "muted" },
			note("Deleted · the plugin can't bring it back"),
		},
		ui.button { "Allow again", small = true, variant = "outline", msg = { allow = { plugin = job.plugin, mod = job.mod, name = job.name } } },
	}
end

local OUTCOMES: { [string]: string } = {
	done = "done",
	failed = "given up",
	running = "running",
	waiting = "tried again later",
}

local function detail(job: Job, sure: boolean): Element
	local named = { plugin = job.plugin, mod = job.mod, name = job.name }
	local rows: { Element } = {}
	for _, run in job.runs do
		local tries = if run.attempt > 1 then ` · attempt {run.attempt}` else ""
		local why = if run.error and run.error ~= "" then ` · {run.error}` else ""
		table.insert(rows, note(`{stamp(run.due)}   ·   {OUTCOMES[run.state] or run.state}{tries}{why}`))
	end
	return ui.column {
		class = "plugin-job-detail",
		shrink = false,
		ui.row { align = "center", ui.icon "clock", ui.text { when(job.trigger), size = "small", wrap = true } },
		note(`Sends the plugin {called(job)} a message. It starts no agent.`),
		note(`Installed at {job.plugin}`),
		ui.row {
			live(job) and not job.paused and ui.button { "Pause", small = true, variant = "outline", msg = { pause = named } },
			job.paused and ui.button { "Resume", small = true, variant = "outline", msg = { resume = named } },
			if sure
				then ui.button { "Delete this job", small = true, variant = "danger", msg = { delete = named } }
				else ui.button { "Delete", small = true, variant = "outline", msg = { sure = key(job) } },
		},
		ui.divider(),
		ui.text { if #rows == 0 then "No runs yet" else "Recent runs", weight = "semibold", size = "small" },
		table.unpack(rows),
	}
end

local function row(job: Job, open: boolean): Element
	local active = live(job) and not job.paused and not job.stopped
	return ui.row {
		class = "plugin-job",
		shrink = false,
		align = "center",
		selected = open,
		msg = { open = key(job) },
		ui.icon { name = if active then "puzzle" else "circle-pause" },
		ui.column {
			grow = true,
			gap = "small",
			ui.text { `{called(job)} · {job.name}`, truncate = true, weight = "semibold" },
			note(standing(job)),
		},
		ui.icon { name = if open then "chevron-up" else "chevron-down" },
	}
end

return component {
	title = "Plugin Jobs",
	category = "Simple",
	icon = "puzzle",
	description = "The jobs plugins asked for, with their runs, to pause or delete.",
	when = "Simple's Schedules page only.",
	props = {},
	example = {},
	-- Only the provider tells it anything, not even the page it is on: a
	-- component someone changed may be drawn there.
	guarded = "alone",
	styles = {
		[".plugin-job-detail"] = { background = "list-hover", padding = 14, radius = 10, gap = 10 },
		[".plugin-job"] = { padding = 10, gap = 12, radius = 8 },
		[".plugin-job:hover"] = { background = "list-hover" },
		[".plugin-job:selected"] = { background = "accent/12" },
	},

	init = function()
		return { jobs = {}, gone = {} }, { send "provider:jobs" { show = true } }
	end,

	update = function(state: State, msg: any)
		if type(msg) ~= "table" then
			return
		elseif msg.plugin_jobs then
			state.jobs = msg.plugin_jobs.jobs or {}
			state.error = msg.plugin_jobs.error
			-- With any, they come in the next message.
			if (msg.plugin_jobs.deleted or 0) == 0 then
				state.gone = {}
			end
		elseif msg.deleted_jobs then
			state.gone = msg.deleted_jobs
		elseif msg.open then
			state.open = if state.open == msg.open then nil else msg.open
			state.sure = nil
		elseif msg.all then
			state.all = true
		elseif msg.deleted then
			state.deleted = not state.deleted
			state.all_deleted = nil
		elseif msg.all_deleted then
			state.all_deleted = true
		elseif msg.sure then
			state.sure = msg.sure
		elseif msg.pause or msg.resume or msg.delete or msg.allow then
			state.sure = nil
			return state, { { to = "provider:jobs", msg = msg } }
		end
		return state
	end,

	build = function(_props: any, state: State)
		if #state.jobs == 0 and #state.gone == 0 and not state.error then
			return ui.row {}
		end
		local rows: { Element } = {}
		local gone = state.gone
		for n, job in state.jobs do
			if n > FIRST and not state.all then
				table.insert(rows, ui.button { `Show all {#state.jobs} jobs`, variant = "ghost", msg = { all = true } })
				break
			end
			local open = state.open == key(job)
			table.insert(rows, row(job, open))
			if open then
				table.insert(rows, detail(job, state.sure == key(job)))
			end
		end
		if #gone > 0 then
			local label = `{#gone} deleted {if #gone == 1 then "job" else "jobs"}`
			table.insert(rows, ui.row {
				shrink = false,
				ui.button { if state.deleted then `Hide {label}` else `Show {label}`, small = true, variant = "ghost", msg = { deleted = true } },
			})
			for n, job in if state.deleted then gone else {} do
				if n > FIRST and not state.all_deleted then
					table.insert(rows, ui.button { `Show all {label}`, variant = "ghost", msg = { all_deleted = true } })
					break
				end
				table.insert(rows, deleted(job))
			end
		end
		return ui.column {
			shrink = false,
			gap = "normal",
			ui.text { "From your plugins", weight = "semibold" },
			state.error and note(state.error, "danger"),
			table.unpack(rows),
		}
	end,
}
