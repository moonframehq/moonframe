local layout_button = use "layout-button"

local function build(props)
	local runs = props.runs
	if not runs or #runs == 0 then
		return ui.row { height = 0, shrink = false }
	end
	local layout = props.layout or "mail"
	local latest = runs[1]
	local tone = if latest.state == "failed" or latest.state == "timed_out" then "danger"
		elseif latest.state == "running" then "accent"
		else "muted"
	local body = if latest.summary ~= "" then latest.summary
		elseif latest.error ~= "" then latest.error
		else latest.state
	local actions_count = #(latest.actions or {})
	local meta = latest.hook_name .. " · " .. latest.state
		.. (if actions_count > 0 then " · " .. tostring(actions_count) .. " tool call(s)" else "")
	return ui.row { class = "reader-notice", shrink = false, align = "center", gap = "small",
		ui.icon { name = "bot", size = "small", tone = tone },
		ui.text { meta, size = "small", weight = "semibold" },
		ui.text { body, size = "small", tone = tone, truncate = true },
		ui.spacer {},
		if latest.draft_id then layout_button {
			layout = layout, compact = true, label = "Open Draft", variant = "ghost",
			msg = { action = "draft_open", id = latest.draft_id }, to = "provider:mail",
		} else nil,
		layout_button {
			layout = layout, compact = true, label = "AI Hooks…", variant = "ghost",
			msg = "hooks",
		},
	}
end

return component {
	title = "AI Hook Banner",
	example = {
		runs = {
			{ hook_name = "Invoice triage", state = "done", summary = "Tagged invoice and verified sender.", actions = { "set_keyword invoice" } },
		},
	},
	build = build,
}
