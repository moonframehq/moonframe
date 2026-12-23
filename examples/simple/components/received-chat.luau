-- What was said in a chat someone sent, to read. Its words are theirs: no
-- agent of the user's has seen them, and none runs here.

local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"

type Props = { copy: any, link: any }

return component {
	title = "Received Chat",
	category = "Simple",
	icon = "inbox",
	description = "The conversation of a chat someone sent, read only, under who it says it is from.",
	when = "Simple's shell only.",
	props = {
		["copy"] = "one of `app.chat.copies`; its `messages` come once it is shown",
		["link"] = "sent with `url` when a link in an answer is clicked",
	},
	styles = {
		[".received-from"] = { background = "secondary", radius = 10, padding = { 8, 12 } },
		[".received-words"] = { padding = { 16, 20 }, gap = 14 },
	},
	example = {
		copy = { id = "a", title = "Three days in Lisbon", from = "Ana", messages = { { who = "user", text = "Plan three days in Lisbon" }, { who = "agent", text = "Start in **Alfama**." } } },
	},

	build = function(props: Props)
		local copy = props.copy or {}
		local rows: { any } = {}
		for index, message in copy.messages or {} do
			local text = message.text
			if message.picture then
				text = if text == "" then "*A picture*" else `*A picture:* {text}`
			end
			if message.who == "user" then
				table.insert(rows, chat_prompt { key = `said-{index}`, text = text, guest = message.name })
			else
				table.insert(rows, ui.column { key = `said-{index}`, chat_markdown { text = text, link = props.link } })
			end
		end
		local earlier = copy.earlier or 0
		return ui.column {
			grow = true,
			gap = "none",
			ui.column {
				key = `received-{copy.id or ""}`,
				class = "received-words",
				grow = true,
				scroll = true,
				ui.row {
					class = "received-from",
					shrink = false,
					gap = "small",
					align = "start",
					ui.icon { name = "inbox", size = "small", tone = "muted" },
					ui.column {
						grow = true,
						ui.text {
							`{if copy.from then `A copy that says it is from {copy.from}` else "A copy someone sent"}. It is yours to read and use; nothing goes back to them.`,
							size = "small",
							tone = "muted",
							wrap = true,
						},
					},
				},
				earlier > 0 and ui.text { `{earlier} earlier messages are not shown`, size = "small", tone = "muted" },
				table.unpack(rows),
			},
		}
	end,
}
