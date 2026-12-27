-- Sheprd's virtual machines, as an app of Simple's activity bar: a list of
-- them, each with a live thumbnail at one frame a second, and the one picked
-- large beside it, at the full rate, where the user takes control of it,
-- starts it or suspends it. Nothing here creates or deletes a machine.

local machine_screen = use "machine-screen"
local icon_button = use "icon-button"

type State = { picked: string? }

local function machines_of(app: any): { any }
	local published = app.machines
	return if type(published) == "table" and type(published.machines) == "table" then published.machines else {}
end

local function row(machine: any, picked: boolean): any
	local running = machine.state == "running"
	return ui.column {
		class = "vms-row",
		selected = picked,
		shrink = false,
		gap = "small",
		msg = { pick = machine.name },
		ui.column {
			class = "vms-thumb",
			selected = picked,
			height = 96,
			shrink = false,
			if running
				then ui.machine { class = "vms-picture", name = machine.name, fps = 1, grow = true }
				else ui.column { grow = true, align = "center", justify = "center", ui.icon { name = "power", tone = "muted" } },
		},
		ui.row {
			gap = "small",
			align = "center",
			shrink = false,
			ui.row { class = if running then "vms-dot vms-dot-live" else "vms-dot" },
			ui.text { machine.name, size = "small", weight = "medium", truncate = true },
		},
		ui.text {
			if machine.reserved then `{machine.state} · {machine.reservation}` else machine.state,
			size = "small",
			tone = "muted",
			truncate = true,
		},
	}
end

return mod<<State>> {
	region = "activity",
	tab = { title = "VMs", icon = "monitor" },

	styles = {
		[".vms-list"] = { padding = 10, gap = 6, border = "right", border_color = "border" },
		[".vms-row"] = { padding = 6, radius = 10 },
		[".vms-row:hover"] = { background = "list-hover" },
		[".vms-row:selected"] = { background = "accent/15" },
		[".vms-thumb"] = { radius = 6, padding = 2, border = "all", border_color = "border" },
		[".vms-picture"] = { background = "background" },
		[".vms-thumb:selected"] = { border_color = "accent" },
		[".vms-dot"] = { width = 7, height = 7, radius = 999, background = "muted-foreground" },
		[".vms-dot-live"] = { background = "danger" },
		[".vms-empty"] = { padding = 24, gap = 8 },
	},

	init = function(previous: State?): State
		return previous or {}
	end,

	update = function(state: State, msg: any): State?
		if type(msg) == "table" and type(msg.pick) == "string" then
			state.picked = msg.pick
		end
		return state
	end,

	view = function(state: State, app: any)
		local published = app.machines
		local machines = machines_of(app)
		if type(published) ~= "table" or published.available == false or #machines == 0 then
			return ui.column {
				class = "vms-empty",
				grow = true,
				align = "center",
				justify = "center",
				ui.icon { name = "monitor", size = "large", tone = "muted" },
				ui.text { "No virtual machines", weight = "semibold" },
				ui.text {
					if type(published) == "table" and published.reason then published.reason
						else "Make one in Sheprd's Settings, or ask a chat to try something in a fresh one.",
					size = "small",
					tone = "muted",
					wrap = true,
				},
			}
		end
		local picked, index = machines[1], 1
		for i, machine in machines do
			if machine.name == state.picked then
				picked, index = machine, i
			end
		end
		local rows: { any } = {}
		for _, machine in machines do
			table.insert(rows, row(machine, machine.name == picked.name))
		end
		return ui.row {
			grow = true,
			gap = "none",
			ui.column {
				class = "vms-list",
				width = 220,
				shrink = false,
				scroll = true,
				ui.row {
					shrink = false,
					align = "center",
					ui.text { "VMs", weight = "semibold" },
					ui.spacer(),
					icon_button { icon = "rotate-cw", size = "small", tooltip = "Refresh", to = "provider:machines", msg = "refresh" },
				},
				published.slots and ui.text { published.slots, size = "small", tone = "muted", truncate = true },
				table.unpack(rows),
			},
			-- An instance id is letters, digits, `-` and `_`: a machine's name
			-- may have dots, so it is the name made safe, with its place.
			machine_screen { id = `picked-{index}-{string.sub(string.gsub(picked.name, "[^%w_%-]", "-"), 1, 48)}`, name = picked.name },
		}
	end,
}
