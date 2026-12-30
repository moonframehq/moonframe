-- The console reads only this scratch buffer. Nothing is executed.
-- For live shells in a trusted window, replace the consoles group with
-- { id = "shells", view = function() return use "terminal-workspace" { id = "work" } end }.
local workspace = use "app-workspace"
local code = use "code-view"
local editor = use "prose-editor"

local function command(state: any, name: string)
	local input = state.commands[name] or ""
	if input == "" then return end
	local reply = "Try cat, wc or clear"
	if input == "cat" then reply = state.text
	elseif input == "wc" then
		local _, lines = string.gsub(state.text, "\n", "")
		reply = `{lines + 1} lines · {#state.text} bytes`
	end
	state.output[name] = if input == "clear" then "" else `$ {input}\n{reply}`
	state.commands[name] = ""
end

local function console(state: any, name: string)
	return ui.column { grow = true, padding = "small",
		code { text = state.output[name] or "Local commands · cat / wc / clear", height = 70 },
		ui.input { id = name, placeholder = "Enter a local command", value = state.commands[name] or "",
			change = { command = name }, submit = { run = name } },
	}
end

return mod<<any>> {
	tab = { title = "Workbench", icon = "panels-top-left", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { layout = {}, text = "local name = 'Studio'\nprint(name)", commands = {}, output = {}, notes = "Check the greeting before release." }
	end,
	update = function(state, msg)
		if msg.workspace then state.layout[msg.workspace] = msg
		elseif msg.command then state.commands[msg.command] = msg.value
		elseif msg.run then command(state, msg.run)
		elseif msg.edit then state.text = msg.value
		elseif msg.notes then state.notes = msg.value
		elseif msg.split then state.split = not state.split end
	end,
	view = function(state)
		return ui.column { grow = true, gap = "none",
			ui.row { padding = "small", align = "center", ui.text { "Demo workbench · In-memory console", tone = "muted" }, ui.spacer(),
				ui.button { if state.split then "Hide split" else "Split console", small = true, msg = { split = true } } },
			workspace { id = "work", state = state.layout, root = { id = "desk", column = {
				{ id = "documents", min = 100, tabs = {
					{ id = "source", title = "main.luau", view = function()
						return editor { id = "text", mono = true, markdown = false, value = state.text, change = { edit = true } }
					end },
					{ id = "preview", title = "Preview", view = function() return code { text = state.text, path = "main.luau" } end },
					{ id = "brief", title = "Agent handoff", view = function()
						return editor { id = "notes", value = state.notes, change = { notes = true } }
					end },
				} },
				{ id = "consoles", size = 150, min = 125, row = {
					{ id = "first", view = function() return console(state, "first") end },
					{ id = "second", visible = state.split == true, view = function() return console(state, "second") end },
				} },
			} } },
		}
	end,
}
