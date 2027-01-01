local switch = use "switch"

type State = { open: boolean }

local labels: { [string]: string } = {
	Checking = "Checking connection…",
	InUseOtherUser = "In use by another user",
	NeedsLogin = "Sign in with Tailscale",
	NeedsMachineAuth = "Waiting for device approval",
	NoState = "Starting Tailscale…",
	Running = "Connected",
	Starting = "Connecting…",
	Stopped = "Disconnected",
	Unavailable = "Unavailable",
}

local function mark(color: string): Element
	local function dot(bright: boolean): Element
		return ui.row {
			width = 4,
			height = 4,
			style = { radius = 2, background = if bright then color else color .. "/30" },
		}
	end
	return ui.column {
		style = { gap = 2 },
		ui.row { style = { gap = 2 }, dot(false), dot(false), dot(false) },
		ui.row { style = { gap = 2 }, dot(true), dot(true), dot(true) },
		ui.row { style = { gap = 2 }, dot(false), dot(true), dot(false) },
	}
end

local function menu(info: any, label: string): Element
	local on = info.state == "Running" or info.state == "Starting"
	local disabled = info.busy == true or (not on and info.state ~= "Stopped")
	return ui.column {
		class = "tailscale-menu",
		gap = "normal",
		switch {
			label = "Tailscale",
			description = label,
			on = on,
			disabled = disabled,
			to = if disabled then nil else "provider:tailscale",
			msg = if on then "disable" else "enable",
		},
		info.error and ui.text { info.error, tone = "warning", size = "small" },
		info.state == "Unavailable" and ui.button { "Retry", small = true, to = "provider:tailscale", msg = "retry" },
		info.ip and ui.divider(),
		info.ip and ui.button { info.ip, icon = "copy", variant = "ghost", small = true, copy = info.ip, tooltip = "Copy Tailscale IP" },
	}
end

return mod<<State>> {
	region = "status-right",
	guarded = true,
	title = "Tailscale",
	order = 55,
	styles = {
		[".tailscale"] = { radius = 6, padding = 4 },
		[".tailscale:hover"] = { background = "list-hover" },
		[".tailscale-menu"] = { color = "foreground" },
	},

	init = function()
		return { open = false }
	end,

	update = function(state, msg)
		if msg == "toggle" then
			state.open = not state.open
		elseif msg == "close" then
			state.open = false
		end
	end,

	view = function(state, app)
		local info = app.tailscale or { state = "Checking" }
		local label = labels[info.state] or "Unknown state"
		local color = "warning"
		if info.busy then
			label = if info.state == "Stopped" then "Connecting…" else "Disconnecting…"
		elseif info.error then
			color = "danger"
		elseif info.state == "Running" then
			color = "success"
		elseif info.state == "Stopped" then
			color = "muted-foreground"
		end
		local hint = `Tailscale · {label}`
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "top",
			align = "end",
			width = 248,
			ui.row {
				class = "tailscale",
				msg = "toggle",
				tooltip = if state.open then nil else hint,
				accessibility_label = hint,
				mark(color),
			},
			content = if state.open then menu(info, label) else ui.row {},
		}
	end,
}
