-- Save a preference locally. The VMs plugin alone supplies the real desktops.
local screen = use "machine-screen"

return mod<<any>> {
	tab = { title = "Desktops", icon = "monitor", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { query = "" } end,
	update = function(state, msg)
		if msg.filter then state.query = msg.value
		elseif msg.pick then state.preferred = msg.pick
		elseif msg.save then state.preferred, state.query = state.query, ""
		elseif msg.clear then state.preferred, state.query = nil, "" end
	end,
	view = function(state, app)
		local vm: any = (app :: any).machines
		local rows: { any } = {}
		local selected: string? = nil
		local list = if vm and vm.available ~= false then vm.machines or {} else {}
		for _, machine in list do
			local name = machine.name
			if type(name) ~= "string" or not string.find(string.lower(name), string.lower(state.query), 1, true) then continue end
			if name == state.preferred or (not selected and not state.preferred) then selected = name end
			table.insert(rows, ui.button { name, icon = "monitor", msg = { pick = name },
				variant = if name == state.preferred then "outline" else "ghost" })
		end
		return ui.row { grow = true,
			ui.column { width = 240, padding = "normal", scroll = true,
				ui.text { "Desktops", weight = "semibold", size = "large" },
				ui.input { id = "name", placeholder = "Filter by machine name", value = state.query, change = { filter = true } },
				state.query ~= "" and ui.button { "Set preferred name", msg = { save = true } },
				state.preferred and ui.text { `Preferred · {state.preferred}`, wrap = true },
				(state.preferred or state.query ~= "") and ui.button { "Clear", msg = { clear = true } },
				table.unpack(rows),
			},
			if selected then screen { id = "desktop", name = selected } else ui.column {
				grow = true, padding = "large", align = "center", justify = "center",
				ui.text { if not vm or vm.available == false then "Enable VMs in Plugins to connect."
					elseif #list == 0 then "No desktops available." else "Select a matching desktop.", wrap = true, tone = "muted" },
			},
		}
	end,
}
