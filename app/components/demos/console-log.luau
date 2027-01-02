-- A console of made-up events. A click picks a line; "New event" adds one at
-- the bottom, "Board" shows each thing once, "Side" the narrow look.
local console_board = use "console-board"
local console_format = use "console-format"
local console_log = use "console-log"
local console_problem = use "console-problem"
local console_problems = use "console-problems"
local segmented = use "segmented"
local format: any = console_format {}

local NOW = 1782937080
local NEXT = {
	{ state = "ok", source = "github", title = "shop main", text = "CI passed in 11m 12s · Publish to one window" },
	{ state = "fire", source = "grafana", title = "CPU busy", text = "build-2 99%" },
	{ state = "ok", source = "grafana", title = "CPU busy", text = "build-2 back to normal" },
	{ state = "fail", source = "github", title = "docs main", text = "Links failed in 48s · 2 dead links" },
}

type State = { look: string, lines: { any }, added: number, at: any, open: boolean }

local function problems(state: State): { any }
	local found: { any } = {}
	for _, one in format.things(state.lines) do
		if format.bad(one.state) then
			table.insert(found, { id = one.id, state = one.state, title = one.title, text = one.text, since = one.at, past = { { at = one.at, state = one.state, text = one.text } } })
		end
	end
	return found
end

return mod<<State>> {
	init = function(previous: any)
		return previous or {
			look = "log",
			added = 0,
			at = nil,
			open = false,
			lines = {
				{ id = 3, at = NOW - 60, source = "github", state = "run", title = "shop main", text = "CI started · Publish to one window" },
				{ id = 2, at = NOW - 360, source = "github", state = "fail", title = "shop #214", text = "CI failed in 4m 02s · test-linux, clippy" },
				{ id = 1, at = NOW - 16440, source = "grafana", state = "fire", title = "Disk used", text = "build-1 95% · build-2 91%", times = 6 },
				{ id = 0, at = NOW - 57600, source = "github", state = "ok", title = "shop main", text = "CI passed in 11m 40s", times = 4 },
			},
		}
	end,

	update = function(state, msg)
		if msg == "add" then
			local new: any = table.clone(NEXT[state.added % #NEXT + 1])
			state.added += 1
			new.id = 3 + state.added
			new.at = NOW + 60 * state.added
			table.insert(state.lines, 1, new)
		elseif msg == "back" then
			state.open = false
		elseif type(msg) == "table" and msg.look then
			state.look, state.open = msg.look, false
		elseif type(msg) == "table" and msg.pick then
			state.at = msg.pick
		elseif type(msg) == "table" and msg.open then
			state.at, state.open = msg.open, true
		end
		return state
	end,

	view = function(state)
		local now = NOW + 60 * state.added
		local wrong = problems(state)
		local opened: any = nil
		for _, one in wrong do
			opened = if state.open and one.id == state.at then one else opened
		end
		local body: any
		if opened then
			body = console_problem { problem = opened, now = now, actions = { { "esc", "back", "back" } } }
		elseif state.look == "board" then
			body = console_board { things = format.things(state.lines) }
		else
			body = console_log { lines = state.lines, follow = true, today = 20635, event = "pick", selected = state.at, narrow = state.look == "side" }
		end
		return ui.column {
			grow = true,
			gap = "normal",
			ui.row {
				gap = "small",
				segmented { small = true, options = { { id = "log", label = "Log" }, { id = "board", label = "Board" }, { id = "side", label = "Side" } }, selected = state.look, event = "look" },
				ui.button { "New event", small = true, variant = "outline", msg = "add" },
			},
			ui.column {
				height = 300,
				width = if state.look == "side" then 320 else nil,
				gap = "none",
				border = true,
				body,
				console_problems { problems = wrong, now = now, event = "open", selected = state.at, look = if state.look == "side" then "pairs" else nil },
			},
		}
	end,
}
