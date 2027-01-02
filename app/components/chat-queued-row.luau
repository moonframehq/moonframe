local function queued_row(queued: any, view: any): any
	local working = view.status == "working"
	local label: string? = nil
	if queued.steered then
		label = "Steering"
	elseif queued.held then
		label = "Held"
	end
	-- Into the running turn when the agent steers; else the turn stops
	-- and this goes in its place. Held prompts wait for it.
	local now = (working or queued.held) and not queued.steered and ui.button {
		icon = if view.can_steer and working then "arrow-right" else "arrow-up",
		small = true,
		variant = "ghost",
		tooltip = if view.can_steer and working then "Steer it into this turn" elseif working then "Stop the turn and send this now" else "Send it now",
		msg = { send_now = queued.id },
	}
	return ui.row {
		key = queued.id,
		class = "chat-waiting-queued",
		state = if queued.held then "held" else nil,
		gap = "small",
		align = "center",
		shrink = false,
		ui.icon { name = if queued.steered then "arrow-right" else "clock", size = "small" },
		label and ui.text { label, size = "small", weight = "medium" },
		queued.guest and ui.text { queued.guest, size = "small", tone = "muted" },
		ui.column { grow = true, ui.text { queued.text, size = "small", truncate = true } },
		now,
		not queued.steered and ui.button { icon = "close", small = true, variant = "ghost", tooltip = "Take it back", msg = { unqueue = queued.id } },
	}
end

return component {
	title = "Queued Message",
	category = "Data",
	icon = "clock",
	description = "A queued prompt and its send and take-back actions.",
	when = "Inside chat-waiting or the inline queue editor.",
	props = { ["queued"] = "Queue entry", ["status"] = "Chat status", ["can_steer"] = "Supports steering" },
	example = { queued = { text = "Try green", id = "q1" }, status = "working" },
	build = function(props: any)
		return queued_row(props.queued, props)
	end,
}
