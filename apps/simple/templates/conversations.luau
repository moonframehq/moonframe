local bubble = use "chat-message"
local segmented = use "segmented"

return mod<<any>> {
	tab = { title = "Conversations", icon = "messages-square", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { room = "studio", drafts = {}, rooms = {
			["studio"] = { { author = "Lena", text = "Which cover should go to print?" }, { author = "Sol", text = "The navy one has better contrast." } },
			["Lena"] = { { author = "Lena", text = "Can you bring the samples to lunch?" } },
			["Assistant"] = { { author = "Demo assistant", text = "Type a few lines and I’ll count the words locally." } },
		} }
	end,
	update = function(state, msg)
		if msg.select then state.room = msg.select
		elseif msg.draft then state.drafts[msg.draft] = msg.value
		elseif msg.post then
			local text = state.drafts[state.room] or ""
			if not string.find(text, "%S") then return end
			local messages = state.rooms[state.room]
			table.insert(messages, { text = text, mine = true })
			state.drafts[state.room] = ""
			if state.room == "Assistant" then
				local _, count = string.gsub(text, "%S+", "")
				table.insert(messages, { author = "Demo assistant", text = `Word count · {count}` })
			end
		end
	end,
	view = function(state)
		local rows: { any } = {}
		for _, line in state.rooms[state.room] do
			table.insert(rows, bubble { from = if line.mine then "user" else "assistant", author = line.author, text = line.text })
		end
		return ui.column { grow = true, padding = "normal", gap = "normal",
			ui.text { "Demo conversations · Posts stay here", tone = "muted" },
			segmented { selected = state.room, options = { { label = "#studio", id = "studio" }, { label = "Lena" }, { label = "Assistant" } } },
			ui.column { key = state.room, grow = true, scroll = true, follow = true, gap = "large", table.unpack(rows) },
			ui.row { align = "center",
				ui.input { id = "draft-" .. state.room, grow = true, value = state.drafts[state.room] or "",
					placeholder = "Write a message", change = { draft = state.room }, submit = { post = true } },
				ui.button { "Post locally", msg = { post = true } },
			},
		}
	end,
}
