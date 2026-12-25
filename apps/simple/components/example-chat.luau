-- What was said in one of the chats Simple ships, to read beside its window.
-- No agent runs here and nothing in it changes: what the user asks for from
-- it starts a chat of their own.

local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"
local example_field = use "example-field"

type Props = { example: any, link: any }

local LINK = "%[([^%]]+)%]%((https?://[^%)]+)%)"

-- An answer as it reads, with each paragraph of nothing but links as a row
-- of buttons. A link among words stays one.
local function answer(text: string, link: any): { any }
	local parts: { any }, words: { string } = {}, {}
	local function flush()
		if #words > 0 then
			table.insert(parts, chat_markdown { text = table.concat(words, "\n\n"), link = link })
			words = {}
		end
	end
	for _, paragraph in string.split(text, "\n\n") do
		local rest, links = string.gsub(paragraph, LINK, "")
		if links > 0 and not string.find(rest, "%S") then
			flush()
			local buttons: { any } = {}
			for label, url in string.gmatch(paragraph, LINK) do
				-- A repository's own page is where one stars it.
				local repository = string.find(url, "^https://github%.com/[^/]+/[^/]+/?$") ~= nil
				table.insert(buttons, ui.button { label, icon = if repository then "star" else "external-link", small = true, variant = if repository then "primary" else "outline", msg = { msg = link, url = url } })
			end
			table.insert(parts, ui.row { gap = "small", wrap = true, table.unpack(buttons) })
		else
			table.insert(words, paragraph)
		end
	end
	flush()
	return parts
end

return component {
	title = "Example Chat",
	category = "Simple",
	icon = "sparkles",
	description = "An example's conversation, read only, ending in a way to start one's own.",
	when = "Simple's shell only.",
	props = {
		["example"] = "one of `app.chat.examples.list`; its `messages` come once it is shown. Its buttons send { start_from = prompt } and { example = id }, the next one's",
		["link"] = "sent with `url` when a link in an answer is clicked; a paragraph of only links shows as buttons",
	},
	styles = {
		[".example-words"] = { padding = { 16, 20 }, gap = 14 },
		[".example-answer"] = { gap = 10 },
		[".example-yours"] = { margin = { 0, 16, 12, 16 }, padding = 14, gap = 10, radius = 12, background = "accent/10" },
		[".example-write"] = { padding = { 0, 16, 16, 16 } },
	},
	example = {
		example = {
			id = "offers",
			title = "Compare two job offers",
			following = "run",
			next = { label = "Compare my offers", prompt = "Help me compare two job offers.", placeholder = "Or say what you'd compare" },
			messages = { { who = "user", text = "I have two job offers. Help me choose." }, { who = "agent", text = "**Fennel is ahead**, because you'd get a day a week back." } },
		},
	},

	build = function(props: Props)
		local example = props.example or {}
		local own = example.next or {}
		local rows: { any } = {}
		local asked = 0
		for index, message in example.messages or {} do
			if message.who == "user" then
				asked += 1
				table.insert(rows, chat_prompt { key = `said-{index}`, text = message.text })
			else
				table.insert(rows, ui.column { key = `said-{index}`, class = "example-answer", table.unpack(answer(message.text or "", props.link)) })
			end
		end
		local made = if asked == 0 then "Example" elseif asked == 1 then "Example · made with one message" else `Example · made with {asked} messages`
		return ui.column {
			grow = true,
			gap = "none",
			ui.column {
				key = `example-{example.id or ""}`,
				class = "example-words",
				grow = true,
				scroll = true,
				ui.row {
					shrink = false,
					align = "center",
					gap = "small",
					ui.icon { name = "sparkles", size = "small", tone = "accent" },
					ui.text { made, size = "small", tone = "muted" },
				},
				table.unpack(rows),
			},
			ui.column {
				class = "example-yours",
				shrink = false,
				ui.column {
					gap = "none",
					ui.text { "Now with yours", weight = "semibold" },
					ui.text { "Starts a new chat of your own. The example stays.", size = "small", tone = "muted", wrap = true },
				},
				ui.row {
					gap = "small",
					wrap = true,
					own.prompt and ui.button { own.label, small = true, variant = "primary", msg = { start_from = own.prompt } },
					example.following and example.following ~= example.id and ui.button { "Next example", small = true, variant = "outline", msg = { example = example.following } },
				},
			},
			ui.column {
				class = "example-write",
				shrink = false,
				example_field { id = `field-{example.id or "none"}`, placeholder = own.placeholder },
			},
		}
	end,
}
