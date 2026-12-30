-- One local database per parent and component id. The host saves its Luau
-- state in the workspace store. Use a stable id and seed records only once.
-- Foreign keys store ids. Names and totals are looked up as the view draws.
-- The first text field names a row. Required fields, links and numbers are
-- checked together on Save. Referenced rows must be unlinked before deletion.
--
-- For custom reports and writes use "record-db-store" in the window. To
-- share that data with the same forms, use "record-db-editor" as described
-- in apps/simple/database.md. No SQL, providers, native files or sync.

local record_db_editor = use "record-db-editor"
local editor: any = record_db_editor {}

type Field = {
	key: string,
	label: string?,
	kind: string?,
	options: { string }?,
	ref: string?,
	required: boolean?,
}

type Definition = {
	key: string,
	label: string?,
	fields: { Field },
	rows: { { [string]: any } }?,
}

type Props = { id: string, title: string?, start: string?, tables: { Definition } }

-- A hot reload can start the instance with its old props before the
-- parent supplies a new schema. The host replaces props as a unit.
local mounted: Props? = nil

return component {
	title = "Record Database",
	category = "Simple",
	icon = "database",
	description = "Editable local tables with foreign key pickers, related records, search, sorting and totals.",
	when = "Use for linked collections such as clients, jobs and invoices in one window. Up to 500 rows across 8 tables. Use record-views for a single collection with a board.",
	props = {
		["id"] = "keep this and the parent stable to reopen the same database",
		["title"] = "optional heading",
		["start"] = "table key to show first (defaults to the first table)",
		["tables"] = "ordered { key, label?, fields, rows? }. Each field has key, label?, required? and kind? (text, notes, check, number), options (unique strings) or ref (another table key). First field is required text. Seed rows once, using optional plain string ids and ids for references.",
	},
	usage = [[local database = use "record-database"
return mod {
	view = function()
		return database {
			id = "studio", title = "Print studio", start = "deals",
			tables = {
				{ key = "customers", label = "Customers",
					fields = { { key = "name", label = "Company" }, { key = "city", label = "City" } },
					rows = {
						{ id = "oak", name = "Oak Studio", city = "Paris" },
						{ id = "pine", name = "Pine Books", city = "Lyon" },
					},
				},
				{ key = "deals", label = "Deals",
					fields = {
						{ key = "name", label = "Project" },
						{ key = "customer", label = "Customer", ref = "customers", required = true },
						{ key = "amount", label = "Value (€)", kind = "number", required = true },
						{ key = "stage", label = "Stage", options = { "Estimate", "Won", "Lost" }, required = true },
					},
					rows = {
						{ name = "Menus", customer = "oak", amount = 480, stage = "Won" },
						{ name = "Signage", customer = "oak", amount = 1200, stage = "Estimate" },
						{ name = "Book covers", customer = "pine", amount = 850, stage = "Won" },
					},
				},
			},
		}
	end,
}]],
	example = {
		id = "sample", start = "deals",
		tables = {
			{ key = "customers", label = "Customers", fields = { { key = "name", label = "Company" } },
				rows = { { id = "oak", name = "Oak Studio" } } },
			{ key = "deals", label = "Deals", fields = {
				{ key = "name", label = "Project" }, { key = "customer", label = "Customer", ref = "customers", required = true },
				{ key = "amount", label = "Value (€)", kind = "number" },
			}, rows = { { name = "Menus", customer = "oak", amount = 480 } } },
		},
	},

	init = function(previous: any, props: Props)
		mounted = props
		return editor.init(previous, props)
	end,
	update = editor.update,
	build = function(props: Props, state: any)
		if mounted and mounted.tables ~= props.tables then
			editor.init(state, props)
			mounted = props
		end
		return editor.view(state, props.title)
	end,
}
