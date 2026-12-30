local prose = use "prose-editor"
local stats = use "writing-stats"
local search = use "search-field"

return mod<<any>> {
	tab = { title = "Notebook", icon = "book-open", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { selected = 1, query = "", pages = {
			"# Field notes\n\nThe morning ferry cuts a clean triangle through the fog.\n\nSee also: The tide table.",
			"# The tide table\n\nA chapter about the people who work while the harbor sleeps.",
		} }
	end,
	update = function(state, msg)
		if msg.new then
			table.insert(state.pages, "")
			state.selected, state.query = #state.pages, ""
		elseif msg.msg == "query" then state.query = msg.value
		elseif msg.page then state.selected = msg.page
		elseif msg.edit then state.pages[msg.edit] = msg.value
		elseif msg.show then state.show = msg.show
		elseif msg.focus then state.focus = not state.focus end
	end,
	view = function(state)
		local rows: { any } = {}
		for i, page in state.pages do
			if not string.find(string.lower(page), string.lower(state.query), 1, true) then continue end
			local title = string.match(page, "[^#%s][^\n]*") or "Untitled"
			table.insert(rows, ui.button { title, variant = if i == state.selected then "outline" else "ghost", msg = { page = i } })
		end
		local text = state.pages[state.selected]
		return ui.row { grow = true, padding = "normal",
			not state.focus and ui.column { width = 180, scroll = true, gap = "small",
				ui.text { "Demo notebook", weight = "semibold" },
				search { id = "search", value = state.query, change = "query", placeholder = "Find a note" },
				ui.button { "New note", icon = "plus", msg = { new = true } },
				table.unpack(rows),
			},
			ui.column { grow = true,
				prose { id = `note-{state.selected}`, value = text, change = { edit = state.selected },
					typewriter = state.focus, dim = if state.focus then "paragraph" else nil },
				ui.row { align = "center",
					stats { text = text, show = state.show, msg = { stats = true } },
					ui.spacer(), ui.button { if state.focus then "Show library" else "Focus", msg = { focus = true } },
				},
			},
		}
	end,
}
