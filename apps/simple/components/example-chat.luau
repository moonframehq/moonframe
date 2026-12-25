-- What was said in one of the chats Simple ships, to read beside its window.
-- No agent runs here: what the user asks for from it starts a chat of their
-- own. An example whose window is a mod of the app may offer what to say next
-- (`tries`): a click says it, with the answer it has ready, and the window
-- hears what to change on the topic `simple/example`, as `{ id, set }`.

local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"
local example_field = use "example-field"

type Props = { id: string?, example: any, link: any }
-- What the user said next, in order: places in the example's `tries`.
type State = { said: { number } }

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
		["id"] = "keeps what was tried in this conversation",
		["example"] = "one of `app.chat.examples.list`; its `messages` come once it is shown. Its buttons send { start_from = prompt } and { example = id }, the next one's",
		["link"] = "sent with `url` when a link in an answer is clicked; a paragraph of only links shows as buttons",
	},
	styles = {
		[".example-words"] = { padding = { 16, 20 }, gap = 14 },
		[".example-answer"] = { gap = 10 },
		[".example-tries"] = { padding = { 0, 16, 12, 16 } },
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

	init = function(previous: State?)
		-- Those of the last launch may be of a conversation written since.
		return { said = if previous and previous.said then previous.said else {} }
	end,

	update = function(state: State, msg: any, props: Props): (State, { any }?)
		if type(msg) ~= "table" or not msg.try then
			return state, { { to = "parent", msg = msg } }
		end
		local example = props.example or {}
		local try = (example.tries or {})[msg.try]
		if not try then
			return state, nil
		end
		-- Two looks tried in turn would fill the chat: the last few stay.
		table.insert(state.said, msg.try)
		if #state.said > 6 then
			table.remove(state.said, 1)
		end
		return state, { { to = "topic:simple/example", msg = { id = example.id, set = try.set } } }
	end,

	build = function(props: Props, state: State)
		local example = props.example or {}
		local tries: { any } = example.tries or {}
		local last = state.said[#state.said]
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
		for index, place in state.said do
			local try = tries[place]
			if try then
				table.insert(rows, chat_prompt { key = `tried-{index}`, text = try.ask })
				table.insert(rows, ui.column { key = `done-{index}`, class = "example-answer", table.unpack(answer(try.answer, props.link)) })
			end
		end
		-- What the last one set needs no saying again.
		local offers: { any } = {}
		for index, try in tries do
			if index ~= (last or example.tried) then
				table.insert(offers, ui.button { try.label, icon = "sparkles", small = true, variant = "outline", msg = { try = index } })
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
			#offers > 0 and ui.row { class = "example-tries", shrink = false, gap = "small", wrap = true, table.unpack(offers) },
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
