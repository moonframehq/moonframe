-- Status-bar toggle for Worktree Workbench: appears only on active worktree
-- chats so a dismissed workbench can always be reopened in one click.

local icon_button = use "icon-button"
local worktree_lookup = use "worktree-workbench-lookup"

local lookup: any = worktree_lookup { data = true }

type State = {
	window: string?,
	windows: { string },
}

return mod<<State>> {
	region = "status-right",
	guarded = true,
	subscribe = { "simple/chats", "simple/stage" },

	init = function()
		return { window = nil, windows = {} }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return nil, nil
		end
		if msg.topic == "simple/chats" then
			local next_window = if type(msg.value) == "table" and type(msg.value.window) == "string"
				then msg.value.window
				else nil
			if next_window == state.window then
				return nil, nil
			end
			state.window = next_window
			return state, nil
		end
		if msg.topic == "simple/stage" and type(msg.value) == "table" and msg.value.by == "worktree-workbench" then
			state.windows = if type(msg.value.windows) == "table" then msg.value.windows else {}
			return state, nil
		end
		if type(msg.toggle) == "string" then
			return state, { { to = "worktree-workbench", msg = { toggle = msg.toggle } } }
		end
		return nil, nil
	end,

	view = function(state, app)
		local target = lookup.resolve(state.window, app.chat, app.projects)
		if not target then
			return ui.row {}
		end
		local open = table.find(state.windows, target.window) ~= nil
		return icon_button {
			icon = "panels-top-left",
			size = "small",
			active = open,
			tooltip = if open then "Hide Worktree Workbench" else "Show Worktree Workbench",
			msg = { toggle = target.window },
		}
	end,
}
