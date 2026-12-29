-- What an agent chat shows before its first prompt: a title, why no chat can
-- start if none can, and prompts to start from.

type Suggestion = string | { label: string, prompt: string?, icon: string?, msg: any, to: string? }
type Props = {
	title: string?,
	subtitle: string?,
	note: string?,
	icon: IconName?,
	hero: boolean?,
	reason: string?,
	suggestions: { Suggestion }?,
	compact: boolean?,
}

return component {
	title = "Chat Empty",
	category = "Data",
	icon = "message-square",
	description = "An agent chat before its first prompt: its title, optional subtitle and role note, why none can start, and prompts to pick; centered, or just over the field when `compact`.",
	when = "`agent-chat` draws it; use it over a composer of your own.",
	props = {
		["title"] = "the heading (default \"Ask the agent\"); \"\" for none",
		["subtitle"] = "optional muted line under the heading, such as a persona's role",
		["note"] = "optional visible note (such as a persona's starting role instructions) shown before the user sends",
		["icon"] = "over the heading, unless `compact` without `hero`",
		["hero"] = "show `icon` over the heading even in `compact` mode",
		["reason"] = "why no chat can start",
		["suggestions"] = "prompts as buttons, each sending { suggest = prompt }: a string or { label, prompt?, icon? }; one with a `msg` (and `to`) sends that instead",
		["compact"] = "at the bottom left, for a small window",
	},
	styles = {
		[".chat-empty-compact"] = { padding = { 0, 20, 14, 20 }, gap = 14 },
		[".chat-empty-icon"] = { color = "accent" },
		[".chat-empty-note"] = { background = "secondary", border = true, border_color = "border", radius = 8, padding = { 8, 10 } },
	},
	example = {
		icon = "message-square",
		suggestions = { "What does this app do?", "Find the slowest test" },
	},

	build = function(props: Props)
		local chips: { any } = {}
		for _, suggestion in props.suggestions or {} do
			local own: any = if type(suggestion) == "table" then suggestion else { label = suggestion }
			local msg = own.msg or { suggest = own.prompt or own.label }
			table.insert(chips, ui.button { own.label, icon = own.icon, small = true, variant = "outline", msg = msg, to = own.to })
		end
		local title: string? = props.title or "Ask the agent"
		if title == "" then
			title = nil
		end
		local subtitle = props.subtitle and props.subtitle ~= "" and ui.text { props.subtitle, tone = "muted", size = "small", wrap = true } or nil
		local note = props.note and props.note ~= "" and ui.column { class = "chat-empty-note", ui.text { props.note, tone = "muted", size = "small", wrap = true } } or nil
		local reason = props.reason and ui.text { props.reason, tone = "muted", size = "small", wrap = true }
		if props.compact then
			if not (title or subtitle or note or reason or #chips > 0) then
				return ui.column { grow = true }
			end
			return ui.column {
				class = "chat-empty-compact",
				grow = true,
				justify = "end",
				props.hero and props.icon and ui.icon { name = props.icon, size = "large", class = "chat-empty-icon" },
				title and ui.text { title, size = "title", weight = "semibold" },
				subtitle,
				note,
				reason,
				#chips > 0 and ui.row { gap = "small", wrap = true, table.unpack(chips) },
			}
		end
		return ui.column {
			grow = true,
			align = "center",
			justify = "center",
			gap = "large",
			padding = "large",
			props.icon and ui.icon { name = props.icon, size = "large", class = "chat-empty-icon" },
			title and ui.text { title, size = "large", weight = "semibold" },
			subtitle,
			note,
			reason,
			#chips > 0 and ui.row { gap = "small", wrap = true, justify = "center", table.unpack(chips) },
		}
	end,
}
