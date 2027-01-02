-- The whole shell of an exported Mac app: the creator's window and nothing
-- around it. What a recipient saved is keyed by this id and name
-- (crates/moonframe-player-kit/src/layout.rs): changing either loses it.
return mod {
	view = function()
		return ui.mount {
			"received:app", id = "shown",
			props = { shown = true, alone = true },
		}
	end,
}
