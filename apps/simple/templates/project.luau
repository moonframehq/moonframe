-- Let the user choose a repository before the guarded editor opens any file.
local project = use "project-window"

return mod<<any>> {
	tab = { title = "Code", icon = "code", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous) return previous or { folder = "" } end,
	update = function(state, msg)
		if msg.edit then
			state.folder, state.error = msg.value, nil
		elseif msg.change then
			state.path = nil
		elseif msg.open then
			local folder = string.gsub(state.folder, "/+$", "")
			if not string.match(folder, "^/") or string.find(folder .. "/", "/%.%./") then
				state.error = "Enter the full path to a repository."
				return
			end
			state.path, state.error = folder, nil
		end
	end,
	view = function(state)
		if state.path then
			return ui.column { grow = true,
				ui.row { padding = "small", align = "center",
					ui.text { state.path, truncate = true }, ui.spacer(),
					ui.button { "Switch project", msg = { change = true } } },
				project { path = state.path },
			}
		end
		return ui.column { grow = true, justify = "center", align = "center", padding = "large",
			ui.column { max_width = 500, gap = "normal",
				ui.text { "Open a coding project", size = "title", weight = "semibold" },
				ui.text { "Choose a Git repository directly inside ~/code, ~/dev, ~/src, ~/Projects or ~/work. Opening it shows the files, editor and shell.", wrap = true, tone = "muted" },
				ui.input { id = "folder", placeholder = "Absolute repository path", value = state.folder, change = { edit = true }, submit = { open = true } },
				state.error and ui.text { state.error, tone = "danger" },
				ui.button { "Open project", variant = "primary", disabled = state.folder == "", msg = { open = true } },
			},
		}
	end,
}
