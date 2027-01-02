-- How each source of a console stands, in a few words for its title bar or as
-- lines: live, connecting, in trouble, or with a time nobody can tell of.

local console_format = use "console-format"
local console_lines = use "console-lines"
local format: any = console_format {}
local lines: any = console_lines {}
local mono = lines.mono

type Source = {
	id: string,
	title: string,
	status: string,
	error: string?,
	gap: { from: number, to: number }?,
}

type Props = {
	sources: { Source },
	look: string?,
	zone: number?,
	event: string?,
	to: string?,
}

local WORDS: { [string]: string } = { live = "live", waiting = "waiting for its first", connecting = "connecting…", error = "trouble" }

return component {
	title = "Console Sources",
	category = "Lists",
	icon = "radio",
	description = "Whether each source of a console is live, connecting or in trouble, in its title bar or as lines that say what went wrong.",
	when = "Above `console-log`: a quiet log is only good news while its sources are live. For settings of each use `settings-row`.",
	props = {
		["sources"] = "list of { id, title, status = live|waiting|connecting|error, error, gap = { from, to } }",
		["look"] = "`bar` (default), a few words side by side, `count`, how many are live and the names of the others, for a narrow panel, or `trouble`, a line for each that needs the user, and nothing when none does",
		["zone"] = "`app.clock.zone`, for a gap's times",
		["event"] = "a click on a gap sends { [event] = id }, to say it was seen",
		["to"] = "the mod to send it to",
	},
	example = {
		sources = {
			{ id = "github", title = "GitHub", status = "live" },
			{ id = "grafana", title = "Grafana", status = "connecting" },
			{ id = "cloudflare", title = "Cloudflare", status = "error", error = "Cloudflare refused the token." },
		},
	},

	build = function(props: Props)
		local drawn: { any } = {}
		local live_ones = 0
		for _, one in props.sources or {} do
			live_ones += if one.status == "live" then 1 else 0
			if props.look == "count" and one.status == "live" then
				continue
			elseif props.look ~= "trouble" then
				local live = one.status == "live"
				table.insert(drawn, ui.row {
					hug = true,
					shrink = false,
					align = "center",
					tooltip = one.error or WORDS[one.status],
					style = { gap = 5 },
					mono(one.title),
					mono(if live then "●" elseif one.status == "error" then "✕" else "○"),
				})
				continue
			end
			local gap = one.gap
			local said = one.error
			if gap then
				said = `nothing was heard from {format.date(format.day(gap.from, props.zone))} {format.clock(gap.from, props.zone)} to {format.clock(gap.to, props.zone)}, and it can't be read back`
			end
			if said then
				table.insert(drawn, ui.row {
					height = lines.HIGH,
					shrink = false,
					align = "center",
					style = { gap = 8, padding = { 0, 8 }, background = "warning/15" },
					tooltip = said,
					ui.row { grow = true, mono(`{one.title}: {said}`) },
					if gap and props.event then ui.row { hug = true, shrink = false, msg = { [props.event] = one.id }, to = props.to, mono("seen", "accent") } else false,
				})
			end
		end
		if props.look == "trouble" then
			return ui.column { shrink = false, gap = "none", table.unpack(drawn) }
		end
		if props.look == "count" and live_ones > 0 then
			table.insert(drawn, (mono(`{live_ones} live`)))
		end
		return ui.row { hug = true, shrink = false, align = "center", style = { gap = 14 }, table.unpack(drawn) }
	end,
}
