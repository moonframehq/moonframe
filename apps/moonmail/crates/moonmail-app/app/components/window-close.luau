-- The close button of a window that hides its title bar. macOS keeps its
-- traffic lights there; elsewhere nothing else would close the window.

local function build(props)
	local window = props.window or {}
	if window.titlebar ~= "hidden" or window.platform == nil or window.platform == "macos" then return nil end
	return ui.row {
		width = 28, height = 28, shrink = false, align = "center", justify = "center",
		class = "mm-window-close", tooltip = "Close", command = "close-window",
		ui.icon { name = "window-close" },
	}
end

return component {
	title = "Window close button",
	example = { window = { titlebar = "hidden", platform = "linux" } },
	build = build,
	styles = {
		[".mm-window-close"] = { radius = 14, color = "muted-foreground" },
		[".mm-window-close:hover"] = { background = "foreground/10", color = "foreground" },
	},
}
