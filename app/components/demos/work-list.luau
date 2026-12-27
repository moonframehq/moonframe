-- Invoices to act on: the counts filter them, a row opens as a decision, and
-- picking an answer moves it on. `c` shows a line each.
local work_list = use "work-list"

local STAGES = {
	{ id = "you", title = "Needs you", tone = "accent" },
	{ id = "late", title = "Late", tone = "danger", filter = true },
	{ id = "planned", title = "Scheduled" },
	{ id = "paid", title = "Paid", tone = "success" },
}

local ITEMS: { any } = {
	{
		id = "power",
		ref = "€412",
		title = "Harbour Power, November",
		why = "Matches the contract, due Friday",
		tone = "success",
		act = "Pay",
		age = "3h",
		meta = "Electricity",
		state = "Ready to pay",
		steps = { "Received", "Checked", "Approved", "Pay", "Filed" },
		at = 4,
		ask = "Pay €412.00 on Friday?",
		know = { "The price per unit is the one in your contract.", "It is €64 more than October: you used more, and nothing else changed." },
		choices = {
			{ id = "planned", title = "Pay on the due date", text = "You can stop it until then.", best = true, act = "Schedule" },
			{ id = "paid", title = "Pay now", text = "There is no discount for it.", act = "Pay Now" },
		},
		checks_title = "Checked",
		checks = { { name = "Same bank account", state = "passed" }, { name = "Same price", state = "passed" }, { name = "Not paid before", state = "passed" } },
		facts = { { label = "Due", value = "Friday 1 January" }, { label = "Last three", value = "€348, €331, €340" } },
	},
	{ id = "studio", ref = "€1,980", title = "Studio Nord, website", why = "€480 more than the quote", tone = "accent", act = "Look", age = "1d", ask = "Accept the higher price?", choices = { { id = "planned", title = "Accept it", act = "Accept" } } },
	{ id = "phone", ref = "€96", title = "Northwind Phone, October", why = "Due 12 days ago, second reminder", also = "late", tone = "danger", act = "Pay", more = 1, age = "12d", ask = "Pay both months?", choices = { { id = "paid", title = "Pay October and November", act = "Pay", best = true } } },
	{ id = "rent", ref = "€1,200", title = "Office rent, January", why = "Leaves on 2 January", stage = "planned", age = "3d" },
	{ id = "cleaning", ref = "€75", title = "Green Cleaning", why = "Leaves on 5 January", stage = "planned", age = "4d" },
}

type State = { answers: { [string]: string } }

return mod<<State>> {
	init = function(previous)
		return previous or { answers = {} }
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.choose then
			state.answers[msg.item] = msg.choose
		end
		return state
	end,

	view = function(state)
		local items: { any } = {}
		for _, item in ITEMS do
			local row = table.clone(item)
			local answer = state.answers[item.id]
			row.stage = answer or item.stage or "you"
			if answer then
				row.act, row.tone, row.also, row.choices, row.ask = nil, nil, nil, nil, nil
				row.why = if answer == "paid" then "Paid today" else "Leaves on Friday"
				row.state = row.why
			end
			table.insert(items, row)
		end
		return ui.column {
			grow = true,
			height = 560,
			work_list { id = "demo", title = "Invoices", note = "From your mail", words = { one = "invoice" }, stages = STAGES, items = items },
		}
	end,
}
