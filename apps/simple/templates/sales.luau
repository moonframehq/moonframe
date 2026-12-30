local records = use "record-views"
local workspace = use "app-workspace"

local function deals()
	return records {
		id = "deals", title = "Demo deals", view = "board", group_by = "stage",
		fields = {
			{ key = "name", label = "Account" },
			{ key = "stage", label = "Stage", options = { "Discovery", "Proposal", "Won" } },
			{ key = "amount", label = "Value ($)", kind = "number" },
			{ key = "next", label = "Next step", kind = "notes" },
		},
		rows = {
			{ id = "ark", name = "Ark Coffee", stage = "Proposal", amount = 4200, next = "Send two packaging options." },
			{ id = "mist", name = "Mist Gallery", stage = "Discovery", amount = 2100, next = "Walk through the space." },
			{ id = "fern", name = "Fern Books", stage = "Won", amount = 980, next = "Share the print proof." },
		},
	}
end

local function contacts()
	return records {
		id = "contacts", title = "Demo contacts", view = "list",
		fields = { { key = "name" }, { key = "company" }, { key = "role" } },
		rows = {
			{ id = "lena", name = "Lena Park", company = "Ark Coffee", role = "Buyer" },
			{ id = "tess", name = "Tess Reed", company = "Mist Gallery", role = "Curator" },
		},
	}
end

return mod<<any>> {
	tab = { title = "Pipeline", icon = "briefcase", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { layout = {} } end,
	update = function(state, msg)
		if msg.workspace then state.layout[msg.workspace] = msg end
	end,
	view = function(state)
		return workspace {
			id = "crm", state = state.layout,
			root = { id = "sales", tabs = {
				{ id = "deals", title = "Pipeline", view = deals },
				{ id = "contacts", title = "Contacts", view = contacts },
			} },
		}
	end,
}
