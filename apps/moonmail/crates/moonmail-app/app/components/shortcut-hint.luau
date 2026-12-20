-- Text naming a shortcut in macOS symbols, as this system writes it: `⇧⌘L`
-- is `Ctrl+Shift+L` on Linux. Returns the text itself, for a tooltip or label.

local function build(props)
	local text, platform = props[1], (props.mail or {}).platform
	if platform == nil or platform == "macos" then return text end
	for _, pair in {
		{ "⌥⇧⌘", "Ctrl+Alt+Shift+" },
		{ "⌥⌘", "Ctrl+Alt+" },
		{ "⇧⌘", "Ctrl+Shift+" },
		{ "⌃⌘", "Ctrl+" },
		{ "⌘", "Ctrl+" },
	} do
		text = string.gsub(text, pair[1], pair[2])
	end
	return text
end

return component {
	title = "Shortcut hint",
	example = { "View menu (⇧⌘L)", mail = { platform = "linux" } },
	build = build,
}
