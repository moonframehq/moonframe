-- Each tab opens a separate local collection. Inside Deals, switching
-- between table, board and list keeps the same records and selection.
local workspace = use "app-workspace"
local records = use "record-views"

local function deals()
	return records {
		id = "deals", title = "Sample deals", group_by = "stage", view = "board",
		fields = {
			{ key = "company", label = "Company" },
			{ key = "stage", label = "Stage", options = { "Inquiry", "Proposal", "Won" } },
			{ key = "amount", label = "Value ($)", kind = "number" },
			{ key = "next", label = "Next step", kind = "notes" },
		},
		rows = {
			{ id = "finch", company = "Finch Coffee", stage = "Inquiry", amount = 1850, next = "Book a tasting" },
			{ id = "willow", company = "Willow Books", stage = "Proposal", amount = 3200, next = "Send revised cover" },
			{ id = "oak", company = "Oak Studio", stage = "Won", amount = 850, next = "Schedule delivery" },
			{ id = "sail", company = "Sail Press", stage = "Proposal", amount = 1200, next = "Confirm print run" },
		},
	}
end

local function costs()
	return records {
		id = "costs", title = "Sample expenses",
		fields = {
			{ key = "item", label = "Expense" },
			{ key = "amount", label = "Cost ($)", kind = "number" },
			{ key = "paid", label = "Paid", kind = "check" },
		},
		rows = {
			{ id = "proofs", item = "Print proofs", amount = 120, paid = true },
			{ id = "delivery", item = "Delivery", amount = 45, paid = false },
		},
	}
end

return mod {
	tab = { title = "Studio", icon = "briefcase", props = { chat = "left", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { layout = {} }
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.workspace then
			state.layout[msg.workspace] = msg
		end
	end,
	view = function(state)
		return workspace {
			id = "studio", state = state.layout,
			theme = { bar = { background = "sidebar", padding = 6 } },
			root = { id = "books", tabs = {
				{ id = "pipeline", title = "Deals", view = deals },
				{ id = "expenses", title = "Expenses", view = costs },
			} },
		}
	end,
}
