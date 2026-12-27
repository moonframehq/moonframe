-- The line over the chats in Earlier Chats that offers to learn from those the
-- user had with their agents in other apps, and then says how that goes. It
-- names the agents that have some, which is all that is known before the user
-- asks (components/learn-year).

local icon_button = use "icon-button"
local progress = use "progress"

type Props = { apps: { any }?, elsewhere: number?, memories: any, learning: any, unoffered: boolean? }

-- Names said in full.
local NAMED = 2

local function names(apps: { any }): string
	local said: { string } = {}
	for index = 1, math.min(#apps, NAMED) do
		table.insert(said, apps[index].name)
	end
	local others = #apps - #said
	if others > 0 then
		return `{table.concat(said, ", ")} and {others} more`
	end
	return table.concat(said, " and ")
end

local function others(count: number): string
	if count == 0 then
		return ""
	end
	return if count == 1 then ", here or on your other computer" else `, here or on your {count} other computers`
end

local function line(title: string, detail: string?, ...: any): any
	return ui.row {
		class = "learn-offer",
		shrink = false,
		align = "center",
		ui.icon { name = "brain", size = "small", tone = "accent" },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { title, weight = "medium", truncate = true },
			detail and ui.text { detail, size = "small", tone = "muted", truncate = true },
		},
		...,
	}
end

local function button(label: string, msg: string, variant: any): any
	return ui.button { label, small = true, variant = variant, msg = msg }
end

return component {
	title = "Learn Offer",
	category = "Simple",
	icon = "brain",
	description = "One line that offers to find things to remember in the user's chats with Claude Code, Codex and other agents.",
	when = "Over the list in Earlier Chats, until the user sends it away: it draws nothing while no agent has chats and there is no other computer, or without the `memories` provider. While `learn-year` works it shows how far it is, and then what came of it. It tells the one that draws it `learn`, `learn-pause`, `learn-stop` and `learn-dismissed`.",
	props = {
		["apps"] = "`app.past.apps`: { id, name }, those that have chats here",
		["elsewhere"] = "`app.past.elsewhere`: how many other computers could be asked for theirs",
		["memories"] = "`app.memories`",
		["learning"] = "what the topic `simple/learn` says",
		["unoffered"] = "the user sent the offer away",
	},
	styles = {
		[".learn-offer"] = { gap = 8, radius = 10, padding = { 8, 6, 8, 10 }, margin = { 0, 16, 8, 16 }, background = "secondary" },
	},
	example = { apps = { { id = "claude", name = "Claude Code" }, { id = "codex", name = "Codex" } }, memories = { available = true } },

	build = function(props: Props)
		local now = props.learning or {}
		if now.state == "working" then
			return line(
				"Learning from your past chats",
				now.detail,
				progress { value = now.value, width = 96, percent = false },
				button("Pause", "learn-pause", "ghost"),
				button("Stop", "learn-stop", "ghost")
			)
		elseif now.state == "paused" then
			return line("Learning from your past chats", now.why, button("Stop", "learn-stop", "ghost"), button("Continue…", "learn", "outline"))
		elseif now.state == "done" then
			return line(now.title, now.detail, button("See", "learn", "outline"))
		end
		local apps, elsewhere = props.apps or {}, props.elsewhere or 0
		if props.unoffered or now.state == "ran" or #apps + elsewhere == 0 or not (props.memories and props.memories.available) then
			return ui.row { height = 0, shrink = false }
		end
		return line(
			"Learn from my past chats",
			`Finds things to remember in {if #apps > 0 then names(apps) else "your chats"}{others(elsewhere)}`,
			button("Learn…", "learn", "outline"),
			icon_button { icon = "x", size = "small", tooltip = "Don't show this again", msg = "learn-dismissed" }
		)
	end,
}
