-- What your agents, their sub-agents and you said to each other over the last
-- day, from Simple's activity bar. `ui.agent_map` lists, filters and replays it
-- in Rust; this only asks for the words and keeps the filters.
--
-- `provider:runs` reads the agents' logs, once the list is on screen and asks
-- (`look`). The words stay out of the state, which is saved to disk.

local empty_state = use "empty-state"

type State = {
	-- The kinds left out, as the user set them.
	hidden: { string },
	-- What `runs` last said is newer; the list asks for it while it is drawn.
	stale: any,
	error: string?,
	-- Counts what the local below was given, so the view draws it.
	told: number,
}

local talk: any = nil

return mod {
	title = "Agent Talk",
	region = "activity",
	tab = { title = "Agent Talk", icon = "messages-square" },
	guarded = true,
	styles = {
		[".agent-talk-note"] = { padding = { 8, 12 } },
	},

	init = function(previous: State?): State
		local was: any = previous or {}
		return {
			hidden = if type(was.hidden) == "table" then was.hidden else {},
			-- Anything new makes the list ask, once it is drawn.
			stale = "first",
			told = 0,
		}
	end,

	update = function(state: State, msg: any): (any, any)
		if type(msg) ~= "table" then
			return nil, nil
		elseif msg.look ~= nil then
			return state, { { to = "provider:runs", msg = { look = true, talk = true } } }
		elseif msg.runs then
			state.error = msg.runs.error
			talk = msg.runs.talk or talk
			state.told += 1
		elseif msg.runs_stale then
			state.stale = msg.runs_stale
		elseif msg.hidden then
			state.hidden = msg.hidden
		elseif msg.error then
			state.error = msg.error
		end
		return state, nil
	end,

	view = function(state: State, app: any, props: any): Element
		-- Only the one the shell shows.
		if not (props and props.shown) then
			return ui.column {}
		elseif not ((app.capabilities or {})["agent-map"] and app.runs) then
			return empty_state { icon = "messages-square", title = "Not in this build", hint = "This build of Simple cannot read your agents' logs." }
		end
		return ui.column {
			grow = true, gap = "none",
			state.error and ui.row { class = "agent-talk-note", shrink = false, ui.text { state.error, size = "small", tone = "danger", wrap = true } },
			ui.agent_map { id = "talk", show = "list", talk = talk, hidden = state.hidden, stale = state.stale },
		}
	end,
}
