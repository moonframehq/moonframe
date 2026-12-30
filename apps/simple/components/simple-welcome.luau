-- What a new user sees in place of an empty chat, until they have a chat of
-- their own: what Simple does, and a few of its examples to open. Those need
-- no agent, so installing one waits until something is sent
-- (`setup` in components/simple-chat).

local example_card = use "example-card"
local history_watch = use "history-watch"

type Props = { id: string?, examples: { any }, launches: number?, low: boolean?, active: boolean?, room: any }
-- `step` counts the cards turned, and starts over once all are back in place.
-- `launch` is the one, by `launches`, whose window was asked to make room.
type State = { step: number, over: boolean, launch: number? }

-- Always the first: agents at work is what most who come here know.
local FIRST = "factory"
-- The two beside it take turns with these, a new pair first at each launch.
local TURNS = { "stack", "mission", "morning", "office", "trip", "own-chats", "offers", "hours" }
-- How long a card shows before the next one turns, in seconds.
local SECONDS = 5
local TIMER = "simple-welcome"

-- The examples in the order of this launch, those the app has. Any other
-- stands in where too few of them are there.
local function ordered(examples: { any }, launches: number): (any, { any })
	local by_id: { [string]: any } = {}
	for _, example in examples do
		by_id[example.id] = example
	end
	local first = by_id[FIRST]
	local turns: { any } = {}
	for step = 0, #TURNS - 1 do
		local id = TURNS[(launches * 2 + step) % #TURNS + 1]
		if by_id[id] then
			table.insert(turns, by_id[id])
			by_id[id] = nil
		end
	end
	for _, example in examples do
		if #turns < 2 and example ~= first and by_id[example.id] then
			table.insert(turns, example)
		end
	end
	return first, turns
end

-- Which of `count` the two places show after `step` turns: they turn one
-- after the other, and never show the same.
local function places(step: number, count: number): (number, number)
	return (2 * math.ceil(step / 2)) % count + 1, (2 * math.floor(step / 2) + 1) % count + 1
end

-- Whether another card is to turn. Not behind another window, where no timer
-- runs either.
local function turning(props: Props, state: State): boolean
	local _, turns = ordered(props.examples, props.launches or 0)
	return props.active == true and not props.low and not state.over and #turns > 2
end

local function wait(): any
	return { to = "provider:clock", msg = { start = TIMER, seconds = SECONDS } }
end

return component {
	title = "Simple Welcome",
	category = "Simple",
	icon = "sparkles",
	description = "Says what Simple does, over three examples to open; two of them turn to others while it shows.",
	when = "Simple's empty chat, until the user has one of their own (components/simple-chat).",
	props = {
		["examples"] = "`app.chat.examples.list`",
		["launches"] = "how often Simple was opened before, which picks the examples to begin with",
		["active"] = "the window is the one in front: the cards turn only then",
		["low"] = "the window is only as high as the field: one button shows",
		["room"] = "sent to the shell as this first shows in a launch, for a window with less room than it needs",
	},
	styles = {
		[".simple-welcome"] = { padding = { 14, 18, 8, 18 }, gap = 20 },
		[".simple-welcome-cards"] = { gap = 10 },
		[".simple-welcome-place"] = { clip = true },
		-- One rolls out as the next rolls in.
		[".simple-welcome-card"] = { transition = "slide-fade 420ms cubic-bezier(0.32, 0.72, 0, 1)" },
	},
	example = {
		examples = {
			{ id = "factory", title = "Run a factory of agents", picture = { width = 206, height = 104, marks = "0,0,206,104,secondary/60" } },
			{ id = "stack", title = "See what Simple is made of", picture = { width = 206, height = 104, marks = "0,0,206,104,secondary/60" } },
		},
	},

	-- Room is asked for once a launch: a window made small again since stays so.
	-- `restored` can't tell, as it is also set when this comes back after an example.
	init = function(previous: State?, props: Props, restored: boolean): (State, { any }?)
		local launch = props.launches or 0
		local state: State = if previous and not restored then previous else { step = 0, over = false, launch = previous and previous.launch }
		state.over = false
		if state.launch == launch or props.room == nil then
			return state, nil
		end
		state.launch = launch
		return state, { { to = "shell", msg = props.room } }
	end,

	leave = function(): { any }
		return { { to = "provider:clock", msg = { stop = TIMER } } }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "wait" then
			return state, { wait() }
		elseif type(msg) == "table" and msg.clock then
			-- It also counts the seconds down, which nothing shows.
			if not msg.done or not turning(props, state) then
				return nil, nil
			end
			local _, turns = ordered(props.examples, props.launches or 0)
			state.step = (state.step + 1) % (2 * #turns)
			return state, { wait() }
		elseif type(msg) == "table" and msg.msg == "cards" then
			local over = msg.phase ~= "leave"
			if over == state.over then
				return nil, nil
			end
			state.over = over
			return state, nil
		end
		return state, { { to = "shell", msg = msg } }
	end,

	build = function(props: Props, state: State)
		if props.low then
			return ui.row {
				grow = true,
				align = "end",
				style = { padding = { 0, 20, 8, 20 } },
				ui.button { `See {#props.examples} examples`, icon = "sparkles", small = true, variant = "outline", msg = "examples" },
			}
		end
		local first, turns = ordered(props.examples, props.launches or 0)
		local shown: { any } = { first }
		if #turns > 2 then
			local left, right = places(state.step, #turns)
			table.insert(shown, turns[left])
			table.insert(shown, turns[right])
		else
			table.move(turns, 1, #turns, #shown + 1, shown)
		end
		local cards: { any } = {}
		for _, example in shown do
			-- All are new here, so none says so.
			local new = table.clone(example)
			new.unread = false
			table.insert(cards, ui.column {
				class = "simple-welcome-place",
				shrink = false,
				gap = "none",
				ui.column { key = example.id, class = "simple-welcome-card", shrink = false, gap = "none", example_card { example = new } },
			})
		end
		return ui.column {
			class = "simple-welcome",
			grow = true,
			scroll = true,
			ui.column {
				shrink = false,
				align = "center",
				gap = "small",
				ui.text { "You ask. Simple builds the window.", size = "title", weight = "semibold", wrap = true },
				ui.text { "Open one and try it. No setup needed.", tone = "muted", wrap = true },
			},
			-- Nothing turns under the pointer, which may be about to click.
			ui.row { class = "simple-welcome-cards", shrink = false, justify = "center", wrap = true, pointer = "cards", hover = true, table.unpack(cards) },
			ui.row { shrink = false, justify = "center", ui.button { "More examples", small = true, variant = "ghost", msg = "examples" } },
			-- As the cards may turn again, the first wait; each turn asks for the next.
			turning(props, state) and history_watch { id = "turns", msg = "wait" },
		}
	end,
}
