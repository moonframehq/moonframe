-- The top bar of `app-chat`: a plain "Chat" title when the app declares no
-- personas, or a persona switcher dropdown with live status dots, an inspect
-- popover for the active persona's role instructions, a session history
-- switcher, a New Session button, expand and close.

local icon_button = use "icon-button"

type Props = {
	app_title: string,
	full: boolean,
	personas: { any }?,
	active: any?,
	sessions: { any }?,
	active_chat: string?,
	titles: { [string]: string }?,
	standings: { [string]: string }?,
	persona_standings: { [string]: string }?,
	menu: string?,
}

local function status_dot(standing: string?): any
	if not standing then
		return nil
	end
	local tone = if standing == "asks" then "warning" elseif standing == "working" then "accent" else "muted"
	return ui.row { class = "app-chat-dot", state = tone, width = 7, height = 7, shrink = false }
end

local function persona_picker(personas: { any }, active: any, open: boolean, p_standings: { [string]: string }): any
	local items: { any } = {}
	for _, persona in personas do
		local selected = persona.id == active.id
		local dot = status_dot(p_standings[persona.id])
		table.insert(items, ui.row {
			class = "app-chat-item",
			state = if selected then "selected" else nil,
			align = "center",
			gap = "small",
			msg = { pick_agent = persona.id },
			ui.icon { name = persona.icon :: any, size = "small", tone = if selected then "accent" else "muted" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { persona.name, size = "small", weight = if selected then "semibold" else "medium", truncate = true },
				persona.about and ui.text { persona.about, size = "small", tone = "muted", truncate = true },
			},
			dot,
			selected and ui.icon { name = "check", size = "small", tone = "accent" },
		})
	end
	local trigger = ui.row {
		class = "app-chat-trigger",
		align = "center",
		gap = "small",
		hug = true,
		msg = { head_menu = if open then "" else "agents" },
		ui.icon { name = active.icon :: any, size = "small", tone = "accent" },
		ui.text { active.name, size = "small", weight = "semibold", truncate = true },
		status_dot(p_standings[active.id]),
		#personas > 1 and ui.icon { name = "chevron-down", size = "small", tone = "muted" },
	}
	if #personas <= 1 then
		return ui.row { align = "center", gap = "small", hug = true, ui.icon { name = active.icon :: any, size = "small", tone = "accent" }, ui.text { active.name, size = "small", weight = "semibold", truncate = true }, status_dot(p_standings[active.id]) }
	end
	return ui.popover {
		open = open,
		dismiss = { head_menu = "" },
		side = "bottom",
		align = "start",
		width = 270,
		content = ui.column { class = "app-chat-popover", gap = "none", max_height = 320, scroll = true, table.unpack(items) },
		trigger,
	}
end

local function role_popover(active: any, open: boolean): any
	if not active or not active.brief then
		return nil
	end
	return ui.popover {
		open = open,
		dismiss = { head_menu = "" },
		side = "bottom",
		align = "end",
		width = 320,
		content = ui.column {
			class = "app-chat-role",
			gap = "small",
			ui.row {
				align = "center",
				gap = "small",
				ui.icon { name = active.icon :: any, size = "small", tone = "accent" },
				ui.text { active.name, size = "small", weight = "semibold", truncate = true },
			},
			active.about and ui.text { active.about, size = "small", tone = "muted", wrap = true },
			ui.divider(),
			ui.column {
				max_height = 220,
				scroll = true,
				ui.text { active.brief, size = "small", wrap = true },
			},
			ui.text { "Role instructions sent when a new chat starts.", size = "small", tone = "muted" },
		},
		icon_button { icon = "info", size = "small", tooltip = "Inspect role instructions", active = open, msg = { head_menu = if open then "" else "role" } },
	}
end

local function history_popover(sessions: { any }, active_chat: string?, titles: { [string]: string }, standings: { [string]: string }, open: boolean): any
	if #sessions == 0 then
		return nil
	end
	local items: { any } = {}
	for _, session in sessions do
		local selected = session.chat == active_chat
		local title = titles[session.chat] or session.title or "Untitled chat"
		table.insert(items, ui.row {
			class = "app-chat-item",
			state = if selected then "selected" else nil,
			align = "center",
			gap = "small",
			msg = { pick_session = session.chat },
			status_dot(standings[session.chat]),
			ui.text { title, size = "small", weight = if selected then "semibold" else nil, truncate = true },
			ui.spacer(),
			selected and ui.icon { name = "check", size = "small", tone = "accent" },
		})
	end
	return ui.popover {
		open = open,
		dismiss = { head_menu = "" },
		side = "bottom",
		align = "end",
		width = 270,
		content = ui.column {
			class = "app-chat-popover",
			gap = "none",
			max_height = 320,
			scroll = true,
			ui.row { class = "app-chat-section", ui.text { "Sessions", size = "small", tone = "muted", weight = "medium" } },
			table.unpack(items),
		},
		icon_button { icon = "history", size = "small", tooltip = "Session history", active = open, msg = { head_menu = if open then "" else "history" } },
	}
end

return component {
	title = "App Chat Head",
	category = "Simple",
	icon = "panel-top",
	description = "Header bar of `app-chat`, with persona picker, role inspection, session history, new session, expand and close.",
	when = "Inside Simple's `app-chat` only.",
	props = {
		["app_title"] = "the app's display title",
		["full"] = "true while the chat panel covers the whole app",
		["personas"] = "validated personas declared by the app",
		["active"] = "the currently selected persona, or nil",
		["sessions"] = "sessions kept for the active persona",
		["active_chat"] = "the chat id currently shown, or nil for a fresh session",
		["titles"] = "live titles by chat id",
		["standings"] = "live standing by chat id",
		["persona_standings"] = "highest-priority standing by persona id",
		["menu"] = "which header popover is open: \"agents\", \"history\", \"role\" or \"\"",
	},
	styles = {
		[".app-chat-head"] = { padding = { 0, 6, 0, 12 }, gap = 4, border = "bottom", border_color = "border" },
		[".app-chat-trigger"] = { padding = { 4, 8 }, radius = 6 },
		[".app-chat-trigger:hover"] = { background = "list-hover" },
		[".app-chat-popover"] = { padding = 6 },
		[".app-chat-role"] = { padding = 12 },
		[".app-chat-section"] = { padding = { 4, 8, 6, 8 } },
		[".app-chat-item"] = { padding = { 6, 8 }, radius = 6 },
		[".app-chat-item:hover"] = { background = "list-hover" },
		[".app-chat-item:selected"] = { background = "secondary" },
		[".app-chat-dot"] = { radius = 4, background = "muted-foreground" },
		[".app-chat-dot:accent"] = { background = "accent" },
		[".app-chat-dot:warning"] = { background = "warning" },
	},
	example = { app_title = "Studio", full = false },

	build = function(props: Props)
		local personas = props.personas or {}
		local active = props.active
		local sessions = props.sessions or {}
		local standings = props.standings or {}
		local p_standings = props.persona_standings or {}
		local titles = props.titles or {}
		local menu = props.menu or ""
		local lead: any
		if active then
			lead = persona_picker(personas, active, menu == "agents", p_standings)
		else
			lead = ui.row {
				align = "center",
				gap = "small",
				hug = true,
				ui.icon { name = "message-circle", tone = "muted" },
				ui.text { "Chat", size = "small", weight = "medium" },
			}
		end
		return ui.row {
			class = "app-chat-head",
			height = 36,
			shrink = false,
			align = "center",
			lead,
			ui.spacer(),
			active and role_popover(active, menu == "role"),
			active and history_popover(sessions, props.active_chat, titles, standings, menu == "history"),
			active and icon_button { icon = "plus", size = "small", tooltip = `New chat with {active.name}`, msg = "new-session" },
			if props.full
				then ui.button { `Back to {props.app_title}`, small = true, variant = "ghost", icon = "arrow-left", msg = "side" }
				else icon_button { icon = "maximize-2", size = "small", tooltip = "Expand over the app", msg = "full" },
			icon_button { icon = "x", size = "small", tooltip = "Close the chat", msg = "close" },
		}
	end,
}
