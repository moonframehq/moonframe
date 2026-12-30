local bubble = use "chat-message"

return mod<<any>> {
	tab = { title = "Support", icon = "life-buoy", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { selected = 1, tickets = {
			{ title = "Badge reader offline", priority = "Urgent", who = "Nell", request = "The east entrance has been locked since 8 AM.", note = "Call the building manager." },
			{ title = "Display flickers", priority = "Normal", who = "Lou", request = "The projector cuts out when I switch slides.", note = "Test the spare cable." },
			{ title = "New starter kit", priority = "Normal", who = "Kim", request = "We need two keyboards by Friday.", note = "" },
		} }
	end,
	update = function(state, msg)
		local ticket = state.tickets[state.selected]
		if msg.pick then state.selected = msg.pick
		elseif msg.note then state.tickets[msg.note].note = msg.value
		elseif msg.resolve then ticket.closed = not ticket.closed end
	end,
	view = function(state)
		local ticket = state.tickets[state.selected]
		local rows: { any } = {}
		for i, row in state.tickets do
			table.insert(rows, ui.row { align = "center", msg = { pick = i }, padding = "small",
				style = { background = if i == state.selected then "secondary" else "background", radius = 8 },
				ui.text { row.title, weight = "medium" }, ui.spacer(),
				ui.text { if row.closed then "Resolved" else row.priority, tone = if row.closed then "success" elseif row.priority == "Urgent" then "danger" else "muted" },
			})
		end
		return ui.column { padding = "large", grow = true, scroll = true, gap = "normal",
			ui.text { "Service desk · Demo", size = "title", weight = "semibold" },
			ui.column { table.unpack(rows) }, ui.divider(),
			bubble { author = ticket.who, text = ticket.request },
			ui.text { "Private resolution notes", weight = "medium" },
			ui.input { id = `ticket-{state.selected}`, value = ticket.note, multiline = true, change = { note = state.selected } },
			ui.button { if ticket.closed then "Reopen ticket" else "Mark resolved", msg = { resolve = true } },
		}
	end,
}
