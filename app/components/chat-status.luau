-- How a conversation with an agent stands, as the line under it: its agent
-- starting or reconnecting, what it is doing now, or why it stopped, with
-- Resume where its session can go on. Nothing while it is idle.

type Props = {
	chat: any,
	open: boolean?,
	toggle: any,
	no_agents: boolean?,
}

local chat_working = use "chat-working"

-- What runs in the background, without the sub-agents where those show
-- elsewhere.
local function background(props: Props, view: any): { any }
	local all = view.activities or {}
	if not props.no_agents then
		return all
	end
	local out: { any } = {}
	for _, activity in all do
		if activity.kind ~= "subagent" then
			table.insert(out, activity)
		end
	end
	return out
end

-- The step the running turn is on: the live tool run's current call.
local function current_step(view: any): string?
	local rows = view.rows or {}
	for index = #rows, 1, -1 do
		local row = rows[index]
		if row.type == "tools" then
			return if row.live then (row.current or row.title) else nil
		elseif row.type ~= "thought" then
			return nil
		end
	end
	return nil
end

return component {
	title = "Chat Status",
	category = "Data",
	icon = "loader-circle",
	description = "How an agent chat stands, in a line: starting, reconnecting, what the agent is doing (`chat-working`), or why it stopped with a Resume button; nothing while it is idle.",
	when = "Under a conversation of your own drawn from `app.chat`; `agent-chat` draws it already.",
	props = {
		["chat"] = "the `app.chat` chat",
		["open"] = "sub-agents and shells are listed rather than counted",
		["no_agents"] = "sub-agents are neither: the app shows them elsewhere",
		["toggle"] = "message sent when their count is clicked; Resume sends `\"resume\"`, and Try now, under a chat whose computer is away, `\"try-now\"`",
	},
	styles = {
		[".agent-chat-working"] = { color = "muted-foreground", padding = { 0, 2 } },
		[".agent-chat-ended"] = { color = "danger", background = "danger/10", radius = 8, padding = { 6, 10 } },
	},
	example = {
		chat = { status = "ended", error = "The chat program ended", session = "s1" },
	},

	build = function(props: Props)
		local chat = props.chat or {}
		local view = chat.view
		if chat.unavailable then
			return ui.text { chat.unavailable, size = "small", wrap = true, tone = "muted" }
		end
		if chat.status == "failed" or chat.status == "ended" then
			return ui.row {
				class = "agent-chat-ended",
				align = "center",
				gap = "small",
				ui.icon { name = "circle-alert", size = "small" },
				ui.text { chat.error or "The chat ended.", size = "small", wrap = true },
				chat.session and ui.button { "Resume", icon = "rotate-ccw", small = true, msg = "resume" },
			}
		end
		local away = chat.host and chat.host.away
		if chat.status == "reconnecting" and away then
			return ui.row {
				class = "agent-chat-working",
				gap = "small",
				align = "center",
				ui.icon { name = "cloud-off", size = "small" },
				-- A narrow chat wraps the words, never the button.
				ui.column { grow = true, ui.text { away, size = "small", wrap = true } },
				ui.button { "Try now", small = true, variant = "ghost", msg = "try-now" },
			}
		end
		if view == nil or view.status == "starting" or chat.status ~= "live" then
			local label = if chat.status == "reconnecting" then "Reconnecting…" elseif chat.host then `Starting the agent on {chat.host.name}…` else "Starting the agent…"
			return ui.row {
				class = "agent-chat-working",
				gap = "small",
				align = "center",
				ui.icon { name = "loader-circle", size = "small", spin = true },
				ui.text { label, size = "small" },
			}
		end
		-- Background work outlives its turn, so it shows while idle too.
		if view.status == "working" or #(view.activities or {}) > 0 then
			local working = view.status == "working"
			return chat_working {
				working = working,
				waiting = working and #(view.permissions or {}) > 0,
				step = if working then current_step(view) else nil,
				working_for = view.working_for,
				activities = background(props, view),
				open = props.open,
				toggle = props.toggle,
			}
		end
		if view.status == "failed" or view.status == "exited" then
			return ui.row {
				class = "agent-chat-ended",
				gap = "small",
				ui.icon { name = "circle-alert", size = "small" },
				ui.text { view.message or "The agent stopped.", size = "small", wrap = true },
			}
		end
		return nil
	end,
}
