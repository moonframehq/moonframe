-- What an agent suggests sending next, above a chat's composer: up to three
-- chips, the likeliest first, and Auto, which sends the first one by itself
-- turn after turn. While Auto is on, a band says what it does, with Turn off,
-- and Resume once it stopped.
--
-- Where the chips would wrap, a card of one line takes their place: the first
-- suggestion, and how many more there are, which unfolds the rest in place
-- with Auto and Put away under them.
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

-- About how wide `text` draws at the small size: a wide script's letter
-- takes two of a Latin one's. A guess that falls short only wraps the chips.
local function text_width(text: string): number
	local letters = 0
	for _, code in utf8.codes(text) do
		letters += if code >= 0x1100 then 2 else 1
	end
	return letters * 5.9
end

-- Whether the chips of `steps` fit on one line, `room` wide, with the close
-- button and, where it shows, Auto. False until the room is known: the card
-- is one line at any width, so nothing jumps once it is.
local function fits(steps: { string }, switches: boolean, room: number?): boolean
	if room == nil then
		return false
	end
	local used = 36 + (if switches then 84 else 0)
	for _, step in steps do
		-- A chip's padding, border and arrow, and the gap after it.
		used += math.min(text_width(step) + 50, 428)
	end
	return used <= room
end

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

local function auto_switch(): any
	return ui.row {
		class = "chat-next-auto",
		gap = "small",
		align = "center",
		shrink = false,
		to = "parent",
		msg = { auto = true },
		tooltip = "Send the first suggestion by itself when a turn ends, until nothing is left to do",
		switch { on = false, small = true, msg = { auto = true }, to = "parent" },
		ui.text { "Auto", size = "small", class = "chat-next-label" },
	}
end

local function put_away(offer: any): any
	return ui.button {
		icon = "close",
		small = true,
		variant = "ghost",
		tooltip = "Put these away",
		to = "parent",
		msg = { put_away = offer.entry },
	}
end

-- What a click on `step` sends: the words, or with Option held, an edit.
local function pick(offer: any, step: string, editing: boolean): any
	return if editing then { edit_next = step } else { suggest = step, entry = offer.entry }
end

local PICK = "Click to send, Option-click to edit first"

-- The suggestions where their chips do not fit on a line: the first, and
-- once `open` the others in full, Auto and Put away.
local function card(offer: any, open: boolean, switches: boolean, editing: boolean): any
	local function line(step: string, first: boolean): any
		return ui.row {
			class = "chat-next-line",
			grow = first,
			gap = "small",
			align = "center",
			to = "parent",
			msg = pick(offer, step, editing),
			tooltip = PICK,
			ui.icon {
				name = if editing then "pencil" else "arrow-up",
				size = "small",
				class = if first then "chat-next-arrow" else "chat-next-label",
			},
			ui.column { grow = true, ui.text { step, size = "small", wrap = open, truncate = not open } },
		}
	end
	local more = #offer.steps - 1
	local lines: { any } = {
		ui.row {
			class = "chat-next-first",
			align = "center",
			gap = "none",
			line(offer.steps[1], true),
			ui.row {
				class = "chat-next-more",
				gap = "small",
				align = "center",
				shrink = false,
				hug = true,
				msg = { open = if open then false else offer.entry },
				tooltip = if open then "Show only the first" else "Show everything suggested",
				not open and more > 0 and ui.text { `{more} more`, size = "small", class = "chat-next-label" },
				ui.icon {
					name = if open then "chevron-down" elseif more > 0 then "chevron-up" else "ellipsis",
					size = "small",
					class = "chat-next-label",
				},
			},
		},
	}
	if open then
		for index = 2, #offer.steps do
			table.insert(lines, line(offer.steps[index], false))
		end
		table.insert(lines, ui.row { class = "chat-next-foot", align = "center", switches and auto_switch(), ui.spacer(), put_away(offer) })
	end
	return ui.column { class = "chat-next-card", table.unpack(lines) }
end

return component {
	title = "Chat Next",
	category = "Data",
	icon = "chevrons-right",
	description = "An agent's suggested next messages as up to three chips over the composer, with the Auto switch that sends the first one by itself, and Auto's band while it is on. Where the chips would wrap, a card shows the first and unfolds the rest.",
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
		[".chat-next-card"] = { border = true, border_color = "border", radius = 10, padding = 3, gap = 1 },
		[".chat-next-first"] = { background = "accent/15", radius = 7 },
		[".chat-next-line"] = { padding = { 6, 8 }, radius = 7 },
		[".chat-next-line:hover"] = { background = "list-hover" },
		[".chat-next-arrow"] = { color = "accent" },
		[".chat-next-more"] = { padding = { 6, 8 }, radius = 7 },
		[".chat-next-more:hover"] = { background = "list-hover" },
		[".chat-next-foot"] = { padding = { 2, 2, 2, 8 } },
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

	update = function(state: any, msg: any)
		if type(msg) == "table" and msg.room then
			state.width = msg.width
		elseif type(msg) == "table" and msg.open ~= nil then
			-- By answer, so the next one's come folded.
			state.open = msg.open
		end
		return state
	end,

	build = function(props: Props, state: any, app: any)
		local auto = props.auto
		local offer = props.suggestions
		-- Auto sends the first one itself.
		if auto and (auto.state == "working" or auto.state == "watching") then
			offer = nil
		end
		local shown: any = nil
		if offer then
			local editing = app ~= nil and app.modifiers ~= nil and app.modifiers.alt == true
			local switches = auto == nil
			if fits(offer.steps, switches, state.width) then
				local main = if app and app.dark then "chat-next-main-dark" else "chat-next-main"
				local row: { any } = {}
				if switches then
					table.insert(row, auto_switch())
				end
				for index, step in offer.steps do
					table.insert(row, ui.row {
						class = if index == 1 then { "chat-next-chip", main } else "chat-next-chip",
						gap = "small",
						align = "center",
						hug = true,
						max_width = 420,
						to = "parent",
						msg = pick(offer, step, editing),
						tooltip = PICK,
						ui.text { step, size = "small", wrap = true },
						ui.icon { name = if editing then "pencil" else "arrow-up", size = "small" },
					})
				end
				table.insert(row, put_away(offer))
				shown = ui.row { gap = "small", align = "center", wrap = true, table.unpack(row) }
			else
				shown = card(offer, state.open == offer.entry, switches, editing)
			end
		end
		return ui.column {
			class = "chat-next",
			gap = "small",
			auto and band(auto),
			shown,
			-- Only says how wide the chat is; it draws nothing.
			shown and ui.row { float = { top = 0, left = 4, right = 4 }, height = 1, scroll = "x", scrollbar = false, measure = { room = true } },
		}
	end,
}
