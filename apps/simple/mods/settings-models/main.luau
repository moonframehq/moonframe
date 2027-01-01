-- Provider credentials belong to the local helper. This page has no agent
-- commands or topic handlers that could forward another mod's requests.

return mod {
	title = "Models",
	region = "settings",
	order = 4,
	guarded = true,
	tab = { title = "Models", icon = "bot" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	view = function(_, app)
		-- A page lives in the main workspace between visits. Only the
		-- settings window has no main-window id. Unmounting also cancels
		-- a pending validation or login and discards the private form.
		if app.window.id ~= nil then
			return ui.column {}
		end
		local simple_models = use "simple-models"
		local chat = app.chat
		local supported = chat and chat.controls and chat.controls.moltis
		local looking = chat and chat.setup and chat.setup.looking
		return ui.column {
			class = "settings-body", grow = true, scroll = true,
			if supported then simple_models { id = "page" }
			else ui.text {
				if looking then "Looking for Moltis…"
				else "Moltis is unavailable. Re-enable it or update sheprd-acp to a version with provider settings.",
				tone = "muted", wrap = true,
			},
		}
	end,
}
