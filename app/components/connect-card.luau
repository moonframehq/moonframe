-- The question in a chat before the app's agents read something of the
-- user's: "Use this Mac's calendars?". It draws the first of `app.connections.asks`,
-- which the `connections` native provider publishes, and its buttons answer
-- that provider, which hears only the mods its provider.toml names as
-- `askers`. It draws nothing while nothing is asked, so `agent-chat` always
-- has it above its composer.

type Ask = {
	id: number,
	title: string,
	icon: string?,
	color: string?,
	-- What stays true whatever the answer.
	promise: string?,
	-- Another connection could do instead.
	others: boolean?,
}

type Props = { asks: ({ Ask } | false)?, to: string? }

-- "This Mac's calendars" reads "this Mac's calendars" within a sentence.
local function within(title: string): string
	return (string.gsub(title, "^This ", "this "))
end

return component {
	title = "Connect Card",
	category = "Agents",
	icon = "link",
	description = "Asks whether the app's agents may read one of the user's accounts: what it is, what happens to what they read, Not Now and Connect.",
	when = "In a chat of your own that shows `app.connections.asks`; `agent-chat` has it already. The mod that draws it must be in the `connections` provider's `askers`.",
	props = {
		["asks"] = "`app.connections.asks`, of { id, title, icon?, color?, promise?, others? }: the first shows, and nothing without one",
		["to"] = "where the answer goes (default \"provider:connections\")",
	},
	styles = {
		[".connect-card"] = { background = "card", border = "all", border_color = "border", radius = 14, padding = 14, gap = 12 },
		[".connect-card-icon"] = { radius = 9 },
	},
	example = {
		asks = {
			{ id = 1, title = "This Mac's calendars", icon = "calendar-days", color = "#ef4444", promise = "It can't change your events.", others = true },
		},
		to = "demo",
	},

	build = function(props: Props)
		local ask = props.asks and props.asks[1]
		if not ask then
			return nil
		end
		local to = props.to or "provider:connections"
		local color = ask.color or "accent"
		local function answer(yes: boolean): any
			return { answer = { ask = ask.id, yes = yes } }
		end
		return ui.column {
			class = "connect-card",
			shrink = false,
			ui.row {
				align = "start",
				style = { gap = 12 },
				ui.row {
					class = "connect-card-icon",
					width = 34,
					height = 34,
					shrink = false,
					align = "center",
					justify = "center",
					style = { background = `{color}/16`, color = color },
					ui.icon { name = (ask.icon or "link") :: any },
				},
				ui.column {
					grow = true,
					style = { gap = 2 },
					ui.text { `Use {within(ask.title)}?`, weight = "semibold", wrap = true },
					ui.text {
						"What the agent reads goes to the company that runs its model." .. (if ask.promise and ask.promise ~= "" then " " .. ask.promise else ""),
						size = "small",
						tone = "muted",
						wrap = true,
					},
				},
			},
			ui.row {
				align = "center",
				gap = "small",
				ask.others and ui.button { "Others…", variant = "ghost", small = true, msg = { settings = true }, to = to },
				ui.spacer(),
				ui.button { "Not Now", variant = "outline", small = true, msg = answer(false), to = to },
				ui.button { "Connect", variant = "primary", small = true, msg = answer(true), to = to },
			},
		}
	end,
}
