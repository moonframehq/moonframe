-- Every event plugins publish, from Simple's activity bar. The page asks for
-- them itself, only while it is on screen (components/event-log-page).

local event_log_page = use "event-log-page"

return mod {
	title = "Event Log",
	region = "activity",
	tab = { title = "Event Log", icon = "radio" },
	guarded = true,

	view = function(_state: any, app: any, props: any): Element
		-- Only the one the shell shows.
		if not (props and props.shown) then
			return ui.column {}
		end
		-- The activity bar is beside it.
		return event_log_page { id = "page", width = (app.window.width or 1000) - 49, flow = (app.capabilities or {})["agent-map"] == true }
	end,
}
