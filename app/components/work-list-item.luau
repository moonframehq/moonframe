-- One item of a `work-list`, opened: how far it is, what is to decide with
-- the answers to pick, and what helps to decide. Only what the item has is
-- drawn.

local checks = use "checks"
local icon_button = use "icon-button"
local pill = use "pill"
local work_list_data = use "work-list-data"
local data: any = work_list_data {}

type Props = { item: any, chat: any, back: string, place: number?, total: number, width: number, works: boolean?, working: { any }? }

-- Under this the facts go below the decision.
local BESIDE = 620
local FACTS = 210

local function small(text: any, tone: string?): any
	return ui.text { tostring(text), size = "small", tone = (tone or "muted") :: any, truncate = true }
end

local function steps(names: { string }, at: number): any
	local drawn: { any } = {}
	for index, name in names do
		local done, now = index < at, index == at
		table.insert(drawn, ui.column {
			grow = true,
			align = "center",
			style = { gap = 5 },
			ui.row {
				class = "work-list-step",
				state = if done then "done" elseif now then "now" else nil,
				width = 22,
				height = 22,
				shrink = false,
				align = "center",
				justify = "center",
				done and ui.icon { name = "check", size = "small", tone = "success" },
				now and ui.row { width = 8, height = 8, style = { background = "accent", radius = 4 } },
			},
			ui.text { name, size = "small", weight = if now then "semibold" else "normal", tone = if now then nil else "muted", truncate = true },
		})
	end
	return ui.row { class = "work-list-steps", shrink = false, table.unpack(drawn) }
end

local function choice(one: any, item: any): any
	local first = one.best == true or one.primary == true
	return ui.row {
		class = "work-list-choice",
		state = if one.best then "best" else nil,
		shrink = false,
		align = "center",
		ui.column {
			grow = true,
			style = { gap = 2 },
			ui.row { gap = "small", align = "center", ui.text { one.title, weight = "semibold", truncate = true }, one.best and pill { label = "Recommended", tone = "accent" } },
			one.text and ui.text { one.text, size = "small", tone = "muted", wrap = true },
		},
		ui.row { hug = true, shrink = false, ui.button { one.act or "Choose", small = true, variant = if first then "primary" else "outline", disabled = item.busy == true, msg = { choose = one.id, item = item.id } } },
	}
end

local function decision(item: any): any
	local drawn: { any } = {}
	if item.ask then
		table.insert(drawn, ui.text { item.ask, size = "large", weight = "semibold", wrap = true })
	end
	for _, text in item.know or {} do
		table.insert(drawn, ui.row { shrink = false, align = "start", gap = "small", ui.text { "•", tone = "muted" }, ui.column { grow = true, gap = "none", ui.text { text, wrap = true } } })
	end
	if item.said then
		table.insert(drawn, ui.row {
			shrink = false,
			gap = "small",
			align = "center",
			item.busy and ui.icon { name = "loader-circle", size = "small", spin = true, tone = "muted" },
			ui.column { grow = true, gap = "none", ui.text { item.said, wrap = true, tone = item.said_tone or "muted" } },
		})
	end
	for _, one in item.choices or {} do
		table.insert(drawn, choice(one, item))
	end
	if item.text then
		table.insert(drawn, ui.text { item.text, wrap = true })
	elseif item.loading then
		table.insert(drawn, ui.icon { name = "loader-circle", spin = true, tone = "muted" })
	end
	return drawn
end

local function facts(item: any): { any }
	local drawn: { any } = {}
	if item.checks and #item.checks > 0 then
		table.insert(drawn, checks { title = item.checks_title, checks = item.checks })
	end
	for _, fact in item.facts or {} do
		table.insert(drawn, ui.column { shrink = false, style = { gap = 1 }, small(fact.label), ui.text { tostring(fact.value), wrap = true } })
	end
	return drawn
end

return component {
	title = "Work List Item",
	category = "Lists",
	icon = "list-checks",
	description = "One item of a `work-list`, opened as a decision: its steps, what to know, the answers to pick, checks and facts.",
	when = "Inside `work-list` only. For a decision by itself use `decision-card`.",
	props = {
		["item"] = "the item, with what `opened` added",
		["chat"] = "what its chat does, { state, title }",
		["back"] = "what the list is called",
		["place"] = "its place among those shown",
		["total"] = "how many are shown",
		["width"] = "the pixels it has",
		["working"] = "the ids of those a chat works on, sent back with a move",
		["works"] = "it can be handed to a chat",
	},
	styles = {
		[".work-list-top"] = { gap = 5, padding = { 12, 14, 0, 20 } },
		[".work-list-steps"] = { margin = { 14, 20, 0, 20 }, padding = { 12, 8 }, border = "all", border_color = "border", radius = 10, background = "card" },
		[".work-list-step"] = { radius = 11, border = "all", border_color = "border" },
		[".work-list-step:done"] = { background = "success/18", border = "none" },
		[".work-list-step:now"] = { border_color = "accent" },
		[".work-list-choice"] = { gap = 12, padding = { 11, 14 }, border = "all", border_color = "border", radius = 9 },
		[".work-list-choice:best"] = { border_color = "accent/60", background = "accent/6" },
		[".work-list-foot"] = { gap = 8, padding = { 10, 20 }, border = "top", border_color = "border" },
	},
	example = {
		item = { id = 1, title = "Pay the November bill", ask = "Pay 412.00 on Friday?", choices = { { id = "pay", title = "Pay on the due date", act = "Schedule", best = true } } },
		back = "invoices",
		total = 1,
		width = 640,
	},

	build = function(props: Props)
		local item, chat = props.item, props.chat
		local beside = props.width >= BESIDE
		local why = data.why(item, { [item.id] = chat })
		local label = item.state or why
		local helps = facts(item)
		local around: any = if beside then ui.row else ui.column
		return ui.column {
			grow = true,
			gap = "none",
			ui.column {
				class = "work-list-top",
				shrink = false,
				ui.row {
					align = "center",
					gap = "small",
					ui.button { `All {props.back}`, icon = "arrow-left", small = true, variant = "ghost", msg = { close = true, working = props.working } },
					ui.spacer(),
					props.place and small(`{props.place} of {props.total}`),
					icon_button { icon = "chevron-up", size = "small", tooltip = "Previous (K)", disabled = props.place == nil or props.place <= 1, msg = { move = -1, working = props.working } },
					icon_button { icon = "chevron-down", size = "small", tooltip = "Next (J)", disabled = props.place == nil or props.place >= props.total, msg = { move = 1, working = props.working } },
				},
				ui.text { item.title, size = 20, weight = "semibold", wrap = true },
				ui.row {
					align = "center",
					gap = "small",
					label and ui.row { hug = true, shrink = false, pill { label = label, tone = if data.color(item.tone) == "muted-foreground" then "neutral" else item.tone } },
					item.ref and ui.row { hug = true, shrink = false, ui.text { item.ref, class = "work-list-ref" } },
					item.meta and small(item.meta),
				},
			},
			ui.column {
				key = `body-{data.key(item.id)}`,
				grow = true,
				scroll = true,
				gap = "none",
				item.steps and steps(item.steps, item.at or 1),
				around {
					align = if beside then "start" else nil,
					shrink = false,
					style = { gap = 18, padding = { 16, 20 } },
					ui.column { grow = beside, style = { gap = 10 }, table.unpack(decision(item)) },
					#helps > 0 and ui.column { width = if beside then FACTS else nil, shrink = false, style = { gap = 14 }, table.unpack(helps) },
				},
			},
			props.works and ui.row {
				class = "work-list-foot",
				shrink = false,
				align = "center",
				ui.icon { name = "sparkles", size = "small", tone = "muted" },
				small(if chat then `In the chat “{chat.title or "Untitled"}”` else "Something else to do with it?"),
				ui.spacer(),
				ui.row { hug = true, shrink = false, ui.button { if chat then "Open Its Chat" else "Work on This in a Chat", small = true, variant = "outline", msg = "work" } },
			},
		}
	end,
}
