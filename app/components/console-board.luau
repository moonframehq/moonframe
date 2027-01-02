-- One line for each thing that is watched, which changes in place, with how
-- it went the last times as small blocks: the calmest console.

local console_format = use "console-format"
local console_lines = use "console-lines"
local format: any = console_format {}
local lines: any = console_lines {}
local mono, cell = lines.mono, lines.cell

type Thing = {
	id: any,
	title: string,
	state: string?,
	text: string?,
	at: number?,
	past: { string }?,
	source: string?,
}

type Props = {
	things: { Thing },
	zone: number?,
	event: string?,
	to: string?,
	selected: any,
	names: { [string]: string }?,
	blocks: number?,
}

local INK: { [string]: string } = { fail = "danger", fire = "danger", ok = "success", run = "accent" }

local function blocks(past: { string }, most: number): any
	local drawn: { any } = {}
	for index = 1, most do
		local state = past[#past - most + index]
		table.insert(drawn, ui.row {
			width = 5,
			height = 10,
			shrink = false,
			style = { background = (state and INK[state] or "muted-foreground/20") :: any, radius = 1 },
		})
	end
	return ui.row { width = most * 7, shrink = false, align = "center", style = { gap = 2 }, table.unpack(drawn) }
end

local function thing(props: Props, one: Thing): any
	local on = props.selected ~= nil and props.selected == one.id
	local word, tone = format.mark(one.state)
	local bad = format.bad(one.state)
	return ui.row {
		height = lines.HIGH,
		shrink = false,
		align = "center",
		msg = props.event and { [props.event] = one.id },
		to = props.to,
		style = {
			gap = 8,
			padding = { 0, 8 },
			background = if on then "accent" else nil,
			color = if on then "accent-foreground" else nil,
		},
		cell(32, word, if on then nil else tone, "bold"),
		cell(170, one.title, nil, if bad then "bold" else nil),
		blocks(one.past or {}, props.blocks or 18),
		ui.row { grow = true, mono(one.text or "", if bad or on then nil else "muted") },
		cell(38, format.clock(one.at, props.zone), if on then nil else "muted", nil, true),
	}
end

return component {
	title = "Console Board",
	category = "Lists",
	icon = "layout-dashboard",
	description = "One line a watched thing (a workflow on a branch, an alert rule), changing in place, with its last runs as coloured blocks.",
	when = "How everything stands at a glance, where the order of events does not matter. `console-format`'s `things(lines)` makes its list. For the events themselves use `console-log`.",
	props = {
		["things"] = "list of { id, title, state = fail|fire|ok|run, text, at = unix seconds, past = { \"ok\", \"fail\" } oldest first, source }; those of a source together get a heading",
		["names"] = "source id → its heading",
		["blocks"] = "how many past runs show; default 18",
		["zone"] = "`app.clock.zone`, to write times as the user's clock does",
		["event"] = "a click sends { [event] = id }",
		["to"] = "the mod to send it to",
		["selected"] = "the id of the one the cursor is on",
	},
	example = {
		names = { github = "GITHUB ACTIONS", grafana = "GRAFANA" },
		things = {
			{ id = 1, source = "github", title = "shop #214", state = "fail", text = "CI failed in 4m 02s", at = 1782936720, past = { "ok", "ok", "fail", "fail", "ok", "fail" } },
			{ id = 2, source = "github", title = "shop main", state = "ok", text = "CI passed in 11m 40s", at = 1782934500, past = { "ok", "ok", "ok", "fail", "ok", "ok", "ok", "ok" } },
			{ id = 3, source = "grafana", title = "Disk used", state = "fire", text = "build-1 95%", at = 1782920640, past = { "ok", "fire" } },
		},
	},

	build = function(props: Props)
		local order: { string } = {}
		local groups: { [string]: { any } } = {}
		for _, one in props.things or {} do
			local source = one.source or ""
			if not groups[source] then
				groups[source] = {}
				table.insert(order, source)
			end
			table.insert(groups[source], (thing(props, one)))
		end
		local drawn: { any } = {}
		for index, source in order do
			if source ~= "" then
				table.insert(drawn, if index > 1 then ui.row { height = 8, shrink = false } else false)
				table.insert(drawn, (lines.rule(mono((props.names or {})[source] or source, nil, "bold"))))
			end
			table.insert(drawn, ui.column { shrink = false, gap = "none", style = { padding = { 3, 0 } }, table.unpack(groups[source]) })
		end
		return ui.column { grow = true, scroll = true, gap = "none", table.unpack(drawn) }
	end,
}
