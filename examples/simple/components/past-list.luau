-- Earlier Chats: every chat this app kept and the copies others sent, with a
-- box to search them.

local copy_row = use "copy-row"
local past_row = use "past-row"

type Props = { chats: { any }, copies: { any }, copy: string?, query: string }

return component {
	title = "Past List",
	category = "Simple",
	icon = "history",
	description = "The list of earlier chats and received copies, by what is searched for.",
	when = "Simple's shell only: it hears what the rows send, `query` with the text typed, and `history`.",
	props = {
		["chats"] = "what past-row draws, for each chat in order",
		["copies"] = "the copies received",
		["copy"] = "the `id` of the copy shown",
		["query"] = "what is searched for",
	},
	example = { chats = {}, copies = {}, query = "" },

	build = function(props: Props)
		local rows: { any } = {}
		local query = string.lower(props.query)
		local function found(text: string): boolean
			return query == "" or string.find(string.lower(text), query, 1, true) ~= nil
		end
		for _, chat in props.chats do
			if found(`{chat.title} {chat.kind} {chat.reply or ""}`) then
				table.insert(rows, past_row(chat))
			end
		end
		for _, copy in props.copies do
			if found(`{copy.title} {copy.from or ""}`) then
				table.insert(rows, copy_row { copy = copy, selected = copy.id == props.copy })
			end
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.column {
				grow = true,
				scroll = true,
				gap = "none",
				style = { padding = { 6, 10 } },
				#rows == 0 and ui.row {
					justify = "center",
					style = { padding = { 40, 0 } },
					ui.text { if query == "" then "No chats yet" else "No chat matches", tone = "muted" },
				},
				table.unpack(rows),
			},
			ui.row {
				shrink = false,
				style = { padding = { 8, 16, 16, 16 } },
				ui.input { id = "past", class = "past-search", grow = true, focus = true, value = props.query, placeholder = "Search chats", change = "query", keys = { escape = "history" } },
			},
		}
	end,
}
