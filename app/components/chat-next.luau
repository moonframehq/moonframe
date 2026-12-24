-- What an agent suggests sending next, above a chat's composer: up to three
-- chips, the likeliest first, and Auto, which sends the first one by itself
-- turn after turn. While Auto is on, a band says what it does, with Turn off,
-- and Resume once it stopped.
--
-- It draws `suggestions` of a chat's view and `app.chat.auto[chat]`. Its
-- buttons send their messages to the module that draws it: `{ suggest =
-- words, entry }`, `{ edit_next = words }` (an Option-click), `{ put_away = entry }`
-- and `{ auto = on }`.

type Props = {
	id: string?,
	suggestions: any,
	auto: any,
	shown: any?,
}

local switch = use "switch"

-- Why Auto stopped, by `auto.why`.
local STOPPED: { [string]: string } = {
	cancelled = "Auto paused: the turn was stopped.",
	failed = "Auto stopped: the last turn did not finish.",
	repeated = "Auto stopped: the last turn suggested the same step again.",
	unsent = "Auto stopped: the last message was not sent.",
}

local function status(auto: any): string
	if auto.state == "working" then
		return `Auto · “{auto.step}” · step {auto.count} of {auto.limit}`
	elseif auto.state == "held" then
		return "Auto · waits while a message is being written"
	elseif auto.state == "idle" then
		return "Auto · waiting for you"
	elseif auto.state == "stopped" then
		return STOPPED[auto.why] or `Auto stopped after {auto.limit} steps.`
	end
	return "Auto · sends the first suggestion when this turn ends"
end

local function band(auto: any): any
	local stopped = auto.state == "stopped"
	return ui.row {
		class = "chat-next-band",
		gap = "small",
		align = "center",
		ui.row { class = "chat-next-dot", state = if stopped then "stopped" else nil, width = 7, height = 7, shrink = false },
		ui.column { grow = true, ui.text { status(auto), size = "small", wrap = true } },
		stopped and ui.button { "Resume", small = true, variant = "ghost", to = "parent", msg = { auto = true } },
		ui.button { "Turn off", small = true, variant = "ghost", to = "parent", msg = { auto = false } },
	}
end

return component {
	title = "Chat Next",
	category = "Data",
	icon = "chevrons-right",
	description = "An agent's suggested next messages as up to three chips over the composer, with the Auto switch that sends the first one by itself, and Auto's band while it is on.",
	when = "A chat of your own on the `chat` provider; `agent-chat` draws it already. For the ideas an empty chat starts with use `chat-empty`.",
	props = {
		["id"] = "the instance's id",
		["suggestions"] = "a chat view's `suggestions`: { entry, steps }; nil hides the chips",
		["auto"] = "the chat's `app.chat.auto[id]`: { state, step?, count, limit, why? }; nil while Auto is off",
		["shown"] = "sent to the module that draws it as it first shows; with an `id` made from the chat's, also as another chat takes its place",
	},
	styles = {
		[".chat-next"] = { padding = { 0, 4 } },
		[".chat-next-auto"] = { padding = { 0, 8, 0, 0 } },
		[".chat-next-label"] = { color = "muted-foreground" },
		[".chat-next-chip"] = { background = "secondary", radius = 8, padding = { 4, 10 }, border = true, border_color = "border" },
		[".chat-next-chip:hover"] = { background = "muted" },
		[".chat-next-main"] = { background = "accent", color = "accent-foreground", border_color = "accent" },
		[".chat-next-main:hover"] = { background = "accent/85" },
		-- White reads on a dark window's light accent once that is deeper.
		[".chat-next-main-dark"] = { background = "accent/68", color = "#ffffff", border_color = "accent/68" },
		[".chat-next-main-dark:hover"] = { background = "accent/76" },
		[".chat-next-band"] = { background = "accent/10", border = true, border_color = "accent/30", radius = 8, padding = { 4, 6, 4, 10 } },
		[".chat-next-dot"] = { background = "accent", radius = 999 },
		[".chat-next-dot:stopped"] = { background = "muted-foreground" },
	},
	example = {
		id = "example",
		suggestions = { entry = "e4", steps = { "Add places to eat", "Make it two days", "Show the drive times" } },
	},

	-- With a state of its own it is given `app`, so holding Option draws
	-- this row again and not the conversation above it.
	init = function(previous: any, props: Props): any
		local state: any = previous or {}
		if props.shown ~= nil then
			return state, { { to = "parent", msg = props.shown } }
		end
		return state
	end,

	update = function(state: any)
		return state
	end,

	build = function(props: Props, _state: any, app: any)
		local auto = props.auto
		local offer = props.suggestions
		local row: { any } = {}
		local main = if app and app.dark then "chat-next-main-dark" else "chat-next-main"
		-- Auto sends the first one itself.
		if offer and not (auto and (auto.state == "working" or auto.state == "watching")) then
			local editing = app and app.modifiers and app.modifiers.alt == true
			if auto == nil then
				table.insert(row, ui.row {
					class = "chat-next-auto",
					gap = "small",
					align = "center",
					shrink = false,
					to = "parent",
					msg = { auto = true },
					tooltip = "Send the first suggestion by itself when a turn ends, until nothing is left to do",
					switch { on = false, small = true, msg = { auto = true }, to = "parent" },
					ui.text { "Auto", size = "small", class = "chat-next-label" },
				})
			end
			for index, step in offer.steps do
				table.insert(row, ui.row {
					class = if index == 1 then { "chat-next-chip", main } else "chat-next-chip",
					gap = "small",
					align = "center",
					hug = true,
					max_width = 420,
					to = "parent",
					msg = if editing then { edit_next = step } else { suggest = step, entry = offer.entry },
					tooltip = "Click to send, Option-click to edit first",
					ui.text { step, size = "small", wrap = true },
					ui.icon { name = if editing then "pencil" else "arrow-up", size = "small" },
				})
			end
			table.insert(row, ui.button {
				icon = "close",
				small = true,
				variant = "ghost",
				tooltip = "Put these away",
				to = "parent",
				msg = { put_away = offer.entry },
			})
		end
		return ui.column {
			class = "chat-next",
			gap = "small",
			auto and band(auto),
			#row > 0 and ui.row { gap = "small", align = "center", wrap = true, table.unpack(row) },
		}
	end,
}
