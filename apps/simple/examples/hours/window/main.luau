-- Both tabs use the same saved records. Only build a report while it is visible.
local workspace = use "app-workspace"
local dashboard = use "data-dashboard"
local editor: any = use "record-db-editor" {}
local store: any = use "record-db-store" {}

local book = {
	start = "logs",
	tables = {
		{ key = "projects", label = "Projects", fields = {
			{ key = "name", label = "Project" },
			{ key = "client", label = "Client", required = true },
		}, rows = {
			{ id = "pack", name = "Packaging", client = "Finch Coffee" },
			{ id = "menu", name = "Summer menu", client = "Finch Coffee" },
			{ id = "book", name = "Field guide", client = "Willow Books" },
		} },
		{ key = "logs", label = "Time entries", fields = {
			{ key = "work", label = "Work" },
			{ key = "project", label = "Project", ref = "projects", required = true },
			{ key = "hours", label = "Hours", kind = "number", required = true },
		}, rows = {
			{ id = "rough", work = "Sketches", project = "pack", hours = 3 },
			{ id = "ink", work = "Illustrations", project = "book", hours = 7 },
			{ id = "layout", work = "Layout", project = "menu", hours = 2 },
			{ id = "proof", work = "Proofs", project = "book", hours = 1 },
		} },
	},
}

local function report(data: any): Element
	if data.fault then return editor.view(data) end
	local result, err = store.query(data.db, { from = "logs", join = { "project" } })
	if not result then return ui.text { err, tone = "danger" } end
	local rows = {}
	for _, row in result.rows do
		table.insert(rows, {
			Client = row["project.client"], Project = row["project.name"],
			Work = row.work, Hours = row.hours,
		})
	end
	return dashboard {
		id = "summary", title = "Hours by client", source = "Sample timesheet",
		rows = rows, fields = { "Client", "Project", "Work", "Hours" },
		group_by = "Client", split_by = "Project", measure = "Hours", aggregate = "sum",
	}
end

return mod<<any>> {
	tab = { title = "Timesheet", icon = "clock", props = { chat = "left", width = 340 } },
	agents = true,
	init = function(previous: any)
		return { layout = previous and previous.layout or {}, data = editor.init(previous and previous.data, book) }
	end,
	update = function(state: any, msg: any)
		if type(msg) == "table" and msg.workspace then
			state.layout[msg.workspace] = msg
			return
		end
		state.data = editor.update(state.data, msg)
	end,
	view = function(state: any)
		return workspace {
			id = "time", state = state.layout,
			root = { id = "pages", tabs = {
				{ id = "entries", title = "Timesheet", view = function()
					return editor.view(state.data, "Sample timesheet")
				end },
				{ id = "report", title = "Report", view = function()
					return report(state.data)
				end },
			} },
		}
	end,
}
