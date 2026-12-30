-- A settings page's list, and a first-run panel's one button. Nothing is
-- downloaded: `to` names no provider.
local speech_models = use "speech-models"

local function model(state: string, percent: number, size: number): any
	return { state = state, percent = percent, size = size }
end

local PARAKEET = { name = "parakeet", title = "Parakeet", kind = "parakeet", model = model("missing", 0, 739508576) }
local TINY = {
	name = "tinyasr",
	title = "TinyASR",
	kind = "tinyasr",
	model = model("ready", 100, 34211454),
	language = "fr",
	languages = {
		{ id = "de", name = "Deutsch", pack = "fr-de", ready = true, size = 34211454 },
		{ id = "en", name = "English", pack = "en-ru-uk", ready = true, size = 35337796 },
		{ id = "fr", name = "Français", pack = "fr-de", ready = true, size = 34211454 },
	},
}
local SUPERTONIC = { name = "local", title = "Supertonic", kind = "local", model = model("downloading", 40, 401276744) }

return mod {
	view = function()
		return ui.column {
			gap = "large",
			speech_models { id = "page", to = "preview", engines = { PARAKEET, TINY }, voices = { SUPERTONIC }, listen = "tinyasr", speak = "local" },
			speech_models { id = "panel", to = "preview", compact = true, together = true, engines = { PARAKEET }, voices = { { name = "local", title = "Supertonic", kind = "local", model = model("missing", 0, 401276744) } }, listen = "parakeet", speak = "local" },
		}
	end,
}
