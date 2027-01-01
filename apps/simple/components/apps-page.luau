-- Simple's Apps page: start an app, improve one, open those the user made, or
-- try an example. The ideas, all the saved UIs and all the examples are places
-- of it, each with a way back.
--
-- Only the shell may ask the provider for a change, so those go through it, as
-- `{ ask = <message> }`.

local app_card = use "app-card"
local app_doors = use "app-doors"
local example_gallery = use "example-gallery"
local improve_picker = use "improve-picker"
local recipe_picker = use "recipe-picker"
local saved_uis = use "saved-uis"
local search = use "search-field"

type App = { id: string, title: string, note: string?, icon: string?, sketch: any?, chat: any?, saved: string?, open: any }
type State = {
	-- `apps`, `new`, `improve`, `saved` or `examples`; until the user goes to
	-- another, what `start` says.
	place: string?,
	query: string,
	focus: boolean,
	all_examples: boolean,
	-- The saved UIs with their pictures, once the provider answers.
	list: { any }?,
}
type Props = {
	start: string?,
	apps: any,
	saved: { any }?,
	examples: any,
	kinds: { any }?,
	opens: string?,
	width: number,
	height: number?,
	narrow: boolean?,
	mac: boolean?,
}

local EDGE, GAP, MOST = 24, 10, 1100
-- An example's picture is this wide: a card never is wider.
local CARD = 208
-- How many ideas a search shows, and lines of cards: each has a picture, drawn
-- again with each letter typed.
local IDEAS, LINES = 6, 2
-- Always show more than five examples when that many exist.
local MIN_EXAMPLES = 6

local LIST = { to = "provider:chat", msg = { list_ui = true } }
local PLACES: { [string]: string } = { saved = "saved-uis#saved", new = "recipe-picker#ideas", improve = "improve-picker#improve" }

local function example_rows(props: Props, across: number, card_width: number, has_own: boolean): number
	local min_rows = math.max(2, math.ceil(MIN_EXAMPLES / across))
	if not props.height then
		return min_rows
	end
	local card_height = math.floor(card_width * 0.42) + 34
	local row_stride = card_height + GAP
	local above = 42 + 50 + (if props.narrow then 46 else 0)
		+ 82
		+ (if has_own then 28 + 14 + card_height + 18 + 14 else 76)
		+ 42 + 36
	local fit = math.floor((props.height - above + GAP) / row_stride)
	return math.max(min_rows, fit)
end

local function place_of(state: State, props: Props): string
	return state.place or props.start or "apps"
end

-- What the user made: the windows in the activity bar, then the saved UIs, the
-- newest first.
local function mine(props: Props, list: { any }?): { App }
	local out: { App } = {}
	local apps = props.apps or {}
	for _, group in { apps.kept or {}, apps.recent or {} } do
		for _, app in group do
			if string.match(app.id, "^window%-%d+$") then
				local chat = app.chat and { chat = app.chat.chat, window = app.chat.window, title = app.chat.title }
				table.insert(out, { id = app.id, title = app.title, note = "In the activity bar", icon = app.icon, chat = chat, open = { activity = app.id } })
			end
		end
	end
	local icons: { [string]: string } = {}
	for _, kind in props.kinds or {} do
		icons[kind.kind] = kind.icon
	end
	local saved: { any } = list or props.saved or {}
	for index = #saved, 1, -1 do
		local one = saved[index]
		table.insert(out, { id = one.id, title = one.name, note = if one.from then `From {one.from}` else "Saved UI", icon = icons[`mod:{one.id}`], sketch = one.sketch, saved = one.id, open = { open_ui = one.id } })
	end
	return out
end

local function matching(title: string, query: string): boolean
	return string.find(string.lower(title), string.lower(query), 1, true) ~= nil
end

local function heading(title: string, more: any): Element
	return ui.row { align = "center", shrink = false, height = 28, ui.text { title, weight = "semibold" }, ui.spacer(), more }
end

-- Where the user made something shows, the list is asked for again: a saved UI
-- may have been renamed or updated meanwhile.
local function go(state: State, place: string): (State, { any })
	state.place, state.query, state.all_examples = place, "", false
	return state, { { to = "parent", msg = { apps_place = place } }, if place == "apps" or place == "improve" then LIST else nil }
end

return component {
	title = "Apps Page",
	category = "Simple",
	icon = "blocks",
	description = "Start an app, improve one, open those the user made, or try an example.",
	when = "Simple's shell only, from the activity bar.",
	props = {
		["start"] = "the place to open on: `apps`, `new`, `improve`, `saved` or `examples`",
		["apps"] = "what `simple-apps` returned",
		["saved"] = "`app.chat.saved`, the saved UIs",
		["examples"] = "`app.chat.examples`; the full gallery remains available when previews are hidden",
		["kinds"] = "the shell's `app.kinds`, for the icon of a window with no picture",
		["opens"] = "what Simple opens with, as `saved-uis` has it",
		["width"] = "what it has to fill",
		["height"] = "vertical room, to decide how many rows of examples fit",
		["narrow"] = "little room: the search goes under the title",
		["mac"] = "name the search's shortcut as a Mac does",
	},
	styles = {
		[".apps-page"] = { padding = { 18, EDGE, 24, EDGE }, gap = 14 },
		[".apps-cards"] = { gap = GAP },
	},
	example = { width = 720, height = 700, apps = { kept = {}, recent = {} }, saved = { { id = "saved-1", name = "Lisbon trip" } } },

	-- Read each time it shows: another window may have saved one.
	init = function(_: any)
		return { query = "", focus = false, all_examples = false }, { LIST }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local place = place_of(state, props)
		if msg == "find" then
			if PLACES[place] then
				return state, { { to = PLACES[place], msg = "find" } }
			elseif place == "examples" then
				local at, sends = go(state, "apps")
				at.focus = true
				return at, sends
			end
			state.focus = true
		elseif msg == "left" then
			state.focus = false
		elseif msg == "back" then
			return go(state, "apps")
		elseif msg == "escape" then
			if place ~= "apps" then
				return go(state, "apps")
			elseif state.query == "" then
				return state, { { to = "parent", msg = "leave-apps" } }
			end
			state.query = ""
		elseif msg == "more-examples" then
			state.all_examples = true
		elseif msg == "read-examples" then
			return state, { { to = "parent", msg = { ask = { read_examples = true, id = "apps:act" } } } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "query" then
			state.query = msg.value or ""
		elseif msg.go or msg.apps then
			return go(state, msg.go or msg.apps)
		elseif msg.hide_examples ~= nil then
			return state, { { to = "parent", msg = { ask = { hide_examples = msg.hide_examples, id = "apps:act" } } } }
		elseif msg.action == "list_ui" then
			state.list = msg.list or {}
		elseif msg.action == "delete_ui" then
			return state, { if place == "saved" then { to = PLACES.saved, msg = msg } else LIST }
		elseif msg.recipe or msg.improve or msg.example or msg.activity or msg.open_ui or msg.seed or msg.start_with or msg.ask then
			return state, { { to = "parent", msg = msg } }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local place = place_of(state, props)
		local examples = props.examples
		local list: { any } = if examples and examples.list then examples.list else {}
		local tries: { any } = if examples and not examples.hidden then list else {}
		if place == "new" then
			return recipe_picker { id = "ideas" }
		elseif place == "improve" then
			local apps: { any } = {}
			for _, app in mine(props, state.list) do
				-- One whose chat was deleted has no agent to ask.
				if app.chat or app.saved then
					table.insert(apps, { id = app.id, title = app.title, icon = app.icon, sketch = app.sketch, chat = app.chat, saved = app.saved })
				end
			end
			return improve_picker { id = "improve", apps = apps, width = props.width }
		elseif place == "saved" then
			return saved_uis { id = "saved", start = props.opens or "last", kinds = props.kinds, width = props.width, narrow = props.narrow, mac = props.mac }
		elseif place == "examples" then
			return ui.column { grow = true, gap = "none", example_gallery { examples = list, hidden = examples and examples.hidden, back = true } }
		end

		local room = math.min(props.width, MOST) - 2 * EDGE
		local across = math.max(1, math.ceil((room + GAP) / (CARD + GAP)))
		local width = math.floor((room - GAP * (across - 1)) / across)
		local query = string.match(state.query, "^%s*(.-)%s*$") or ""
		local first: any = nil
		local function cards(list: { any }, limit: number, draw: (any) -> any): (Element?, number)
			local out: { Element } = {}
			for _, one in list do
				if #out == limit then
					break
				end
				local card = draw(one)
				first = first or card.msg
				table.insert(out, app_card(card))
			end
			return if #out > 0 then ui.row { class = "apps-cards", wrap = true, shrink = false, align = "start", table.unpack(out) } else nil, #out
		end
		local own, trials = {}, {}
		for _, app in mine(props, state.list) do
			if query == "" or matching(app.title, query) then
				table.insert(own, app)
			end
		end
		for _, example in tries do
			if query == "" or matching(example.title, query) then
				table.insert(trials, example)
			end
		end
		local own_limit = across * (if query == "" then 1 else LINES)
		local trial_limit = if query ~= ""
			then across * LINES
			elseif state.all_examples then #trials
			else across * example_rows(props, across, width, #own > 0)
		local made = cards(own, own_limit, function(app)
			return { id = app.id, title = app.title, note = app.note, icon = app.icon, sketch = app.sketch, width = width, msg = app.open }
		end)
		local tried, shown_trials = cards(trials, trial_limit, function(example)
			return { id = `example-{example.id}`, title = example.title, picture = example.picture, icon = "sparkles", unread = example.unread, width = width, msg = { example = example.id } }
		end)
		local hidden_trials = if query == "" then math.max(0, #trials - shown_trials) else 0

		-- Those found past the last line: another word finds them.
		local more = if query == "" then 0 else math.max(0, #own - across * LINES)

		local ideas: { Element } = {}
		if query ~= "" then
			-- Loaded only once something is typed: it is long.
			local catalogue: any = use "app-recipes"
			local preview: any = use "recipe-preview"
			for _, recipe in catalogue { query = query, limit = IDEAS } do
				first = first or { recipe = recipe.prompt }
				table.insert(ideas, ui.row {
					key = `idea-{recipe.id}`,
					class = "recipe-row",
					align = "center",
					shrink = false,
					gap = "normal",
					msg = { recipe = recipe.prompt },
					accessibility_label = `Use {recipe.title} prompt`,
					preview { id = recipe.id },
					ui.column { grow = true, gap = "small", ui.text { recipe.title, weight = "semibold" }, ui.text { recipe.prompt, tone = "muted", wrap = true, size = "small" } },
					ui.icon { name = "arrow-up-right", tone = "muted" },
				})
			end
		end

		local field = search {
			id = "apps-search", icon = true, grow = true, placeholder = "Find an app or an idea",
			value = state.query, focus = state.focus, change = "query", blur = "left",
			submit = if query ~= "" then first else nil, cancel = "escape",
		}
		return ui.column {
			grow = true,
			scroll = true,
			align = "center",
			ui.column {
				class = "apps-page",
				width = math.min(props.width, MOST),
				shrink = false,
				ui.row {
					align = "center",
					shrink = false,
					ui.text { "Apps", size = "title", weight = "semibold" },
					ui.spacer(),
					examples and examples.hidden and #list > 0 and ui.button { "Examples", small = true, variant = "ghost", msg = { go = "examples" } },
					not props.narrow and ui.row { width = 280, shrink = false, field },
				},
				props.narrow and ui.row { shrink = false, field },
				query == "" and app_doors { id = "doors", width = room, to = "parent" },
				(query == "" or made) and heading(if more > 0 then `Your apps, and {more} more` else "Your apps", #(props.saved or {}) > 0 and ui.button { "Saved UIs", small = true, variant = "ghost", msg = { go = "saved" } }),
				made or (query == "" and ui.text { "Apps you make in a chat are here once you keep or save them.", size = "small", tone = "muted", wrap = true }),
				tried and heading("Examples to try", query == "" and ui.button { if hidden_trials > 0 then `See all {#trials}` else "See all", small = true, variant = "ghost", msg = { go = "examples" } }),
				tried,
				hidden_trials > 0 and ui.row {
					shrink = false,
					justify = "center",
					ui.button { `Show {hidden_trials} more`, small = true, variant = "outline", msg = "more-examples" },
				},
				#ideas > 0 and heading("Ideas for a new app", nil),
				#ideas > 0 and ui.column { gap = "small", shrink = false, table.unpack(ideas) },
				query ~= "" and not made and not tried and #ideas == 0 and ui.text { "Nothing matches. Try a different search.", tone = "muted" },
			},
		}
	end,
}
